//! Records what the speakers of the person's own sound server play, PulseAudio or PipeWire.

use fae_sound::{FRAME, RATE, Sample};
use pulseaudio::protocol::stream::{BufferAttr, StreamFlags};
use pulseaudio::protocol::{
    ChannelMap, DEFAULT_SINK, Prop, Props, RecordStreamParams, SampleFormat, SampleSpec,
};
use pulseaudio::{Client, ClientError, RecordStream};
use std::error::Error;
use std::ffi::CString;
use std::os::unix::net::UnixStream;

/// Two channels with four bytes each.
const WIDTH: usize = 8;

/// It records until it is dropped.
pub struct Recording {
    _stream: RecordStream,
    client: Client,
    source: Option<CString>,
}

impl Recording {
    /// Whether these are still the speakers that apps play to.
    pub fn is_current(&mut self) -> Result<bool, Box<dyn Error>> {
        Ok(monitor(&self.client)? == self.source)
    }
}

/// What records the speakers.
fn monitor(client: &Client) -> Result<Option<CString>, ClientError> {
    let speakers = client.sink_info_by_name(DEFAULT_SINK.to_owned());
    pollster::block_on(speakers).map(|speakers| speakers.monitor_source_name)
}

/// Gives what the speakers play to `more`.
pub fn record_speakers(
    mut more: impl FnMut(Vec<Sample>) + Send + 'static,
) -> Result<Recording, Box<dyn Error>> {
    let client = connect()?;
    let source = monitor(&client)?;
    let mut props = Props::new();
    props.set(Prop::MediaName, c"Desktop");
    let wanted = RecordStreamParams {
        sample_spec: SampleSpec {
            format: SampleFormat::Float32Le,
            channels: 2,
            sample_rate: RATE,
        },
        channel_map: ChannelMap::stereo(),
        source_name: source.clone(),
        buffer_attr: BufferAttr {
            max_length: u32::MAX,
            fragment_size: (FRAME * WIDTH) as u32,
            ..BufferAttr::default()
        },
        flags: StreamFlags {
            adjust_latency: true,
            ..StreamFlags::default()
        },
        props,
        ..RecordStreamParams::default()
    };
    let more = move |bytes: &[u8]| {
        let samples = bytes.as_chunks::<WIDTH>().0.iter();
        let samples = samples.map(|sample| {
            let [left, right] = [0, 4].map(|at| sample[at..at + 4].try_into().unwrap_or_default());
            [f32::from_le_bytes(left), f32::from_le_bytes(right)]
        });
        more(samples.collect());
    };
    let stream = pollster::block_on(client.create_record_stream(wanted, more))?;
    Ok(Recording {
        _stream: stream,
        client,
        source,
    })
}

fn connect() -> Result<Client, ClientError> {
    let place = pulseaudio::socket_path_from_env().ok_or(ClientError::ServerUnavailable)?;
    // It knows its own person without a cookie, but it needs one of the right length.
    let cookie = pulseaudio::cookie_path_from_env().and_then(|path| std::fs::read(path).ok());
    let cookie = cookie.unwrap_or_else(|| vec![0; 256]);
    Client::new_unix(c"Fae", UnixStream::connect(place)?, Some(cookie))
}
