//! Talks with one app in PulseAudio's language.

use super::format::{self, Wanted};
use super::recording::Recording;
use super::stream::{Place, Stream};
use super::{All, Mixer, describe};
use pulseaudio::protocol::{
    AuthReply, Command, CommandReply, CreatePlaybackStreamReply, CreateRecordStreamReply,
    DESCRIPTOR_SIZE, FormatEncoding, FormatInfo, LookupReply, MAX_VERSION, PlaybackStreamParams,
    Prop, Props, PulseError, RecordStreamParams, SetClientNameReply,
    SetPlaybackStreamBufferAttrReply, SetRecordStreamBufferAttrReply, StatInfo, SubscriptionEvent,
    SubscriptionMask, write_ack_message, write_command_message, write_error, write_reply_message,
};
use std::cell::Cell;
use std::ffi::CStr;
use std::io::{self, Cursor};
use std::rc::Rc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

pub use pulseaudio::protocol::{
    SubscriptionEventFacility as Facility, SubscriptionEventType as Kind,
};

/// The only place where apps can play something.
pub const SINK: u32 = 0;
pub const NAME: &CStr = c"fae";

/// What apps can record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Of the people who are connected.
    Microphone,
    /// What the desktop plays.
    Speakers,
}

impl Source {
    pub const ALL: [Self; 2] = [Self::Microphone, Self::Speakers];

    pub fn name(self) -> &'static CStr {
        match self {
            Self::Microphone => c"fae.microphone",
            Self::Speakers => c"fae.monitor",
        }
    }

    /// What people see where they choose what to record.
    pub fn description(self) -> &'static CStr {
        match self {
            Self::Microphone => c"Your microphone",
            Self::Speakers => c"What the desktop plays",
        }
    }

    /// How old the sound is, in microseconds.
    pub fn delay(self) -> u64 {
        match self {
            Self::Microphone => DELAY,
            Self::Speakers => 0,
        }
    }

    /// Without a name or number, apps mean the microphone.
    fn find(number: Option<u32>, name: Option<&CStr>) -> Result<Self, PulseError> {
        use pulseaudio::protocol::{DEFAULT_SINK, DEFAULT_SOURCE};
        let is_it = |source: &Self| match (number, name) {
            (Some(number), _) => number == *source as u32,
            (None, Some(name)) if name == DEFAULT_SOURCE => *source == Self::Microphone,
            // This also means the one that belongs to the speakers.
            (None, Some(name)) if name == DEFAULT_SINK || name == c"@DEFAULT_MONITOR@" => {
                *source == Self::Speakers
            }
            (None, Some(name)) => name == source.name(),
            (None, None) => *source == Self::Microphone,
        };
        let mut all = Self::ALL.into_iter();
        all.find(is_it).ok_or(PulseError::NoEntity)
    }
}

/// How long it takes from here to someone's ears, in microseconds, compared with a picture.
/// Players hold their pictures back for as long.
pub const DELAY: u64 = 40_000;

/// Longer names aren't shown whole.
const LONGEST_NAME: usize = 40;

/// Larger messages aren't from an app that works.
const LARGEST: usize = 16 << 20;

pub struct App {
    pub props: Props,
    version: u16,
    /// What it wants to know about.
    interests: SubscriptionMask,
    to: UnboundedSender<Vec<u8>>,
    /// How many bytes it hasn't read yet.
    waits: Rc<Cell<usize>>,
}

impl App {
    fn send(&self, write: impl FnOnce(&mut Vec<u8>)) {
        let mut message = Vec::new();
        write(&mut message);
        self.waits.set(self.waits.get() + message.len());
        // This only fails after the app has gone.
        let _ = self.to.send(message);
    }

    /// For people. Apps say this themselves.
    pub fn name(&self) -> String {
        let props = [Prop::ApplicationName, Prop::ApplicationProcessBinary];
        let mut names = props.into_iter().filter_map(|prop| {
            let name = String::from_utf8_lossy(self.props.get(prop)?);
            let name = name.chars().filter(|letter| !letter.is_control());
            let name: String = name.take(LONGEST_NAME).collect();
            (!name.trim().is_empty()).then_some(name)
        });
        names.next().unwrap_or_else(|| "An app".into())
    }

    /// Gives it what it records, unless more than `most` waits for it already.
    pub fn give(&self, recording: u32, sound: &[u8], most: usize) {
        if self.waits.get() > most {
            return;
        }
        self.send(|to| {
            // How long it is, for what, where in there, and nothing special.
            for word in [sound.len() as u32, recording, 0, 0, 0] {
                to.extend(word.to_be_bytes());
            }
            to.extend(sound);
        });
    }

    pub fn tell(&self, what: &Command) {
        self.send(|to| drop(write_command_message(to, u32::MAX, what, self.version)));
    }

    /// Answers a question that has no other answer.
    pub fn agree(&self, question: u32) {
        self.send(|to| drop(write_ack_message(to, question)));
    }

    fn refuse(&self, question: u32, reason: PulseError) {
        self.send(|to| drop(write_error(to, question, &reason)));
    }

    fn answer(&self, question: u32, answer: &impl CommandReply) {
        self.send(|to| drop(write_reply_message(to, question, answer, self.version)));
    }

    pub fn announce(&self, facility: Facility, kind: Kind, number: u32) {
        let interest = SubscriptionMask::from_bits_truncate(1 << facility as u32);
        if self.interests.contains(interest) {
            self.tell(&Command::SubscribeEvent(SubscriptionEvent {
                event_facility: facility,
                event_type: kind,
                index: Some(number),
            }));
        }
    }
}

/// Each app gets its first answer after `delay`.
pub async fn accept(listener: UnixListener, mixer: Mixer, delay: Duration) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let mixer = mixer.clone();
                tokio::task::spawn_local(async move {
                    tokio::time::sleep(delay).await;
                    let number = mixer.all().number();
                    if let Err(reason) = serve(stream, number, &mixer).await
                        && reason.kind() == io::ErrorKind::InvalidData
                    {
                        log!("An app's sound stopped: {reason}");
                    }
                    mixer.all().remove_app(number);
                });
            }
            Err(reason) => {
                log!("An app can't play sound: {reason}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

async fn serve(stream: UnixStream, number: u32, mixer: &Mixer) -> io::Result<()> {
    let (mut from, mut write) = stream.into_split();
    let (to, mut messages) = unbounded_channel::<Vec<u8>>();
    let waits = Rc::new(Cell::new(0));
    let waiting = Rc::clone(&waits);
    tokio::task::spawn_local(async move {
        while let Some(message) = messages.recv().await {
            if write.write_all(&message).await.is_err() {
                break;
            }
            waiting.set(waiting.get() - message.len());
        }
    });
    mixer.all().apps.insert(
        number,
        App {
            props: Props::new(),
            version: MAX_VERSION,
            interests: SubscriptionMask::empty(),
            to,
            waits,
        },
    );
    loop {
        let mut head = [0; DESCRIPTOR_SIZE];
        if let Err(reason) = from.read_exact(&mut head).await {
            let is_end = reason.kind() == io::ErrorKind::UnexpectedEof;
            return if is_end { Ok(()) } else { Err(reason) };
        }
        let word = |index: usize| {
            u32::from_be_bytes(
                head[index * 4..index * 4 + 4]
                    .try_into()
                    .expect("four bytes"),
            )
        };
        let (length, channel, flags) = (word(0) as usize, word(1), word(4));
        let offset = (u64::from(word(2)) << 32 | u64::from(word(3))).cast_signed();
        if length > LARGEST {
            let reason = "it sent a message that is too large";
            return Err(io::Error::new(io::ErrorKind::InvalidData, reason));
        }
        let mut body = vec![0; length];
        from.read_exact(&mut body).await?;
        let mut all = mixer.all();
        if channel == u32::MAX {
            all.handle(number, &body);
        } else {
            all.write(number, channel, flags, offset, &body);
        }
        // Whatever this was, something may play now.
        mixer.wake.notify_one();
    }
}

impl All {
    fn write(&mut self, app: u32, number: u32, flags: u32, offset: i64, sound: &[u8]) {
        let Some(stream) = self.streams.get_mut(&number).filter(|own| own.app == app) else {
            // It can have been removed just before.
            return;
        };
        let place = match flags & 0xff {
            1 => Place::At(offset),
            2 => Place::AfterPlayed(offset),
            3 => Place::AfterEnd(offset),
            _ => Place::AfterWritten(offset),
        };
        if !stream.write(place, sound) {
            self.apps[&app].tell(&Command::Overflow(number));
        }
    }

    fn handle(&mut self, app: u32, message: &[u8]) {
        let version = self.apps[&app].version;
        match Command::read_tag_prefixed(&mut Cursor::new(message), version) {
            Ok((question, command)) => {
                if let Err(reason) = self.obey(app, question, command) {
                    self.apps[&app].refuse(question, reason);
                }
            }
            Err(_) => {
                // Two numbers, each after a letter: what it wants, and its question's number.
                if let Some(question) = message.get(6..10) {
                    let question = u32::from_be_bytes(question.try_into().expect("four bytes"));
                    self.apps[&app].refuse(question, PulseError::NotImplemented);
                }
            }
        }
    }

    /// Fails if that isn't possible, and the app gets the reason.
    fn obey(&mut self, number: u32, question: u32, command: Command) -> Result<(), PulseError> {
        let app = &self.apps[&number];
        match command {
            Command::Auth(theirs) => {
                let app = self.apps.get_mut(&number).expect("the app is here");
                app.version = theirs.version.min(MAX_VERSION);
                let version = app.version;
                app.answer(
                    question,
                    &AuthReply {
                        version,
                        use_memfd: false,
                        use_shm: false,
                    },
                );
                return Ok(());
            }
            Command::SetClientName(props) => {
                let app = self.apps.get_mut(&number).expect("the app is here");
                app.props = props;
                app.answer(question, &SetClientNameReply { client_id: number });
                self.announce(Facility::Client, Kind::New, number);
                return Ok(());
            }
            Command::UpdateClientProplist(_) | Command::RemoveClientProplist => {}
            Command::Subscribe(interests) => {
                self.apps
                    .get_mut(&number)
                    .expect("the app is here")
                    .interests = interests;
            }

            Command::CreatePlaybackStream(wanted) => {
                return self.create(number, question, &wanted);
            }
            Command::CreateRecordStream(wanted) => {
                return self.create_recording(number, question, &wanted);
            }
            Command::DeleteRecordStream(recording) => {
                self.recording(recording, Some(number))?;
                self.remove_recording(recording);
            }
            Command::KillSourceOutput(recording) => {
                let removed = self.remove_recording(recording);
                let removed = removed.ok_or(PulseError::NoEntity)?;
                if let Some(app) = self.apps.get(&removed.app) {
                    app.tell(&Command::RecordStreamKilled(recording));
                }
            }
            Command::CorkRecordStream(what) => {
                let recording = self.recording(what.channel, Some(number))?;
                recording.is_corked = what.cork;
                self.announce(Facility::SourceOutput, Kind::Changed, what.channel);
            }
            Command::FlushRecordStream(recording) => {
                self.recording(recording, Some(number))?.flush();
            }
            Command::SetRecordStreamName(what) => {
                self.recording(what.index, Some(number))?.name = what.name;
                self.announce(Facility::SourceOutput, Kind::Changed, what.index);
            }
            Command::UpdateRecordStreamProplist(what) => {
                self.recording(what.index, Some(number))?;
            }
            Command::RemoveRecordStreamProplist(recording) => {
                self.recording(recording, Some(number))?;
            }
            Command::UpdateRecordStreamSampleRate(what) => {
                self.recording(what.index, Some(number))?
                    .set_rate(what.sample_rate);
            }
            Command::SetRecordStreamBufferAttr(what) => {
                let recording = self.recording(what.index, Some(number))?;
                recording.set_buffer(what.buffer_attr);
                let answer = SetRecordStreamBufferAttrReply {
                    buffer_attr: recording.buffer,
                    configured_source_latency: recording.source.delay(),
                };
                self.apps[&number].answer(question, &answer);
                return Ok(());
            }
            Command::GetRecordLatency(what) => {
                let recording = self.recording(what.channel, Some(number))?;
                let answer = describe::recording_latency(recording, &what);
                self.apps[&number].answer(question, &answer);
                return Ok(());
            }
            Command::MoveSourceOutput(what) => {
                let source = Source::find(what.device_index, what.device_name.as_deref())?;
                let recording = what.index.ok_or(PulseError::Invalid)?;
                self.recording(recording, None)?.source = source;
                self.announce(Facility::SourceOutput, Kind::Changed, recording);
            }
            Command::DeletePlaybackStream(stream) => {
                self.stream(stream, Some(number))?;
                self.remove_stream(stream);
            }
            Command::KillSinkInput(stream) => {
                let removed = self.remove_stream(stream).ok_or(PulseError::NoEntity)?;
                if let Some(app) = self.apps.get(&removed.app) {
                    app.tell(&Command::PlaybackStreamKilled(stream));
                }
            }
            Command::DrainPlaybackStream(stream) => {
                let stream = self.stream(stream, Some(number))?;
                if stream.waits() > 0 || stream.is_playing {
                    // The answer comes when all of it has been played.
                    stream.drains = Some(question);
                    return Ok(());
                }
            }
            Command::CorkPlaybackStream(what) => {
                let stream = self.stream(what.channel, Some(number))?;
                stream.is_corked = what.cork;
                self.announce(Facility::SinkInput, Kind::Changed, what.channel);
            }
            Command::FlushPlaybackStream(stream) => {
                let channel = stream;
                let stream = self.stream(stream, Some(number))?;
                stream.flush();
                if let Some(length) = stream.wants() {
                    let more = pulseaudio::protocol::Request { channel, length };
                    self.apps[&number].tell(&Command::Request(more));
                }
            }
            Command::TriggerPlaybackStream(stream) => {
                self.stream(stream, Some(number))?.is_playing = true;
            }
            Command::PrebufPlaybackStream(stream) => {
                self.stream(stream, Some(number))?.is_playing = false;
            }
            Command::SetPlaybackStreamName(what) => {
                self.stream(what.index, Some(number))?.name = what.name;
                self.announce(Facility::SinkInput, Kind::Changed, what.index);
            }
            Command::UpdatePlaybackStreamProplist(what) => {
                self.stream(what.index, Some(number))?;
            }
            Command::RemovePlaybackStreamProplist(stream) => {
                self.stream(stream, Some(number))?;
            }
            Command::UpdatePlaybackStreamSampleRate(what) => {
                self.stream(what.index, Some(number))?
                    .set_rate(what.sample_rate);
            }
            Command::SetPlaybackStreamBufferAttr(what) => {
                let stream = self.stream(what.index, Some(number))?;
                stream.set_buffer(what.buffer_attr);
                let answer = SetPlaybackStreamBufferAttrReply {
                    buffer_attr: stream.buffer,
                    configured_sink_latency: DELAY,
                };
                self.apps[&number].answer(question, &answer);
                return Ok(());
            }
            Command::GetPlaybackLatency(what) => {
                let stream = self.stream(what.channel, Some(number))?;
                let answer = describe::playback_latency(stream, &what);
                self.apps[&number].answer(question, &answer);
                return Ok(());
            }

            Command::GetServerInfo => {
                app.answer(question, &describe::server());
                return Ok(());
            }
            Command::GetSinkInfo(what) => {
                is_sink(what.index, what.name.as_deref())?;
                app.answer(question, &self.sink());
                return Ok(());
            }
            Command::GetSinkInfoList => {
                app.answer(question, &vec![self.sink()]);
                return Ok(());
            }
            Command::LookupSink(name) => {
                is_sink(None, Some(&name))?;
                app.answer(question, &LookupReply(SINK));
                return Ok(());
            }
            Command::GetSinkInputInfo(stream) => {
                let info = describe::stream(
                    stream,
                    self.streams.get(&stream).ok_or(PulseError::NoEntity)?,
                );
                app.answer(question, &info);
                return Ok(());
            }
            Command::GetSinkInputInfoList => {
                let streams = self.streams.iter();
                let streams = streams.map(|(number, stream)| describe::stream(*number, stream));
                app.answer(question, &streams.collect::<Vec<_>>());
                return Ok(());
            }
            Command::GetClientInfo(client) => {
                let about = self.apps.get(&client).ok_or(PulseError::NoEntity)?;
                app.answer(question, &describe::client(client, about));
                return Ok(());
            }
            Command::GetClientInfoList => {
                let apps = self.apps.iter();
                let apps = apps.map(|(number, app)| describe::client(*number, app));
                app.answer(question, &apps.collect::<Vec<_>>());
                return Ok(());
            }
            Command::GetSourceInfoList => {
                let sources = Source::ALL.map(|source| self.source(source));
                app.answer(question, &sources.to_vec());
                return Ok(());
            }
            Command::GetSourceInfo(what) => {
                let source = Source::find(what.index, what.name.as_deref())?;
                app.answer(question, &self.source(source));
                return Ok(());
            }
            Command::LookupSource(name) => {
                let source = Source::find(None, Some(&name))?;
                app.answer(question, &LookupReply(source as u32));
                return Ok(());
            }
            Command::GetSourceOutputInfo(number) => {
                let recording = self.recordings.get(&number).ok_or(PulseError::NoEntity)?;
                app.answer(question, &describe::recording(number, recording));
                return Ok(());
            }
            Command::GetSourceOutputInfoList => {
                let recordings = self.recordings.iter();
                let recordings = recordings.map(|(number, own)| describe::recording(*number, own));
                app.answer(question, &recordings.collect::<Vec<_>>());
                return Ok(());
            }
            Command::GetModuleInfoList => {
                app.answer(question, &Vec::<pulseaudio::protocol::ModuleInfo>::new());
                return Ok(());
            }
            Command::GetCardInfoList => {
                app.answer(question, &Vec::<pulseaudio::protocol::CardInfo>::new());
                return Ok(());
            }
            Command::GetSampleInfoList => {
                app.answer(question, &Vec::<pulseaudio::protocol::SampleInfo>::new());
                return Ok(());
            }
            Command::Stat => {
                app.answer(question, &StatInfo::default());
                return Ok(());
            }

            Command::SetSinkVolume(what) => {
                is_sink(what.device_index, what.device_name.as_deref())?;
                self.speakers.volume = what.volume;
                self.announce(Facility::Sink, Kind::Changed, SINK);
            }
            Command::SetSinkMute(what) => {
                is_sink(what.device_index, what.device_name.as_deref())?;
                self.speakers.is_muted = what.mute;
                self.announce(Facility::Sink, Kind::Changed, SINK);
            }
            Command::SetSinkInputVolume(what) => {
                self.stream(what.index, None)?.volume = what.volume;
                self.announce(Facility::SinkInput, Kind::Changed, what.index);
            }
            Command::SetSinkInputMute(what) => {
                self.stream(what.index, None)?.is_muted = what.mute;
                self.announce(Facility::SinkInput, Kind::Changed, what.index);
            }
            Command::SetSourceVolume(what) => {
                // What the desktop plays is as loud as its speakers.
                if Source::find(what.device_index, what.device_name.as_deref())?
                    == Source::Microphone
                {
                    self.microphone.volume = what.volume;
                    self.announce(Facility::Source, Kind::Changed, Source::Microphone as u32);
                }
            }
            Command::SetSourceMute(what) => {
                if Source::find(what.device_index, what.device_name.as_deref())?
                    == Source::Microphone
                {
                    self.microphone.is_muted = what.mute;
                    self.announce(Facility::Source, Kind::Changed, Source::Microphone as u32);
                }
            }
            Command::SetSourceOutputVolume(what) => {
                self.recording(what.index, None)?.volume = what.volume;
                self.announce(Facility::SourceOutput, Kind::Changed, what.index);
            }
            Command::SetSourceOutputMute(what) => {
                self.recording(what.index, None)?.is_muted = what.mute;
                self.announce(Facility::SourceOutput, Kind::Changed, what.index);
            }
            Command::SetDefaultSource(name) => drop(Source::find(None, Some(&name))?),
            Command::SetDefaultSink(name) => is_sink(None, Some(&name))?,
            // Apps then play such a sound themselves.
            Command::PlaySample(_)
            | Command::GetModuleInfo(_)
            | Command::GetSampleInfo(_)
            | Command::GetCardInfo(_) => return Err(PulseError::NoEntity),
            Command::Extension(_) => return Err(PulseError::NoExtension),
            _ => return Err(PulseError::NotSupported),
        }
        self.apps[&number].agree(question);
        Ok(())
    }

    /// With `app`, only one of its own.
    fn stream(&mut self, number: u32, app: Option<u32>) -> Result<&mut Stream, PulseError> {
        let stream = self.streams.get_mut(&number);
        let stream = stream.filter(|stream| app.is_none_or(|app| stream.app == app));
        stream.ok_or(PulseError::NoEntity)
    }

    fn recording(&mut self, number: u32, app: Option<u32>) -> Result<&mut Recording, PulseError> {
        let recording = self.recordings.get_mut(&number);
        let recording = recording.filter(|own| app.is_none_or(|app| own.app == app));
        recording.ok_or(PulseError::NoEntity)
    }

    fn create(
        &mut self,
        app: u32,
        question: u32,
        wanted: &PlaybackStreamParams,
    ) -> Result<(), PulseError> {
        let (spec, map) = format::choose(&Wanted {
            spec: wanted.sample_spec,
            map: wanted.channel_map,
            formats: &wanted.formats,
            flags: wanted.flags,
        })
        .ok_or(PulseError::NotSupported)?;
        let mut stream = Stream::new(app, spec, map, wanted.buffer_attr);
        if let Some(volume) = wanted.cvolume {
            stream.volume = volume;
        }
        stream.name = name(&wanted.props).unwrap_or(c"Sound").to_owned();
        stream.props = wanted.props.clone();
        stream.is_muted = wanted.flags.start_muted == Some(true);
        stream.is_corked = wanted.flags.start_corked;
        let number = self.number();
        self.apps[&app].answer(
            question,
            &CreatePlaybackStreamReply {
                channel: number,
                stream_index: number,
                requested_bytes: stream.buffer.target_length,
                buffer_attr: stream.buffer,
                sample_spec: spec,
                channel_map: map,
                stream_latency: DELAY,
                sink_index: SINK,
                sink_name: Some(NAME.into()),
                suspended: false,
                format: FormatInfo::new(FormatEncoding::Pcm),
            },
        );
        self.streams.insert(number, stream);
        self.announce(Facility::SinkInput, Kind::New, number);
        Ok(())
    }

    fn create_recording(
        &mut self,
        app: u32,
        question: u32,
        wanted: &RecordStreamParams,
    ) -> Result<(), PulseError> {
        let source = Source::find(wanted.source_index, wanted.source_name.as_deref())?;
        let (spec, map) = format::choose(&Wanted {
            spec: wanted.sample_spec,
            map: wanted.channel_map,
            formats: &wanted.formats,
            flags: wanted.flags,
        })
        .ok_or(PulseError::NotSupported)?;
        let mut recording = Recording::new(app, source, spec, map, wanted.flags.peak_detect);
        recording.set_buffer(wanted.buffer_attr);
        if let Some(volume) = wanted.cvolume {
            recording.volume = volume;
        }
        recording.name = name(&wanted.props).unwrap_or(c"Recording").to_owned();
        recording.props = wanted.props.clone();
        recording.is_muted = wanted.flags.start_muted == Some(true);
        recording.is_corked = wanted.flags.start_corked;
        let number = self.number();
        self.apps[&app].answer(
            question,
            &CreateRecordStreamReply {
                channel: number,
                stream_index: number,
                buffer_attr: recording.buffer,
                sample_spec: spec,
                channel_map: map,
                stream_latency: source.delay(),
                sink_index: source as u32,
                sink_name: Some(source.name().into()),
                suspended: false,
                format: FormatInfo::new(FormatEncoding::Pcm),
            },
        );
        self.recordings.insert(number, recording);
        self.announce(Facility::SourceOutput, Kind::New, number);
        Ok(())
    }
}

/// What someone sees next to its volume.
fn name(props: &Props) -> Option<&CStr> {
    let name = props.get(Prop::MediaName)?;
    CStr::from_bytes_until_nul(name).ok()
}

/// Fails for a name or number that isn't ours. Without either, apps mean the usual one.
fn is_sink(number: Option<u32>, name: Option<&CStr>) -> Result<(), PulseError> {
    let is_ours = match (number, name) {
        (Some(number), _) => number == SINK,
        (None, Some(name)) => name == NAME || name == pulseaudio::protocol::DEFAULT_SINK,
        (None, None) => true,
    };
    if is_ours {
        Ok(())
    } else {
        Err(PulseError::NoEntity)
    }
}
