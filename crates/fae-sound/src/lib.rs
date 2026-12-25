//! Sound on its way between a desktop and the people who are connected.
//!
//! It is always stereo at 48 kHz, in packets of 10 ms.

mod playing;
mod resampler;

pub use playing::Playing;
pub use resampler::Resampler;

use rusty_opus::{Application, OpusDecoder, OpusEncoder};

pub const RATE: u32 = 48_000;

/// How many samples a packet has for each ear.
pub const FRAME: usize = 480;

/// Left and right.
pub type Sample = [f32; 2];

/// More than hearing can tell from the original, also in music.
const BITS_PER_SECOND: i32 = 128_000;
const BITS_FOR_VOICES: i32 = 64_000;

/// A packet at that rate has about 160 bytes.
const LARGEST: usize = 1000;

pub struct Encoder(OpusEncoder);

impl Encoder {
    pub fn new() -> Result<Self, String> {
        Self::with(BITS_PER_SECOND)
    }

    /// For people who talk. Both ears hear the same, and that needs less.
    pub fn for_voices() -> Result<Self, String> {
        Self::with(BITS_FOR_VOICES)
    }

    fn with(bits_per_second: i32) -> Result<Self, String> {
        // The other modes look ahead for longer.
        let mode = Application::RestrictedLowDelay;
        let encoder = OpusEncoder::new(RATE as i32, 2, mode);
        let mut encoder = encoder.map_err(|reason| format!("Can't encode sound: {reason}"))?;
        encoder.bitrate_bps = bits_per_second;
        Ok(Self(encoder))
    }

    pub fn encode(&mut self, sound: &[Sample; FRAME]) -> Vec<u8> {
        let mut packet = vec![0; LARGEST];
        let length = self.0.encode(sound.as_flattened(), FRAME, &mut packet);
        packet.truncate(length.expect("a frame of this length can always be encoded"));
        packet
    }
}

pub struct Decoder(OpusDecoder);

impl Decoder {
    pub fn new() -> Result<Self, String> {
        let decoder = OpusDecoder::new(RATE as i32, 2);
        Ok(Self(decoder.map_err(|reason| {
            format!("Can't decode sound: {reason}")
        })?))
    }

    /// None if this isn't a packet of the right length.
    pub fn decode(&mut self, packet: &[u8]) -> Option<[Sample; FRAME]> {
        let mut sound = [[0.0; 2]; FRAME];
        // An empty one would ask it to make something up.
        if packet.is_empty() {
            return None;
        }
        let decoded = self.0.decode(packet, FRAME, sound.as_flattened_mut());
        decoded.is_ok_and(|count| count == FRAME).then_some(sound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How loud one pitch is in there.
    pub fn loudness(sound: &[Sample], ear: usize, pitch: f64, rate: f64) -> f64 {
        let (mut sine, mut cosine) = (0.0, 0.0);
        for (index, sample) in sound.iter().enumerate() {
            let angle = std::f64::consts::TAU * pitch * index as f64 / rate;
            sine += angle.sin() * f64::from(sample[ear]);
            cosine += angle.cos() * f64::from(sample[ear]);
        }
        2.0 * sine.hypot(cosine) / sound.len() as f64
    }

    /// 440 Hz on the left, and 1 kHz on the right.
    pub fn tones(count: usize, rate: f64) -> Vec<Sample> {
        let tone = |pitch: f64, index: usize| {
            (0.5 * (std::f64::consts::TAU * pitch * index as f64 / rate).sin()) as f32
        };
        let sample = |index| [tone(440.0, index), tone(1000.0, index)];
        (0..count).map(sample).collect()
    }

    #[test]
    fn tones_survive_being_encoded() {
        let (mut encoder, mut decoder) = (Encoder::new().unwrap(), Decoder::new().unwrap());
        let mut heard = Vec::new();
        for frame in tones(RATE as usize, RATE.into()).as_chunks::<FRAME>().0 {
            heard.extend(decoder.decode(&encoder.encode(frame)).unwrap());
        }
        let heard = &heard[4800..];
        for (ear, own, other) in [(0, 440.0, 1000.0), (1, 1000.0, 440.0)] {
            assert!((loudness(heard, ear, own, 48e3) - 0.5).abs() < 0.02);
            assert!(loudness(heard, ear, other, 48e3) < 0.01);
        }
        assert!(decoder.decode(&[]).is_none());
        assert!(decoder.decode(&[0xff; 7]).is_none());
    }
}
