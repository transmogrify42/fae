//! How this person's own programs reach a desktop. It is a port that only this computer can reach,
//! and a secret in a file that only this person can read. The number of the port is there too.

use super::super::records::Record;
use fae_protocol::link::Secret;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;

/// The file.
const DOOR: &str = "door";

/// How long someone may take to show the secret.
const PATIENCE: Duration = Duration::from_secs(5);

/// A connection of this person's own programs to a desktop.
pub type Local = std::net::TcpStream;
/// The same in the desktop.
pub type LocalTask = tokio::net::TcpStream;

/// Accepts this person's own programs.
pub struct Door(mpsc::Receiver<LocalTask>);

impl Door {
    /// This has to run in the runtime.
    pub fn open(record: &Record) -> io::Result<Self> {
        let mut secret = Secret::default();
        aws_lc_rs::rand::fill(&mut secret).map_err(|_| io::Error::other("there is no secret"))?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let mut file = record.create(DOOR).map_err(io::Error::other)?;
        file.write_all(&port.to_le_bytes())?;
        file.write_all(&secret)?;
        let listener = tokio::net::TcpListener::from_std(listener)?;
        let (send, receive) = mpsc::channel(1);
        tokio::spawn(async move {
            while !send.is_closed() {
                let Ok((stream, _)) = listener.accept().await else {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                };
                let send = send.clone();
                tokio::spawn(async move {
                    let shown = tokio::time::timeout(PATIENCE, check(stream, &secret));
                    if let Ok(Ok(stream)) = shown.await {
                        let _ = send.send(stream).await;
                    }
                });
            }
        });
        Ok(Self(receive))
    }

    pub async fn next(&mut self) -> io::Result<LocalTask> {
        self.0
            .recv()
            .await
            .ok_or_else(|| io::ErrorKind::BrokenPipe.into())
    }
}

async fn check(mut stream: LocalTask, secret: &Secret) -> io::Result<LocalTask> {
    let mut shown = Secret::default();
    stream.read_exact(&mut shown).await?;
    stream.set_nodelay(true)?;
    let is_right = aws_lc_rs::constant_time::verify_slices_are_equal(&shown, secret).is_ok();
    is_right
        .then_some(stream)
        .ok_or(io::ErrorKind::PermissionDenied.into())
}

/// Connects to one of this person's desktops on this computer.
pub fn connect(record: &Record) -> io::Result<Local> {
    let mut file = std::fs::File::open(record.folder.join(DOOR))?;
    let (mut port, mut secret) = ([0; 2], Secret::default());
    file.read_exact(&mut port)?;
    file.read_exact(&mut secret)?;
    let mut stream = Local::connect((Ipv4Addr::LOCALHOST, u16::from_le_bytes(port)))?;
    stream.set_nodelay(true)?;
    stream.write_all(&secret)?;
    Ok(stream)
}
