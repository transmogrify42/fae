//! One address for all desktops of one person. It signs them in with a password of its own, and
//! lists, opens and starts their desktops. It is a program of that person like any other, so it
//! needs no administrator.
//!
//! To clients it looks like the managed service, which does this for everyone with an account.

use crate::desktop::account::own_name;
use crate::desktop::audit::Audit;
use crate::desktop::certificates::{Certificates, Files};
use crate::desktop::keys::Keys;
use crate::desktop::linux as system;
use crate::desktop::network;
use crate::desktop::records::Record;
use crate::desktop::remote::{FAREWELL, Host, PATIENCE, Remote, Stranger, other_version, pass_on};
use crate::desktop::strangers::{Origin, Place};
use crate::desktop::{self, Desktop, Options, Size, Which};
use crate::service::people;
use crate::service::person::Person;
use fae_protocol::link::{Fingerprint, Secret};
use fae_protocol::{
    Access, Load, OwnDesktop, Received, SignIn, Spot, ToClient, ToServer, VERSION, receive_first,
    receive_from_client, send,
};
use fae_web::{Certificate, Pages, Theme, Ways};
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

const EXPIRED: &str = "Your session has expired. Please sign in again.";

/// How to start it. These are for the network.
#[derive(Serialize, Deserialize)]
pub struct Settings {
    pub port: u16,
    /// What browsers get instead of a certificate that nobody vouches for.
    pub certificate: Option<Files>,
}

/// One that is running.
#[derive(Serialize, Deserialize)]
pub struct Daemon {
    /// The account that people sign in with.
    pub account: String,
    pub computer: String,
    pub port: u16,
    pub fingerprint: Fingerprint,
    process: u32,
}

/// Returns the one that is running, if there is one.
pub fn find() -> Result<Option<Daemon>, String> {
    let record = Record::new(FOLDER)?;
    let about = record.is_running().then(|| record.folder.join(ABOUT));
    let about = about.and_then(|about| std::fs::read(about).ok());
    Ok(about.and_then(|about| serde_json::from_slice(&about).ok()))
}

pub fn has_password() -> Result<bool, String> {
    Ok(Keys::new(Record::new(FOLDER)?).has_password())
}

/// Changes the password. Everyone who is signed in has to use the new one, but whoever has a
/// desktop open keeps it.
pub fn set_password(password: &str) -> Result<(), String> {
    let record = Record::new(FOLDER)?;
    record.make_folder()?;
    // Whoever signs in is the owner anyway. But tokens of owners would never get too old.
    Keys::new(record).set_password(Some(password), Access::Control)
}

/// Starts it in the background, with a command that calls [`serve`], and waits until people can
/// sign in.
pub fn start(settings: &Settings, mut fae: Command) -> Result<Daemon, String> {
    let problem = |reason| format!("Can't start the daemon: {reason}");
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
        .unwrap_or_else(|_| Err("The daemon stopped before it was ready".into()))
}

/// Ends it. Desktops keep running.
pub fn stop() -> Result<(), String> {
    let running = find()?.ok_or("The daemon isn't running")?;
    let record = Record::new(FOLDER)?;
    system::ask_to_end(running.process, &record)
        .map_err(|reason| format!("Can't stop the daemon: {reason}"))?;
    let started = Instant::now();
    while record.is_running() {
        if started.elapsed() > ENDING {
            return Err("The daemon hasn't stopped yet".into());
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
    let _claim = claim.ok_or("Your daemon is running already")?;
    // If the last one didn't end well, this names a process that is something else by now.
    let _ = std::fs::remove_file(record.folder.join(ABOUT));
    let certificates = Arc::new(Certificates::kept_in(&record.folder, certificate)?);
    let socket = network::open_port(port).map_err(|reason| match reason.kind() {
        ErrorKind::AddrInUse => {
            format!("Another program uses port {port}. Choose another one with --port")
        }
        _ => format!("Can't use port {port}: {reason}"),
    })?;
    let keys = Keys::new(record.clone());
    if !keys.has_password() {
        return Err("Set a password first, with `fae daemon password`".into());
    }
    keys.forget_old();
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
        keys,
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
        let remote = Remote::listen(socket, certificates, None, Shared(door));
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
    keys: Keys,
    audit: Audit,
    /// Where the program is, which can't be found out any more once an update has replaced it.
    fae: PathBuf,
    serve_desktop: &'static str,
}

#[derive(Clone)]
struct Shared(Arc<Door>);

impl Host for Shared {
    fn pages(&self, _: &Stranger) -> Pages<'static> {
        let ways = Ways {
            provider: None,
            certificate: Certificate::NotUsed,
            has_device: false,
            has_kerberos: false,
            has_passwords: true,
        };
        Pages {
            main: fae_web::service_page(None, Theme::default(), &ways).into(),
            console: None,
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
                said,
                to,
            };
            let opening = visit.open(first, || place = None);
            match timeout(SIGNING_IN, opening).await {
                Ok(Ok(desktop)) => {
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
    /// What the client says after its first message. This can stop waiting for it at any time,
    /// which reading the connection itself can't.
    said: mpsc::Receiver<Received>,
    to: &'a mut T,
}

impl<T: AsyncWrite + Unpin> Visit<'_, T> {
    /// Signs someone in, and brings them to the desktop that they choose. Calls `not_a_stranger` in
    /// between.
    async fn open(
        &mut self,
        first: Received,
        not_a_stranger: impl FnOnce(),
    ) -> Result<UnixStream, String> {
        let sign_in = match first.to_server() {
            Ok(Some(ToServer::SignIn(sign_in))) => sign_in,
            // There are none. The client doesn't ask again.
            Ok(Some(ToServer::JoinRooms(_))) => return Err("There are no chat rooms here".into()),
            _ => {
                return Err(
                    "Put your username in front, such as fae://me@server:8443. Links to desktops \
                     don't work here."
                        .into(),
                );
            }
        };
        if sign_in.version != VERSION {
            return Err(other_version("computer", sign_in.version));
        }
        let token = self.sign_in(&sign_in).await?;
        not_a_stranger();
        let desktops = in_background(desktop::list).await?;
        let offered = desktops.iter().map(|desktop| {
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
            desktops: offered.collect(),
            missing: Vec::new(),
            load: Load::default(),
            pools: Vec::new(),
        })
        .await?;
        let choice = self.next().await?;
        let display = match choice.to_server() {
            Ok(Some(ToServer::OpenDesktop(Spot { display, .. }))) => display,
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
            // It asks the policies whether they may.
            desktop::introduce(&mut desktop, origin, false)
                .and_then(|()| desktop.set_nonblocking(true))
                .map_err(|reason| format!("Can't connect to the desktop: {reason}"))?;
            Ok(desktop)
        })
        .await?;
        self.tell(&ToClient::OpenedDesktop(display.into())).await?;
        UnixStream::from_std(desktop).map_err(|reason| reason.to_string())
    }

    /// Finds out whether this is the person whose desktops these are. Returns what they can come back
    /// with.
    async fn sign_in(&mut self, sign_in: &SignIn<'_>) -> Result<Vec<u8>, String> {
        if !sign_in.token.is_empty() {
            let admitted = self.door.keys.admit(sign_in.token);
            let (token, _) = admitted.ok_or(EXPIRED)?;
            return Ok(token.to_vec());
        }
        let account = match sign_in.account {
            "" => self.ask("Username:", false).await?,
            account => account.to_owned(),
        };
        let password = self.ask("Password:", true).await?;
        let (door, origin) = (Arc::clone(&self.door), self.origin);
        let checked = in_background(move || check(&door, account.trim(), &password, origin)).await;
        let about = json!({ "address": origin.to_string(), "reason": checked.as_ref().err() });
        let what = if checked.is_ok() {
            "signed in"
        } else {
            "sign-in refused"
        };
        self.door.audit.write(what, about);
        checked.map(|token| token.to_vec())
    }

    async fn ask(&mut self, text: &str, is_secret: bool) -> Result<String, String> {
        self.tell(&ToClient::Question { text, is_secret }).await?;
        match self.next().await?.to_server() {
            Ok(Some(ToServer::Answer(answer))) => Ok(answer.to_owned()),
            _ => Err("The client didn't answer".into()),
        }
    }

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

fn check(door: &Door, account: &str, password: &str, origin: Origin) -> Result<Secret, String> {
    // Also with a wrong name, so that nobody finds out from the time it takes.
    let password = door.keys.is_password(password, origin)?;
    let password = password.filter(|_| account == door.account);
    let password = password.ok_or("Incorrect username or password.")?;
    let (token, _) = door.keys.admit_with_password(&password, origin)?;
    Ok(token)
}

/// Starts one through the person's login shell, so that their settings apply, as with SSH. The
/// daemon itself may have been started by something that knows none of them.
fn start_desktop(options: &Options, fae: &Path, serve_desktop: &str) -> Result<Desktop, String> {
    // From the account, because `cron` says /bin/sh to everyone.
    let person = Person::find(&own_name()).ok_or("Can't find your account")?;
    let mut command = Command::new(&person.shell);
    let path = fae.display().to_string().replace('\'', r"'\''");
    people::log_in(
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

#[cfg(test)]
mod tests {
    use super::*;
    use fae_protocol::receive;
    use tokio::io::DuplexStream;

    fn door(test: &str) -> (Arc<Door>, PathBuf) {
        let name = format!("fae-daemon-{test}-{}", std::process::id());
        let record = Record {
            folder: std::env::temp_dir().join(name),
        };
        record.make_folder().unwrap();
        let folder = record.folder.clone();
        let audit = Audit::in_file(folder.join("audit.jsonl"), None, "zoe");
        let door = Arc::new(Door {
            account: "zoe".into(),
            keys: Keys::new(record),
            audit,
            fae: PathBuf::new(),
            serve_desktop: "",
        });
        (door, folder)
    }

    /// Someone who signs in, and then leaves. Returns why they couldn't, or their token.
    async fn visit(
        door: &Arc<Door>,
        sign_in: SignIn<'_>,
        answers: &[&str],
    ) -> Result<Vec<u8>, String> {
        let (mut to, mut heard): (DuplexStream, _) = tokio::io::duplex(1 << 20);
        let (say, said) = mpsc::channel(8);
        let read = |message: ToServer| Received::read(&message.to_bytes()).unwrap();
        for answer in answers {
            say.send(read(ToServer::AreYouThere)).await.unwrap();
            say.send(read(ToServer::Answer(answer))).await.unwrap();
        }
        drop(say);
        let origin: std::net::IpAddr = "192.0.2.1".parse().unwrap();
        let result = Visit {
            door: Arc::clone(door),
            origin: origin.into(),
            said,
            to: &mut to,
        }
        .open(read(ToServer::SignIn(sign_in)), || {})
        .await;
        drop(to);
        while let Some(message) = receive(&mut heard).await.unwrap() {
            if let Ok(Some(ToClient::SignedIn { token, .. })) = message.to_client() {
                return Ok(token.to_vec());
            }
        }
        Err(result.unwrap_err())
    }

    #[tokio::test]
    async fn only_its_person_gets_in_and_only_until_the_password_changes() {
        let (door, folder) = door("signing-in");
        let set = |password| door.keys.set_password(Some(password), Access::Control);
        set("longer-password").unwrap();
        let named = |account| SignIn {
            version: VERSION,
            account,
            ..SignIn::default()
        };
        let wrong = Err("Incorrect username or password.".to_owned());
        assert_eq!(visit(&door, named("zoe"), &["another-one"]).await, wrong);
        assert_eq!(
            visit(&door, named("ana"), &["longer-password"]).await,
            wrong
        );
        let token = visit(&door, named(""), &["zoe", "longer-password"]).await;
        let token = token.unwrap();
        let back = || SignIn {
            token: &token,
            ..named("")
        };
        assert_eq!(visit(&door, back(), &[]).await.as_ref(), Ok(&token));
        set("changed-password").unwrap();
        assert_eq!(visit(&door, back(), &[]).await, Err(EXPIRED.into()));
        let events = std::fs::read_to_string(folder.join("audit.jsonl")).unwrap();
        assert_eq!(events.matches("sign-in refused").count(), 2);
        assert!(
            events.contains("signed in")
                && !events.contains("password\"")
                && !events.contains("another-one")
        );
        std::fs::remove_dir_all(folder).unwrap();
    }
}
