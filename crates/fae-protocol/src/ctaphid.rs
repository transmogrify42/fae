//! How programs talk to security keys over USB: messages in packets of 64 bytes, each with a channel.
//! This is chapter 11.2 of the Client to Authenticator Protocol.

/// The size of a packet.
pub const PACKET: usize = 64;

/// What fits in the first packet, and in the others.
const FIRST: usize = PACKET - 7;
const LATER: usize = PACKET - 5;

/// The longest message.
pub const LONGEST: usize = FIRST + 128 * LATER;

/// Everyone's channel, for INIT.
pub const EVERYONE: u32 = u32::MAX;

/// The version of this.
pub const VERSION: u8 = 2;

/// The commands.
pub const PING: u8 = 0x01;
/// Of the older protocol, U2F.
pub const MESSAGE: u8 = 0x03;
pub const INIT: u8 = 0x06;
/// Shows which key it is.
pub const WINK: u8 = 0x08;
/// Of the newer protocol, CTAP2.
pub const CBOR_COMMAND: u8 = 0x10;
pub const CANCEL: u8 = 0x11;
/// The command isn't done yet.
pub const WAIT: u8 = 0x3b;
pub const ERROR: u8 = 0x3f;

/// The errors.
pub const UNKNOWN_COMMAND: u8 = 0x01;
pub const WRONG_LENGTH: u8 = 0x03;
pub const WRONG_ORDER: u8 = 0x04;
pub const BUSY: u8 = 0x06;
pub const WRONG_CHANNEL: u8 = 0x0b;
pub const OTHER: u8 = 0x7f;

/// A bit of what a key can do: it knows CTAP2.
pub const CBOR: u8 = 0x04;

/// With [`WAIT`]: the person has to touch the key.
pub const NEEDS_PERSON: u8 = 2;

/// Whether a command only asks which model a key is, and what it knows.
pub fn is_harmless(code: u8, data: &[u8]) -> bool {
    match code {
        CBOR_COMMAND => data == [GET_INFO],
        // The instruction comes after the class.
        MESSAGE => data.get(1) == Some(&GET_VERSION),
        _ => false,
    }
}

const GET_INFO: u8 = 4;
const GET_VERSION: u8 = 3;

pub type Packet = [u8; PACKET];

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub channel: u32,
    pub code: u8,
    pub data: Vec<u8>,
}

/// Data beyond [`LONGEST`] is cut off.
pub fn packets(channel: u32, code: u8, data: &[u8]) -> Vec<Packet> {
    let data = &data[..data.len().min(LONGEST)];
    let start = |head: &[u8], data: &[u8]| {
        let mut packet = [0; PACKET];
        packet[..4].copy_from_slice(&channel.to_be_bytes());
        packet[4..4 + head.len()].copy_from_slice(head);
        packet[4 + head.len()..][..data.len()].copy_from_slice(data);
        packet
    };
    let length = data.len() as u16;
    let (first, rest) = data.split_at(data.len().min(FIRST));
    let mut packets = vec![start(
        &[code | 0x80, (length >> 8) as u8, length as u8],
        first,
    )];
    packets.extend(
        (0..)
            .zip(rest.chunks(LATER))
            .map(|(number, data)| start(&[number], data)),
    );
    packets
}

/// Puts messages back together. Only one is under way at a time.
#[derive(Debug, Default)]
pub struct Gathering {
    message: Option<(Message, usize)>,
    next: u8,
}

/// What is wrong with a packet, and on which channel. The number is one of the errors.
#[derive(Debug, PartialEq)]
pub struct Wrong {
    pub channel: u32,
    pub error: u8,
}

impl Gathering {
    /// Returns the message once it is whole.
    pub fn take(&mut self, packet: &Packet) -> Result<Option<Message>, Wrong> {
        let channel = u32::from_be_bytes([packet[0], packet[1], packet[2], packet[3]]);
        let wrong = |error| Err(Wrong { channel, error });
        let is_first = packet[4] & 0x80 != 0;
        let code = packet[4] & 0x7f;
        let data = if is_first {
            let is_other = (self.message.as_ref()).is_some_and(|(old, _)| old.channel != channel);
            if is_other && code != INIT {
                return wrong(BUSY);
            }
            let length = usize::from(u16::from_be_bytes([packet[5], packet[6]]));
            if length > LONGEST {
                return wrong(WRONG_LENGTH);
            }
            let data = Vec::with_capacity(length);
            let message = Message {
                channel,
                code,
                data,
            };
            self.message = Some((message, length));
            self.next = 0;
            &packet[7..]
        } else {
            match &self.message {
                Some((message, _)) if message.channel == channel => {}
                // The protocol says to ignore it.
                _ => return Ok(None),
            }
            if packet[4] != self.next {
                self.message = None;
                return wrong(WRONG_ORDER);
            }
            self.next += 1;
            &packet[5..]
        };
        let Some((message, length)) = &mut self.message else {
            return Ok(None);
        };
        let left = *length - message.data.len();
        message.data.extend(&data[..data.len().min(left)]);
        if message.data.len() < *length {
            return Ok(None);
        }
        Ok(self.message.take().map(|(message, _)| message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_come_back_together() {
        for length in [0, 1, FIRST, FIRST + 1, FIRST + LATER, 1000, LONGEST] {
            let data: Vec<u8> = (0..length).map(|at| at as u8).collect();
            let packets = packets(7, CBOR_COMMAND, &data);
            let mut gathering = Gathering::default();
            let (last, others) = packets.split_last().unwrap();
            for packet in others {
                assert_eq!(gathering.take(packet), Ok(None));
            }
            let message = gathering.take(last).unwrap().unwrap();
            assert_eq!(message.code, CBOR_COMMAND);
            assert_eq!((message.channel, message.data), (7, data));
        }
    }

    #[test]
    fn wrong_packets_end_a_message_and_others_dont() {
        let long = packets(7, PING, &[1; 200]);
        let mut gathering = Gathering::default();
        assert_eq!(gathering.take(&long[0]), Ok(None));
        let busy = Wrong {
            channel: 8,
            error: BUSY,
        };
        assert_eq!(gathering.take(&packets(8, PING, b"")[0]), Err(busy));
        assert_eq!(gathering.take(&packets(8, PING, &[1; 200])[1]), Ok(None));
        let order = Wrong {
            channel: 7,
            error: WRONG_ORDER,
        };
        assert_eq!(gathering.take(&long[2]), Err(order));
        assert_eq!(gathering.take(&long[1]), Ok(None));
        let mut long = long[0];
        long[5..7].copy_from_slice(&u16::MAX.to_be_bytes());
        assert_eq!(gathering.take(&long).unwrap_err().error, WRONG_LENGTH);
    }
}
