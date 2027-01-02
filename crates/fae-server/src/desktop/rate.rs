//! Finds out how much video one connection can carry, and what the video makes of it. This works the same over every
//! kind of connection.
//!
//! The client says when each picture was there, by its own clock. If they come further apart than they were
//! sent, something waits on the way, and the video gets less than what arrives. Otherwise it gets more again, step
//! by step, up to what it needs to look good.

use super::Size;
use fae_protocol::VideoRate;
use serde::Deserialize;
use std::collections::VecDeque;
use std::fs;
use std::io::ErrorKind;
use std::num::NonZeroU16;
use std::path::Path;
use std::time::{Duration, Instant};

/// What a video may use in kilobits per second, and the most for a short time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    pub ideal: u32,
    pub most: u32,
}

/// For up to 1920x1080, and from 3840x2160 on. That has four times as many pixels, but the same things are larger.
const FULL_HD: Limits = Limits {
    ideal: 10_000,
    most: 14_000,
};
const ULTRA_HD: Limits = Limits {
    ideal: 15_000,
    most: 35_000,
};

impl Limits {
    /// Sizes in between get something in between.
    pub fn of(size: Size) -> Self {
        let pixels = f64::from(size.width) * f64::from(size.height);
        let full_hd = 1920.0 * 1080.0;
        let share = ((pixels - full_hd) / (full_hd * 3.0)).clamp(0.0, 1.0);
        let between = |low: u32, high: u32| low + (f64::from(high - low) * share) as u32;
        Self {
            ideal: between(FULL_HD.ideal, ULTRA_HD.ideal),
            most: between(FULL_HD.most, ULTRA_HD.most),
        }
    }

    /// With what someone has chosen instead, and never more than the administrator allows.
    pub fn with(self, chosen: VideoRate, allowed: Option<u32>) -> Self {
        let or = |chosen: u32, usual| if chosen == 0 { usual } else { chosen };
        let most = match chosen.most {
            // Whoever only wants a higher ideal doesn't want it cut off.
            0 => self.most.max(chosen.ideal),
            most => most,
        };
        let most = most.min(allowed.unwrap_or(u32::MAX)).max(LOWEST as u32);
        Self {
            ideal: or(chosen.ideal, self.ideal).clamp(LOWEST as u32, most),
            most,
        }
    }
}

/// What the administrator decides about video.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Settings {
    /// In megabits per second. Nobody gets more.
    highest_bitrate: Option<NonZeroU16>,
}

impl Settings {
    /// Returns the most that video may take, in kilobits per second. None if nobody has decided that.
    pub fn allowed(file: &Path) -> Result<Option<u32>, String> {
        let settings: Self = match fs::read_to_string(file) {
            Ok(text) => toml::from_str(&text).map_err(|reason| reason.to_string()),
            Err(reason) if reason.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(reason) => Err(reason.to_string()),
        }
        .map_err(|reason| format!("Can't use {}: {reason}", file.display()))?;
        let highest = settings.highest_bitrate;
        Ok(highest.map(|megabits| u32::from(megabits.get()) * 1000))
    }
}

/// Until something shows how much the connection carries. Low, because the first picture is a large one.
const START: f64 = 5_000.0;
/// Even a connection that carries more has to be able to empty a queue.
const LOWEST: f64 = 100.0;
/// The original pixels of a still picture may take more than any video.
const HIGHEST_FOR_STILL: f64 = 1_000_000.0;
/// With this much, most work looks as good as it can.
pub const PLENTY: u32 = 15_000;
/// With this much, more data is cheaper than a better encoder.
pub const FAST: u32 = 50_000;

/// If this many in a row are later than this, in seconds, something waits. One alone may have lost a packet.
const SEVERAL: usize = 3;
const LATE: f64 = 0.02;
/// On an uneven way, one more has to be late for each of these seconds that they usually vary.
const VARIES: f64 = 0.002_5;
const MANY: usize = 9;
/// One alone is enough with this, if it was so large that it may be to blame.
const FAR_TOO_LATE: f64 = 0.15;
const LARGE: f64 = 8_000.0;
/// So many bytes show how fast a connection is, if they had to wait.
const ENOUGH: f64 = 4_000.0;
/// What comes in one piece doesn't show how fast it came.
const PACKET: f64 = 1_200.0;
/// After this much longer than usual, nothing more is sent until the client says something, in seconds.
const WAITING: f64 = 0.1;
/// Except for a small picture each time this long passes, in seconds, unless the connection is known to carry little.
/// If only the way got longer, people still see something, and it shows sooner.
const SPARSE: f64 = 0.1;
/// Only so many in a row, enough to recognize a longer way. Even small ones can be too much for a slow connection.
const A_FEW: usize = 3;
/// Such a picture gets this part of the usual.
const SMALL: f64 = 0.1;
/// If a picture is late, and the next ones took about as long as that one, in seconds, the way itself got longer. In a
/// queue, each waits longer than the one before, or a shorter time once it empties.
const AS_LONG: f64 = 0.005;
/// One alone shows that only if it took so much longer.
const FAR_LONGER: f64 = 0.05;
/// At first, nobody knows anything about the connection. So many can be on their way then, and one more for each
/// that has arrived.
const BLIND: usize = 5;

/// After a cut, a queue has to get shorter by this much before its length says anything, in seconds.
const SHORTER: f64 = 0.1;
/// If this part of what was thought arrives, it has to get less once more.
const FAR_LESS: f64 = 0.6;
/// Of what arrives while something waits, so that the queue gets shorter.
const LESS: f64 = 0.85;
/// The same if that hasn't helped. After this, it is clear whether the queue is its own or the way got longer.
const MUCH_LESS: f64 = 0.5;
/// If pictures need less than this part of the time that the limit gives them, it may carry more now. The first ones
/// still had to wait for what was sent before, so they don't need far less.
const QUICKER: f64 = 0.75;
/// How often it gets more, in seconds, and how much more: as long as nothing shows a limit, and close to it.
const STEP: f64 = 0.25;
const MORE: f64 = 1.3;
const LITTLE_MORE: f64 = 1.03;
/// From this part of the limit on, more could be too much.
const CLOSE: f64 = 0.9;
/// How long it stays close to the limit before it tries more, in seconds. Twice as long each time that was in vain.
const PATIENCE: f64 = 2.0;
const LONGEST_PATIENCE: f64 = 30.0;
/// After this long without much video, it may be another connection, in seconds.
const OLD: f64 = 3.0;

/// The shortest way of the last ten minutes counts, in so many parts of so many seconds.
const PART: f64 = 30.0;
const PARTS: usize = 20;

/// So many large pictures that came alone show how fast a connection is. All of them have to.
const SHOWN: usize = 5;

/// The shortest time that anything took lately, and how many bytes that had.
#[derive(Default)]
struct Least(VecDeque<(f64, f64, f64)>);

impl Least {
    fn add(&mut self, took: f64, bytes: f64, time: f64) {
        match self.0.back_mut() {
            Some((since, least, of)) if time - *since < PART => {
                if took < *least {
                    (*least, *of) = (took, bytes);
                }
            }
            _ => self.0.push_back((time, took, bytes)),
        }
        if self.0.len() > PARTS {
            self.0.pop_front();
        }
    }

    /// Without the time that the bytes themselves took, if it is known how many kilobits per second fit.
    fn get(&self, limit: Option<f64>) -> f64 {
        let own = |bytes: f64| limit.map_or(0.0, |limit| bytes / 125.0 / limit);
        let parts = self.0.iter().map(|(_, took, bytes)| took - own(*bytes));
        parts.fold(f64::MAX, f64::min)
    }
}

struct Sent {
    number: u64,
    at: f64,
    bytes: f64,
    /// Nothing else was on its way.
    alone: bool,
}

struct Arrived {
    sent: f64,
    bytes: f64,
    /// How long it was on its way, by two clocks that differ.
    way: f64,
    /// How much longer than usual that was.
    late: f64,
    /// It had to wait for the one before, so this is how fast the connection is, in kilobits per second.
    speed: Option<f64>,
    there: f64,
}

/// It got less video, because something was waiting.
struct Cut {
    /// It has to show by then.
    until: f64,
    /// Only one picture took long. If the next is much faster, the connection only stood still.
    by_one: bool,
    before: f64,
    since: f64,
    /// When the first picture after it was sent, how long that was on its way, and the bytes since then.
    first: Option<(f64, f64)>,
    bytes: f64,
    /// It got much less, to find out.
    is_deep: bool,
}

impl Cut {
    /// Takes the next picture that was there, and returns whether the queue should be shorter by now, and isn't. Then
    /// the way is longer than before, or others fill it.
    fn is_in_vain(&mut self, sent: f64, way: f64, bytes: f64, limit: f64, varies: f64) -> bool {
        let Some((first, longest)) = self.first else {
            self.first = Some((sent, way));
            return false;
        };
        self.bytes += bytes;
        let shorter = sent - first - self.bytes / 125.0 / limit;
        shorter > SHORTER + varies && longest - way < shorter / 4.0
    }
}

/// How much one connection carries. Everything is in seconds, bytes and kilobits per second.
pub struct Rate {
    start: Instant,
    /// What the video may have.
    target: f64,
    /// More than this is never needed.
    ideal: f64,
    /// Nor more than this for a short time.
    most: f64,
    /// How much arrived when something waited the last time.
    limit: Option<f64>,
    /// When it may try more than that.
    tries: f64,
    patience: f64,
    on_the_way: VecDeque<Sent>,
    /// How many pictures have arrived.
    confirmed: usize,
    lately: VecDeque<Arrived>,
    way: Least,
    /// The most that has arrived so far, over a few pictures. It carries at least that.
    fastest: Option<f64>,
    /// What one picture alone has shown: with the whole time there and back, it carries at least that.
    proven: f64,
    /// How long it takes until the client's word is here, also by two clocks.
    back: Least,
    /// How much longer than usual that took the last time.
    held_up: f64,
    /// By how much pictures come sooner than the one before, at most. What waits makes them only later.
    varies: f64,
    last_way: f64,
    /// The way of the last picture that took longer than the one before.
    peak: f64,
    /// The way of the first picture that was late after one that wasn't, and how many took as long since then.
    jump: Option<(f64, usize)>,
    /// When the last one was sent.
    last_sent: f64,
    /// The next one has to be small, because something may be waiting.
    is_careful: bool,
    /// How many of those were sent in a row.
    careful: usize,
    last_there: f64,
    /// So many in a row were there sooner than the limit allows.
    sooner: usize,
    faster: usize,
    cut: Option<Cut>,
    stepped: f64,
    /// What was sent since the last step.
    used: f64,
    last_used: f64,
    /// How fast the last large pictures were that came alone.
    speeds: VecDeque<f64>,
}

impl Rate {
    pub fn new(now: Instant) -> Self {
        Self {
            start: now,
            target: START,
            ideal: FULL_HD.ideal.into(),
            most: FULL_HD.most.into(),
            limit: None,
            tries: 0.0,
            patience: PATIENCE,
            on_the_way: VecDeque::new(),
            confirmed: 0,
            lately: VecDeque::new(),
            way: Least::default(),
            fastest: None,
            proven: 0.0,
            back: Least::default(),
            held_up: 0.0,
            varies: 0.0,
            last_way: f64::MAX,
            peak: 0.0,
            jump: None,
            last_sent: 0.0,
            is_careful: false,
            careful: 0,
            last_there: f64::MIN,
            sooner: 0,
            faster: 0,
            cut: None,
            stepped: 0.0,
            used: 0.0,
            last_used: 0.0,
            speeds: VecDeque::new(),
        }
    }

    fn time(&self, now: Instant) -> f64 {
        now.duration_since(self.start).as_secs_f64()
    }

    /// Before each picture. More than these is never needed.
    pub fn prepare(&mut self, limits: Limits, now: Instant) {
        self.is_careful = !self.is_on_time(now);
        (self.ideal, self.most) = (limits.ideal.into(), limits.most.into());
        self.target = self.target.min(self.ideal);
    }

    /// For video.
    pub fn kilobits_per_second(&self) -> u32 {
        self.target as u32
    }

    /// The same for the next picture, which has to be small if something may be waiting.
    pub fn for_next(&self) -> u32 {
        let part = if self.is_careful { SMALL } else { 1.0 };
        (self.target * part).max(LOWEST) as u32
    }

    /// For a short time. The less the connection carries, the closer it is to the usual: what doesn't fit would
    /// only wait.
    pub fn most(&self) -> u32 {
        if self.is_careful {
            return self.for_next();
        }
        let most = self.target * self.most / self.ideal;
        let fits = self.limit.map_or(most, |limit| limit.max(self.target));
        most.min(fits) as u32
    }

    /// For the original pixels of a still picture, which aren't video.
    pub fn for_still(&self) -> u32 {
        let shown = self.shown().unwrap_or(0.0);
        shown.clamp(self.target, HIGHEST_FOR_STILL) as u32
    }

    /// It carries at least this, even if little was sent so far. That is enough to choose how to encode, but one
    /// picture is no reason to send far more at once.
    pub fn carries_at_least(&self) -> u32 {
        let proven = if self.limit.is_none() {
            self.proven
        } else {
            0.0
        };
        self.for_still().max(proven.min(HIGHEST_FOR_STILL) as u32)
    }

    /// What all of the last large pictures have shown. None if there were too few, or if it can't carry that.
    fn shown(&self) -> Option<f64> {
        let has_shown = self.limit.is_none() && self.speeds.len() == SHOWN;
        has_shown.then(|| self.speeds.iter().copied().fold(f64::MAX, f64::min))
    }

    /// How long a picture takes there and back at best.
    pub fn round_trip(&self) -> Duration {
        Duration::from_secs_f64((self.way.get(self.fastest) + self.back.get(None)).clamp(0.0, 60.0))
    }

    /// Whether the connection has shown that it can't carry a picture as good as others get.
    pub fn is_low(&self) -> bool {
        self.is_below(self.ideal as u32)
    }

    /// Whether it is known to carry less than this.
    pub fn is_below(&self, kilobits_per_second: u32) -> bool {
        self.limit
            .is_some_and(|limit| limit < f64::from(kilobits_per_second))
    }

    /// How long this many bytes take on a connection that carries as much as it has shown.
    fn takes(&self, bytes: f64) -> f64 {
        bytes / 125.0 / self.limit.unwrap_or(self.target)
    }

    /// Whether the next picture can be sent.
    pub fn is_ready(&self, now: Instant) -> bool {
        let time = self.time(now);
        let has_passed = time - self.last_sent > SPARSE;
        let may_be_longer = self.limit.is_none() && self.confirmed > 0 && self.careful < A_FEW;
        self.is_on_time(now) || may_be_longer && has_passed
    }

    /// If the client says nothing for too long, all that is sent would only wait.
    fn is_on_time(&self, now: Instant) -> bool {
        if self.on_the_way.len() >= BLIND + self.confirmed {
            return false;
        }
        // More than this would wait in a router, and a full one throws it away.
        let bytes: f64 = self.on_the_way.iter().map(|sent| sent.bytes).sum();
        let round_trip = self.round_trip().as_secs_f64();
        if self.limit.is_some() && bytes > 0.0 && self.takes(bytes) > round_trip + WAITING {
            return false;
        }
        self.on_the_way.front().is_none_or(|oldest| {
            let usual = if self.confirmed > 0 {
                self.round_trip().as_secs_f64().min(1.0)
            } else {
                0.0
            };
            let own = self.takes(oldest.bytes).min(1.0);
            self.time(now) - oldest.at <= usual + self.held_up + own + WAITING.max(usual)
        })
    }

    pub fn sent(&mut self, number: u64, bytes: usize, now: Instant) {
        let sent = Sent {
            number,
            at: self.time(now),
            bytes: bytes as f64,
            alone: self.on_the_way.is_empty(),
        };
        self.used += sent.bytes;
        self.last_sent = sent.at;
        self.careful = if self.is_careful { self.careful + 1 } else { 0 };
        self.on_the_way.push_back(sent);
    }

    /// The client has all pictures up to this one, and decoded it after it had `waited` there. The last of it was
    /// `there` at this time by its own clock, unless it is too old to say that. Returns how many pictures that
    /// were, how many bytes they had, and how long the last one took.
    pub fn arrived(
        &mut self,
        number: u64,
        there: Option<Duration>,
        waited: Duration,
        now: Instant,
    ) -> (u32, usize, Duration) {
        let (mut pictures, mut bytes) = (0, 0.0);
        let mut last = None;
        while let Some(sent) = self.on_the_way.pop_front_if(|sent| sent.number <= number) {
            pictures += 1;
            bytes += sent.bytes;
            last = Some(sent);
        }
        self.confirmed += pictures as usize;
        let Some(sent) = last else {
            return (0, 0, Duration::ZERO);
        };
        let time = self.time(now);
        let took = time - sent.at;
        let waited = waited.as_secs_f64().min(took);
        // Without its word, the way back counts as well.
        let there = there.map_or(time - waited, |there| there.as_secs_f64());
        self.notice(&sent, there, time - waited - there, time);
        (pictures, bytes as usize, Duration::from_secs_f64(took))
    }

    /// One that carries so many kilobits per second.
    #[cfg(test)]
    pub fn with(kilobits_per_second: u32) -> Self {
        let mut rate = Self::new(Instant::now());
        rate.target = kilobits_per_second.into();
        rate
    }

    /// One picture that took so many milliseconds there and back, and arrived at this time.
    #[cfg(test)]
    pub fn show(&mut self, bytes: usize, milliseconds: u64, now: Instant) {
        self.start = self.start.min(now - Duration::from_secs(1));
        let number = self.used as u64 + 1;
        self.sent(number, bytes, now - Duration::from_millis(milliseconds));
        self.arrived(number, None, Duration::ZERO, now);
    }

    fn notice(&mut self, sent: &Sent, there: f64, back: f64, time: f64) {
        let way = there - sent.at;
        self.back.add(back, 0.0, time);
        self.held_up = back - self.back.get(None);
        // The clocks differ, but not for both ways together. Without this, a connection that had little to do so far
        // would seem slow, and everything on it late.
        let proven = sent.bytes / 125.0 / (way + back).max(0.000_1);
        self.proven = self.proven.max(proven);
        self.fastest = Some(self.fastest.unwrap_or(0.0).max(proven));

        // Its own data takes time as well, and that is no queue.
        let own = self.takes(sent.bytes);
        // If several in a row need less time of their own than they did, it carries more now. Until that is clear, how
        // long the way itself is can't be calculated from them.
        let itself = way - self.way.get(self.fastest);
        let is_faster =
            self.limit.is_some() && own > 0.004 && itself > 0.0 && itself < own * QUICKER;
        self.faster = if is_faster { self.faster + 1 } else { 0 };
        if self.faster == SEVERAL {
            let speed = sent.bytes / 125.0 / itself.max(0.001);
            self.fastest = Some(self.fastest.unwrap_or(0.0).max(speed));
        }
        if !is_faster || self.faster >= SEVERAL {
            self.way.add(way, sent.bytes, time);
        }
        self.look_for_longer_way(sent, way, own, time);
        let longer = way - self.way.get(self.fastest);
        let is_sooner = self.limit.is_some() && own > 0.004 && longer < own / 2.0;
        self.sooner = if is_sooner { self.sooner + 1 } else { 0 };
        // Pictures arrive in order, so after a late one, each of the next ones is only a bit less late. All of that
        // together shows how uneven the way is, unless it was a queue that got shorter.
        self.peak = if way > self.last_way || self.cut.is_some() {
            way
        } else {
            self.peak
        };
        let sooner = (self.peak - way).clamp(0.0, 0.1) - own;
        self.varies = (self.varies * 0.98).max(sooner);

        let has_waited = sent.at + self.way.get(self.fastest) < self.last_there;
        let apart = (there - self.last_there).max(0.000_1);
        let arrived = Arrived {
            sent: sent.at,
            bytes: sent.bytes,
            way,
            late: longer - own,
            speed: (has_waited && sent.bytes > PACKET).then_some(sent.bytes / 125.0 / apart),
            there,
        };
        if sent.alone && sent.bytes > LARGE {
            self.speeds
                .push_back(sent.bytes / 125.0 / longer.max(0.000_1));
            if self.speeds.len() > SHOWN {
                self.speeds.pop_front();
            }
        }
        let is_to_blame = !has_waited && arrived.late > FAR_TOO_LATE && sent.bytes > LARGE;
        (self.last_way, self.last_there) = (way, there);
        self.lately.push_back(arrived);
        while self.lately.len() > MANY
            && (self.lately.front()).is_some_and(|first| there - first.there > 0.3)
        {
            self.lately.pop_front();
        }
        if let Some(first) = self.lately.front().filter(|_| self.lately.len() >= MANY) {
            let bytes: f64 = self
                .lately
                .iter()
                .skip(1)
                .map(|picture| picture.bytes)
                .sum();
            let speed = bytes / 125.0 / (there - first.there).max(0.000_1);
            self.fastest = Some(self.fastest.unwrap_or(0.0).max(speed));
        }
        self.judge(is_to_blame.then_some(sent.bytes / 125.0 / longer), time);
    }

    /// Notices when the way itself is far longer than before.
    fn look_for_longer_way(&mut self, sent: &Sent, way: f64, own: f64, time: f64) {
        self.jump = match self.jump {
            _ if way - self.last_way > LATE && self.jump.is_none() => Some((way, 0)),
            Some((least, count)) if (way - least).abs() < AS_LONG => Some((least, count + 1)),
            // A large one takes longer by itself, and that says nothing about the others.
            Some(jump) if way > jump.0 && sent.bytes > LARGE => Some(jump),
            _ => None,
        };
        let is_longer = self.jump.is_some_and(|(_, count)| count + 1 == SEVERAL);
        // If nothing else was on its way, it had nothing to wait for. How long a large one takes by itself is only
        // known with a limit.
        let is_known = self.limit.is_some() || sent.bytes <= LARGE;
        let later = way - own - self.way.get(self.fastest);
        if is_longer || sent.alone && is_known && later > FAR_LONGER {
            self.way = Least::default();
            self.way.add(way, sent.bytes, time);
            self.jump = None;
        }
    }

    /// How fast pictures arrive that had to wait for each other. Most of their bytes show it: after a moment
    /// without anything, only the first one took long, and small ones come in one piece.
    fn carries(&self) -> Option<f64> {
        let waited = self.lately.iter();
        let mut waited: Vec<(f64, f64)> = waited
            .filter_map(|picture| Some((picture.speed?, picture.bytes)))
            .collect();
        waited.sort_by(|one, other| one.0.total_cmp(&other.0));
        let all: f64 = waited.iter().map(|(_, bytes)| bytes).sum();
        if waited.len() < SEVERAL || all < ENOUGH {
            return None;
        }
        let mut until = 0.0;
        let half = waited.iter().find(|(_, bytes)| {
            until += bytes;
            until > all / 2.0
        });
        half.map(|(speed, _)| *speed)
    }

    fn judge(&mut self, shown: Option<f64>, time: f64) {
        let count = (SEVERAL + (self.varies / VARIES) as usize).min(MANY);
        let last = || self.lately.iter().rev().take(count);
        let late = last().map(|picture| picture.late).fold(f64::MAX, f64::min);
        let is_late = last().count() == count && late > LATE + self.varies;
        if self.sooner >= SEVERAL {
            (self.limit, self.patience, self.sooner) = (None, PATIENCE, 0);
        }
        if self.cut.is_some() {
            self.judge_cut(is_late, late, time);
            (self.stepped, self.used) = (time, 0.0);
            return;
        }
        if let Some(carries) = shown.or_else(|| self.carries().filter(|_| is_late)) {
            if carries < self.target * 1.5 {
                self.get_less(carries, late, time);
            }
            return;
        }
        if time - self.stepped < STEP || is_late {
            return;
        }
        // If little was sent, that proves little.
        let is_used = self.used / 125.0 / (time - self.stepped) > self.target * 0.7;
        (self.stepped, self.used) = (time, 0.0);
        if is_used {
            self.get_more(time);
        }
    }

    /// Looks whether getting less has helped.
    fn judge_cut(&mut self, is_late: bool, late: f64, time: f64) {
        let carries = self.carries();
        let (Some(cut), Some(last), Some(limit)) =
            (self.cut.as_mut(), self.lately.back(), self.limit)
        else {
            self.cut = None;
            return;
        };
        let speed = last.speed.filter(|_| last.bytes >= ENOUGH);
        let is_faster = speed.is_some_and(|speed| speed > limit * 1.5);
        let (before, by_one, is_over) = (cut.before, cut.by_one, time > cut.until);
        let is_in_vain = last.sent > cut.since
            && cut.is_in_vain(last.sent, last.way, last.bytes, limit, self.varies);
        if by_one && is_faster || carries.is_some_and(|carries| carries > before * 1.3) {
            // Nothing got through for a moment, and then all of it came at once.
            (self.cut, self.limit, self.target) = (None, None, before);
        } else if last.late < LATE {
            self.cut = None;
        } else if let Some(carries) =
            carries.filter(|carries| is_late && *carries < limit * FAR_LESS)
        {
            self.get_less(carries, late, time);
        } else if is_in_vain {
            (self.way, self.fastest) = (Least::default(), self.limit);
            for picture in self.lately.iter().rev().take(SEVERAL) {
                self.way.add(picture.way, picture.bytes, time);
            }
            (self.cut, self.limit, self.target) = (None, None, before);
        } else if is_over && is_late && !cut.is_deep {
            (cut.is_deep, cut.since, cut.until) = (true, time, time + 1.0);
            (cut.first, cut.bytes) = (None, 0.0);
            self.target = (limit * MUCH_LESS).clamp(LOWEST, self.ideal);
        } else if is_over {
            self.cut = None;
        }
    }

    fn get_less(&mut self, carries: f64, late: f64, time: f64) {
        let is_same = (self.limit).is_some_and(|limit| (carries / limit - 1.0).abs() < 0.2);
        self.patience = if is_same {
            (self.patience * 2.0).min(LONGEST_PATIENCE)
        } else {
            PATIENCE
        };
        self.limit = Some(carries);
        // What it carried before says nothing any more.
        self.proven = 0.0;
        self.speeds.clear();
        self.fastest = self.fastest.map(|fastest| fastest.min(carries));
        self.tries = time + self.patience;
        // The queue has to get empty first.
        let until = time + self.held_up + 0.5 + late.clamp(0.0, 1.0) / (1.0 - LESS);
        self.cut = Some(Cut {
            until,
            by_one: late < LATE,
            before: self.cut.as_ref().map_or(self.target, |cut| cut.before),
            first: None,
            bytes: 0.0,
            since: time,
            is_deep: false,
        });
        self.target = (carries * LESS).clamp(LOWEST, self.ideal);
    }

    fn get_more(&mut self, time: f64) {
        if time - self.last_used > OLD {
            (self.limit, self.patience) = (None, PATIENCE);
        }
        self.last_used = time;
        let more = self.target * MORE;
        let target = match self.limit {
            Some(limit) if self.target > limit * 1.1 => {
                // It carries more than it did then.
                (self.limit, self.patience) = (None, PATIENCE);
                more
            }
            Some(limit) if self.target >= limit * CLOSE => {
                if time > self.tries {
                    self.target * LITTLE_MORE
                } else {
                    self.target
                }
            }
            Some(limit) => more.min(limit * CLOSE),
            None => more,
        };
        self.target = target.clamp(LOWEST, self.ideal);
    }
}

/// How coarse a picture counts as, from 0 to 51, if nobody knows, and how coarse one can be.
const COARSE: f64 = 40.0;
const COARSEST: f64 = 51.0;
/// What the encoder's settings are made for.
const USUAL: f64 = 60.0;
/// What a video doesn't use, it can use for the next so many pictures.
const SAVED: f64 = 3.0;
/// After this long without a picture, the next one isn't part of a video, in seconds.
const STILL: f64 = 0.15;
/// How long one large picture may keep a connection busy. It is the most that anything else has to wait.
const BUSY: f64 = 0.1;

/// Divides what a connection carries between more pictures and better ones.
pub struct Share {
    start: Instant,
    /// What one of the usual pictures takes at the worst quality, in bytes.
    least: f64,
    /// What may still be sent, in bytes.
    saved: f64,
    updated: f64,
    last: f64,
    /// When the last picture was sent.
    shown: f64,
    /// When the next picture of a video may be sent.
    next: f64,
}

impl Share {
    /// After this long, something more can be sent of a still picture.
    pub const PAUSE: Duration = Duration::from_millis(100);

    pub fn new(now: Instant) -> Self {
        Self {
            start: now,
            least: 0.0,
            saved: f64::MAX,
            updated: 0.0,
            last: f64::MIN,
            shown: 0.0,
            next: 0.0,
        }
    }

    fn refill(&mut self, bytes_per_second: f64, most: f64, now: Instant) -> f64 {
        let time = now.duration_since(self.start).as_secs_f64();
        self.saved = (self.saved + bytes_per_second * (time - self.updated)).min(most);
        self.updated = time;
        time
    }

    /// How many pictures per second fit with so many bytes for each of the usual ones. Leaving some out doesn't make
    /// the others better: more has moved until the next one, which takes more. So that is only for what doesn't fit
    /// even at the worst quality.
    fn pictures_per_second(&self, share: f64) -> f64 {
        USUAL / (self.least / share).max(1.0)
    }

    /// How many bytes the next picture may have. None if there should be none now. The first one after a while
    /// isn't video, and gets as much as a still one.
    pub fn next(
        &mut self,
        for_video: u32,
        most: u32,
        for_still: u32,
        now: Instant,
    ) -> Option<usize> {
        let time = now.duration_since(self.start).as_secs_f64();
        if time - self.last > STILL {
            let bytes_per_second = f64::from(for_still) * 125.0;
            self.refill(bytes_per_second, bytes_per_second * BUSY, now);
            return Some(self.saved.max(bytes_per_second / USUAL / 2.0) as usize);
        }
        // Half a picture of a screen with 60 per second.
        if time < self.next - 0.5 / USUAL {
            self.last = time;
            return None;
        }
        let bytes_per_second = f64::from(for_video) * 125.0;
        let usual = bytes_per_second / USUAL;
        let share = bytes_per_second / self.pictures_per_second(usual);
        self.refill(bytes_per_second, share * SAVED, now);
        // Smaller ones come first, but if even those are too large, the next one has to wait.
        if self.saved < -share.min(bytes_per_second * BUSY) {
            self.last = time;
            return None;
        }
        let most = share * f64::from(most) / f64::from(for_video).max(1.0);
        Some(self.saved.clamp(share / 2.0, most) as usize)
    }

    /// Something moved, but nobody could get a picture of it. The next one is still part of a video, and a large one
    /// would only hold up the others again.
    pub fn missed(&mut self, now: Instant) {
        let time = now.duration_since(self.start).as_secs_f64();
        if time - self.last <= STILL {
            self.last = time;
        }
    }

    /// Notes what was sent of a video with this rate, and how coarse it is, from 0 to 51. None if nobody knows.
    pub fn sent(&mut self, bytes: usize, quantizer: Option<u8>, for_video: u32, now: Instant) {
        let (time, bytes) = (now.duration_since(self.start).as_secs_f64(), bytes as f64);
        let quantizer = quantizer.map_or(COARSE, f64::from);
        // Without those in between, more has moved since the last one, and it takes more. That mustn't look like a
        // reason to leave out even more.
        let pictures = if time - self.last > STILL {
            1.0
        } else {
            ((time - self.shown) * USUAL).max(1.0)
        };
        let least = bytes / pictures / 2_f64.powf((COARSEST - quantizer) / 6.0);
        self.least += (least - self.least) * 0.2;
        self.saved -= bytes;
        (self.last, self.shown) = (time, time);
        let share = f64::from(for_video) * 125.0 / USUAL;
        let pictures = self.pictures_per_second(share);
        // Some screens show more than the usual ones.
        self.next = if pictures < USUAL {
            self.next.max(time - 0.5 / USUAL) + 1.0 / pictures
        } else {
            time
        };
    }

    /// Whether the last pictures were so large that what isn't urgent has to wait.
    pub fn is_spent(&mut self, for_still: u32, now: Instant) -> bool {
        self.for_still(for_still, now);
        self.saved <= 0.0
    }

    /// How many bytes may be sent now of a still picture.
    pub fn for_still(&mut self, for_still: u32, now: Instant) -> usize {
        let bytes_per_second = f64::from(for_still) * 125.0;
        self.refill(bytes_per_second, bytes_per_second * BUSY, now);
        self.saved.max(bytes_per_second / USUAL / 2.0) as usize
    }

    /// Notes what was sent of a still picture.
    pub fn sent_still(&mut self, bytes: usize) {
        self.saved -= bytes as f64;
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

#[cfg(test)]
mod cases;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_faster_connection_has_shown_doesnt_count_once_it_got_slow() {
        let start = Instant::now();
        let at = |seconds: f64| start + Duration::from_secs_f64(seconds);
        let mut rate = Rate::new(start);
        for i in 0..20 {
            rate.show(60_000, 2, at(f64::from(i) / 10.0));
        }
        assert!(rate.carries_at_least() > FAST);
        rate.get_less(1_000.0, 0.1, 2.0);
        // Later it tries more than that.
        rate.limit = None;
        assert!(rate.carries_at_least() < FAST / 2);
    }

    #[test]
    fn typing_on_a_fast_connection_doesnt_make_it_look_slow() {
        let start = Instant::now();
        let mut rate = Rate::new(start);
        let mut show = |number: u64, bytes| {
            let at = start + Duration::from_millis(number * 100);
            rate.sent(number, bytes, at);
            // The client's clock is an hour ahead.
            let there = at + Duration::from_millis(1);
            let by_its_clock = there.duration_since(start) + Duration::from_secs(3600);
            let waited = Duration::from_millis(3);
            rate.arrived(
                number,
                Some(by_its_clock),
                waited,
                there + waited + Duration::from_millis(1),
            );
        };
        show(0, 6_800);
        (1..50).for_each(|number| show(number, 500));
        show(50, 24_000);
        (51..90).for_each(|number| show(number, 500));
        assert!(
            rate.carries_at_least() > FAST,
            "{}",
            rate.carries_at_least()
        );
        // But that is no reason to send more at once.
        assert!(rate.for_still() < 2 * START as u32);
        assert!(!rate.is_low());
        let longer = rate.lately.iter().map(|picture| picture.late);
        assert!(longer.fold(0.0, f64::max) < 0.003);
    }

    #[test]
    fn people_choose_their_video_up_to_what_the_administrator_allows() {
        let with = |ideal, most, allowed| {
            let limits = FULL_HD.with(VideoRate { ideal, most }, allowed);
            (limits.ideal, limits.most)
        };
        assert_eq!(with(0, 0, None), (10_000, 14_000));
        assert_eq!(with(6_000, 0, None), (6_000, 14_000));
        assert_eq!(with(20_000, 0, None), (20_000, 20_000));
        assert_eq!(with(0, 8_000, None), (8_000, 8_000));
        assert_eq!(with(20_000, 35_000, Some(12_000)), (12_000, 12_000));
        assert_eq!(with(0, 0, Some(5_000)), (5_000, 5_000));
        // Anyone can send anything.
        assert_eq!(with(1, 1, None), (100, 100));
        assert_eq!(with(u32::MAX, 1, None), (100, 100));
    }

    #[test]
    fn larger_screens_get_more() {
        let of = |size: &str| {
            let Limits { ideal, most } = Limits::of(size.parse().unwrap());
            (ideal, most)
        };
        assert_eq!(of("1280x720"), (10_000, 14_000));
        assert_eq!(of("1920x1080"), (10_000, 14_000));
        assert_eq!(of("3840x2160"), (15_000, 35_000));
        assert_eq!(of("7680x4320"), (15_000, 35_000));
        let (ideal, most) = of("2560x1440");
        assert!((11_000..12_000).contains(&ideal) && (18_000..20_000).contains(&most));
    }

    /// While a client starts, it is slow itself.
    #[test]
    fn small_pictures_that_come_late_dont_make_a_connection_slow() {
        let start = Instant::now();
        let mut rate = Rate::new(start);
        let mut there = Duration::ZERO;
        for number in 1..=40 {
            let sent = Duration::from_millis(number * 40);
            rate.sent(number, 600, start + sent);
            // From the sixth on, they come later and later, and then they catch up.
            let late = Duration::from_millis(number.saturating_sub(5).min(10) * 15);
            let late = if number > 20 { Duration::ZERO } else { late };
            there = (sent + Duration::from_millis(20) + late).max(there + Duration::from_millis(1));
            rate.arrived(number, Some(there), Duration::ZERO, start + there);
        }
        assert!(
            rate.kilobits_per_second() >= START as u32,
            "{}",
            rate.kilobits_per_second()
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
    fn leaving_out_pictures_is_no_reason_to_leave_out_more() {
        let start = Instant::now();
        let mut share = Share::new(start);
        let (mut without, mut shown) = (0.0, 0);
        for frame in 0..600_u32 {
            let now = start + Duration::from_secs_f64(f64::from(frame) / 60.0);
            // The connection was slower at first.
            let rate = if frame < 300 { 1_000 } else { 5_000 };
            without += 1.0;
            let Some(largest) = share.next(rate, rate, rate, now) else {
                continue;
            };
            // Text that scrolls: the more has moved since the last picture, the more this one takes.
            let least = 5_000.0 * without;
            let finer = (6.0 * (largest as f64 / least).log2()).clamp(0.0, 51.0);
            let bytes = least * 2_f64.powf(finer / 6.0);
            share.sent(bytes as usize, Some((51.0 - finer) as u8), rate, now);
            without = 0.0;
            shown += u32::from(frame >= 480);
        }
        // It was half as many when this was still a reason.
        assert!(shown > 85, "{shown} of 120");
    }
}
