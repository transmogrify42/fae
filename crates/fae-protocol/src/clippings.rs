//! What a client and a desktop say about the clipboard history. Something in it is a clipping, and
//! people see it as a card.
//!
//! Each message has JSON, and sometimes bytes that belong to it. In what only its owner can open,
//! those are encrypted. The other side then just keeps them.

use crate::copies::Kind;
use serde::{Deserialize, Serialize};

/// The most that a part of a clipping can have, in bytes. The body has the largest image.
pub const MOST_IN_FACE: usize = 512 << 10;

/// What the desktop has to know about a clipping. It isn't encrypted.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Clipping {
    /// Made from its content, with the key. So the same content is never there twice.
    pub id: String,
    /// In milliseconds since 1970.
    pub at: u64,
    /// Another one whenever its face changes, so that clients can remember that.
    pub changed: u64,
    /// The size of what was copied.
    pub bytes: u64,
    pub kinds: Vec<Kind>,
    /// It is in a group, and stays until someone deletes it.
    pub is_kept: bool,
    /// The id of its app's icon. Empty if there is none.
    pub icon: String,
    /// The number and the name of the desktop that let it out. Policies are about these. Zero for
    /// what doesn't come from this computer.
    pub display: u32,
    pub name: String,
}

/// What belongs to a clipping, or is there for several. Each is a file of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Piece {
    /// What its card shows.
    Face,
    /// All that was copied.
    Body,
    Icon,
    Group,
}

/// Which history something goes to. Another device can have changed that meanwhile, and then what isn't
/// encrypted must not end up in a sealed one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Target {
    /// The one that is there, if the desktop has its key.
    Open,
    /// The one that is there, if the desktop doesn't have its key.
    Sealed,
    /// The one that takes its place soon.
    Next,
}

/// Where someone keeps their history, and what opens it. The policies decide which of these are there.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Rules {
    /// On the server, for someone who has signed in.
    pub sign_in: bool,
    /// On the server, for someone with the key.
    pub certificate: bool,
    /// On their own computer.
    pub this_computer: bool,
    pub settings: Settings,
    /// What the desktop calls itself on the cards.
    pub desktop: String,
}

impl Rules {
    pub fn on_server(&self) -> bool {
        self.sign_in || self.certificate
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub is_on: bool,
    /// How long to keep what is in no group.
    pub days: u32,
    /// Only its owner has the key. The desktop can't read anything, and collects nothing.
    pub is_sealed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            is_on: true,
            days: 30,
            is_sealed: false,
        }
    }
}

/// A device or a certificate that can open a sealed history.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Holder {
    /// The hash of its public key.
    pub id: String,
    /// What its owner calls it, such as "Firefox on Linux".
    pub name: String,
    pub is_certificate: bool,
    /// In Base64, like the next one.
    pub public: String,
    /// The history's key, encrypted for this one. Empty while it waits for that.
    pub wrapped: String,
}

/// What a client says. Each has one answer, and they come in this order: `list`, a `piece` for each
/// id, `part`, or `done`. Any of them can be `problem` instead. `start`, `part`, `secret` and
/// `pasteOffer` have none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "does",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Wanted {
    /// This client knows about the history. If it doesn't collect it itself, the desktop does, for
    /// as long as this person uses it. `rules` come back.
    Start {
        collects: bool,
    },
    List,
    Get {
        piece: Piece,
        ids: Vec<String>,
    },
    /// The part of a body that starts there.
    GetPart {
        id: String,
        start: u64,
    },
    /// A part of the body for the next `save`. They come in order.
    Part {
        id: String,
        start: u64,
        size: u64,
    },
    /// With the face. The body stays as it is unless parts of it came before.
    Save {
        clipping: Clipping,
        into: Target,
        /// Its id in the history that is there, if this goes to the next one. It stays with the
        /// desktop that it comes from.
        #[serde(default)]
        before: String,
    },
    /// An icon or a group.
    Put {
        piece: Piece,
        id: String,
        into: Target,
    },
    Delete {
        ids: Vec<String>,
    },
    DeleteGroup {
        id: String,
    },
    /// All that is in no group.
    Clear,
    Set {
        is_on: bool,
        days: u32,
    },
    /// Starts an empty history that will take the place of this one, once `turn` comes. What is
    /// for `next` goes there.
    Begin {
        is_sealed: bool,
        holders: Vec<Holder>,
    },
    Turn,
    /// Asks the others who can open it for the key.
    Ask {
        holder: Holder,
    },
    /// Lets them open it, or takes that away if nothing is wrapped.
    Hold {
        holder: Holder,
    },
    /// Pastes it into the app in front, as if its owner had pressed the keys for that. For what
    /// the desktop can read.
    Paste {
        id: String,
    },
    /// The same for something that this client has. The desktop asks for its parts, as for
    /// everything that is on the client's clipboard.
    PasteOffer {
        number: u64,
        kinds: Vec<Kind>,
        /// It isn't in the history yet, and belongs there.
        #[serde(default)]
        is_new: bool,
    },
    /// What this client offers next is a password or the like, which doesn't belong in a history.
    Secret {
        number: u64,
    },
}

impl Wanted {
    pub fn pastes(&self) -> bool {
        matches!(self, Self::Paste { .. } | Self::PasteOffer { .. })
    }
}

/// What a desktop says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "tells",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Told {
    /// Again whenever they change.
    Rules {
        rules: Rules,
    },
    /// The latest first. Those with the key are there if the history is sealed.
    List {
        clippings: Vec<Clipping>,
        groups: Vec<String>,
        holders: Vec<Holder>,
    },
    /// Nothing comes with it if it is gone.
    Piece {
        piece: Piece,
        id: String,
    },
    /// The size is zero if it is gone.
    Part {
        id: String,
        start: u64,
        size: u64,
    },
    Done,
    Problem {
        reason: String,
    },
    /// Something is new, so what was listed before is old. This and the next ones aren't answers.
    Changed,
    /// For a client that collects: what the next offer of the desktop is, and that its owner copied
    /// it. The app's icon comes with it.
    Copied {
        number: u64,
        source: Source,
    },
    /// For a client that collects: an app has pasted what it offered with this number.
    Pasted {
        number: u64,
    },
}

/// Where something was copied.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Source {
    /// The desktop's name. Empty for the person's own computer.
    pub desktop: String,
    /// Empty if nobody knows it.
    pub app: String,
    /// One that fits its icon, such as `#1a66c2`.
    pub color: String,
    pub is_terminal: bool,
}

/// One of the messages, as it goes over the connection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clippings<'a> {
    pub about: &'a str,
    pub data: &'a [u8],
}

impl<'a> Clippings<'a> {
    /// None if this version doesn't know it.
    pub fn read<T: Deserialize<'a>>(&self) -> Option<T> {
        serde_json::from_str(self.about).ok()
    }
}

/// The JSON of a message.
pub fn written(what: &impl Serialize) -> String {
    serde_json::to_string(what).expect("it only has plain data")
}
