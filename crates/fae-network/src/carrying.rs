//! Decides how much may be on its way at once. The network itself says nothing about that, and too much
//! waits in some router, while too little leaves the connection unused.
//!
//! It measures how fast data arrives and how long the way is, much like BBR. A lost packet is no reason
//! to slow down, because wireless networks lose some all the time. The BBR of `quinn` never forgets the
//! shortest way there ever was. If the way gets longer, for example from an office to a hotel, hardly
//! anything gets through anymore.

use quinn::congestion::{Controller, ControllerFactory};
use quinn_proto::RttEstimator;
use std::any::Any;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// This much may always be on its way, in packets. It is what connections usually start with.
const LEAST: u64 = 10;

/// Twice what fits on the way. So there is always something to send, and if the connection gets faster,
/// it shows.
const GAIN: f64 = 2.0;

/// The best speed of so many round trips counts.
const ROUNDS: u64 = 10;

/// The time of a round trip is the average of so many packets, because each one varies.
const ENOUGH: u32 = 10;

/// If something always waits somewhere, the way seems longer than it is. So now and then less is sent,
/// until nothing waits.
const LOOK_AGAIN: Duration = Duration::from_secs(10);

/// If it takes so many times as long, then either the way is longer now, or far more waits than should.
/// Sending less for a moment shows which, and is right for both.
const FAR_LONGER: f64 = 2.5;
/// On a local network, everything varies by this much.
const HARDLY_LONGER: Duration = Duration::from_millis(10);

/// If this part of a round trip gets lost, the connection carries far less than before.
const TOO_MUCH_LOST: f64 = 0.2;

/// If nothing was confirmed for this long and two round trips, what is on its way has probably been lost, but
/// nobody knows that before something else arrives. So a bit more is sent then, and again after the same time.
/// `quinn` itself waits twice as long each time, which can be 10 seconds after a silence of two.
pub const SILENT: Duration = Duration::from_millis(200);
const A_BIT: u64 = 3;

/// Whoever sends less than they could, such as a video, goes on with what they needed lately, even if the way is
/// suddenly far longer. If that is too much, they notice it themselves. Anyone else has to find out again what fits.
const LATELY: Duration = Duration::from_secs(1);
/// What they need for this long may always be on its way, in seconds, and for a round trip more if the way just got
/// far longer.
const A_MOMENT: f64 = 0.1;

/// What has arrived for `LATELY`.
#[derive(Clone)]
struct Needed {
    since: Instant,
    /// How much had arrived before.
    before: u64,
    /// At some time there was nothing more to send.
    had_little: bool,
    /// The last two, in bytes per second. Zero if there was always more to send. While the way gets longer, hardly
    /// anything arrives for a moment, and that isn't all they need.
    last: [f64; 2],
}

impl Needed {
    fn new(now: Instant) -> Self {
        Self {
            since: now,
            before: 0,
            had_little: false,
            last: [0.0; 2],
        }
    }

    fn bytes_per_second(&self) -> f64 {
        self.last[0].max(self.last[1])
    }

    fn note(&mut self, now: Instant, arrived: u64, had_little: bool) {
        self.had_little |= had_little;
        let time = now.saturating_duration_since(self.since);
        if time < LATELY {
            return;
        }
        let needed = (arrived - self.before) as f64 / time.as_secs_f64();
        *self = Self {
            last: if self.had_little {
                [needed, self.last[0]]
            } else {
                // Perhaps it only had to wait until the longer way was known.
                [0.0, self.last[0]]
            },
            before: arrived,
            ..Self::new(now)
        };
    }
}

/// Makes a `Carrying` for each connection.
pub struct Factory;

impl ControllerFactory for Factory {
    fn build(self: Arc<Self>, now: Instant, packet: u16) -> Box<dyn Controller> {
        Box::new(Carrying::new(packet, now))
    }
}

/// How things were when something was sent.
#[derive(Clone, Copy)]
struct Sent {
    at: Instant,
    /// What had arrived until then, in bytes, and when that was the last time.
    arrived: u64,
    arrived_at: Instant,
    /// When the last of that was sent.
    before: Instant,
}

/// What has happened in a round trip.
#[derive(Clone)]
struct Round {
    /// It ends when something arrives that was sent after so many bytes had arrived.
    ends: u64,
    took: Duration,
    shortest: Duration,
    count: u32,
    /// The most that was on its way, in bytes.
    most: u64,
    arrived: u64,
    lost: u64,
}

impl Round {
    fn new(ends: u64, most: u64) -> Self {
        Self {
            ends,
            took: Duration::ZERO,
            shortest: Duration::MAX,
            count: 0,
            most,
            arrived: 0,
            lost: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct Speed {
    bytes_per_second: f64,
    round: u64,
    /// How long the way was then.
    way: Duration,
}

/// Twice as long can be what this sends itself.
fn is_far_longer(took: Duration, way: Duration) -> bool {
    took > way.mul_f64(FAR_LONGER) + HARDLY_LONGER
}

#[derive(Clone)]
pub struct Carrying {
    /// The size of a packet.
    packet: u64,
    /// What is on its way, in bytes.
    under_way: u64,
    sent: VecDeque<Sent>,
    /// In bytes since the start, and when.
    arrived: u64,
    arrived_at: Instant,
    /// When the last of that was sent.
    before: Instant,
    round: Round,
    rounds: u64,
    /// The best ones. Later ones are lower.
    speeds: VecDeque<Speed>,
    /// The last one, in bytes per second.
    now: f64,
    /// How long a round trip takes if nothing waits, and when that was measured.
    way: Option<Duration>,
    measured: Instant,
    /// Less is sent, to measure that again.
    looks_again: bool,
    needed: Needed,
    /// The last round trip.
    took: Duration,
    /// When the way got far longer from one packet to the next, and how long it was then. If a queue grows, each
    /// packet takes only a bit longer than the one before, and sending on would make that worse.
    leapt: Option<(Instant, Duration)>,
}

impl Carrying {
    fn new(packet: u16, now: Instant) -> Self {
        Self {
            packet: packet.into(),
            under_way: 0,
            sent: VecDeque::new(),
            arrived: 0,
            arrived_at: now,
            before: now,
            round: Round::new(0, 0),
            rounds: 0,
            speeds: VecDeque::new(),
            now: 0.0,
            way: None,
            measured: now,
            looks_again: false,
            needed: Needed::new(now),
            took: Duration::ZERO,
            leapt: None,
        }
    }

    fn least(&self) -> u64 {
        LEAST * self.packet
    }

    fn best(&self) -> f64 {
        self.speeds
            .front()
            .map_or(0.0, |best| best.bytes_per_second)
    }

    /// How many bytes are on the way if they arrive as fast as they can and nothing waits.
    fn fits(&self) -> f64 {
        let way = self.way.unwrap_or_default().as_secs_f64();
        self.best() * way
    }

    fn most(&self) -> u64 {
        let longer = self.leapt.map_or(0.0, |(_, took)| took.as_secs_f64());
        let needed = self.needed.bytes_per_second() * (longer + A_MOMENT);
        if self.looks_again {
            return (self.fits() / 2.0)
                .max(4.0 * self.packet as f64)
                .max(needed) as u64;
        }
        ((self.fits() * GAIN).max(needed) as u64).max(self.least())
    }

    /// How much more may go out because nobody has said anything for a long time. If still nothing went out, it is more
    /// each time: `quinn` also counts packets that it doesn't mention here, so a few may not be enough for even one.
    fn after_silence(&self, now: Instant) -> u64 {
        let last = (self.sent.back()).map_or(self.arrived_at, |sent| sent.at.max(self.arrived_at));
        let silent = now.saturating_duration_since(last).as_secs_f64();
        let times = silent / (SILENT + self.way.unwrap_or_default() * 2).as_secs_f64();
        if self.under_way > 0 {
            times as u64 * A_BIT * self.packet
        } else {
            0
        }
    }

    fn sends(&mut self, now: Instant, bytes: u64) {
        if self.under_way == 0 {
            // The time without anything to send says nothing about the connection.
            (self.arrived_at, self.before) = (now, now);
        }
        self.under_way += bytes;
        self.round.most = self.round.most.max(self.under_way);
        if self.sent.back().is_none_or(|last| last.at < now) {
            self.sent.push_back(Sent {
                at: now,
                arrived: self.arrived,
                arrived_at: self.arrived_at,
                before: self.before,
            });
        }
    }

    fn arrives(&mut self, now: Instant, sent_at: Instant, bytes: u64) {
        self.under_way = self.under_way.saturating_sub(bytes);
        self.arrived += bytes;
        self.arrived_at = now;
        self.before = self.before.max(sent_at);
        self.round.arrived += bytes;
        let took = now.saturating_duration_since(sent_at);
        if !self.took.is_zero() && is_far_longer(took, self.took) {
            self.leapt = Some((now, took));
        }
        self.leapt = (self.leapt).filter(|(at, _)| now.saturating_duration_since(*at) < LATELY);
        self.took = took;
        self.round.took += self.took;
        self.round.shortest = self.round.shortest.min(self.took);
        self.round.count += 1;
    }

    /// Everything that has arrived at the same time is known. If there was nothing more to send,
    /// `had_little` says so. Then the connection could perhaps do more.
    fn have_arrived(&mut self, now: Instant, had_little: bool) {
        self.needed.note(now, self.arrived, had_little);
        while self.sent.get(1).is_some_and(|next| next.at <= self.before) {
            self.sent.pop_front();
        }
        let Some(sent) = self.sent.front().copied().filter(|s| s.at <= self.before) else {
            return;
        };
        let bytes = (self.arrived - sent.arrived) as f64;
        let took = now.saturating_duration_since(sent.arrived_at);
        // What was sent slowly can't arrive fast.
        let took = took.max(self.before.saturating_duration_since(sent.before));
        if !took.is_zero() {
            self.note(bytes / took.as_secs_f64(), had_little);
        }
        if sent.arrived >= self.round.ends && self.round.count >= ENOUGH {
            self.end_round(now, had_little);
        }
    }

    fn note(&mut self, speed: f64, had_little: bool) {
        self.now = speed;
        if had_little && speed < self.best() {
            return;
        }
        while (self.speeds)
            .pop_back_if(|last| last.bytes_per_second <= speed)
            .is_some()
        {}
        self.speeds.push_back(Speed {
            bytes_per_second: speed,
            round: self.rounds,
            way: self.way.unwrap_or_default(),
        });
        while self.speeds.len() > 1 && self.speeds[0].round + ROUNDS < self.rounds {
            self.speeds.pop_front();
        }
    }

    fn end_round(&mut self, now: Instant, had_little: bool) {
        self.rounds += 1;
        let next = Round::new(self.arrived, self.under_way);
        let round = std::mem::replace(&mut self.round, next);
        let took = round.took / round.count;
        // With so little on its way, none of it waits for the rest. So this is how long the way is now.
        let is_free = round.most <= self.least().max(self.fits() as u64);
        // Looking again would stop a video for a moment. What it sends itself doesn't wait for long, because it gets
        // less then. So if nothing was as fast as before, the way is longer.
        let is_longer = self.leapt.is_some()
            && self.needed.bytes_per_second() > 0.0
            && (self.way).is_some_and(|way| is_far_longer(round.shortest, way));
        if is_free || is_longer || self.way.is_none_or(|way| took <= way) {
            (self.way, self.measured) = (Some(took), now);
            self.looks_again = false;
        } else {
            let is_old = !had_little && now.duration_since(self.measured) > LOOK_AGAIN;
            self.looks_again |= is_old || self.way.is_some_and(|way| is_far_longer(took, way));
        }
        let is_lossy = Self::is_lossy(&round, self.least());
        let Some(&last) = self.speeds.back() else {
            return;
        };
        if is_lossy {
            // This is what really arrives.
            self.speeds = [last].into();
        }
        // Over a way that was so much shorter, it was another network.
        self.speeds.retain(|speed| !is_far_longer(took, speed.way));
        if self.speeds.is_empty() {
            let bytes_per_second = self.now.min(last.bytes_per_second);
            self.speeds.push_back(Speed {
                bytes_per_second,
                round: self.rounds,
                way: took,
            });
        }
    }

    /// Whether a large part was lost, and more than so many bytes.
    fn is_lossy(round: &Round, few: u64) -> bool {
        let part = round.lost as f64 / (round.lost + round.arrived).max(1) as f64;
        round.lost >= few && part > TOO_MUCH_LOST
    }

    fn loses(&mut self, bytes: u64) {
        self.under_way = self.under_way.saturating_sub(bytes);
        self.round.lost += bytes;
        if Self::is_lossy(&self.round, A_BIT * self.packet) {
            // What was needed doesn't fit anymore, and more of it would only get lost as well.
            self.needed.last = [0.0; 2];
            self.leapt = None;
        }
    }
}

impl Controller for Carrying {
    fn on_sent(&mut self, now: Instant, bytes: u64, _: u64) {
        self.sends(now, bytes);
    }

    fn on_ack(&mut self, now: Instant, sent: Instant, bytes: u64, _: bool, _: &RttEstimator) {
        self.arrives(now, sent, bytes);
    }

    fn on_end_acks(&mut self, now: Instant, under_way: u64, had_little: bool, _: Option<u64>) {
        // This also knows about packets that nobody confirms.
        self.under_way = under_way;
        self.have_arrived(now, had_little);
    }

    fn on_congestion_event(&mut self, _: Instant, _: Instant, _: bool, lost: u64) {
        self.loses(lost);
    }

    fn on_mtu_update(&mut self, packet: u16) {
        self.packet = packet.into();
    }

    fn window(&self) -> u64 {
        let most = self.most();
        match self.after_silence(Instant::now()) {
            0 => most,
            more => most.max(self.under_way + more),
        }
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(self.clone())
    }

    fn initial_window(&self) -> u64 {
        self.least()
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACKET: u64 = 1200;

    /// A connection as a router makes it: it has a queue for 200 ms, and drops what doesn't fit.
    #[derive(Clone, Copy)]
    struct Link {
        megabits: f64,
        milliseconds: f64,
        /// How much more or less that can be.
        uneven: f64,
        /// One in so many gets lost.
        loses: u64,
    }

    impl Link {
        const fn new(megabits: f64, milliseconds: f64) -> Self {
            Self {
                megabits,
                milliseconds,
                uneven: 0.0,
                loses: u64::MAX,
            }
        }
    }

    struct Network {
        carrying: Carrying,
        start: Instant,
        now: f64,
        /// When the router has sent everything that waits there.
        free: f64,
        /// When each arrives or is known to be lost, and when it was sent.
        packets: Vec<(f64, f64, bool)>,
        random: u64,
        /// How many packets.
        lost: u64,
    }

    impl Network {
        fn new() -> Self {
            let start = Instant::now();
            Self {
                carrying: Carrying::new(PACKET as u16, start),
                start,
                now: 0.0,
                free: 0.0,
                packets: Vec::new(),
                random: 0x2545_f491_4f6c_dd1d,
                lost: 0,
            }
        }

        fn random(&mut self) -> u64 {
            self.random ^= self.random << 13;
            self.random ^= self.random >> 7;
            self.random ^= self.random << 17;
            self.random
        }

        /// Sends so many bytes per second at most. Returns how many megabits per second arrive in the
        /// second half, and how long they take on average, in milliseconds.
        fn run(&mut self, link: Link, seconds: f64, needs: f64) -> (f64, f64) {
            const STEP: f64 = 0.0002;
            let (start, mut owed) = (self.now, 0.0);
            let (mut arrived, mut took) = (0_u64, 0.0);
            while self.now < start + seconds {
                self.now += STEP;
                let now = self.start + Duration::from_secs_f64(self.now);
                owed = (owed + needs * STEP).min(needs / 60.0);
                let (due, rest) = (self.packets.iter()).partition(|(at, ..)| *at <= self.now);
                self.packets = rest;
                let due: Vec<(f64, f64, bool)> = due;
                let mut has_some = false;
                for (_, sent, is_lost) in due {
                    if is_lost {
                        self.carrying.loses(PACKET);
                        self.lost += 1;
                        continue;
                    }
                    has_some = true;
                    let sent_at = self.start + Duration::from_secs_f64(sent);
                    self.carrying.arrives(now, sent_at, PACKET);
                    if self.now > start + seconds / 2.0 {
                        arrived += PACKET;
                        took += self.now - sent;
                    }
                }
                let had_little = owed < PACKET as f64;
                if has_some {
                    self.carrying.have_arrived(now, had_little);
                }
                while owed >= PACKET as f64
                    && self.carrying.under_way + PACKET <= self.carrying.most()
                {
                    owed -= PACKET as f64;
                    self.carrying.sends(now, PACKET);
                    let time = PACKET as f64 * 8.0 / link.megabits / 1e6;
                    let is_full = self.free - self.now > 0.2;
                    let is_lost = is_full || self.random().is_multiple_of(link.loses);
                    if !is_full {
                        self.free = self.free.max(self.now) + time;
                    }
                    let part = (self.random() % 2001) as f64 / 1000.0 - 1.0;
                    let way = (link.milliseconds + part * link.uneven).max(0.0) / 1000.0;
                    // Nobody knows about a lost one until others arrive.
                    let late = if is_lost { way / 4.0 } else { 0.0 };
                    let at = self.free.max(self.now) + way + late;
                    self.packets.push((at, self.now, is_lost));
                }
            }
            let count = arrived as f64 / PACKET as f64;
            let megabits = arrived as f64 * 8.0 / 1e6 / (seconds / 2.0);
            (megabits, took / count.max(1.0) * 1000.0)
        }
    }

    /// More than any connection here carries.
    const EVERYTHING: f64 = 1e9;

    #[test]
    fn it_uses_the_whole_connection() {
        for link in [
            Link::new(20.0, 5.0),
            Link::new(20.0, 40.0),
            Link::new(100.0, 40.0),
            Link::new(20.0, 400.0),
            Link::new(1.0, 40.0),
        ] {
            let (megabits, took) = Network::new().run(link, 24.0, EVERYTHING);
            let Link {
                megabits: all,
                milliseconds: way,
                ..
            } = link;
            assert!(megabits > all * 0.85, "{all}, {way} ms: {megabits}");
            assert!(
                took < way * 2.5 + 130.0 / all,
                "{all}, {way} ms: took {took}"
            );
        }
    }

    #[test]
    fn loss_and_uneven_delays_hardly_slow_it_down() {
        for (loses, uneven) in [(100, 0.0), (20, 0.0), (u64::MAX, 30.0), (100, 30.0)] {
            let link = Link {
                loses,
                uneven,
                ..Link::new(20.0, 40.0)
            };
            let (megabits, _) = Network::new().run(link, 24.0, EVERYTHING);
            assert!(megabits > 15.0, "one in {loses}, {uneven} ms: {megabits}");
        }
    }

    #[test]
    fn it_notices_that_the_way_is_longer() {
        for needs in [EVERYTHING, 1e6] {
            let mut network = Network::new();
            network.run(Link::new(1000.0, 0.1), 3.0, needs);
            for milliseconds in [40.0, 150.0, 40.0, 400.0] {
                let link = Link::new(20.0, milliseconds);
                let (megabits, _) = network.run(link, 10.0, needs);
                let expected = (needs * 8.0 / 1e6).min(20.0) * 0.8;
                assert!(megabits > expected, "{milliseconds} ms: {megabits}");
                // The first network could carry fifty times as much.
                let most = network.carrying.most();
                assert!(most < 4_000_000, "{milliseconds} ms: {most}");
            }
        }
    }

    #[test]
    fn a_video_doesnt_flood_a_connection_that_gets_far_slower() {
        let mut network = Network::new();
        network.run(Link::new(10.0, 40.0), 5.0, 1e6);
        let slow = Link {
            uneven: 20.0,
            ..Link::new(1.0, 40.0)
        };
        network.lost = 0;
        network.run(slow, 1.0, 1e6);
        // All of it has to be sent again, and takes a second for 100 packets.
        assert!(network.lost < 120, "{} lost at first", network.lost);
        // It asks for a bit too much, as anyone does who is still finding out what fits.
        network.lost = 0;
        let (megabits, took) = network.run(slow, 5.0, 1.6e5);
        assert!(megabits > 0.9 && took < 250.0, "{megabits}, {took} ms");
        assert!(network.lost < 10, "{} lost after that", network.lost);
    }

    #[test]
    fn a_silence_ends_even_if_more_is_on_its_way_than_this_knows() {
        let start = Instant::now();
        let mut carrying = Carrying::new(PACKET as u16, start);
        carrying.sends(start, 50 * PACKET);
        // `quinn` sends some packets without a word about them, and only sends what fits with those.
        let really = carrying.under_way + 5 * PACKET;
        let fits = |milliseconds| {
            let now = start + Duration::from_millis(milliseconds);
            really + PACKET < carrying.under_way + carrying.after_silence(now)
        };
        assert!(!fits(150), "nobody knows yet that it is silent");
        assert!(fits(1000), "it waits forever");
    }

    #[test]
    fn a_far_longer_way_hardly_interrupts_a_video() {
        // 8 Mbit/s, on a local network and then over a phone far away.
        let mut network = Network::new();
        network.run(Link::new(1000.0, 1.0), 5.0, 1e6);
        for (until, expected) in [(1.2, 7.5), (2.0, 7.5)] {
            let mut network = Network {
                carrying: network.carrying.clone(),
                packets: network.packets.clone(),
                ..network
            };
            let (megabits, _) = network.run(Link::new(100.0, 300.0), until, 1e6);
            assert!(megabits > expected, "until {until} s: {megabits}");
        }
    }

    #[test]
    fn it_follows_a_connection_that_gets_slower_and_faster() {
        let mut network = Network::new();
        for megabits in [50.0, 10.0, 2.0, 0.5, 2.0, 10.0, 50.0] {
            let (found, took) = network.run(Link::new(megabits, 40.0), 10.0, EVERYTHING);
            assert!(found > megabits * 0.8, "{megabits}: {found}");
            assert!(took < 330.0, "{megabits}: took {took}");
        }
    }
}
