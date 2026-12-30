//! A desktop of its own, with no monitor. Xwayland shows its programs, and Fae draws that.

use super::Events;
use super::app::{self, App};
use super::clipboard::Clipboard;
use super::container::Running;
use super::in_front;
use super::monitors::{Monitors, Need, Wish};
use super::nvidia_apps::{self, wait_for_drawing};
use super::own_pipewire::{self, OwnPipeWire};
use super::programs::{self, Program};
use super::records::Record;
use super::screen::{Screen, Started};
use super::sessions::Session;
use super::sockets::RunFolder;
use super::stage::Stage;
use super::streams::Streams;
use super::surroundings::Surroundings;
use super::viewers::Viewers;
use super::windows::Windows;
use super::x_display::{XDisplay, write_secret};
use super::{Drawing, Options};
use calloop::channel::{self, Event};
use std::error::Error;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// How long an app may take to show a window before people can connect anyway.
const APP_START: Duration = Duration::from_secs(20);

/// The fields stop in this order.
pub struct VirtualScreen {
    desktop: Program,
    _container: Option<Running>,
    app: Option<App>,
    xwayland: Program,
    _surroundings: Surroundings,
    _pipewire: Option<(OwnPipeWire, RunFolder)>,
    _key: Key,
    stage: Stage,
}

impl VirtualScreen {
    /// Without `session`, it runs what the options say.
    pub fn start(
        session: Option<&Session>,
        options: &Options,
        display: u32,
        record: &Record,
        viewers: &Viewers,
        events: Events,
    ) -> Result<Started> {
        let mut stage = Stage::new(options, viewers, events)?;
        let gpu = &stage.compositor.streams.gpu;
        let waits_in = gpu.is_nvidia.then_some(&*record.folder);
        let nvidia = gpu.render_node.clone().filter(|_| gpu.is_nvidia);
        // The rest of the driver's programs are in the container, if there is one.
        let nvidia = nvidia.filter(|_| options.container.is_none());
        // Xwayland is the only client, so there is no socket that others could find.
        let (ours, theirs) = UnixStream::pair()?;
        stage.add_client(ours)?;

        let key = Key::create(display, record)?;
        let mut xwayland = start_xwayland(display, &key.file, theirs, options.size, waits_in)?;
        let ready = when_ready(&mut xwayland);
        let (program, mut command) = match &options.container {
            Some(container) => container.choose_program(&options.command),
            None => choose_program(session, &options.command, options.is_app)?,
        };
        prepare_program(&mut command, display, &key.file);
        let (surroundings, controllers) = Surroundings::start(&mut command, record, viewers);
        let pipewire = match &options.container {
            Some(_) => Ok(None),
            None => own_pipewire::beside(&mut command, &record.folder),
        };
        let pipewire = pipewire.unwrap_or_else(|reason| {
            log!("Apps can't play sound with PipeWire: {reason}");
            None
        });
        if let Some(node) = nvidia {
            nvidia_apps::prepare(&mut command, &record.folder, &node)?;
        }
        let gpu = &stage.compositor.streams.gpu;
        draw_on_the_cpu(&mut command);
        let container = options.container.as_ref().map(|container| {
            let (outer, running) = container.wrap(&command, display, &record.folder, gpu);
            command = outer;
            prepare_program(&mut command, display, &key.file);
            running
        });

        let started = Instant::now();
        while ready.try_recv().is_err() {
            if xwayland.has_ended() {
                return Err("Xwayland stopped".into());
            }
            if started.elapsed() > Duration::from_secs(20) {
                return Err("Xwayland did not start in time".into());
            }
            stage.step()?;
        }
        let way_in = XDisplay::new(display, Some(key.secret.to_vec()));
        let (ask, asked) = channel::channel();
        if options.is_app {
            app::prepare(&mut command);
            let windows =
                Windows::manage(program.clone(), &way_in, viewers.clone(), ask.clone())
                    .map_err(|reason| format!("Can't show an app without a desktop: {reason}"))?;
            stage.compositor.windows = Some(windows);
        }
        let mut desktop = Program::start(&mut command)?;
        let app = desktop
            .pipes()
            .map(|pipes| App::new(program.clone(), pipes));
        stage
            .events
            .handle()
            .insert_source(asked, |event, _, compositor| match event {
                Event::Msg(Need::Size(wish)) => compositor.resize_xwayland(&wish),
                Event::Msg(Need::Names(monitors)) => compositor.outputs.name(monitors),
                Event::Msg(Need::Room(size)) => compositor.ask_for_size(Wish {
                    size,
                    monitors: Vec::new(),
                }),
                Event::Closed => {}
            })
            .map_err(|reason| reason.to_string())?;
        stage.compositor.monitors = Monitors::start(&way_in, viewers.clone(), options.size, ask)
            .inspect_err(|reason| log!("The desktop has only one monitor: {reason}"))
            .ok();
        let mut screen = Self {
            desktop,
            _container: container,
            app,
            xwayland,
            _surroundings: surroundings,
            _pipewire: pipewire,
            _key: key,
            stage,
        };
        if options.is_app {
            screen.wait_for_window()?;
        }
        Ok(Started {
            screen: Box::new(screen),
            program,
            in_front: in_front::Windows::in_front(way_in.clone()),
            clipboard: Clipboard::start(
                way_in.clone(),
                viewers.clone(),
                in_front::Windows::in_front(way_in),
            )?,
            controllers,
            hides_monitor: false,
        })
    }
}

impl VirtualScreen {
    /// People should see the app when they come, and get a window of the right size for it.
    fn wait_for_window(&mut self) -> Result<()> {
        let started = Instant::now();
        while started.elapsed() < APP_START {
            if let Some(ended) = self.app_has_ended() {
                return Ok(ended?);
            }
            if self.xwayland.has_ended() {
                return Err("Xwayland stopped".into());
            }
            if self.has_window() {
                return Ok(());
            }
            self.step()?;
        }
        log!("The app has no window yet");
        Ok(())
    }

    fn has_window(&self) -> bool {
        (self.stage.compositor.windows.as_ref()).is_some_and(Windows::are_open)
    }

    fn app_has_ended(&mut self) -> Option<std::result::Result<(), String>> {
        let has_window = self.has_window();
        self.app.as_mut()?.has_ended(has_window)
    }
}

impl Screen for VirtualScreen {
    fn streams(&mut self) -> &mut Streams {
        &mut self.stage.compositor.streams
    }

    fn step(&mut self) -> Result<()> {
        self.stage.step()
    }

    fn has_ended(&mut self) -> bool {
        self.desktop.has_ended() || self.xwayland.has_ended() || self.app_has_ended().is_some()
    }

    fn drawing(&self) -> Drawing {
        self.stage.drawing()
    }

    fn screenshot(&mut self, path: &Path) -> Result<()> {
        self.stage.compositor.screenshot(path)
    }
}

fn start_xwayland(
    display: u32,
    key: &Path,
    connection: UnixStream,
    size: super::Size,
    waits_in: Option<&Path>,
) -> Result<Program> {
    let mut command = Command::new("Xwayland");
    command
        .arg(format!(":{display}"))
        .arg("-auth")
        .arg(key)
        // Say on standard output when it is ready.
        .args(["-displayfd", "1", "-nolisten", "tcp"])
        // Without this it starts over whenever the last app closes.
        .arg("-noreset")
        // Its connection to the compositor is its standard input.
        .env("WAYLAND_SOCKET", "0")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(OwnedFd::from(connection))
        .stdout(Stdio::piped());
    if takes_size() {
        command.args(["-geometry", &format!("{}x{}", size.width, size.height)]);
    }
    if let Some(folder) = waits_in {
        wait_for_drawing(&mut command, folder)?;
    }
    Ok(Program::start(&mut command)?)
}

/// Newer versions of Xwayland say that the monitor is as large as their first window. Without a size
/// that is 640x480, and GNOME shows everything twice as large on such a small monitor.
fn takes_size() -> bool {
    let help = Command::new("Xwayland").arg("-help").output();
    help.is_ok_and(|help| String::from_utf8_lossy(&help.stderr).contains("-geometry"))
}

/// Gets a message once Xwayland is ready for apps.
fn when_ready(xwayland: &mut Program) -> Receiver<()> {
    let output = xwayland.output().expect("the output is piped");
    let (ready, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        if BufReader::new(output).read_line(&mut line).is_ok() && !line.is_empty() {
            let _ = ready.send(());
        }
    });
    wait
}

/// What to run, and what to call it.
fn choose_program(
    session: Option<&Session>,
    wanted: &[OsString],
    is_app: bool,
) -> Result<(String, Command)> {
    let (name, inner) = match (session, wanted) {
        (Some(session), _) => (session.name.clone(), session.command()),
        (None, [program, arguments @ ..]) => {
            let mut command = if is_app {
                app::wrap(program)
            } else {
                Command::new(program)
            };
            command.args(arguments);
            (program.to_string_lossy().into_owned(), command)
        }
        (None, []) => return Err("There is no program to run".into()),
    };
    if programs::find("dbus-run-session").is_none() {
        return Ok((name, inner));
    }
    // Two desktops of one person can't share a message bus.
    let mut command = Command::new("dbus-run-session");
    command.arg("--").arg(inner.get_program());
    command.args(inner.get_args());
    for (variable, value) in inner.get_envs() {
        command.env(variable, value.unwrap_or_default());
    }
    Ok((name, command))
}

fn prepare_program(command: &mut Command, display: u32, key: &Path) {
    command
        .env("DISPLAY", format!(":{display}"))
        .env(super::OWN_DISPLAY, display.to_string())
        .env("XAUTHORITY", key)
        .env("XDG_SESSION_TYPE", "x11")
        .stdin(Stdio::null())
        .stdout(super::to_errors());
    super::forget_place(command);
    // Two desktops of one person can't share a message bus.
    command.env_remove("DBUS_SESSION_BUS_ADDRESS");
}

/// Lets GTK 3 draw its windows itself. Otherwise it has Xwayland make a small picture for almost each
/// piece of text. Each is a texture on a GPU, which leaves a few frames per second in LibreOffice.
/// Without a GPU, Xwayland has half as much to do.
pub fn draw_on_the_cpu(command: &mut Command) {
    if std::env::var_os(GTK_DRAWS).is_none() {
        command.env(GTK_DRAWS, "image");
    }
}

/// Which pictures GTK 3 draws into.
const GTK_DRAWS: &str = "GDK_RENDERING";

/// The secret that apps need to open windows on this display.
struct Key {
    display: u32,
    secret: [u8; 16],
    file: PathBuf,
}

impl Key {
    fn create(display: u32, record: &Record) -> Result<Self> {
        let mut secret = [0; 16];
        rustix::rand::getrandom(&mut secret, rustix::rand::GetRandomFlags::empty())?;

        record
            .create("Xauthority")?
            .write_all(&write_secret(&secret))?;

        // Also give it to the person's own terminals, as vncserver does, so that
        // `DISPLAY=:1 xterm` works there.
        let text: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
        tell_xauth(&format!("add :{display} . {text}\n"));
        Ok(Self {
            display,
            secret,
            file: record.folder.join("Xauthority"),
        })
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        tell_xauth(&format!("remove :{}\n", self.display));
        let _ = std::fs::remove_file(&self.file);
    }
}

/// Changes the person's own list of keys. Apps inside the desktop don't need this, so it
/// is no problem if xauth is missing.
fn tell_xauth(line: &str) {
    if !programs::run_with_input(Command::new("xauth").arg("-q"), line) {
        log!("Could not run xauth, so apps started outside this desktop can't use it");
    }
}
