//! The Wayland side: just enough for a full-screen Xwayland, or another compositor, to run on.

use super::drm;
use super::gpu::{Image, Source};
use super::hosting::Hosting;
use super::keyboard::{Keys, Layouts};
use super::monitors::{Monitors, Wish};
use super::outputs::Outputs;
use super::streams::Streams;
use super::touching::Touching;
use super::windows::Windows;
use calloop::{Interest, LoopHandle};
use fae_protocol::{Cursor, ToClient};
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::ImportDma;
use smithay::backend::renderer::utils::on_commit_buffer_handler;
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::input::pointer::{CursorImageStatus, CursorImageSurfaceData};
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::backend::ClientData;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, DisplayHandle, Resource};
use smithay::utils::{Physical, SERIAL_COUNTER, Serial, Size};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    BufferAssignment, CompositorClientState, CompositorHandler, CompositorState, SurfaceAttributes,
    TraversalAction, add_blocker, add_pre_commit_hook, with_states, with_surface_tree_downward,
};
use smithay::wayland::dmabuf::{
    DmabufFeedbackBuilder, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier, get_dmabuf,
};
use smithay::wayland::output::{OutputHandler, OutputManagerState};
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
};
use smithay::wayland::shm::{ShmHandler, ShmState};
use smithay::wayland::tablet_manager::TabletSeatHandler;
use smithay::wayland::viewporter::ViewporterState;
use smithay::{
    delegate_compositor, delegate_dmabuf, delegate_output, delegate_seat, delegate_shm,
    delegate_tablet_manager, delegate_viewporter, delegate_xdg_shell,
};
use std::error::Error;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::{Duration, Instant};

/// How long to wait when there is nothing to do.
const REST: Duration = Duration::from_millis(250);

pub struct Compositor {
    pub streams: Streams,
    /// Where apps draw the mouse cursor, if they do.
    cursor: Option<WlSurface>,
    /// How many of the buffers that apps sent stayed on the GPU.
    pub gpu_buffers: u64,
    /// Whether an app has handed over something since the last frame.
    committed: bool,
    last_frame: Instant,
    started: Instant,
    pub(super) size: Size<i32, Physical>,
    compositor: CompositorState,
    pub(super) shell: XdgShellState,
    shm: ShmState,
    dmabuf: DmabufState,
    seats: SeatState<Self>,
    pub(super) seat: Seat<Self>,
    pub(super) keys: Keys,
    pub(super) touching: Touching,
    pub(super) outputs: Outputs,
    /// None if it can't start.
    pub(super) monitors: Option<Monitors>,
    /// Those of the app, if there is no desktop around it.
    pub(super) windows: Option<Windows>,
    pub(super) clients: DisplayHandle,
    events: LoopHandle<'static, Self>,
    /// None for programs that use the keymap of their window, as they should.
    pub(super) layouts: Option<Box<dyn Layouts>>,
    /// What only other compositors need. Xwayland would do things differently with it.
    pub(super) hosting: Option<Hosting>,
    // Dropping these would take them away from apps.
    _output_manager: OutputManagerState,
    _viewporter: ViewporterState,
}

impl Compositor {
    pub fn new(
        display: &DisplayHandle,
        events: LoopHandle<'static, Self>,
        streams: Streams,
        size: Size<i32, Physical>,
    ) -> Result<Self, Box<dyn Error>> {
        let mut dmabuf = DmabufState::new();
        if let Some(gpu) = streams.gpu.takes() {
            // Apps draw into GPU buffers and hand them over without a copy.
            let device = std::fs::metadata(&gpu.render_node)?.rdev();
            let feedback = DmabufFeedbackBuilder::new(device, gpu.formats);
            dmabuf.create_global_with_default_feedback::<Self>(display, &feedback.build()?);
            drm::offer(display, gpu.render_node);
        }

        let mut seats = SeatState::new();
        let mut seat = seats.new_wl_seat(display, "fae");
        seat.add_keyboard(Default::default(), 400, 30)?;
        seat.add_pointer();
        let mut compositor = Self {
            streams,
            cursor: None,
            gpu_buffers: 0,
            monitors: None,
            windows: None,
            committed: true,
            last_frame: Instant::now(),
            started: Instant::now(),
            size,
            compositor: CompositorState::new::<Self>(display),
            shell: XdgShellState::new::<Self>(display),
            shm: ShmState::new::<Self>(display, []),
            dmabuf,
            seats,
            seat,
            keys: Keys::default(),
            touching: Touching::new(display),
            outputs: Outputs::new(display, size)?,
            _output_manager: OutputManagerState::new_with_xdg_output::<Self>(display),
            hosting: None,
            layouts: None,
            clients: display.clone(),
            events,
            _viewporter: ViewporterState::new::<Self>(display),
        };
        compositor.add_pen(display);
        Ok(compositor)
    }

    /// Apps hand over pictures that the GPU still draws, with a fence that says when it is done. The one before
    /// stays until then.
    fn wait_until_drawn(&mut self, _: &DisplayHandle, surface: &WlSurface) {
        let picture = with_states(surface, |states| {
            let mut attributes = states.cached_state.get::<SurfaceAttributes>();
            match &attributes.pending().buffer {
                Some(BufferAssignment::NewBuffer(buffer)) => get_dmabuf(buffer).ok().cloned(),
                _ => None,
            }
        });
        // There is nothing to wait for if this fails.
        let Some(Ok((blocker, drawn))) = picture.map(|it| it.generate_blocker(Interest::READ))
        else {
            return;
        };
        let Some(client) = surface.client() else {
            return;
        };
        let waits = self.events.insert_source(drawn, move |(), _, compositor| {
            let clients = compositor.clients.clone();
            let state = client.get_data::<ClientState>();
            let state = &state.expect("every client is added with this state").0;
            state.blocker_cleared(compositor, &clients);
            Ok(())
        });
        if waits.is_ok() {
            add_blocker(surface, blocker);
        }
    }

    /// Does what is due, and returns how long to wait before calling this again if nothing
    /// happens until then.
    pub fn update(&mut self) -> Result<Duration, Box<dyn Error>> {
        self.type_text();
        self.touch_early();
        let wait = self.draw()?;
        Ok(if self.keys.is_done() && !self.touching.has_early() {
            wait
        } else {
            wait.min(self.streams.frame())
        })
    }

    fn draw(&mut self) -> Result<Duration, Box<dyn Error>> {
        let since_last = self.last_frame.elapsed();
        let frame = self.streams.frame();
        if since_last < frame {
            if self.streams.are_waiting() {
                let windows = self.windows();
                self.streams.send(&Source::Windows(&windows))?;
            }
            return Ok(frame - since_last);
        }
        self.outputs.set_rate(self.streams.viewers.screen_rate());
        if self.committed {
            self.committed = false;
            self.last_frame += frame;
            // Being a little late must not slow down all later frames.
            if self.last_frame.elapsed() > frame {
                self.last_frame = Instant::now();
            }
            // Apps draw their next frame when they get this.
            let time = self.time();
            for window in self.windows().iter().chain(&self.cursor) {
                send_frame_callbacks(window, time);
                self.has_shown(window);
            }
        }
        let windows = self.windows();
        self.streams.send(&Source::Windows(&windows))?;
        Ok(if self.streams.has_early() {
            frame
        } else {
            REST
        })
    }

    pub fn screenshot(&mut self, path: &Path) -> Result<(), Box<dyn Error>> {
        let windows = self.windows();
        let picture = Source::Windows(&windows);
        self.streams.gpu.screenshot(&picture, path)
    }

    pub fn has_picture(&self) -> bool {
        let has = |window: &WlSurface| {
            with_renderer_surface_state(window, |state| state.buffer().is_some())
        };
        self.windows()
            .iter()
            .any(|window| has(window) == Some(true))
    }

    fn windows(&self) -> Vec<WlSurface> {
        let windows = self.shell.toplevel_surfaces().iter();
        windows.map(|window| window.wl_surface().clone()).collect()
    }
}

impl Compositor {
    /// Changes the size of the desktop, and how it is divided into monitors.
    pub(super) fn ask_for_size(&mut self, wish: Wish) {
        match &self.monitors {
            Some(monitors) => monitors.set(wish),
            None => self.resize_xwayland(&wish),
        }
    }

    /// Asks Xwayland for another size. Version 21 follows the monitor's size and version 23
    /// the window's. The desktop has the new size when Xwayland hands over a picture that
    /// does, so one that can't change it does no harm.
    pub(super) fn resize_xwayland(&mut self, wish: &Wish) {
        let size = wish.size;
        let size = (i32::from(size.width), i32::from(size.height));
        self.outputs.show(size.into(), &wish.monitors);
        for window in self.shell.toplevel_surfaces() {
            window.with_pending_state(|state| state.size = Some(size.into()));
            window.send_configure();
        }
    }

    /// Takes over the size of the window that has just got a new picture.
    fn follow_size(&mut self, window: &WlSurface) -> Result<(), Box<dyn Error>> {
        // Parts of it can have any size.
        if !self.windows().contains(window) {
            return Ok(());
        }
        let picture = with_renderer_surface_state(window, |state| state.surface_size());
        let Some(picture) = picture.flatten() else {
            return Ok(());
        };
        let new = super::Size::nearest(picture.w as u32, picture.h as u32);
        let size = (i32::from(new.width), i32::from(new.height)).into();
        // A desktop can also start with a size that is too small to choose later.
        if size != self.size && (picture.w, picture.h) != (self.size.w, self.size.h) {
            self.streams.resize(new)?;
            self.size = size;
            if let Some(monitors) = &self.monitors {
                monitors.has_resized();
            }
        }
        Ok(())
    }

    /// Milliseconds since the desktop started, as apps expect to see the time.
    pub(super) fn time(&self) -> u32 {
        self.started.elapsed().as_millis() as u32
    }

    fn send_cursor(&self, cursor: Cursor) {
        let message = ToClient::Cursor(cursor).to_bytes();
        self.streams.viewers.send_cursor(message.into());
    }

    /// Reads the picture that an app has drawn for the cursor. Viewers draw it themselves,
    /// so that it follows their mouse without delay.
    fn read_cursor(&self, surface: &WlSurface) {
        let hotspot = with_states(surface, |states| {
            let attributes = states.data_map.get::<CursorImageSurfaceData>();
            attributes.map_or((0, 0).into(), |data| {
                data.lock()
                    .expect("nothing panics while holding it")
                    .hotspot
            })
        });
        let image = with_renderer_surface_state(surface, |state| {
            state.buffer().and_then(|buffer| read_image(buffer))
        });
        let Some((width, height, pixels)) = image.flatten() else {
            return;
        };
        self.send_cursor(Cursor {
            width,
            height,
            hotspot: (
                hotspot.x.clamp(0, width.into()) as u16,
                hotspot.y.clamp(0, height.into()) as u16,
            ),
            pixels: &pixels,
        });
    }
}

/// Copies the picture of a cursor, as RGBA.
fn read_image(buffer: &WlBuffer) -> Option<(u16, u16, Vec<u8>)> {
    let image = Image::in_shared_memory(buffer, |image| {
        if image.width > 512 || image.height > 512 {
            return None;
        }
        let mut pixels = vec![0; image.width as usize * image.height as usize * 4];
        image.copy(image.width, image.height, &mut pixels);
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        Some((image.width as u16, image.height as u16, pixels))
    });
    image.flatten()
}

fn send_frame_callbacks(window: &WlSurface, time: u32) {
    with_surface_tree_downward(
        window,
        (),
        |_, _, ()| TraversalAction::DoChildren(()),
        |_, states, ()| {
            let mut attributes = states.cached_state.get::<SurfaceAttributes>();
            for callback in attributes.current().frame_callbacks.drain(..) {
                callback.done(time);
            }
        },
        |_, _, ()| true,
    );
}

#[derive(Default)]
pub struct ClientState(CompositorClientState);

impl ClientData for ClientState {}

impl CompositorHandler for Compositor {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        let state = client.get_data::<ClientState>();
        &state.expect("every client is added with this state").0
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        add_pre_commit_hook(surface, Self::wait_until_drawn);
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        self.committed = true;
        if self.cursor.as_ref() == Some(surface) {
            self.read_cursor(surface);
        } else {
            self.streams.picture_changed();
            if let Err(reason) = self.follow_size(surface) {
                log!("Could not change the desktop's size: {reason}");
            }
        }
    }
}

impl XdgShellHandler for Compositor {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.shell
    }

    fn new_toplevel(&mut self, window: ToplevelSurface) {
        window.with_pending_state(|state| {
            state.size = Some((self.size.w, self.size.h).into());
            state.states.set(xdg_toplevel::State::Activated);
            state.states.set(xdg_toplevel::State::Fullscreen);
        });
        window.send_configure();
        if let Some(keyboard) = self.seat.get_keyboard() {
            let surface = window.wl_surface().clone();
            keyboard.set_focus(self, Some(surface), SERIAL_COUNTER.next_serial());
            self.warm_up();
        }
    }

    // Xwayland draws its own menus, so there are no Wayland popups.
    fn new_popup(&mut self, _: PopupSurface, _: PositionerState) {}
    fn grab(&mut self, _: PopupSurface, _: WlSeat, _: Serial) {}
    fn reposition_request(&mut self, _: PopupSurface, _: PositionerState, _: u32) {}
}

impl DmabufHandler for Compositor {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf
    }

    fn dmabuf_imported(&mut self, _: &DmabufGlobal, dmabuf: Dmabuf, notifier: ImportNotifier) {
        let gpu = self.streams.gpu.renderer();
        let gpu = gpu.expect("only those with a GPU offer this");
        match gpu.import_dmabuf(&dmabuf, None) {
            Ok(_) => {
                self.gpu_buffers += 1;
                // An error only means that the app has gone.
                let _ = notifier.successful::<Self>();
            }
            Err(reason) => {
                log!("The GPU refused a buffer: {reason}");
                notifier.failed();
            }
        }
    }
}

// Their cursors are the mouse's.
impl TabletSeatHandler for Compositor {}

impl SeatHandler for Compositor {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seats
    }

    fn focus_changed(&mut self, _: &Seat<Self>, _: Option<&WlSurface>) {}
    fn cursor_image(&mut self, _: &Seat<Self>, image: CursorImageStatus) {
        self.cursor = match image {
            CursorImageStatus::Surface(surface) => {
                self.read_cursor(&surface);
                Some(surface)
            }
            CursorImageStatus::Hidden => {
                self.send_cursor(Cursor {
                    width: 0,
                    height: 0,
                    hotspot: (0, 0),
                    pixels: &[],
                });
                None
            }
            // Xwayland always draws its own.
            CursorImageStatus::Named(_) => None,
        };
    }
}

impl ShmHandler for Compositor {
    fn shm_state(&self) -> &ShmState {
        &self.shm
    }
}

impl BufferHandler for Compositor {
    fn buffer_destroyed(&mut self, _: &WlBuffer) {}
}

impl OutputHandler for Compositor {}

delegate_compositor!(Compositor);
delegate_dmabuf!(Compositor);
delegate_output!(Compositor);
delegate_seat!(Compositor);
delegate_shm!(Compositor);
delegate_tablet_manager!(Compositor);
delegate_viewporter!(Compositor);
delegate_xdg_shell!(Compositor);
