//! Asks the computer who someone is, with whatever its administrator has set up for PAM:
//! passwords, one-time codes, a directory. The library is opened while running, so that `fae`
//! itself doesn't need it.

use libloading::{Library, Symbol};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr::{null, null_mut};

/// The name of the file in `/etc/pam.d` that says how.
const SERVICE: &CStr = c"fae";

// From Linux-PAM's `_pam_types.h`.
const SUCCESS: c_int = 0;
const BUFFER_ERROR: c_int = 5;
const REFUSED: c_int = 7;
const NEW_PASSWORD_NEEDED: c_int = 12;
const CONVERSATION_ERROR: c_int = 19;
const ASK_HIDDEN: c_int = 1;
const ASK: c_int = 2;
const USER: c_int = 2;
const ADDRESS: c_int = 4;
const ESTABLISH: c_int = 2;
const DELETE: c_int = 4;
const ONLY_EXPIRED: c_int = 0x20;
const MOST_MESSAGES: c_int = 32;

#[repr(C)]
struct Message {
    style: c_int,
    text: *const c_char,
}

#[repr(C)]
struct Response {
    text: *mut c_char,
    unused: c_int,
}

type Converse = extern "C" fn(
    count: c_int,
    messages: *mut *const Message,
    responses: *mut *mut Response,
    person: *mut c_void,
) -> c_int;

#[repr(C)]
struct Conversation {
    converse: Converse,
    person: *mut c_void,
}

/// Asks someone a question, and returns the answer. The second value says whether to hide it.
/// None if they have gone.
pub type Ask = Box<dyn FnMut(&str, bool) -> Option<String>>;

struct Person {
    ask: Ask,
    /// What to tell them with the next question.
    said: String,
}

/// Many systems let accounts without a password in, which is only meant for people who sit at the
/// computer.
const NO_EMPTY_PASSWORDS: c_int = 1;

/// Someone who signs in, and later their session.
pub struct Pam {
    library: Library,
    handle: *mut c_void,
    /// What the last call returned, which the end needs to know.
    last: c_int,
    has_credentials: bool,
    has_session: bool,
    /// PAM keeps pointers to both of them.
    person: Box<Person>,
    _conversation: Box<Conversation>,
}

impl Pam {
    /// `address` is where they connect from.
    pub fn start(account: &str, address: Option<&str>, ask: Ask) -> Result<Self, String> {
        // SAFETY: loading it only runs its own setup, as for every program that uses PAM.
        let library = unsafe { Library::new("libpam.so.0") };
        let library = library.map_err(|_| "This computer has no PAM, so nobody can sign in")?;
        let account = CString::new(account).map_err(|_| "This is not an account")?;
        let mut person = Box::new(Person {
            ask,
            said: String::new(),
        });
        let conversation = Box::new(Conversation {
            converse,
            person: (&raw mut *person).cast(),
        });
        let mut handle = null_mut();
        type Start = unsafe extern "C" fn(
            *const c_char,
            *const c_char,
            *const Conversation,
            *mut *mut c_void,
        ) -> c_int;
        // SAFETY: this is how PAM declares it, and all pointers are valid. It keeps the one to
        // the conversation, which lives as long as the handle.
        let result = unsafe {
            let start: Symbol<Start> = library.get(b"pam_start").map_err(missing)?;
            start(
                SERVICE.as_ptr(),
                account.as_ptr(),
                &raw const *conversation,
                &raw mut handle,
            )
        };
        if result != SUCCESS || handle.is_null() {
            return Err("PAM doesn't start".into());
        }
        let mut pam = Self {
            library,
            handle,
            last: result,
            has_credentials: false,
            has_session: false,
            person,
            _conversation: conversation,
        };
        if let Some(address) = address.and_then(|address| CString::new(address).ok()) {
            type SetItem = unsafe extern "C" fn(*mut c_void, c_int, *const c_void) -> c_int;
            // SAFETY: as PAM declares it. It copies the text.
            let result = unsafe {
                let set: Symbol<SetItem> = pam.library.get(b"pam_set_item").map_err(missing)?;
                set(pam.handle, ADDRESS, address.as_ptr().cast())
            };
            pam.check(result)?;
        }
        Ok(pam)
    }

    /// Checks that they are who they say.
    pub fn authenticate(&mut self) -> Result<(), String> {
        self.call(b"pam_authenticate", NO_EMPTY_PASSWORDS)
    }

    /// Checks that they may use this computer now. If they use their password and it is too old,
    /// they have to choose another one.
    pub fn check_account(&mut self, has_password: bool) -> Result<(), String> {
        match self.call(b"pam_acct_mgmt", NO_EMPTY_PASSWORDS) {
            Err(_) if self.last == NEW_PASSWORD_NEEDED && !has_password => Ok(()),
            Err(reason) if self.last == NEW_PASSWORD_NEEDED => {
                // So that they know why they have to.
                self.person.said = reason
                    + "
";
                self.call(b"pam_chauthtok", ONLY_EXPIRED)
            }
            result => result,
        }
    }

    /// The account's name, which PAM can have changed.
    pub fn account(&self) -> Result<String, String> {
        type GetItem = unsafe extern "C" fn(*const c_void, c_int, *mut *const c_void) -> c_int;
        let mut name: *const c_void = null();
        // SAFETY: as PAM declares it. The text belongs to PAM and is copied before anything
        // else happens.
        unsafe {
            let get: Symbol<GetItem> = self.library.get(b"pam_get_item").map_err(missing)?;
            if get(self.handle, USER, &raw mut name) != SUCCESS || name.is_null() {
                return Err("PAM knows no account".into());
            }
            let name = CStr::from_ptr(name.cast()).to_str();
            name.map(Into::into).map_err(|reason| reason.to_string())
        }
    }

    /// Opens a session, which ends when this is dropped. Returns what programs in it need in
    /// their environment.
    pub fn open_session(&mut self) -> Result<Vec<(String, String)>, String> {
        type PutEnvironment = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
        // Tells systemd what this session is for.
        for about in [c"XDG_SESSION_TYPE=x11", c"XDG_SESSION_CLASS=user"] {
            // SAFETY: as PAM declares it. It copies the text.
            let result = unsafe {
                let put: Symbol<PutEnvironment> =
                    self.library.get(b"pam_putenv").map_err(missing)?;
                put(self.handle, about.as_ptr())
            };
            self.check(result)?;
        }
        self.call(b"pam_setcred", ESTABLISH)?;
        self.has_credentials = true;
        self.call(b"pam_open_session", 0)?;
        self.has_session = true;
        Ok(self.environment())
    }

    fn environment(&self) -> Vec<(String, String)> {
        type GetEnvironment = unsafe extern "C" fn(*mut c_void) -> *mut *mut c_char;
        let mut all = Vec::new();
        // SAFETY: as PAM declares it. It returns a list that ends with a null pointer. The list
        // and its texts were made with `malloc` for the caller.
        unsafe {
            let Ok(get) = self.library.get::<GetEnvironment>(b"pam_getenvlist") else {
                return all;
            };
            let list = get(self.handle);
            if list.is_null() {
                return all;
            }
            let mut next = list;
            while !(*next).is_null() {
                let text = CStr::from_ptr(*next).to_string_lossy().into_owned();
                if let Some((name, value)) = text.split_once('=') {
                    all.push((name.into(), value.into()));
                }
                free((*next).cast());
                next = next.add(1);
            }
            free(list.cast());
        }
        all
    }

    /// Calls one of the many functions that only take flags.
    fn call(&mut self, name: &[u8], flags: c_int) -> Result<(), String> {
        type Call = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
        // SAFETY: all functions that this is used for have this type. They call `converse`,
        // which uses `person`. Nothing else does meanwhile.
        let result = unsafe {
            let call: Symbol<Call> = self.library.get(name).map_err(missing)?;
            call(self.handle, flags)
        };
        self.check(result)
    }

    fn check(&mut self, result: c_int) -> Result<(), String> {
        self.last = result;
        if result == SUCCESS {
            return Ok(());
        }
        type Explain = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_char;
        // SAFETY: as PAM declares it. The text is never freed.
        let reason = unsafe {
            let explain: Symbol<Explain> = self.library.get(b"pam_strerror").map_err(missing)?;
            CStr::from_ptr(explain(self.handle, result)).to_string_lossy()
        };
        // What modules have said is usually more helpful, such as when an account can be used
        // again.
        let said = std::mem::take(&mut self.person.said);
        Err(if said.is_empty() && result == REFUSED {
            "This account can't sign in here. Ask your administrator.".into()
        } else if said.is_empty() {
            reason.into()
        } else {
            said.trim_end().into()
        })
    }
}

impl Drop for Pam {
    fn drop(&mut self) {
        if self.has_session {
            let _ = self.call(b"pam_close_session", 0);
        }
        if self.has_credentials {
            let _ = self.call(b"pam_setcred", DELETE);
        }
        type End = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
        // SAFETY: as PAM declares it. The handle isn't used after this.
        unsafe {
            if let Ok(end) = self.library.get::<End>(b"pam_end") {
                end(self.handle, self.last);
            }
        }
    }
}

fn missing(reason: libloading::Error) -> String {
    format!("This computer's PAM is too old: {reason}")
}

unsafe extern "C" {
    fn calloc(count: usize, size: usize) -> *mut c_void;
    fn free(memory: *mut c_void);
    fn strdup(text: *const c_char) -> *mut c_char;
}

/// PAM calls this with what it has to say or wants to know.
extern "C" fn converse(
    count: c_int,
    messages: *mut *const Message,
    responses: *mut *mut Response,
    person: *mut c_void,
) -> c_int {
    if !(1..=MOST_MESSAGES).contains(&count) {
        return CONVERSATION_ERROR;
    }
    let count = count as usize;
    // SAFETY: PAM gives this back as `Pam::start` passed it, and nothing else uses it while
    // PAM is called.
    let person = unsafe { &mut *person.cast::<Person>() };
    let mut answers = Vec::with_capacity(count);
    for i in 0..count {
        // SAFETY: PAM promises this many pointers to messages with valid text.
        let (style, text) = unsafe {
            let message = &**messages.add(i);
            let text = if message.text.is_null() {
                c""
            } else {
                CStr::from_ptr(message.text)
            };
            (message.style, text.to_string_lossy())
        };
        if ![ASK, ASK_HIDDEN].contains(&style) {
            person.said.push_str(&text);
            person.said.push('\n');
            answers.push(None);
            continue;
        }
        let question = std::mem::take(&mut person.said) + text.trim();
        // Rust must not panic through C.
        let ask = std::panic::AssertUnwindSafe(|| (person.ask)(&question, style == ASK_HIDDEN));
        let answer = std::panic::catch_unwind(ask).ok().flatten();
        let Some(answer) = answer.and_then(|answer| CString::new(answer).ok()) else {
            return CONVERSATION_ERROR;
        };
        answers.push(Some(answer));
    }
    // SAFETY: PAM frees the list and the texts with `free`, so both have to come from C.
    unsafe {
        let list = calloc(count, size_of::<Response>()).cast::<Response>();
        if list.is_null() {
            return BUFFER_ERROR;
        }
        for (i, answer) in answers.iter().enumerate() {
            if let Some(answer) = answer {
                (*list.add(i)).text = strdup(answer.as_ptr());
            }
        }
        *responses = list;
    }
    SUCCESS
}
