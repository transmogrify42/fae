//! Talks to the people who connect to a desktop.

use super::certificates::{Certificates, hash};
use super::keys::Keys;
use super::network::{self, Port};
use super::records::Record;
use super::strangers::{Origin, Place, Places};
use super::viewers::Viewers;
use super::web_transport::{self, HTTP3};
use super::{Desktop, compositor::Input};
use calloop::channel::Sender;
use fae_protocol::link::{Fingerprint, Secret};
use fae_protocol::{Direct, STILL_DOWN, ToClient, ToServer, VERSION, receive, receive_first, send};
use quinn::crypto::rustls::HandshakeData;
use quinn::{Endpoint, Incoming};
use std::collections::HashSet;
use std::error::Error;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream, UnixListener};
use tokio::sync::oneshot;
use tokio::time::{Instant, timeout, timeout_at};
use tokio_rustls::TlsAcceptor;
use tokio_util::task::TaskTracker;

/// How long someone has to say hello after connecting.
const PATIENCE: Duration = Duration::from_secs(10);

/// How long keys and buttons stay down without word from the client.
const LET_GO: Duration = STILL_DOWN.saturating_mul(5);

/// How long someone gets to receive the last messages when the desktop ends.
const FAREWELL: Duration = Duration::from_secs(1);

/// What a connection needs to know about the desktop.
#[derive(Clone)]
struct Shared {
    title: Arc<str>,
    viewers: Viewers,
    input: Sender<Input>,
    /// None if they come through the desktop's folder, which only its owner can open. That is
    /// proof enough.
    origin: Option<Origin>,
    /// None if the desktop isn't open to the network.
    door: Option<Arc<Door>>,
}

impl Shared {
    /// The same for someone who connects over the network.
    fn from(&self, origin: Origin) -> Self {
        Self {
            origin: Some(origin),
            ..self.clone()
        }
    }
}

/// What strangers have to get through.
struct Door {
    keys: Keys,
    port: u16,
    /// The desktop's own certificate.
    certificate: Fingerprint,
}

/// Everything through which people can connect.
pub struct Connections {
    /// Both are None only while this ends.
    end: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Connections {
    /// Accepts this person's own programs, through a socket in the desktop's folder, and
    /// anyone with a link through `network`.
    pub fn start(
        record: &Record,
        desktop: &Desktop,
        network: Option<(Port, Arc<Certificates>)>,
        viewers: Viewers,
        input: Sender<Input>,
    ) -> Result<Self, String> {
        let problem = |reason: io::Error| format!("Can't accept connections: {reason}");
        let keys = Keys::new(record.clone());
        keys.forget_all()?;
        let door = desktop.network.as_ref().map(|network| Door {
            keys,
            port: network.port,
            certificate: network.fingerprint,
        });
        let shared = Shared {
            title: desktop.title().into(),
            viewers,
            input,
            origin: None,
            door: door.map(Arc::new),
        };
        let _ = std::fs::remove_file(record.folder.join("socket"));
        let short = ShortPath::new(record)?;
        let listener = std::os::unix::net::UnixListener::bind(short.path()).map_err(problem)?;
        listener.set_nonblocking(true).map_err(problem)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(problem)?;
        let remote = {
            let _running = runtime.enter();
            network
                .map(|(port, certificates)| Remote::listen(port, certificates, shared.clone()))
                .transpose()
                .map_err(|reason| format!("Can't accept connections: {reason}"))?
        };
        let (end, ending) = oneshot::channel();
        let thread = std::thread::Builder::new()
            .name("connections".into())
            .spawn(move || {
                runtime.block_on(async {
                    let listener =
                        UnixListener::from_std(listener).expect("the runtime is running");
                    tokio::spawn(accept_local(listener, shared));
                    let finish = remote.map(Remote::accept);
                    let _ = ending.await;
                    if let Some(finish) = finish {
                        let _ = timeout(FAREWELL, finish).await;
                    }
                });
            })
            .map_err(problem)?;
        Ok(Self {
            end: Some(end),
            thread: Some(thread),
        })
    }
}

/// Waits a moment for the last messages to arrive.
impl Drop for Connections {
    fn drop(&mut self) {
        drop(self.end.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

async fn accept_local(listener: UnixListener, shared: Shared) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let (mut from, mut to) = stream.into_split();
                let shared = shared.clone();
                tokio::spawn(async move {
                    if greet(&mut from, &mut to, &shared).await.is_some() {
                        talk(&mut from, &mut to, &shared).await;
                    }
                });
            }
            Err(reason) => {
                log!("Can't accept a connection: {reason}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

/// The port that is open to the network.
struct Remote {
    quic: Endpoint,
    tcp: TcpListener,
    tls: TlsAcceptor,
    certificates: Arc<Certificates>,
    shared: Shared,
}

impl Remote {
    fn listen(
        port: Port,
        certificates: Arc<Certificates>,
        shared: Shared,
    ) -> Result<Self, Box<dyn Error>> {
        port.tcp.set_nonblocking(true)?;
        Ok(Self {
            quic: network::quic(port.udp, &certificates)?,
            tcp: TcpListener::from_std(port.tcp)?,
            tls: network::https(&certificates)?,
            certificates,
            shared,
        })
    }

    /// Lets people in from now on. The result waits until all connections have ended.
    fn accept(self) -> impl Future<Output = ()> {
        let Self {
            quic,
            tcp,
            tls,
            certificates,
            shared,
        } = self;
        tokio::spawn(certificates.clone().renew());
        let places = Places::default();
        let over_tcp = TaskTracker::new();
        tokio::spawn(accept_quic(quic.clone(), shared.clone(), places.clone()));
        tokio::spawn(accept_https(
            tcp,
            tls,
            certificates,
            shared,
            places,
            over_tcp.clone(),
        ));
        async move {
            over_tcp.close();
            tokio::join!(quic.wait_idle(), over_tcp.wait());
        }
    }
}

async fn accept_quic(endpoint: Endpoint, shared: Shared, places: Places) {
    while let Some(incoming) = endpoint.accept().await {
        // It is easy to send a packet with someone else's address on it.
        if places.are_scarce() && !incoming.remote_address_validated() {
            let _ = incoming.retry();
            continue;
        }
        let origin = incoming.remote_address().ip().into();
        match places.take(origin) {
            Some(place) => {
                tokio::spawn(serve_quic(incoming, shared.from(origin), place));
            }
            None => incoming.refuse(),
        }
    }
}

async fn accept_https(
    listener: TcpListener,
    tls: TlsAcceptor,
    certificates: Arc<Certificates>,
    shared: Shared,
    places: Places,
    running: TaskTracker,
) {
    loop {
        match listener.accept().await {
            Ok((stream, address)) => {
                let origin = address.ip().into();
                // Closes the connection if there is no place.
                if let Some(place) = places.take(origin) {
                    let hash = certificates.short_lived().map(|made| hash(&made));
                    let shared = shared.from(origin);
                    running.spawn(serve_https(stream, tls.clone(), hash, shared, place));
                }
            }
            Err(reason) => {
                log!("Can't accept a connection: {reason}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

async fn serve_quic(incoming: Incoming, shared: Shared, place: Place) {
    let connect = async {
        let connection = incoming.await.ok()?;
        let about = connection.handshake_data()?.downcast::<HandshakeData>();
        if about.ok()?.protocol.as_deref() == Some(HTTP3) {
            let (session, to, from) = web_transport::accept(&connection).await.ok()?;
            return Some((connection, Some(session), from, to));
        }
        let (to, from) = connection.accept_bi().await.ok()?;
        Some((connection, None, from, to))
    };
    let Ok(Some((connection, session, mut from, mut to))) = timeout(PATIENCE, connect).await else {
        return;
    };
    let _place = serve_remote(&mut from, &mut to, &shared, place).await;
    // Closing it at once would lose what is still on the way.
    if to.finish().is_ok() {
        let _ = timeout(FAREWELL, to.stopped()).await;
    }
    if session.is_some() {
        // A browser can have all of it without having given it to the page yet.
        let _ = timeout(FAREWELL, connection.closed()).await;
    }
    connection.close(0_u32.into(), &[]);
}

async fn serve_https(
    stream: TcpStream,
    tls: TlsAcceptor,
    certificate: Option<Fingerprint>,
    shared: Shared,
    place: Place,
) {
    let connect = async {
        // Otherwise the end of a message can wait for the client to confirm its start.
        stream.set_nodelay(true).ok()?;
        // What Linux usually does hardly moves anything where data often gets lost. This only
        // works if the system has it and lets everyone use it.
        let _ = rustix::net::sockopt::set_tcp_congestion(&stream, "bbr");
        let stream = tls.accept(stream).await.ok()?;
        fae_web::answer(stream, certificate.as_ref()).await.ok()?
    };
    let Ok(Some(socket)) = timeout(PATIENCE, connect).await else {
        return;
    };
    let (stream, passing) = socket.open();
    let serving = async {
        let (mut from, mut to) = tokio::io::split(stream);
        serve_remote(&mut from, &mut to, &shared, place).await
    };
    let _place = tokio::join!(serving, passing);
}

/// Serves someone who has to prove that they may connect. Until then they take one of the
/// places for strangers. If they never do, this returns it, to keep until the connection has
/// ended.
async fn serve_remote(
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
    shared: &Shared,
    place: Place,
) -> Option<Place> {
    let Some(admitted) = greet(from, to, shared).await else {
        return Some(place);
    };
    drop(place);
    talk(from, to, shared).await;
    if let (Some(door), Some(token)) = (&shared.door, admitted.token) {
        door.keys.renew(&token);
    }
    None
}

/// Connects to one of this person's desktops on this computer.
pub fn connect_local(record: &Record) -> Result<UnixStream, String> {
    let short = ShortPath::new(record)?;
    let connected = UnixStream::connect(short.path());
    connected.map_err(|reason| format!("Can't connect to the desktop: {reason}"))
}

/// A way to name the socket that always fits. Sockets can't have names longer than 107
/// bytes, and a home folder with a computer's full name in it can pass that.
struct ShortPath(std::fs::File);

impl ShortPath {
    fn new(record: &Record) -> Result<Self, String> {
        let folder = std::fs::File::open(&record.folder);
        folder
            .map(Self)
            .map_err(|reason| format!("Can't open {}: {reason}", record.folder.display()))
    }

    fn path(&self) -> PathBuf {
        format!("/proc/self/fd/{}/socket", self.0.as_raw_fd()).into()
    }
}

/// Someone who may use the desktop.
#[derive(Default)]
struct Admitted {
    /// What they can come back with, if they need anything for that.
    token: Option<Secret>,
    /// Where, if they asked.
    direct: Option<Direct>,
}

/// Serves one connection until it ends.
async fn talk(
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
    shared: &Shared,
) {
    let (joined, mut messages) = shared.viewers.join();
    let sending = async {
        // It ends when the viewer is removed from the list.
        while let Some(message) = messages.recv().await {
            if send(to, &message).await.is_err() {
                break;
            }
        }
    };
    let mut held = Held::new(shared.input.clone());
    tokio::select! {
        () = sending => {}
        result = listen(from, &shared.viewers, joined.id, &mut held) => {
            if let Err(reason) = result {
                log!("A connection ended: {reason}");
            }
        }
    }
}

/// Lets the other side in, or tells it why not.
async fn greet(
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
    shared: &Shared,
) -> Option<Admitted> {
    match timeout(PATIENCE, admit(from, to, shared)).await {
        Ok(Ok(admitted)) => {
            let size = shared.viewers.size();
            let welcome = ToClient::Welcome {
                version: VERSION,
                title: &shared.title,
                width: size.width,
                height: size.height,
                token: admitted.token.as_ref().map_or(&[], |token| &token[..]),
                direct: admitted.direct,
            };
            let sent = timeout(PATIENCE, send(to, &welcome.to_bytes())).await;
            sent.ok()?.ok()?;
            Some(admitted)
        }
        Ok(Err(reason)) => {
            // They may never read it.
            let refused = ToClient::Refused(&reason).to_bytes();
            let _ = timeout(FAREWELL, send(to, &refused)).await;
            None
        }
        Err(_) => None,
    }
}

/// Checks that the other side is a Fae client that this version can talk to, and may
/// connect.
async fn admit(
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
    shared: &Shared,
) -> Result<Admitted, String> {
    let first = receive_first(from).await;
    let first = first
        .map_err(|reason| reason.to_string())?
        .ok_or("Nothing was sent")?;
    let Ok(Some(ToServer::Hello {
        version,
        secret,
        password,
        wants_direct,
        plain_password,
    })) = first.to_server()
    else {
        return Err("The client did not say hello".into());
    };
    if version != VERSION {
        return Err(format!(
            "This desktop speaks version {VERSION} of Fae's protocol and the client \
             version {version}. Install the same version of Fae on both"
        ));
    }
    let Some(door) = &shared.door else {
        return Ok(Admitted::default());
    };
    let Some(origin) = shared.origin else {
        if !wants_direct {
            return Ok(Admitted::default());
        }
        return Ok(Admitted {
            token: door.keys.new_token(),
            direct: Some(Direct {
                port: door.port,
                certificate: door.certificate,
            }),
        });
    };
    if !password.is_empty() {
        return check_password(password, from, to, door, origin).await;
    }
    if !plain_password.is_empty() {
        return check_plain_password(plain_password.to_owned(), door, origin).await;
    }
    let token = door.keys.admit(secret).ok_or(
        "This link has been used already or is too old. `fae link` on that computer makes \
         a new one",
    )?;
    Ok(Admitted {
        token: Some(token),
        direct: None,
    })
}

async fn check_password(
    first: &[u8],
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
    door: &Door,
    origin: Origin,
) -> Result<Admitted, String> {
    let checked = door.keys.check_password(first, &door.certificate, origin);
    let (check, answer) = checked?;
    let lost = |reason: io::Error| reason.to_string();
    let answer = ToClient::PasswordAnswer(&answer).to_bytes();
    send(to, &answer).await.map_err(lost)?;
    let proof = receive_first(from).await.map_err(lost)?;
    let is_right = proof.is_some_and(|proof| match proof.to_server() {
        Ok(Some(ToServer::PasswordProof(proof))) => check.is_right(proof, &door.certificate),
        _ => false,
    });
    admit_with_password(is_right, door, origin)
}

async fn check_plain_password(
    password: String,
    door: &Arc<Door>,
    origin: Origin,
) -> Result<Admitted, String> {
    let keys = Arc::clone(door);
    // Others are served meanwhile.
    let checked =
        tokio::task::spawn_blocking(move || keys.keys.is_password(&password, origin)).await;
    let is_right = checked.map_err(|reason| reason.to_string())??;
    admit_with_password(is_right, door, origin)
}

fn admit_with_password(is_right: bool, door: &Door, origin: Origin) -> Result<Admitted, String> {
    if !is_right {
        return Err("The password is wrong".into());
    }
    let token = door.keys.admit_with_password(origin);
    Ok(Admitted {
        token: Some(token.ok_or("The desktop can't write in its folder")?),
        direct: None,
    })
}

async fn listen(
    from: &mut (impl AsyncRead + Unpin),
    viewers: &Viewers,
    id: u64,
    held: &mut Held,
) -> io::Result<()> {
    let mut confirmed = Instant::now();
    loop {
        let message = {
            let mut next = pin!(receive(from));
            loop {
                if held.pressed.is_empty() {
                    break next.await?;
                }
                match timeout_at(confirmed + LET_GO, &mut next).await {
                    Ok(message) => break message?,
                    Err(_) => held.let_go(),
                }
            }
        };
        let Some(message) = message else {
            return Ok(());
        };
        let message = message.to_server().map_err(io::Error::other)?;
        match message {
            Some(ToServer::Received { picture }) => viewers.received(id, picture),
            Some(ToServer::StartOver) => viewers.start_over(id),
            Some(ToServer::LessData(less)) => viewers.want_less_data(id, less),
            Some(ToServer::Limit(limit)) => viewers.limit(id, limit),
            Some(ToServer::Key { code, down }) => {
                held.press(Pressed::Key(code), down);
                confirmed = Instant::now();
            }
            Some(ToServer::Button { code, down }) => {
                held.press(Pressed::Button(code), down);
                confirmed = Instant::now();
            }
            Some(ToServer::Pointer { x, y }) => held.pass_on(Input::Pointer { x, y }),
            Some(ToServer::Resize { width, height }) => {
                held.pass_on(Input::Resize { width, height });
            }
            Some(ToServer::Scroll { x, y }) => held.pass_on(Input::Scroll { x, y }),
            Some(ToServer::Layout(layout)) => held.pass_on(Input::Layout(layout.to_owned())),
            Some(ToServer::Keymap(keymap)) => held.pass_on(Input::Keymap(keymap.to_owned())),
            Some(ToServer::LayoutInKeymap(number)) => {
                held.pass_on(Input::LayoutInKeymap(number));
            }
            Some(ToServer::AreYouThere) => viewers.answer(id),
            Some(ToServer::Characters(new)) => held.pass_on(Input::Characters(new)),
            Some(ToServer::Text(text)) => held.pass_on(Input::Text(text.to_owned())),
            // A newer client may send things that this version doesn't know.
            Some(ToServer::Hello { .. } | ToServer::PasswordProof(_)) | None => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Pressed {
    Key(u16),
    Button(u16),
}

impl Pressed {
    fn input(self, down: bool) -> Input {
        match self {
            Self::Key(code) => Input::Key { code, down },
            Self::Button(code) => Input::Button { code, down },
        }
    }
}

/// What one viewer holds down. It lets go of everything when the connection ends, so that
/// no key stays stuck.
struct Held {
    pressed: HashSet<Pressed>,
    input: Sender<Input>,
}

impl Held {
    fn new(input: Sender<Input>) -> Self {
        Self {
            pressed: HashSet::new(),
            input,
        }
    }

    fn press(&mut self, what: Pressed, down: bool) {
        let changed = if down {
            self.pressed.insert(what)
        } else {
            self.pressed.remove(&what)
        };
        if changed {
            self.pass_on(what.input(down));
        }
    }

    fn let_go(&mut self) {
        for what in std::mem::take(&mut self.pressed) {
            self.pass_on(what.input(false));
        }
    }

    fn pass_on(&self, input: Input) {
        // This only fails while the desktop is ending.
        let _ = self.input.send(input);
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.let_go();
    }
}
