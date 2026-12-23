//! The encoders that Fae can use, behind one interface.

use super::Size;
use super::details::Details;
use fae_nvenc::Memory;
use fae_x264::{Picture, Settings};
use std::ops::Range;
use std::thread::ScopedJoinHandle;
use std::time::Instant;
use yuv::{
    BufferStoreMut, YuvConversionMode, YuvPlanarImageMut, YuvRange, YuvStandardMatrix,
    bgra_to_yuv444,
};

/// A picture of the desktop, where its encoder needs it.
pub enum Pixels {
    /// Rows from the top. Each pixel is blue, green, red and an unused byte.
    InMemory(Vec<u8>),
    /// As `fae_nvenc::Encoder::memory` describes it.
    OnNvidia(Memory),
}

/// A frame, as `fae_protocol::Picture` has it.
#[derive(Default)]
pub struct Video<'a> {
    pub data: &'a [u8],
    pub color: &'a [u8],
    pub coarse: &'a [u8],
}

/// Encodes H.264. The first frame has to be a whole one.
pub trait Encoder: Send {
    /// Takes a new picture, of the kind and size that it was made for.
    fn load(&mut self, pixels: &Pixels) -> Result<(), String>;

    /// Encodes the picture as well as that is possible with about this many bytes. A
    /// `whole` frame can be decoded without those before it.
    fn show(&mut self, whole: bool, largest: usize) -> Result<Video<'_>, String>;

    /// Nothing has moved for a while. Returns whether the picture should be shown again,
    /// because something was left out until now.
    fn settle(&mut self) -> bool;

    /// How many rows `improve` knows: those of the picture, and then those of the second
    /// video if there is one.
    fn rows(&self) -> u32;

    /// Improves only these rows of the last picture. Blocks of 16 rows belong together. The
    /// quantizer sets the quality, from 0 (best) to 51.
    fn improve(&mut self, rows: Range<u32>, quantizer: u8) -> Result<Video<'_>, String>;
}

/// x264, which works on every computer.
pub struct OnCpu {
    size: Size,
    /// U and V with a color for each pixel, before they are split.
    full: [Vec<u8>; 2],
    data: fae_x264::Encoder,
    /// Y, U and V for `data`.
    planes: [Vec<u8>; 3],
    color: fae_x264::Encoder,
    details: Details,
    /// They were just brought up to date, but not encoded yet.
    settled: bool,
    /// The last ones have been improved, so that only the picture's own rows need it.
    details_are_sharp: bool,
}

fn open(settings: Settings) -> Result<fae_x264::Encoder, String> {
    let encoder = fae_x264::Encoder::new(settings);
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

impl OnCpu {
    pub fn new(size: Size, frames_per_second: u16) -> Result<(Pixels, Self), String> {
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let settings = Settings {
            width: size.width,
            height: size.height,
            full_color: false,
            frames_per_second,
            threads: threads.min(8) as u16,
            quality: 23,
        };
        // While something moves, nobody sees finer details of its color than this.
        let for_color = Settings {
            quality: 30,
            ..settings
        };
        let pixels = usize::from(size.width) * usize::from(size.height);
        let encoder = Self {
            size,
            full: [vec![0; pixels], vec![0; pixels]],
            data: open(settings)?,
            planes: [pixels, pixels / 4, pixels / 4].map(|size| vec![0; size]),
            color: open(for_color)?,
            details: Details::new(size),
            settled: false,
            details_are_sharp: false,
        };
        Ok((Pixels::InMemory(vec![0; pixels * 4]), encoder))
    }
}

/// How many threads convert a picture. More hardly helped.
const CONVERTING: usize = 4;

/// Converts pixels as in `Pixels::InMemory` to separate Y, U and V, without gaps between the
/// rows and with a color for each pixel.
fn convert(pixels: &[u8], width: usize, planes: [&mut [u8]; 3]) -> Result<(), String> {
    let rows = (pixels.len() / 4 / width).div_ceil(CONVERTING);
    let [y, u, v] = planes.map(|plane| plane.chunks_mut(rows * width));
    let parts = pixels.chunks(rows * width * 4).zip(y).zip(u).zip(v);
    std::thread::scope(|scope| {
        let threads: Vec<_> = parts
            .map(|(((pixels, y), u), v)| scope.spawn(move || convert_part(pixels, width, y, u, v)))
            .collect();
        let mut results = threads.into_iter().map(ScopedJoinHandle::join);
        results.try_for_each(|result| result.expect("converting doesn't panic"))
    })
}

fn convert_part(
    pixels: &[u8],
    width: usize,
    y: &mut [u8],
    u: &mut [u8],
    v: &mut [u8],
) -> Result<(), String> {
    let height = (y.len() / width) as u32;
    let width = width as u32;
    let mut converted = YuvPlanarImageMut {
        width,
        height,
        y_plane: BufferStoreMut::Borrowed(y),
        y_stride: width,
        u_plane: BufferStoreMut::Borrowed(u),
        u_stride: width,
        v_plane: BufferStoreMut::Borrowed(v),
        v_stride: width,
    };
    bgra_to_yuv444(
        &mut converted,
        pixels,
        width * 4,
        YuvRange::Limited,
        YuvStandardMatrix::Bt709,
        YuvConversionMode::Balanced,
    )
    .map_err(|reason| reason.to_string())
}

impl Encoder for OnCpu {
    fn load(&mut self, pixels: &Pixels) -> Result<(), String> {
        let Pixels::InMemory(pixels) = pixels else {
            return Err("The picture is on the GPU".into());
        };
        let [y, average_blue, average_red] = &mut self.planes;
        let [blue, red] = &mut self.full;
        convert(pixels, self.size.width.into(), [y, blue, red])?;
        let averages: [&mut [u8]; 2] = [average_blue, average_red];
        self.details.load([blue, red], averages, Instant::now());
        Ok(())
    }

    fn settle(&mut self) -> bool {
        self.settled = self.details.show_all();
        self.settled
    }

    fn show(&mut self, whole: bool, largest: usize) -> Result<Video<'_>, String> {
        // Usually far less than this is needed for either.
        let for_color = largest / 8;
        let shared = picture(self.size, &self.planes);
        let data = self.data.show(shared, whole, largest - for_color);
        let data = data.ok_or_else(failed)?;
        let mut color: &[u8] = &[];
        if whole {
            self.details.show_all();
        }
        if whole || std::mem::take(&mut self.settled) || self.details.show(Instant::now()) {
            let left = largest.saturating_sub(data.len()).max(for_color);
            let details = picture(self.size, &self.details.shown);
            color = self.color.show(details, whole, left).ok_or_else(failed)?;
            self.details_are_sharp = false;
        }
        let coarse = &self.details.coarse;
        Ok(Video {
            data,
            color,
            coarse,
        })
    }

    fn rows(&self) -> u32 {
        // Each video starts at a block of its own.
        let one = u32::from(self.size.height).next_multiple_of(16);
        if self.details_are_sharp { one } else { one * 2 }
    }

    fn improve(&mut self, rows: Range<u32>, quantizer: u8) -> Result<Video<'_>, String> {
        let middle = u32::from(self.size.height).next_multiple_of(16);
        let mut video = Video {
            coarse: &self.details.coarse,
            ..Default::default()
        };
        if rows.start < middle {
            let rows = rows.start as u16..rows.end.min(middle) as u16;
            let shared = picture(self.size, &self.planes);
            let improved = self.data.improve(shared, rows, quantizer);
            video.data = improved.ok_or_else(failed)?;
        }
        if rows.end > middle {
            self.details_are_sharp = rows.end >= middle * 2;
            let rows = (rows.start.max(middle) - middle) as u16..(rows.end - middle) as u16;
            let details = picture(self.size, &self.details.shown);
            let improved = self.color.improve(details, rows, quantizer);
            video.color = improved.ok_or_else(failed)?;
        }
        Ok(video)
    }
}

impl Encoder for fae_nvenc::Encoder {
    fn load(&mut self, pixels: &Pixels) -> Result<(), String> {
        match pixels {
            Pixels::OnNvidia(memory) => self.load(memory),
            Pixels::InMemory(_) => Err("The picture isn't on the GPU".into()),
        }
    }

    fn show(&mut self, whole: bool, largest: usize) -> Result<Video<'_>, String> {
        let data = self.show(whole, largest)?;
        Ok(Video {
            data,
            ..Default::default()
        })
    }

    fn settle(&mut self) -> bool {
        false
    }

    fn rows(&self) -> u32 {
        self.height().into()
    }

    fn improve(&mut self, rows: Range<u32>, quantizer: u8) -> Result<Video<'_>, String> {
        let rows = rows.start as u16..rows.end as u16;
        let data = self.improve(rows, quantizer)?;
        Ok(Video {
            data,
            ..Default::default()
        })
    }
}
