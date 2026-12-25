//! The part that the network can reach. It encrypts, and passes everything on to where people
//! sign in.

use super::api::{self, problem};
use super::gateway::{Answers, Failed, Gateway, Notes, Open, Opened, Servers, text_of};
use super::power::{self, Power};
use super::rooms::Rooms;
use super::{SOCKET, Ways, accounts, certificates, history};
use crate::desktop::certificates::{Certificates, Files};
use crate::desktop::network;
use crate::desktop::remote::{FAREWELL, Host, PATIENCE, Remote, Stranger};
use crate::desktop::strangers::{EACH, Guesses, Limit, Origin, Place, Room};
use fae_network::{From, To};
use fae_protocol::{
    Load, Note, Received, SignIn, Spot, ToClient, ToServer, VERSION, receive, receive_first, send,
};
use fae_web::{Call, Certificate, Pages, Status, Theme};
use serde::Deserialize;
use std::io;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot};
use tokio::time::{Instant, timeout, timeout_at};

/// How long signing in and choosing a desktop may take. Some people have to find their phone
/// first.
pub(super) const SIGNING_IN: Duration = Duration::from_secs(5 * 60);

/// How often to look whether a server is there that is turning on.
const OFTEN: Duration = Duration::from_secs(2);

const TURNING_ON: &str = "Turning on a server for you. This can take a few minutes.";

/// Someone who has waited this long for a server gets another one, if there is one.
const LATE: Duration = Duration::from_secs(2 * 60);

/// For how long to try to turn a server on that doesn't.
const TRYING: Duration = Duration::from_secs(3 * 60);

/// What people should read before they sign in, in Markdown.
const BANNER: &str = "/etc/fae/banner.md";

/// What the page looks like.
const PAGE: &str = "/etc/fae/page.toml";

const LONGEST_BANNER: u64 = 64 << 10;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Page {
    #[serde(default)]
    theme: Theme,
}

impl Page {
    fn load() -> Result<Self, String> {
        Ok(accounts::load(Path::new(PAGE), |_| Ok(()))?.unwrap_or_default())
    }
}

pub struct Settings {
    pub port: u16,
    /// What browsers get instead of a certificate that nobody vouches for.
    pub certificate: Option<Files>,
    /// Keeps the service's own certificate.
    pub folder: PathBuf,
}

/// Lets people sign in until this program is ended.
pub fn run(settings: Settings) -> Result<(), String> {
    let Settings {
        port,
        certificate,
        folder,
    } = settings;
    let certificates = Arc::new(Certificates::kept_in(&folder, certificate)?);
    let fingerprint = certificates.fingerprint();
    let fingerprint = text_of(&fingerprint);
    let socket =
        network::open_port(port).map_err(|reason| format!("Can't use port {port}: {reason}"))?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|reason| format!("Can't start: {reason}"))?;
    if let Err(reason) = Page::load() {
        log!("{reason}");
    }
    runtime.block_on(async {
        // Unlike other settings, these only count from the next start.
        let names = Ways::load().and_then(|ways| {
            let names: Result<Vec<_>, _> = ways.authorities().map(|one| one.names()).collect();
            Ok(names?.concat())
        });
        let names = names.unwrap_or_else(|reason| {
            log!("{reason}");
            Vec::new()
        });
        let of_people = (!names.is_empty()).then(|| certificates::verifier(names));
        let front = Front::new(&folder, Power::kept_in(folder.join("off.json")));
        tokio::spawn(history::keep(front.gateway.clone(), front.history.clone()));
        let remote = Remote::listen(socket, certificates, of_people, front);
        let remote = remote.map_err(|reason| format!("Can't accept connections: {reason}"))?;
        let farewell = remote.farewell();
        let _finish = remote.accept();
        log!("People can sign in on port {port}");
        log!("Fae's own client shows this fingerprint the first time: {fingerprint}");
        let mut ends = signal(SignalKind::terminate()).map_err(|reason| reason.to_string())?;
        ends.recv().await;
        farewell.await;
        Ok(())
    })
}

/// What people should read before they sign in, if the administrator has written something.
/// Changes count at once.
fn banner() -> Option<String> {
    let mut text = String::new();
    let file = std::fs::File::open(BANNER).ok()?;
    file.take(LONGEST_BANNER).read_to_string(&mut text).ok()?;
    (!text.trim().is_empty()).then_some(text)
}

/// Large offices have one address for everyone, and people need a while to type their password or to
/// find their phone. Each takes about 3 MB until then.
pub(super) const ROOM: Room = Room {
    all: 400,
    each: 100,
};

/// How often people from the same network can use something that nobody can guess, or start to sign
/// in.
/// All of them come at once when their sessions have expired, such as after this computer has started again.
const WITHOUT_PASSWORD: Limit = (2000.0, Duration::from_millis(100));

/// How long an answer waits while others from the same network are checked. They count as wrong until then.
const TURN: Duration = Duration::from_secs(5);

#[derive(Clone)]
struct Front {
    /// Passwords and codes.
    guesses: Attempts,
    /// All other attempts.
    others: Attempts,
    gateway: Gateway,
    history: PathBuf,
    rooms: Rooms,
}

impl Front {
    fn new(folder: &Path, power: Power) -> Self {
        let attempts = |limit| Arc::new(Mutex::new(Guesses::of_each(limit)));
        Self {
            guesses: attempts(EACH),
            others: attempts(WITHOUT_PASSWORD),
            gateway: Gateway::new(power),
            history: folder.join("history"),
            rooms: Rooms::kept_in(folder.join("rooms")),
        }
    }
}

impl Host for Front {
    const ROOM: Room = ROOM;

    fn pages(&self, person: &Stranger) -> Pages<'static> {
        // The part that signs people in has it in its log if these are wrong.
        let here = Ways::load().unwrap_or_default();
        let Page { theme } = Page::load().unwrap_or_default();
        let ways = fae_web::Ways {
            provider: here.provider_name(),
            certificate: match &here.certificates {
                Some(_) if person.certificates.is_empty() => Certificate::Missing,
                Some(_) => Certificate::Here,
                None => Certificate::NotUsed,
            },
            has_device: !person.certificates.is_empty()
                && here
                    .devices
                    .as_ref()
                    .is_some_and(|devices| devices.authorities().is_some()),
            has_kerberos: here.kerberos.is_some(),
            has_passwords: here.has_passwords(),
        };
        Pages {
            main: fae_web::service_page(banner().as_deref(), theme, &ways).into(),
            console: Some(fae_web::CONSOLE),
        }
    }

    async fn receive_form(&self, form: &[u8], person: &Stranger) -> Option<String> {
        // The page says to try again.
        const FAILED: &str = "/?state=";
        if !count(&self.others).take(person.origin) {
            return Some(FAILED.into());
        }
        let ask = async {
            let mut login = connect_login(person).await?;
            send(&mut login, &ToServer::SamlForm(form).to_bytes()).await?;
            receive(&mut login).await
        };
        let answer = ask
            .await
            .inspect_err(|reason| log!("Can't reach {SOCKET}: {reason}"));
        let answer = answer.ok().flatten();
        let Some(Ok(Some(ToClient::SignInAt(page)))) = answer.as_ref().map(Received::to_client)
        else {
            return Some(FAILED.into());
        };
        count(&self.others).give_back(person.origin);
        Some(page.into())
    }

    async fn answer_call(&self, call: &Call, person: &Stranger) -> (Status, String) {
        if !count(&self.others).take(person.origin) {
            return problem(Status::TooMany, TOO_MANY);
        }
        let answer = api::answer(&self.gateway, &self.history, call, person).await;
        if !matches!(answer.0, Status::Unknown) {
            count(&self.others).give_back(person.origin);
        }
        answer
    }

    async fn serve(
        &self,
        from: &mut (impl AsyncRead + Unpin + Send),
        to: &mut (impl AsyncWrite + Unpin + Send),
        person: Stranger,
        place: Place,
    ) -> Option<Place> {
        let origin = person.origin;
        let first = match timeout(PATIENCE, receive_first(from)).await {
            Ok(Ok(Some(first))) => first,
            _ => return Some(place),
        };
        if let Ok(Some(ToServer::JoinRooms(token))) = first.to_server() {
            if !count(&self.others).take(origin) {
                return Some(place);
            }
            let not_a_guess = || {
                count(&self.others).give_back(origin);
                drop(place);
            };
            // It fails when they have gone.
            let _ = self
                .rooms
                .serve(from, to, &person, token, not_a_guess)
                .await;
            return None;
        }
        let login = match timeout(PATIENCE, self.introduce(first, to, &person)).await {
            Ok(Ok(introduced)) => introduced,
            Ok(Err(reason)) => {
                let refused = ToClient::Refused(&reason).to_bytes();
                let _ = timeout(FAREWELL, send(to, &refused)).await;
                return Some(place);
            }
            Err(_) => return Some(place),
        };
        let mut place = Some(place);
        let not_a_guess = || {
            count(&self.others).give_back(origin);
            place = None;
        };
        // It fails when either side has gone.
        let _ = self.pass_on(from, to, login, &person, not_a_guess).await;
        place
    }
}

const TOO_MANY: &str = "Too many attempts. Try again in a minute.";

/// Those who have tried something, until it is right.
type Attempts = Arc<Mutex<Guesses>>;

fn count(attempts: &Attempts) -> std::sync::MutexGuard<'_, Guesses> {
    attempts.lock().expect("nothing panics")
}

impl Front {
    async fn may_guess(&self, origin: Origin) -> bool {
        let until = Instant::now() + TURN;
        while !count(&self.guesses).take(origin) {
            if Instant::now() > until {
                return false;
            }
            tokio::time::sleep(TURN / 50).await;
        }
        true
    }

    /// Starts signing someone in.
    async fn introduce(
        &self,
        first: Received,
        to: &mut (impl AsyncWrite + Unpin),
        person: &Stranger,
    ) -> Result<UnixStream, String> {
        let wants_banner = match first.to_server() {
            Ok(Some(ToServer::SignIn(SignIn {
                version,
                token,
                response,
                note,
                ..
            }))) if version == VERSION => {
                // The others have seen it before they went to the provider, or at a gateway.
                token.is_empty() && response.is_empty() && note.is_empty()
            }
            Ok(Some(ToServer::SignIn(SignIn { version, .. }))) => {
                return Err(format!(
                    "This service speaks version {VERSION} of Fae's protocol and the client \
                     version {version}. Install the same version of Fae on both"
                ));
            }
            _ => {
                return Err(
                    "Sign in here with your username, such as fae://me@server. Links to desktops \
                     don't work."
                        .into(),
                );
            }
        };
        if wants_banner && let Some(banner) = banner() {
            let banner = ToClient::Banner(&banner).to_bytes();
            send(to, &banner)
                .await
                .map_err(|reason| reason.to_string())?;
        }
        if !count(&self.others).take(person.origin) {
            return Err(TOO_MANY.into());
        }
        let introduce = async {
            let mut login = connect_login(person).await?;
            send(&mut login, &first.into_bytes()).await?;
            Ok(login)
        };
        introduce.await.map_err(|reason: io::Error| {
            log!("Can't reach {SOCKET}: {reason}");
            "Sign-in is unavailable. Contact your administrator.".into()
        })
    }

    /// Passes on what both sides say, until one of them ends it. Calls `not_a_guess` once the person
    /// has signed in.
    async fn pass_on(
        &self,
        from: &mut (impl AsyncRead + Unpin),
        to: &mut (impl AsyncWrite + Unpin),
        login: UnixStream,
        person: &Stranger,
        not_a_guess: impl FnOnce(),
    ) -> io::Result<()> {
        let gateway = &self.gateway;
        // How many answers this has counted as wrong so far.
        let answers = AtomicUsize::new(0);
        let is_gateway = Servers::load().is_ok_and(|servers| servers.is_some());
        let (from_login, to_login) = login.into_split();
        let to = AsyncMutex::new(to);
        let has_desktop = AtomicBool::new(false);
        let (say, mut said) = mpsc::channel::<Received>(4);
        let (choose, chosen) = oneshot::channel::<Received>();
        let (arrive, arrived) = oneshot::channel::<To>();
        // Whole messages, because there is no desktop yet to say that it is still there.
        let ends = Mutex::new(Instant::now() + SIGNING_IN);
        let listen = async {
            loop {
                let has_desktop = has_desktop.load(Ordering::Relaxed);
                let message = if has_desktop {
                    receive(from).await?
                } else {
                    receive_first(from).await?
                };
                let Some(message) = message else {
                    return Ok(());
                };
                if !has_desktop && matches!(message.to_server(), Ok(Some(ToServer::AreYouThere))) {
                    send(&mut *to.lock().await, &ToClient::Here.to_bytes()).await?;
                } else if say.send(message).await.is_err() {
                    // What the other side said last may still be on its way to the person.
                    return std::future::pending().await;
                }
            }
        };
        let to_desktop = async {
            let mut to_desktop: To = Box::new(to_login);
            let mut choices = is_gateway.then_some((choose, arrived));
            while let Some(message) = said.recv().await {
                let is_choice = matches!(
                    message.to_server(),
                    Ok(Some(
                        ToServer::OpenDesktop(_) | ToServer::StartDesktop { .. }
                    ))
                );
                if let Some((choose, arrived)) = choices.take_if(|_| is_choice) {
                    let _ = choose.send(message);
                    // What follows is for that desktop.
                    match arrived.await {
                        Ok(desktop) => to_desktop = desktop,
                        Err(_) => break,
                    }
                    continue;
                }
                // Only from here on, so that people can take their time to type.
                let is_answer = !has_desktop.load(Ordering::Relaxed)
                    && matches!(message.to_server(), Ok(Some(ToServer::Answer(_))));
                if is_answer {
                    if !self.may_guess(person.origin).await {
                        let refused = ToClient::Refused(TOO_MANY).to_bytes();
                        return send(&mut *to.lock().await, &refused).await;
                    }
                    answers.fetch_add(1, Ordering::Relaxed);
                }
                if send(&mut to_desktop, &message.into_bytes()).await.is_err() {
                    break;
                }
            }
            drop(said);
            // What it said last may still be on its way to the person.
            std::future::pending().await
        };
        let to_person = async {
            let mut from_desktop: From = Box::new(from_login);
            let begin = async {
                let mut not_a_guess = Some(not_a_guess);
                let mut notes = Vec::new();
                let mut choices = Some((chosen, arrive));
                while let Some(message) = receive(&mut from_desktop).await? {
                    match message.to_client() {
                        Ok(Some(ToClient::Notes(those))) => {
                            notes = owned(&those);
                            continue;
                        }
                        // Going to a provider isn't given back, because root keeps something for it.
                        Ok(Some(ToClient::SignedIn { token, pools, .. })) => {
                            if let Some(not_a_guess) = not_a_guess.take() {
                                not_a_guess();
                                for _ in 0..answers.swap(0, Ordering::Relaxed) {
                                    count(&self.guesses).give_back(person.origin);
                                }
                            }
                            if is_gateway && let Some((chosen, arrive)) = choices.take() {
                                let notes = std::mem::take(&mut notes);
                                let visit = Visit {
                                    gateway,
                                    person,
                                    token,
                                    pools,
                                    to: &to,
                                    ends: &ends,
                                };
                                let opened = visit.bring(notes, chosen).await?;
                                let Some(opened) = opened else {
                                    return Ok(false);
                                };
                                let _ = arrive.send(opened.to);
                                from_desktop = opened.from;
                                continue;
                            }
                        }
                        Ok(Some(ToClient::Waiting(_))) => {
                            *ends.lock().expect("nothing panics") =
                                Instant::now() + power::TURNING_ON;
                        }
                        Ok(Some(ToClient::Welcome { .. })) => {
                            send(&mut *to.lock().await, &message.into_bytes()).await?;
                            return Ok(true);
                        }
                        _ => {}
                    }
                    send(&mut *to.lock().await, &message.into_bytes()).await?;
                }
                Ok::<_, io::Error>(false)
            };
            if in_time(&ends, begin).await? {
                has_desktop.store(true, Ordering::Relaxed);
                // Pictures are large, and nothing here needs to know them.
                let mut to = to.lock().await;
                let mut buffer = vec![0; 256 << 10];
                loop {
                    match tokio::io::AsyncReadExt::read(&mut from_desktop, &mut buffer).await? {
                        0 => break,
                        length => to.write_all(&buffer[..length]).await?,
                    }
                    to.flush().await?;
                }
            }
            Ok(())
        };
        tokio::select! {
            result = listen => result,
            result = to_desktop => result,
            result = to_person => result,
        }
    }
}

/// Reaches the part that signs people in.
pub(super) async fn connect_login(person: &Stranger) -> io::Result<UnixStream> {
    let mut login = UnixStream::connect(SOCKET).await?;
    let address = person.origin.to_string();
    send(&mut login, &ToServer::ComesFrom(&address).to_bytes()).await?;
    if !person.certificates.is_empty() {
        let chain = person.certificates.iter().map(AsRef::as_ref);
        let chain = ToServer::Certificates(chain.collect());
        send(&mut login, &chain.to_bytes()).await?;
    }
    Ok(login)
}

/// Fails if this takes longer than until then, which can change.
async fn in_time<T>(
    ends: &Mutex<Instant>,
    what: impl Future<Output = io::Result<T>>,
) -> io::Result<T> {
    let mut what = std::pin::pin!(what);
    loop {
        let end = *ends.lock().expect("nothing panics");
        match timeout_at(end, &mut what).await {
            Ok(result) => return result,
            Err(late) if *ends.lock().expect("nothing panics") == end => return Err(late.into()),
            Err(_) => {}
        }
    }
}

/// Someone who has signed in to a gateway.
struct Visit<'a, T> {
    gateway: &'a Gateway,
    person: &'a Stranger,
    token: &'a [u8],
    /// The kinds of desktops that they can start. Empty if there are none.
    pools: Vec<&'a str>,
    to: &'a AsyncMutex<T>,
    /// When they have to be done.
    ends: &'a Mutex<Instant>,
}

impl<T: AsyncWrite + Unpin> Visit<'_, T> {
    /// Shows them their desktops on all servers, and brings them to the one that they choose. None
    /// if that doesn't work, after telling them why.
    async fn bring(
        &self,
        notes: Notes,
        mut chosen: oneshot::Receiver<Received>,
    ) -> io::Result<Option<Opened>> {
        // Someone who comes back knows already where, and doesn't have to wait for the other servers.
        let known = chosen.try_recv().ok();
        let only = known.as_ref().and_then(|known| match known.to_server() {
            Ok(Some(ToServer::OpenDesktop(Spot { server, .. }))) => Some(server),
            _ => None,
        });
        let answers = self.gateway.ask(notes, only).await;
        if only.is_some() && !answers.missing.is_empty() {
            // The client tries again when the connection ends.
            return Ok(None);
        }
        if let Some(reason) = answers.problem() {
            self.tell(&ToClient::Refused(&reason)).await?;
            return Ok(None);
        }
        let Answers { open, missing, .. } = answers;
        let desktops = open.iter().flat_map(|one| one.desktops.iter().cloned());
        let signed_in = ToClient::SignedIn {
            token: self.token,
            desktops: desktops.collect(),
            missing: missing.iter().map(String::as_str).collect(),
            load: Load::default(),
            pools: self.pools.clone(),
        };
        self.tell(&signed_in).await?;
        let choice = match known {
            Some(known) => known,
            // It fails if they have gone.
            None => chosen.await.map_err(io::Error::other)?,
        };
        let choice = choice.to_server().map_err(io::Error::other)?;
        let choice = choice.ok_or_else(|| io::Error::other("the client is too new"))?;
        match self.open(open, choice).await? {
            Ok(opened) => {
                let spot = Spot {
                    server: &opened.server,
                    display: opened.display,
                };
                self.tell(&ToClient::OpenedDesktop(spot)).await?;
                Ok(Some(opened))
            }
            Err(reason) => {
                self.tell(&ToClient::Refused(&reason)).await?;
                Ok(None)
            }
        }
    }

    /// Opens what they have chosen. If no server has room for a new desktop and one is off, they
    /// wait for that.
    async fn open(
        &self,
        mut open: Vec<Open>,
        mut choice: ToServer<'_>,
    ) -> io::Result<Result<Opened, String>> {
        let own = open.iter().map(|one| one.desktops.len()).sum();
        let mut wanted = "";
        if let ToServer::StartDesktop { pool, .. } = &mut choice {
            if let ("", &[only]) = (*pool, &self.pools[..]) {
                *pool = only;
            }
            if !pool.is_empty() && !self.pools.contains(pool) {
                return Ok(Err(format!("You can't start a {pool} desktop here")));
            }
            wanted = *pool;
        }
        let began = Instant::now();
        let mut late = Vec::new();
        let mut busy_too = false;
        loop {
            let (waits, mut why) = mpsc::unbounded_channel();
            let result = {
                let opens = self.gateway.open(open, &choice, own, busy_too, &waits);
                let mut opens = std::pin::pin!(opens);
                loop {
                    tokio::select! {
                        result = &mut opens => break result,
                        Some(why) = why.recv() => self.wait(&why).await?,
                    }
                }
            };
            match result {
                Ok(opened) => return Ok(Ok(opened)),
                Err(Failed::Refused(reason)) => return Ok(Err(reason)),
                Err(Failed::NoRoom(busy)) => open = busy,
            }
            let awaited = loop {
                match power::turn_one_on(self.gateway, self.person, wanted, &late).await {
                    Ok(Some(awaited)) => break Some(awaited),
                    Ok(None) if !late.is_empty() => late.clear(),
                    // Some machines can only turn on after they have turned off completely.
                    Err(reason) if began.elapsed() < TRYING => {
                        log!("Can't turn a server on, and will try again: {reason}");
                        self.wait(TURNING_ON).await?;
                        tokio::time::sleep(5 * OFTEN).await;
                    }
                    // Better a busy one than none.
                    _ if !open.is_empty() => break None,
                    _ => return Ok(Err("No server has room for another desktop.".into())),
                }
            };
            busy_too = awaited.is_none();
            let Some(awaited) = awaited else {
                continue;
            };
            self.wait(TURNING_ON).await?;
            let server = &awaited.server;
            let since = Instant::now();
            open = loop {
                tokio::time::sleep(OFTEN).await;
                let is_there = self.gateway.reaches(server).await;
                let is_late = !is_there && since.elapsed() > LATE;
                if !is_there && !is_late {
                    continue;
                }
                let notes = self.new_notes().await?;
                let only = is_there.then_some(&**server);
                let answers = self.gateway.ask(notes, only).await;
                if let Some(reason) = answers.refused {
                    return Ok(Err(reason));
                }
                if is_late {
                    late.push(server.clone());
                    break answers.open;
                }
                // It may have been about to turn off.
                if !answers.open.is_empty() {
                    break answers.open;
                }
            };
            if late.last() != Some(server) {
                self.gateway.power.is_there(server);
            }
            self.has(SIGNING_IN);
        }
    }

    /// Tells them why it takes so long.
    async fn wait(&self, why: &str) -> io::Result<()> {
        self.has(power::TURNING_ON);
        self.tell(&ToClient::Waiting(why)).await
    }

    /// They have this much time from now on.
    fn has(&self, time: Duration) {
        *self.ends.lock().expect("nothing panics") = Instant::now() + time;
    }

    /// Each one lets them in only once, and not for long.
    async fn new_notes(&self) -> io::Result<Notes> {
        let mut login = connect_login(self.person).await?;
        let sign_in = ToServer::SignIn(SignIn {
            token: self.token,
            ..SignIn::default()
        });
        send(&mut login, &sign_in.to_bytes()).await?;
        while let Some(message) = receive(&mut login).await? {
            match message.to_client() {
                Ok(Some(ToClient::Notes(notes))) => return Ok(owned(&notes)),
                Ok(Some(ToClient::Refused(reason))) => return Err(io::Error::other(reason)),
                _ => {}
            }
        }
        Err(io::ErrorKind::UnexpectedEof.into())
    }

    async fn tell(&self, message: &ToClient<'_>) -> io::Result<()> {
        send(&mut *self.to.lock().await, &message.to_bytes()).await
    }
}

pub(super) fn owned(notes: &[Note]) -> Notes {
    let notes = notes.iter();
    notes
        .map(|one| (one.server.to_owned(), one.note.to_vec()))
        .collect()
}
