//! The desktop's own process.

use super::account;
use super::audit::Audit;
use super::certificates::{Certificates, Files};
use super::clipboard::Clipboard;
use super::connections::Connections;
use super::network::{self, Port};
use super::open_screen::{self, OpenScreen};
use super::policies::Policies;
use super::portrait;
use super::programs;
use super::records::{Claim, Record};
use super::screen::{Events, Screen};
use super::viewers::Viewers;
use super::virtual_screen::VirtualScreen;
use super::wayland_screen::{self, WaylandScreen, is_wayland};
use super::x_display::{XDisplay, open_socket};
use super::{Desktop, Drawing, Network, Options, Size};
use fae_protocol::ToClient;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use std::error::Error;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Runs the desktop that [`super::start`] describes on standard input. Answers once on
/// standard output, when the desktop is ready or has failed, and returns when it ends.
pub fn serve() {
    let result = prepare().and_then(|(mut running, record, mut desktop, screenshot)| {
        answer(Ok(&desktop));
        // The answer was the last thing `start` was waiting for.
        rustix::stdio::dup2_stdout(rustix::stdio::stderr())?;
        running.until_it_ends(&record, &mut desktop)?;
        if let Some(path) = screenshot {
            running.screen.screenshot(&path)?;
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
    desktop.drawing = running.screen.drawing();
    desktop
        .on_cpu_because
        .clone_from(&running.screen.streams().gpu.on_cpu_because);
    record.save(&desktop)?;
    Ok((running, record, desktop, options.screenshot))
}

/// Takes the display number asked for, or the first free one from 1. Zero is left for the
/// computer's own screen.
fn choose_display(wanted: Option<u32>) -> Result<(u32, Record, Claim)> {
    let socket = |display| PathBuf::from(format!("/tmp/.X11-unix/X{display}"));
    if let Some(display) = wanted {
        let record = Record::new(display)?;
        let claim = record.claim()?;
        let claim = claim.ok_or_else(|| format!("Fae already has desktop :{display}"))?;
        return Ok((display, record, claim));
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

/// The way into a desktop that is open already.
enum Open {
    X11(Box<open_screen::Open>),
    Wayland(Box<wayland_screen::Open>),
}

impl Open {
    fn find(display: u32, record: &Record) -> Result<Self> {
        let (display, connection) = XDisplay::find(display).map_err(|reason| {
            format!("Display :{display} is open, but Fae can't use it: {reason}")
        })?;
        Ok(if is_wayland(&connection) {
            Self::Wayland(Box::new(WaylandScreen::find(display, connection, record)?))
        } else {
            Self::X11(Box::new(OpenScreen::find(display, connection)))
        })
    }

    fn size(&self) -> Size {
        match self {
            Self::X11(open) => OpenScreen::size(open),
            Self::Wayland(open) => WaylandScreen::size(open),
        }
    }
}

/// A desktop and everything that belongs to it. The fields stop in this order.
struct Running {
    /// None once it has ended.
    connections: Option<Connections>,
    screen: Box<dyn Screen>,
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
        // Someone may have started this one otherwise, like the one on the computer's monitor.
        let open = open_socket(display)
            .is_ok()
            .then(|| Open::find(display, record))
            .transpose()?;
        // Until here, Ctrl+C ends it. From now on it keeps running when the terminal closes. This
        // only fails if it is already so.
        let _ = rustix::process::setsid();
        // Blocking these instead would also block them in the person's programs.
        let stopping = Arc::new(AtomicBool::new(false));
        for signal in [SIGTERM, SIGINT, SIGHUP] {
            signal_hook::flag::register(signal, Arc::clone(&stopping))?;
        }
        if open.is_some() && !options.command.is_empty() {
            return Err(
                format!("Display :{display} is open already, so nothing can start in it").into(),
            );
        }
        let size = open.as_ref().map_or(options.size, Open::size);
        let (wake, woken) = calloop::ping::make_ping()?;
        let (input, inputs) = calloop::channel::channel();
        let events = Events { woken, inputs };
        let name = options.name.as_ref().map(ToString::to_string);
        let policies = Policies::load(display, name.as_deref())?;
        let viewers = Viewers::new(size, wake, policies, audit);
        portrait::find(viewers.clone());
        let is_open = open.is_some();
        let mut started = match open {
            Some(Open::X11(open)) => OpenScreen::start(*open, options, record, &viewers, events)?,
            Some(Open::Wayland(open)) => {
                WaylandScreen::start(*open, options, record, &viewers, events)?
            }
            None => VirtualScreen::start(options, display, record, &viewers, events)?,
        };
        let description = Desktop {
            display,
            name: options.name.clone(),
            program: started.program,
            size,
            renderer: started.screen.streams().gpu.name.clone(),
            drawing: Drawing::OnCpu,
            on_cpu_because: None,
            is_open,
            is_app: options.is_app,
            hides_monitor: started.hides_monitor,
            network: network.as_ref().map(describe).transpose()?,
            owner: options.owner.as_ref().map(|owner| owner.name.clone()),
            pid: rustix::process::getpid().as_raw_nonzero().get(),
        };
        let clipboard = Clipboard::start(started.way_in, viewers.clone())?;
        let connections = Connections::start(
            record,
            &description,
            network,
            viewers,
            input,
            clipboard,
            started.controllers,
        )?;
        let running = Self {
            connections: Some(connections),
            screen: started.screen,
            stopping,
            _claims: claims,
        };
        Ok((running, description))
    }

    fn has_ended(&mut self) -> bool {
        self.stopping.load(Ordering::Relaxed) || self.screen.has_ended()
    }

    fn run_for(&mut self, time: Duration) -> Result<()> {
        let started = Instant::now();
        while started.elapsed() < time && !self.has_ended() {
            self.screen.step()?;
        }
        Ok(())
    }

    fn until_it_ends(&mut self, record: &Record, desktop: &mut Desktop) -> Result<()> {
        while !self.has_ended() {
            self.screen.step()?;
            let streams = self.screen.streams();
            let size = streams.viewers.size();
            let on_cpu_because = &streams.gpu.on_cpu_because;
            if size != desktop.size || *on_cpu_because != desktop.on_cpu_because {
                desktop.size = size;
                desktop.on_cpu_because.clone_from(on_cpu_because);
                // On a full disk, `fae list` shows the old state. The apps matter more.
                if let Err(reason) = record.save(desktop) {
                    log!("Can't write down the desktop's new state: {reason}");
                }
            }
        }
        let stays_open = desktop.is_open && !self.screen.has_ended();
        let reason = if stays_open {
            "The desktop isn't shared any more".into()
        } else if desktop.is_app {
            format!("{} was closed", desktop.program)
        } else {
            "The desktop was closed".into()
        };
        let goodbye = ToClient::Ended(&reason).to_bytes();
        self.screen.streams().viewers.end(goodbye.into());
        // Everyone lets go of their keys and buttons then.
        drop(self.connections.take());
        if stays_open {
            // Otherwise they would stay down for whoever sits there.
            self.screen.step()?;
        }
        log!("Drawing: {}", self.screen.streams().drawing);
        Ok(())
    }
}
