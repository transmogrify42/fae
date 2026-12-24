//! What one app plays.

use super::format;
use fae_sound::{RATE, Resampler, Sample};
use pulseaudio::protocol::{ChannelMap, ChannelVolume, Props, SampleSpec, stream::BufferAttr};
use std::collections::VecDeque;
use std::ffi::CString;

/// How much of an app's sound may wait here, in bytes. More doesn't fit in a message.
const MOST: usize = pulseaudio::protocol::MAX_MEMBLOCKQ_LENGTH;

/// How much waits if the app doesn't say, and how much it is asked for at least, in milliseconds.
const USUAL: usize = 200;
const LEAST: usize = 10;

pub struct Stream {
    pub app: u32,
    pub name: CString,
    pub props: Props,
    pub spec: SampleSpec,
    pub map: ChannelMap,
    pub buffer: BufferAttr,
    pub volume: ChannelVolume,
    pub is_muted: bool,
    pub is_corked: bool,
    /// Without this it waits until enough is there.
    pub is_playing: bool,
    /// The app wants to know when everything has been played. This is its question's number.
    pub drains: Option<u32>,
    /// How many bytes were played since it started, or missing since it stopped.
    pub lasts: u64,
    /// How much has been played and written, in bytes since the start.
    pub played: i64,
    pub written: i64,
    waiting: VecDeque<u8>,
    /// What the app was asked for but hasn't written yet.
    asked: usize,
    resampler: Resampler,
}

/// Where an app wants its sound to go.
#[derive(Debug, Clone, Copy)]
pub enum Place {
    /// After what it wrote last.
    AfterWritten(i64),
    /// After what is being played.
    AfterPlayed(i64),
    /// After everything.
    AfterEnd(i64),
    At(i64),
}

/// What the app has to be told after some of it was played.
#[derive(Debug, Default, PartialEq)]
pub struct News {
    pub has_started: bool,
    pub has_run_dry: bool,
    pub has_drained: Option<u32>,
    /// How many more bytes it can write.
    pub wants: Option<u32>,
}

impl Stream {
    pub fn new(app: u32, spec: SampleSpec, map: ChannelMap, buffer: BufferAttr) -> Self {
        let mut stream = Self {
            app,
            name: CString::default(),
            props: Props::new(),
            spec,
            map,
            buffer,
            volume: ChannelVolume::norm(spec.channels),
            is_muted: false,
            is_corked: false,
            is_playing: false,
            drains: None,
            lasts: 0,
            played: 0,
            written: 0,
            waiting: VecDeque::new(),
            asked: 0,
            resampler: Resampler::new(f64::from(spec.sample_rate) / f64::from(RATE)),
        };
        stream.set_buffer(buffer);
        stream.asked = stream.buffer.target_length as usize;
        stream
    }

    /// Fills in what the app leaves open, and makes the rest possible.
    pub fn set_buffer(&mut self, wanted: BufferAttr) {
        let frame = format::frame(self.spec);
        let whole = |bytes: usize| bytes / frame * frame;
        let time = |milliseconds| self.spec.sample_rate as usize * milliseconds / 1000 * frame;
        let or = |wanted: u32, usual: usize| match wanted {
            u32::MAX => usual,
            wanted => wanted as usize,
        };
        let most = whole(or(wanted.max_length, MOST).clamp(time(4 * LEAST), MOST));
        let target = whole(or(wanted.target_length, time(USUAL)).clamp(time(2 * LEAST), most));
        let step = whole(or(wanted.minimum_request_length, target / 4).clamp(frame, target / 2));
        // It would never start if it waited for more than the app is asked for.
        let first = whole(or(wanted.pre_buffering, target).min(target - step + frame));
        self.buffer = BufferAttr {
            max_length: most as u32,
            target_length: target as u32,
            pre_buffering: first as u32,
            minimum_request_length: step as u32,
            ..wanted
        };
    }

    pub fn set_rate(&mut self, rate: u32) {
        if (1000..=384_000).contains(&rate) {
            self.spec.sample_rate = rate;
            self.resampler.set_ratio(f64::from(rate) / f64::from(RATE));
        }
    }

    /// How many bytes wait.
    pub fn waits(&self) -> usize {
        self.waiting.len()
    }

    /// Returns whether all of it fits.
    pub fn write(&mut self, place: Place, sound: &[u8]) -> bool {
        self.asked = self.asked.saturating_sub(sound.len());
        let end = self.played + self.waiting.len() as i64;
        let from = match place {
            Place::AfterWritten(bytes) => self.written.saturating_add(bytes),
            Place::AfterPlayed(bytes) => self.played.saturating_add(bytes),
            Place::AfterEnd(bytes) => end.saturating_add(bytes),
            Place::At(bytes) => bytes,
        };
        self.written = from.saturating_add(sound.len() as i64);
        // What should have been heard already is lost.
        let late = self.played.saturating_sub(from).max(0);
        let Some(sound) = usize::try_from(late)
            .ok()
            .and_then(|late| sound.get(late..))
        else {
            return true;
        };
        let from = from.saturating_sub(self.played).max(0) as usize;
        let most = self.buffer.max_length as usize;
        let room = most.saturating_sub(from);
        let fits = sound.len() <= room;
        let sound = &sound[..sound.len().min(room)];
        if sound.is_empty() {
            return fits;
        }
        if self.waiting.len() < from {
            let silence = format::silence(self.spec.format);
            self.waiting.resize(from, silence);
        }
        // Apps can change what hasn't been played yet.
        let changed = (self.waiting.len() - from).min(sound.len());
        for (old, new) in self.waiting.range_mut(from..from + changed).zip(sound) {
            *old = *new;
        }
        self.waiting.extend(&sound[changed..]);
        fits
    }

    /// Forgets what waits.
    pub fn flush(&mut self) {
        self.waiting.clear();
        self.written = self.played;
        self.is_playing = false;
        self.lasts = 0;
    }

    /// Whether it has anything to do while time goes on.
    pub fn is_active(&self) -> bool {
        !self.is_corked && (self.is_playing || self.is_ready())
    }

    fn is_ready(&self) -> bool {
        let first = self.buffer.pre_buffering as usize;
        let frame = format::frame(self.spec);
        self.waiting.len() >= first.max(frame) || self.drains.is_some()
    }

    /// Adds the next sound to `mix`.
    pub fn play(&mut self, mix: &mut [Sample]) -> News {
        let mut news = News::default();
        if !self.is_active() {
            return news;
        }
        if !self.is_playing {
            self.is_playing = true;
            self.lasts = 0;
            news.has_started = true;
        }
        let frame = format::frame(self.spec);
        let needs = self.resampler.needs(mix.len());
        let count = needs.min(self.waiting.len() / frame);
        let volumes = self.volumes();
        let sound = format::take(&mut self.waiting, count, self.spec, &volumes);
        self.resampler.put(sound);
        let mut sound = vec![[0.0; 2]; mix.len()];
        self.resampler.take(&mut sound);
        for (all, own) in mix.iter_mut().zip(sound) {
            all[0] += own[0];
            all[1] += own[1];
        }
        self.played += (count * frame) as i64;
        self.lasts += (count * frame) as u64;
        if count < needs {
            news.has_drained = self.drains.take();
            // An app that doesn't want to wait at the start plays on as soon as it can.
            self.is_playing = false;
            self.lasts = 0;
            news.has_run_dry = news.has_drained.is_none();
        }
        news.wants = self.wants();
        news
    }

    /// Asks the app for more, unless that is too little to be worth it.
    pub fn wants(&mut self) -> Option<u32> {
        let waits = (self.written - self.played).max(0) as usize + self.asked;
        let missing = (self.buffer.target_length as usize).saturating_sub(waits);
        if missing < self.buffer.minimum_request_length as usize {
            return None;
        }
        self.asked += missing;
        Some(missing as u32)
    }

    fn volumes(&self) -> Vec<Sample> {
        if self.is_muted {
            return vec![[0.0; 2]; usize::from(self.spec.channels)];
        }
        let volumes = self.volume.channels();
        let volume = |index: usize| volumes.get(index).or(volumes.first());
        let ears = format::ears(&self.map).into_iter().enumerate();
        ears.map(|(index, ear)| {
            let loud = volume(index).map_or(1.0, |volume| volume.to_linear());
            ear.map(|ear| ear * loud)
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fae_sound::FRAME;
    use pulseaudio::protocol::SampleFormat;

    /// One byte for each millisecond's 48 samples would be nice, but real apps have more.
    fn stream(target: u32) -> Stream {
        let spec = SampleSpec {
            format: SampleFormat::U8,
            channels: 1,
            sample_rate: RATE,
        };
        let buffer = BufferAttr {
            target_length: target,
            max_length: u32::MAX,
            pre_buffering: u32::MAX,
            minimum_request_length: u32::MAX,
            ..BufferAttr::default()
        };
        Stream::new(1, spec, ChannelMap::mono(), buffer)
    }

    fn play(stream: &mut Stream) -> (News, Vec<Sample>) {
        let mut mix = vec![[0.0; 2]; FRAME];
        (stream.play(&mut mix), mix)
    }

    #[test]
    fn it_starts_when_enough_is_there_and_asks_for_more() {
        let mut stream = stream(1920);
        assert_eq!(stream.buffer.pre_buffering, 1441);
        assert!(stream.write(Place::AfterWritten(0), &[0xc0; 1400]));
        assert_eq!(play(&mut stream).0, News::default());
        stream.write(Place::AfterWritten(0), &[0xc0; 520]);
        let (news, mix) = play(&mut stream);
        assert!(news.has_started && !news.has_run_dry);
        assert!(news.wants.is_some_and(|wants| wants >= 480));
        assert!(mix[100..].iter().all(|sample| *sample == [0.5; 2]));
        assert_eq!(play(&mut stream).0.wants, Some(480));
        while stream.waits() > 0 {
            assert!(!stream.is_corked && stream.is_active());
            play(&mut stream);
        }
        assert!(!stream.is_active() || play(&mut stream).0.has_run_dry);
        assert!(!stream.is_active());
    }

    #[test]
    fn everything_is_heard_before_it_has_drained() {
        let mut stream = stream(9600);
        stream.write(Place::AfterWritten(0), &[0xc0; 700]);
        assert!(!stream.is_active());
        stream.drains = Some(7);
        assert_eq!(play(&mut stream).0.has_drained, None);
        assert_eq!(play(&mut stream).0.has_drained, Some(7));
        assert_eq!(stream.played, 700);
    }

    #[test]
    fn apps_can_change_what_was_not_played_yet() {
        let mut stream = stream(1920);
        stream.write(Place::At(0), &[1; 1000]);
        stream.write(Place::At(500), &[2; 100]);
        stream.write(Place::AfterWritten(0), &[3; 100]);
        assert_eq!((stream.waits(), stream.written), (1000, 700));
        assert_eq!(stream.waiting[499], 1);
        assert_eq!(stream.waiting[500], 2);
        assert_eq!(stream.waiting[600], 3);
        assert_eq!(stream.waiting[700], 1);
        stream.write(Place::AfterEnd(5), &[4; 5]);
        assert_eq!(stream.waits(), 1010);
        assert_eq!(stream.waiting[1002], 0x80);
        // Neither the past nor a far future is a problem.
        assert!(stream.write(Place::At(-100), &[5; 50]));
        assert!(!stream.write(Place::At(i64::MAX), &[5; 50]));
        assert!(stream.write(Place::AfterPlayed(i64::MIN), &[5; 50]));
        assert_eq!(stream.waits(), 1010);
    }
}
