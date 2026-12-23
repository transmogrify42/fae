//! Talks to the people who connect to a desktop.

use super::records::Record;
use super::viewers::Viewers;
use super::{Desktop, compositor::Input};
use calloop::channel::Sender;
use fae_protocol::{ToClient, ToServer, VERSION, receive, send};
use std::collections::HashSet;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::UnixListener;
use tokio::time::timeout;

/// How long someone has to say hello after connecting.
const PATIENCE: Duration = Duration::from_secs(10);

/// What a connection needs to know about the desktop.
#[derive(Clone)]
struct Shared {
    title: Arc<str>,
    size: super::Size,
    viewers: Viewers,
    input: Sender<Input>,
}

/// Lets this person's own programs connect, through a socket in the desktop's folder. Only
/// they can open that folder, so the connection needs no other proof of who it is.
pub fn accept_local(
    record: &Record,
    desktop: &Desktop,
    viewers: Viewers,
    input: Sender<Input>,
) -> Result<(), String> {
    let problem = |reason: io::Error| format!("Can't accept connections: {reason}");
    let shared = Shared {
        title: desktop.title().into(),
        size: desktop.size,
        viewers,
        input,
    };
    let _ = std::fs::remove_file(record.folder.join("socket"));
    let short = ShortPath::new(record)?;
    let listener = std::os::unix::net::UnixListener::bind(short.path()).map_err(problem)?;
    listener.set_nonblocking(true).map_err(problem)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(problem)?;
    std::thread::Builder::new()
        .name("connections".into())
        .spawn(move || {
            runtime.block_on(async {
                let listener = UnixListener::from_std(listener).expect("the runtime is running");
                loop {
                    match listener.accept().await {
                        Ok((stream, _)) => {
                            let (from, to) = stream.into_split();
                            tokio::spawn(talk(from, to, shared.clone()));
                        }
                        Err(reason) => {
                            eprintln!("Can't accept a connection: {reason}");
                            tokio::time::sleep(Duration::from_secs(1)).await;
                        }
                    }
                }
            });
        })
        .map_err(problem)?;
    Ok(())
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

/// Serves one connection until it ends.
async fn talk(mut from: impl AsyncRead + Unpin, mut to: impl AsyncWrite + Unpin, shared: Shared) {
    if let Err(reason) = greet(&mut from, &mut to, &shared).await {
        let _ = send(&mut to, &ToClient::Refused(&reason).to_bytes()).await;
        return;
    }
    let (joined, mut messages) = shared.viewers.join();
    let sending = async {
        // It ends when the viewer is removed from the list.
        while let Some(message) = messages.recv().await {
            if send(&mut to, &message).await.is_err() {
                break;
            }
        }
    };
    let mut held = Held::new(shared.input.clone());
    tokio::select! {
        () = sending => {}
        result = listen(&mut from, &shared.viewers, joined.id, &mut held) => {
            if let Err(reason) = result {
                eprintln!("A connection ended: {reason}");
            }
        }
    }
}

/// Checks that the other side is a Fae client that this version can talk to.
async fn greet(
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
    shared: &Shared,
) -> Result<(), String> {
    let first = timeout(PATIENCE, receive(from)).await;
    let first = first
        .map_err(|_| "Nothing was sent in time")?
        .map_err(|reason| reason.to_string())?
        .ok_or("Nothing was sent")?;
    match first.to_server() {
        Ok(Some(ToServer::Hello { version, .. })) if version == VERSION => {}
        Ok(Some(ToServer::Hello { version, .. })) => {
            return Err(format!(
                "This desktop speaks version {VERSION} of Fae's protocol and the client \
                 version {version}. Install the same version of Fae on both"
            ));
        }
        _ => return Err("The client did not say hello".into()),
    }
    let welcome = ToClient::Welcome {
        version: VERSION,
        title: &shared.title,
        width: shared.size.width,
        height: shared.size.height,
    };
    let sent = send(to, &welcome.to_bytes()).await;
    sent.map_err(|reason| reason.to_string())
}

async fn listen(
    from: &mut (impl AsyncRead + Unpin),
    viewers: &Viewers,
    id: u64,
    held: &mut Held,
) -> io::Result<()> {
    while let Some(message) = receive(from).await? {
        let message = message.to_server().map_err(io::Error::other)?;
        match message {
            Some(ToServer::Received { picture }) => viewers.received(id, picture),
            Some(ToServer::StartOver) => viewers.start_over(id),
            Some(ToServer::Key { code, down }) => held.press(Pressed::Key(code), down),
            Some(ToServer::Button { code, down }) => held.press(Pressed::Button(code), down),
            Some(ToServer::Pointer { x, y }) => held.pass_on(Input::Pointer { x, y }),
            Some(ToServer::Scroll { x, y }) => held.pass_on(Input::Scroll { x, y }),
            // A newer client may send things that this version doesn't know.
            Some(ToServer::Hello { .. }) | None => {}
        }
    }
    Ok(())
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

    fn pass_on(&self, input: Input) {
        // This only fails while the desktop is ending.
        let _ = self.input.send(input);
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        for what in std::mem::take(&mut self.pressed) {
            self.pass_on(what.input(false));
        }
    }
}
