//! The history of the clipboard: on the desktop's computer, or on this one. What someone sees of it is
//! in `strip.rs`.
//!
//! It has its own thread, which waits for the desktop's answers, and for the disk.

use crate::clipboard;
use crate::session::Remote;
use egui::ColorImage;
use fae_clippings::{Block, Collected, Face, Font, Rich, Run, Shelf, Things, body, parts_of};
use fae_protocol::{
    Clipping, Clippings, Kind, Piece, Received, Rules, Settings, Source, Target, ToClient,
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

pub enum Change {
    /// The connection is new, so nothing that was asked before has an answer.
    Connected,
    Lost,
    /// Something about the history, from the desktop.
    Told(Told, Vec<u8>),
    /// Something that was copied or pasted, for a history that this client collects.
    Collect(Things, Source, Vec<u8>),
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
}

pub enum News {
    State(State),
    Cards(Arc<Cards>),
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

/// Asks the desktop, and waits for its answers.
struct Desk {
    remote: Remote,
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
                return Ok(body);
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
                clippings, groups, ..
            } => Ok((clippings, groups)),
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
        let body = body.unwrap_or_default();
        for (index, part) in body.chunks(PART).enumerate() {
            let wanted = Wanted::Part {
                id: clipping.id.clone(),
                start: (index * PART) as u64,
                size: body.len() as u64,
            };
            self.say(&wanted, part);
        }
        let wanted = Wanted::Save {
            clipping: clipping.clone(),
            into: Target::Open,
        };
        self.ask(&wanted, &in_json(face)).map(drop)
    }

    fn save_group(&mut self, id: &str, group: &[u8]) -> Result<(), String> {
        let wanted = Wanted::Put {
            piece: Piece::Group,
            id: id.to_owned(),
            into: Target::Open,
        };
        self.ask(&wanted, group).map(drop)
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
    changes: Receiver<Change>,
    tell: impl Fn(News) + Send + 'static,
) {
    let history = History {
        desk: Desk {
            remote,
            changes,
            later: VecDeque::new(),
        },
        here: crate::kept::clipboard_history(),
        clipboard,
        tell: Box::new(tell),
        state: State::default(),
        is_told: false,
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
    /// Whether the desktop knows that this collects.
    is_told: bool,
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
                    self.is_told = false;
                    self.desk.say(&Wanted::Start { collects: false }, &[]);
                    Ok(())
                }
                Change::Lost => Ok(()),
                Change::Told(Told::Rules { rules }, _) => {
                    self.follow(rules);
                    Ok(())
                }
                Change::Told(Told::Changed, _) if self.is_seen && !self.state.is_here => {
                    self.refresh()
                }
                Change::Told(..) => Ok(()),
                Change::Collect(things, source, icon) => self.collect(things, source, icon),
                Change::Wish(wish) => self.fulfil(wish),
            };
            if let Err(reason) = done {
                (self.tell)(News::Problem(reason));
            }
        }
    }

    fn follow(&mut self, rules: Rules) {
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
        };
        self.state.rules.this_computer = can_here;
        if std::mem::replace(&mut self.is_told, is_here) != is_here {
            self.desk.say(&Wanted::Start { collects: is_here }, &[]);
        }
        (self.tell)(News::State(self.state.clone()));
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
        if let Some(here) = self.here.as_ref().filter(|_| self.state.is_here)
            && here.collect(what)?
            && self.is_seen
        {
            self.refresh()?;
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
            }
            Wish::Paste(id) if self.state.is_here => {
                let things = self.things(&id)?;
                // This only fails after the window has closed.
                let _ = self.clipboard.send(clipboard::Change::Paste(things));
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
                self.follow(self.state.rules.clone());
                // The desktop says it itself.
                return Ok(());
            }
            Wish::KeepHere(is_here) => {
                crate::kept::keep_clipboard_here(is_here);
                self.follow(self.state.rules.clone());
            }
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

/// Its text, with its look if it has one.
fn readable(things: &Things) -> Rich {
    let find = |kind| {
        let mut found = things.iter().filter(move |(one, _)| *one == kind);
        found.next().map(|(_, data)| String::from_utf8_lossy(data))
    };
    let rich = find(Kind::RichText).map(|html| Rich::read(&html, usize::MAX));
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
        font: Font::Sans,
        blocks: text.split('\n').map(block).collect(),
    }
}
