//! Sound in packets, each with the one before in case that was lost. What clients say goes the same
//! way as what they hear, but there the packets have to find their way around the stream.

use super::{Packets, SMALLEST, TALK};
use fae_protocol::{Received, ToServer};
use quinn::{Connection, SendStream};
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::mpsc;

/// How many packets may wait for whoever reads them. That is a second and a half with two microphones.
const UNHEARD: usize = 300;

/// How a message starts, which is enough to know its length.
const START: usize = 8;

/// Numbers sounds, and adds the one before to each.
#[derive(Default)]
pub struct Repeating {
    count: u32,
    last: Vec<u8>,
}

impl Repeating {
    /// None if it is too large.
    pub fn packet(&mut self, kind: u8, message: &[u8], largest: usize) -> Option<Vec<u8>> {
        self.count += 1;
        let mut packet = vec![kind];
        packet.extend(self.count.to_le_bytes());
        packet.extend(message);
        if packet.len() > largest {
            self.last.clear();
            return None;
        }
        if packet.len() + self.last.len() <= largest {
            packet.append(&mut self.last);
        }
        message.clone_into(&mut self.last);
        Some(packet)
    }
}

/// Takes out what is new. Only remembers the last number.
#[derive(Default)]
pub struct Newest(u32);

impl Newest {
    /// One message, or two if the packet before was lost.
    pub fn take<'a>(&mut self, packet: &'a [u8]) -> impl Iterator<Item = &'a [u8]> + use<'a> {
        let (before, new) = self.read(packet).unzip();
        before.flatten().into_iter().chain(new)
    }

    fn read<'a>(&mut self, packet: &'a [u8]) -> Option<(Option<&'a [u8]>, &'a [u8])> {
        let number = u32::from_le_bytes(*packet.get(1..)?.first_chunk()?);
        let messages = &packet[5..];
        let (new, before) = messages.split_at_checked(fae_protocol::length(messages)?)?;
        if number <= self.0 {
            return None;
        }
        let is_missing = number > self.0 + 1;
        self.0 = number;
        let is_whole = fae_protocol::length(before) == Some(before.len());
        Some(((is_missing && is_whole).then_some(before), new))
    }
}

/// Follows where messages end in what passes by.
#[derive(Default)]
struct Ends {
    /// How the next message starts, as far as it is known.
    start: Vec<u8>,
    /// How much of the current one is still to come.
    left: usize,
}

impl Ends {
    fn is_between(&self) -> bool {
        self.start.is_empty() && self.left == 0
    }

    fn pass(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let (known, rest) = if self.left > 0 {
                let known = self.left.min(bytes.len());
                self.left -= known;
                (known, &bytes[known..])
            } else {
                let known = (START - self.start.len()).min(bytes.len());
                self.start.extend(&bytes[..known]);
                (known, &bytes[known..])
            };
            debug_assert!(known > 0);
            if self.start.len() == START {
                // Without a length it is no message, and whoever reads it ends the connection.
                let length = fae_protocol::length(&self.start).unwrap_or(usize::MAX);
                self.left = length - START;
                self.start.clear();
            }
            bytes = rest;
        }
    }
}

/// Where clients write to. What a microphone hears goes in packets, and everything else in the stream.
pub struct Speaking {
    connection: Connection,
    stream: SendStream,
    ends: Ends,
    repeating: Repeating,
}

impl Speaking {
    pub fn new(connection: Connection, stream: SendStream) -> Self {
        Self {
            connection,
            stream,
            ends: Ends::default(),
            repeating: Repeating::default(),
        }
    }

    /// Whether this was a whole message that went in a packet.
    fn says(&mut self, bytes: &[u8]) -> bool {
        let is_whole = self.ends.is_between() && fae_protocol::length(bytes) == Some(bytes.len());
        if !is_whole || !is_said(bytes) {
            return false;
        }
        let room = self.connection.max_datagram_size().unwrap_or(0);
        let packet = self.repeating.packet(TALK, bytes, room);
        packet.is_some_and(|packet| self.connection.send_datagram(packet.into()).is_ok())
    }
}

fn is_said(message: &[u8]) -> bool {
    // Voices are small, so there is no need to read a large file.
    message.len() < SMALLEST
        && matches!(
            Received::read(message).as_ref().map(Received::to_server),
            Some(Ok(Some(ToServer::Speak { .. } | ToServer::Talk { .. })))
        )
}

impl AsyncWrite for Speaking {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        if self.says(bytes) {
            return Poll::Ready(Ok(bytes.len()));
        }
        let count = ready!(AsyncWrite::poll_write(
            Pin::new(&mut self.stream),
            context,
            bytes
        ))?;
        self.ends.pass(&bytes[..count]);
        Poll::Ready(Ok(count))
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

/// Where the packets of a client go.
pub struct Mouth {
    newest: Newest,
    to: mpsc::Sender<Vec<u8>>,
}

impl Mouth {
    /// Ignores what isn't sound.
    pub fn hear(&mut self, packets: Packets, packet: &[u8]) {
        let packet = packets.unwrap(packet);
        if packet.first() != Some(&TALK) {
            return;
        }
        for message in self.newest.take(packet).filter(|message| is_said(message)) {
            // If nobody reads them, they are too late anyway.
            let _ = self.to.try_send(message.to_vec());
        }
    }
}

/// Everything from a client: the stream, with the packets in between its messages.
pub struct Heard<R> {
    stream: R,
    ends: Ends,
    packets: mpsc::Receiver<Vec<u8>>,
    current: io::Cursor<Vec<u8>>,
}

impl<R> Heard<R> {
    pub fn new(stream: R) -> (Self, Mouth) {
        let (to, packets) = mpsc::channel(UNHEARD);
        let heard = Self {
            stream,
            ends: Ends::default(),
            packets,
            current: io::Cursor::default(),
        };
        let newest = Newest::default();
        (heard, Mouth { newest, to })
    }

    fn has_current(&self) -> bool {
        self.current.position() < self.current.get_ref().len() as u64
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for Heard<R> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if !self.has_current()
            && self.ends.is_between()
            && let Poll::Ready(Some(message)) = self.packets.poll_recv(context)
        {
            self.current = io::Cursor::new(message);
        }
        if self.has_current() {
            return Pin::new(&mut self.current).poll_read(context, buffer);
        }
        // Only up to where the message ends, so that a packet can come next.
        let left = match self.ends.left {
            0 => START - self.ends.start.len(),
            left => left,
        };
        let mut part = buffer.take(left);
        ready!(Pin::new(&mut self.stream).poll_read(context, &mut part))?;
        let count = part.filled().len();
        self.ends.pass(part.filled());
        // `part` starts where `buffer` was filled to, and what it has got is initialized.
        let end = buffer.filled().len() + count;
        buffer.initialize_unfilled_to(count);
        buffer.set_filled(end);
        Poll::Ready(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fae_protocol::receive;

    fn talk(number: u64) -> Vec<u8> {
        let packet = &[number as u8; 90];
        ToServer::Talk { number, packet }.to_bytes()
    }

    #[test]
    fn one_lost_packet_is_no_loss() {
        let (mut repeating, mut newest) = (Repeating::default(), Newest::default());
        let mut packet = |number| repeating.packet(TALK, &talk(number), 1000).unwrap();
        let [first, _lost, third, fourth] = [1, 2, 3, 4].map(&mut packet);
        let mut take = |packet: &[u8]| newest.take(packet).map(<[u8]>::to_vec).collect::<Vec<_>>();
        assert_eq!(take(&first), [talk(1)]);
        assert_eq!(take(&third), [talk(2), talk(3)]);
        assert!(take(&third).is_empty());
        assert_eq!(take(&fourth), [talk(4)]);
        assert!(take(&[TALK, 9]).is_empty());
    }

    #[tokio::test]
    async fn packets_come_between_messages() {
        let text = "a".repeat(1000);
        let message = ToServer::Text(&text).to_bytes();
        let (first, second) = message.split_at(500);
        let (mut to, from) = tokio::io::duplex(1 << 16);
        let (mut heard, mut mouth) = Heard::new(from);
        tokio::io::AsyncWriteExt::write_all(&mut to, first)
            .await
            .unwrap();
        let mut reading = Box::pin(async {
            let mut all = Vec::new();
            for _ in 0..3 {
                let message = receive(&mut heard).await.unwrap().unwrap();
                all.push(match message.to_server().unwrap().unwrap() {
                    ToServer::Text(text) => text.len() as u64,
                    ToServer::Talk { number, .. } => number,
                    _ => panic!("nobody sent that"),
                });
            }
            all
        });
        // The first half of the text is read, and then someone talks.
        let short = std::time::Duration::from_millis(20);
        assert!(tokio::time::timeout(short, &mut reading).await.is_err());
        let mut repeating = Repeating::default();
        for number in [1, 2] {
            let packet = repeating.packet(TALK, &talk(number), 1000).unwrap();
            mouth.hear(Packets::Plain, &packet);
        }
        tokio::io::AsyncWriteExt::write_all(&mut to, second)
            .await
            .unwrap();
        assert_eq!(reading.await, [1000, 1, 2]);
    }
}
