//! Plays and records through PulseAudio, or through PipeWire, which does the same.

use super::{Heard, Played, Source};
use pulseaudio::protocol::stream::BufferAttr;
use pulseaudio::protocol::{
    ChannelMap, DEFAULT_SINK, DEFAULT_SOURCE, PlaybackStreamParams, Prop, Props,
    RecordStreamParams, SampleFormat, SampleSpec, stream::StreamFlags,
};
use pulseaudio::{AsPlaybackSource, Client, ClientError, PlaybackStream, RecordStream};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::mpsc::channel;

/// Two channels with four bytes each.
const WIDTH: u32 = 8;

/// How much waits there, in milliseconds. With less, small delays can be heard.
const WAITS: u32 = 30;

/// How much of the microphone comes at a time, also in milliseconds.
const PART: u32 = 10;

const SOUND: SampleSpec = SampleSpec {
    format: SampleFormat::Float32Le,
    channels: 2,
    sample_rate: fae_sound::RATE,
};

/// It plays as long as these are kept.
pub struct Output {
    _stream: PlaybackStream,
    _client: Client,
}

/// The client drops this when the connection to the server ends.
struct Ends(Arc<Source>);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.stop();
    }
}

fn connect() -> Result<Client, ClientError> {
    let place = pulseaudio::socket_path_from_env().ok_or(ClientError::ServerUnavailable)?;
    // It knows its own person without a cookie, but it needs one of the right length.
    let cookie = pulseaudio::cookie_path_from_env().and_then(|path| std::fs::read(path).ok());
    let cookie = cookie.unwrap_or_else(|| vec![0; 256]);
    Client::new_unix(c"Fae", UnixStream::connect(place)?, Some(cookie))
}

/// It records as long as these are kept.
pub struct Input {
    _stream: RecordStream,
    _client: Client,
}

/// Also returns how many samples there are in a second.
pub fn record() -> Result<(u32, Heard, Input), ClientError> {
    let client = connect()?;
    let mut props = Props::new();
    props.set(Prop::MediaName, c"Microphone");
    let wanted = RecordStreamParams {
        sample_spec: SOUND,
        channel_map: ChannelMap::stereo(),
        source_name: Some(DEFAULT_SOURCE.to_owned()),
        buffer_attr: BufferAttr {
            max_length: u32::MAX,
            fragment_size: fae_sound::RATE / 1000 * PART * WIDTH,
            ..BufferAttr::default()
        },
        flags: StreamFlags {
            adjust_latency: true,
            ..StreamFlags::default()
        },
        props,
        ..RecordStreamParams::default()
    };
    let (to, heard) = channel();
    let more = move |bytes: &[u8]| {
        let samples = bytes.as_chunks::<4>().0.iter();
        let samples: Vec<f32> = samples.map(|bytes| f32::from_le_bytes(*bytes)).collect();
        // This only fails when nobody wants it any more.
        let _ = to.send(samples.as_chunks::<2>().0.to_vec());
    };
    let stream = pollster::block_on(client.create_record_stream(wanted, more))?;
    let input = Input {
        _stream: stream,
        _client: client,
    };
    Ok((fae_sound::RATE, heard, input))
}

pub fn play(played: Arc<Played>) -> Result<(Arc<Source>, Output), ClientError> {
    let client = connect()?;
    let source = Source::new(fae_sound::RATE, played);
    let mut props = Props::new();
    props.set(Prop::MediaName, c"Desktop");
    let size = fae_sound::RATE / 1000 * WAITS * WIDTH;
    let wanted = PlaybackStreamParams {
        sample_spec: SOUND,
        channel_map: ChannelMap::stereo(),
        sink_name: Some(DEFAULT_SINK.to_owned()),
        buffer_attr: BufferAttr {
            max_length: u32::MAX,
            target_length: size,
            pre_buffering: u32::MAX,
            minimum_request_length: u32::MAX,
            ..BufferAttr::default()
        },
        flags: StreamFlags {
            adjust_latency: true,
            ..Default::default()
        },
        props,
        ..PlaybackStreamParams::default()
    };
    let from = Ends(Arc::clone(&source));
    let mut sound = Vec::new();
    let more = move |bytes: &mut [u8]| {
        sound.resize(bytes.len() / WIDTH as usize, [0.0; 2]);
        from.0.take(&mut sound);
        let samples = sound.as_flattened().iter();
        for (bytes, sample) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(samples) {
            bytes.copy_from_slice(&sample.to_le_bytes());
        }
        sound.len() * WIDTH as usize
    };
    let stream = client.create_playback_stream(wanted, more.as_playback_source());
    let stream = pollster::block_on(stream)?;
    let output = Output {
        _stream: stream,
        _client: client,
    };
    Ok((source, output))
}
