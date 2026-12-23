//! What people show each other over the desktop: where they point, and what they draw. The apps
//! in the desktop never see it.
//!
//! It goes out together a few times a second, however much someone sends. So nobody can fill the
//! connections of others with it.

use super::{List, Viewers};
use crate::desktop::policies::Action;
use fae_protocol::{Access, Line, Point, Shown, ToClient};
use std::time::Duration;

/// As often as movement still looks smooth.
const PAUSE: Duration = Duration::from_millis(33);

/// How many points all drawings together can have.
const MOST_POINTS: usize = 50_000;

/// All drawings, and what the others don't know yet.
#[derive(Default)]
pub(super) struct Drawings {
    lines: Vec<Drawn>,
    /// Who removed drawings, and whose. Zero for everyone's.
    cleared: Vec<(u64, u64)>,
}

struct Drawn {
    line: Line,
    /// How many of its points the others have.
    sent: usize,
}

impl Drawn {
    fn part(&self, from: usize, to: usize) -> Option<Line> {
        (from < to).then(|| Line {
            person: self.line.person,
            starts: from == 0,
            points: self.line.points[from..to].to_vec(),
        })
    }
}

impl Drawings {
    /// Returns whether there was room for it.
    fn add(&mut self, new: Line) -> bool {
        let all: usize = self.lines.iter().map(|drawn| drawn.line.points.len()).sum();
        if new.points.is_empty() || all + new.points.len() > MOST_POINTS {
            return false;
        }
        let mut lines = self.lines.iter_mut();
        let last = lines.rfind(|drawn| drawn.line.person == new.person);
        match last {
            Some(drawn) if !new.starts => drawn.line.points.extend(new.points),
            _ => self.lines.push(Drawn { line: new, sent: 0 }),
        }
        true
    }

    pub fn clear(&mut self, by: u64, whose: u64) {
        let before = self.lines.len();
        self.lines
            .retain(|drawn| whose != 0 && drawn.line.person != whose);
        if self.lines.len() < before {
            self.cleared.push((by, whose));
        }
    }
}

impl List {
    /// What everyone else has already, for someone who has just come.
    pub(super) fn shown(&self) -> Option<ToClient<'static>> {
        let lines = self.drawings.lines.iter();
        let lines: Vec<_> = lines
            .filter_map(|drawn| drawn.part(0, drawn.sent))
            .collect();
        (!lines.is_empty()).then(|| {
            ToClient::Shown(Shown {
                lines,
                ..Shown::default()
            })
        })
    }

    /// Sends everyone what is new from the others.
    fn show(&mut self) {
        let Drawings { lines, cleared } = &mut self.drawings;
        let new = lines.iter();
        let new = new.filter_map(|drawn| drawn.part(drawn.sent, drawn.line.points.len()));
        let new: Vec<_> = new.collect();
        for drawn in lines {
            drawn.sent = drawn.line.points.len();
        }
        let cleared = std::mem::take(cleared);
        let moved = self.viewers.iter_mut();
        let moved = moved.filter_map(|viewer| Some((viewer.id, viewer.moved_to.take()?)));
        let moved: Vec<_> = moved.collect();
        for viewer in &self.viewers {
            // They know what they do themselves.
            let others = |person: &u64| *person != viewer.id;
            let shown = Shown {
                cleared: cleared
                    .iter()
                    .filter(|(by, _)| others(by))
                    .map(|(_, whose)| *whose)
                    .collect(),
                lines: new
                    .iter()
                    .filter(|line| others(&line.person))
                    .cloned()
                    .collect(),
                pointers: moved
                    .iter()
                    .filter(|(person, _)| others(person))
                    .copied()
                    .collect(),
            };
            if shown != Shown::default() {
                viewer.tell(&ToClient::Shown(shown));
            }
        }
    }
}

impl Viewers {
    /// Sends what people show, as long as the desktop runs.
    pub async fn keep_showing(self) {
        loop {
            self.shows.notified().await;
            self.list().show();
            tokio::time::sleep(PAUSE).await;
        }
    }

    pub fn point(&self, id: u64, place: Point) {
        if let Some(viewer) = self.list().find_mut(id) {
            viewer.moved_to = Some(place);
        }
        self.shows.notify_one();
    }

    pub fn draw(&self, id: u64, line: Line) {
        let mut list = self.list();
        let List {
            viewers, drawings, ..
        } = &mut *list;
        let Some(viewer) = viewers.iter_mut().find(|viewer| viewer.id == id) else {
            return;
        };
        if !viewer.member.may_draw {
            if self.deny_action(viewer, Action::Draw) {
                let reason = "You don't have permission to draw on this desktop";
                viewer.tell(&ToClient::Blocked(reason));
            }
            return;
        }
        viewer.moved_to = line.points.last().copied().or(viewer.moved_to);
        let starts = line.starts;
        // Only once for each line.
        if !drawings.add(Line { person: id, ..line }) && starts {
            let reason = "There are too many drawings. Clear them to draw more";
            viewer.tell(&ToClient::Blocked(reason));
        }
        drop(list);
        self.shows.notify_one();
    }

    /// Removes someone's drawings, or everyone's for the owner.
    pub fn clear_drawings(&self, id: u64) {
        let mut list = self.list();
        let is_owner = list
            .find(id)
            .is_some_and(|viewer| viewer.member.who.access == Access::Owner);
        list.drawings.clear(id, if is_owner { 0 } else { id });
        drop(list);
        self.shows.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::nobody_with;
    use super::*;
    use crate::desktop::keys::Grant;
    use crate::desktop::policies::Policies;
    use fae_protocol::Received;
    use std::sync::Arc;
    use tokio::sync::mpsc;

    fn line(starts: bool, points: &[i32]) -> Line {
        Line {
            person: 99,
            starts,
            points: points.iter().map(|&x| Point { x, y: 0 }).collect(),
        }
    }

    async fn shown(messages: &mut mpsc::Receiver<Arc<[u8]>>) -> Vec<Shown> {
        let mut all = Vec::new();
        while let Ok(message) = messages.try_recv() {
            let message: Received = fae_protocol::receive(&mut &*message)
                .await
                .unwrap()
                .unwrap();
            if let Ok(Some(ToClient::Shown(shown))) = message.to_client() {
                all.push(shown);
            }
        }
        all
    }

    #[tokio::test]
    async fn others_see_drawings_until_they_are_cleared() {
        let viewers = nobody_with(Policies::standard());
        let guest = |name| Grant::guest(name, Access::Watching).unwrap();
        let (owner, mut to_owner) = viewers.join(Grant::owner(), None, None);
        let (ana, mut to_ana) = viewers.join(guest("Ana"), None, None);
        viewers.draw(ana.id, line(true, &[1, 2]));
        viewers.draw(ana.id, line(false, &[3]));
        viewers.list().show();
        viewers.draw(ana.id, line(false, &[4]));
        let as_ana = |line| Line {
            person: ana.id,
            ..line
        };
        // Someone who comes now gets the rest with everyone else.
        let (bo, mut to_bo) = viewers.join(guest("Bo"), None, None);
        viewers.list().show();
        for messages in [&mut to_owner, &mut to_bo] {
            let lines: Vec<_> = shown(messages).await.into_iter().map(|s| s.lines).collect();
            let expected = [line(true, &[1, 2, 3]), line(false, &[4])];
            assert_eq!(lines, expected.map(|line| vec![as_ana(line)]));
        }
        assert_eq!(shown(&mut to_ana).await, []);

        // Guests only clear their own.
        viewers.clear_drawings(bo.id);
        viewers.list().show();
        assert_eq!(shown(&mut to_owner).await, []);
        viewers.clear_drawings(owner.id);
        viewers.list().show();
        assert_eq!(shown(&mut to_ana).await[0].cleared, [0]);
        assert_eq!(shown(&mut to_owner).await, []);

        viewers.draw(ana.id, line(true, &vec![0; MOST_POINTS + 1]));
        assert!(viewers.list().drawings.lines.is_empty());
        viewers.draw(ana.id, line(true, &[1]));
        drop(ana);
        assert!(viewers.list().drawings.lines.is_empty());
    }

    #[tokio::test]
    async fn everyone_sees_where_others_point() {
        let viewers = nobody_with(Policies::standard());
        let (one, mut to_one) = viewers.join(Grant::owner(), None, None);
        let (_two, mut to_two) = viewers.join(Grant::owner(), None, None);
        for x in 0..1000 {
            viewers.point(one.id, Point { x, y: 0 });
        }
        viewers.list().show();
        viewers.list().show();
        assert_eq!(shown(&mut to_one).await, []);
        let seen = shown(&mut to_two).await;
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].pointers, [(one.id, Point { x: 999, y: 0 })]);
    }
}
