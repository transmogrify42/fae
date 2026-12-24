//! What people show each other over the desktop and on the whiteboard: where they point, and what
//! they draw. The apps in the desktop never see it.
//!
//! It goes out together a few times a second, however much someone sends. So nobody can fill the
//! connections of others with it.

use super::taping::NOBODY;
use super::{List, Viewer, Viewers};
use crate::desktop::policies::Action;
use fae_protocol::{Access, Light, Line, Look, Mark, OnBoard, Point, Pointer, Shown, ToClient};
use std::collections::BTreeMap;
use std::time::Duration;

/// As often as movement still looks smooth.
const PAUSE: Duration = Duration::from_millis(33);

/// How many points all drawings together can have.
const MOST_POINTS: usize = 50_000;

/// How many drawings there can be. Clients turn some of them into many small lines.
const MOST_LINES: usize = 1000;

/// In characters. Longer ones end there.
const LONGEST_TEXT: usize = 500;

/// The part of both that one person can have.
const EACH: usize = 2;

const TOO_MANY: &str = "There are too many drawings. Clear them to draw more";

/// Where people draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Desktop,
    Board,
}

/// All drawings in one place, and what the others don't know yet.
#[derive(Default)]
pub(super) struct Drawings {
    lines: Vec<Drawn>,
    /// Who removed drawings, and whose. Zero for everyone's.
    cleared: Vec<(u64, u64)>,
    /// Who removed their last one, if the others had it.
    undone: Vec<u64>,
    /// Who removed one, and which, if the others had it.
    erased: Vec<(u64, Mark)>,
    /// Where people point now.
    pub(super) moved: BTreeMap<u64, Point>,
    light: Option<Light>,
    /// Who changed it.
    lit_by: Option<u64>,
}

struct Drawn {
    line: Line,
    /// How many of its points the others have.
    sent: usize,
}

impl Drawn {
    fn part(&self, from: usize, to: usize) -> Option<Line> {
        (from < to).then(|| Line {
            starts: from == 0,
            points: self.line.points[from..to].to_vec(),
            text: if from == 0 {
                self.line.text.clone()
            } else {
                String::new()
            },
            ..self.line
        })
    }
}

impl Drawings {
    /// Returns whether there was room for it.
    fn add(&mut self, new: Line) -> bool {
        let is_full = |share, whose: Option<u64>| {
            let lines = self.lines.iter().map(|drawn| &drawn.line);
            let lines = lines.filter(|line| whose.is_none_or(|whose| line.person == whose));
            let (count, points) = lines.fold((0, new.points.len()), |(count, points), line| {
                (count + 1, points + line.points.len())
            });
            count >= MOST_LINES / share && new.starts || points > MOST_POINTS / share
        };
        if new.points.is_empty() || is_full(1, None) || is_full(EACH, Some(new.person)) {
            return false;
        }
        if new.starts {
            self.lines.push(Drawn { line: new, sent: 0 });
        } else {
            // Someone else may have erased it by now.
            let mut lines = self.lines.iter_mut();
            if let Some(drawn) = lines.rfind(|drawn| drawn.line.mark() == new.mark()) {
                drawn.line.points.extend(new.points);
            }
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
        if self
            .light
            .is_some_and(|light| whose == 0 || light.person == whose)
        {
            self.light = None;
            self.lit_by = Some(by);
        }
    }

    fn undo(&mut self, person: u64) {
        let mut lines = self.lines.iter();
        let last = lines.rposition(|drawn| drawn.line.person == person);
        if let Some(last) = last
            && self.lines.remove(last).sent > 0
        {
            self.undone.push(person);
        }
    }

    fn erase(&mut self, by: u64, mark: Mark) {
        let mut lines = self.lines.iter();
        let place = lines.position(|drawn| drawn.line.mark() == mark);
        if let Some(place) = place
            && self.lines.remove(place).sent > 0
        {
            self.erased.push((by, mark));
        }
    }

    /// All that the others have already.
    pub fn all(&self) -> Shown {
        let lines = self.lines.iter();
        Shown {
            lines: lines
                .filter_map(|drawn| drawn.part(0, drawn.sent))
                .collect(),
            light: self.light,
            ..Shown::default()
        }
    }

    /// Whoever asks last has the light. Only they can turn it off like this.
    fn set_light(&mut self, light: Light) {
        let has = self.light.is_some_and(|had| had.person == light.person);
        if light.radius > 0 || has {
            self.light = (light.radius > 0).then_some(light);
            self.lit_by = Some(light.person);
        }
    }
}

/// What has just changed, with whoever did it.
struct News {
    lines: Vec<Line>,
    cleared: Vec<(u64, u64)>,
    undone: Vec<u64>,
    erased: Vec<(u64, Mark)>,
    pointers: Vec<Pointer>,
    light: Option<(u64, Light)>,
}

impl Drawings {
    /// What nobody has heard of yet.
    fn news(&mut self, looks: impl Fn(u64) -> Look) -> News {
        let lines = self.lines.iter();
        let lines = lines.filter_map(|drawn| drawn.part(drawn.sent, drawn.line.points.len()));
        let lines = lines.collect();
        for drawn in &mut self.lines {
            drawn.sent = drawn.line.points.len();
        }
        // None of a person means that there is no light.
        let light = self.light.unwrap_or(Light {
            person: 0,
            place: Point { x: 0, y: 0 },
            radius: 0,
        });
        let moved = std::mem::take(&mut self.moved).into_iter();
        News {
            lines,
            cleared: std::mem::take(&mut self.cleared),
            undone: std::mem::take(&mut self.undone),
            erased: std::mem::take(&mut self.erased),
            pointers: moved
                .map(|(person, place)| Pointer {
                    person,
                    place,
                    look: looks(person),
                })
                .collect(),
            light: self.lit_by.take().map(|by| (by, light)),
        }
    }
}

impl News {
    /// People know what they do themselves.
    fn without(&self, person: u64) -> Shown {
        let from_others = |by: u64| by != person;
        let cleared = self.cleared.iter();
        let undone = self.undone.iter().copied();
        let erased = self.erased.iter();
        let lines = self.lines.iter();
        let pointers = self.pointers.iter().copied();
        Shown {
            cleared: cleared
                .filter(|(by, _)| from_others(*by))
                .map(|(_, whose)| *whose)
                .collect(),
            undone: undone.filter(|who| from_others(*who)).collect(),
            erased: erased
                .filter(|(by, _)| from_others(*by))
                .map(|(_, mark)| *mark)
                .collect(),
            lines: lines
                .filter(|line| from_others(line.person))
                .cloned()
                .collect(),
            pointers: pointers
                .filter(|pointer| from_others(pointer.person))
                .collect(),
            light: self
                .light
                .filter(|(by, _)| from_others(*by))
                .map(|(_, light)| light),
        }
    }
}

impl List {
    /// What is over the desktop already, for someone who has just come.
    pub(super) fn shown(&self) -> Option<ToClient<'static>> {
        let all = self.drawings.all();
        (all != Shown::default()).then_some(ToClient::Shown(all))
    }

    /// Sends everyone what is new from the others.
    pub(super) fn show(&mut self) {
        self.offer_fit();
        let viewers = &self.viewers;
        let looks = |person| {
            let viewer = viewers.iter().find(|viewer| viewer.id == person);
            viewer.map(|viewer| viewer.look).unwrap_or_default()
        };
        let over_desktop = self.drawings.news(looks);
        let on_board = self.board.news(looks);
        let shown = over_desktop.without(NOBODY);
        for viewer in viewers {
            let shown = over_desktop.without(viewer.id);
            if shown != Shown::default() {
                viewer.tell(&ToClient::Shown(shown));
            }
            let shown = on_board.without(viewer.id);
            if viewer.member.may_use_board && shown != Shown::default() {
                viewer.tell(&ToClient::Board(shown));
            }
        }
        if shown != Shown::default() {
            self.tape_shown(&ToClient::Shown(shown));
        }
    }

    fn surface(&mut self, surface: Surface) -> &mut Drawings {
        match surface {
            Surface::Desktop => &mut self.drawings,
            Surface::Board => &mut self.board,
        }
    }

    pub(super) fn is_owner(&self, id: u64) -> bool {
        let viewer = self.find(id);
        viewer.is_some_and(|viewer| viewer.member.who.access == Access::Owner)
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
        self.list().drawings.moved.insert(id, place);
        self.shows.notify_one();
    }

    pub fn point_as(&self, id: u64, look: Look) {
        if let Some(viewer) = self.list().find_mut(id) {
            viewer.look = look;
        }
    }

    /// What someone does on the whiteboard.
    pub fn on_board(&self, id: u64, what: OnBoard) {
        match what {
            OnBoard::Draw(line) => self.draw(id, Surface::Board, line),
            OnBoard::Erase(mark) => self.erase(id, Surface::Board, mark),
            OnBoard::Undo => self.undo_drawing(id, Surface::Board),
            OnBoard::Clear => self.clear_drawings(id, Surface::Board),
            OnBoard::Point(place) => {
                let mut list = self.list();
                if list.find(id).is_some_and(|v| v.member.may_use_board) {
                    list.board.moved.insert(id, place);
                }
                drop(list);
                self.shows.notify_one();
            }
        }
    }

    pub fn draw(&self, id: u64, surface: Surface, mut line: Line) {
        let mut list = self.list();
        if !list
            .find_mut(id)
            .is_some_and(|viewer| self.may_draw(viewer, surface))
        {
            return;
        }
        line.person = id;
        if let Some((end, _)) = line.text.char_indices().nth(LONGEST_TEXT) {
            line.text.truncate(end);
        }
        let starts = line.starts;
        let drawings = list.surface(surface);
        if let Some(last) = line.points.last() {
            drawings.moved.insert(id, *last);
        }
        // Only once for each line.
        if !drawings.add(line)
            && starts
            && let Some(viewer) = list.find(id)
        {
            viewer.tell(&ToClient::Blocked(TOO_MANY));
        }
        drop(list);
        self.shows.notify_one();
    }

    /// If not, this tells them once.
    fn may_draw(&self, viewer: &mut Viewer, surface: Surface) -> bool {
        let (may, action, reason) = match surface {
            Surface::Desktop => (
                viewer.member.may_draw,
                Action::Draw,
                "You don't have permission to draw on this desktop",
            ),
            Surface::Board => (
                viewer.member.may_use_board,
                Action::Whiteboard,
                "You don't have permission to use the whiteboard",
            ),
        };
        if !may && self.deny_action(viewer, action) {
            viewer.tell(&ToClient::Blocked(reason));
        }
        may
    }

    pub fn light(&self, id: u64, light: Light) {
        let mut list = self.list();
        // Turning it off is always fine.
        if light.radius > 0
            && !list
                .find_mut(id)
                .is_some_and(|viewer| self.may_draw(viewer, Surface::Desktop))
        {
            return;
        }
        list.drawings.set_light(Light {
            person: id,
            ..light
        });
        drop(list);
        self.shows.notify_one();
    }

    pub fn undo_drawing(&self, id: u64, surface: Surface) {
        self.list().surface(surface).undo(id);
        self.shows.notify_one();
    }

    /// Removes one drawing. On the whiteboard, everyone may do that with each, because what people
    /// have drawn stays there without them.
    pub fn erase(&self, id: u64, surface: Surface, mark: Mark) {
        let mut list = self.list();
        let may = match surface {
            Surface::Desktop => mark.person == id || list.is_owner(id),
            Surface::Board => list.find(id).is_some_and(|v| v.member.may_use_board),
        };
        if may {
            list.surface(surface).erase(id, mark);
        }
        drop(list);
        self.shows.notify_one();
    }

    /// Removes someone's drawings, or everyone's for the owner.
    pub fn clear_drawings(&self, id: u64, surface: Surface) {
        let mut list = self.list();
        let whose = if list.is_owner(id) { 0 } else { id };
        list.surface(surface).clear(id, whose);
        drop(list);
        self.shows.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{nobody_with, policies};
    use super::*;
    use crate::desktop::client::Client;
    use crate::desktop::keys::Grant;
    use crate::desktop::policies::Policies;
    use fae_protocol::{Received, Tool};
    use std::sync::Arc;
    use tokio::sync::mpsc;

    fn line(starts: bool, points: &[i32]) -> Line {
        Line {
            person: 99,
            starts,
            tool: Tool::Pen,
            points: points.iter().map(|&x| Point { x, y: 0 }).collect(),
            number: 1,
            text: String::new(),
            size: 0,
        }
    }

    async fn shown(messages: &mut mpsc::Receiver<Arc<[u8]>>) -> Vec<Shown> {
        all(messages).await.0
    }

    async fn board(messages: &mut mpsc::Receiver<Arc<[u8]>>) -> Vec<Shown> {
        all(messages).await.1
    }

    /// Over the desktop, and on the whiteboard.
    async fn all(messages: &mut mpsc::Receiver<Arc<[u8]>>) -> (Vec<Shown>, Vec<Shown>) {
        let mut all = (Vec::new(), Vec::new());
        while let Ok(message) = messages.try_recv() {
            let message: Received = fae_protocol::receive(&mut &*message)
                .await
                .unwrap()
                .unwrap();
            match message.to_client() {
                Ok(Some(ToClient::Shown(shown))) => all.0.push(shown),
                Ok(Some(ToClient::Board(shown))) => all.1.push(shown),
                _ => {}
            }
        }
        all
    }

    #[tokio::test]
    async fn others_see_drawings_until_they_are_cleared() {
        let viewers = nobody_with(Policies::standard());
        let guest = |name| Grant::guest(name, Access::Watching).unwrap();
        let (owner, mut to_owner) = viewers.join(Grant::owner(), Client::default(), None);
        let (ana, mut to_ana) = viewers.join(guest("Ana"), Client::default(), None);
        viewers.draw(ana.id, Surface::Desktop, line(true, &[1, 2]));
        viewers.draw(ana.id, Surface::Desktop, line(false, &[3]));
        viewers.list().show();
        viewers.draw(ana.id, Surface::Desktop, line(false, &[4]));
        let as_ana = |line| Line {
            person: ana.id,
            ..line
        };
        // Someone who comes now gets the rest with everyone else.
        let (bo, mut to_bo) = viewers.join(guest("Bo"), Client::default(), None);
        viewers.list().show();
        for messages in [&mut to_owner, &mut to_bo] {
            let lines: Vec<_> = shown(messages).await.into_iter().map(|s| s.lines).collect();
            let expected = [line(true, &[1, 2, 3]), line(false, &[4])];
            assert_eq!(lines, expected.map(|line| vec![as_ana(line)]));
        }
        assert_eq!(shown(&mut to_ana).await, []);

        // Guests only clear their own.
        viewers.clear_drawings(bo.id, Surface::Desktop);
        viewers.list().show();
        assert_eq!(shown(&mut to_owner).await, []);
        viewers.clear_drawings(owner.id, Surface::Desktop);
        viewers.list().show();
        assert_eq!(shown(&mut to_ana).await[0].cleared, [0]);
        assert_eq!(shown(&mut to_owner).await, []);

        viewers.draw(
            ana.id,
            Surface::Desktop,
            line(true, &vec![0; MOST_POINTS + 1]),
        );
        assert!(viewers.list().drawings.lines.is_empty());
        for _ in 0..MOST_LINES {
            viewers.draw(ana.id, Surface::Desktop, line(true, &[1]));
        }
        // There is room for others.
        viewers.draw(bo.id, Surface::Desktop, line(true, &[1]));
        assert_eq!(viewers.list().drawings.lines.len(), MOST_LINES / EACH + 1);
        viewers.clear_drawings(bo.id, Surface::Desktop);
        drop(ana);
        assert!(viewers.list().drawings.lines.is_empty());
    }

    #[tokio::test]
    async fn the_whiteboard_stays_and_everyone_can_erase_there() {
        let viewers = nobody_with(Policies::standard());
        let guest = |name| Grant::guest(name, Access::Watching).unwrap();
        let (ana, mut to_ana) = viewers.join(guest("Ana"), Client::default(), None);
        let (bo, mut to_bo) = viewers.join(guest("Bo"), Client::default(), None);
        let text = Line {
            tool: Tool::Text,
            text: "ö".repeat(LONGEST_TEXT + 1),
            ..line(true, &[1])
        };
        viewers.on_board(ana.id, OnBoard::Draw(text));
        viewers.list().show();
        let seen = board(&mut to_bo).await;
        let written = &seen.last().unwrap().lines[0];
        assert_eq!(written.text, "ö".repeat(LONGEST_TEXT));
        assert!(viewers.list().drawings.lines.is_empty());
        let mark = written.mark();
        drop(ana);
        let (cy, mut to_cy) = viewers.join(guest("Cy"), Client::default(), None);
        assert_eq!(board(&mut to_cy).await[0].lines.len(), 1);

        // Over the desktop, only the owner erases what others have drawn.
        viewers.draw(bo.id, Surface::Desktop, line(true, &[1]));
        viewers.erase(
            cy.id,
            Surface::Desktop,
            Mark {
                person: bo.id,
                number: 1,
            },
        );
        assert_eq!(viewers.list().drawings.lines.len(), 1);

        viewers.on_board(cy.id, OnBoard::Erase(mark));
        viewers.list().show();
        assert_eq!(board(&mut to_bo).await[0].erased, [mark]);
        assert!(board(&mut to_ana).await.len() <= 1);
    }

    #[tokio::test]
    async fn policies_can_keep_people_from_the_whiteboard() {
        let policy = r#"permit (principal, action, resource);
            forbid (principal is Fae::Guest, action == Fae::Action::"whiteboard", resource);"#;
        let viewers = nobody_with(policies("board", policy));
        let (owner, _to_owner) = viewers.join(Grant::owner(), Client::default(), None);
        let guest = Grant::guest("Ana", Access::Watching).unwrap();
        let (ana, mut to_ana) = viewers.join(guest, Client::default(), None);
        viewers.on_board(ana.id, OnBoard::Draw(line(true, &[1])));
        assert!(viewers.list().board.lines.is_empty());
        viewers.on_board(owner.id, OnBoard::Draw(line(true, &[1])));
        viewers.list().show();
        assert!(board(&mut to_ana).await.is_empty());
    }

    #[tokio::test]
    async fn everyone_sees_where_others_point() {
        let viewers = nobody_with(Policies::standard());
        let (one, mut to_one) = viewers.join(Grant::owner(), Client::default(), None);
        let (_two, mut to_two) = viewers.join(Grant::owner(), Client::default(), None);
        for x in 0..1000 {
            viewers.point(one.id, Point { x, y: 0 });
        }
        viewers.list().show();
        viewers.list().show();
        assert_eq!(shown(&mut to_one).await, []);
        let seen = shown(&mut to_two).await;
        assert_eq!(seen.len(), 1);
        let expected = Pointer {
            person: one.id,
            place: Point { x: 999, y: 0 },
            look: Look::Name,
        };
        assert_eq!(seen[0].pointers, [expected]);
    }

    #[tokio::test]
    async fn the_last_drawing_can_be_undone() {
        let viewers = nobody_with(Policies::standard());
        let (one, mut to_one) = viewers.join(Grant::owner(), Client::default(), None);
        let (_two, mut to_two) = viewers.join(Grant::owner(), Client::default(), None);
        viewers.draw(one.id, Surface::Desktop, line(true, &[1]));
        viewers.list().show();
        // The others never hear of the second.
        viewers.draw(one.id, Surface::Desktop, line(true, &[2]));
        viewers.undo_drawing(one.id, Surface::Desktop);
        viewers.list().show();
        let seen = shown(&mut to_two).await;
        assert!(seen.iter().all(|shown| shown.undone.is_empty()));
        for _ in 0..2 {
            viewers.undo_drawing(one.id, Surface::Desktop);
        }
        viewers.list().show();
        assert_eq!(shown(&mut to_two).await[0].undone, [one.id]);
        assert_eq!(shown(&mut to_one).await, []);
    }

    #[tokio::test]
    async fn there_is_one_light_and_it_leaves_with_its_person() {
        let viewers = nobody_with(Policies::standard());
        let light = |radius| Light {
            person: 99,
            place: Point { x: 1, y: 2 },
            radius,
        };
        let (one, mut to_one) = viewers.join(Grant::owner(), Client::default(), None);
        let (two, mut to_two) = viewers.join(Grant::owner(), Client::default(), None);
        viewers.light(one.id, light(50));
        viewers.light(two.id, light(60));
        // It isn't theirs anymore.
        viewers.light(one.id, light(0));
        viewers.list().show();
        let as_two = Light {
            person: two.id,
            ..light(60)
        };
        assert_eq!(shown(&mut to_one).await[0].light, Some(as_two));
        assert_eq!(shown(&mut to_two).await, []);
        let (_three, mut to_three) = viewers.join(Grant::owner(), Client::default(), None);
        assert_eq!(shown(&mut to_three).await[0].light, Some(as_two));
        drop(two);
        viewers.list().show();
        assert_eq!(shown(&mut to_one).await[0].light.unwrap().radius, 0);
    }
}
