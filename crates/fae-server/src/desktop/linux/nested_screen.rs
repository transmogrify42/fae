//! A desktop of its own that runs on Wayland. It shows itself in a window of Fae's own compositor, which
//! fills the screen.

use super::in_front::{InFront, Look};
use super::own_session::OwnSession;
use super::plasma::Keymaps;
use super::programs::Program;
use super::records::Record;
use super::screen::{Screen, Started};
use super::sessions::{Session, all_variables};
use super::stage::Stage;
use super::streams::Streams;
use super::viewers::Viewers;
use super::{Clipboard, Drawing, Events, Options, plasma};
use crate::desktop::recordings::Front;
use std::error::Error;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// How long it gets to show its first picture before people can connect anyway.
const START: Duration = Duration::from_secs(20);

/// The fields stop in this order.
pub struct NestedScreen {
    desktop: Program,
    own: OwnSession,
    stage: Stage,
}

impl NestedScreen {
    pub fn start(
        session: &Session,
        options: &Options,
        display: u32,
        record: &Record,
        viewers: &Viewers,
        events: Events,
    ) -> Result<Started> {
        let mut stage = Stage::new(options, viewers, events)?;
        let (own, controllers) =
            OwnSession::start(session, display, record, viewers, None, |_, _| Ok(()))?;
        let socket = own.folder.path().join("fae");
        stage.listen(&socket)?;
        let mut command = session.command();
        own.prepare(&mut command);
        command.env("WAYLAND_DISPLAY", &socket);
        if session.is_plasma() {
            let keymaps = Keymaps::start(&mut command, &record.folder, &own)?;
            stage.compositor.layouts = Some(Box::new(keymaps));
        }
        let mut screen = Self {
            desktop: Program::start(&mut command)?,
            own,
            stage,
        };
        screen.wait_for_picture()?;
        let in_front: [InFront; 2] = if session.is_plasma() {
            let in_front = plasma::in_front(&record.folder, &screen.own)?;
            [Box::new(in_front.clone()), Box::new(in_front)]
        } else {
            [Box::new(Nobody), Box::new(Nobody)]
        };
        let [in_front, copied_from] = in_front;
        let find = move || connect_inside(display, &socket);
        Ok(Started {
            in_front,
            clipboard: Clipboard::on_wayland(find, viewers.clone(), copied_from)?,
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
                return Err(
                    "The desktop stopped at its start. The desktop's log may say why".into(),
                );
            }
            self.step()?;
            if self.stage.compositor.has_picture() {
                return Ok(());
            }
        }
        log!("The desktop shows nothing yet");
        Ok(())
    }
}

impl Screen for NestedScreen {
    fn streams(&mut self) -> &mut Streams {
        &mut self.stage.compositor.streams
    }

    fn step(&mut self) -> Result<()> {
        self.stage.step()
    }

    fn has_ended(&mut self) -> bool {
        self.desktop.has_ended() || self.own.bus.has_ended()
    }

    fn drawing(&self) -> Drawing {
        self.stage.drawing()
    }

    fn screenshot(&mut self, path: &Path) -> Result<()> {
        self.stage.compositor.screenshot(path)
    }
}

/// Reaches the desktop as its own apps do. They know the name that it has chosen. `ours` is the name of
/// Fae's compositor.
fn connect_inside(display: u32, ours: &Path) -> Option<UnixStream> {
    let display = display.to_string();
    all_variables().find_map(|variables| {
        if variables.get(super::OWN_DISPLAY)? != display {
            return None;
        }
        // An absolute path stays as it is when joined to a folder.
        let folder = PathBuf::from(variables.get("XDG_RUNTIME_DIR")?);
        let socket = folder.join(variables.get("WAYLAND_DISPLAY")?);
        (socket != ours).then(|| UnixStream::connect(socket).ok())?
    })
}

/// For compositors that don't tell which window someone uses.
struct Nobody;

impl Look for Nobody {
    fn now(&mut self) -> Front {
        Front::default()
    }

    fn icon(&self) -> Option<Vec<u8>> {
        None
    }

    fn area(&self) -> Option<[i32; 4]> {
        None
    }
}
