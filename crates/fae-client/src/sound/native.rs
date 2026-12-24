//! Plays through the system.

use super::Source;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, Error, ErrorKind, Stream, StreamConfig};
use std::sync::Arc;

/// It plays as long as this is kept.
pub struct Output(#[expect(dead_code, reason = "it only has to stay")] Stream);

pub fn open() -> Result<(Arc<Source>, Output), Error> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or(ErrorKind::DeviceNotAvailable)?;
    let usual = device.default_output_config()?;
    let channels = usize::from(usual.channels());
    let config = StreamConfig {
        channels: usual.channels(),
        sample_rate: usual.sample_rate(),
        buffer_size: BufferSize::Default,
    };
    let source = Source::new(config.sample_rate);
    let (from, broken) = (Arc::clone(&source), Arc::clone(&source));
    let mut sound = Vec::new();
    let more = move |samples: &mut [f32], _: &_| {
        sound.resize(samples.len() / channels, [0.0; 2]);
        from.take(&mut sound);
        for (samples, sound) in samples.chunks_exact_mut(channels).zip(&sound) {
            samples.fill(0.0);
            match samples {
                [both] => *both = f32::midpoint(sound[0], sound[1]),
                // The first two are left and right.
                [left, right, ..] => [*left, *right] = *sound,
                [] => {}
            }
        }
    };
    // Other speakers were chosen, or these were unplugged.
    let stop = move |reason: Error| {
        // It plays on after these.
        use ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
        if !matches!(reason.kind(), DeviceChanged | RealtimeDenied | Xrun) {
            broken.stop();
        }
    };
    let stream = device.build_output_stream(config, more, stop, None)?;
    stream.play()?;
    Ok((source, Output(stream)))
}
