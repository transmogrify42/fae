//! A connection to a desktop: decodes what arrives, and sends what the person does.

use fae_protocol::{Cursor, Picture, ToClient, ToServer, VERSION, receive, send};
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use std::collections::VecDeque;
use std::io;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{Mutex, Notify};

/// What happens in a session.
#[derive(Debug)]
pub enum Event {
    /// This also happens every time that the session comes back.
    Connected {
        title: String,
        width: u16,
        height: u16,
    },
    Frame(Frame),
    Cursor(CursorImage),
    /// The connection is lost, and the session is trying to come back.
    Lost,
    /// The session is over, and why. Nothing follows this.
    Ended(String),
}

/// A picture of the desktop in BT.709 color with limited range. Four pixels share a color.
#[derive(Debug)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// Brightness, then blue and red, which are half as wide and half as high.
    pub planes: [Vec<u8>; 3],
    /// Bytes from one row to the next in each of them.
    pub strides: [u32; 3],
}

/// The mouse cursor, as RGBA rows. Color is not multiplied by alpha. Empty when hidden.
#[derive(Debug)]
pub struct CursorImage {
    pub width: u16,
    pub height: u16,
    pub hotspot: (u16, u16),
    pub pixels: Vec<u8>,
}

/// Sends what the person does to the desktop.
#[derive(Clone)]
pub struct Remote(UnboundedSender<Vec<u8>>);

impl Remote {
    pub fn send(&self, message: ToServer) {
        // This only fails after the session has ended, which has its own event.
        let _ = self.0.send(message.to_bytes());
    }
}

/// A way to reach a desktop.
pub trait Route {
    type From: AsyncRead + Unpin;
    type To: AsyncWrite + Unpin + Send + 'static;

    /// Makes a new connection.
    fn open(&mut self) -> impl Future<Output = Result<(Self::From, Self::To), String>>;

    /// What may prove that this person can connect. The server accepts any one of them. An
    /// empty one is for routes that already prove it.
    fn secrets(&self) -> Vec<Vec<u8>> {
        vec![Vec::new()]
    }

    /// Keeps the secret for coming back, for the next session.
    fn keep(&self, _token: &[u8]) {}

    /// Ends the last connection, and makes sure that the other side knows.
    fn close(&mut self) -> impl Future<Output = ()> {
        async {}
    }
}

/// A session that is running.
pub struct Running {
    pub remote: Remote,
    leave: Arc<Notify>,
    thread: JoinHandle<()>,
}

impl Running {
    /// Ends the session, if it hasn't ended yet.
    pub fn leave(self) {
        self.leave.notify_one();
        // If it has crashed, it is over too.
        let _ = self.thread.join();
    }
}

/// Starts a session on its own threads. `on_event` is called for everything that happens.
///
/// If the server gave out a token, the session comes back by itself after the connection
/// is lost, and tries that until it works.
pub fn start(
    mut route: impl Route + Send + 'static,
    mut on_event: impl FnMut(Event) + Send + 'static,
) -> io::Result<Running> {
    let (messages, to_send) = unbounded_channel();
    let remote = Remote(messages);
    let mut session = Session {
        remote: remote.clone(),
        to_send: Arc::new(Mutex::new(to_send)),
        secrets: route.secrets().into(),
        can_come_back: false,
    };
    // The session decodes on its own thread. Sending happens on another, so that input
    // doesn't wait for a picture to be decoded.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    let leave = Arc::new(Notify::new());
    let leaving = Arc::clone(&leave);
    let thread = std::thread::Builder::new()
        .name("session".into())
        .spawn(move || {
            runtime.block_on(async {
                let reason = tokio::select! {
                    reason = session.run(&mut route, &mut on_event) => Some(reason),
                    () = leaving.notified() => None,
                };
                route.close().await;
                if let Some(reason) = reason {
                    on_event(Event::Ended(reason));
                }
            });
        })?;
    Ok(Running {
        remote,
        leave,
        thread,
    })
}

struct Session {
    remote: Remote,
    to_send: Arc<Mutex<UnboundedReceiver<Vec<u8>>>>,
    /// The first one is in use.
    secrets: VecDeque<Vec<u8>>,
    can_come_back: bool,
}

/// Why a connection ended.
enum End {
    /// The server ended it.
    Final(String),
    /// The server didn't accept the secret.
    Refused(String),
    /// The connection failed. Another one may work.
    Lost(String),
}

/// How long to wait between two attempts to come back.
const PAUSE: Duration = Duration::from_secs(1);

impl Session {
    /// Returns why it ended.
    async fn run(&mut self, route: &mut impl Route, on_event: &mut impl FnMut(Event)) -> String {
        loop {
            let end = match route.open().await {
                Ok((from, to)) => self.use_connection(route, from, to, on_event).await,
                Err(reason) => End::Lost(reason),
            };
            match end {
                End::Lost(_) if self.can_come_back => {
                    on_event(Event::Lost);
                    tokio::time::sleep(PAUSE).await;
                }
                End::Refused(_) if self.secrets.len() > 1 => {
                    self.secrets.pop_front();
                }
                End::Final(reason) | End::Refused(reason) | End::Lost(reason) => return reason,
            }
        }
    }

    async fn use_connection(
        &mut self,
        route: &impl Route,
        from: impl AsyncRead + Unpin,
        mut to: impl AsyncWrite + Unpin + Send + 'static,
        on_event: &mut impl FnMut(Event),
    ) -> End {
        let hello = ToServer::Hello {
            version: VERSION,
            secret: self.secrets.front().map_or(&[], Vec::as_slice),
        };
        if let Err(reason) = send(&mut to, &hello.to_bytes()).await {
            return End::Lost(format!("The connection was lost: {reason}"));
        }
        let to_send = Arc::clone(&self.to_send);
        let sending = tokio::spawn(async move {
            let mut messages = to_send.lock().await;
            // What the person did while there was no connection is out of date.
            while messages.try_recv().is_ok() {}
            while let Some(message) = messages.recv().await {
                if send(&mut to, &message).await.is_err() {
                    // The receiving side sees that too, and knows why.
                    return;
                }
            }
        });
        let end = self.receive_all(route, from, on_event).await;
        sending.abort();
        let _ = sending.await;
        end
    }

    async fn receive_all(
        &mut self,
        route: &impl Route,
        mut from: impl AsyncRead + Unpin,
        on_event: &mut impl FnMut(Event),
    ) -> End {
        let mut decoder = match Decoder::new() {
            Ok(decoder) => decoder,
            Err(reason) => return End::Final(format!("Can't decode video: {reason}")),
        };
        loop {
            let message = match receive(&mut from).await {
                Ok(Some(message)) => message,
                Ok(None) => return End::Lost("The connection was closed".into()),
                Err(reason) => return End::Lost(format!("The connection was lost: {reason}")),
            };
            match message.to_client() {
                Ok(Some(ToClient::Welcome {
                    title,
                    width,
                    height,
                    token,
                    ..
                })) => {
                    if !token.is_empty() {
                        route.keep(token);
                        self.secrets = [token.to_vec()].into();
                        self.can_come_back = true;
                    }
                    on_event(Event::Connected {
                        title: title.to_owned(),
                        width,
                        height,
                    });
                }
                Ok(Some(ToClient::Picture(picture))) => {
                    match decode(&mut decoder, &picture) {
                        Ok(Some(frame)) => on_event(Event::Frame(frame)),
                        Ok(None) => {}
                        Err(_) => self.remote.send(ToServer::StartOver),
                    }
                    // Only now, so that the server doesn't send more than this can decode.
                    self.remote.send(ToServer::Received {
                        picture: picture.number,
                    });
                }
                Ok(Some(ToClient::Cursor(cursor))) => {
                    on_event(Event::Cursor(read_cursor(&cursor)));
                }
                Ok(Some(ToClient::Refused(reason))) => return End::Refused(reason.to_owned()),
                Ok(Some(ToClient::Ended(reason))) => return End::Final(reason.to_owned()),
                // A newer server may send things that this version doesn't know.
                Ok(None) => {}
                Err(reason) => {
                    return End::Final(format!("The server sent something damaged: {reason}"));
                }
            }
        }
    }
}

fn decode(decoder: &mut Decoder, picture: &Picture) -> Result<Option<Frame>, openh264::Error> {
    let Some(decoded) = decoder.decode(picture.data)? else {
        return Ok(None);
    };
    let (width, height) = decoded.dimensions();
    let strides = decoded.strides();
    Ok(Some(Frame {
        width: width as u32,
        height: height as u32,
        planes: [decoded.y().into(), decoded.u().into(), decoded.v().into()],
        strides: [strides.0, strides.1, strides.2].map(|stride| stride as u32),
    }))
}

fn read_cursor(cursor: &Cursor) -> CursorImage {
    let mut pixels = cursor.pixels.to_vec();
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = u16::from(pixel[3]);
        for color in &mut pixel[..3] {
            let full = (u16::from(*color) * 255).checked_div(alpha);
            *color = full.unwrap_or(0).min(255) as u8;
        }
    }
    CursorImage {
        width: cursor.width,
        height: cursor.height,
        hotspot: cursor.hotspot,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_colors_are_no_longer_multiplied_by_alpha() {
        let cursor = read_cursor(&Cursor {
            width: 3,
            height: 1,
            hotspot: (0, 0),
            pixels: &[100, 50, 0, 100, 0, 0, 0, 0, 9, 8, 7, 255],
        });
        assert_eq!(cursor.pixels, [255, 127, 0, 100, 0, 0, 0, 0, 9, 8, 7, 255]);
    }
}
