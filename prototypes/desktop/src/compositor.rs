//! The Wayland side: just enough for a full-screen Xwayland to run on.

use crate::gpu::Gpu;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::utils::on_commit_buffer_handler;
use smithay::backend::renderer::{ImportDma, ImportEgl};
use smithay::input::pointer::CursorImageStatus;
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::backend::ClientData;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, DisplayHandle};
use smithay::utils::{Physical, SERIAL_COUNTER, Serial, Size, Transform};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    CompositorClientState, CompositorHandler, CompositorState, SurfaceAttributes, TraversalAction,
    with_surface_tree_downward,
};
use smithay::wayland::dmabuf::{
    DmabufFeedbackBuilder, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier,
};
use smithay::wayland::output::{OutputHandler, OutputManagerState};
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
};
use smithay::wayland::shm::{ShmHandler, ShmState};
use smithay::wayland::viewporter::ViewporterState;
use smithay::{
    delegate_compositor, delegate_dmabuf, delegate_output, delegate_seat, delegate_shm,
    delegate_viewporter, delegate_xdg_shell,
};
use std::error::Error;
use std::os::unix::fs::MetadataExt;
use std::time::Instant;

pub const FRAMES_PER_SECOND: u32 = 60;

pub struct Compositor {
    pub gpu: Gpu,
    /// Frames drawn so far. A still desktop draws none.
    pub frames: u64,
    /// How many of the buffers that apps sent stayed on the GPU.
    pub gpu_buffers: u64,
    changed: bool,
    started: Instant,
    size: Size<i32, Physical>,
    compositor: CompositorState,
    shell: XdgShellState,
    shm: ShmState,
    dmabuf: DmabufState,
    seats: SeatState<Self>,
    seat: Seat<Self>,
    // Dropping these would take them away from apps.
    _output: Output,
    _output_manager: OutputManagerState,
    _viewporter: ViewporterState,
}

impl Compositor {
    pub fn new(
        display: &DisplayHandle,
        mut gpu: Gpu,
        size: Size<i32, Physical>,
    ) -> Result<Self, Box<dyn Error>> {
        let output = Output::new(
            "FAE-1".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::None,
                make: "Fae".into(),
                model: "Virtual display".into(),
            },
        );
        let mode = Mode {
            size,
            refresh: FRAMES_PER_SECOND as i32 * 1000,
        };
        output.change_current_state(Some(mode), Some(Transform::Normal), None, None);
        output.set_preferred(mode);
        output.create_global::<Self>(display);

        let mut dmabuf = DmabufState::new();
        if let Some(node) = &gpu.render_node {
            // Apps draw into GPU buffers and hand them over without a copy.
            let device = std::fs::metadata(node)?.rdev();
            let feedback = DmabufFeedbackBuilder::new(device, gpu.renderer.dmabuf_formats());
            dmabuf.create_global_with_default_feedback::<Self>(display, &feedback.build()?);
            // Older Xwaylands, such as the one in RHEL 8, only know Mesa's own protocol.
            // Drivers without it are fine, because newer Xwaylands don't need it.
            if let Err(reason) = gpu.renderer.bind_wl_display(display) {
                eprintln!("No wl_drm support: {reason}");
            }
        }

        let mut seats = SeatState::new();
        let mut seat = seats.new_wl_seat(display, "fae");
        seat.add_keyboard(Default::default(), 400, 30)?;
        seat.add_pointer();
        Ok(Self {
            gpu,
            frames: 0,
            gpu_buffers: 0,
            changed: true,
            started: Instant::now(),
            size,
            compositor: CompositorState::new::<Self>(display),
            shell: XdgShellState::new::<Self>(display),
            shm: ShmState::new::<Self>(display, []),
            dmabuf,
            seats,
            seat,
            _output: output,
            _output_manager: OutputManagerState::new_with_xdg_output::<Self>(display),
            _viewporter: ViewporterState::new::<Self>(display),
        })
    }

    /// Draws a frame if anything changed, and lets apps draw their next one.
    pub fn tick(&mut self) -> Result<(), Box<dyn Error>> {
        let windows: Vec<WlSurface> = self
            .shell
            .toplevel_surfaces()
            .iter()
            .map(|window| window.wl_surface().clone())
            .collect();
        if std::mem::take(&mut self.changed) {
            self.gpu.draw(&windows)?;
            self.frames += 1;
        }
        let time = self.started.elapsed().as_millis() as u32;
        for window in &windows {
            send_frame_callbacks(window, time);
        }
        Ok(())
    }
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

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        self.changed = true;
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
        match self.gpu.renderer.import_dmabuf(&dmabuf, None) {
            Ok(_) => {
                self.gpu_buffers += 1;
                // An error only means that the app has gone.
                let _ = notifier.successful::<Self>();
            }
            Err(reason) => {
                eprintln!("The GPU refused a buffer: {reason}");
                notifier.failed();
            }
        }
    }
}

impl SeatHandler for Compositor {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seats
    }

    fn focus_changed(&mut self, _: &Seat<Self>, _: Option<&WlSurface>) {}
    fn cursor_image(&mut self, _: &Seat<Self>, _: CursorImageStatus) {}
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
delegate_viewporter!(Compositor);
delegate_xdg_shell!(Compositor);
