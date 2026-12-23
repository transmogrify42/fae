//! The desktop's own process.

use super::compositor::{ClientState, Compositor, FRAMES_PER_SECOND};
use super::connections::Connections;
use super::encoding::Encoding;
use super::gpu::Gpu;
use super::network::{self, Certificate};
use super::programs::{self, Program};
use super::records::{Claim, Record};
use super::sessions::Session;
use super::viewers::Viewers;
use super::{Desktop, Drawing, Network, Options};
use calloop::channel::Event;
use calloop::generic::Generic;
use calloop::{EventLoop, Interest, Mode, PostAction};
use fae_protocol::ToClient;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use smithay::reexports::wayland_server::{Display, DisplayHandle};
use std::error::Error;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::UdpSocket;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Xfce's window manager uses a GLX feature that NVIDIA's driver leaves out under
/// Xwayland, and crashes. This turns that off in Fae's desktops only. It has to be locked:
/// Xfce saves `auto` as the person's own setting the first time it runs.
/// `unlocked="nobody"` means locked for everyone.
const XFWM4_SETTINGS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<channel name="xfwm4" version="1.0">
  <property name="general" type="empty">
    <property name="vblank_mode" type="string" value="off" unlocked="nobody"/>
  </property>
</channel>
"#;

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
        eprintln!("{reason}");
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
    let mut claims = Vec::new();
    if let Some(name) = &options.name {
        let claim = Record::new(name)?.claim()?;
        claims.push(claim.ok_or_else(|| format!("You already have a desktop called {name}"))?);
    }
    let (display, record, claim) = choose_display(options.display)?;
    // Before anything runs, so that a port that is taken is no surprise later.
    let network = options.port.map(|port| open_network(port, display));
    let network = network.transpose()?;
    claims.push(claim);
    let log = record.folder.join("log");
    rustix::stdio::dup2_stderr(record.create("log")?)?;

    let (mut running, mut desktop) = Running::start(&options, display, &record, claims, network)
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

fn open_network(port: u16, display: u32) -> Result<(UdpSocket, Certificate)> {
    let port = match port {
        0 => u16::try_from(8000 + display).map_err(|_| {
            format!("Display :{display} has no port of its own. Choose one with --port")
        })?,
        port => port,
    };
    let socket = network::open_port(port).map_err(|reason| match reason.kind() {
        ErrorKind::AddrInUse => format!(
            "Another program uses UDP port {port}. Choose another port with --port, or use \
             --local for no port"
        ),
        _ => format!("Can't use UDP port {port}: {reason}"),
    })?;
    Ok((socket, Certificate::new()?))
}

fn describe((socket, certificate): &(UdpSocket, Certificate)) -> Result<Network> {
    Ok(Network {
        port: socket.local_addr()?.port(),
        fingerprint: certificate.fingerprint(),
    })
}

/// A desktop and everything that belongs to it. The fields stop in this order.
struct Running {
    /// None once it has ended.
    connections: Option<Connections>,
    desktop: Program,
    xwayland: Program,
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
        network: Option<(UdpSocket, Certificate)>,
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
        let is_nvidia = gpu.is_nvidia;
        let apps: Display<Compositor> = Display::new()?;
        let mut clients = apps.handle();
        let (wake, woken) = calloop::ping::make_ping()?;
        // Being woken is enough: the desktop then looks at what it can do.
        events.handle().insert_source(woken, |(), &mut (), _| {})?;
        let viewers = Viewers::new(options.size, wake);
        let encoding = Encoding::start(
            options.size,
            FRAMES_PER_SECOND as u16,
            &mut gpu,
            viewers.clone(),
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
        if is_nvidia {
            command.env("XDG_CONFIG_DIRS", nvidia_settings(&record.folder)?);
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
            network: network.as_ref().map(describe).transpose()?,
            pid: rustix::process::getpid().as_raw_nonzero().get(),
        };
        let connections = Connections::start(record, &description, network, viewers, input)?;
        let running = Self {
            connections: Some(connections),
            desktop,
            xwayland,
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
            if size != desktop.size {
                desktop.size = size;
                record.save(desktop)?;
            }
        }
        let goodbye = ToClient::Ended("The desktop has ended").to_bytes();
        self.compositor.viewers.end(goodbye.into());
        drop(self.connections.take());
        eprintln!(
            "Ended, with {} buffers shared on the GPU",
            self.compositor.gpu_buffers
        );
        eprintln!("Drawing: {}", self.compositor.drawing);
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
        eprintln!("Could not draw a frame: {reason}");
        Duration::from_millis(100)
    });
    // Apps have to see what was just done before this waits.
    clients.flush_clients()?;
    events.dispatch(wait, compositor)?;
    Ok(())
}

fn start_xwayland(display: u32, key: &Path, connection: UnixStream) -> Result<Program> {
    if programs::find("Xwayland").is_none() {
        return Err("Xwayland is not installed. It comes in a package called \
                    xorg-x11-server-Xwayland or xwayland"
            .into());
    }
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

/// Writes settings for apps that need them on NVIDIA, and says where apps should look for
/// settings now.
fn nvidia_settings(folder: &Path) -> Result<OsString> {
    let settings = folder.join("xdg");
    let xfce = settings.join("xfce4/xfconf/xfce-perchannel-xml");
    std::fs::create_dir_all(&xfce)?;
    std::fs::write(xfce.join("xfwm4.xml"), XFWM4_SETTINGS)?;
    let usual = std::env::var_os("XDG_CONFIG_DIRS")
        .filter(|folders| !folders.is_empty())
        .unwrap_or_else(|| "/etc/xdg".into());
    let folders = std::iter::once(settings).chain(std::env::split_paths(&usual));
    Ok(std::env::join_paths(folders)?)
}

/// The secret that apps need to open windows on this display.
struct Key {
    display: u32,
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
        let secret: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
        tell_xauth(&format!("add :{display} . {secret}\n"));
        Ok(Self {
            display,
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
        eprintln!("Could not run xauth, so apps started outside this desktop can't use it");
    }
}
