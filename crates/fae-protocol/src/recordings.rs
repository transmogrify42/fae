//! Recordings of a desktop, for those who may watch them.

use crate::messages_capnp::{self, recorded, recordings_told, recordings_wanted};
use capnp::Error;
use std::borrow::Cow;

/// Whether the desktop is recorded now, and what this person may do about it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recording<'a> {
    /// Who started it. Empty if nobody has.
    pub by: Cow<'a, str>,
    /// In seconds since 1970.
    pub started: u64,
    /// How many minutes of its past the desktop keeps. Zero for none.
    pub remembers: u32,
    pub may_record: bool,
    pub may_watch: bool,
    /// What `Remember` can ask for, in minutes.
    pub most_remembered: u32,
}

/// What a client wants.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RecordingsWanted<'a> {
    List,
    /// Again to see how far it is now.
    Open(&'a str),
    Piece {
        recording: &'a str,
        number: u32,
    },
    Delete(&'a str),
    /// Empty names mean all recordings and all apps.
    Search {
        recording: &'a str,
        words: &'a str,
        app: &'a str,
        /// All apps that are for this, as in `Stretch`. Empty for all of them.
        kind: &'a str,
    },
    /// Those in front since this piece.
    Apps {
        recording: &'a str,
        since: u32,
    },
    Ask(Question<'a>),
    /// Whatever was asked doesn't matter any more.
    StopAsking,
}

/// For an agent, about a part of a recording. Nobody else gets to know what it says. An empty
/// recording means all of them. Then `clock` is what this person's clock says now, like
/// 2026-12-26T09:12:00+01:00, and times in the answer have the recording in front.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Question<'a> {
    /// The client chooses it.
    pub number: u32,
    pub agent: &'a str,
    pub recording: &'a str,
    /// Both in milliseconds since the recording started.
    pub since: u32,
    pub until: u32,
    /// What this person's clock said when it started.
    pub clock: &'a str,
    pub text: &'a str,
}

/// What the desktop answers.
#[derive(Debug, Clone, PartialEq)]
pub enum RecordingsTold<'a> {
    /// Oldest first.
    List(Vec<Recorded<'a>>),
    Opened {
        recording: Recorded<'a>,
        /// The number of each piece, and when it starts in milliseconds.
        pieces: Vec<(u32, u32)>,
    },
    /// Each piece can be played without the others. A large one comes in several parts.
    Piece {
        recording: &'a str,
        number: u32,
        is_last: bool,
        data: &'a [u8],
    },
    Problem {
        recording: &'a str,
        reason: &'a str,
    },
    /// What the search for these words has found, latest first in each recording.
    Found {
        words: &'a str,
        moments: Vec<Moment<'a>>,
    },
    Apps {
        recording: &'a str,
        /// The number of the first piece that this is about.
        since: u32,
        /// In order. Each goes on until the next one.
        stretches: Vec<Stretch<'a>>,
        /// The name of each app with a PNG file.
        icons: Vec<(Cow<'a, str>, Cow<'a, [u8]>)>,
        /// In order. In between, nobody did anything.
        busy: Vec<Busy>,
    },
    /// What an agent says to the question with this number.
    Answer {
        number: u32,
        /// All of it until now, in Markdown. Times are like [1:02:09].
        text: &'a str,
        is_done: bool,
        /// Why there is no answer, or empty.
        problem: &'a str,
    },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Moment<'a> {
    pub recording: Cow<'a, str>,
    /// In milliseconds since the recording started.
    pub at: u32,
    pub app: Cow<'a, str>,
    /// Of the app's window.
    pub title: Cow<'a, str>,
    /// The line with the words. Empty if they are in one of the others.
    pub text: Cow<'a, str>,
    /// Of that line: its left and upper edge, width and height in pixels of the desktop then.
    pub place: [u16; 4],
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stretch<'a> {
    /// In milliseconds since the recording started.
    pub at: u32,
    /// Empty if none was in front.
    pub app: Cow<'a, str>,
    pub title: Cow<'a, str>,
    /// What the app is for, in a word or two. Empty if it doesn't say.
    pub kind: Cow<'a, str>,
}

/// How much people did in a few seconds, with keys, a mouse or fingers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Busy {
    /// Both in milliseconds since the recording started.
    pub since: u32,
    pub until: u32,
    /// In how many of these seconds they did something.
    pub percent: u8,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recorded<'a> {
    pub id: Cow<'a, str>,
    /// Of the desktop.
    pub title: Cow<'a, str>,
    pub by: Cow<'a, str>,
    /// In seconds since 1970.
    pub started: u64,
    /// How long it is.
    pub milliseconds: u32,
    pub bytes: u64,
    /// It still goes on.
    pub is_on: bool,
    /// It is what a desktop remembers of its past.
    pub is_memory: bool,
}

impl<'a> Recording<'a> {
    pub(crate) fn read(from: messages_capnp::recording::Reader<'a>) -> Result<Self, Error> {
        Ok(Self {
            by: from.get_by()?.to_str()?.into(),
            started: from.get_started(),
            remembers: from.get_remembers(),
            may_record: from.get_may_record(),
            may_watch: from.get_may_watch(),
            most_remembered: from.get_most_remembered(),
        })
    }

    pub(crate) fn write(&self, mut to: messages_capnp::recording::Builder) {
        to.set_by(&*self.by);
        to.set_started(self.started);
        to.set_remembers(self.remembers);
        to.set_may_record(self.may_record);
        to.set_may_watch(self.may_watch);
        to.set_most_remembered(self.most_remembered);
    }

    pub fn into_owned(self) -> Recording<'static> {
        Recording {
            by: self.by.into_owned().into(),
            ..self
        }
    }
}

impl<'a> RecordingsWanted<'a> {
    /// None for something from a newer client.
    pub(crate) fn read(from: recordings_wanted::Reader<'a>) -> Result<Option<Self>, Error> {
        use recordings_wanted::Which;
        let Ok(which) = from.which() else {
            return Ok(None);
        };
        Ok(Some(match which {
            Which::List(()) => Self::List,
            Which::Open(id) => Self::Open(id?.to_str()?),
            Which::Piece(piece) => {
                let piece = piece?;
                Self::Piece {
                    recording: piece.get_recording()?.to_str()?,
                    number: piece.get_number(),
                }
            }
            Which::Delete(id) => Self::Delete(id?.to_str()?),
            Which::Search(search) => {
                let search = search?;
                Self::Search {
                    recording: search.get_recording()?.to_str()?,
                    words: search.get_words()?.to_str()?,
                    app: search.get_app()?.to_str()?,
                    kind: search.get_kind()?.to_str()?,
                }
            }
            Which::Apps(piece) => {
                let piece = piece?;
                Self::Apps {
                    recording: piece.get_recording()?.to_str()?,
                    since: piece.get_number(),
                }
            }
            Which::Ask(question) => {
                let question = question?;
                Self::Ask(Question {
                    number: question.get_number(),
                    agent: question.get_agent()?.to_str()?,
                    recording: question.get_recording()?.to_str()?,
                    since: question.get_since(),
                    until: question.get_until(),
                    clock: question.get_clock()?.to_str()?,
                    text: question.get_text()?.to_str()?,
                })
            }
            Which::StopAsking(()) => Self::StopAsking,
        }))
    }

    pub(crate) fn write(&self, mut to: recordings_wanted::Builder) {
        match *self {
            Self::List => to.set_list(()),
            Self::Open(id) => to.set_open(id),
            Self::Piece { recording, number } => {
                let mut piece = to.init_piece();
                piece.set_recording(recording);
                piece.set_number(number);
            }
            Self::Delete(id) => to.set_delete(id),
            Self::Search {
                recording,
                words,
                app,
                kind,
            } => {
                let mut search = to.init_search();
                search.set_recording(recording);
                search.set_words(words);
                search.set_app(app);
                search.set_kind(kind);
            }
            Self::Apps { recording, since } => {
                let mut piece = to.init_apps();
                piece.set_recording(recording);
                piece.set_number(since);
            }
            Self::Ask(question) => {
                let mut to = to.init_ask();
                to.set_number(question.number);
                to.set_agent(question.agent);
                to.set_recording(question.recording);
                to.set_since(question.since);
                to.set_until(question.until);
                to.set_clock(question.clock);
                to.set_text(question.text);
            }
            Self::StopAsking => to.set_stop_asking(()),
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        match self {
            Self::List | Self::StopAsking => 0,
            Self::Ask(Question {
                agent,
                recording,
                clock,
                text,
                ..
            }) => agent.len() + recording.len() + clock.len() + text.len(),
            Self::Open(id) | Self::Delete(id) | Self::Piece { recording: id, .. } => id.len(),
            Self::Apps { recording, .. } => recording.len(),
            Self::Search {
                recording,
                words,
                app,
                kind,
            } => recording.len() + words.len() + app.len() + kind.len(),
        }
    }
}

impl<'a> RecordingsTold<'a> {
    /// None for something from a newer desktop.
    pub(crate) fn read(from: recordings_told::Reader<'a>) -> Result<Option<Self>, Error> {
        use recordings_told::Which;
        let Ok(which) = from.which() else {
            return Ok(None);
        };
        Ok(Some(match which {
            Which::List(list) => {
                Self::List(list?.iter().map(Recorded::read).collect::<Result<_, _>>()?)
            }
            Which::Opened(opened) => {
                let opened = opened?;
                let pieces = opened.get_pieces()?.iter();
                Self::Opened {
                    recording: Recorded::read(opened.get_recording()?)?,
                    pieces: pieces.map(|one| (one.get_number(), one.get_at())).collect(),
                }
            }
            Which::Piece(piece) => {
                let piece = piece?;
                Self::Piece {
                    recording: piece.get_recording()?.to_str()?,
                    number: piece.get_number(),
                    is_last: piece.get_is_last(),
                    data: piece.get_data()?,
                }
            }
            Which::Problem(problem) => {
                let problem = problem?;
                Self::Problem {
                    recording: problem.get_recording()?.to_str()?,
                    reason: problem.get_reason()?.to_str()?,
                }
            }
            Which::Found(found) => {
                let found = found?;
                let moments = found.get_moments()?.iter().map(Moment::read);
                Self::Found {
                    words: found.get_words()?.to_str()?,
                    moments: moments.collect::<Result<_, _>>()?,
                }
            }
            Which::Answer(answer) => {
                let answer = answer?;
                Self::Answer {
                    number: answer.get_number(),
                    text: answer.get_text()?.to_str()?,
                    is_done: answer.get_is_done(),
                    problem: answer.get_problem()?.to_str()?,
                }
            }
            Which::Apps(apps) => {
                let apps = apps?;
                let stretches = apps.get_stretches()?.iter().map(|one| {
                    Ok(Stretch {
                        at: one.get_at(),
                        app: one.get_app()?.to_str()?.into(),
                        title: one.get_title()?.to_str()?.into(),
                        kind: one.get_kind()?.to_str()?.into(),
                    })
                });
                let busy = apps.get_busy()?.iter().map(|one| Busy {
                    since: one.get_since(),
                    until: one.get_until(),
                    percent: one.get_percent(),
                });
                let icons = (apps.get_icons()?.iter()).map(|one| {
                    let picture = one.get_picture()?.into();
                    Ok((one.get_app()?.to_str()?.into(), picture))
                });
                Self::Apps {
                    recording: apps.get_recording()?.to_str()?,
                    since: apps.get_since(),
                    stretches: stretches.collect::<Result<_, Error>>()?,
                    icons: icons.collect::<Result<_, Error>>()?,
                    busy: busy.collect(),
                }
            }
        }))
    }

    pub(crate) fn write(&self, to: recordings_told::Builder) {
        match self {
            Self::List(list) => {
                let mut to = to.init_list(list.len() as u32);
                for (index, one) in list.iter().enumerate() {
                    one.write(to.reborrow().get(index as u32));
                }
            }
            Self::Opened { recording, pieces } => {
                let mut to = to.init_opened();
                recording.write(to.reborrow().init_recording());
                let mut to = to.init_pieces(pieces.len() as u32);
                for (index, (number, at)) in pieces.iter().enumerate() {
                    let mut start = to.reborrow().get(index as u32);
                    start.set_number(*number);
                    start.set_at(*at);
                }
            }
            Self::Piece {
                recording,
                number,
                is_last,
                data,
            } => {
                let mut to = to.init_piece();
                to.set_recording(recording);
                to.set_number(*number);
                to.set_is_last(*is_last);
                to.set_data(data);
            }
            Self::Problem { recording, reason } => {
                let mut to = to.init_problem();
                to.set_recording(recording);
                to.set_reason(reason);
            }
            Self::Found { words, moments } => {
                let mut to = to.init_found();
                to.set_words(words);
                let mut to = to.init_moments(moments.len() as u32);
                for (index, moment) in moments.iter().enumerate() {
                    moment.write(to.reborrow().get(index as u32));
                }
            }
            Self::Answer {
                number,
                text,
                is_done,
                problem,
            } => {
                let mut to = to.init_answer();
                to.set_number(*number);
                to.set_text(text);
                to.set_is_done(*is_done);
                to.set_problem(problem);
            }
            Self::Apps {
                recording,
                since,
                stretches,
                icons,
                busy,
            } => {
                let mut to = to.init_apps();
                to.set_recording(recording);
                to.set_since(*since);
                let mut all = to.reborrow().init_stretches(stretches.len() as u32);
                for (index, stretch) in stretches.iter().enumerate() {
                    let mut to = all.reborrow().get(index as u32);
                    to.set_at(stretch.at);
                    to.set_app(&*stretch.app);
                    to.set_title(&*stretch.title);
                    to.set_kind(&*stretch.kind);
                }
                let mut all = to.reborrow().init_busy(busy.len() as u32);
                for (index, busy) in busy.iter().enumerate() {
                    let mut to = all.reborrow().get(index as u32);
                    to.set_since(busy.since);
                    to.set_until(busy.until);
                    to.set_percent(busy.percent);
                }
                let mut all = to.init_icons(icons.len() as u32);
                for (index, (app, picture)) in icons.iter().enumerate() {
                    let mut to = all.reborrow().get(index as u32);
                    to.set_app(&**app);
                    to.set_picture(picture);
                }
            }
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        match self {
            Self::List(list) => list.iter().map(Recorded::bytes).sum(),
            Self::Opened { recording, pieces } => recording.bytes() + pieces.len() * 8,
            Self::Piece {
                recording, data, ..
            } => recording.len() + data.len(),
            Self::Problem { recording, reason } => recording.len() + reason.len(),
            Self::Answer { text, problem, .. } => text.len() + problem.len(),
            // Each of these has numbers and pointers too, and fills its last words up.
            Self::Found { words, moments } => {
                let bytes = moments.iter().map(|one| {
                    let texts = one.app.len() + one.title.len() + one.text.len();
                    one.recording.len() + texts + 96
                });
                words.len() + bytes.sum::<usize>()
            }
            Self::Apps {
                recording,
                stretches,
                icons,
                busy,
                ..
            } => {
                let apps = stretches.iter();
                let apps = apps.map(|one| one.app.len() + one.title.len() + one.kind.len() + 64);
                let icons = icons.iter().map(|(app, icon)| app.len() + icon.len() + 48);
                recording.len() + apps.sum::<usize>() + icons.sum::<usize>() + busy.len() * 16
            }
        }
    }
}

impl<'a> Moment<'a> {
    fn read(from: recordings_told::moment::Reader<'a>) -> Result<Self, Error> {
        let place = from.get_place()?;
        Ok(Self {
            recording: from.get_recording()?.to_str()?.into(),
            at: from.get_at(),
            app: from.get_app()?.to_str()?.into(),
            title: from.get_title()?.to_str()?.into(),
            text: from.get_text()?.to_str()?.into(),
            place: [
                place.get_x(),
                place.get_y(),
                place.get_width(),
                place.get_height(),
            ],
        })
    }

    fn write(&self, mut to: recordings_told::moment::Builder) {
        to.set_recording(&*self.recording);
        to.set_at(self.at);
        to.set_app(&*self.app);
        to.set_title(&*self.title);
        to.set_text(&*self.text);
        let [x, y, width, height] = self.place;
        let mut place = to.init_place();
        place.set_x(x);
        place.set_y(y);
        place.set_width(width);
        place.set_height(height);
    }

    pub fn into_owned(self) -> Moment<'static> {
        Moment {
            recording: self.recording.into_owned().into(),
            app: self.app.into_owned().into(),
            title: self.title.into_owned().into(),
            text: self.text.into_owned().into(),
            ..self
        }
    }
}

impl Stretch<'_> {
    pub fn into_owned(self) -> Stretch<'static> {
        Stretch {
            at: self.at,
            app: self.app.into_owned().into(),
            title: self.title.into_owned().into(),
            kind: self.kind.into_owned().into(),
        }
    }
}

impl<'a> Recorded<'a> {
    fn read(from: recorded::Reader<'a>) -> Result<Self, Error> {
        Ok(Self {
            id: from.get_id()?.to_str()?.into(),
            title: from.get_title()?.to_str()?.into(),
            by: from.get_by()?.to_str()?.into(),
            started: from.get_started(),
            milliseconds: from.get_milliseconds(),
            bytes: from.get_bytes(),
            is_on: from.get_is_on(),
            is_memory: from.get_is_memory(),
        })
    }

    fn write(&self, mut to: recorded::Builder) {
        to.set_id(&*self.id);
        to.set_title(&*self.title);
        to.set_by(&*self.by);
        to.set_started(self.started);
        to.set_milliseconds(self.milliseconds);
        to.set_bytes(self.bytes);
        to.set_is_on(self.is_on);
        to.set_is_memory(self.is_memory);
    }

    /// Each has numbers and pointers too, and fills its last words up.
    fn bytes(&self) -> usize {
        self.id.len() + self.title.len() + self.by.len() + 96
    }

    pub fn into_owned(self) -> Recorded<'static> {
        Recorded {
            id: self.id.into_owned().into(),
            title: self.title.into_owned().into(),
            by: self.by.into_owned().into(),
            ..self
        }
    }
}
