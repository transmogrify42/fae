//! The desktop's own process.

use super::account;
use super::audit::Audit;
use super::camera::Camera;
use super::cards::Cards;
use super::certificates::{Certificates, Files};
use super::clipboard::Clipboard;
use super::compositor::{ClientState, Compositor, FRAMES_PER_SECOND};
use super::connections::{Connections, Controllers};
use super::devices;
use super::encoding::Encoding;
use super::gamepads::{Gamepads, Offered};
use super::gpu::Gpu;
use super::mouse3d::{self, Mice};
use super::network::{self, Port};
use super::policies::Policies;
use super::portrait;
use super::printing::Printing;
use super::programs::{self, Program};
use super::records::{Claim, Record};
use super::security_keys::SecurityKeys;
use super::serial_ports::SerialPorts;
use super::sessions::Session;
use super::sound::Sound;
use super::usb_devices::UsbDevices;
use super::viewers::{Group, Viewers};
use super::{Desktop, Drawing, Network, Options, nvidia_apps};
use calloop::channel::Event;
use calloop::generic::Generic;
use calloop::{EventLoop, Interest, Mode, PostAction};
use fae_protocol::ToClient;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use smithay::reexports::wayland_server::{Display, DisplayHandle};
use std::error::Error;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Runs the desktop that [`super::start`] describes on standard input. Answers once on
/// standard output, when the desktop is ready or has failed, and returns when it ends.
pub fn serve() {
    // Keep running when the terminal closes. This only fails if it is already so.
    let _ = rustix::process::setsid();
    let result = prepare().and_then(|(mut running, record, mut desktop, screenshot)| {
        answer(Ok(&desktop));
        // The answer was the last thing `start` was waiting for.
        rustix::stdio::dup2_stdout(rustix::stdio::stderr())?;
        running.until_it_ends(&record, &mut desktop)?;
        if let Some(path) = screenshot {
            running.compositor.screenshot(&path)?;
        }
        Ok(())
    });
    if let Err(reason) = result {
        log!("{reason}");
        answer(Err(&reason.to_string()));
    }
}

fn answer(answer: std::result::Result<&Desktop, &str>) {
    let text = serde_json::to_string(&answer).expect("the answer contains only plain data");
    // After the first answer this goes to the log, where it does no harm.
    let _ = writeln!(std::io::stdout(), "{text}");
}

fn prepare() -> Result<(Running, Record, Desktop, Option<PathBuf>)> {
    let options: Options = serde_json::from_reader(std::io::stdin())?;
    if let Some(owner) = &options.owner {
        account::runs_for(owner.clone());
    }
    programs::check()?;
    let mut claims = Vec::new();
    if let Some(name) = &options.name {
        let claim = Record::new(name)?.claim()?;
        claims.push(claim.ok_or_else(|| format!("You already have a desktop called {name}"))?);
    }
    let (display, record, claim) = choose_display(options.display)?;
    // Before anything runs, so that a port that is taken is no surprise later.
    let network = options
        .port
        .map(|port| open_network(port, display, options.certificate.clone()));
    let network = network.transpose()?;
    claims.push(claim);
    let audit = if options.is_managed {
        let service = rustix::stdio::stderr().try_clone_to_owned()?;
        Audit::to_service(service.into(), display)
    } else {
        Audit::new(display)?
    };
    let log = record.folder.join("log");
    rustix::stdio::dup2_stderr(record.create("log")?)?;

    let (mut running, mut desktop) =
        Running::start(&options, display, &record, claims, network, audit)
            .map_err(|reason| format!("{reason}. The log is {}", log.display()))?;
    // A desktop that can't run usually ends at once. Better to say so than to leave the
    // person looking for it.
    running.run_for(Duration::from_secs(1))?;
    if running.has_ended() {
        return Err(format!(
            "{} stopped right away. The log is {}",
            desktop.program,
            log.display()
        )
        .into());
    }
    let compositor = &running.compositor;
    desktop.drawing = match (&compositor.gpu.render_node, compositor.gpu_buffers) {
        (None, _) => Drawing::OnCpu,
        // Xwayland shares its first picture right away if it can use the GPU.
        (Some(_), 0) if compositor.gpu.is_nvidia => Drawing::NvidiaNeedsModeset,
        (Some(_), 0) => Drawing::AppsOnCpu,
        _ => Drawing::OnGpu,
    };
    desktop
        .on_cpu_because
        .clone_from(&compositor.gpu.on_cpu_because);
    record.save(&desktop)?;
    Ok((running, record, desktop, options.screenshot))
}

/// Takes the display number asked for, or the first free one from 1. Zero is left for the
/// computer's own screen.
fn choose_display(wanted: Option<u32>) -> Result<(u32, Record, Claim)> {
    let socket = |display| PathBuf::from(format!("/tmp/.X11-unix/X{display}"));
    if let Some(display) = wanted {
        let record = Record::new(display)?;
        return match record.claim()? {
            Some(claim) if UnixStream::connect(socket(display)).is_err() => {
                Ok((display, record, claim))
            }
            _ => Err(format!(
                "Display :{display} is already open. Fae can't share an open desktop yet"
            )
            .into()),
        };
    }
    for display in 1..1000 {
        let lock = PathBuf::from(format!("/tmp/.X{display}-lock"));
        if socket(display).exists() || lock.exists() {
            continue;
        }
        let record = Record::new(display)?;
        if let Some(claim) = record.claim()? {
            return Ok((display, record, claim));
        }
    }
    Err("Every display number up to 999 is taken".into())
}

fn open_network(
    port: u16,
    display: u32,
    certificate: Option<Files>,
) -> Result<(Port, Arc<Certificates>)> {
    let port = match port {
        0 => u16::try_from(8000 + display).map_err(|_| {
            format!("Display :{display} has no port of its own. Choose one with --port")
        })?,
        port => port,
    };
    let socket = network::open_port(port).map_err(|reason| match reason.kind() {
        ErrorKind::AddrInUse => format!(
            "Another program uses port {port}. Choose another port with --port, or use \
             --local for no port"
        ),
        _ => format!("Can't use port {port}: {reason}"),
    })?;
    Ok((socket, Arc::new(Certificates::new(certificate)?)))
}

fn describe((socket, certificates): &(Port, Arc<Certificates>)) -> Result<Network> {
    let computer = rustix::system::uname();
    let computer = computer.nodename().to_string_lossy();
    let name = certificates.name(&computer);
    Ok(Network {
        computer: name.unwrap_or_else(|| computer.into_owned()),
        port: socket.udp.local_addr()?.port(),
        fingerprint: certificates.fingerprint(),
    })
}

/// A desktop and everything that belongs to it. The fields stop in this order.
struct Running {
    /// None once it has ended.
    connections: Option<Connections>,
    desktop: Program,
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
    /// Set when the desktop is asked to end.
    stopping: Arc<AtomicBool>,
    _claims: Vec<Claim>,
}

impl Running {
    fn start(
        options: &Options,
        display: u32,
        record: &Record,
        claims: Vec<Claim>,
        network: Option<(Port, Arc<Certificates>)>,
        audit: Audit,
    ) -> Result<(Self, Desktop)> {
        let events: EventLoop<Compositor> = EventLoop::try_new()?;
        // Blocking these instead would also block them in the person's programs.
        let stopping = Arc::new(AtomicBool::new(false));
        for signal in [SIGTERM, SIGINT, SIGHUP] {
            signal_hook::flag::register(signal, Arc::clone(&stopping))?;
        }

        let size = (options.size.width.into(), options.size.height.into()).into();
        let mut gpu = Gpu::open(options.gpu.as_deref(), size)?;
        let renderer = gpu.name.clone();
        let nvidia = gpu.render_node.clone().filter(|_| gpu.is_nvidia);
        let apps: Display<Compositor> = Display::new()?;
        let mut clients = apps.handle();
        let (wake, woken) = calloop::ping::make_ping()?;
        // Being woken is enough: the desktop then looks at what it can do.
        events.handle().insert_source(woken, |(), &mut (), _| {})?;
        let name = options.name.as_ref().map(ToString::to_string);
        let policies = Policies::load(display, name.as_deref())?;
        let viewers = Viewers::new(options.size, wake, policies, audit);
        portrait::find(viewers.clone());
        let encoding = Encoding::start(
            options.size,
            FRAMES_PER_SECOND as u16,
            &mut gpu,
            viewers.clone(),
            Group::Main,
        )?;
        let compositor = Compositor::new(&clients, gpu, viewers.clone(), encoding, size)?;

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
        let (input, inputs) = calloop::channel::channel();
        events
            .handle()
            .insert_source(inputs, |event, _, compositor| {
                if let Event::Msg(input) = event {
                    compositor.handle(input);
                }
            })
            .map_err(|reason| reason.to_string())?;

        let key = Key::create(display, record)?;
        let mut xwayland = start_xwayland(display, &key.file, theirs)?;
        let ready = when_ready(&mut xwayland);
        let (program, mut command) = choose_program(&options.command)?;
        prepare_program(&mut command, display, &key.file);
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

        let mut events = events;
        let mut compositor = compositor;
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
        let desktop = Program::start(&mut command)?;
        let description = Desktop {
            display,
            name: options.name.clone(),
            program,
            size: options.size,
            renderer,
            drawing: Drawing::OnCpu,
            on_cpu_because: None,
            network: network.as_ref().map(describe).transpose()?,
            owner: options.owner.as_ref().map(|owner| owner.name.clone()),
            pid: rustix::process::getpid().as_raw_nonzero().get(),
        };
        let clipboard = Clipboard::start(display, key.secret, viewers.clone())?;
        let connections = Connections::start(
            record,
            &description,
            network,
            viewers,
            input,
            clipboard,
            Controllers { gamepads, mice },
        )?;
        let running = Self {
            connections: Some(connections),
            desktop,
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
            stopping,
            _claims: claims,
        };
        Ok((running, description))
    }

    fn has_ended(&mut self) -> bool {
        self.stopping.load(Ordering::Relaxed)
            || self.desktop.has_ended()
            || self.xwayland.has_ended()
    }

    fn run_for(&mut self, time: Duration) -> Result<()> {
        let started = Instant::now();
        while started.elapsed() < time && !self.has_ended() {
            update(&mut self.events, &mut self.compositor, &mut self.clients)?;
        }
        Ok(())
    }

    fn until_it_ends(&mut self, record: &Record, desktop: &mut Desktop) -> Result<()> {
        while !self.has_ended() {
            update(&mut self.events, &mut self.compositor, &mut self.clients)?;
            let size = self.compositor.viewers.size();
            let on_cpu_because = &self.compositor.gpu.on_cpu_because;
            if size != desktop.size || *on_cpu_because != desktop.on_cpu_because {
                desktop.size = size;
                desktop.on_cpu_because.clone_from(on_cpu_because);
                // On a full disk, `fae list` shows the old state. The apps matter more.
                if let Err(reason) = record.save(desktop) {
                    log!("Can't write down the desktop's new state: {reason}");
                }
            }
        }
        let goodbye = ToClient::Ended("The desktop was closed").to_bytes();
        self.compositor.viewers.end(goodbye.into());
        drop(self.connections.take());
        log!(
            "Ended, with {} buffers shared on the GPU",
            self.compositor.gpu_buffers
        );
        log!("Drawing: {}", self.compositor.drawing);
        Ok(())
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
fn choose_program(wanted: &[OsString]) -> Result<(String, Command)> {
    let (name, inner) = match wanted {
        [program, arguments @ ..] => {
            let mut command = Command::new(program);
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
        const KIND: &[u8] = b"MIT-MAGIC-COOKIE-1";
        let mut secret = [0; 16];
        rustix::rand::getrandom(&mut secret, rustix::rand::GetRandomFlags::empty())?;

        // An Xauthority entry for any address and any display, since this file is only
        // used for this one.
        let mut entry = vec![0xff, 0xff, 0, 0, 0, 0];
        for part in [KIND, &secret] {
            entry.extend((part.len() as u16).to_be_bytes());
            entry.extend(part);
        }
        record.create("Xauthority")?.write_all(&entry)?;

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
