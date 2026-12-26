//! What was on the screen, to find a moment again: the app in front, and the text. Each piece of a
//! recording has a file of its own for this, so that it goes away with the piece, and looking for
//! something doesn't have to read the pictures.

use super::Recording;
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::mem;
use std::sync::Arc;
use std::time::Duration;

/// Nobody goes through more than this.
const MOST_FOUND: usize = 200;

/// The window that someone uses.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Front {
    /// Its program. Empty if there is no window.
    pub app: String,
    pub title: String,
    /// What the app is for, in a word or two. Empty if nobody knows it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub text: String,
    /// Its left and upper edge, width and height in pixels.
    pub place: [u16; 4],
}

/// All that is known about a moment.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Screen {
    pub front: Front,
    /// Of the app in front, as a PNG file. Empty if nobody knows it.
    pub icon: Arc<[u8]>,
    pub lines: Vec<Line>,
}

/// What is new since the note before. The first one of a piece has all of it.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Note {
    /// In milliseconds since the recording started.
    at: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    front: Option<Front>,
    /// In Base64. Each piece has it once.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    icon: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    lines: Vec<Line>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    busy: Option<Busy>,
}

/// How much people did until then.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) struct Busy {
    /// In milliseconds since the recording started.
    pub since: u32,
    /// In how many of the seconds they did something.
    pub percent: u8,
}

impl Note {
    pub fn busy(at: Duration, busy: Busy) -> Self {
        Self {
            at: at.as_millis() as u32,
            front: None,
            icon: String::new(),
            lines: Vec::new(),
            busy: Some(busy),
        }
    }

    /// None if nothing is new.
    pub fn new(at: Duration, before: &Screen, now: &Screen) -> Option<Self> {
        let known: HashSet<&str> = before.lines.iter().map(|line| &line.text[..]).collect();
        let lines = now.lines.iter();
        let lines: Vec<_> = lines
            .filter(|line| !known.contains(&line.text[..]))
            .cloned()
            .collect();
        let front = (before.front != now.front).then(|| now.front.clone());
        (front.is_some() || !lines.is_empty()).then_some(Self {
            at: at.as_millis() as u32,
            front,
            icon: String::new(),
            lines,
            busy: None,
        })
    }

    /// The app that is in front since then.
    pub fn app(&self) -> Option<&str> {
        self.front.as_ref().map(|front| &front.app[..])
    }

    pub fn add_icon(&mut self, icon: &[u8]) {
        self.icon = BASE64_STANDARD.encode(icon);
    }
}

/// From when on an app was in front.
#[derive(Debug, Clone, PartialEq)]
pub struct Stretch {
    pub at: Duration,
    pub front: Front,
}

/// Which app was in front when, and what people did.
#[derive(Default)]
pub struct Apps {
    pub stretches: Vec<Stretch>,
    pub icons: HashMap<String, Vec<u8>>,
    pub busy: Vec<fae_protocol::Busy>,
}

/// What was new then.
#[derive(Debug, Clone, PartialEq)]
pub struct News {
    pub at: Duration,
    pub front: Option<Front>,
    pub lines: Vec<String>,
}

/// What was new then, and in which window.
pub struct Seen {
    pub at: Duration,
    pub front: Front,
    pub lines: Vec<String>,
}

/// Where a search has found something.
#[derive(Debug, Clone, PartialEq)]
pub struct Moment {
    pub at: Duration,
    pub front: Front,
    /// None if it is in the name of the app or in the window's title.
    pub line: Option<Line>,
}

impl Recording {
    /// The apps in front since this piece, one after the other, and their icons.
    pub fn apps(&self, since: u64) -> Apps {
        let mut all = Apps::default();
        let pieces = self.pieces.iter().filter(|piece| piece.number >= since);
        for note in pieces.flat_map(|piece| self.notes(piece.number)) {
            if let Some(app) = note.app().filter(|_| !note.icon.is_empty())
                && let Ok(icon) = BASE64_STANDARD.decode(&note.icon)
            {
                all.icons.insert(app.to_owned(), icon);
            }
            if let Some(busy) = note.busy {
                all.busy.push(fae_protocol::Busy {
                    since: busy.since,
                    until: note.at,
                    percent: busy.percent,
                });
            }
            let Some(front) = note.front else {
                continue;
            };
            let last = all.stretches.last_mut().map(|last| &mut last.front);
            if let Some(last) = last
                && (&last.app, &last.title) == (&front.app, &front.title)
            {
                // It takes a moment until someone knows what it is for.
                last.kind = front.kind;
            } else {
                all.stretches.push(Stretch {
                    at: Duration::from_millis(note.at.into()),
                    front,
                });
            }
        }
        all
    }

    /// When these words appeared together in a line or a title, latest first. Empty names mean
    /// any app.
    pub fn search(&self, words: &str, app: &str, kind: &str) -> Vec<Moment> {
        let words: Vec<_> = words.split_whitespace().map(simple).collect();
        let words: Vec<_> = words.iter().filter(|word| !word.is_empty()).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let has_all = |text: &str| {
            let text = simple(text);
            words.iter().all(|word| text.contains(&word[..]))
        };
        let is_there = |front: &Front| app.is_empty() || front.app == app;
        let mut found: Vec<Moment> = Vec::new();
        // Those since this window is in front.
        let mut latest = 0;
        let mut front = Front::default();
        // Each piece starts with all that is still there from the one before.
        let mut before = HashSet::new();
        for piece in &self.pieces {
            let mut now = HashSet::new();
            for note in self.notes(piece.number) {
                let at = Duration::from_millis(note.at.into());
                let mut is_new = |text: &str| {
                    let is_new = !before.contains(text) && !now.contains(text);
                    now.insert(text.to_owned());
                    is_new
                };
                if let Some(new) = note.front {
                    if (&new.app, &new.title) != (&front.app, &front.title) {
                        latest = found.len();
                    }
                    front = new;
                    // It takes a moment until someone knows what it is for.
                    for moment in &mut found[latest..] {
                        moment.front.kind.clone_from(&front.kind);
                    }
                    let about = format!("{} {}", front.app, front.title);
                    if has_all(&about) && is_new(&about) && is_there(&front) {
                        found.push(Moment {
                            at,
                            front: front.clone(),
                            line: None,
                        });
                    }
                }
                for line in note.lines {
                    if has_all(&line.text) && is_new(&line.text) && is_there(&front) {
                        found.push(Moment {
                            at,
                            front: front.clone(),
                            line: Some(line),
                        });
                    }
                }
            }
            before = mem::take(&mut now);
        }
        found.retain(|moment| kind.is_empty() || moment.front.kind == kind);
        found.sort_by_key(|moment| moment.at);
        found.reverse();
        found.truncate(MOST_FOUND);
        found
    }

    /// All that is known about this part, with each line only the first time. It starts with what
    /// was there already.
    pub fn period(&self, since: Duration, until: Duration) -> Vec<News> {
        let first = self.pieces.iter().rposition(|piece| piece.start < since);
        let pieces = &self.pieces[first.unwrap_or_default()..];
        let pieces = pieces.iter().take_while(|piece| piece.start <= until);
        let mut known = HashSet::new();
        let mut last = None;
        let mut all: Vec<News> = Vec::new();
        for note in pieces.flat_map(|piece| self.notes(piece.number)) {
            let at = Duration::from_millis(note.at.into()).max(since);
            if at > until {
                break;
            }
            let front = note.front.filter(|front| last.as_ref() != Some(front));
            last = front.clone().or(last);
            let lines = note.lines.into_iter().map(|line| line.text);
            let lines: Vec<_> = lines.filter(|line| known.insert(line.clone())).collect();
            match all.last_mut().filter(|news| news.at == at) {
                Some(news) => {
                    news.front = front.or(news.front.take());
                    news.lines.extend(lines);
                }
                None if front.is_some() || !lines.is_empty() => all.push(News { at, front, lines }),
                None => {}
            }
        }
        all
    }

    /// Everything new, in order, with what was in front then. Something is new again once it was gone
    /// for a while.
    pub fn each_news(&self, mut each: impl FnMut(&Seen)) {
        // Each piece starts with all that is still there from the one before.
        let mut before = HashSet::new();
        let mut front = Front::default();
        for piece in &self.pieces {
            let mut now = HashSet::new();
            for note in self.notes(piece.number) {
                let has_front = note.front.is_some();
                front = note.front.unwrap_or(front);
                let lines = note.lines.into_iter().map(|line| line.text);
                let is_new = |line: &String| now.insert(line.clone()) && !before.contains(line);
                let seen = Seen {
                    at: Duration::from_millis(note.at.into()),
                    front: front.clone(),
                    lines: lines.filter(is_new).collect(),
                };
                if has_front || !seen.lines.is_empty() {
                    each(&seen);
                }
            }
            before = now;
        }
    }

    /// None of them if they are gone, or if there never were any.
    fn notes(&self, number: u64) -> Vec<Note> {
        let notes = self.read_file(number, true).unwrap_or_default();
        let lines = notes.split(|byte| *byte == b'\n');
        lines
            .filter_map(|note| serde_json::from_slice(note).ok())
            .collect()
    }
}

/// Reading a picture gets spaces, small signs and letters that look the same wrong now and then,
/// so they don't count.
pub fn simple(text: &str) -> String {
    let letters = text.chars().filter(|sign| sign.is_alphanumeric());
    let letters = letters.flat_map(char::to_lowercase);
    letters
        .map(|letter| match letter {
            '0' => 'o',
            '1' | 'i' => 'l',
            other => other,
        })
        .collect()
}
