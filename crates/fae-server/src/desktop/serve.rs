//! The desktop's own process.

use super::account;
use super::audit::Audit;
use super::certificates::{Certificates, Files};
use super::clippings::Collector;
use super::connections::Connections;
use super::idle::Idle;
use super::network::{self, Port};
use super::noting;
use super::policies::Policies;
use super::portrait;
use super::rate;
use super::recordings::Store;
use super::records::{Claim, Record};
use super::screen::Screen;
use super::system::{self, Open};
use super::viewers::Viewers;
use super::{Desktop, Drawing, Network, Options};
use fae_protocol::ToClient;
use std::error::Error;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How often the managed service hears how its desktops are.
const REPORTS: Duration = Duration::from_secs(10);

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Runs the desktop that [`super::start`] describes on standard input. Answers once on
/// standard output, when the desktop is ready or has failed, and returns when it ends.
pub fn serve() {
    let result = prepare().and_then(|(mut running, record, mut desktop, screenshot)| {
        answer(Ok(&desktop));
        // The answer was the last thing `start` was waiting for.
        system::send_output_to_errors()?;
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
    system::check()?;
    let mut claims = Vec::new();
    if let Some(name) = &options.name {
        let claim = Record::new(name)?.claim()?;
        claims.push(claim.ok_or_else(|| format!("You already have a desktop called {name}"))?);
    }
    let (display, record, of_display) = system::choose_display(options.display)?;
    // Before anything runs, so that a port that is taken is no surprise later.
    let network = options
        .port
        .map(|port| open_network(port, display, options.certificate.clone()));
    let network = network.transpose()?;
    claims.extend(of_display);
    let audit = if options.is_managed {
        Audit::to_service(system::errors()?, display)
    } else {
        Audit::new(display)?
    };
    let log = record.folder.join("log");
    system::send_errors_to(record.create("log")?)?;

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
    Ok((
        socket,
        Arc::new(crate::identity::certificates(certificate)?),
    ))
}

fn describe((socket, certificates): &(Port, Arc<Certificates>)) -> Result<Network> {
    let computer = system::computer();
    let name = certificates.name(&computer);
    Ok(Network {
        computer: name.unwrap_or(computer),
        port: socket.udp.local_addr()?.port(),
        fingerprint: certificates.fingerprint(),
    })
}

/// A desktop and everything that belongs to it. The fields stop in this order.
struct Running {
    /// First, because frozen programs can't end. None if the desktop was open already: whoever sits there
    /// may need it.
    idle: Option<Idle>,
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
        let open = Open::find(display, record)?;
        // Until here, Ctrl+C ends it. From now on it keeps running when the terminal closes.
        let stopping = Arc::new(AtomicBool::new(false));
        system::run_in_background(&stopping, record)?;
        if open.is_some() && (!options.command.is_empty() || options.container.is_some()) {
            return Err(
                format!("Display :{display} is open already, so nothing can start in it").into(),
            );
        }
        let size = open.as_ref().map_or(options.size, Open::size);
        let (wake, input, events) = system::events()?;
        let name = options.name.as_ref().map(ToString::to_string);
        let policies = Policies::load(display, name.as_deref())?;
        let viewers = Viewers::new(size, wake, policies, audit);
        viewers.allow_video(rate::Settings::allowed(Path::new(system::VIDEO))?);
        portrait::find(viewers.clone());
        if options.is_managed {
            let viewers = viewers.clone();
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(REPORTS);
                    viewers.report(REPORTS);
                }
            });
        }
        let is_open = open.is_some();
        let mut started = system::start(open, options, display, record, &viewers, events)?;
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
            is_suspended: false,
            hides_monitor: started.hides_monitor,
            network: network.as_ref().map(describe).transpose()?,
            owner: options.owner.as_ref().map(|owner| owner.name.clone()),
            pid: std::process::id(),
        };
        match Store::open() {
            Ok(store) => {
                viewers.record_into(store, &description.title());
                viewers.send_stills_to(noting::start(viewers.clone(), started.in_front));
            }
            Err(reason) => log!("Recording is off: {reason}"),
        }
        let name = options.name.as_ref().map(ToString::to_string);
        // People see it on cards, which have little room.
        let title = name.clone().unwrap_or_else(|| description.title());
        match Collector::start(viewers.clone(), title, display, name.as_deref()) {
            Ok(history) => viewers.keep_clippings(history),
            Err(reason) => log!("There is no clipboard history: {reason}"),
        }
        let idle = (!is_open).then(|| Idle::start(display, viewers.clone(), Arc::clone(&stopping)));
        let connections = Connections::start(
            record,
            &description,
            network,
            viewers,
            input,
            started.clipboard,
            started.controllers,
        )?;
        let running = Self {
            idle,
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
            let is_suspended = self.idle.as_ref().is_some_and(Idle::is_suspended);
            if size != desktop.size
                || *on_cpu_because != desktop.on_cpu_because
                || is_suspended != desktop.is_suspended
            {
                desktop.size = size;
                desktop.is_suspended = is_suspended;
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
