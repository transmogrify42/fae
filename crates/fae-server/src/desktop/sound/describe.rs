//! How apps see the desktop's speakers, its microphone, and each other.

use super::All;
use super::app::{App, DELAY, NAME, SINK, Source};
use super::format::OURS;
use super::recording::Recording;
use super::stream::Stream;
use pulseaudio::protocol::{
    ChannelMap, ClientInfo, FormatEncoding, FormatInfo, LatencyParams, PlaybackLatency, Prop,
    Props, RecordLatency, ServerInfo, SinkFlags, SinkInfo, SinkInputInfo, SinkState, SourceFlags,
    SourceInfo, SourceOutputInfo, SourceState, Volume,
};
use std::ffi::{CStr, CString};
use std::time::SystemTime;

/// What people see where they choose where to play something.
const OUTPUT: &CStr = c"Your computer";

impl All {
    pub fn sink(&self) -> SinkInfo {
        let mut props = Props::new();
        props.set(Prop::DeviceDescription, OUTPUT);
        props.set(Prop::DeviceClass, c"sound");
        let is_playing = self.streams.values().any(|stream| stream.is_playing);
        SinkInfo {
            index: SINK,
            name: NAME.into(),
            description: Some(OUTPUT.into()),
            props,
            state: if is_playing {
                SinkState::Running
            } else {
                SinkState::Idle
            },
            sample_spec: OURS,
            channel_map: ChannelMap::stereo(),
            cvolume: self.speakers.volume,
            muted: self.speakers.is_muted,
            flags: SinkFlags::LATENCY | SinkFlags::DECIBEL_VOLUME,
            actual_latency: DELAY,
            configured_latency: DELAY,
            driver: Some(NAME.into()),
            base_volume: Volume::NORM,
            volume_steps: Some(65_537),
            formats: vec![FormatInfo::new(FormatEncoding::Pcm)],
            monitor_source_index: Some(Source::Speakers as u32),
            monitor_source_name: Some(Source::Speakers.name().into()),
            ..SinkInfo::default()
        }
    }
    pub fn source(&self, source: Source) -> SourceInfo {
        let mut props = Props::new();
        props.set(Prop::DeviceDescription, source.description());
        let is_microphone = source == Source::Microphone;
        let class = if is_microphone { c"sound" } else { c"monitor" };
        props.set(Prop::DeviceClass, class);
        let loudness = if is_microphone {
            &self.microphone
        } else {
            &self.speakers
        };
        let mut recordings = self.recordings.values();
        let is_used = recordings.any(|own| own.source == source && !own.is_corked);
        SourceInfo {
            index: source as u32,
            name: source.name().into(),
            description: Some(source.description().into()),
            props,
            state: if is_used {
                SourceState::Running
            } else {
                SourceState::Idle
            },
            sample_spec: OURS,
            channel_map: ChannelMap::stereo(),
            cvolume: loudness.volume,
            muted: loudness.is_muted,
            monitor_of_sink_index: (!is_microphone).then_some(SINK),
            monitor_of_sink_name: (!is_microphone).then(|| NAME.into()),
            flags: SourceFlags::LATENCY | SourceFlags::DECIBEL_VOLUME,
            actual_latency: source.delay(),
            configured_latency: source.delay(),
            driver: Some(NAME.into()),
            base_volume: Volume::NORM,
            volume_steps: Some(65_537),
            formats: vec![FormatInfo::new(FormatEncoding::Pcm)],
            ..SourceInfo::default()
        }
    }
}

pub fn server() -> ServerInfo {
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
        default_source_name: Some(Source::Microphone.name().into()),
        channel_map: ChannelMap::stereo(),
        ..ServerInfo::default()
    }
}

pub fn client(number: u32, app: &App) -> ClientInfo {
    ClientInfo {
        index: number,
        name: CString::new(app.name()).unwrap_or_default(),
        owner_module_index: None,
        driver: Some(NAME.into()),
        props: app.props.clone(),
    }
}

pub fn stream(number: u32, stream: &Stream) -> SinkInputInfo {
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

pub fn playback_latency(stream: &Stream, asked: &LatencyParams) -> PlaybackLatency {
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

pub fn recording(number: u32, recording: &Recording) -> SourceOutputInfo {
    SourceOutputInfo {
        index: number,
        name: recording.name.clone(),
        owner_module_index: None,
        client_index: Some(recording.app),
        source_index: recording.source as u32,
        sample_spec: recording.spec,
        channel_map: recording.map,
        cvolume: recording.volume,
        buffer_latency: 0,
        source_latency: recording.source.delay(),
        resample_method: None,
        driver: Some(NAME.into()),
        props: recording.props.clone(),
        muted: recording.is_muted,
        corked: recording.is_corked,
        has_volume: true,
        volume_writable: true,
        format: FormatInfo::new(FormatEncoding::Pcm),
    }
}

pub fn recording_latency(recording: &Recording, asked: &LatencyParams) -> RecordLatency {
    RecordLatency {
        sink_usec: 0,
        source_usec: recording.source.delay(),
        playing: !recording.is_corked,
        local_time: asked.now,
        remote_time: SystemTime::now(),
        // Everything is on its way to the app as soon as it is recorded.
        write_offset: recording.given,
        read_offset: recording.given,
    }
}
