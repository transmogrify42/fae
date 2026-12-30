//! Sockets that only the desktop's owner can use, for what Fae offers to the apps there.

use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::oneshot;
use tokio::task::LocalSet;

/// The longest name that a socket can have.
const LONGEST: usize = 107;

/// Room for the names of sockets that other programs make in a folder.
const ROOM: usize = 40;

/// A folder for the sockets of a desktop's own programs. It goes when this is dropped.
pub struct RunFolder(PathBuf);

impl RunFolder {
    /// `folder` is one that only this person can open.
    pub fn create(folder: &Path) -> io::Result<Self> {
        let mut path = folder.join("run");
        // One could be left from a crash.
        remove(&path);
        if path.as_os_str().len() > LONGEST - ROOM {
            path = std::env::temp_dir().join(format!("fae-run-{}", std::process::id()));
        }
        // This fails if someone else has made it.
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for RunFolder {
    fn drop(&mut self) {
        remove(&self.0);
    }
}

fn remove(folder: &Path) {
    // Nobody may open these two of systemd's, which also keeps them from being removed.
    for locked in ["systemd/inaccessible", "systemd/inaccessible/dir"] {
        let open = std::fs::Permissions::from_mode(0o700);
        let _ = std::fs::set_permissions(folder.join(locked), open);
    }
    let _ = std::fs::remove_dir_all(folder);
}

/// Answers apps on a socket, in a thread of its own, until this is dropped.
pub struct Served {
    socket: Socket,
    /// Both are None only while this ends.
    end: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Served {
    /// `folder` is one that only this person can open.
    pub fn start<F: Future<Output = ()> + 'static>(
        folder: &Path,
        name: &'static str,
        serve: impl FnOnce(UnixListener) -> F + Send + 'static,
    ) -> io::Result<Self> {
        Self::start_with(SocketType::STREAM, folder, name, serve)
    }

    /// With `SEQPACKET`, streams keep what programs write apart. Only their methods that start with
    /// `try` work then, because the others expect that more could come in the same read.
    pub fn start_with<F: Future<Output = ()> + 'static>(
        kind: SocketType,
        folder: &Path,
        name: &'static str,
        serve: impl FnOnce(UnixListener) -> F + Send + 'static,
    ) -> io::Result<Self> {
        let (socket, listener) = Socket::bind(kind, folder, name)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (end, ending) = oneshot::channel();
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let tasks = LocalSet::new();
                tasks.spawn_local(async move {
                    match UnixListener::from_std(listener) {
                        Ok(listener) => serve(listener).await,
                        Err(reason) => log!("Apps can't reach Fae's {name}: {reason}"),
                    }
                });
                // This only fails when the desktop ends.
                let _ = runtime.block_on(tasks.run_until(ending));
            })?;
        Ok(Self {
            socket,
            end: Some(end),
            thread: Some(thread),
        })
    }

    pub fn path(&self) -> &Path {
        &self.socket.path
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        drop(self.end.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Where one is. It is gone when this is dropped.
struct Socket {
    path: PathBuf,
    /// Only if the desktop's own folder has too long a name.
    folder: Option<PathBuf>,
}

impl Socket {
    fn bind(
        kind: SocketType,
        folder: &Path,
        name: &str,
    ) -> io::Result<(Self, std::os::unix::net::UnixListener)> {
        let mut socket = Self {
            path: folder.join(name),
            folder: None,
        };
        if socket.path.as_os_str().len() > LONGEST {
            let folder = format!("fae-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(folder);
            // This fails if someone else has made it.
            std::fs::DirBuilder::new().mode(0o700).create(&folder)?;
            socket.path = folder.join(name);
            socket.folder = Some(folder);
        }
        let _ = std::fs::remove_file(&socket.path);
        let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
        let listener = rustix::net::socket_with(AddressFamily::UNIX, kind, flags, None)?;
        rustix::net::bind(&listener, &SocketAddrUnix::new(&socket.path)?)?;
        rustix::net::listen(&listener, 128)?;
        Ok((socket, listener.into()))
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        if let Some(folder) = &self.folder {
            let _ = std::fs::remove_dir(folder);
        }
    }
}

/// The program's name, as people know it.
pub fn name_of(stream: &UnixStream) -> Option<String> {
    let process = stream.peer_cred().ok()?.pid()?;
    let program = std::fs::read_link(format!("/proc/{process}/exe")).ok()?;
    let name = program.file_name()?.to_str()?;
    // After an update.
    let name = name.trim_end_matches(" (deleted)");
    let mut letters = name.chars();
    let first = letters.next()?;
    Some(first.to_uppercase().chain(letters).collect())
}

/// What an app has sent at once, on a socket that keeps that apart. Zero bytes if the app has gone.
pub async fn receive(stream: &UnixStream, into: &mut [u8]) -> io::Result<usize> {
    loop {
        stream.readable().await?;
        match stream.try_read(into) {
            Err(reason) if reason.kind() == io::ErrorKind::WouldBlock => {}
            result => return result,
        }
    }
}
