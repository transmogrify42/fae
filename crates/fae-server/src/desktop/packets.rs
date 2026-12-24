//! Sends sound to whoever listens, and to recordings.

use crate::desktop::viewers::Viewers;
use fae_sound::{Encoder, FRAME, Sample};

/// After this many silent packets, nothing is sent until there is sound again.
const HANGS_ON: u32 = 50;

pub struct Packets {
    viewers: Viewers,
    number: u64,
    desktop: Track,
    /// For recordings while someone uses their microphone. The others hear them in other ways,
    /// if at all, but a recording has what they say.
    with_voices: Track,
}

struct Track {
    encoder: Encoder,
    /// How many packets were silent, one after another.
    silent: u32,
}

impl Track {
    fn new() -> Result<Self, String> {
        let encoder = Encoder::new().map_err(|reason| reason.to_string())?;
        Ok(Self { encoder, silent: 0 })
    }

    /// Returns nothing after a while of silence.
    fn next(&mut self, sound: &[Sample; FRAME], is_needed: bool) -> Option<Vec<u8>> {
        let is_silent = sound.as_flattened().iter().all(|sample| *sample == 0.0);
        self.silent = if is_silent { self.silent + 1 } else { 0 };
        (self.silent < HANGS_ON && is_needed).then(|| self.encoder.encode(sound))
    }
}

impl Packets {
    pub fn new(viewers: Viewers) -> Result<Self, String> {
        Ok(Self {
            viewers,
            number: 0,
            desktop: Track::new()?,
            with_voices: Track::new()?,
        })
    }

    /// Sends the next ones even if they are silent.
    pub fn start_over(&mut self) {
        self.desktop.silent = 0;
        self.with_voices.silent = 0;
    }

    /// `voices` is what the microphones hear, if an app uses them.
    pub fn send(&mut self, sound: &[Sample; FRAME], voices: Option<&[Sample; FRAME]>) {
        self.number += 1;
        let voices = voices.filter(|_| self.viewers.is_taped());
        if let Some(packet) = self.desktop.next(sound, self.viewers.has_listeners()) {
            (self.viewers).play(self.number, &packet, voices.is_none());
        }
        if let Some(voices) = voices
            && let Some(packet) = self.with_voices.next(&mix(sound, voices), true)
        {
            self.viewers.tape_sound(self.number, &packet);
        }
    }
}

fn mix(sound: &[Sample; FRAME], voices: &[Sample; FRAME]) -> [Sample; FRAME] {
    std::array::from_fn(|i| [0, 1].map(|ear| (sound[i][ear] + voices[i][ear]).clamp(-1.0, 1.0)))
}
