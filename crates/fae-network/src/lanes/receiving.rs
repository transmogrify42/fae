//! Puts packets together again, and says what is missing.

use super::coding::{MOST, Solver, Sum, add, weight};
use super::speaking::Newest;
use super::{ASK, PARITY, PARITY_HEAD, PART, PART_HEAD, SOUNDS};
use fae_protocol::LARGEST;
use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

/// Parts are missing if nothing has come instead of them for this long. Until then, parity that is
/// already on its way can still save them.
const OVER: Duration = Duration::from_millis(15);

/// How often to say what has arrived.
const NEWS: Duration = Duration::from_millis(100);

/// How long to wait at most before asking for the same thing again.
const LONGEST: Duration = Duration::from_secs(2);

/// Nobody sends parts this far ahead.
const FAR: u32 = 200_000;

/// How long the other side may take to answer, besides the way there and back.
const ANSWER: Duration = Duration::from_millis(10);

/// How large a question gets. It has to fit everywhere.
const LARGEST_QUESTION: usize = 1000;

pub struct Receiving {
    /// How many pictures came over the stream.
    streamed: u32,
    /// What has arrived, with the heads. Some that were used already stay, because parity covers them.
    parts: BTreeMap<u32, Vec<u8>>,
    /// The first part that isn't here.
    next: u32,
    /// Where the next picture starts.
    picture: u32,
    /// Those that others came after.
    missing: BTreeMap<u32, Missing>,
    /// All before this one are here or missing.
    seen: u32,
    /// All before this one have been sent, or will be right away.
    end: u32,
    last: Option<Instant>,
    solver: Solver,
    sounds: [Newest; SOUNDS.len()],
    round_trip: Duration,
    /// Whether the other side should hear what has arrived.
    owes: bool,
    /// What it heard last, and when.
    told: u32,
    told_at: Option<Instant>,
    /// Messages in the right order.
    ready: VecDeque<Vec<u8>>,
}

struct Missing {
    /// When to ask for it.
    at: Instant,
    /// How often that has happened.
    times: u32,
}

impl Default for Receiving {
    fn default() -> Self {
        Self {
            streamed: 0,
            parts: BTreeMap::new(),
            next: 1,
            picture: 1,
            missing: BTreeMap::new(),
            seen: 1,
            end: 1,
            last: None,
            solver: Solver::default(),
            sounds: Default::default(),
            round_trip: Duration::ZERO,
            owes: false,
            told: 1,
            told_at: None,
            ready: VecDeque::new(),
        }
    }
}

/// How many pictures come before this part over the stream, how much of its picture is left, and how
/// much of that is in here.
fn head(part: &[u8]) -> Option<(u32, usize, usize)> {
    let (head, data) = part.split_first_chunk::<PART_HEAD>()?;
    let [a, b, c, d, left @ .., e, f] = *head;
    let left = u32::from_le_bytes(left) as usize;
    let size = usize::from(u16::from_le_bytes([e, f]));
    let is_right = (1..=LARGEST).contains(&left) && (1..=data.len()).contains(&size);
    is_right.then(|| (u32::from_le_bytes([a, b, c, d]), left, size))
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
            Some(&PART) => {
                self.part(packet, now);
            }
            Some(&PARITY) => {
                self.parity(packet, now);
            }
            _ => {
                self.sound(packet);
            }
        }
    }

    fn part(&mut self, packet: &[u8], now: Instant) -> Option<()> {
        let (&[_, a, b, c, d, e, f], part) = packet.split_first_chunk()?;
        let number = u32::from_le_bytes([a, b, c, d]);
        head(part)?;
        if self.arrives(number, 1, [e, f], now) && !self.parts.contains_key(&number) {
            self.solver.know(number, part);
            self.keep(number, part.to_vec());
            self.solve();
        }
        Some(())
    }

    fn parity(&mut self, packet: &[u8], now: Instant) -> Option<()> {
        let (head, data) = packet.split_first_chunk::<PARITY_HEAD>()?;
        let &[_, a, b, c, d, count, index, e, f] = head;
        let start = u32::from_le_bytes([a, b, c, d]);
        if !(1..=MOST).contains(&count.into()) || !self.arrives(start, count.into(), [e, f], now) {
            return None;
        }
        let mut sum = Sum {
            data: data.to_vec(),
            ..Sum::default()
        };
        for number in start..start + u32::from(count) {
            let weight = weight(index, number);
            match self.parts.get(&number) {
                Some(part) => add(&mut sum.data, part, weight),
                None if number < self.next => return None,
                None => {
                    sum.parts.insert(number, weight);
                }
            }
        }
        self.solver.learn(sum);
        self.solve();
        Some(())
    }

    /// Notes that something about these parts has come. Returns whether that is of any use.
    fn arrives(&mut self, start: u32, count: u32, round_trip: [u8; 2], now: Instant) -> bool {
        self.round_trip = Duration::from_millis(u16::from_le_bytes(round_trip).into());
        let end = start.saturating_add(count);
        if end <= self.next {
            self.owes = true;
        }
        if end <= self.next || end > self.next.saturating_add(FAR) {
            return false;
        }
        self.last = Some(now);
        self.miss(end, now + OVER);
        true
    }

    /// Everything before `end` that isn't here is missing, and worth asking for at that time.
    fn miss(&mut self, end: u32, at: Instant) {
        for number in self.seen..end {
            self.missing.insert(number, Missing { at, times: 0 });
        }
        self.seen = self.seen.max(end);
        self.end = self.end.max(end);
    }

    /// Takes all that parity has recovered.
    fn solve(&mut self) {
        while let Some((number, mut part)) = self.solver.found() {
            if let Some((.., size)) = head(&part) {
                part.truncate(PART_HEAD + size);
                self.keep(number, part);
            }
        }
        while self.parts.contains_key(&self.next) {
            self.next += 1;
        }
        self.release();
    }

    fn keep(&mut self, number: u32, part: Vec<u8>) {
        let (_, left, size) = head(&part).expect("it was checked");
        let parts = left.div_ceil(size) as u32;
        let end = number.saturating_add(parts.min(FAR));
        self.end = self.end.max(end);
        self.missing.remove(&number);
        self.parts.insert(number, part);
    }

    fn sound(&mut self, packet: &[u8]) -> Option<()> {
        let kind = packet.first()?;
        let place = SOUNDS.iter().position(|one| one == kind)?;
        let new = self.sounds[place].take(packet);
        self.ready.extend(new.map(<[u8]>::to_vec));
        Some(())
    }

    /// Pictures only make sense one after the other.
    fn release(&mut self) {
        while self.picture < self.next
            && let Some((after, left, size)) = self.parts.get(&self.picture).and_then(|p| head(p))
        {
            let end = self.picture + left.div_ceil(size) as u32;
            if end > self.next || after > self.streamed {
                break;
            }
            let mut message = Vec::with_capacity(left + size);
            for (_, part) in self.parts.range(self.picture..end) {
                message.extend(&part[PART_HEAD..]);
            }
            message.truncate(left);
            self.ready.push_back(message);
            self.picture = end;
        }
        let covered = self.next.saturating_sub(MOST as u32).min(self.picture);
        while self
            .parts
            .first_entry()
            .is_some_and(|part| *part.key() < covered)
        {
            self.parts.pop_first();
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
        let has_news = self.next > self.told;
        let news = has_news.then(|| self.told_at.map_or(now, |told| told + NEWS));
        let rest = self.last.filter(|_| self.end > self.seen);
        let missing = self.missing.values().map(|missing| missing.at);
        missing
            .chain(news)
            .chain(rest.map(|last| last + OVER))
            .min()
    }

    /// Says what has arrived, and what is missing.
    pub fn ask(&mut self, now: Instant) -> Vec<u8> {
        (self.owes, self.told, self.told_at) = (false, self.next, Some(now));
        if self.last.is_some_and(|last| last + OVER <= now) {
            self.miss(self.end, now);
        }
        // The first part of each row, and how many there are.
        let mut rows: Vec<(u32, u8)> = Vec::new();
        for (number, missing) in &mut self.missing {
            if missing.at > now {
                continue;
            }
            let is_full = 5 * (rows.len() + 2) > LARGEST_QUESTION;
            match rows.last_mut() {
                Some((start, count)) if *count < 255 && *start + u32::from(*count) == *number => {
                    *count += 1;
                }
                _ if is_full => break,
                _ => rows.push((*number, 1)),
            }
            // Whatever fills the connection, more questions would make it worse.
            let answer = self.round_trip * 9 / 8 + ANSWER;
            missing.at = now + (answer * 2_u32.pow(missing.times.min(6))).min(LONGEST);
            missing.times += 1;
        }
        let mut packet = vec![ASK];
        packet.extend(self.next.to_le_bytes());
        for (start, count) in rows {
            packet.extend(start.to_le_bytes());
            packet.push(count);
        }
        packet
    }
}

#[cfg(test)]
mod tests {
    use super::super::sending::Sending;
    use super::super::{SOUND, VOICES};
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
                packets = sending.picture(&message, LARGEST_PACKET, WAY * 2, now);
            }
            while back.front().is_some_and(|(at, _)| *at <= now) {
                let (_, asked) = back.pop_front().unwrap();
                packets.extend(sending.answer(&asked, WAY * 2, usize::MAX, now));
            }
            if sending.look_at().is_some_and(|at| at <= now) {
                packets.extend(sending.look(WAY * 2, now));
            }
            for packet in packets {
                assert!(packet.len() <= LARGEST_PACKET);
                sending.goes_out(&packet, now);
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
        // Both kinds at once, which must not get into each other's way.
        for number in 1..=20 {
            for (kind, length, lost) in [(SOUND, 100, 0), (VOICES, 90, 1)] {
                let sound = message(number, length);
                let packet = sending.sound(kind, &sound, LARGEST_PACKET).unwrap();
                if number % 4 != lost {
                    receiving.packet(&packet, Instant::now());
                }
            }
        }
        let heard: Vec<_> = std::iter::from_fn(|| receiving.next()).collect();
        for (length, last) in [(100, 19), (90, 20)] {
            let sent: Vec<_> = (1..=last).map(|number| message(number, length)).collect();
            let of_kind = |one: &&Vec<u8>| one.len() == sent[0].len();
            assert_eq!(
                heard.iter().filter(of_kind).collect::<Vec<_>>(),
                sent.iter().collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn pictures_wait_for_those_in_the_stream() {
        let (mut sending, mut receiving) = (Sending::new(), Receiving::default());
        let now = Instant::now();
        sending.streamed();
        let packets = sending.picture(&message(2, 100), LARGEST_PACKET, WAY, now);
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
        let picture: Vec<u8> = (0..3000_u32).map(|i| (i * 7) as u8).collect();
        let now = Instant::now();
        let mut packets = sending.picture(&picture, 460, Duration::ZERO, now);
        packets.extend((0..2).filter_map(|_| sending.look(Duration::ZERO, now)));
        let question = [ASK, 2, 0, 0, 0, 2, 0, 0, 0, 2];
        for packet in &packets {
            sending.goes_out(packet, now);
        }
        packets.extend(sending.answer(&question, Duration::ZERO, usize::MAX, now));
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
    fn asking_for_the_same_again_and_again_changes_nothing() {
        let mut sending = Sending::new();
        let now = Instant::now();
        let picture = sending.picture(&message(1, 2_000_000), LARGEST_PACKET, WAY, now);
        let later = now + WAY;
        let mut asked = vec![ASK, 1, 0, 0, 0];
        for _ in 0..200 {
            asked.extend([1, 0, 0, 0, 255]);
            asked.extend([44, 1, 0, 0, 255]);
        }
        let bytes = |packets: &[Vec<u8>]| packets.iter().map(Vec::len).sum::<usize>();
        let mut answer = |room| {
            for packet in &picture {
                sending.goes_out(packet, now);
            }
            bytes(&sending.answer(&asked, WAY, room, later))
        };
        assert!(answer(usize::MAX) < 2 * 510 * LARGEST_PACKET);
        assert!((100_000..150_000).contains(&answer(100_000)));
        assert_eq!(answer(0), 0);
    }

    #[test]
    fn what_is_still_on_its_way_isnt_sent_again() {
        let mut sending = Sending::new();
        let start = Instant::now();
        let packets = sending.picture(&message(1, 20_000), LARGEST_PACKET, WAY, start);
        // All of them are asked for, but the last ones wait, and the others went out one after the other.
        let asked = [ASK, 1, 0, 0, 0, 1, 0, 0, 0, 255];
        for (packet, place) in packets.iter().zip(0..10) {
            sending.goes_out(packet, start + WAY * place / 10);
        }
        let mut answer = |after| {
            let packets = sending.answer(&asked, WAY, usize::MAX, start + after);
            packets.iter().filter(|packet| packet[0] == PART).count()
        };
        assert_eq!(answer(WAY / 2), 0);
        assert_eq!(answer(WAY * 3 / 2), 6);
        // Those wait again now.
        assert_eq!(answer(WAY * 3), 4);
        assert_eq!(answer(WAY * 9), 0);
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
                *first = if i % 2 == 0 { PART } else { SOUNDS[i / 2 % 2] };
            }
            if packet.len() > 13 && i % 3 == 0 {
                packet[0] = PARITY - PARITY * (i % 2) as u8 / 2;
                packet[1..7].copy_from_slice(&[1, 0, 0, 0, 9, 0]);
            }
            receiving.packet(&packet, Instant::now());
            Sending::new().answer(&packet, WAY, usize::MAX, Instant::now());
        }
        receiving.ask(Instant::now());
    }
}
