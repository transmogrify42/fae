//! Plays through PulseAudio, or through PipeWire, which does the same.

use super::Source;
use pulseaudio::protocol::stream::BufferAttr;
use pulseaudio::protocol::{
    ChannelMap, DEFAULT_SINK, PlaybackStreamParams, Prop, Props, SampleFormat, SampleSpec,
};
use pulseaudio::{AsPlaybackSource, Client, ClientError, PlaybackStream};
use std::os::unix::net::UnixStream;
use std::sync::Arc;

/// Two channels with four bytes each.
const WIDTH: u32 = 8;

/// How much waits there, in milliseconds. With less, small delays can be heard.
const WAITS: u32 = 30;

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

pub fn open() -> Result<(Arc<Source>, Output), ClientError> {
    let place = pulseaudio::socket_path_from_env().ok_or(ClientError::ServerUnavailable)?;
    // It knows its own person without a cookie, but it needs one of the right length.
    let cookie = pulseaudio::cookie_path_from_env().and_then(|path| std::fs::read(path).ok());
    let cookie = cookie.unwrap_or_else(|| vec![0; 256]);
    let client = Client::new_unix(c"Fae", UnixStream::connect(place)?, Some(cookie))?;
    let source = Source::new(fae_sound::RATE);
    let mut props = Props::new();
    props.set(Prop::MediaName, c"Desktop");
    let size = fae_sound::RATE / 1000 * WAITS * WIDTH;
    let wanted = PlaybackStreamParams {
        sample_spec: SampleSpec {
            format: SampleFormat::Float32Le,
            channels: 2,
            sample_rate: fae_sound::RATE,
        },
        channel_map: ChannelMap::stereo(),
        sink_name: Some(DEFAULT_SINK.to_owned()),
        buffer_attr: BufferAttr {
            max_length: u32::MAX,
            target_length: size,
            pre_buffering: u32::MAX,
            minimum_request_length: u32::MAX,
            ..BufferAttr::default()
        },
        flags: pulseaudio::protocol::stream::StreamFlags {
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
        for (bytes, sample) in bytes.chunks_exact_mut(4).zip(samples) {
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
