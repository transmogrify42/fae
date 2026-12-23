//! Carries messages through a WebSocket, for networks that only let web traffic through.
//!
//! The bytes are the same as on any other connection. The borders between WebSocket
//! messages mean nothing.

use futures_util::{SinkExt, StreamExt};
use std::io;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, duplex};
use tokio::time::{interval, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Message};

/// The name of HTTP/1.1 while setting up encryption.
pub const HTTP: &[u8] = b"http/1.1";

/// The largest WebSocket message. Larger pictures go in several.
const LARGEST: usize = 64 << 10;

/// Each side shows this often that it is still there.
const SIGN_OF_LIFE: Duration = Duration::from_millis(2500);

/// Without any for this long, the connection is lost.
const SILENCE: Duration = Duration::from_secs(10);

fn limits() -> WebSocketConfig {
    // Strangers can send something too, so this limits how much memory that takes. What
    // waits to be written counts too: a ping makes this side answer.
    WebSocketConfig::default()
        .write_buffer_size(LARGEST)
        .max_write_buffer_size(8 * LARGEST)
        .max_message_size(Some(LARGEST))
        .max_frame_size(Some(LARGEST))
}

/// A connection that passes everything on as a WebSocket.
pub struct WebSocket<S>(WebSocketStream<S>);

impl<S: AsyncRead + AsyncWrite + Unpin> WebSocket<S> {
    /// Answers a client that asks for a WebSocket.
    pub async fn accept(stream: S) -> Result<Self, tungstenite::Error> {
        let accepted = tokio_tungstenite::accept_async_with_config(stream, Some(limits()));
        accepted.await.map(Self)
    }

    /// Asks for a WebSocket. `stream` already leads to `computer`, encrypted.
    pub async fn connect(stream: S, computer: &str) -> Result<Self, tungstenite::Error> {
        let address = format!("wss://{computer}/");
        let limits = Some(limits());
        let asked = tokio_tungstenite::client_async_with_config(address, stream, limits);
        asked.await.map(|(socket, _)| Self(socket))
    }

    /// Returns what to read from and write to, and what has to run meanwhile. That ends
    /// when either side closes the connection, after everything written has been sent.
    pub fn open(self) -> (DuplexStream, impl Future<Output = ()>) {
        let (near, far) = duplex(LARGEST);
        (near, async {
            // Whatever goes wrong here ends the connection, which both sides notice.
            let _ = pass_on(self.0, far).await;
        })
    }
}

async fn pass_on<S: AsyncRead + AsyncWrite + Unpin>(
    socket: WebSocketStream<S>,
    near: DuplexStream,
) -> io::Result<()> {
    let (mut to_socket, mut from_socket) = socket.split();
    let (mut from_near, mut to_near) = tokio::io::split(near);
    let sending = async {
        let mut signs = interval(SIGN_OF_LIFE);
        let mut buffer = vec![0; LARGEST];
        loop {
            let message = tokio::select! {
                length = from_near.read(&mut buffer) => match length? {
                    0 => break,
                    length => Message::binary(buffer[..length].to_vec()),
                },
                _ = signs.tick() => Message::Ping(tungstenite::Bytes::new()),
            };
            let sent = timeout(SILENCE, to_socket.send(message)).await?;
            sent.map_err(io::Error::other)?;
        }
        let closed = timeout(SILENCE, to_socket.close()).await?;
        closed.map_err(io::Error::other)
    };
    let receiving = async {
        loop {
            let message = timeout(SILENCE, from_socket.next()).await?;
            match message.transpose().map_err(io::Error::other)? {
                Some(Message::Binary(data)) => to_near.write_all(&data).await?,
                Some(Message::Close(_)) | None => return Ok(()),
                Some(_) => {}
            }
        }
    };
    tokio::select! {
        result = sending => result,
        result = receiving => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn pair() -> (DuplexStream, DuplexStream) {
        let (client, server) = duplex(1000);
        let (client, server) = tokio::join!(
            WebSocket::connect(client, "computer:8032"),
            WebSocket::accept(server),
        );
        let (client, one) = client.unwrap().open();
        let (server, other) = server.unwrap().open();
        tokio::spawn(one);
        tokio::spawn(other);
        (client, server)
    }

    #[tokio::test]
    async fn everything_arrives_before_the_end() {
        let (mut client, mut server) = pair().await;
        let data: Vec<u8> = (0..500_000).map(|number| (number % 251) as u8).collect();
        let sent = data.clone();
        tokio::spawn(async move { server.write_all(&sent).await });
        let mut received = Vec::new();
        client.read_to_end(&mut received).await.unwrap();
        assert!(received == data);
    }

    #[tokio::test(start_paused = true)]
    async fn silence_ends_it_but_having_nothing_to_say_does_not() {
        let (mut client, server) = pair().await;
        let quiet = timeout(Duration::from_secs(60), client.read_u8()).await;
        assert!(quiet.is_err());
        drop(server);

        let (client, server) = duplex(1000);
        let (client, server) = tokio::join!(
            WebSocket::connect(client, "computer:8032"),
            WebSocket::accept(server),
        );
        let (mut client, passing) = client.unwrap().open();
        tokio::spawn(passing);
        // It stays connected, but nobody reads or answers.
        let _server = server.unwrap();
        let ended = timeout(Duration::from_secs(60), client.read_u8()).await;
        assert!(ended.unwrap().is_err());
    }
}
