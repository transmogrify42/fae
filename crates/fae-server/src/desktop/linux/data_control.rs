//! The clipboard of a compositor, for one that doesn't share it with apps on X11. Like there, only its
//! owner has what is in it.

use super::clipboard::{Change, SECRET, clean, is_secret, worth_reading};
use super::in_front::InFront;
use super::pasting::{Answers, Pasting};
use super::viewers::Viewers;
use crate::desktop::clippings::{CopiedFrom, TERMINAL};
use fae_protocol::{CopiedPart, Kind};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::error::Error;
use std::io::{PipeReader, PipeWriter, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::io::unix::AsyncFd;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::time::{Instant, sleep, sleep_until};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, event_created_child};
use wayland_protocols::ext::data_control::v1::client::ext_data_control_device_v1::{
    self as device, ExtDataControlDeviceV1 as Device,
};
use wayland_protocols::ext::data_control::v1::client::ext_data_control_manager_v1::ExtDataControlManagerV1 as Manager;
use wayland_protocols::ext::data_control::v1::client::ext_data_control_offer_v1::{
    self as offer, ExtDataControlOfferV1 as Offer,
};
use wayland_protocols::ext::data_control::v1::client::ext_data_control_source_v1::{
    self as source, ExtDataControlSourceV1 as Source,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// How often to look for a desktop that is starting.
const LOOK: Duration = Duration::from_millis(200);

/// What this offers has this too, because the compositor also tells this about it.
const OURS: &str = "application/x-fae";

/// KDE marks what it offers again with this.
const PUT_BACK: &str = "application/x-kde-onlyReplaceEmpty";

/// What apps can ask for to get something of this kind. The first is the best.
fn names(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Text => &[
            "text/plain;charset=utf-8",
            "UTF8_STRING",
            "text/plain",
            "TEXT",
            "STRING",
        ],
        Kind::RichText => &["text/html"],
        Kind::Image => &["image/png"],
    }
}

fn kind(name: &str) -> Option<Kind> {
    let mut kinds = [Kind::Text, Kind::RichText, Kind::Image].into_iter();
    kinds.find(|kind| names(*kind).contains(&name))
}

/// What was read from an app here, and what was too large.
struct Copied {
    /// Which of all that were read it is.
    number: u64,
    from: CopiedFrom,
    is_secret: bool,
    /// Whether it only comes in one form, or comes from a clipboard manager.
    may_be_kept: bool,
    have: Vec<(Kind, Vec<u8>)>,
    too_large: Option<Kind>,
}

struct App {
    manager: Manager,
    device: Device,
    viewers: Viewers,
    source: Option<Source>,
    /// The same for what was selected last, which some terminals paste.
    selected: Option<Source>,
    in_front: Arc<Mutex<InFront>>,
    /// None while an app here has the clipboard.
    offered: Option<Pasting<OwnedFd>>,
    /// How often an app here has copied something.
    copies: u64,
    read: UnboundedSender<Copied>,
}

/// It connects again when the compositor does.
pub async fn run(
    find: impl Fn() -> Option<UnixStream>,
    viewers: Viewers,
    in_front: InFront,
    mut changes: UnboundedReceiver<Change>,
) -> Result<()> {
    let in_front = Arc::new(Mutex::new(in_front));
    while !changes.is_closed() {
        let Some(socket) = find() else {
            sleep(LOOK).await;
            continue;
        };
        let ended = share(socket, &viewers, &in_front, &mut changes).await;
        if let Err(reason) = ended {
            // KDE starts its compositor again when it has crashed.
            let is_gone =
                (reason.downcast_ref()).is_some_and(|reason| matches!(reason, WaylandError::Io(_)));
            if !is_gone {
                return Err(reason);
            }
        }
    }
    Ok(())
}

/// Shares the clipboard until the compositor ends, or Fae doesn't want it any more.
async fn share(
    socket: UnixStream,
    viewers: &Viewers,
    in_front: &Arc<Mutex<InFront>>,
    changes: &mut UnboundedReceiver<Change>,
) -> Result<()> {
    let connection = Connection::from_socket(socket)?;
    let (globals, mut queue) = registry_queue_init::<App>(&connection)?;
    let handle = queue.handle();
    let manager: Manager = globals.bind(&handle, 1..=1, ()).map_err(
        |_| "This desktop doesn't let Fae use its clipboard. It needs ext-data-control-v1",
    )?;
    let seat: wl_seat::WlSeat = globals.bind(&handle, 1..=1, ())?;
    let (read, mut copied) = mpsc::unbounded_channel();
    let mut app = App {
        device: manager.get_data_device(&seat, &handle, ()),
        manager,
        viewers: viewers.clone(),
        source: None,
        selected: None,
        in_front: Arc::clone(in_front),
        offered: None,
        copies: 0,
        read,
    };
    // SAFETY: it is open, and nothing else has this copy of it.
    let socket = unsafe { AsyncFd::register(connection.as_fd().try_clone_to_owned()?) }?;
    loop {
        queue.dispatch_pending(&mut app)?;
        connection.flush()?;
        let until = app.offered.as_ref().and_then(|offered| offered.until);
        tokio::select! {
            ready = socket.readable() => {
                let mut ready = ready?;
                // None if there are some already.
                match queue.prepare_read().map(|events| events.read()) {
                    Some(Err(WaylandError::Io(reason)))
                        if reason.kind() == std::io::ErrorKind::WouldBlock => {}
                    Some(Err(reason)) => return Err(reason.into()),
                    _ => {}
                }
                // Not every libwayland says whether it has read everything.
                if !has_more(&socket)? {
                    ready.clear_ready();
                }
            }
            change = changes.recv() => match change {
                Some(change) => app.change(change, &mut queue)?,
                None => return Ok(()),
            },
            Some(copied) = copied.recv() => {
                let is_kept = copied.may_be_kept && app.viewers.have_copied(&copied.have);
                if copied.number == app.copies && !is_kept {
                    let from = (!copied.is_secret).then_some(&copied.from);
                    (app.viewers).copy_out(copied.have, copied.too_large, from);
                }
            }
            () = sleep_until(until.unwrap_or_else(Instant::now)), if until.is_some() => {
                app.give_up();
            }
        }
    }
}

/// Whether the compositor has sent something that wasn't read yet.
fn has_more(socket: &impl AsFd) -> rustix::io::Result<bool> {
    let mut wait = [PollFd::new(socket, PollFlags::IN)];
    Ok(poll(&mut wait, Some(&Timespec::default()))? > 0)
}

impl App {
    fn in_front(&self) -> MutexGuard<'_, InFront> {
        self.in_front
            .lock()
            .expect("nothing panics while holding it")
    }

    fn change(&mut self, change: Change, queue: &mut EventQueue<Self>) -> Result<()> {
        match change {
            Change::Offer {
                by,
                what,
                is_noted,
                done,
            } => {
                self.own(Pasting::new(by, what, is_noted), false, queue)?;
                let _ = done.send(());
            }
            Change::Paste {
                by,
                what,
                is_noted,
                done,
            } => {
                let in_terminal = self.in_front().now().kind == TERMINAL;
                self.own(
                    Pasting::new(by, what, is_noted).chosen(),
                    in_terminal,
                    queue,
                )?;
                let _ = done.send(in_terminal);
            }
            Change::Part {
                from,
                number,
                kind,
                start,
                size,
                data,
            } => {
                let part = CopiedPart {
                    number,
                    kind,
                    start,
                    size,
                    data: &data,
                };
                if let Some(offered) = &mut self.offered {
                    let answers = offered.gather(from, &part, &self.viewers);
                    self.answer(answers);
                }
            }
        }
        Ok(())
    }

    fn own(
        &mut self,
        offered: Pasting<OwnedFd>,
        is_selected: bool,
        queue: &mut EventQueue<Self>,
    ) -> Result<()> {
        self.give_up();
        let new_source = || {
            let source = self.manager.create_data_source(&queue.handle(), ());
            let names = offered.kinds.iter().flat_map(|kind| names(*kind));
            for name in names.chain([&OURS]) {
                source.offer((*name).into());
            }
            source
        };
        // The compositor tells the old ones that they have ended, if there are any.
        let source = new_source();
        self.device.set_selection(Some(&source));
        self.source = Some(source);
        if is_selected {
            let source = new_source();
            self.device.set_primary_selection(Some(&source));
            self.selected = Some(source);
        }
        self.offered = Some(offered);
        queue.roundtrip(self)?;
        Ok(())
    }

    fn give_up(&mut self) {
        if let Some(offered) = &mut self.offered {
            let answers = offered.give_up(None);
            self.answer(answers);
        }
    }

    /// Without an answer, an app sees that the pipe closes with nothing in it.
    fn answer(&self, answers: Answers<OwnedFd>) {
        for (pipe, kind) in answers {
            let data = (self.offered.as_ref()).and_then(|offered| offered.get(kind?));
            if let Some(data) = data.map(<[u8]>::to_owned) {
                // An app can take its time, or never read it.
                std::thread::spawn(move || {
                    // It fails if the app has gone.
                    let _ = PipeWriter::from(pipe).write_all(&data);
                });
            }
        }
    }

    /// An app here has copied something.
    fn read(&mut self, offer: &Offer, connection: &Connection) -> Result<()> {
        self.copies += 1;
        let names_there = names_of(offer);
        if names_there.iter().any(|name| name == OURS) {
            return Ok(());
        }
        let best = |kind| {
            let mut all = names(kind).iter();
            all.find(|name| names_there.iter().any(|there| there == *name))
        };
        let is_marked = names_there.iter().any(|name| name == SECRET);
        let mark = is_marked.then(|| ask_for(offer, SECRET)).transpose()?;
        let mut pipes = Vec::new();
        for kind in worth_reading(|kind| best(kind).is_some()) {
            let name = best(kind).expect("it is there");
            pipes.push((kind, ask_for(offer, name)?));
        }
        // The compositor has a copy of the other ends then.
        connection.flush()?;
        let (send, number) = (self.read.clone(), self.copies);
        let may_be_kept = names_there.len() == 1 || names_there.iter().any(|name| name == PUT_BACK);
        let from = CopiedFrom::look(&mut self.in_front());
        std::thread::spawn(move || {
            let (have, too_large) = read_all(pipes);
            let _ = send.send(Copied {
                number,
                from,
                may_be_kept,
                is_secret: mark.is_some_and(says_secret),
                have,
                too_large,
            });
        });
        Ok(())
    }
}

fn ask_for(offer: &Offer, name: &str) -> std::io::Result<PipeReader> {
    let (ours, theirs) = std::io::pipe()?;
    offer.receive(name.into(), theirs.as_fd());
    Ok(ours)
}

fn says_secret(mark: PipeReader) -> bool {
    let mut text = Vec::new();
    let read = mark.take(16).read_to_end(&mut text);
    read.is_err() || is_secret(&text)
}

/// Returns what is there, and what was too large.
fn read_all(mut pipes: Vec<(Kind, PipeReader)>) -> (Vec<(Kind, Vec<u8>)>, Option<Kind>) {
    let (mut have, mut too_large) = (Vec::new(), None);
    // As for X11, the last one is the most important.
    while let Some((kind, pipe)) = pipes.pop() {
        let mut data = Vec::new();
        let limit = kind.most() as u64;
        if pipe.take(limit + 1).read_to_end(&mut data).is_err() {
            continue;
        }
        if data.len() as u64 > limit {
            too_large = Some(kind);
        } else if let Some(data) = clean(kind, data) {
            have.push((kind, data));
        }
    }
    (have, too_large)
}

/// What an offer can be read as.
type Names = Mutex<Vec<String>>;

fn names_of(offer: &Offer) -> Vec<String> {
    let names = offer.data::<Names>().expect("every offer has them");
    let names = names.lock().expect("nothing panics while holding it");
    names.clone()
}

impl Dispatch<Device, ()> for App {
    fn event(
        app: &mut Self,
        _: &Device,
        event: device::Event,
        (): &(),
        connection: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let device::Event::Selection { id: Some(offer) } = event {
            if let Err(reason) = app.read(&offer, connection) {
                log!("Can't read what an app has copied: {reason}");
            }
            offer.destroy();
        } else if let device::Event::PrimarySelection { id: Some(offer) } = event {
            offer.destroy();
        }
    }

    event_created_child!(Self, Device, [
        device::EVT_DATA_OFFER_OPCODE => (Offer, Names::default()),
    ]);
}

impl Dispatch<Offer, Names> for App {
    fn event(
        _: &mut Self,
        _: &Offer,
        event: offer::Event,
        names: &Names,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let offer::Event::Offer { mime_type } = event {
            let mut names = names.lock().expect("nothing panics while holding it");
            names.push(mime_type);
        }
    }
}

impl Dispatch<Source, ()> for App {
    fn event(
        app: &mut Self,
        source: &Source,
        event: source::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let is_last = app.source.as_ref() == Some(source);
        let is_selected = app.selected.as_ref() == Some(source);
        match event {
            source::Event::Send { mime_type, fd } if is_last || is_selected => {
                let offered = app.offered.as_mut();
                if let Some((offered, kind)) = offered.zip(kind(&mime_type)) {
                    let answers = offered.ask(fd, kind, &app.viewers);
                    app.answer(answers);
                }
            }
            source::Event::Cancelled => {
                source.destroy();
                if is_last {
                    app.give_up();
                    app.offered = None;
                    app.source = None;
                }
                if is_selected {
                    app.selected = None;
                }
            }
            _ => {}
        }
    }
}

macro_rules! ignore_events {
    ($($object:ty, $data:ty;)*) => {$(
        impl Dispatch<$object, $data> for App {
            fn event(
                _: &mut Self,
                _: &$object,
                _: <$object as Proxy>::Event,
                _: &$data,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }
    )*};
}

ignore_events! {
    wl_registry::WlRegistry, GlobalListContents;
    wl_seat::WlSeat, ();
    Manager, ();
}
