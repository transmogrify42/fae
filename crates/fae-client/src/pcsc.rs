//! What this computer has for smart cards: PC/SC, which is a part of Windows and macOS, and a
//! library on Linux. It is loaded here, because not everyone has it there.

#![allow(clippy::unnecessary_cast)] // Numbers have other sizes on Linux.

use fae_protocol::CardAction;
use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::time::Duration;

#[cfg(not(target_os = "macos"))]
type Number = std::ffi::c_ulong;
#[cfg(target_os = "macos")]
type Number = u32;

#[cfg(not(target_os = "macos"))]
type Code = std::ffi::c_long;
#[cfg(target_os = "macos")]
type Code = i32;

#[cfg(windows)]
type Handle = usize;
#[cfg(not(windows))]
type Handle = Code;

/// Results that matter here.
const DONE: u32 = 0;
const UNKNOWN_READER: u32 = 0x8010_0009;
const TIMEOUT: u32 = 0x8010_000a;
const NO_SERVICE: u32 = 0x8010_001d;
const NO_READERS: u32 = 0x8010_002e;

/// What `state` says about a reader with a card, and after a change.
pub const PRESENT: u32 = 0x20;
const CHANGED: u32 = 0x02;

/// For everyone on this computer.
const SYSTEM: Number = 2;

/// The largest answer that a card can have.
const LARGEST: usize = (1 << 16) + 12;

const ABOUT: usize = if cfg!(windows) { 36 } else { 33 };

#[cfg_attr(not(target_os = "macos"), repr(C))]
#[cfg_attr(target_os = "macos", repr(C, packed))]
struct State {
    name: *const c_char,
    own: *const c_void,
    before: Number,
    now: Number,
    length: Number,
    about: [u8; ABOUT],
}

#[cfg_attr(not(target_os = "macos"), repr(C))]
#[cfg_attr(target_os = "macos", repr(C, packed))]
struct Way {
    protocol: Number,
    length: Number,
}

impl Way {
    fn new(protocol: u32) -> Self {
        Self {
            protocol: own_protocols(protocol),
            length: size_of::<Self>() as Number,
        }
    }
}

macro_rules! functions {
    ($($name:ident = $symbol:tt ($($type:ty),*);)*) => {
        struct Functions {
            $($name: unsafe extern "system" fn($($type),*) -> Code,)*
            // They are a part of this.
            _library: Library,
        }

        impl Functions {
            fn load() -> Result<Self, libloading::Error> {
                let library = open()?;
                // SAFETY: the types are those that PC/SC has on this system.
                unsafe {
                    Ok(Self {
                        $($name: *library.get($symbol.as_bytes())?,)*
                        _library: library,
                    })
                }
            }
        }
    };
}

// Windows has two of those with texts, and macOS has kept an older one.
#[cfg(windows)]
functions! {
    establish = "SCardEstablishContext" (Number, *const c_void, *const c_void, *mut Handle);
    release = "SCardReleaseContext" (Handle);
    list = "SCardListReadersA" (Handle, *const c_char, *mut c_char, *mut Number);
    wait = "SCardGetStatusChangeA" (Handle, Number, *mut State, Number);
    connect = "SCardConnectA" (Handle, *const c_char, Number, Number, *mut Handle, *mut Number);
    reconnect = "SCardReconnect" (Handle, Number, Number, Number, *mut Number);
    disconnect = "SCardDisconnect" (Handle, Number);
    begin = "SCardBeginTransaction" (Handle);
    end = "SCardEndTransaction" (Handle, Number);
    status = "SCardStatusA" (Handle, *mut c_char, *mut Number, *mut Number, *mut Number, *mut u8, *mut Number);
    transmit = "SCardTransmit" (Handle, *const Way, *const u8, Number, *mut Way, *mut u8, *mut Number);
    control = "SCardControl" (Handle, Number, *const u8, Number, *mut u8, Number, *mut Number);
    attribute = "SCardGetAttrib" (Handle, Number, *mut u8, *mut Number);
    set_attribute = "SCardSetAttrib" (Handle, Number, *const u8, Number);
}

#[cfg(not(windows))]
functions! {
    establish = "SCardEstablishContext" (Number, *const c_void, *const c_void, *mut Handle);
    release = "SCardReleaseContext" (Handle);
    list = "SCardListReaders" (Handle, *const c_char, *mut c_char, *mut Number);
    wait = "SCardGetStatusChange" (Handle, Number, *mut State, Number);
    connect = "SCardConnect" (Handle, *const c_char, Number, Number, *mut Handle, *mut Number);
    reconnect = "SCardReconnect" (Handle, Number, Number, Number, *mut Number);
    disconnect = "SCardDisconnect" (Handle, Number);
    begin = "SCardBeginTransaction" (Handle);
    end = "SCardEndTransaction" (Handle, Number);
    status = "SCardStatus" (Handle, *mut c_char, *mut Number, *mut Number, *mut Number, *mut u8, *mut Number);
    transmit = "SCardTransmit" (Handle, *const Way, *const u8, Number, *mut Way, *mut u8, *mut Number);
    control = CONTROL (Handle, Number, *const u8, Number, *mut u8, Number, *mut Number);
    attribute = "SCardGetAttrib" (Handle, Number, *mut u8, *mut Number);
    set_attribute = "SCardSetAttrib" (Handle, Number, *const u8, Number);
}

#[cfg(windows)]
fn open() -> Result<Library, libloading::Error> {
    use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library};
    // SAFETY: it belongs to the system.
    let library = unsafe { Library::load_with_flags("winscard.dll", LOAD_LIBRARY_SEARCH_SYSTEM32) };
    library.map(Into::into)
}

#[cfg(not(windows))]
fn open() -> Result<Library, libloading::Error> {
    let name = if cfg!(target_os = "macos") {
        "/System/Library/Frameworks/PCSC.framework/PCSC"
    } else {
        "libpcsclite.so.1"
    };
    // SAFETY: it belongs to the system.
    unsafe { Library::new(name) }
}

fn functions() -> Option<&'static Functions> {
    static FUNCTIONS: OnceLock<Option<Functions>> = OnceLock::new();
    FUNCTIONS.get_or_init(|| Functions::load().ok()).as_ref()
}

/// Windows has other numbers for raw protocols and for controls than Linux and the desktop.
const RAW: u32 = 4;
const WINDOWS_RAW: u32 = 1 << 16;
const CONTROLS: u32 = 0x4200_0000;

fn own_protocols(protocols: u32) -> Number {
    let is_raw = cfg!(windows) && protocols & RAW != 0;
    let protocols = if is_raw {
        protocols & !RAW | WINDOWS_RAW
    } else {
        protocols
    };
    protocols as Number
}

fn common_protocol(protocol: Number) -> u32 {
    let protocol = protocol as u32;
    if cfg!(windows) && protocol == WINDOWS_RAW {
        RAW
    } else {
        protocol
    }
}

fn own_control(code: u32) -> Number {
    let number = code.wrapping_sub(CONTROLS);
    let is_general = cfg!(windows) && number < 1 << 14;
    let code = if is_general {
        0x31 << 16 | number << 2
    } else {
        code
    };
    code as Number
}

fn check(code: Code) -> Result<(), u32> {
    match code as u32 {
        DONE => Ok(()),
        problem => Err(problem),
    }
}

/// A connection to PC/SC, for one thread.
pub struct Context {
    functions: &'static Functions,
    handle: Handle,
}

/// A reader, and what is known about it.
#[derive(Clone, PartialEq)]
pub struct Seen {
    pub name: CString,
    pub state: u32,
    pub about: Vec<u8>,
}

impl Seen {
    pub fn has_card(&self) -> bool {
        self.state & PRESENT != 0
    }
}

impl Context {
    /// None if this computer has no PC/SC at all.
    pub fn open() -> Option<Result<Self, u32>> {
        let functions = functions()?;
        let mut handle = Handle::default();
        // SAFETY: the pointer is to a variable of the right type.
        let code = unsafe { (functions.establish)(SYSTEM, null(), null(), &raw mut handle) };
        Some(check(code).map(|()| Self { functions, handle }))
    }

    fn names(&self) -> Result<Vec<CString>, u32> {
        let mut names: Vec<u8> = Vec::new();
        let mut length: Number = 0;
        // The first time only asks for the length. Another reader can come before the second time.
        loop {
            let room = names.len();
            let to = if room == 0 {
                null_mut()
            } else {
                names.as_mut_ptr().cast()
            };
            // SAFETY: there is as much room as `length` says.
            let code = unsafe { (self.functions.list)(self.handle, null(), to, &raw mut length) };
            match check(code) {
                Err(NO_READERS) => return Ok(Vec::new()),
                result => result?,
            }
            if room > 0 || length == 0 {
                break;
            }
            length += 256;
            names.resize(length as usize, 0);
        }
        names.truncate(length as usize);
        let names = names.split(|byte| *byte == 0);
        let names = names.filter(|name| !name.is_empty());
        Ok(names.filter_map(|name| CString::new(name).ok()).collect())
    }

    /// Waits until something about the readers is different from `known`, or for `most`.
    pub fn watch(&self, known: &[Seen], most: Duration) -> Result<Vec<Seen>, u32> {
        let mut readers: Vec<Seen> = Vec::new();
        for name in self.names()? {
            let seen = known.iter().find(|seen| seen.name == name).cloned();
            readers.push(seen.unwrap_or(Seen {
                name,
                state: 0,
                about: Vec::new(),
            }));
        }
        if readers.is_empty() {
            if known.is_empty() {
                std::thread::sleep(most);
            }
            return Ok(readers);
        }
        let new = |seen: &Seen| State {
            name: seen.name.as_ptr(),
            own: null(),
            before: seen.state as Number,
            now: 0,
            length: 0,
            about: [0; ABOUT],
        };
        let mut states: Vec<State> = readers.iter().map(new).collect();
        let (first, count) = (states.as_mut_ptr(), states.len() as Number);
        let most = most.as_millis() as Number;
        // SAFETY: there are as many as `count` says, and the names stay until the end.
        let code = unsafe { (self.functions.wait)(self.handle, most, first, count) };
        match check(code) {
            Err(TIMEOUT) => return Ok(readers),
            // It has just gone.
            Err(UNKNOWN_READER) => return Ok(known.to_vec()),
            result => result?,
        }
        for (seen, state) in readers.iter_mut().zip(&states) {
            let length = (state.length as usize).min(ABOUT);
            seen.state = state.now as u32 & !CHANGED;
            seen.about = state.about[..length].to_vec();
        }
        Ok(readers)
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: nothing uses it after this.
        unsafe { (self.functions.release)(self.handle) };
    }
}

/// What a card has answered.
#[derive(Default)]
pub struct Reply {
    /// Zero for those that have none.
    pub protocol: u32,
    pub data: Vec<u8>,
}

/// A card that an app in the desktop uses.
pub struct Card {
    context: Context,
    handle: Handle,
    protocol: Number,
}

impl Card {
    pub fn connect(reader: &CStr, sharing: u32, protocols: u32) -> Result<(Self, Reply), u32> {
        let context = Context::open().ok_or(NO_SERVICE)??;
        let mut handle = Handle::default();
        let mut protocol = 0;
        let protocols = own_protocols(protocols);
        // SAFETY: the pointers are to a text with an end, and to variables of the right types.
        let code = unsafe {
            (context.functions.connect)(
                context.handle,
                reader.as_ptr(),
                sharing as Number,
                protocols,
                &raw mut handle,
                &raw mut protocol,
            )
        };
        check(code)?;
        let card = Self {
            context,
            handle,
            protocol,
        };
        let reply = card.reply(Vec::new());
        Ok((card, reply))
    }

    fn reply(&self, data: Vec<u8>) -> Reply {
        Reply {
            protocol: common_protocol(self.protocol),
            data,
        }
    }

    /// Does everything but connecting and disconnecting.
    pub fn act(&mut self, action: &CardAction) -> Result<Reply, u32> {
        let functions = self.context.functions;
        let card = self.handle;
        // SAFETY: pointers are to variables of the right types, to nothing where that is allowed,
        // or to data with the length that comes with them.
        unsafe {
            match *action {
                CardAction::Connect { .. } | CardAction::Disconnect(_) => {}
                CardAction::Reconnect {
                    sharing,
                    protocols,
                    start,
                } => {
                    let protocols = own_protocols(protocols);
                    let protocol = &raw mut self.protocol;
                    let (sharing, start) = (sharing as Number, start as Number);
                    let code = (functions.reconnect)(card, sharing, protocols, start, protocol);
                    check(code)?;
                    return Ok(self.reply(Vec::new()));
                }
                CardAction::Begin => check((functions.begin)(card))?,
                CardAction::End(end) => check((functions.end)(card, end as Number))?,
                CardAction::Status => {
                    let mut name = [0; 256];
                    let mut about = [0; ABOUT];
                    let (mut name_length, mut length) = (name.len() as Number, ABOUT as Number);
                    let (mut state, mut protocol) = (0, 0);
                    let code = (functions.status)(
                        card,
                        name.as_mut_ptr(),
                        &raw mut name_length,
                        &raw mut state,
                        &raw mut protocol,
                        about.as_mut_ptr(),
                        &raw mut length,
                    );
                    check(code)?;
                }
                CardAction::Transmit { protocol, data } => {
                    let way = Way::new(protocol);
                    let mut back = Way::new(protocol);
                    let mut answer = vec![0; LARGEST];
                    let mut length = answer.len() as Number;
                    let code = (functions.transmit)(
                        card,
                        &raw const way,
                        data.as_ptr(),
                        data.len() as Number,
                        &raw mut back,
                        answer.as_mut_ptr(),
                        &raw mut length,
                    );
                    check(code)?;
                    answer.truncate(length as usize);
                    return Ok(Reply {
                        protocol: common_protocol(back.protocol),
                        data: answer,
                    });
                }
                CardAction::Control { code, data } => {
                    let mut answer = vec![0; LARGEST];
                    let mut length = 0;
                    let code = (functions.control)(
                        card,
                        own_control(code),
                        data.as_ptr(),
                        data.len() as Number,
                        answer.as_mut_ptr(),
                        answer.len() as Number,
                        &raw mut length,
                    );
                    check(code)?;
                    answer.truncate(length as usize);
                    return Ok(self.reply(answer));
                }
                CardAction::Attribute(attribute) => {
                    let mut value = vec![0; LARGEST];
                    let mut length = value.len() as Number;
                    let to = value.as_mut_ptr();
                    let attribute = attribute as Number;
                    check((functions.attribute)(card, attribute, to, &raw mut length))?;
                    value.truncate(length as usize);
                    return Ok(self.reply(value));
                }
                CardAction::SetAttribute { attribute, data } => {
                    let length = data.len() as Number;
                    let attribute = attribute as Number;
                    let code = (functions.set_attribute)(card, attribute, data.as_ptr(), length);
                    check(code)?;
                }
            }
        }
        Ok(Reply::default())
    }

    pub fn disconnect(self, end: u32) -> Result<(), u32> {
        // SAFETY: nothing uses it after this.
        check(unsafe { (self.context.functions.disconnect)(self.handle, end as Number) })
    }
}

#[cfg(target_os = "macos")]
const CONTROL: &str = "SCardControl132";
#[cfg(all(unix, not(target_os = "macos")))]
const CONTROL: &str = "SCardControl";
