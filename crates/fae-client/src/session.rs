//! A connection to a desktop: decodes what arrives, and sends what the person does.

use fae_protocol::{Cursor, Picture, ToClient, ToServer, VERSION, receive, send};
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use std::io;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// What happens in a session.
#[derive(Debug)]
pub enum Event {
    Connected {
        title: String,
        width: u16,
        height: u16,
    },
    Frame(Frame),
    Cursor(CursorImage),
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

/// Starts a session on its own threads. `open` makes the connection, and `on_event` is
/// called for everything that happens.
pub fn start<From, To>(
    open: impl Future<Output = Result<(From, To), String>> + Send + 'static,
    mut on_event: impl FnMut(Event) + Send + 'static,
) -> io::Result<Remote>
where
    From: AsyncRead + Unpin + Send + 'static,
    To: AsyncWrite + Unpin + Send + 'static,
{
    let (messages, to_send) = unbounded_channel();
    let remote = Remote(messages);
    let confirm = remote.clone();
    // The session decodes on its own thread. Sending happens on another, so that input
    // doesn't wait for a picture to be decoded.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    std::thread::Builder::new()
        .name("session".into())
        .spawn(move || {
            let reason = runtime.block_on(async {
                let (from, to) = match open.await {
                    Ok(connection) => connection,
                    Err(reason) => return reason,
                };
                tokio::spawn(send_all(to, to_send));
                receive_all(from, &confirm, &mut on_event).await
            });
            on_event(Event::Ended(reason));
        })?;
    Ok(remote)
}

async fn send_all(mut to: impl AsyncWrite + Unpin, mut messages: UnboundedReceiver<Vec<u8>>) {
    while let Some(message) = messages.recv().await {
        if send(&mut to, &message).await.is_err() {
            // The receiving side sees that too, and knows why.
            return;
        }
    }
}

/// Returns why the session ended.
async fn receive_all(
    mut from: impl AsyncRead + Unpin,
    remote: &Remote,
    on_event: &mut impl FnMut(Event),
) -> String {
    remote.send(ToServer::Hello {
        version: VERSION,
        secret: &[],
    });
    let mut decoder = match Decoder::new() {
        Ok(decoder) => decoder,
        Err(reason) => return format!("Can't decode video: {reason}"),
    };
    loop {
        let message = match receive(&mut from).await {
            Ok(Some(message)) => message,
            Ok(None) => return "The connection was closed".into(),
            Err(reason) => return format!("The connection was lost: {reason}"),
        };
        match message.to_client() {
            Ok(Some(ToClient::Welcome {
                title,
                width,
                height,
                ..
            })) => on_event(Event::Connected {
                title: title.to_owned(),
                width,
                height,
            }),
            Ok(Some(ToClient::Picture(picture))) => {
                match decode(&mut decoder, &picture) {
                    Ok(Some(frame)) => on_event(Event::Frame(frame)),
                    Ok(None) => {}
                    Err(_) => remote.send(ToServer::StartOver),
                }
                // Only now, so that the server doesn't send more than this can decode.
                remote.send(ToServer::Received {
                    picture: picture.number,
                });
            }
            Ok(Some(ToClient::Cursor(cursor))) => on_event(Event::Cursor(read_cursor(&cursor))),
            Ok(Some(ToClient::Refused(reason) | ToClient::Ended(reason))) => {
                return reason.to_owned();
            }
            // A newer server may send things that this version doesn't know.
            Ok(None) => {}
            Err(reason) => return format!("The server sent something damaged: {reason}"),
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
