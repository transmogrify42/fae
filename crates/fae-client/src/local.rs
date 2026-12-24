//! Reaches a desktop on this computer.

use crate::session::{Problem, Route};
#[cfg(windows)]
use tokio::net::{
    TcpStream as Stream,
    tcp::{OwnedReadHalf, OwnedWriteHalf},
};
#[cfg(unix)]
use tokio::net::{
    UnixStream as Stream,
    unix::{OwnedReadHalf, OwnedWriteHalf},
};

/// A connection to a desktop. It is used up when opened. Nothing asks for a second one, because
/// that needs a token.
pub struct Local(pub Option<crate::Local>);

impl Route for Local {
    type From = OwnedReadHalf;
    type To = OwnedWriteHalf;

    async fn open(&mut self) -> Result<(OwnedReadHalf, OwnedWriteHalf), Problem> {
        let desktop = self.0.take().ok_or("The connection was closed")?;
        let ready = desktop.set_nonblocking(true);
        let stream = ready.and_then(|()| Stream::from_std(desktop));
        stream
            .map(Stream::into_split)
            .map_err(|reason| format!("Can't use the connection: {reason}").into())
    }
}
