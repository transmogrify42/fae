//! Turns pictures and sound into packets, and repeats what gets lost.

use super::coding::{MOST, add_part};
use super::{ASK, PICTURE, SHARD_HEAD, SOUND};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Loss is counted over this many packets.
const COUNTED: u64 = 200;

/// The usual loss is the one in the middle of the last ones. This doesn't take a moment with too much
/// data for a bad network.
const REMEMBERED: usize = 15;

/// Less loss than this isn't worth any parity.
const HARDLY: f64 = 0.0005;

/// More than this is no loss that parity helps against.
const MOST_LOSS: f64 = 0.2;

/// How long to wait at least before looking whether the last picture has arrived.
const LOOK: Duration = Duration::from_millis(30);
const LONGEST_LOOK: Duration = Duration::from_secs(1);

pub struct Sending {
    /// Pictures that went over the stream, before the first loss.
    streamed: u32,
    /// The number of the last picture in packets.
    last: u32,
    /// Those that the other side doesn't have for sure.
    kept: VecDeque<Kept>,
    sounds: u32,
    last_sound: Vec<u8>,
    loss: Loss,
    look_at: Option<Instant>,
    look_again: Duration,
}

struct Kept {
    number: u32,
    message: Vec<u8>,
    size: usize,
    /// How many parts each block has, and its next parity.
    blocks: Vec<(usize, u8)>,
}

#[derive(Default)]
struct Loss {
    sent: u64,
    lost: u64,
    lately: VecDeque<f64>,
    usual: f64,
}

impl Loss {
    /// Takes how many packets were sent and lost since the connection started.
    fn update(&mut self, sent: u64, lost: u64) {
        if sent < self.sent + COUNTED {
            return;
        }
        let now = (lost - self.lost) as f64 / (sent - self.sent) as f64;
        (self.sent, self.lost) = (sent, lost);
        self.lately.push_back(now);
        if self.lately.len() > REMEMBERED {
            self.lately.pop_front();
        }
        let mut sorted: Vec<f64> = self.lately.iter().copied().collect();
        sorted.sort_by(f64::total_cmp);
        self.usual = sorted[sorted.len() / 2].min(MOST_LOSS);
    }

    /// How many parities let nearly every block arrive.
    fn parities(&self, parts: usize) -> usize {
        if self.usual < HARDLY {
            return 0;
        }
        let expected = parts as f64 * self.usual;
        let most = expected + 3.0 * (expected * (1.0 - self.usual)).sqrt();
        (most.ceil() as usize).min(MOST)
    }
}

impl Kept {
    fn new(number: u32, message: Vec<u8>, most: usize) -> Self {
        // All packets are equally large, so that parity has as little to cover as possible.
        let size = message.len().div_ceil(message.len().div_ceil(most));
        let parts = message.len().div_ceil(size);
        let count = parts.div_ceil(MOST);
        let blocks = (0..count).map(|block| (parts_of(parts, count, block), 0));
        Self {
            number,
            size,
            blocks: blocks.collect(),
            message,
        }
    }

    fn part(&self, block: usize, part: usize) -> &[u8] {
        let start = (part * self.blocks.len() + block) * self.size;
        &self.message[start..self.message.len().min(start + self.size)]
    }

    /// The next one that the other side can't have yet. After all of them, they start over.
    fn parity(&mut self, block: usize) -> (u8, Vec<u8>) {
        let (parts, next) = self.blocks[block];
        self.blocks[block].1 = (next + 1) % MOST as u8;
        let parity = MOST as u8 + next;
        let mut sum = vec![0; self.size];
        for part in 0..parts {
            add_part(&mut sum, parity, part as u8, self.part(block, part));
        }
        (parity, sum)
    }
}

/// How many of the parts are in one block. They take turns, so that losing several in a row hurts
/// less.
pub fn parts_of(parts: usize, blocks: usize, block: usize) -> usize {
    (parts - block).div_ceil(blocks)
}

impl Sending {
    pub fn new() -> Self {
        Self {
            streamed: 0,
            last: 0,
            kept: VecDeque::new(),
            sounds: 0,
            last_sound: Vec::new(),
            loss: Loss::default(),
            look_at: None,
            look_again: LOOK,
        }
    }

    pub fn streamed(&mut self) {
        self.streamed += 1;
    }

    /// Whether pictures are packets already.
    pub fn has_started(&self) -> bool {
        self.last > 0
    }

    /// How much is kept.
    pub fn bytes(&self) -> usize {
        self.kept.iter().map(|kept| kept.message.len()).sum()
    }

    pub fn update_loss(&mut self, sent: u64, lost: u64) {
        self.loss.update(sent, lost);
    }

    /// Returns the packets for a picture.
    pub fn picture(
        &mut self,
        message: Vec<u8>,
        largest: usize,
        round_trip: Duration,
        now: Instant,
    ) -> Vec<Vec<u8>> {
        self.last += 1;
        let mut kept = Kept::new(self.last, message, largest - SHARD_HEAD);
        let mut packets = Vec::new();
        for part in 0..MOST {
            for block in 0..kept.blocks.len() {
                if part < kept.blocks[block].0 {
                    let data = kept.part(block, part);
                    packets.push(self.packet(&kept, block, part as u8, data, round_trip));
                }
            }
        }
        for block in 0..kept.blocks.len() {
            for _ in 0..self.loss.parities(kept.blocks[block].0) {
                let (parity, data) = kept.parity(block);
                packets.push(self.packet(&kept, block, parity, &data, round_trip));
            }
        }
        self.kept.push_back(kept);
        self.look_again = round_trip.max(LOOK);
        self.look_at = Some(now + self.look_again);
        packets
    }

    fn packet(
        &self,
        kept: &Kept,
        block: usize,
        part: u8,
        data: &[u8],
        round_trip: Duration,
    ) -> Vec<u8> {
        let mut packet = Vec::with_capacity(SHARD_HEAD + kept.size);
        packet.push(PICTURE);
        packet.extend(kept.number.to_le_bytes());
        packet.extend(self.streamed.to_le_bytes());
        packet.extend((kept.message.len() as u32).to_le_bytes());
        packet.extend([block as u8, part]);
        let round_trip = u16::try_from(round_trip.as_millis()).unwrap_or(u16::MAX);
        packet.extend(round_trip.to_le_bytes());
        packet.extend(data);
        packet.resize(SHARD_HEAD + kept.size, 0);
        packet
    }

    /// Returns the packet for the next sound. It has the one before as well, in case that was lost.
    /// None if it is too large.
    pub fn sound(&mut self, message: &[u8], largest: usize) -> Option<Vec<u8>> {
        self.sounds += 1;
        let mut packet = vec![SOUND];
        packet.extend(self.sounds.to_le_bytes());
        packet.extend(message);
        if packet.len() > largest {
            self.last_sound.clear();
            return None;
        }
        if packet.len() + self.last_sound.len() <= largest {
            packet.append(&mut self.last_sound);
        }
        message.clone_into(&mut self.last_sound);
        Some(packet)
    }

    /// Does what the other side asks for.
    pub fn answer(&mut self, asked: &[u8], round_trip: Duration) -> Vec<Vec<u8>> {
        let Some((&[ASK, ref done @ ..], missing)) = asked.split_first_chunk::<5>() else {
            return Vec::new();
        };
        let done = u32::from_le_bytes(*done);
        while self.kept.front().is_some_and(|kept| kept.number <= done) {
            self.kept.pop_front();
        }
        if self.kept.is_empty() {
            self.look_at = None;
        }
        let mut packets = Vec::new();
        let (missing, _) = missing.as_chunks::<6>();
        for [number @ .., block, count] in missing {
            let number = u32::from_le_bytes(*number);
            let block = usize::from(*block);
            let place = self.kept.iter().position(|kept| kept.number == number);
            let Some(mut kept) = place.and_then(|place| self.kept.remove(place)) else {
                continue;
            };
            let blocks = kept.blocks.len();
            // It may not know how many blocks there are, if it got nothing of the picture.
            let asked = if *count == 0 {
                0..blocks
            } else {
                block..block + 1
            };
            for block in asked.filter(|block| *block < blocks) {
                let parts = kept.blocks[block].0;
                let count = if *count == 0 {
                    parts
                } else {
                    usize::from(*count)
                };
                // Some of these can be lost as well.
                for _ in 0..(count + count.div_ceil(4)).min(MOST) {
                    let (parity, data) = kept.parity(block);
                    packets.push(self.packet(&kept, block, parity, &data, round_trip));
                }
            }
            self.kept.insert(place.expect("it was found"), kept);
        }
        packets
    }

    /// When to call `look`.
    pub fn look_at(&self) -> Option<Instant> {
        self.look_at
    }

    /// If all of the last picture was lost, the other side can't know that there was one. This tells
    /// it, until it says that it has it.
    pub fn look(&mut self, round_trip: Duration, now: Instant) -> Option<Vec<u8>> {
        self.look_again = (self.look_again * 2).min(LONGEST_LOOK);
        self.look_at = Some(now + self.look_again);
        let mut kept = self.kept.pop_back()?;
        let (parity, data) = kept.parity(0);
        let packet = self.packet(&kept, 0, parity, &data, round_trip);
        self.kept.push_back(kept);
        Some(packet)
    }
}
