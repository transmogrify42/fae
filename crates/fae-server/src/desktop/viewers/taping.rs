//! Recordings of the desktop. They get what everyone gets, but nobody waits for them.

use super::people::with;
use super::{Group, List, Viewer, Viewers};
use crate::desktop::noting::Still;
use crate::desktop::policies::Action;
use crate::desktop::recordings::{About, DAY, Kept, Recorder, Recording, Screen, Store};
use fae_protocol::{Access, Person, ToClient};
use serde_json::json;
use std::fs::File;
use std::ops::Range;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How far apart the whole pictures are from which someone can start to watch.
const PIECE: Duration = Duration::from_secs(10);

/// The pictures come for the recordings alone if nobody who watches has taken one for this long.
const STUCK: Duration = Duration::from_secs(1);

/// The most that the video takes then, in kilobits per second.
const ALONE: u32 = 8_000;

/// What the desktop remembers has a new recording each day, so that opening one stays quick. It
/// waits for a moment in which nobody does anything, but not longer than another day.
const LONGEST: Duration = DAY.saturating_mul(2);

/// How often recordings that have expired go away.
const CLEAN: Duration = Duration::from_secs(60 * 60);

/// How long to keep a video. Nothing in it is encrypted, so not for long.
const VIDEO: Duration = Duration::from_secs(10 * 60);

/// Nobody who is connected has this number, so recordings get what everyone shows.
pub(super) const NOBODY: u64 = u64::MAX;

/// The recordings that go on.
#[derive(Default)]
pub(super) struct Tapes {
    /// None if there can't be any.
    store: Option<Store>,
    title: String,
    /// Different each time that a desktop starts.
    session: String,
    running: Vec<Tape>,
    /// Where pictures go that are read. None if nobody reads them.
    stills: Option<SyncSender<Still>>,
    /// When those that have expired went away.
    cleaned: Option<Instant>,
    /// The last one that was made. Others go on with theirs.
    video: Option<Video>,
}

/// A part of a recording as a video. It is gone when nobody has it open.
struct Video {
    recording: String,
    part: Range<u32>,
    file: Arc<Mutex<File>>,
    since: Instant,
}

struct Tape {
    recorder: Recorder,
    /// Who started it.
    by: String,
    started: SystemTime,
    since: Instant,
    /// It is what the desktop remembers of its past, and this is how much.
    remembers: Option<Duration>,
    /// It has missed something, so the next picture must be whole.
    needs_whole: bool,
    /// When its last piece started.
    piece: Instant,
    /// When its last picture came.
    picture: Instant,
}

impl Tape {
    fn is_memory(&self) -> bool {
        self.remembers.is_some()
    }
}

impl Tapes {
    pub fn are_on(&self) -> bool {
        !self.running.is_empty()
    }

    /// Whether they can't go on without a whole picture.
    pub fn need_whole(&self) -> bool {
        self.running.iter().any(|tape| tape.needs_whole)
    }

    /// Whether the next picture should be whole if there is one anyway.
    pub fn like_whole(&self) -> bool {
        let mut tapes = self.running.iter();
        tapes.any(|tape| tape.needs_whole || tape.piece.elapsed() >= PIECE)
    }

    fn position(&self, is_memory: bool) -> Option<usize> {
        let mut tapes = self.running.iter();
        tapes.position(|tape| tape.is_memory() == is_memory)
    }

    /// Starts one, and returns its number.
    fn start(&mut self, by: String, remembers: Option<Duration>) -> Result<String, String> {
        let started = SystemTime::now();
        let about = About {
            title: self.title.clone(),
            owner: crate::desktop::account().name.clone(),
            by: by.clone(),
            session: self.session.clone(),
            started,
            length: None,
            remembers,
        };
        let recorder = self.store.as_ref().ok_or(NO_STORE)?.record(about)?;
        let id = recorder.id.clone();
        let now = Instant::now();
        self.running.push(Tape {
            recorder,
            by,
            started,
            since: now,
            remembers,
            needs_whole: true,
            piece: now,
            picture: now,
        });
        Ok(id)
    }

    pub fn told(&self, viewer: &Viewer) -> fae_protocol::Recording<'_> {
        let tape = self.position(false).map(|place| &self.running[place]);
        let memory = self.position(true).map(|place| &self.running[place]);
        let since = tape.and_then(|tape| tape.started.duration_since(UNIX_EPOCH).ok());
        let most = self.store.as_ref().map(|store| store.remembers_at_most);
        fae_protocol::Recording {
            by: tape.map_or("", |tape| &tape.by).into(),
            started: since.unwrap_or_default().as_secs(),
            remembers: memory
                .and_then(|tape| tape.remembers)
                .map_or(0, whole_minutes),
            may_record: viewer.member.may_record && self.store.is_some(),
            may_watch: viewer.member.may_watch_recordings && self.store.is_some(),
            most_remembered: most.map_or(0, whole_minutes),
        }
    }
}

fn whole_minutes(time: Duration) -> u32 {
    u32::try_from(time.as_secs() / 60).unwrap_or(u32::MAX)
}

impl List {
    /// Whether a recording goes on that someone has started.
    pub(super) fn is_recorded(&self) -> bool {
        self.tapes.position(false).is_some()
    }

    /// The most that the video for the recordings alone may take. None while they get what
    /// people get.
    pub(super) fn rate_for_tapes(&self) -> Option<u32> {
        let has_people = self
            .viewers
            .iter()
            .any(|viewer| viewer.group == Group::Main);
        let mut tapes = self.tapes.running.iter();
        let are_alone =
            self.tapes.are_on() && (!has_people || tapes.all(|t| t.picture.elapsed() >= STUCK));
        are_alone.then_some(ALONE)
    }

    pub(super) fn tape_picture(&mut self, is_whole: bool, message: &Arc<[u8]>) {
        let mut has_started = Vec::new();
        for (place, tape) in self.tapes.running.iter_mut().enumerate() {
            if tape.needs_whole && !is_whole {
                continue;
            }
            let starts = is_whole && (tape.needs_whole || tape.piece.elapsed() >= PIECE);
            tape.needs_whole = tape.recorder.keep(starts, message) != Kept::Yes;
            tape.picture = Instant::now();
            if starts {
                tape.piece = tape.picture;
                has_started.push(place);
            }
        }
        if has_started.is_empty() {
            return;
        }
        // Each piece has all that someone needs who watches only that.
        let people = self.people(None).into_iter().map(|person| Person {
            picture: Vec::new().into(),
            ..person
        });
        let people = ToClient::People(people.collect()).to_bytes().into();
        let shown = self.shown().map(|shown| shown.to_bytes().into());
        let now: Vec<Arc<[u8]>> = [Some(people), self.cursor.clone(), shown]
            .into_iter()
            .flatten()
            .collect();
        for place in has_started {
            let tape = &mut self.tapes.running[place];
            let mut messages = now.iter();
            tape.needs_whole |=
                messages.any(|message| tape.recorder.keep(false, message) != Kept::Yes);
        }
    }

    /// For everything except pictures.
    pub(super) fn tape(&mut self, message: &Arc<[u8]>) {
        for tape in &mut self.tapes.running {
            tape.needs_whole |= tape.recorder.keep(false, message) != Kept::Yes;
        }
    }

    /// What the people show each other over the desktop.
    pub(super) fn tape_shown(&mut self, shown: &ToClient) {
        if self.tapes.are_on() {
            self.tape(&shown.to_bytes().into());
        }
    }

    pub(super) fn tell_recording(&self) {
        for viewer in &self.viewers {
            viewer.tell(&ToClient::Recording(self.tapes.told(viewer)));
        }
    }
}

const MAY_NOT_RECORD: &str = "You don't have permission to record this desktop";
const MAY_NOT_WATCH: &str = "You don't have permission to watch recordings of this desktop";
const MAY_NOT_DELETE: &str = "You don't have permission to delete recordings of this desktop";
const NO_STORE: &str = "Fae can't keep recordings here. The desktop's log says why";

impl Viewers {
    /// From now on, the desktop can be recorded.
    pub fn record_into(&self, store: Store, title: &str) {
        let mut session = [0; 8];
        if aws_lc_rs::rand::fill(&mut session).is_err() {
            return;
        }
        // Those that have expired go away.
        store.list();
        self.list().tapes = Tapes {
            store: Some(store),
            title: title.into(),
            session: format!("{:016x}", u64::from_le_bytes(session)),
            running: Vec::new(),
            stills: None,
            cleaned: Some(Instant::now()),
            video: None,
        };
    }

    /// While something is recorded, pictures go there to be read.
    pub fn send_stills_to(&self, reader: SyncSender<Still>) {
        self.list().tapes.stills = Some(reader);
    }

    /// Where they go now.
    pub fn stills(&self) -> Option<SyncSender<Still>> {
        let list = self.list();
        let reader = list.tapes.stills.as_ref();
        reader.filter(|_| list.tapes.are_on()).cloned()
    }

    /// Writes down what is on the screen since then.
    pub fn tell_tapes(&self, since: Instant, screen: &Arc<Screen>) {
        for tape in &self.list().tapes.running {
            // If the disk is too slow, the next note has all of it again.
            tape.recorder.note(since, screen);
        }
    }

    /// Tells the recordings how much people did since then.
    pub fn tell_tapes_busy(&self, since: Instant) {
        let seconds = since.elapsed().as_secs_f32().max(1.0);
        let percent = (self.hands().take() as f32 / seconds * 100.0).min(100.0) as u8;
        if percent > 0 {
            for tape in &self.list().tapes.running {
                tape.recorder.note_busy(since, percent);
            }
        }
        self.start_new_day(percent == 0);
    }

    fn start_new_day(&self, is_quiet: bool) {
        let mut list = self.list();
        let Some(place) = list.tapes.position(true) else {
            return;
        };
        let tape = &list.tapes.running[place];
        let age = tape.since.elapsed();
        if age < DAY || !is_quiet && age < LONGEST {
            return;
        }
        let (by, remembers) = (tape.by.clone(), tape.remembers);
        // Without a new one, the old one goes on.
        match list.tapes.start(by, remembers) {
            Ok(_) => {
                let old = list.tapes.running.remove(place);
                drop(list);
                self.finish_later(old);
            }
            Err(reason) => {
                log!("{reason}");
                // Not again right away.
                list.tapes.running[place].since += CLEAN;
            }
        }
    }

    /// Whether the recordings want the text on the screen.
    pub fn tapes_read_text(&self) -> bool {
        let list = self.list();
        let store = list.tapes.store.as_ref();
        store.is_some_and(|store| store.reads_text)
    }

    fn may_record(&self, list: &mut List, id: u64) -> bool {
        let Some(viewer) = list.find_mut(id) else {
            return false;
        };
        if !viewer.member.may_record {
            self.deny_action(viewer, Action::Record);
            viewer.tell(&ToClient::Blocked(MAY_NOT_RECORD));
        }
        viewer.member.may_record
    }

    /// Someone starts or ends the recording.
    pub fn record(&self, id: u64, starts: bool) {
        let mut list = self.list();
        if !self.may_record(&mut list, id) || starts == list.tapes.position(false).is_some() {
            return;
        }
        if starts {
            self.start_tape(&mut list, id, None);
        } else {
            self.end_tape(&mut list, id, false);
        }
    }

    /// Goes on with what the owner chose in an earlier desktop.
    pub fn remember_as_before(&self, id: u64) {
        let mut list = self.list();
        let wants = list.find(id).is_some_and(|viewer| {
            viewer.member.who.access == Access::Owner && viewer.member.may_record
        });
        if !wants || list.tapes.position(true).is_some() {
            return;
        }
        let Some(store) = &list.tapes.store else {
            return;
        };
        let remembers = store.wish().min(store.remembers_at_most);
        if !remembers.is_zero() {
            self.start_tape(&mut list, id, Some(remembers));
        }
    }

    /// Someone decides how much of its past the desktop keeps from now on. Zero stops that.
    pub fn remember(&self, id: u64, minutes: u32) {
        let mut list = self.list();
        if !self.may_record(&mut list, id) {
            return;
        }
        let most = list.tapes.store.as_ref();
        let most = most.map_or(Duration::ZERO, |store| store.remembers_at_most);
        let wanted = Duration::from_secs(60) * minutes;
        let remembers = wanted.min(most);
        // Others decide only for this desktop.
        if let Some(viewer) = list.find(id)
            && viewer.member.who.access == Access::Owner
            && let Some(store) = &list.tapes.store
            && let Err(reason) = store.set_wish(minutes)
        {
            log!("{reason}");
        }
        match list.tapes.position(true) {
            Some(_) if remembers.is_zero() => self.end_tape(&mut list, id, true),
            Some(place) => {
                let tape = &mut list.tapes.running[place];
                tape.recorder.remember(remembers);
                tape.remembers = Some(remembers);
                list.tell_recording();
            }
            None if remembers.is_zero() => {}
            None => self.start_tape(&mut list, id, Some(remembers)),
        }
    }

    fn start_tape(&self, list: &mut List, id: u64, remembers: Option<Duration>) {
        let Some(viewer) = list.find(id) else { return };
        let by = viewer.member.who.name.clone();
        let recording = match list.tapes.start(by, remembers) {
            Ok(recording) => recording,
            Err(reason) => {
                if let Some(viewer) = list.find(id) {
                    viewer.tell(&ToClient::Blocked(&reason));
                }
                return;
            }
        };
        let event = match remembers {
            Some(_) => "started to remember",
            None => "started a recording",
        };
        if let Some(viewer) = list.find(id) {
            self.note(viewer, event, json!({ "recording": recording }));
        }
        list.tell_recording();
        self.wake();
    }

    fn end_tape(&self, list: &mut List, id: u64, is_memory: bool) {
        let Some(place) = list.tapes.position(is_memory) else {
            return;
        };
        let tape = list.tapes.running.remove(place);
        if let Some(viewer) = list.find(id) {
            let event = if is_memory {
                "stopped to remember"
            } else {
                "ended a recording"
            };
            self.note(viewer, event, json!({ "recording": tape.recorder.id }));
        }
        self.finish_later(tape);
    }

    fn finish_later(&self, tape: Tape) {
        let viewers = self.clone();
        // The disk can be slow.
        std::thread::spawn(move || {
            viewers.finish(tape);
            viewers.list().tell_recording();
        });
    }

    fn finish(&self, tape: Tape) {
        if let Err(reason) = tape.recorder.end() {
            log!("{reason}");
            for viewer in &self.list().viewers {
                if viewer.member.may_record {
                    viewer.tell(&ToClient::Blocked(&reason));
                }
            }
        }
    }

    /// Ends those that can't go on, such as on a full disk.
    pub fn look_after_tapes(&self) {
        let mut list = self.list();
        let broken: Vec<_> = list
            .tapes
            .running
            .extract_if(.., |tape| tape.recorder.has_ended())
            .collect();
        let tapes = &mut list.tapes;
        (tapes.video).take_if(|video| video.since.elapsed() >= VIDEO);
        if tapes.cleaned.is_some_and(|at| at.elapsed() >= CLEAN)
            && let Some(store) = tapes.store.clone()
        {
            tapes.cleaned = Some(Instant::now());
            std::thread::spawn(move || store.list());
        }
        drop(list);
        if !broken.is_empty() {
            for tape in broken {
                self.finish(tape);
            }
            self.list().tell_recording();
        }
    }

    /// When the desktop ends.
    pub(super) fn end_tapes(&self) {
        let tapes = std::mem::take(&mut self.list().tapes.running);
        for tape in tapes {
            self.finish(tape);
        }
    }

    /// Whether anything is recorded now.
    pub fn is_taped(&self) -> bool {
        self.list().tapes.are_on()
    }

    /// The next 10 ms of a recording, if they aren't what everyone hears.
    pub fn tape_sound(&self, number: u64, packet: &[u8]) {
        let sound = ToClient::Sound { number, packet }.to_bytes().into();
        self.list().tape(&sound);
    }

    /// The recordings that someone may watch, or why they may not watch any.
    fn recordings_for(&self, id: u64) -> Result<(Store, Option<String>), &'static str> {
        let mut list = self.list();
        let viewer = list.find_mut(id).ok_or("")?;
        if !viewer.member.may_watch_recordings {
            self.deny_action(viewer, Action::WatchRecordings);
            return Err(MAY_NOT_WATCH);
        }
        let has_all = viewer.member.who.access == Access::Owner;
        let session = list.tapes.session.clone();
        let store = list.tapes.store.clone().ok_or(NO_STORE)?;
        Ok((store, (!has_all).then_some(session)))
    }

    /// Those that someone may watch, oldest first.
    pub fn recordings(&self, id: u64) -> Result<Vec<Recording>, String> {
        let (store, session) = self.recordings_for(id)?;
        let mut all = store.list();
        all.retain(|one| may_see(one, session.as_deref()));
        Ok(all)
    }

    pub fn recording(&self, id: u64, recording: &str) -> Result<Recording, String> {
        let (store, session) = self.recordings_for(id)?;
        let found = store.find(recording)?;
        if !may_see(&found, session.as_deref()) {
            return Err("This recording is gone".into());
        }
        Ok(found)
    }

    /// Whether it goes on.
    pub fn is_taping(&self, recording: &str) -> bool {
        let list = self.list();
        let mut tapes = list.tapes.running.iter();
        tapes.any(|tape| tape.recorder.id == recording)
    }

    /// The video of this part of a recording, if it is still there from before.
    pub fn video(&self, recording: &str, part: &Range<u32>) -> Option<Arc<Mutex<File>>> {
        let list = self.list();
        let video = list.tapes.video.as_ref();
        let video = video.filter(|video| video.recording == recording && video.part == *part);
        video.map(|video| Arc::clone(&video.file))
    }

    /// Whoever loses the connection doesn't have to wait until it is made again.
    pub fn keep_video(&self, recording: &str, part: Range<u32>, file: File) -> Arc<Mutex<File>> {
        let file = Arc::new(Mutex::new(file));
        self.list().tapes.video = Some(Video {
            recording: recording.into(),
            part,
            file: Arc::clone(&file),
            since: Instant::now(),
        });
        file
    }

    /// Writes down that someone has watched or deleted a recording.
    pub fn note_recording(&self, id: u64, event: &str, recording: &str) {
        let list = self.list();
        if let Some(viewer) = list.find(id) {
            let about = with(viewer.member.about(), json!({ "recording": recording }));
            self.audit.write(event, about);
        }
    }

    /// Whoever can only watch can't destroy what someone else has recorded.
    pub fn delete_recording(&self, id: u64, recording: &str) -> Result<(), String> {
        let found = self.recording(id, recording)?;
        {
            let mut list = self.list();
            let viewer = list.find_mut(id).ok_or("")?;
            if !viewer.member.may_record {
                self.deny_action(viewer, Action::Record);
                return Err(MAY_NOT_DELETE.into());
            }
        }
        if self.is_taping(&found.id) {
            return Err("End the recording before you delete it".into());
        }
        let (store, _) = self.recordings_for(id)?;
        store.delete(&found.id)?;
        self.note_recording(id, "deleted a recording", recording);
        Ok(())
    }
}

fn may_see(recording: &Recording, session: Option<&str>) -> bool {
    session.is_none_or(|session| recording.about.session == session)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{join, nobody};
    use super::*;
    use crate::desktop::client::Client;
    use crate::desktop::keys::Grant;
    use crate::desktop::recordings::tests::store;
    use fae_protocol::{Format, Picture, Received};
    use tokio::sync::mpsc;

    type Messages = mpsc::Receiver<Arc<[u8]>>;

    fn show(viewers: &Viewers, number: u64, whole: bool) {
        let next = viewers.choose(Group::Main, None).unwrap();
        assert!(whole || !next.whole);
        let picture = Picture {
            number,
            whole,
            width: 640,
            height: 480,
            format: Format::H264,
            data: &[1, 2, 3],
            color: &[],
            coarse: &[],
            strips: Vec::new(),
            exact: &[],
        };
        viewers.send_picture(Group::Main, None, &picture);
    }

    /// What they heard last about the recording.
    fn heard(messages: &mut Messages) -> Option<(String, bool)> {
        let mut last = None;
        while let Ok(message) = messages.try_recv() {
            let received = Received::read(&message).unwrap();
            if let Ok(Some(ToClient::Recording(now))) = received.to_client() {
                last = Some((now.by.into_owned(), now.may_record));
            }
        }
        last
    }

    fn guest(access: Access) -> Grant {
        Grant {
            known: None,
            name: "Ben".into(),
            access,
        }
    }

    #[test]
    fn only_who_may_records_and_everyone_knows() {
        let viewers = nobody();
        let (owner, mut to_owner) = join(&viewers);
        let (watching, mut to_guest) =
            viewers.join(guest(Access::Control), Client::default(), None);
        viewers.record_into(store("knows"), ":5");
        heard(&mut to_guest);
        viewers.record(watching.id, true);
        viewers.remember(watching.id, 60);
        assert_eq!(heard(&mut to_guest), None);
        assert!(viewers.list().rate_for_tapes().is_none());
        assert!(viewers.recordings(watching.id).is_err());
        assert!(viewers.recordings(owner.id).unwrap().is_empty());

        viewers.record(owner.id, true);
        let name = Grant::owner().name;
        assert_eq!(heard(&mut to_guest), Some((name.clone(), false)));
        assert_eq!(heard(&mut to_owner), Some((name.clone(), true)));
        let (_late, mut to_late) = viewers.join(guest(Access::Watching), Client::default(), None);
        assert_eq!(heard(&mut to_late), Some((name, false)));

        let recording = viewers.recordings(owner.id).unwrap()[0].id.clone();
        assert!(viewers.is_taping(&recording));
        assert!(viewers.delete_recording(owner.id, &recording).is_err());
        viewers.end_tapes();
        let mut list = viewers.list();
        list.find_mut(watching.id)
            .unwrap()
            .member
            .may_watch_recordings = true;
        drop(list);
        assert_eq!(viewers.recordings(watching.id).unwrap().len(), 1);
        assert!(viewers.delete_recording(watching.id, &recording).is_err());
        viewers.delete_recording(owner.id, &recording).unwrap();
        assert!(viewers.recordings(owner.id).unwrap().is_empty());
    }

    #[test]
    fn what_the_desktop_remembers_goes_on_in_a_new_recording_each_day() {
        let viewers = nobody();
        let store = store("days");
        viewers.record_into(store.clone(), ":5");
        let (owner, _to_owner) = join(&viewers);
        viewers.remember_as_before(owner.id);
        assert!(!viewers.is_taped());
        viewers.remember(owner.id, 60);
        assert!(!viewers.list().is_recorded());
        let first = viewers.list().tapes.running[0].recorder.id.clone();
        viewers.start_new_day(true);
        assert!(viewers.is_taping(&first));

        let Some(yesterday) = Instant::now().checked_sub(DAY) else {
            return;
        };
        viewers.list().tapes.running[0].since = yesterday;
        viewers.start_new_day(false);
        assert!(viewers.is_taping(&first));
        viewers.start_new_day(true);
        assert!(!viewers.is_taping(&first) && viewers.is_taped());
        viewers.end_tapes();
        assert_eq!(viewers.recordings(owner.id).unwrap().len(), 2);

        // The next desktop does the same, until the owner no longer wants that.
        let next = nobody();
        next.record_into(store, ":6");
        let (owner, _to_owner) = join(&next);
        next.remember_as_before(owner.id);
        assert!(next.is_taped());
        next.remember(owner.id, 0);
        next.remember_as_before(owner.id);
        assert!(!next.is_taped());
    }

    /// How loud each packet is, in what someone got or a recording has.
    fn loudness(messages: impl Iterator<Item = Received>) -> Vec<f32> {
        let mut decoder = fae_sound::Decoder::new().unwrap();
        messages
            .filter_map(|message| match message.to_client() {
                Ok(Some(ToClient::Sound { packet, .. })) => {
                    let sound = decoder.decode(packet).unwrap();
                    let samples = sound.as_flattened().iter();
                    Some(samples.fold(0.0, |most: f32, one| most.max(one.abs())))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_recording_has_what_people_say() {
        let viewers = nobody();
        viewers.record_into(store("voices"), ":5");
        let (owner, mut to_owner) = join(&viewers);
        viewers.listen(owner.id, true);
        viewers.record(owner.id, true);
        assert_eq!(viewers.whole_needed(Group::Main), Some(true));
        show(&viewers, 1, true);
        let mut packets = crate::desktop::packets::Packets::new(viewers.clone()).unwrap();
        let tone = |loud: f32| std::array::from_fn(|i| [(i as f32 * 0.1).sin() * loud; 2]);
        for _ in 0..10 {
            packets.send(&tone(0.1), Some(&tone(0.5)));
        }
        viewers.end_tapes();

        let heard = std::iter::from_fn(|| to_owner.try_recv().ok());
        let live = loudness(heard.map(|message| Received::read(&message).unwrap()));
        let recordings = viewers.recordings(owner.id).unwrap();
        let piece = recordings[0].read(0).unwrap();
        let taped = loudness(messages(&piece).into_iter());
        assert_eq!((live.len(), taped.len()), (10, 10));
        assert!((0.05..0.2).contains(&live[9]), "{live:?}");
        assert!((0.5..0.7).contains(&taped[9]), "{taped:?}");
    }

    fn messages(mut piece: &[u8]) -> Vec<Received> {
        let mut all = Vec::new();
        while let Some((head, after)) = piece.split_first_chunk::<8>() {
            let length = u32::from_le_bytes(head[4..].try_into().unwrap()) as usize;
            all.push(Received::read(&after[..length]).unwrap());
            piece = &after[length..];
        }
        all
    }

    #[test]
    fn a_recording_goes_on_alone_and_holds_up_nobody() {
        let viewers = nobody();
        viewers.record_into(store("alone"), ":5");
        let (owner, _to_owner) = join(&viewers);
        {
            // It is known to be slow, because 60 KB took half a second.
            let mut list = viewers.list();
            let rate = &mut list.find_mut(owner.id).unwrap().rate;
            let now = Instant::now();
            rate.show(2_000, 40, now.checked_sub(Duration::from_secs(1)).unwrap());
            rate.show(60_000, 520, now);
        }
        show(&viewers, 1, true);
        viewers.record(owner.id, true);
        viewers.arrived(owner.id, 1, None, Duration::ZERO);
        assert_eq!(viewers.whole_needed(Group::Main), Some(true));
        show(&viewers, 2, true);
        // The pictures wait for whoever watches, as without a recording. On a busy computer, the first
        // one took a while, and the second may take twice as long.
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(viewers.whole_needed(Group::Main), None);
        viewers.arrived(owner.id, 2, None, Duration::ZERO);
        assert_eq!(viewers.whole_needed(Group::Main), Some(false));
        show(&viewers, 3, false);

        let id = owner.id;
        drop(owner);
        assert_eq!(viewers.whole_needed(Group::Main), Some(false));
        assert_eq!(
            viewers
                .choose(Group::Main, None)
                .unwrap()
                .kilobits_per_second,
            ALONE
        );
        show(&viewers, 4, false);
        assert!(viewers.recordings(id).is_err());
        viewers.end_tapes();
        assert_eq!(viewers.whole_needed(Group::Main), None);

        let (owner, _to_owner) = join(&viewers);
        let recordings = viewers.recordings(owner.id).unwrap();
        let mut pictures = Vec::new();
        for message in messages(&recordings[0].read(0).unwrap()) {
            if let Ok(Some(ToClient::Picture(picture))) = message.to_client() {
                pictures.push((picture.number, picture.whole));
            }
        }
        assert_eq!(pictures, [(2, true), (3, false), (4, false)]);
    }
}
