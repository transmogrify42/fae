//! The part that runs as root: finds out who someone is, and starts desktops as them.

use super::pam::Pam;
use super::tokens::Tokens;
use super::{ACCOUNT, AUDIT, SOCKET, STATE, limits, people};
use crate::desktop::account::Person;
use crate::desktop::audit::Audit;
use crate::desktop::policies::{Action, Policies, Subject, Verdict};
use crate::desktop::{self, Desktop, Grant, Options, Origin, Size};
use fae_protocol::names::Name;
use fae_protocol::{Access, OwnDesktop, Received, ToClient, ToServer, receive_first, send};
use serde_json::json;
use std::cell::RefCell;
use std::fs::{self, DirBuilder, Permissions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::IpAddr;
use std::os::fd::OwnedFd;
use std::os::unix::fs::{PermissionsExt, chown};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;

/// The longest line for the audit log that a desktop can send.
const LONGEST: u64 = 16 << 10;

/// The most that the list of someone's desktops can take.
const LONGEST_LIST: u64 = 1 << 20;

/// Why a token from before doesn't work.
const EXPIRED: &str = "You were signed out. Sign in again.";

/// Waits for people who want to sign in, and starts `fae` with these arguments for each. That
/// calls [`login_one`].
pub fn login(arguments: &[&str]) -> Result<(), String> {
    if !rustix::process::geteuid().is_root() {
        return Err("Only root can sign other people in".into());
    }
    let front = Person::find(ACCOUNT);
    let front = front.ok_or_else(|| {
        format!("There is no account called {ACCOUNT}. `fae service setup` makes one")
    })?;
    let problem = |what: &str| {
        let what = what.to_owned();
        move |reason: std::io::Error| format!("Can't use {what}: {reason}")
    };
    let folder = |path: &str, mode| {
        DirBuilder::new()
            .recursive(true)
            .create(path)
            .and_then(|()| fs::set_permissions(path, Permissions::from_mode(mode)))
            .map_err(problem(path))
    };
    folder("/run/fae", 0o755)?;
    folder(STATE, 0o700)?;
    folder("/var/log/fae", 0o700)?;
    let _ = fs::remove_file(SOCKET);
    let listener = UnixListener::bind(SOCKET).map_err(problem(SOCKET))?;
    chown(SOCKET, Some(0), Some(front.gid)).map_err(problem(SOCKET))?;
    fs::set_permissions(SOCKET, Permissions::from_mode(0o660)).map_err(problem(SOCKET))?;
    let fae = std::env::current_exe().map_err(problem("the fae command"))?;
    log!("People can sign in");
    for stream in listener.incoming() {
        let started = stream.and_then(|stream| {
            // Others in the same group can open the socket too.
            let peer = rustix::net::sockopt::socket_peercred(&stream)?;
            if ![0, front.uid].contains(&peer.uid.as_raw()) {
                return Ok(());
            }
            let mut child = Command::new(&fae)
                .args(arguments)
                .stdin(OwnedFd::from(stream))
                .stdout(Stdio::null())
                // It can outlive this one, with a desktop.
                .spawn()?;
            std::thread::spawn(move || child.wait());
            Ok(())
        });
        if let Err(reason) = started {
            log!("Can't sign someone in: {reason}");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    Ok(())
}

/// Signs one person in, whose connection is standard input, and brings them to a desktop. If it
/// starts one, this returns when that ends. `serve` and `relay` are the arguments with which
/// `fae` runs a desktop, or passes on a connection to one.
pub fn login_one(serve: &str, relay: &str) -> Result<(), String> {
    let stream = rustix::stdio::stdin().try_clone_to_owned();
    let stream = stream.map_err(|reason| format!("There is nobody to sign in: {reason}"))?;
    // Programs that this starts must not get it by accident.
    let nothing = fs::File::open("/dev/null").map_err(|reason| reason.to_string())?;
    rustix::stdio::dup2_stdin(&nothing).map_err(|reason| reason.to_string())?;
    let line = Rc::new(RefCell::new(Line::new(stream.into())?));
    let result = sign_in(&line, serve, relay);
    if let Err(reason) = &result {
        log!("Someone couldn't sign in or open a desktop: {reason}");
        line.borrow_mut().send(&ToClient::Refused(reason));
    }
    Ok(())
}

/// The connection to someone.
struct Line {
    runtime: tokio::runtime::Runtime,
    /// None once a desktop has it.
    stream: Option<tokio::net::UnixStream>,
}

impl Line {
    fn new(stream: UnixStream) -> Result<Self, String> {
        let problem = |reason: std::io::Error| format!("Can't use the connection: {reason}");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(problem)?;
        stream.set_nonblocking(true).map_err(problem)?;
        let stream = {
            let _running = runtime.enter();
            tokio::net::UnixStream::from_std(stream).map_err(problem)?
        };
        Ok(Self {
            runtime,
            stream: Some(stream),
        })
    }

    /// Fails if they have gone.
    fn receive(&mut self) -> Result<Received, String> {
        let stream = self.stream.as_mut().ok_or("A desktop has the connection")?;
        let received = self.runtime.block_on(receive_first(stream));
        let received = received.map_err(|reason| reason.to_string())?;
        received.ok_or_else(|| "The connection has ended".into())
    }

    /// If this fails, so does what follows.
    fn send(&mut self, message: &ToClient) {
        if let Some(stream) = &mut self.stream {
            let _ = self.runtime.block_on(send(stream, &message.to_bytes()));
        }
    }

    fn ask(&mut self, text: &str, is_secret: bool) -> Option<String> {
        self.send(&ToClient::Question { text, is_secret });
        match self.receive().ok()?.to_server() {
            Ok(Some(ToServer::Answer(answer))) => Some(answer.to_owned()),
            _ => None,
        }
    }

    /// Gives the connection to a program.
    fn give(&mut self) -> Result<OwnedFd, String> {
        let stream = self.stream.take().ok_or("A desktop has the connection")?;
        let stream = stream.into_std().map_err(|reason| reason.to_string())?;
        let given = stream.set_nonblocking(false);
        given.map_err(|reason| reason.to_string())?;
        Ok(stream.into())
    }
}

/// Someone who has signed in.
struct SignedIn<'a> {
    pam: Pam,
    person: Person,
    grant: Grant,
    origin: Origin,
    line: &'a Rc<RefCell<Line>>,
}

fn sign_in(line: &Rc<RefCell<Line>>, serve: &str, relay: &str) -> Result<(), String> {
    let first = line.borrow_mut().receive()?;
    let Ok(Some(ToServer::ComesFrom(address))) = first.to_server() else {
        return Err("The service didn't say where this person is".into());
    };
    let origin: IpAddr = address.parse().map_err(|_| "That is no IP address")?;
    let origin = Origin::from(origin);
    let second = line.borrow_mut().receive()?;
    let Ok(Some(ToServer::SignIn { account, token, .. })) = second.to_server() else {
        return Err("The client didn't sign in".into());
    };
    let tokens = Tokens::new(Path::new(STATE))?;
    let (pam, person) = check(line, &tokens, account, token, origin).inspect_err(|reason| {
        // They may have typed their password in the wrong place, so a name that isn't an
        // account stays out of the log.
        let known = Person::find(account).map(|person| person.account.name);
        let audit = Audit::in_file(AUDIT.into(), None, known.as_deref().unwrap_or(""));
        let about = json!({ "address": origin.to_string(), "reason": reason });
        audit.write("sign-in refused", about);
    })?;
    let token = if token.is_empty() {
        tokens.make(&person.account.name, person.uid)?
    } else {
        token.to_vec()
    };
    let own = Audit::in_file(AUDIT.into(), None, &person.account.name);
    own.write("signed in", json!({ "address": origin.to_string() }));

    let fae = std::env::current_exe().map_err(|reason| reason.to_string())?;
    let desktops = list(&person, &fae)?;
    let offered = desktops.iter().map(|desktop| OwnDesktop {
        display: desktop.display,
        name: desktop
            .name
            .as_ref()
            .map_or(String::new(), ToString::to_string)
            .into(),
        program: desktop.program.as_str().into(),
    });
    line.borrow_mut().send(&ToClient::SignedIn {
        token: &token,
        desktops: offered.collect(),
    });
    let choice = line.borrow_mut().receive()?;
    let grant = Grant {
        name: person.account.name.clone(),
        access: Access::Owner,
    };
    let signed_in = SignedIn {
        pam,
        person,
        grant,
        origin,
        line,
    };
    match choice.to_server() {
        Ok(Some(ToServer::OpenDesktop(display))) => {
            let desktop = desktops.iter().find(|desktop| desktop.display == display);
            let desktop = desktop.ok_or_else(|| format!("Desktop {display} was closed"))?;
            signed_in.join(desktop)?;
            signed_in.pass_on(display, &fae, relay)
        }
        Ok(Some(ToServer::StartDesktop {
            width,
            height,
            name,
        })) => {
            let name = match name {
                "" => None,
                name => Some(name.parse()?),
            };
            let size = Size::nearest(width.into(), height.into());
            signed_in.start(size, name, &fae, serve, relay)
        }
        _ => Err("The client didn't choose a desktop".into()),
    }
}

/// Finds out who someone is.
fn check(
    line: &Rc<RefCell<Line>>,
    tokens: &Tokens,
    account: &str,
    token: &[u8],
    origin: Origin,
) -> Result<(Pam, Person), String> {
    let asking = Rc::clone(line);
    let ask = Box::new(move |text: &str, is_secret| asking.borrow_mut().ask(text, is_secret));
    let address = origin.to_string();
    let (pam, uid) = if token.is_empty() {
        let mut pam = Pam::start(account, Some(&address), ask)?;
        // Which part of it is wrong is nobody's business.
        pam.authenticate()
            .map_err(|_| "Wrong username or password. Try again.")?;
        pam.check_account()?;
        (pam, None)
    } else {
        let (account, uid) = tokens.find(token).ok_or(EXPIRED)?;
        let mut pam = Pam::start(&account, Some(&address), ask)?;
        // It may be locked or have expired since.
        pam.check_account()?;
        (pam, Some(uid))
    };
    let person = Person::find(&pam.account()?).ok_or("This account doesn't exist here")?;
    if person.uid == 0 {
        return Err("You can't sign in as root. Use your own username.".into());
    }
    if uid.is_some_and(|uid| uid != person.uid) {
        return Err(EXPIRED.into());
    }
    Ok((pam, person))
}

/// Lists someone's desktops. This runs as them, because it reads what is in their home.
fn list(person: &Person, fae: &Path) -> Result<Vec<Desktop>, String> {
    let mut command = people::command(person, fae);
    let child = command
        .args(["list", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn();
    let mut child = child.map_err(|reason| format!("Can't run fae as you: {reason}"))?;
    let output = child.stdout.take().expect("the output is piped");
    let mut text = Vec::new();
    let read = output.take(LONGEST_LIST).read_to_end(&mut text);
    let _ = child.wait();
    read.map_err(|reason| reason.to_string())?;
    serde_json::from_slice(&text).map_err(|_| "Can't list your desktops".into())
}

impl SignedIn<'_> {
    fn subject(&self) -> Subject<'_> {
        Subject {
            who: &self.grant,
            origin: Some(self.origin),
            groups: &self.person.account.groups,
        }
    }

    fn audit(&self, desktop: Option<u32>) -> Audit {
        Audit::in_file(AUDIT.into(), desktop, &self.person.account.name)
    }

    /// Fails if the policies don't let this person do something, and writes that down.
    fn obey(
        &self,
        verdict: Verdict,
        desktop: Option<u32>,
        action: &str,
        reason: String,
    ) -> Result<(), String> {
        if verdict.is_allowed {
            return Ok(());
        }
        let about = json!({
            "address": self.origin.to_string(),
            "action": action,
            "policies": verdict.because,
        });
        self.audit(desktop).write("denied", about);
        Err(verdict.message.unwrap_or(reason))
    }

    /// The desktop asks the policies too, but runs as its owner, who could change it.
    fn join(&self, desktop: &Desktop) -> Result<(), String> {
        let name = desktop.name.as_ref().map(ToString::to_string);
        let account = &self.person.account.name;
        let policies = Policies::of_administrator(account, desktop.display, name.as_deref())?;
        let verdict = policies.decide(&self.subject(), Action::Join, 0);
        let reason = "Your administrator's policies don't let you open this desktop".into();
        self.obey(verdict, Some(desktop.display), Action::Join.name(), reason)
    }

    /// Lets a program that runs as this person connect them to their desktop.
    fn pass_on(&self, display: u32, fae: &Path, relay: &str) -> Result<(), String> {
        let connection = self.line.borrow_mut().give()?;
        self.opened(&connection, display)?;
        let answers = connection
            .try_clone()
            .map_err(|reason| reason.to_string())?;
        let mut command = people::command(&self.person, fae);
        let relay = command
            .args([
                relay,
                "--from",
                &self.origin.to_string(),
                &display.to_string(),
            ])
            .stdin(connection)
            .stdout(answers)
            .spawn();
        let mut relay = relay.map_err(|reason| format!("Can't run fae as you: {reason}"))?;
        std::thread::spawn(move || relay.wait());
        Ok(())
    }

    /// Tells them which desktop it is now, before that says anything itself.
    fn opened(&self, connection: &OwnedFd, display: u32) -> Result<(), String> {
        let connection = connection.try_clone().map(fs::File::from);
        connection
            .and_then(|mut to| to.write_all(&ToClient::OpenedDesktop(display).to_bytes()))
            .map_err(|reason| format!("The connection has ended: {reason}"))
    }

    /// Starts a desktop, connects this person to it, and stays until it ends.
    fn start(
        mut self,
        size: Size,
        name: Option<Name>,
        fae: &Path,
        serve: &str,
        relay: &str,
    ) -> Result<(), String> {
        let policies = Policies::of_administrator(&self.person.account.name, 0, None)?;
        let account = self.person.account.name.clone();
        let _taken = limits::take(Path::new(STATE), &account, |counts| {
            let verdict = policies.may_start(&self.subject(), counts);
            let reason = "Your administrator's policies don't let you start another desktop".into();
            self.obey(verdict, None, "start", reason)
        })?;
        let environment = self.pam.open_session()?;
        let options = Options {
            display: None,
            name,
            size,
            gpu: None,
            port: Some(0),
            certificate: None,
            command: Vec::new(),
            screenshot: None,
            is_managed: true,
        };
        let path = fae.display().to_string().replace('\'', r"'\''");
        let mut command = people::in_login_shell(&self.person, &format!("'{path}' {serve}"));
        command.envs(environment).stderr(Stdio::piped());
        let (desktop, mut process) = desktop::launch(&options, &mut command)?;
        let audit = self.audit(Some(desktop.display));
        let about = json!({ "address": self.origin.to_string(), "program": desktop.program });
        audit.write("started", about);
        let connected = self
            .join(&desktop)
            .and_then(|()| self.pass_on(desktop.display, fae, relay));
        if let Err(reason) = connected {
            // The desktop is there for the next time.
            self.line.borrow_mut().send(&ToClient::Refused(&reason));
        }
        // Reading ends with the desktop's process, because nothing else has the other end.
        let mut lines = BufReader::new(process.stderr.take().expect("it is piped"));
        let mut line = Vec::new();
        while let Ok(1..) = (&mut lines).take(LONGEST).read_until(b'\n', &mut line) {
            audit.pass_on(&String::from_utf8_lossy(&line));
            line.clear();
        }
        let _ = process.wait();
        audit.write("ended", json!({}));
        Ok(())
    }
}
