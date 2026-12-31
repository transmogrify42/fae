//! Puts the sound of the desktop and of a call in it together, and encodes that for the video.

use super::film::Film;
use fae_sound::{Decoder, FRAME, RATE, Sample};
use rusty_aac::{AacEncoder, AacEncoderConfig};
use std::collections::VecDeque;

pub const DESKTOP: usize = 0;
pub const VOICES: usize = 1;

const BITS_PER_SECOND: u32 = 160_000;

/// Packets can come this much earlier or later than what they belong to, in milliseconds.
const LATE: u32 = 250;

/// If a packet is further than this from where the ones before say that it is, there was a pause.
const APART: u64 = RATE as u64 / 10;

const EACH_MILLISECOND: i64 = RATE as i64 / 1000;

struct Lane {
    decoder: Decoder,
    /// The number of a packet, and the first sample of it.
    known: Option<(u64, i64)>,
}

pub struct Mixing {
    lanes: [Lane; 2],
    /// What comes next, and which sample that is since the video started.
    next: VecDeque<Sample>,
    from: i64,
    encoder: AacEncoder,
}

impl Mixing {
    pub fn new() -> Result<Self, String> {
        let mut encoder = AacEncoder::new(AacEncoderConfig {
            bitrate_bps: BITS_PER_SECOND,
            ..AacEncoderConfig::default()
        });
        encoder.set_streaming(true);
        let lane = || {
            let decoder = Decoder::new()?;
            Ok::<_, String>(Lane {
                decoder,
                known: None,
            })
        };
        Ok(Self {
            lanes: [lane()?, lane()?],
            next: VecDeque::new(),
            // Players hear everything this much later. So the first 21 milliseconds are left out, and
            // the rest is in time.
            from: encoder.priming_samples().into(),
            encoder,
        })
    }

    /// `at` is in milliseconds since the video started. Before that, a decoder only needs it to know
    /// what follows.
    pub fn add(&mut self, lane: usize, at: i64, number: u64, packet: &[u8]) {
        let lane = &mut self.lanes[lane];
        let Some(sound) = lane.decoder.decode(packet) else {
            return;
        };
        let came = at * EACH_MILLISECOND;
        // They come at the same pace as they were heard, but not that evenly.
        let place = lane.known.and_then(|(known, start)| {
            let since = i64::try_from(number.checked_sub(known)?).ok()?;
            let place = start.checked_add(since.checked_mul(FRAME as i64)?)?;
            (place.abs_diff(came) <= APART).then_some(place)
        });
        let place = place.unwrap_or(came);
        if place == came {
            lane.known = Some((number, place));
        }
        for (index, sample) in sound.into_iter().enumerate() {
            let Ok(index) = usize::try_from(place + index as i64 - self.from) else {
                continue;
            };
            if index >= self.next.len() {
                self.next.resize(index + 1, [0.0; 2]);
            }
            for (sum, sample) in self.next[index].iter_mut().zip(sample) {
                *sum += sample;
            }
        }
    }

    /// Nothing comes any more that was heard long before this time, in milliseconds.
    pub fn go_on(&mut self, now: u32, film: &mut Film) -> Result<(), String> {
        self.encode(i64::from(now.saturating_sub(LATE)), film)
    }

    fn encode(&mut self, until: i64, film: &mut Film) -> Result<(), String> {
        let count = until * EACH_MILLISECOND - self.from;
        let Some(count) = usize::try_from(count).ok().filter(|count| *count > 0) else {
            return Ok(());
        };
        if self.next.len() < count {
            self.next.resize(count, [0.0; 2]);
        }
        let sound: Vec<_> = self.next.drain(..count).flatten().collect();
        let sound: Vec<_> = sound.iter().map(|one| one.clamp(-1.0, 1.0)).collect();
        self.from += count as i64;
        let problem = |reason: rusty_aac::Error| format!("Can't encode the sound: {reason}");
        self.encoder.push_pcm(&sound, 2, RATE).map_err(problem)?;
        self.pass_on(film)
    }

    fn pass_on(&mut self, film: &mut Film) -> Result<(), String> {
        // It only fails if there is none yet.
        while let Ok(packet) = self.encoder.next_packet() {
            film.hear(&packet.data)?;
        }
        Ok(())
    }

    pub fn finish(&mut self, end: u32, film: &mut Film) -> Result<(), String> {
        self.encode(end.into(), film)?;
        self.encoder.finish();
        self.pass_on(film)
    }
}
