//! Who everyone is to the others, and what each of them may do.

use super::calling::Calling;
use super::channels::OwnChannels;
use super::clippings::Collects;
use super::connecting::OwnDevices;
use super::identifying::OwnCards;
use super::security_keys::OwnKeys;
use super::{List, Viewer, Viewers, Voice};
use crate::chat::Pace;
use crate::desktop::client::Client;
use crate::desktop::hidden;
use crate::desktop::keys::Grant;
use crate::desktop::mark::Watermark;
use crate::desktop::policies::{Action, Subject, What, role};
use crate::desktop::strangers::Origin;
use crate::desktop::system;
use crate::identity::Proven;
use fae_protocol::link::Secret;
use fae_protocol::{
    Access, Code, FilesTold, Kind, MayCall, MayUseFiles, Person, ToClient, WantedCamera,
};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

/// Why a client that can't block it has to stay away.
const CAPTURED: &str =
    "This desktop blocks screen capture. To connect, use the Fae client on Windows";

/// Guests who are connected at once. Each one costs memory.
const MOST_GUESTS: usize = 100;

/// Connections of the same person, such as with several tabs.
const MOST_EACH: usize = 8;

const NO_LONGER: &str = "You no longer have permission to use this desktop";

/// Someone who is connected.
pub(super) struct Member {
    pub who: Grant,
    pub client: Client,
    /// What they came with, or can come back with. The same person can use it twice.
    pub token: Option<Secret>,
    /// Whether the policies let them have control, if the owner does.
    pub may_control: bool,
    pub may_draw: bool,
    pub may_chat: bool,
    pub may_use_board: bool,
    pub may_listen: bool,
    /// Whether they want to.
    pub listens: bool,
    pub may_speak: bool,
    /// Whether they have since an app began to record.
    pub has_spoken: bool,
    pub may_film: bool,
    /// Whether they have since an app began to film.
    pub has_filmed: bool,
    pub calling: Calling,
    pub cards: OwnCards,
    pub keys: OwnKeys,
    pub devices: OwnDevices,
    pub channels: OwnChannels,
    pub may_use_files: MayUseFiles,
    /// What they can have of what was copied last.
    pub gets: Vec<Kind>,
    /// The history of their clipboard.
    pub collects: Collects,
    /// When they last typed or clicked.
    pub used: Option<Instant>,
    /// Whether they can ask agents in the chat.
    pub may_ask: bool,
    /// How much they have written in the chat lately.
    pub pace: Pace,
    pub may_capture: bool,
    pub may_record: bool,
    pub may_watch_recordings: bool,
    /// Whose name is over the picture that they get. None if there is none.
    pub mark: Option<Watermark>,
    /// Whether they ask the owner for control.
    pub asks: bool,
    /// What they tried and may not do. Each is only written down once, until that changes.
    pub denied: HashSet<Action>,
}

/// What the connections of one person have in common.
pub(super) struct Same {
    token: Option<Secret>,
    name: Option<String>,
}

impl Same {
    /// Whether they came with the same token, or are the same to Fae.
    fn is_same(&self, other: &Self) -> bool {
        (self.token.is_some() && self.token == other.token)
            || (self.name.is_some() && self.name == other.name)
    }
}

impl From<&Member> for Same {
    fn from(member: &Member) -> Self {
        let known = member.who.known.as_ref();
        let known = known.filter(|_| member.who.is_identified());
        Self {
            token: member.token,
            name: known.map(|known| known.name.clone()),
        }
    }
}

/// Whose a file is that hasn't arrived yet.
pub struct Whose {
    /// The connection.
    id: u64,
    is_owner: bool,
    same: Same,
}

impl Whose {
    /// Whether this is the same person, also on another connection.
    pub fn is_same(&self, other: &Self) -> bool {
        self.id == other.id || (self.is_owner && other.is_owner) || self.same.is_same(&other.same)
    }
}

/// No sound is sent while this many messages wait for a connection.
const SOUNDS_WAITING: usize = 32;

/// How much of what the microphones hear may wait for the apps.
const VOICES_WAITING: usize = 256;

/// A packet of ours is much smaller.
const LARGEST_VOICE: usize = 1500;

impl Member {
    pub fn new(who: Grant, client: Client, token: Option<Secret>) -> Self {
        Self {
            who,
            client,
            token,
            may_control: false,
            may_draw: false,
            may_chat: false,
            may_use_board: false,
            may_listen: false,
            listens: false,
            may_speak: false,
            has_spoken: false,
            may_film: false,
            has_filmed: false,
            calling: Calling::default(),
            cards: OwnCards::default(),
            keys: OwnKeys::default(),
            devices: OwnDevices::default(),
            channels: OwnChannels::default(),
            may_use_files: MayUseFiles::default(),
            gets: Vec::new(),
            collects: Collects::Nobody,
            used: None,
            may_ask: false,
            pace: Pace::default(),
            may_capture: false,
            may_record: false,
            may_watch_recordings: false,
            mark: None,
            asks: false,
            denied: HashSet::new(),
        }
    }

    /// What they can really do.
    fn access(&self) -> Access {
        match self.who.access {
            Access::Control if !self.may_control => Access::Watching,
            access => access,
        }
    }

    /// For the audit log.
    pub(super) fn about(&self) -> Value {
        json!({
            "person": self.who.name,
            "role": role(self.who.access),
            "address": self.client.origin.map(|origin| origin.to_string()),
        })
    }
}

/// Adds more to a JSON object.
pub(super) fn with(mut about: Value, more: Value) -> Value {
    if let (Value::Object(about), Value::Object(more)) = (&mut about, more) {
        about.extend(more);
    }
    about
}

/// Without a policy to name, nothing allows it.
fn denied(action: Action, why: &[String]) -> Value {
    json!({ "action": action.name(), "policies": why })
}

impl Viewer {
    /// Whether this is the one with that number, or the same person.
    pub(super) fn is_same(&self, id: u64, member: &Same) -> bool {
        self.id == id || Same::from(&self.member).is_same(member)
    }

    fn hears(&self) -> bool {
        self.member.may_listen && self.member.listens
    }

    pub(super) fn tell(&self, message: &ToClient) {
        self.tell_bytes(message.to_bytes());
    }

    pub(super) fn tell_bytes(&self, message: Vec<u8>) {
        // Someone who is stuck gets removed when there is something to show.
        let _ = self.messages.try_send(message.into());
    }
}

impl List {
    pub(super) fn people(&self, you: Option<u64>) -> Vec<Person<'_>> {
        let agents = self.agents.iter().map(|agent| Person {
            number: agent.id,
            name: agent.name.as_str().into(),
            access: Access::Watching,
            is_you: false,
            asks_for_control: false,
            picture: Cow::default(),
            is_agent: true,
        });
        let people = self.viewers.iter().map(|viewer| Person {
            number: viewer.id,
            name: viewer.member.who.name.as_str().into(),
            access: viewer.member.access(),
            is_you: you == Some(viewer.id),
            asks_for_control: viewer.member.asks,
            // Of guests, there is only the name that the owner gave them.
            picture: match viewer.member.who.access {
                Access::Owner => self.portrait.as_slice().into(),
                _ => Cow::default(),
            },
            is_agent: false,
        });
        people.chain(agents).collect()
    }

    fn stop_asking(&mut self, id: u64, same: &Same) {
        for viewer in self.viewers.iter_mut().filter(|v| v.is_same(id, same)) {
            viewer.member.asks = false;
        }
    }

    pub(super) fn has_owner(&self) -> bool {
        let mut viewers = self.viewers.iter();
        viewers.any(|viewer| viewer.member.who.access == Access::Owner)
    }

    /// Tells everyone who is connected now.
    pub(super) fn announce(&mut self) {
        for viewer in &self.viewers {
            viewer.tell(&ToClient::People(self.people(Some(viewer.id))));
        }
        // Someone in the call may have left.
        self.tell_callers();
        self.offer_fit();
        // Someone may have left with their readers, security keys and devices.
        self.cards.changed.send_replace(());
        self.keys.changed.send_replace(());
        self.devices.changed.send_replace(());
    }
}

impl Viewers {
    pub fn set_portrait(&self, picture: Vec<u8>) {
        let mut list = self.list();
        list.portrait = picture;
        list.announce();
    }

    /// Everyone who is connected, as a message.
    pub fn people(&self) -> Vec<u8> {
        ToClient::People(self.list().people(None)).to_bytes()
    }

    /// Fails if there are too many guests, or too many connections with this token.
    pub fn have_room(&self, who: &Grant, token: Option<&Secret>) -> Result<(), String> {
        let list = self.list();
        let count = |is_one: &dyn Fn(&Member) -> bool| {
            let members = list.viewers.iter().map(|viewer| &viewer.member);
            members.filter(|member| is_one(member)).count()
        };
        let is_full = who.access != Access::Owner
            && count(&|member| member.who.access != Access::Owner) >= MOST_GUESTS;
        let name = who.is_identified().then_some(&who.name);
        let is_them = |member: &Member| {
            token.map_or(name == Some(&member.who.name), |token| {
                member.token.as_ref() == Some(token)
            })
        };
        if is_full || count(&is_them) >= MOST_EACH {
            return Err("Too many people are connected to this desktop. Try again later".into());
        }
        Ok(())
    }

    /// Fails with a reason for someone who may not connect.
    pub fn may_join(&self, who: &Grant, client: Client) -> Result<(), String> {
        let subject = Subject::new(who, client);
        let needed = [
            (
                Action::Join,
                "You don't have permission to use this desktop",
            ),
            (Action::CaptureScreen, CAPTURED),
        ];
        for (action, reason) in needed {
            if action == Action::CaptureScreen && client.blocks_capture {
                continue;
            }
            let verdict = self.policies.decide(&subject, action);
            if !verdict.is_allowed {
                let about = Member::new(who.clone(), client, None).about();
                let why = denied(action, &verdict.because);
                self.audit.write("denied", with(about, why));
                return Err(reason.into());
            }
        }
        Ok(())
    }

    /// Whether other programs may capture this person's window.
    pub(super) fn may_capture(&self, member: &Member) -> bool {
        let subject = Subject::new(&member.who, member.client);
        let verdict = self.policies.decide(&subject, Action::CaptureScreen);
        verdict.is_allowed
    }

    /// The watermark that they get. The hidden one stays the same until they leave.
    pub(super) fn mark(&self, member: &Member) -> Option<Watermark> {
        let subject = Subject::new(&member.who, member.client);
        let may = |action| self.policies.decide(&subject, action).is_allowed;
        if !may(Action::SkipWatermark) {
            return Some(Watermark::Shown(member.who.name.as_str().into()));
        }
        if may(Action::SkipHiddenWatermark) {
            return None;
        }
        if let Some(Watermark::Hidden(_)) = member.mark {
            return member.mark.clone();
        }
        let mut number = [0; 8];
        aws_lc_rs::rand::fill(&mut number).expect("the system has random numbers");
        let number = u64::from_le_bytes(number);
        let mut about = member.about();
        about["watermark"] = format!("{number:016x}").into();
        self.audit.write(hidden::EVENT, about);
        Some(Watermark::Hidden(number))
    }

    /// Writes down that a stranger couldn't get in.
    pub fn refused(&self, origin: Origin, reason: &str) {
        let about = json!({ "address": origin.to_string(), "reason": reason });
        self.audit.write("refused", about);
    }

    pub(super) fn has_joined(&self, member: &Member) {
        self.audit.write("joined", member.about());
    }

    pub(super) fn has_left(&self, member: &Member) {
        self.audit.write("left", member.about());
    }

    /// Looks whether the policies have changed, and applies them.
    pub fn update_policies(&self) {
        if self.policies.update() {
            self.audit.write("policies changed", json!({}));
            self.apply_policies();
            self.tell_clipping_rules();
        }
    }

    /// Asks the policies again what each may do, after something has changed. Returns whether that
    /// changed what anyone sees, and then everyone knows.
    pub fn apply_policies(&self) -> bool {
        let mut list = self.list();
        let mut has_changed = false;
        let mut sent_away = Vec::new();
        let callers = list.callers();
        let List {
            viewers,
            board,
            recorder,
            camera,
            cards,
            keys,
            devices,
            tapes,
            ..
        } = &mut *list;
        for viewer in viewers {
            let member = &mut viewer.member;
            let subject = Subject::new(&member.who, member.client);
            let may =
                |action| system::can(action) && self.policies.decide(&subject, action).is_allowed;
            if !may(Action::Join) {
                sent_away.push((viewer.id, NO_LONGER));
                continue;
            }
            let may_capture = may(Action::CaptureScreen);
            if !may_capture && !member.client.blocks_capture {
                sent_away.push((viewer.id, CAPTURED));
                continue;
            }
            let could_capture = std::mem::replace(&mut member.may_capture, may_capture);
            let may_control = may(Action::Control);
            let may_chat = may(Action::Chat);
            member.may_draw = may(Action::Draw);
            member.mark = self.mark(member);
            // Recordings have no watermark.
            let may_watch = may(Action::WatchRecordings) && member.mark.is_none();
            let recordings = (may(Action::Record), may_watch);
            let before = (member.may_record, member.may_watch_recordings);
            (member.may_record, member.may_watch_recordings) = recordings;
            member.may_ask = may_control && may_chat && may(Action::AskAgent);
            member.denied.clear();
            has_changed |= std::mem::replace(&mut member.may_control, may_control) != may_control;
            let could_chat = std::mem::replace(&mut member.may_chat, may_chat);
            let may_use_board = may(Action::Whiteboard);
            let could_use_board = std::mem::replace(&mut member.may_use_board, may_use_board);
            let may_send = may(Action::FileUpload);
            let may_get = may(Action::FileDownload);
            let may_use_files = MayUseFiles {
                send: may_send,
                get: may_get,
                make_folders: may_send,
                pause: may_send || may_get,
                // The buttons for it wait until their design is approved.
                videos: false,
            };
            let could_use_files = std::mem::replace(&mut member.may_use_files, may_use_files);
            let may_listen = may(Action::Listen);
            let could_listen = std::mem::replace(&mut member.may_listen, may_listen);
            let may_speak = may(Action::Speak);
            let could_speak = std::mem::replace(&mut member.may_speak, may_speak);
            let may_film = may(Action::Film);
            let could_film = std::mem::replace(&mut member.may_film, may_film);
            let may_join = may(Action::JoinCall);
            let may_call = MayCall {
                joins: may_join,
                shows_camera: may_join && may(Action::ShowCamera),
            };
            let changes_call = member.calling.set_may(may_call);
            member.channels.set_may_use(may(Action::UseChannel));
            let may_connect = may(Action::ConnectDevice);
            let could_connect = member.devices.may_connect;
            if could_connect != may_connect {
                member.devices.set_may_connect(may_connect);
                devices.changed.send_replace(());
            }
            let may_identify = may(Action::Identify);
            if member.cards.may_offer != may_identify {
                member.keys.set_may_offer(may_identify);
                keys.changed.send_replace(());
                member.cards.set_may_offer(may_identify);
                viewer.tell(&ToClient::WantKeys(may_identify));
                if cards.are_wanted() {
                    viewer.tell(&ToClient::WantCards(may_identify));
                    cards.changed.send_replace(());
                }
            }
            if before != recordings {
                viewer.tell(&ToClient::Recording(tapes.told(viewer)));
            }
            if could_connect != may_connect {
                viewer.tell(&ToClient::MayConnect(may_connect));
            }
            if changes_call {
                viewer.tell(&ToClient::MayCall(may_call));
                if !callers.is_empty() {
                    viewer.tell(&ToClient::Callers(callers.clone()));
                }
            }
            if could_chat != may_chat {
                viewer.tell(&ToClient::MayChat(may_chat));
            }
            if could_use_board != may_use_board {
                viewer.tell(&ToClient::MayUseBoard(may_use_board));
                if may_use_board {
                    viewer.tell(&ToClient::Board(board.all()));
                }
            }
            if could_listen != may_listen {
                viewer.tell(&ToClient::MayListen(may_listen));
            }
            if could_speak != may_speak {
                let app = if may_speak { recorder.as_str() } else { "" };
                viewer.tell(&ToClient::WantMicrophone(app));
            }
            if could_film != may_film {
                let wanted = if may_film {
                    camera.wanted()
                } else {
                    WantedCamera::default()
                };
                viewer.tell(&ToClient::WantCamera(wanted));
            }
            if could_use_files != may_use_files {
                viewer.tell(&ToClient::Files(FilesTold::MayUse(may_use_files)));
            }
            if could_capture != may_capture {
                viewer.tell(&ToClient::BlockCapture(!may_capture));
            }
        }
        for (id, reason) in sent_away {
            let Some(place) = list.viewers.iter().position(|viewer| viewer.id == id) else {
                continue;
            };
            let viewer = list.viewers.remove(place);
            has_changed = true;
            let about = with(viewer.member.about(), json!({ "by": "policies" }));
            self.audit.write("removed", about);
            viewer.tell(&ToClient::Ended(reason));
        }
        if has_changed {
            list.announce();
        }
        list.tell_callers();
        has_changed
    }

    pub fn is_owner(&self, id: u64) -> bool {
        let list = self.list();
        let viewer = list.find(id);
        viewer.is_some_and(|viewer| viewer.member.who.access == Access::Owner)
    }

    pub fn may_control(&self, id: u64) -> bool {
        let list = self.list();
        list.find(id).is_some_and(|viewer| {
            viewer.member.may_control && viewer.member.who.access >= Access::Control
        })
    }

    /// Whether an owner uses this from another computer.
    pub fn has_owner_elsewhere(&self) -> bool {
        let list = self.list();
        let mut members = list.viewers.iter().map(|viewer| &viewer.member);
        members.any(|member| {
            let origin = member.client.origin;
            member.who.access == Access::Owner && origin.is_some_and(|origin| !origin.is_here)
        })
    }

    /// Changes what someone may do. Nobody becomes an owner like this, or stops being one.
    /// Returns their token, if this did something and they have one.
    pub fn set_access(&self, id: u64, access: Access) -> Option<Secret> {
        let mut list = self.list();
        let found = &list.find(id)?.member;
        let had = found.who.access;
        let (token, same) = (found.token, Same::from(found));
        if access == had && found.asks {
            // That is a no.
            list.stop_asking(id, &same);
            list.announce();
        }
        if access == had || access == Access::Owner || had == Access::Owner {
            return None;
        }
        list.stop_asking(id, &same);
        for viewer in list.viewers.iter_mut().filter(|v| v.is_same(id, &same)) {
            viewer.member.who.access = access;
            self.audit.write("access changed", viewer.member.about());
        }
        drop(list);
        self.apply_policies();
        self.list().announce();
        token
    }

    pub fn who(&self, id: u64) -> Option<Grant> {
        Some(self.list().find(id)?.member.who.clone())
    }

    /// Asks again what each may do whom Fae knows, after its settings have changed.
    pub fn reconsider(&self, decide: impl Fn(&Proven) -> Result<Grant, String>) {
        let mut list = self.list();
        let mut has_changed = false;
        let mut sent_away = Vec::new();
        for viewer in &mut list.viewers {
            let who = &mut viewer.member.who;
            let Some(known) = &who.known else { continue };
            match decide(&known.proven) {
                // The owner may have given one of the guests more.
                Ok(_) if !who.is_identified() => {}
                Ok(now) if now == *who => {}
                Ok(now) => {
                    *who = now;
                    has_changed = true;
                    self.audit.write("access changed", viewer.member.about());
                }
                Err(reason) => sent_away.push((viewer.id, reason)),
            }
        }
        for (id, reason) in sent_away {
            let gone = list.viewers.extract_if(.., |viewer| viewer.id == id);
            for viewer in gone {
                let about = with(viewer.member.about(), json!({ "by": "settings" }));
                self.audit.write("removed", about);
                viewer.tell(&ToClient::Ended(&reason));
            }
            has_changed = true;
        }
        drop(list);
        if has_changed {
            self.apply_policies();
            self.list().announce();
        }
    }

    /// Shows the owner that someone who may only watch asks for control.
    pub fn ask_for_control(&self, id: u64) {
        let mut list = self.list();
        let Some(viewer) = list.find_mut(id) else {
            return;
        };
        let member = &mut viewer.member;
        if member.who.access != Access::Watching || member.asks {
            return;
        }
        // Whether it would help.
        let who = Grant {
            access: Access::Control,
            ..member.who.clone()
        };
        let verdict = self
            .policies
            .decide(&Subject::new(&who, member.client), Action::Control);
        if !verdict.is_allowed {
            self.note_denied(viewer, Action::Control, &verdict.because);
            let reason = "You don't have permission to control this desktop";
            viewer.tell(&ToClient::Blocked(reason));
            return;
        }
        member.asks = true;
        self.audit.write("asked for control", member.about());
        list.announce();
    }

    /// Ends someone's connections, and tells them why. Returns their token, if they have one.
    pub fn remove(&self, id: u64) -> Option<Secret> {
        let mut list = self.list();
        if list.remove_agent(id) {
            return None;
        }
        let member = &list.find(id)?.member;
        let (token, same) = (member.token, Same::from(member));
        let removed = list
            .viewers
            .extract_if(.., |viewer| viewer.is_same(id, &same));
        for viewer in removed {
            let about = with(viewer.member.about(), json!({ "by": "owner" }));
            self.audit.write("removed", about);
            let reason = "The owner disconnected you from this desktop";
            viewer.tell(&ToClient::Ended(reason));
        }
        list.announce();
        token
    }

    /// Notes who typed last, and returns whether that is someone else than before.
    pub fn types(&self, id: u64) -> bool {
        let mut list = self.list();
        if let Some(viewer) = list.find_mut(id) {
            viewer.member.used = Some(Instant::now());
        }
        std::mem::replace(&mut list.typist, id) != id
    }

    /// Says something to this person alone.
    pub fn tell(&self, id: u64, message: &ToClient) {
        if let Some(viewer) = self.list().find(id) {
            viewer.tell(message);
        }
    }

    /// The owner gets a code for another device.
    pub fn passes_on(&self, id: u64, code: &Code) {
        if !code.link.is_empty() {
            self.audit.write("code made", json!({}));
        }
        self.tell(id, &ToClient::Code(code.clone()));
    }

    /// Whether nobody else has typed since this person did, if anyone ever has.
    pub fn is_typist(&self, id: u64) -> bool {
        [0, id].contains(&self.list().typist)
    }

    /// Writes down that someone without control tried to use the desktop, and why they may not.
    pub fn deny_control(&self, id: u64) {
        if let Some(viewer) = self.list().find_mut(id) {
            self.deny_action(viewer, Action::Control);
        }
    }

    /// The same for any action. Returns whether it is the first time.
    pub(super) fn deny_action(&self, viewer: &mut Viewer, action: Action) -> bool {
        let is_first = !viewer.member.denied.contains(&action);
        if is_first {
            let subject = Subject::new(&viewer.member.who, viewer.member.client);
            let verdict = self.policies.decide(&subject, action);
            self.note_denied(viewer, action, &verdict.because);
        }
        is_first
    }

    /// Writes down that someone tried what they may not do, and why.
    pub fn deny(&self, id: u64, action: Action, why: &[String]) {
        if let Some(viewer) = self.list().find_mut(id) {
            self.note_denied(viewer, action, why);
        }
    }

    /// Writes down what someone has done.
    pub(super) fn note(&self, viewer: &Viewer, event: &str, more: Value) {
        self.audit.write(event, with(viewer.member.about(), more));
    }

    pub(super) fn note_denied(&self, viewer: &mut Viewer, action: Action, why: &[String]) {
        if viewer.member.denied.insert(action) {
            self.audit
                .write("denied", with(viewer.member.about(), denied(action, why)));
        }
    }

    pub fn listen(&self, id: u64, wants: bool) {
        if let Some(viewer) = self.list().find_mut(id) {
            viewer.member.listens = wants;
        }
    }

    pub fn has_listeners(&self) -> bool {
        let list = self.list();
        list.tapes.are_on() || list.viewers.iter().any(Viewer::hears)
    }

    /// Lets everyone who listens hear the next 10 ms of the desktop. Recordings can have others.
    pub fn play(&self, number: u64, packet: &[u8], is_taped: bool) {
        let sound = Arc::from(ToClient::Sound { number, packet }.to_bytes());
        let mut list = self.list();
        if is_taped {
            list.tape(&sound);
        }
        for viewer in list.viewers.iter().filter(|viewer| viewer.hears()) {
            // Nobody needs old sound, and it must not take the place of anything else.
            if viewer.messages.max_capacity() - viewer.messages.capacity() < SOUNDS_WAITING {
                let _ = viewer.messages.try_send(Arc::clone(&sound));
            }
        }
    }

    /// An app records now. Without a name, none does any more.
    pub fn want_microphone(&self, app: &str) {
        let mut list = self.list();
        app.clone_into(&mut list.recorder);
        list.voices.clear();
        for viewer in &mut list.viewers {
            viewer.member.has_spoken = false;
            if viewer.member.may_speak {
                viewer.tell(&ToClient::WantMicrophone(app));
            }
        }
    }

    /// Keeps what someone's microphone hears for the app that records.
    pub fn speak(&self, id: u64, number: u64, packet: &[u8]) {
        let mut list = self.list();
        let List {
            viewers,
            voices,
            recorder,
            ..
        } = &mut *list;
        // The app can have stopped just before.
        if recorder.is_empty() || voices.len() >= VOICES_WAITING || packet.len() > LARGEST_VOICE {
            return;
        }
        let viewer = viewers.iter_mut().find(|viewer| viewer.id == id);
        let Some(viewer) = viewer.filter(|viewer| viewer.member.may_speak) else {
            return;
        };
        if !std::mem::replace(&mut viewer.member.has_spoken, true) {
            self.note(viewer, "used the microphone", json!({ "app": recorder }));
        }
        voices.push(Voice {
            person: id,
            number,
            packet: packet.to_vec(),
        });
    }

    /// What the microphones have heard since the last time.
    pub fn take_voices(&self) -> Vec<Voice> {
        std::mem::take(&mut self.list().voices)
    }

    pub fn whose(&self, id: u64) -> Option<Whose> {
        let list = self.list();
        let member = &list.find(id)?.member;
        Some(Whose {
            id,
            is_owner: member.who.access == Access::Owner,
            same: Same::from(member),
        })
    }

    /// Whether someone may copy this file.
    pub fn may_copy_file(&self, id: u64, action: Action, path: &str, bytes: u64) -> bool {
        let mut list = self.list();
        let Some(viewer) = list.find_mut(id) else {
            return false;
        };
        let member = &viewer.member;
        let subject = Subject::new(&member.who, member.client);
        let verdict = (self.policies).decide_about(&subject, action, bytes, What::File(path));
        if !verdict.is_allowed {
            self.note_denied(viewer, action, &verdict.because);
        }
        verdict.is_allowed
    }

    pub fn note_file(&self, id: u64, action: Action, path: &str, bytes: u64) {
        if let Some(viewer) = self.list().find(id) {
            let what = json!({
                "action": action.name(), "type": "file", "path": path, "bytes": bytes,
            });
            self.note(viewer, "copied", what);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::nobody_with;
    use super::*;
    use crate::desktop::policies::Policies;
    use tokio::sync::mpsc;

    #[test]
    fn an_owner_decides_about_others_but_not_about_owners() {
        let viewers = nobody_with(Policies::standard());
        let guest = Grant::guest("Zo\u{eb}", Access::Watching).unwrap();
        let token = Some([1; 16]);
        let (owner, _to_owner) = viewers.join(Grant::owner(), Client::default(), Some([2; 16]));
        let (one, _to_one) = viewers.join(guest.clone(), Client::default(), token);
        let (same, _to_same) = viewers.join(guest.clone(), Client::default(), token);
        let (other, _to_other) = viewers.join(guest, Client::default(), None);
        let access = || {
            let list = viewers.list();
            [&owner, &one, &same, &other].map(|who| Some(list.find(who.id)?.member.access()))
        };
        let [all, control, watching] = [Access::Owner, Access::Control, Access::Watching].map(Some);
        assert_eq!(access(), [all, watching, watching, watching]);
        assert_eq!(viewers.set_access(one.id, Access::Control), token);
        assert_eq!(access(), [all, control, control, watching]);
        assert_eq!(viewers.set_access(one.id, Access::Owner), None);
        assert_eq!(viewers.set_access(owner.id, Access::Watching), None);
        assert_eq!(access(), [all, control, control, watching]);
        // Asking changes nothing until the owner answers.
        let asks = || viewers.list().find(other.id).unwrap().member.asks;
        for answer in [Access::Watching, Access::Control] {
            viewers.ask_for_control(other.id);
            assert!(asks() && !viewers.may_control(other.id));
            viewers.set_access(other.id, answer);
            assert!(!asks());
            assert_eq!(viewers.may_control(other.id), answer == Access::Control);
        }
        viewers.set_access(other.id, Access::Watching);
        assert_eq!(viewers.remove(same.id), token);
        assert_eq!(access(), [all, None, None, watching]);
        assert!(viewers.list().has_owner());
        drop(owner);
        assert!(!viewers.list().has_owner());
    }

    #[test]
    fn nobody_watches_without_the_others_knowing() {
        let viewers = nobody_with(Policies::standard());
        let (owner, mut to_owner) = viewers.join(Grant::owner(), Client::default(), None);
        while to_owner.try_recv().is_ok() {}
        let guest = Grant::guest("Ana", Access::Watching).unwrap();
        let (_ana, _to_ana) = viewers.join(guest, Client::default(), None);
        assert_eq!(*to_owner.try_recv().unwrap(), *{
            let list = viewers.list();
            ToClient::People(list.people(Some(owner.id))).to_bytes()
        });
    }

    #[tokio::test]
    async fn only_clients_that_block_capturing_stay_if_a_policy_wants_that() {
        let name = format!("fae-capture-{}.cedar", std::process::id());
        let file = std::env::temp_dir().join(name);
        let everything = "permit (principal, action, resource);";
        std::fs::write(&file, everything).unwrap();
        let viewers = nobody_with(Policies::from_file(file.clone()).unwrap());
        let owner = Grant::owner();
        let (can, mut to_can) = viewers.join(owner.clone(), BLOCKS, None);
        let (cannot, mut to_cannot) = viewers.join(owner.clone(), Client::default(), None);
        assert_eq!(told(&mut to_can).await, ["blocks: false"]);

        let less = format!(
            r#"{everything} forbid (principal, action == Fae::Action::"captureScreen", resource);"#
        );
        std::fs::write(&file, less).unwrap();
        viewers.update_policies();
        assert_eq!(told(&mut to_can).await, ["blocks: true"]);
        assert_eq!(
            told(&mut to_cannot).await,
            ["blocks: false".into(), format!("ended: {CAPTURED}")]
        );
        assert!(viewers.list().find(can.id).is_some() && viewers.list().find(cannot.id).is_none());
        assert_eq!(
            viewers.may_join(&owner, Client::default()),
            Err(CAPTURED.into())
        );
        assert_eq!(viewers.may_join(&owner, BLOCKS), Ok(()));
        // It is the first thing that a new one hears.
        let (_new, mut to_new) = viewers.join(owner, BLOCKS, None);
        assert_eq!(
            *to_new.try_recv().unwrap(),
            *ToClient::BlockCapture(true).to_bytes()
        );

        std::fs::write(&file, everything).unwrap();
        viewers.update_policies();
        assert_eq!(told(&mut to_can).await, ["blocks: false"]);
        std::fs::remove_file(file).unwrap();
    }

    const BLOCKS: Client = Client {
        origin: None,
        is_managed: false,
        blocks_capture: true,
    };

    async fn told(messages: &mut mpsc::Receiver<Arc<[u8]>>) -> Vec<String> {
        let mut all = Vec::new();
        while let Ok(bytes) = messages.try_recv() {
            let message = fae_protocol::receive(&mut &*bytes).await.unwrap().unwrap();
            match message.to_client() {
                Ok(Some(ToClient::BlockCapture(is_on))) => all.push(format!("blocks: {is_on}")),
                Ok(Some(ToClient::Ended(reason))) => all.push(format!("ended: {reason}")),
                _ => {}
            }
        }
        all
    }

    #[test]
    fn new_policies_count_for_those_who_are_connected() {
        let name = format!("fae-people-{}.cedar", std::process::id());
        let file = std::env::temp_dir().join(name);
        let everything = "permit (principal, action, resource);";
        std::fs::write(&file, everything).unwrap();
        let viewers = nobody_with(Policies::from_file(file.clone()).unwrap());
        let guest = |name| Grant::guest(name, Access::Control).unwrap();
        let (owner, _to_owner) = viewers.join(Grant::owner(), Client::default(), None);
        let (ana, mut to_ana) = viewers.join(guest("Ana"), Client::default(), None);
        let (bo, _to_bo) = viewers.join(guest("Bo"), Client::default(), None);
        assert!(viewers.may_control(ana.id) && viewers.may_paste(ana.id, Kind::Text, 5));

        let less = r#"permit (principal, action, resource);
            forbid (principal is Fae::Guest, action, resource)
            unless { action in [Fae::Action::"join", Fae::Action::"captureScreen"] };
            forbid (principal == Fae::Guest::"Bo", action, resource);"#;
        std::fs::write(&file, less).unwrap();
        viewers.update_policies();
        assert!(viewers.may_control(owner.id) && viewers.may_paste(owner.id, Kind::Text, 5));
        assert!(!viewers.may_control(ana.id) && !viewers.may_paste(ana.id, Kind::Text, 5));
        assert!(viewers.list().find(ana.id).is_some() && viewers.list().find(bo.id).is_none());
        assert!(viewers.may_join(&guest("Ana"), Client::default()).is_ok());
        assert!(viewers.may_join(&guest("Bo"), Client::default()).is_err());
        while to_ana.try_recv().is_ok() {}

        // It comes back too.
        std::fs::write(&file, everything).unwrap();
        viewers.update_policies();
        assert!(viewers.may_control(ana.id));
        assert!(to_ana.try_recv().is_ok());
        std::fs::remove_file(file).unwrap();
    }
}
