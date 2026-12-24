//! Lets apps in the desktop use the smart cards of this computer.

use crate::device::{Device, Kind, Using, Wanted};
use crate::pcsc::{Card, Context, Reply, Seen};
use crate::session::Remote;
use fae_protocol::{CardAction, CardAnswer, CardReader, Received, ToClient, ToServer};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

/// How long it can take until this notices a new reader.
const MOMENT: Duration = Duration::from_secs(1);

/// The person has said no.
const REFUSED: u32 = 0x8010_006e;
/// For cards that apps may not use any more. It looks as if someone had taken them out.
const REMOVED: u32 = 0x8010_0069;
const UNKNOWN_READER: u32 = 0x8010_0009;
const NO_SERVICE: u32 = 0x8010_001d;

/// What to do with a card that an app loses: a reset, so that it forgets the PIN.
const RESET: u32 = 1;

pub struct Cards {
    remote: Remote,
    pub device: Device,
    /// Called when no reader has a card any more.
    on_gone: Arc<dyn Fn() + Send + Sync>,
    watching: Option<Using>,
    /// Those that apps use, each in a thread.
    open: HashMap<u32, Open>,
    /// Apps that want to use one, until the person has answered.
    waiting: Vec<Received>,
}

struct Open {
    app: String,
    calls: Sender<Received>,
}

impl Cards {
    pub fn new(remote: Remote, on_gone: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            remote,
            device: Device::new(Kind::Card, Using::nothing),
            on_gone: Arc::new(on_gone),
            watching: None,
            open: HashMap::new(),
            waiting: Vec::new(),
        }
    }

    /// Whether apps look for any. This also comes after a new connection, and then the desktop
    /// knows nothing.
    pub fn set_wanted(&mut self, are_wanted: bool) {
        self.watching = None;
        self.open.clear();
        self.waiting.clear();
        if are_wanted {
            let remote = self.remote.clone();
            let on_gone = Arc::clone(&self.on_gone);
            let work = move |wanted: &Wanted| {
                watch(&remote, wanted, &*on_gone);
                Ok(())
            };
            self.watching = Some(Using::start(work, || {}));
        } else {
            self.device.forget();
        }
    }

    pub fn call(&mut self, message: Received) {
        let Ok(Some(ToClient::CardCall(call))) = message.to_client() else {
            return;
        };
        let card = call.card;
        if let CardAction::Connect { app, .. } = call.action {
            let app = app.to_owned();
            self.device.set_app(app.clone());
            match self.device.answer_for(&app) {
                Some(true) => self.connect(card, app, message),
                Some(false) => self.fail(card, REFUSED),
                None => self.waiting.push(message),
            }
        } else if let Some(open) = self.open.get(&card) {
            let ends = matches!(call.action, CardAction::Disconnect(_));
            // This only fails after a panic there.
            let _ = open.calls.send(message);
            if ends {
                self.open.remove(&card);
            }
        } else {
            if matches!(call.action, CardAction::Disconnect(_)) {
                // The app has gone before the person has answered.
                self.waiting
                    .retain(|message| card_of(message) != Some(card));
                if self.waiting.is_empty() && self.device.asks() {
                    self.device.set_app(String::new());
                }
            }
            self.fail(card, REMOVED);
        }
    }

    /// No reader has one any more, so there is nothing to ask before there is one again.
    pub fn are_gone(&mut self) {
        for message in std::mem::take(&mut self.waiting) {
            if let Some(card) = card_of(&message) {
                self.fail(card, REMOVED);
            }
        }
        self.device.forget();
    }

    /// After the person may have changed what apps may do.
    pub fn update(&mut self) {
        let device = &self.device;
        self.open
            .retain(|_, open| device.answer_for(&open.app) == Some(true));
        if self.waiting.is_empty() || self.device.asks() {
            return;
        }
        // The next question comes from here, if another app waits.
        for message in std::mem::take(&mut self.waiting) {
            self.call(message);
        }
    }

    fn connect(&mut self, card: u32, app: String, message: Received) {
        let (calls, arriving) = channel();
        let remote = self.remote.clone();
        std::thread::spawn(move || serve(card, &arriving, &remote));
        // This can't fail, because the thread has only just started.
        let _ = calls.send(message);
        self.open.insert(card, Open { app, calls });
    }

    fn fail(&self, card: u32, result: u32) {
        answer(&self.remote, card, Err(result));
    }
}

fn card_of(message: &Received) -> Option<u32> {
    match message.to_client() {
        Ok(Some(ToClient::CardCall(call))) => Some(call.card),
        _ => None,
    }
}

fn answer(remote: &Remote, card: u32, result: Result<Reply, u32>) {
    let (result, reply) = match result {
        Ok(reply) => (0, reply),
        Err(problem) => (problem, Reply::default()),
    };
    remote.send(ToServer::CardAnswer(CardAnswer {
        card,
        result,
        protocol: reply.protocol,
        data: &reply.data,
    }));
}

/// Does what an app wants with one card, until it doesn't need that any more.
fn serve(number: u32, calls: &Receiver<Received>, remote: &Remote) {
    let mut card: Option<Card> = None;
    for message in calls {
        let Ok(Some(ToClient::CardCall(call))) = message.to_client() else {
            continue;
        };
        let result = match call.action {
            CardAction::Connect {
                reader,
                sharing,
                protocols,
                ..
            } => CString::new(reader)
                .map_err(|_| UNKNOWN_READER)
                .and_then(|reader| Card::connect(&reader, sharing, protocols))
                .map(|(connected, reply)| {
                    card = Some(connected);
                    reply
                }),
            CardAction::Disconnect(end) => match card.take() {
                Some(card) => card.disconnect(end).map(|()| Reply::default()),
                None => Err(REMOVED),
            },
            action => match &mut card {
                Some(card) => card.act(&action),
                None => Err(REMOVED),
            },
        };
        answer(remote, number, result);
    }
    if let Some(card) = card {
        // It may not be there any more.
        let _ = card.disconnect(RESET);
    }
}

/// Tells the desktop about the readers and their cards.
fn watch(remote: &Remote, wanted: &Wanted, on_gone: &dyn Fn()) {
    let mut told: Option<Vec<Seen>> = None;
    let mut known: Vec<Seen> = Vec::new();
    let mut context = Context::open();
    while wanted.is_wanted() {
        let watched = match &context {
            Some(Ok(context)) => context.watch(&known, MOMENT),
            Some(Err(problem)) => Err(*problem),
            None => Err(NO_SERVICE),
        };
        let has_failed = watched.is_err();
        known = watched.unwrap_or_default();
        if told.as_ref() != Some(&known) {
            tell(remote, &known);
            let had_card = told.iter().flatten().any(Seen::has_card);
            if had_card && !known.iter().any(Seen::has_card) {
                on_gone();
            }
            told = Some(known.clone());
        }
        if has_failed {
            if context.is_none() {
                return;
            }
            std::thread::sleep(MOMENT);
            context = Context::open();
        }
    }
}

fn tell(remote: &Remote, readers: &[Seen]) {
    let readers = readers.iter().filter_map(|seen| {
        Some(CardReader {
            name: seen.name.to_str().ok()?,
            state: seen.state,
            about: &seen.about,
        })
    });
    remote.send(ToServer::CardReaders(readers.collect()));
}
