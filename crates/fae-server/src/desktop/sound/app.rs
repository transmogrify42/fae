//! Talks with one app in PulseAudio's language.

use super::format::{self, OURS};
use super::stream::{Place, Stream};
use super::{All, Mixer};
use pulseaudio::protocol::{
    AuthReply, ChannelMap, ClientInfo, Command, CommandReply, CreatePlaybackStreamReply,
    DESCRIPTOR_SIZE, FormatEncoding, FormatInfo, LatencyParams, LookupReply, MAX_VERSION,
    PlaybackLatency, PlaybackStreamParams, Prop, Props, PulseError, ServerInfo, SetClientNameReply,
    SetPlaybackStreamBufferAttrReply, SinkFlags, SinkInfo, SinkInputInfo, SinkState, StatInfo,
    SubscriptionEvent, SubscriptionMask, Volume, write_ack_message, write_command_message,
    write_error, write_reply_message,
};
use std::ffi::{CStr, CString};
use std::io::{self, Cursor};
use std::time::SystemTime;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

pub use pulseaudio::protocol::{
    SubscriptionEventFacility as Facility, SubscriptionEventType as Kind,
};

/// The only place where apps can play something.
const SINK: u32 = 0;
const NAME: &CStr = c"fae";

/// How long it takes from here to someone's ears, in microseconds, compared with a picture.
/// Players hold their pictures back for as long.
const DELAY: u64 = 40_000;

/// Larger messages aren't from an app that works.
const LARGEST: usize = 16 << 20;

pub struct App {
    pub props: Props,
    version: u16,
    /// What it wants to know about.
    interests: SubscriptionMask,
    to: UnboundedSender<Vec<u8>>,
}

impl App {
    fn send(&self, write: impl FnOnce(&mut Vec<u8>)) {
        let mut message = Vec::new();
        write(&mut message);
        // This only fails after the app has gone.
        let _ = self.to.send(message);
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

pub async fn accept(listener: UnixListener, mixer: Mixer) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let mixer = mixer.clone();
                tokio::task::spawn_local(async move {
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
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
        }
    }
}

async fn serve(stream: UnixStream, number: u32, mixer: &Mixer) -> io::Result<()> {
    let (mut from, mut write) = stream.into_split();
    let (to, mut messages) = unbounded_channel::<Vec<u8>>();
    tokio::task::spawn_local(async move {
        while let Some(message) = messages.recv().await {
            if write.write_all(&message).await.is_err() {
                break;
            }
        }
    });
    mixer.all().apps.insert(
        number,
        App {
            props: Props::new(),
            version: MAX_VERSION,
            interests: SubscriptionMask::empty(),
            to,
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
                let answer = latency(stream, &what);
                self.apps[&number].answer(question, &answer);
                return Ok(());
            }

            Command::GetServerInfo => {
                app.answer(question, &server());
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
                let info = describe(
                    stream,
                    self.streams.get(&stream).ok_or(PulseError::NoEntity)?,
                );
                app.answer(question, &info);
                return Ok(());
            }
            Command::GetSinkInputInfoList => {
                let streams = self.streams.iter();
                let streams = streams.map(|(number, stream)| describe(*number, stream));
                app.answer(question, &streams.collect::<Vec<_>>());
                return Ok(());
            }
            Command::GetClientInfo(client) => {
                let about = self.apps.get(&client).ok_or(PulseError::NoEntity)?;
                app.answer(question, &client_info(client, about));
                return Ok(());
            }
            Command::GetClientInfoList => {
                let apps = self.apps.iter();
                let apps = apps.map(|(number, app)| client_info(*number, app));
                app.answer(question, &apps.collect::<Vec<_>>());
                return Ok(());
            }
            Command::GetSourceInfoList => {
                app.answer(question, &Vec::<pulseaudio::protocol::SourceInfo>::new());
                return Ok(());
            }
            Command::GetSourceOutputInfoList => {
                app.answer(
                    question,
                    &Vec::<pulseaudio::protocol::SourceOutputInfo>::new(),
                );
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
                self.volume = what.volume;
                self.announce(Facility::Sink, Kind::Changed, SINK);
            }
            Command::SetSinkMute(what) => {
                is_sink(what.device_index, what.device_name.as_deref())?;
                self.is_muted = what.mute;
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
            Command::SetDefaultSink(name) => is_sink(None, Some(&name))?,
            // Apps then play such a sound themselves.
            Command::PlaySample(_)
            | Command::GetSourceInfo(_)
            | Command::LookupSource(_)
            | Command::GetSourceOutputInfo(_)
            | Command::GetModuleInfo(_)
            | Command::GetSampleInfo(_)
            | Command::GetCardInfo(_)
            | Command::CreateRecordStream(_) => return Err(PulseError::NoEntity),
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

    fn create(
        &mut self,
        app: u32,
        question: u32,
        wanted: &PlaybackStreamParams,
    ) -> Result<(), PulseError> {
        let (spec, map) = format::choose(wanted).ok_or(PulseError::NotSupported)?;
        let mut stream = Stream::new(app, spec, map, wanted.buffer_attr);
        if let Some(volume) = wanted.cvolume {
            stream.volume = volume;
        }
        let name = wanted.props.get(Prop::MediaName);
        let name = name.and_then(|name| CStr::from_bytes_until_nul(name).ok());
        stream.name = name.unwrap_or(c"Sound").to_owned();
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

    fn sink(&self) -> SinkInfo {
        let mut props = Props::new();
        props.set(Prop::DeviceDescription, DESCRIPTION);
        props.set(Prop::DeviceClass, c"sound");
        let is_playing = self.streams.values().any(|stream| stream.is_playing);
        SinkInfo {
            index: SINK,
            name: NAME.into(),
            description: Some(DESCRIPTION.into()),
            props,
            state: if is_playing {
                SinkState::Running
            } else {
                SinkState::Idle
            },
            sample_spec: OURS,
            channel_map: ChannelMap::stereo(),
            cvolume: self.volume,
            muted: self.is_muted,
            flags: SinkFlags::LATENCY | SinkFlags::DECIBEL_VOLUME,
            actual_latency: DELAY,
            configured_latency: DELAY,
            driver: Some(NAME.into()),
            base_volume: Volume::NORM,
            volume_steps: Some(65_537),
            formats: vec![FormatInfo::new(FormatEncoding::Pcm)],
            ..SinkInfo::default()
        }
    }
}

/// What people see where they choose where to play something.
const DESCRIPTION: &CStr = c"Your computer";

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

fn server() -> ServerInfo {
    let system = rustix::system::uname();
    ServerInfo {
        server_name: Some(c"Fae".into()),
        // Apps look at this to find out what they can expect.
        server_version: Some(c"15.0.0".into()),
        user_name: std::env::var("USER")
            .ok()
            .and_then(|name| CString::new(name).ok()),
        host_name: Some(system.nodename().into()),
        sample_spec: OURS,
        default_sink_name: Some(NAME.into()),
        default_source_name: None,
        channel_map: ChannelMap::stereo(),
        ..ServerInfo::default()
    }
}

fn client_info(number: u32, app: &App) -> ClientInfo {
    let name = app.props.get(Prop::ApplicationName);
    let name = name.and_then(|name| CStr::from_bytes_until_nul(name).ok());
    ClientInfo {
        index: number,
        name: name.unwrap_or(c"").into(),
        owner_module_index: None,
        driver: Some(NAME.into()),
        props: app.props.clone(),
    }
}

fn describe(number: u32, stream: &Stream) -> SinkInputInfo {
    SinkInputInfo {
        index: number,
        name: stream.name.clone(),
        owner_module_index: None,
        client_index: Some(stream.app),
        sink_index: SINK,
        sample_spec: stream.spec,
        channel_map: stream.map,
        cvolume: stream.volume,
        buffer_latency: 0,
        sink_latency: DELAY,
        resample_method: None,
        driver: Some(NAME.into()),
        props: stream.props.clone(),
        muted: stream.is_muted,
        corked: stream.is_corked,
        has_volume: true,
        volume_writable: true,
        format: FormatInfo::new(FormatEncoding::Pcm),
    }
}

fn latency(stream: &Stream, asked: &LatencyParams) -> PlaybackLatency {
    let lasts = |is_playing| {
        if stream.is_playing == is_playing {
            stream.lasts
        } else {
            0
        }
    };
    PlaybackLatency {
        sink_usec: DELAY,
        source_usec: 0,
        playing: stream.is_playing,
        local_time: asked.now,
        remote_time: SystemTime::now(),
        write_offset: stream.written,
        read_offset: stream.played,
        underrun_for: lasts(false),
        playing_for: lasts(true),
    }
}
