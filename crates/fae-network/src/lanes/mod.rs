//! Keeps lost data from holding up everything else. In a stream, whatever comes after it has to wait
//! until it has been sent again.
//!
//! So sound goes in packets of its own as soon as the other side has shown that they arrive. Pictures
//! do too, once the network has lost something. They have parity then, as much as the network usually
//! loses. Until then a stream is cheaper. What a microphone hears goes to the other side like that too.
//! All other messages stay in the stream.

mod coding;
mod receiving;
mod sending;
mod speaking;

use crate::carrying::SILENT;
use fae_protocol::{Received, ToClient};
use quinn::{Connection, SendDatagramError, SendStream};
use receiving::Receiving;
use sending::Sending;
pub use speaking::{Heard, Mouth, Speaking};
use std::collections::VecDeque;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};
use tokio::sync::mpsc;
use tokio::time::{MissedTickBehavior, sleep_until};

/// What a packet is, in its first byte. The first two are from the client.
const HELLO: u8 = 0;
const ASK: u8 = 1;
const PART: u8 = 2;
const SOUND: u8 = 3;
const PARITY: u8 = 4;
const VOICES: u8 = 5;
/// From the client again.
const TALK: u8 = 6;

/// Sound of different kinds. Each is numbered for itself, because each packet repeats the one before.
const SOUNDS: [u8; 2] = [SOUND, VOICES];

/// What is in front of the data of each part: how many pictures came over the stream before, how much
/// of the picture is left from here on, and how much of that is in here. Parity covers this too.
const PART_HEAD: usize = 10;

/// What is in front of a parity: its kind, the first part and how many it covers, its index, and how
/// long a packet takes there and back.
const PARITY_HEAD: usize = 9;

/// Packets smaller than this aren't worth it. All networks for QUIC carry more.
const SMALLEST: usize = 500;

/// All networks for QUIC carry this. A network may carry more now and less later, but what is sent
/// again has to have the same size as before.
const LARGEST: usize = 1150;

/// How much may wait here, so that whoever sends notices that it is too much.
const WAITING: usize = 512 << 10;

/// How much the other side may not have confirmed yet. That is what is on the way, and more.
const KEPT: usize = 16 << 20;

/// How often the client says hello, until something comes.
const HELLOS: u32 = 10;
const PAUSE: Duration = Duration::from_millis(500);

/// How many bytes of packets QUIC may keep until it can send them.
pub const BUFFER: usize = 64 << 10;

/// Browsers need three for HTTP/3 itself.
pub const UNI_STREAMS: u32 = 3;

/// How many messages may wait for whoever reads them.
const UNREAD: usize = 64;

/// How packets start. In WebTransport, that is the number of the session, and there is only one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Packets {
    Plain,
    WebTransport,
}

impl Packets {
    fn wrap(self, packet: Vec<u8>) -> Vec<u8> {
        match self {
            Self::Plain => packet,
            Self::WebTransport => [&[0], &packet[..]].concat(),
        }
    }

    fn unwrap(self, packet: &[u8]) -> &[u8] {
        match self {
            Self::Plain => packet,
            Self::WebTransport => packet.get(1..).unwrap_or_default(),
        }
    }
}

enum Kind {
    Picture,
    /// One of `SOUNDS`.
    Sound(u8),
    Other,
}

fn kind(message: &[u8]) -> Kind {
    match Received::read(message).as_ref().map(Received::to_client) {
        Some(Ok(Some(ToClient::Picture(_)))) => Kind::Picture,
        Some(Ok(Some(ToClient::Sound { .. }))) => Kind::Sound(SOUND),
        Some(Ok(Some(ToClient::Voices { .. }))) => Kind::Sound(VOICES),
        _ => Kind::Other,
    }
}

/// Takes the first whole message out of what has arrived.
fn split(bytes: &mut Vec<u8>) -> io::Result<Option<Vec<u8>>> {
    if bytes.len() < 8 {
        return Ok(None);
    }
    let length = fae_protocol::length(bytes).ok_or(io::ErrorKind::InvalidData)?;
    if bytes.len() < length {
        return Ok(None);
    }
    let rest = bytes.split_off(length);
    Ok(Some(std::mem::replace(bytes, rest)))
}

/// Sends messages to a client until `from` ends, and gives `mouth` what it says.
pub async fn send(
    connection: &Connection,
    packets: Packets,
    mut from: impl AsyncRead + Unpin,
    to: &mut SendStream,
    mut mouth: Mouth,
) -> io::Result<()> {
    let mut sending = Sending::new();
    let mut can_receive = false;
    let mut read = Vec::new();
    let mut has_ended = false;
    let mut stream: Vec<u8> = Vec::new();
    let mut waiting: VecDeque<Vec<u8>> = VecDeque::new();
    let mut waiting_bytes = 0;
    let mut looks = tokio::time::interval(SILENT);
    looks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        // Everything that has arrived, as long as there is room.
        while stream.len() + waiting_bytes < WAITING
            && sending.bytes() < KEPT
            && let Some(message) = split(&mut read)?
        {
            let room = connection.max_datagram_size().unwrap_or(0).min(LARGEST);
            let room = room.saturating_sub(packets.wrap(Vec::new()).len());
            let is_possible = can_receive && room >= SMALLEST;
            match kind(&message) {
                Kind::Sound(kind) if is_possible => match sending.sound(kind, &message, room) {
                    // Sound can't wait for pictures.
                    Some(packet) => {
                        waiting_bytes += packet.len();
                        waiting.push_front(packets.wrap(packet));
                    }
                    None => stream.extend(message),
                },
                Kind::Picture => {
                    let path = connection.stats().path;
                    sending.update_loss(path.sent_packets, path.lost_packets);
                    if sending.has_started() || is_possible && path.lost_packets > 0 {
                        let round_trip = connection.rtt();
                        let room = room.max(SMALLEST);
                        let parts = sending.picture(&message, room, round_trip, Instant::now());
                        for packet in parts {
                            waiting_bytes += packet.len();
                            waiting.push_back(packets.wrap(packet));
                        }
                    } else {
                        sending.streamed();
                        stream.extend(message);
                    }
                }
                _ => stream.extend(message),
            }
        }
        if has_ended && stream.is_empty() && waiting.is_empty() {
            return Ok(());
        }
        let has_room = stream.len() + waiting_bytes < WAITING && sending.bytes() < KEPT;
        let look_at = sending
            .look_at()
            .filter(|_| waiting.is_empty() && !has_ended);
        tokio::select! {
            asked = connection.read_datagram() => {
                let asked = asked?;
                mouth.hear(packets, &asked);
                let asked = packets.unwrap(&asked);
                can_receive = true;
                for packet in sending.answer(asked, connection.rtt(), WAITING.saturating_sub(waiting_bytes), Instant::now()) {
                    waiting_bytes += packet.len();
                    waiting.push_front(packets.wrap(packet));
                }
            }
            sent = connection.send_datagram_wait(waiting.front().cloned().unwrap_or_default().into()), if !waiting.is_empty() => {
                match sent {
                    // The other side asks for what is missing.
                    Ok(()) | Err(SendDatagramError::TooLarge) => {}
                    Err(SendDatagramError::ConnectionLost(reason)) => return Err(reason.into()),
                    Err(reason) => return Err(io::Error::other(reason)),
                }
                let packet = waiting.pop_front().unwrap_or_default();
                sending.goes_out(packets.unwrap(&packet), goes_out(connection));
                waiting_bytes -= packet.len() - packets.wrap(Vec::new()).len();
            }
            written = to.write(&stream), if !stream.is_empty() => {
                stream.drain(..written?);
            }
            count = from.read_buf(&mut read), if has_room && !has_ended => {
                has_ended = count? == 0;
            }
            _ = looks.tick(), if !waiting.is_empty() || !stream.is_empty() => {
                // After a silence, `carrying` lets a bit more through. `quinn` only asks it when something
                // happens, and setting what is set already is enough for that.
                connection.set_max_concurrent_uni_streams(UNI_STREAMS.into());
            }
            () = wait(look_at) => {
                if let Some(packet) = sending.look(connection.rtt(), Instant::now()) {
                    waiting_bytes += packet.len();
                    waiting.push_back(packets.wrap(packet));
                }
            }
        }
    }
}

/// When the last packet in QUIC's buffer goes out, at the speed that it sends with now.
fn goes_out(connection: &Connection) -> Instant {
    let before = BUFFER.saturating_sub(connection.datagram_send_buffer_space());
    let path = connection.stats().path;
    let round_trips = before as f64 / path.cwnd.max(1) as f64;
    Instant::now() + path.rtt.mul_f64(round_trips)
}

async fn wait(until: Option<Instant>) {
    match until {
        Some(until) => sleep_until(until.into()).await,
        None => std::future::pending().await,
    }
}

/// Everything that comes from a server, in the right order.
pub struct Gathered {
    messages: mpsc::Receiver<io::Result<Vec<u8>>>,
    current: io::Cursor<Vec<u8>>,
}

impl Gathered {
    pub fn new(connection: Connection, from: impl AsyncRead + Unpin + Send + 'static) -> Self {
        let (to, messages) = mpsc::channel(UNREAD);
        tokio::spawn(async move {
            if let Err(reason) = gather(&connection, from, &to).await {
                let _ = to.send(Err(reason)).await;
            }
        });
        Self {
            messages,
            current: io::Cursor::default(),
        }
    }
}

impl AsyncRead for Gathered {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        while self.current.position() == self.current.get_ref().len() as u64 {
            match ready!(self.messages.poll_recv(context)) {
                Some(message) => self.current = io::Cursor::new(message?),
                None => return Poll::Ready(Ok(())),
            }
        }
        Pin::new(&mut self.current).poll_read(context, buffer)
    }
}

async fn gather(
    connection: &Connection,
    mut from: impl AsyncRead + Unpin,
    to: &mpsc::Sender<io::Result<Vec<u8>>>,
) -> io::Result<()> {
    let mut receiving = Receiving::default();
    let mut read = Vec::new();
    let mut hellos = 0;
    let mut hello_at = Some(Instant::now());
    loop {
        while let Some(message) = split(&mut read)? {
            let is_picture = matches!(kind(&message), Kind::Picture);
            receiving.streamed(message, is_picture);
        }
        while let Some(message) = receiving.next() {
            if to.send(Ok(message)).await.is_err() {
                return Ok(());
            }
        }
        let ask_at = receiving.ask_at(Instant::now());
        tokio::select! {
            count = from.read_buf(&mut read) => {
                if count? == 0 {
                    return Ok(());
                }
            }
            packet = connection.read_datagram() => {
                // The stream says why the connection has ended.
                match packet {
                    Ok(packet) => {
                        hello_at = None;
                        receiving.packet(&packet, Instant::now());
                    }
                    Err(_) => {
                        while from.read_buf(&mut read).await? > 0 {}
                        return Ok(());
                    }
                }
            }
            () = wait(ask_at) => {
                let _ = connection.send_datagram(receiving.ask(Instant::now()).into());
            }
            () = wait(hello_at) => {
                let _ = connection.send_datagram(vec![HELLO].into());
                hellos += 1;
                hello_at = (hellos < HELLOS).then(|| Instant::now() + PAUSE);
            }
            () = to.closed() => return Ok(()),
        }
    }
}
