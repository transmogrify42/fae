//! Sends sound to whoever listens.

use crate::desktop::viewers::Viewers;
use fae_sound::{Encoder, FRAME, Sample};

/// After this many silent packets, nothing is sent until there is sound again.
const HANGS_ON: u32 = 50;

pub struct Packets {
    viewers: Viewers,
    encoder: Encoder,
    number: u64,
    /// How many were silent, one after another.
    silent: u32,
}

impl Packets {
    pub fn new(viewers: Viewers, encoder: Encoder) -> Self {
        Self {
            viewers,
            encoder,
            number: 0,
            silent: 0,
        }
    }

    /// Sends the next ones even if they are silent.
    pub fn start_over(&mut self) {
        self.silent = 0;
    }

    pub fn send(&mut self, sound: &[Sample; FRAME]) {
        self.number += 1;
        let is_silent = sound.as_flattened().iter().all(|sample| *sample == 0.0);
        self.silent = if is_silent { self.silent + 1 } else { 0 };
        if self.silent < HANGS_ON && self.viewers.has_listeners() {
            self.viewers.play(self.number, &self.encoder.encode(sound));
        }
    }
}
