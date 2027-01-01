//! Finds out how much video one connection can carry, from how pictures arrive. This works
//! the same over every kind of connection.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How much later than usual a picture may arrive.
const LATE: Duration = Duration::from_millis(50);

/// If even the fastest picture of a step was this much slower than usual, data is waiting
/// somewhere, because this sends more than the connection can carry.
const QUEUE: Duration = Duration::from_millis(20);

/// What waited came in one after the other for this long, so its speed is that of the connection.
const WELL_MEASURED: Duration = Duration::from_millis(100);

/// If all are this late, they show how little the connection carries now.
const FAR_TOO_LATE: Duration = Duration::from_millis(200);

/// Pictures get smaller before this much of them waits. If they were too late first, none could be sent for a while,
/// and what has moved far by then needs a large one again.
const WAITING: Duration = Duration::from_millis(40);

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

/// Pictures that are smaller than this, in bytes, say nothing about the speed.
const PROOF: usize = 4 << 10;

/// When what arrived is so much more than expected, it isn't just measured imprecisely.
const CLEARLY: f64 = 1.1;

/// If the shortest time is three times as long all at once, and this much longer, the way is another one.
const FAR_LONGER: Duration = Duration::from_millis(10);

/// After this long without a large picture, the next one has to arrive before others are sent.
const PAUSE: Duration = Duration::from_secs(1);

/// Smaller pictures than this, in bytes, such as those of typing, never hold up others for long.
const TRIAL: usize = 16 << 10;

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
    /// Those that had to wait for the last one came right behind it, as fast as the connection carries them. How
    /// much they had, in kilobits, and how long that took.
    behind: (f64, Duration),
    /// In a step, the slowest of all large ones, with the whole way: the connection carries at least so many
    /// kilobits per second.
    proven: f64,
    last_arrived: Instant,
    /// Only large ones show how fast the connection is.
    last_large: Instant,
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
    /// For how many steps nothing has waited since it was back at the limit.
    calm: u32,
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
            behind: (0.0, Duration::ZERO),
            proven: f64::MAX,
            last_arrived: now,
            last_large: now,
            first: Some(Vec::new()),
            joined: now,
            limit: None,
            was_low: false,
            speeds: VecDeque::new(),
            late: Duration::ZERO,
            in_vain: 0,
            calm: 0,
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

    fn is_far_longer(&self, way: Duration) -> bool {
        way > self.fastest * 3 + FAR_LONGER
    }

    /// It is another network now, and nothing says that it carries as much.
    fn forget(&mut self) {
        self.kilobits_per_second = self.kilobits_per_second.min(START);
        self.limit = None;
        self.speeds.clear();
    }

    /// Whether a picture sent now is the first large one for a while. The connection may be another one by then, so
    /// it has to arrive before others are sent.
    pub fn is_trial(&self, bytes: usize, now: Instant) -> bool {
        bytes > TRIAL && now.duration_since(self.last_large) > PAUSE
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

    /// How many bytes the next picture may have if so many are on their way, so that they don't wait long. None as long
    /// as the connection hasn't shown a limit.
    pub fn room(&self, on_the_way: usize) -> Option<usize> {
        self.limit?;
        let time = self.fastest + WAITING;
        let most = f64::from(self.kilobits_per_second) * 125.0 * time.as_secs_f64();
        Some((most as usize).saturating_sub(on_the_way))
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
        let is_trial = self.is_trial(bytes, now.checked_sub(took).unwrap_or(now));
        if bytes > TRIAL {
            self.last_large = now;
        }
        if is_trial {
            let longer = took.saturating_sub(self.fastest);
            let speed = kilobits / longer.as_secs_f64().max(0.001) * 0.85;
            if longer > FAR_TOO_LATE && speed < f64::from(self.kilobits_per_second) {
                // The next ones would be far too late as well.
                self.forget();
                self.kilobits_per_second = (speed as u32).clamp(LOWEST, HIGHEST);
                self.last_arrived = now;
                (self.started, self.bytes, self.pictures) = (now, 0, 0);
                (self.fastest_now, self.seen) = (Duration::MAX, 0.0);
                self.behind = (0.0, Duration::ZERO);
                self.proven = f64::MAX;
                return;
            }
        }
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
                if self.is_far_longer(self.usual.took) {
                    self.forget();
                }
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
        let apart = now.duration_since(self.last_arrived);
        if took > apart + self.fastest {
            self.behind.0 += kilobits;
            self.behind.1 += apart;
        }
        self.last_arrived = now;
        let queued =
            (self.behind.1 > LARGE * 2).then(|| self.behind.0 / self.behind.1.as_secs_f64());
        self.seen = self.seen.max(queued.unwrap_or(0.0));
        if bytes > PROOF {
            self.proven = self.proven.min(kilobits / took.as_secs_f64().max(0.001));
        }
        self.bytes += bytes;
        self.pictures += 1;
        let time = now.duration_since(self.started);
        let late = self.fastest_now.saturating_sub(self.fastest);
        // It carries far less than before. Until five more have arrived, seconds could pass.
        let is_far_slower =
            late > FAR_TOO_LATE && self.pictures >= SEVERAL as u32 && time > WELL_MEASURED;
        let rate = f64::from(self.kilobits_per_second);
        let proven = if self.proven < f64::MAX {
            self.proven
        } else {
            0.0
        };
        // With few pictures per second, five of them would take long.
        let is_far_faster = proven > rate * 1.5 && self.pictures >= SEVERAL as u32;
        let is_enough = self.pictures >= ENOUGH || is_far_faster;
        if !is_far_slower && (time < STEP || !is_enough) {
            return;
        }
        if late > QUEUE && self.late > QUEUE && late > self.late * 3 / 4 {
            self.in_vain += 1;
        } else {
            (self.in_vain, self.before) = (0, rate);
        }
        self.late = late;
        let carried = self.bytes as f64 * 8.0 / 1000.0 / time.as_secs_f64();
        // If something needs little, that proves little about a connection that was too slow before.
        let likely = carried * 1.5;
        let queued = queued.filter(|_| late > QUEUE && self.behind.1 > WELL_MEASURED);
        // If less arrives than is sent, it will have to wait soon.
        let is_calm = late.is_zero() && carried > rate * 0.95;
        let calm = if is_calm { self.calm + 1 } else { 0 };
        // Below that as long as something waits, so that the connection catches up. On a slow one, a single
        // picture before this one takes long as well, and that is no queue.
        let below = |speed: f64| {
            let one = carried * time.as_secs_f64() / f64::from(self.pictures) / speed;
            speed * (0.9 - (late.as_secs_f64() - one).clamp(0.0, 0.4))
        };
        let rate = if let Some(speed) = queued.filter(|speed| *speed > rate * CLEARLY) {
            // It waits because of what was sent before, and it carries more than was believed.
            self.limit = Some(speed);
            self.was_low = true;
            below(speed).max(rate)
        } else if self.in_vain >= IN_VAIN && carried <= rate {
            let is_other = self.is_far_longer(self.fastest_now);
            (self.fastest, self.late) = (self.fastest.max(self.fastest_now), Duration::ZERO);
            self.in_vain = 0;
            if is_other {
                self.speeds.clear();
                self.limit = None;
                self.before.min(START.into())
            } else {
                // Whoever makes room for a download gets nothing, because it takes all of that.
                self.limit = Some(self.before);
                self.before
            }
        } else if let Some(speed) = queued {
            self.limit = Some(speed);
            self.was_low = true;
            below(speed)
        } else if late > QUEUE {
            // If little was sent, that says little about the connection.
            let lower = (carried.max(self.seen) * 0.85)
                .clamp(if is_far_slower { 0.0 } else { rate / 2.0 }, rate);
            self.limit = Some(lower);
            self.was_low = true;
            lower
        } else if carried.max(proven) > rate * CLEARLY && late.is_zero() {
            // This much arrived without a delay, whatever was believed before.
            let shown = carried.max(proven);
            self.limit = self.limit.map(|limit| limit.max(shown));
            shown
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
            // The longer nothing waits, the likelier it is.
            rate * (1.0 + 0.03 * f64::from(1_u32 << (calm.clamp(1, 4) - 1)))
        } else {
            // Small pictures say nothing about more.
            rate
        };
        // Below the limit it only comes back to what it was.
        let is_back = self.limit.is_none_or(|limit| rate >= limit.floor());
        self.calm = if is_back { calm } else { 0 };
        self.kilobits_per_second = (rate as u32).clamp(LOWEST, HIGHEST);
        (self.started, self.bytes, self.pictures) = (now, 0, 0);
        (self.fastest_now, self.seen) = (Duration::MAX, 0.0);
        self.behind = (0.0, Duration::ZERO);
        self.proven = f64::MAX;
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

    /// Whether so much was sent that even the next picture has to wait.
    pub fn is_overdrawn(&mut self, kilobits_per_second: u32, now: Instant) -> bool {
        let most = self.refill(kilobits_per_second, now) * Self::SAVED.as_secs_f64();
        self.bytes < -most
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
                assert!((500..1_500).contains(&found), "{found}");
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

    #[test]
    fn after_a_pause_one_large_picture_shows_a_slow_connection() {
        let start = Instant::now();
        let mut rate = Rate::new(start);
        let mut now = start;
        for _ in 0..600 {
            now += Duration::from_millis(16);
            rate.arrived(90_000, Duration::from_millis(1), true, now);
        }
        assert!(rate.kilobits_per_second > PLENTY);
        assert!(!rate.is_trial(250_000, now + Duration::from_millis(500)));

        let sent = now + Duration::from_secs(5);
        // Something small in between shows nothing.
        rate.arrived(
            500,
            Duration::from_millis(40),
            true,
            sent - Duration::from_millis(200),
        );
        assert!(!rate.is_trial(2_000, sent));
        assert!(rate.is_trial(250_000, sent));
        // 250 kB in two seconds are 1 Mbit/s.
        rate.arrived(
            250_000,
            Duration::from_secs(2),
            true,
            sent + Duration::from_secs(2),
        );
        let found = rate.kilobits_per_second;
        assert!((700..1_100).contains(&found), "{found}");
    }

    /// What the encoder makes of text that has scrolled so many pixels since the last picture, in bytes.
    /// Measured with a page of text at 1920x1080, at the lowest quality.
    fn smallest(is_av1: bool, pixels: f64) -> f64 {
        if is_av1 {
            if pixels > 300.0 {
                33_000.0
            } else {
                500.0 + pixels * 50.0
            }
        } else if pixels > 300.0 {
            28_000.0
        } else {
            4_000.0 + pixels * 60.0
        }
    }

    /// A connection as it is from some second on: kilobits per second, and the round trip in seconds.
    type Link = (f64, f64, f64);

    /// Scrolls until the end, after the screen was `still` for the seconds from 8 on. Returns how many pictures per second arrived in the last ten, the
    /// longest gap there in milliseconds, and how large they were compared with the smallest.
    fn scroll(links: &[Link], is_av1: bool, still: f64, seconds: f64) -> (f64, f64, f64) {
        let start = Instant::now();
        let at = |time: f64| start + Duration::from_secs_f64(time);
        let mut rate = Rate::new(start);
        let mut budget = Budget::new(start);
        budget.next(START, start);
        // When each was sent and is confirmed, and its size.
        let mut on_the_way: VecDeque<(f64, f64, usize)> = VecDeque::new();
        let (mut free, mut last, mut time) = (0.0_f64, -1.0, 0.0);
        let mut is_trial = false;
        let mut shown: Vec<(f64, f64)> = Vec::new();
        while time < seconds {
            let link = links.iter().rev().find(|link| link.0 <= time).unwrap();
            while let Some((sent, arrives, bytes)) = on_the_way.pop_front_if(|sent| sent.1 <= time)
            {
                let took = Duration::from_secs_f64(arrives - sent);
                rate.arrived(bytes, took, on_the_way.is_empty(), at(arrives));
            }
            // Only a clock, a pointer and such.
            let is_still = (8.0..8.0 + still).contains(&time);
            let is_ready = (on_the_way.front()).is_none_or(|(sent, ..)| {
                !(is_trial && on_the_way.len() == 1 && *sent == last)
                    && !rate.is_late(Duration::from_secs_f64(time - sent))
            });
            let is_overdrawn = !is_av1 && budget.is_overdrawn(rate.kilobits_per_second, at(time));
            if is_ready && is_still {
                // In one of the two cases, nothing at all changes.
                if still < 6.0 && time - last > 0.1 {
                    free = free.max(time) + 500.0 * 8.0 / 1000.0 / link.1;
                    on_the_way.push_back((time, free + link.2, 500));
                    last = time;
                }
            } else if is_ready && !is_overdrawn {
                let mut largest = budget.next(rate.kilobits_per_second, at(time));
                if rate.kilobits_per_second < PLENTY && time - last < 0.15 {
                    largest = largest.min(rate.kilobits_per_second as usize * 125 / 30);
                }
                let waiting = on_the_way.iter().map(|sent| sent.2).sum();
                if let Some(room) = rate.room(waiting) {
                    largest = largest.min(room.max(rate.kilobits_per_second as usize * 125 / 120));
                }
                let least = smallest(is_av1, (time - last) * 3200.0);
                // More than this is as good as it gets.
                let bytes = (largest as f64).clamp(least, (least * 10.0).min(320_000.0));
                budget.spend(bytes as usize);
                is_trial = on_the_way.is_empty() && rate.is_trial(bytes as usize, at(time));
                free = free.max(time) + bytes * 8.0 / 1000.0 / link.1;
                let arrives = free + link.2;
                on_the_way.push_back((time, arrives, bytes as usize));
                shown.push((arrives, bytes / least));
                last = time;
            }
            time += 1.0 / 60.0;
        }
        let lately: Vec<_> = shown
            .iter()
            .filter(|(at, _)| (seconds - 10.0..seconds).contains(at))
            .collect();
        let mut times: Vec<f64> = lately.iter().map(|(at, _)| *at).collect();
        times.insert(0, seconds - 10.0);
        times.push(seconds);
        let gap = times
            .windows(2)
            .map(|two| two[1] - two[0])
            .fold(0.0, f64::max);
        let better =
            lately.iter().map(|(_, better)| better).sum::<f64>() / lately.len().max(1) as f64;
        (lately.len() as f64 / 10.0, gap * 1000.0, better)
    }

    /// While pictures wait for room, no more arrives than was expected. How long they take shows that more fits.
    #[test]
    fn few_pictures_show_that_a_connection_is_faster_again() {
        let start = Instant::now();
        let mut rate = Rate::new(start);
        let mut now = start;
        // 28 kB every two seconds, which take 1.1 seconds: about 200 kbit/s.
        for _ in 0..10 {
            now += Duration::from_secs(2);
            rate.arrived(28_000, Duration::from_millis(1_200), true, now);
        }
        rate.kilobits_per_second = 200;
        rate.limit = Some(200.0);
        for _ in 0..3 {
            now += Duration::from_millis(400);
            rate.arrived(7_500, Duration::from_millis(100), true, now);
        }
        // 60 kilobits in 0.1 seconds.
        let found = rate.kilobits_per_second;
        assert!((550..1_000).contains(&found), "{found}");
    }

    /// It was taken for a third of what it carries, and nothing waits. 3% more twice a second would take 18 seconds.
    #[test]
    fn it_soon_finds_out_that_it_expected_far_too_little() {
        let now = Instant::now();
        let mut rate = Rate::new(now);
        rate.arrived(500, Duration::from_millis(40), true, now);
        (rate.first, rate.was_low) = (None, true);
        (rate.kilobits_per_second, rate.limit) = (700, Some(700.0));
        let (mut sent, mut free) = (now, now);
        for _ in 0..5 * 30 {
            sent += Duration::from_secs(1) / 30;
            let bytes = rate.kilobits_per_second as usize * 125 / 30;
            // 2 Mbit/s with 40 ms.
            free = free.max(sent) + Duration::from_secs_f64(bytes as f64 / 250_000.0);
            let arrives = free + Duration::from_millis(40);
            rate.arrived(bytes, arrives - sent, false, arrives);
        }
        let found = rate.kilobits_per_second;
        assert!((1_500..2_300).contains(&found), "{found}");
    }

    #[test]
    fn pictures_get_smaller_the_more_are_on_their_way() {
        let now = Instant::now();
        let mut rate = Rate::new(now);
        rate.arrived(10_000, Duration::from_millis(40), true, now);
        // Without a limit, it is as good as ever.
        assert_eq!(rate.room(1_000_000), None);
        (rate.kilobits_per_second, rate.limit) = (8_000, Some(8_000.0));
        // One megabyte per second, for the 40 ms of the way and 40 more.
        assert_eq!(rate.room(0), Some(80_000));
        assert_eq!(rate.room(50_000), Some(30_000));
        assert_eq!(rate.room(200_000), Some(0));
    }

    #[test]
    fn text_keeps_moving_on_every_connection() {
        let good = (0.0, 1_000_000.0, 0.0002);
        for (name, links, is_av1) in [
            ("good", vec![good], false),
            ("1 Mbit/s, AV1", vec![(0.0, 1_000.0, 0.04)], true),
            ("500 kbit/s, AV1", vec![(0.0, 500.0, 0.04)], true),
            ("2 Mbit/s, AV1", vec![(0.0, 2_000.0, 0.04)], true),
            ("5 Mbit/s, AV1", vec![(0.0, 5_000.0, 0.04)], true),
            (
                "good, then 20 Mbit/s and 40 ms",
                vec![good, (8.0, 20_000.0, 0.04)],
                false,
            ),
            (
                "good, then 20 Mbit/s and 150 ms",
                vec![good, (8.0, 20_000.0, 0.15)],
                false,
            ),
            (
                "good, then 10 Mbit/s",
                vec![good, (8.0, 10_000.0, 0.04)],
                false,
            ),
            (
                "good, then 5 Mbit/s",
                vec![good, (8.0, 5_000.0, 0.04)],
                false,
            ),
            (
                "good, then 2 Mbit/s",
                vec![good, (8.0, 2_000.0, 0.04)],
                false,
            ),
            (
                "good, then 1 Mbit/s",
                vec![good, (8.0, 1_000.0, 0.04)],
                false,
            ),
        ] {
            for (still, seconds) in [(0.0, 24.0), (5.9, 24.0), (6.0, 24.0)] {
                let (pictures, gap, better) = scroll(&links, is_av1, still, seconds);
                println!(
                    "{name}, still for {still} s: {pictures:.1} per second, longest gap {gap:.0} ms, {better:.1} times the smallest"
                );
                // If nothing was sent while it became slower, the first large picture shows that, and only it is late.
                let slowest = links.last().unwrap().1;
                let first = if still == 6.0 {
                    280_000.0 * 8.0 / slowest
                } else {
                    0.0
                };
                assert!(
                    pictures > 3.0 && gap < 500.0 + first,
                    "{name}: {pictures}, {gap} ms"
                );
            }
        }
    }
}
