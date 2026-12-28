//! Plays a recording on its own thread: gets its pieces from the desktop, and tells what is in them
//! at its time. The browser has the same in `player.ts`.

use crate::exact::SIDE;
use crate::session::{Decoders, Frame, Remote};
use crate::sound::{Lane, Speakers};
use egui::{Color32, ColorImage};
use fae_protocol::{Person, Received, RecordingsTold, RecordingsWanted, Shown, ToClient, ToServer};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// How many pieces it keeps. Someone who looks for something goes back and forth.
const KEPT: usize = 6;

/// How often the window hears where it is.
const NEWS: Duration = Duration::from_millis(200);

/// How often to look how far a recording is that still goes on.
const LOOK: Duration = Duration::from_secs(2);

/// No monitor shows pictures much faster than this.
const FRAME: Duration = Duration::from_millis(12);

/// The clock doesn't run away from pictures that take longer to decode, in milliseconds.
const LATE: f64 = 250.0;

/// How often to ask which apps were in front since the last time.
const LOOK_AT_APPS: Duration = Duration::from_secs(10);

/// How wide a small picture is, and how long to look for it.
const SMALL: usize = 464;
const PATIENCE: Duration = Duration::from_millis(1500);

const LONG: Duration = Duration::from_secs(3600);

enum Order {
    /// Something about recordings, as `ToClient::Recordings` says it.
    Told(Received),
    /// A moment before the end if it is negative.
    Seek(i64),
    /// Only the last one that was asked for matters.
    Peek(u32),
    Play(Play),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Play {
    pub is_on: bool,
    pub speed: f32,
    pub is_heard: bool,
}

/// Where someone is in a recording. All times are in milliseconds since it started.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Watched {
    /// What was before is forgotten.
    pub start: u32,
    pub at: u32,
    pub end: u32,
    pub is_playing: bool,
    /// It still goes on.
    pub is_on: bool,
}

pub enum News {
    Now(Watched),
    Frame(Frame),
    /// A small picture of this time.
    Peek(u32, ColorImage),
    /// What follows starts from nothing.
    Over,
    Shown(Shown),
    People(Vec<Person<'static>>),
}

/// It stops when this is dropped.
pub struct Player(Sender<Order>);

impl Player {
    pub fn start(
        recording: String,
        remote: Remote,
        sound: Speakers,
        tell: impl Fn(News) + Send + 'static,
    ) -> Self {
        let (orders, wanted) = channel();
        std::thread::spawn(move || {
            Reel::new(recording, remote, sound, Box::new(tell)).run(&wanted);
        });
        Self(orders)
    }

    // It only ends together with this, so these can't fail.

    pub fn hear(&self, message: Received) {
        let _ = self.0.send(Order::Told(message));
    }

    pub fn seek(&self, at: i64) {
        let _ = self.0.send(Order::Seek(at));
    }

    pub fn peek(&self, at: u32) {
        let _ = self.0.send(Order::Peek(at));
    }

    pub fn play(&self, play: Play) {
        let _ = self.0.send(Order::Play(play));
    }
}

/// One message, and when it came in milliseconds since the recording started.
struct Taped {
    at: u32,
    message: Received,
}

/// The protocol says what this is.
fn read(mut data: &[u8]) -> Vec<Taped> {
    let mut all = Vec::new();
    while let Some((head, rest)) = data.split_first_chunk::<8>() {
        let [at, length] = [0, 4].map(|from| {
            u32::from_le_bytes([head[from], head[from + 1], head[from + 2], head[from + 3]])
        });
        let Some((bytes, rest)) = rest.split_at_checked(length as usize) else {
            break;
        };
        if let Some(message) = Received::read(bytes) {
            all.push(Taped { at, message });
        }
        data = rest;
    }
    all
}

/// On its way to a small picture, while the large one goes on.
struct Peek {
    at: u32,
    since: Instant,
    messages: Option<Rc<Vec<Taped>>>,
    next: usize,
    decoders: Decoders,
    frame: Option<Frame>,
}

/// Makes a small picture of a large one.
fn shrink(frame: &Frame) -> Option<ColorImage> {
    let size = [frame.width, frame.height].map(|side| side as usize);
    let across = SMALL.min(size[0]).max(1);
    let down = (across * size[1] / size[0].max(1)).max(1);
    let shift = usize::from(!frame.has_full_color());
    let mut joiner = frame.join()?;
    let (planes, strides) = joiner.rows(0..size[1]);
    let pixel = |x: usize, y: usize| -> [f32; 3] {
        if let Some(Some(row)) = frame.exact.get(y / SIDE) {
            let from = ((y % SIDE) * size[0] + x) * 4;
            if let Some(&[red, green, blue, 255]) = row.get(from..from + 4) {
                return [red, green, blue].map(f32::from);
            }
        }
        let value = |plane: usize, shift: usize| {
            let place = (y >> shift) * strides[plane] + (x >> shift);
            f32::from(planes[plane].get(place).copied().unwrap_or(128))
        };
        // From BT.709 with limited range.
        let light = (value(0, 0) - 16.0) * 255.0 / 219.0;
        let [blue, red] = [1, 2].map(|plane| (value(plane, shift) - 128.0) * 255.0 / 224.0);
        [
            light + 1.5748 * red,
            light - 0.1873 * blue - 0.4681 * red,
            light + 1.8556 * blue,
        ]
    };
    // Some pixels of each part are enough.
    const POINTS: usize = 3;
    let pixels = (0..across * down).map(|index| {
        let (x, y) = (index % across, index / across);
        let mut sum = [0.0; 3];
        for point in 0..POINTS * POINTS {
            let part = |place: usize, step: usize, size: usize, count: usize| {
                (place * POINTS + step) * size / (count * POINTS)
            };
            let x = part(x, point % POINTS, size[0], across);
            let y = part(y, point / POINTS, size[1], down);
            for (sum, color) in sum.iter_mut().zip(pixel(x, y)) {
                *sum += color;
            }
        }
        let [red, green, blue] = sum.map(|sum| (sum / (POINTS * POINTS) as f32) as u8);
        Color32::from_rgb(red, green, blue)
    });
    Some(ColorImage::new([across, down], pixels.collect()))
}

/// Sounds get new numbers, because the numbers of those that play must go up.
#[derive(Default)]
struct Numbers {
    last: u64,
    /// How much more they are. None after a jump.
    more: Option<u64>,
}

impl Numbers {
    fn next(&mut self, number: u64) -> u64 {
        let after = self.last + 100;
        let more = *self.more.get_or_insert(after.wrapping_sub(number));
        self.last = number.wrapping_add(more);
        self.last
    }
}

struct Reel {
    recording: String,
    remote: Remote,
    sound: Speakers,
    tell: Box<dyn Fn(News)>,
    /// The number of each, and when it starts.
    pieces: Vec<(u32, u32)>,
    loaded: VecDeque<(u32, Rc<Vec<Taped>>)>,
    /// What has come of those on their way.
    loading: HashMap<u32, Vec<u8>>,
    /// The number of the piece that shows, the next message in it, and the time of the last one.
    piece: Option<u32>,
    next: usize,
    reached: u32,
    end: u32,
    is_on: bool,
    play: Play,
    /// Where it is, and since when.
    at: f64,
    since: Instant,
    /// Time stands still until something has arrived.
    is_waiting: bool,
    /// Where the person wants to be.
    wanted: Option<i64>,
    decoders: Decoders,
    /// The newest one that the window doesn't have.
    frame: Option<Frame>,
    sent_frame: Instant,
    /// Of the desktop, and of a call in it.
    sounds: [Numbers; 2],
    peek: Option<Peek>,
    /// The first piece whose apps can still be new.
    known: u32,
}

impl Reel {
    fn new(recording: String, remote: Remote, sound: Speakers, tell: Box<dyn Fn(News)>) -> Self {
        Self {
            recording,
            remote,
            sound,
            tell,
            pieces: Vec::new(),
            loaded: VecDeque::new(),
            loading: HashMap::new(),
            piece: None,
            next: 0,
            reached: 0,
            end: 0,
            is_on: false,
            play: Play {
                is_on: false,
                speed: 1.0,
                is_heard: false,
            },
            at: 0.0,
            since: Instant::now(),
            is_waiting: false,
            wanted: None,
            decoders: Decoders::new(Arc::default()),
            frame: None,
            sent_frame: Instant::now(),
            sounds: Default::default(),
            peek: None,
            known: 0,
        }
    }

    fn run(&mut self, orders: &Receiver<Order>) {
        self.open();
        let mut look_at = Instant::now() + LOOK;
        let mut say_at = Instant::now();
        let mut apps_at = Instant::now() + LOOK_AT_APPS;
        loop {
            let mut wait = self.step();
            if wait > Duration::ZERO && self.look() {
                wait = Duration::ZERO;
            }
            let now = Instant::now();
            if wait > Duration::ZERO || now - self.sent_frame >= FRAME && self.wanted.is_none() {
                self.send_frame();
            }
            if self.is_on {
                if look_at <= now {
                    look_at = now + LOOK;
                    self.open();
                }
                if apps_at <= now {
                    apps_at = now + LOOK_AT_APPS;
                    self.ask_for_apps();
                }
                wait = wait.min(look_at.min(apps_at) - now);
            }
            if self.play.is_on {
                if say_at <= now {
                    say_at = now + NEWS;
                    self.say();
                }
                wait = wait.min(say_at - now);
            }
            match orders.recv_timeout(wait) {
                Ok(order) => self.follow(order),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn ask(&self, what: RecordingsWanted) {
        self.remote.send(ToServer::Recordings(what));
    }

    fn open(&self) {
        self.ask(RecordingsWanted::Open(&self.recording));
    }

    fn follow(&mut self, order: Order) {
        match order {
            Order::Told(message) => {
                if let Ok(Some(ToClient::Recordings(told))) = message.to_client() {
                    self.hear(told);
                }
            }
            Order::Seek(at) => {
                self.wanted = Some(at);
                self.say();
            }
            Order::Peek(at) => {
                let later = self.pieces.partition_point(|(_, start)| *start <= at);
                let is_same = self.peek.as_ref().is_some_and(|peek| {
                    // It can go on from where it is.
                    let start = later.checked_sub(1).map(|index| self.pieces[index].1);
                    peek.at <= at && start.is_some_and(|start| start <= peek.at)
                });
                match &mut self.peek {
                    Some(peek) if is_same => (peek.at, peek.since) = (at, Instant::now()),
                    _ => {
                        self.peek = Some(Peek {
                            at,
                            since: Instant::now(),
                            messages: None,
                            next: 0,
                            decoders: Decoders::new(Arc::default()),
                            frame: None,
                        });
                    }
                }
            }
            Order::Play(play) => {
                self.go_to(self.now());
                for numbers in &mut self.sounds {
                    numbers.more = None;
                }
                if play.is_on && !self.play.is_on && !self.is_on && self.at >= self.end.into() {
                    self.wanted.get_or_insert(0);
                }
                self.play = play;
                self.say();
            }
        }
    }

    fn hear(&mut self, told: RecordingsTold) {
        match told {
            RecordingsTold::Opened { recording, pieces } if recording.id == self.recording => {
                if self.is_on
                    && let Some(&(last, _)) = self.pieces.last()
                {
                    // It was not complete.
                    self.loaded.retain(|(number, _)| *number != last);
                }
                let is_first = self.pieces.is_empty();
                self.pieces = pieces;
                if is_first {
                    self.ask_for_apps();
                }
                self.end = recording.milliseconds;
                self.is_on = recording.is_on;
                self.say();
            }
            RecordingsTold::Piece {
                recording,
                number,
                is_last,
                data,
            } if recording == self.recording => {
                let Some(all) = self.loading.get_mut(&number) else {
                    return;
                };
                all.extend_from_slice(data);
                if is_last {
                    let piece = read(all).into();
                    self.loading.remove(&number);
                    self.loaded.retain(|(other, _)| *other != number);
                    self.loaded.push_back((number, piece));
                    if self.loaded.len() > KEPT {
                        self.loaded.pop_front();
                    }
                }
            }
            _ => {}
        }
    }

    fn now(&self) -> f64 {
        if !self.play.is_on || self.is_waiting {
            return self.at;
        }
        let since = self.since.elapsed().as_secs_f64() * 1000.0;
        (self.at + since * f64::from(self.play.speed)).min(f64::from(self.end).max(self.at))
    }

    fn go_to(&mut self, at: f64) {
        self.at = at;
        self.since = Instant::now();
    }

    /// Only the last piece can have more by now.
    fn ask_for_apps(&mut self) {
        self.ask(RecordingsWanted::Apps {
            recording: &self.recording,
            since: self.known,
        });
        self.known = self.pieces.last().map_or(0, |(number, _)| *number);
    }

    fn start(&self) -> u32 {
        self.pieces.first().map_or(0, |(_, start)| *start)
    }

    /// Where the person wants to be, in what there is.
    fn target(&self) -> Option<u32> {
        let wanted = self.wanted?;
        let from_start = if wanted < 0 {
            i64::from(self.end) + wanted
        } else {
            wanted
        };
        let end = i64::from(self.end).max(self.start().into());
        Some(from_start.clamp(self.start().into(), end) as u32)
    }

    fn say(&self) {
        if self.pieces.is_empty() {
            return;
        }
        (self.tell)(News::Now(Watched {
            start: self.start(),
            at: self.target().unwrap_or_else(|| self.now() as u32),
            end: self.end,
            is_playing: self.play.is_on,
            is_on: self.is_on,
        }));
    }

    fn send_frame(&mut self) {
        if let Some(frame) = self.frame.take() {
            self.sent_frame = Instant::now();
            (self.tell)(News::Frame(frame));
        }
    }

    /// Asks for this piece if it isn't there. Meanwhile time stands still.
    fn load(&mut self, number: u32) -> Option<Rc<Vec<Taped>>> {
        let piece = self.loaded.iter().find(|(other, _)| *other == number);
        if let Some((_, piece)) = piece {
            return Some(Rc::clone(piece));
        }
        self.loading.entry(number).or_insert_with(|| {
            self.remote
                .send(ToServer::Recordings(RecordingsWanted::Piece {
                    recording: &self.recording,
                    number,
                }));
            Vec::new()
        });
        None
    }

    fn wait_for(&mut self, is_waiting: bool) {
        self.go_to(self.now());
        self.is_waiting = is_waiting;
    }

    /// Does the next small thing. Returns how long nothing else is to do.
    fn step(&mut self) -> Duration {
        if self.pieces.is_empty() {
            return LONG;
        }
        if let Some(target) = self.target() {
            return self.jump(target);
        }
        if !self.play.is_on {
            return LONG;
        }
        let index = self.piece.and_then(|piece| {
            let mut numbers = self.pieces.iter().map(|(number, _)| *number);
            numbers.position(|number| number == piece)
        });
        let Some(index) = index else {
            // It has forgotten that one, or shows nothing yet.
            self.wanted = Some(self.at as i64);
            return Duration::ZERO;
        };
        let following = self.pieces.get(index + 1).map(|(number, _)| *number);
        let Some(messages) = self.load(self.pieces[index].0) else {
            self.wait_for(true);
            return LONG;
        };
        if self.is_waiting {
            self.wait_for(false);
        }
        if let Some(following) = following {
            self.load(following);
        }
        let Some(message) = messages.get(self.next) else {
            if following.is_some() {
                (self.piece, self.next) = (following, 0);
                return Duration::ZERO;
            }
            let left = f64::from(self.end) - self.now();
            if left <= 0.0 && !self.is_on {
                self.go_to(self.end.into());
                self.play.is_on = false;
                self.say();
                return LONG;
            }
            return self.lasts(left).max(Duration::from_millis(50));
        };
        let early = f64::from(message.at) - self.now();
        if early > 1.0 {
            return self.lasts(early);
        }
        if early < -LATE * f64::from(self.play.speed) {
            self.go_to(message.at.into());
        }
        self.next += 1;
        self.show(message, true);
        Duration::ZERO
    }

    /// How long this much of the recording takes, in milliseconds.
    fn lasts(&self, much: f64) -> Duration {
        Duration::from_secs_f64((much / 1000.0 / f64::from(self.play.speed)).max(0.0))
    }

    /// Goes on until it shows how it was then.
    fn jump(&mut self, target: u32) -> Duration {
        let later = self.pieces.partition_point(|(_, start)| *start <= target);
        let number = self.pieces[later.saturating_sub(1)].0;
        let Some(messages) = self.load(number) else {
            self.wait_for(true);
            return LONG;
        };
        if self.piece != Some(number) || target < self.reached {
            self.piece = Some(number);
            (self.next, self.reached) = (0, 0);
            (self.tell)(News::Over);
        }
        if let Some(message) = messages.get(self.next).filter(|next| next.at <= target) {
            self.next += 1;
            self.show(message, false);
            return Duration::ZERO;
        }
        self.wanted = None;
        self.is_waiting = false;
        for numbers in &mut self.sounds {
            numbers.more = None;
        }
        self.go_to(target.into());
        self.say();
        self.send_frame();
        Duration::ZERO
    }

    /// Does the next small thing for a small picture. Returns whether there is more to do.
    fn look(&mut self) -> bool {
        let Some(mut peek) = self.peek.take() else {
            return false;
        };
        if peek.messages.is_none() {
            let later = self.pieces.partition_point(|(_, start)| *start <= peek.at);
            if let Some(&(number, _)) = self.pieces.get(later.saturating_sub(1)) {
                peek.messages = self.load(number);
            }
        }
        let Some(messages) = &peek.messages else {
            // It comes back when that has arrived.
            peek.since = Instant::now();
            self.peek = Some(peek);
            return false;
        };
        let next = messages.get(peek.next);
        let next = next.filter(|next| next.at <= peek.at || peek.frame.is_none());
        if let Some(next) = next.filter(|_| peek.since.elapsed() < PATIENCE) {
            if let Ok(Some(ToClient::Picture(picture))) = next.message.to_client()
                && let Ok(Some(frame)) = peek.decoders.decode(&picture)
            {
                peek.frame = Some(frame);
            }
            peek.next += 1;
            self.peek = Some(peek);
            return true;
        }
        if let Some(small) = peek.frame.as_ref().and_then(shrink) {
            (self.tell)(News::Peek(peek.at, small));
        }
        false
    }

    fn sound(&mut self, is_playing: bool, lane: Lane, number: u64, packet: &[u8]) {
        if is_playing && self.play.is_heard && self.play.speed == 1.0 {
            let numbers = &mut self.sounds[usize::from(lane != Lane::Desktop)];
            self.sound.play(lane, numbers.next(number), packet.to_vec());
        }
    }

    fn show(&mut self, taped: &Taped, is_playing: bool) {
        self.reached = taped.at;
        match taped.message.to_client() {
            Ok(Some(ToClient::Picture(picture))) => {
                // The next piece starts with a whole one if this is damaged.
                if let Ok(Some(frame)) = self.decoders.decode(&picture) {
                    self.frame = Some(frame);
                }
            }
            Ok(Some(ToClient::Sound { number, packet })) => {
                self.sound(is_playing, Lane::Desktop, number, packet);
            }
            Ok(Some(ToClient::Voices { number, packet })) => {
                self.sound(is_playing, Lane::RecordedCall, number, packet);
            }
            Ok(Some(ToClient::Shown(shown))) => (self.tell)(News::Shown(shown)),
            Ok(Some(ToClient::People(people))) => {
                let people = people.into_iter().map(Person::into_owned).collect();
                (self.tell)(News::People(people));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fae_protocol::{Access, Recorded};
    use std::sync::{Arc, Mutex};

    fn piece(messages: &[(u32, ToClient)]) -> Vec<u8> {
        let mut data = Vec::new();
        for (at, message) in messages {
            let bytes = message.to_bytes();
            data.extend_from_slice(&at.to_le_bytes());
            data.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            data.extend_from_slice(&bytes);
        }
        data
    }

    fn someone(name: &str) -> ToClient<'static> {
        ToClient::People(vec![Person {
            number: 1,
            name: name.to_owned().into(),
            access: Access::Watching,
            is_you: false,
            asks_for_control: false,
            is_agent: false,
            picture: Default::default(),
        }])
    }

    /// Two pieces, with someone new in each second.
    struct Rig {
        reel: Reel,
        seen: Arc<Mutex<Vec<String>>>,
    }

    impl Rig {
        fn new() -> Self {
            let seen = Arc::new(Mutex::new(Vec::new()));
            let told = Arc::clone(&seen);
            let tell = move |news| {
                let mut told = told.lock().unwrap();
                match news {
                    News::Over => told.push("over".into()),
                    News::People(people) => told.push(people[0].name.to_string()),
                    _ => {}
                }
            };
            let remote = Remote::new().0;
            let mut reel = Reel::new("one".into(), remote, Speakers::nothing(), Box::new(tell));
            reel.hear(RecordingsTold::Opened {
                recording: Recorded {
                    id: "one".into(),
                    milliseconds: 4000,
                    ..Recorded::default()
                },
                pieces: vec![(0, 0), (1, 2000)],
            });
            Self { reel, seen }
        }

        fn arrive(&mut self, number: u32, messages: &[(u32, ToClient)]) {
            let data = piece(messages);
            let (first, last) = data.split_at(11);
            for (data, is_last) in [(first, false), (last, true)] {
                self.reel.hear(RecordingsTold::Piece {
                    recording: "one",
                    number,
                    is_last,
                    data,
                });
            }
        }

        fn settle(&mut self) -> Vec<String> {
            while self.reel.step() == Duration::ZERO {}
            std::mem::take(&mut self.seen.lock().unwrap())
        }
    }

    #[test]
    fn it_shows_how_it_was_at_any_time() {
        let mut rig = Rig::new();
        rig.reel.follow(Order::Seek(2500));
        assert!(rig.settle().is_empty());
        rig.arrive(1, &[(2000, someone("c")), (3000, someone("d"))]);
        assert_eq!(rig.settle(), ["over", "c"]);
        // Going on doesn't start over, but going back does.
        rig.reel.follow(Order::Seek(-500));
        assert_eq!(rig.settle(), ["d"]);
        rig.reel.follow(Order::Seek(2100));
        assert_eq!(rig.settle(), ["over", "c"]);
        rig.reel.follow(Order::Seek(0));
        assert!(rig.settle().is_empty());
        rig.arrive(0, &[(0, someone("a")), (1000, someone("b"))]);
        assert_eq!(rig.settle(), ["over", "a"]);
    }

    #[test]
    fn it_stops_at_the_end_and_then_starts_again() {
        let mut rig = Rig::new();
        let pieces = [(0, [(0, someone("a"))]), (1, [(2000, someone("c"))])];
        for (number, messages) in pieces {
            rig.reel.load(number);
            rig.arrive(number, &messages);
        }
        rig.reel.follow(Order::Seek(3999));
        assert_eq!(rig.settle(), ["over", "c"]);
        let play = Play {
            is_on: true,
            speed: 8.0,
            is_heard: true,
        };
        rig.reel.follow(Order::Play(play));
        std::thread::sleep(Duration::from_millis(5));
        rig.settle();
        assert!(!rig.reel.play.is_on);
        rig.reel.follow(Order::Play(play));
        assert_eq!(rig.settle(), ["over", "a"]);
    }
}
