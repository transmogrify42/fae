//! What people say into their microphones.

use super::viewers::Voice;
use fae_sound::{Decoder, FRAME, Playing, RATE, Sample};
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

/// 10 ms of sound.
pub type Frame = [Sample; FRAME];

/// Everyone who speaks, by the number of their connection.
#[derive(Default)]
pub struct Voices(BTreeMap<u64, (Decoder, Playing)>);

impl Voices {
    pub fn hear(&mut self, voice: &Voice) {
        let (decoder, playing) = match self.0.entry(voice.person) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => match Decoder::new() {
                Ok(decoder) => entry.insert((decoder, Playing::new(RATE))),
                Err(reason) => return log!("{reason}"),
            },
        };
        if let Some(sound) = decoder.decode(&voice.packet) {
            playing.put(voice.number, &sound);
        }
    }

    /// Forgets everyone else.
    pub fn keep(&mut self, is_there: impl Fn(u64) -> bool) {
        self.0.retain(|person, _| is_there(*person));
    }

    /// The next 10 ms of each.
    pub fn take(&mut self) -> Vec<(u64, Frame)> {
        let take = |(person, (_, playing)): (&u64, &mut (Decoder, Playing))| {
            let mut sound = [[0.0; 2]; FRAME];
            playing.take(&mut sound);
            (*person, sound)
        };
        self.0.iter_mut().map(take).collect()
    }
}

/// All of them at once. It can be louder than sound may be.
pub fn mix<'a>(sounds: impl IntoIterator<Item = &'a Frame>) -> Frame {
    let mut mix = [[0.0; 2]; FRAME];
    for sound in sounds {
        for (all, own) in mix.iter_mut().zip(sound) {
            all[0] += own[0];
            all[1] += own[1];
        }
    }
    mix
}
