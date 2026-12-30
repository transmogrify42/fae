//! Shows a Wayland desktop that gives out a picture of each of its monitors, and passes on to it what
//! people do with the mouse and with fingers.

use super::Size;
use super::gpu::{Source, Takes};
use super::input::{Input, Touch};
use super::pipewire::{Stream, Wanted};
use super::sharing::{Picture, Session, Spot};
use super::streams::Streams;
use calloop::generic::Generic;
use calloop::{Interest, LoopHandle, Mode, PostAction, RegistrationToken};
use fae_protocol::{Cursor, ToClient};
use std::collections::BTreeMap;
use std::error::Error;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// How long to wait when there is nothing to do.
pub const REST: Duration = Duration::from_millis(250);

/// The desktop goes on drawing for Fae this long after someone has last needed that.
const LAST_LOOK: Duration = Duration::from_secs(2);

/// How far one step of a wheel is.
const STEP: i32 = 120;

const LEFT: u16 = 0x110;

/// How long programs may take to notice that the desktop has a touch screen now.
const NEW_TOUCH_SCREEN: Duration = Duration::from_millis(100);

/// The pictures of all monitors, for as long as the desktop allows it.
pub struct Cast<S: Session + ?Sized> {
    pub session: Box<S>,
    pub monitors: Vec<Monitor>,
    /// Where the desktop has the fingers that touch it.
    fingers: BTreeMap<u32, u32>,
    pen_is_down: bool,
    has_touch_screen: bool,
    /// What the first fingers did, and when to pass it on.
    early: Option<(Instant, Vec<Touch>)>,
}

pub struct Monitor {
    pub stream: Stream,
    wake: RegistrationToken,
    /// As the desktop counts.
    pub place: (i32, i32),
    pub size: Option<(i32, i32)>,
    /// How large its picture is. Nothing until that is known.
    pixels: (u32, u32),
    /// Where that is in the whole picture.
    at: (u32, u32),
}

impl Monitor {
    /// `handle` belongs to the loop that has to look at the picture when it changes. `takes` says which
    /// ones Fae's GPU can use where they are.
    pub fn open<T>(
        picture: Picture,
        wanted: Option<Wanted>,
        takes: Option<Takes>,
        handle: &LoopHandle<'static, T>,
    ) -> Result<Self> {
        let mut stream = Stream::open(picture.socket, picture.node, wanted, takes)?;
        stream.can_pause = picture.can_pause;
        // `Cast::hear` takes in what it says.
        let socket = stream.socket().try_clone_to_owned()?;
        let source = Generic::new(socket, Interest::READ, Mode::Level);
        let wake = handle
            .insert_source(source, |_, _, _| Ok(PostAction::Continue))
            .map_err(|reason| reason.to_string())?;
        Ok(Self {
            stream,
            wake,
            place: picture.place,
            size: picture.size,
            pixels: (0, 0),
            at: (0, 0),
        })
    }

    pub fn close<T>(self, handle: &LoopHandle<'static, T>) {
        handle.remove(self.wake);
    }

    /// How many pixels it has for each unit that the desktop counts.
    fn scale(&self) -> f64 {
        match self.size {
            Some((width, _)) if width > 0 => f64::from(self.pixels.0) / f64::from(width),
            _ => 1.0,
        }
    }
}

impl<S: Session + ?Sized> Cast<S> {
    pub fn new(session: Box<S>, monitors: Vec<Monitor>) -> Self {
        Self {
            session,
            monitors,
            fingers: BTreeMap::new(),
            pen_is_down: false,
            has_touch_screen: false,
            early: None,
        }
    }

    pub fn close<T>(self, handle: &LoopHandle<'static, T>) {
        for monitor in self.monitors {
            monitor.close(handle);
        }
    }

    /// Takes over where the desktop has them, and how large, as it counts.
    pub fn place(&mut self, places: impl Iterator<Item = ((i32, i32), (i32, i32))>) {
        for (monitor, (place, size)) in self.monitors.iter_mut().zip(places) {
            monitor.place = place;
            monitor.size = Some(size);
            // `arrange` finds all of it out again.
            monitor.pixels = (0, 0);
        }
    }

    fn hear(&mut self, is_active: bool) -> std::result::Result<(), String> {
        self.monitors.iter_mut().try_for_each(|monitor| {
            monitor.stream.set_active(is_active);
            monitor.stream.hear()
        })?;
        if self.session.has_ended() {
            return Err("the desktop has closed the session".into());
        }
        Ok(())
    }

    fn spot(&self, x: f64, y: f64) -> Option<Spot> {
        self.monitors
            .iter()
            .enumerate()
            .find_map(|(picture, monitor)| {
                let (x, y) = (x - f64::from(monitor.at.0), y - f64::from(monitor.at.1));
                let is_on = |at: f64, size: u32| (0.0..f64::from(size)).contains(&at);
                let is_there = is_on(x, monitor.pixels.0) && is_on(y, monitor.pixels.1);
                let scale = monitor.scale();
                is_there.then_some(Spot {
                    picture,
                    pixels: (x, y),
                    units: (x / scale, y / scale),
                })
            })
    }

    /// Finds a place for each monitor once all pictures' sizes are known. Returns how large the
    /// whole picture is if anything has changed.
    fn arrange(&mut self) -> Option<(u32, u32)> {
        let new = |monitor: &Monitor| monitor.stream.size();
        let is_ready = self.monitors.iter().all(|monitor| new(monitor).0 > 0);
        let has_changed = self
            .monitors
            .iter()
            .any(|monitor| new(monitor) != monitor.pixels);
        if !is_ready || !has_changed {
            return None;
        }
        for monitor in &mut self.monitors {
            monitor.pixels = monitor.stream.size();
        }
        // The sharpest one decides how far apart they are, so that none covers another.
        let scale = self.monitors.iter().map(Monitor::scale).fold(1.0, f64::max);
        let left = self.monitors.iter().map(|monitor| monitor.place.0).min()?;
        let top = self.monitors.iter().map(|monitor| monitor.place.1).min()?;
        let mut whole = (0, 0);
        for monitor in &mut self.monitors {
            let at = |place: i32| (f64::from(place) * scale).round() as u32;
            monitor.at = (at(monitor.place.0 - left), at(monitor.place.1 - top));
            whole.0 = whole.0.max(monitor.at.0 + monitor.pixels.0);
            whole.1 = whole.1.max(monitor.at.1 + monitor.pixels.1);
        }
        Some(whole)
    }

    /// Passes on what someone does with the mouse, a finger or a pen. Does nothing with other input.
    pub fn handle(&mut self, input: Input) -> Result<()> {
        let session = &self.session;
        match input {
            Input::Pointer { x, y } => {
                if let Some(spot) = self.spot(x.into(), y.into()) {
                    session.move_to(spot)?;
                }
            }
            Input::Button { code, down } => session.press_button(code, down)?,
            Input::Scroll { x, y } if x % STEP == 0 && y % STEP == 0 => {
                for (is_across, amount) in [(true, x), (false, y)] {
                    if amount != 0 {
                        session.turn_wheel(is_across, amount / STEP)?;
                    }
                }
            }
            Input::Scroll { x, y } => {
                let steps = |amount: i32| f64::from(amount) / f64::from(STEP);
                session.scroll(steps(x), steps(y))?;
            }
            Input::Touch(touch) => {
                if !self.has_touch_screen && matches!(touch, Touch::Finger(..)) {
                    self.has_touch_screen = true;
                    // It isn't there from the start, because websites change with one.
                    if let Some(corner) = self.corner()
                        && session.make_touch_screen(corner)?
                    {
                        self.early = Some((Instant::now() + NEW_TOUCH_SCREEN, Vec::new()));
                    }
                }
                match &mut self.early {
                    Some((_, touches)) => touches.push(touch),
                    None => self.touch(touch)?,
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The last pixel of the first monitor.
    fn corner(&self) -> Option<Spot> {
        let monitor = self.monitors.first()?;
        let at = |place: u32, size: u32| Some(f64::from(place + size.checked_sub(1)?));
        let (x, y) = (
            at(monitor.at.0, monitor.pixels.0),
            at(monitor.at.1, monitor.pixels.1),
        );
        self.spot(x?, y?)
    }

    /// Passes on what the first fingers did once programs know the touch screen. Returns how long that
    /// still takes.
    fn catch_up(&mut self) -> Result<Duration> {
        let Some((due, _)) = &self.early else {
            return Ok(REST);
        };
        let left = due.saturating_duration_since(Instant::now());
        if left.is_zero() {
            for touch in self.early.take().into_iter().flat_map(|(_, all)| all) {
                self.touch(touch)?;
            }
            return Ok(REST);
        }
        Ok(left)
    }

    fn touch(&mut self, touch: Touch) -> Result<()> {
        let session = &self.session;
        let spot = |x: i32, y: i32| self.spot(f64::from(x) / 256.0, f64::from(y) / 256.0);
        match touch {
            Touch::Finger(finger, Some((x, y))) => {
                let Some(spot) = spot(x, y) else {
                    return Ok(());
                };
                if let Some(known) = self.fingers.get(&finger) {
                    return Ok(session.move_finger(*known, spot)?);
                }
                let is_free = |number: &u32| !self.fingers.values().any(|taken| taken == number);
                let number = (0..).find(is_free).expect("nobody has that many");
                self.fingers.insert(finger, number);
                Ok(session.put_finger(number, spot)?)
            }
            Touch::Finger(finger, None) => match self.fingers.remove(&finger) {
                Some(number) => Ok(session.lift_finger(number)?),
                None => Ok(()),
            },
            // Desktops take no pens from others, so it is the mouse.
            Touch::Stylus(pen) => {
                if let Some(spot) = pen.as_ref().and_then(|pen| spot(pen.x, pen.y)) {
                    session.move_to(spot)?;
                }
                let is_down = pen.is_some_and(|pen| pen.is_down);
                if is_down != self.pen_is_down {
                    self.pen_is_down = is_down;
                    session.press_button(LEFT, is_down)?;
                }
                Ok(())
            }
        }
    }
}

/// Puts the pictures of all monitors together, and gives them to the encoders.
pub struct Canvas {
    pub streams: Streams,
    /// Empty while the pictures stay on the GPU.
    picture: Vec<u8>,
    /// The desktop's pictures stay on the GPU.
    is_on_gpu: bool,
    last_frame: Instant,
    last_wanted: Instant,
}

impl Canvas {
    pub fn new(streams: Streams) -> Self {
        let now = Instant::now();
        let mut canvas = Self {
            streams,
            picture: Vec::new(),
            is_on_gpu: false,
            last_frame: now,
            last_wanted: now,
        };
        canvas.go_black();
        canvas
    }

    /// Shows nothing, because the last picture is out of date.
    pub fn go_black(&mut self) {
        let size = self.streams.viewers.size();
        let pixels = usize::from(size.width) * usize::from(size.height);
        self.picture = vec![0; if self.is_on_gpu { 0 } else { pixels * 4 }];
        self.streams.gpu.clear();
        self.streams.picture_changed();
    }

    /// Takes over what the desktop has drawn, and returns how long to wait for the next time. Fails
    /// if the desktop gives out no pictures any more.
    pub fn draw<S: Session + ?Sized>(&mut self, cast: &mut Cast<S>) -> Result<Duration> {
        let wait = cast.catch_up()?;
        Ok(self.draw_monitors(cast)?.min(wait))
    }

    fn draw_monitors<S: Session + ?Sized>(&mut self, cast: &mut Cast<S>) -> Result<Duration> {
        let is_wanted = self.streams.are_wanted();
        if is_wanted {
            self.last_wanted = Instant::now();
        }
        cast.hear(self.last_wanted.elapsed() < LAST_LOOK)?;
        if let Some((width, height)) = cast.arrange() {
            let size = Size::nearest(width, height);
            if size != self.streams.viewers.size() {
                self.streams.resize(size)?;
            }
            self.go_black();
            self.tell_monitors(&cast.monitors);
        }
        let monitors = &mut cast.monitors;
        let is_on_gpu = monitors.iter().all(|monitor| monitor.stream.is_on_gpu());
        if self.is_on_gpu != is_on_gpu {
            self.is_on_gpu = is_on_gpu;
            self.go_black();
        }
        let cursors = monitors.iter_mut();
        for cursor in cursors.filter_map(|monitor| monitor.stream.new_cursor()) {
            let message = ToClient::Cursor(Cursor {
                width: cursor.width,
                height: cursor.height,
                hotspot: cursor.hotspot,
                pixels: &cursor.pixels,
            });
            self.streams.viewers.send_cursor(message.to_bytes().into());
        }
        // The last one is still needed when someone comes back.
        let is_wanted = is_wanted || self.last_wanted.elapsed() > LAST_LOOK / 2;
        if !is_wanted || !monitors.iter().any(|monitor| monitor.stream.has_picture()) {
            return Ok(REST);
        }
        let frame = self.streams.frame();
        if self.last_frame.elapsed() < frame {
            return Ok(frame.saturating_sub(self.last_frame.elapsed()));
        }
        self.last_frame = Instant::now();
        let row = usize::from(self.streams.viewers.size().width) * 4;
        if is_on_gpu {
            self.take_from_gpu(monitors);
        } else {
            for monitor in monitors {
                monitor.stream.read(&mut self.picture, row, monitor.at);
            }
        }
        self.streams.picture_changed();
        self.streams.drawing.add(self.last_frame.elapsed());
        Ok(frame)
    }

    /// Takes pictures over where they are. If that fails, the next ones come through the main memory.
    fn take_from_gpu(&mut self, monitors: &mut [Monitor]) {
        let gpu = &mut self.streams.gpu;
        let mut take = |monitor: &mut Monitor| -> Result<()> {
            if let Some(picture) = monitor.stream.picture_on_gpu()? {
                gpu.put(&picture, (monitor.at.0 as i32, monitor.at.1 as i32))?;
            }
            Ok(())
        };
        let mut problem = None;
        for monitor in &mut *monitors {
            if let Err(reason) = take(monitor) {
                problem = Some(reason);
            }
            monitor.stream.give_back();
        }
        if let Some(reason) = problem {
            log!("The desktop's picture can't stay on the GPU: {reason}");
            for monitor in monitors {
                monitor.stream.leave_gpu();
            }
        }
    }

    /// Gives the picture to those who can take it.
    pub fn send(&mut self) -> Result<()> {
        let picture = source(self.is_on_gpu, &self.picture);
        self.streams.send(&picture)
    }

    pub fn screenshot(&mut self, path: &std::path::Path) -> Result<()> {
        let picture = source(self.is_on_gpu, &self.picture);
        self.streams.gpu.screenshot(&picture, path)
    }

    fn tell_monitors(&self, monitors: &[Monitor]) {
        let side = |pixels: u32| u16::try_from(pixels).unwrap_or(u16::MAX);
        let monitors = monitors.iter().map(|monitor| fae_protocol::Monitor {
            x: side(monitor.at.0),
            y: side(monitor.at.1),
            width: side(monitor.pixels.0),
            height: side(monitor.pixels.1),
        });
        self.streams.viewers.set_monitors(monitors.collect());
    }
}

fn source(is_on_gpu: bool, picture: &[u8]) -> Source<'_> {
    if is_on_gpu {
        Source::Together
    } else {
        Source::Memory(picture)
    }
}
