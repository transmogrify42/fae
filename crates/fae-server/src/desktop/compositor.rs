//! The Wayland side: just enough for a full-screen Xwayland to run on.

use super::drm;
use super::gpu::{Gpu, Image};
use super::{
    encoding::Encoding,
    timing::Timing,
    typing::{Step, Typing},
    viewers::{Group, Viewers},
};
use fae_protocol::{Character, Cursor, ToClient};
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::input::{Axis, AxisSource, ButtonState, KeyState};
use smithay::backend::renderer::ImportDma;
use smithay::backend::renderer::utils::on_commit_buffer_handler;
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::input::keyboard::Layout;
use smithay::input::pointer::{
    AxisFrame, ButtonEvent, CursorImageStatus, CursorImageSurfaceData, MotionEvent,
};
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
    with_states, with_surface_tree_downward,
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
use std::collections::BTreeSet;
use std::error::Error;
use std::mem::discriminant;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::{Duration, Instant};

pub const FRAMES_PER_SECOND: u32 = 60;
const FRAME: Duration = Duration::from_nanos(1_000_000_000 / FRAMES_PER_SECOND as u64);

/// How long to wait when there is nothing to do.
const REST: Duration = Duration::from_millis(250);

/// The keys for Control, Shift, Alt and Super, as Linux numbers them.
const MODIFIERS: [u16; 8] = [29, 42, 54, 56, 97, 100, 125, 126];

/// What a viewer does.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Key {
        code: u16,
        down: bool,
    },
    Pointer {
        x: i32,
        y: i32,
    },
    Button {
        code: u16,
        down: bool,
    },
    Scroll {
        x: i32,
        y: i32,
    },
    Resize {
        width: u16,
        height: u16,
    },
    // The layout of their keyboard, as `fae_protocol::ToServer` describes it.
    Layout(String),
    Keymap(String),
    LayoutInKeymap(u8),
    Characters(Vec<Character>),
    /// To be typed.
    Text(String),
}

struct Stream {
    encoding: Encoding,
    /// Whether the picture has changed since the encoder last got it.
    changed: bool,
}

impl Stream {
    fn new(encoding: Encoding) -> Self {
        Self {
            encoding,
            changed: true,
        }
    }
}

pub struct Compositor {
    pub gpu: Gpu,
    pub viewers: Viewers,
    pub drawing: Timing,
    /// For most viewers.
    main: Stream,
    /// For those with a much worse connection, while there are any.
    slow: Option<Stream>,
    /// Where apps draw the mouse cursor, if they do.
    cursor: Option<WlSurface>,
    /// How many of the buffers that apps sent stayed on the GPU.
    pub gpu_buffers: u64,
    /// Whether an app has handed over something since the last frame.
    committed: bool,
    last_frame: Instant,
    started: Instant,
    size: Size<i32, Physical>,
    compositor: CompositorState,
    shell: XdgShellState,
    shm: ShmState,
    dmabuf: DmabufState,
    seats: SeatState<Self>,
    seat: Seat<Self>,
    /// What a viewer last said about their keyboard's layout.
    layout: Vec<Input>,
    /// The complete description of the layout, if it isn't the one from the start.
    keymap: Option<String>,
    /// Those of `MODIFIERS` that are down.
    modifiers: BTreeSet<u16>,
    typing: Typing,
    output: Output,
    // Dropping these would take them away from apps.
    _output_manager: OutputManagerState,
    _viewporter: ViewporterState,
}

impl Compositor {
    pub fn new(
        display: &DisplayHandle,
        gpu: Gpu,
        viewers: Viewers,
        encoding: Encoding,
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
        output.change_current_state(Some(mode(size)), Some(Transform::Normal), None, None);
        output.set_preferred(mode(size));
        output.create_global::<Self>(display);

        let mut dmabuf = DmabufState::new();
        if let Some(node) = &gpu.render_node {
            // Apps draw into GPU buffers and hand them over without a copy.
            let device = std::fs::metadata(node)?.rdev();
            let feedback = DmabufFeedbackBuilder::new(device, gpu.renderer.dmabuf_formats());
            dmabuf.create_global_with_default_feedback::<Self>(display, &feedback.build()?);
            drm::offer(display, node.clone());
        }

        let mut seats = SeatState::new();
        let mut seat = seats.new_wl_seat(display, "fae");
        seat.add_keyboard(Default::default(), 400, 30)?;
        seat.add_pointer();
        Ok(Self {
            gpu,
            viewers,
            drawing: Timing::default(),
            main: Stream::new(encoding),
            slow: None,
            cursor: None,
            gpu_buffers: 0,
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
            layout: Vec::new(),
            keymap: None,
            modifiers: BTreeSet::new(),
            typing: Typing::default(),
            output,
            _output_manager: OutputManagerState::new_with_xdg_output::<Self>(display),
            _viewporter: ViewporterState::new::<Self>(display),
        })
    }

    /// Does what is due, and returns how long to wait before calling this again if nothing
    /// happens until then.
    pub fn update(&mut self) -> Result<Duration, Box<dyn Error>> {
        self.type_text();
        let wait = self.draw()?;
        Ok(if self.typing.is_done() {
            wait
        } else {
            wait.min(FRAME)
        })
    }

    fn draw(&mut self) -> Result<Duration, Box<dyn Error>> {
        let since_last = self.last_frame.elapsed();
        if since_last < FRAME {
            return Ok(FRAME - since_last);
        }
        if self.committed {
            self.committed = false;
            self.last_frame += FRAME;
            // Being a little late must not slow down all later frames.
            if self.last_frame.elapsed() > FRAME {
                self.last_frame = Instant::now();
            }
            // Apps draw their next frame when they get this.
            let time = self.time();
            for window in self.windows().iter().chain(&self.cursor) {
                send_frame_callbacks(window, time);
            }
        }
        self.send_picture()?;
        Ok(REST)
    }

    /// Sends the desktop's picture to the encoders if it changed and someone can take it.
    fn send_picture(&mut self) -> Result<(), Box<dyn Error>> {
        let size = self.viewers.size();
        if !self.viewers.have_slow() {
            self.slow = None;
        } else if self.slow.is_none() {
            let rate = FRAMES_PER_SECOND as u16;
            let viewers = self.viewers.clone();
            let encoding = Encoding::start(size, rate, &mut self.gpu, viewers, Group::Slow)?;
            self.slow = Some(Stream::new(encoding));
        }
        let windows = self.windows();
        let streams = [
            (Group::Main, Some(&mut self.main)),
            (Group::Slow, self.slow.as_mut()),
        ];
        for (group, stream) in streams {
            let Some((stream, whole)) = stream.zip(self.viewers.whole_needed(group)) else {
                continue;
            };
            if stream.changed || whole || stream.encoding.is_broken() {
                let (gpu, timing) = (&mut self.gpu, &mut self.drawing);
                let taken = stream.encoding.offer(size, gpu, &windows, timing)?;
                stream.changed &= !taken;
            }
        }
        Ok(())
    }

    fn picture_changed(&mut self) {
        for stream in self.slow.iter_mut().chain([&mut self.main]) {
            stream.changed = true;
        }
    }

    pub fn screenshot(&mut self, path: &Path) -> Result<(), Box<dyn Error>> {
        let windows = self.windows();
        self.gpu.screenshot(&windows, path)
    }

    fn windows(&self) -> Vec<WlSurface> {
        let windows = self.shell.toplevel_surfaces().iter();
        windows.map(|window| window.wl_surface().clone()).collect()
    }
}

fn mode(size: Size<i32, Physical>) -> Mode {
    Mode {
        size,
        refresh: FRAMES_PER_SECOND as i32 * 1000,
    }
}

impl Compositor {
    /// Asks Xwayland for another size. Version 21 follows the monitor's size and version 23
    /// the window's. The desktop has the new size when Xwayland hands over a picture that
    /// does, so one that can't change it does no harm.
    fn ask_for_size(&mut self, size: super::Size) {
        let size = (i32::from(size.width), i32::from(size.height));
        self.output
            .change_current_state(Some(mode(size.into())), None, None, None);
        for window in self.shell.toplevel_surfaces() {
            window.with_pending_state(|state| state.size = Some(size.into()));
            window.send_configure();
        }
    }

    /// Takes over the size of the picture that Xwayland has just handed over.
    fn follow_size(&mut self, window: &WlSurface) -> Result<(), Box<dyn Error>> {
        let picture = with_renderer_surface_state(window, |state| state.buffer_size());
        let Some(picture) = picture.flatten() else {
            return Ok(());
        };
        let new = super::Size::nearest(picture.w as u32, picture.h as u32);
        let size = (i32::from(new.width), i32::from(new.height)).into();
        // A desktop can also start with a size that is too small to choose later.
        if size != self.size && (picture.w, picture.h) != (self.size.w, self.size.h) {
            self.gpu.resize(size)?;
            self.size = size;
            self.viewers.set_size(new);
        }
        Ok(())
    }

    /// Milliseconds since the desktop started, as apps expect to see the time.
    fn time(&self) -> u32 {
        self.started.elapsed().as_millis() as u32
    }

    /// Changes the keyboard layout to what a viewer has, given in one of four ways. Does
    /// nothing if they come back with the same one, because they may have chosen another in
    /// the desktop's own settings since.
    fn set_layout(&mut self, input: Input) {
        let same_kind = |old: &Input| discriminant(old) == discriminant(&input);
        if self.layout.contains(&input) {
            return;
        }
        let keyboard = self.seat.get_keyboard().expect("the seat has a keyboard");
        let learned = if let Input::Characters(characters) = &input {
            let new = super::keymap::with_characters(self.keymap(), characters);
            if new.is_none() {
                return;
            }
            new
        } else {
            None
        };
        let modifiers = self.let_go_of_modifiers();
        // The others keep what the keymap has for typing text.
        if matches!(input, Input::Layout(_) | Input::Keymap(_)) {
            self.typing.forget();
        }
        let load = |keymap| self.load_keymap(keymap);
        let is_known = match &input {
            Input::Layout(layout) => {
                // This computer may know the language but not one of the options after it.
                let language = layout.split('+').next().unwrap_or_default();
                let mut tries = [layout, language]
                    .into_iter()
                    .filter_map(super::keymap::with_layout);
                tries.any(load)
            }
            Input::Keymap(text) => super::keymap::checked(text).is_some_and(load),
            Input::LayoutInKeymap(number) => {
                let layout = Layout((*number).into());
                keyboard.with_xkb_state(self, |mut state| state.set_layout(layout));
                true
            }
            Input::Characters(_) => learned.is_some_and(load),
            _ => return,
        };
        if !is_known {
            log!("A viewer has a keyboard layout that doesn't work here");
        }
        self.press_all(modifiers);
        // Another keymap starts with its first layout.
        if matches!(input, Input::LayoutInKeymap(_)) {
            self.layout.retain(|old| !same_kind(old));
        } else {
            self.layout = vec![];
        }
        // With these it is no longer what someone else had before, and they can come again.
        if !matches!(input, Input::Characters(_)) {
            self.layout.push(input);
        }
    }

    /// The complete description of the current one.
    fn keymap(&self) -> String {
        let from_the_start = || super::keymap::with_layout("us").expect("it is a safe name");
        self.keymap.clone().unwrap_or_else(from_the_start)
    }

    fn load_keymap(&mut self, keymap: String) -> bool {
        let keyboard = self.seat.get_keyboard().expect("the seat has a keyboard");
        let is_right = keyboard.set_keymap_from_string(self, keymap.clone());
        is_right.map(|()| self.keymap = Some(keymap)).is_ok()
    }

    /// Returns those that were down, to press them again. Xwayland forgets them when it gets
    /// another keymap.
    fn let_go_of_modifiers(&mut self) -> BTreeSet<u16> {
        let modifiers = self.modifiers.clone();
        for &code in &modifiers {
            self.pass_on_key(code, false);
        }
        modifiers
    }

    fn press_all(&mut self, modifiers: BTreeSet<u16>) {
        for code in modifiers {
            self.pass_on_key(code, true);
        }
    }

    /// Types what waits, as far as that is possible now.
    fn type_text(&mut self) {
        if self.typing.is_done() {
            return;
        }
        let batch = self.typing.next(Instant::now());
        if !batch.lent.is_empty() {
            let modifiers = self.let_go_of_modifiers();
            let keymap = super::keymap::with_text(self.keymap(), &batch.lent);
            let is_ready = keymap.is_some_and(|keymap| self.load_keymap(keymap));
            self.press_all(modifiers);
            if !is_ready {
                log!("The keyboard layout can't be changed to type text");
                self.typing.forget();
            }
        }
        for step in batch.steps {
            match step {
                Step::Press { code, down } => self.press_key(code, down),
                Step::Write(code) => {
                    // With Control down, for example, it would mean something else.
                    let modifiers = self.let_go_of_modifiers();
                    self.pass_on_key(code, true);
                    self.pass_on_key(code, false);
                    self.press_all(modifiers);
                }
            }
        }
    }

    fn press_key(&mut self, code: u16, down: bool) {
        if MODIFIERS.contains(&code) {
            if down {
                self.modifiers.insert(code);
            } else {
                self.modifiers.remove(&code);
            }
        }
        self.pass_on_key(code, down);
    }

    fn pass_on_key(&mut self, code: u16, down: bool) {
        let state = if down {
            KeyState::Pressed
        } else {
            KeyState::Released
        };
        let keyboard = self.seat.get_keyboard().expect("the seat has a keyboard");
        let (serial, time) = (SERIAL_COUNTER.next_serial(), self.time());
        // Xwayland works out the modifiers itself, with the layout that the desktop has
        // chosen. This compositor doesn't know that layout, so its own idea of them would for
        // example turn AltGr into Alt.
        let modifiers_changed = false;
        let code = (u32::from(code) + 8).into();
        keyboard.input_forward(self, code, state, serial, time, modifiers_changed);
    }

    pub fn handle(&mut self, input: Input) {
        let (serial, time) = (SERIAL_COUNTER.next_serial(), self.time());
        let pointer = self.seat.get_pointer().expect("the seat has a pointer");
        let is_key = matches!(input, Input::Key { .. });
        match input {
            // X11 numbers keys from 8 to 255.
            Input::Key { code, down } if code <= 247 => {
                if self.typing.is_done() {
                    self.press_key(code, down);
                } else {
                    self.typing.press(code, down);
                }
            }
            Input::Key { .. } => {}
            Input::Text(text) => {
                self.typing.write(&text);
                self.type_text();
            }
            Input::Layout(_)
            | Input::Keymap(_)
            | Input::LayoutInKeymap(_)
            | Input::Characters(_) => {
                self.set_layout(input);
            }
            Input::Resize { width, height } => {
                self.ask_for_size(super::Size::nearest(width.into(), height.into()));
            }
            Input::Pointer { x, y } => {
                let window = self.shell.toplevel_surfaces().first();
                let focus = window.map(|w| (w.wl_surface().clone(), (0.0, 0.0).into()));
                let location = (
                    f64::from(x.clamp(0, self.size.w - 1)),
                    f64::from(y.clamp(0, self.size.h - 1)),
                );
                let event = MotionEvent {
                    location: location.into(),
                    serial,
                    time,
                };
                pointer.motion(self, focus, &event);
            }
            Input::Button { code, down } => {
                let event = ButtonEvent {
                    serial,
                    time,
                    button: code.into(),
                    state: if down {
                        ButtonState::Pressed
                    } else {
                        ButtonState::Released
                    },
                };
                pointer.button(self, &event);
            }
            Input::Scroll { x, y } => {
                let mut frame = AxisFrame::new(time).source(AxisSource::Wheel);
                for (axis, amount) in [(Axis::Horizontal, x), (Axis::Vertical, y)] {
                    if amount != 0 {
                        // One step of a wheel moves things by 15 pixels.
                        let pixels = f64::from(amount) / 120.0 * 15.0;
                        frame = frame.v120(axis, amount).value(axis, pixels);
                    }
                }
                pointer.axis(self, frame);
            }
        }
        if !is_key {
            pointer.frame(self);
        }
    }

    fn send_cursor(&self, cursor: Cursor) {
        let message = ToClient::Cursor(cursor).to_bytes();
        self.viewers.send_cursor(message.into());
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
        pixels.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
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

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        self.committed = true;
        if self.cursor.as_ref() == Some(surface) {
            self.read_cursor(surface);
        } else {
            self.picture_changed();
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
                log!("The GPU refused a buffer: {reason}");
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
delegate_viewporter!(Compositor);
delegate_xdg_shell!(Compositor);
