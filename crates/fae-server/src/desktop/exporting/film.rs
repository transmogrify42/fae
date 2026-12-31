//! Encodes the pictures and writes the file.

use super::Plan;
use super::scene::Planes;
use fae_sound::RATE;
use fae_x264::{Encoder, Picture, Settings};
use shiguredo_mp4::TrackKind;
use shiguredo_mp4::bitstream::aac::{
    AudioObjectType, AudioSpecificConfig, ChannelConfiguration, Mp4aSampleEntryConfig,
    SamplingFrequency, build_mp4a_box,
};
use shiguredo_mp4::bitstream::h264::{
    H264NalUnitType, H264SampleEntryConfig, LengthSize, build_avc1_box_from_annexb,
    parse_annexb_nal_units,
};
use shiguredo_mp4::boxes::SampleEntry;
use shiguredo_mp4::mux::{
    Mp4FileMuxer, Mp4FileMuxerOptions, Sample, estimate_maximum_moov_box_size,
};
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::num::NonZeroU32;

/// How good the pictures are, from 0 (best) to 51. Text stays sharp.
const QUALITY: u8 = 20;

/// Players can jump to pictures this far apart, in milliseconds.
const JUMPS: u32 = 5000;

/// Each packet of AAC has this many samples.
const PACKET: u32 = 1024;

const THREADS: usize = 8;

/// A picture that is encoded. How long it stays is only known when the next one comes.
struct Waiting {
    at: u32,
    is_whole: bool,
    entry: Option<SampleEntry>,
    data: Vec<u8>,
}

pub struct Film {
    file: BufWriter<File>,
    /// How much is in it.
    length: u64,
    muxer: Mp4FileMuxer,
    encoder: Encoder,
    width: usize,
    waiting: Option<Waiting>,
    /// When the last whole picture came.
    whole: Option<u32>,
    has_sound: bool,
}

fn problem(reason: impl std::fmt::Display) -> String {
    format!("Can't write the video: {reason}")
}

impl Film {
    /// `length` is in milliseconds.
    pub fn new(file: File, plan: &Plan, length: u32) -> Result<Self, String> {
        let packets = u64::from(length) * u64::from(RATE) / 1000 / u64::from(PACKET) + 2;
        let packets = if plan.has_sound { packets as usize } else { 0 };
        let muxer = Mp4FileMuxer::with_options(Mp4FileMuxerOptions {
            // This goes first, so that websites can play the video before they have all of it.
            reserved_moov_box_size: estimate_maximum_moov_box_size(&[plan.pictures, packets]),
            ..Mp4FileMuxerOptions::default()
        });
        let muxer = muxer.map_err(problem)?;
        let mut file = BufWriter::new(file);
        let start = muxer.initial_boxes_bytes();
        file.write_all(start).map_err(problem)?;
        let threads = std::thread::available_parallelism().map_or(1, |count| count.get());
        let encoder = Encoder::new(Settings {
            width: plan.size.width,
            height: plan.size.height,
            full_color: false,
            frames_per_second: 60,
            threads: threads.min(THREADS) as u16,
            quality: QUALITY,
            is_fast: false,
            more_effort: false,
        });
        Ok(Self {
            length: start.len() as u64,
            file,
            muxer,
            encoder: encoder.ok_or("Can't encode a video of this size")?,
            width: plan.size.width.into(),
            waiting: None,
            whole: None,
            has_sound: false,
        })
    }

    /// From this time on, in milliseconds since the start. That goes up.
    pub fn show(&mut self, at: u32, planes: &Planes) -> Result<(), String> {
        let is_whole = self.whole.is_none_or(|whole| at - whole >= JUMPS);
        if is_whole {
            self.whole = Some(at);
        }
        let picture = Picture {
            planes: planes.each_ref().map(|plane| &plane[..]),
            strides: [self.width, self.width / 2, self.width / 2],
        };
        let frame = self.encoder.show(picture, is_whole, usize::MAX);
        let frame = frame.ok_or("Can't encode the video")?.data;
        let entry = if self.waiting.is_none() {
            let config = H264SampleEntryConfig {
                length_size: LengthSize::FourBytes,
            };
            let entry = build_avc1_box_from_annexb(frame, &config).map_err(problem)?;
            Some(SampleEntry::Avc1(entry))
        } else {
            None
        };
        let mut data = Vec::with_capacity(frame.len() + 16);
        for unit in parse_annexb_nal_units(frame).map_err(problem)? {
            // What is the same for all pictures is in the file once.
            if !matches!(
                unit.nal_unit_type,
                H264NalUnitType::Sps | H264NalUnitType::Pps
            ) {
                data.extend_from_slice(&(unit.data.len() as u32).to_be_bytes());
                data.extend_from_slice(unit.data);
            }
        }
        self.write_waiting(at)?;
        self.waiting = Some(Waiting {
            at,
            is_whole,
            entry,
            data,
        });
        Ok(())
    }

    fn write_waiting(&mut self, until: u32) -> Result<(), String> {
        let Some(waiting) = self.waiting.take() else {
            return Ok(());
        };
        let duration = (until - waiting.at, 1000);
        let about = (TrackKind::Video, waiting.entry, waiting.is_whole);
        self.write(about, duration, &waiting.data)
    }

    /// The next packet of the sound.
    pub fn hear(&mut self, packet: &[u8]) -> Result<(), String> {
        let entry = if self.has_sound {
            None
        } else {
            self.has_sound = true;
            let about = AudioSpecificConfig {
                audio_object_type: AudioObjectType::AacLc,
                sampling_frequency: SamplingFrequency::from_hz(RATE).map_err(problem)?,
                channel_configuration: ChannelConfiguration::Stereo,
            };
            let config = Mp4aSampleEntryConfig {
                es_id: 1,
                buffer_size_db: 0,
                max_bitrate: 0,
                avg_bitrate: 0,
            };
            let entry = build_mp4a_box(&about, &config).map_err(problem)?;
            Some(SampleEntry::Mp4a(entry))
        };
        self.write((TrackKind::Audio, entry, true), (PACKET, RATE), packet)
    }

    /// `duration` is a number of parts of a second, and how many parts that has.
    fn write(
        &mut self,
        (track_kind, sample_entry, keyframe): (TrackKind, Option<SampleEntry>, bool),
        (duration, timescale): (u32, u32),
        data: &[u8],
    ) -> Result<(), String> {
        self.file.write_all(data).map_err(problem)?;
        let sample = Sample {
            track_kind,
            sample_entry,
            keyframe,
            timescale: NonZeroU32::new(timescale).ok_or("A second has parts")?,
            duration,
            composition_time_offset: None,
            data_offset: self.length,
            data_size: data.len(),
        };
        self.length += data.len() as u64;
        self.muxer.append_sample(&sample).map_err(problem)
    }

    /// The last picture stays until then.
    pub fn finish(mut self, end: u32) -> Result<File, String> {
        self.write_waiting(end)?;
        let rest = self.muxer.finalize().map_err(problem)?;
        for (place, bytes) in rest.offset_and_bytes_pairs() {
            self.file.seek(SeekFrom::Start(place)).map_err(problem)?;
            self.file.write_all(bytes).map_err(problem)?;
        }
        self.file.into_inner().map_err(problem)
    }
}
