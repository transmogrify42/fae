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
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        match self {
            Self::List => 0,
            Self::Open(id) | Self::Delete(id) | Self::Piece { recording: id, .. } => id.len(),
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
