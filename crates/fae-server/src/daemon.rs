//! One address for all desktops of one person, for them and for those whom they allow in. It is a program
//! of that person like any other, so it needs no administrator.
//!
//! To clients it looks like the managed service, which runs desktops for everyone with an account.

use crate::desktop::account::own_name;
use crate::desktop::audit::Audit;
use crate::desktop::certificates::Files;
use crate::desktop::linux as system;
use crate::desktop::network;
use crate::desktop::records::Record;
use crate::desktop::remote::{FAREWELL, Host, PATIENCE, Remote, Stranger, other_version, pass_on};
use crate::desktop::strangers::{Origin, Place};
use crate::desktop::{self, Desktop, Options, Size, Which};
use crate::identity::changing::{self, Change};
use crate::identity::people::{self, Known};
use crate::identity::signing_in::{self, Line, Outcome};
use crate::identity::{self, Proven, Way};
use crate::service::people::log_in;
use crate::service::person::Person;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use fae_protocol::link::Fingerprint;
use fae_protocol::{
    Load, OwnDesktop, Received, SignIn, Spot, ToClient, ToServer, VERSION, receive_first,
    receive_from_client, send,
};
use fae_web::{Call, Pages, Status};
use rustls::pki_types::CertificateDer;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::io::{self, BufRead, BufReader, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::UnixStream;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc;
use tokio::task::spawn_blocking;
use tokio::time::timeout;

/// Its folder is next to those of the desktops. No desktop can have a name with a dot.
const FOLDER: &str = ".daemon";

const ABOUT: &str = "daemon.json";

/// How long signing in and opening a desktop may take.
const SIGNING_IN: Duration = Duration::from_secs(5 * 60);

/// How long it may take to end.
const ENDING: Duration = Duration::from_secs(15);

/// The file with the settings, for the next time.
const FILE: &str = "service.toml";

/// The port that it uses unless someone chooses another.
const PORT: u16 = fae_protocol::names::OWN_DAEMON;

/// How others reach it.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub port: u16,
    /// What browsers get instead of a certificate that nobody vouches for.
    pub certificate: Option<Files>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            port: PORT,
            certificate: None,
        }
    }
}

impl Settings {
    pub fn load() -> Result<Self, String> {
        let text = identity::read_own(FILE)?.unwrap_or_default();
        toml::from_str(&text).map_err(|reason| format!("Can't use {FILE}: {reason}"))
    }

    pub fn save(&self) -> Result<(), String> {
        let text = toml::to_string(self).expect("it has only plain data");
        identity::write_own(FILE, Some(&text))
    }
}

/// One that is running.
#[derive(Serialize, Deserialize)]
pub struct Daemon {
    /// The person whose desktops these are.
    pub account: String,
    pub computer: String,
    pub port: u16,
    pub fingerprint: Fingerprint,
    process: u32,
}

/// The page where people sign in with a browser, which providers have to know.
pub fn page() -> Result<String, String> {
    let port = Settings::load()?.port;
    Ok(match crate::service::is_running() {
        true => format!("https://{}/", system::computer()),
        false => format!("https://{}:{port}/", system::computer()),
    })
}

/// Returns the one that is running, if there is one.
pub fn find() -> Result<Option<Daemon>, String> {
    let record = Record::new(FOLDER)?;
    let about = record.is_running().then(|| record.folder.join(ABOUT));
    let about = about.and_then(|about| std::fs::read(about).ok());
    Ok(about.and_then(|about| serde_json::from_slice(&about).ok()))
}

/// Starts it in the background, with a command that calls [`serve`], and waits until people can
/// sign in.
pub fn start(settings: &Settings, mut fae: Command) -> Result<Daemon, String> {
    let problem = |reason| format!("Can't start your service: {reason}");
    let mut child = fae
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .current_dir("/")
        .spawn()
        .map_err(problem)?;
    let settings = serde_json::to_vec(settings).map_err(|reason| reason.to_string())?;
    // If this fails the process has ended, which the answer below shows.
    let _ = child
        .stdin
        .take()
        .expect("it is piped")
        .write_all(&settings);
    let mut answer = String::new();
    let mut output = BufReader::new(child.stdout.take().expect("it is piped"));
    output.read_line(&mut answer).map_err(problem)?;
    serde_json::from_str(&answer)
        .unwrap_or_else(|_| Err("Your service stopped before it was ready".into()))
}

/// Ends it. Desktops keep running.
pub fn stop() -> Result<(), String> {
    let running = find()?.ok_or("Your service isn't running")?;
    let record = Record::new(FOLDER)?;
    system::ask_to_end(running.process, &record)
        .map_err(|reason| format!("Can't stop your service: {reason}"))?;
    let started = Instant::now();
    while record.is_running() {
        if started.elapsed() > ENDING {
            return Err("Your service hasn't stopped yet".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// Lets its person sign in until this program is asked to end. Gets the settings from standard
/// input, and answers once on standard output. `serve_desktop` is the argument with which `fae` runs
/// a desktop.
pub fn serve(serve_desktop: &'static str) {
    if let Err(reason) = run(serve_desktop) {
        log!("{reason}");
        // Later, nobody reads this any more.
        answer(&Err(reason));
    }
}

fn answer(answer: &Result<Daemon, String>) {
    let text = serde_json::to_string(answer).expect("it has only plain data");
    let _ = writeln!(io::stdout(), "{text}");
}

fn run(serve_desktop: &'static str) -> Result<(), String> {
    let Settings { port, certificate } =
        serde_json::from_reader(io::stdin()).map_err(|reason| reason.to_string())?;
    let record = Record::new(FOLDER)?;
    let claim = record.claim()?;
    let _claim = claim.ok_or("Your service is running already")?;
    // If the last one didn't end well, this names a process that is something else by now.
    let _ = std::fs::remove_file(record.folder.join(ABOUT));
    let certificates = Arc::new(identity::certificates(certificate)?);
    let socket = network::open_port(port).map_err(|reason| match reason.kind() {
        ErrorKind::AddrInUse => {
            format!("Another program uses port {port}. Choose another one with `fae service start --port 9443`")
        }
        _ => format!("Can't use port {port}: {reason}"),
    })?;
    let own = system::computer();
    let about = Daemon {
        account: own_name(),
        computer: certificates.name(&own).unwrap_or(own),
        port,
        fingerprint: certificates.fingerprint(),
        process: std::process::id(),
    };
    let problem = |reason: io::Error| reason.to_string();
    let audit = Audit::in_file(desktop::audit_file()?, None, &about.account);
    let door = Arc::new(Door {
        account: about.account.clone(),
        signing_in: signing_in::Door::new(about.fingerprint),
        audit,
        fae: std::env::current_exe().map_err(problem)?,
        serve_desktop,
    });
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|reason| format!("Can't start: {reason}"))?;
    let log = record.create("log")?;
    runtime.block_on(async {
        let mut ends = signal(SignalKind::terminate()).map_err(problem)?;
        let remote = Remote::listen(socket, certificates, identity::of_people(), Shared(door));
        let remote = remote.map_err(|reason| format!("Can't accept connections: {reason}"))?;
        let farewell = remote.farewell();
        let _finish = remote.accept();
        let text = serde_json::to_vec(&about).map_err(|reason| reason.to_string())?;
        record.create(ABOUT)?.write_all(&text).map_err(problem)?;
        answer(&Ok(about));
        // It runs on when the terminal closes. This only fails if it is already so.
        let _ = rustix::process::setsid();
        system::send_errors_to(log).map_err(problem)?;
        system::send_output_to_errors().map_err(problem)?;
        ends.recv().await;
        farewell.await;
        Ok(())
    })
}

struct Door {
    account: String,
    signing_in: signing_in::Door,
    audit: Audit,
    /// Where the program is, which can't be found out any more once an update has replaced it.
    fae: PathBuf,
    serve_desktop: &'static str,
}

#[derive(Clone)]
struct Shared(Arc<Door>);

impl Host for Shared {
    fn pages(&self, person: &Stranger) -> Pages<'static> {
        Pages {
            main: signing_in::Ways::page(person).into(),
            console: Some(fae_web::CONSOLE),
        }
    }

    async fn answer_call(&self, call: &Call, _: &Stranger) -> (Status, String) {
        let answer = |status, reason: &str| (status, json!({ "problem": reason }).to_string());
        let token = call.token.as_ref();
        let token = token.and_then(|token| URL_SAFE_NO_PAD.decode(token).ok());
        let Some(token) = token.filter(|token| !token.is_empty()) else {
            return answer(Status::Unknown, "Sign in first.");
        };
        let account = self.0.account.clone();
        let (path, body) = (call.path.clone(), call.body.clone());
        let done = in_background(move || {
            let Some(proven) = signing_in::recognize(&token)? else {
                return Ok(Err(Status::Unknown));
            };
            let people = identity::everyone()?;
            let known = people.know(&proven, &account);
            if known.name != account || people.has_blocked(&known) {
                return Ok(Err(Status::NotAllowed));
            }
            Ok(Ok(match (path.as_str(), body) {
                ("/api/status", None) => json!({
                    "you": account,
                    "isOwn": true,
                    "mayAdminister": true,
                    "servers": [],
                }),
                ("/api/people", None) => changing::status(&page()?)?,
                ("/api/people", Some(body)) => {
                    let change: Change =
                        serde_json::from_slice(&body).map_err(|reason| reason.to_string())?;
                    change.make()?;
                    json!({})
                }
                _ => return Ok(Err(Status::NotFound)),
            }))
        });
        match done.await {
            Ok(Ok(about)) => (Status::Fine, about.to_string()),
            Ok(Err(Status::Unknown)) => answer(
                Status::Unknown,
                "Your session has expired. Please sign in again.",
            ),
            Ok(Err(Status::NotAllowed)) => {
                let reason = format!("Only {} can change this.", self.0.account);
                answer(Status::NotAllowed, &reason)
            }
            Ok(Err(status)) => answer(status, "There is nothing here."),
            Err(reason) => answer(Status::Wrong, &reason),
        }
    }

    async fn serve(
        &self,
        from: &mut (impl AsyncRead + Unpin + Send),
        to: &mut (impl AsyncWrite + Unpin + Send),
        person: Stranger,
        place: Place,
    ) -> Option<Place> {
        let first = match timeout(PATIENCE, receive_first(from)).await {
            Ok(Ok(Some(first))) => first,
            _ => return Some(place),
        };
        let has_desktop = AtomicBool::new(false);
        let (say, said) = mpsc::channel(4);
        let listening = async {
            loop {
                let message = if has_desktop.load(Ordering::Relaxed) {
                    receive_from_client(from).await
                } else {
                    receive_first(from).await
                };
                let Ok(Some(message)) = message else {
                    return;
                };
                if say.send(message).await.is_err() {
                    return std::future::pending().await;
                }
            }
        };
        let mut place = Some(place);
        let talking = async {
            let mut visit = Visit {
                door: Arc::clone(&self.0),
                origin: person.origin,
                certificates: &person.certificates,
                said,
                to,
            };
            let opening = visit.open(first, || place = None);
            match timeout(SIGNING_IN, opening).await {
                Ok(Ok(None)) => {}
                Ok(Ok(Some(desktop))) => {
                    has_desktop.store(true, Ordering::Relaxed);
                    visit.pass_on(desktop).await;
                }
                Ok(Err(reason)) => {
                    let refused = ToClient::Refused(&reason).to_bytes();
                    let _ = timeout(FAREWELL, send(visit.to, &refused)).await;
                }
                Err(_) => {}
            }
        };
        tokio::select! {
            () = listening => {}
            () = talking => {}
        }
        place
    }
}

/// One connection.
struct Visit<'a, T> {
    door: Arc<Door>,
    origin: Origin,
    certificates: &'a [CertificateDer<'static>],
    /// What the client says after its first message. This can stop waiting for it at any time,
    /// which reading the connection itself can't.
    said: mpsc::Receiver<Received>,
    to: &'a mut T,
}

impl<T: AsyncWrite + Unpin + Send> Line for Visit<'_, T> {
    async fn tell(&mut self, message: &ToClient<'_>) -> Result<(), String> {
        let sent = send(self.to, &message.to_bytes()).await;
        sent.map_err(|reason| reason.to_string())
    }

    /// There is no desktop yet that could say that it is still there.
    async fn next(&mut self) -> Result<Received, String> {
        loop {
            let message = self.said.recv().await.ok_or("They left")?;
            if !matches!(message.to_server(), Ok(Some(ToServer::AreYouThere))) {
                return Ok(message);
            }
            self.tell(&ToClient::Here).await?;
        }
    }
}

impl<T: AsyncWrite + Unpin + Send> Visit<'_, T> {
    /// Signs someone in, and brings them to the desktop that they choose. Calls `not_a_stranger` in
    /// between. None if they have gone to the page of their provider.
    async fn open(
        &mut self,
        first: Received,
        not_a_stranger: impl FnOnce(),
    ) -> Result<Option<UnixStream>, String> {
        let sign_in = match first.to_server() {
            Ok(Some(ToServer::SignIn(sign_in))) => sign_in,
            // There are none. The client doesn't ask again.
            Ok(Some(ToServer::JoinRooms(_))) => return Err("There are no chat rooms here".into()),
            _ => {
                let reason = "This address is for signing in. Links to desktops don't work here.";
                return Err(reason.into());
            }
        };
        if sign_in.version != VERSION {
            return Err(other_version("computer", sign_in.version));
        }
        let Some((proven, token)) = self.sign_in(sign_in).await? else {
            return Ok(None);
        };
        not_a_stranger();
        let owner = self.door.account.clone();
        let (known, desktops) = {
            let proven = proven.clone();
            in_background(move || offered(&proven, &owner)).await?
        };
        let is_owner = known.name == self.door.account;
        let listed = desktops.iter().map(|desktop| {
            let name = desktop.name.as_ref().map(ToString::to_string);
            OwnDesktop {
                display: desktop.display,
                name: name.unwrap_or_default().into(),
                program: desktop.program.as_str().into(),
                server: "".into(),
            }
        });
        self.tell(&ToClient::SignedIn {
            token: &token,
            desktops: listed.collect(),
            missing: Vec::new(),
            load: Load::default(),
            pools: Vec::new(),
        })
        .await?;
        let choice = self.next().await?;
        let display = match choice.to_server() {
            Ok(Some(ToServer::OpenDesktop(Spot { display, .. }))) => display,
            Ok(Some(ToServer::StartDesktop { .. })) if !is_owner => {
                return Err(format!(
                    "Only {} can start desktops here",
                    self.door.account
                ));
            }
            Ok(Some(ToServer::StartDesktop {
                width,
                height,
                name,
                ..
            })) => {
                let options = Options {
                    display: None,
                    name: match name {
                        "" => None,
                        name => Some(name.parse()?),
                    },
                    size: Size::nearest(width.into(), height.into()),
                    gpu: None,
                    port: Some(0),
                    certificate: None,
                    command: Vec::new(),
                    container: None,
                    is_app: false,
                    keeps_monitor: false,
                    screenshot: None,
                    is_managed: false,
                    owner: None,
                };
                let door = Arc::clone(&self.door);
                let starting =
                    in_background(move || start_desktop(&options, &door.fae, door.serve_desktop));
                self.wait_for(starting).await?.display
            }
            _ => return Err("The client didn't choose a desktop".into()),
        };
        let origin = self.origin.to_string().parse().expect("it is one");
        let desktop = in_background(move || {
            let mut desktop = desktop::connect(Some(&Which::Display(display)))
                .map_err(|_| format!("Desktop {display} was closed"))?;
            // The desktop decides itself what they may do.
            desktop::introduce(&mut desktop, origin, false, Some(&proven))
                .and_then(|()| desktop.set_nonblocking(true))
                .map_err(|reason| format!("Can't connect to the desktop: {reason}"))?;
            Ok(desktop)
        })
        .await?;
        self.tell(&ToClient::OpenedDesktop(display.into())).await?;
        let desktop = UnixStream::from_std(desktop).map_err(|reason| reason.to_string())?;
        Ok(Some(desktop))
    }

    /// Finds out who someone is. Returns what they can come back with, too.
    async fn sign_in(&mut self, request: SignIn<'_>) -> Result<Option<(Proven, Vec<u8>)>, String> {
        let (door, origin) = (Arc::clone(&self.door), self.origin);
        let certificates = self.certificates;
        let signing_in = &door.signing_in;
        let outcome = signing_in
            .sign_in(self, request, certificates, origin)
            .await;
        let about = match &outcome {
            Ok(Outcome::Left) => return Ok(None),
            Ok(Outcome::SignedIn { proven, .. }) => {
                json!({ "address": origin.to_string(), "person": proven.name, "way": proven.way })
            }
            Err(reason) => json!({ "address": origin.to_string(), "reason": reason }),
        };
        let what = match &outcome {
            Ok(Outcome::SignedIn { is_recognized, .. }) if *is_recognized => "recognized",
            Ok(_) => "signed in",
            Err(_) => "sign-in refused",
        };
        self.door.audit.write(what, about);
        Ok(match outcome? {
            Outcome::SignedIn {
                proven, credential, ..
            } => Some((proven, credential)),
            Outcome::Left => None,
        })
    }

    /// The same while something takes its time.
    async fn wait_for<R>(
        &mut self,
        what: impl Future<Output = Result<R, String>>,
    ) -> Result<R, String> {
        let mut what = std::pin::pin!(what);
        loop {
            tokio::select! {
                result = &mut what => return result,
                Some(message) = self.said.recv() => {
                    if matches!(message.to_server(), Ok(Some(ToServer::AreYouThere))) {
                        self.tell(&ToClient::Here).await?;
                    }
                }
            }
        }
    }

    /// Passes on what the person and their desktop say, until one of them ends it.
    async fn pass_on(&mut self, desktop: UnixStream) {
        let (mut from_desktop, mut to_desktop) = desktop.into_split();
        let speaking = async {
            while let Some(message) = self.said.recv().await {
                if send(&mut to_desktop, &message.into_bytes()).await.is_err() {
                    // What it said last may still be on its way to the person.
                    return std::future::pending().await;
                }
            }
        };
        tokio::select! {
            () = speaking => {}
            // It fails when either side has gone.
            _ = pass_on(&mut from_desktop, self.to) => {}
        }
    }
}

/// Everything here that uses the disk or the processor for a while.
async fn in_background<R: Send + 'static>(
    what: impl FnOnce() -> Result<R, String> + Send + 'static,
) -> Result<R, String> {
    let done = spawn_blocking(what).await;
    done.unwrap_or_else(|reason| Err(reason.to_string()))
}

/// Who someone is to the owner, and which desktops they may open.
fn offered(proven: &Proven, owner: &str) -> Result<(Known, Vec<Desktop>), String> {
    let people = identity::everyone()?;
    let known = people.know(proven, owner);
    if people.has_blocked(&known) {
        return Err("You are blocked here".into());
    }
    let mut desktops = desktop::list()?;
    desktops.retain(|desktop| {
        let name = desktop.name.as_ref().map(ToString::to_string);
        let place = people::Place {
            display: desktop.display,
            name: name.as_deref(),
        };
        people.may_open(&known, owner, place)
    });
    if known.name != owner && desktops.is_empty() {
        let who = if proven.way == Way::Guest {
            "Guests are"
        } else {
            "You are"
        };
        return Err(format!(
            "{who} not allowed in any of the desktops that {owner} has now"
        ));
    }
    Ok((known, desktops))
}

/// Starts one through the person's login shell, so that their settings apply, as with SSH. The
/// service itself may have been started by something that knows none of them.
fn start_desktop(options: &Options, fae: &Path, serve_desktop: &str) -> Result<Desktop, String> {
    // From the account, because `cron` says /bin/sh to everyone.
    let person = Person::find(&own_name()).ok_or("Can't find your account")?;
    let mut command = Command::new(&person.shell);
    let path = fae.display().to_string().replace('\'', r"'\''");
    log_in(
        &mut command,
        &person.shell,
        &format!("'{path}' {serve_desktop}"),
    );
    command
        .env("SHELL", &person.shell)
        .current_dir(&person.home)
        .stderr(Stdio::null());
    let (desktop, mut process) = desktop::launch(options, &mut command)?;
    std::thread::spawn(move || process.wait());
    Ok(desktop)
}
