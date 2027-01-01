//! The encoders that Fae can use, behind one interface.

use super::Size;
use super::converting::{Converted, InMemory};
use super::details::Details;
use super::exact::Exact;
use super::rate::FAST;
use super::system::OnGpu;
use fae_protocol::{Format, Strip};
use fae_x264::{Picture, Settings};
use std::ops::Range;
use std::time::{Duration, Instant};

/// A picture of the desktop, where its encoder needs it.
pub enum Pixels {
    InMemory(InMemory),
    OnGpu(OnGpu),
}

impl Pixels {
    /// Nothing if they are on the GPU.
    pub fn into_memory(self) -> Vec<u8> {
        match self {
            Self::InMemory(picture) => picture.into_pixels(),
            Self::OnGpu(_) => Vec::new(),
        }
    }

    fn in_memory_mut(&mut self) -> Result<&mut InMemory, String> {
        match self {
            Self::InMemory(picture) => Ok(picture),
            Self::OnGpu(_) => Err("The picture is on the GPU".into()),
        }
    }
}

/// A frame, as `fae_protocol::Picture` has it.
#[derive(Default)]
pub struct Video<'a> {
    pub data: &'a [u8],
    pub color: &'a [u8],
    pub coarse: &'a [u8],
    pub strips: Vec<Strip<'static>>,
    pub exact: &'a [u8],
}

impl Video<'_> {
    pub fn bytes(&self) -> usize {
        let strips = self.strips.iter().map(|strip| strip.pixels.len());
        let rest = self.coarse.len() + self.exact.len();
        self.data.len() + self.color.len() + rest + strips.sum::<usize>()
    }
}

/// Encodes `Video::data`, and has the original picture.
pub trait DataEncoder: Send {
    /// Takes a new picture, of the kind and size that it was made for.
    fn load(&mut self, pixels: &mut Pixels) -> Result<(), String>;

    /// Which blocks of the picture differ from the one before.
    fn changed(&self) -> &[bool];

    /// The picture, which may only now be brought here from the GPU.
    fn converted(&mut self) -> Result<&mut Converted, String>;

    /// Encodes the picture as well as that is possible with about this many bytes. A
    /// `whole` frame can be decoded without those before it.
    fn show(&mut self, whole: bool, largest: usize) -> Result<&[u8], String>;

    /// Improves only these rows of the last picture. Blocks of 16 rows belong together. The
    /// quantizer sets the quality, from 0 (best) to 51.
    fn improve(&mut self, rows: Range<u16>, quantizer: u8) -> Result<&[u8], String>;

    /// How coarse the last one is that was shown, from 0 to 51. None if nobody knows.
    fn quantizer(&self) -> Option<u8> {
        None
    }

    /// The next picture is whole, and for this kind of connection from then on.
    fn suit(&mut self, _connection: Connection) -> Result<(), String> {
        Ok(())
    }
}

/// x264, which works on every computer.
pub struct X264 {
    size: Size,
    picture: Converted,
    encoder: fae_x264::Encoder,
    /// Which blocks have changed since it got a picture.
    changed: Vec<bool>,
    frames_per_second: u16,
    /// How coarse the last picture is, from 0 to 51.
    quantizer: u8,
}

/// How good it makes a picture if there is room, from 0 (best) to 51.
const QUALITY: u8 = 23;
/// The same for details of the color. While something moves, nobody sees finer ones than this.
const COLOR_QUALITY: u8 = 30;

/// What the CPU encodes for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Connection {
    /// More effort makes far better pictures here.
    Slow,
    Usual,
    /// More data is cheaper than more of the CPU, on both sides.
    Fast,
}

impl Connection {
    /// How it is now, with so many kilobits per second. A bit less is no reason to change back,
    /// because each change needs a whole picture.
    fn now(self, before: Self, kilobits_per_second: u32) -> Self {
        let enough = if before == Self::Fast { FAST / 2 } else { FAST };
        if kilobits_per_second >= enough {
            Self::Fast
        } else {
            self
        }
    }
}

/// So many threads encode at most. Each has its own memory, and there is little to do for the color.
const THREADS: usize = 8;
const THREADS_FOR_COLOR: usize = 2;

/// More pixels than this take too long with more effort.
const MOST_PIXELS: usize = 2560 * 1600;

fn open(
    size: Size,
    frames_per_second: u16,
    quality: u8,
    connection: Connection,
    most_threads: usize,
) -> Result<fae_x264::Encoder, String> {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let pixels = usize::from(size.width) * usize::from(size.height);
    let encoder = fae_x264::Encoder::new(Settings {
        width: size.width,
        height: size.height,
        full_color: false,
        frames_per_second,
        threads: threads.min(most_threads) as u16,
        quality,
        is_fast: connection == Connection::Fast,
        more_effort: connection == Connection::Slow && threads >= 4 && pixels <= MOST_PIXELS,
    });
    encoder.ok_or_else(|| "The video encoder refused the desktop's size".into())
}

/// Planes without gaps between the rows. U and V have a quarter of the pixels.
fn picture(size: Size, planes: &[Vec<u8>; 3]) -> Picture<'_> {
    let width = usize::from(size.width);
    Picture {
        planes: planes.each_ref().map(Vec::as_slice),
        strides: [width, width / 2, width / 2],
    }
}

/// x264 doesn't say why.
fn failed() -> String {
    "x264 failed".into()
}

impl X264 {
    pub fn new(
        size: Size,
        frames_per_second: u16,
        connection: Connection,
    ) -> Result<(Pixels, Self), String> {
        let pixels = usize::from(size.width) * usize::from(size.height);
        let encoder = Self {
            size,
            picture: Converted::new(size),
            quantizer: 0,
            encoder: open(size, frames_per_second, QUALITY, connection, THREADS)?,
            changed: Vec::new(),
            frames_per_second,
        };
        Ok((Pixels::InMemory(vec![0; pixels * 4].into()), encoder))
    }

    /// Tells the encoder what is the same as in its last picture, if it has one.
    fn expect(&mut self) {
        if self.changed.is_empty() {
            self.changed = self.picture.changed.clone();
        } else {
            self.encoder.expect(&self.changed);
        }
        self.changed.fill(false);
    }
}

impl DataEncoder for X264 {
    fn load(&mut self, pixels: &mut Pixels) -> Result<(), String> {
        self.picture.load(pixels.in_memory_mut()?)?;
        // Not every picture that is loaded gets encoded.
        for (changed, now) in self.changed.iter_mut().zip(&self.picture.changed) {
            *changed |= now;
        }
        Ok(())
    }

    fn changed(&self) -> &[bool] {
        &self.picture.changed
    }

    fn converted(&mut self) -> Result<&mut Converted, String> {
        Ok(&mut self.picture)
    }

    fn show(&mut self, whole: bool, largest: usize) -> Result<&[u8], String> {
        self.expect();
        let picture = picture(self.size, &self.picture.planes);
        let frame = self.encoder.show(picture, whole, largest);
        let frame = frame.ok_or_else(failed)?;
        self.quantizer = (f32::from(QUALITY) + frame.worse_by).clamp(0.0, 51.0) as u8;
        Ok(frame.data)
    }

    fn quantizer(&self) -> Option<u8> {
        Some(self.quantizer)
    }

    fn improve(&mut self, rows: Range<u16>, quantizer: u8) -> Result<&[u8], String> {
        self.expect();
        let picture = picture(self.size, &self.picture.planes);
        let data = self.encoder.improve(picture, rows, quantizer);
        data.ok_or_else(failed)
    }

    fn suit(&mut self, connection: Connection) -> Result<(), String> {
        self.encoder = open(
            self.size,
            self.frames_per_second,
            QUALITY,
            connection,
            THREADS,
        )?;
        self.changed.clear();
        Ok(())
    }
}

/// After this long, what scrolls has moved too far to be found in the picture before.
const TOO_LONG_AGO: Duration = Duration::from_millis(50);
/// Otherwise text that scrolls fast takes this many times less than new text.
const FOUND: usize = 8;

/// AV1, which needs far less data for text, but more of the CPU. It has all of the color.
pub struct Av1 {
    picture: Converted,
    encoder: fae_aom::Encoder,
    /// Which blocks have changed since it got a picture, and when that was.
    changed: Vec<bool>,
    shown: Instant,
}

impl Av1 {
    pub fn new(size: Size, frames_per_second: u16) -> Result<(Pixels, Self), String> {
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let picture = Converted::in_one(size);
        let pixels = Pixels::InMemory(picture.pixels.clone().into());
        let encoder = fae_aom::Encoder::new(fae_aom::Settings {
            width: size.width,
            height: size.height,
            frames_per_second,
            // It divides the picture into this many parts.
            threads: threads.min(4) as u16,
        })?;
        let encoder = Self {
            changed: vec![false; picture.changed.len()],
            picture,
            encoder,
            shown: Instant::now(),
        };
        Ok((pixels, encoder))
    }

    fn planes(picture: &Converted) -> [&[u8]; 3] {
        picture.planes.each_ref().map(Vec::as_slice)
    }
}

impl DataEncoder for Av1 {
    fn load(&mut self, pixels: &mut Pixels) -> Result<(), String> {
        self.picture.load(pixels.in_memory_mut()?)?;
        for (changed, now) in self.changed.iter_mut().zip(&self.picture.changed) {
            *changed |= now;
        }
        Ok(())
    }

    fn changed(&self) -> &[bool] {
        &self.picture.changed
    }

    fn converted(&mut self) -> Result<&mut Converted, String> {
        Ok(&mut self.picture)
    }

    fn show(&mut self, whole: bool, largest: usize) -> Result<&[u8], String> {
        // While something moves, libaom finds most of it in the last picture, unless that is too long ago.
        let found = if self.shown.elapsed() > TOO_LONG_AGO {
            1
        } else {
            FOUND
        };
        let changed = self.changed.iter().filter(|changed| **changed).count();
        let new_blocks = (!whole).then_some(changed / found);
        self.changed.fill(false);
        self.shown = Instant::now();
        self.encoder
            .show(Self::planes(&self.picture), whole, largest, new_blocks)
    }

    fn quantizer(&self) -> Option<u8> {
        // H.264 ends at 51.
        Some((u16::from(self.encoder.quantizer()) * 51 / 63) as u8)
    }

    /// Its quantizers go up to 63, but the good ones mean much the same as in H.264.
    fn improve(&mut self, rows: Range<u16>, quantizer: u8) -> Result<&[u8], String> {
        self.encoder
            .improve(Self::planes(&self.picture), rows, quantizer)
    }
}

/// If limits make the quantizer of the details this much higher, they aren't shown. They
/// could still have much of the picture before.
const TOO_MUCH_WORSE: f32 = 8.0;

/// Encodes everything that viewers get. The first frame has to be a whole one.
pub struct Encoder {
    size: Size,
    data: Box<dyn DataEncoder>,
    format: Format,
    /// There is far less of this, so the CPU always encodes it. None if `data` has all of the color.
    color: Option<fae_x264::Encoder>,
    details: Details,
    exact: Exact,
    /// The last frame had only `Video::data`.
    only_data: bool,
    /// `settle` has asked for the next frame.
    settled: bool,
    /// The details of the color are worth sending, with about this many bytes. Making them takes as long as the
    /// picture, which doesn't wait for them.
    color_to_follow: Option<usize>,
    /// The last frame had only the original pixels of what has changed.
    was_small: bool,
    /// The last details have been improved, so that only the picture's own rows need it.
    details_are_sharp: bool,
    frames_per_second: u16,
    /// What it was made for, and what it works for now.
    /// When more than `FEW` blocks changed.
    last_video: Option<Instant>,
    connection: Connection,
    connection_now: Connection,
}

/// The original pixels of up to so many blocks are sent instead of a video. They take less time than encoding all of
/// it, and usually no more than 100 kB. The first change after a while may take that much on fast connections, but
/// the small part of a film that moves may not: the next pictures would have to wait for it.
const FEW: usize = 512;
/// On slower connections, they also have to fit into this part of what may be sent now. A letter fits everywhere.
const PART: usize = 4;
/// A video goes on as one for so long, even if some of its pictures have few changes.
const STILL_A_VIDEO: Duration = Duration::from_millis(250);

impl Encoder {
    pub fn new(
        size: Size,
        frames_per_second: u16,
        data: impl DataEncoder + 'static,
        connection: Connection,
    ) -> Result<Self, String> {
        let color = open(
            size,
            frames_per_second,
            COLOR_QUALITY,
            Connection::Usual,
            THREADS_FOR_COLOR,
        )?;
        let (data, color) = (Box::new(data), Some(color));
        let mut encoder = Self::with(size, data, Format::H264, color, frames_per_second);
        (encoder.connection, encoder.connection_now) = (connection, connection);
        Ok(encoder)
    }

    /// With AV1, on the CPU.
    pub fn small(size: Size, frames_per_second: u16) -> Result<(Pixels, Self), String> {
        let (pixels, data) = Av1::new(size, frames_per_second)?;
        let encoder = Self::with(size, Box::new(data), Format::Av1, None, frames_per_second);
        Ok((pixels, encoder))
    }

    fn with(
        size: Size,
        data: Box<dyn DataEncoder>,
        format: Format,
        color: Option<fae_x264::Encoder>,
        frames_per_second: u16,
    ) -> Self {
        Self {
            size,
            data,
            format,
            color,
            details: Details::new(size),
            exact: Exact::new(size),
            only_data: false,
            settled: false,
            color_to_follow: None,
            was_small: false,
            details_are_sharp: false,
            last_video: None,
            frames_per_second,
            connection: Connection::Slow,
            connection_now: Connection::Slow,
        }
    }

    pub fn format(&self) -> Format {
        self.format
    }

    /// Works for a connection with so many kilobits per second from now on. Returns whether the next
    /// picture has to be whole because of that.
    pub fn suit(&mut self, kilobits_per_second: u32) -> Result<bool, String> {
        let now = (self.connection).now(self.connection_now, kilobits_per_second);
        // AV1 is only for slow ones.
        let Some(color) = self.color.as_mut().filter(|_| now != self.connection_now) else {
            return Ok(false);
        };
        let for_color = match now {
            Connection::Fast => now,
            _ => Connection::Usual,
        };
        *color = open(
            self.size,
            self.frames_per_second,
            COLOR_QUALITY,
            for_color,
            THREADS_FOR_COLOR,
        )?;
        self.data.suit(now)?;
        self.connection_now = now;
        Ok(true)
    }

    /// Takes a new picture, of the kind that `data` needs.
    pub fn load(&mut self, pixels: &mut Pixels, now: Instant) -> Result<(), String> {
        self.data.load(pixels)?;
        let changed = self.data.changed();
        if self.color.is_some() {
            self.details.load(changed, now);
        }
        self.exact.load(changed);
        Ok(())
    }

    /// How coarse the last picture of a video is, from 0 to 51. None if nobody knows.
    pub fn quantizer(&self) -> Option<u8> {
        if self.was_small {
            Some(0)
        } else {
            self.data.quantizer()
        }
    }

    /// Rows from the top. Each pixel is blue, green, red and an unused byte.
    pub fn pixels(&mut self) -> Result<&[u8], String> {
        Ok(&self.data.converted()?.pixels)
    }

    /// Nothing has moved for a while. Returns whether the picture should be shown again,
    /// because something was left out until now. On a fast connection, the original pixels follow
    /// instead.
    pub fn settle(&mut self) -> bool {
        let is_fast = self.connection_now == Connection::Fast;
        self.settled = self.color.is_some() && self.details.settle() && !self.only_data && !is_fast;
        self.settled
    }

    /// Whether the last frame had only the original pixels of what has changed. Then everything else is
    /// as sharp as before.
    pub fn was_small(&self) -> bool {
        self.was_small
    }

    /// Encodes the picture as well as that is possible with about this many bytes. A
    /// `whole` frame can be decoded without those before it. If `only_data`, the rest of the
    /// video isn't needed until the next whole frame.
    pub fn show(
        &mut self,
        whole: bool,
        largest: usize,
        only_data: bool,
        now: Instant,
    ) -> Result<Video<'_>, String> {
        self.only_data = only_data;
        let is_fast = self.connection_now == Connection::Fast;
        let unsent = self.exact.unsent();
        if unsent > FEW {
            self.last_video = Some(now);
        }
        let was_video = (self.last_video).is_some_and(|last| now < last + STILL_A_VIDEO);
        self.was_small = false;
        self.color_to_follow = None;
        if !whole && !only_data && !was_video && unsent > 0 {
            let most = if is_fast { largest } else { largest / PART };
            if let Some(strips) = (self.exact).changes(&self.data.converted()?.pixels, most)? {
                self.was_small = true;
                return Ok(Video {
                    coarse: &self.details.coarse,
                    strips,
                    exact: &self.exact.counts,
                    ..Default::default()
                });
            }
            self.last_video = Some(now);
        }
        self.exact.sent();
        if only_data {
            return Ok(Video {
                data: self.data.show(whole, largest)?,
                ..Default::default()
            });
        }
        if whole {
            self.details.settle();
            self.exact.forget();
        }
        if self.color.is_none() {
            return Ok(Video {
                data: self.data.show(whole, largest)?,
                exact: &self.exact.counts,
                ..Default::default()
            });
        }
        // Usually far less than this is needed for either.
        let for_color = largest / 8;
        let mut strips = Vec::new();
        if is_fast && self.exact.has_rested() {
            strips = (self.exact).rest(&self.data.converted()?.pixels, largest / 2)?;
        }
        // Nobody waits for a still picture, and a whole one needs both.
        let is_settled = std::mem::take(&mut self.settled);
        let is_due = !is_settled && !is_fast && self.details.is_due(now);
        let is_together = is_settled || whole;
        let has_color = is_together && self.details.show(self.data.converted()?.details()?);
        let data = self.data.show(whole, largest - for_color)?;
        let left = largest.saturating_sub(data.len()).max(for_color);
        let mut color: &[u8] = &[];
        if whole || has_color {
            color = show_color(self.size, &mut self.color, &mut self.details, whole, left)?;
            self.details_are_sharp = false;
        } else if !is_together && is_due {
            self.color_to_follow = Some(left);
        }
        Ok(Video {
            data,
            color,
            coarse: &self.details.coarse,
            strips,
            exact: &self.exact.counts,
        })
    }

    /// The details of the color for the last picture. None if they aren't worth sending, or haven't changed.
    pub fn follow(&mut self) -> Result<Option<Video<'_>>, String> {
        let Some(largest) = self.color_to_follow.take() else {
            return Ok(None);
        };
        if !self.details.show(self.data.converted()?.details()?) {
            return Ok(None);
        }
        let color = show_color(
            self.size,
            &mut self.color,
            &mut self.details,
            false,
            largest,
        )?;
        self.details_are_sharp = false;
        Ok(Some(Video {
            color,
            coarse: &self.details.coarse,
            exact: &self.exact.counts,
            ..Default::default()
        }))
    }

    /// How many rows `improve` knows: those of the picture, and then those of the second
    /// video if that is needed and isn't sharp yet. None for a fast connection, which gets the
    /// original pixels at once.
    pub fn rows(&self) -> u32 {
        if self.connection_now == Connection::Fast && !self.only_data {
            return 0;
        }
        // Each video starts at a block of its own.
        let one = u32::from(self.size.height).next_multiple_of(16);
        if self.details_are_sharp || self.only_data || self.color.is_none() {
            one
        } else {
            one * 2
        }
    }

    /// Improves only these rows of the last picture. Blocks of 16 rows belong together. The
    /// quantizer sets the quality, from 0 (best) to 51.
    pub fn improve(&mut self, rows: Range<u32>, quantizer: u8) -> Result<Video<'_>, String> {
        let middle = u32::from(self.size.height).next_multiple_of(16);
        let mut video = Video {
            coarse: &self.details.coarse,
            exact: &self.exact.counts,
            ..Default::default()
        };
        if rows.start < middle {
            let rows = rows.start as u16..rows.end.min(middle) as u16;
            video.data = self.data.improve(rows, quantizer)?;
        }
        if let Some(color) = self.color.as_mut().filter(|_| rows.end > middle) {
            self.details_are_sharp = rows.end >= middle * 2;
            let rows = (rows.start.max(middle) - middle) as u16..(rows.end - middle) as u16;
            let details = picture(self.size, &self.details.shown);
            let improved = color.improve(details, rows, quantizer);
            video.color = improved.ok_or_else(failed)?;
        }
        Ok(video)
    }

    /// The original pixels of some more blocks, with about this many bytes. None if there
    /// are no more, or nobody wants them.
    pub fn finish(&mut self, largest: usize) -> Result<Option<Video<'_>>, String> {
        if self.only_data {
            return Ok(None);
        }
        let pixels = &self.data.converted()?.pixels;
        let strips = self.exact.strips(pixels, largest)?;
        Ok((!strips.is_empty()).then(|| Video {
            coarse: &self.details.coarse,
            strips,
            exact: &self.exact.counts,
            ..Default::default()
        }))
    }
}

/// Encodes the details of the color that are to be shown now.
fn show_color<'a>(
    size: Size,
    encoder: &'a mut Option<fae_x264::Encoder>,
    details: &mut Details,
    whole: bool,
    largest: usize,
) -> Result<&'a [u8], String> {
    let encoder = encoder
        .as_mut()
        .ok_or("There is no encoder for the color")?;
    let frame = encoder.show(picture(size, &details.shown), whole, largest);
    let frame = frame.ok_or_else(failed)?;
    if frame.worse_by > TOO_MUCH_WORSE {
        details.reject();
    }
    Ok(frame.data)
}

#[cfg(test)]
mod tests {
    use super::super::converting::Later;
    use super::*;
    use fae_protocol::color::count;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    const SIZE: Size = Size {
        width: 330,
        height: 214,
    };

    /// Works like an encoder on the GPU, but there is none.
    struct StandIn {
        x264: X264,
        /// What the GPU has.
        pixels: Vec<u8>,
        later: Later,
        copied: Arc<AtomicUsize>,
    }

    impl DataEncoder for StandIn {
        fn load(&mut self, pixels: &mut Pixels) -> Result<(), String> {
            self.x264.load(pixels)?;
            let changed = self.x264.picture.changed.iter();
            let changed: Vec<u8> = changed.map(|&changed| changed.into()).collect();
            self.later.load(&changed);
            self.pixels.clone_from(&self.x264.picture.pixels);
            Ok(())
        }

        fn changed(&self) -> &[bool] {
            &self.later.changed
        }

        fn converted(&mut self) -> Result<&mut Converted, String> {
            let line = usize::from(SIZE.width) * 4;
            self.later.converted(|lines, pixels| {
                self.copied.fetch_add(lines.len(), Relaxed);
                pixels.copy_from_slice(&self.pixels[lines.start * line..lines.end * line]);
                Ok(())
            })
        }

        fn show(&mut self, whole: bool, largest: usize) -> Result<&[u8], String> {
            self.x264.show(whole, largest)
        }

        fn improve(&mut self, rows: Range<u16>, quantizer: u8) -> Result<&[u8], String> {
            self.x264.improve(rows, quantizer)
        }
    }

    /// Noise where the part from `moving` on is different for each `number`.
    fn noise(number: u32, moving: u32) -> Pixels {
        let bytes = (0..u32::from(SIZE.width) * u32::from(SIZE.height) * 4).map(|i| {
            let seed = i + if i >= moving { number * 7919 } else { 0 };
            let mixed = seed.wrapping_mul(2_654_435_761);
            ((mixed ^ (mixed >> 15)).wrapping_mul(2_246_822_519) >> 24) as u8
        });
        Pixels::InMemory(bytes.collect::<Vec<u8>>().into())
    }

    #[test]
    fn pictures_leave_the_gpu_only_where_and_when_they_are_needed() {
        let copied = Arc::new(AtomicUsize::new(0));
        let (_, x264) = X264::new(SIZE, 60, Connection::Usual).unwrap();
        let data = StandIn {
            x264,
            pixels: Vec::new(),
            later: Later::new(SIZE),
            copied: Arc::clone(&copied),
        };
        // As if everything here took no time.
        let now = Instant::now();
        let mut encoder = Encoder::new(SIZE, 60, data, Connection::Usual).unwrap();
        let copied = || copied.swap(0, Relaxed);
        // Of the 14 rows of blocks, the last 2 move, which have 22 lines.
        let moving = 330 * 200 * 4;
        encoder.load(&mut noise(0, moving), now).unwrap();
        encoder.show(true, usize::MAX, false, now).unwrap();
        assert_eq!(copied(), 214);

        for number in 1..30 {
            encoder.load(&mut noise(number, moving), now).unwrap();
            // The 42 blocks that move are too large for this.
            let video = encoder.show(false, 80_000, false, now).unwrap();
            // Nobody has to wait for the color.
            assert!(!video.data.is_empty() && video.color.is_empty());
            // Only how large the first change is has to be seen.
            let looked = copied();
            assert_eq!(looked, if number == 1 { 22 } else { 0 });
            let has_color = encoder.follow().unwrap().is_some();
            assert!(encoder.follow().unwrap().is_none());
            // The first whole frame was one of these too.
            assert_eq!(has_color, number < 6, "{number}");
            assert_eq!(
                copied() + looked,
                if has_color { 22 } else { 0 },
                "{number}"
            );
        }

        assert!(encoder.settle());
        let video = encoder.show(false, usize::MAX, false, now).unwrap();
        assert!(!video.color.is_empty());
        assert_eq!(video.coarse, count([false; 21 * 14]));
        assert_eq!(copied(), 22);
        let mut blocks = 0;
        while let Some(video) = encoder.finish(1).unwrap() {
            blocks += video.strips.len();
        }
        assert_eq!((blocks, copied()), (14, 0));
        let picture = encoder.data.converted().unwrap();
        assert!(matches!(
            noise(29, moving),
            Pixels::InMemory(expected) if expected.pixels == picture.pixels
        ));
        assert!(*picture.details().unwrap() == encoder.details.shown);
        assert!(!encoder.settle());
    }

    #[test]
    fn a_small_part_of_a_film_stays_a_video_on_a_fast_connection() {
        let (_, data) = X264::new(SIZE, 60, Connection::Usual).unwrap();
        let mut encoder = Encoder::new(SIZE, 60, data, Connection::Usual).unwrap();
        encoder.suit(FAST).unwrap();
        let now = Instant::now();
        let mut is_small = |number, largest, now| {
            // Only the last lines move.
            encoder
                .load(&mut noise(number, 330 * 200 * 4), now)
                .unwrap();
            encoder.show(number == 0, largest, false, now).unwrap();
            encoder.was_small()
        };
        assert!(!is_small(0, usize::MAX, now));
        let later = now + STILL_A_VIDEO;
        // After a while, there is room for all of it.
        assert!(is_small(1, 1_000_000, later));
        // In a video there isn't.
        assert!(!is_small(2, 5_000, later));
    }

    #[test]
    fn small_changes_come_with_their_original_pixels_on_any_connection() {
        let (_, data) = X264::new(SIZE, 60, Connection::Slow).unwrap();
        let mut encoder = Encoder::new(SIZE, 60, data, Connection::Slow).unwrap();
        let now = Instant::now();
        let mut picture = vec![0; usize::from(SIZE.width) * usize::from(SIZE.height) * 4];
        let mut seed = 1_u32;
        let mut show = |blocks: usize, is_plain: bool, largest, now| {
            for line in picture.chunks_mut(usize::from(SIZE.width) * 4).take(16) {
                for byte in &mut line[..blocks * 16 * 4] {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    *byte = if is_plain { 200 } else { (seed >> 24) as u8 };
                }
            }
            let mut pixels = Pixels::InMemory(picture.clone().into());
            encoder.load(&mut pixels, now).unwrap();
            let video = encoder.show(false, largest, false, now).unwrap();
            let has_strips = !video.strips.is_empty();
            assert_ne!(has_strips, !video.data.is_empty());
            assert_eq!(encoder.was_small(), has_strips);
            has_strips
        };
        assert!(show(2, false, 10_000, now));
        // Too much for this connection, and then still a video for a moment.
        assert!(!show(10, false, 10_000, now));
        assert!(!show(2, false, 10_000, now));
        let later = now + STILL_A_VIDEO;
        assert!(show(2, false, 10_000, later));
        // As many blocks as before, but only their bytes count.
        assert!(show(10, true, 10_000, later));
    }

    #[test]
    fn whoever_wants_only_data_costs_nothing_more() {
        let copied = Arc::new(AtomicUsize::new(0));
        let (_, x264) = X264::new(SIZE, 60, Connection::Usual).unwrap();
        let data = StandIn {
            x264,
            pixels: Vec::new(),
            later: Later::new(SIZE),
            copied: Arc::clone(&copied),
        };
        let mut encoder = Encoder::new(SIZE, 60, data, Connection::Usual).unwrap();
        let now = Instant::now();
        encoder.load(&mut noise(0, 0), now).unwrap();
        let video = encoder.show(true, usize::MAX, true, now).unwrap();
        assert!(!video.data.is_empty() && video.color.is_empty());
        assert!(!encoder.settle());
        assert_eq!(encoder.rows(), 224);
        assert!(encoder.finish(usize::MAX).unwrap().is_none());
        assert_eq!(copied.load(Relaxed), 0);
    }
}
