//! Everyone who is connected to a desktop, and what each of them may be sent next.

pub mod agents;
mod calling;
mod channels;
mod chat;
mod clippings;
mod connecting;
mod copying;
mod filming;
mod fitting;
mod identifying;
mod people;
mod printing;
mod security_keys;
pub mod showing;
mod taping;

use super::Size;
use super::agents::Setup;
use super::audit::{self, Audit};
use super::client::Client;
use super::clippings::Collector;
use super::keys::Grant;
use super::mark::Watermark;
use super::policies::{self, Policies};
use super::rate::{Limits, PLENTY, Pace, Rate};
use super::system::Wake;
use super::timing::Timing;
use crate::identity;
use crate::identity::people::People;
use agents::Agent;
use calling::Call;
use chat::Written;
use connecting::Devices;
pub use connecting::{Connected, Kind, News, PortNews};
use copying::Copied;
use fae_protocol::link::Secret;
use fae_protocol::{
    Access, App, Fit, Format, Limit, Look, Monitor, Picture, Problem, Quality, ToClient, VideoRate,
};
use filming::Camera;
pub use filming::Shot;
pub use fitting::Room;
use fitting::Window;
use identifying::Cards;
pub use identifying::{Answer, Reader};
use people::Member;
pub use people::Whose;
use printing::Printed;
use security_keys::Keys;
pub use security_keys::Reply;
use serde_json::json;
use showing::Drawings;
use std::cell::LazyCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use taping::Tapes;
use tokio::sync::{Notify, mpsc};

/// How many messages may wait for a connection. One that falls further behind is stuck.
const WAITING: usize = 256;

/// Everyone in a group gets the same video. Its quality suits the best connection in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Group {
    /// Usually everyone.
    Main,
    /// Those whose connection is much worse than the best one. Pictures for that would hold
    /// theirs up for seconds. With AV1, it is everyone who wants less data.
    Slow(Format),
    /// Only this viewer, whose watermark differs from that of the others.
    Own(u64, Format),
}

/// It isn't used with fewer processors than this.
const PROCESSORS: usize = 4;

/// If it takes too long, nobody else gets it for this long. Those who have it get fewer pictures.
const WITHOUT_AV1: Duration = Duration::from_mins(5);

/// A viewer that can't keep up belongs to the slow ones if its connection carries at most
/// this share of what the best one does. With the second share it can go back.
const SLOW: f64 = 0.5;
const GOOD: f64 = 0.75;

/// The people connected to one desktop. Copies share the same list.
#[derive(Clone)]
pub struct Viewers {
    list: Arc<Mutex<List>>,
    policies: Arc<Policies>,
    audit: Arc<Audit>,
    wake: Wake,
    /// Someone shows the others something new.
    shows: Arc<Notify>,
    hands: Arc<Hands>,
    /// What to do before someone who comes sees anything.
    before: Arc<OnceLock<Before>>,
    meter: Arc<fae_load::Meter>,
}

type Before = Box<dyn Fn() + Send + Sync>;

/// Counts the seconds in which people did something, and nothing else about it.
pub struct Hands {
    start: Instant,
    /// The last such second.
    last: AtomicU64,
    count: AtomicU32,
}

impl Default for Hands {
    fn default() -> Self {
        Self {
            start: Instant::now(),
            last: AtomicU64::new(u64::MAX),
            count: AtomicU32::new(0),
        }
    }
}

impl Hands {
    pub fn did_something(&self) {
        let now = self.start.elapsed().as_secs();
        if self.last.swap(now, Ordering::Relaxed) != now {
            self.count.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// How many seconds there were since the last time.
    pub fn take(&self) -> u32 {
        self.count.swap(0, Ordering::Relaxed)
    }
}

/// 10 ms of what someone's microphone has heard.
pub struct Voice {
    pub person: u64,
    pub number: u64,
    pub packet: Vec<u8>,
}

struct List {
    agents: Vec<Agent>,
    /// Those that the owner doesn't want in this desktop, with how they start.
    removed_agents: Vec<(String, Setup)>,
    /// Those that want to see the desktop now.
    looks: Vec<agents::Look>,
    /// The desktop's size.
    size: Size,
    /// The most that the administrator allows for video, in kilobits per second.
    allowed: Option<u32>,
    next: u64,
    /// The number of the next channel.
    next_channel: u32,
    /// The last picture's number. The groups share these, because people can change theirs.
    number: u64,
    viewers: Vec<Viewer>,
    /// When AV1 can be used. None for never.
    av1_from: Option<Instant>,
    /// Whether a GPU encodes the video.
    is_on_gpu: bool,
    /// The watermark of the main and the slow group.
    mark: Option<Watermark>,
    /// The current cursor, for people who join later.
    cursor: Option<Arc<[u8]>>,
    /// With the computer, for owners.
    problem: Option<Problem<'static>>,
    /// The number of whoever typed or clicked last. Zero for nobody.
    typist: u64,
    drawings: Drawings,
    /// On the whiteboard.
    board: Drawings,
    written: Written,
    /// The app that records now. Empty if none does.
    recorder: String,
    /// What the microphones have heard for it.
    voices: Vec<Voice>,
    camera: Camera,
    call: Call,
    cards: Cards,
    keys: Keys,
    devices: Devices,
    copied: Copied,
    /// The owner's clipboard history. None if there can't be one.
    history: Option<Collector>,
    printed: VecDeque<Printed>,
    /// Someone sits at the desktop, and it is as large as their monitor.
    keeps_size: bool,
    /// How large the desktop may be, once the owner wants it to suit everyone.
    most: Option<Window>,
    /// Who it follows with its size now.
    follows: u64,
    /// Of the owner. Empty if there is none.
    portrait: Vec<u8>,
    /// Where the desktop's monitors are, if there are several.
    monitors: Vec<Monitor>,
    /// If it shows only one.
    app: Option<App<'static>>,
    tapes: Tapes,
}

/// Someone gets a whole picture at most this often because they ask. Whole ones are large, and the
/// others get them too.
const WHOLE_PAUSE: Duration = Duration::from_secs(1);

/// Screens don't count as slower than this. It is also what the CPU has to encode at most.
pub const SLOWEST_SCREEN: u16 = 60;
/// No desktop draws more pictures per second.
const FASTEST_SCREEN: u16 = 240;

/// More pictures than usual are only for connections that carry this many kilobits per second. On
/// others, each picture would look worse.
const FOR_FAST_SCREENS: u32 = 2 * PLENTY;

struct Viewer {
    id: u64,
    member: Member,
    group: Group,
    messages: mpsc::Sender<Arc<[u8]>>,
    rate: Rate,
    pace: Pace,
    arriving: Timing,
    /// What has arrived since the managed service was told last.
    lately: Lately,
    /// Gets the picture that is being encoded.
    is_next: bool,
    /// How many pictures of the desktop weren't encoded for them since they last asked.
    missed: u32,
    /// Has missed a picture, so the next one must be whole.
    needs_whole: bool,
    /// When they last asked for one, and whether they have again since.
    asked_whole: Option<Instant>,
    asks_again: bool,
    /// Their client can decode this.
    decodes_av1: bool,
    /// Of their video, unless that is the main one. It doesn't change while they work.
    format: Format,
    /// How many pictures per second their screen can show.
    screen_rate: u16,
    /// Gets only `Picture::data`.
    wants_less: bool,
    /// The same from the next whole one that they have asked for.
    wants_less_next: bool,
    /// The most that this person allows, in kilobits per second. Zero for no limit.
    limit: u32,
    /// How much video they want.
    video: VideoRate,
    /// How the others see their pointer.
    look: Look,
    /// How large a desktop they can see.
    room: Option<Room>,
    /// What this owner was told last.
    knows_fit: Fit,
}

#[derive(Default)]
struct Lately {
    pictures: u32,
    bytes: usize,
}

/// What the next picture has to be like.
#[derive(Debug, PartialEq)]
pub struct Next {
    /// Whether it must be possible to decode it without the ones before it.
    pub whole: bool,
    pub kilobits_per_second: u32,
    /// What it may use for a short time.
    pub most: u32,
    /// The same if it is only the original pixels of a still picture.
    pub for_still: u32,
    /// Everyone's connection carries at least this, even if little was sent so far.
    pub carries: u32,
    /// Everyone who gets it wants only `Picture::data`.
    pub only_data: bool,
}

impl Viewer {
    fn is_ready(&self, now: Instant) -> bool {
        self.pace.is_ready(now) && self.rate.is_ready(now)
    }

    fn kilobits_per_second(&self) -> u32 {
        self.limited(self.rate.kilobits_per_second())
    }

    /// The same for the next picture.
    fn for_next(&self) -> u32 {
        self.limited(self.rate.for_next())
    }

    fn limited(&self, rate: u32) -> u32 {
        if self.limit > 0 {
            rate.min(self.limit)
        } else {
            rate
        }
    }

    /// Whether their connection can carry more pictures than usual.
    fn has_room_for_more(&self) -> bool {
        !self.rate.is_below(FOR_FAST_SCREENS) && (self.limit == 0 || self.limit >= FOR_FAST_SCREENS)
    }

    /// AV1 needs less for most things. But on slow connections, H.264 shows several times as many pictures: it is
    /// encoded faster, and a completely new picture takes far less.
    fn choose_format(&mut self, may_have_av1: bool) {
        let may_have_av1 = may_have_av1 || self.format == Format::Av1;
        self.format = if may_have_av1 && self.decodes_av1 && self.wants_less {
            Format::Av1
        } else {
            Format::H264
        };
    }

    fn join(&mut self, group: Group) {
        self.group = group;
        self.is_next = false;
        self.needs_whole = true;
    }
}

impl List {
    fn find(&self, id: u64) -> Option<&Viewer> {
        self.viewers.iter().find(|viewer| viewer.id == id)
    }

    fn find_mut(&mut self, id: u64) -> Option<&mut Viewer> {
        self.viewers.iter_mut().find(|viewer| viewer.id == id)
    }

    fn may_have_av1(&self) -> bool {
        self.av1_from.is_some_and(|from| Instant::now() >= from)
    }

    fn choose_format(&mut self, id: u64) {
        let may_have_av1 = self.may_have_av1();
        if let Some(viewer) = self.find_mut(id) {
            viewer.choose_format(may_have_av1);
        }
    }

    /// Removes those who are stuck, for whom this returns false.
    fn keep(&mut self, is_fine: impl FnMut(&mut Viewer) -> bool) {
        let before = self.viewers.len();
        self.viewers.retain_mut(is_fine);
        if self.viewers.len() < before {
            self.announce();
        }
    }

    /// Of those in the main group for whom `counts` is true. The other groups are encoded on the CPU,
    /// which has more important work than extra pictures.
    fn fastest_screen(&self, counts: impl Fn(&Viewer) -> bool) -> u16 {
        let main = self.viewers.iter().filter(|v| v.group == Group::Main);
        let rates = main.filter(|v| self.is_on_gpu && counts(v));
        let fastest = rates.map(|viewer| viewer.screen_rate).max();
        fastest.unwrap_or(SLOWEST_SCREEN)
    }

    /// The rate of the best connection in the main group.
    fn best(&self) -> Option<f64> {
        let main = self.viewers.iter().filter(|v| v.group == Group::Main);
        main.map(|viewer| viewer.kilobits_per_second().into())
            .reduce(f64::max)
    }

    /// Decides which watermark most get. Someone who is alone needs no video beside the main one
    /// then. Recordings are made from that and have none.
    fn share_mark(&mut self) {
        let has = |mark| self.viewers.iter().any(|viewer| viewer.member.mark == mark);
        if self.tapes.are_on() || has(None) {
            self.mark = None;
        } else if !has(self.mark.clone()) {
            self.mark = self
                .viewers
                .first()
                .and_then(|viewer| viewer.member.mark.clone());
        }
    }

    /// Of the pictures for this group.
    fn mark_of(&self, group: Group) -> Option<Watermark> {
        match group {
            Group::Main | Group::Slow(_) => self.mark.clone(),
            Group::Own(id, _) => self.find(id).and_then(|viewer| viewer.member.mark.clone()),
        }
    }

    /// Brings slow viewers back whose connection is as good as the others now, and takes
    /// those away who don't allow as much as the others get.
    fn sort(&mut self) {
        self.share_mark();
        for viewer in &mut self.viewers {
            let format = viewer.format;
            let group = if viewer.member.mark != self.mark {
                Group::Own(viewer.id, format)
            } else if format == Format::Av1 {
                Group::Slow(format)
            } else if matches!(viewer.group, Group::Main | Group::Slow(Format::H264)) {
                // The rest of this decides between these.
                viewer.group
            } else {
                Group::Main
            };
            if viewer.group != group {
                viewer.join(group);
            }
        }
        let best = self.best().unwrap_or(0.0);
        let decided = [Group::Main, Group::Slow(Format::H264)];
        let rest = self.viewers.iter_mut();
        for viewer in rest.filter(|viewer| decided.contains(&viewer.group)) {
            let chosen = [viewer.limit, viewer.video.ideal, viewer.video.most];
            let is_limited = (chosen.into_iter()).any(|most| most > 0 && f64::from(most) < best);
            if is_limited {
                if viewer.group == Group::Main {
                    viewer.join(Group::Slow(Format::H264));
                }
                continue;
            }
            let needed = best * GOOD;
            let is_slow = viewer.group != Group::Main;
            if is_slow && f64::from(viewer.kilobits_per_second()) >= needed {
                viewer.join(Group::Main);
            }
        }
    }
}

/// Removes a viewer from the list when dropped.
pub struct Joined {
    pub id: u64,
    viewers: Viewers,
}

impl Drop for Joined {
    fn drop(&mut self) {
        let mut list = self.viewers.list();
        let left = list.viewers.extract_if(.., |viewer| viewer.id == self.id);
        // They can also have been removed before.
        if let Some(viewer) = left.last() {
            let rate = viewer.rate.kilobits_per_second() / 1000;
            log!("Sending and confirming: {}", viewer.arriving);
            log!("The connection carried up to {rate} Mbit/s");
            self.viewers.has_left(&viewer.member);
            list.announce();
        }
        list.drawings.clear(0, self.id);
        self.viewers.shows.notify_one();
    }
}

impl Viewers {
    /// Counts when people do something.
    pub fn hands(&self) -> &Hands {
        &self.hands
    }

    /// `wake` is used when someone may be able to take a picture again.
    pub fn new(size: Size, wake: Wake, policies: Policies, audit: Audit) -> Self {
        let list = Arc::new(Mutex::new(List {
            agents: Vec::new(),
            removed_agents: Vec::new(),
            looks: Vec::new(),
            size,
            allowed: None,
            // Zero is nobody.
            next: 1,
            next_channel: 0,
            number: 0,
            viewers: Vec::new(),
            av1_from: std::thread::available_parallelism()
                .is_ok_and(|count| count.get() >= PROCESSORS)
                .then(Instant::now),
            is_on_gpu: false,
            mark: None,
            cursor: None,
            problem: None,
            typist: 0,
            drawings: Drawings::default(),
            board: Drawings::default(),
            written: Written::default(),
            recorder: String::new(),
            voices: Vec::new(),
            camera: Camera::default(),
            call: Call::default(),
            cards: Cards::default(),
            keys: Keys::default(),
            devices: Devices::default(),
            copied: Copied::default(),
            history: None,
            printed: VecDeque::new(),
            keeps_size: false,
            most: None,
            follows: 0,
            portrait: Vec::new(),
            monitors: Vec::new(),
            app: None,
            tapes: Tapes::default(),
        }));
        Self {
            list,
            policies: policies.into(),
            audit: audit.into(),
            wake,
            shows: Arc::default(),
            hands: Arc::default(),
            before: Arc::default(),
            meter: Arc::default(),
        }
    }

    /// Does this each time that someone comes, once they count as connected.
    pub fn when_someone_comes(&self, before: impl Fn() + Send + Sync + 'static) {
        // Nobody asks for it twice.
        let _ = self.before.set(Box::new(before));
    }

    /// Whether anyone uses the desktop: someone who is connected, an agent that still works for them, or a
    /// recording that they have started. What the desktop remembers of its past goes on for ever and doesn't
    /// count.
    pub fn are_using(&self) -> bool {
        let list = self.list();
        !list.viewers.is_empty() || list.agents_work() || list.is_recorded()
    }

    /// Writes down what happens to the desktop because nobody has used it for this long.
    pub fn note_unused(&self, event: &str, unused: Duration) {
        let minutes = unused.as_secs() / 60;
        self.audit.write(event, json!({ "unusedMinutes": minutes }));
    }

    pub fn size(&self) -> Size {
        self.list().size
    }

    /// Whether nobody connected can change the size.
    pub fn keeps_size(&self) -> bool {
        self.list().keeps_size
    }

    /// Someone sits at the desktop, and it is as large as their monitor.
    pub fn never_resize(&self) {
        self.list().keeps_size = true;
    }

    pub fn set_size(&self, size: Size) {
        self.list().size = size;
    }

    /// Without several of them, there is nothing to say.
    pub fn set_monitors(&self, mut monitors: Vec<Monitor>) {
        // Everyone puts them in the same order. Two can show the same.
        monitors.sort_unstable();
        monitors.dedup();
        if monitors.len() < 2 {
            monitors.clear();
        }
        let mut list = self.list();
        if list.monitors != monitors {
            let message = ToClient::Monitors(monitors.clone());
            list.viewers
                .iter_mut()
                .for_each(|viewer| viewer.tell(&message));
            list.monitors = monitors;
        }
    }

    /// The desktop shows only this app.
    pub fn set_app(&self, title: &str, icon: &[u8], is_full_screen: bool) {
        let mut list = self.list();
        let old = list.app.get_or_insert_default();
        let app = App {
            title: title.to_owned().into(),
            icon: icon.to_owned().into(),
            is_full_screen,
            wants: None,
        };
        if *old == app {
            return;
        }
        // Titles change more often than icons.
        let is_same = old.icon == app.icon;
        *old = app.clone();
        let icon = if is_same { Vec::new() } else { icon.to_owned() };
        let message = ToClient::App(App {
            icon: icon.into(),
            ..app
        });
        for viewer in &mut list.viewers {
            viewer.tell(&message);
        }
    }

    /// Tells people that the app would like another size. Returns whether anybody is there.
    pub fn want_size(&self, size: Size) -> bool {
        let list = self.list();
        let message = ToClient::App(App {
            icon: Vec::new().into(),
            wants: Some((size.width, size.height)),
            ..list.app.clone().unwrap_or_default()
        });
        for viewer in &list.viewers {
            viewer.tell(&message);
        }
        !list.viewers.is_empty()
    }

    pub fn wake(&self) {
        self.wake.ping();
    }

    fn list(&self) -> MutexGuard<'_, List> {
        self.list.lock().expect("nothing panics while holding it")
    }

    /// Adds someone, and returns the messages to send them.
    pub fn join(
        &self,
        who: Grant,
        client: Client,
        token: Option<Secret>,
    ) -> (Joined, mpsc::Receiver<Arc<[u8]>>) {
        let (messages, to_send) = mpsc::channel(WAITING);
        let mut list = self.list();
        let id = list.next;
        list.next += 1;
        let mut member = Member::new(who, client, token);
        member.may_capture = self.may_capture(&member);
        member.mark = self.mark(&member);
        // Before anything that can be captured.
        let block = ToClient::BlockCapture(!member.may_capture);
        let _ = messages.try_send(block.to_bytes().into());
        if let Some(cursor) = &list.cursor {
            let _ = messages.try_send(Arc::clone(cursor));
        }
        if list.problem.is_some() && member.who.access == Access::Owner {
            let _ = messages.try_send(ToClient::Problem(list.problem).to_bytes().into());
        }
        if !list.monitors.is_empty() {
            let monitors = ToClient::Monitors(list.monitors.clone());
            let _ = messages.try_send(monitors.to_bytes().into());
        }
        if let Some(app) = &list.app {
            let _ = messages.try_send(ToClient::App(app.clone()).to_bytes().into());
        }
        self.has_joined(&member);
        // Everyone in the main group needs a whole picture now anyway.
        let may_have_av1 = list.may_have_av1();
        for viewer in &mut list.viewers {
            viewer.choose_format(may_have_av1);
        }
        list.viewers.push(Viewer {
            id,
            member,
            group: Group::Main,
            messages,
            rate: Rate::new(Instant::now()),
            pace: Pace::new(Instant::now()),
            arriving: Timing::default(),
            lately: Lately::default(),
            is_next: false,
            needs_whole: true,
            asked_whole: None,
            asks_again: false,
            decodes_av1: false,
            format: Format::H264,
            screen_rate: SLOWEST_SCREEN,
            wants_less: false,
            wants_less_next: false,
            limit: 0,
            video: VideoRate::default(),
            look: Look::default(),
            room: None,
            knows_fit: Fit::default(),
            missed: 0,
        });
        if let (Some(shown), Some(viewer)) = (list.shown(), list.find(id)) {
            viewer.tell(&shown);
        }
        drop(list);
        if let Some(before) = self.before.get() {
            before();
        }
        if !self.apply_policies() {
            self.list().announce();
        }
        let list = self.list();
        if let Some(viewer) = list.find(id) {
            if list.tapes.are_on() {
                viewer.tell(&ToClient::Recording(list.tapes.told(viewer)));
            }
            chat::catch_up(&list.written, viewer);
        }
        drop(list);
        self.wake();
        let viewers = self.clone();
        (Joined { id, viewers }, to_send)
    }

    /// Who needs a video of their own now, and the watermark in it. The main group is always there.
    pub fn groups(&self) -> Vec<(Group, Option<Watermark>)> {
        let mut list = self.list();
        list.sort();
        let mut groups = vec![Group::Main];
        for viewer in &list.viewers {
            if !groups.contains(&viewer.group) {
                groups.push(viewer.group);
            }
        }
        let groups = groups.into_iter();
        groups.map(|group| (group, list.mark_of(group))).collect()
    }

    /// Whether someone in the group can take a picture now, and whether one of them needs a
    /// whole one. None if nobody can.
    pub fn whole_needed(&self, group: Group) -> Option<bool> {
        let now = Instant::now();
        let list = self.list();
        let ready = |v: &&Viewer| v.group == group && v.is_ready(now);
        let mut ready = list.viewers.iter().filter(ready).peekable();
        let has_tapes = group == Group::Main && list.rate_for_tapes().is_some();
        if ready.peek().is_none() && !has_tapes {
            return None;
        }
        let tapes_need = group == Group::Main && list.tapes.need_whole();
        Some(tapes_need || ready.any(|viewer| viewer.needs_whole))
    }

    /// Decides who in the group gets the next picture, which has this watermark. None if nobody can
    /// take one now. Someone whose watermark has just changed waits for a picture that has it.
    pub fn choose(&self, group: Group, mark: Option<&Watermark>) -> Option<Next> {
        let now = Instant::now();
        let mut list = self.list();
        let (limits, allowed) = (Limits::of(list.size), list.allowed);
        for viewer in list.viewers.iter_mut().filter(|v| v.group == group) {
            viewer.rate.prepare(limits.with(viewer.video, allowed), now);
            viewer.is_next = viewer.is_ready(now) && viewer.member.mark.as_ref() == mark;
        }
        let next = |viewer: &&Viewer| viewer.group == group && viewer.is_next;
        let next = || list.viewers.iter().filter(next);
        let is_taped = group == Group::Main && mark.is_none();
        let alone = list.rate_for_tapes().filter(|_| is_taped);
        let rate = next().map(Viewer::for_next).max().or(alone)?;
        // In the main group nobody has a limit below that.
        let own = next().map(|viewer| viewer.limit).filter(|&limit| limit > 0);
        let rate = own.clone().fold(rate, u32::min);
        let most = next().map(|viewer| viewer.rate.most()).max();
        let most = own.fold(most.unwrap_or(rate), u32::min);
        // Nobody has to wait for what only someone else can get so fast.
        let still = next().map(|viewer| match viewer.limit {
            0 => viewer.rate.for_still(),
            limit => viewer.rate.for_still().min(limit),
        });
        let carries = next().map(|viewer| match viewer.limit {
            0 => viewer.rate.carries_at_least(),
            limit => viewer.rate.carries_at_least().min(limit),
        });
        let next = Next {
            carries: carries.min().map_or(rate, |carries| carries.max(rate)),
            whole: is_taped && list.tapes.like_whole() || next().any(|viewer| viewer.needs_whole),
            kilobits_per_second: rate,
            most: most.max(rate),
            for_still: still.min().map_or(rate, |still| still.max(rate)),
            only_data: !(is_taped && list.tapes.are_on()) && next().all(|viewer| viewer.wants_less),
        };
        Some(next)
    }

    /// The number for another picture. It is higher than all before.
    pub fn next_number(&self) -> u64 {
        let mut list = self.list();
        list.number += 1;
        list.number
    }

    /// Sends a picture with this watermark to those in the group that `choose` chose. The rest of
    /// it needs a whole one next.
    pub fn send_picture(&self, group: Group, mark: Option<&Watermark>, picture: &Picture) {
        let Picture {
            number,
            whole,
            width,
            height,
            format,
            data,
            ..
        } = *picture;
        let complete = LazyCell::new(|| Arc::from(ToClient::Picture(picture.clone()).to_bytes()));
        let only_data = LazyCell::new(|| {
            let picture = Picture {
                number,
                whole,
                width,
                height,
                format,
                data,
                color: &[],
                coarse: &[],
                strips: Vec::new(),
                exact: &[],
            };
            Arc::from(ToClient::Picture(picture).to_bytes())
        });
        let now = Instant::now();
        let mut list = self.list();
        if group == Group::Main && mark.is_none() && list.tapes.are_on() {
            list.tape_picture(whole, &complete);
        }
        let too_slow = list.best().map_or(0.0, |best| best * SLOW);
        list.keep(|viewer| {
            if viewer.group != group {
                return true;
            }
            let rate = f64::from(viewer.kilobits_per_second());
            let is_slow = !viewer.is_next || viewer.rate.is_below(too_slow as u32);
            if group == Group::Main && is_slow && rate <= too_slow {
                viewer.join(Group::Slow(Format::H264));
                return true;
            }
            // The policies may have changed since it was chosen.
            let is_next = viewer.is_next && viewer.member.mark.as_ref() == mark;
            if !is_next || (viewer.needs_whole && !whole) {
                viewer.needs_whole = true;
                return true;
            }
            viewer.needs_whole = false;
            if viewer.wants_less && data.is_empty() {
                return true;
            }
            let message: &Arc<[u8]> = if viewer.wants_less {
                &only_data
            } else {
                &complete
            };
            viewer.pace.sent(now);
            viewer.rate.sent(number, message.len(), now);
            viewer.messages.try_send(Arc::clone(message)).is_ok()
        });
    }

    pub fn send_cursor(&self, message: Arc<[u8]>) {
        let mut list = self.list();
        list.keep(|viewer| viewer.messages.try_send(Arc::clone(&message)).is_ok());
        list.tape(&message);
        list.cursor = Some(message);
    }

    /// Notes that a viewer has this picture and all before it, since this time by their own clock. It had `waited`
    /// there until it was decoded.
    pub fn arrived(&self, id: u64, number: u64, there: Option<Duration>, waited: Duration) {
        let mut list = self.list();
        let Some(viewer) = list.find_mut(id) else {
            return;
        };
        let now = Instant::now();
        viewer.pace.arrived(waited, now);
        let (pictures, bytes, took) = viewer.rate.arrived(number, there, waited, now);
        if pictures > 0 {
            viewer.arriving.add(took);
            viewer.lately.pictures += pictures;
            viewer.lately.bytes += bytes;
        }
        drop(list);
        self.wake();
    }

    pub fn start_over(&self, id: u64) {
        let mut list = self.list();
        let Some(viewer) = list.find_mut(id).filter(|viewer| !viewer.asks_again) else {
            return;
        };
        let wait = viewer
            .asked_whole
            .and_then(|asked| WHOLE_PAUSE.checked_sub(asked.elapsed()));
        if let Some(wait) = wait {
            viewer.asks_again = true;
            let viewers = self.clone();
            tokio::spawn(async move {
                tokio::time::sleep(wait).await;
                viewers.start_over_now(id);
            });
            return;
        }
        drop(list);
        self.start_over_now(id);
    }

    fn start_over_now(&self, id: u64) {
        let mut list = self.list();
        if let Some(viewer) = list.find_mut(id) {
            viewer.asked_whole = Some(Instant::now());
            viewer.asks_again = false;
            viewer.needs_whole = true;
            if viewer.wants_less != viewer.wants_less_next {
                viewer.wants_less = viewer.wants_less_next;
                list.choose_format(id);
            }
        }
        drop(list);
        self.wake();
    }

    pub fn want_less_data(&self, id: u64, less: bool) {
        let mut list = self.list();
        let viewer = list.find_mut(id);
        let Some(viewer) = viewer.filter(|viewer| viewer.wants_less_next != less) else {
            return;
        };
        viewer.wants_less_next = less;
        drop(list);
        // It has to forget, or get, everything else.
        self.start_over(id);
    }

    /// Whether this client can decode AV1.
    pub fn decodes_av1(&self, id: u64, can: bool) {
        let mut list = self.list();
        if let Some(viewer) = list.find_mut(id) {
            viewer.decodes_av1 = can;
        }
        list.choose_format(id);
        drop(list);
        self.wake();
    }

    /// Encoding it takes too long here.
    pub fn give_up_av1(&self) {
        let mut list = self.list();
        // Someone's last picture can come after that.
        if list.may_have_av1() {
            log!("This computer is too busy for AV1, so nobody else gets it for now");
            list.av1_from = Some(Instant::now() + WITHOUT_AV1);
        }
    }

    /// Shows someone that the connection still works. If too much is waiting already, that will
    /// show it.
    pub fn answer(&self, id: u64) {
        if let Some(viewer) = self.list().find(id) {
            let _ = viewer.messages.try_send(ToClient::Here.to_bytes().into());
        }
    }

    /// Tells someone how they get the picture.
    pub fn tell_quality(&self, id: u64) {
        let load = self.meter.read();
        let mut list = self.list();
        let is_on_gpu = list.is_on_gpu;
        if let Some(viewer) = list.find_mut(id) {
            let rate = viewer.kilobits_per_second();
            let limit = if viewer.limit > 0 && rate == viewer.limit {
                Limit::Person
            } else if viewer.rate.is_low() {
                Limit::Connection
            } else {
                Limit::Nothing
            };
            let quality = Quality {
                kilobits_per_second: rate,
                limit,
                // The video for slow connections never does.
                on_gpu: is_on_gpu && viewer.group == Group::Main,
                missed: std::mem::take(&mut viewer.missed),
                processor: load.processor,
                graphics: load.graphics,
            };
            let _ = viewer
                .messages
                .try_send(ToClient::Quality(quality).to_bytes().into());
        }
    }

    /// The desktop has a new picture before the last one was encoded for this group.
    pub fn have_missed_one(&self, group: Group) {
        let mut list = self.list();
        let theirs = list.viewers.iter_mut().filter(|v| v.group == group);
        theirs.for_each(|viewer| viewer.missed += 1);
    }

    pub fn encodes_on_gpu(&self, is_on_gpu: bool) {
        self.list().is_on_gpu = is_on_gpu;
    }

    /// How many pictures per second this person's screen can show.
    pub fn has_screen(&self, id: u64, rate: u16) {
        if let Some(viewer) = self.list().find_mut(id) {
            viewer.screen_rate = rate.clamp(SLOWEST_SCREEN, FASTEST_SCREEN);
        }
        self.wake();
    }

    /// How many pictures per second suit the fastest screen of those who watch.
    pub fn screen_rate(&self) -> u16 {
        self.list().fastest_screen(|_| true)
    }

    /// How many of them to draw now. Bad connections get fewer.
    pub fn drawing_rate(&self) -> u16 {
        self.list().fastest_screen(Viewer::has_room_for_more)
    }

    pub fn limit(&self, id: u64, kilobits_per_second: u32) {
        let mut list = self.list();
        if let Some(viewer) = list.find_mut(id) {
            viewer.limit = kilobits_per_second;
        }
        list.choose_format(id);
    }

    /// How much video this person wants from now on.
    pub fn want_video(&self, id: u64, rate: VideoRate) {
        let mut list = self.list();
        if let Some(viewer) = list.find_mut(id) {
            viewer.video = rate;
        }
        list.choose_format(id);
    }

    /// What the administrator allows for video, in kilobits per second.
    pub fn allow_video(&self, allowed: Option<u32>) {
        self.list().allowed = allowed;
    }

    pub fn tell_everyone(&self, message: &ToClient) {
        let message: Arc<[u8]> = message.to_bytes().into();
        for viewer in &self.list().viewers {
            let _ = viewer.messages.try_send(Arc::clone(&message));
        }
    }

    pub fn has_problem(&self) -> bool {
        self.list().problem.is_some()
    }

    /// Guests can't do anything about it.
    pub fn tell_problem(&self, problem: Option<Problem<'static>>) {
        let mut list = self.list();
        if list.problem == problem {
            return;
        }
        list.problem = problem;
        let owners = list.viewers.iter_mut();
        for viewer in owners.filter(|viewer| viewer.member.who.access == Access::Owner) {
            viewer.tell(&ToClient::Problem(problem));
        }
    }

    /// Tells the managed service who is connected, and how well that has worked since the last time.
    pub fn report(&self, since: Duration) {
        let seconds = since.as_secs_f64();
        let mut list = self.list();
        let people = list.viewers.iter_mut().map(|viewer| {
            let Lately { pictures, bytes } = std::mem::take(&mut viewer.lately);
            json!({
                "name": viewer.member.who.name,
                "role": policies::role(viewer.member.who.access),
                "address": viewer.member.client.origin.map(|origin| origin.to_string()),
                "kilobits": (bytes as f64 / 125.0 / seconds) as u64,
                "pictures": (f64::from(pictures) / seconds * 10.0).round() / 10.0,
                "milliseconds": viewer.rate.round_trip().as_millis() as u64,
            })
        });
        let people: Vec<_> = people.collect();
        drop(list);
        let open = identity::everyone().map(People::without_users);
        let open = open.ok().filter(|open| !open.allowed.is_empty());
        let open = open.and_then(|open| serde_json::to_value(open).ok());
        // The service doesn't read longer lines. Then others can still use this desktop's own port.
        let open = open.filter(|open| open.to_string().len() < 8 << 10);
        self.audit
            .write(audit::STATUS, json!({ "people": people, "open": open }));
    }

    /// Tells everyone that the desktop has ended, and removes them.
    pub fn end(&self, message: Arc<[u8]>) {
        self.end_tapes();
        for viewer in self.list().viewers.drain(..) {
            let _ = viewer.messages.try_send(Arc::clone(&message));
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::time::Duration;

    const SLOW_GROUP: Group = Group::Slow(Format::H264);

    /// Without what everyone gets first: what they may do, the whiteboard and the list of people.
    pub fn join(viewers: &Viewers) -> (Joined, mpsc::Receiver<Arc<[u8]>>) {
        let (joined, mut messages) = viewers.join(Grant::owner(), Client::default(), None);
        while messages.try_recv().is_ok() {}
        (joined, messages)
    }

    fn send(viewers: &Viewers, number: u64, whole: bool) {
        viewers.choose(Group::Main, None).unwrap();
        viewers.send_picture(Group::Main, None, &picture(number, whole, &[1, 2, 3]));
    }

    fn picture(number: u64, whole: bool, data: &[u8]) -> Picture<'_> {
        Picture {
            number,
            whole,
            width: 640,
            height: 480,
            format: Format::H264,
            data,
            color: &[7; 1000],
            coarse: &[],
            strips: Vec::new(),
            exact: &[],
        }
    }

    pub(in crate::desktop) fn nobody() -> Viewers {
        nobody_with(Policies::standard())
    }

    pub(in crate::desktop) fn policies(name: &str, text: &str) -> Policies {
        let file = std::env::temp_dir().join(format!("fae-policy-{name}-{}", std::process::id()));
        std::fs::write(&file, text).unwrap();
        let policies = Policies::from_file(file.clone()).unwrap();
        std::fs::remove_file(file).unwrap();
        policies
    }

    pub(in crate::desktop) fn nobody_with(policies: Policies) -> Viewers {
        let size = "640x480".parse().unwrap();
        let wake = crate::desktop::system::events().unwrap().0;
        let nowhere = if cfg!(windows) { "NUL" } else { "/dev/null" };
        let audit = Audit::in_file(nowhere.into(), None, "jdf");
        Viewers::new(size, wake, policies, audit)
    }

    fn have_slow(viewers: &Viewers) -> bool {
        let mut groups = viewers.groups().into_iter();
        groups.any(|(group, _)| matches!(group, Group::Slow(_)))
    }

    fn message() -> Arc<[u8]> {
        Arc::from([1, 2, 3])
    }

    #[test]
    fn someone_new_gets_a_whole_picture_first() {
        let viewers = nobody();
        assert_eq!(viewers.whole_needed(Group::Main), None);
        let (_joined, mut sent) = join(&viewers);
        assert_eq!(viewers.whole_needed(Group::Main), Some(true));
        send(&viewers, 1, false);
        assert!(sent.try_recv().is_err());
        send(&viewers, 2, true);
        assert!(sent.try_recv().is_ok());
        assert_eq!(viewers.whole_needed(Group::Main), Some(false));
    }

    #[test]
    fn a_slow_viewer_holds_up_nobody_and_catches_up() {
        let viewers = nobody();
        let (slow, _slow_messages) = join(&viewers);
        let (fast, _fast_messages) = join(&viewers);
        send(&viewers, 1, true);
        viewers.arrived(fast.id, 1, None, Duration::ZERO);
        std::thread::sleep(Duration::from_millis(130));

        assert_eq!(viewers.whole_needed(Group::Main), Some(false));
        send(&viewers, 2, false);
        viewers.arrived(fast.id, 2, None, Duration::ZERO);
        viewers.arrived(slow.id, 1, None, Duration::ZERO);
        assert_eq!(viewers.whole_needed(Group::Main), Some(true));
    }

    #[test]
    fn a_much_worse_connection_gets_its_own_video_until_it_is_better() {
        let viewers = nobody();
        let (slow, mut to_slow) = join(&viewers);
        let (fast, mut to_fast) = join(&viewers);
        // The new list of people.
        let _ = to_slow.try_recv();
        let set_rate = |id, rate| {
            let mut list = viewers.list();
            let viewer = list.find_mut(id).unwrap();
            viewer.rate = Rate::with(rate);
        };
        set_rate(fast.id, 10_000);
        send(&viewers, 1, true);
        viewers.arrived(fast.id, 1, None, Duration::ZERO);
        assert!(!have_slow(&viewers));
        assert!(to_slow.try_recv().is_ok() && to_fast.try_recv().is_ok());
        std::thread::sleep(Duration::from_millis(130));
        send(&viewers, 2, false);
        assert!(have_slow(&viewers));

        // The first group goes on as if nothing had happened.
        viewers.arrived(slow.id, 1, None, Duration::ZERO);
        viewers.arrived(fast.id, 2, None, Duration::ZERO);
        assert_eq!(viewers.whole_needed(Group::Main), Some(false));
        assert_eq!(viewers.whole_needed(SLOW_GROUP), Some(true));
        let next = viewers.choose(SLOW_GROUP, None).unwrap();
        assert!(next.whole && next.kilobits_per_second < 10_000);
        assert!(to_fast.try_recv().is_ok());
        viewers.send_picture(SLOW_GROUP, None, &picture(3, true, &[1]));
        assert!(to_slow.try_recv().is_ok() && to_fast.try_recv().is_err());

        set_rate(slow.id, 8_000);
        assert!(!have_slow(&viewers));
        assert_eq!(viewers.whole_needed(Group::Main), Some(true));

        // The same happens if nobody else is left.
        set_rate(slow.id, 2_000);
        viewers.list().viewers[0].join(SLOW_GROUP);
        assert!(have_slow(&viewers));
        drop(fast);
        assert!(!have_slow(&viewers));
    }

    #[test]
    fn one_slow_connection_lowers_nobody_elses_rate() {
        let viewers = nobody();
        let (slow, _to_slow) = join(&viewers);
        let (fast, _to_fast) = join(&viewers);
        viewers.list().find_mut(fast.id).unwrap().rate = Rate::with(10_000);
        {
            // A small one shows how long the way is. Then 60 KB take half a second.
            let mut list = viewers.list();
            let rate = &mut list.find_mut(slow.id).unwrap().rate;
            let start = Instant::now();
            rate.show(2_000, 40, start);
            rate.show(60_000, 520, start + Duration::from_secs(1));
        }
        send(&viewers, 1, true);
        assert!(have_slow(&viewers));
        let next = viewers.choose(Group::Main, None).unwrap();
        assert_eq!(next.kilobits_per_second, 10_000);
        assert!(
            viewers
                .choose(SLOW_GROUP, None)
                .unwrap()
                .kilobits_per_second
                < 1_500
        );
    }

    #[test]
    fn leaving_out_a_picture_needs_no_whole_one() {
        let viewers = nobody();
        let (_joined, mut sent) = join(&viewers);
        send(&viewers, 1, true);
        // It was chosen, but there was no room for a picture.
        viewers.choose(Group::Main, None).unwrap();
        assert_eq!(viewers.whole_needed(Group::Main), Some(false));
        send(&viewers, 2, false);
        assert!(sent.try_recv().is_ok() && sent.try_recv().is_ok());
    }

    #[test]
    fn whoever_wants_less_data_gets_av1_if_the_client_can_decode_it() {
        let viewers = nobody();
        viewers.list().av1_from = Some(Instant::now());
        let (ana, _messages) = join(&viewers);
        let small = Group::Slow(Format::Av1);
        let expect = |less, expected| {
            {
                let mut list = viewers.list();
                list.viewers[0].wants_less = less;
                list.choose_format(ana.id);
            }
            viewers.groups();
            assert_eq!(viewers.list().viewers[0].group, expected, "{less}");
        };
        expect(true, Group::Main);
        viewers.decodes_av1(ana.id, true);
        expect(false, Group::Main);
        // A slow connection is no reason.
        viewers.list().viewers[0].rate = Rate::with(1_000);
        expect(false, Group::Main);
        expect(true, small);
        assert_eq!(viewers.whole_needed(small), Some(true));
        // The same with a watermark that others don't have.
        let _other = join(&viewers);
        viewers.list().viewers[0].member.mark = Some(Watermark::Shown("Ana".into()));
        expect(false, Group::Own(ana.id, Format::H264));
        expect(true, Group::Own(ana.id, Format::Av1));
        // If that takes too long, she keeps it, and nobody else gets it.
        viewers.give_up_av1();
        expect(true, Group::Own(ana.id, Format::Av1));
        expect(false, Group::Own(ana.id, Format::H264));
        expect(true, Group::Own(ana.id, Format::H264));
    }

    #[test]
    fn nobody_gets_a_picture_without_their_watermark() {
        let text = r#"permit (principal, action, resource);
            forbid (principal, action == Fae::Action::"skipWatermark", resource)
            when { context.role != "owner" };"#;
        let viewers = nobody_with(policies("watermark", text));
        let guest = |name| {
            let grant = Grant::guest(name, fae_protocol::Access::Watching).unwrap();
            viewers.join(grant, Client::default(), None)
        };
        let mark = |name: &str| Some(Watermark::Shown(name.into()));
        let (ana, _to_ana) = guest("Ana");
        assert_eq!(viewers.groups(), [(Group::Main, mark("Ana"))]);
        assert!(!viewers.list().viewers[0].member.may_watch_recordings);
        let (ben, _to_ben) = guest("Ben");
        let bens = (Group::Own(ben.id, Format::H264), mark("Ben"));
        assert_eq!(viewers.groups(), [(Group::Main, mark("Ana")), bens.clone()]);

        // The owner has none, and what was drawn before that is for nobody anymore.
        let (_owner, mut to_owner) = join(&viewers);
        let anas = (Group::Own(ana.id, Format::H264), mark("Ana"));
        assert_eq!(viewers.groups(), [(Group::Main, None), anas, bens]);
        assert_eq!(viewers.choose(Group::Main, mark("Ana").as_ref()), None);
        viewers.choose(Group::Main, None).unwrap();
        viewers.send_picture(Group::Main, mark("Ana").as_ref(), &picture(1, true, &[1]));
        assert!(to_owner.try_recv().is_err());
        send(&viewers, 2, true);
        assert!(to_owner.try_recv().is_ok());
        assert_eq!(viewers.choose(Group::Own(ben.id, Format::H264), None), None);
        assert!(
            viewers
                .choose(Group::Own(ben.id, Format::H264), mark("Ben").as_ref())
                .unwrap()
                .whole
        );
    }

    #[test]
    fn limits_hold_and_only_for_who_wants_them() {
        let viewers = nobody();
        let (limited, _messages) = join(&viewers);
        viewers.limit(limited.id, 2_000);
        let rate = |group| viewers.choose(group, None).unwrap().kilobits_per_second;
        assert!(!have_slow(&viewers));
        assert_eq!(rate(Group::Main), 2_000);
        let (other, _other_messages) = join(&viewers);
        assert!(have_slow(&viewers));
        assert_eq!((rate(SLOW_GROUP), rate(Group::Main)), (2_000, 5_000));
        drop(other);
        assert!(!have_slow(&viewers));
        assert_eq!(rate(Group::Main), 2_000);
    }

    #[test]
    fn video_is_as_each_person_wants_it() {
        let viewers = nobody();
        let (saving, _messages) = join(&viewers);
        let (ideal, most) = (2_000, 3_000);
        viewers.want_video(saving.id, VideoRate { ideal, most });
        let rates = |group| {
            let next = viewers.choose(group, None).unwrap();
            (next.kilobits_per_second, next.most)
        };
        assert_eq!(rates(Group::Main), (2_000, 3_000));
        // Nobody else gets less because of that.
        let (_other, _other_messages) = join(&viewers);
        assert!(have_slow(&viewers));
        assert_eq!(rates(SLOW_GROUP), (2_000, 3_000));
        assert_eq!(rates(Group::Main).0, 5_000);
        viewers.allow_video(Some(1_000));
        assert_eq!(rates(Group::Main), (1_000, 1_000));
    }

    #[test]
    fn people_hear_what_lowers_the_quality() {
        let viewers = nobody();
        let (someone, mut messages) = join(&viewers);
        viewers.encodes_on_gpu(true);
        viewers.have_missed_one(Group::Main);
        let mut hears = |kilobits_per_second, limit, missed| {
            viewers.tell_quality(someone.id);
            let quality = Quality {
                kilobits_per_second,
                limit,
                on_gpu: true,
                missed,
                processor: None,
                graphics: None,
            };
            let expected = ToClient::Quality(quality).to_bytes();
            assert_eq!(*messages.try_recv().unwrap(), *expected);
        };
        hears(5_000, Limit::Nothing, 1);
        viewers.limit(someone.id, 2_000);
        hears(2_000, Limit::Person, 0);
    }

    #[test]
    fn the_fastest_screen_counts_if_the_gpu_and_the_connection_can_follow() {
        let viewers = nobody();
        let rates = || (viewers.screen_rate(), viewers.drawing_rate());
        assert_eq!(rates(), (60, 60));
        let (ana, _to_ana) = join(&viewers);
        let (ben, _to_ben) = join(&viewers);
        viewers.has_screen(ana.id, 144);
        viewers.has_screen(ben.id, 30);
        assert_eq!(rates(), (60, 60));
        viewers.encodes_on_gpu(true);
        assert_eq!(rates(), (144, 144));

        // Programs don't see that the monitor changes each time that a connection gets worse.
        viewers.limit(ana.id, 5_000);
        assert_eq!(rates(), (144, 60));
        viewers.limit(ana.id, 0);
        viewers.has_screen(ana.id, 1000);
        assert_eq!(rates(), (240, 240));
        drop(ana);
        assert_eq!(rates(), (60, 60));
    }

    #[tokio::test]
    async fn someone_can_have_less_data_than_others() {
        let viewers = nobody();
        let (less, mut to_less) = join(&viewers);
        viewers.want_less_data(less.id, true);
        assert!(viewers.choose(Group::Main, None).unwrap().only_data);
        let (_all, mut to_all) = join(&viewers);
        // The new list of people.
        let _ = to_less.try_recv();
        assert!(!viewers.choose(Group::Main, None).unwrap().only_data);
        send(&viewers, 1, true);
        assert!(to_less.try_recv().unwrap().len() < 500);
        assert!(to_all.try_recv().unwrap().len() > 1000);

        // There is nothing in this for the first one, who doesn't miss it either.
        viewers.choose(Group::Main, None).unwrap();
        viewers.send_picture(Group::Main, None, &picture(2, false, &[]));
        assert!(to_less.try_recv().is_err() && to_all.try_recv().is_ok());
        assert_eq!(viewers.whole_needed(Group::Main), Some(false));

        // Asking all the time doesn't make the video worse for the others.
        viewers.want_less_data(less.id, false);
        assert_eq!(viewers.whole_needed(Group::Main), Some(false));
        tokio::time::sleep(WHOLE_PAUSE).await;
        viewers.arrived(less.id, 2, None, Duration::ZERO);
        assert_eq!(viewers.whole_needed(Group::Main), Some(true));
    }

    #[test]
    fn leaving_and_getting_stuck_both_remove_someone() {
        let viewers = nobody();
        let (joined, _messages) = join(&viewers);
        drop(joined);
        assert_eq!(viewers.whole_needed(Group::Main), None);

        let (_stuck, _messages) = join(&viewers);
        for _ in 0..=WAITING {
            viewers.send_cursor(message());
        }
        assert_eq!(viewers.whole_needed(Group::Main), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_the_owner_speaks_and_only_while_an_app_records() {
        let viewers = nobody();
        let (owner, mut to_owner) = join(&viewers);
        let guest = Grant {
            access: fae_protocol::Access::Control,
            ..Grant::owner()
        };
        let (guest, mut to_guest) = viewers.join(guest, Client::default(), None);
        while to_owner.try_recv().is_ok() || to_guest.try_recv().is_ok() {}
        viewers.speak(owner.id, 1, b"early");
        viewers.want_microphone("Recorder");
        let wants = ToClient::WantMicrophone("Recorder").to_bytes();
        assert_eq!(*to_owner.try_recv().unwrap(), *wants);
        assert!(to_guest.try_recv().is_err());
        viewers.speak(owner.id, 2, b"hello");
        viewers.speak(guest.id, 3, b"me too");
        viewers.speak(owner.id, 4, &[0; 5000]);
        let heard = viewers.take_voices();
        assert_eq!(heard.len(), 1);
        assert_eq!((heard[0].person, heard[0].number), (owner.id, 2));
        viewers.want_microphone("");
        viewers.speak(owner.id, 5, b"late");
        assert!(viewers.take_voices().is_empty());
    }
}
