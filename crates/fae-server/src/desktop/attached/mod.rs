//! The desktop that someone has open on a Mac or a Windows computer. Fae joins it as an app like
//! all others, so it needs no rights that the person doesn't have. There are no others: these
//! systems have only one desktop for each person, and don't let apps make more.

mod canvas;
mod clipboard;
mod repeating;
mod speakers;
mod translating;

pub use canvas::Canvas;
pub use clipboard::{Clipboard, Copying};
pub use speakers::record_speakers;

use super::connections::Controllers;
use super::encoders::{Connection, Encoder, Pixels, X264};
use super::input::{Input, OneFinger};
use super::listening::Listening;
use super::mark::Mark;
use super::policies::Action;
use super::records::{self, Claim, Record};
use super::screen::{Screen, Started};
use super::streams::Streams;
use super::system::{InFront, This};
use super::viewers::Viewers;
use super::{Drawing, Options, Size};
use fae_protocol::{Cursor, Gamepad, Monitor, Mouse3d, ToClient};
use repeating::Repeating;
use std::error::Error;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SendError, Sender, channel};
use std::time::{Duration, Instant};
use translating::Theirs;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// How long to wait when there is nothing to do.
const REST: Duration = Duration::from_millis(250);

/// A computer with a desktop that is open.
pub trait Computer: Sized {
    /// What it calls itself.
    const NAME: &str;

    /// Fails if Fae may not see it or use it.
    fn open() -> Result<Self>;

    /// Wakes the desktop when there is something new to see, if the computer can tell.
    fn watch(&mut self, wake: Wake) -> Result<()>;

    /// Where its monitors are, from the top left of all of them. In pixels.
    fn monitors(&mut self) -> Vec<Monitor>;

    /// Brings the picture up to date. Returns whether anything is new.
    fn look(&mut self, canvas: &mut Canvas) -> Result<bool>;

    /// The mouse's cursor, if it is another one than the last time.
    fn cursor(&mut self) -> Option<Image>;

    /// The key that types this, by Linux's number, and what else it takes: one for Shift, two for
    /// AltGr, or three for both.
    fn key_for(&mut self, character: char) -> Option<(u16, u8)>;

    /// Down again while it is down means that it repeats.
    fn press(&mut self, code: u16, down: bool) -> Result<()>;

    /// Types this, whatever the keyboard has.
    fn write(&mut self, text: &str) -> Result<()>;

    fn move_to(&mut self, x: i32, y: i32) -> Result<()>;

    /// Linux's number for one of the mouse's buttons.
    fn click(&mut self, button: u16, down: bool) -> Result<()>;

    /// By 120ths of a step of a wheel, to the right and down.
    fn scroll(&mut self, x: i32, y: i32) -> Result<()>;
}

/// Red, green, blue and alpha.
#[derive(Default)]
pub struct Image {
    pub width: u16,
    pub height: u16,
    pub hotspot: (u16, u16),
    pub pixels: Vec<u8>,
}

/// These systems have no virtual desktops, and Fae never stops the programs of an open one.
pub struct Frozen;

impl Frozen {
    pub fn new(_display: u32) -> std::io::Result<Self> {
        Err(std::io::ErrorKind::Unsupported.into())
    }

    pub fn count(&self) -> usize {
        0
    }
}

pub fn bury() {}

enum Heard {
    Wake,
    Input(Input),
}

/// Wakes the desktop, because someone may be able to take a picture now.
#[derive(Clone)]
pub struct Wake(Sender<Heard>);

impl Wake {
    pub fn ping(&self) {
        // This only fails when the desktop ends.
        let _ = self.0.send(Heard::Wake);
    }
}

/// Passes on what people do.
#[derive(Clone)]
pub struct Inputs(Sender<Heard>);

impl Inputs {
    pub fn send(&self, input: Input) -> std::result::Result<(), SendError<()>> {
        self.0.send(Heard::Input(input)).map_err(|_| SendError(()))
    }
}

pub struct Events {
    wake: Wake,
    heard: Receiver<Heard>,
}

/// Makes what wakes a screen, what people do there, and what the screen gets of both.
pub fn events() -> Result<(Wake, Inputs, Events)> {
    let (send, heard) = channel();
    let wake = Wake(send.clone());
    let events = Events {
        wake: wake.clone(),
        heard,
    };
    Ok((wake, Inputs(send), events))
}

/// Where a picture of the desktop comes from.
pub enum Source<'a> {
    /// As large as the desktop, without gaps between the rows. Each pixel is blue, green, red and
    /// an unused byte.
    Memory(&'a [u8]),
}

/// A picture on the GPU. There are none yet: so far, the CPU encodes the video on these systems.
pub enum OnGpu {}

/// Makes the encoders.
pub struct Gpu {
    pub name: String,
    pub on_cpu_because: Option<String>,
    size: Size,
}

impl Gpu {
    fn new(size: Size) -> Self {
        Self {
            name: "CPU".into(),
            on_cpu_because: None,
            size,
        }
    }

    pub fn resize(&mut self, size: Size) -> Result<()> {
        self.size = size;
        Ok(())
    }

    pub fn encoder(
        &mut self,
        frames_per_second: u16,
    ) -> std::result::Result<(Pixels, Encoder), String> {
        self.encoder_on_cpu(frames_per_second, Connection::Usual)
    }

    pub fn encoder_on_cpu(
        &self,
        frames_per_second: u16,
        connection: Connection,
    ) -> std::result::Result<(Pixels, Encoder), String> {
        let (pixels, data) = X264::new(self.size, frames_per_second, connection)?;
        Ok((
            pixels,
            Encoder::new(self.size, frames_per_second, data, connection)?,
        ))
    }

    pub fn give_up_encoding(&mut self, _: String) {}

    /// Puts the picture where its encoder needs it, with this watermark.
    pub fn picture(
        &mut self,
        &Source::Memory(memory): &Source,
        mark: Option<&Arc<Mark>>,
        pixels: &mut Pixels,
    ) -> Result<()> {
        match pixels {
            Pixels::InMemory(picture) => {
                let pixels = picture.replace();
                pixels.copy_from_slice(memory);
                if let Some(mark) = mark {
                    mark.draw(pixels, self.size);
                }
            }
            Pixels::OnGpu(never) => match *never {},
        }
        Ok(())
    }
}

/// Programs that run already can't be told about gamepads.
#[derive(Clone)]
pub struct Gamepads;

impl Gamepads {
    pub fn set(&self, _: u64, _: u8, _: Gamepad) {}
    pub fn remove(&self, _: u64, _: Option<u8>) {}
}

/// The same for 3D mice.
#[derive(Clone)]
pub struct Mice;

impl Mice {
    pub fn set(&self, _: u64, _: Mouse3d) {}
    pub fn let_go(&self, _: u64) {}
}

/// This person has only one desktop here.
pub fn own_display() -> Option<u32> {
    None
}

/// Whether this can be done at all. Apps on these systems only see cameras and other devices that a
/// driver has made, and that takes an administrator.
pub fn can(action: Action) -> bool {
    use Action::{ConnectDevice, Film, Identify, Print, Speak};
    !matches!(action, ConnectDevice | Film | Identify | Print | Speak)
}

/// There is only the computer's own screen, which is 0.
pub fn choose_display(wanted: Option<u32>) -> Result<(u32, Record, Vec<Claim>)> {
    if wanted.is_some_and(|display| display != 0) {
        return Err(format!(
            "On {}, Fae shares the desktop that is open, which is :0. It can't start others",
            This::NAME
        )
        .into());
    }
    let (record, claim) = records::take(0)?;
    Ok((0, record, vec![claim]))
}

pub struct Open {
    computer: This,
    monitors: Vec<Monitor>,
}

impl Open {
    pub fn find(_: u32, _: &Record) -> Result<Option<Self>> {
        let mut computer = This::open()?;
        let monitors = computer.monitors();
        Ok(Some(Self { computer, monitors }))
    }

    pub fn size(&self) -> Size {
        size_of(&self.monitors)
    }
}

fn size_of(monitors: &[Monitor]) -> Size {
    let (width, height) = Monitor::whole(monitors);
    Size::nearest(width.into(), height.into())
}

pub fn start(
    open: Option<Open>,
    _: &Options,
    _: u32,
    _: &Record,
    viewers: &Viewers,
    events: Events,
) -> Result<Started> {
    let open = open.ok_or("There is no desktop open")?;
    let size = open.size();
    let mut computer = open.computer;
    computer.watch(events.wake)?;
    viewers.never_resize();
    viewers.set_monitors(open.monitors.clone());
    let sound = Listening::start(viewers.clone());
    if let Err(reason) = &sound {
        log!("There is no sound: {reason}");
    }
    let now = Instant::now();
    Ok(Started {
        screen: Box::new(Attached {
            streams: Streams::start(Gpu::new(size), viewers.clone())?,
            computer,
            monitors: open.monitors,
            canvas: Canvas::new(size),
            is_blank: true,
            heard: events.heard,
            finger: OneFinger::default(),
            theirs: Theirs::default(),
            repeating: Repeating::default(),
            last_frame: now,
            looked: now,
            problem: None,
            has_ended: false,
            _sound: sound.ok(),
        }),
        program: This::NAME.into(),
        clipboard: Clipboard::start(viewers.clone())?,
        in_front: InFront,
        controllers: Controllers {
            gamepads: Gamepads,
            mice: Mice,
        },
        hides_monitor: false,
    })
}

struct Attached {
    streams: Streams,
    computer: This,
    monitors: Vec<Monitor>,
    canvas: Canvas,
    /// Nobody has seen this one, so it is new even if the desktop is black.
    is_blank: bool,
    heard: Receiver<Heard>,
    finger: OneFinger,
    theirs: Theirs,
    repeating: Repeating,
    last_frame: Instant,
    /// When it last looked for what rarely changes.
    looked: Instant,
    /// Why there is no picture. It is only worth saying once.
    problem: Option<String>,
    has_ended: bool,
    _sound: Option<Listening>,
}

impl Attached {
    fn handle(&mut self, heard: Heard) {
        let Heard::Input(input) = heard else { return };
        if let Err(reason) = self.pass_on(input) {
            log!("Can't pass on what someone did: {reason}");
        }
    }

    fn pass_on(&mut self, input: Input) -> Result<()> {
        let computer = &mut self.computer;
        match input {
            Input::Key { code, down } => {
                self.repeating.press(code, down, Instant::now());
                self.theirs.press(code, down, computer)
            }
            Input::Text(text) => computer.write(&text),
            Input::Paste { .. } => {
                let holds = if cfg!(target_os = "macos") { 125 } else { 29 };
                for (code, down) in [(holds, true), (47, true), (47, false), (holds, false)] {
                    self.theirs.press(code, down, computer)?;
                }
                Ok(())
            }
            Input::Pointer { x, y } => {
                let size = self.canvas.size();
                let inside = |place: i32, size: u16| place.clamp(0, i32::from(size) - 1);
                computer.move_to(inside(x, size.width), inside(y, size.height))
            }
            Input::Button { code, down } => computer.click(code, down),
            Input::Scroll { x, y } => computer.scroll(x, y),
            Input::Touch(touch) => {
                for step in self.finger.as_mouse(touch) {
                    self.pass_on(step)?;
                }
                Ok(())
            }
            Input::Characters(characters) => {
                self.theirs.learn(&characters);
                Ok(())
            }
            // The keyboard and the monitors belong to whoever sits there.
            Input::Layout(_)
            | Input::Keymap(_)
            | Input::LayoutInKeymap(_)
            | Input::Resize { .. }
            | Input::Arrange(_)
            | Input::CloseApp => Ok(()),
        }
    }

    /// Looks for what rarely changes.
    fn look_around(&mut self) -> Result<()> {
        self.looked = Instant::now();
        let monitors = self.computer.monitors();
        // There are none for a moment while they change.
        if monitors != self.monitors && !monitors.is_empty() {
            let size = size_of(&monitors);
            if size != self.canvas.size() {
                self.canvas = Canvas::new(size);
                self.is_blank = true;
                self.streams.resize(size)?;
            }
            self.streams.viewers.set_monitors(monitors.clone());
            self.monitors = monitors;
        }
        Ok(())
    }

    fn draw(&mut self) -> Result<()> {
        if let Some(image) = self.computer.cursor() {
            let message = ToClient::Cursor(Cursor {
                width: image.width,
                height: image.height,
                hotspot: image.hotspot,
                pixels: &image.pixels,
            });
            self.streams.viewers.send_cursor(message.to_bytes().into());
        }
        if self.streams.are_wanted() && self.last_frame.elapsed() >= self.streams.frame() {
            self.last_frame = Instant::now();
            match self.computer.look(&mut self.canvas) {
                Ok(is_new) => {
                    self.problem = None;
                    if is_new | std::mem::take(&mut self.is_blank) {
                        self.streams.drawing.add(self.last_frame.elapsed());
                        self.streams.picture_changed();
                    }
                }
                Err(reason) => {
                    let reason = Some(reason.to_string());
                    if self.problem != reason {
                        log!(
                            "Can't see the desktop: {}",
                            reason.as_deref().unwrap_or_default()
                        );
                        self.problem = reason;
                    }
                }
            }
        }
        self.streams.send(&Source::Memory(self.canvas.pixels()))
    }
}

impl Screen for Attached {
    fn streams(&mut self) -> &mut Streams {
        &mut self.streams
    }

    fn step(&mut self) -> Result<()> {
        let wait = if self.problem.is_none() && self.streams.are_wanted() {
            let frame = self.streams.frame();
            frame.saturating_sub(self.last_frame.elapsed())
        } else {
            REST
        };
        let next = self.repeating.wait(Instant::now()).unwrap_or(wait);
        match self.heard.recv_timeout(wait.min(next)) {
            Ok(heard) => {
                self.handle(heard);
                while let Ok(heard) = self.heard.try_recv() {
                    self.handle(heard);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => self.has_ended = true,
        }
        if let Some(code) = self.repeating.due(Instant::now())
            && let Err(reason) = self.theirs.press(code, true, &mut self.computer)
        {
            log!("Can't repeat a key: {reason}");
        }
        if self.looked.elapsed() >= REST {
            self.look_around()?;
        }
        self.draw()
    }

    fn has_ended(&mut self) -> bool {
        self.has_ended
    }

    fn drawing(&self) -> Drawing {
        // Fae doesn't know what its apps do.
        Drawing::OnCpu
    }

    fn screenshot(&mut self, path: &Path) -> Result<()> {
        // Nobody may have needed the latest picture.
        self.computer.look(&mut self.canvas)?;
        self.canvas.save(path)
    }
}
