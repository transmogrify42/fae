//! Wire protocol shared by the Fae server and clients. `schema/messages.capnp` describes
//! the messages, and this turns them into ordinary Rust values.
//!
//! Anyone can build a compatible client with this crate, so don't add GPL or LGPL code or
//! dependencies to it.

mod calls;
mod cards;
mod clippings;
pub mod color;
mod copies;
pub mod ctaphid;
mod files;
pub mod link;
pub mod spacenav;
#[allow(clippy::all, clippy::pedantic, unused)]
#[rustfmt::skip]
mod messages_capnp;
pub mod channels;
mod devices;
pub mod names;
pub mod password;
mod recordings;
pub mod saving;
mod security_keys;
pub mod shapes;
mod usb;
pub mod web;

pub use calls::{Caller, Filmed, InCall, MayCall};
pub use cards::{CardAction, CardAnswer, CardCall, CardReader};
pub use channels::{Channel, ChannelEvent};
pub use clippings::{
    Clipping, Clippings, Holder, MOST_IN_FACE, Piece, Rules, Settings, Source, Target, Told,
    Wanted, written,
};
pub use copies::{Clipboard, CopiedPart, Gathering, Kind};
pub use devices::{
    BREAK, CD, CTS, DSR, DTR, Device, DeviceKind, FlowControl, Parity, RI, RTS, Serial,
    SerialEvent, SerialSettings, UsbDevice,
};
pub use files::{
    Entry, FileInfo, FilePart, FileProgress, FilesTold, FilesWanted, Folder, MayUseFiles, PART,
    Pace,
};
pub use recordings::{
    Busy, Moment, Question, Recorded, Recording, RecordingsTold, RecordingsWanted, Stretch,
};
pub use security_keys::{KeyAction, KeyAnswer, KeyCall, SecurityKey};
pub use usb::{Outbox, Usb, UsbEvent, UsbStatus, UsbTransfer};

use crate::link::Fingerprint;
use capnp::message::{Builder, HeapAllocator, ReaderOptions, ReaderSegments};
use capnp::{Error, Word};
use messages_capnp::{sign_in, spot, to_client, to_server};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::fmt;
use std::io;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The version that this crate speaks. It goes up when older programs would misunderstand
/// newer ones, not when something is added.
pub const VERSION: u16 = 1;

/// What both sides call this protocol when they set up a QUIC connection.
pub const ALPN: &[u8] = b"fae";

/// How often a client repeats that a key or button is still down.
pub const STILL_DOWN: Duration = Duration::from_millis(200);

/// The largest message that either side accepts, in bytes.
pub const LARGEST: usize = 64 << 20;

/// The same from clients. The largest that they need is a message in the chat.
const LARGEST_FROM_CLIENT: usize = 2 << 20;

/// The same from strangers. Some providers answer a sign-in with a few kilobytes.
const LARGEST_FIRST: usize = 64 << 10;

/// A pen.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stylus {
    /// In 256ths of a pixel in the desktop.
    pub x: i32,
    pub y: i32,
    /// All bits are the most.
    pub pressure: u16,
    /// In degrees from upright, to the right and towards the person.
    pub tilt_x: i8,
    pub tilt_y: i8,
    /// Around itself, in degrees clockwise.
    pub rotation: u16,
    pub is_down: bool,
    /// This is the other end.
    pub is_eraser: bool,
    /// The lowest bit is the one that opens menus, like the right mouse button. The next is like
    /// the middle one.
    pub buttons: u8,
}

/// What is pressed on a gamepad.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Gamepad {
    /// A bit for each, in the order of the web's "standard gamepad", from the lowest.
    pub buttons: u32,
    /// To the right and down.
    pub left: (i16, i16),
    pub right: (i16, i16),
    /// How far they are pressed.
    pub triggers: (u8, u8),
}

/// Where someone's 3D mouse is, such as a SpaceMouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mouse3d {
    /// The numbers from USB, or zero.
    pub vendor: u16,
    pub product: u16,
    /// How far it is pushed to the right, up, and away from the person.
    pub pushed: [i16; 3],
    /// How far it is turned around each of them.
    pub turned: [i16; 3],
    /// A bit for each.
    pub buttons: u32,
}

impl Mouse3d {
    /// The same one when nobody touches it.
    pub fn at_rest(self) -> Self {
        Self {
            vendor: self.vendor,
            product: self.product,
            ..Self::default()
        }
    }

    pub fn is_at_rest(self) -> bool {
        self == self.at_rest()
    }
}

/// How a game wants to shake one of someone's gamepads.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shake {
    pub number: u8,
    /// How strong the motor with slow vibrations is, and the other one.
    pub slow: u16,
    pub fast: u16,
    pub millis: u16,
}

/// Where one of several monitors is in the desktop's picture, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Monitor {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

/// More than anyone has.
const MOST_MONITORS: u32 = 16;

impl Monitor {
    /// How large the picture is that has all of these.
    pub fn whole(monitors: &[Self]) -> (u16, u16) {
        let ends = monitors.iter().map(|one| {
            let across = one.x.saturating_add(one.width);
            (across, one.y.saturating_add(one.height))
        });
        ends.fold((0, 0), |all, end| (all.0.max(end.0), all.1.max(end.1)))
    }

    fn read_all(from: capnp::struct_list::Reader<messages_capnp::monitor::Owned>) -> Vec<Self> {
        let monitors = from.iter().take(MOST_MONITORS as usize);
        let monitors = monitors.map(|one| Self {
            x: one.get_x(),
            y: one.get_y(),
            width: one.get_width(),
            height: one.get_height(),
        });
        monitors
            .filter(|one| one.width > 0 && one.height > 0)
            .collect()
    }

    fn write_all(
        monitors: &[Self],
        mut to: capnp::struct_list::Builder<messages_capnp::monitor::Owned>,
    ) {
        for (index, one) in (0..to.len()).zip(monitors) {
            let mut to = to.reborrow().get(index);
            to.set_x(one.x);
            to.set_y(one.y);
            to.set_width(one.width);
            to.set_height(one.height);
        }
    }
}

/// How much video may take, in kilobits per second. Zero leaves it to the desktop.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VideoRate {
    /// What it takes if the connection carries that.
    pub ideal: u32,
    /// What it may take for a moment, when much changes.
    pub most: u32,
}

/// A message from a client.
#[derive(Debug, Clone, PartialEq)]
pub enum ToServer<'a> {
    Hello {
        version: u16,
        /// From a link, or a token. Empty if the connection proves who it is.
        secret: &'a [u8],
        /// Asks for the way over the network, from a client that came through SSH.
        wants_direct: bool,
        /// Whether this client can keep other programs from capturing its window.
        blocks_capture: bool,
        /// From an earlier `Welcome`, after the connection was lost for a moment.
        passed: &'a [u8],
    },
    /// OPAQUE's first message, after `AskPassword`.
    PasswordStart(&'a [u8]),
    /// The answer to `Sign`, in the form of `ssh-keygen -Y sign`.
    Signature(&'a [u8]),
    /// Whom the service has signed in, as JSON. Only from programs on the desktop's own computer.
    Identified(&'a str),
    Key {
        code: u16,
        down: bool,
    },
    Pointer {
        x: i32,
        y: i32,
    },
    Button {
        code: u16,
        down: bool,
    },
    Scroll {
        x: i32,
        y: i32,
    },
    Arrived {
        picture: u64,
        /// How long it was there until it was decoded.
        waited: Duration,
        /// When all of it was there, by a clock of the client that only goes forward. None if it doesn't say.
        there: Option<Duration>,
    },
    StartOver,
    Resize {
        width: u16,
        height: u16,
        /// How large things should be there. Zero if the client doesn't say.
        percent: u16,
    },
    /// The same for someone who wants the desktop on several monitors.
    Arrange(Vec<Monitor>),
    /// Someone has closed the window where they see an app.
    CloseApp,
    /// The owner wants to go on with another device. This is where this one has reached the desktop,
    /// such as `fae://server:8032`, or empty if that was in another way than over the network.
    MakeCode(&'a str),
    PasswordProof(&'a [u8]),
    /// The keyboard's layout, as parts of XKB's symbols: `de(nodeadkeys)+ctrl(nocaps)`.
    Layout(&'a str),
    /// The same as XKB's complete text format, from a client that doesn't know the name.
    Keymap(&'a str),
    /// Which of the layouts in that is on, from zero.
    LayoutInKeymap(u8),
    /// Whether to leave out what gives each pixel its own color and makes it exact.
    LessData(bool),
    /// Whether this client can decode `Format::Av1`, from now on.
    DecodesAv1(bool),
    /// How many pictures per second this person's screen can show.
    ScreenRate(u16),
    /// Joins the call, changes something about it, or leaves it.
    Call(InCall),
    /// 10 ms of what this person's microphone hears, for the call.
    Talk {
        number: u64,
        packet: &'a [u8],
    },
    /// What this person's camera sees, for the call.
    ShowFace(Filmed<'a>),
    /// About the clipboard history.
    Clippings(Clippings<'a>),
    /// The most that pictures may take, in kilobits per second. Zero for no limit.
    Limit(u32),
    Video(VideoRate),
    /// What keys type, from a client that only learns that from pressing them.
    Characters(Vec<Character>),
    AreYouThere,
    /// What someone has written without a key for each character.
    Text(&'a str),
    /// From the owner: what the person with this number may do from now on.
    SetAccess {
        person: u64,
        access: Access,
    },
    /// From the owner: ends the connection of the person with this number.
    Remove(u64),
    /// Instead of hello, from the owner's own programs on the same computer.
    AskForPeople,
    Copied(Clipboard<'a>),
    /// Instead of hello, to the managed service. Someone who has a token needs no account.
    SignIn(SignIn<'a>),
    /// To `ToClient::Question`.
    Answer(&'a str),
    /// One of this person's desktops. The next message is for that desktop.
    OpenDesktop(Spot<'a>),
    /// The same with a new one. An empty name is for none.
    StartDesktop {
        width: u16,
        height: u16,
        name: &'a str,
        /// How many desktops this person has on other servers. Only a gateway knows.
        elsewhere: u16,
        /// One of those in `ToClient::SignedIn`. Empty if there are none.
        pool: &'a str,
    },
    /// Before hello, from a program on the same computer: the address of the person whose
    /// connection it passes on.
    ComesFrom(&'a str),
    /// What an administrator wants, as JSON. Only between the two parts of the managed service.
    Ask(&'a str),
    /// For everyone who is connected. Instead of hello, from the owner's own programs on the same
    /// computer.
    Announce(&'a str),
    /// Starts or ends the recording of the desktop.
    Record(bool),
    /// How many minutes of its past the desktop keeps from now on. Zero stops that.
    Remember(u32),
    Recordings(RecordingsWanted<'a>),
    /// The certificate whose key the person has, and those that vouch for it. Only between the two
    /// parts of the managed service.
    Certificates(Vec<&'a [u8]>),
    /// The owner sees that this person asks.
    AskForControl,
    /// Over the desktop, for everyone else.
    Draw(Line),
    /// One over the desktop.
    Erase(Mark),
    OnBoard(OnBoard),
    Files(FilesWanted<'a>),
    /// Whether this person wants to hear the desktop.
    Listen(bool),
    /// 10 ms of what their microphone hears, only while an app records.
    Speak {
        number: u64,
        packet: &'a [u8],
    },
    /// What their camera sees, as H.264, only while an app films.
    Film {
        number: u64,
        /// It doesn't need the one before.
        is_whole: bool,
        data: &'a [u8],
    },
    Finger {
        /// From 0 to 31. It stays the same until the finger is up.
        number: u8,
        /// In 256ths of a pixel in the desktop.
        x: i32,
        y: i32,
        is_down: bool,
    },
    Stylus {
        stylus: Stylus,
        /// If not, it is gone, and the rest means nothing.
        is_near: bool,
    },
    Mouse3d(Mouse3d),
    Gamepad {
        /// It stays the same while this person has it.
        number: u8,
        /// None if it is gone.
        now: Option<Gamepad>,
    },
    /// All of this person's, after [`ToClient::WantCards`] and after each change.
    CardReaders(Vec<CardReader<'a>>),
    CardAnswer(CardAnswer<'a>),
    /// All of this person's, after [`ToClient::WantKeys`] and after each change.
    SecurityKeys(Vec<SecurityKey>),
    KeyAnswer(KeyAnswer<'a>),
    /// All that this person connects, after [`ToClient::MayConnect`] and after each change.
    Devices(Vec<Device<'a>>),
    Serial(Serial<'a>),
    Usb(Usb<'a>),
    /// Those for which this person's client has a program.
    Channels(Vec<&'a str>),
    Channel(Channel<&'a str>),
    /// This person's own, or everyone's if the desktop's owner asks.
    ClearDrawings,
    /// Removes this person's last drawing.
    UndoDrawing,
    Light(Light),
    /// How the others see this person's pointer.
    PointAs(Look),
    /// Whether the desktop has to suit everyone's window. Only the owner decides this.
    FitEveryone(bool),
    /// Asks for `ToClient::Quality`.
    AskForQuality,
    /// In the chat.
    Say(Message<'a>),
    /// To the message with this number.
    React {
        message: u64,
        emoji: &'a str,
        is_on: bool,
    },
    /// Deletes the message with this number.
    Unsay(u64),
    Typing,
    /// Of an agent, in the message with this number.
    StopAnswer(u64),
    /// Answers what an agent asks in this message, with the `id` of a choice.
    Decide {
        message: u64,
        choice: &'a str,
    },
    /// Only from the managed service, before `ComesFrom`: the person's computer is managed.
    ManagedDevice,
    /// Between the two parts of the managed service, after `ComesFrom`: what a browser has
    /// brought from the organization's SAML provider. The answer is `SignInAt`.
    SamlForm(&'a [u8]),
}

/// What someone may do in a desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Access {
    Watching,
    Control,
    /// Has control, and decides about the others.
    Owner,
}

impl From<Result<messages_capnp::Access, capnp::NotInSchema>> for Access {
    fn from(access: Result<messages_capnp::Access, capnp::NotInSchema>) -> Self {
        match access {
            Ok(messages_capnp::Access::Owner) => Self::Owner,
            Ok(messages_capnp::Access::Control) => Self::Control,
            // Something new must not allow more than this version knows of.
            Ok(messages_capnp::Access::Watching) | Err(_) => Self::Watching,
        }
    }
}

impl From<Access> for messages_capnp::Access {
    fn from(access: Access) -> Self {
        match access {
            Access::Watching => Self::Watching,
            Access::Control => Self::Control,
            Access::Owner => Self::Owner,
        }
    }
}

/// Someone who is connected to a desktop.
#[derive(Debug, Clone, PartialEq)]
pub struct Person<'a> {
    pub number: u64,
    pub name: Cow<'a, str>,
    pub access: Access,
    pub is_you: bool,
    pub asks_for_control: bool,
    pub picture: Cow<'a, [u8]>,
    /// A program that people can talk to in the chat.
    pub is_agent: bool,
}

/// In pixels from the top left of the desktop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// A part of what someone draws over the desktop.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// The desktop fills this in.
    pub person: u64,
    /// Otherwise this continues the person's last one.
    pub starts: bool,
    pub tool: Tool,
    pub points: Vec<Point>,
    /// Which one of the person's it is. A part that continues a line has the same.
    pub number: u32,
    /// Only for that tool, and only where it starts.
    pub text: String,
    /// How high a line of the text is.
    pub size: u16,
}

/// One drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    pub person: u64,
    pub number: u32,
}

/// The size of the whiteboard, in pixels like those of its points.
pub const BOARD: (u32, u32) = (1920, 1080);

/// What someone does on the whiteboard.
#[derive(Debug, Clone, PartialEq)]
pub enum OnBoard {
    Draw(Line),
    Erase(Mark),
    Undo,
    Clear,
    Point(Point),
}

/// The largest desktop that nobody has to shrink. All zero if nobody else is there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Fit {
    pub width: u16,
    pub height: u16,
    /// Whether the desktop is at most as large as this was then.
    pub is_on: bool,
}

/// How someone gets the picture at the moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quality {
    /// The most that the video takes now.
    pub kilobits_per_second: u32,
    pub limit: Limit,
    /// Whether a GPU encodes it.
    pub on_gpu: bool,
    /// Pictures of the desktop that this person didn't get, since the last answer.
    pub missed: u32,
    /// How busy the desktop's computer is. One is all of it. None if it doesn't say.
    pub processor: Option<f32>,
    /// The same for its GPUs.
    pub graphics: Option<f32>,
}

/// What someone writes in the chat. Zero is for no other message.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Message<'a> {
    pub text: &'a str,
    pub reply_to: u64,
    /// The person's message that this replaces.
    pub changes: u64,
    /// A PNG, JPEG or WebP file. Empty if there is none.
    pub image: &'a [u8],
}

/// Everyone who reacted to a message in the same way.
#[derive(Debug, Clone, PartialEq)]
pub struct Reactions<'a> {
    pub emoji: Cow<'a, str>,
    pub names: Vec<Cow<'a, str>>,
    pub is_yours: bool,
}

/// What someone has written in the chat.
#[derive(Debug, Clone, PartialEq)]
pub struct Said<'a> {
    /// Later ones are higher.
    pub number: u64,
    pub person: u64,
    pub name: Cow<'a, str>,
    pub text: Cow<'a, str>,
    /// In seconds since 1970.
    pub time: u64,
    pub is_you: bool,
    pub reply_to: u64,
    pub has_changed: bool,
    /// Deleted. The rest is empty.
    pub is_gone: bool,
    pub reactions: Vec<Reactions<'a>>,
    pub image: Cow<'a, [u8]>,
    /// If `image` is empty, the client has it already, or it is too old.
    pub has_image: bool,
    /// None if a person wrote it.
    pub answer: Option<Answer<'a>>,
}

/// More about a message from an agent. It changes while the agent works.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer<'a> {
    pub state: AnswerState,
    /// What it has done, or is doing.
    pub steps: Vec<(Cow<'a, str>, AnswerState)>,
    pub permission: Option<Permission<'a>>,
    /// Whether this person can stop it and answer the question.
    pub may_decide: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerState {
    Working,
    Done,
    Failed,
    Stopped,
}

/// What an agent wants to do. Someone has to allow it first.
#[derive(Debug, Clone, PartialEq)]
pub struct Permission<'a> {
    pub title: Cow<'a, str>,
    /// Such as the whole command. Only for those who may decide.
    pub detail: Cow<'a, str>,
    pub choices: Vec<Choice<'a>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Choice<'a> {
    pub id: Cow<'a, str>,
    pub name: Cow<'a, str>,
    pub is_yes: bool,
}

impl From<Result<messages_capnp::answer::State, capnp::NotInSchema>> for AnswerState {
    fn from(state: Result<messages_capnp::answer::State, capnp::NotInSchema>) -> Self {
        use messages_capnp::answer::State;
        match state {
            Ok(State::Working) => Self::Working,
            Ok(State::Done) => Self::Done,
            Ok(State::Failed) => Self::Failed,
            // Whatever is new, nothing goes on.
            Ok(State::Stopped) | Err(_) => Self::Stopped,
        }
    }
}

impl From<AnswerState> for messages_capnp::answer::State {
    fn from(state: AnswerState) -> Self {
        match state {
            AnswerState::Working => Self::Working,
            AnswerState::Done => Self::Done,
            AnswerState::Failed => Self::Failed,
            AnswerState::Stopped => Self::Stopped,
        }
    }
}

impl<'a> Answer<'a> {
    fn bytes(&self) -> usize {
        let steps = self.steps.iter().map(|(title, _)| title.len() + 32);
        let permission = self.permission.iter().map(|permission| {
            let choices = permission.choices.iter();
            let choices = choices.map(|one| one.id.len() + one.name.len() + 48);
            permission.title.len() + permission.detail.len() + 64 + choices.sum::<usize>()
        });
        steps.sum::<usize>() + permission.sum::<usize>() + 48
    }

    fn read(from: messages_capnp::answer::Reader<'a>) -> Result<Self, Error> {
        let steps = from.get_steps()?.iter().map(|one| {
            let title = one.get_title()?.to_str()?;
            Ok((title.into(), one.get_state().into()))
        });
        let permission = if from.has_permission() {
            let permission = from.get_permission()?;
            let choices = permission.get_choices()?.iter().map(|one| {
                Ok(Choice {
                    id: one.get_id()?.to_str()?.into(),
                    name: one.get_name()?.to_str()?.into(),
                    is_yes: one.get_is_yes(),
                })
            });
            Some(Permission {
                title: permission.get_title()?.to_str()?.into(),
                detail: permission.get_detail()?.to_str()?.into(),
                choices: choices.collect::<Result<_, Error>>()?,
            })
        } else {
            None
        };
        Ok(Self {
            state: from.get_state().into(),
            steps: steps.collect::<Result<_, Error>>()?,
            permission,
            may_decide: from.get_may_decide(),
        })
    }

    fn write(&self, mut to: messages_capnp::answer::Builder) {
        to.set_state(self.state.into());
        to.set_may_decide(self.may_decide);
        if let Some(permission) = &self.permission {
            let mut to = to.reborrow().init_permission();
            to.set_title(&*permission.title);
            to.set_detail(&*permission.detail);
            let mut choices = to.init_choices(permission.choices.len() as u32);
            for (index, one) in (0..).zip(&permission.choices) {
                let mut to = choices.reborrow().get(index);
                to.set_id(&*one.id);
                to.set_name(&*one.name);
                to.set_is_yes(one.is_yes);
            }
        }
        let mut steps = to.init_steps(self.steps.len() as u32);
        for (index, (title, state)) in (0..).zip(&self.steps) {
            let mut to = steps.reborrow().get(index);
            to.set_title(&**title);
            to.set_state((*state).into());
        }
    }
}

impl Said<'_> {
    fn bytes(&self) -> usize {
        let reactions = self.reactions.iter().map(|one| {
            let names = one.names.iter().map(|name| name.len() + 24);
            one.emoji.len() + 48 + names.sum::<usize>()
        });
        let answer = self.answer.as_ref().map_or(0, Answer::bytes);
        let text = self.name.len() + self.text.len();
        text + self.image.len() + reactions.sum::<usize>() + answer + 120
    }
}

/// Everything but a circle is darker.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light {
    /// The desktop fills this in.
    pub person: u64,
    pub place: Point,
    /// Zero is for no light.
    pub radius: u16,
}

/// Where someone points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointer {
    pub person: u64,
    pub place: Point,
    pub look: Look,
}

/// An enum that the schema has too. Something from a newer version becomes the first of them.
macro_rules! shared_enum {
    ($(#[$about:meta])* $name:ident { $first:ident, $($other:ident),+ }) => {
        $(#[$about])*
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
        pub enum $name {
            #[default]
            $first,
            $($other),+
        }

        impl From<Result<messages_capnp::$name, capnp::NotInSchema>> for $name {
            fn from(from: Result<messages_capnp::$name, capnp::NotInSchema>) -> Self {
                match from {
                    $(Ok(messages_capnp::$name::$other) => Self::$other,)+
                    Ok(messages_capnp::$name::$first) | Err(_) => Self::$first,
                }
            }
        }

        impl From<$name> for messages_capnp::$name {
            fn from(from: $name) -> Self {
                match from {
                    $name::$first => Self::$first,
                    $($name::$other => Self::$other),+
                }
            }
        }
    };
}

shared_enum!(
    /// What someone draws with. The last three go from the first point to the last.
    Tool {
        Pen,
        Marker,
        Arrow,
        Rectangle,
        Oval,
        Text
    }
);
shared_enum!(
    /// What keeps the picture from being better. The last is what the person allows.
    Limit {
        Nothing,
        Connection,
        Person
    }
);
shared_enum!(
    /// How others see someone's pointer.
    Look { Name, Arrow, Dot }
);

/// What others show, whenever it changes. It counts in this order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shown {
    /// Whose drawings are gone. Zero for everyone's.
    pub cleared: Vec<u64>,
    /// Whose last drawing is gone.
    pub undone: Vec<u64>,
    pub erased: Vec<Mark>,
    pub lines: Vec<Line>,
    pub pointers: Vec<Pointer>,
    /// Only if it has changed.
    pub light: Option<Light>,
}

impl Line {
    fn read(from: messages_capnp::line::Reader) -> Result<Self, Error> {
        Ok(Self {
            person: from.get_person(),
            starts: from.get_starts(),
            tool: from.get_tool().into(),
            points: from.get_points()?.iter().map(Point::read).collect(),
            number: from.get_number(),
            text: from.get_text()?.to_string()?,
            size: from.get_size(),
        })
    }

    fn write(&self, mut to: messages_capnp::line::Builder) {
        to.set_person(self.person);
        to.set_starts(self.starts);
        to.set_tool(self.tool.into());
        to.set_number(self.number);
        to.set_size(self.size);
        if !self.text.is_empty() {
            to.set_text(&self.text);
        }
        let mut points = to.init_points(self.points.len() as u32);
        for (index, point) in (0..).zip(&self.points) {
            point.write(points.reborrow().get(index));
        }
    }

    /// How much of a message it takes.
    fn bytes(&self) -> usize {
        self.points.len() * size_of::<Point>() + self.text.len() + 64
    }

    pub fn mark(&self) -> Mark {
        Mark {
            person: self.person,
            number: self.number,
        }
    }
}

impl Mark {
    fn read(from: messages_capnp::mark::Reader) -> Self {
        Self {
            person: from.get_person(),
            number: from.get_number(),
        }
    }

    fn write(self, mut to: messages_capnp::mark::Builder) {
        to.set_person(self.person);
        to.set_number(self.number);
    }
}

impl OnBoard {
    fn read(from: messages_capnp::on_board::Reader) -> Result<Self, Error> {
        use messages_capnp::on_board::Which;
        Ok(match from.which()? {
            Which::Draw(line) => Self::Draw(Line::read(line?)?),
            Which::Erase(mark) => Self::Erase(Mark::read(mark?)),
            Which::Undo(()) => Self::Undo,
            Which::Clear(()) => Self::Clear,
            Which::Point(point) => Self::Point(Point::read(point?)),
        })
    }

    fn write(&self, mut to: messages_capnp::on_board::Builder) {
        match self {
            Self::Draw(line) => line.write(to.init_draw()),
            Self::Erase(mark) => mark.write(to.init_erase()),
            Self::Undo => to.set_undo(()),
            Self::Clear => to.set_clear(()),
            Self::Point(point) => point.write(to.init_point()),
        }
    }
}

impl Light {
    fn read(from: messages_capnp::light::Reader) -> Result<Self, Error> {
        Ok(Self {
            person: from.get_person(),
            place: Point::read(from.get_place()?),
            radius: from.get_radius(),
        })
    }

    fn write(self, mut to: messages_capnp::light::Builder) {
        to.set_person(self.person);
        to.set_radius(self.radius);
        self.place.write(to.init_place());
    }
}

impl Pointer {
    fn read(from: messages_capnp::pointer::Reader) -> Result<Self, Error> {
        Ok(Self {
            person: from.get_person(),
            place: Point::read(from.get_place()?),
            look: from.get_look().into(),
        })
    }

    fn write(self, mut to: messages_capnp::pointer::Builder) {
        to.set_person(self.person);
        to.set_look(self.look.into());
        self.place.write(to.init_place());
    }
}

impl Point {
    fn read(from: messages_capnp::point::Reader) -> Self {
        Self {
            x: from.get_x(),
            y: from.get_y(),
        }
    }

    fn write(self, mut to: messages_capnp::point::Builder) {
        to.set_x(self.x);
        to.set_y(self.y);
    }
}

impl Shown {
    fn read(from: messages_capnp::shown::Reader) -> Result<Self, Error> {
        let lines = from.get_lines()?.iter().map(Line::read);
        let pointers = from.get_pointers()?.iter().map(Pointer::read);
        let light = from.has_light().then(|| Light::read(from.get_light()?));
        Ok(Self {
            cleared: from.get_cleared()?.iter().collect(),
            undone: from.get_undone()?.iter().collect(),
            erased: from.get_erased()?.iter().map(Mark::read).collect(),
            lines: lines.collect::<Result<_, Error>>()?,
            pointers: pointers.collect::<Result<_, Error>>()?,
            light: light.transpose()?,
        })
    }

    fn write(&self, mut to: messages_capnp::shown::Builder) {
        let mut cleared = to.reborrow().init_cleared(self.cleared.len() as u32);
        for (index, person) in (0..).zip(&self.cleared) {
            cleared.set(index, *person);
        }
        let mut undone = to.reborrow().init_undone(self.undone.len() as u32);
        for (index, person) in (0..).zip(&self.undone) {
            undone.set(index, *person);
        }
        let mut erased = to.reborrow().init_erased(self.erased.len() as u32);
        for (index, mark) in (0..).zip(&self.erased) {
            mark.write(erased.reborrow().get(index));
        }
        if let Some(light) = self.light {
            light.write(to.reborrow().init_light());
        }
        let mut lines = to.reborrow().init_lines(self.lines.len() as u32);
        for (index, line) in (0..).zip(&self.lines) {
            line.write(lines.reborrow().get(index));
        }
        let mut pointers = to.init_pointers(self.pointers.len() as u32);
        for (index, pointer) in (0..).zip(&self.pointers) {
            pointer.write(pointers.reborrow().get(index));
        }
    }

    fn bytes(&self) -> usize {
        let lines: usize = self.lines.iter().map(Line::bytes).sum();
        let people = self.cleared.len() + self.undone.len();
        people * 8 + self.erased.len() * 16 + lines + self.pointers.len() * 40 + 48
    }
}

impl Person<'_> {
    pub fn into_owned(self) -> Person<'static> {
        Person {
            number: self.number,
            name: self.name.into_owned().into(),
            access: self.access,
            is_you: self.is_you,
            asks_for_control: self.asks_for_control,
            picture: self.picture.into_owned().into(),
            is_agent: self.is_agent,
        }
    }
}

impl Said<'_> {
    pub fn into_owned(self) -> Said<'static> {
        let reactions = self.reactions.into_iter().map(|one| Reactions {
            emoji: own(one.emoji),
            names: one.names.into_iter().map(own).collect(),
            is_yours: one.is_yours,
        });
        Said {
            name: own(self.name),
            text: own(self.text),
            reactions: reactions.collect(),
            image: self.image.into_owned().into(),
            answer: self.answer.map(Answer::into_owned),
            ..self
        }
    }
}

impl Answer<'_> {
    fn into_owned(self) -> Answer<'static> {
        let steps = self.steps.into_iter();
        let permission = self.permission.map(|permission| Permission {
            title: own(permission.title),
            detail: own(permission.detail),
            choices: (permission.choices.into_iter())
                .map(|choice| Choice {
                    id: own(choice.id),
                    name: own(choice.name),
                    is_yes: choice.is_yes,
                })
                .collect(),
        });
        Answer {
            steps: steps.map(|(title, state)| (own(title), state)).collect(),
            permission,
            ..self
        }
    }
}

fn own(text: Cow<str>) -> Cow<'static, str> {
    text.into_owned().into()
}

/// The schema says what these mean.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Character {
    pub code: u16,
    pub level: u8,
    pub character: u32,
}

/// How to reach a desktop over the network.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Direct {
    pub port: u16,
    pub certificate: Fingerprint,
}

/// The camera that an app in the desktop needs.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WantedCamera<'a> {
    /// The one that films now. Empty if none does, or this person may not.
    pub app: &'a str,
    /// The size that suits it. Others work too.
    pub width: u16,
    pub height: u16,
}

/// A message from the server.
#[derive(Debug, Clone, PartialEq)]
pub enum ToClient<'a> {
    Welcome {
        version: u16,
        title: &'a str,
        width: u16,
        height: u16,
        /// The secret for coming back, if the client needs one.
        token: &'a [u8],
        /// Where the token works, if that isn't the place that this comes from.
        direct: Option<Direct>,
        /// Nobody connected can change how large the desktop is.
        size_stays: bool,
        /// The addresses of the computer's network cards with six bytes each, for waking it up
        /// later. Only for the owner.
        cards: &'a [u8],
        /// For `Hello` when the connection is lost for a moment. Empty if the desktop has no password.
        passed: &'a [u8],
    },
    /// The person's password, about which `PasswordStart` and `PasswordProof` only prove something.
    AskPassword,
    /// The person's SSH key has to sign this, after the hash of the certificate.
    Sign {
        key: &'a [u8],
        challenge: &'a [u8],
    },
    /// Sign in at this port instead, on the same computer.
    GoTo(u16),
    Refused(&'a str),
    Picture(Picture<'a>),
    Cursor(Cursor<'a>),
    Ended(&'a str),
    PasswordAnswer(&'a [u8]),
    /// The answer to `ToServer::AreYouThere`.
    Here,
    Quality(Quality),
    /// Whether this person may read and write the chat.
    MayChat(bool),
    /// Whether this person may use the whiteboard.
    MayUseBoard(bool),
    /// What is new on it.
    Board(Shown),
    Files(FilesTold<'a>),
    MayListen(bool),
    /// The app in the desktop that records now. Empty if none does, or this person may not speak.
    WantMicrophone(&'a str),
    WantCamera(WantedCamera<'a>),
    /// The number of the [`ToServer::Film`] that has just arrived.
    Filmed(u64),
    Shake(Shake),
    /// Whether apps look for smart cards, and this person may offer theirs.
    WantCards(bool),
    /// Those for one card come one after the other.
    CardCall(CardCall<'a>),
    /// Whether this person may offer their security keys.
    WantKeys(bool),
    KeyCall(KeyCall<'a>),
    /// Whether this person may connect devices to the desktop.
    MayConnect(bool),
    Serial(Serial<'a>),
    Usb(Usb<'a>),
    Channel(Channel<&'a str>),
    MayCall(MayCall),
    /// Everyone in the call. Empty if there is none.
    Callers(Vec<Caller>),
    /// 10 ms of the others in the call, already mixed.
    Voices {
        number: u64,
        packet: &'a [u8],
    },
    /// What the camera of someone in the call sees.
    Face {
        person: u64,
        filmed: Filmed<'a>,
    },
    /// The number of the [`ToServer::ShowFace`] that has just arrived.
    FaceArrived(u64),
    /// Someone needs the next [`ToServer::ShowFace`] to be whole.
    WantFace,
    /// About the clipboard history.
    Clippings(Clippings<'a>),
    /// 10 ms of it. Numbers count on while there is silence, which isn't sent.
    Sound {
        number: u64,
        packet: &'a [u8],
    },
    /// What someone has written in the chat, or what was written before this person came. The
    /// same number again means that the message has changed.
    Said(Vec<Said<'a>>),
    /// The others who are writing in the chat.
    Typing(Vec<u64>),
    /// Everyone who is connected.
    People(Vec<Person<'a>>),
    Copied(Clipboard<'a>),
    /// Something this person tried isn't allowed, and why.
    Blocked(&'a str),
    /// Something that signing in needs.
    Question {
        text: &'a str,
        /// Whether to hide the answer while it is typed.
        is_secret: bool,
    },
    /// What the administrator wants people to read before they sign in, in Markdown.
    Banner(&'a str),
    /// The desktop that this connection leads to from now on.
    OpenedDesktop(Spot<'a>),
    /// Where the person signs in with their browser. What comes back from there goes into a new
    /// `SignIn`, over another connection.
    SignInAt(&'a str),
    /// What the others show.
    Shown(Shown),
    /// Only for the owner.
    Fit(Fit),
    /// Whether other programs may not capture the client's window.
    BlockCapture(bool),
    /// Where the desktop's monitors are.
    Monitors(Vec<Monitor>),
    /// Only from a desktop that shows one app and nothing else.
    App(App<'a>),
    Code(Code<'a>),
    SignedIn {
        /// For coming back without signing in.
        token: &'a [u8],
        desktops: Vec<OwnDesktop<'a>>,
        /// The servers that a gateway can't reach now.
        missing: Vec<&'a str>,
        /// Only for gateways.
        load: Load,
        /// The kinds of desktops that they can start. Empty if there is only one.
        pools: Vec<&'a str>,
    },
    /// What lets the person in on each server. Only between the two parts of a gateway.
    Notes(Vec<Note<'a>>),
    /// To `ToServer::Ask`, as JSON.
    Report(&'a str),
    /// From the administrator.
    Announcement(&'a str),
    /// Only for the owner. None once it is over.
    Problem(Option<Problem<'a>>),
    /// Why a new desktop takes longer than usual.
    Waiting(&'a str),
    /// Whether the desktop is recorded now.
    Recording(Recording<'a>),
    Recordings(RecordingsTold<'a>),
}

/// Where a desktop is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Spot<'a> {
    /// What the gateway calls it. Empty without a gateway.
    pub server: &'a str,
    pub display: u32,
}

impl From<u32> for Spot<'_> {
    fn from(display: u32) -> Self {
        Self {
            server: "",
            display,
        }
    }
}

impl<'a> Spot<'a> {
    fn read(spot: spot::Reader<'a>) -> Result<Self, Error> {
        Ok(Self {
            server: spot.get_server()?.to_str()?,
            display: spot.get_display(),
        })
    }

    fn write(self, mut to: spot::Builder) {
        to.set_server(self.server);
        to.set_display(self.display);
    }
}

/// Lets a person in on one server, once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Note<'a> {
    pub server: &'a str,
    pub note: &'a [u8],
}

/// How busy a server is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Load {
    /// The share of its processors, memory or GPU that is in use, whichever is most.
    pub used: f32,
    /// Everyone's.
    pub desktops: u16,
    pub processors: u16,
    /// An administrator wants no new desktops there.
    pub is_resting: bool,
}

/// With the computer that the desktop is on, and what someone can do about it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Problem<'a> {
    pub title: &'a str,
    pub text: &'a str,
    /// For a terminal on the computer that the desktop is on.
    pub command: &'a str,
}

/// Leads another device to the desktop, once.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Code<'a> {
    /// For a browser. Empty if the network can't reach the desktop.
    pub link: Cow<'a, str>,
    /// The same as a QR code, row by row, with one byte for each square. Zero is light.
    pub squares: Cow<'a, [u8]>,
}

impl Code<'_> {
    pub fn into_owned(self) -> Code<'static> {
        Code {
            link: self.link.into_owned().into(),
            squares: self.squares.into_owned().into(),
        }
    }
}

/// The app that a desktop shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct App<'a> {
    /// Of its main window. Empty while it has none.
    pub title: Cow<'a, str>,
    /// A PNG file. Empty if it has none, or if it is still the same.
    pub icon: Cow<'a, [u8]>,
    pub is_full_screen: bool,
    /// How large it would like the desktop to be, if it asks for that now.
    pub wants: Option<(u16, u16)>,
}

impl App<'_> {
    pub fn into_owned(self) -> App<'static> {
        App {
            title: self.title.into_owned().into(),
            icon: self.icon.into_owned().into(),
            ..self
        }
    }
}

/// How someone gets in to the managed service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignIn<'a> {
    pub version: u16,
    pub account: &'a str,
    pub token: &'a [u8],
    /// Where the organization's provider can send the person's browser. Empty if they want to use
    /// their account's password.
    pub return_to: &'a str,
    /// What came back from the provider.
    pub response: &'a str,
    pub uses_certificate: bool,
    /// From Kerberos.
    pub ticket: &'a [u8],
    /// Where Fae's own client waits for the browser, on the person's computer. Zero for browsers.
    pub client_port: u16,
    /// From a gateway that has signed them in.
    pub note: &'a [u8],
    /// The public SSH keys that the client can sign with. [`keys`] and [`with_keys`] know the form.
    pub keys: &'a [u8],
    /// Whether the client understands `AskPassword`.
    pub proves_password: bool,
}

/// Writes public SSH keys one after another.
pub fn with_keys<'a>(keys: impl IntoIterator<Item = &'a [u8]>) -> Vec<u8> {
    let parts = keys.into_iter().flat_map(|key| {
        let length = u32::try_from(key.len()).expect("keys are short");
        [length.to_be_bytes().to_vec(), key.to_vec()]
    });
    parts.flatten().collect()
}

/// Reads them again. What is damaged ends it.
pub fn keys(mut all: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let (length, rest) = all.split_first_chunk()?;
        let length = usize::try_from(u32::from_be_bytes(*length)).ok()?;
        let (key, rest) = rest.split_at_checked(length)?;
        all = rest;
        Some(key)
    })
}

impl Default for SignIn<'_> {
    fn default() -> Self {
        Self {
            version: VERSION,
            account: "",
            token: &[],
            return_to: "",
            response: "",
            uses_certificate: false,
            ticket: &[],
            client_port: 0,
            note: &[],
            keys: &[],
            proves_password: false,
        }
    }
}

impl SignIn<'_> {
    fn bytes(&self) -> usize {
        self.account.len()
            + self.token.len()
            + self.return_to.len()
            + self.response.len()
            + self.ticket.len()
            + self.note.len()
            + self.keys.len()
    }

    fn write(self, mut to: sign_in::Builder) {
        to.set_version(self.version);
        to.set_account(self.account);
        to.set_token(self.token);
        to.set_return_to(self.return_to);
        to.set_response(self.response);
        to.set_uses_certificate(self.uses_certificate);
        to.set_ticket(self.ticket);
        to.set_client_port(self.client_port);
        to.set_note(self.note);
        to.set_keys(self.keys);
        to.set_proves_password(self.proves_password);
    }
}

/// One of the desktops of someone who has signed in.
#[derive(Debug, Clone, PartialEq)]
pub struct OwnDesktop<'a> {
    pub display: u32,
    /// Empty if it has none.
    pub name: Cow<'a, str>,
    /// What it runs, such as `Xfce Session`.
    pub program: Cow<'a, str>,
    /// Empty without a gateway.
    pub server: Cow<'a, str>,
}

impl OwnDesktop<'_> {
    pub fn spot(&self) -> Spot<'_> {
        Spot {
            server: &self.server,
            display: self.display,
        }
    }

    pub fn into_owned(self) -> OwnDesktop<'static> {
        OwnDesktop {
            display: self.display,
            name: self.name.into_owned().into(),
            program: self.program.into_owned().into(),
            server: self.server.into_owned().into(),
        }
    }
}

/// How `Picture::data` is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    H264,
    /// With a color for each pixel.
    Av1,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Picture<'a> {
    pub number: u64,
    pub whole: bool,
    pub width: u16,
    pub height: u16,
    pub format: Format,
    pub data: &'a [u8],
    /// What is missing in `data` for a color of each pixel. The schema describes it.
    pub color: &'a [u8],
    /// Where that is out of date, as `color::count` writes it.
    pub coarse: &'a [u8],
    pub strips: Vec<Strip<'a>>,
    /// Which blocks have their original pixels now, as `color::count` writes it.
    pub exact: &'a [u8],
}

/// The original pixels of some blocks in a row of them, as `fae-strips` packs them.
#[derive(Debug, Clone, PartialEq)]
pub struct Strip<'a> {
    pub row: u16,
    /// Which ones, as `color::count` writes it.
    pub blocks: Cow<'a, [u8]>,
    pub pixels: Cow<'a, [u8]>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cursor<'a> {
    pub width: u16,
    pub height: u16,
    pub hotspot: (u16, u16),
    pub pixels: &'a [u8],
}

/// A message as it arrived. Reading it borrows its data instead of copying it.
pub struct Received(capnp::message::Reader<OnePiece>);

impl fmt::Debug for Received {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        to.write_str("Received")
    }
}

struct OnePiece(Vec<Word>);

impl ReaderSegments for OnePiece {
    fn get_segment(&self, index: u32) -> Option<&[u8]> {
        (index == 0).then(|| Word::words_to_bytes(&self.0))
    }
}

/// Waits for the next message. None if the other side has closed the connection.
pub async fn receive(from: &mut (impl AsyncRead + Unpin)) -> io::Result<Option<Received>> {
    receive_up_to(LARGEST, from).await
}

/// The same from a client, which may belong to someone who can only watch.
pub async fn receive_from_client(
    from: &mut (impl AsyncRead + Unpin),
) -> io::Result<Option<Received>> {
    receive_up_to(LARGEST_FROM_CLIENT, from).await
}

/// Waits for the first message, from someone who may be a stranger. It has to be small, so
/// that they can't make this program use much memory.
pub async fn receive_first(from: &mut (impl AsyncRead + Unpin)) -> io::Result<Option<Received>> {
    receive_up_to(LARGEST_FIRST, from).await
}

/// How long the message is that starts like this, in bytes. None if it isn't one.
pub fn length(start: &[u8]) -> Option<usize> {
    let (more, rest) = start.split_first_chunk::<4>()?;
    let words = u32::from_le_bytes(*rest.first_chunk()?) as usize;
    let is_message = *more == [0; 4] && (1..=LARGEST / size_of::<Word>()).contains(&words);
    is_message.then_some(8 + words * size_of::<Word>())
}

async fn receive_up_to(
    largest: usize,
    from: &mut (impl AsyncRead + Unpin),
) -> io::Result<Option<Received>> {
    // How many pieces follow the first one, and the size of the first in words.
    let mut start = [0; 8];
    if from.read(&mut start[..1]).await? == 0 {
        return Ok(None);
    }
    from.read_exact(&mut start[1..]).await?;
    let [more, size] = [&start[..4], &start[4..]]
        .map(|part| u32::from_le_bytes(part.try_into().expect("it has four bytes")));
    let size = size as usize;
    if more != 0 || size == 0 || size > largest / size_of::<Word>() {
        let problem = "the other side sent something that isn't a Fae message";
        return Err(io::Error::new(io::ErrorKind::InvalidData, problem));
    }
    let mut words = Word::allocate_zeroed_vec(size);
    from.read_exact(Word::words_to_bytes_mut(&mut words))
        .await?;
    Ok(Some(Received::new(words)))
}

/// Sends bytes from `to_bytes`.
pub async fn send(to: &mut (impl AsyncWrite + Unpin), message: &[u8]) -> io::Result<()> {
    to.write_all(message).await?;
    to.flush().await
}

impl Received {
    fn new(words: Vec<Word>) -> Self {
        let mut limits = ReaderOptions::new();
        limits.traversal_limit_in_words(Some(LARGEST / size_of::<Word>()));
        Self(capnp::message::Reader::new(OnePiece(words), limits))
    }

    /// Reads one that came inside another. None if it isn't one.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let (start, rest) = bytes.split_first_chunk::<8>()?;
        let size = u32::try_from(rest.len() / size_of::<Word>()).ok()?;
        let is_whole = start[..4] == [0; 4] && start[4..] == size.to_le_bytes();
        if size == 0 || !is_whole || rest.len() % size_of::<Word>() != 0 {
            return None;
        }
        let mut words = Word::allocate_zeroed_vec(size as usize);
        Word::words_to_bytes_mut(&mut words).copy_from_slice(rest);
        Some(Self::new(words))
    }

    /// The message as it arrived, for passing it on.
    pub fn into_bytes(self) -> Vec<u8> {
        let OnePiece(words) = self.0.into_segments();
        let size = u32::try_from(words.len()).expect("it has arrived");
        [&[0; 4], &size.to_le_bytes(), Word::words_to_bytes(&words)].concat()
    }

    /// None if this version doesn't know the message, which it should then ignore.
    pub fn to_server(&self) -> Result<Option<ToServer<'_>>, Error> {
        use to_server::Which;
        let message = self.0.get_root::<to_server::Reader>()?;
        let Ok(which) = message.which() else {
            return Ok(None);
        };
        Ok(Some(match which {
            Which::Hello(hello) => {
                let hello = hello?;
                ToServer::Hello {
                    version: hello.get_version(),
                    secret: hello.get_secret()?,
                    wants_direct: hello.get_wants_direct(),
                    blocks_capture: hello.get_blocks_capture(),
                    passed: hello.get_passed()?,
                }
            }
            Which::Key(key) => {
                let key = key?;
                ToServer::Key {
                    code: key.get_code(),
                    down: key.get_down(),
                }
            }
            Which::Pointer(point) => {
                let point = point?;
                ToServer::Pointer {
                    x: point.get_x(),
                    y: point.get_y(),
                }
            }
            Which::Button(button) => {
                let button = button?;
                ToServer::Button {
                    code: button.get_code(),
                    down: button.get_down(),
                }
            }
            Which::Scroll(scroll) => {
                let scroll = scroll?;
                ToServer::Scroll {
                    x: scroll.get_x(),
                    y: scroll.get_y(),
                }
            }
            Which::Received(picture) => ToServer::Arrived {
                picture,
                waited: Duration::ZERO,
                there: None,
            },
            Which::Arrived(arrived) => {
                let arrived = arrived?;
                ToServer::Arrived {
                    picture: arrived.get_picture(),
                    waited: Duration::from_micros(arrived.get_waited().into()),
                    there: Some(Duration::from_micros(arrived.get_there()))
                        .filter(|there| !there.is_zero()),
                }
            }
            Which::StartOver(()) => ToServer::StartOver,
            Which::PasswordProof(proof) => ToServer::PasswordProof(proof?),
            Which::Layout(layout) => ToServer::Layout(layout?.to_str()?),
            Which::Keymap(keymap) => ToServer::Keymap(keymap?.to_str()?),
            Which::LayoutInKeymap(number) => ToServer::LayoutInKeymap(number),
            Which::LessData(less) => ToServer::LessData(less),
            Which::DecodesAv1(can) => ToServer::DecodesAv1(can),
            Which::ScreenRate(rate) => ToServer::ScreenRate(rate),
            Which::PasswordStart(first) => ToServer::PasswordStart(first?),
            Which::Signature(signature) => ToServer::Signature(signature?),
            Which::Identified(who) => ToServer::Identified(who?.to_str()?),
            Which::Call(call) => ToServer::Call(InCall::read(call?)),
            Which::Talk(sound) => {
                let sound = sound?;
                ToServer::Talk {
                    number: sound.get_number(),
                    packet: sound.get_packet()?,
                }
            }
            Which::ShowFace(filmed) => ToServer::ShowFace(Filmed::read(filmed?)?),
            Which::Clippings(what) => ToServer::Clippings(read_clippings(what?)?),
            Which::Limit(limit) => ToServer::Limit(limit),
            Which::Video(rate) => {
                let rate = rate?;
                ToServer::Video(VideoRate {
                    ideal: rate.get_ideal(),
                    most: rate.get_most(),
                })
            }
            Which::AreYouThere(()) => ToServer::AreYouThere,
            Which::Text(text) => ToServer::Text(text?.to_str()?),
            Which::Characters(characters) => {
                let characters = characters?.iter().map(|character| Character {
                    code: character.get_code(),
                    level: character.get_level(),
                    character: character.get_character(),
                });
                ToServer::Characters(characters.collect())
            }
            Which::SetAccess(change) => {
                let change = change?;
                ToServer::SetAccess {
                    person: change.get_person(),
                    access: change.get_access().into(),
                }
            }
            Which::Remove(person) => ToServer::Remove(person),
            Which::AskForPeople(()) => ToServer::AskForPeople,
            Which::OfferText(()) | Which::Paste(_) | Which::Clipboard(_) => return Ok(None),
            Which::Copied(what) => return Ok(Clipboard::read(what?)?.map(ToServer::Copied)),
            Which::SignIn(sign_in) => {
                let sign_in = sign_in?;
                ToServer::SignIn(SignIn {
                    version: sign_in.get_version(),
                    account: sign_in.get_account()?.to_str()?,
                    token: sign_in.get_token()?,
                    return_to: sign_in.get_return_to()?.to_str()?,
                    response: sign_in.get_response()?.to_str()?,
                    uses_certificate: sign_in.get_uses_certificate(),
                    ticket: sign_in.get_ticket()?,
                    client_port: sign_in.get_client_port(),
                    note: sign_in.get_note()?,
                    keys: sign_in.get_keys()?,
                    proves_password: sign_in.get_proves_password(),
                })
            }
            Which::Answer(text) => ToServer::Answer(text?.to_str()?),
            Which::OpenDesktop(display) => ToServer::OpenDesktop(display.into()),
            Which::OpenDesktopOn(spot) => ToServer::OpenDesktop(Spot::read(spot?)?),
            Which::StartDesktop(desktop) => {
                let desktop = desktop?;
                let size = desktop.get_size()?;
                ToServer::StartDesktop {
                    width: size.get_width(),
                    height: size.get_height(),
                    name: desktop.get_name()?.to_str()?,
                    elsewhere: desktop.get_elsewhere(),
                    pool: desktop.get_pool()?.to_str()?,
                }
            }
            Which::ComesFrom(address) => ToServer::ComesFrom(address?.to_str()?),
            Which::Ask(what) => ToServer::Ask(what?.to_str()?),
            Which::Announce(text) => ToServer::Announce(text?.to_str()?),
            Which::Unused69(_) | Which::Unused70(_) => return Ok(None),
            Which::Record(starts) => ToServer::Record(starts),
            Which::Remember(minutes) => ToServer::Remember(minutes),
            Which::Recordings(what) => {
                return Ok(RecordingsWanted::read(what?)?.map(ToServer::Recordings));
            }
            Which::Certificates(chain) => {
                ToServer::Certificates(chain?.iter().collect::<Result<_, Error>>()?)
            }
            Which::AskForControl(()) => ToServer::AskForControl,
            Which::Draw(line) => ToServer::Draw(Line::read(line?)?),
            Which::ClearDrawings(()) => ToServer::ClearDrawings,
            Which::UndoDrawing(()) => ToServer::UndoDrawing,
            Which::Erase(mark) => ToServer::Erase(Mark::read(mark?)),
            Which::OnBoard(what) => ToServer::OnBoard(OnBoard::read(what?)?),
            Which::Files(what) => return Ok(FilesWanted::read(what?)?.map(ToServer::Files)),
            Which::Listen(wants) => ToServer::Listen(wants),
            Which::Film(filmed) => {
                let filmed = filmed?;
                ToServer::Film {
                    number: filmed.get_number(),
                    is_whole: filmed.get_is_whole(),
                    data: filmed.get_data()?,
                }
            }
            Which::Finger(finger) => {
                let finger = finger?;
                ToServer::Finger {
                    number: finger.get_number(),
                    x: finger.get_x(),
                    y: finger.get_y(),
                    is_down: finger.get_is_down(),
                }
            }
            Which::CardReaders(readers) => {
                let readers = readers?.iter().map(CardReader::read);
                ToServer::CardReaders(readers.collect::<Result<_, Error>>()?)
            }
            Which::CardAnswer(answer) => ToServer::CardAnswer(CardAnswer::read(answer?)?),
            Which::SecurityKeys(keys) => {
                let keys = keys?.iter().map(|key| SecurityKey {
                    number: key.get_number(),
                    abilities: key.get_abilities(),
                });
                ToServer::SecurityKeys(keys.collect())
            }
            Which::KeyAnswer(answer) => ToServer::KeyAnswer(KeyAnswer::read(answer?)?),
            Which::Devices(devices) => {
                let devices = devices?.iter().map(Device::read);
                ToServer::Devices(
                    devices
                        .filter_map(Result::transpose)
                        .collect::<Result<_, _>>()?,
                )
            }
            Which::Serial(serial) => return Ok(Serial::read(serial?)?.map(ToServer::Serial)),
            Which::Usb(usb) => return Ok(Usb::read(usb?)?.map(ToServer::Usb)),
            Which::Channels(names) => {
                let names = names?.iter().map(|name| Ok(name?.to_str()?));
                ToServer::Channels(names.collect::<Result<_, Error>>()?)
            }
            Which::Channel(channel) => {
                return Ok(Channel::read(channel?)?.map(ToServer::Channel));
            }
            Which::Mouse3d(mouse) => {
                let mouse = mouse?;
                ToServer::Mouse3d(Mouse3d {
                    vendor: mouse.get_vendor(),
                    product: mouse.get_product(),
                    pushed: [mouse.get_x(), mouse.get_y(), mouse.get_z()],
                    turned: [mouse.get_turn_x(), mouse.get_turn_y(), mouse.get_turn_z()],
                    buttons: mouse.get_buttons(),
                })
            }
            Which::Gamepad(gamepad) => {
                let gamepad = gamepad?;
                let now = Gamepad {
                    buttons: gamepad.get_buttons(),
                    left: (gamepad.get_left_x(), gamepad.get_left_y()),
                    right: (gamepad.get_right_x(), gamepad.get_right_y()),
                    triggers: (gamepad.get_left_trigger(), gamepad.get_right_trigger()),
                };
                ToServer::Gamepad {
                    number: gamepad.get_number(),
                    now: gamepad.get_is_there().then_some(now),
                }
            }
            Which::Stylus(stylus) => {
                let stylus = stylus?;
                ToServer::Stylus {
                    is_near: stylus.get_is_near(),
                    stylus: Stylus {
                        x: stylus.get_x(),
                        y: stylus.get_y(),
                        pressure: stylus.get_pressure(),
                        tilt_x: stylus.get_tilt_x(),
                        tilt_y: stylus.get_tilt_y(),
                        rotation: stylus.get_rotation(),
                        is_down: stylus.get_is_down(),
                        is_eraser: stylus.get_is_eraser(),
                        buttons: stylus.get_buttons(),
                    },
                }
            }
            Which::Speak(sound) => {
                let sound = sound?;
                ToServer::Speak {
                    number: sound.get_number(),
                    packet: sound.get_packet()?,
                }
            }
            Which::Light(light) => ToServer::Light(Light::read(light?)?),
            Which::PointAs(look) => ToServer::PointAs(look.into()),
            Which::FitEveryone(is_on) => ToServer::FitEveryone(is_on),
            Which::AskForQuality(()) => ToServer::AskForQuality,
            Which::Say(message) => {
                let message = message?;
                ToServer::Say(Message {
                    text: message.get_text()?.to_str()?,
                    reply_to: message.get_reply_to(),
                    changes: message.get_changes(),
                    image: message.get_image()?,
                })
            }
            Which::React(reaction) => {
                let reaction = reaction?;
                ToServer::React {
                    message: reaction.get_message(),
                    emoji: reaction.get_emoji()?.to_str()?,
                    is_on: reaction.get_is_on(),
                }
            }
            Which::Unsay(number) => ToServer::Unsay(number),
            Which::Typing(()) => ToServer::Typing,
            Which::StopAnswer(number) => ToServer::StopAnswer(number),
            Which::Decide(decision) => {
                let decision = decision?;
                ToServer::Decide {
                    message: decision.get_message(),
                    choice: decision.get_choice()?.to_str()?,
                }
            }
            Which::ManagedDevice(()) => ToServer::ManagedDevice,
            Which::SamlForm(form) => ToServer::SamlForm(form?),
            Which::Arrange(monitors) => ToServer::Arrange(Monitor::read_all(monitors?)),
            Which::CloseApp(()) => ToServer::CloseApp,
            Which::MakeCode(place) => ToServer::MakeCode(place?.to_str()?),
            Which::Resize(size) => {
                let size = size?;
                ToServer::Resize {
                    width: size.get_width(),
                    height: size.get_height(),
                    percent: size.get_percent(),
                }
            }
        }))
    }

    /// None if this version doesn't know the message, which it should then ignore.
    pub fn to_client(&self) -> Result<Option<ToClient<'_>>, Error> {
        use to_client::Which;
        let message = self.0.get_root::<to_client::Reader>()?;
        let Ok(which) = message.which() else {
            return Ok(None);
        };
        Ok(Some(match which {
            Which::Welcome(welcome) => {
                let welcome = welcome?;
                ToClient::Welcome {
                    version: welcome.get_version(),
                    title: welcome.get_title()?.to_str()?,
                    width: welcome.get_width(),
                    height: welcome.get_height(),
                    token: welcome.get_token()?,
                    direct: match welcome.get_port() {
                        0 => None,
                        port => Some(Direct {
                            port,
                            certificate: welcome.get_certificate()?.try_into().map_err(|_| {
                                Error::failed("a certificate has the wrong size".into())
                            })?,
                        }),
                    },
                    size_stays: welcome.get_size_stays(),
                    cards: welcome.get_cards()?,
                    passed: welcome.get_passed()?,
                }
            }
            Which::Refused(reason) => ToClient::Refused(reason?.to_str()?),
            Which::Picture(picture) => {
                let picture = picture?;
                ToClient::Picture(Picture {
                    number: picture.get_number(),
                    whole: picture.get_whole(),
                    width: picture.get_width(),
                    height: picture.get_height(),
                    format: match picture.get_format()? {
                        messages_capnp::Format::H264 => Format::H264,
                        messages_capnp::Format::Av1 => Format::Av1,
                    },
                    data: picture.get_data()?,
                    color: picture.get_color()?,
                    coarse: picture.get_coarse()?,
                    strips: picture
                        .get_strips()?
                        .iter()
                        .map(|strip| {
                            Ok(Strip {
                                row: strip.get_row(),
                                blocks: strip.get_blocks()?.into(),
                                pixels: strip.get_pixels()?.into(),
                            })
                        })
                        .collect::<Result<_, Error>>()?,
                    exact: picture.get_exact()?,
                })
            }
            Which::Cursor(cursor) => {
                let cursor = cursor?;
                let (width, height) = (cursor.get_width(), cursor.get_height());
                let pixels = cursor.get_pixels()?;
                if pixels.len() != usize::from(width) * usize::from(height) * 4 {
                    return Err(Error::failed("a cursor has the wrong size".into()));
                }
                ToClient::Cursor(Cursor {
                    width,
                    height,
                    hotspot: (cursor.get_hotspot_x(), cursor.get_hotspot_y()),
                    pixels,
                })
            }
            Which::Ended(reason) => ToClient::Ended(reason?.to_str()?),
            Which::Here(()) => ToClient::Here,
            Which::Clipboard(_) | Which::WantClipboard(()) => return Ok(None),
            Which::Copied(what) => return Ok(Clipboard::read(what?)?.map(ToClient::Copied)),
            Which::Blocked(reason) => ToClient::Blocked(reason?.to_str()?),
            Which::People(people) => {
                let people = people?.iter().map(|person| {
                    Ok(Person {
                        number: person.get_number(),
                        name: person.get_name()?.to_str()?.into(),
                        access: person.get_access().into(),
                        is_you: person.get_is_you(),
                        asks_for_control: person.get_asks_for_control(),
                        picture: person.get_picture()?.into(),
                        is_agent: person.get_is_agent(),
                    })
                });
                ToClient::People(people.collect::<Result<_, Error>>()?)
            }
            Which::PasswordAnswer(answer) => ToClient::PasswordAnswer(answer?),
            Which::Banner(text) => ToClient::Banner(text?.to_str()?),
            Which::OpenedDesktop(display) => ToClient::OpenedDesktop(display.into()),
            Which::Report(text) => ToClient::Report(text?.to_str()?),
            Which::Announcement(text) => ToClient::Announcement(text?.to_str()?),
            Which::Waiting(text) => ToClient::Waiting(text?.to_str()?),
            Which::Problem(problem) => {
                let problem = problem?;
                let title = problem.get_title()?.to_str()?;
                let problem = Problem {
                    title,
                    text: problem.get_text()?.to_str()?,
                    command: problem.get_command()?.to_str()?,
                };
                ToClient::Problem((!title.is_empty()).then_some(problem))
            }
            Which::Recording(now) => ToClient::Recording(Recording::read(now?)?),
            Which::Recordings(what) => {
                return Ok(RecordingsTold::read(what?)?.map(ToClient::Recordings));
            }
            Which::Unused48(_) | Which::Unused49(_) => return Ok(None),
            Which::OpenedDesktopOn(spot) => ToClient::OpenedDesktop(Spot::read(spot?)?),
            Which::Notes(notes) => {
                let notes = notes?.iter().map(|note| {
                    Ok(Note {
                        server: note.get_server()?.to_str()?,
                        note: note.get_note()?,
                    })
                });
                ToClient::Notes(notes.collect::<Result<_, Error>>()?)
            }
            Which::SignInAt(address) => ToClient::SignInAt(address?.to_str()?),
            Which::Shown(shown) => ToClient::Shown(Shown::read(shown?)?),
            Which::Quality(quality) => {
                let quality = quality?;
                ToClient::Quality(Quality {
                    kilobits_per_second: quality.get_kilobits_per_second(),
                    limit: quality.get_limit().into(),
                    on_gpu: quality.get_on_gpu(),
                    missed: quality.get_missed(),
                    processor: Some(quality.get_processor()).filter(|share| *share >= 0.0),
                    graphics: Some(quality.get_graphics()).filter(|share| *share >= 0.0),
                })
            }
            Which::MayChat(may) => ToClient::MayChat(may),
            Which::MayUseBoard(may) => ToClient::MayUseBoard(may),
            Which::Files(what) => return Ok(FilesTold::read(what?)?.map(ToClient::Files)),
            Which::MayListen(may) => ToClient::MayListen(may),
            Which::WantMicrophone(app) => ToClient::WantMicrophone(app?.to_str()?),
            Which::WantCamera(wanted) => {
                let wanted = wanted?;
                ToClient::WantCamera(WantedCamera {
                    app: wanted.get_app()?.to_str()?,
                    width: wanted.get_width(),
                    height: wanted.get_height(),
                })
            }
            Which::Filmed(number) => ToClient::Filmed(number),
            Which::WantCards(want) => ToClient::WantCards(want),
            Which::MayCall(may) => ToClient::MayCall(MayCall::read(may?)),
            Which::Callers(callers) => {
                ToClient::Callers(callers?.iter().map(Caller::read).collect())
            }
            Which::Voices(sound) => {
                let sound = sound?;
                ToClient::Voices {
                    number: sound.get_number(),
                    packet: sound.get_packet()?,
                }
            }
            Which::Face(face) => {
                let face = face?;
                ToClient::Face {
                    person: face.get_person(),
                    filmed: Filmed::read(face.get_picture()?)?,
                }
            }
            Which::FaceArrived(number) => ToClient::FaceArrived(number),
            Which::WantFace(()) => ToClient::WantFace,
            Which::Clippings(what) => ToClient::Clippings(read_clippings(what?)?),
            Which::AskPassword(()) => ToClient::AskPassword,
            Which::Sign(sign) => {
                let sign = sign?;
                ToClient::Sign {
                    key: sign.get_key()?,
                    challenge: sign.get_challenge()?,
                }
            }
            Which::GoTo(port) => ToClient::GoTo(port),
            Which::WantKeys(want) => ToClient::WantKeys(want),
            Which::KeyCall(call) => return Ok(KeyCall::read(call?)?.map(ToClient::KeyCall)),
            Which::MayConnect(may) => ToClient::MayConnect(may),
            Which::Serial(serial) => return Ok(Serial::read(serial?)?.map(ToClient::Serial)),
            Which::Usb(usb) => return Ok(Usb::read(usb?)?.map(ToClient::Usb)),
            Which::Channel(channel) => {
                return Ok(Channel::read(channel?)?.map(ToClient::Channel));
            }
            Which::CardCall(call) => return Ok(CardCall::read(call?)?.map(ToClient::CardCall)),
            Which::Shake(shake) => {
                let shake = shake?;
                ToClient::Shake(Shake {
                    number: shake.get_number(),
                    slow: shake.get_slow(),
                    fast: shake.get_fast(),
                    millis: shake.get_millis(),
                })
            }
            Which::Sound(sound) => {
                let sound = sound?;
                ToClient::Sound {
                    number: sound.get_number(),
                    packet: sound.get_packet()?,
                }
            }
            Which::Board(shown) => ToClient::Board(Shown::read(shown?)?),
            Which::Said(said) => {
                let said = said?.iter().map(|one| {
                    Ok(Said {
                        number: one.get_number(),
                        person: one.get_person(),
                        name: one.get_name()?.to_str()?.into(),
                        text: one.get_text()?.to_str()?.into(),
                        time: one.get_time(),
                        is_you: one.get_is_you(),
                        reply_to: one.get_reply_to(),
                        has_changed: one.get_has_changed(),
                        is_gone: one.get_is_gone(),
                        reactions: (one.get_reactions()?.iter())
                            .map(|one| {
                                let names = one.get_names()?;
                                let names = names.iter().map(|name| Ok(name?.to_str()?.into()));
                                Ok(Reactions {
                                    emoji: one.get_emoji()?.to_str()?.into(),
                                    names: names.collect::<Result<_, Error>>()?,
                                    is_yours: one.get_is_yours(),
                                })
                            })
                            .collect::<Result<_, Error>>()?,
                        image: one.get_image()?.into(),
                        has_image: one.get_has_image(),
                        answer: match one.has_answer() {
                            true => Some(Answer::read(one.get_answer()?)?),
                            false => None,
                        },
                    })
                });
                ToClient::Said(said.collect::<Result<_, Error>>()?)
            }
            Which::Typing(people) => ToClient::Typing(people?.iter().collect()),
            Which::Monitors(monitors) => ToClient::Monitors(Monitor::read_all(monitors?)),
            Which::Code(code) => {
                let code = code?;
                ToClient::Code(Code {
                    link: code.get_link()?.to_str()?.into(),
                    squares: code.get_squares()?.into(),
                })
            }
            Which::App(app) => {
                let app = app?;
                let wants = (app.get_width(), app.get_height());
                ToClient::App(App {
                    title: app.get_title()?.to_str()?.into(),
                    icon: app.get_icon()?.into(),
                    is_full_screen: app.get_is_full_screen(),
                    wants: (wants != (0, 0)).then_some(wants),
                })
            }
            Which::BlockCapture(is_on) => ToClient::BlockCapture(is_on),
            Which::Fit(fit) => {
                let fit = fit?;
                ToClient::Fit(Fit {
                    width: fit.get_width(),
                    height: fit.get_height(),
                    is_on: fit.get_is_on(),
                })
            }
            Which::Question(question) => {
                let question = question?;
                ToClient::Question {
                    text: question.get_text()?.to_str()?,
                    is_secret: question.get_is_secret(),
                }
            }
            Which::SignedIn(signed_in) => {
                let signed_in = signed_in?;
                let desktops = signed_in.get_desktops()?.iter().map(|desktop| {
                    Ok(OwnDesktop {
                        display: desktop.get_display(),
                        name: desktop.get_name()?.to_str()?.into(),
                        program: desktop.get_program()?.to_str()?.into(),
                        server: desktop.get_server()?.to_str()?.into(),
                    })
                });
                let missing = signed_in.get_missing()?.iter();
                let pools = signed_in.get_pools()?.iter();
                let load = signed_in.get_load()?;
                ToClient::SignedIn {
                    token: signed_in.get_token()?,
                    desktops: desktops.collect::<Result<_, Error>>()?,
                    missing: missing
                        .map(|name| Ok(name?.to_str()?))
                        .collect::<Result<_, Error>>()?,
                    load: Load {
                        used: load.get_used(),
                        desktops: load.get_desktops(),
                        processors: load.get_processors(),
                        is_resting: load.get_is_resting(),
                    },
                    pools: pools
                        .map(|name| Ok(name?.to_str()?))
                        .collect::<Result<_, Error>>()?,
                }
            }
        }))
    }
}

/// Starts a message with room for this many bytes of data, so that it stays in one piece.
fn builder(data: usize) -> Builder<HeapAllocator> {
    let words = data / size_of::<Word>() + 32;
    let words = words.try_into().unwrap_or(u32::MAX);
    Builder::new(HeapAllocator::new().first_segment_words(words))
}

fn finish(message: &Builder<HeapAllocator>) -> Vec<u8> {
    let bytes = capnp::serialize::write_message_to_words(message);
    debug_assert_eq!(bytes[..4], [0; 4], "the message is in several pieces");
    bytes
}

impl ToServer<'_> {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut builder = builder(match self {
            Self::Hello { secret, passed, .. } => secret.len() + passed.len(),
            Self::PasswordStart(data) | Self::Signature(data) => data.len(),
            Self::Identified(text) => text.len(),
            Self::PasswordProof(proof) => proof.len(),
            Self::Layout(text)
            | Self::Keymap(text)
            | Self::Text(text)
            | Self::Answer(text)
            | Self::Ask(text)
            | Self::Announce(text)
            | Self::ComesFrom(text) => text.len(),
            Self::SamlForm(bytes) => bytes.len(),
            Self::Recordings(what) => what.bytes(),
            Self::Say(message) => message.text.len() + message.image.len(),
            Self::React { emoji, .. } => emoji.len(),
            Self::Decide { choice, .. } => choice.len(),
            Self::Files(what) => what.bytes(),
            Self::Copied(what) => what.bytes(),
            Self::Speak { packet, .. } | Self::Talk { packet, .. } => packet.len(),
            Self::ShowFace(filmed) => filmed.data.len(),
            Self::Clippings(what) => what.about.len() + what.data.len(),
            Self::Film { data, .. } => data.len(),
            Self::CardReaders(readers) => readers.iter().map(CardReader::bytes).sum(),
            Self::CardAnswer(answer) => answer.data.len(),
            Self::SecurityKeys(keys) => keys.len() * 8,
            Self::KeyAnswer(answer) => answer.data.len(),
            Self::Devices(devices) => devices.iter().map(Device::bytes).sum(),
            Self::Serial(serial) => serial.bytes(),
            Self::Channels(names) => names.iter().map(|name| name.len() + 16).sum(),
            Self::Channel(channel) => channel.bytes(),
            Self::Usb(usb) => usb.bytes(),
            Self::Certificates(chain) => chain.iter().map(|one| one.len() + 16).sum(),
            Self::Draw(line) | Self::OnBoard(OnBoard::Draw(line)) => line.bytes(),
            Self::SignIn(sign_in) => sign_in.bytes(),
            Self::OpenDesktop(spot) => spot.server.len(),
            Self::StartDesktop { name, pool, .. } => name.len() + pool.len(),
            Self::Characters(characters) => characters.len() * size_of::<Character>() + 8,
            _ => 0,
        });
        let mut message = builder.init_root::<to_server::Builder>();
        match *self {
            Self::Hello {
                version,
                secret,
                wants_direct,
                blocks_capture,
                passed,
            } => {
                let mut hello = message.init_hello();
                hello.set_version(version);
                hello.set_secret(secret);
                hello.set_wants_direct(wants_direct);
                hello.set_blocks_capture(blocks_capture);
                hello.set_passed(passed);
            }
            Self::Key { code, down } => {
                let mut key = message.init_key();
                key.set_code(code);
                key.set_down(down);
            }
            Self::Pointer { x, y } => {
                let mut point = message.init_pointer();
                point.set_x(x);
                point.set_y(y);
            }
            Self::Button { code, down } => {
                let mut button = message.init_button();
                button.set_code(code);
                button.set_down(down);
            }
            Self::Scroll { x, y } => {
                let mut scroll = message.init_scroll();
                scroll.set_x(x);
                scroll.set_y(y);
            }
            Self::Arrived {
                picture,
                waited,
                there,
            } => {
                let mut arrived = message.init_arrived();
                arrived.set_picture(picture);
                arrived.set_waited(u32::try_from(waited.as_micros()).unwrap_or(u32::MAX));
                let there = there.unwrap_or_default().as_micros();
                arrived.set_there(u64::try_from(there).unwrap_or(0));
            }
            Self::StartOver => message.set_start_over(()),
            Self::PasswordProof(proof) => message.set_password_proof(proof),
            Self::Layout(layout) => message.set_layout(layout),
            Self::Keymap(keymap) => message.set_keymap(keymap),
            Self::LayoutInKeymap(number) => message.set_layout_in_keymap(number),
            Self::LessData(less) => message.set_less_data(less),
            Self::DecodesAv1(can) => message.set_decodes_av1(can),
            Self::ScreenRate(rate) => message.set_screen_rate(rate),
            Self::PasswordStart(first) => message.set_password_start(first),
            Self::Signature(signature) => message.set_signature(signature),
            Self::Identified(who) => message.set_identified(who),
            Self::Call(call) => call.write(message.init_call()),
            Self::Talk { number, packet } => {
                let mut sound = message.init_talk();
                sound.set_number(number);
                sound.set_packet(packet);
            }
            Self::ShowFace(filmed) => filmed.write(message.init_show_face()),
            Self::Clippings(ref what) => write_clippings(what, message.init_clippings()),
            Self::Limit(limit) => message.set_limit(limit),
            Self::Video(rate) => {
                let mut video = message.init_video();
                video.set_ideal(rate.ideal);
                video.set_most(rate.most);
            }
            Self::AreYouThere => message.set_are_you_there(()),
            Self::Text(text) => message.set_text(text),
            Self::Characters(ref characters) => {
                let mut list = message.init_characters(characters.len() as u32);
                for (i, character) in characters.iter().enumerate() {
                    let mut item = list.reborrow().get(i as u32);
                    item.set_code(character.code);
                    item.set_level(character.level);
                    item.set_character(character.character);
                }
            }
            Self::SetAccess { person, access } => {
                let mut change = message.init_set_access();
                change.set_person(person);
                change.set_access(access.into());
            }
            Self::Remove(person) => message.set_remove(person),
            Self::AskForPeople => message.set_ask_for_people(()),
            Self::SignIn(sign_in) => sign_in.write(message.init_sign_in()),
            Self::Answer(text) => message.set_answer(text),
            Self::OpenDesktop(Spot {
                server: "",
                display,
            }) => message.set_open_desktop(display),
            Self::OpenDesktop(spot) => spot.write(message.init_open_desktop_on()),
            Self::StartDesktop {
                width,
                height,
                name,
                elsewhere,
                pool,
            } => {
                let mut desktop = message.init_start_desktop();
                desktop.set_pool(pool);
                desktop.set_elsewhere(elsewhere);
                desktop.set_name(name);
                let mut size = desktop.init_size();
                size.set_width(width);
                size.set_height(height);
            }
            Self::ComesFrom(address) => message.set_comes_from(address),
            Self::Ask(what) => message.set_ask(what),
            Self::Announce(text) => message.set_announce(text),
            Self::Record(starts) => message.set_record(starts),
            Self::Remember(minutes) => message.set_remember(minutes),
            Self::Recordings(ref what) => what.write(message.init_recordings()),
            Self::Certificates(ref chain) => {
                let mut list = message.init_certificates(chain.len() as u32);
                for (index, one) in (0..).zip(chain) {
                    list.set(index, one);
                }
            }
            Self::AskForControl => message.set_ask_for_control(()),
            Self::Draw(ref line) => line.write(message.init_draw()),
            Self::ClearDrawings => message.set_clear_drawings(()),
            Self::UndoDrawing => message.set_undo_drawing(()),
            Self::Erase(mark) => mark.write(message.init_erase()),
            Self::OnBoard(ref what) => what.write(message.init_on_board()),
            Self::Files(ref what) => what.write(message.init_files()),
            Self::Copied(ref what) => what.write(message.init_copied()),
            Self::Listen(wants) => message.set_listen(wants),
            Self::Film {
                number,
                is_whole,
                data,
            } => {
                let mut filmed = message.init_film();
                filmed.set_number(number);
                filmed.set_is_whole(is_whole);
                filmed.set_data(data);
            }
            Self::Finger {
                number,
                x,
                y,
                is_down,
            } => {
                let mut finger = message.init_finger();
                finger.set_number(number);
                finger.set_x(x);
                finger.set_y(y);
                finger.set_is_down(is_down);
            }
            Self::CardReaders(ref readers) => {
                let mut list = message.init_card_readers(readers.len() as u32);
                for (index, reader) in (0..).zip(readers) {
                    reader.write(list.reborrow().get(index));
                }
            }
            Self::CardAnswer(ref answer) => answer.write(message.init_card_answer()),
            Self::SecurityKeys(ref keys) => {
                let mut list = message.init_security_keys(keys.len() as u32);
                for (index, key) in (0..).zip(keys) {
                    let mut to = list.reborrow().get(index);
                    to.set_number(key.number);
                    to.set_abilities(key.abilities);
                }
            }
            Self::KeyAnswer(ref answer) => answer.write(message.init_key_answer()),
            Self::Devices(ref devices) => {
                let mut list = message.init_devices(devices.len() as u32);
                for (index, device) in (0..).zip(devices) {
                    device.write(list.reborrow().get(index));
                }
            }
            Self::Serial(ref serial) => serial.write(message.init_serial()),
            Self::Channels(ref names) => {
                let mut to = message.init_channels(names.len() as u32);
                for (i, name) in names.iter().enumerate() {
                    to.set(i as u32, *name);
                }
            }
            Self::Channel(ref channel) => channel.write(message.init_channel()),
            Self::Usb(ref usb) => usb.write(message.init_usb()),
            Self::Mouse3d(mouse) => {
                let mut to = message.init_mouse3d();
                to.set_vendor(mouse.vendor);
                to.set_product(mouse.product);
                let [x, y, z] = mouse.pushed;
                to.set_x(x);
                to.set_y(y);
                to.set_z(z);
                let [x, y, z] = mouse.turned;
                to.set_turn_x(x);
                to.set_turn_y(y);
                to.set_turn_z(z);
                to.set_buttons(mouse.buttons);
            }
            Self::Gamepad { number, ref now } => {
                let mut to = message.init_gamepad();
                to.set_number(number);
                if let Some(now) = now {
                    to.set_is_there(true);
                    to.set_buttons(now.buttons);
                    to.set_left_x(now.left.0);
                    to.set_left_y(now.left.1);
                    to.set_right_x(now.right.0);
                    to.set_right_y(now.right.1);
                    to.set_left_trigger(now.triggers.0);
                    to.set_right_trigger(now.triggers.1);
                }
            }
            Self::Stylus {
                ref stylus,
                is_near,
            } => {
                let mut to = message.init_stylus();
                to.set_is_near(is_near);
                to.set_x(stylus.x);
                to.set_y(stylus.y);
                to.set_pressure(stylus.pressure);
                to.set_tilt_x(stylus.tilt_x);
                to.set_tilt_y(stylus.tilt_y);
                to.set_rotation(stylus.rotation);
                to.set_is_down(stylus.is_down);
                to.set_is_eraser(stylus.is_eraser);
                to.set_buttons(stylus.buttons);
            }
            Self::Speak { number, packet } => {
                let mut sound = message.init_speak();
                sound.set_number(number);
                sound.set_packet(packet);
            }
            Self::Light(light) => light.write(message.init_light()),
            Self::PointAs(look) => message.set_point_as(look.into()),
            Self::FitEveryone(is_on) => message.set_fit_everyone(is_on),
            Self::AskForQuality => message.set_ask_for_quality(()),
            Self::Say(said) => {
                let mut to = message.init_say();
                to.set_text(said.text);
                to.set_reply_to(said.reply_to);
                to.set_changes(said.changes);
                to.set_image(said.image);
            }
            Self::React {
                message: number,
                emoji,
                is_on,
            } => {
                let mut to = message.init_react();
                to.set_message(number);
                to.set_emoji(emoji);
                to.set_is_on(is_on);
            }
            Self::Unsay(number) => message.set_unsay(number),
            Self::Typing => message.set_typing(()),
            Self::StopAnswer(number) => message.set_stop_answer(number),
            Self::Decide {
                message: number,
                choice,
            } => {
                let mut to = message.init_decide();
                to.set_message(number);
                to.set_choice(choice);
            }
            Self::ManagedDevice => message.set_managed_device(()),
            Self::SamlForm(form) => message.set_saml_form(form),
            Self::CloseApp => message.set_close_app(()),
            Self::MakeCode(place) => message.set_make_code(place),
            Self::Arrange(ref monitors) => {
                let count = MOST_MONITORS.min(monitors.len() as u32);
                Monitor::write_all(monitors, message.init_arrange(count));
            }
            Self::Resize {
                width,
                height,
                percent,
            } => {
                let mut size = message.init_resize();
                size.set_width(width);
                size.set_height(height);
                size.set_percent(percent);
            }
        }
        finish(&builder)
    }
}

fn read_clippings(from: messages_capnp::clippings::Reader<'_>) -> Result<Clippings<'_>, Error> {
    Ok(Clippings {
        about: from.get_about()?.to_str()?,
        data: from.get_data()?,
    })
}

fn write_clippings(what: &Clippings, mut to: messages_capnp::clippings::Builder) {
    to.set_about(what.about);
    to.set_data(what.data);
}

impl ToClient<'_> {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut builder = builder(match self {
            Self::Sound { packet, .. } | Self::Voices { packet, .. } => packet.len(),
            Self::Face { filmed, .. } => filmed.data.len(),
            Self::Clippings(what) => what.about.len() + what.data.len(),
            Self::Callers(callers) => callers.len() * 16,
            Self::Files(what) => what.bytes(),
            Self::Copied(what) => what.bytes(),
            Self::Welcome {
                title,
                token,
                cards,
                passed,
                ..
            } => title.len() + token.len() + cards.len() + passed.len(),
            Self::Sign { key, challenge } => key.len() + challenge.len(),
            Self::Here
            | Self::Filmed(_)
            | Self::Shake(_)
            | Self::WantCards(_)
            | Self::MayCall(_)
            | Self::FaceArrived(_)
            | Self::WantFace
            | Self::AskPassword
            | Self::GoTo(_)
            | Self::WantKeys(_)
            | Self::MayConnect(_)
            | Self::Fit(_)
            | Self::Quality(_)
            | Self::MayChat(_)
            | Self::MayUseBoard(_)
            | Self::MayListen(_)
            | Self::Monitors(_)
            | Self::BlockCapture(_) => 0,
            Self::App(app) => app.title.len() + app.icon.len(),
            Self::Code(code) => code.link.len() + code.squares.len(),
            Self::Problem(problem) => problem.as_ref().map_or(0, |problem| {
                problem.title.len() + problem.text.len() + problem.command.len()
            }),
            Self::WantCamera(wanted) => wanted.app.len(),
            Self::CardCall(call) => call.bytes(),
            Self::KeyCall(call) => call.bytes(),
            Self::Serial(serial) => serial.bytes(),
            Self::Channel(channel) => channel.bytes(),
            Self::Usb(usb) => usb.bytes(),
            Self::Refused(text)
            | Self::WantMicrophone(text)
            | Self::Ended(text)
            | Self::Blocked(text)
            | Self::SignInAt(text)
            | Self::Report(text)
            | Self::Announcement(text)
            | Self::Waiting(text)
            | Self::Banner(text) => text.len(),
            Self::Picture(picture) => {
                let strips = picture.strips.iter();
                // Each has numbers and pointers too, and fills its last words up.
                let strips = strips.map(|strip| strip.pixels.len() + strip.blocks.len() + 48);
                let video = picture.data.len() + picture.color.len();
                video + picture.coarse.len() + picture.exact.len() + strips.sum::<usize>()
            }
            Self::Cursor(cursor) => cursor.pixels.len(),
            Self::PasswordAnswer(answer) => answer.len(),
            // Each has numbers and a pointer too.
            Self::People(people) => people
                .iter()
                .map(|person| person.name.len() + person.picture.len() + 64)
                .sum(),
            Self::Said(said) => said.iter().map(Said::bytes).sum(),
            Self::Typing(people) => people.len() * 8,
            Self::Recording(now) => now.by.len(),
            Self::Recordings(what) => what.bytes(),
            Self::Shown(shown) | Self::Board(shown) => shown.bytes(),
            Self::Question { text, .. } => text.len(),
            Self::OpenedDesktop(spot) => spot.server.len(),
            Self::Notes(notes) => notes
                .iter()
                .map(|one| one.server.len() + one.note.len() + 32)
                .sum(),
            Self::SignedIn {
                token,
                desktops,
                missing,
                pools,
                ..
            } => {
                let desktops = desktops.iter();
                let desktops = desktops
                    .map(|one| one.name.len() + one.program.len() + one.server.len() + 72)
                    .sum::<usize>();
                let names = missing.iter().chain(pools).map(|name| name.len() + 16);
                token.len() + desktops + names.sum::<usize>()
            }
        });
        let mut message = builder.init_root::<to_client::Builder>();
        match *self {
            Self::Welcome {
                version,
                title,
                width,
                height,
                token,
                direct,
                size_stays,
                cards,
                passed,
            } => {
                let mut welcome = message.init_welcome();
                welcome.set_version(version);
                welcome.set_title(title);
                welcome.set_width(width);
                welcome.set_height(height);
                welcome.set_token(token);
                welcome.set_size_stays(size_stays);
                welcome.set_cards(cards);
                welcome.set_passed(passed);
                if let Some(direct) = direct {
                    welcome.set_port(direct.port);
                    welcome.set_certificate(&direct.certificate);
                }
            }
            Self::Refused(reason) => message.set_refused(reason),
            Self::Picture(ref picture) => {
                let mut to = message.init_picture();
                to.set_number(picture.number);
                to.set_whole(picture.whole);
                to.set_width(picture.width);
                to.set_height(picture.height);
                to.set_format(match picture.format {
                    Format::H264 => messages_capnp::Format::H264,
                    Format::Av1 => messages_capnp::Format::Av1,
                });
                to.set_data(picture.data);
                to.set_color(picture.color);
                to.set_coarse(picture.coarse);
                to.set_exact(picture.exact);
                let mut strips = to.init_strips(picture.strips.len() as u32);
                for (index, strip) in (0..).zip(&picture.strips) {
                    let mut to = strips.reborrow().get(index);
                    to.set_row(strip.row);
                    to.set_blocks(&strip.blocks);
                    to.set_pixels(&strip.pixels);
                }
            }
            Self::Cursor(cursor) => {
                let mut to = message.init_cursor();
                to.set_width(cursor.width);
                to.set_height(cursor.height);
                to.set_hotspot_x(cursor.hotspot.0);
                to.set_hotspot_y(cursor.hotspot.1);
                to.set_pixels(cursor.pixels);
            }
            Self::Ended(reason) => message.set_ended(reason),
            Self::Here => message.set_here(()),
            Self::Blocked(reason) => message.set_blocked(reason),
            Self::People(ref people) => {
                let mut list = message.init_people(people.len() as u32);
                for (index, person) in (0..).zip(people) {
                    let mut to = list.reborrow().get(index);
                    to.set_number(person.number);
                    to.set_name(&*person.name);
                    to.set_access(person.access.into());
                    to.set_is_you(person.is_you);
                    to.set_asks_for_control(person.asks_for_control);
                    to.set_picture(&person.picture);
                    to.set_is_agent(person.is_agent);
                }
            }
            Self::PasswordAnswer(answer) => message.set_password_answer(answer),
            Self::Banner(text) => message.set_banner(text),
            Self::Report(text) => message.set_report(text),
            Self::Announcement(text) => message.set_announcement(text),
            Self::Waiting(text) => message.set_waiting(text),
            Self::Problem(problem) => {
                let mut to = message.init_problem();
                if let Some(problem) = problem {
                    to.set_title(problem.title);
                    to.set_text(problem.text);
                    to.set_command(problem.command);
                }
            }
            Self::Recording(ref now) => now.write(message.init_recording()),
            Self::Recordings(ref what) => what.write(message.init_recordings()),
            Self::OpenedDesktop(Spot {
                server: "",
                display,
            }) => message.set_opened_desktop(display),
            Self::OpenedDesktop(spot) => spot.write(message.init_opened_desktop_on()),
            Self::Notes(ref notes) => {
                let mut list = message.init_notes(notes.len() as u32);
                for (index, note) in (0..).zip(notes) {
                    let mut to = list.reborrow().get(index);
                    to.set_server(note.server);
                    to.set_note(note.note);
                }
            }
            Self::SignInAt(address) => message.set_sign_in_at(address),
            Self::Shown(ref shown) => shown.write(message.init_shown()),
            Self::Quality(quality) => {
                let mut to = message.init_quality();
                to.set_kilobits_per_second(quality.kilobits_per_second);
                to.set_limit(quality.limit.into());
                to.set_on_gpu(quality.on_gpu);
                to.set_missed(quality.missed);
                to.set_processor(quality.processor.unwrap_or(-1.0));
                to.set_graphics(quality.graphics.unwrap_or(-1.0));
            }
            Self::MayChat(may) => message.set_may_chat(may),
            Self::MayUseBoard(may) => message.set_may_use_board(may),
            Self::Files(ref what) => what.write(message.init_files()),
            Self::Copied(ref what) => what.write(message.init_copied()),
            Self::MayListen(may) => message.set_may_listen(may),
            Self::WantMicrophone(app) => message.set_want_microphone(app),
            Self::WantCamera(wanted) => {
                let mut message = message.init_want_camera();
                message.set_app(wanted.app);
                message.set_width(wanted.width);
                message.set_height(wanted.height);
            }
            Self::Filmed(number) => message.set_filmed(number),
            Self::WantCards(want) => message.set_want_cards(want),
            Self::MayCall(may) => may.write(message.init_may_call()),
            Self::Callers(ref callers) => {
                let mut list = message.init_callers(callers.len() as u32);
                for (index, caller) in (0..).zip(callers) {
                    caller.write(list.reborrow().get(index));
                }
            }
            Self::Voices { number, packet } => {
                let mut sound = message.init_voices();
                sound.set_number(number);
                sound.set_packet(packet);
            }
            Self::Face { person, filmed } => {
                let mut face = message.init_face();
                face.set_person(person);
                filmed.write(face.init_picture());
            }
            Self::FaceArrived(number) => message.set_face_arrived(number),
            Self::WantFace => message.set_want_face(()),
            Self::Clippings(ref what) => write_clippings(what, message.init_clippings()),
            Self::AskPassword => message.set_ask_password(()),
            Self::Sign { key, challenge } => {
                let mut sign = message.init_sign();
                sign.set_key(key);
                sign.set_challenge(challenge);
            }
            Self::GoTo(port) => message.set_go_to(port),
            Self::CardCall(ref call) => call.write(message.init_card_call()),
            Self::WantKeys(want) => message.set_want_keys(want),
            Self::KeyCall(ref call) => call.write(message.init_key_call()),
            Self::MayConnect(may) => message.set_may_connect(may),
            Self::Serial(ref serial) => serial.write(message.init_serial()),
            Self::Channel(ref channel) => channel.write(message.init_channel()),
            Self::Usb(ref usb) => usb.write(message.init_usb()),
            Self::Shake(ref shake) => {
                let mut to = message.init_shake();
                to.set_number(shake.number);
                to.set_slow(shake.slow);
                to.set_fast(shake.fast);
                to.set_millis(shake.millis);
            }
            Self::Sound { number, packet } => {
                let mut sound = message.init_sound();
                sound.set_number(number);
                sound.set_packet(packet);
            }
            Self::Board(ref shown) => shown.write(message.init_board()),
            Self::Said(ref said) => {
                let mut list = message.init_said(said.len() as u32);
                for (index, one) in (0..).zip(said) {
                    let mut to = list.reborrow().get(index);
                    to.set_number(one.number);
                    to.set_person(one.person);
                    to.set_name(&*one.name);
                    to.set_text(&*one.text);
                    to.set_time(one.time);
                    to.set_is_you(one.is_you);
                    to.set_reply_to(one.reply_to);
                    to.set_has_changed(one.has_changed);
                    to.set_is_gone(one.is_gone);
                    to.set_image(&one.image);
                    to.set_has_image(one.has_image);
                    if let Some(answer) = &one.answer {
                        answer.write(to.reborrow().init_answer());
                    }
                    let mut reactions = to.init_reactions(one.reactions.len() as u32);
                    for (index, one) in (0..).zip(&one.reactions) {
                        let mut to = reactions.reborrow().get(index);
                        to.set_emoji(&*one.emoji);
                        to.set_is_yours(one.is_yours);
                        let mut names = to.init_names(one.names.len() as u32);
                        for (index, name) in (0..).zip(&one.names) {
                            names.set(index, &**name);
                        }
                    }
                }
            }
            Self::Typing(ref people) => {
                let mut list = message.init_typing(people.len() as u32);
                for (index, person) in (0..).zip(people) {
                    list.set(index, *person);
                }
            }
            Self::Monitors(ref monitors) => {
                let count = MOST_MONITORS.min(monitors.len() as u32);
                Monitor::write_all(monitors, message.init_monitors(count));
            }
            Self::Code(ref code) => {
                let mut to = message.init_code();
                to.set_link(&*code.link);
                to.set_squares(&code.squares);
            }
            Self::App(ref app) => {
                let mut to = message.init_app();
                to.set_title(&*app.title);
                to.set_icon(&app.icon);
                to.set_is_full_screen(app.is_full_screen);
                let (width, height) = app.wants.unwrap_or_default();
                to.set_width(width);
                to.set_height(height);
            }
            Self::BlockCapture(is_on) => message.set_block_capture(is_on),
            Self::Fit(fit) => {
                let mut to = message.init_fit();
                to.set_width(fit.width);
                to.set_height(fit.height);
                to.set_is_on(fit.is_on);
            }
            Self::Question { text, is_secret } => {
                let mut question = message.init_question();
                question.set_text(text);
                question.set_is_secret(is_secret);
            }
            Self::SignedIn {
                token,
                ref desktops,
                ref missing,
                load,
                ref pools,
            } => {
                let mut signed_in = message.init_signed_in();
                signed_in.set_token(token);
                let mut to = signed_in.reborrow().init_load();
                to.set_used(load.used);
                to.set_desktops(load.desktops);
                to.set_processors(load.processors);
                to.set_is_resting(load.is_resting);
                let mut names = signed_in.reborrow().init_missing(missing.len() as u32);
                for (index, name) in (0..).zip(missing) {
                    names.set(index, name);
                }
                let mut names = signed_in.reborrow().init_pools(pools.len() as u32);
                for (index, name) in (0..).zip(pools) {
                    names.set(index, name);
                }
                let mut list = signed_in.init_desktops(desktops.len() as u32);
                for (index, desktop) in (0..).zip(desktops) {
                    let mut to = list.reborrow().get(index);
                    to.set_display(desktop.display);
                    to.set_name(&*desktop.name);
                    to.set_program(&*desktop.program);
                    to.set_server(&*desktop.server);
                }
            }
        }
        finish(&builder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line() -> Line {
        Line {
            person: 3,
            starts: true,
            tool: Tool::Oval,
            points: vec![Point { x: -5, y: 1 << 20 }; 500],
            number: 7,
            text: "Zoë".repeat(100),
            size: 24,
        }
    }

    fn monitors() -> Vec<Monitor> {
        let monitor = |x, y, width, height| Monitor {
            x,
            y,
            width,
            height,
        };
        vec![monitor(0, 120, 1920, 1080), monitor(1920, 0, 1080, 1920)]
    }

    #[test]
    fn the_picture_has_all_monitors() {
        assert_eq!(Monitor::whole(&monitors()), (3000, 1920));
    }

    fn light() -> Light {
        Light {
            person: 5,
            place: Point { x: 9, y: -9 },
            radius: 300,
        }
    }

    async fn read(bytes: &[u8]) -> io::Result<Option<Received>> {
        receive(&mut &bytes[..]).await
    }

    fn recorded() -> Recorded<'static> {
        Recorded {
            id: "1766600000-0badcafe".into(),
            title: "work (:32)".into(),
            by: "Zoe".into(),
            started: 1_766_600_000,
            milliseconds: 90_000,
            bytes: 1 << 33,
            is_on: true,
            is_memory: false,
        }
    }

    fn file() -> FileInfo<'static> {
        FileInfo {
            number: 4,
            path: "/home/zo\u{eb}".into(),
            name: "Notes.txt".into(),
            size: 1 << 40,
            is_again: true,
            changed: 1 << 60,
            from: 1 << 39,
            key: [7; 16][..].to_owned().into(),
        }
    }

    #[tokio::test]
    async fn messages_to_the_server_arrive_as_they_were_sent() {
        let messages = [
            ToServer::Hello {
                version: VERSION,
                secret: &[7; 300],
                wants_direct: true,
                blocks_capture: true,
                passed: &[7; 16],
            },
            ToServer::Key {
                code: 30,
                down: true,
            },
            ToServer::Pointer { x: -5, y: 70_000 },
            ToServer::Button {
                code: 0x110,
                down: false,
            },
            ToServer::Scroll { x: 0, y: -120 },
            ToServer::Resize {
                width: 1280,
                height: 720,
                percent: 200,
            },
            ToServer::Arrange(monitors()),
            ToServer::CloseApp,
            ToServer::MakeCode("fae://server:8032"),
            ToServer::Arrived {
                picture: u64::MAX,
                waited: Duration::from_micros(1500),
                there: Some(Duration::from_micros(1 << 40)),
            },
            ToServer::StartOver,
            ToServer::PasswordProof(&[5; 64]),
            ToServer::Layout("de(nodeadkeys)+ctrl(nocaps)"),
            ToServer::Keymap(&"xkb_keymap {".repeat(6000)),
            ToServer::LayoutInKeymap(3),
            ToServer::LessData(true),
            ToServer::DecodesAv1(true),
            ToServer::ScreenRate(144),
            ToServer::PasswordStart(&[4; 96]),
            ToServer::Signature(&[8; 300]),
            ToServer::Identified("{}"),
            ToServer::Call(InCall {
                is_in: true,
                is_muted: true,
                has_camera: true,
            }),
            ToServer::Talk {
                number: 1 << 41,
                packet: &[3; 160],
            },
            ToServer::ShowFace(Filmed {
                number: 4,
                is_whole: true,
                data: &[8; 9000],
            }),
            ToServer::Limit(5000),
            ToServer::Video(VideoRate {
                ideal: 8000,
                most: 12_000,
            }),
            ToServer::AreYouThere,
            ToServer::Text("\u{65e5}\u{672c}"),
            ToServer::SetAccess {
                person: 5,
                access: Access::Control,
            },
            ToServer::Remove(u64::MAX),
            ToServer::AskForPeople,
            ToServer::Copied(Clipboard::Offer {
                number: 7,
                kinds: vec![Kind::Text, Kind::RichText, Kind::Image],
            }),
            ToServer::Copied(Clipboard::Want {
                number: 7,
                kind: Kind::Image,
                start: 1 << 20,
            }),
            ToServer::Copied(Clipboard::Part(CopiedPart::of(
                &[7; 40_000],
                7,
                Kind::RichText,
                5,
            ))),
            ToServer::SignIn(SignIn {
                version: VERSION,
                account: "jdf",
                token: &[4; 32],
                return_to: "http://localhost:4000/",
                response: "code=1&state=2",
                uses_certificate: true,
                ticket: &[5; 9000],
                client_port: 4321,
                note: &[6; 700],
                keys: &[0, 0, 0, 1, 7],
                proves_password: true,
            }),
            ToServer::Answer("a password"),
            ToServer::Clippings(Clippings {
                about: r#"{"does":"list"}"#,
                data: &[7; 5000],
            }),
            ToServer::AskForControl,
            ToServer::Draw(line()),
            ToServer::ClearDrawings,
            ToServer::UndoDrawing,
            ToServer::Light(light()),
            ToServer::PointAs(Look::Dot),
            ToServer::Erase(line().mark()),
            ToServer::OnBoard(OnBoard::Draw(line())),
            ToServer::OnBoard(OnBoard::Erase(line().mark())),
            ToServer::OnBoard(OnBoard::Undo),
            ToServer::Listen(true),
            ToServer::Finger {
                number: 3,
                x: 700,
                y: -5,
                is_down: true,
            },
            ToServer::CardReaders(vec![
                CardReader {
                    name: "Zoë's reader",
                    state: 3 << 16 | 0x20,
                    about: &[0x3b, 0x80],
                };
                2
            ]),
            ToServer::CardAnswer(CardAnswer {
                card: 7,
                result: 0,
                protocol: 2,
                data: b"abc",
            }),
            ToServer::SecurityKeys(vec![SecurityKey {
                number: 3,
                abilities: ctaphid::CBOR,
            }]),
            ToServer::KeyAnswer(KeyAnswer {
                session: 7,
                code: ctaphid::ERROR,
                data: &[1],
            }),
            ToServer::Devices(vec![
                Device {
                    number: 3,
                    name: "Zoë's board",
                    vendor: 0x2341,
                    product: 0x43,
                    kind: DeviceKind::Usb(UsbDevice {
                        descriptors: &[7; 300],
                        configuration: 1,
                        speed: 480_000,
                        manufacturer: "Zoë",
                        serial_number: "1",
                    }),
                };
                2
            ]),
            ToServer::Mouse3d(Mouse3d {
                vendor: 1,
                product: 2,
                pushed: [3, -4, 5],
                turned: [-6, 7, -350],
                buttons: 1 << 31,
            }),
            ToServer::Gamepad {
                number: 1,
                now: Some(Gamepad {
                    buttons: 1 << 16 | 1,
                    left: (i16::MIN, 2),
                    right: (3, i16::MAX),
                    triggers: (4, 255),
                }),
            },
            ToServer::Gamepad {
                number: 1,
                now: None,
            },
            ToServer::Stylus {
                stylus: Stylus {
                    x: 9,
                    y: 70_000,
                    pressure: 65_535,
                    tilt_x: -60,
                    tilt_y: 30,
                    rotation: 359,
                    is_down: true,
                    is_eraser: true,
                    buttons: 2,
                },
                is_near: true,
            },
            ToServer::Film {
                number: 7,
                is_whole: true,
                data: &[9; 20_000],
            },
            ToServer::Speak {
                number: 1 << 40,
                packet: &[7; 1000],
            },
            ToServer::OnBoard(OnBoard::Clear),
            ToServer::OnBoard(OnBoard::Point(Point { x: 1, y: 2 })),
            ToServer::Files(FilesWanted::List("/home")),
            ToServer::Files(FilesWanted::Send(file())),
            ToServer::Files(FilesWanted::Part(FilePart {
                number: 4,
                data: &[7; PART],
            })),
            ToServer::Files(FilesWanted::Get(file())),
            ToServer::Files(FilesWanted::MakeFolder(file())),
            ToServer::Files(FilesWanted::Received(FileProgress {
                number: 4,
                bytes: 1 << 40,
            })),
            ToServer::Files(FilesWanted::Stop(4)),
            ToServer::Files(FilesWanted::Pause(4)),
            ToServer::Files(FilesWanted::Forget(&[7; 16])),
            ToServer::Files(FilesWanted::GetVideo {
                file: FileInfo {
                    number: 5,
                    ..FileInfo::default()
                },
                since: 1000,
                until: 61_000,
            }),
            ToServer::FitEveryone(true),
            ToServer::AskForQuality,
            ToServer::Say(Message {
                text: "Look at this",
                reply_to: 3,
                changes: 4,
                image: &[7; 5000],
            }),
            ToServer::React {
                message: 3,
                emoji: "\u{1f44d}",
                is_on: true,
            },
            ToServer::Unsay(5),
            ToServer::Typing,
            ToServer::StopAnswer(7),
            ToServer::Decide {
                message: 7,
                choice: "allow",
            },
            ToServer::ManagedDevice,
            ToServer::SamlForm(b"RelayState=a&SAMLResponse=b"),
            ToServer::OpenDesktop(32.into()),
            ToServer::OpenDesktop(Spot {
                server: "render-1",
                display: 32,
            }),
            ToServer::StartDesktop {
                width: 1280,
                height: 720,
                name: "work",
                pool: "CAD",
                elsewhere: 3,
            },
            ToServer::ComesFrom("10.0.0.7"),
            ToServer::Ask("{}"),
            ToServer::Announce("The server restarts at 18:00."),
            ToServer::Record(true),
            ToServer::Remember(60),
            ToServer::Recordings(RecordingsWanted::List),
            ToServer::Recordings(RecordingsWanted::Open("1-a")),
            ToServer::Recordings(RecordingsWanted::Piece {
                recording: "1-a",
                number: 7,
            }),
            ToServer::Recordings(RecordingsWanted::Delete("1-a")),
            ToServer::Recordings(RecordingsWanted::StopAsking),
            ToServer::Recordings(RecordingsWanted::Ask(Question {
                number: 3,
                agent: "Ada",
                recording: "1-a",
                since: 1000,
                until: 90_000,
                clock: "Thursday, 14:05",
                text: "What happened here?",
            })),
            ToServer::Recordings(RecordingsWanted::Search {
                recording: "1-a",
                words: "late invoice",
                app: "Firefox",
                kind: "Web",
            }),
            ToServer::Recordings(RecordingsWanted::Apps {
                recording: "1-a",
                since: 7,
            }),
            ToServer::Certificates(vec![&[5; 9], &[6; 700]]),
            ToServer::Characters(vec![
                Character {
                    code: 39,
                    level: 2,
                    character: 0x20ac,
                };
                300
            ]),
        ];
        let stream: Vec<u8> = messages.iter().flat_map(ToServer::to_bytes).collect();
        let mut stream = &stream[..];
        for message in messages {
            let received = receive(&mut stream).await.unwrap().unwrap();
            let bytes = message.to_bytes();
            assert_eq!(received.to_server().unwrap(), Some(message));
            assert_eq!(received.into_bytes(), bytes);
        }
        assert!(receive(&mut stream).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn messages_to_the_client_arrive_as_they_were_sent() {
        let data: Vec<u8> = (0..500_000).map(|i| (i % 251) as u8).collect();
        let messages = [
            ToClient::Welcome {
                version: VERSION,
                title: "büro",
                width: 1920,
                height: 1080,
                token: &[9; 16],
                direct: Some(Direct {
                    port: 8032,
                    certificate: [3; 32],
                }),
                size_stays: true,
                cards: &[2; 12],
                passed: &[4; 16],
            },
            ToClient::Refused("no"),
            ToClient::PasswordAnswer(&[6; 320]),
            ToClient::Picture(Picture {
                number: 9,
                whole: true,
                width: 1920,
                height: 1080,
                format: Format::Av1,
                data: &data,
                color: &data[..90_000],
                coarse: &[7, 9],
                strips: vec![
                    Strip {
                        row: 3,
                        blocks: [0, 120].as_slice().into(),
                        pixels: data[..2_001].into(),
                    };
                    200
                ],
                exact: &[1, 2, 3],
            }),
            ToClient::Cursor(Cursor {
                width: 2,
                height: 3,
                hotspot: (1, 2),
                pixels: &data[..24],
            }),
            ToClient::Ended("it was stopped"),
            ToClient::Here,
            ToClient::Copied(Clipboard::Offer {
                number: 7,
                kinds: vec![Kind::Text, Kind::RichText, Kind::Image],
            }),
            ToClient::Copied(Clipboard::Want {
                number: 7,
                kind: Kind::Image,
                start: 1 << 20,
            }),
            ToClient::Copied(Clipboard::Part(CopiedPart::of(
                &[7; 40_000],
                7,
                Kind::RichText,
                5,
            ))),
            ToClient::Blocked("not here"),
            ToClient::Clippings(Clippings {
                about: r#"{"tells":"changed"}"#,
                data: &[7; 5000],
            }),
            ToClient::OpenedDesktop(32.into()),
            ToClient::OpenedDesktop(Spot {
                server: "render-1",
                display: 32,
            }),
            ToClient::Report("{}"),
            ToClient::Announcement("The server restarts at 18:00."),
            ToClient::Waiting("Another server is starting."),
            ToClient::Problem(Some(Problem {
                title: "Apps may not open",
                text: "Linux is almost out of file watchers.",
                command: "sudo true",
            })),
            ToClient::Problem(None),
            ToClient::Recording(Recording {
                by: "Zoe".into(),
                started: 1_766_600_000,
                remembers: 60,
                may_record: true,
                may_watch: true,
                most_remembered: 480,
            }),
            ToClient::Recordings(RecordingsTold::List(vec![recorded(); 100])),
            ToClient::Recordings(RecordingsTold::Opened {
                recording: recorded(),
                pieces: vec![(3, 30_000); 5000],
            }),
            ToClient::Recordings(RecordingsTold::Piece {
                recording: "1-a",
                number: 7,
                is_last: true,
                data: &[4; 5000],
            }),
            ToClient::Recordings(RecordingsTold::Found {
                words: "late invoice",
                moments: vec![
                    Moment {
                        recording: "1-a".into(),
                        at: 31_000,
                        app: "Firefox".into(),
                        title: "Mail".into(),
                        text: "The invoice is late".into(),
                        place: [10, 20, 300, 18],
                    };
                    200
                ],
            }),
            ToClient::Recordings(RecordingsTold::Apps {
                recording: "1-a",
                since: 7,
                stretches: vec![
                    Stretch {
                        at: 30_000,
                        app: "Firefox".into(),
                        title: "Mail".into(),
                        kind: "Web".into(),
                    };
                    1000
                ],
                icons: vec![("Firefox".into(), vec![3; 900].into()); 9],
                busy: vec![
                    Busy {
                        since: 1000,
                        until: 6000,
                        percent: 80,
                    };
                    900
                ],
            }),
            ToClient::Recordings(RecordingsTold::Answer {
                number: 3,
                text: "Zoe wrote an invoice at [0:00:31].",
                is_done: true,
                problem: "",
            }),
            ToClient::Recordings(RecordingsTold::Problem {
                recording: "1-a",
                reason: "This recording is gone",
            }),
            ToClient::Notes(vec![
                Note {
                    server: "render-1",
                    note: &[7; 700],
                };
                100
            ]),
            ToClient::SignInAt("https://id.example.com/"),
            ToClient::BlockCapture(true),
            ToClient::Monitors(monitors()),
            ToClient::App(App {
                title: "Zoë's plan - Writer".into(),
                icon: (&[7; 9000]).into(),
                is_full_screen: true,
                wants: Some((800, 600)),
            }),
            ToClient::App(App::default()),
            ToClient::Code(Code {
                link: "https://server:8032/#secret".into(),
                squares: (&[1; 45 * 45]).into(),
            }),
            ToClient::Typing(vec![4, 5]),
            ToClient::MayChat(true),
            ToClient::MayUseBoard(true),
            ToClient::MayListen(true),
            ToClient::WantMicrophone("Zoë's recorder"),
            ToClient::WantCamera(WantedCamera {
                app: "Zoë's camera",
                width: 1280,
                height: 720,
            }),
            ToClient::Shake(Shake {
                number: 1,
                slow: 2,
                fast: 65_535,
                millis: 300,
            }),
            ToClient::Filmed(1 << 40),
            ToClient::WantCards(true),
            ToClient::MayCall(MayCall {
                joins: true,
                shows_camera: false,
            }),
            ToClient::Callers(vec![Caller {
                person: 5,
                is_muted: false,
                has_camera: true,
                is_talking: true,
            }]),
            ToClient::Voices {
                number: 6,
                packet: &[7; 160],
            },
            ToClient::Face {
                person: 5,
                filmed: Filmed {
                    number: 2,
                    is_whole: false,
                    data: &[1; 700],
                },
            },
            ToClient::FaceArrived(1 << 40),
            ToClient::WantFace,
            ToClient::AskPassword,
            ToClient::Sign {
                key: &[1; 51],
                challenge: &[2; 32],
            },
            ToClient::GoTo(8443),
            ToClient::WantKeys(true),
            ToClient::MayConnect(true),
            ToClient::Channel(Channel {
                number: 3,
                what: ChannelEvent::Open("notes"),
            }),
            ToClient::Channel(Channel {
                number: 3,
                what: ChannelEvent::Taken(9),
            }),
            ToClient::Sound {
                number: 1 << 40,
                packet: b"abc",
            },
            ToClient::Files(FilesTold::MayUse(MayUseFiles {
                send: true,
                get: false,
                make_folders: true,
                pause: true,
                videos: true,
            })),
            ToClient::Files(FilesTold::Making {
                number: 7,
                percent: 40,
            }),
            ToClient::Files(FilesTold::Folder(Folder {
                path: "/home".into(),
                problem: "None".into(),
                entries: vec![Entry {
                    name: "Notes".into(),
                    is_folder: true,
                    size: 5,
                    changed: 1 << 33,
                }],
            })),
            ToClient::Files(FilesTold::Opened(file())),
            ToClient::Files(FilesTold::Part(FilePart {
                number: 4,
                data: &[8; 9],
            })),
            ToClient::Files(FilesTold::Received(FileProgress {
                number: 4,
                bytes: 5,
            })),
            ToClient::Files(FilesTold::Done(file())),
            ToClient::Files(FilesTold::Stopped {
                number: 4,
                reason: "There is no room",
            }),
            ToClient::Board(Shown {
                lines: vec![line()],
                ..Shown::default()
            }),
            ToClient::Said(vec![
                Said {
                    number: 7,
                    person: 2,
                    name: "Zoë".into(),
                    text: "one\ntwo".into(),
                    time: 1_800_000_000,
                    is_you: true,
                    reply_to: 6,
                    has_changed: true,
                    is_gone: false,
                    reactions: vec![Reactions {
                        emoji: "\u{1f44d}".into(),
                        names: vec!["Zoë".into(), "Bo".into()],
                        is_yours: true,
                    }],
                    image: vec![1; 100].into(),
                    has_image: true,
                    answer: Some(Answer {
                        state: AnswerState::Working,
                        steps: vec![("Read a.csv".into(), AnswerState::Done)],
                        permission: Some(Permission {
                            title: "Delete a.csv".into(),
                            detail: "rm a.csv".into(),
                            choices: vec![Choice {
                                id: "yes".into(),
                                name: "Allow".into(),
                                is_yes: true,
                            }],
                        }),
                        may_decide: true,
                    }),
                };
                100
            ]),
            ToClient::Quality(Quality {
                kilobits_per_second: 5000,
                limit: Limit::Person,
                on_gpu: true,
                missed: 3,
                processor: Some(0.25),
                graphics: None,
            }),
            ToClient::Fit(Fit {
                width: 1280,
                height: 720,
                is_on: true,
            }),
            ToClient::Shown(Shown {
                cleared: vec![0; 300],
                lines: vec![line(); 100],
                undone: vec![2; 300],
                erased: vec![line().mark(); 300],
                pointers: vec![
                    Pointer {
                        person: 7,
                        place: Point { x: 1, y: 2 },
                        look: Look::Arrow,
                    };
                    100
                ],
                light: Some(light()),
            }),
            ToClient::Banner("# Notice\n\nBe *kind*."),
            ToClient::Question {
                text: "Password:",
                is_secret: true,
            },
            ToClient::SignedIn {
                token: &[4; 32],
                desktops: vec![
                    OwnDesktop {
                        display: 32,
                        name: "work".into(),
                        program: "Xfce Session".into(),
                        server: "render-1".into(),
                    };
                    50
                ],
                pools: vec!["CAD", "Office"],
                missing: vec!["render-2"; 30],
                load: Load {
                    used: 0.5,
                    desktops: 12,
                    processors: 64,
                    is_resting: true,
                },
            },
            ToClient::People(vec![
                Person {
                    number: 7,
                    name: "Zoë".into(),
                    access: Access::Owner,
                    is_you: true,
                    asks_for_control: true,
                    picture: [5; 5001].as_slice().into(),
                    is_agent: true,
                };
                100
            ]),
        ];
        for message in messages {
            let received = read(&message.to_bytes()).await.unwrap().unwrap();
            assert_eq!(received.to_client().unwrap(), Some(message));
        }
    }

    #[tokio::test]
    async fn damaged_messages_are_errors_and_not_crashes() {
        let good = ToClient::Refused("a reason that is long enough").to_bytes();
        for length in 1..good.len() {
            assert!(read(&good[..length]).await.is_err(), "{length}");
        }
        for (place, change) in (0..good.len()).flat_map(|i| [(i, 1), (i, 0x80), (i, 0xff)]) {
            let mut bad = good.clone();
            bad[place] ^= change;
            if let Ok(Some(received)) = read(&bad).await {
                let _ = (received.to_client(), received.to_server());
            }
        }
        // Claims to be 32 GB long.
        assert!(read(&[0, 0, 0, 0, 255, 255, 255, 255]).await.is_err());
    }

    #[tokio::test]
    async fn a_cursor_of_the_wrong_size_is_refused() {
        let cursor = ToClient::Cursor(Cursor {
            width: 100,
            height: 100,
            hotspot: (0, 0),
            pixels: &[0; 4],
        });
        let received = read(&cursor.to_bytes()).await.unwrap().unwrap();
        assert!(received.to_client().is_err());
    }
}
