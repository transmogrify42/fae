//! The sound of a desktop that someone had open already. Its apps play to the person's own sound
//! server, PulseAudio or PipeWire. Fae records there what the speakers play, like any other app.

use super::TICK;
use super::packets::Packets;
use crate::desktop::viewers::Viewers;
use fae_sound::{Encoder, FRAME, Playing, RATE, Sample};
use pulseaudio::protocol::stream::{BufferAttr, StreamFlags};
use pulseaudio::protocol::{
    ChannelMap, DEFAULT_SINK, Prop, Props, RecordStreamParams, SampleFormat, SampleSpec,
};
use pulseaudio::{Client, ClientError};
use std::error::Error;
use std::io;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Two channels with four bytes each.
const WIDTH: usize = 8;

/// PulseAudio's parts were up to 15 ms late.
const RESERVE: usize = FRAME * 5 / 2;

/// How often to look whether someone wants to listen, and whether the speakers are others now.
const LOOK: Duration = Duration::from_millis(500);

/// How long to wait before trying again.
const PAUSE: Duration = Duration::from_secs(5);

/// Listens until it is dropped.
pub struct Listening {
    /// Both are None only while this ends.
    end: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Listening {
    pub fn start(viewers: Viewers) -> io::Result<Self> {
        let encoder = Encoder::new().map_err(io::Error::other)?;
        let packets = Packets::new(viewers.clone(), encoder);
        let (end, ending) = channel();
        let thread = std::thread::Builder::new()
            .name("sound".into())
            .spawn(move || run(&viewers, packets, &ending))?;
        Ok(Self {
            end: Some(end),
            thread: Some(thread),
        })
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        drop(self.end.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Returns whether to go on.
fn wait(ending: &Receiver<()>, time: Duration) -> bool {
    ending.recv_timeout(time) == Err(RecvTimeoutError::Timeout)
}

fn run(viewers: &Viewers, mut packets: Packets, ending: &Receiver<()>) {
    // Many computers have no sound. Once is enough to say so.
    let mut has_said = false;
    while wait(ending, LOOK) {
        if !viewers.has_listeners() {
            continue;
        }
        match listen(viewers, &mut packets, ending) {
            Ok(()) => has_said = false,
            Err(reason) => {
                if !has_said {
                    log!("Can't hear what this computer plays: {reason}");
                    has_said = true;
                }
                if !wait(ending, PAUSE) {
                    return;
                }
            }
        }
    }
}

/// Passes on what the speakers play, until nobody listens or there are others.
fn listen(
    viewers: &Viewers,
    packets: &mut Packets,
    ending: &Receiver<()>,
) -> Result<(), Box<dyn Error>> {
    let client = connect()?;
    let monitor = || {
        let speakers = client.sink_info_by_name(DEFAULT_SINK.to_owned());
        pollster::block_on(speakers).map(|speakers| speakers.monitor_source_name)
    };
    let now = monitor()?;
    let mut props = Props::new();
    props.set(Prop::MediaName, c"Desktop");
    let wanted = RecordStreamParams {
        sample_spec: SampleSpec {
            format: SampleFormat::Float32Le,
            channels: 2,
            sample_rate: RATE,
        },
        channel_map: ChannelMap::stereo(),
        source_name: now.clone(),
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
    // The server gives it in uneven parts, but only once something plays. Viewers would hear
    // that as gaps.
    let playing = Playing::new(RATE).with_reserve(RESERVE);
    let playing = Arc::new(Mutex::new(playing));
    let heard = Arc::clone(&playing);
    let mut number = 0;
    let mut waiting: Vec<Sample> = Vec::new();
    let more = move |bytes: &[u8]| {
        let samples = bytes.as_chunks::<WIDTH>().0.iter();
        waiting.extend(samples.map(|sample| {
            let [left, right] = [0, 4].map(|at| sample[at..at + 4].try_into().unwrap_or_default());
            [f32::from_le_bytes(left), f32::from_le_bytes(right)]
        }));
        let (whole, rest) = waiting.as_chunks::<FRAME>();
        let mut playing = heard.lock().expect("nothing panics with it");
        for sound in whole {
            playing.put(number, sound);
            number += 1;
        }
        waiting = rest.to_vec();
    };
    let _stream = pollster::block_on(client.create_record_stream(wanted, more))?;
    let mut next = Instant::now();
    let mut look_at = next + LOOK;
    while wait(ending, next.saturating_duration_since(Instant::now())) {
        next += TICK;
        let mut sound = [[0.0; 2]; FRAME];
        let playing = playing.lock();
        playing.expect("nothing panics with it").take(&mut sound);
        packets.send(&sound);
        if look_at <= next {
            look_at = next + LOOK;
            if !viewers.has_listeners() || monitor()? != now {
                break;
            }
        }
    }
    Ok(())
}

fn connect() -> Result<Client, ClientError> {
    let place = pulseaudio::socket_path_from_env().ok_or(ClientError::ServerUnavailable)?;
    // It knows its own person without a cookie, but it needs one of the right length.
    let cookie = pulseaudio::cookie_path_from_env().and_then(|path| std::fs::read(path).ok());
    let cookie = cookie.unwrap_or_else(|| vec![0; 256]);
    Client::new_unix(c"Fae", UnixStream::connect(place)?, Some(cookie))
}
