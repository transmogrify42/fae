//! Reaches a desktop on this computer.

use crate::session::Route;
use std::os::unix::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

/// A connection to a desktop's socket. It is used up when opened. Nothing asks for a second
/// one, because that needs a token.
pub struct Local(pub Option<UnixStream>);

impl Route for Local {
    type From = OwnedReadHalf;
    type To = OwnedWriteHalf;

    async fn open(&mut self) -> Result<(OwnedReadHalf, OwnedWriteHalf), String> {
        let desktop = self.0.take().ok_or("The connection was closed")?;
        let ready = desktop.set_nonblocking(true);
        let stream = ready.and_then(|()| tokio::net::UnixStream::from_std(desktop));
        stream
            .map(tokio::net::UnixStream::into_split)
            .map_err(|reason| format!("Can't use the connection: {reason}"))
    }
}
