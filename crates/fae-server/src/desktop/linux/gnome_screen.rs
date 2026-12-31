//! A desktop of its own that runs GNOME on Wayland. GNOME can't run in a window of another
//! compositor any more, so it draws by itself, without a monitor. Fae gives it monitors, takes their
//! pictures and passes on what people do.

use super::casting::{Canvas, Cast, Monitor, REST};
use super::gnome::{Gnome, Shared};
use super::gnome_desktop::GnomeDesktop;
use super::gpu::Gpu;
use super::in_front::Look;
use super::input::Input;
use super::keyboard::{Keys, UNKNOWN};
use super::kinds::Kinds;
use super::meanings::Meanings;
use super::monitors::Wish;
use super::pipewire::Wanted;
use super::records::Record;
use super::screen::{Screen, Started};
use super::sessions::Session;
use super::sharing::Session as _;
use super::streams::Streams;
use super::viewers::Viewers;
use super::{Clipboard, Drawing, Events, Options};
use crate::desktop::recordings::Front;
use calloop::EventLoop;
use calloop::channel::Event;
use calloop::ping::make_ping;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use zbus::blocking::Proxy;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// How long GNOME gets to show its first picture before people can connect anyway.
const START: Duration = Duration::from_secs(20);

/// The fields stop in this order.
pub struct GnomeScreen {
    screen: Inner,
    events: EventLoop<'static, Inner>,
    desktop: GnomeDesktop,
    draws_on_gpu: bool,
}

struct Inner {
    canvas: Canvas,
    cast: Cast<Shared>,
    typist: Typist,
    wish: Wish,
    size: Kept,
    /// What GNOME was given for that, and in which mode. It can't do everything at every size.
    given: (String, f64),
    /// What each monitor was last asked to be.
    asked: Vec<Wanted>,
    /// The numbers of the monitors, in the order in which GNOME made them.
    made: Vec<usize>,
    /// Whether they are where they should be.
    is_arranged: bool,
    /// GNOME has changed one, or someone has in its settings.
    have_changed: Arc<AtomicBool>,
    events: calloop::LoopHandle<'static, Self>,
}

/// How GNOME gets keys.
enum Typist {
    /// With the keyboard layout of whoever types.
    Keys(Box<Keys>),
    /// Before version 50, it keeps its own.
    Meanings(Meanings),
}

impl GnomeScreen {
    pub fn start(
        session: &Session,
        options: &Options,
        display: u32,
        record: &Record,
        viewers: &Viewers,
        Events { woken, inputs }: Events,
    ) -> Result<Started> {
        let events: EventLoop<Inner> = EventLoop::try_new()?;
        events.handle().insert_source(woken, |(), &mut (), _| {})?;
        let (wake, changes) = make_ping()?;
        events
            .handle()
            .insert_source(changes, |(), &mut (), _| {})?;
        events
            .handle()
            .insert_source(inputs, |event, _, screen| {
                if let Event::Msg(input) = event
                    && let Err(reason) = screen.handle(input)
                {
                    log!("Can't pass on what someone did: {reason}");
                }
            })
            .map_err(|reason| reason.to_string())?;
        let size = (options.size.width.into(), options.size.height.into()).into();
        let (desktop, controllers) =
            GnomeDesktop::start(session, display, record, viewers, wake.clone())?;
        let node = desktop.gpu();
        if let (Some(wanted), Some(node)) = (&options.gpu, &node)
            && wanted != node
        {
            return Err(other_gpu(node).into());
        }
        // Both have to use the same one, or the picture couldn't stay there.
        let gpu = Gpu::open(node.as_deref().or(options.gpu.as_deref()), size)?;
        let pipewire = desktop.own.folder.path().join("pipewire-0");
        let gnome = Gnome::new(desktop.connection.clone(), pipewire);
        let have_changed = Arc::new(AtomicBool::new(false));
        let changed = Arc::clone(&have_changed);
        let on_change = wake.clone();
        gnome.watch_monitors(move || {
            changed.store(true, Ordering::Relaxed);
            on_change.ping();
        })?;
        let shared = gnome.open_empty(wake, desktop.version >= 42)?;
        // GNOME has no keyboard and no mouse before they are used, and programs miss what comes first.
        for down in [true, false] {
            shared.press_key(UNKNOWN, down)?;
        }
        // Not by scrolling: GNOME 44 and 45 crash if the mouse hasn't moved before.
        shared.stir_mouse()?;
        let typist = if shared.takes_keymaps() {
            Typist::Keys(Box::default())
        } else {
            Typist::Meanings(Meanings::default())
        };
        let screen = Inner {
            canvas: Canvas::new(Streams::start(gpu, viewers.clone())?),
            cast: Cast::new(Box::new(shared), Vec::new()),
            typist,
            wish: Wish {
                size: options.size,
                monitors: Vec::new(),
            },
            size: Kept::read(record.folder.join("scale")),
            given: (String::new(), 1.0),
            asked: Vec::new(),
            made: Vec::new(),
            is_arranged: false,
            have_changed,
            events: events.handle(),
        };
        let mut screen = Self {
            screen,
            events,
            desktop,
            draws_on_gpu: node.is_some(),
        };
        screen.wait_for_picture()?;
        let way_in = screen.desktop.x_display()?;
        let in_front = InFront::new(&screen.desktop.connection)?;
        Ok(Started {
            in_front: Box::new(in_front.clone()),
            // GNOME shares it with its X server.
            clipboard: Clipboard::start(way_in, viewers.clone(), Box::new(in_front))?,
            screen: Box::new(screen),
            program: session.name.clone(),
            controllers,
            hides_monitor: false,
        })
    }

    fn wait_for_picture(&mut self) -> Result<()> {
        let started = Instant::now();
        while started.elapsed() < START {
            if self.has_ended() {
                return Err("GNOME stopped at its start. The desktop's log may say why".into());
            }
            self.step()?;
            let mut monitors = self.screen.cast.monitors.iter();
            if monitors.any(|monitor| monitor.stream.size().0 > 0) {
                return Ok(());
            }
        }
        log!("GNOME shows nothing yet");
        Ok(())
    }
}

impl Screen for GnomeScreen {
    fn streams(&mut self) -> &mut Streams {
        &mut self.screen.canvas.streams
    }

    fn step(&mut self) -> Result<()> {
        let wait = self.screen.update().unwrap_or_else(|reason| {
            log!("Could not take a picture: {reason}");
            Duration::from_millis(100)
        });
        Ok(self.events.dispatch(wait, &mut self.screen)?)
    }

    fn has_ended(&mut self) -> bool {
        self.screen.cast.session.has_ended() || self.desktop.has_ended()
    }

    fn drawing(&self) -> Drawing {
        if self.draws_on_gpu {
            Drawing::OnGpu
        } else if self.screen.canvas.streams.gpu.is_nvidia {
            Drawing::NvidiaNeedsModeset
        } else {
            Drawing::OnCpu
        }
    }

    fn screenshot(&mut self, path: &Path) -> Result<()> {
        self.screen.canvas.screenshot(path)
    }
}

impl Inner {
    /// Does what is due, and returns how long to wait for the next time.
    fn update(&mut self) -> Result<Duration> {
        self.follow_wish()?;
        let mut wait = self.canvas.draw(&mut self.cast)?;
        if let Typist::Keys(keys) = &mut self.typist {
            keys.type_text(&mut *self.cast.session);
            if !keys.is_done() {
                wait = wait.min(self.canvas.streams.frame());
            }
        }
        self.canvas.send()?;
        Ok(wait.min(REST))
    }

    /// Gives GNOME the monitors that people have asked for. It says so when it has them.
    fn follow_wish(&mut self) -> Result<()> {
        let rate = self.canvas.streams.viewers.screen_rate();
        let wanted = self.wanted(rate);
        while self.cast.monitors.len() > wanted.len() {
            if let Some(monitor) = self.cast.monitors.pop() {
                monitor.close(&self.events);
            }
            self.asked.pop();
            let count = self.asked.len();
            self.made.retain(|&index| index < count);
            self.cast.session.remove_monitor()?;
            self.is_arranged = false;
        }
        for (index, wanted) in wanted.iter().enumerate() {
            let Some(monitor) = self.cast.monitors.get_mut(index) else {
                // GNOME numbers them as they come, so one waits for the other.
                let (picture, ask) = self.cast.session.add_monitor(*wanted)?;
                let takes = self.canvas.streams.gpu.takes();
                let monitor = Monitor::open(picture, Some(ask), takes, &self.events)?;
                self.cast.monitors.push(monitor);
                self.asked.push(*wanted);
                self.made.push(index);
                self.is_arranged = false;
                return Ok(());
            };
            let asked = &mut self.asked[index];
            if monitor.stream.size() != asked.size {
                let can_change = self.cast.session.can_change();
                if can_change && asked.size != wanted.size && monitor.stream.size().0 > 0 {
                    *asked = *wanted;
                    monitor.stream.ask_for(*wanted);
                }
                return Ok(());
            }
            if asked != wanted && !self.cast.session.can_change() {
                let (picture, ask) = self.cast.session.replace_monitor(index, *wanted)?;
                let takes = self.canvas.streams.gpu.takes();
                let new = Monitor::open(picture, Some(ask), takes, &self.events)?;
                std::mem::replace(&mut self.cast.monitors[index], new).close(&self.events);
                *asked = *wanted;
                self.made.retain(|&other| other != index);
                self.made.push(index);
                self.is_arranged = false;
                return Ok(());
            }
            if asked != wanted {
                // GNOME only looks at the rate of a monitor that gets another size.
                let mut next = *wanted;
                if asked.size == wanted.size {
                    next.size.1 += 2;
                }
                *asked = next;
                monitor.stream.ask_for(next);
                self.is_arranged = false;
                return Ok(());
            }
        }
        if !self.is_arranged {
            self.is_arranged = true;
            self.arrange();
            self.take_all();
        }
        if self.have_changed.swap(false, Ordering::Relaxed) {
            let known = self.cast.session.gnome.own_monitors(&self.made)?;
            if let [only] = &known[..]
                && only.scale != self.given.1
            {
                if only.mode == self.given.0 {
                    // Someone has chosen this one.
                    self.size.keep(self.size.percent, only.scale);
                }
                // Otherwise GNOME has made the monitor again, which it also does for another rate.
                self.is_arranged = false;
            }
            self.cast
                .place(known.iter().map(|one| (one.place, one.size)));
        }
        Ok(())
    }

    /// GNOME leaves out a picture that comes a bit sooner after the last one than the rate says, so
    /// a video with 60 pictures per second had 52. The monitors keep their rate if only this changes.
    fn take_all(&mut self) {
        // `wanted` has done it already.
        if !self.cast.session.can_change() {
            return;
        }
        for (monitor, asked) in self.cast.monitors.iter_mut().zip(&self.asked) {
            let rate = asked.rate.saturating_mul(2);
            monitor.stream.ask_for(Wanted { rate, ..*asked });
        }
    }

    fn wanted(&self, rate: u16) -> Vec<Wanted> {
        let changes = self.cast.session.can_change();
        let rate = if changes {
            rate
        } else {
            rate.saturating_mul(2)
        };
        let like = |width: u16, height: u16| Wanted {
            size: (width.into(), height.into()),
            rate,
        };
        if self.wish.monitors.is_empty() {
            return vec![like(self.wish.size.width, self.wish.size.height)];
        }
        let monitors = self.wish.monitors.iter();
        monitors.map(|one| like(one.width, one.height)).collect()
    }

    fn arrange(&mut self) {
        if self.wish.monitors.is_empty() {
            // GNOME forgets it with each new size.
            match again(|| self.cast.session.gnome.enlarge(self.size.scale)) {
                Ok(given) => self.given = given,
                Err(reason) => log!("GNOME can't change how large things are: {reason}"),
            }
            return;
        }
        let places = self.wish.monitors.iter();
        let places: Vec<_> = places.map(|one| (one.x.into(), one.y.into())).collect();
        // It doesn't take gaps, for example. They are next to each other then.
        if let Err(reason) = again(|| self.cast.session.gnome.arrange(&places, &self.made)) {
            log!("GNOME can't put the monitors where they should be: {reason}");
        }
    }

    fn handle(&mut self, input: Input) -> Result<()> {
        if let Some(wish) = Wish::of(&input) {
            // Only what is new, so that what someone chose in GNOME's settings stays.
            if let Input::Resize { percent, .. } = input
                && percent > 0
                && percent != self.size.percent
            {
                self.size.keep(percent, f64::from(percent) / 100.0);
            }
            self.wish = wish;
            self.is_arranged = false;
            return Ok(());
        }
        let session = &mut *self.cast.session;
        match &mut self.typist {
            Typist::Keys(keys) if input.is_typing() => {
                keys.handle(input, session);
                Ok(())
            }
            Typist::Meanings(meanings) if input.is_typing() => {
                meanings.handle(&input, session)?;
                Ok(())
            }
            _ => self.cast.handle(input),
        }
    }
}

/// How large things are, also after a restart: GNOME doesn't remember it for monitors like these.
#[derive(Debug, PartialEq)]
struct Kept {
    file: PathBuf,
    /// How large the client wants things.
    percent: u16,
    /// How large they should be. The client says it, and people choose it in GNOME's settings.
    scale: f64,
}

impl Kept {
    fn read(file: PathBuf) -> Self {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let known = text.trim().split_once(' ');
        let known = known
            .and_then(|(percent, scale)| Some((percent.parse().ok()?, scale.parse::<f64>().ok()?)));
        let (percent, scale) = known
            .filter(|(_, scale)| (0.5..=10.0).contains(scale))
            .unwrap_or((0, 1.0));
        Self {
            file,
            percent,
            scale,
        }
    }

    fn keep(&mut self, percent: u16, scale: f64) {
        (self.percent, self.scale) = (percent, scale);
        if let Err(reason) = std::fs::write(&self.file, format!("{percent} {scale}\n")) {
            log!("Can't remember how large things are: {reason}");
        }
    }
}

/// GNOME refuses if a monitor has changed since the question about them, such as its rate.
fn again<T>(ask: impl Fn() -> zbus::Result<T>) -> zbus::Result<T> {
    ask().or_else(|_| ask()).or_else(|_| ask())
}

/// GNOME chooses its GPU by itself, for all desktops of the computer.
fn other_gpu(node: &Path) -> String {
    let node = node.display();
    format!(
        "GNOME draws on {node}, and `--gpu` can't change that. An administrator can choose another GPU \
         for GNOME with the udev tag mutter-device-preferred-primary"
    )
}

/// Asks Fae's extension in GNOME, because apps on Wayland don't tell others about their windows.
#[derive(Clone)]
struct InFront {
    extension: Proxy<'static>,
    area: Option<[i32; 4]>,
    kinds: Kinds,
}

impl InFront {
    fn new(bus: &zbus::blocking::Connection) -> zbus::Result<Self> {
        let extension = Proxy::new(
            bus,
            "org.gnome.Shell",
            "/org/fae/InFront",
            "org.fae.InFront",
        )?;
        Ok(Self {
            extension,
            area: None,
            kinds: Kinds::default(),
        })
    }
}

impl Look for InFront {
    fn now(&mut self) -> Front {
        self.area = None;
        let answer = self.extension.call("Look", &());
        let Ok((names, area)): zbus::Result<(Vec<String>, Vec<i32>)> = answer else {
            return Front::default();
        };
        let Ok([entry, name, class, title]) = <[String; 4]>::try_from(names) else {
            return Front::default();
        };
        self.area = area.try_into().ok();
        let app = self.kinds.of(&[entry.trim_end_matches(".desktop"), &class]);
        let names = [app.name, name, class];
        Front {
            kind: app.kind.into(),
            app: names
                .into_iter()
                .find(|name| !name.is_empty())
                .unwrap_or_default(),
            title,
        }
    }

    fn icon(&self) -> Option<Vec<u8>> {
        let icon: Vec<u8> = self.extension.call("Icon", &()).ok()?;
        (!icon.is_empty()).then_some(icon)
    }

    fn area(&self) -> Option<[i32; 4]> {
        self.area
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_large_things_are_is_remembered() {
        let file = std::env::temp_dir().join(format!("fae-scale-{}", std::process::id()));
        let mut size = Kept::read(file.clone());
        assert_eq!((size.percent, size.scale), (0, 1.0));
        size.keep(200, 1.5);
        assert_eq!(Kept::read(file.clone()), size);
        for broken in ["", "200", "200 NaN", "200 0"] {
            std::fs::write(&file, broken).unwrap();
            assert_eq!(Kept::read(file.clone()).scale, 1.0, "{broken}");
        }
        std::fs::remove_file(file).unwrap();
    }
}
