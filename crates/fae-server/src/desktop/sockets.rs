//! Sockets that only the desktop's owner can use.

use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};

/// The longest name that a socket can have.
const LONGEST: usize = 107;

/// Where one is. It is gone when this is dropped.
pub struct Socket {
    pub path: PathBuf,
    /// Only if the desktop's own folder has too long a name.
    folder: Option<PathBuf>,
}

impl Socket {
    /// `folder` is one that only this person can open.
    pub fn bind(folder: &Path, name: &str) -> io::Result<(Self, UnixListener)> {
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
        let listener = UnixListener::bind(&socket.path)?;
        listener.set_nonblocking(true)?;
        Ok((socket, listener))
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
