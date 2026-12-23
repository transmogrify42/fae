//! Everyone who is connected to a desktop, and what each of them may be sent next.

use super::Size;
use super::keys::Grant;
use super::rate::Rate;
use super::timing::Timing;
use calloop::ping::Ping;
use fae_protocol::link::Secret;
use fae_protocol::{Access, LARGEST_TEXT, Person, Picture, ToClient};
use std::cell::LazyCell;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;
use tokio::sync::mpsc;

/// How many messages may wait for a connection. One that falls further behind is stuck.
const WAITING: usize = 256;

/// Everyone in a group gets the same video. Its quality suits the best connection in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Group {
    /// Usually everyone.
    Main,
    /// Those whose connection is much worse than the best one. Pictures for that would hold
    /// theirs up for seconds.
    Slow,
}

/// A viewer that can't keep up belongs to the slow ones if its connection carries at most
/// this share of what the best one does. With the second share it can go back.
const SLOW: f64 = 0.5;
const GOOD: f64 = 0.75;

/// The people connected to one desktop. Copies share the same list.
#[derive(Clone)]
pub struct Viewers {
    list: Arc<Mutex<List>>,
    wake: Ping,
}

struct List {
    /// The desktop's size.
    size: Size,
    next: u64,
    /// The last picture's number. The groups share these, because people can change theirs.
    number: u64,
    viewers: Vec<Viewer>,
    /// The current cursor, for people who join later.
    cursor: Option<Arc<[u8]>>,
    /// The number of whoever typed or clicked last. Zero for nobody.
    typist: u64,
}

struct Viewer {
    id: u64,
    who: Grant,
    /// What they came with, or can come back with. The same person can use it twice.
    token: Option<Secret>,
    group: Group,
    messages: mpsc::Sender<Arc<[u8]>>,
    /// Pictures on their way, oldest first.
    on_the_way: VecDeque<Sent>,
    rate: Rate,
    arriving: Timing,
    /// Gets the picture that is being encoded.
    is_next: bool,
    /// Has missed a picture, so the next one must be whole.
    needs_whole: bool,
    /// Gets only `Picture::data`.
    wants_less: bool,
    /// The most that this person allows, in kilobits per second. Zero for no limit.
    limit: u32,
}

struct Sent {
    number: u64,
    bytes: usize,
    at: Instant,
}

/// What the next picture has to be like.
#[derive(Debug, PartialEq)]
pub struct Next {
    /// Whether it must be possible to decode it without the ones before it.
    pub whole: bool,
    pub kilobits_per_second: u32,
    /// Everyone who gets it wants only `Picture::data`.
    pub only_data: bool,
}

const TOO_LARGE: &str = "The text is too large for the clipboard, which takes up to 1 MiB";

/// Without a rule that says otherwise, only the owner may.
fn may_use_clipboard(access: Access) -> bool {
    access == Access::Owner
}

impl Viewer {
    fn is_ready(&self, now: Instant) -> bool {
        let oldest = self.on_the_way.front();
        oldest.is_none_or(|sent| !self.rate.is_late(now.duration_since(sent.at)))
    }

    fn kilobits_per_second(&self) -> u32 {
        let rate = self.rate.kilobits_per_second;
        if self.limit > 0 {
            rate.min(self.limit)
        } else {
            rate
        }
    }

    fn join(&mut self, group: Group) {
        self.group = group;
        self.is_next = false;
        self.needs_whole = true;
    }

    /// Whether this is the one with that number, or came with the same token.
    fn is_same(&self, id: u64, token: Option<Secret>) -> bool {
        self.id == id || (token.is_some() && self.token == token)
    }
}

impl List {
    fn find(&self, id: u64) -> Option<&Viewer> {
        self.viewers.iter().find(|viewer| viewer.id == id)
    }

    fn people(&self, you: Option<u64>) -> Vec<Person<'_>> {
        let people = self.viewers.iter().map(|viewer| Person {
            number: viewer.id,
            name: viewer.who.name.as_str().into(),
            access: viewer.who.access,
            is_you: you == Some(viewer.id),
        });
        people.collect()
    }

    /// Removes those who are stuck, for whom this returns false.
    fn keep(&mut self, is_fine: impl FnMut(&mut Viewer) -> bool) {
        let before = self.viewers.len();
        self.viewers.retain_mut(is_fine);
        if self.viewers.len() < before {
            self.announce();
        }
    }

    /// Tells everyone who is connected now.
    fn announce(&self) {
        for viewer in &self.viewers {
            let people = ToClient::People(self.people(Some(viewer.id)));
            // Someone who is stuck gets removed when there is something to show.
            let _ = viewer.messages.try_send(people.to_bytes().into());
        }
    }

    /// The rate of the best connection in the main group.
    fn best(&self) -> Option<f64> {
        let main = self.viewers.iter().filter(|v| v.group == Group::Main);
        main.map(|viewer| viewer.kilobits_per_second().into())
            .reduce(f64::max)
    }

    /// Brings slow viewers back whose connection is as good as the others now, and takes
    /// those away who don't allow as much as the others get.
    fn sort(&mut self) {
        let best = self.best().unwrap_or(0.0);
        for viewer in &mut self.viewers {
            let is_limited = viewer.limit > 0 && f64::from(viewer.limit) < best;
            if is_limited {
                if viewer.group == Group::Main {
                    viewer.join(Group::Slow);
                }
                continue;
            }
            let needed = best * GOOD;
            if viewer.group == Group::Slow && f64::from(viewer.kilobits_per_second()) >= needed {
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
            let rate = viewer.rate.kilobits_per_second / 1000;
            log!("Sending and confirming: {}", viewer.arriving);
            log!("The connection carried up to {rate} Mbit/s");
            log!("{} left", viewer.who.name);
            list.announce();
        }
    }
}

impl Viewers {
    /// `wake` is used when someone may be able to take a picture again.
    pub fn new(size: Size, wake: Ping) -> Self {
        let list = Arc::new(Mutex::new(List {
            size,
            // Zero is nobody.
            next: 1,
            number: 0,
            viewers: Vec::new(),
            cursor: None,
            typist: 0,
        }));
        Self { list, wake }
    }

    pub fn size(&self) -> Size {
        self.list().size
    }

    pub fn set_size(&self, size: Size) {
        self.list().size = size;
    }

    pub fn wake(&self) {
        self.wake.ping();
    }

    fn list(&self) -> MutexGuard<'_, List> {
        self.list.lock().expect("nothing panics while holding it")
    }

    /// Adds someone, and returns the messages to send them.
    pub fn join(&self, who: Grant, token: Option<Secret>) -> (Joined, mpsc::Receiver<Arc<[u8]>>) {
        let (messages, to_send) = mpsc::channel(WAITING);
        let mut list = self.list();
        let id = list.next;
        list.next += 1;
        if let Some(cursor) = &list.cursor {
            let _ = messages.try_send(Arc::clone(cursor));
        }
        log!("{} joined, with this access: {:?}", who.name, who.access);
        list.viewers.push(Viewer {
            id,
            who,
            token,
            group: Group::Main,
            messages,
            on_the_way: VecDeque::new(),
            rate: Rate::new(Instant::now()),
            arriving: Timing::default(),
            is_next: false,
            needs_whole: true,
            wants_less: false,
            limit: 0,
        });
        list.announce();
        drop(list);
        self.wake();
        let viewers = self.clone();
        (Joined { id, viewers }, to_send)
    }

    /// Everyone who is connected, as a message.
    pub fn people(&self) -> Vec<u8> {
        ToClient::People(self.list().people(None)).to_bytes()
    }

    /// What someone may do now. None if they were removed.
    pub fn access(&self, id: u64) -> Option<Access> {
        self.list().find(id).map(|viewer| viewer.who.access)
    }

    /// What to call someone in the log.
    pub fn name(&self, id: u64) -> String {
        let list = self.list();
        list.find(id)
            .map_or_else(|| format!("Viewer {id}"), |viewer| viewer.who.name.clone())
    }

    pub fn has_owner(&self) -> bool {
        let list = self.list();
        let mut viewers = list.viewers.iter();
        viewers.any(|viewer| viewer.who.access == Access::Owner)
    }

    /// Changes what someone may do. Nobody becomes an owner like this, or stops being one.
    /// Returns their token, if this did something and they have one.
    pub fn set_access(&self, id: u64, access: Access) -> Option<Secret> {
        let mut list = self.list();
        let found = list.find(id)?;
        let had = found.who.access;
        if access == had || access == Access::Owner || had == Access::Owner {
            return None;
        }
        let token = found.token;
        for viewer in list.viewers.iter_mut().filter(|v| v.is_same(id, token)) {
            viewer.who.access = access;
            log!("{} now has this access: {access:?}", viewer.who.name);
        }
        list.announce();
        token
    }

    /// Ends someone's connections, and tells them why. Returns their token, if they have one.
    pub fn remove(&self, id: u64) -> Option<Secret> {
        let mut list = self.list();
        let token = list.find(id)?.token;
        let removed: Vec<_> = list
            .viewers
            .extract_if(.., |viewer| viewer.is_same(id, token))
            .collect();
        for viewer in removed {
            log!("{} was removed", viewer.who.name);
            let ended = ToClient::Ended("The owner of this desktop has ended your connection");
            let _ = viewer.messages.try_send(ended.to_bytes().into());
        }
        list.announce();
        token
    }

    /// Notes who typed last, and returns whether that is someone else than before.
    pub fn types(&self, id: u64) -> bool {
        std::mem::replace(&mut self.list().typist, id) != id
    }

    /// Whether nobody else has typed since this person did, if anyone ever has.
    pub fn is_typist(&self, id: u64) -> bool {
        [0, id].contains(&self.list().typist)
    }

    /// Gives text that was copied in the desktop to those who may have it. None if it is too
    /// large. Someone who may not have it hears that only if it can have been them who copied
    /// it.
    pub fn copy_out(&self, text: Option<&str>) {
        let list = self.list();
        let allowed = match text {
            Some(text) => ToClient::Clipboard(text),
            None => ToClient::Blocked(TOO_LARGE),
        };
        let allowed: Arc<[u8]> = allowed.to_bytes().into();
        for viewer in &list.viewers {
            if may_use_clipboard(viewer.who.access) {
                if let Some(text) = text {
                    log!("{} copies {} bytes of text", viewer.who.name, text.len());
                }
                let _ = viewer.messages.try_send(Arc::clone(&allowed));
            } else if viewer.id == list.typist {
                log!("{} may not copy text", viewer.who.name);
                let blocked =
                    ToClient::Blocked("The owner of this desktop doesn't let you copy out");
                let _ = viewer.messages.try_send(blocked.to_bytes().into());
            }
        }
    }

    /// Whether this person may bring text along. If not, this tells them.
    pub fn may_paste(&self, id: u64, size: usize) -> bool {
        let list = self.list();
        let Some(viewer) = list.find(id) else {
            return false;
        };
        let name = &viewer.who.name;
        let reason = if !may_use_clipboard(viewer.who.access) {
            "The owner of this desktop doesn't let you paste into it"
        } else if size > LARGEST_TEXT {
            TOO_LARGE
        } else {
            if size > 0 {
                log!("{name} pastes {size} bytes of text");
            }
            return true;
        };
        log!("{name} may not paste text: {reason}");
        let _ = viewer
            .messages
            .try_send(ToClient::Blocked(reason).to_bytes().into());
        false
    }

    /// Asks someone for the text that they have copied. Fails if they aren't there, or aren't
    /// allowed any more.
    pub fn want_clipboard(&self, id: u64) -> bool {
        let list = self.list();
        let viewer = list.find(id);
        viewer
            .filter(|viewer| may_use_clipboard(viewer.who.access))
            .is_some_and(|viewer| {
                let message = ToClient::WantClipboard.to_bytes();
                viewer.messages.try_send(message.into()).is_ok()
            })
    }

    /// Whether some need a video of their own, because their connection is much worse than
    /// that of others.
    pub fn have_slow(&self) -> bool {
        let mut list = self.list();
        list.sort();
        list.viewers.iter().any(|v| v.group == Group::Slow)
    }

    /// Whether someone in the group can take a picture now, and whether one of them needs a
    /// whole one. None if nobody can.
    pub fn whole_needed(&self, group: Group) -> Option<bool> {
        let now = Instant::now();
        let list = self.list();
        let ready = |v: &&Viewer| v.group == group && v.is_ready(now);
        let mut ready = list.viewers.iter().filter(ready).peekable();
        ready.peek()?;
        Some(ready.any(|viewer| viewer.needs_whole))
    }

    /// Decides who in the group gets the next picture. None if nobody can take one now.
    pub fn choose(&self, group: Group) -> Option<Next> {
        let now = Instant::now();
        let mut list = self.list();
        for viewer in list.viewers.iter_mut().filter(|v| v.group == group) {
            viewer.is_next = viewer.is_ready(now);
        }
        let next = |viewer: &&Viewer| viewer.group == group && viewer.is_next;
        let next = || list.viewers.iter().filter(next);
        let rate = next().map(Viewer::kilobits_per_second).max()?;
        // In the main group nobody has a limit below that.
        let limits = next().map(|viewer| viewer.limit).filter(|&limit| limit > 0);
        let rate = limits.fold(rate, u32::min);
        let next = Next {
            whole: next().any(|viewer| viewer.needs_whole),
            kilobits_per_second: rate,
            only_data: next().all(|viewer| viewer.wants_less),
        };
        Some(next)
    }

    /// The number for another picture. It is higher than all before.
    pub fn next_number(&self) -> u64 {
        let mut list = self.list();
        list.number += 1;
        list.number
    }

    /// Sends a picture to those in the group that `choose` chose. The rest of it needs a
    /// whole one next.
    pub fn send_picture(&self, group: Group, picture: &Picture) {
        let Picture {
            number,
            whole,
            width,
            height,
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
        let too_slow = list.best().map_or(0.0, |best| best * SLOW);
        list.keep(|viewer| {
            if viewer.group != group {
                return true;
            }
            let rate = f64::from(viewer.kilobits_per_second());
            if group == Group::Main && !viewer.is_next && rate <= too_slow {
                viewer.join(Group::Slow);
                return true;
            }
            if !viewer.is_next || (viewer.needs_whole && !whole) {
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
            viewer.on_the_way.push_back(Sent {
                number,
                bytes: message.len(),
                at: now,
            });
            viewer.messages.try_send(Arc::clone(message)).is_ok()
        });
    }

    pub fn send_cursor(&self, message: Arc<[u8]>) {
        let mut list = self.list();
        list.keep(|viewer| viewer.messages.try_send(Arc::clone(&message)).is_ok());
        list.cursor = Some(message);
    }

    /// Notes that a viewer has this picture and all before it.
    pub fn received(&self, id: u64, number: u64) {
        let mut list = self.list();
        let Some(viewer) = list.viewers.iter_mut().find(|v| v.id == id) else {
            return;
        };
        let now = Instant::now();
        while let Some(sent) = viewer.on_the_way.pop_front_if(|sent| sent.number <= number) {
            let took = now.duration_since(sent.at);
            viewer.rate.arrived(sent.bytes, took, now);
            viewer.arriving.add(took);
        }
        drop(list);
        self.wake();
    }

    pub fn start_over(&self, id: u64) {
        let mut list = self.list();
        if let Some(viewer) = list.viewers.iter_mut().find(|v| v.id == id) {
            viewer.needs_whole = true;
        }
        drop(list);
        self.wake();
    }

    pub fn want_less_data(&self, id: u64, less: bool) {
        let mut list = self.list();
        let viewer = list.viewers.iter_mut().find(|v| v.id == id);
        let Some(viewer) = viewer.filter(|viewer| viewer.wants_less != less) else {
            return;
        };
        viewer.wants_less = less;
        // It has to forget, or get, everything else.
        viewer.needs_whole = true;
        drop(list);
        self.wake();
    }

    /// Shows someone that the connection still works. If too much is waiting already, that will
    /// show it.
    pub fn answer(&self, id: u64) {
        if let Some(viewer) = self.list().viewers.iter().find(|v| v.id == id) {
            let _ = viewer.messages.try_send(ToClient::Here.to_bytes().into());
        }
    }

    pub fn limit(&self, id: u64, kilobits_per_second: u32) {
        let mut list = self.list();
        if let Some(viewer) = list.viewers.iter_mut().find(|v| v.id == id) {
            viewer.limit = kilobits_per_second;
        }
    }

    /// Tells everyone that the desktop has ended, and removes them.
    pub fn end(&self, message: Arc<[u8]>) {
        for viewer in self.list().viewers.drain(..) {
            let _ = viewer.messages.try_send(Arc::clone(&message));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Without the list of people, which everyone gets first.
    fn join(viewers: &Viewers) -> (Joined, mpsc::Receiver<Arc<[u8]>>) {
        let (joined, mut messages) = viewers.join(Grant::owner(), None);
        let _ = messages.try_recv();
        (joined, messages)
    }

    fn send(viewers: &Viewers, number: u64, whole: bool) {
        viewers.choose(Group::Main).unwrap();
        viewers.send_picture(Group::Main, &picture(number, whole, &[1, 2, 3]));
    }

    fn picture(number: u64, whole: bool, data: &[u8]) -> Picture<'_> {
        Picture {
            number,
            whole,
            width: 640,
            height: 480,
            data,
            color: &[7; 1000],
            coarse: &[],
            strips: Vec::new(),
            exact: &[],
        }
    }

    fn nobody() -> Viewers {
        let size = "640x480".parse().unwrap();
        Viewers::new(size, calloop::ping::make_ping().unwrap().0)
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
        viewers.received(fast.id, 1);
        std::thread::sleep(Duration::from_millis(70));

        assert_eq!(viewers.whole_needed(Group::Main), Some(false));
        send(&viewers, 2, false);
        viewers.received(fast.id, 2);
        viewers.received(slow.id, 1);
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
            let viewer = list.viewers.iter_mut().find(|v| v.id == id).unwrap();
            viewer.rate.kilobits_per_second = rate;
        };
        set_rate(fast.id, 50_000);
        send(&viewers, 1, true);
        viewers.received(fast.id, 1);
        assert!(!viewers.have_slow());
        assert!(to_slow.try_recv().is_ok() && to_fast.try_recv().is_ok());
        std::thread::sleep(Duration::from_millis(70));
        send(&viewers, 2, false);
        assert!(viewers.have_slow());

        // The first group goes on as if nothing had happened.
        viewers.received(slow.id, 1);
        viewers.received(fast.id, 2);
        assert_eq!(viewers.whole_needed(Group::Main), Some(false));
        assert_eq!(viewers.whole_needed(Group::Slow), Some(true));
        let next = viewers.choose(Group::Slow).unwrap();
        assert!(next.whole && next.kilobits_per_second < 10_000);
        assert!(to_fast.try_recv().is_ok());
        viewers.send_picture(Group::Slow, &picture(3, true, &[1]));
        assert!(to_slow.try_recv().is_ok() && to_fast.try_recv().is_err());

        set_rate(slow.id, 40_000);
        assert!(!viewers.have_slow());
        assert_eq!(viewers.whole_needed(Group::Main), Some(true));

        // The same happens if nobody else is left.
        set_rate(slow.id, 5_000);
        viewers.list().viewers[0].join(Group::Slow);
        assert!(viewers.have_slow());
        drop(fast);
        assert!(!viewers.have_slow());
    }

    #[test]
    fn limits_hold_and_only_for_who_wants_them() {
        let viewers = nobody();
        let (limited, _messages) = join(&viewers);
        viewers.limit(limited.id, 2_000);
        let rate = |group| viewers.choose(group).unwrap().kilobits_per_second;
        assert!(!viewers.have_slow());
        assert_eq!(rate(Group::Main), 2_000);
        let (other, _other_messages) = join(&viewers);
        assert!(viewers.have_slow());
        assert_eq!((rate(Group::Slow), rate(Group::Main)), (2_000, 5_000));
        drop(other);
        assert!(!viewers.have_slow());
        assert_eq!(rate(Group::Main), 2_000);
    }

    #[test]
    fn someone_can_have_less_data_than_others() {
        let viewers = nobody();
        let (less, mut to_less) = join(&viewers);
        viewers.want_less_data(less.id, true);
        assert!(viewers.choose(Group::Main).unwrap().only_data);
        let (_all, mut to_all) = join(&viewers);
        // The new list of people.
        let _ = to_less.try_recv();
        assert!(!viewers.choose(Group::Main).unwrap().only_data);
        send(&viewers, 1, true);
        assert!(to_less.try_recv().unwrap().len() < 500);
        assert!(to_all.try_recv().unwrap().len() > 1000);

        // There is nothing in this for the first one, who doesn't miss it either.
        viewers.choose(Group::Main).unwrap();
        viewers.send_picture(Group::Main, &picture(2, false, &[]));
        assert!(to_less.try_recv().is_err() && to_all.try_recv().is_ok());
        assert_eq!(viewers.whole_needed(Group::Main), Some(false));

        viewers.want_less_data(less.id, false);
        assert_eq!(viewers.whole_needed(Group::Main), Some(true));
    }

    #[test]
    fn an_owner_decides_about_others_but_not_about_owners() {
        let viewers = nobody();
        let guest = Grant::guest("Zo\u{eb}", Access::Watching).unwrap();
        let token = Some([1; 16]);
        let (owner, _to_owner) = viewers.join(Grant::owner(), Some([2; 16]));
        let (one, _to_one) = viewers.join(guest.clone(), token);
        let (same, _to_same) = viewers.join(guest.clone(), token);
        let (other, _to_other) = viewers.join(guest, None);
        let access = || [&owner, &one, &same, &other].map(|who| viewers.access(who.id));
        let [all, control, watching] = [Access::Owner, Access::Control, Access::Watching].map(Some);
        assert_eq!(access(), [all, watching, watching, watching]);
        assert_eq!(viewers.set_access(one.id, Access::Control), token);
        assert_eq!(access(), [all, control, control, watching]);
        assert_eq!(viewers.set_access(one.id, Access::Owner), None);
        assert_eq!(viewers.set_access(owner.id, Access::Watching), None);
        assert_eq!(access(), [all, control, control, watching]);
        assert_eq!(viewers.remove(same.id), token);
        assert_eq!(access(), [all, None, None, watching]);
        assert!(viewers.has_owner());
        drop(owner);
        assert!(!viewers.has_owner());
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
}
