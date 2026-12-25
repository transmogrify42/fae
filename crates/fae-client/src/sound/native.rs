//! Plays and records through the system.

use super::{Heard, Played, Source};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, Error, ErrorKind, Stream, StreamConfig};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

/// It plays as long as this is kept.
pub struct Output(#[expect(dead_code, reason = "it only has to stay")] Stream);

pub fn play(played: Arc<Played>) -> Result<(Arc<Source>, Output), Error> {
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
    let source = Source::new(config.sample_rate, played);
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
        if !goes_on(&reason) {
            broken.stop();
        }
    };
    let stream = device.build_output_stream(config, more, stop, None)?;
    stream.play()?;
    Ok((source, Output(stream)))
}

/// Whether this changes nothing for long.
fn goes_on(reason: &Error) -> bool {
    use ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
    matches!(reason.kind(), DeviceChanged | RealtimeDenied | Xrun)
}

/// It records as long as this is kept.
pub struct Input(#[expect(dead_code, reason = "it only has to stay")] Stream);

/// Also returns how many samples there are in a second.
pub fn record() -> Result<(u32, Heard, Input), Error> {
    let device = cpal::default_host()
        .default_input_device()
        .ok_or(ErrorKind::DeviceNotAvailable)?;
    let usual = device.default_input_config()?;
    let channels = usize::from(usual.channels());
    let config = StreamConfig {
        channels: usual.channels(),
        sample_rate: usual.sample_rate(),
        buffer_size: BufferSize::Default,
    };
    let (to, heard) = channel();
    // The other side notices when this is gone.
    let to = Arc::new(Mutex::new(Some(to)));
    let ends = Arc::clone(&to);
    let more = move |samples: &[f32], _: &_| {
        let sound = samples.chunks_exact(channels).map(|samples| match samples {
            [one] => [*one; 2],
            [left, right, ..] => [*left, *right],
            [] => [0.0; 2],
        });
        if let Some(to) = &*to.lock().expect("nothing panics") {
            let _ = to.send(sound.collect());
        }
    };
    let stop = move |reason: Error| {
        if !goes_on(&reason) {
            ends.lock().expect("nothing panics").take();
        }
    };
    let stream = device.build_input_stream(config, more, stop, None)?;
    stream.play()?;
    Ok((config.sample_rate, heard, Input(stream)))
}
