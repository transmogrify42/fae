//! Plays the desktop's sound and the voices of a call, and records for both.

use crate::device::{Using, Wanted};
use crate::session::Remote;
use fae_protocol::ToServer;
use fae_sound::{Decoder, Encoder, FRAME, Playing, RATE, Resampler, Sample};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use voice::{Cleaner, Played};

#[cfg(all(unix, not(target_os = "macos")))]
#[path = "sound/linux.rs"]
mod system;
#[cfg(any(target_os = "macos", windows))]
#[path = "sound/native.rs"]
mod system;
#[path = "sound/voice.rs"]
mod voice;

/// After this long without sound, the computer's speakers aren't needed.
const PAUSE: Duration = Duration::from_secs(5);

/// How long to wait after they couldn't be used. Someone may plug in others.
const RETRY: Duration = Duration::from_secs(2);

/// Sounds that can play at the same time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    Desktop,
    Call,
    /// The voices of a call, in a recording.
    RecordedCall,
}

const LANES: usize = 3;

/// One packet, and its number.
type Packet = (Lane, u64, Vec<u8>);

/// What the computer's speakers ask for more, from any thread.
struct Source {
    playing: Mutex<Mixed>,
    rate: u32,
    /// For the microphones, which hear it too.
    played: Arc<Played>,
    /// They can't be used any more.
    is_broken: AtomicBool,
}

struct Mixed {
    lanes: [Playing; LANES],
    /// The next sound of one of them.
    part: Vec<Sample>,
}

impl Source {
    fn new(rate: u32, played: Arc<Played>) -> Arc<Self> {
        Arc::new(Self {
            playing: Mutex::new(Mixed {
                lanes: std::array::from_fn(|_| Playing::new(rate)),
                part: Vec::new(),
            }),
            rate,
            played,
            is_broken: AtomicBool::new(false),
        })
    }

    fn take(&self, sound: &mut [Sample]) {
        let mut mixed = self.playing.lock().expect("nothing panics");
        let Mixed { lanes, part } = &mut *mixed;
        sound.fill([0.0; 2]);
        part.resize(sound.len(), [0.0; 2]);
        for lane in lanes {
            lane.take(part);
            for (all, one) in sound.iter_mut().zip(&*part) {
                *all = [all[0] + one[0], all[1] + one[1]];
            }
        }
        for sample in &mut *sound {
            *sample = sample.map(|one| one.clamp(-1.0, 1.0));
        }
        self.played.tell(self.rate, sound);
    }

    fn put(&self, lane: Lane, number: u64, sound: &[Sample; FRAME]) {
        let mut playing = self.playing.lock().expect("nothing panics");
        playing.lanes[lane as usize].put(number, sound);
    }

    fn stop(&self) {
        self.is_broken.store(true, Ordering::Relaxed);
    }
}

/// Where sound goes: that of a call, and that of the desktop, or of a recording while someone watches
/// one.
#[derive(Clone)]
pub struct Speakers {
    packets: Sender<Packet>,
    is_taken: Arc<AtomicBool>,
    played: Arc<Played>,
}

impl Speakers {
    pub fn new() -> std::io::Result<Self> {
        let played = Arc::default();
        Ok(Self {
            packets: start(Arc::clone(&played))?,
            is_taken: Arc::default(),
            played,
        })
    }

    /// Doesn't play anything.
    #[cfg(test)]
    pub fn nothing() -> Self {
        Self {
            packets: channel().0,
            is_taken: Arc::default(),
            played: Arc::default(),
        }
    }

    /// For a recording. Meanwhile the desktop is silent.
    pub fn take_over(&self, is_taken: bool) {
        self.is_taken.store(is_taken, Ordering::Relaxed);
    }

    pub fn play(&self, lane: Lane, number: u64, packet: Vec<u8>) {
        // The thread only ends together with this.
        let _ = self.packets.send((lane, number, packet));
    }

    pub fn play_live(&self, lane: Lane, number: u64, packet: Vec<u8>) {
        if lane == Lane::Call || !self.is_taken.load(Ordering::Relaxed) {
            self.play(lane, number, packet);
        }
    }
}

/// Starts to play what arrives. It ends when nothing more can arrive.
fn start(played: Arc<Played>) -> std::io::Result<Sender<Packet>> {
    let (to, packets) = channel();
    std::thread::Builder::new()
        .name("sound".into())
        .spawn(move || while play(&packets, &played) {})?;
    Ok(to)
}

/// Plays until there is a pause or a problem. Returns whether to go on after that.
fn play(packets: &Receiver<Packet>, played: &Arc<Played>) -> bool {
    let Ok(first) = packets.recv() else {
        return false;
    };
    let decoders: Result<Vec<Decoder>, _> = (0..LANES).map(|_| Decoder::new()).collect();
    let mut decoders = match decoders {
        Ok(decoders) => decoders,
        Err(reason) => {
            eprintln!("Can't play sound: {reason}");
            return false;
        }
    };
    // Without speakers everything else goes on.
    let Ok((source, _output)) = system::play(Arc::clone(played)) else {
        std::thread::sleep(RETRY);
        // Nobody needs what has come meanwhile.
        while packets.try_recv().is_ok() {}
        return true;
    };
    let mut next = Ok(first);
    loop {
        match next {
            Ok((lane, number, packet)) => {
                if let Some(sound) = decoders[lane as usize].decode(&packet) {
                    source.put(lane, number, &sound);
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

/// Who a voice is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum For {
    Apps,
    Call,
}

/// Sends what the microphone hears, without what it hears of the speakers.
pub fn record(
    whom: For,
    remote: Remote,
    speakers: &Speakers,
    on_problem: impl FnOnce() + Send + 'static,
) -> Using {
    let played = Arc::clone(&speakers.played);
    let work = move |wanted: &Wanted| {
        send_voice(whom, &remote, &played, wanted)
            .map_err(|reason| format!("Can't record: {reason}").into())
    };
    Using::start(work, on_problem)
}

/// Only ends with a problem, or when nobody wants it any more.
fn send_voice(
    whom: For,
    remote: &Remote,
    played: &Played,
    wanted: &Wanted,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut encoder = Encoder::for_voices()?;
    let mut cleaner = Cleaner::new(played);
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
            cleaner.clean(&mut sound)?;
            let packet = &encoder.encode(&sound);
            remote.send(match whom {
                For::Apps => ToServer::Speak { number, packet },
                For::Call => ToServer::Talk { number, packet },
            });
            number += 1;
        }
    }
    Err("the microphone is gone".into())
}
