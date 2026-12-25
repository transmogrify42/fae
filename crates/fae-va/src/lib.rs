//! Encodes H.264 on AMD's and Intel's GPUs, with Vulkan or with VA-API. Whoever uses this doesn't
//! need to know which.

#![cfg(target_os = "linux")]

mod headers;
mod quality;
mod va;
mod vulkan;

use std::ops::Range;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::sync::Arc;

#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub width: u16,
    pub height: u16,
    pub frames_per_second: u16,
}

/// A part of a picture, as OpenGL can use it.
pub struct Plane {
    /// The kind of its pixels, as in drm_fourcc.h.
    pub format: u32,
    /// How the driver arranges them.
    pub modifier: u64,
    pub memory: OwnedFd,
    /// Where it starts, and how far its rows are apart.
    pub offset: u32,
    pub pitch: u32,
}

/// A GPU, and a way to encode on it.
pub enum Gpu {
    Vulkan(Arc<vulkan::Device>),
    Va(Arc<va::Display>),
}

/// A picture on the GPU, for OpenGL to draw to.
pub enum Picture {
    Vulkan(vulkan::Picture),
    Va {
        video: va::Surface,
        screen: va::Surface,
    },
}

/// Encodes with the least delay. A new picture has to be loaded first.
pub struct Encoder {
    with: With,
    picture: Option<Arc<Picture>>,
}

enum With {
    Vulkan(Box<vulkan::Encoder>),
    Va(Box<va::Encoder>, va::Reader),
}

const ANOTHER: &str = "The picture is for another encoder";
const NOTHING: &str = "There is no picture yet";

impl Gpu {
    /// All ways to encode on the GPU that has this file in /dev/dri. The best one is first. Fails if
    /// there is none.
    pub fn open(render_node: &Path) -> Result<Vec<Self>, String> {
        let vulkan = vulkan::Device::open(render_node).map(Self::Vulkan);
        let va = va::Display::open(render_node).map(Self::Va);
        match (vulkan, va) {
            (Err(vulkan), Err(va)) => Err(format!("{vulkan}. {va}")),
            (vulkan, va) => Ok(vulkan.into_iter().chain(va).collect()),
        }
    }

    /// What people know it by.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Vulkan(_) => "Vulkan",
            Self::Va(_) => "VA-API",
        }
    }

    /// Both sides have to be even. Fails if the GPU can't encode that size.
    pub fn encoder(&self, settings: Settings) -> Result<Encoder, String> {
        let with = match self {
            Self::Vulkan(device) => With::Vulkan(Box::new(vulkan::Encoder::new(device, settings)?)),
            Self::Va(display) => With::Va(
                Box::new(va::Encoder::new(display, settings)?),
                va::Reader::new(display, settings.width, settings.height)?,
            ),
        };
        Ok(Encoder {
            with,
            picture: None,
        })
    }

    /// Memory for a picture of this size.
    pub fn picture(&self, width: u16, height: u16) -> Result<Picture, String> {
        Ok(match self {
            Self::Vulkan(device) => Picture::Vulkan(vulkan::Picture::new(device, width, height)?),
            Self::Va(display) => Picture::Va {
                video: va::Encoder::picture(display, width, height)?,
                screen: va::Surface::screen(display, width, height)?,
            },
        })
    }
}

impl Picture {
    /// Where to draw: the light, the colors with half as many pixels on each side, and the screen.
    /// The first two are for the encoder, in BT.709 color with limited range. They are as large as
    /// `full` says, and repeat the last pixels there. The screen is blue, green, red and an
    /// unused byte.
    pub fn planes(&self) -> Result<[Plane; 3], String> {
        let planes = match self {
            Self::Vulkan(picture) => picture.planes()?,
            Self::Va { video, screen } => {
                let mut planes = video.planes()?;
                planes.extend(screen.planes()?);
                planes
            }
        };
        let planes = planes.try_into();
        planes.map_err(|_| "The driver has pictures of an unknown kind".into())
    }
}

impl Encoder {
    /// OpenGL must be done with the picture, and may only use it again when this has another one.
    pub fn load(&mut self, picture: &Arc<Picture>) -> Result<(), String> {
        match (&mut self.with, &**picture) {
            (With::Vulkan(encoder), Picture::Vulkan(picture)) => encoder.load(picture)?,
            (With::Va(..), Picture::Va { .. }) => {}
            _ => return Err(ANOTHER.into()),
        }
        self.picture = Some(picture.clone());
        Ok(())
    }

    /// Encodes the picture as well as that is possible with about this many bytes. A `whole`
    /// frame can be decoded without those before it.
    pub fn show(&mut self, whole: bool, largest: usize) -> Result<&[u8], String> {
        match (&mut self.with, self.picture.as_deref().ok_or(NOTHING)?) {
            (With::Vulkan(encoder), _) => encoder.show(whole, largest),
            (With::Va(encoder, _), Picture::Va { video, .. }) => {
                encoder.show(video, whole, largest)
            }
            _ => Err(ANOTHER.into()),
        }
    }

    /// Improves only these rows of the last picture. Blocks of 16 rows belong together. The
    /// quantizer sets the quality, from 0 (best) to 51.
    pub fn improve(&mut self, rows: Range<u16>, quantizer: u8) -> Result<&[u8], String> {
        match (&mut self.with, self.picture.as_deref().ok_or(NOTHING)?) {
            (With::Vulkan(encoder), _) => encoder.improve(rows, quantizer),
            (With::Va(encoder, _), Picture::Va { video, .. }) => {
                encoder.improve(video, rows, quantizer)
            }
            _ => Err(ANOTHER.into()),
        }
    }

    /// Copies these rows of the screen to the CPU, without gaps between them.
    pub fn read(&self, rows: Range<usize>, pixels: &mut [u8]) -> Result<(), String> {
        match (&self.with, self.picture.as_deref().ok_or(NOTHING)?) {
            (With::Vulkan(encoder), Picture::Vulkan(picture)) => {
                encoder.read(picture, rows, pixels)
            }
            (With::Va(_, reader), Picture::Va { screen, .. }) => reader.read(screen, rows, pixels),
            _ => Err(ANOTHER.into()),
        }
    }
}

/// The size that encoders use for this many pixels.
pub fn full(pixels: u16) -> u16 {
    headers::blocks(pixels) * 16
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: Settings = Settings {
        width: 1920,
        height: 1080,
        frames_per_second: 60,
    };

    /// The kinds of the parts of a frame: 5 is a whole picture, 1 only the changes.
    fn kinds(data: &[u8]) -> Vec<u8> {
        let starts = data.windows(4).filter(|part| part[..3] == [0, 0, 1]);
        starts.map(|part| part[3] & 31).collect()
    }

    /// Each way to encode that this computer has.
    fn ways() -> Vec<(Gpu, Encoder, Arc<Picture>)> {
        let node = std::env::var("FAE_GPU").unwrap_or("/dev/dri/renderD128".into());
        let start = |gpu: Gpu| {
            println!("{}", gpu.name());
            let mut encoder = gpu.encoder(SETTINGS).unwrap();
            let picture = gpu.picture(SETTINGS.width, SETTINGS.height).unwrap();
            let picture = Arc::new(picture);
            encoder.load(&picture).unwrap();
            (gpu, encoder, picture)
        };
        Gpu::open(Path::new(&node))
            .unwrap()
            .into_iter()
            .map(start)
            .collect()
    }

    #[test]
    #[ignore = "needs a GPU"]
    fn every_frame_comes_out_at_once_and_only_asked_ones_are_whole() {
        for (_gpu, mut encoder, _picture) in ways() {
            for frame in 0..5 {
                let whole = frame == 0 || frame == 3;
                let kinds = kinds(encoder.show(whole, 100_000).unwrap());
                assert_eq!(kinds.contains(&5), whole, "{frame}: {kinds:?}");
                assert_eq!(kinds.contains(&7), whole, "{frame}: {kinds:?}");
                assert_eq!(kinds.contains(&1), !whole, "{frame}: {kinds:?}");
            }
            encoder.improve(0..512, 12).unwrap();
            let mut row = vec![0; usize::from(SETTINGS.width) * 4];
            encoder.read(1079..1080, &mut row).unwrap();
        }
    }

    #[test]
    #[ignore = "needs a GPU"]
    fn a_picture_is_shared_in_three_parts() {
        for (_gpu, _encoder, picture) in ways() {
            let planes = picture.planes().unwrap();
            let formats = planes.each_ref().map(|plane| plane.format.to_le_bytes());
            assert_eq!(formats, [*b"R8  ", *b"GR88", *b"XR24"]);
        }
    }
}
