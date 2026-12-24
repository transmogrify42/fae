//! Plays the desktop's sound, and records for its apps.

use crate::device::{Using, Wanted};
use crate::session::Remote;
use fae_protocol::ToServer;
use fae_sound::{Decoder, Encoder, FRAME, Playing, RATE, Resampler, Sample};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(all(unix, not(target_os = "macos")))]
#[path = "sound/linux.rs"]
mod system;
#[cfg(any(target_os = "macos", windows))]
#[path = "sound/native.rs"]
mod system;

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

    fn put(&self, number: u64, sound: &[Sample; FRAME]) {
        let mut playing = self.playing.lock().expect("nothing panics");
        playing.put(number, sound);
    }

    fn stop(&self) {
        self.is_broken.store(true, Ordering::Relaxed);
    }
}

/// Where sound goes: that of the desktop, or that of a recording while someone watches one.
#[derive(Clone)]
pub struct Speakers {
    packets: Sender<Packet>,
    is_taken: Arc<AtomicBool>,
}

impl Speakers {
    pub fn new() -> std::io::Result<Self> {
        Ok(Self {
            packets: start()?,
            is_taken: Arc::default(),
        })
    }

    /// Doesn't play anything.
    #[cfg(test)]
    pub fn nothing() -> Self {
        Self {
            packets: channel().0,
            is_taken: Arc::default(),
        }
    }

    /// For a recording. Meanwhile the desktop is silent.
    pub fn take_over(&self, is_taken: bool) {
        self.is_taken.store(is_taken, Ordering::Relaxed);
    }

    pub fn play(&self, number: u64, packet: Vec<u8>) {
        // The thread only ends together with this.
        let _ = self.packets.send((number, packet));
    }

    pub fn play_live(&self, number: u64, packet: Vec<u8>) {
        if !self.is_taken.load(Ordering::Relaxed) {
            self.play(number, packet);
        }
    }
}

/// Starts to play what arrives. It ends when nothing more can arrive.
fn start() -> std::io::Result<Sender<Packet>> {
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
    let Ok((source, _output)) = system::play() else {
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

/// What the microphone has just heard. It ends when nothing more can come.
type Heard = Receiver<Vec<Sample>>;

/// Sends what the microphone hears to the desktop.
pub fn record(remote: Remote, on_problem: impl FnOnce() + Send + 'static) -> Using {
    let work = move |wanted: &Wanted| {
        send_voice(&remote, wanted).map_err(|reason| format!("Can't record: {reason}").into())
    };
    Using::start(work, on_problem)
}

/// Only ends with a problem, or when nobody wants it any more.
fn send_voice(remote: &Remote, wanted: &Wanted) -> Result<(), Box<dyn std::error::Error>> {
    let mut encoder = Encoder::new()?;
    let (rate, heard, _input) = system::record()?;
    let mut resampler = Resampler::new(f64::from(rate) / f64::from(RATE));
    let mut number = 0;
    while let Ok(sound) = heard.recv() {
        if !wanted.is_wanted() {
            return Ok(());
        }
        resampler.put(sound);
        while resampler.needs(FRAME) == 0 {
            let mut sound = [[0.0; 2]; FRAME];
            resampler.take(&mut sound);
            let packet = &encoder.encode(&sound);
            remote.send(ToServer::Speak { number, packet });
            number += 1;
        }
    }
    Err("the microphone is gone".into())
}
