//! The history of the clipboard: on the desktop's computer, or on this one. What someone sees of it is
//! in `strip.rs`.
//!
//! It has its own thread, which waits for the desktop's answers, and for the disk.

use crate::clipboard;
use crate::identity::Identity;
use crate::session::Remote;
use crate::unlocking::{self, Unlocking};
use egui::ColorImage;
use fae_clippings::{
    Block, Collected, Face, Key, KeyBytes, Rich, Run, Shelf, Things, body, parts_of,
};
use fae_protocol::{
    Clipping, Clippings, Holder, Kind, Piece, Received, Rules, Settings, Source, Target, ToClient,
    ToServer, Told, Wanted, written,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};

/// The parts of a body are this large.
const PART: usize = 128 << 10;

/// How many faces to ask for at once. The first ones are those that show.
const FIRST: usize = 12;
const NEXT: usize = 60;

const LOST: &str = "The connection was lost";
const GONE: &str = "This card is gone";

/// The id of what is on this computer's clipboard. It only gets another one once it is pasted,
/// because the desktop has no business with it before.
pub const NOW: &str = "now";

pub enum Change {
    /// The connection is new, so nothing that was asked before has an answer.
    Connected,
    Lost,
    /// Something about the history, from the desktop.
    Told(Told, Vec<u8>),
    /// Something that was copied or pasted, for a history that this client collects.
    Collect(Things, Source, Vec<u8>),
    /// What is on this computer's clipboard, for someone who has opened the history.
    Now(Option<Things>),
    Wish(Wish),
}

/// What someone does with it.
pub enum Wish {
    /// They look at it, or no longer.
    Look(bool),
    Paste(String),
    Delete(String),
    PutInto {
        id: String,
        group: String,
        is_in: bool,
    },
    SaveGroup(String, Group),
    DeleteGroup(String),
    /// They want to change the text of this one.
    Edit(String),
    /// They have done that.
    Save(String, Rich),
    Clear,
    Set {
        is_on: bool,
        days: u32,
    },
    /// Whether to keep it on this computer.
    KeepHere(bool),
    /// Whether only their certificate and their devices open the one on the server.
    Seal(bool),
    /// Lets this one open it.
    Allow(Holder),
    /// No longer, or not at all.
    Forbid(Holder),
    /// Gives up what nobody can open any more.
    StartOver,
}

pub enum News {
    State(State),
    Cards(Arc<Cards>),
    /// What is on this computer's clipboard. The history doesn't have it yet, or has it from
    /// before.
    Now(Option<Arc<Card>>),
    /// The whole text of a card, with its look.
    Editing(String, Rich),
    Problem(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub rules: Rules,
    pub is_here: bool,
    /// Those of the place where it is.
    pub settings: Settings,
    /// Someone has to allow this computer first, and compares this code.
    pub code: Option<String>,
    /// They have a certificate that opens it, or would. Otherwise that is this computer.
    pub has_certificate: bool,
    /// It is being encrypted again, which can take a while.
    pub is_turning: bool,
    /// The others that open it, or ask for that.
    pub holders: Vec<Holder>,
}

impl State {
    pub fn is_useful(&self) -> bool {
        self.rules.on_server() || self.rules.this_computer
    }
}

#[derive(Default)]
pub struct Cards {
    /// The latest first.
    pub all: Vec<Arc<Card>>,
    /// By their ids, in the order in which they were made.
    pub groups: Vec<(String, Group)>,
    /// The icons of apps, by their ids.
    pub icons: HashMap<String, Arc<ColorImage>>,
}

pub struct Card {
    pub clipping: Clipping,
    pub face: Face,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    pub name: String,
    /// Such as `#ff9f1a`.
    pub color: String,
    /// When it was made, in milliseconds since 1970.
    pub at: u64,
}

/// Where a history is.
trait Place {
    fn list(&mut self) -> Result<(Vec<Clipping>, Vec<String>), String>;
    /// What is gone or damaged is left out.
    fn read(&mut self, piece: Piece, ids: &[String]) -> Result<HashMap<String, Vec<u8>>, String>;
    /// Without a body, the one that is there stays.
    fn save(&mut self, clipping: &Clipping, face: &Face, body: Option<&[u8]>)
    -> Result<(), String>;
    fn save_group(&mut self, id: &str, group: &[u8]) -> Result<(), String>;
    fn delete(&mut self, id: &str) -> Result<(), String>;
    fn delete_group(&mut self, id: &str) -> Result<(), String>;
    fn clear(&mut self) -> Result<(), String>;
    fn set(&mut self, is_on: bool, days: u32) -> Result<(), String>;
}

/// The one on this computer.
impl Place for Shelf {
    fn list(&mut self) -> Result<(Vec<Clipping>, Vec<String>), String> {
        Ok((Shelf::list(self), self.groups()))
    }

    fn read(&mut self, piece: Piece, ids: &[String]) -> Result<HashMap<String, Vec<u8>>, String> {
        let read = |id: &String| Some((id.clone(), Shelf::read(self, piece, id)?));
        Ok(ids.iter().filter_map(read).collect())
    }

    fn save(
        &mut self,
        clipping: &Clipping,
        face: &Face,
        body: Option<&[u8]>,
    ) -> Result<(), String> {
        Shelf::save(self, Target::Open, clipping, &in_json(face), body)
    }

    fn save_group(&mut self, id: &str, group: &[u8]) -> Result<(), String> {
        self.put(Target::Open, Piece::Group, id, group)
    }

    fn delete(&mut self, id: &str) -> Result<(), String> {
        Shelf::delete(self, &[id.to_owned()]);
        Ok(())
    }

    fn delete_group(&mut self, id: &str) -> Result<(), String> {
        Shelf::delete_group(self, id);
        Ok(())
    }

    fn clear(&mut self) -> Result<(), String> {
        Shelf::clear(self)
    }

    fn set(&mut self, is_on: bool, days: u32) -> Result<(), String> {
        Shelf::set(self, is_on, days)
    }
}

/// Which history something goes to, and what it is encrypted with here. None if the desktop does that.
struct Goal {
    target: Target,
    key: Option<Key>,
}

impl Goal {
    fn new(target: Target, key: Option<&KeyBytes>) -> Self {
        Self {
            target,
            key: key.map(Key::new),
        }
    }

    fn seal(&self, piece: Piece, id: &str, data: Vec<u8>) -> Result<Vec<u8>, String> {
        match &self.key {
            Some(key) => key.seal(piece, id, &data),
            None => Ok(data),
        }
    }

    /// Those that come from the desktop's own key are as good as any.
    fn id(&self, things: &Things, before: &str) -> String {
        (self.key.as_ref()).map_or_else(|| before.to_owned(), |key| key.id(things))
    }
}

/// Asks the desktop, and waits for its answers.
struct Desk {
    remote: Remote,
    goal: Goal,
    /// Those that `list` has found.
    holders: Vec<Holder>,
    changes: Receiver<Change>,
    /// What came while this waited for something else.
    later: VecDeque<Change>,
}

impl Desk {
    fn next(&mut self) -> Option<Change> {
        self.later.pop_front().or_else(|| self.changes.recv().ok())
    }

    fn say(&self, wanted: &Wanted, data: &[u8]) {
        say(&self.remote, wanted, data);
    }

    fn answer(&mut self) -> Result<(Told, Vec<u8>), String> {
        loop {
            let change = self.changes.recv().map_err(|_| LOST)?;
            let change = match change {
                // These aren't answers.
                Change::Told(Told::Rules { .. } | Told::Changed, _) => change,
                Change::Told(Told::Problem { reason }, _) => return Err(reason),
                Change::Told(told, data) => return Ok((told, data)),
                change => change,
            };
            let is_over = matches!(change, Change::Lost | Change::Connected);
            self.later.push_back(change);
            if is_over {
                return Err(LOST.into());
            }
        }
    }

    fn ask(&mut self, wanted: &Wanted, data: &[u8]) -> Result<(Told, Vec<u8>), String> {
        self.say(wanted, data);
        self.answer()
    }

    /// None if it is damaged, or if this doesn't have its key.
    fn open(&self, piece: Piece, id: &str, data: Vec<u8>) -> Option<Vec<u8>> {
        match &self.goal.key {
            Some(key) => key.open(piece, id, &data),
            None => Some(data),
        }
    }

    fn put(&mut self, goal: &Goal, piece: Piece, id: &str, data: Vec<u8>) -> Result<(), String> {
        let data = goal.seal(piece, id, data)?;
        let wanted = Wanted::Put {
            piece,
            id: id.to_owned(),
            into: goal.target,
        };
        self.ask(&wanted, &data).map(drop)
    }

    /// `before` is its id in the history that is there, if this is for the next one.
    fn send(
        &mut self,
        goal: &Goal,
        clipping: &Clipping,
        face: &Face,
        body: Option<Vec<u8>>,
        before: String,
    ) -> Result<(), String> {
        let id = &clipping.id;
        if let Some(body) = body {
            let body = goal.seal(Piece::Body, id, body)?;
            for (index, part) in body.chunks(PART).enumerate() {
                let wanted = Wanted::Part {
                    id: id.clone(),
                    start: (index * PART) as u64,
                    size: body.len() as u64,
                };
                self.say(&wanted, part);
            }
        }
        let wanted = Wanted::Save {
            clipping: clipping.clone(),
            into: goal.target,
            before,
        };
        let face = goal.seal(Piece::Face, id, in_json(face))?;
        self.ask(&wanted, &face).map(drop)
    }

    /// Lends it out, because `put` and `send` need the rest of this.
    fn with_goal<T>(&mut self, act: impl FnOnce(&mut Self, &Goal) -> T) -> T {
        let goal = std::mem::replace(&mut self.goal, Goal::new(Target::Open, None));
        let done = act(self, &goal);
        self.goal = goal;
        done
    }

    /// Puts a copy that the desktop can't read into a sealed history.
    fn collect(&mut self, what: &Collected) -> Result<(), String> {
        let goal = Goal::new(self.goal.target, None);
        let goal = std::mem::replace(&mut self.goal, goal);
        let Some(key) = &goal.key else {
            return Ok(());
        };
        let before = |id: &str| {
            let ids = [id.to_owned()];
            let face = self.read(Piece::Face, &ids).ok()?.remove(id)?;
            serde_json::from_slice(&key.open(Piece::Face, id, &face)?).ok()
        };
        let (clipping, face) = what.clipping(key, before);
        let icon = &clipping.icon;
        let mut done = Ok(());
        if !icon.is_empty() {
            done = self.put(&goal, Piece::Icon, icon, what.icon.clone());
        }
        let body = body(&what.things);
        let done =
            done.and_then(|()| self.send(&goal, &clipping, &face, Some(body), String::new()));
        self.goal = goal;
        done
    }

    /// Makes a history with another key out of this one. The other one goes away with its key.
    fn turn(&mut self, key: Option<&KeyBytes>, holders: Vec<Holder>) -> Result<(), String> {
        let next = Goal::new(Target::Next, key);
        let is_sealed = key.is_some();
        self.ask(&Wanted::Begin { is_sealed, holders }, &[])?;
        // What someone copies meanwhile comes along too.
        let mut done = HashMap::new();
        let groups = loop {
            let (mut clippings, groups) = self.list()?;
            clippings.retain(|clipping| done.get(&clipping.id) != Some(&clipping.changed));
            if clippings.is_empty() {
                break groups;
            }
            for clipping in clippings {
                done.insert(clipping.id.clone(), clipping.changed);
                self.turn_one(&next, clipping)?;
            }
        };
        for (id, group) in self.read(Piece::Group, &groups)? {
            self.put(&next, Piece::Group, &id, group)?;
        }
        self.ask(&Wanted::Turn, &[]).map(drop)
    }

    fn turn_one(&mut self, next: &Goal, clipping: Clipping) -> Result<(), String> {
        let before = clipping.id.clone();
        let ids = [before.clone()];
        let face = self.read(Piece::Face, &ids)?.remove(&before);
        let face: Option<Face> = face.and_then(|face| serde_json::from_slice(&face).ok());
        let body = match self.body(&before) {
            Err(reason) if reason == LOST => return Err(reason),
            body => body.ok(),
        };
        let things = face.as_ref().zip(body.as_ref());
        let things = things.and_then(|(face, body)| parts_of(body, &face.parts));
        // What is damaged stays behind.
        let (Some(face), Some(body), Some(things)) = (face, body, things) else {
            return Ok(());
        };
        let icons = [clipping.icon.clone()];
        let icon = match clipping.icon.is_empty() {
            true => None,
            false => self.read(Piece::Icon, &icons)?.remove(&clipping.icon),
        };
        let icon = icon.map(|icon| vec![(Kind::Image, icon)]);
        let clipping = Clipping {
            id: next.id(&things, &before),
            icon: (icon.as_ref()).map_or_else(String::new, |icon| next.id(icon, &clipping.icon)),
            ..clipping
        };
        if let Some((_, icon)) = icon.and_then(|mut icon| icon.pop()) {
            self.put(next, Piece::Icon, &clipping.icon, icon)?;
        }
        self.send(next, &clipping, &face, Some(body), before)
    }

    fn body(&mut self, id: &str) -> Result<Vec<u8>, String> {
        let mut body = Vec::new();
        loop {
            let wanted = Wanted::GetPart {
                id: id.to_owned(),
                start: body.len() as u64,
            };
            let (Told::Part { size, .. }, data) = self.ask(&wanted, &[])? else {
                return Err(GONE.into());
            };
            body.extend(&data);
            if body.len() as u64 >= size {
                return self.open(Piece::Body, id, body).ok_or_else(|| GONE.into());
            }
            if data.is_empty() {
                return Err(GONE.into());
            }
        }
    }
}

/// The one on the desktop's computer.
impl Place for Desk {
    fn list(&mut self) -> Result<(Vec<Clipping>, Vec<String>), String> {
        match self.ask(&Wanted::List, &[])?.0 {
            Told::List {
                clippings,
                groups,
                holders,
            } => {
                self.holders = holders;
                Ok((clippings, groups))
            }
            _ => Err("The desktop has said something else".into()),
        }
    }

    fn read(&mut self, piece: Piece, ids: &[String]) -> Result<HashMap<String, Vec<u8>>, String> {
        let mut found = HashMap::new();
        if piece == Piece::Body {
            for id in ids {
                found.insert(id.clone(), self.body(id)?);
            }
            return Ok(found);
        }
        if ids.is_empty() {
            return Ok(found);
        }
        let ids = ids.to_vec();
        let count = ids.len();
        self.say(&Wanted::Get { piece, ids }, &[]);
        for _ in 0..count {
            if let (Told::Piece { id, .. }, data) = self.answer()?
                && !data.is_empty()
                && let Some(data) = self.open(piece, &id, data)
            {
                found.insert(id, data);
            }
        }
        Ok(found)
    }

    fn save(
        &mut self,
        clipping: &Clipping,
        face: &Face,
        body: Option<&[u8]>,
    ) -> Result<(), String> {
        let body = body.map(<[u8]>::to_vec);
        self.with_goal(|desk, goal| desk.send(goal, clipping, face, body, String::new()))
    }

    fn save_group(&mut self, id: &str, group: &[u8]) -> Result<(), String> {
        self.with_goal(|desk, goal| desk.put(goal, Piece::Group, id, group.to_vec()))
    }

    fn delete(&mut self, id: &str) -> Result<(), String> {
        let ids = vec![id.to_owned()];
        self.ask(&Wanted::Delete { ids }, &[]).map(drop)
    }

    fn delete_group(&mut self, id: &str) -> Result<(), String> {
        let id = id.to_owned();
        self.ask(&Wanted::DeleteGroup { id }, &[]).map(drop)
    }

    fn clear(&mut self) -> Result<(), String> {
        self.ask(&Wanted::Clear, &[]).map(drop)
    }

    fn set(&mut self, is_on: bool, days: u32) -> Result<(), String> {
        self.ask(&Wanted::Set { is_on, days }, &[]).map(drop)
    }
}

pub fn say(remote: &Remote, wanted: &Wanted, data: &[u8]) {
    let about = written(wanted);
    let about = &about;
    remote.send(ToServer::Clippings(Clippings { about, data }));
}

/// None if this version doesn't know it.
pub fn told(message: &Received) -> Option<(Told, Vec<u8>)> {
    let Ok(Some(ToClient::Clippings(what))) = message.to_client() else {
        return None;
    };
    Some((what.read()?, what.data.to_vec()))
}

fn in_json(what: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(what).expect("it only has plain data")
}

pub fn start(
    remote: Remote,
    clipboard: Sender<clipboard::Change>,
    identity: Option<Arc<Identity>>,
    changes: Receiver<Change>,
    tell: impl Fn(News) + Send + 'static,
) {
    let history = History {
        desk: Desk {
            remote,
            goal: Goal::new(Target::Open, None),
            holders: Vec::new(),
            changes,
            later: VecDeque::new(),
        },
        here: crate::kept::clipboard_history(),
        clipboard,
        tell: Box::new(tell),
        state: State::default(),
        rules: None,
        is_told: false,
        unlocking: Unlocking::new(identity),
        key: None,
        has_asked: false,
        is_seen: false,
        known: BTreeMap::new(),
        icons: HashMap::new(),
    };
    // Without this thread, only the history is missing.
    let _ = std::thread::Builder::new()
        .name("history".into())
        .spawn(move || history.run());
}

struct History {
    desk: Desk,
    /// None without a folder for it.
    here: Option<Shelf>,
    clipboard: Sender<clipboard::Change>,
    tell: Box<dyn Fn(News) + Send>,
    state: State,
    /// The last ones that the desktop has told.
    rules: Option<Rules>,
    /// Whether the desktop knows that this collects.
    is_told: bool,
    unlocking: Unlocking,
    /// The one of a sealed history, once something here has opened it.
    key: Option<KeyBytes>,
    has_asked: bool,
    /// Someone looks at it.
    is_seen: bool,
    /// By their ids.
    known: BTreeMap<String, Arc<Card>>,
    icons: HashMap<String, Arc<ColorImage>>,
}

impl History {
    fn run(mut self) {
        while let Some(change) = self.desk.next() {
            let done = match change {
                Change::Connected => {
                    (self.is_told, self.has_asked) = (false, false);
                    self.rules = None;
                    self.desk.say(&Wanted::Start { collects: false }, &[]);
                    Ok(())
                }
                Change::Lost => Ok(()),
                // They come again after each list, too.
                Change::Told(Told::Rules { rules }, _) if self.rules.as_ref() == Some(&rules) => {
                    Ok(())
                }
                Change::Told(Told::Rules { rules }, _) => {
                    self.rules = Some(rules.clone());
                    self.follow(rules)
                }
                Change::Told(Told::Changed, _) if self.state.is_here => Ok(()),
                Change::Told(Told::Changed, _) if self.state.settings.is_sealed => {
                    self.look_at_holders()
                }
                Change::Told(Told::Changed, _) if self.is_seen => self.refresh(),
                Change::Told(..) => Ok(()),
                Change::Collect(things, source, icon) => self.collect(things, source, icon),
                Change::Now(things) => {
                    (self.tell)(News::Now(things.map(|things| Arc::new(card_of(&things)))));
                    Ok(())
                }
                Change::Wish(wish) => self.fulfil(wish),
            };
            if let Err(reason) = done {
                (self.tell)(News::Problem(reason));
            }
        }
    }

    fn follow(&mut self, rules: Rules) -> Result<(), String> {
        let wants_here = crate::kept::keeps_clipboard_here();
        let can_here = rules.this_computer && self.here.is_some();
        let is_here = can_here && (wants_here || !rules.on_server());
        if is_here != self.state.is_here {
            self.known.clear();
            self.icons.clear();
        }
        self.state = State {
            settings: match &self.here {
                Some(here) if is_here => here.settings(),
                _ => rules.settings.clone(),
            },
            is_here,
            rules,
            ..State::default()
        };
        self.state.rules.this_computer = can_here;
        let is_sealed = self.state.settings.is_sealed && !is_here;
        self.state.has_certificate = self.unlocking.has_certificate();
        if is_sealed {
            self.unlock()?;
        } else {
            self.open_with(None);
        }
        let collects = is_here || self.key.is_some();
        if std::mem::replace(&mut self.is_told, collects) != collects {
            self.desk.say(&Wanted::Start { collects }, &[]);
        }
        self.tell_state();
        // An administrator can allow only one of the two.
        let rules = &self.state.rules;
        let has_other = rules.on_server() && !is_here;
        let must_turn = has_other
            && !(if is_sealed {
                rules.certificate
            } else {
                rules.sign_in
            });
        if must_turn && self.state.code.is_none() {
            return self.turn(!is_sealed);
        }
        Ok(())
    }

    fn tell_clipboard(&self, change: clipboard::Change) {
        // This only fails after the window has closed.
        let _ = self.clipboard.send(change);
    }

    fn tell_state(&self) {
        (self.tell)(News::State(self.state.clone()));
    }

    fn open_with(&mut self, key: Option<KeyBytes>) {
        if key != self.key {
            self.known.clear();
            self.icons.clear();
        }
        self.key = key;
        let target = if key.is_some() {
            Target::Sealed
        } else {
            Target::Open
        };
        self.desk.goal = Goal::new(target, self.key.as_ref());
    }

    /// Finds the key of a sealed history, or asks the other devices for it.
    fn unlock(&mut self) -> Result<(), String> {
        self.desk.list()?;
        let key = self.unlocking.open(&self.desk.holders);
        self.open_with(key);
        self.state.code = None;
        let own = self.unlocking.own();
        self.state.has_certificate = self.desk.holders.iter().any(|holder| holder.is_certificate);
        let Some(key) = key else {
            let own = own?;
            self.state.code = Some(unlocking::code_of(&own));
            let is_there = |holder: &Holder| holder.id == own.id;
            // Once is enough, because someone can have said no.
            if !std::mem::replace(&mut self.has_asked, true)
                && !self.desk.holders.iter().any(is_there)
            {
                self.desk.ask(&Wanted::Ask { holder: own }, &[])?;
            }
            return Ok(());
        };
        // This computer was allowed earlier, and now there is a certificate that can do the same, such
        // as a renewed one.
        if let Ok(own) = own
            && own.is_certificate
            && !(self.desk.holders.iter())
                .any(|holder| holder.id == own.id && !holder.wrapped.is_empty())
        {
            self.hold(unlocking::allow(&key, own)?)?;
        }
        self.show_holders();
        Ok(())
    }

    fn hold(&mut self, holder: Holder) -> Result<(), String> {
        self.desk.ask(&Wanted::Hold { holder }, &[]).map(drop)
    }

    fn show_holders(&mut self) {
        let others = self.desk.holders.iter();
        let others = others.filter(|holder| !self.unlocking.is_own(holder));
        self.state.holders = others.cloned().collect();
    }

    /// Something has changed in a sealed history.
    fn look_at_holders(&mut self) -> Result<(), String> {
        let before = self.desk.holders.clone();
        self.desk.list()?;
        if self.desk.holders != before {
            // It can have another key now.
            self.follow(self.state.rules.clone())?;
        }
        if self.is_seen && self.key.is_some() {
            self.refresh()?;
        }
        Ok(())
    }

    fn turn(&mut self, is_sealed: bool) -> Result<(), String> {
        self.state.is_turning = true;
        self.tell_state();
        let done = self.turn_all(is_sealed);
        self.state.is_turning = false;
        self.tell_state();
        done
    }

    fn turn_all(&mut self, is_sealed: bool) -> Result<(), String> {
        if !is_sealed {
            return self.desk.turn(None, Vec::new());
        }
        let key = Key::make()?;
        let own = unlocking::allow(&key, self.unlocking.own()?)?;
        self.desk.turn(Some(&key), vec![own])
    }

    fn place(&mut self) -> &mut dyn Place {
        match &mut self.here {
            Some(here) if self.state.is_here => here,
            _ => &mut self.desk,
        }
    }

    /// Reads what is new.
    fn refresh(&mut self) -> Result<(), String> {
        let (clippings, groups) = self.place().list()?;
        let groups = self.place().read(Piece::Group, &groups)?;
        let groups = groups.into_iter().filter_map(|(id, group)| {
            let group: Group = serde_json::from_slice(&group).ok()?;
            Some((id, group))
        });
        let mut groups: Vec<_> = groups.collect();
        groups.sort_by_key(|(_, group)| group.at);
        let is_new = |clipping: &&Clipping| {
            let known = self.known.get(&clipping.id);
            known.is_none_or(|known| known.clipping.changed != clipping.changed)
        };
        let missing: Vec<_> = clippings.iter().filter(is_new).cloned().collect();
        let mut rest = &missing[..];
        let mut count = FIRST;
        loop {
            let (some, after) = rest.split_at(count.min(rest.len()));
            self.read_faces(some)?;
            self.read_icons(some)?;
            let known = clippings
                .iter()
                .filter_map(|clipping| self.known.get(&clipping.id));
            let cards = Cards {
                all: known.cloned().collect(),
                groups: groups.clone(),
                icons: self.icons.clone(),
            };
            (self.tell)(News::Cards(Arc::new(cards)));
            (rest, count) = (after, NEXT);
            if rest.is_empty() {
                break;
            }
        }
        let is_there = |id: &String| clippings.iter().any(|clipping| clipping.id == *id);
        self.known.retain(|id, _| is_there(id));
        Ok(())
    }

    fn read_faces(&mut self, clippings: &[Clipping]) -> Result<(), String> {
        let ids: Vec<_> = clippings
            .iter()
            .map(|clipping| clipping.id.clone())
            .collect();
        let mut faces = self.place().read(Piece::Face, &ids)?;
        for clipping in clippings {
            let face = faces.remove(&clipping.id);
            match face.and_then(|face| serde_json::from_slice(&face).ok()) {
                Some(face) => {
                    let clipping = clipping.clone();
                    let card = Arc::new(Card { clipping, face });
                    self.known.insert(card.clipping.id.clone(), card);
                }
                None => drop(self.known.remove(&clipping.id)),
            }
        }
        Ok(())
    }

    fn read_icons(&mut self, clippings: &[Clipping]) -> Result<(), String> {
        let icons = clippings.iter().map(|clipping| clipping.icon.clone());
        let mut icons: Vec<_> = icons
            .filter(|id| !id.is_empty() && !self.icons.contains_key(id))
            .collect();
        icons.sort();
        icons.dedup();
        for (id, icon) in self.place().read(Piece::Icon, &icons)? {
            if let Some(icon) = crate::images::show(&icon, 256) {
                self.icons.insert(id, Arc::new(icon));
            }
        }
        Ok(())
    }

    fn collect(&mut self, things: Things, source: Source, icon: Vec<u8>) -> Result<(), String> {
        let what = Collected {
            things,
            source,
            icon,
            // Policies on a desktop's computer are about those there.
            display: 0,
            name: String::new(),
        };
        if let Some(here) = self.here.as_ref().filter(|_| self.state.is_here) {
            if here.collect(what)? && self.is_seen {
                self.refresh()?;
            }
        } else if self.key.is_some() && self.state.settings.is_on {
            // The desktop then says that something has changed.
            self.desk.collect(&what)?;
        }
        Ok(())
    }

    fn card(&self, id: &str) -> Result<Arc<Card>, String> {
        self.known.get(id).cloned().ok_or_else(|| GONE.into())
    }

    fn things(&mut self, id: &str) -> Result<Things, String> {
        let card = self.card(id)?;
        let body = self.place().read(Piece::Body, &[id.to_owned()])?.remove(id);
        let things = body.and_then(|body| parts_of(&body, &card.face.parts));
        things.ok_or_else(|| "This card is damaged".into())
    }

    fn fulfil(&mut self, wish: Wish) -> Result<(), String> {
        match wish {
            Wish::Look(is_seen) => {
                self.is_seen = is_seen;
                if !is_seen {
                    return Ok(());
                }
                self.tell_clipboard(clipboard::Change::Shown);
            }
            Wish::Paste(id) if id == NOW => {
                self.tell_clipboard(clipboard::Change::PasteOwn);
                return Ok(());
            }
            Wish::Paste(id) if self.state.is_here || self.key.is_some() => {
                let things = self.things(&id)?;
                self.tell_clipboard(clipboard::Change::Paste(things));
                return Ok(());
            }
            Wish::Paste(id) => return self.desk.ask(&Wanted::Paste { id }, &[]).map(drop),
            Wish::Delete(id) => self.place().delete(&id)?,
            Wish::PutInto { id, group, is_in } => {
                let card = self.card(&id)?;
                self.regroup(&card, &group, is_in)?;
            }
            Wish::SaveGroup(id, group) => self.place().save_group(&id, &in_json(&group))?,
            Wish::DeleteGroup(id) => {
                let all: Vec<_> = self.known.values().cloned().collect();
                for card in all.iter().filter(|card| card.face.groups.contains(&id)) {
                    self.regroup(card, &id, false)?;
                }
                self.place().delete_group(&id)?;
            }
            Wish::Edit(id) => {
                let things = self.things(&id)?;
                (self.tell)(News::Editing(id, readable(&things)));
                return Ok(());
            }
            Wish::Save(id, rich) => {
                let card = self.card(&id)?;
                let mut things = vec![(Kind::Text, rich.text().into_bytes())];
                if !rich.is_plain() {
                    things.push((Kind::RichText, rich.html().into_bytes()));
                }
                let face = Face {
                    groups: card.face.groups.clone(),
                    is_edited: true,
                    ..Face::new(&things, card.face.source.clone())
                };
                let clipping = Clipping {
                    kinds: things.iter().map(|(kind, _)| *kind).collect(),
                    ..card.clipping.clone()
                };
                self.place().save(&clipping, &face, Some(&body(&things)))?;
            }
            Wish::Clear => self.place().clear()?,
            Wish::Set { is_on, days } => {
                self.place().set(is_on, days)?;
                // The desktop says it itself.
                return if self.state.is_here {
                    self.follow(self.state.rules.clone())
                } else {
                    Ok(())
                };
            }
            Wish::KeepHere(is_here) => {
                crate::kept::keep_clipboard_here(is_here);
                self.follow(self.state.rules.clone())?;
            }
            Wish::Seal(is_sealed) => return self.turn(is_sealed),
            Wish::Allow(holder) => {
                let key = self.key.ok_or(LOST)?;
                return self.hold(unlocking::allow(&key, holder)?);
            }
            Wish::Forbid(holder) => {
                let wrapped = String::new();
                return self.hold(Holder { wrapped, ..holder });
            }
            Wish::StartOver => {
                let is_sealed = !self.state.rules.sign_in;
                let holders = match is_sealed {
                    true => vec![unlocking::allow(&Key::make()?, self.unlocking.own()?)?],
                    false => Vec::new(),
                };
                self.desk.ask(&Wanted::Begin { is_sealed, holders }, &[])?;
                return self.desk.ask(&Wanted::Turn, &[]).map(drop);
            }
        }
        if self.state.code.is_some() {
            return Ok(());
        }
        if self.is_seen { self.refresh() } else { Ok(()) }
    }

    fn regroup(&mut self, card: &Card, group: &str, is_in: bool) -> Result<(), String> {
        let mut face = card.face.clone();
        face.groups.retain(|one| one != group);
        if is_in {
            face.groups.push(group.to_owned());
        }
        let clipping = Clipping {
            is_kept: !face.groups.is_empty(),
            ..card.clipping.clone()
        };
        self.place().save(&clipping, &face, None)
    }
}

/// Something that is only on this computer's clipboard.
fn card_of(things: &Things) -> Card {
    let clipping = Clipping {
        id: NOW.into(),
        at: fae_clippings::now(),
        kinds: things.iter().map(|(kind, _)| *kind).collect(),
        ..Clipping::default()
    };
    let face = Face::new(things, Source::default());
    Card { clipping, face }
}

/// Its text, with its look if it has one.
fn readable(things: &Things) -> Rich {
    let find = |kind| {
        let mut found = things.iter().filter(move |(one, _)| *one == kind);
        found.next().map(|(_, data)| String::from_utf8_lossy(data))
    };
    let rich = find(Kind::RichText).map(|html| Rich::read_all(&html));
    if let Some(rich) = rich.filter(|rich| !rich.is_plain()) {
        return rich;
    }
    let text = find(Kind::Text).unwrap_or_default();
    let block = |line: &str| Block {
        cells: vec![vec![Run {
            text: line.to_owned(),
            ..Run::default()
        }]],
        ..Block::default()
    };
    Rich {
        is_code: false,
        blocks: text.split('\n').map(block).collect(),
    }
}
