//! Finds out how much video one connection can carry, from how pictures arrive. This works
//! the same over every kind of connection.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How much later than usual a picture may arrive.
const LATE: Duration = Duration::from_millis(50);

/// If even the fastest picture of a step was this much slower than usual, data is waiting
/// somewhere, because this sends more than the connection can carry.
const QUEUE: Duration = Duration::from_millis(20);

/// If all are this late, they show how little the connection carries now.
const FAR_TOO_LATE: Duration = Duration::from_millis(200);

/// How often to change the rate, and how many pictures it takes to judge.
const STEP: Duration = Duration::from_millis(500);
const ENOUGH: u32 = 5;

/// After lowering the rate this often without less waiting, it is others who fill the connection.
const IN_VAIN: u32 = 2;

/// Low, because the first picture is a large one. Better connections show it in seconds.
const START: u32 = 5_000;
/// Even a connection that carries more has to be able to empty a queue.
const LOWEST: u32 = 100;
/// More than this makes hardly any difference to the eye while something moves.
pub const HIGHEST: u32 = 50_000;
/// The original pixels of a still picture may take more.
const HIGHEST_FOR_STILL: u32 = 1_000_000;
/// With this much, most work looks as good as it can.
pub const PLENTY: u32 = 15_000;

/// How much longer a large picture takes than a small one shows how fast the connection is. It is large
/// if it should take this much longer, because everything varies by a few milliseconds.
const LARGE: Duration = Duration::from_millis(10);
/// Some lose a packet, so the best of so many counts, and for a faster connection all of them do.
const SEVERAL: usize = 2;
const FASTER: usize = 5;

/// The connection has become faster if it carries so many times its last limit without waiting.
const OUTGROWN: f64 = 1.3;

/// The first pictures show whether a connection is slow, before the format of the video is chosen. So
/// many are enough, and later ones don't count, because the format shouldn't change while someone works.
const CHECKED: usize = 3;
const CHECK: Duration = Duration::from_secs(3);

/// Connections start with this many bytes on their way, and with twice as many after each round trip.
const FIRST_BYTES: f64 = 12_000.0;

/// A picture that has arrived.
#[derive(Clone, Copy)]
struct Arrival {
    bytes: usize,
    took: Duration,
    alone: bool,
}

/// What a first picture takes on a connection with this speed, in bytes per second. As long as not much
/// may be on its way, nothing is sent for a part of each round trip.
fn first_takes(bytes: f64, round_trip: f64, speed: f64) -> f64 {
    let (mut window, mut sent, mut pauses) = (FIRST_BYTES, FIRST_BYTES, 0.0);
    while sent < bytes {
        pauses += (round_trip - window / speed).max(0.0);
        window *= 2.0;
        sent += window;
    }
    round_trip + bytes / speed + pauses
}

/// How fast the first pictures were, in kilobits per second. None if they don't show it.
fn first_speed(pictures: &[Arrival]) -> Option<f64> {
    let quickest = pictures.iter().min_by_key(|picture| picture.took)?;
    let speeds = pictures.iter().enumerate().filter_map(|(index, picture)| {
        if !picture.alone || picture.bytes < quickest.bytes * 4 {
            return None;
        }
        let (bytes, took) = (picture.bytes as f64, picture.took.as_secs_f64());
        // Several speeds can fit, because a long way and a slow connection look alike. The fastest counts.
        let speeds = std::iter::successors(Some(125_000_000.0), |speed| Some(speed * 0.97));
        let mut speeds = speeds.take_while(|speed| *speed > 1_000.0);
        let speed = speeds.find(|speed| {
            let own = quickest.bytes as f64 / speed;
            let round_trip = (quickest.took.as_secs_f64() - own).max(0.0);
            took <= match index {
                0 => first_takes(bytes, round_trip, *speed),
                _ => round_trip + bytes / speed,
            }
        });
        Some(speed.unwrap_or(1_000.0) * 8.0 / 1000.0)
    });
    // A lost packet makes one slower, but nothing makes one faster.
    speeds.reduce(f64::max)
}

/// How long the shortest time counts, and at least so many pictures.
const USUAL: Duration = Duration::from_secs(2);

/// The shortest time since `started`, how many bytes that picture had, and how many there were.
struct Usual {
    started: Instant,
    took: Duration,
    bytes: usize,
    pictures: u32,
    /// Of all of them.
    all_bytes: usize,
}

impl Usual {
    fn new(now: Instant) -> Self {
        Self {
            started: now,
            took: Duration::MAX,
            bytes: 0,
            pictures: 0,
            all_bytes: 0,
        }
    }

    /// Whether all of them were so many kilobits per second at most.
    fn is_within(&self, kilobits_per_second: f64, now: Instant) -> bool {
        let time = now.duration_since(self.started).as_secs_f64();
        self.all_bytes as f64 * 8.0 / 1000.0 <= kilobits_per_second * time
    }
}

pub struct Rate {
    pub kilobits_per_second: u32,
    /// The shortest time that a picture took to arrive and be confirmed, of the last `USUAL` or two. So a
    /// path that is no longer used is forgotten.
    fastest: Duration,
    usual: Usual,
    /// How many bytes that one had. Only a larger picture says something about the speed.
    fastest_bytes: usize,
    /// When this step started, and what has happened since.
    started: Instant,
    bytes: usize,
    pictures: u32,
    fastest_now: Duration,
    /// The best speed of a picture in this step, in kilobits per second. The connection carries at least
    /// that, however little was sent.
    seen: f64,
    /// The first pictures. None once they have been looked at.
    first: Option<Vec<Arrival>>,
    joined: Instant,
    /// The rate to which the last queue led. None if there was none yet.
    limit: Option<f64>,
    /// Whether there ever was a queue.
    was_low: bool,
    /// What the last large pictures have shown, in kilobits per second.
    speeds: VecDeque<f64>,
    /// How much later than usual pictures were in the last step.
    late: Duration,
    /// How often lowering the rate hasn't changed that, and the rate before.
    in_vain: u32,
    before: f64,
}

impl Rate {
    pub fn new(now: Instant) -> Self {
        Self {
            kilobits_per_second: START,
            fastest: Duration::ZERO,
            usual: Usual::new(now),
            fastest_bytes: 0,
            started: now,
            bytes: 0,
            pictures: 0,
            fastest_now: Duration::MAX,
            seen: 0.0,
            first: Some(Vec::new()),
            joined: now,
            limit: None,
            was_low: false,
            speeds: VecDeque::new(),
            late: Duration::ZERO,
            in_vain: 0,
            before: 0.0,
        }
    }

    /// How long a picture takes there and back at best.
    pub fn fastest(&self) -> Duration {
        self.fastest
    }

    /// Whether the first pictures haven't shown yet how fast the connection is.
    pub fn is_checking(&self) -> bool {
        self.first.is_some()
    }

    fn check(&mut self, picture: Arrival, now: Instant) {
        let Some(first) = &mut self.first else {
            return;
        };
        let is_over = now.duration_since(self.joined) > CHECK;
        if !is_over {
            first.push(picture);
        }
        let speed = first_speed(first).filter(|_| first.len() >= CHECKED);
        if let Some(speed) = speed.filter(|speed| *speed < f64::from(PLENTY)) {
            self.kilobits_per_second = (speed as u32).max(LOWEST);
            self.limit = Some(speed);
            self.was_low = true;
        }
        if is_over || speed.is_some() {
            self.first = None;
        }
    }

    /// Whether something that is still on the way, or took this long, is late. Something
    /// that was lost once and sent again is not: that takes one more round trip.
    pub fn is_late(&self, took: Duration) -> bool {
        took > self.fastest * 2 + LATE
    }

    /// Whether the connection has shown that it can't carry a picture as good as others get.
    pub fn is_low(&self) -> bool {
        self.is_below(PLENTY)
    }

    /// Whether it is known to carry less than this.
    pub fn is_below(&self, kilobits_per_second: u32) -> bool {
        self.limit.is_some() && self.kilobits_per_second < kilobits_per_second
    }

    /// For the original pixels of a still picture, in kilobits per second.
    pub fn for_still(&self) -> u32 {
        let shown = self.shown().unwrap_or(0.0) as u32;
        shown.clamp(self.kilobits_per_second, HIGHEST_FOR_STILL)
    }

    /// What all of the last large pictures have shown, in kilobits per second. None if there were too
    /// few, or if it can't carry that.
    fn shown(&self) -> Option<f64> {
        let has_shown = self.limit.is_none() && self.speeds.len() == FASTER;
        has_shown.then(|| self.speeds.iter().copied().fold(f64::MAX, f64::min))
    }

    /// Notes that a picture was confirmed. `took` is only the time for the connection. If it was
    /// `alone`, it didn't have to wait for others.
    pub fn arrived(&mut self, bytes: usize, took: Duration, alone: bool, now: Instant) {
        self.check(Arrival { bytes, took, alone }, now);
        let kilobits = bytes as f64 * 8.0 / 1000.0;
        let is_large = kilobits >= f64::from(self.kilobits_per_second) * LARGE.as_secs_f64()
            && bytes >= self.fastest_bytes * 4;
        if alone && is_large && !self.fastest.is_zero() {
            let longer = took.saturating_sub(self.fastest).as_secs_f64();
            if self.speeds.len() == FASTER {
                self.speeds.pop_front();
            }
            self.speeds.push_back(kilobits / longer);
            let slowest = self.speeds.iter().copied().fold(f64::MAX, f64::min);
            let is_faster = self.limit.is_some_and(|limit| slowest > limit * 2.0);
            if self.speeds.len() == FASTER && is_faster {
                self.limit = None;
            }
        }
        if self.fastest.is_zero() || took < self.fastest {
            (self.fastest, self.fastest_bytes) = (took, bytes);
        }
        self.usual.pictures += 1;
        self.usual.all_bytes += bytes;
        if took < self.usual.took {
            (self.usual.took, self.usual.bytes) = (took, bytes);
        }
        if now.duration_since(self.usual.started) >= USUAL && self.usual.pictures >= ENOUGH {
            // Whoever sends more than the connection carries waits for that, and not for the path.
            if self.usual.is_within(self.kilobits_per_second.into(), now) {
                (self.fastest, self.fastest_bytes) = (self.usual.took, self.usual.bytes);
            }
            self.usual = Usual::new(now);
        }
        // Its own data takes time as well, and that is no queue.
        let own = kilobits / f64::from(self.kilobits_per_second);
        let waited = took.saturating_sub(Duration::from_secs_f64(own));
        self.fastest_now = self.fastest_now.min(waited);
        // Less than this varies anyway.
        let longer = took.saturating_sub(self.fastest).max(LARGE);
        self.seen = self.seen.max(kilobits / longer.as_secs_f64());
        self.bytes += bytes;
        self.pictures += 1;
        let time = now.duration_since(self.started);
        let late = self.fastest_now.saturating_sub(self.fastest);
        // It carries far less than before. Until five more have arrived, seconds could pass.
        let is_far_slower = late > FAR_TOO_LATE && self.pictures >= SEVERAL as u32;
        if !is_far_slower && (time < STEP || self.pictures < ENOUGH) {
            return;
        }
        let rate = f64::from(self.kilobits_per_second);
        if late > QUEUE && self.late > QUEUE && late > self.late * 3 / 4 {
            self.in_vain += 1;
        } else {
            (self.in_vain, self.before) = (0, rate);
        }
        self.late = late;
        let carried = self.bytes as f64 * 8.0 / 1000.0 / time.as_secs_f64();
        // If something needs little, that proves little about a connection that was too slow before.
        let likely = carried * 1.5;
        let rate = if self.in_vain >= IN_VAIN && carried <= rate {
            // Whoever makes room for a download gets nothing, because it takes all of that.
            (self.fastest, self.late) = (self.fastest.max(self.fastest_now), Duration::ZERO);
            self.in_vain = 0;
            self.limit = Some(self.before);
            self.before
        } else if late > QUEUE {
            // If little was sent, that says little about the connection.
            let lower = (carried.max(self.seen) * 0.85)
                .clamp(if is_far_slower { 0.0 } else { rate / 2.0 }, rate);
            self.limit = Some(lower);
            self.was_low = true;
            lower
        } else if let Some(limit) = self.limit.filter(|limit| rate < limit.floor()) {
            (rate * 1.15).min(limit)
        } else if self.limit.is_none() {
            let speeds = self.speeds.iter().rev().take(SEVERAL).copied();
            let speed = speeds.reduce(f64::max).unwrap_or(0.0);
            let has_shown = self.speeds.len() >= SEVERAL;
            if has_shown && speed < rate * 1.5 {
                self.limit = Some(speed);
                speed.min(rate)
            } else {
                // A few large pictures may have been faster than many are, so not all of it.
                let shown = if has_shown { speed / 2.0 } else { 0.0 };
                let most = if self.was_low { likely } else { f64::MAX };
                (rate * 1.5).min(most).max(rate).max(shown)
            }
        } else if self.limit.is_some_and(|limit| rate > limit * OUTGROWN) {
            self.limit = None;
            self.speeds.clear();
            rate
        } else if rate < likely {
            // It worked up to here. More may work too, but probably not much more.
            rate * 1.03
        } else {
            // Small pictures say nothing about more.
            rate
        };
        self.kilobits_per_second = (rate as u32).clamp(LOWEST, HIGHEST);
        (self.started, self.bytes, self.pictures) = (now, 0, 0);
        (self.fastest_now, self.seen) = (Duration::MAX, 0.0);
    }
}

/// How many pictures the other side can decode. If it gets more, they wait there, and what people see
/// is old.
pub struct Pace {
    /// Between two pictures, in seconds. Zero as long as it decodes them faster than they come.
    pause: f64,
    /// When the next picture may be sent.
    next: Instant,
    /// The shortest time that a picture has waited there.
    shortest: Duration,
    arrived: Instant,
}

/// A picture waits this much longer than the pause between two if there was another before it.
const BEHIND: Duration = Duration::from_millis(4);

/// With more than this, everything has to wait until it has caught up.
const FAR_BEHIND: Duration = Duration::from_millis(40);

impl Pace {
    /// How exact the times are at which pictures can be sent.
    const TICK: Duration = Duration::from_millis(17);

    pub fn new(now: Instant) -> Self {
        Self {
            pause: 0.0,
            next: now,
            shortest: Duration::MAX,
            arrived: now,
        }
    }

    pub fn is_ready(&self, now: Instant) -> bool {
        now >= self.next
    }

    pub fn sent(&mut self, now: Instant) {
        let next = self.next.max(now.checked_sub(Self::TICK).unwrap_or(now));
        self.next = next + Duration::from_secs_f64(self.pause);
    }

    /// Notes how long a picture was there until it was decoded.
    pub fn arrived(&mut self, waited: Duration, now: Instant) {
        let pause = now
            .duration_since(self.arrived)
            .min(Duration::from_millis(200));
        self.arrived = now;
        self.shortest = waited.min(self.shortest);
        if waited > pause + BEHIND {
            let pause = pause.as_secs_f64();
            self.pause = if self.pause == 0.0 {
                pause
            } else {
                self.pause * 0.8 + pause * 0.2
            };
        } else {
            // Perhaps it can do more now.
            self.pause *= 0.99;
        }
        let behind = waited - self.shortest;
        if behind > FAR_BEHIND {
            // Those on the way say the same again.
            self.next = self.next.max(now + behind / 4);
        }
    }
}

/// How much may be sent right now without exceeding a rate for long.
pub struct Budget {
    bytes: f64,
    updated: Instant,
}

impl Budget {
    /// How long it saves up. This is also how long one large picture may keep a connection
    /// busy, so it is the most that anything else has to wait.
    pub const SAVED: Duration = Duration::from_millis(100);

    pub fn new(now: Instant) -> Self {
        Self {
            bytes: f64::MAX,
            updated: now,
        }
    }

    fn refill(&mut self, kilobits_per_second: u32, now: Instant) -> f64 {
        let bytes_per_second = f64::from(kilobits_per_second) * 125.0;
        let time = now.duration_since(self.updated).as_secs_f64();
        let most = bytes_per_second * Self::SAVED.as_secs_f64();
        self.bytes = (self.bytes + bytes_per_second * time).min(most);
        self.updated = now;
        bytes_per_second
    }

    /// Whether the last ones were so large that what isn't urgent has to wait.
    pub fn is_spent(&mut self, kilobits_per_second: u32, now: Instant) -> bool {
        self.refill(kilobits_per_second, now);
        self.bytes <= 0.0
    }

    /// Returns how large the next picture may be.
    pub fn next(&mut self, kilobits_per_second: u32, now: Instant) -> usize {
        let bytes_per_second = self.refill(kilobits_per_second, now);
        // Even after a picture that was too large, the next one has to show something.
        self.bytes.max(bytes_per_second / 120.0) as usize
    }

    pub fn spend(&mut self, bytes: usize) {
        self.bytes -= bytes as f64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sends 60 pictures a second for some seconds through a connection with this speed and
    /// delay. Returns the rate at the end, and the longest that a picture took in the last
    /// second.
    fn simulate(link: u32, delay: Duration, seconds: u32) -> (u32, Duration) {
        let start = Instant::now();
        let mut rate = Rate::new(start);
        let mut free = start;
        let mut slowest = Duration::ZERO;
        for frame in 0..seconds * 60 {
            let now = start + Duration::from_secs(1) * frame / 60;
            // Fae sends nothing while a picture is late.
            if free > now && rate.is_late(free - now + delay) {
                continue;
            }
            let bytes = rate.kilobits_per_second * 1000 / 8 / 60;
            let alone = free + delay < now;
            free = free.max(now) + Duration::from_secs(1) * (bytes * 8) / (link * 1000);
            let arrival = free + delay;
            if frame >= (seconds - 1) * 60 {
                slowest = slowest.max(arrival - now);
            }
            rate.arrived(bytes as usize, arrival - now, alone, arrival);
        }
        (rate.kilobits_per_second, slowest)
    }

    /// A connection that carries far less all at once, with pictures that can't get smaller than 10 kB.
    #[test]
    fn it_notices_at_once_that_a_connection_is_far_slower() {
        let mut now = Instant::now();
        let mut rate = Rate::new(now);
        for _ in 0..300 {
            now += Duration::from_millis(16);
            rate.arrived(80_000, Duration::from_millis(3), true, now);
        }
        assert!(rate.kilobits_per_second > 30_000);
        // 1 Mbit/s with 40 ms. The next picture is sent unless the last one is late.
        let (mut sent, mut free) = (now, now);
        let start = now;
        while now.duration_since(start) < Duration::from_secs(10) {
            let bytes = (rate.kilobits_per_second as usize * 125 / 60).clamp(10_000, 80_000);
            free = free.max(sent) + Duration::from_secs_f64(bytes as f64 / 125_000.0);
            let arrives = free + Duration::from_millis(40);
            let took = arrives.duration_since(sent);
            now = arrives;
            rate.arrived(bytes, took, false, now);
            // Whoever isn't late gets three at once.
            sent = if rate.is_late(took) {
                now
            } else {
                sent + Duration::from_millis(16)
            };
            if now.duration_since(start) > Duration::from_secs(3) {
                let found = rate.kilobits_per_second;
                assert!((300..2_000).contains(&found), "{found}");
                assert!(
                    rate.fastest() < Duration::from_millis(500),
                    "{:?}",
                    rate.fastest()
                );
            }
        }
    }

    #[test]
    fn the_first_pictures_show_a_slow_connection() {
        let checked = |pictures: &[(usize, u64)]| {
            let now = Instant::now();
            let mut rate = Rate::new(now);
            for (bytes, milliseconds) in pictures {
                rate.arrived(*bytes, Duration::from_millis(*milliseconds), true, now);
            }
            (!rate.is_checking()).then(|| rate.is_below(10_000))
        };
        // 1 Mbit/s with a round trip of 40 ms.
        assert_eq!(checked(&[(60_000, 520), (2_000, 56)]), None);
        assert_eq!(
            checked(&[(60_000, 520), (2_000, 56), (2_000, 56)]),
            Some(true)
        );
        // That is also what it finds, although the small ones took time as well.
        let now = Instant::now();
        for (kilobits, round_trip) in [(1_000.0, 0.04), (5_000.0, 0.04), (3_000.0, 0.15)] {
            let takes = |bytes: f64| {
                Duration::from_secs_f64(first_takes(bytes, round_trip, kilobits * 125.0))
            };
            let sizes = [62_000, 8_000, 8_000];
            let pictures = sizes.map(|bytes| Arrival {
                bytes,
                took: takes(bytes as f64),
                alone: true,
            });
            let found = first_speed(&pictures).unwrap();
            assert!((found / kilobits - 1.0).abs() < 0.1, "{kilobits}: {found}");
        }
        // 100 Mbit/s with 200 ms, where the first one takes several round trips.
        assert_eq!(
            checked(&[(60_000, 605), (2_000, 200), (2_000, 200)]),
            Some(false)
        );
        // 50 Mbit/s with 40 ms, and a packet of the first picture was lost.
        assert_eq!(
            checked(&[(60_000, 250), (2_000, 40), (60_000, 50)]),
            Some(false)
        );
        // Small ones show nothing.
        assert_eq!(checked(&[(2_000, 40), (2_000, 45), (2_000, 90)]), None);
    }

    #[test]
    fn a_few_large_pictures_show_a_slow_connection() {
        for (link, expected) in [(2_000, 1_900..2_100), (100_000, 10_000..HIGHEST + 1)] {
            let start = Instant::now();
            let mut rate = Rate::new(start);
            // Mostly nothing happens. One of the large pictures has lost a packet.
            for number in 0..20 {
                let is_large = number % 4 == 3;
                let bytes = if is_large { 40_000 } else { 500 };
                let lost = if number == 7 { 100 } else { 0 };
                let took =
                    Duration::from_millis(80 + lost) + Duration::from_micros(bytes * 8_000 / link);
                let now = start + Duration::from_millis(250) * number as u32 + took;
                rate.arrived(bytes as usize, took, true, now);
            }
            let found = rate.kilobits_per_second;
            assert!(expected.contains(&found), "{link}: {found}");
        }
    }

    #[test]
    fn it_finds_what_a_connection_carries() {
        for (link, delay) in [(5_000, 200), (20_000, 80), (8_000, 2)] {
            let delay = Duration::from_millis(delay);
            let (rate, slowest) = simulate(link, delay, 20);
            assert!(rate > link / 2 && rate < link * 13 / 10, "{link}: {rate}");
            assert!(slowest < delay * 2 + LATE * 2, "{link}: {slowest:?}");
        }
        let (rate, _) = simulate(1_000_000, Duration::from_millis(1), 20);
        assert_eq!(rate, HIGHEST);
    }

    #[test]
    fn a_still_picture_gets_what_a_fast_connection_has_shown() {
        for (link, expected) in [(100_000, 90_000..110_000), (400_000, 360_000..440_000)] {
            let start = Instant::now();
            let mut rate = Rate::new(start);
            for number in 0..60_u32 {
                let bytes = if number % 2 == 0 { 500 } else { 200_000 };
                let took = Duration::from_millis(2) + Duration::from_micros(bytes * 8_000 / link);
                let now = start + Duration::from_millis(100) * number + took;
                rate.arrived(bytes as usize, took, true, now);
            }
            let found = rate.for_still();
            assert!(expected.contains(&found), "{link}: {found}");
        }
        assert_eq!(Rate::new(Instant::now()).for_still(), START);
    }

    #[test]
    fn a_video_that_needs_little_does_not_prove_more() {
        let start = Instant::now();
        let mut rate = Rate::new(start);
        let mut free = start;
        // Every five seconds, there is a busy scene of one second. The line carries 20 Mbit/s.
        for picture in 1..=60 * 40 {
            let now = start + Duration::from_secs(1) * picture / 60;
            let delay = Duration::from_millis(80);
            // Fae sends nothing while a picture is late.
            if free > now && rate.is_late(free - now + delay) {
                continue;
            }
            let needs = if picture / 60 % 5 == 4 {
                u32::MAX
            } else {
                15_000
            };
            let bytes = rate.kilobits_per_second.min(needs) * 1000 / 8 / 60;
            free = free.max(now) + Duration::from_secs(1) * (bytes * 8) / 20_000_000;
            let arrival = free + delay;
            rate.arrived(bytes as usize, arrival - now, false, arrival);
            if picture > 60 * 15 {
                let found = rate.kilobits_per_second;
                assert!(found < 32_000, "{found}");
            }
        }
        assert!(rate.kilobits_per_second > 14_000);
    }

    #[test]
    fn it_notices_that_a_connection_gets_faster() {
        // With only a video, and with something small in between, such as letters.
        for (has_small, seconds) in [(false, 9), (true, 3)] {
            let start = Instant::now();
            let mut rate = Rate::new(start);
            let mut found = None;
            for picture in 0..60 * 30 {
                let link = if picture < 600 { 20_000 } else { 1_000_000 };
                let now = start + Duration::from_secs(1) * picture / 60;
                let is_small = has_small && picture % 2 == 0;
                // The first connection can't carry more, and says so.
                let most = u64::from(rate.kilobits_per_second) * 1000 / 8 / 60;
                let bytes = if is_small { 500 } else { most };
                let waits = u64::from(!is_small && bytes * 8 * 60 / 1000 > link) * 30;
                let took =
                    Duration::from_millis(5 + waits) + Duration::from_micros(bytes * 8_000 / link);
                rate.arrived(bytes as usize, took, true, now);
                if picture == 599 {
                    let found = rate.kilobits_per_second;
                    assert!(found < 32_000, "{found}");
                }
                if picture > 600 && rate.kilobits_per_second == HIGHEST {
                    found = found.or(Some((picture - 600) / 60));
                }
            }
            assert!(found.is_some_and(|found| found < seconds), "{found:?}");
        }
    }

    #[test]
    fn a_download_leaves_something() {
        let start = Instant::now();
        let mut rate = Rate::new(start);
        // It fills what the router keeps, whatever Fae does.
        for picture in 1..=600 {
            let took = if picture < 100 { 20 } else { 120 };
            let bytes = rate.kilobits_per_second as usize * 1000 / 8 / 60;
            let now = start + Duration::from_secs(1) * picture / 60;
            rate.arrived(bytes, Duration::from_millis(took), false, now);
        }
        assert!(
            rate.kilobits_per_second > START,
            "{}",
            rate.kilobits_per_second
        );
    }

    #[test]
    fn a_slow_decoder_gets_what_it_can_decode() {
        for (decoding, expected) in [(5, 60_i32), (20, 50), (40, 25)] {
            let start = Instant::now();
            let decoding = Duration::from_millis(decoding);
            let mut pace = Pace::new(start);
            let mut free = start;
            let mut reports = std::collections::VecDeque::new();
            let (mut sent, mut longest) = (0, Duration::ZERO);
            for frame in 0..60 * 20 {
                let now = start + Duration::from_secs(1) * frame / 60;
                while let Some((at, waited)) = reports.pop_front_if(|(at, _)| *at <= now) {
                    pace.arrived(waited, at);
                }
                if pace.is_ready(now) {
                    pace.sent(now);
                    let arrival = now + Duration::from_millis(20);
                    free = free.max(arrival) + decoding;
                    reports.push_back((free + Duration::from_millis(20), free - arrival));
                    if frame >= 60 * 10 {
                        sent += 1;
                        longest = longest.max(free - arrival);
                    }
                }
            }
            assert!((sent / 10 - expected).abs() <= 2, "{decoding:?}: {sent}");
            assert!(longest < decoding + FAR_BEHIND, "{decoding:?}: {longest:?}");
        }
    }

    #[test]
    fn a_budget_refills_with_time() {
        let start = Instant::now();
        let mut budget = Budget::new(start);
        // 8000 kbit/s are 1000 bytes per millisecond.
        assert_eq!(budget.next(8_000, start), 100_000);
        budget.spend(90_000);
        assert_eq!(budget.next(8_000, start), 10_000);
        let later = start + Duration::from_millis(50);
        assert_eq!(budget.next(8_000, later), 60_000);
        budget.spend(160_000);
        assert_eq!(budget.next(8_000, later), 8_333);
        assert_eq!(budget.next(8_000, later + Duration::from_secs(9)), 100_000);
    }

    #[test]
    fn a_loss_is_no_reason_to_slow_down() {
        let start = Instant::now();
        let mut rate = Rate::new(start);
        for picture in 1..=60 {
            let took = if picture % 5 == 0 { 300 } else { 10 };
            rate.arrived(
                100,
                Duration::from_millis(took),
                false,
                start + STEP * picture / 5,
            );
        }
        assert!(rate.kilobits_per_second > START);
    }
}
