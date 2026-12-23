//! The encoders that Fae can use, behind one interface.

use super::Size;
use fae_nvenc::Memory;
use fae_x264::{Picture, Settings};
use std::ops::Range;
use yuv::{
    BufferStoreMut, YuvChromaSubsampling, YuvConversionMode, YuvPlanarImageMut, YuvRange,
    YuvStandardMatrix, bgra_to_yuv420,
};

/// A picture of the desktop, where its encoder needs it.
pub enum Pixels {
    /// Rows from the top. Each pixel is blue, green, red and an unused byte.
    InMemory(Vec<u8>),
    /// As `fae_nvenc::Encoder::memory` describes it.
    OnNvidia(Memory),
}

/// Encodes H.264. The first frame has to be a whole one.
pub trait Encoder: Send {
    /// Takes a new picture, of the kind and size that it was made for.
    fn load(&mut self, pixels: &Pixels) -> Result<(), String>;

    /// Encodes the picture as well as that is possible with about this many bytes. A
    /// `whole` frame can be decoded without those before it.
    fn show(&mut self, whole: bool, largest: usize) -> Result<&[u8], String>;

    /// Improves only these rows of the last picture. Blocks of 16 rows belong together. The
    /// quantizer sets the quality, from 0 (best) to 51.
    fn improve(&mut self, rows: Range<u16>, quantizer: u8) -> Result<&[u8], String>;
}

/// x264, which works on every computer.
pub struct OnCpu {
    encoder: fae_x264::Encoder,
    picture: YuvPlanarImageMut<'static, u8>,
}

impl OnCpu {
    pub fn new(size: Size, frames_per_second: u16) -> Result<(Pixels, Self), String> {
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let encoder = fae_x264::Encoder::new(Settings {
            width: size.width,
            height: size.height,
            full_color: false,
            frames_per_second,
            threads: threads.min(8) as u16,
        })
        .ok_or("The video encoder refused the desktop's size")?;
        let (width, height) = (u32::from(size.width), u32::from(size.height));
        let picture = YuvPlanarImageMut::alloc(width, height, YuvChromaSubsampling::Yuv420);
        let pixels = vec![0; width as usize * height as usize * 4];
        Ok((Pixels::InMemory(pixels), Self { encoder, picture }))
    }

    fn picture<'a>(planes: &'a YuvPlanarImageMut<'static, u8>) -> Picture<'a> {
        let strides = [planes.y_stride, planes.u_stride, planes.v_stride];
        Picture {
            planes: [&planes.y_plane, &planes.u_plane, &planes.v_plane].map(BufferStoreMut::borrow),
            strides: strides.map(|stride| stride as usize),
        }
    }
}

impl Encoder for OnCpu {
    fn load(&mut self, pixels: &Pixels) -> Result<(), String> {
        let Pixels::InMemory(pixels) = pixels else {
            return Err("The picture is on the GPU".into());
        };
        let stride = self.picture.width * 4;
        bgra_to_yuv420(
            &mut self.picture,
            pixels,
            stride,
            YuvRange::Limited,
            YuvStandardMatrix::Bt709,
            YuvConversionMode::Balanced,
        )
        .map_err(|reason| reason.to_string())
    }

    fn show(&mut self, whole: bool, largest: usize) -> Result<&[u8], String> {
        let picture = Self::picture(&self.picture);
        let encoded = self.encoder.show(picture, whole, largest);
        encoded.ok_or_else(|| "x264 failed".into())
    }

    fn improve(&mut self, rows: Range<u16>, quantizer: u8) -> Result<&[u8], String> {
        let picture = Self::picture(&self.picture);
        let encoded = self.encoder.improve(picture, rows, quantizer);
        encoded.ok_or_else(|| "x264 failed".into())
    }
}

impl Encoder for fae_nvenc::Encoder {
    fn load(&mut self, pixels: &Pixels) -> Result<(), String> {
        match pixels {
            Pixels::OnNvidia(memory) => self.load(memory),
            Pixels::InMemory(_) => Err("The picture isn't on the GPU".into()),
        }
    }

    fn show(&mut self, whole: bool, largest: usize) -> Result<&[u8], String> {
        self.show(whole, largest)
    }

    fn improve(&mut self, rows: Range<u16>, quantizer: u8) -> Result<&[u8], String> {
        self.improve(rows, quantizer)
    }
}
