//! The sound of apps that speak to PipeWire themselves. PipeWire writes it into a named pipe. Its module
//! for sound servers would be the usual way, but the one in PipeWire 1.0 crashes now and then.

use super::Mixer;
use super::stream::{Place, Stream};
use fae_sound::RATE;
use pulseaudio::protocol::{ChannelMap, SampleFormat, SampleSpec, stream::BufferAttr};
use std::fs::File;
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::unix::pipe;

/// The pipe, in the folder of the desktop. `pipewire_speakers.conf` has this name and the format too.
pub const PIPE: &str = "sound-for-pipewire";

const FORMAT: SampleSpec = SampleSpec {
    format: SampleFormat::Float32Le,
    channels: 2,
    sample_rate: RATE,
};
const MILLISECOND: u32 = RATE / 1000 * 8;

/// PipeWire writes 20 milliseconds at a time. One such part waits, in case the next is late.
const WAITS: u32 = 40 * MILLISECOND;
/// More than this is late, and lost.
const MOST: u32 = 200 * MILLISECOND;

/// If nothing follows for this long, the rest is played, even if it is too short to start by itself.
const PAUSE: Duration = Duration::from_millis(100);

pub fn stream() -> Stream {
    let buffer = BufferAttr {
        max_length: MOST,
        pre_buffering: WAITS,
        ..BufferAttr::default()
    };
    Stream::new(0, FORMAT, ChannelMap::stereo(), buffer)
}

/// Makes the pipe, which has to be there before PipeWire starts.
pub fn open(folder: &Path) -> io::Result<File> {
    let path = folder.join(PIPE);
    // From the last desktop with this number.
    let _ = std::fs::remove_file(&path);
    rustix::fs::mkfifoat(rustix::fs::CWD, &path, rustix::fs::Mode::RWXU)?;
    // It stays open while PipeWire isn't there.
    let mut options = File::options();
    options.read(true).write(true);
    options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits().cast_signed());
    options.open(&path)
}

/// Only works where the sound is served.
pub fn listen_to(pipe: File) -> io::Result<pipe::Receiver> {
    pipe::Receiver::from_file_unchecked(pipe)
}

pub async fn listen(mut from: pipe::Receiver, mixer: Mixer) {
    let mut sound = vec![0; WAITS as usize];
    loop {
        let read = if mixer.all().piped.waits() == 0 {
            from.read(&mut sound).await
        } else {
            let read = tokio::time::timeout(PAUSE, from.read(&mut sound)).await;
            let Ok(read) = read else {
                mixer.all().piped.drains = Some(0);
                mixer.wake.notify_one();
                // Until then it has been played.
                tokio::time::sleep(PAUSE).await;
                continue;
            };
            read
        };
        match read {
            Ok(count) if count > 0 => {
                let mut all = mixer.all();
                all.piped.drains = None;
                all.piped.write(Place::AfterEnd(0), &sound[..count]);
            }
            result => {
                log!("Apps can't play sound with PipeWire any more: {result:?}");
                return;
            }
        }
        mixer.wake.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fae_sound::FRAME;
    use std::io::Write;

    #[tokio::test]
    async fn what_comes_through_the_pipe_is_played_to_the_end() {
        let folder = std::env::temp_dir().join(format!("fae-piped-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut pipe = open(&folder).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        let mixer = Mixer::default();
        let from = listen_to(pipe.try_clone().unwrap()).unwrap();
        let short = [0.5_f32.to_le_bytes(); 2 * FRAME].concat();
        pipe.write_all(&short).unwrap();
        let play = async {
            // It is too short to start before it is clear that nothing follows.
            mixer.wake.notified().await;
            assert!(!mixer.all().is_active());
            mixer.wake.notified().await;
            assert!(mixer.all().is_active());
            let mut sound = [[0.0; 2]; FRAME];
            mixer.all().mix(&mut sound);
            assert_eq!(sound[FRAME / 2], [0.5; 2]);
            mixer.all().mix(&mut sound);
            assert!(!mixer.all().is_active());
        };
        tokio::select! {
            () = listen(from, mixer.clone()) => panic!("it stopped listening"),
            () = play => {}
        }
    }
}
