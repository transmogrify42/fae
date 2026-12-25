//! Decodes the video that desktops send over slow connections.

use rusty_av1d::{Decoder, PixelLayout, PlanarImageComponent, Settings};

pub struct Av1(Decoder);

/// Y, U and V with a value for each pixel.
pub struct Decoded {
    pub size: (usize, usize),
    pub planes: [Vec<u8>; 3],
    /// From one row to the next, in bytes.
    pub strides: [usize; 3],
}

impl Av1 {
    /// Two on each side is how the desktop divides pictures.
    const THREADS: u32 = 4;

    /// None if this computer can't.
    pub fn new() -> Option<Self> {
        let mut settings = Settings::new();
        settings.set_n_threads(Self::THREADS);
        // Otherwise it would wait for more pictures.
        settings.set_max_frame_delay(1);
        Decoder::with_settings(&settings).ok().map(Self)
    }

    /// None if something is damaged, or has no color for each pixel.
    pub fn decode(&mut self, data: &[u8]) -> Option<Decoded> {
        self.0.send_data(data.into(), None, None, None).ok()?;
        let picture = self.0.get_picture().ok()?;
        if picture.pixel_layout() != PixelLayout::I444 || picture.bit_depth() != 8 {
            return None;
        }
        let parts = [
            PlanarImageComponent::Y,
            PlanarImageComponent::U,
            PlanarImageComponent::V,
        ];
        Some(Decoded {
            size: (picture.width() as usize, picture.height() as usize),
            planes: parts.map(|part| picture.plane(part).to_vec()),
            strides: parts.map(|part| picture.stride(part) as usize),
        })
    }
}
