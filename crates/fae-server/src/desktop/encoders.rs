//! The encoders that Fae can use, behind one interface.

use super::Size;
use super::converting::Converted;
use super::details::Details;
use super::exact::Exact;
use fae_nvenc::Memory;
use fae_protocol::Strip;
use fae_x264::{Picture, Settings};
use std::ops::Range;
use std::time::Instant;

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

/// Encodes H.264. The first frame has to be a whole one.
pub trait Encoder: Send {
    /// Takes a new picture, of the kind and size that it was made for.
    fn load(&mut self, pixels: &Pixels) -> Result<(), String>;

    /// Encodes the picture as well as that is possible with about this many bytes. A
    /// `whole` frame can be decoded without those before it. If `only_data`, the rest of the
    /// video isn't needed until the next whole frame.
    fn show(&mut self, whole: bool, largest: usize, only_data: bool) -> Result<Video<'_>, String>;

    /// Nothing has moved for a while. Returns whether the picture should be shown again,
    /// because something was left out until now.
    fn settle(&mut self) -> bool;

    /// How many rows `improve` knows: those of the picture, and then those of the second
    /// video if there is one and it isn't sharp yet.
    fn rows(&self) -> u32;

    /// Improves only these rows of the last picture. Blocks of 16 rows belong together. The
    /// quantizer sets the quality, from 0 (best) to 51.
    fn improve(&mut self, rows: Range<u32>, quantizer: u8) -> Result<Video<'_>, String>;

    /// The original pixels of some more blocks, with about this many bytes. None if there
    /// are no more, or it can't.
    fn finish(&mut self, _largest: usize) -> Result<Option<Video<'_>>, String> {
        Ok(None)
    }
}

/// x264, which works on every computer.
pub struct OnCpu {
    size: Size,
    picture: Converted,
    data: fae_x264::Encoder,
    color: fae_x264::Encoder,
    details: Details,
    /// They were just brought up to date, but not encoded yet.
    settled: bool,
    exact: Exact,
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
            picture: Converted::new(size),
            data: open(settings)?,
            color: open(for_color)?,
            details: Details::new(size),
            settled: false,
            exact: Exact::new(size),
            details_are_sharp: false,
        };
        Ok((Pixels::InMemory(vec![0; pixels * 4]), encoder))
    }
}

impl Encoder for OnCpu {
    fn load(&mut self, pixels: &Pixels) -> Result<(), String> {
        let Pixels::InMemory(pixels) = pixels else {
            return Err("The picture is on the GPU".into());
        };
        self.picture.load(pixels)?;
        let changed = &self.picture.changed_details;
        self.details.load(changed, Instant::now());
        self.exact.load(&self.picture.changed);
        Ok(())
    }

    fn settle(&mut self) -> bool {
        self.settled = self.details.show_all(&self.picture.details);
        self.settled
    }

    fn show(&mut self, whole: bool, largest: usize, only_data: bool) -> Result<Video<'_>, String> {
        // Usually far less than this is needed for either.
        let for_color = if only_data { 0 } else { largest / 8 };
        let shared = picture(self.size, &self.picture.planes);
        let data = self.data.show(shared, whole, largest - for_color);
        let data = data.ok_or_else(failed)?;
        if only_data {
            return Ok(Video {
                data,
                ..Default::default()
            });
        }
        let mut color: &[u8] = &[];
        if whole {
            self.details.show_all(&self.picture.details);
            self.exact.forget();
        }
        if whole
            || std::mem::take(&mut self.settled)
            || self.details.show(&self.picture.details, Instant::now())
        {
            let left = largest.saturating_sub(data.len()).max(for_color);
            let details = picture(self.size, &self.details.shown);
            color = self.color.show(details, whole, left).ok_or_else(failed)?;
            self.details_are_sharp = false;
        }
        Ok(Video {
            data,
            color,
            coarse: &self.details.coarse,
            exact: &self.exact.counts,
            ..Default::default()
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
            exact: &self.exact.counts,
            ..Default::default()
        };
        if rows.start < middle {
            let rows = rows.start as u16..rows.end.min(middle) as u16;
            let shared = picture(self.size, &self.picture.planes);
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

    fn finish(&mut self, largest: usize) -> Result<Option<Video<'_>>, String> {
        let strips = self.exact.strips(&self.picture.pixels, largest)?;
        Ok((!strips.is_empty()).then(|| Video {
            coarse: &self.details.coarse,
            strips,
            exact: &self.exact.counts,
            ..Default::default()
        }))
    }
}

impl Encoder for fae_nvenc::Encoder {
    fn load(&mut self, pixels: &Pixels) -> Result<(), String> {
        match pixels {
            Pixels::OnNvidia(memory) => self.load(memory),
            Pixels::InMemory(_) => Err("The picture isn't on the GPU".into()),
        }
    }

    fn show(&mut self, whole: bool, largest: usize, _: bool) -> Result<Video<'_>, String> {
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
