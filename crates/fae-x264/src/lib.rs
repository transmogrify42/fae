//! Encodes H.264 on the CPU with the bundled x264, tuned for the least delay.

use std::ffi::c_int;
use std::ptr::NonNull;

#[repr(C)]
struct Raw {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn fae_x264_open(
        width: c_int,
        height: c_int,
        full_color: c_int,
        frames_per_second: c_int,
        threads: c_int,
    ) -> *mut Raw;
    fn fae_x264_encode(
        encoder: *mut Raw,
        planes: *const *const u8,
        strides: *const c_int,
        whole: c_int,
        quantizer: c_int,
        kilobits_per_second: c_int,
        data: *mut *const u8,
    ) -> c_int;
    fn fae_x264_close(encoder: *mut Raw);
}

#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub width: u16,
    pub height: u16,
    /// 4:4:4, where every pixel has its own color. Otherwise 4:2:0, where four share one.
    pub full_color: bool,
    pub frames_per_second: u16,
    pub threads: u16,
}

/// A picture in BT.709 color with limited range, as separate Y, U and V planes.
#[derive(Debug, Clone, Copy)]
pub struct Picture<'a> {
    pub planes: [&'a [u8]; 3],
    pub strides: [usize; 3],
}

pub struct Encoder {
    raw: NonNull<Raw>,
    settings: Settings,
}

// SAFETY: x264 has no ties to the thread that opened it.
unsafe impl Send for Encoder {}

impl Encoder {
    /// None if x264 refuses these settings. In 4:2:0, both sides have to be even.
    pub fn new(settings: Settings) -> Option<Self> {
        let odd = settings.width % 2 == 1 || settings.height % 2 == 1;
        if odd && !settings.full_color {
            return None;
        }
        // SAFETY: it only takes numbers, and returns null if they are wrong.
        let raw = unsafe {
            fae_x264_open(
                settings.width.into(),
                settings.height.into(),
                settings.full_color.into(),
                settings.frames_per_second.into(),
                settings.threads.into(),
            )
        };
        NonNull::new(raw).map(|raw| Self { raw, settings })
    }

    /// Encodes the next frame. A `whole` one can be decoded without those before it.
    /// `quantizer` sets the quality, from 0 (best) to 51. Without it, x264 decides.
    /// Moving pictures get less sharp if they need more than `kilobits_per_second`.
    /// Returns None if x264 fails.
    pub fn encode(
        &mut self,
        picture: Picture,
        whole: bool,
        quantizer: Option<u8>,
        kilobits_per_second: u32,
    ) -> Option<&[u8]> {
        let shrink = if self.settings.full_color { 1 } else { 2 };
        let (width, height) = (self.settings.width.into(), self.settings.height.into());
        let sizes: [(usize, usize); 3] = [
            (width, height),
            (width / shrink, height / shrink),
            (width / shrink, height / shrink),
        ];
        for ((plane, stride), (width, height)) in
            picture.planes.iter().zip(picture.strides).zip(sizes)
        {
            let needed = stride * (height - 1) + width;
            assert!(stride >= width && plane.len() >= needed, "a plane is short");
        }
        let planes = picture.planes.map(<[u8]>::as_ptr);
        let strides = picture.strides.map(|stride| stride as c_int);
        let mut data = std::ptr::null();
        // SAFETY: the planes were checked to hold the whole picture.
        let size = unsafe {
            fae_x264_encode(
                self.raw.as_ptr(),
                planes.as_ptr(),
                strides.as_ptr(),
                whole.into(),
                quantizer.map_or(-1, |quantizer| quantizer.min(51).into()),
                kilobits_per_second.clamp(100, 1_000_000) as c_int,
                &mut data,
            )
        };
        let size = usize::try_from(size).ok().filter(|&size| size > 0)?;
        // SAFETY: x264 keeps these bytes until the next call, which needs `self` again.
        Some(unsafe { std::slice::from_raw_parts(data, size) })
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: it was opened once and is closed once.
        unsafe { fae_x264_close(self.raw.as_ptr()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(full_color: bool) -> Settings {
        Settings {
            width: 320,
            height: 180,
            full_color,
            frames_per_second: 60,
            threads: 2,
        }
    }

    /// The kinds of the parts of a frame: 5 is a whole picture, 1 only the changes.
    fn kinds(data: &[u8]) -> Vec<u8> {
        let starts = data.windows(4).filter(|part| part[..3] == [0, 0, 1]);
        starts.map(|part| part[3] & 31).collect()
    }

    #[test]
    fn every_frame_comes_out_at_once_and_only_asked_ones_are_whole() {
        for full_color in [false, true] {
            let mut encoder = Encoder::new(settings(full_color)).unwrap();
            for frame in 0..5u8 {
                let luma = vec![frame * 40; 320 * 180];
                let picture = Picture {
                    planes: [&luma, &luma, &luma],
                    strides: [320; 3],
                };
                let whole = frame == 0 || frame == 3;
                let kinds = kinds(encoder.encode(picture, whole, None, 20_000).unwrap());
                assert_eq!(kinds.contains(&5), whole, "{frame}: {kinds:?}");
                assert_eq!(kinds.contains(&1), !whole, "{frame}: {kinds:?}");
            }
        }
    }

    #[test]
    fn the_rate_can_change_at_any_time() {
        let mut encoder = Encoder::new(settings(false)).unwrap();
        // Noise that is different in every frame.
        let mut seed = 1_u32;
        let mut average = |rate| {
            let mut bytes = 0;
            for frame in 0..60 {
                let noise = (0..320 * 180).map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (seed >> 24) as u8
                });
                let luma: Vec<u8> = noise.collect();
                let picture = Picture {
                    planes: [&luma, &luma, &luma],
                    strides: [320; 3],
                };
                bytes += encoder
                    .encode(picture, frame == 0, None, rate)
                    .unwrap()
                    .len();
            }
            bytes * 8 / 1000
        };
        let [high, low, again] = [16_000, 4_000, 16_000].map(&mut average);
        assert!(high > 2 * low && again > 2 * low, "{high} {low} {again}");
        assert!(low < 6_000, "{low}");
    }

    #[test]
    fn odd_sizes_need_full_color() {
        for full_color in [false, true] {
            let settings = Settings {
                width: 321,
                ..settings(full_color)
            };
            assert_eq!(Encoder::new(settings).is_some(), full_color);
        }
    }

    #[test]
    #[should_panic(expected = "a plane is short")]
    fn short_planes_are_refused() {
        let mut encoder = Encoder::new(settings(false)).unwrap();
        let picture = Picture {
            planes: [&[0; 100]; 3],
            strides: [320; 3],
        };
        encoder.encode(picture, true, None, 20_000);
    }
}
