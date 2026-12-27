//! A desktop that someone has open already, such as the one on the computer's own monitor. Fae
//! joins it as an app like all others: it looks at what the X server shows, and asks it to press
//! keys. So it needs no rights that the person doesn't have.

use super::Events;
use super::away::Away;
use super::clipboard::Clipboard;
use super::connections::Controllers;
use super::gamepads::Gamepads;
use super::gpu::{Gpu, Source};
use super::in_front;
use super::input::{Input, OneFinger};
use super::keyboard::paste_keys;
use super::keymap;
use super::listening::Listening;
use super::mouse3d::Mice;
use super::records::Record;
use super::screen::{Screen, Started};
use super::streams::Streams;
use super::translating::{Here, KEYS, Meaning, StandIns, Theirs};
use super::typing::{Step, Typing};
use super::viewers::Viewers;
use super::x_display::XDisplay;
use super::{Drawing, Options, Size};
use calloop::generic::Generic;
use calloop::{EventLoop, Interest, Mode, PostAction};
use fae_protocol::{Cursor, Monitor, ToClient};
use rustix::mm::{MapFlags, ProtFlags, mmap, munmap};
use smithay::input::keyboard::xkb::Keysym;
use std::collections::BTreeSet;
use std::error::Error;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::ptr::{NonNull, null_mut};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::damage::{self, ConnectionExt as _, ReportLevel};
use x11rb::protocol::randr::{ConnectionExt as _, NotifyMask};
use x11rb::protocol::shm::{self, ConnectionExt as _};
use x11rb::protocol::xfixes::{self, ConnectionExt as _, CursorNotifyMask};
use x11rb::protocol::xproto::{
    BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ChangeWindowAttributesAux, ConnectionExt, EventMask,
    ImageFormat, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT, Window,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::{CURRENT_TIME, NONE};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// How long to wait when there is nothing to do.
const REST: Duration = Duration::from_millis(250);

/// X11's numbers for the mouse's buttons.
const LEFT: u8 = 1;
/// Wheels are buttons too: right and left, down and up.
const WHEEL: [[u8; 2]; 2] = [[7, 6], [5, 4]];
/// How far one step of a wheel is.
const STEP: i32 = 120;

/// The way in.
pub struct Open {
    display: XDisplay,
    connection: RustConnection,
}

pub struct OpenScreen {
    streams: Streams,
    connection: RustConnection,
    root: Window,
    /// How large the X server's picture is. Fae leaves out what a video can't have.
    whole: (u16, u16),
    memory: Shared,
    /// The same picture for the encoders.
    picture: Vec<u8>,
    damage: damage::Damage,
    /// Where the damage is.
    region: xfixes::Region,
    is_damaged: bool,
    last_frame: Instant,
    typing: Typing,
    theirs: Theirs,
    /// None if it has changed.
    here: Option<Here>,
    stand_ins: StandIns,
    /// Keys that type something else for a while, and are given back.
    lent: BTreeSet<u8>,
    /// What is left of the last steps of the wheels.
    scrolled: [i32; 2],
    finger: OneFinger,
    has_ended: bool,
}

impl OpenScreen {
    pub fn find(display: XDisplay, connection: RustConnection) -> Open {
        Open {
            display,
            connection,
        }
    }

    pub fn size(open: &Open) -> Size {
        let screen = &open.connection.setup().roots[0];
        Size::nearest(
            screen.width_in_pixels.into(),
            screen.height_in_pixels.into(),
        )
    }

    pub fn start(
        open: Open,
        options: &Options,
        record: &Record,
        viewers: &Viewers,
        events: Events,
    ) -> Result<Started> {
        let size = Self::size(&open);
        let size = (size.width.into(), size.height.into()).into();
        let gpu = Gpu::open(options.gpu.as_deref(), size)?;
        let screen = Self::new(open.connection, gpu, viewers.clone())?;
        viewers.never_resize();
        let sound = Listening::start(viewers.clone());
        if let Err(reason) = &sound {
            log!("There is no sound: {reason}");
        }
        let waits = EventLoop::try_new()?;
        screen.listen(&waits, events)?;
        Ok(Started {
            screen: Box::new(Joined {
                away: (!options.keeps_monitor).then(|| Away::new(open.display.number())),
                _sound: sound.ok(),
                events: waits,
                screen,
            }),
            program: open.display.desktop(),
            in_front: in_front::Windows::in_front(open.display.clone()),
            clipboard: Clipboard::start(
                open.display.clone(),
                viewers.clone(),
                in_front::Windows::in_front(open.display),
            )?,
            // Programs that run already can't be told about these.
            controllers: Controllers {
                gamepads: Gamepads::new(&record.folder),
                mice: Mice::new(),
            },
            hides_monitor: !options.keeps_monitor,
        })
    }

    fn new(connection: RustConnection, gpu: Gpu, viewers: Viewers) -> Result<Self> {
        let screen = &connection.setup().roots[0];
        let (root, depth) = (screen.root, screen.root_depth);
        let whole = (screen.width_in_pixels, screen.height_in_pixels);
        let formats = &mut connection.setup().pixmap_formats.iter();
        let bits = formats.find(|format| format.depth == depth);
        if !bits.is_some_and(|format| format.bits_per_pixel == 32) || depth != 24 {
            return Err(format!("It has {depth} bits for each color. Fae needs 24").into());
        }
        connection.xfixes_query_version(5, 0)?.reply()?;
        connection.damage_query_version(1, 1)?.reply()?;
        connection.xtest_get_version(2, 2)?.reply()?;
        let shared = connection.shm_query_version()?.reply()?;
        if (shared.major_version, shared.minor_version) < (1, 2) {
            return Err("Its X server is too old".into());
        }
        connection.xfixes_select_cursor_input(root, CursorNotifyMask::DISPLAY_CURSOR)?;
        let changes = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
        connection.change_window_attributes(root, &changes)?;
        connection.randr_select_input(root, NotifyMask::SCREEN_CHANGE)?;
        let damage = connection.generate_id()?;
        connection.damage_create(damage, root, ReportLevel::NON_EMPTY)?;
        let region = connection.generate_id()?;
        connection.xfixes_create_region(region, &[])?;
        let memory = Shared::new(&connection, whole)?;
        let mut screen = Self {
            streams: Streams::start(gpu, viewers)?,
            root,
            whole,
            memory,
            picture: Vec::new(),
            damage,
            region,
            is_damaged: false,
            last_frame: Instant::now(),
            typing: Typing::default(),
            theirs: Theirs::default(),
            here: None,
            stand_ins: StandIns::new(),
            lent: BTreeSet::new(),
            scrolled: [0; 2],
            finger: OneFinger::default(),
            has_ended: false,
            connection,
        };
        screen.look(0, whole.1)?;
        screen.read_cursor()?;
        screen.find_monitors()?;
        Ok(screen)
    }

    /// Lets the event loop wake up when the X server says something.
    fn listen(&self, events: &EventLoop<'static, Self>, on: Events) -> Result<()> {
        let Events { woken, inputs } = on;
        let handle = events.handle();
        handle
            .insert_source(woken, |(), &mut (), _| {})
            .map_err(|reason| reason.to_string())?;
        handle
            .insert_source(inputs, |event, _, screen| {
                if let calloop::channel::Event::Msg(input) = event
                    && let Err(reason) = screen.handle(input)
                {
                    log!("Can't pass on what someone did: {reason}");
                }
            })
            .map_err(|reason| reason.to_string())?;
        let socket: OwnedFd = rustix::io::fcntl_dupfd_cloexec(self.connection.stream(), 0)?;
        handle.insert_source(
            Generic::new(socket, Interest::READ, Mode::Level),
            |_, _, screen| {
                screen.hear()?;
                Ok(PostAction::Continue)
            },
        )?;
        Ok(())
    }

    /// Takes in what the X server has said.
    fn hear(&mut self) -> std::io::Result<()> {
        loop {
            let event = match self.connection.poll_for_event() {
                Ok(Some(event)) => event,
                Ok(None) => return Ok(()),
                Err(_) => {
                    self.has_ended = true;
                    return Ok(());
                }
            };
            match event {
                Event::DamageNotify(_) => self.is_damaged = true,
                Event::XfixesCursorNotify(_) => {
                    if let Err(reason) = self.read_cursor() {
                        log!("Can't read the cursor: {reason}");
                    }
                }
                Event::ConfigureNotify(now) if now.window == self.root => {
                    if let Err(reason) = self.resize((now.width, now.height)) {
                        log!("Could not change the desktop's size: {reason}");
                    }
                }
                Event::RandrScreenChangeNotify(_) => {
                    if let Err(reason) = self.find_monitors() {
                        log!("Can't find out where the monitors are: {reason}");
                    }
                }
                Event::MappingNotify(_) => self.here = None,
                Event::Error(reason) => log!("The X server refused something: {reason:?}"),
                _ => {}
            }
        }
    }

    fn find_monitors(&self) -> Result<()> {
        let there = self.connection.randr_get_monitors(self.root, true)?;
        // Old X servers can't say.
        let there = there.reply().map_or(Vec::new(), |there| there.monitors);
        let monitors = there.iter().map(|monitor| Monitor {
            x: u16::try_from(monitor.x).unwrap_or(0),
            y: u16::try_from(monitor.y).unwrap_or(0),
            width: monitor.width,
            height: monitor.height,
        });
        self.streams.viewers.set_monitors(monitors.collect());
        Ok(())
    }

    fn resize(&mut self, whole: (u16, u16)) -> Result<()> {
        if whole != self.whole {
            self.connection.shm_detach(self.memory.segment)?;
            self.memory = Shared::new(&self.connection, whole)?;
            self.whole = whole;
            let size = Size::nearest(whole.0.into(), whole.1.into());
            self.streams.resize(size)?;
            self.look(0, whole.1)?;
        }
        Ok(())
    }

    fn draw(&mut self) -> Result<Duration> {
        let is_wanted = self.is_damaged && self.streams.are_wanted();
        let frame = self.streams.frame();
        if is_wanted && self.last_frame.elapsed() >= frame {
            self.last_frame = Instant::now();
            self.is_damaged = false;
            self.connection
                .damage_subtract(self.damage, NONE, self.region)?;
            let changed = self.connection.xfixes_fetch_region(self.region)?.reply()?;
            let bottom = changed
                .extents
                .y
                .saturating_add_unsigned(changed.extents.height);
            let rows = |y: i16| u16::try_from(y).unwrap_or(0).min(self.whole.1);
            self.look(rows(changed.extents.y), rows(bottom))?;
            self.streams.drawing.add(self.last_frame.elapsed());
        }
        self.streams.send(&Source::Memory(&self.picture))?;
        // Answers can have brought news along.
        self.hear()?;
        Ok(if self.is_damaged && self.streams.are_wanted() {
            frame.saturating_sub(self.last_frame.elapsed())
        } else if self.streams.has_early() {
            frame
        } else {
            REST
        })
    }

    /// Copies these rows of what the X server shows.
    fn look(&mut self, top: u16, bottom: u16) -> Result<()> {
        if top >= bottom {
            return Ok(());
        }
        let row = usize::from(self.whole.0) * 4;
        let start = usize::from(top) * row;
        let all_colors = !0;
        let (across, format) = (self.whole.0, ImageFormat::Z_PIXMAP.into());
        let (rows, segment) = (bottom - top, self.memory.segment);
        self.connection
            .shm_get_image(
                self.root,
                0,
                top as i16,
                across,
                rows,
                all_colors,
                format,
                segment,
                start as u32,
            )?
            .reply()?;
        let size = Size::nearest(self.whole.0.into(), self.whole.1.into());
        let (width, height) = (usize::from(size.width) * 4, usize::from(size.height));
        self.picture.resize(width * height, 0);
        let copied = width.min(row);
        let lines = self.picture.chunks_exact_mut(width).enumerate();
        for (y, line) in lines.take(bottom.into()).skip(top.into()) {
            self.memory.copy(y * row, &mut line[..copied]);
        }
        self.streams.picture_changed();
        Ok(())
    }

    /// Does what is due, and returns how long to wait for the next time.
    fn update(&mut self) -> Result<Duration> {
        self.hear()?;
        self.type_text()?;
        let wait = self.draw()?;
        self.connection.flush()?;
        Ok(if self.typing.is_done() {
            wait
        } else {
            wait.min(self.streams.frame())
        })
    }

    fn read_cursor(&self) -> Result<()> {
        let cursor = self.connection.xfixes_get_cursor_image()?.reply()?;
        let pixels = cursor.cursor_image.iter().flat_map(|pixel| {
            let [blue, green, red, alpha] = pixel.to_le_bytes();
            [red, green, blue, alpha]
        });
        let message = ToClient::Cursor(Cursor {
            width: cursor.width,
            height: cursor.height,
            hotspot: (cursor.xhot, cursor.yhot),
            pixels: &pixels.collect::<Vec<_>>(),
        });
        self.streams.viewers.send_cursor(message.to_bytes().into());
        Ok(())
    }

    fn handle(&mut self, input: Input) -> Result<()> {
        match input {
            Input::Key { code, down } => {
                if self.typing.is_done() {
                    self.press_key(code, down)?;
                } else {
                    self.typing.press(code, down);
                }
            }
            Input::Text(text) => self.typing.write(&text),
            Input::Paste { in_terminal } => {
                let (first, last) = (
                    self.connection.setup().min_keycode,
                    self.connection.setup().max_keycode,
                );
                let keys = self
                    .connection
                    .get_keyboard_mapping(first, last - first + 1)?;
                let keys = keys.reply()?;
                let mut keys = keys.keysyms.chunks(keys.keysyms_per_keycode.into());
                let v = keys.position(|key| key.first() == Some(&u32::from('v')));
                let v = v.and_then(|at| (u16::from(first) + at as u16).checked_sub(KEYS));
                let (holds, key) = paste_keys(in_terminal, || v);
                for (code, down) in [(holds, true), (key, true), (key, false), (holds, false)] {
                    self.pass_on_key(code, down)?;
                }
            }
            Input::Pointer { x, y } => self.move_to(x, y)?,
            Input::Button { code, down } => {
                if let Some(button) = button(code) {
                    self.press(button, down)?;
                }
            }
            Input::Scroll { x, y } => self.scroll([x, y])?,
            // Apps can't make fingers in X11.
            Input::Touch(touch) => {
                for step in self.finger.as_mouse(touch) {
                    self.handle(step)?;
                }
            }
            Input::Layout(_)
            | Input::Keymap(_)
            | Input::LayoutInKeymap(_)
            | Input::Characters(_) => self.theirs.learn(&input),
            // The monitor belongs to whoever sits there.
            Input::Resize { .. } | Input::Arrange(_) | Input::CloseApp => {}
        }
        self.type_text()?;
        Ok(self.connection.flush()?)
    }

    fn pretend(&self, kind: u8, detail: u8, (x, y): (i16, i16)) -> Result<()> {
        let device = 0;
        self.connection
            .xtest_fake_input(kind, detail, CURRENT_TIME, self.root, x, y, device)?;
        Ok(())
    }

    /// Presses the key that means the same here as this one does to whoever types.
    fn press_key(&mut self, code: u16, down: bool) -> Result<()> {
        if self.here.is_none() {
            let setup = self.connection.setup();
            let (first, last) = (setup.min_keycode, setup.max_keycode);
            let keys = self
                .connection
                .get_keyboard_mapping(first, last - first + 1)?;
            let keys = keys.reply()?;
            self.here = Some(Here {
                first,
                symbols_per_key: keys.keysyms_per_keycode,
                symbols: keys.keysyms,
            });
        }
        let here = self.here.as_ref().expect("it was just looked up");
        let held = self.connection.query_pointer(self.root)?.reply()?.mask;
        let meaning = self.theirs.press(code, down, here, held);
        if !down {
            return match (self.stand_ins.remove(&code), meaning) {
                (Some(other), _) => self.pass_on_key(other, false),
                (None, Meaning::Nothing) => Ok(()),
                (None, _) => self.pass_on_key(code, false),
            };
        }
        match meaning {
            Meaning::Nothing => Ok(()),
            Meaning::Same => self.pass_on_key(code, true),
            Meaning::Types(character) => {
                let Some((other, lent)) = self.typing.borrow(character, Instant::now()) else {
                    // Nobody has this many fingers.
                    return Ok(());
                };
                self.lend_all(&lent)?;
                self.stand_ins.insert(code, other);
                self.pass_on_key(other, true)
            }
        }
    }

    fn pass_on_key(&self, code: u16, down: bool) -> Result<()> {
        let kind = if down {
            KEY_PRESS_EVENT
        } else {
            KEY_RELEASE_EVENT
        };
        match u8::try_from(code + KEYS) {
            Ok(code) => self.pretend(kind, code, (0, 0)),
            Err(_) => Ok(()),
        }
    }

    fn press(&self, button: u8, down: bool) -> Result<()> {
        let kind = if down {
            BUTTON_PRESS_EVENT
        } else {
            BUTTON_RELEASE_EVENT
        };
        self.pretend(kind, button, (0, 0))
    }

    fn move_to(&self, x: i32, y: i32) -> Result<()> {
        let inside = |place: i32, size: u16| place.clamp(0, i32::from(size) - 1) as i16;
        let place = (inside(x, self.whole.0), inside(y, self.whole.1));
        self.pretend(MOTION_NOTIFY_EVENT, 0, place)
    }

    fn scroll(&mut self, amounts: [i32; 2]) -> Result<()> {
        for (way, amount) in amounts.into_iter().enumerate() {
            let left = self.scrolled[way] + amount;
            self.scrolled[way] = left % STEP;
            let [forward, back] = WHEEL[way];
            let button = if left > 0 { forward } else { back };
            for _ in 0..(left / STEP).abs() {
                self.press(button, true)?;
                self.press(button, false)?;
            }
        }
        Ok(())
    }

    /// Types what waits, as far as that is possible now.
    fn type_text(&mut self) -> Result<()> {
        if self.typing.is_done() {
            return Ok(());
        }
        let batch = self.typing.next(Instant::now());
        self.lend_all(&batch.lent)?;
        for step in batch.steps {
            match step {
                Step::Press { code, down } => self.press_key(code, down)?,
                Step::Write(code) => {
                    self.pass_on_key(code, true)?;
                    self.pass_on_key(code, false)?;
                }
            }
        }
        Ok(self.connection.flush()?)
    }

    fn lend_all(&mut self, keys: &[(u16, char)]) -> Result<()> {
        for &(code, character) in keys {
            let symbol = keymap::symbol(character.into()).map_or(NONE, Keysym::raw);
            let code = (code + KEYS) as u8;
            self.lend(code, symbol)?;
            self.lent.insert(code);
        }
        Ok(())
    }

    /// Lets a key type this, whether Shift is down or not.
    fn lend(&self, code: u8, symbol: u32) -> Result<()> {
        self.connection
            .change_keyboard_mapping(1, code, 2, &[symbol, symbol])?;
        Ok(())
    }
}

/// X11's number for one of the mouse's buttons.
fn button(code: u16) -> Option<u8> {
    Some(match code {
        0x110 => LEFT,
        0x112 => 2,
        0x111 => 3,
        0x113 => 8,
        0x114 => 9,
        _ => return None,
    })
}

/// Together with what wakes it.
struct Joined {
    /// None if the monitor stays on.
    away: Option<Away>,
    _sound: Option<Listening>,
    events: EventLoop<'static, OpenScreen>,
    screen: OpenScreen,
}

impl Screen for Joined {
    fn streams(&mut self) -> &mut Streams {
        &mut self.screen.streams
    }

    fn step(&mut self) -> Result<()> {
        let screen = &mut self.screen;
        if let Some(away) = &mut self.away {
            away.update(screen.streams.viewers.has_owner_elsewhere());
        }
        let wait = screen.update().unwrap_or_else(|reason| {
            log!("Could not take a picture: {reason}");
            Duration::from_millis(100)
        });
        Ok(self.events.dispatch(wait, screen)?)
    }

    fn has_ended(&mut self) -> bool {
        self.screen.has_ended
    }

    fn drawing(&self) -> Drawing {
        // Fae doesn't know what its apps do.
        Drawing::OnCpu
    }

    fn screenshot(&mut self, path: &Path) -> Result<()> {
        // Nobody may have needed the latest picture.
        self.screen.look(0, self.screen.whole.1)?;
        let picture = Source::Memory(&self.screen.picture);
        self.screen.streams.gpu.screenshot(&picture, path)
    }
}

impl Drop for OpenScreen {
    fn drop(&mut self) {
        for &code in &self.lent {
            // The X server may have gone first.
            let _ = self.lend(code, NONE);
        }
        let _ = self.connection.flush();
    }
}

/// Memory that the X server writes its picture to.
struct Shared {
    segment: shm::Seg,
    start: NonNull<u8>,
    size: usize,
}

impl Shared {
    fn new(connection: &RustConnection, (width, height): (u16, u16)) -> Result<Self> {
        let size = usize::from(width) * usize::from(height) * 4;
        let segment = connection.generate_id()?;
        let made = connection.shm_create_segment(segment, size as u32, false)?;
        let file = made.reply()?.shm_fd;
        let (read, shared) = (ProtFlags::READ, MapFlags::SHARED);
        // SAFETY: this is new memory. Only `copy` reads it, and never through a reference.
        let start = unsafe { mmap(null_mut(), size, read, shared, &file, 0) }?;
        Ok(Self {
            segment,
            start: NonNull::new(start.cast()).ok_or("the memory has no address")?,
            size,
        })
    }

    fn copy(&self, from: usize, to: &mut [u8]) {
        assert!(from + to.len() <= self.size);
        // SAFETY: this is inside the memory. The X server may write to it at the same time.
        unsafe {
            std::ptr::copy_nonoverlapping(self.start.as_ptr().add(from), to.as_mut_ptr(), to.len())
        };
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: nothing else has this address.
        let _ = unsafe { munmap(self.start.as_ptr().cast(), self.size) };
    }
}
