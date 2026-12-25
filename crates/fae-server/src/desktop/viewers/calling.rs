//! The call between the people in a desktop. Everyone gets the voices of the others as one sound,
//! which costs the same however many there are.

use super::{List, Viewer, Viewers, Voice};
use crate::desktop::packets::Track;
use crate::desktop::policies::Action;
use crate::desktop::voices::{Frame, Voices, mix};
use fae_protocol::{Caller, Filmed, InCall, MayCall, ToClient};
use fae_sound::{Encoder, FRAME, RATE};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_micros(FRAME as u64 * 1_000_000 / RATE as u64);

/// If the computer was too busy for longer than this, the call goes on from now.
const LATE: Duration = Duration::from_millis(100);

/// How much of what a microphone hears may wait to be mixed. Nobody takes the others' places.
const VOICES_WAITING: usize = 64;

/// A packet of ours is much smaller.
const LARGEST_VOICE: usize = 1500;

/// Someone counts as talking from this loudness on, which is about -45 dB, and for a while after, so
/// that the mark for it doesn't flicker between words.
const AUDIBLE: f32 = 0.0056;
const HANGS_ON: Duration = Duration::from_millis(400);

/// Neither sound nor cameras are sent while this many messages wait for a connection. The desktop is
/// more important.
const WAITING: usize = 32;

/// A connection needs more than this for cameras, in kilobits per second.
const LEAST_FOR_FACES: u32 = 1500;

/// What someone's camera may send in a second. Ours sends much less.
const MOST_FACE: usize = 400_000;

/// Whole pictures are large, so they are asked for at most this often.
const WHOLE_PAUSE: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct Call {
    voices: Vec<Voice>,
    /// Something mixes them.
    is_on: bool,
    /// What everyone was told last.
    told: Vec<Caller>,
}

/// Someone's part in it.
#[derive(Default)]
pub(super) struct Calling {
    pub may: MayCall,
    now: InCall,
    talked: Option<Instant>,
    /// Those whose next picture must be whole, because this person has missed one.
    missed: HashSet<u64>,
    /// When their camera was last asked for a whole one.
    asked: Option<Instant>,
    /// What their camera has sent since then.
    filmed: Option<(Instant, usize)>,
}

impl Calling {
    /// Returns whether something has changed.
    pub fn set_may(&mut self, may: MayCall) -> bool {
        self.now.is_in &= may.joins;
        self.now.has_camera &= may.joins && may.shows_camera;
        std::mem::replace(&mut self.may, may) != may
    }

    fn is_talking(&self) -> bool {
        let talks = |talked: Instant| talked.elapsed() < HANGS_ON;
        !self.now.is_muted && self.talked.is_some_and(talks)
    }

    /// Whether their camera may send this much more.
    fn has_room(&mut self, bytes: usize) -> bool {
        let now = Instant::now();
        let (since, sum) = self.filmed.get_or_insert((now, 0));
        if now.duration_since(*since) > Duration::from_secs(1) {
            (*since, *sum) = (now, 0);
        }
        *sum += bytes;
        *sum <= MOST_FACE
    }
}

impl Viewer {
    fn is_in_call(&self) -> bool {
        self.member.calling.now.is_in
    }

    fn has_room_in_call(&self) -> bool {
        self.messages.max_capacity() - self.messages.capacity() < WAITING
    }

    fn want_face(&mut self) {
        let asked = &mut self.member.calling.asked;
        if asked.is_none_or(|asked| asked.elapsed() >= WHOLE_PAUSE) {
            *asked = Some(Instant::now());
            self.tell(&ToClient::WantFace);
        }
    }
}

impl List {
    pub(super) fn callers(&self) -> Vec<Caller> {
        let viewers = self.viewers.iter().filter(|viewer| viewer.is_in_call());
        let caller = |viewer: &Viewer| Caller {
            person: viewer.id,
            is_muted: viewer.member.calling.now.is_muted,
            has_camera: viewer.member.calling.now.has_camera,
            is_talking: viewer.member.calling.is_talking(),
        };
        viewers.map(caller).collect()
    }

    /// Tells everyone who is in the call, if that has changed.
    pub(super) fn tell_callers(&mut self) {
        let callers = self.callers();
        if callers != self.call.told {
            for viewer in &self.viewers {
                viewer.tell(&ToClient::Callers(callers.clone()));
            }
            self.call.told = callers;
        }
    }
}

impl Viewers {
    /// Someone joins the call, changes something about it, or leaves it.
    pub fn call(&self, id: u64, wanted: InCall) {
        let mut list = self.list();
        let Some(viewer) = list.find_mut(id) else {
            return;
        };
        let may = viewer.member.calling.may;
        if wanted.is_in && !may.joins {
            self.deny_action(viewer, Action::JoinCall);
            return;
        }
        if wanted.has_camera && !may.shows_camera {
            self.deny_action(viewer, Action::ShowCamera);
        }
        let now = InCall {
            is_in: wanted.is_in,
            is_muted: wanted.is_muted && wanted.is_in,
            has_camera: wanted.has_camera && wanted.is_in && may.shows_camera,
        };
        let before = std::mem::replace(&mut viewer.member.calling.now, now);
        if now.is_in != before.is_in {
            let event = if now.is_in { "joined" } else { "left" };
            self.note(viewer, &format!("{event} the call"), json!({}));
            viewer.member.calling.missed.clear();
        }
        if now.has_camera && !before.has_camera {
            self.note(viewer, "showed their camera in the call", json!({}));
        }
        let has_joined = now.is_in && !before.is_in;
        let mut cameras = HashSet::new();
        for other in list.viewers.iter_mut().filter(|other| other.id != id) {
            if now.has_camera && !before.has_camera {
                // Nothing of it can be used before a whole picture.
                other.member.calling.missed.insert(id);
            }
            if has_joined && other.member.calling.now.has_camera {
                cameras.insert(other.id);
                other.want_face();
            }
        }
        if has_joined && let Some(viewer) = list.find_mut(id) {
            viewer.member.calling.missed = cameras;
        }
        list.tell_callers();
        if now.is_in && !std::mem::replace(&mut list.call.is_on, true) {
            let viewers = self.clone();
            let started = std::thread::Builder::new()
                .name("call".into())
                .spawn(move || viewers.mix_call());
            if let Err(reason) = started {
                log!("Can't mix the call: {reason}");
                list.call.is_on = false;
            }
        }
    }

    /// Keeps what someone's microphone hears for the others in the call.
    pub fn talk(&self, id: u64, number: u64, packet: &[u8]) {
        let mut list = self.list();
        let waiting = list.call.voices.iter().filter(|voice| voice.person == id);
        if packet.len() > LARGEST_VOICE || waiting.count() >= VOICES_WAITING {
            return;
        }
        let now = list.find(id).map(|viewer| viewer.member.calling.now);
        if now.is_some_and(|now| now.is_in && !now.is_muted) {
            list.call.voices.push(Voice {
                person: id,
                number,
                packet: packet.to_vec(),
            });
        }
    }

    /// Passes on what someone's camera sees to the others in the call.
    pub fn show_face(&self, id: u64, filmed: Filmed) {
        let mut list = self.list();
        let Some(viewer) = list.find_mut(id) else {
            return;
        };
        if !viewer.member.calling.now.has_camera {
            return;
        }
        viewer.tell(&ToClient::FaceArrived(filmed.number));
        let has_room = viewer.member.calling.has_room(filmed.data.len());
        let face: Arc<[u8]> = ToClient::Face { person: id, filmed }.to_bytes().into();
        let mut is_missed = false;
        for other in list.viewers.iter_mut().filter(|other| other.id != id) {
            if !other.is_in_call() || other.kilobits_per_second() < LEAST_FOR_FACES {
                other.member.calling.missed.insert(id);
                continue;
            }
            let needs_whole = other.member.calling.missed.contains(&id);
            let can_use = filmed.is_whole || !needs_whole;
            if can_use
                && has_room
                && other.has_room_in_call()
                && other.messages.try_send(Arc::clone(&face)).is_ok()
            {
                other.member.calling.missed.remove(&id);
            } else {
                other.member.calling.missed.insert(id);
                is_missed = true;
            }
        }
        if is_missed && let Some(viewer) = list.find_mut(id) {
            viewer.want_face();
        }
    }

    /// Until nobody is in the call any more.
    fn mix_call(&self) {
        let mut voices = Voices::default();
        let mut tracks: HashMap<u64, Track> = HashMap::new();
        let mut taped = None;
        let mut next = Instant::now();
        let mut number = 0;
        while let Some(heard) = self.next_in_call(&mut voices, &mut tracks) {
            number += 1;
            // Nobody else has to wait while this is encoded.
            let mut sounds = Vec::new();
            for (id, track) in &mut tracks {
                let others = heard.iter().filter(|(person, _)| person != id);
                let sound = limit(mix(others.map(|(_, sound)| sound)));
                if let Some(packet) = track.next(&sound, true) {
                    let voices = ToClient::Voices {
                        number,
                        packet: &packet,
                    };
                    sounds.push((*id, Arc::from(voices.to_bytes())));
                }
            }
            if self.is_taped() {
                if taped.is_none() {
                    taped = Encoder::for_voices().map(Track::new).ok();
                }
                let all = limit(mix(heard.iter().map(|(_, sound)| sound)));
                if let Some(packet) = taped.as_mut().and_then(|track| track.next(&all, true)) {
                    let packet = &packet;
                    let voices = ToClient::Voices { number, packet }.to_bytes();
                    self.list().tape(&voices.into());
                }
            }
            let list = self.list();
            for (id, sound) in sounds {
                if let Some(viewer) = list.find(id).filter(|viewer| viewer.has_room_in_call()) {
                    let _ = viewer.messages.try_send(sound);
                }
            }
            drop(list);
            next += TICK;
            let now = Instant::now();
            if now > next + LATE {
                next = now;
            }
            std::thread::sleep(next.saturating_duration_since(now));
        }
    }

    /// The next 10 ms of everyone in the call. None once nobody is.
    fn next_in_call(
        &self,
        voices: &mut Voices,
        tracks: &mut HashMap<u64, Track>,
    ) -> Option<Vec<(u64, Frame)>> {
        let mut list = self.list();
        let waiting = std::mem::take(&mut list.call.voices);
        let in_call: HashSet<u64> = list.callers().iter().map(|caller| caller.person).collect();
        if in_call.is_empty() {
            list.call.is_on = false;
            return None;
        }
        drop(list);
        voices.keep(|person| in_call.contains(&person));
        tracks.retain(|person, _| in_call.contains(person));
        for person in in_call {
            if !tracks.contains_key(&person)
                && let Ok(encoder) = Encoder::for_voices()
            {
                tracks.insert(person, Track::new(encoder));
            }
        }
        for voice in &waiting {
            voices.hear(voice);
        }
        let heard = voices.take();
        let mut list = self.list();
        for (person, sound) in &heard {
            if is_audible(sound)
                && let Some(viewer) = list.find_mut(*person)
            {
                viewer.member.calling.talked = Some(Instant::now());
            }
        }
        list.tell_callers();
        Some(heard)
    }
}

fn is_audible(sound: &Frame) -> bool {
    let sum: f32 = sound.as_flattened().iter().map(|one| one * one).sum();
    sum > AUDIBLE * AUDIBLE * (2 * FRAME) as f32
}

fn limit(sound: Frame) -> Frame {
    sound.map(|sample| sample.map(|one| one.clamp(-1.0, 1.0)))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{join, nobody};
    use super::*;
    use fae_protocol::Received;
    use fae_sound::{Decoder, Sample};
    use tokio::sync::mpsc::Receiver;

    const IN: InCall = InCall {
        is_in: true,
        is_muted: false,
        has_camera: false,
    };

    /// What someone was told, as long as something comes.
    fn told(messages: &mut Receiver<Arc<[u8]>>, mut each: impl FnMut(ToClient)) {
        while let Ok(message) = messages.try_recv() {
            let message = Received::read(&message).unwrap();
            each(message.to_client().unwrap().unwrap());
        }
    }

    /// How loud everything was that someone has heard.
    fn loudness(messages: &mut Receiver<Arc<[u8]>>) -> f32 {
        let (mut decoder, mut loudest) = (Decoder::new().unwrap(), 0.0_f32);
        told(messages, |message| {
            if let ToClient::Voices { packet, .. } = message {
                let sound = decoder.decode(packet).unwrap();
                let samples = sound.as_flattened().iter();
                loudest = samples.fold(loudest, |most, one| most.max(one.abs()));
            }
        });
        loudest
    }

    #[test]
    fn people_in_the_call_hear_the_others_and_not_themselves() {
        let viewers = nobody();
        let (ana, mut to_ana) = join(&viewers);
        let (bo, mut to_bo) = join(&viewers);
        let (_outside, mut to_outside) = join(&viewers);
        viewers.call(ana.id, IN);
        viewers.call(bo.id, IN);
        let mut encoder = Encoder::for_voices().unwrap();
        for number in 0..40_u64 {
            let sample = |i: usize| -> Sample {
                let time = (number as usize * FRAME + i) as f32 / RATE as f32;
                [0.4 * (time * 440.0 * std::f32::consts::TAU).sin(); 2]
            };
            let packet = encoder.encode(&std::array::from_fn(sample));
            viewers.talk(ana.id, number, &packet);
            std::thread::sleep(TICK);
        }
        let talking = |callers: &[Caller]| callers.iter().any(|one| one.is_talking);
        assert!(talking(&viewers.list().callers()));
        assert!(loudness(&mut to_bo) > 0.3);
        assert!(loudness(&mut to_ana) < 0.001);
        told(&mut to_outside, |message| {
            assert!(!matches!(message, ToClient::Voices { .. }));
        });

        viewers.call(ana.id, InCall::default());
        drop(bo);
        assert!(viewers.list().callers().is_empty());
        std::thread::sleep(5 * TICK);
        assert!(!viewers.list().call.is_on);
    }

    #[test]
    fn a_camera_is_only_seen_in_the_call_and_from_a_whole_picture_on() {
        let viewers = nobody();
        let (ana, mut to_ana) = join(&viewers);
        let (bo, mut to_bo) = join(&viewers);
        let show = |number, is_whole| {
            let data = &[1; 500];
            let filmed = Filmed {
                number,
                is_whole,
                data,
            };
            viewers.show_face(ana.id, filmed);
        };
        let seen = |messages: &mut Receiver<_>| {
            let mut numbers = Vec::new();
            told(messages, |message| {
                if let ToClient::Face { filmed, .. } = message {
                    numbers.push(filmed.number);
                }
            });
            numbers
        };
        show(1, true);
        let has_camera = true;
        viewers.call(ana.id, InCall { has_camera, ..IN });
        show(2, true);
        assert!(seen(&mut to_bo).is_empty());
        viewers.call(bo.id, IN);
        show(3, false);
        show(4, true);
        show(5, false);
        assert_eq!(seen(&mut to_bo), [4, 5]);
        let mut wants = 0;
        told(&mut to_ana, |message| {
            wants += usize::from(message == ToClient::WantFace);
        });
        assert_eq!(wants, 1);
    }
}
