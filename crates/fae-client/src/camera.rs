//! Sends what this person's camera sees, to an app in the desktop or to the others in a call.

use crate::device::{Using, Wanted};
use crate::session::Remote;
use crate::sound::For;
use fae_protocol::{Filmed, ToServer};
use oximedia_capture::{
    CaptureConfig, CaptureEncoding, CaptureFormat, CaptureFrame, DeviceSelector, FramePayload,
};
use oximedia_core::PixelFormat;
use rusty_h264::{Encoder, EncoderConfig, Preset, YuvFrame};
use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/// Encoding larger ones takes too long. The desktop makes them as large as the app wants.
const LARGEST: (u32, u32) = (1280, 720);

const FRAMES_PER_SECOND: f64 = 30.0;

/// How often there is a picture that needs no other, in case the desktop has lost its place.
const WHOLE: Duration = Duration::from_secs(4);

/// What cameras send, the best first.
const ENCODINGS: [CaptureEncoding; 5] = [
    CaptureEncoding::Raw(PixelFormat::Nv12),
    CaptureEncoding::Raw(PixelFormat::Yuv420p),
    CaptureEncoding::Raw(PixelFormat::Yuyv422),
    CaptureEncoding::Raw(PixelFormat::Uyvy422),
    CaptureEncoding::Mjpeg,
];

/// Instead of a number: nobody has a picture that the next one could build on.
const NOTHING: u64 = u64::MAX;

/// What the camera has to know of the other side.
pub struct Filming {
    /// The number of the last picture that the desktop has.
    arrived: AtomicU64,
    /// Half as wide and half as high is enough.
    is_small: AtomicBool,
}

impl Default for Filming {
    fn default() -> Self {
        Self {
            arrived: AtomicU64::new(NOTHING),
            is_small: AtomicBool::new(false),
        }
    }
}

impl Filming {
    /// The next picture may not need any other.
    pub fn start_over(&self) {
        self.has_arrived(NOTHING);
    }

    pub fn has_arrived(&self, number: u64) {
        self.arrived.store(number, Ordering::Relaxed);
    }

    pub fn set_small(&self, is_small: bool) {
        self.is_small.store(is_small, Ordering::Relaxed);
    }
}

/// Films in about this size. `see` gets every picture too.
pub fn film(
    whom: For,
    remote: Remote,
    size: (u16, u16),
    filming: Arc<Filming>,
    see: impl Fn(&YuvFrame) + Send + 'static,
    on_problem: impl FnOnce() + Send + 'static,
) -> Using {
    let work = move |wanted: &Wanted| {
        send_pictures(whom, &remote, size, &filming, &see, wanted)
            .map_err(|reason| format!("Can't use the camera: {reason}").into())
    };
    Using::start(work, on_problem)
}

/// Only ends with a problem, or when nobody wants it any more.
fn send_pictures(
    whom: For,
    remote: &Remote,
    (width, height): (u16, u16),
    filming: &Filming,
    see: &dyn Fn(&YuvFrame),
    wanted: &Wanted,
) -> Result<(), Box<dyn Error>> {
    let arrived = &filming.arrived;
    let size = (
        u32::from(width).min(LARGEST.0),
        u32::from(height).min(LARGEST.1),
    );
    let cameras = oximedia_capture::enumerate()?;
    let camera = cameras.first().ok_or("there is none")?;
    let format = choose(&camera.formats, size).ok_or("it has no pictures that Fae knows")?;
    let config = CaptureConfig::default()
        .with_device(DeviceSelector::Id(camera.id.clone()))
        .with_size(format.width, format.height)
        .with_fps(format.fps())
        .with_preferred([format.encoding])
        .with_queue_depth(1);
    let mut session = oximedia_capture::open(config)?;
    let mut stream = session.take_stream().ok_or("it has no pictures")?;

    let mut number = Some(arrived.load(Ordering::Relaxed))
        .filter(|last| *last != NOTHING)
        .unwrap_or(0);
    let mut rate = Rate::new(Instant::now());
    let mut encoder: Option<Encoder> = None;
    let mut last_whole = Instant::now();
    let mut was_small = false;
    while wanted.is_wanted() {
        let Some(frame) = stream.recv_timeout(Duration::from_millis(200))? else {
            continue;
        };
        let has_nothing =
            (arrived.compare_exchange(NOTHING, number, Ordering::Relaxed, Ordering::Relaxed))
                .is_ok();
        let behind = number.saturating_sub(arrived.load(Ordering::Relaxed));
        if rate.follow(behind, Instant::now()) || has_nothing {
            encoder = None;
        }
        if behind >= ON_THE_WAY {
            continue;
        }
        let Some(mut picture) = read(&frame) else {
            continue;
        };
        see(&picture);
        let is_small = filming.is_small.load(Ordering::Relaxed);
        if is_small {
            picture = halve(&picture);
        }
        if std::mem::replace(&mut was_small, is_small) != is_small {
            encoder = None;
        }
        let is_whole = encoder.is_none() || last_whole.elapsed() > WHOLE;
        let encoder = match &mut encoder {
            Some(encoder) => encoder,
            none => none.insert(rate.encoder(&picture)?),
        };
        if is_whole {
            last_whole = Instant::now();
            encoder.request_keyframe();
        }
        let data = encoder.try_encode(&picture);
        let data = data.map_err(|reason| format!("{reason:?}"))?;
        number += 1;
        let data = &data;
        remote.send(match whom {
            For::Apps => ToServer::Film {
                number,
                is_whole,
                data,
            },
            For::Call => ToServer::ShowFace(Filmed {
                number,
                is_whole,
                data,
            }),
        });
    }
    Ok(())
}

/// Half as wide and half as high.
fn halve(picture: &YuvFrame) -> YuvFrame {
    // Both sides stay even.
    let (width, height) = (picture.width / 4 * 2, picture.height / 4 * 2);
    let plane = |from: &[u8], stride: usize, width: usize, height: usize| -> Vec<u8> {
        let places = (0..height).flat_map(|y| (0..width).map(move |x| 2 * (y * stride + x)));
        let sum = |at: usize| -> u32 {
            let four = [at, at + 1, at + stride, at + stride + 1];
            four.iter().map(|at| u32::from(from[*at])).sum()
        };
        places.map(|at| ((sum(at) + 2) / 4) as u8).collect()
    };
    let half = picture.width / 2;
    YuvFrame {
        width,
        height,
        y: plane(&picture.y, picture.width, width, height),
        u: plane(&picture.u, half, width / 2, height / 2),
        v: plane(&picture.v, half, width / 2, height / 2),
    }
}

/// The format that is closest to a size, and quick enough if there is one.
fn choose(formats: &[CaptureFormat], (width, height): (u32, u32)) -> Option<CaptureFormat> {
    let known = formats.iter().filter_map(|format| {
        let rank = ENCODINGS.iter().position(|one| *one == format.encoding)?;
        let is_slow = format.fps() < FRAMES_PER_SECOND - 6.0;
        let distance = format.width.abs_diff(width) + format.height.abs_diff(height);
        let too_quick = (format.fps() - FRAMES_PER_SECOND).max(0.0) as u32;
        Some(((is_slow, distance, too_quick, rank), *format))
    });
    known.min_by_key(|(order, _)| *order).map(|(_, one)| one)
}

/// How many pictures may be on their way. This is a third of a second.
const ON_THE_WAY: u64 = 10;

/// Fits the pictures to the connection.
struct Rate {
    /// How much of the best rate to use, from 0 to 1.
    share: f64,
    /// When it last changed, or was too much.
    since: Instant,
}

impl Rate {
    /// In bits for each pixel and second. That is 2 Mbit/s at 1280 x 720.
    const BEST: f64 = 2.2;
    const LEAST: f64 = 0.1;

    fn new(now: Instant) -> Self {
        Self {
            share: 1.0,
            since: now,
        }
    }

    /// Returns whether it has changed.
    fn follow(&mut self, behind: u64, now: Instant) -> bool {
        let pause = now.duration_since(self.since);
        let share = if behind >= ON_THE_WAY && pause > Duration::from_secs(1) {
            self.share * 0.6
        } else if behind < ON_THE_WAY / 2 && pause > Duration::from_secs(10) {
            self.share * 1.4
        } else {
            return false;
        };
        self.since = now;
        let share = share.clamp(Self::LEAST, 1.0);
        std::mem::replace(&mut self.share, share) != share
    }

    fn encoder(&self, picture: &YuvFrame) -> Result<Encoder, String> {
        let pixels = (picture.width * picture.height) as f64;
        let mut settings = EncoderConfig::new(picture.width, picture.height);
        settings.bitrate = (pixels * Self::BEST * self.share) as u32;
        settings.framerate = FRAMES_PER_SECOND as f32;
        // Whole pictures come when this asks for them.
        settings.gop_size = u32::MAX;
        settings.preset = Preset::Fast;
        // These take time, and hardly make a difference for a camera.
        settings.num_ref_frames = 1;
        settings.aq_strength = 0.0;
        Encoder::new(settings).map_err(|reason| format!("{reason:?}"))
    }
}

/// None if something is missing in it.
fn read(frame: &CaptureFrame) -> Option<YuvFrame> {
    // With an odd side, the last pixels have no color of their own.
    let width = frame.width() as usize & !1;
    let height = frame.height() as usize & !1;
    let video = match &frame.payload {
        FramePayload::Compressed(jpeg) => return read_jpeg(jpeg, width, height),
        FramePayload::Raw(video) => video,
    };
    let plane = |index: usize, bytes: usize, rows: usize| {
        let plane = video.planes.get(index)?;
        let rows: Vec<&[u8]> = plane
            .data
            .chunks(plane.stride.max(1))
            .take(rows)
            .map(|row| row.get(..bytes))
            .collect::<Option<_>>()?;
        Some(rows)
    };
    let every = |rows: &[&[u8]], first: usize, step: usize| -> Vec<u8> {
        let rows = rows.iter();
        rows.flat_map(|row| row.iter().skip(first).step_by(step).copied())
            .collect()
    };
    let (y, u, v) = match video.format {
        PixelFormat::Yuv420p => (
            plane(0, width, height)?.concat(),
            plane(1, width / 2, height / 2)?.concat(),
            plane(2, width / 2, height / 2)?.concat(),
        ),
        PixelFormat::Nv12 => {
            let colors = plane(1, width, height / 2)?;
            (
                plane(0, width, height)?.concat(),
                every(&colors, 0, 2),
                every(&colors, 1, 2),
            )
        }
        PixelFormat::Yuyv422 | PixelFormat::Uyvy422 => {
            let rows = plane(0, width * 2, height)?;
            let color = usize::from(video.format == PixelFormat::Yuyv422);
            // Two rows share their color.
            let half: Vec<&[u8]> = rows.iter().step_by(2).copied().collect();
            (
                every(&rows, 1 - color, 2),
                every(&half, color, 4),
                every(&half, color + 2, 4),
            )
        }
        _ => return None,
    };
    (y.len() == width * height && u.len() == y.len() / 4 && v.len() == u.len()).then_some(
        YuvFrame {
            width,
            height,
            y,
            u,
            v,
        },
    )
}

fn read_jpeg(jpeg: &[u8], width: usize, height: usize) -> Option<YuvFrame> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::YCbCr);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    let pixels = decoder.decode().ok()?;
    let (across, down) = decoder.dimensions()?;
    if across < width || down < height || pixels.len() < across * down * 3 {
        return None;
    }
    // In JPEG, brightness goes from 0 to 255. In video, it goes from 16 to 235, and color a bit further.
    let scaled = |value: u8, range: u32| (16 + (u32::from(value) * range + 127) / 255) as u8;
    let rows = || pixels.chunks(across * 3).take(height);
    let brightness = rows().flat_map(|row| row.chunks(3).take(width));
    let color = |which: usize| -> Vec<u8> {
        let every_other = rows().step_by(2);
        every_other
            .flat_map(|row| row.chunks(6).take(width / 2))
            .map(|pair| scaled(pair[which], 224))
            .collect()
    };
    Some(YuvFrame {
        width,
        height,
        y: brightness.map(|pixel| scaled(pixel[0], 219)).collect(),
        u: color(1),
        v: color(2),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use CaptureEncoding::{Mjpeg, Raw};

    #[test]
    fn a_quick_format_of_the_right_size_is_best() {
        let yuyv = Raw(PixelFormat::Yuyv422);
        let one = CaptureFormat::new;
        // Like many cameras for USB 2, which is too slow for large pictures that aren't compressed.
        let formats = [
            one(yuyv, 640, 480, 30, 1),
            one(yuyv, 1280, 720, 10, 1),
            one(Mjpeg, 1280, 720, 60, 1),
            one(Mjpeg, 1280, 720, 30, 1),
            one(Mjpeg, 1920, 1080, 30, 1),
            one(Raw(PixelFormat::Gray8), 640, 480, 30, 1),
        ];
        assert_eq!(choose(&formats, (1280, 720)), Some(formats[3]));
        assert_eq!(choose(&formats, (640, 480)), Some(formats[0]));
        assert_eq!(choose(&formats[5..], (640, 480)), None);
    }

    #[test]
    fn small_pictures_show_the_same() {
        let picture = YuvFrame {
            width: 8,
            height: 6,
            y: (0..48).map(|at| at % 8 * 10).collect(),
            u: vec![7; 12],
            v: vec![9; 12],
        };
        let small = halve(&picture);
        assert_eq!((small.width, small.height), (4, 2));
        assert_eq!(small.y, [5, 25, 45, 65, 5, 25, 45, 65]);
        assert_eq!((small.u, small.v), (vec![7; 2], vec![9; 2]));
    }

    #[test]
    fn a_slow_connection_gets_less() {
        let mut now = Instant::now();
        let mut rate = Rate::new(now);
        let mut follow = |rate: &mut Rate, behind, seconds| {
            now += Duration::from_secs(seconds);
            rate.follow(behind, now)
        };
        assert!(!follow(&mut rate, 2, 20), "it is the best already");
        assert!(follow(&mut rate, ON_THE_WAY, 2));
        assert!(!follow(&mut rate, ON_THE_WAY, 0), "too soon");
        assert!(rate.share < 0.7);
        assert!(!follow(&mut rate, 0, 5) && follow(&mut rate, 0, 6));
        for _ in 0..20 {
            follow(&mut rate, ON_THE_WAY, 2);
        }
        assert_eq!(rate.share, Rate::LEAST);
    }

    #[test]
    fn jpeg_becomes_video() {
        let gray = image::RgbImage::from_pixel(64, 48, image::Rgb([255; 3]));
        let mut jpeg = Vec::new();
        let encoder = image::codecs::jpeg::JpegEncoder::new(&mut jpeg);
        gray.write_with_encoder(encoder).unwrap();
        let picture = read_jpeg(&jpeg, 64, 48).unwrap();
        assert_eq!((picture.y.len(), picture.u.len()), (64 * 48, 32 * 24));
        assert_eq!((picture.y[0], picture.u[0], picture.v[0]), (235, 128, 128));
    }
}
