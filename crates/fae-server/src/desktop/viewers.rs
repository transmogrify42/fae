//! Everyone who is connected to a desktop, and what each of them may be sent next.

use calloop::ping::Ping;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// How much later than usual a picture may arrive before a viewer gets no more of them.
/// Sending faster than a connection can carry only adds delay.
const LATE: Duration = Duration::from_millis(50);

/// How many messages may wait for a connection. One that falls further behind is stuck.
const WAITING: usize = 256;

/// The people connected to one desktop. Copies share the same list.
#[derive(Clone)]
pub struct Viewers {
    list: Arc<Mutex<List>>,
    wake: Ping,
}

#[derive(Default)]
struct List {
    next: u64,
    viewers: Vec<Viewer>,
    /// The current cursor, for people who join later.
    cursor: Option<Arc<[u8]>>,
}

struct Viewer {
    id: u64,
    messages: mpsc::Sender<Arc<[u8]>>,
    /// Pictures on their way, oldest first, and when they were sent.
    on_the_way: VecDeque<(u64, Instant)>,
    /// The shortest time that a picture took to arrive and be confirmed.
    fastest: Duration,
    /// Has missed a picture, so the next one must be whole.
    needs_whole: bool,
}

impl Viewer {
    fn is_ready(&self, now: Instant) -> bool {
        let oldest = self.on_the_way.front();
        oldest.is_none_or(|(_, sent)| now.duration_since(*sent) <= self.fastest + LATE)
    }
}

/// Removes a viewer from the list when dropped.
pub struct Joined {
    pub id: u64,
    viewers: Viewers,
}

impl Drop for Joined {
    fn drop(&mut self) {
        self.viewers.list().viewers.retain(|v| v.id != self.id);
    }
}

impl Viewers {
    /// `wake` is used when someone may be able to take a picture again.
    pub fn new(wake: Ping) -> Self {
        let list = Arc::default();
        Self { list, wake }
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
            fastest: Duration::ZERO,
            needs_whole: true,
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

    /// Sends a picture to everyone who can take it. Everyone else needs a whole one next.
    pub fn send_picture(&self, number: u64, whole: bool, message: Arc<[u8]>) {
        let now = Instant::now();
        self.list().viewers.retain_mut(|viewer| {
            if !viewer.is_ready(now) || (viewer.needs_whole && !whole) {
                viewer.needs_whole = true;
                return true;
            }
            viewer.needs_whole = false;
            viewer.on_the_way.push_back((number, now));
            viewer.messages.try_send(Arc::clone(&message)).is_ok()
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
        while let Some((_, sent)) = viewer.on_the_way.pop_front_if(|(n, _)| *n <= number) {
            let took = sent.elapsed();
            if viewer.fastest.is_zero() || took < viewer.fastest {
                viewer.fastest = took;
            }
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

    fn nobody() -> Viewers {
        Viewers::new(calloop::ping::make_ping().unwrap().0)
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
        viewers.send_picture(1, false, message());
        assert!(sent.try_recv().is_err());
        viewers.send_picture(2, true, message());
        assert!(sent.try_recv().is_ok());
        assert_eq!(viewers.whole_needed(), Some(false));
    }

    #[test]
    fn a_slow_viewer_holds_up_nobody_and_catches_up() {
        let viewers = nobody();
        let (slow, _slow_messages) = viewers.join();
        let (fast, _fast_messages) = viewers.join();
        viewers.send_picture(1, true, message());
        viewers.received(fast.id, 1);
        std::thread::sleep(LATE + Duration::from_millis(20));

        assert_eq!(viewers.whole_needed(), Some(false));
        viewers.send_picture(2, false, message());
        viewers.received(fast.id, 2);
        viewers.received(slow.id, 1);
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
