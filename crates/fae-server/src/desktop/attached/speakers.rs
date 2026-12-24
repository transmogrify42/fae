//! Records what the computer's speakers play.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, DeviceId, Error, ErrorKind, Stream, StreamConfig};
use fae_sound::{RATE, Resampler, Sample};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// It records until it is dropped.
pub struct Recording {
    _stream: Stream,
    speakers: Option<DeviceId>,
    is_broken: Arc<AtomicBool>,
}

impl Recording {
    /// Whether these are still the speakers that apps play to.
    pub fn is_current(&mut self) -> Result<bool, Box<dyn std::error::Error>> {
        let now = cpal::default_host().default_output_device();
        let now = now.and_then(|device| device.id().ok());
        Ok(!self.is_broken.load(Ordering::Relaxed) && now == self.speakers)
    }
}

/// Gives what the speakers play to `more`.
pub fn record_speakers(
    mut more: impl FnMut(Vec<Sample>) + Send + 'static,
) -> Result<Recording, Box<dyn std::error::Error>> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("It has no speakers")?;
    let usual = device.default_output_config()?;
    let channels = usize::from(usual.channels());
    let config = StreamConfig {
        channels: usual.channels(),
        sample_rate: usual.sample_rate(),
        buffer_size: BufferSize::Default,
    };
    let ratio = f64::from(config.sample_rate) / f64::from(RATE);
    let mut resampler = Resampler::new(ratio);
    // Parts of samples that are left over, so that nothing gets lost over time.
    let mut due = 0.0;
    let heard = move |samples: &[f32], _: &_| {
        let sound = samples.chunks_exact(channels).map(|samples| match samples {
            [one] => [*one; 2],
            [left, right, ..] => [*left, *right],
            [] => [0.0; 2],
        });
        if ratio == 1.0 {
            return more(sound.collect());
        }
        due += sound.len() as f64 / ratio;
        resampler.put(sound);
        let mut ready = vec![[0.0; 2]; due as usize];
        due = due.fract();
        resampler.take(&mut ready);
        more(ready);
    };
    let is_broken = Arc::new(AtomicBool::new(false));
    let breaks = Arc::clone(&is_broken);
    let stop = move |reason: Error| {
        use ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
        // These change nothing for long.
        if !matches!(reason.kind(), DeviceChanged | RealtimeDenied | Xrun) {
            breaks.store(true, Ordering::Relaxed);
        }
    };
    // Recording from speakers instead of a microphone is what these systems have for this.
    let stream = device.build_input_stream(config, heard, stop, None)?;
    stream.play()?;
    Ok(Recording {
        _stream: stream,
        speakers: device.id().ok(),
        is_broken,
    })
}
