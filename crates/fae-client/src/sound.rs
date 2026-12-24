//! Plays the desktop's sound.

use fae_sound::{Decoder, Playing, Sample};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(all(unix, not(target_os = "macos")))]
#[path = "sound/linux.rs"]
mod output;
#[cfg(any(target_os = "macos", windows))]
#[path = "sound/native.rs"]
mod output;

/// After this long without sound, the computer's speakers aren't needed.
const PAUSE: Duration = Duration::from_secs(5);

/// How long to wait after they couldn't be used. Someone may plug in others.
const RETRY: Duration = Duration::from_secs(2);

/// One packet, and its number.
type Packet = (u64, Vec<u8>);

/// What the computer's speakers ask for more, from any thread.
struct Source {
    playing: Mutex<Playing>,
    /// They can't be used any more.
    is_broken: AtomicBool,
}

impl Source {
    fn new(rate: u32) -> Arc<Self> {
        Arc::new(Self {
            playing: Mutex::new(Playing::new(rate)),
            is_broken: AtomicBool::new(false),
        })
    }

    fn take(&self, sound: &mut [Sample]) {
        self.playing.lock().expect("nothing panics").take(sound);
    }

    fn put(&self, number: u64, sound: &[Sample; fae_sound::FRAME]) {
        let mut playing = self.playing.lock().expect("nothing panics");
        playing.put(number, sound);
    }

    fn stop(&self) {
        self.is_broken.store(true, Ordering::Relaxed);
    }
}

/// Starts to play what arrives. It ends when nothing more can arrive.
pub fn start() -> std::io::Result<Sender<Packet>> {
    let (to, packets) = channel();
    std::thread::Builder::new()
        .name("sound".into())
        .spawn(move || while play(&packets) {})?;
    Ok(to)
}

/// Plays until there is a pause or a problem. Returns whether to go on after that.
fn play(packets: &Receiver<Packet>) -> bool {
    let Ok(first) = packets.recv() else {
        return false;
    };
    let mut decoder = match Decoder::new() {
        Ok(decoder) => decoder,
        Err(reason) => {
            eprintln!("Can't play sound: {reason}");
            return false;
        }
    };
    // Without speakers everything else goes on.
    let Ok((source, _output)) = output::open() else {
        std::thread::sleep(RETRY);
        // Nobody needs what has come meanwhile.
        while packets.try_recv().is_ok() {}
        return true;
    };
    let mut next = Ok(first);
    loop {
        match next {
            Ok((number, packet)) => {
                if let Some(sound) = decoder.decode(&packet) {
                    source.put(number, &sound);
                }
            }
            Err(RecvTimeoutError::Timeout) => return true,
            Err(RecvTimeoutError::Disconnected) => return false,
        }
        if source.is_broken.load(Ordering::Relaxed) {
            return true;
        }
        next = packets.recv_timeout(PAUSE);
    }
}
