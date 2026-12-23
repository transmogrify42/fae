//! The desktop's clipboard, between the apps there and the people who are connected.
//!
//! In X11 the clipboard has no text in it, only an owner, who gives it to whoever asks. So this
//! is an app like all others: it asks for what other apps copy, and answers for what people
//! bring along. What someone has copied at home stays there until something here pastes it.

use super::viewers::Viewers;
use fae_protocol::LARGEST_TEXT;
use std::error::Error;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::unix::AsyncFd;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, sleep_until};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt, CreateWindowAux, EventMask, PropMode, Property,
    SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent, Window, WindowClass,
};
use x11rb::rust_connection::{DefaultStream, RustConnection};
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, CURRENT_TIME, NONE};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// How long an app here waits for text from someone's computer.
const PATIENCE: Duration = Duration::from_secs(5);

/// How long someone's next key waits until the desktop knows about their text.
const MOMENT: Duration = Duration::from_millis(300);

x11rb::atom_manager! {
    Atoms:
    AtomsCookie {
        CLIPBOARD,
        TARGETS,
        UTF8_STRING,
        STRING,
        TEXT,
        PLAIN: b"text/plain;charset=utf-8",
        INCR,
        FAE_TEXT,
    }
}

/// What someone who is connected does.
enum Change {
    /// They have copied text, and can be asked for it.
    Offer(u64),
    Paste(String),
    Answer(u64, String),
}

/// Copies lead to the same clipboard.
#[derive(Clone)]
pub struct Clipboard(mpsc::UnboundedSender<(Change, oneshot::Sender<()>)>);

impl Clipboard {
    /// `secret` is the display's own.
    pub fn start(display: u32, secret: [u8; 16], viewers: Viewers) -> std::io::Result<Self> {
        let (send, changes) = mpsc::unbounded_channel();
        std::thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                let ran = runtime.map_err(Into::into).and_then(|runtime| {
                    runtime.block_on(async {
                        App::connect(display, secret, viewers)?.run(changes).await
                    })
                });
                // It usually ends like this, when the desktop does.
                if let Err(reason) = ran {
                    log!("The clipboard ended: {reason}");
                }
            })?;
        Ok(Self(send))
    }

    pub async fn offer(&self, viewer: u64) {
        self.tell(Change::Offer(viewer)).await;
    }

    pub async fn paste(&self, text: &str) {
        self.tell(Change::Paste(text.to_owned())).await;
    }

    pub async fn answer(&self, viewer: u64, text: &str) {
        self.tell(Change::Answer(viewer, text.to_owned())).await;
    }

    /// Waits until apps would get it, because the next key may paste it.
    async fn tell(&self, change: Change) {
        let (done, is_done) = oneshot::channel();
        if self.0.send((change, done)).is_ok() {
            let _ = tokio::time::timeout(MOMENT, is_done).await;
        }
    }
}

/// What this gives to other apps.
enum Ours {
    /// Another app has the clipboard.
    Nothing,
    Text(Arc<str>),
    /// Someone has it on their computer. These apps wait for it.
    Offered {
        by: u64,
        was_asked: bool,
        waiting: Vec<SelectionRequestEvent>,
        until: Option<Instant>,
    },
}

struct App {
    connection: RustConnection,
    atoms: Atoms,
    window: Window,
    viewers: Viewers,
    ours: Ours,
    /// What has arrived of a text that comes in parts. None for one that is too large.
    parts: Option<Option<Vec<u8>>>,
}

impl App {
    fn connect(display: u32, secret: [u8; 16], viewers: Viewers) -> Result<Self> {
        let socket = UnixStream::connect(format!("/tmp/.X11-unix/X{display}"))?;
        let (stream, _) = DefaultStream::from_unix_stream(socket)?;
        let kind = b"MIT-MAGIC-COOKIE-1".to_vec();
        let connection =
            RustConnection::connect_to_stream_with_auth_info(stream, 0, kind, secret.to_vec())?;
        let atoms = Atoms::new(&connection)?.reply()?;
        let window = connection.generate_id()?;
        let root = connection.setup().roots[0].root;
        connection.create_window(
            COPY_DEPTH_FROM_PARENT,
            window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            COPY_FROM_PARENT,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?;
        connection.xfixes_query_version(5, 0)?.reply()?;
        let changes = SelectionEventMask::SET_SELECTION_OWNER;
        connection.xfixes_select_selection_input(window, atoms.CLIPBOARD, changes)?;
        // Otherwise a large text wouldn't fit in one request.
        connection.prefetch_maximum_request_bytes();
        connection.flush()?;
        Ok(Self {
            connection,
            atoms,
            window,
            viewers,
            ours: Ours::Nothing,
            parts: None,
        })
    }

    async fn run(
        mut self,
        mut changes: mpsc::UnboundedReceiver<(Change, oneshot::Sender<()>)>,
    ) -> Result<()> {
        // A copy of the descriptor, so that waiting for it doesn't borrow the connection.
        let socket = rustix::io::fcntl_dupfd_cloexec(self.connection.stream(), 0)?;
        // SAFETY: it is open, and nothing else has this copy of it.
        let socket = unsafe { AsyncFd::register(socket) }?;
        loop {
            // Requests can also have brought events along.
            while let Some(event) = self.connection.poll_for_event()? {
                self.handle(event)?;
            }
            self.connection.flush()?;
            let until = match self.ours {
                Ours::Offered { until, .. } => until,
                _ => None,
            };
            tokio::select! {
                ready = socket.readable() => ready?.clear_ready(),
                change = changes.recv() => match change {
                    Some((change, done)) => {
                        self.change(change)?;
                        let _ = done.send(());
                    }
                    None => return Ok(()),
                },
                () = sleep_until(until.unwrap_or_else(Instant::now)), if until.is_some() => {
                    self.give_up()?;
                }
            }
        }
    }

    fn change(&mut self, change: Change) -> Result<()> {
        match change {
            Change::Offer(by) => self.take(Ours::Offered {
                by,
                was_asked: false,
                waiting: Vec::new(),
                until: None,
            }),
            Change::Paste(text) => self.take(Ours::Text(text.into())),
            Change::Answer(from, text) => {
                // Only from the one who was asked. It can be late, on a slow connection.
                let waiting = match &mut self.ours {
                    Ours::Offered {
                        by,
                        was_asked: true,
                        waiting,
                        ..
                    } if *by == from => std::mem::take(waiting),
                    _ => return Ok(()),
                };
                let text = Arc::from(text);
                for request in waiting {
                    self.give(&request, &text)?;
                }
                // They may copy something else, but then they say so.
                self.ours = Ours::Text(text);
                Ok(())
            }
        }
    }

    /// Becomes the clipboard's owner, and only returns once that is so.
    fn take(&mut self, ours: Ours) -> Result<()> {
        self.give_up()?;
        self.ours = ours;
        let clipboard = self.atoms.CLIPBOARD;
        self.connection
            .set_selection_owner(self.window, clipboard, CURRENT_TIME)?
            .check()?;
        Ok(())
    }

    /// Tells apps that still wait that there is nothing.
    fn give_up(&mut self) -> Result<()> {
        if let Ours::Offered { waiting, until, .. } = &mut self.ours {
            *until = None;
            for request in std::mem::take(waiting) {
                self.answer(&request, NONE)?;
            }
        }
        Ok(())
    }

    fn handle(&mut self, event: Event) -> Result<()> {
        match event {
            Event::XfixesSelectionNotify(event) => {
                if event.owner != self.window && event.owner != NONE {
                    self.ask()?;
                }
            }
            Event::SelectionNotify(event) if event.property != NONE => self.read(true)?,
            Event::PropertyNotify(event)
                if event.atom == self.atoms.FAE_TEXT
                    && event.state == Property::NEW_VALUE
                    && self.parts.is_some() =>
            {
                self.read(false)?;
            }
            Event::SelectionClear(_) => {
                self.give_up()?;
                self.ours = Ours::Nothing;
            }
            Event::SelectionRequest(request) => self.serve(request)?,
            Event::Error(reason) => {
                // For example because an app has gone that asked for something.
                log!("The clipboard had a problem: {reason:?}");
            }
            _ => {}
        }
        Ok(())
    }

    /// Asks the app that has the clipboard for its text.
    fn ask(&mut self) -> Result<()> {
        self.parts = None;
        let atoms = &self.atoms;
        self.connection.convert_selection(
            self.window,
            atoms.CLIPBOARD,
            atoms.UTF8_STRING,
            atoms.FAE_TEXT,
            CURRENT_TIME,
        )?;
        Ok(())
    }

    /// Reads what an app has answered, or the next part of it.
    fn read(&mut self, is_first: bool) -> Result<()> {
        // In units of four bytes, and enough to see that something is too large.
        let most = (LARGEST_TEXT / 4 + 1) as u32;
        let property = (self.window, self.atoms.FAE_TEXT);
        let read = self
            .connection
            .get_property(false, property.0, property.1, AtomEnum::ANY, 0, most)?
            .reply()?;
        // Deleting it tells the app to go on. What is too large isn't read to the end, so
        // reading it doesn't do this.
        self.connection.delete_property(property.0, property.1)?;
        if is_first && read.type_ == self.atoms.INCR {
            self.parts = Some(Some(Vec::new()));
            return Ok(());
        }
        let is_too_large = |length: usize| length > LARGEST_TEXT || read.bytes_after > 0;
        let Some(parts) = &mut self.parts else {
            let text = (!is_too_large(read.value.len())).then_some(read.value);
            self.copied(text);
            return Ok(());
        };
        if read.value.is_empty() {
            let text = self.parts.take().flatten();
            self.copied(text);
        } else if let Some(text) = parts {
            text.extend(&read.value);
            if is_too_large(text.len()) {
                *parts = None;
            }
        }
        Ok(())
    }

    /// Passes on what was copied here. None if it is too large.
    fn copied(&self, text: Option<Vec<u8>>) {
        match text.map(String::from_utf8) {
            Some(Ok(text)) if !text.is_empty() => self.viewers.copy_out(Some(&text)),
            // Not text, whatever the app says.
            Some(_) => {}
            None => self.viewers.copy_out(None),
        }
    }

    /// Gives an app here what it wants, once it is there.
    fn serve(&mut self, request: SelectionRequestEvent) -> Result<()> {
        let atoms = self.atoms;
        let kinds = [
            atoms.UTF8_STRING,
            atoms.PLAIN,
            atoms.TEXT,
            atoms.STRING,
            atoms.TARGETS,
        ];
        if request.target == atoms.TARGETS {
            let property = place(&request);
            self.connection.change_property32(
                PropMode::REPLACE,
                request.requestor,
                property,
                AtomEnum::ATOM,
                &kinds,
            )?;
            return self.answer(&request, property);
        }
        if !kinds.contains(&request.target) {
            return self.answer(&request, NONE);
        }
        match &mut self.ours {
            Ours::Text(text) => {
                let text = Arc::clone(text);
                self.give(&request, &text)
            }
            Ours::Offered {
                by,
                was_asked,
                waiting,
                until,
            } => {
                if !*was_asked && !self.viewers.want_clipboard(*by) {
                    // They have left.
                    return self.answer(&request, NONE);
                }
                *was_asked = true;
                waiting.push(request);
                until.get_or_insert_with(|| Instant::now() + PATIENCE);
                Ok(())
            }
            Ours::Nothing => self.answer(&request, NONE),
        }
    }

    fn give(&self, request: &SelectionRequestEvent, text: &str) -> Result<()> {
        let property = place(request);
        let atoms = &self.atoms;
        // `TEXT` lets this side choose, and `STRING` is Latin-1.
        let latin: Vec<u8>;
        let (kind, bytes) = if request.target == atoms.STRING {
            let letters = text.chars();
            latin = letters
                .map(|letter| u8::try_from(u32::from(letter)).unwrap_or(b'?'))
                .collect();
            (atoms.STRING, &latin[..])
        } else if request.target == atoms.TEXT {
            (atoms.UTF8_STRING, text.as_bytes())
        } else {
            (request.target, text.as_bytes())
        };
        let mode = PropMode::REPLACE;
        self.connection
            .change_property8(mode, request.requestor, property, kind, bytes)?;
        self.answer(request, property)
    }

    /// Says where the answer is, or that there is none.
    fn answer(&self, request: &SelectionRequestEvent, property: Atom) -> Result<()> {
        let event = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property,
        };
        self.connection
            .send_event(false, request.requestor, EventMask::NO_EVENT, event)?;
        self.connection.flush()?;
        Ok(())
    }
}

/// Where an app wants its answer. Very old ones leave that open.
fn place(request: &SelectionRequestEvent) -> Atom {
    if request.property == NONE {
        request.target
    } else {
        request.property
    }
}
