//! A desktop of its own that runs on Wayland. It shows itself in a window of Fae's own compositor, which
//! fills the screen.

use super::own_session::OwnSession;
use super::programs::Program;
use super::records::Record;
use super::screen::{Screen, Started};
use super::sessions::Session;
use super::stage::Stage;
use super::streams::Streams;
use super::viewers::Viewers;
use super::x_display::XDisplay;
use super::{Clipboard, Drawing, Events, Options, in_front};
use std::error::Error;
use std::path::Path;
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
            OwnSession::start(session, display, record, viewers, |_, _| Ok(()))?;
        let socket = own.folder.path().join("fae");
        stage.listen(&socket)?;
        let mut command = session.command();
        super::own_session::copy_variables(&own.command(""), &mut command);
        command.env("WAYLAND_DISPLAY", &socket);
        let mut screen = Self {
            desktop: Program::start(&mut command)?,
            own,
            stage,
        };
        screen.wait_for_picture()?;
        let way_in = XDisplay::new(0, None);
        Ok(Started {
            in_front: in_front::Windows::in_front(way_in.clone()),
            clipboard: Clipboard::start(way_in, viewers.clone())?,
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
