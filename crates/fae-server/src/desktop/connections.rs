//! Talks to the people who connect to a desktop.

use super::keys::Keys;
use super::network::{self, Certificate};
use super::records::Record;
use super::viewers::Viewers;
use super::{Desktop, compositor::Input};
use calloop::channel::Sender;
use fae_protocol::link::Secret;
use fae_protocol::{STILL_DOWN, ToClient, ToServer, VERSION, receive, receive_first, send};
use quinn::{Endpoint, Incoming};
use std::collections::HashSet;
use std::io;
use std::net::UdpSocket;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::UnixListener;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};
use tokio::time::{Instant, timeout, timeout_at};

/// How long someone has to say hello after connecting.
const PATIENCE: Duration = Duration::from_secs(10);

/// How many people can be connecting at the same time over the network. This keeps
/// strangers from using up memory. Those who were let in don't count.
const STRANGERS: usize = 32;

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
    /// None if they come through the desktop's folder, which only its owner can open. That
    /// is proof enough.
    keys: Option<Arc<Keys>>,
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
        network: Option<(UdpSocket, Certificate)>,
        viewers: Viewers,
        input: Sender<Input>,
    ) -> Result<Self, String> {
        let problem = |reason: io::Error| format!("Can't accept connections: {reason}");
        let shared = Shared {
            title: desktop.title().into(),
            viewers,
            input,
            keys: None,
        };
        let keys = Keys::new(record.clone());
        keys.forget_all()?;
        let strangers = Shared {
            keys: Some(Arc::new(keys)),
            ..shared.clone()
        };
        let _ = std::fs::remove_file(record.folder.join("socket"));
        let short = ShortPath::new(record)?;
        let listener = std::os::unix::net::UnixListener::bind(short.path()).map_err(problem)?;
        listener.set_nonblocking(true).map_err(problem)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(problem)?;
        let endpoint = {
            let _running = runtime.enter();
            network
                .map(|(port, certificate)| network::listen(port, certificate))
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
                    if let Some(endpoint) = &endpoint {
                        tokio::spawn(accept_remote(endpoint.clone(), strangers));
                    }
                    let _ = ending.await;
                    if let Some(endpoint) = &endpoint {
                        let _ = timeout(FAREWELL, endpoint.wait_idle()).await;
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
                eprintln!("Can't accept a connection: {reason}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

async fn accept_remote(endpoint: Endpoint, shared: Shared) {
    let strangers = Arc::new(Semaphore::new(STRANGERS));
    while let Some(incoming) = endpoint.accept().await {
        match Arc::clone(&strangers).try_acquire_owned() {
            Ok(place) => {
                tokio::spawn(serve_remote(incoming, shared.clone(), place));
            }
            Err(_) => incoming.refuse(),
        }
    }
}

async fn serve_remote(incoming: Incoming, shared: Shared, place: OwnedSemaphorePermit) {
    let connect = async {
        let connection = incoming.await.ok()?;
        let (to, from) = connection.accept_bi().await.ok()?;
        Some((connection, from, to))
    };
    let Ok(Some((connection, mut from, mut to))) = timeout(PATIENCE, connect).await else {
        return;
    };
    let admitted = greet(&mut from, &mut to, &shared).await;
    drop(place);
    if let Some(admitted) = admitted {
        talk(&mut from, &mut to, &shared).await;
        if let (Some(keys), Some(token)) = (&shared.keys, admitted.token) {
            keys.renew(&token);
        }
    }
    // Closing it at once would lose what is still on the way.
    if to.finish().is_ok() {
        let _ = timeout(FAREWELL, to.stopped()).await;
    }
    connection.close(0_u32.into(), &[]);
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
struct Admitted {
    /// What they can come back with, if they need anything for that.
    token: Option<Secret>,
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
                eprintln!("A connection ended: {reason}");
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
    match timeout(PATIENCE, admit(from, shared)).await {
        Ok(Ok(admitted)) => {
            let size = shared.viewers.size();
            let welcome = ToClient::Welcome {
                version: VERSION,
                title: &shared.title,
                width: size.width,
                height: size.height,
                token: admitted.token.as_ref().map_or(&[], |token| &token[..]),
            };
            send(to, &welcome.to_bytes()).await.ok()?;
            Some(admitted)
        }
        Ok(Err(reason)) => {
            let _ = send(to, &ToClient::Refused(&reason).to_bytes()).await;
            None
        }
        Err(_) => None,
    }
}

/// Checks that the other side is a Fae client that this version can talk to, and may
/// connect.
async fn admit(from: &mut (impl AsyncRead + Unpin), shared: &Shared) -> Result<Admitted, String> {
    let first = receive_first(from).await;
    let first = first
        .map_err(|reason| reason.to_string())?
        .ok_or("Nothing was sent")?;
    let Ok(Some(ToServer::Hello { version, secret })) = first.to_server() else {
        return Err("The client did not say hello".into());
    };
    if version != VERSION {
        return Err(format!(
            "This desktop speaks version {VERSION} of Fae's protocol and the client \
             version {version}. Install the same version of Fae on both"
        ));
    }
    let Some(keys) = &shared.keys else {
        return Ok(Admitted { token: None });
    };
    let token = keys.admit(secret).ok_or(
        "This link has been used already or is too old. `fae link` on that computer makes \
         a new one",
    )?;
    Ok(Admitted { token: Some(token) })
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
            // A newer client may send things that this version doesn't know.
            Some(ToServer::Hello { .. }) | None => {}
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
