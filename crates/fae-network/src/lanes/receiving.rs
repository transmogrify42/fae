//! Puts packets together again, and says what is missing.

use super::coding::{MOST, add_part, recover};
use super::sending::parts_of;
use super::{ASK, PICTURE, SHARD_HEAD, SOUND};
use fae_protocol::LARGEST;
use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

/// A picture is incomplete if nothing of it has come for this long.
const OVER: Duration = Duration::from_millis(15);

/// How often to say what has arrived.
const NEWS: Duration = Duration::from_millis(100);

/// How long to wait at most before asking for the same thing again.
const LONGEST: Duration = Duration::from_secs(2);

/// Nobody sends pictures this far ahead.
const FAR: u32 = 1000;

/// How long the other side may take to answer, besides the way there and back.
const ANSWER: Duration = Duration::from_millis(10);

/// How many pictures one question can be about, and how large it gets. It has to fit everywhere.
const ASKED: usize = 100;
const LARGEST_QUESTION: usize = 1000;

#[derive(Default)]
pub struct Receiving {
    /// How many pictures came over the stream.
    streamed: u32,
    /// The last picture that is complete, like all before it.
    done: u32,
    pictures: BTreeMap<u32, Incomplete>,
    sounds: u32,
    round_trip: Duration,
    /// Whether the other side should hear what has arrived.
    owes: bool,
    /// What it heard last, and when.
    told: u32,
    told_at: Option<Instant>,
    /// Messages in the right order.
    ready: VecDeque<Vec<u8>>,
}

#[derive(Default)]
struct Incomplete {
    /// How many must come over the stream before this one.
    after: u32,
    /// Its message once it is complete.
    message: Option<Vec<u8>>,
    length: usize,
    size: usize,
    blocks: Vec<Block>,
    last: Option<Instant>,
    asked: Option<Instant>,
    /// How often.
    times: u32,
}

#[derive(Default)]
struct Block {
    parts: usize,
    got: Vec<(u8, Vec<u8>)>,
}

impl Block {
    fn missing(&self) -> usize {
        self.parts - self.got.len()
    }
}

impl Incomplete {
    /// Returns false if the packet doesn't make sense.
    fn put(&mut self, length: usize, block: usize, part: u8, data: &[u8]) -> bool {
        if self.blocks.is_empty() {
            if data.is_empty() || length == 0 || length > LARGEST {
                return false;
            }
            let parts = length.div_ceil(data.len());
            let count = parts.div_ceil(MOST);
            if count > 256 {
                return false;
            }
            (self.length, self.size) = (length, data.len());
            let blocks = (0..count).map(|block| Block {
                parts: parts_of(parts, count, block),
                got: Vec::new(),
            });
            self.blocks = blocks.collect();
        }
        if (length, data.len()) != (self.length, self.size) {
            return false;
        }
        let Some(block) = self.blocks.get_mut(block) else {
            return false;
        };
        let is_part = usize::from(part) < block.parts || usize::from(part) >= MOST;
        let is_new = block.got.iter().all(|(has, _)| *has != part);
        if is_part && is_new && block.missing() > 0 {
            block.got.push((part, data.to_vec()));
        }
        is_part
    }

    fn complete(&mut self) {
        if self.blocks.iter().any(|block| block.missing() > 0) {
            return;
        }
        let count = self.blocks.len();
        let mut message = vec![0; self.length];
        let mut write = |block: usize, part: u8, data: &[u8]| {
            let start = (usize::from(part) * count + block) * self.size;
            let place = &mut message[start..];
            let length = place.len().min(data.len());
            place[..length].copy_from_slice(&data[..length]);
        };
        for (number, block) in self.blocks.iter_mut().enumerate() {
            let (parts, mut parities): (Vec<_>, Vec<_>) = std::mem::take(&mut block.got)
                .into_iter()
                .partition(|(part, _)| usize::from(*part) < MOST);
            for (part, data) in &parts {
                write(number, *part, data);
            }
            if parities.is_empty() {
                continue;
            }
            for (parity, sum) in &mut parities {
                for (part, data) in &parts {
                    add_part(sum, *parity, *part, data);
                }
            }
            let has = |wanted: &u8| parts.iter().any(|(part, _)| part == wanted);
            let missing: Vec<u8> = (0..block.parts as u8).filter(|part| !has(part)).collect();
            for (part, data) in missing.iter().zip(recover(&missing, parities)) {
                write(number, *part, &data);
            }
        }
        self.message = Some(message);
        self.blocks = Vec::new();
    }
}

impl Receiving {
    /// Takes a message from the stream.
    pub fn streamed(&mut self, message: Vec<u8>, is_picture: bool) {
        self.ready.push_back(message);
        if is_picture {
            self.streamed += 1;
            self.release();
        }
    }

    pub fn packet(&mut self, packet: &[u8], now: Instant) {
        match packet.first() {
            Some(&PICTURE) => {
                self.picture(packet, now);
            }
            Some(&SOUND) => {
                self.sound(packet);
            }
            _ => {}
        }
    }

    fn picture(&mut self, packet: &[u8], now: Instant) -> Option<()> {
        let (head, data) = packet.split_first_chunk::<SHARD_HEAD>()?;
        let number = |at: usize| Some(u32::from_le_bytes(*head[at..].first_chunk()?));
        let (picture, after, length) = (number(1)?, number(5)?, number(9)? as usize);
        let (block, part) = (usize::from(head[13]), head[14]);
        self.round_trip = Duration::from_millis(u16::from_le_bytes([head[15], head[16]]).into());
        if picture <= self.done {
            self.owes = true;
            return None;
        }
        if picture > self.done + FAR {
            return None;
        }
        // Those in between that nothing came of are missing too.
        for number in self.done + 1..=picture {
            self.pictures.entry(number).or_default();
        }
        let place = self.pictures.get_mut(&picture)?;
        if place.message.is_none() && place.put(length, block, part, data) {
            (place.after, place.last) = (after, Some(now));
            place.complete();
            self.release();
        }
        Some(())
    }

    /// The first message is the new one, and the second one, if any, the one before.
    fn sound(&mut self, packet: &[u8]) -> Option<()> {
        let number = u32::from_le_bytes(*packet[1..].first_chunk()?);
        let messages = &packet[5..];
        let length = fae_protocol::length(messages)?;
        let (new, before) = messages.split_at_checked(length)?;
        if number <= self.sounds {
            return None;
        }
        if number > self.sounds + 1 && fae_protocol::length(before) == Some(before.len()) {
            self.ready.push_back(before.to_vec());
        }
        self.ready.push_back(new.to_vec());
        self.sounds = number;
        Some(())
    }

    /// Pictures only make sense one after the other.
    fn release(&mut self) {
        while let Some(mut next) = self.pictures.first_entry()
            && next.get().after <= self.streamed
            && let Some(message) = next.get_mut().message.take()
        {
            self.done = *next.key();
            next.remove();
            self.ready.push_back(message);
        }
    }

    pub fn next(&mut self) -> Option<Vec<u8>> {
        self.ready.pop_front()
    }

    /// When to ask next. None if nothing is missing.
    pub fn ask_at(&self, now: Instant) -> Option<Instant> {
        if self.owes {
            return Some(now);
        }
        let has_news = self.done > self.told;
        let news = has_news.then(|| self.told_at.map_or(now, |told| told + NEWS));
        let newest = self.pictures.last_key_value().map(|(number, _)| *number);
        let incomplete = self.pictures.iter();
        let incomplete = incomplete.filter(|(_, picture)| picture.message.is_none());
        let questions = incomplete.map(|(number, picture)| {
            let is_last = Some(*number) == newest;
            picture.ask_at(is_last, self.round_trip).unwrap_or(now)
        });
        questions.chain(news).min()
    }

    /// Says what has arrived, and what is missing.
    pub fn ask(&mut self, now: Instant) -> Vec<u8> {
        (self.owes, self.told, self.told_at) = (false, self.done, Some(now));
        let mut packet = vec![ASK];
        packet.extend(self.done.to_le_bytes());
        let newest = self.pictures.last_key_value().map(|(number, _)| *number);
        let incomplete = self.pictures.iter_mut();
        let incomplete = incomplete.filter(|(_, picture)| picture.message.is_none());
        for (number, picture) in incomplete.take(ASKED) {
            let is_last = Some(*number) == newest;
            let at = picture.ask_at(is_last, self.round_trip);
            if at.is_some_and(|at| at > now) {
                continue;
            }
            picture.asked = Some(now);
            picture.times += 1;
            if picture.blocks.is_empty() {
                packet.extend(number.to_le_bytes());
                packet.extend([0, 0]);
            }
            for (place, block) in picture.blocks.iter().enumerate() {
                if block.missing() > 0 && packet.len() < LARGEST_QUESTION {
                    packet.extend(number.to_le_bytes());
                    packet.extend([place as u8, block.missing() as u8]);
                }
            }
        }
        packet
    }
}

impl Incomplete {
    /// None for now.
    fn ask_at(&self, is_last: bool, round_trip: Duration) -> Option<Instant> {
        let Some(asked) = self.asked else {
            return self.last.filter(|_| is_last).map(|last| last + OVER);
        };
        // Whatever fills the connection, more questions would make it worse.
        let answer = round_trip * 9 / 8 + ANSWER;
        let wait = answer * 2_u32.pow(self.times.saturating_sub(1).min(6));
        Some(asked + wait.min(LONGEST))
    }
}

#[cfg(test)]
mod tests {
    use super::super::sending::Sending;
    use super::*;
    use fae_protocol::ToClient;

    const LARGEST_PACKET: usize = 1200;
    const WAY: Duration = Duration::from_millis(50);

    fn message(number: u64, size: usize) -> Vec<u8> {
        let data: Vec<u8> = (0..size).map(|i| (i as u64 * number) as u8).collect();
        ToClient::Sound {
            number,
            packet: &data,
        }
        .to_bytes()
    }

    /// Sends pictures over a network that loses the packets that `loses` picks. Returns how long
    /// each one took.
    fn pass(sizes: &[usize], mut loses: impl FnMut() -> bool) -> Vec<Duration> {
        let start = Instant::now();
        let (mut sending, mut receiving) = (Sending::new(), Receiving::default());
        let mut there: VecDeque<(Instant, Vec<u8>)> = VecDeque::new();
        let mut back: VecDeque<(Instant, Vec<u8>)> = VecDeque::new();
        let (mut counted, mut lost) = (0, 0);
        let mut took = Vec::new();
        for tick in 0..60_000 {
            let now = start + Duration::from_millis(tick);
            let mut packets = Vec::new();
            if tick % 16 == 0
                && let Some(size) = sizes.get(tick as usize / 16)
            {
                sending.update_loss(counted, lost);
                let message = message(tick / 16 + 1, *size);
                packets = sending.picture(message, LARGEST_PACKET, WAY * 2, now);
            }
            while back.front().is_some_and(|(at, _)| *at <= now) {
                let (_, asked) = back.pop_front().unwrap();
                packets.extend(sending.answer(&asked, WAY * 2));
            }
            if sending.look_at().is_some_and(|at| at <= now) {
                packets.extend(sending.look(WAY * 2, now));
            }
            for packet in packets {
                assert!(packet.len() <= LARGEST_PACKET);
                counted += 1;
                if loses() {
                    lost += 1;
                } else {
                    there.push_back((now + WAY, packet));
                }
            }
            while there.front().is_some_and(|(at, _)| *at <= now) {
                let (_, packet) = there.pop_front().unwrap();
                receiving.packet(&packet, now);
            }
            if receiving.ask_at(now).is_some_and(|at| at <= now) {
                let asked = receiving.ask(now);
                if !loses() {
                    back.push_back((now + WAY, asked));
                }
            }
            while let Some(arrived) = receiving.next() {
                assert_eq!(arrived, message(took.len() as u64 + 1, sizes[took.len()]));
                took.push(now - start - Duration::from_millis(16) * took.len() as u32);
            }
            if took.len() == sizes.len() && sending.look_at().is_none() {
                return took;
            }
        }
        panic!("only {} of {} arrived", took.len(), sizes.len());
    }

    /// The same numbers each time.
    fn chance(one_in: u64) -> impl FnMut() -> bool {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.is_multiple_of(one_in)
        }
    }

    #[test]
    fn everything_arrives_whatever_is_lost() {
        let sizes: Vec<usize> = (0..200).map(|i| (i * 7919) % 40_000).collect();
        assert!(pass(&sizes, || false).iter().all(|took| *took == WAY));
        for one_in in [100, 10, 3] {
            pass(&sizes, chance(one_in));
        }
        // More than one block, and a single one.
        pass(&[700_000, 10, 0], chance(20));
        // Nothing gets through at first.
        let mut count = 0;
        pass(&[5000], || {
            count += 1;
            count < 20
        });
    }

    #[test]
    fn parity_saves_the_time_to_ask() {
        let mut took = pass(&[20_000; 2000], chance(50));
        // It only knows the loss after a while.
        let mut took = took.split_off(500);
        took.sort();
        assert_eq!(took[took.len() * 9 / 10], WAY);
    }

    #[test]
    fn sound_that_was_lost_comes_with_the_next() {
        let (mut sending, mut receiving) = (Sending::new(), Receiving::default());
        for number in 1..=20 {
            let packet = sending
                .sound(&message(number, 100), LARGEST_PACKET)
                .unwrap();
            if number % 4 != 0 {
                receiving.packet(&packet, Instant::now());
            }
        }
        let heard: Vec<_> = std::iter::from_fn(|| receiving.next()).collect();
        let sent: Vec<_> = (1..20).map(|number| message(number, 100)).collect();
        assert_eq!(heard, sent);
    }

    #[test]
    fn pictures_wait_for_those_in_the_stream() {
        let (mut sending, mut receiving) = (Sending::new(), Receiving::default());
        let now = Instant::now();
        sending.streamed();
        let packets = sending.picture(message(2, 100), LARGEST_PACKET, WAY, now);
        receiving.packet(&packets[0], now);
        assert_eq!(receiving.next(), None);
        receiving.streamed(message(1, 100), true);
        assert_eq!(receiving.next(), Some(message(1, 100)));
        assert_eq!(receiving.next(), Some(message(2, 100)));
    }

    /// The tests of the page read them. UPDATE=1 writes them.
    #[test]
    fn the_page_knows_these_packets() {
        let mut sending = Sending::new();
        let picture = (0..3000_u32).map(|i| (i * 7) as u8).collect();
        let mut packets = sending.picture(picture, 460, Duration::ZERO, Instant::now());
        let question = [ASK, 0, 0, 0, 0, 1, 0, 0, 0, 0, 2];
        packets.extend(sending.answer(&question, Duration::ZERO));
        let hex = |packet: Vec<u8>| -> String {
            let bytes = packet.iter().map(|byte| format!("{byte:02x}"));
            bytes.chain(["\n".into()]).collect()
        };
        let packets: String = packets.into_iter().map(hex).collect();
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../fae-web/page/test/packets.txt"
        );
        if std::env::var_os("UPDATE").is_some() {
            std::fs::write(file, &packets).unwrap();
        }
        assert!(std::fs::read_to_string(file).unwrap() == packets);
    }

    #[test]
    fn nonsense_does_no_harm() {
        let mut random = chance(2);
        let mut receiving = Receiving::default();
        for i in 0..20_000_usize {
            let length = i % 40;
            let mut packet: Vec<u8> = (0..length)
                .map(|_| (0..8).fold(0, |byte, _| byte << 1 | u8::from(random())))
                .collect();
            if let Some(first) = packet.first_mut() {
                *first = if i % 2 == 0 { PICTURE } else { SOUND };
            }
            if packet.len() > 13 && i % 3 == 0 {
                packet[1..13].copy_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0, 90, 0, 0, 0]);
            }
            receiving.packet(&packet, Instant::now());
            Sending::new().answer(&packet, WAY);
        }
        receiving.ask(Instant::now());
    }
}
