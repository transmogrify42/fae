//! What one app records.

use super::app::Source;
use super::format;
use fae_sound::{FRAME, RATE, Resampler, Sample};
use pulseaudio::protocol::{ChannelMap, ChannelVolume, Props, SampleSpec, stream::BufferAttr};
use std::ffi::CString;

/// How much of it may wait for an app that doesn't read, in bytes.
const MOST: usize = pulseaudio::protocol::MAX_MEMBLOCKQ_LENGTH;

/// How much an app gets at a time if it doesn't say, and at least, in milliseconds.
const USUAL: usize = 40;
const LEAST: usize = 10;

pub struct Recording {
    pub app: u32,
    pub source: Source,
    pub name: CString,
    pub props: Props,
    pub spec: SampleSpec,
    pub map: ChannelMap,
    pub buffer: BufferAttr,
    pub volume: ChannelVolume,
    pub is_muted: bool,
    pub is_corked: bool,
    /// How much it has got, in bytes since the start.
    pub given: i64,
    waiting: Vec<u8>,
    how: How,
}

enum How {
    Sound(Resampler),
    /// Only for a meter: the loudest sample of a while, and how much of that is over.
    Peaks {
        loudest: f32,
        heard: usize,
    },
}

impl Recording {
    /// `is_meter` is for an app that only shows how loud it is.
    pub fn new(
        app: u32,
        source: Source,
        spec: SampleSpec,
        map: ChannelMap,
        is_meter: bool,
    ) -> Self {
        let how = if is_meter {
            How::Peaks {
                loudest: 0.0,
                heard: 0,
            }
        } else {
            How::Sound(Resampler::new(
                f64::from(RATE) / f64::from(spec.sample_rate),
            ))
        };
        Self {
            app,
            source,
            name: CString::default(),
            props: Props::new(),
            spec,
            map,
            buffer: BufferAttr::default(),
            volume: ChannelVolume::norm(spec.channels),
            is_muted: false,
            is_corked: false,
            given: 0,
            waiting: Vec::new(),
            how,
        }
    }

    /// Fills in what the app leaves open, and makes the rest possible.
    pub fn set_buffer(&mut self, wanted: BufferAttr) {
        let frame = format::frame(self.spec);
        let time = |milliseconds| self.spec.sample_rate as usize * milliseconds / 1000 * frame;
        let part = match wanted.fragment_size {
            u32::MAX => time(USUAL),
            bytes => bytes as usize,
        };
        let part = part.clamp(time(LEAST).max(frame), MOST / 4) / frame * frame;
        let most = (wanted.max_length as usize).clamp(4 * part, MOST);
        self.buffer = BufferAttr {
            max_length: most as u32,
            fragment_size: part as u32,
            ..wanted
        };
    }

    pub fn set_rate(&mut self, rate: u32) {
        if let How::Sound(resampler) = &mut self.how
            && format::RATES.contains(&rate)
        {
            self.spec.sample_rate = rate;
            resampler.set_ratio(f64::from(RATE) / f64::from(rate));
        }
    }

    /// Whether this shows what someone says, and not only how loud it is.
    pub fn needs_microphone(&self) -> bool {
        self.source == Source::Microphone && !self.is_corked && matches!(self.how, How::Sound(_))
    }

    /// Forgets what the app hasn't got yet.
    pub fn flush(&mut self) {
        self.waiting.clear();
    }

    /// Takes the next 10 ms, and returns what the app gets now.
    pub fn record(&mut self, sound: &[Sample; FRAME]) -> Vec<Vec<u8>> {
        if self.is_corked {
            return Vec::new();
        }
        let sound = match &mut self.how {
            How::Sound(resampler) => {
                resampler.put(sound.iter().copied());
                let mut taken = Vec::new();
                // At most one is over, because rates don't always divide.
                while resampler.needs(taken.len() + 1) == 0 {
                    taken.push([0.0; 2]);
                }
                resampler.take(&mut taken);
                taken
            }
            How::Peaks { loudest, heard } => {
                let samples = sound.as_flattened().iter();
                *loudest = samples.fold(*loudest, |most, sample| most.max(sample.abs()));
                *heard += FRAME;
                let lasts = (RATE / self.spec.sample_rate.max(1)) as usize;
                if *heard < lasts {
                    return Vec::new();
                }
                *heard = 0;
                vec![[std::mem::take(loudest); 2]]
            }
        };
        let is_muted = self.is_muted;
        let volumes = self.volume.channels();
        let loud = |index: usize| match volumes.get(index).or(volumes.first()) {
            _ if is_muted => 0.0,
            Some(volume) => volume.to_linear(),
            None => 1.0,
        };
        let channels = format::channels(&self.map).into_iter().enumerate();
        let channels = channels.map(|(index, ear)| ear.map(|ear| ear * loud(index)));
        format::give(
            &mut self.waiting,
            &sound,
            self.spec,
            &channels.collect::<Vec<_>>(),
        );
        let part = self.buffer.fragment_size as usize;
        let ready = self.waiting.len() / part * part;
        self.given += ready as i64;
        let ready: Vec<u8> = self.waiting.drain(..ready).collect();
        ready.chunks(part).map(<[u8]>::to_vec).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pulseaudio::protocol::SampleFormat;

    fn recording(rate: u32, is_meter: bool) -> Recording {
        let spec = SampleSpec {
            format: SampleFormat::S16Le,
            channels: 1,
            sample_rate: rate,
        };
        let map = ChannelMap::mono();
        Recording::new(1, Source::Microphone, spec, map, is_meter)
    }

    #[test]
    fn an_app_gets_it_as_it_wants() {
        let mut recording = recording(16_000, false);
        recording.set_buffer(BufferAttr {
            fragment_size: 1000,
            max_length: u32::MAX,
            ..BufferAttr::default()
        });
        let parts: Vec<_> = (0..100)
            .flat_map(|_| recording.record(&[[0.5; 2]; FRAME]))
            .collect();
        // One second has 32,000 bytes. The filter keeps a little back.
        assert_eq!(parts.len(), 31);
        assert!(parts.iter().all(|part| part.len() == 1000));
        let [low, high] = parts[20][..2] else {
            panic!("a part is empty");
        };
        assert!((f32::from(i16::from_le_bytes([low, high])) / 32768.0 - 0.5).abs() < 0.01);
        recording.is_corked = true;
        assert!(!recording.needs_microphone());
        assert!(recording.record(&[[0.5; 2]; FRAME]).is_empty());
    }

    #[test]
    fn a_meter_gets_the_loudest_and_needs_no_microphone() {
        let mut recording = recording(25, true);
        recording.set_buffer(BufferAttr {
            fragment_size: 2,
            ..BufferAttr::default()
        });
        assert!(!recording.needs_microphone());
        let mut sound = [[0.0; 2]; FRAME];
        assert!(recording.record(&sound).is_empty());
        sound[7] = [-0.5, 0.25];
        assert!(recording.record(&sound).is_empty());
        assert!(recording.record(&[[0.0; 2]; FRAME]).is_empty());
        let parts = recording.record(&[[0.0; 2]; FRAME]);
        assert_eq!(parts, [16_384_i16.to_le_bytes().to_vec()]);
    }
}
