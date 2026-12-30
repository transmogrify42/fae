//! What someone has copied on their computer, for the apps here that paste it. It comes when the first
//! of them asks.

use super::clipboard::Copying;
use super::viewers::Viewers;
use fae_protocol::{CopiedPart, Gathering, Kind};
use std::time::Duration;
use tokio::time::Instant;

/// How long an app here waits for the next part of something from someone's computer.
pub const PATIENCE: Duration = Duration::from_secs(5);

/// `R` is an app that asked for something, and where it wants it.
pub struct Pasting<R> {
    by: u64,
    number: u64,
    pub kinds: Vec<Kind>,
    have: Vec<(Kind, Vec<u8>)>,
    coming: Vec<Gathering>,
    /// These apps wait for something that is coming.
    waiting: Vec<(Kind, R)>,
    /// When they have waited long enough.
    pub until: Option<Instant>,
    since: Instant,
    /// Whether an app has pasted it.
    is_pasted: bool,
    /// Whether the history has it, or must not.
    is_noted: bool,
}

/// These apps get an answer now. None if there is nothing for them.
pub type Answers<R> = Vec<(R, Option<Kind>)>;

impl<R> Pasting<R> {
    pub fn new(by: u64, what: Copying, is_noted: bool) -> Self {
        let (number, kinds, have) = match what {
            Copying::Offer(number, kinds) => (number, kinds, Vec::new()),
            Copying::Things(things) => (0, things.iter().map(|(kind, _)| *kind).collect(), things),
        };
        Self {
            by,
            number,
            kinds,
            have,
            coming: Vec::new(),
            waiting: Vec::new(),
            until: None,
            since: Instant::now(),
            is_pasted: false,
            is_noted,
        }
    }

    /// Someone has chosen to paste it, and Fae presses the keys for that.
    pub fn chosen(self) -> Self {
        Self {
            is_pasted: true,
            ..self
        }
    }

    pub fn get(&self, kind: Kind) -> Option<&[u8]> {
        let mut have = self.have.iter();
        have.find(|(one, _)| *one == kind)
            .map(|(_, data)| data.as_slice())
    }

    /// An app wants this.
    pub fn ask(&mut self, app: R, kind: Kind, viewers: &Viewers) -> Answers<R> {
        if !self.kinds.contains(&kind) {
            return vec![(app, None)];
        }
        self.is_pasted |= viewers.has_used_since(self.by, self.since.into_std());
        if self.get(kind).is_some() {
            self.note(viewers);
            return vec![(app, Some(kind))];
        }
        if !self.fetch(kind, viewers) {
            return vec![(app, None)];
        }
        self.waiting.push((kind, app));
        self.until.get_or_insert_with(|| Instant::now() + PATIENCE);
        self.note(viewers);
        Vec::new()
    }

    /// Asks whoever has it for this kind. Returns whether it comes.
    fn fetch(&mut self, kind: Kind, viewers: &Viewers) -> bool {
        if !self.coming.iter().any(|coming| coming.kind == kind) {
            let mut coming = Gathering::new(self.number, kind);
            let asked = coming.want();
            if asked.is_none_or(|want| !viewers.want_copied(self.by, want)) {
                // They have left.
                return false;
            }
            self.coming.push(coming);
        }
        true
    }

    /// Adds what someone has pasted to their history. An app takes only one kind, so this asks for
    /// the others first.
    fn note(&mut self, viewers: &Viewers) {
        if !self.is_pasted || self.is_noted {
            return;
        }
        let missing: Vec<_> = (self.kinds.iter().copied())
            .filter(|kind| self.get(*kind).is_none())
            .collect();
        if missing.is_empty() {
            self.is_noted = true;
            viewers.remember_pasted(self.by, self.number, &self.have);
        }
        for kind in missing {
            self.fetch(kind, viewers);
        }
    }

    /// Adds a part to what is coming, and gives it to apps once it is whole.
    pub fn gather(&mut self, from: u64, part: &CopiedPart, viewers: &Viewers) -> Answers<R> {
        // Only from the one who was asked.
        let place = self.coming.iter().position(|one| one.is_about(part));
        let Some(place) = place.filter(|_| self.by == from) else {
            return Vec::new();
        };
        let is_first = part.start == 0;
        let may = !is_first || part.size == 0 || viewers.may_paste(from, part.kind, part.size);
        if !may || !self.coming[place].add(part) {
            self.kinds.retain(|kind| *kind != part.kind);
            let answers = self.give_up(Some(part.kind));
            self.note(viewers);
            return answers;
        }
        if !self.coming[place].is_whole() {
            self.until = Some(Instant::now() + PATIENCE);
            while let Some(want) = self.coming[place].want() {
                viewers.want_copied(from, want);
            }
            return Vec::new();
        }
        let data = self.coming.remove(place).data;
        viewers.has_pasted(from, part.kind, data.len());
        // Whatever else pastes it gets the same.
        self.have.push((part.kind, data));
        self.note(viewers);
        let waiting = self.stop_waiting(Some(part.kind));
        waiting.map(|app| (app, Some(part.kind))).collect()
    }

    /// Tells apps that still wait that there is nothing of this kind, or nothing at all.
    pub fn give_up(&mut self, kind: Option<Kind>) -> Answers<R> {
        let is_it = |one: Kind| kind.is_none_or(|kind| one == kind);
        self.coming.retain(|coming| !is_it(coming.kind));
        self.stop_waiting(kind).map(|app| (app, None)).collect()
    }

    fn stop_waiting(&mut self, kind: Option<Kind>) -> impl Iterator<Item = R> + use<R> {
        let is_it = |one: Kind| kind.is_none_or(|kind| one == kind);
        let waiting: Vec<_> = (self.waiting)
            .extract_if(.., |(kind, _)| is_it(*kind))
            .collect();
        if self.waiting.is_empty() {
            self.until = None;
        }
        waiting.into_iter().map(|(_, app)| app)
    }
}
