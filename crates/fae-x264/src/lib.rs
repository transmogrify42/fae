//! Encodes H.264 on the CPU with the bundled x264, tuned for the least delay.

use std::ffi::c_int;
use std::ops::Range;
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
        quality: c_int,
        saves_data: c_int,
        more_effort: c_int,
    ) -> *mut Raw;
    fn fae_x264_encode(
        encoder: *mut Raw,
        planes: *const *const u8,
        strides: *const c_int,
        whole: c_int,
        quantizer: c_int,
        top: c_int,
        bottom: c_int,
        kilobits: c_int,
        data: *mut *const u8,
        worse_by: *mut f32,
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
    /// How good `show` makes a picture if there is room, from 0 (best) to 51.
    pub quality: u8,
    /// Packs the same pictures into less data, which takes half as long again.
    pub saves_data: bool,
    /// Takes about twice as long, and makes better pictures of the same size.
    pub more_effort: bool,
}

/// A picture in BT.709 color with limited range, as separate Y, U and V planes.
#[derive(Debug, Clone, Copy)]
pub struct Picture<'a> {
    pub planes: [&'a [u8]; 3],
    pub strides: [usize; 3],
}

pub struct Frame<'a> {
    pub data: &'a [u8],
    /// How much higher the quantizer is than for `Settings::quality`, because there wasn't
    /// enough room. With 6 more, the errors are twice as large.
    pub worse_by: f32,
}

/// More than any frame needs, in kilobits.
const NO_LIMIT: c_int = 20_000;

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
                settings.quality.into(),
                settings.saves_data.into(),
                settings.more_effort.into(),
            )
        };
        NonNull::new(raw).map(|raw| Self { raw, settings })
    }

    /// Encodes the picture as well as that is possible with about this many bytes. A
    /// `whole` frame can be decoded without those before it. Returns None if x264 fails.
    pub fn show(&mut self, picture: Picture, whole: bool, largest: usize) -> Option<Frame<'_>> {
        let kilobits = (largest / 125).clamp(8, NO_LIMIT as usize) as c_int;
        self.encode(picture, whole, -1, &(0..0), kilobits)
    }

    /// Improves only these rows of the last picture. Blocks of 16 rows belong together. The
    /// quantizer sets the quality, from 0 (best) to 51.
    pub fn improve(&mut self, picture: Picture, rows: Range<u16>, quantizer: u8) -> Option<&[u8]> {
        let quantizer = quantizer.min(51).into();
        let frame = self.encode(picture, false, quantizer, &rows, NO_LIMIT);
        frame.map(|frame| frame.data)
    }

    fn encode(
        &mut self,
        picture: Picture,
        whole: bool,
        quantizer: c_int,
        rows: &Range<u16>,
        kilobits: c_int,
    ) -> Option<Frame<'_>> {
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
        let (mut data, mut worse_by) = (std::ptr::null(), 0.0);
        // SAFETY: the planes were checked to hold the whole picture.
        let size = unsafe {
            fae_x264_encode(
                self.raw.as_ptr(),
                planes.as_ptr(),
                strides.as_ptr(),
                whole.into(),
                quantizer,
                rows.start.into(),
                rows.end.into(),
                kilobits,
                &mut data,
                &mut worse_by,
            )
        };
        let size = usize::try_from(size).ok().filter(|&size| size > 0)?;
        // SAFETY: x264 keeps these bytes until the next call, which needs `self` again.
        let data = unsafe { std::slice::from_raw_parts(data, size) };
        Some(Frame { data, worse_by })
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
            quality: 23,
            saves_data: false,
            more_effort: false,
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
                let kinds = kinds(encoder.show(picture, whole, 100_000).unwrap().data);
                assert_eq!(kinds.contains(&5), whole, "{frame}: {kinds:?}");
                assert_eq!(kinds.contains(&1), !whole, "{frame}: {kinds:?}");
            }
        }
    }

    #[test]
    fn frames_stay_within_the_limit() {
        let mut encoder = Encoder::new(settings(false)).unwrap();
        // Noise that is different in every frame.
        let mut seed = 1_u32;
        for (frame, limit) in [20_000, 20_000, 4_000, 4_000, 20_000, 20_000]
            .into_iter()
            .enumerate()
        {
            let noise = (0..320 * 180).map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            });
            let luma: Vec<u8> = noise.collect();
            let picture = Picture {
                planes: [&luma, &luma, &luma],
                strides: [320; 3],
            };
            let encoded = encoder.show(picture, frame == 0, limit);
            let encoded = encoded.unwrap();
            let size = encoded.data.len();
            assert!(size < limit * 5 / 4, "{frame}: {size} of {limit}");
            assert!(size > limit / 2, "{frame}: {size} of {limit}");
            assert!(encoded.worse_by > 8.0, "{frame}: {}", encoded.worse_by);
        }
    }

    #[test]
    fn with_enough_room_nothing_gets_worse() {
        let mut encoder = Encoder::new(settings(false)).unwrap();
        for frame in 0..5 {
            let luma: Vec<u8> = (0..320 * 180_u32)
                .map(|i| ((i + frame) * i / 7 % 251) as u8)
                .collect();
            let picture = Picture {
                planes: [&luma, &luma, &luma],
                strides: [320; 3],
            };
            let encoded = encoder.show(picture, frame == 0, 2_000_000).unwrap();
            assert!(
                encoded.worse_by.abs() < 1.0,
                "{frame}: {}",
                encoded.worse_by
            );
        }
    }

    #[test]
    fn only_the_chosen_rows_get_better() {
        let mut encoder = Encoder::new(settings(false)).unwrap();
        let luma: Vec<u8> = (0..320 * 180_u32)
            .map(|i| (i * i / 7 % 251) as u8)
            .collect();
        let picture = Picture {
            planes: [&luma, &luma, &luma],
            strides: [320; 3],
        };
        encoder.show(picture, true, 5_000).unwrap();
        let mut sharpen = |rows| encoder.improve(picture, rows, 12).unwrap().len();
        let nothing = sharpen(0..0);
        let [half, again, other_half] = [0..96, 0..96, 96..180].map(&mut sharpen);
        assert!(
            half > 3 * nothing && other_half > 3 * nothing,
            "{nothing} {half}"
        );
        assert!(again < half / 3, "{half} {again}");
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
        encoder.show(picture, true, 100_000);
    }
}
