//! The desktop's sound. Apps think that this is PulseAudio, so nothing else has to be installed or
//! running, and each desktop has its own sound.

mod app;
mod describe;
mod format;
mod recording;
mod stream;
mod voices;

use super::viewers::Viewers;
use app::{App, Facility, Kind, Source};
use fae_sound::{Encoder, FRAME, RATE, Sample};
use pulseaudio::protocol::{ChannelVolume, Command, Request, Underflow};
use recording::Recording;
use std::cell::{RefCell, RefMut};
use std::collections::BTreeMap;
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::thread::JoinHandle;
use std::time::Duration;
use stream::Stream;
use tokio::net::UnixListener;
use tokio::sync::{Notify, oneshot};
use tokio::task::LocalSet;
use tokio::time::MissedTickBehavior;
use voices::Voices;

/// How long one packet is.
const TICK: Duration = Duration::from_micros(FRAME as u64 * 1_000_000 / RATE as u64);

/// After this many silent packets, nothing is sent until there is sound again.
const HANGS_ON: u32 = 50;

/// The longest name that a socket can have.
const LONGEST: usize = 107;

/// Serves the apps until it is dropped.
pub struct Sound {
    /// What apps need in PULSE_SERVER.
    pub server: String,
    /// Both are None only while this ends.
    end: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
    /// Only if the desktop's own folder has too long a name.
    folder: Option<PathBuf>,
}

impl Sound {
    /// `folder` is one that only this person can open.
    pub fn start(folder: &Path, viewers: Viewers) -> io::Result<Self> {
        let mut path = folder.join("sound");
        let mut own_folder = None;
        if path.as_os_str().len() > LONGEST {
            let name = format!("fae-sound-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            // This fails if someone else has made it.
            std::fs::DirBuilder::new().mode(0o700).create(&folder)?;
            path = folder.join("sound");
            own_folder = Some(folder);
        }
        let _ = std::fs::remove_file(&path);
        let listener = std::os::unix::net::UnixListener::bind(&path)?;
        listener.set_nonblocking(true)?;
        let encoder = Encoder::new().map_err(io::Error::other)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (end, ending) = oneshot::channel();
        // Its own thread, because sound can't wait for anything else.
        let thread = std::thread::Builder::new()
            .name("sound".into())
            .spawn(move || {
                let tasks = LocalSet::new();
                let mixer = Mixer::default();
                tasks.spawn_local(mixer.clone().play(viewers, encoder));
                tasks.spawn_local(async move {
                    match UnixListener::from_std(listener) {
                        Ok(listener) => app::accept(listener, mixer).await,
                        Err(reason) => log!("Apps can't play sound: {reason}"),
                    }
                });
                // This only fails when the desktop ends.
                let _ = runtime.block_on(tasks.run_until(ending));
            })?;
        Ok(Self {
            server: format!("unix:{}", path.display()),
            end: Some(end),
            thread: Some(thread),
            folder: own_folder,
        })
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        drop(self.end.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if let Some(folder) = &self.folder {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

/// Everything that plays. Copies share it.
#[derive(Clone, Default)]
struct Mixer {
    all: Rc<RefCell<All>>,
    /// An app may have something to play.
    wake: Rc<Notify>,
}

struct All {
    apps: BTreeMap<u32, App>,
    streams: BTreeMap<u32, Stream>,
    recordings: BTreeMap<u32, Recording>,
    /// The next number for an app or a stream.
    next: u32,
    speakers: Loudness,
    microphone: Loudness,
}

/// How loud people have made the speakers or the microphone in the desktop.
struct Loudness {
    volume: ChannelVolume,
    is_muted: bool,
}

impl Default for Loudness {
    fn default() -> Self {
        Self {
            volume: ChannelVolume::norm(2),
            is_muted: false,
        }
    }
}

impl Loudness {
    fn apply(&self, sound: &mut [Sample; FRAME]) {
        let volumes = self.volume.channels();
        let loud = |ear: usize| match volumes.get(ear).or(volumes.first()) {
            _ if self.is_muted => 0.0,
            Some(volume) => volume.to_linear(),
            None => 1.0,
        };
        let loud = [loud(0), loud(1)];
        for sample in sound {
            for (sample, loud) in sample.iter_mut().zip(loud) {
                *sample = (*sample * loud).clamp(-1.0, 1.0);
            }
        }
    }
}

impl Default for All {
    fn default() -> Self {
        Self {
            apps: BTreeMap::new(),
            streams: BTreeMap::new(),
            recordings: BTreeMap::new(),
            next: 1,
            speakers: Loudness::default(),
            microphone: Loudness::default(),
        }
    }
}

impl Mixer {
    fn all(&self) -> RefMut<'_, All> {
        self.all.borrow_mut()
    }

    /// Mixes what the apps play, and gives it to whoever listens.
    async fn play(self, viewers: Viewers, mut encoder: Encoder) {
        let mut number = 0;
        loop {
            self.wake.notified().await;
            let mut clock = tokio::time::interval(TICK);
            clock.set_missed_tick_behavior(MissedTickBehavior::Burst);
            let mut silent = 0;
            let mut recorder = String::new();
            let mut voices = Voices::default();
            while self.all().is_active() {
                clock.tick().await;
                let now = self.all().recorder();
                if now != recorder {
                    viewers.want_microphone(&now);
                    recorder = now;
                }
                let mut sound = [[0.0; 2]; FRAME];
                self.all().mix(&mut sound);
                let mut spoken = [[0.0; 2]; FRAME];
                if !recorder.is_empty() {
                    for voice in viewers.take_voices() {
                        voices.hear(&voice);
                    }
                    spoken = voices.mix();
                }
                self.all().record(&sound, &mut spoken);
                number += 1;
                let is_silent = sound.as_flattened().iter().all(|sample| *sample == 0.0);
                silent = if is_silent { silent + 1 } else { 0 };
                if silent < HANGS_ON && viewers.has_listeners() {
                    viewers.play(number, &encoder.encode(&sound));
                }
            }
            if !recorder.is_empty() {
                viewers.want_microphone("");
            }
        }
    }
}

impl All {
    fn number(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }

    fn is_active(&self) -> bool {
        self.streams.values().any(Stream::is_active)
            || self.recordings.values().any(|own| !own.is_corked)
    }

    /// The app that needs the microphone. Empty if none does.
    fn recorder(&self) -> String {
        let mut recordings = self.recordings.values();
        let first = recordings.find(|own| own.needs_microphone());
        let app = first.and_then(|own| self.apps.get(&own.app));
        app.map(App::name).unwrap_or_default()
    }

    /// Gives the apps that record what they want.
    fn record(&mut self, played: &[Sample; FRAME], spoken: &mut [Sample; FRAME]) {
        self.microphone.apply(spoken);
        for (&number, recording) in &mut self.recordings {
            let sound = match recording.source {
                Source::Microphone => &*spoken,
                Source::Speakers => played,
            };
            let most = recording.buffer.max_length as usize;
            for part in recording.record(sound) {
                if let Some(app) = self.apps.get(&recording.app) {
                    app.give(number, &part, most);
                }
            }
        }
    }

    fn mix(&mut self, sound: &mut [Sample; FRAME]) {
        for (&number, stream) in &mut self.streams {
            let news = stream.play(sound);
            let Some(app) = self.apps.get(&stream.app) else {
                continue;
            };
            if news.has_started {
                app.tell(&Command::Started(number));
            }
            if news.has_run_dry {
                let offset = stream.played;
                let channel = number;
                app.tell(&Command::Underflow(Underflow { channel, offset }));
            }
            if let Some(question) = news.has_drained {
                app.agree(question);
            }
            if let Some(length) = news.wants {
                let channel = number;
                app.tell(&Command::Request(Request { channel, length }));
            }
        }
        self.speakers.apply(sound);
    }

    /// Tells the apps that want to know, such as a panel with the volume.
    fn announce(&self, facility: Facility, kind: Kind, number: u32) {
        for app in self.apps.values() {
            app.announce(facility, kind, number);
        }
    }

    fn remove_stream(&mut self, number: u32) -> Option<Stream> {
        let stream = self.streams.remove(&number)?;
        self.announce(Facility::SinkInput, Kind::Removed, number);
        Some(stream)
    }

    fn remove_recording(&mut self, number: u32) -> Option<Recording> {
        let recording = self.recordings.remove(&number)?;
        self.announce(Facility::SourceOutput, Kind::Removed, number);
        Some(recording)
    }

    fn remove_app(&mut self, number: u32) {
        self.apps.remove(&number);
        let own = self.streams.iter().filter(|(_, own)| own.app == number);
        for stream in own.map(|(stream, _)| *stream).collect::<Vec<_>>() {
            self.remove_stream(stream);
        }
        let own = self.recordings.iter().filter(|(_, own)| own.app == number);
        for recording in own.map(|(number, _)| *number).collect::<Vec<_>>() {
            self.remove_recording(recording);
        }
        self.announce(Facility::Client, Kind::Removed, number);
    }
}
