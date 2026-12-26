//! The part that runs as root: finds out who someone is, and starts desktops as them.

use super::accounts::{self, Identity};
use super::gateway::{Notes, Server, Servers};
use super::limits::Known;
use super::load::Meter;
use super::notes::{self, Trusted};
use super::orders::{ANNOUNCE, Order, is_resting, program_with};
use super::pam::Pam;
use super::person::{self, Person, password_mark};
use super::pools::{self, Pool};
use super::rooms::Member;
use super::{ACCOUNT, AUDIT, SOCKET, STATE, limits, people as running, profiles};
use super::{Ways, load, now, openid, saml};
use crate::desktop::Account;
use crate::desktop::audit::{self, Audit};
use crate::desktop::policies::{Action, Counts, Duty, Policies, Subject, Verdict};
use crate::desktop::{self, Client, Desktop, Grant, Options, Origin, Size};
use crate::identity::kept::{Kept, make_secret};
use crate::identity::people::{self, People};
use crate::identity::{self, Proven, Way};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use fae_protocol::names::Name;
use fae_protocol::{
    Access, Load, Note, OwnDesktop, Received, SignIn, Spot, ToClient, ToServer, receive_first, send,
};
use openidconnect::url::{Url, form_urlencoded};
use rustls::pki_types::CertificateDer;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::ffi::{OsStr, OsString};
use std::fs::{self, DirBuilder, Permissions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::IpAddr;
use std::os::fd::OwnedFd;
use std::os::unix::fs::{PermissionsExt, chown};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tokio::time::timeout;

/// The longest line for the audit log that a desktop can send.
const LONGEST: u64 = 16 << 10;

/// The most that the list of someone's desktops can take.
const LONGEST_LIST: u64 = 1 << 20;

/// After this long without use, people have to sign in again. Those that someone else vouches for
/// have to after this long in any case, because they may have been removed there.
const LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);

/// After this long they have to in any case.
const LONGEST_SESSION: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How many browsers and clients someone can be signed in with. The oldest have to sign in again.
const SESSIONS: usize = 100;

/// How long someone can take to answer a question.
const ANSWERING: Duration = Duration::from_secs(2 * 60);

/// The addresses that people have for the service are shorter. These are kept for a while.
const LONGEST_ADDRESS: usize = 300;

/// Below this are the accounts of programs.
const FIRST_PERSON: u32 = 1000;

/// How long someone can take on the provider's page.
const SIGNING_IN: Duration = Duration::from_secs(10 * 60);

/// How long someone can take from the provider's answer until the page or the client uses it. The
/// page can ask them something before.
const COMING_BACK: Duration = Duration::from_secs(5 * 60);

const NOT_ROOT: &str = "Root can't sign in here. Use your own account.";

const NO_PROVIDER: &str = "This computer doesn't use single sign-on";

const TOO_LATE: &str = "Your sign-in expired. Please try again.";

/// What people read if the reason is none of their business. The log has it.
const BROKEN: &str = "Sign-in is unavailable. Contact your administrator.";

/// How often to look at what a desktop's programs use.
const MEASURING: Duration = Duration::from_secs(25);

/// Why a token from before doesn't work.
pub(super) const EXPIRED: &str = "Your session has expired. Please sign in again.";

/// Waits for people who want to sign in, and starts `fae` with these arguments for each. That
/// calls [`login_one`].
pub fn login(arguments: &[&OsStr]) -> Result<(), String> {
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
    // Better now than when someone wants to sign in.
    let checked = Ways::load().and_then(|ways| {
        ways.authorities()
            .try_for_each(|authorities| authorities.check_files())?;
        ways.saml.map_or(Ok(()), |settings| settings.check_files())
    });
    if let Err(reason) = checked {
        log!("{reason}");
    }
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
/// `fae` runs a desktop, or passes on a connection to one. `folder` has the service's certificate.
pub fn login_one(serve: &str, relay: &str, folder: &Path) -> Result<(), String> {
    let stream = rustix::stdio::stdin().try_clone_to_owned();
    let stream = stream.map_err(|reason| format!("There is nobody to sign in: {reason}"))?;
    // Programs that this starts must not get it by accident.
    let nothing = fs::File::open("/dev/null").map_err(|reason| reason.to_string())?;
    rustix::stdio::dup2_stdin(&nothing).map_err(|reason| reason.to_string())?;
    let line = Rc::new(RefCell::new(Line::new(stream.into())?));
    let result = sign_in(&line, serve, relay, folder);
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
        let stream = self.stream.as_mut()?;
        let answer = async { timeout(ANSWERING, receive_first(stream)).await };
        match self.runtime.block_on(answer).ok()?.ok()??.to_server() {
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
    who: Grant,
    /// The account's, and those that others vouch for.
    groups: Vec<String>,
    picture: Option<String>,
    is_vouched_for: bool,
    client: Client,
    line: &'a Rc<RefCell<Line>>,
    /// The same person in Fae's own settings.
    known: people::Known,
}

/// What a token stands for.
#[derive(Serialize, Deserialize)]
struct Session {
    account: String,
    /// Another account could get the same name later. Zero if a gateway has no such account.
    uid: u32,
    /// When it was made, in seconds.
    since: u64,
    /// Of a password that they signed in with. It ends when that changes, or is locked.
    password: Option<[u8; 32]>,
    /// None if they signed in with their account's password.
    vouched: Option<Vouched>,
    /// None for the ways that only the managed service has.
    #[serde(default)]
    way: Option<Way>,
}

impl Session {
    /// Several people can share an account.
    fn person(&self) -> &str {
        let vouched = self.vouched.as_ref();
        vouched.map_or(&self.account, |vouched| &vouched.person)
    }

    fn is_of_same(&self, other: &Self) -> bool {
        self.uid == other.uid && self.person() == other.person()
    }
}

/// Makes someone sign in again everywhere, with their own name or their account's. Returns how
/// many places that is.
pub fn sign_out(name: &str) -> Result<usize, String> {
    if !rustix::process::geteuid().is_root() {
        return Err("Only root can sign other people out".into());
    }
    let is_theirs = |session: &Session| session.account == name || session.person() == name;
    Ok(tokens()?.forget(is_theirs, 0))
}

/// Someone who has signed in, for the list of everyone.
pub(crate) struct Seen {
    pub way: Option<Way>,
    pub name: String,
    pub groups: Vec<String>,
    /// In seconds since 1970.
    pub last: u64,
}

pub(crate) fn signed_in() -> Result<Vec<Seen>, String> {
    let all = tokens()?.all::<Session>().into_iter();
    let all = all.map(|(session, last)| {
        let name = session.person().to_owned();
        Seen {
            way: session.way,
            name,
            groups: session.vouched.map_or(Vec::new(), |vouched| vouched.groups),
            last,
        }
    });
    Ok(all.collect())
}

/// Who someone is in Fae's own settings, which can also give them another name and more groups. Fails
/// if they are blocked.
fn known(name: &str, groups: Vec<String>) -> Result<people::Known, String> {
    let settings = identity::of_administrator().map_err(broken)?;
    // Whether others vouch for them makes no difference here, because everyone has an account.
    let proven = Proven {
        groups,
        ..Proven::local(Way::Password, name)
    };
    let known = settings.know(&proven, "");
    if settings.has_blocked(&known) {
        return Err("You are blocked here. Contact your administrator.".into());
    }
    Ok(known)
}

/// The desktops of others that someone may open, and what they may do there.
fn of_others(who: &people::Known) -> Result<Vec<(limits::Known, Access)>, String> {
    let administrator = identity::of_administrator().map_err(broken)?;
    let all = limits::all(Path::new(STATE)).into_iter();
    let open = all.filter(|desktop| desktop.owner != who.name);
    let open = open.filter_map(|desktop| {
        let own = serde_json::from_value::<People>(desktop.open.clone()).unwrap_or_default();
        let place = people::Place {
            display: desktop.display,
            name: Some(desktop.name.as_str()).filter(|name| !name.is_empty()),
        };
        let own = own.under(administrator.clone());
        let known = own.know(&who.proven, &desktop.owner);
        if own.has_blocked(&known) {
            return None;
        }
        let access = own.access(&known, place)?;
        Some((desktop, access))
    });
    Ok(open.collect())
}

fn tokens() -> Result<Kept, String> {
    Kept::new(Path::new(STATE).join("tokens"), LIFETIME)
}

#[derive(Clone, Serialize, Deserialize)]
struct Vouched {
    person: String,
    groups: Vec<String>,
    #[serde(default)]
    picture: Option<String>,
    /// Whether they said that the computer is managed.
    #[serde(default)]
    is_managed: bool,
}

/// What someone uses to sign in.
enum Proof<'a> {
    Password {
        account: &'a str,
    },
    Token(&'a [u8]),
    /// Someone whom the administrator trusts says who they are.
    Identity(Identity),
}

fn sign_in(
    line: &Rc<RefCell<Line>>,
    serve: &str,
    relay: &str,
    folder: &Path,
) -> Result<(), String> {
    let first = line.borrow_mut().receive()?;
    let Ok(Some(ToServer::ComesFrom(address))) = first.to_server() else {
        return Err("The service didn't say where this person is".into());
    };
    let origin: IpAddr = address.parse().map_err(|_| "That is no IP address")?;
    let mut origin = Origin::from(origin);
    let mut next = line.borrow_mut().receive()?;
    let mut chain = Vec::new();
    if let Ok(Some(ToServer::Certificates(certificates))) = next.to_server() {
        chain = certificates
            .into_iter()
            .map(|one| CertificateDer::from(one.to_vec()))
            .collect();
        next = line.borrow_mut().receive()?;
    }
    if let Ok(Some(ToServer::SamlForm(form))) = next.to_server() {
        let page = receive_form(form)?;
        line.borrow_mut().send(&ToClient::SignInAt(&page));
        return Ok(());
    }
    if let Ok(Some(ToServer::Ask(question))) = next.to_server() {
        let question = serde_json::from_str(question).map_err(|reason| reason.to_string())?;
        let (notes, report) = answer(question, origin, &chain)?;
        let mut line = line.borrow_mut();
        line.send(&notes_of(&notes));
        line.send(&ToClient::Report(&report.to_string()));
        return Ok(());
    }
    if let Ok(Some(ToServer::JoinRooms(token))) = next.to_server() {
        let (session, groups) = session_with_groups(token, &Ways::load().map_err(broken)?)?;
        let known = known(session.person(), groups)?;
        let member = serde_json::to_string(&Member {
            person: known.name,
            groups: known.groups,
        });
        let member = member.expect("it has only text");
        line.borrow_mut().send(&ToClient::Report(&member));
        return Ok(());
    }
    let Ok(Some(ToServer::SignIn(SignIn {
        account,
        token,
        return_to,
        response,
        uses_certificate,
        ticket,
        client_port,
        note,
        ..
    }))) = next.to_server()
    else {
        return Err("The client didn't sign in".into());
    };
    let ways = Ways::load().map_err(broken)?;
    let has_passwords = ways.has_passwords();
    let has_proof = uses_certificate
        || [token, ticket, note].iter().any(|proof| !proof.is_empty())
        || !response.is_empty();
    let has_managed_certificate = ways
        .devices
        .as_ref()
        .is_some_and(|devices| devices.vouches_for(&chain));
    // A gateway can have desktops itself. Then it writes a note for them too.
    let servers = if note.is_empty() {
        Servers::load().map_err(broken)?
    } else {
        None
    };
    let started = sign_ins()?;
    if !has_proof && ways.leads_away(account, return_to) {
        let page = leave(&ways, &started, return_to, client_port)?;
        line.borrow_mut().send(&ToClient::SignInAt(page.as_str()));
        return Ok(());
    }

    let mut account = account.to_owned();
    if !has_proof && account.is_empty() {
        let answer = line.borrow_mut().ask("Username: ", false);
        account = answer.ok_or("They left")?;
    }
    let tokens = tokens()?;
    let mut noted_pools = None;
    let way = if !response.is_empty() {
        ways.provider.as_ref().map(|_| Way::OAuth)
    } else if uses_certificate {
        Some(Way::Pki)
    } else {
        ticket.is_empty().then_some(Way::Password)
    };
    let proof = if !token.is_empty() {
        Ok(Proof::Token(token))
    } else if !note.is_empty() {
        let note = Trusted::load()
            .and_then(|trusted| {
                let trusted = trusted.ok_or("This server is behind no gateway")?;
                trusted.read(note, notes::own_fingerprint(folder)?)
            })
            .map_err(broken)?;
        origin = note.address.into();
        if let Some(order) = note.order {
            let fae = std::env::current_exe().map_err(|reason| reason.to_string())?;
            let report = order.obey(&note.identity, origin, &fae, None)?;
            let mut line = line.borrow_mut();
            line.send(&ToClient::Report(&report.to_string()));
            return Ok(());
        }
        noted_pools = note.pools;
        Ok(Proof::Identity(note.identity))
    } else if !response.is_empty() {
        come_back(&ways, &started, response).map(Proof::Identity)
    } else if uses_certificate {
        let certificates = ways
            .certificates
            .ok_or("This computer doesn't use certificates")?;
        let identity = certificates.identify(&chain).map_err(broken)?;
        identity.map(Proof::Identity)
    } else if !ticket.is_empty() {
        let kerberos = ways.kerberos.ok_or("This computer doesn't use Kerberos")?;
        kerberos.identify(ticket).map(Proof::Identity)
    } else if !has_passwords {
        let instead: [Option<String>; 3] = [
            ways.provider_name().map(Into::into),
            ways.certificates.map(|_| "your certificate".into()),
            ways.kerberos.map(|_| "a Kerberos ticket".into()),
        ];
        let instead: Vec<_> = instead.into_iter().flatten().collect();
        let instead = instead.join(" or ");
        Err(format!(
            "Password sign-in is turned off. Use {instead} instead."
        ))
    } else {
        Ok(Proof::Password { account: &account })
    };
    // Someone vouches for this name. Otherwise they may have typed their password in the
    // wrong place, so a name that isn't an account stays out of the log.
    let name = match &proof {
        Ok(Proof::Identity(identity)) => identity.person.clone(),
        _ => Person::find(&account).map_or(String::new(), |person| person.account.name),
    };
    let needs_account = servers.is_none();
    let checked =
        proof.and_then(|proof| check(line, &tokens, proof, origin, has_passwords, needs_account));
    let Checked {
        account,
        uid,
        here,
        vouched,
    } = checked.inspect_err(|reason| {
        let audit = Audit::in_file(AUDIT.into(), None, &name);
        let about = json!({ "address": origin.to_string(), "reason": reason });
        audit.write("sign-in refused", about);
    })?;
    let person_known = match &vouched {
        Some(vouched) => known(&vouched.person, vouched.groups.clone()),
        None => known(&account.name, account.groups.clone()),
    };
    let person_known = person_known.inspect_err(|reason| {
        let about = json!({ "address": origin.to_string(), "reason": reason });
        Audit::in_file(AUDIT.into(), None, &name).write("sign-in refused", about);
    })?;
    let token = if !note.is_empty() {
        // They come back through the gateway, which has one for them.
        Vec::new()
    } else if token.is_empty() {
        let token = make_secret()?;
        let session = Session {
            account: account.name.clone(),
            uid,
            since: now(),
            password: vouched
                .is_none()
                .then(|| password_mark(&account.name))
                .flatten(),
            vouched: vouched.clone(),
            way,
        };
        tokens.forget(|other| session.is_of_same(other), SESSIONS - 1);
        tokens.keep(&token, &session)?;
        token
    } else {
        token.to_vec()
    };
    let mut groups = account.groups.clone();
    let picture = vouched.as_ref().and_then(|vouched| vouched.picture.clone());
    let is_vouched_for = vouched.is_some();
    // The certificate comes with each connection. What a provider said lasts as long as the token.
    let is_managed =
        has_managed_certificate || vouched.as_ref().is_some_and(|vouched| vouched.is_managed);
    // Behind a gateway, what that calls them counts.
    let name = person_known.name.clone();
    for group in &person_known.groups {
        if !groups.contains(group) {
            groups.push(group.clone());
        }
    }
    let about = json!({
        "address": origin.to_string(),
        "gateway": (!note.is_empty()).then_some(address),
        "account": (name != account.name).then_some(&account.name),
        "managed": is_managed,
        "identity": (person_known.identity != name).then_some(&person_known.identity),
    });
    Audit::in_file(AUDIT.into(), None, &name).write("signed in", about);

    if let Some(servers) = servers {
        let identity = Identity {
            person: name,
            groups,
            account: account.name,
            picture,
            is_managed,
        };
        let address = address.parse().expect("it was");
        let who = Grant {
            name: identity.person.clone(),
            access: Access::Owner,
            known: None,
        };
        let subject = Subject {
            who: &who,
            is_agent: false,
            client: Client {
                origin: Some(origin),
                is_managed,
                ..Client::default()
            },
            groups: identity.groups.clone(),
        };
        let pools = allowed(pools::load().map_err(broken)?, &subject)?;
        let notes = notes_for(&servers.servers, &identity, address, None, pools.as_deref())?;
        let mut line = line.borrow_mut();
        line.send(&notes_of(&notes));
        line.send(&ToClient::SignedIn {
            token: &token,
            desktops: Vec::new(),
            missing: Vec::new(),
            load: Load::default(),
            pools: names_of(pools.as_deref()),
        });
        // The other part goes on from here.
        return Ok(());
    }
    let (pam, person) = here.ok_or_else(|| no_account(&account.name))?;

    let fae = std::env::current_exe().map_err(|reason| reason.to_string())?;
    let mut desktops = list(&person, &fae)?;
    // Others may use the same account.
    let owner = |desktop: &Desktop| desktop.owner.clone();
    desktops.retain(|desktop| *owner(desktop).as_ref().unwrap_or(&account.name) == name);
    let others = of_others(&person_known)?;
    let offered = desktops.iter().map(|desktop| OwnDesktop {
        display: desktop.display,
        name: desktop
            .name
            .as_ref()
            .map_or(String::new(), ToString::to_string)
            .into(),
        program: desktop.program.as_str().into(),
        server: "".into(),
    });
    let of_others = others.iter().map(|(desktop, _)| OwnDesktop {
        display: desktop.display,
        name: match &desktop.name[..] {
            "" => format!("{}/{}", desktop.owner, desktop.display),
            name => format!("{}/{name}", desktop.owner),
        }
        .into(),
        program: desktop.program.as_str().into(),
        server: "".into(),
    });
    let offered = offered.chain(of_others);
    let who = Grant {
        name,
        access: Access::Owner,
        known: None,
    };
    let client = Client {
        origin: Some(origin),
        is_managed,
        ..Client::default()
    };
    let subject = Subject {
        who: &who,
        is_agent: false,
        client,
        groups: groups.clone(),
    };
    // Behind a gateway only its own count.
    let pools = if note.is_empty() {
        pools::load().map_err(broken)?
    } else {
        noted_pools
    };
    let pools = allowed(pools, &subject)?;
    line.borrow_mut().send(&ToClient::SignedIn {
        token: &token,
        pools: names_of(pools.as_deref()),
        desktops: offered.collect(),
        missing: Vec::new(),
        load: if note.is_empty() {
            Load::default()
        } else {
            load::now()
        },
    });
    let choice = match line.borrow_mut().receive() {
        Ok(choice) => choice,
        // The person has chosen a desktop on another server.
        Err(_) if !note.is_empty() => return Ok(()),
        Err(reason) => return Err(reason),
    };
    let signed_in = SignedIn {
        pam,
        person,
        who,
        groups,
        picture,
        is_vouched_for,
        client,
        line,
        known: person_known,
    };
    match choice.to_server() {
        Ok(Some(ToServer::OpenDesktop(Spot { display, .. })))
            if let Some((desktop, access)) =
                others.iter().find(|(other, _)| other.display == display) =>
        {
            signed_in.visit(desktop, *access, &fae, relay)
        }
        Ok(Some(ToServer::OpenDesktop(Spot { display, .. }))) => {
            let desktop = desktops.iter().find(|desktop| desktop.display == display);
            let desktop = desktop.ok_or_else(|| format!("Desktop {display} was closed"))?;
            signed_in.join(desktop)?;
            signed_in.pass_on(&signed_in.person, display, &fae, relay)
        }
        Ok(Some(ToServer::StartDesktop {
            width,
            height,
            name,
            elsewhere,
            pool,
        })) => {
            let pool = pools::find(pools.as_deref(), pool)?;
            let name = match name {
                "" => None,
                name => Some(name.parse()?),
            };
            let size = Size::nearest(width.into(), height.into());
            // Anyone else could say anything.
            let elsewhere = if note.is_empty() { 0 } else { elsewhere };
            let wanted = Wanted {
                size,
                name,
                pool,
                elsewhere: elsewhere.into(),
            };
            signed_in.start(wanted, &fae, serve, relay)
        }
        _ => Err("The client didn't choose a desktop".into()),
    }
}

/// The kinds of desktops that the policies let someone start, if they had none yet.
fn allowed(pools: Option<Vec<Pool>>, subject: &Subject) -> Result<Option<Vec<Pool>>, String> {
    let Some(pools) = pools else {
        return Ok(None);
    };
    let policies = Policies::of_administrator(&subject.who.name, 0, None)?;
    let is_allowed = |pool: &Pool| {
        let verdict = policies.may_start(subject, Counts::default(), Some(&pool.name));
        verdict.is_allowed
    };
    Ok(Some(pools.into_iter().filter(is_allowed).collect()))
}

fn names_of(pools: Option<&[Pool]>) -> Vec<&str> {
    let pools = pools.unwrap_or_default().iter();
    pools.map(|pool| pool.name.as_str()).collect()
}

/// What lets someone in on each server, or orders something there.
fn notes_for(
    servers: &[Server],
    identity: &Identity,
    address: IpAddr,
    order: Option<&Order>,
    pools: Option<&[Pool]>,
) -> Result<Notes, String> {
    let key = notes::Key::load().map_err(broken)?;
    let write = |server: &Server| {
        let its = pools.map(|pools| {
            let its = pools.iter().filter(|pool| pool.has(&server.name));
            its.cloned().collect()
        });
        let note = key.write(server.fingerprint, identity, address, order, its)?;
        Ok((server.name.clone(), note))
    };
    servers.iter().map(write).collect()
}

fn notes_of(notes: &Notes) -> ToClient<'_> {
    let notes = notes.iter();
    ToClient::Notes(notes.map(|(server, note)| Note { server, note }).collect())
}

/// What an administrator or the service itself wants.
#[derive(Serialize, Deserialize)]
pub struct Question {
    pub from: Asker,
    pub order: Order,
    /// None for all.
    pub server: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub enum Asker {
    /// Someone with this token.
    Token(String),
    /// The part of the service that keeps the history.
    Service,
}

/// Returns what lets the other part ask the servers, and what this computer says itself.
fn answer(
    question: Question,
    origin: Origin,
    chain: &[CertificateDer],
) -> Result<(Notes, Value), String> {
    let Question {
        from,
        order,
        server,
    } = question;
    let (identity, may) = match from {
        Asker::Token(token) => administrator(&token, origin, chain, order.duty())?,
        Asker::Service if matches!(order, Order::Status | Order::Turn { .. }) => (
            Identity {
                person: ACCOUNT.into(),
                account: ACCOUNT.into(),
                groups: Vec::new(),
                picture: None,
                is_managed: false,
            },
            Duties::default(),
        ),
        Asker::Service => return Err("The service can't do that itself".into()),
    };
    let servers = Servers::load().map_err(broken)?;
    let is_gateway = servers.is_some();
    if is_gateway && server.is_none() && order.is_for_one() {
        return Err("Say on which server".into());
    }
    let mut notes = Vec::new();
    let mut own = Value::Null;
    if let Some(mut servers) = servers.filter(|_| !order.is_for_gateway()) {
        if let Some(only) = server {
            servers.servers.retain(|server| server.name == only);
            if servers.servers.is_empty() {
                return Err(format!("There is no server {only}"));
            }
        }
        let address = origin.to_string().parse().expect("it is one");
        notes = notes_for(&servers.servers, &identity, address, Some(&order), None)?;
    } else {
        let fae = std::env::current_exe().map_err(|reason| reason.to_string())?;
        own = order.obey(&identity, origin, &fae, server.as_deref())?;
    }
    let report = json!({
        "you": identity.person,
        "mayManage": may.manage,
        "mayAdminister": may.administer,
        "isGateway": is_gateway,
        "own": own,
    });
    Ok((notes, report))
}

/// What an administrator may do, apart from looking.
#[derive(Default)]
struct Duties {
    manage: bool,
    administer: bool,
}

/// Finds out who has this token, and whether the policies make them an administrator.
fn administrator(
    token: &str,
    origin: Origin,
    chain: &[CertificateDer],
    duty: Duty,
) -> Result<(Identity, Duties), String> {
    let ways = Ways::load().map_err(broken)?;
    let devices = ways.devices.as_ref();
    let mut is_managed = devices.is_some_and(|devices| devices.vouches_for(chain));
    let (person, account, groups) = if let Some(program) = program_with(token) {
        (program.clone(), program, Vec::new())
    } else {
        let token = URL_SAFE_NO_PAD.decode(token).map_err(|_| EXPIRED)?;
        let (session, groups) = session_with_groups(&token, &ways)?;
        is_managed |= session.vouched.as_ref().is_some_and(|one| one.is_managed);
        let known = known(session.person(), groups)?;
        (known.name, session.account, known.groups)
    };
    let who = Grant {
        name: person.clone(),
        access: Access::Owner,
        known: None,
    };
    let subject = Subject {
        who: &who,
        is_agent: false,
        client: Client {
            origin: Some(origin),
            is_managed,
            ..Client::default()
        },
        groups: groups.clone(),
    };
    let policies = Policies::of_administrator(&person, 0, None)?;
    let verdict = policies.may_do(&subject, duty);
    if !verdict.is_allowed {
        let about = json!({
            "address": origin.to_string(),
            "action": duty.name(),
            "policies": verdict.because,
        });
        Audit::in_file(AUDIT.into(), None, &person).write("denied", about);
        let reason = match duty {
            Duty::Observe => "You aren't an administrator here. A policy has to permit it.",
            Duty::Manage => "You may only look here. A policy has to permit more.",
            Duty::Administer => {
                "You may not change who can sign in here. A policy has to permit it."
            }
        };
        return Err(verdict.message.unwrap_or(reason.into()));
    }
    let may = Duties {
        manage: policies.may_do(&subject, Duty::Manage).is_allowed,
        administer: policies.may_do(&subject, Duty::Administer).is_allowed,
    };
    let identity = Identity {
        person,
        account,
        groups,
        picture: None,
        is_managed,
    };
    Ok((identity, may))
}

/// Finds out whom a token stands for, and in which groups they are, here and at their provider.
fn session_with_groups(token: &[u8], ways: &Ways) -> Result<(Session, Vec<String>), String> {
    let session = find_session(&tokens()?, token, ways.has_passwords())?;
    let here = Person::find(&session.account);
    let mut groups = here.map_or(Vec::new(), |person| person.account.groups);
    if let Some(vouched) = &session.vouched {
        groups.extend(vouched.groups.iter().cloned());
    }
    Ok((session, groups))
}

/// Finds out whom a token stands for. Its time starts again if they have signed in with a password.
fn find_session(tokens: &Kept, token: &[u8], has_passwords: bool) -> Result<Session, String> {
    let session: Session = tokens.find(token).ok_or(EXPIRED)?;
    if session.vouched.is_none() {
        let is_same = password_mark(&session.account) == session.password;
        let age = Duration::from_secs(now().saturating_sub(session.since));
        if !has_passwords || !is_same || age > LONGEST_SESSION {
            return Err(EXPIRED.into());
        }
        tokens.renew(token);
    }
    Ok(session)
}

/// Those that people have started on the provider's page.
fn sign_ins() -> Result<Kept, String> {
    Kept::new(Path::new(STATE).join("sign-ins"), SIGNING_IN)
}

/// Those whom a SAML provider has sent back, until they use their code.
fn sent_back() -> Result<Kept, String> {
    Kept::new(Path::new(STATE).join("sent-back"), COMING_BACK)
}

/// Someone whom a SAML provider has sent back.
#[derive(Serialize, Deserialize)]
struct SentBack {
    state: String,
    result: Result<Identity, String>,
}

/// Fails for an address where no browser may come back to.
pub fn check_return(return_to: &str) -> Result<(), String> {
    if return_to.len() > LONGEST_ADDRESS || !return_to.starts_with("https://") {
        return Err("The client gave a wrong address for coming back".into());
    }
    Ok(())
}

/// Makes what finds a sign-in again after the provider's page. With a client's port, its page and the
/// client both show the number, so that people notice if someone else's client wants them to sign in.
pub fn make_state(client_port: u16) -> Result<String, String> {
    let state = make_code()?;
    if client_port == 0 {
        return Ok(state);
    }
    let mut number = [0; 4];
    rustix::rand::getrandom(&mut number, rustix::rand::GetRandomFlags::empty())
        .map_err(|reason| reason.to_string())?;
    let number = u32::from_ne_bytes(number) % 1_000_000;
    Ok(format!("{client_port}.{number:06}.{state}"))
}

/// Returns the address of the provider's page.
fn leave(ways: &Ways, started: &Kept, return_to: &str, client_port: u16) -> Result<Url, String> {
    check_return(return_to)?;
    let state = make_state(client_port).map_err(broken)?;
    if let Some(provider) = &ways.provider {
        let (page, sign_in) = provider.start(return_to, &state).map_err(broken)?;
        started.keep(state.as_bytes(), &sign_in)?;
        return Ok(page);
    }
    let provider = ways.saml.as_ref().ok_or(NO_PROVIDER)?;
    if !provider.is_page(return_to) {
        return Err(format!("Use {} to sign in.", provider.address));
    }
    let (page, sign_in) = provider
        .start(return_to, &state, &make_code()?)
        .map_err(broken)?;
    started.keep(state.as_bytes(), &sign_in)?;
    Ok(page)
}

/// Returns where a browser goes that a SAML provider has sent. What is wrong is only told there,
/// to whoever has started this.
fn receive_form(form: &[u8]) -> Result<String, String> {
    let ways = Ways::load().map_err(broken)?;
    let provider = ways.saml.ok_or(NO_PROVIDER)?;
    let form = saml::Form::read(form)?;
    // Nothing that a stranger sends is read before this.
    let started: saml::Started = sign_ins()?.take(form.state.as_bytes()).ok_or(TOO_LATE)?;
    let result = provider.finish(&form, &started, ways.devices.as_ref());
    let result = result.map_err(broken).flatten();
    let code = make_code()?;
    let answer = form_urlencoded::Serializer::new(String::new())
        .append_pair("state", &form.state)
        .append_pair("code", &code)
        .finish();
    let state = form.state;
    sent_back()?.keep(code.as_bytes(), &SentBack { state, result })?;
    Ok(format!("{}?{answer}", started.return_to))
}

fn make_code() -> Result<String, String> {
    make_secret().map(|secret| URL_SAFE_NO_PAD.encode(secret))
}

/// Finds out who someone is that the provider has sent back.
fn come_back(ways: &Ways, started: &Kept, response: &str) -> Result<Identity, String> {
    if ways.saml.is_some() {
        let mut parts = form_urlencoded::parse(response.as_bytes());
        let mut find = |wanted| parts.find(|(name, _)| name == wanted).map(|(_, it)| it);
        let (state, code) = find("state").zip(find("code")).ok_or(TOO_LATE)?;
        let found: SentBack = sent_back()?.take(code.as_bytes()).ok_or(TOO_LATE)?;
        return if found.state == state {
            found.result
        } else {
            Err(TOO_LATE.into())
        };
    }
    let provider = ways.provider.as_ref();
    let provider = provider.ok_or(NO_PROVIDER)?;
    let response = openid::Response::read(response)?;
    let started = started.take(response.state.as_bytes()).ok_or(TOO_LATE)?;
    provider
        .finish(response, started, ways.devices.as_ref())
        .map_err(broken)?
}

fn broken(reason: String) -> String {
    log!("{reason}");
    BROKEN.into()
}

/// Someone who may use this computer now.
struct Checked {
    account: Account,
    uid: u32,
    /// None if they have no account here, and don't need one.
    here: Option<(Pam, Person)>,
    vouched: Option<Vouched>,
}

/// Finds out who someone is, and whether they may use this computer now. The accounts of those that
/// others vouch for only have to be on the servers, if this is a gateway.
fn check(
    line: &Rc<RefCell<Line>>,
    tokens: &Kept,
    proof: Proof,
    origin: Origin,
    has_passwords: bool,
    needs_account: bool,
) -> Result<Checked, String> {
    let elsewhere = |name: String, vouched| Checked {
        account: Account {
            name,
            groups: Vec::new(),
            picture: None,
        },
        uid: 0,
        here: None,
        vouched: Some(vouched),
    };
    let asking = Rc::clone(line);
    let ask = Box::new(move |text: &str, is_secret| asking.borrow_mut().ask(text, is_secret));
    let start = |account: &str| Pam::start(account, Some(&origin.to_string()), ask);
    let (mut pam, uid, vouched) = match proof {
        Proof::Password { account } => {
            // Before anyone can find out whether the password is right.
            if Person::find(account).is_some_and(|person| person.uid == 0) {
                return Err(NOT_ROOT.into());
            }
            let mut pam = start(account)?;
            // Which part of it is wrong is nobody's business.
            pam.authenticate()
                .map_err(|_| "Incorrect username or password.")?;
            (pam, None, None)
        }
        Proof::Token(token) => {
            let session = find_session(tokens, token, has_passwords)?;
            if !needs_account && let Some(vouched) = session.vouched {
                return Ok(elsewhere(session.account, vouched));
            }
            (start(&session.account)?, Some(session.uid), session.vouched)
        }
        Proof::Identity(identity) => {
            let vouched = Vouched {
                person: identity.person,
                groups: identity.groups,
                picture: identity.picture,
                is_managed: identity.is_managed,
            };
            if !needs_account {
                return Ok(elsewhere(identity.account, vouched));
            }
            // PAM would only say that something is wrong.
            Person::find(&identity.account)
                .map_or_else(|| make_account(&identity.account), |found| Ok(Some(found)))?
                .filter(|person| person.uid == 0 || person.uid >= FIRST_PERSON)
                .ok_or_else(|| no_account(&identity.account))?;
            (start(&identity.account)?, None, Some(vouched))
        }
    };
    // It may be locked or have expired, also since they got their token.
    pam.check_account(vouched.is_none())?;
    let account = pam.account()?;
    let person = Person::find(&account).ok_or_else(|| no_account(&account))?;
    if person.uid == 0 {
        return Err(NOT_ROOT.into());
    }
    if uid.is_some_and(|uid| uid != person.uid) {
        return Err(EXPIRED.into());
    }
    Ok(Checked {
        account: person.account.clone(),
        uid: person.uid,
        here: Some((pam, person)),
        vouched,
    })
}

/// Makes an account for someone that others vouch for, if the administrator wants that.
fn make_account(name: &str) -> Result<Option<Person>, String> {
    if !accounts::are_made()? {
        return Ok(None);
    }
    profiles::check_owner(name, person::uid_for(name))?;
    Person::create(name).map(Some)
}

fn no_account(name: &str) -> String {
    format!(
        "You don't have an account on this computer. Ask your administrator to create one named {name}."
    )
}

/// Lists someone's desktops. This runs as them, because it reads what is in their home.
fn list(person: &Person, fae: &Path) -> Result<Vec<Desktop>, String> {
    let mut command = running::command(person, fae);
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

/// A new desktop.
struct Wanted<'a> {
    size: Size,
    name: Option<Name>,
    pool: Option<&'a Pool>,
    /// How many the person has on other servers.
    elsewhere: usize,
}

impl SignedIn<'_> {
    fn subject(&self) -> Subject<'_> {
        Subject {
            who: &self.who,
            is_agent: false,
            client: self.client,
            groups: self.groups.clone(),
        }
    }

    fn address(&self) -> String {
        let origin = self.client.origin;
        origin.map_or(String::new(), |origin| origin.to_string())
    }

    fn audit(&self, desktop: Option<u32>) -> Audit {
        Audit::in_file(AUDIT.into(), desktop, &self.who.name)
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
            "address": self.address(),
            "action": action,
            "policies": verdict.because,
        });
        self.audit(desktop).write("denied", about);
        Err(verdict.message.unwrap_or(reason))
    }

    /// The desktop asks the policies too, but runs as its owner, who could change it.
    fn join(&self, desktop: &Desktop) -> Result<(), String> {
        let name = desktop.name.as_ref().map(ToString::to_string);
        let owner = &self.who.name;
        let policies = Policies::of_administrator(owner, desktop.display, name.as_deref())?;
        let verdict = policies.decide(&self.subject(), Action::Join);
        let reason = "You don't have permission to open this desktop".into();
        self.obey(verdict, Some(desktop.display), Action::Join.name(), reason)
    }

    /// Brings them to a desktop of someone else, who lets them in.
    fn visit(
        &self,
        desktop: &limits::Known,
        access: Access,
        fae: &Path,
        relay: &str,
    ) -> Result<(), String> {
        let name = Some(desktop.name.as_str()).filter(|name| !name.is_empty());
        let policies = Policies::of_administrator(&desktop.owner, desktop.display, name)?;
        let who = Grant {
            access,
            name: self.who.name.clone(),
            known: Some(self.known.clone()),
        };
        let subject = Subject {
            who: &who,
            ..self.subject()
        };
        let verdict = policies.decide(&subject, Action::Join);
        let reason = "You don't have permission to open this desktop".into();
        self.obey(verdict, Some(desktop.display), Action::Join.name(), reason)?;
        let host = Person::find(&desktop.account).ok_or_else(|| no_account(&desktop.account))?;
        self.pass_on(&host, desktop.display, fae, relay)
    }

    /// Lets a program that runs as the desktop's owner connect them to it. The desktop finds out what
    /// they may do there, also when the settings change.
    fn pass_on(&self, host: &Person, display: u32, fae: &Path, relay: &str) -> Result<(), String> {
        let connection = self.line.borrow_mut().give()?;
        self.opened(&connection, display)?;
        let answers = connection
            .try_clone()
            .map_err(|reason| reason.to_string())?;
        let mut command = running::command(host, fae);
        let who = serde_json::to_string(&self.known.proven).map_err(|reason| reason.to_string())?;
        let relay = command
            .args([relay, "--from", &self.address(), &display.to_string()])
            .args(["--who", &who])
            .args(self.client.is_managed.then_some("--managed"))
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
            .and_then(|mut to| to.write_all(&ToClient::OpenedDesktop(display.into()).to_bytes()))
            .map_err(|reason| format!("The connection has ended: {reason}"))
    }

    /// Brings what is new to this home, and what is new in it to the other servers.
    fn sync_files(&self, fae: &Path, environment: &[(String, String)]) -> Result<(), String> {
        if !profiles::are_used()? {
            return Ok(());
        }
        profiles::make_folder(&self.person)?;
        let problem = |reason| format!("Can't run fae as {}: {reason}", self.who.name);
        let mut process = running::command(&self.person, fae)
            .envs(environment.iter().cloned())
            .args(["profile", profiles::SYNC])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(problem)?;
        let errors = process.stderr.take().expect("it is piped");
        let (send, said) = mpsc::channel();
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = errors.take(LONGEST).read_to_string(&mut text);
            let _ = send.send(text);
        });
        // Nobody needs to read about what takes a moment.
        let mut patience = Duration::from_secs(2);
        let said = loop {
            match said.recv_timeout(patience) {
                Ok(said) => break said,
                Err(_) => {
                    let why = "Getting your files. This can take a few minutes the first time.";
                    self.line.borrow_mut().send(&ToClient::Waiting(why));
                    patience = Duration::from_secs(60);
                }
            }
        };
        if process.wait().map_err(problem)?.success() {
            return Ok(());
        }
        Err(said.trim_end().lines().last().unwrap_or_default().into())
    }

    /// Gets a container's image if it isn't here yet. The person can read why it takes so long.
    fn fetch(&self, image: &str, environment: &[(String, String)]) -> Result<(), String> {
        let podman = |arguments: &[&str]| {
            running::command(&self.person, "podman")
                .envs(environment.iter().cloned())
                .args(arguments)
                .arg(image)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .output()
                .map_err(|reason| format!("Can't run Podman on this server: {reason}"))
        };
        if podman(&["image", "exists"])?.status.success() {
            return Ok(());
        }
        let why =
            "Getting the programs for your desktop. This can take a few minutes the first time.";
        self.line.borrow_mut().send(&ToClient::Waiting(why));
        let pulled = podman(&["pull", "--quiet"])?;
        if pulled.status.success() {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&pulled.stderr);
        let last = said.trim_end().lines().last().unwrap_or_default();
        eprintln!("Can't get the image {image}: {last}");
        Err("The programs for this desktop aren't available. Contact your administrator.".into())
    }

    /// Starts a desktop, connects this person to it, and stays until it ends.
    fn start(mut self, wanted: Wanted, fae: &Path, serve: &str, relay: &str) -> Result<(), String> {
        let Wanted {
            size,
            name,
            pool,
            elsewhere,
        } = wanted;
        let policies = Policies::of_administrator(&self.who.name, 0, None)?;
        if is_resting() {
            return Err("This server takes no new desktops right now.".into());
        }
        let taken = limits::take(Path::new(STATE), &self.who.name, |mut counts| {
            counts.own += elsewhere;
            let verdict =
                policies.may_start(&self.subject(), counts, pool.map(|pool| pool.name.as_str()));
            let reason = "You don't have permission to start another desktop".into();
            self.obey(verdict, None, "start", reason)
        })?;
        let environment = self.pam.open_session()?;
        let files = self.sync_files(fae, &environment);
        let container = pool.and_then(Pool::container);
        if let Some(container) = &container {
            self.fetch(&container.image, &environment)?;
        }
        let options = Options {
            display: None,
            name,
            size,
            gpu: None,
            port: Some(0),
            certificate: None,
            command: pool.map_or(Vec::new(), |pool| {
                pool.command.iter().map(OsString::from).collect()
            }),
            container,
            is_app: false,
            keeps_monitor: false,
            screenshot: None,
            is_managed: true,
            owner: self.is_vouched_for.then(|| Account {
                name: self.who.name.clone(),
                groups: self.groups.clone(),
                picture: self.picture.clone(),
            }),
        };
        let path = fae.display().to_string().replace('\'', r"'\''");
        let mut command = running::in_login_shell(&self.person, &format!("'{path}' {serve}"));
        command
            .envs(environment.iter().cloned())
            .stderr(Stdio::piped());
        let (desktop, mut process) = desktop::launch(&options, &mut command)?;
        let audit = self.audit(Some(desktop.display));
        let about = json!({ "address": self.address(), "program": desktop.program });
        audit.write("started", about);
        let mut known = Known {
            display: desktop.display,
            name: desktop
                .name
                .as_ref()
                .map_or(String::new(), ToString::to_string),
            owner: self.who.name.clone(),
            account: self.person.account.name.clone(),
            program: desktop.program.clone(),
            since: now(),
            pool: pool.map_or(String::new(), |pool| pool.name.clone()),
            people: json!([]),
            open: Value::Null,
            used: None,
        };
        let mut meter = Meter::new(self.person.uid);
        let mut measured = Instant::now();
        taken.describe(&known);
        let connected = self
            .join(&desktop)
            .and_then(|()| self.pass_on(&self.person, desktop.display, fae, relay));
        if let Err(reason) = connected {
            // The desktop is there for the next time.
            self.line.borrow_mut().send(&ToClient::Refused(&reason));
        }
        if let Err(reason) = files {
            log!("Can't bring the files of {}: {reason}", self.who.name);
            // Working without them is better than not at all.
            let text = "Your files from other servers aren't here right now. What you change here goes \
                        there later.";
            let mut announce = running::command(&self.person, fae);
            announce.args([ANNOUNCE, &desktop.display.to_string(), text]);
            // It has nothing to say, and whether it worked shows in the desktop.
            let _ = announce.stdin(Stdio::null()).stdout(Stdio::null()).status();
        }
        // Reading ends with the desktop's process, because nothing else has the other end.
        let mut lines = BufReader::new(process.stderr.take().expect("it is piped"));
        let mut line = Vec::new();
        let mut received = audit::Received::default();
        while let Ok(1..) = (&mut lines).take(LONGEST).read_until(b'\n', &mut line) {
            let status = audit.pass_on(&String::from_utf8_lossy(&line), &mut received);
            if let Some(mut status) = status {
                known.people = status["people"].take();
                known.open = status["open"].take();
                if measured.elapsed() > MEASURING {
                    known.used = Some(meter.read());
                    measured = Instant::now();
                }
                taken.describe(&known);
            }
            line.clear();
        }
        let _ = process.wait();
        audit.write("ended", json!({}));
        if let Err(reason) = self.sync_files(fae, &environment) {
            log!("Can't take the files of {}: {reason}", self.who.name);
        }
        Ok(())
    }
}
