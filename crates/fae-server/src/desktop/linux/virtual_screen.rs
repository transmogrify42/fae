//! A desktop of its own, with no monitor. Xwayland shows its programs, and Fae draws that.

use super::Events;
use super::app::{self, App};
use super::camera::Camera;
use super::cards::Cards;
use super::clipboard::Clipboard;
use super::compositor::{ClientState, Compositor};
use super::connections::Controllers;
use super::container::Running;
use super::devices;
use super::gamepads::{Gamepads, Offered};
use super::gpu::Gpu;
use super::in_front::InFront;
use super::input::Input;
use super::monitors::{self, Monitors, Need, Wish};
use super::mouse3d::{self, Mice};
use super::nvidia_apps;
use super::printing::Printing;
use super::programs::{self, Program};
use super::records::Record;
use super::screen::{Screen, Started};
use super::security_keys::SecurityKeys;
use super::serial_ports::SerialPorts;
use super::sessions::Session;
use super::sound::Sound;
use super::streams::Streams;
use super::usb_devices::UsbDevices;
use super::viewers::Viewers;
use super::windows::Windows;
use super::x_display::{XDisplay, write_secret};
use super::{Drawing, Options};
use calloop::channel::{self, Event};
use calloop::generic::Generic;
use calloop::{EventLoop, Interest, Mode, PostAction};
use smithay::reexports::wayland_server::{Display, DisplayHandle};
use std::error::Error;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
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
    _sound: Option<Sound>,
    _printing: Option<Printing>,
    _camera: Option<Camera>,
    _cards: Option<Cards>,
    _keys: Option<SecurityKeys>,
    _ports: Option<SerialPorts>,
    _usb: Option<UsbDevices>,
    _mouse3d: Option<mouse3d::Offered>,
    _gamepads: Option<Offered>,
    _key: Key,
    events: EventLoop<'static, Compositor>,
    clients: DisplayHandle,
    compositor: Compositor,
}

impl VirtualScreen {
    pub fn start(
        options: &Options,
        display: u32,
        record: &Record,
        viewers: &Viewers,
        Events { woken, inputs }: Events,
    ) -> Result<Started> {
        let mut events: EventLoop<Compositor> = EventLoop::try_new()?;
        // Being woken is enough: the desktop then looks at what it can do.
        events.handle().insert_source(woken, |(), &mut (), _| {})?;
        let size = (options.size.width.into(), options.size.height.into()).into();
        let gpu = Gpu::open(options.gpu.as_deref(), size)?;
        let nvidia = gpu.render_node.clone().filter(|_| gpu.is_nvidia);
        // The rest of the driver's programs are in the container, if there is one.
        let nvidia = nvidia.filter(|_| options.container.is_none());
        let apps: Display<Compositor> = Display::new()?;
        let mut clients = apps.handle();
        let streams = Streams::start(gpu, viewers.clone())?;
        let mut compositor = Compositor::new(&clients, streams, size)?;

        // Xwayland is the only client, so there is no socket that others could find.
        let (ours, theirs) = UnixStream::pair()?;
        clients.insert_client(ours, Arc::new(ClientState::default()))?;
        events.handle().insert_source(
            Generic::new(apps, Interest::READ, Mode::Level),
            |_, apps, compositor| {
                // SAFETY: it is never dropped or replaced while in the event loop.
                unsafe { apps.get_mut() }.dispatch_clients(compositor)?;
                Ok(PostAction::Continue)
            },
        )?;
        events
            .handle()
            .insert_source(inputs, |event: Event<Input>, _, compositor| {
                if let Event::Msg(input) = event {
                    compositor.handle(input);
                }
            })
            .map_err(|reason| reason.to_string())?;

        let key = Key::create(display, record)?;
        let mut xwayland = start_xwayland(display, &key.file, theirs)?;
        let ready = when_ready(&mut xwayland);
        let (program, mut command) = match &options.container {
            Some(container) => container.choose_program(&options.command),
            None => choose_program(&options.command, options.is_app)?,
        };
        prepare_program(&mut command, display, &key.file);
        if let Err(reason) = monitors::prepare(&mut command, &record.folder) {
            log!("The desktop can ask about new monitors: {reason}");
        }
        let sound = Sound::start(&record.folder, viewers.clone());
        match &sound {
            Ok(sound) => drop(command.env("PULSE_SERVER", sound.server())),
            Err(reason) => log!("This desktop has no sound: {reason}"),
        }
        let printing = Printing::start(&record.folder, viewers.clone());
        match &printing {
            Ok(printing) => drop(command.env("CUPS_SERVER", printing.server())),
            Err(reason) => log!("Apps can't print on people's own computers: {reason}"),
        }
        let camera = Camera::start(&record.folder, viewers.clone());
        match &camera {
            Ok(camera) => camera.prepare(&mut command),
            Err(reason) => log!("Apps have no camera: {reason}"),
        }
        let cards = Cards::start(&record.folder, viewers.clone());
        match &cards {
            Ok(cards) => cards.prepare(&mut command),
            Err(reason) => log!("Apps have no smart cards: {reason}"),
        }
        let keys = SecurityKeys::start(&record.folder, viewers.clone());
        match &keys {
            Ok(keys) => keys.prepare(&mut command),
            Err(reason) => log!("Apps have no security keys: {reason}"),
        }
        let ports = SerialPorts::start(&record.folder, viewers.clone());
        match &ports {
            Ok(ports) => ports.prepare(&mut command),
            Err(reason) => log!("Apps have no serial ports: {reason}"),
        }
        let usb = UsbDevices::start(&record.folder, viewers.clone());
        match &usb {
            Ok(usb) => usb.prepare(&mut command),
            Err(reason) => log!("Apps have no USB devices: {reason}"),
        }
        let gamepads = Gamepads::new(&record.folder);
        let offered = gamepads.offer(&record.folder, viewers.clone());
        match &offered {
            Ok(offered) => offered.prepare(&mut command),
            Err(reason) => log!("Apps have no gamepads: {reason}"),
        }
        let mice = Mice::new();
        let mouse3d = mice.offer(&record.folder);
        match &mouse3d {
            Ok(mouse3d) => mouse3d.prepare(&mut command),
            Err(reason) => log!("Apps have no 3D mouse: {reason}"),
        }
        if let Err(reason) = devices::prepare(&mut command, &record.folder) {
            log!("Apps have no camera and no gamepads: {reason}");
        }
        if let Some(node) = nvidia {
            nvidia_apps::prepare(&mut command, &record.folder, &node)?;
        }
        let gpu = &compositor.streams.gpu;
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
            update(&mut events, &mut compositor, &mut clients)?;
        }
        let way_in = XDisplay::new(display, Some(key.secret.to_vec()));
        let (ask, asked) = channel::channel();
        if options.is_app {
            app::prepare(&mut command);
            let windows =
                Windows::manage(program.clone(), &way_in, viewers.clone(), ask.clone())
                    .map_err(|reason| format!("Can't show an app without a desktop: {reason}"))?;
            compositor.windows = Some(windows);
        }
        let mut desktop = Program::start(&mut command)?;
        let app = desktop
            .pipes()
            .map(|pipes| App::new(program.clone(), pipes));
        events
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
        compositor.monitors = Monitors::start(&way_in, viewers.clone(), options.size, ask)
            .inspect_err(|reason| log!("The desktop has only one monitor: {reason}"))
            .ok();
        let mut screen = Self {
            desktop,
            _container: container,
            app,
            xwayland,
            _sound: sound.ok(),
            _printing: printing.ok(),
            _camera: camera.ok(),
            _cards: cards.ok(),
            _keys: keys.ok(),
            _ports: ports.ok(),
            _usb: usb.ok(),
            _mouse3d: mouse3d.ok(),
            _gamepads: offered.ok(),
            _key: key,
            events,
            clients,
            compositor,
        };
        if options.is_app {
            screen.wait_for_window()?;
        }
        Ok(Started {
            screen: Box::new(screen),
            program,
            in_front: InFront::new(way_in.clone()),
            clipboard: Clipboard::start(way_in, viewers.clone())?,
            controllers: Controllers { gamepads, mice },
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
        (self.compositor.windows.as_ref()).is_some_and(Windows::are_open)
    }

    fn app_has_ended(&mut self) -> Option<std::result::Result<(), String>> {
        let has_window = self.has_window();
        self.app.as_mut()?.has_ended(has_window)
    }
}

impl Screen for VirtualScreen {
    fn streams(&mut self) -> &mut Streams {
        &mut self.compositor.streams
    }

    fn step(&mut self) -> Result<()> {
        update(&mut self.events, &mut self.compositor, &mut self.clients)
    }

    fn has_ended(&mut self) -> bool {
        self.desktop.has_ended() || self.xwayland.has_ended() || self.app_has_ended().is_some()
    }

    fn drawing(&self) -> Drawing {
        let (gpu, buffers) = (&self.compositor.streams.gpu, self.compositor.gpu_buffers);
        match (&gpu.render_node, buffers) {
            (None, _) => Drawing::OnCpu,
            // Xwayland shares its first picture right away if it can use the GPU.
            (Some(_), 0) if gpu.is_nvidia => Drawing::NvidiaNeedsModeset,
            (Some(_), 0) => Drawing::AppsOnCpu,
            _ => Drawing::OnGpu,
        }
    }

    fn screenshot(&mut self, path: &Path) -> Result<()> {
        self.compositor.screenshot(path)
    }
}

/// Waits until something happens or is due, and does it.
fn update(
    events: &mut EventLoop<Compositor>,
    compositor: &mut Compositor,
    clients: &mut DisplayHandle,
) -> Result<()> {
    let wait = compositor.update().unwrap_or_else(|reason| {
        log!("Could not draw a frame: {reason}");
        Duration::from_millis(100)
    });
    // Apps have to see what was just done before this waits.
    clients.flush_clients()?;
    events.dispatch(wait, compositor)?;
    Ok(())
}

fn start_xwayland(display: u32, key: &Path, connection: UnixStream) -> Result<Program> {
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
    Ok(Program::start(&mut command)?)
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
fn choose_program(wanted: &[OsString], is_app: bool) -> Result<(String, Command)> {
    let (name, inner) = match wanted {
        [program, arguments @ ..] => {
            let mut command = if is_app {
                app::wrap(program)
            } else {
                Command::new(program)
            };
            command.args(arguments);
            (program.to_string_lossy().into_owned(), command)
        }
        [] => {
            let session = Session::preferred()?;
            (session.name.clone(), session.command())
        }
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
        .env("XAUTHORITY", key)
        .env("XDG_SESSION_TYPE", "x11")
        .stdin(Stdio::null())
        .stdout(
            rustix::stdio::stderr()
                .try_clone_to_owned()
                .map_or_else(|_| Stdio::null(), Stdio::from),
        );
    // These describe the place that Fae was started from.
    for other in [
        "WAYLAND_DISPLAY",
        "WAYLAND_SOCKET",
        "DBUS_SESSION_BUS_ADDRESS",
        "SESSION_MANAGER",
        "XDG_SEAT",
        "XDG_VTNR",
        "WINDOWID",
    ] {
        command.env_remove(other);
    }
}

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
