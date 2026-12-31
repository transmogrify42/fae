//! What the screen of a recording looked like at some time.

use super::drawings::Drawings;
use crate::desktop::Size;
use crate::desktop::converting::to_yuv;
use fae_protocol::color::chosen;
use fae_protocol::{Format, Picture, Strip};
use fae_strips::{SIDE, Unpacker, width_of};
use image::imageops::{FilterType, resize};
use image::{GrayImage, ImageBuffer, Luma};
use rusty_h264::{Decoder, YuvFrame};

/// Y, U and V, where four pixels share a color. In BT.709 with limited range.
pub type Planes = [Vec<u8>; 3];

/// Black.
const EMPTY: [u8; 3] = [16, 128, 128];

pub struct Scene {
    /// Of the video that is made.
    size: Size,
    decoder: Decoder,
    video: Option<YuvFrame>,
    /// It goes on with the next whole picture.
    is_lost: bool,
    unpacker: Unpacker,
    /// The original pixels of what was still, where that is known.
    still: Planes,
    is_still: Vec<bool>,
    pub drawings: Drawings,
    drawn: Planes,
}

impl Scene {
    pub fn new(size: Size) -> Self {
        Self {
            size,
            decoder: Decoder::new(),
            video: None,
            is_lost: true,
            unpacker: Unpacker::default(),
            still: Planes::default(),
            is_still: Vec::new(),
            drawings: Drawings::default(),
            drawn: Planes::default(),
        }
    }

    pub fn has_video(&self) -> bool {
        self.video.is_some()
    }

    /// Returns whether that changes something.
    pub fn see(&mut self, picture: &Picture) -> bool {
        if self.is_lost && !picture.whole {
            return false;
        }
        self.is_lost = self.take(picture).is_none();
        !self.is_lost
    }

    /// None if it is damaged.
    fn take(&mut self, picture: &Picture) -> Option<()> {
        let size = [picture.width, picture.height].map(usize::from);
        // Recordings only have H.264, and that has even sides.
        if picture.format != Format::H264 || size.iter().any(|side| *side == 0 || side % 2 == 1) {
            return None;
        }
        if !picture.data.is_empty()
            && let Some(video) = self.decoder.decode(picture.data).ok()?
            && let Some(old) = self.video.replace(video)
        {
            self.decoder.recycle_frame(old);
        }
        let video = self.video.as_ref()?;
        if [video.width, video.height] != size {
            return None;
        }
        let blocks = size[0].div_ceil(SIDE) * size[1].div_ceil(SIDE);
        if picture.whole || self.is_still.len() != blocks {
            self.is_still = vec![false; blocks];
            let pixels = size[0] * size[1];
            self.still = [pixels, pixels / 4, pixels / 4].map(|count| vec![0; count]);
        }
        for strip in &picture.strips {
            if self.cover(strip, size).is_none() {
                // Older recordings have PNG images here. The video under them is good enough.
                let across = size[0].div_ceil(SIDE);
                let row = self.is_still.chunks_mut(across).nth(strip.row.into());
                row.into_iter().for_each(|row| row.fill(false));
            }
        }
        let chosen = chosen(picture.exact, blocks);
        for (is_still, chosen) in self.is_still.iter_mut().zip(chosen) {
            *is_still &= chosen;
        }
        Some(())
    }

    fn cover(&mut self, strip: &Strip, [width, height]: [usize; 2]) -> Option<()> {
        let top = usize::from(strip.row) * SIDE;
        let lines = height.checked_sub(top)?.min(SIDE);
        let across = width.div_ceil(SIDE);
        let blocks: Vec<_> = chosen(&strip.blocks, across).collect();
        let packed = width_of(blocks.iter().copied(), width);
        let mut colors = vec![0; packed * lines * 4];
        if colors.is_empty() || !(self.unpacker).unpack::<true>(&strip.pixels, packed, &mut colors)
        {
            return None;
        }
        let pixels = packed * lines;
        let mut planes = [pixels, pixels / 4, pixels / 4].map(|count| vec![0; count]);
        to_yuv(
            &colors,
            packed,
            planes.each_mut().map(|plane| &mut plane[..]),
        )
        .ok()?;
        let mut from = 0;
        let row = &mut self.is_still[usize::from(strip.row) * across..];
        for (column, is_still) in row.iter_mut().take(across).enumerate() {
            if !blocks[column] {
                continue;
            }
            *is_still = true;
            let wide = (width - column * SIDE).min(SIDE);
            for (index, (plane, still)) in planes.iter().zip(&mut self.still).enumerate() {
                let part = if index == 0 { 1 } else { 2 };
                let count = wide / part;
                for line in 0..lines / part {
                    let old = &plane[line * packed / part + from / part..][..count];
                    let to = (top / part + line) * (width / part) + column * SIDE / part;
                    still[to..to + count].copy_from_slice(old);
                }
            }
            from += wide;
        }
        Some(())
    }

    /// All of it, in the size of the video. Empty if there is nothing yet.
    pub fn draw(&mut self) -> &Planes {
        let size = [self.size.width, self.size.height].map(usize::from);
        let Some(video) = &self.video else {
            return &self.drawn;
        };
        for (drawn, plane) in (self.drawn.iter_mut()).zip([&video.y, &video.u, &video.v]) {
            drawn.clone_from(plane);
        }
        let now = [video.width, video.height];
        let across = now[0].div_ceil(SIDE);
        for (row, blocks) in self.is_still.chunks(across).enumerate() {
            let mut column = 0;
            // Those next to each other go together.
            for same in blocks.chunk_by(|a, b| a == b) {
                let from = column * SIDE;
                column += same.len();
                if !same[0] {
                    continue;
                }
                let to = (column * SIDE).min(now[0]);
                for (index, (drawn, still)) in self.drawn.iter_mut().zip(&self.still).enumerate() {
                    let part = if index == 0 { 1 } else { 2 };
                    let bottom = ((row + 1) * SIDE).min(now[1]);
                    for line in row * SIDE / part..bottom / part {
                        let line = line * now[0] / part;
                        let place = line + from / part..line + to / part;
                        drawn[place.clone()].copy_from_slice(&still[place]);
                    }
                }
            }
        }
        self.drawings.draw(&mut self.drawn, now);
        if now != size {
            self.drawn = fit(&self.drawn, now, size);
        }
        &self.drawn
    }
}

/// Makes it as large as possible in the middle of another size.
fn fit(planes: &Planes, from: [usize; 2], to: [usize; 2]) -> Planes {
    let scale = f64::min(to[0] as f64 / from[0] as f64, to[1] as f64 / from[1] as f64);
    let inner = from.map(|side| ((side as f64 * scale / 2.0).round() as usize * 2).max(2));
    let inner = [inner[0].min(to[0]), inner[1].min(to[1])];
    let mut index = 0;
    planes.each_ref().map(|plane| {
        let part = if index == 0 { 1 } else { 2 };
        let half = |sides: [usize; 2]| sides.map(|side| side / part);
        let (from, to, inner) = (half(from), half(to), half(inner));
        let mut result = vec![EMPTY[index]; to[0] * to[1]];
        index += 1;
        let old = ImageBuffer::<Luma<u8>, _>::from_raw(from[0] as u32, from[1] as u32, &plane[..]);
        let old = old.expect("a plane has all its pixels");
        let new: GrayImage = resize(&old, inner[0] as u32, inner[1] as u32, FilterType::Triangle);
        let [left, top] = [0, 1].map(|side| (to[side] - inner[side]) / 2);
        let lines = result.chunks_mut(to[0]).skip(top);
        for (line, new) in lines.zip(new.chunks(inner[0])) {
            line[left..left + inner[0]].copy_from_slice(new);
        }
        result
    })
}
