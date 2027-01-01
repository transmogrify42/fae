//! Turns pictures and sound into packets, and repeats what gets lost.

use super::coding::{MOST, add, weight};
use super::speaking::Repeating;
use super::{ASK, LARGEST, PARITY, PARITY_HEAD, PART, PART_HEAD, SOUNDS};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Loss is counted over this many packets.
const COUNTED: u64 = 200;

/// The usual loss is the average of the last ones, without the worst. This doesn't take a moment with
/// too much data for a bad network.
const REMEMBERED: usize = 15;
/// One of this many.
const WORST: usize = 5;

/// Less loss than this isn't worth any parity.
const HARDLY: f64 = 0.0005;

/// More than this is no loss that parity helps against.
const MOST_LOSS: f64 = 0.2;

/// How long to wait at least before looking whether the last picture has arrived.
const LOOK: Duration = Duration::from_millis(30);
const LONGEST_LOOK: Duration = Duration::from_secs(1);

/// How many pictures a parity covers at most. More would save a little data, but what is lost comes
/// back later.
const PICTURES: usize = 4;

/// Parities come after this many parts, or at the end of the picture.
const STEP: usize = MOST / 2;

/// How much more to expect than what usually gets lost, in standard deviations. If each packet was
/// lost for itself, 3 would do. But networks often lose several in a row.
const MARGIN: f64 = 10.0;

struct Part {
    data: Vec<u8>,
    /// When it goes out, as far as anybody knows. None while it waits for that.
    out: Option<Instant>,
}

pub struct Sending {
    /// Pictures that went over the stream, before the first loss.
    streamed: u32,
    /// Those that the other side doesn't have for sure, with their heads.
    parts: VecDeque<Part>,
    /// The number of the first of them. Numbers start at 1.
    first: u32,
    bytes: usize,
    /// Where the last pictures start.
    pictures: VecDeque<u32>,
    /// The next parity.
    parity: u8,
    /// Parts of parities that are still to be sent.
    owed: f64,
    sounds: [Repeating; SOUNDS.len()],
    loss: Loss,
    look_at: Option<Instant>,
    look_again: Duration,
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
        // Another network path counts from zero.
        if sent < self.sent || lost < self.lost {
            (self.sent, self.lost) = (sent, lost);
        }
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
        sorted.truncate(sorted.len() - sorted.len() / WORST);
        self.usual = (sorted.iter().sum::<f64>() / sorted.len() as f64).min(MOST_LOSS);
    }

    /// How many parities `new` parts need, if each parity covers `covered`.
    fn parities(&self, new: usize, covered: usize) -> f64 {
        if self.usual < HARDLY {
            return 0.0;
        }
        let expected = covered as f64 * self.usual;
        let most = expected + MARGIN * (expected * (1.0 - self.usual)).sqrt();
        most * new as f64 / covered as f64
    }
}

impl Sending {
    pub fn new() -> Self {
        Self {
            streamed: 0,
            parts: VecDeque::new(),
            first: 1,
            bytes: 0,
            pictures: VecDeque::new(),
            parity: 0,
            owed: 0.0,
            sounds: Default::default(),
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
        !self.pictures.is_empty()
    }

    /// How much is kept.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn update_loss(&mut self, sent: u64, lost: u64) {
        self.loss.update(sent, lost);
    }

    /// Returns the packets for a picture.
    pub fn picture(
        &mut self,
        message: &[u8],
        largest: usize,
        round_trip: Duration,
        now: Instant,
    ) -> Vec<Vec<u8>> {
        // All parts are equally large, so that parity has as little to cover as possible.
        let most = largest - PARITY_HEAD - PART_HEAD;
        let size = message.len().div_ceil(message.len().div_ceil(most));
        self.pictures.push_back(self.end());
        if self.pictures.len() > PICTURES {
            self.pictures.pop_front();
        }
        let mut packets = Vec::new();
        for (step, data) in message.chunks(STEP * size).enumerate() {
            for (place, data) in data.chunks(size).enumerate() {
                let left = message.len() - (step * STEP + place) * size;
                let mut part = Vec::with_capacity(PART_HEAD + size);
                part.extend(self.streamed.to_le_bytes());
                part.extend((left as u32).to_le_bytes());
                part.extend((size as u16).to_le_bytes());
                part.extend(data);
                part.resize(PART_HEAD + size, 0);
                packets.push(packet(self.end(), &part, round_trip));
                self.bytes += part.len();
                self.parts.push_back(Part {
                    data: part,
                    out: None,
                });
            }
            let start = self.pictures[0].max(self.end().saturating_sub(MOST as u32));
            let start = start.max(self.first);
            let covered = (self.end() - start) as usize;
            self.owed += self.loss.parities(data.len().div_ceil(size), covered);
            while self.owed >= 1.0 {
                self.owed -= 1.0;
                packets.push(self.parity(start, covered, round_trip));
            }
        }
        self.look_again = round_trip.max(LOOK);
        self.look_at = Some(now + self.look_again);
        packets
    }

    /// The number of the next part.
    fn end(&self) -> u32 {
        self.first + self.parts.len() as u32
    }

    /// All of these have to be here still.
    fn parity(&mut self, start: u32, count: usize, round_trip: Duration) -> Vec<u8> {
        let mut sum = Vec::new();
        for (number, part) in (start..).zip(
            self.parts
                .range((start - self.first) as usize..)
                .take(count),
        ) {
            add(&mut sum, &part.data, weight(self.parity, number));
        }
        let mut packet = vec![PARITY];
        packet.extend(start.to_le_bytes());
        packet.extend([count as u8, self.parity]);
        packet.extend(milliseconds(round_trip));
        packet.extend(sum);
        self.parity = (self.parity + 1) % MOST as u8;
        packet
    }

    /// Returns the packet for the next sound. None if it is too large.
    pub fn sound(&mut self, kind: u8, message: &[u8], largest: usize) -> Option<Vec<u8>> {
        let place = SOUNDS.iter().position(|one| *one == kind)?;
        self.sounds[place].packet(kind, message, largest)
    }

    /// Takes that this packet goes out then.
    pub fn goes_out(&mut self, packet: &[u8], at: Instant) {
        if let Some((&[PART, ref number @ ..], _)) = packet.split_first_chunk::<5>()
            && let Some(place) = u32::from_le_bytes(*number).checked_sub(self.first)
            && let Some(part) = self.parts.get_mut(place as usize)
        {
            part.out = Some(at);
        }
    }

    /// Whether the other side can have known that this part is missing. A question is on its way as well, so it
    /// says nothing about what went out after it.
    fn is_missing(&self, number: u32, round_trip: Duration, now: Instant) -> bool {
        let place = number.checked_sub(self.first);
        let part = place.and_then(|place| self.parts.get(place as usize));
        part.and_then(|part| part.out)
            .is_some_and(|out| now.saturating_duration_since(out) >= round_trip)
    }

    /// Does what the other side asks for, as far as there is room for so many bytes. Honest clients
    /// ask again for the rest, and others can't keep this busy.
    pub fn answer(
        &mut self,
        asked: &[u8],
        round_trip: Duration,
        room: usize,
        now: Instant,
    ) -> Vec<Vec<u8>> {
        let Some((&[ASK, ref next @ ..], missing)) = asked.split_first_chunk::<5>() else {
            return Vec::new();
        };
        let next = u32::from_le_bytes(*next);
        while self.first < next
            && let Some(part) = self.parts.pop_front()
        {
            self.first += 1;
            self.bytes -= part.data.len();
        }
        if self.parts.is_empty() {
            self.look_at = None;
        }
        let mut packets = Vec::new();
        let (missing, _) = missing.as_chunks::<5>();
        let missing = missing.iter().flat_map(|[start @ .., count]| {
            let start = u32::from_le_bytes(*start);
            start..start.saturating_add((*count).into())
        });
        let mut missing: Vec<u32> = missing
            .filter(|part| self.is_missing(*part, round_trip, now))
            .collect();
        missing.sort_unstable();
        missing.dedup();
        missing.truncate(room.div_ceil(LARGEST));
        while let Some(&start) = missing.first() {
            let near = |part: &&u32| part.checked_sub(start).is_some_and(|far| far < MOST as u32);
            let count = missing.iter().take_while(near).count();
            let parts: Vec<u32> = missing.drain(..count).collect();
            for part in &parts {
                let again = &mut self.parts[(part - self.first) as usize];
                again.out = None;
                packets.push(packet(*part, &again.data, round_trip));
            }
            // Some of these can be lost as well.
            let covered = parts.iter().max().expect("there are some") - start + 1;
            for _ in 0..count.div_ceil(4) {
                packets.push(self.parity(start, covered as usize, round_trip));
            }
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
        let count = self.parts.len().min(MOST);
        (count > 0).then(|| self.parity(self.end() - count as u32, count, round_trip))
    }
}

fn milliseconds(round_trip: Duration) -> [u8; 2] {
    let round_trip = u16::try_from(round_trip.as_millis()).unwrap_or(u16::MAX);
    round_trip.to_le_bytes()
}

fn packet(number: u32, part: &[u8], round_trip: Duration) -> Vec<u8> {
    let number = number.to_le_bytes();
    [&[PART], &number[..], &milliseconds(round_trip), part].concat()
}
