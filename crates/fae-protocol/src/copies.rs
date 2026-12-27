//! What people copy and paste. It goes in parts, and only a few at once, so that nothing else has
//! to wait long for a large image.

use crate::files::PART;
use crate::messages_capnp::{CopiedKind, clipboard};
use capnp::Error;
use serde::{Deserialize, Serialize};

/// How many parts of the same thing are on their way at once. More would be quicker on long ways,
/// but others would wait longer on slow ones. Files are more careful. Here an app waits, and some
/// give up after a few seconds.
const AT_ONCE: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Text,
    /// Text with its look, as HTML.
    RichText,
    /// As PNG.
    Image,
}

impl Kind {
    /// The most that the clipboard carries of it, in bytes.
    pub fn most(self) -> usize {
        match self {
            Self::Text | Self::RichText => 1 << 20,
            Self::Image => 32 << 20,
        }
    }
}

/// Either side sends the same.
#[derive(Debug, Clone, PartialEq)]
pub enum Clipboard<'a> {
    /// Something was copied, and can be asked for. What was offered before is gone.
    Offer {
        number: u64,
        kinds: Vec<Kind>,
    },
    /// Asks for the part that starts there.
    Want {
        number: u64,
        kind: Kind,
        start: u64,
    },
    Part(CopiedPart<'a>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CopiedPart<'a> {
    pub number: u64,
    pub kind: Kind,
    pub start: u64,
    /// Of all of it. Zero if it is gone.
    pub size: u64,
    pub data: &'a [u8],
}

impl<'a> CopiedPart<'a> {
    /// The answer to `Want`. `all` is empty if it is gone.
    pub fn of(all: &'a [u8], number: u64, kind: Kind, start: u64) -> Self {
        let from = usize::try_from(start).map_or(all.len(), |start| start.min(all.len()));
        Self {
            number,
            kind,
            start,
            size: all.len() as u64,
            data: &all[from..all.len().min(from + PART)],
        }
    }
}

/// Something that comes from the other side, part by part.
#[derive(Debug)]
pub struct Gathering {
    pub number: u64,
    pub kind: Kind,
    pub data: Vec<u8>,
    /// Not known before the first part.
    size: Option<usize>,
    /// Up to where it has asked.
    asked: usize,
}

impl Gathering {
    pub fn new(number: u64, kind: Kind) -> Self {
        Self {
            number,
            kind,
            data: Vec::new(),
            size: None,
            asked: 0,
        }
    }

    /// What to ask for now.
    pub fn want(&mut self) -> Option<Clipboard<'static>> {
        let has_room = match self.size {
            None => self.asked == 0,
            Some(size) => self.asked < size && self.asked < self.data.len() + AT_ONCE * PART,
        };
        has_room.then(|| {
            let start = self.asked as u64;
            self.asked += PART;
            Clipboard::Want {
                number: self.number,
                kind: self.kind,
                start,
            }
        })
    }

    pub fn is_about(&self, part: &CopiedPart) -> bool {
        (self.number, self.kind) == (part.number, part.kind)
    }

    /// Returns false if it can't become whole.
    pub fn add(&mut self, part: &CopiedPart) -> bool {
        let Ok(size) = usize::try_from(part.size) else {
            return false;
        };
        let fits = part.start == self.data.len() as u64
            && *self.size.get_or_insert(size) == size
            && size <= self.kind.most()
            && self.data.len() + part.data.len() <= size
            && !part.data.is_empty();
        if fits {
            self.data.extend(part.data);
        }
        fits
    }

    pub fn is_whole(&self) -> bool {
        !self.data.is_empty() && self.size == Some(self.data.len())
    }
}

impl From<Kind> for CopiedKind {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Text => Self::Text,
            Kind::RichText => Self::RichText,
            Kind::Image => Self::Image,
        }
    }
}

/// None if this version doesn't know it.
fn known(kind: Result<CopiedKind, capnp::NotInSchema>) -> Option<Kind> {
    Some(match kind.ok()? {
        CopiedKind::Text => Kind::Text,
        CopiedKind::RichText => Kind::RichText,
        CopiedKind::Image => Kind::Image,
    })
}

impl<'a> Clipboard<'a> {
    /// None if this version doesn't know it.
    pub(crate) fn read(from: clipboard::Reader<'a>) -> Result<Option<Self>, Error> {
        use clipboard::Which;
        let Ok(which) = from.which() else {
            return Ok(None);
        };
        Ok(match which {
            Which::Offer(offer) => {
                let offer = offer?;
                Some(Self::Offer {
                    number: offer.get_number(),
                    kinds: offer.get_kinds()?.iter().filter_map(known).collect(),
                })
            }
            Which::Want(want) => {
                let want = want?;
                known(want.get_kind()).map(|kind| Self::Want {
                    number: want.get_number(),
                    kind,
                    start: want.get_start(),
                })
            }
            Which::Part(part) => {
                let part = part?;
                let data = part.get_data()?;
                known(part.get_kind()).map(|kind| {
                    Self::Part(CopiedPart {
                        number: part.get_number(),
                        kind,
                        start: part.get_start(),
                        size: part.get_size(),
                        data,
                    })
                })
            }
        })
    }

    pub(crate) fn write(&self, to: clipboard::Builder) {
        match self {
            Self::Offer { number, kinds } => {
                let mut to = to.init_offer();
                to.set_number(*number);
                let mut list = to.init_kinds(kinds.len() as u32);
                for (index, kind) in kinds.iter().enumerate() {
                    list.set(index as u32, (*kind).into());
                }
            }
            Self::Want {
                number,
                kind,
                start,
            } => {
                let mut to = to.init_want();
                to.set_number(*number);
                to.set_kind((*kind).into());
                to.set_start(*start);
            }
            Self::Part(part) => {
                let mut to = to.init_part();
                to.set_number(part.number);
                to.set_kind(part.kind.into());
                to.set_start(part.start);
                to.set_size(part.size);
                to.set_data(part.data);
            }
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        match self {
            Self::Part(part) => part.data.len(),
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers everything that is asked for, in order.
    fn bring(all: &[u8], gathering: &mut Gathering) {
        let mut asked = std::collections::VecDeque::new();
        loop {
            asked.extend(std::iter::from_fn(|| gathering.want()));
            let Some(Clipboard::Want {
                number,
                kind,
                start,
            }) = asked.pop_front()
            else {
                return;
            };
            if !gathering.add(&CopiedPart::of(all, number, kind, start)) {
                return;
            }
        }
    }

    #[test]
    fn it_arrives_whole_part_by_part() {
        for size in [1, PART, PART + 1, 20 * PART + 5] {
            let all: Vec<u8> = (0..size).map(|n| (n * 7 / 3) as u8).collect();
            let mut gathering = Gathering::new(1, Kind::Image);
            bring(&all, &mut gathering);
            assert!(gathering.is_whole() && gathering.data == all, "{size}");
        }
        for (all, kind) in [(0, Kind::Text), ((1 << 20) + 1, Kind::Text)] {
            let mut gathering = Gathering::new(1, kind);
            bring(&vec![1; all], &mut gathering);
            assert!(!gathering.is_whole());
        }
    }
}
