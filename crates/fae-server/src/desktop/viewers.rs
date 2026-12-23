//! Everyone who is connected to a desktop, and what each of them may be sent next.

use super::Size;
use super::rate::Rate;
use super::timing::Timing;
use calloop::ping::Ping;
use fae_protocol::{Picture, ToClient};
use std::cell::LazyCell;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;
use tokio::sync::mpsc;

/// How many messages may wait for a connection. One that falls further behind is stuck.
const WAITING: usize = 256;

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
    viewers: Vec<Viewer>,
    /// The current cursor, for people who join later.
    cursor: Option<Arc<[u8]>>,
}

struct Viewer {
    id: u64,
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

impl Viewer {
    fn is_ready(&self, now: Instant) -> bool {
        let oldest = self.on_the_way.front();
        oldest.is_none_or(|sent| !self.rate.is_late(now.duration_since(sent.at)))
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
        for viewer in list.viewers.extract_if(.., |viewer| viewer.id == self.id) {
            let rate = viewer.rate.kilobits_per_second / 1000;
            log!("Sending and confirming: {}", viewer.arriving);
            log!("The connection carried up to {rate} Mbit/s");
        }
    }
}

impl Viewers {
    /// `wake` is used when someone may be able to take a picture again.
    pub fn new(size: Size, wake: Ping) -> Self {
        let list = Arc::new(Mutex::new(List {
            size,
            next: 0,
            viewers: Vec::new(),
            cursor: None,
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
    pub fn join(&self) -> (Joined, mpsc::Receiver<Arc<[u8]>>) {
        let (messages, to_send) = mpsc::channel(WAITING);
        let mut list = self.list();
        let id = list.next;
        list.next += 1;
        if let Some(cursor) = &list.cursor {
            let _ = messages.try_send(Arc::clone(cursor));
        }
        list.viewers.push(Viewer {
            id,
            messages,
            on_the_way: VecDeque::new(),
            rate: Rate::new(Instant::now()),
            arriving: Timing::default(),
            is_next: false,
            needs_whole: true,
            wants_less: false,
        });
        drop(list);
        self.wake();
        let viewers = self.clone();
        (Joined { id, viewers }, to_send)
    }

    /// Whether someone can take a picture now, and whether one of them needs a whole one.
    /// None if nobody can.
    pub fn whole_needed(&self) -> Option<bool> {
        let now = Instant::now();
        let list = self.list();
        let mut ready = list.viewers.iter().filter(|v| v.is_ready(now)).peekable();
        ready.peek()?;
        Some(ready.any(|viewer| viewer.needs_whole))
    }

    /// Decides who gets the next picture. None if nobody can take one now.
    pub fn choose(&self) -> Option<Next> {
        let now = Instant::now();
        let mut list = self.list();
        for viewer in &mut list.viewers {
            viewer.is_next = viewer.is_ready(now);
        }
        let next = || list.viewers.iter().filter(|viewer| viewer.is_next);
        // Everyone gets the same video. Its quality suits the best connection, and the
        // others get fewer pictures.
        let rate = next().map(|viewer| viewer.rate.kilobits_per_second).max()?;
        Some(Next {
            whole: next().any(|viewer| viewer.needs_whole),
            kilobits_per_second: rate,
            only_data: next().all(|viewer| viewer.wants_less),
        })
    }

    /// Sends a picture to those that `choose` chose. Everyone else needs a whole one next.
    pub fn send_picture(&self, picture: &Picture) {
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
        self.list().viewers.retain_mut(|viewer| {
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
        list.viewers
            .retain(|viewer| viewer.messages.try_send(Arc::clone(&message)).is_ok());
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

    fn send(viewers: &Viewers, number: u64, whole: bool) {
        viewers.choose().unwrap();
        viewers.send_picture(&picture(number, whole, &[1, 2, 3]));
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
        assert_eq!(viewers.whole_needed(), None);
        let (_joined, mut sent) = viewers.join();
        assert_eq!(viewers.whole_needed(), Some(true));
        send(&viewers, 1, false);
        assert!(sent.try_recv().is_err());
        send(&viewers, 2, true);
        assert!(sent.try_recv().is_ok());
        assert_eq!(viewers.whole_needed(), Some(false));
    }

    #[test]
    fn a_slow_viewer_holds_up_nobody_and_catches_up() {
        let viewers = nobody();
        let (slow, _slow_messages) = viewers.join();
        let (fast, _fast_messages) = viewers.join();
        send(&viewers, 1, true);
        viewers.received(fast.id, 1);
        std::thread::sleep(Duration::from_millis(70));

        assert_eq!(viewers.whole_needed(), Some(false));
        send(&viewers, 2, false);
        viewers.received(fast.id, 2);
        viewers.received(slow.id, 1);
        assert_eq!(viewers.whole_needed(), Some(true));
    }

    #[test]
    fn someone_can_have_less_data_than_others() {
        let viewers = nobody();
        let (less, mut to_less) = viewers.join();
        viewers.want_less_data(less.id, true);
        assert!(viewers.choose().unwrap().only_data);
        let (_all, mut to_all) = viewers.join();
        assert!(!viewers.choose().unwrap().only_data);
        send(&viewers, 1, true);
        assert!(to_less.try_recv().unwrap().len() < 500);
        assert!(to_all.try_recv().unwrap().len() > 1000);

        // There is nothing in this for the first one, who doesn't miss it either.
        viewers.choose().unwrap();
        viewers.send_picture(&picture(2, false, &[]));
        assert!(to_less.try_recv().is_err() && to_all.try_recv().is_ok());
        assert_eq!(viewers.whole_needed(), Some(false));

        viewers.want_less_data(less.id, false);
        assert_eq!(viewers.whole_needed(), Some(true));
    }

    #[test]
    fn leaving_and_getting_stuck_both_remove_someone() {
        let viewers = nobody();
        let (joined, _messages) = viewers.join();
        drop(joined);
        assert_eq!(viewers.whole_needed(), None);

        let (_stuck, _messages) = viewers.join();
        for _ in 0..=WAITING {
            viewers.send_cursor(message());
        }
        assert_eq!(viewers.whole_needed(), None);
    }
}
