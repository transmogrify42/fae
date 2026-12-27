//! The clipboard of a compositor, for one that doesn't share it with apps on X11. Like there, only its
//! owner has what is in it.

use super::clipboard::{Change, clean, worth_reading};
use super::pasting::{Answers, Pasting};
use super::viewers::Viewers;
use fae_protocol::{CopiedPart, Kind};
use std::error::Error;
use std::io::{PipeReader, PipeWriter, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::Mutex;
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
    have: Vec<(Kind, Vec<u8>)>,
    too_large: Option<Kind>,
}

struct App {
    manager: Manager,
    device: Device,
    viewers: Viewers,
    source: Option<Source>,
    /// None while an app here has the clipboard.
    offered: Option<Pasting<OwnedFd>>,
    /// How often an app here has copied something.
    copies: u64,
    read: UnboundedSender<Copied>,
}

pub async fn run(
    find: impl Fn() -> Option<UnixStream>,
    viewers: Viewers,
    mut changes: UnboundedReceiver<Change>,
) -> Result<()> {
    let socket = loop {
        match find() {
            Some(socket) => break socket,
            None if changes.is_closed() => return Ok(()),
            None => sleep(LOOK).await,
        }
    };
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
        viewers,
        source: None,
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
                        if reason.kind() == std::io::ErrorKind::WouldBlock => ready.clear_ready(),
                    Some(Err(reason)) => return Err(reason.into()),
                    _ => {}
                }
            }
            change = changes.recv() => match change {
                Some(change) => app.change(change, &mut queue)?,
                None => return Ok(()),
            },
            Some(copied) = copied.recv() => {
                if copied.number == app.copies {
                    app.viewers.copy_out(copied.have, copied.too_large);
                }
            }
            () = sleep_until(until.unwrap_or_else(Instant::now)), if until.is_some() => {
                app.give_up();
            }
        }
    }
}

impl App {
    fn change(&mut self, change: Change, queue: &mut EventQueue<Self>) -> Result<()> {
        match change {
            Change::Offer {
                by,
                number,
                kinds,
                done,
            } => {
                self.give_up();
                let source = self.manager.create_data_source(&queue.handle(), ());
                for name in kinds.iter().flat_map(|kind| names(*kind)).chain([&OURS]) {
                    source.offer((*name).into());
                }
                self.device.set_selection(Some(&source));
                // The compositor tells the old one that it has ended, if there is one.
                self.source = Some(source);
                self.offered = Some(Pasting::new(by, number, kinds));
                queue.roundtrip(self)?;
                let _ = done.send(());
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
        let mut pipes = Vec::new();
        for kind in worth_reading(|kind| best(kind).is_some()) {
            let (ours, theirs) = std::io::pipe()?;
            let name = best(kind).expect("it is there");
            offer.receive((*name).into(), theirs.as_fd());
            pipes.push((kind, ours));
        }
        // The compositor has a copy of the other ends then.
        connection.flush()?;
        let (send, number) = (self.read.clone(), self.copies);
        std::thread::spawn(move || {
            let _ = send.send(read_all(number, pipes));
        });
        Ok(())
    }
}

fn read_all(number: u64, mut pipes: Vec<(Kind, PipeReader)>) -> Copied {
    let mut copied = Copied {
        number,
        have: Vec::new(),
        too_large: None,
    };
    // As for X11, the last one is the most important.
    while let Some((kind, pipe)) = pipes.pop() {
        let mut data = Vec::new();
        let limit = kind.most() as u64;
        if pipe.take(limit + 1).read_to_end(&mut data).is_err() {
            continue;
        }
        if data.len() as u64 > limit {
            copied.too_large = Some(kind);
        } else if let Some(data) = clean(kind, data) {
            copied.have.push((kind, data));
        }
    }
    copied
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
        match event {
            source::Event::Send { mime_type, fd } if is_last => {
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
