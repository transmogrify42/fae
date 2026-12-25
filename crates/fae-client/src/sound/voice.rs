//! Makes voices easy to understand: without an echo of the speakers, without noise, and about equally
//! loud. Browsers do the same.

use fae_sound::{FRAME, RATE, Resampler, Sample};
use sonora::config::{AdaptiveDigital, EchoCanceller, GainController2, NoiseSuppression};
use sonora::{AudioProcessing, Config, Error, StreamConfig};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};

/// How many samples there are in a second, and some of them.
type Part = (u32, Vec<Sample>);

/// Tells whoever records what the speakers play.
#[derive(Default)]
pub struct Played(Mutex<Vec<Sender<Part>>>);

impl Played {
    pub fn tell(&self, rate: u32, sound: &[Sample]) {
        let mut listeners = self.0.lock().expect("nothing panics");
        // Most of the time there are none.
        listeners.retain(|to| to.send((rate, sound.to_vec())).is_ok());
    }

    fn listen(&self) -> Receiver<Part> {
        let (to, played) = channel();
        self.0.lock().expect("nothing panics").push(to);
        played
    }
}

pub struct Cleaner {
    processing: AudioProcessing,
    played: Receiver<Part>,
    /// Makes it as fast as the voice, and for which rate it does.
    resampler: Option<(u32, Resampler)>,
}

impl Cleaner {
    pub fn new(played: &Played) -> Self {
        let config = Config {
            echo_canceller: Some(EchoCanceller::default()),
            noise_suppression: Some(NoiseSuppression::default()),
            gain_controller2: Some(GainController2 {
                adaptive_digital: Some(AdaptiveDigital::default()),
                ..GainController2::default()
            }),
            ..Config::default()
        };
        let mono = StreamConfig::new(RATE, 1);
        let processing = AudioProcessing::builder()
            .config(config)
            .capture_config(mono)
            .render_config(mono)
            .build();
        Self {
            processing,
            played: played.listen(),
            resampler: None,
        }
    }

    pub fn clean(&mut self, sound: &mut [Sample; FRAME]) -> Result<(), Error> {
        while let Ok((rate, part)) = self.played.try_recv() {
            let resampler = match &mut self.resampler {
                Some((known, resampler)) if *known == rate => resampler,
                // Other speakers.
                other => {
                    let ratio = f64::from(rate) / f64::from(RATE);
                    &mut other.insert((rate, Resampler::new(ratio))).1
                }
            };
            resampler.put(part);
            while resampler.needs(FRAME) == 0 {
                let mut played = [[0.0; 2]; FRAME];
                resampler.take(&mut played);
                let mut ignored = [0.0; FRAME];
                (self.processing).process_render_f32(&[&mono(&played)], &mut [&mut ignored])?;
            }
        }
        let mut clean = [0.0; FRAME];
        (self.processing).process_capture_f32(&[&mono(sound)], &mut [&mut clean])?;
        *sound = clean.map(|one| [one; 2]);
        Ok(())
    }
}

fn mono(sound: &[Sample; FRAME]) -> [f32; FRAME] {
    sound.map(|[left, right]| f32::midpoint(left, right))
}
