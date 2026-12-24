//! What people say into their microphones.

use crate::desktop::viewers::Voice;
use fae_sound::{Decoder, FRAME, Playing, RATE, Sample};
use std::collections::BTreeMap;

/// Everyone who speaks, by the number of their connection.
#[derive(Default)]
pub struct Voices(BTreeMap<u64, (Decoder, Playing)>);

impl Voices {
    pub fn hear(&mut self, voice: &Voice) {
        let (decoder, playing) = match self.0.entry(voice.person) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => match Decoder::new() {
                Ok(decoder) => entry.insert((decoder, Playing::new(RATE))),
                Err(reason) => return log!("{reason}"),
            },
        };
        if let Some(sound) = decoder.decode(&voice.packet) {
            playing.put(voice.number, &sound);
        }
    }

    /// The next 10 ms of everyone together.
    pub fn mix(&mut self) -> [Sample; FRAME] {
        let mut mix = [[0.0; 2]; FRAME];
        for (_, playing) in self.0.values_mut() {
            let mut sound = [[0.0; 2]; FRAME];
            playing.take(&mut sound);
            for (all, own) in mix.iter_mut().zip(sound) {
                all[0] += own[0];
                all[1] += own[1];
            }
        }
        mix
    }
}
