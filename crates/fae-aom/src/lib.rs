//! Encodes AV1 on the CPU with libaom, tuned for the least delay and for text. It needs far less
//! data than H.264 for a desktop, but more of the computer.

use libaom_sys as aom;
use std::ffi::{c_int, c_uint};
use std::mem::MaybeUninit;
use std::ops::Range;

#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub width: u16,
    pub height: u16,
    pub frames_per_second: u16,
    pub threads: u16,
}

/// Blocks have this many pixels on each side.
const SIDE: u16 = 16;

/// How good `show` makes a picture if there is room, from 0 (best) to 63. Much like 23 in x264.
const GOOD: c_uint = 24;
const WORST: c_uint = 63;

/// The fastest that still finds text that has moved.
const SPEED: c_int = 10;

/// More than any frame needs, in kilobits per second.
const NO_LIMIT: usize = 2_000_000;

/// What a new block of text takes with these quantizers, in bytes. Measured with whole pages.
const NEW_BLOCK: [(c_uint, usize); 5] = [(GOOD, 90), (36, 49), (48, 30), (56, 24), (WORST, 15)];

/// What so many new blocks of text take with this quantizer, in bytes.
fn text(blocks: usize, quantizer: c_uint) -> f64 {
    let after = NEW_BLOCK.partition_point(|(of, _)| *of < quantizer);
    let (high, more) = NEW_BLOCK[after.min(NEW_BLOCK.len() - 1)];
    let (low, most) = NEW_BLOCK[after.saturating_sub(1).min(NEW_BLOCK.len() - 1)];
    let share = f64::from(quantizer.saturating_sub(low)) / f64::from((high - low).max(1));
    blocks as f64 * (most as f64 + (more as f64 - most as f64) * share.min(1.0))
}

/// The best quantizer with which so many new blocks fit, if they take this share of what text does.
fn best_for(new_blocks: usize, share: f64, largest: usize) -> c_uint {
    (GOOD..WORST)
        .find(|quantizer| text(new_blocks, *quantizer) * share <= largest as f64)
        .unwrap_or(WORST)
}

/// Most pictures take less than text. So little of it still counts, and this much less after each picture.
const LEAST_SHARE: f64 = 0.02;
const FORGET: f64 = 0.7;

/// libaom's numbers for the kinds of color.
const BT709: c_int = 1;
const FULL_COLOR: c_uint = 1;

pub struct Encoder {
    /// In a place of its own, because libaom may keep pointers to it.
    context: Box<aom::aom_codec_ctx_t>,
    config: aom::aom_codec_enc_cfg_t,
    /// Which blocks may change, with 1 for each.
    active: Vec<u8>,
    /// How many frames there were.
    count: i64,
    /// How much new blocks took lately, compared to text.
    share: f64,
    /// How coarse the last frame is.
    quantizer: u8,
}

// SAFETY: libaom has no ties to the thread that opened it.
unsafe impl Send for Encoder {}

fn check(result: aom::aom_codec_err_t) -> Result<(), String> {
    if result == aom::AOM_CODEC_OK {
        Ok(())
    } else {
        Err(format!("libaom failed with error {result}"))
    }
}

impl Encoder {
    pub fn new(settings: Settings) -> Result<Self, String> {
        let mut config = MaybeUninit::uninit();
        // SAFETY: this fills the settings in, or fails.
        let mut config: aom::aom_codec_enc_cfg_t = unsafe {
            let kind = aom::aom_codec_av1_cx();
            let usage = aom::AOM_USAGE_REALTIME;
            check(aom::aom_codec_enc_config_default(
                kind,
                config.as_mut_ptr(),
                usage,
            ))?;
            config.assume_init()
        };
        config.g_profile = FULL_COLOR;
        config.g_w = settings.width.into();
        config.g_h = settings.height.into();
        config.g_threads = settings.threads.into();
        config.g_timebase.num = 1;
        config.g_timebase.den = settings.frames_per_second.into();
        config.g_lag_in_frames = 0;
        // Whole pictures are large, so they are sent only when asked for.
        config.kf_mode = aom::AOM_KF_DISABLED;
        // Every frame gets its own limit, so none may count on what others have left.
        config.rc_end_usage = aom::AOM_CBR;
        config.rc_buf_sz = 100;
        config.rc_buf_initial_sz = 50;
        config.rc_buf_optimal_sz = 50;
        config.rc_undershoot_pct = 100;
        config.rc_overshoot_pct = 0;
        config.rc_dropframe_thresh = 0;
        config.rc_min_quantizer = GOOD;
        config.rc_max_quantizer = WORST;

        let mut context = Box::new(MaybeUninit::zeroed());
        // SAFETY: it fills the context in, or fails. Zeros are a context that isn't open.
        let context = unsafe {
            let kind = aom::aom_codec_av1_cx();
            let version = aom::AOM_ENCODER_ABI_VERSION as c_int;
            check(aom::aom_codec_enc_init_ver(
                context.as_mut_ptr(),
                kind,
                &config,
                0,
                version,
            ))?;
            context.assume_init()
        };
        let blocks = |pixels: u16| usize::from(pixels.div_ceil(SIDE));
        let mut encoder = Self {
            context,
            config,
            active: vec![1; blocks(settings.width) * blocks(settings.height)],
            count: 0,
            share: 1.0,
            quantizer: 0,
        };
        for (setting, value) in [
            (aom::AOME_SET_CPUUSED, SPEED),
            (aom::AV1E_SET_ROW_MT, 1),
            // Two on each side.
            (aom::AV1E_SET_TILE_COLUMNS, 1),
            (aom::AV1E_SET_TILE_ROWS, 1),
            (aom::AV1E_SET_TUNE_CONTENT, aom::AOM_CONTENT_SCREEN as c_int),
            // This would sharpen the picture bit by bit, which Fae does by itself.
            (aom::AV1E_SET_AQ_MODE, 0),
            (aom::AV1E_SET_COLOR_PRIMARIES, BT709),
            (aom::AV1E_SET_TRANSFER_CHARACTERISTICS, BT709),
            (aom::AV1E_SET_MATRIX_COEFFICIENTS, BT709),
        ] {
            encoder.set(setting, value)?;
        }
        Ok(encoder)
    }

    /// Only for settings that are one number.
    fn set(&mut self, setting: aom::aome_enc_control_id, value: c_int) -> Result<(), String> {
        // SAFETY: the context is open, and all of these settings take an int.
        check(unsafe { aom::aom_codec_control(&mut *self.context, setting as c_int, value) })
    }

    /// Encodes the picture as well as that is possible with about this many bytes. The planes are
    /// Y, U and V in BT.709 color with limited range, with a value for each pixel and no gaps. A
    /// `whole` frame can be decoded without those before it.
    ///
    /// libaom learns from each frame how large the next one gets, so it is far off if everything is new.
    /// Then `new_blocks` says how many blocks of 16 pixels are.
    pub fn show(
        &mut self,
        planes: [&[u8]; 3],
        whole: bool,
        largest: usize,
        new_blocks: Option<usize>,
    ) -> Result<&[u8], String> {
        self.active.fill(1);
        let Some(blocks) = new_blocks.filter(|blocks| *blocks > 0) else {
            return self.encode(planes, whole, largest, GOOD..WORST);
        };
        let best = best_for(blocks, self.share, largest);
        let frame: *const [u8] = self.encode(planes, whole, largest, best..WORST)?;
        // At once if it was more than expected, because the next one can be as large.
        let share = frame.len() as f64 / text(blocks, self.quantizer.into());
        self.share = share.max(self.share * FORGET).clamp(LEAST_SHARE, 1.0);
        // SAFETY: libaom keeps the bytes until it encodes again, which needs `self` again.
        Ok(unsafe { &*frame })
    }

    /// How coarse the last frame is, from 0 to 63.
    pub fn quantizer(&self) -> u8 {
        self.quantizer
    }

    /// Improves only these rows of the last picture. Blocks of 16 rows belong together. The
    /// quantizer sets the quality, from 0 (best) to 63.
    pub fn improve(
        &mut self,
        planes: [&[u8]; 3],
        rows: Range<u16>,
        quantizer: u8,
    ) -> Result<&[u8], String> {
        let across = (self.config.g_w as usize).div_ceil(SIDE.into());
        for (blocks, row) in self.active.chunks_mut(across).zip(0..) {
            blocks.fill(rows.contains(&(row * SIDE)).into());
        }
        let quantizer = c_uint::from(quantizer).min(WORST);
        self.encode(planes, false, usize::MAX, quantizer..quantizer)
    }

    fn encode(
        &mut self,
        planes: [&[u8]; 3],
        whole: bool,
        largest: usize,
        quantizers: Range<c_uint>,
    ) -> Result<&[u8], String> {
        let (width, height) = (self.config.g_w, self.config.g_h);
        let needed = width as usize * height as usize;
        assert!(
            planes.iter().all(|plane| plane.len() >= needed),
            "a plane is short"
        );
        let bits = largest.saturating_mul(8 * self.config.g_timebase.den as usize);
        let config = &mut self.config;
        let new = (bits / 1000).clamp(100, NO_LIMIT) as c_uint;
        let quantizers = [quantizers.start, quantizers.end];
        if [config.rc_min_quantizer, config.rc_max_quantizer] != quantizers {
            [config.rc_min_quantizer, config.rc_max_quantizer] = quantizers;
            config.rc_target_bitrate = new;
            // SAFETY: the context is open.
            check(unsafe { aom::aom_codec_enc_config_set(&mut *self.context, config) })?;
        } else if config.rc_target_bitrate != new {
            config.rc_target_bitrate = new;
            self.set(aom::AV1E_SET_BITRATE_ONE_PASS_CBR, new as c_int)?;
        }

        let mut active = aom::aom_active_map_t {
            active_map: self.active.as_mut_ptr(),
            rows: height.div_ceil(SIDE.into()),
            cols: width.div_ceil(SIDE.into()),
        };
        self.count += 1;
        // Its size differs between systems.
        let flags = u32::from(whole) * aom::AOM_EFLAG_FORCE_KF;
        let flags = flags as aom::aom_enc_frame_flags_t;
        let mut image = MaybeUninit::zeroed();
        // SAFETY: the map has a byte for each block, and was checked to hold the planes. libaom
        // copies both, and only reads the planes.
        unsafe {
            let context = &mut *self.context;
            let setting = aom::AOME_SET_ACTIVEMAP as c_int;
            check(aom::aom_codec_control(context, setting, &raw mut active))?;
            let first = planes[0].as_ptr().cast_mut();
            let format = aom::AOM_IMG_FMT_I444;
            if aom::aom_img_wrap(image.as_mut_ptr(), format, width, height, 1, first).is_null() {
                return Err("libaom refused the desktop's size".into());
            }
            let mut image = image.assume_init();
            for (index, plane) in planes.into_iter().enumerate() {
                image.planes[index] = plane.as_ptr().cast_mut();
                image.stride[index] = width as c_int;
            }
            check(aom::aom_codec_encode(context, &image, self.count, 1, flags))?;
            let mut quantizer: c_int = 0;
            let setting = aom::AOME_GET_LAST_QUANTIZER_64 as c_int;
            check(aom::aom_codec_control(context, setting, &raw mut quantizer))?;
            self.quantizer = quantizer as u8;
        }
        self.frame()
    }

    /// What the last call has encoded.
    fn frame(&mut self) -> Result<&[u8], String> {
        let mut place = std::ptr::null();
        loop {
            // SAFETY: the context is open, and `place` is only for this call.
            let packet = unsafe {
                aom::aom_codec_get_cx_data(&mut *self.context, &mut place)
                    .as_ref()
                    .ok_or("libaom encoded nothing")?
            };
            if packet.kind == aom::AOM_CODEC_CX_FRAME_PKT {
                // SAFETY: the kind says that it has this. libaom keeps the bytes until the next
                // call, which needs `self` again.
                return Ok(unsafe {
                    let frame = packet.data.frame;
                    std::slice::from_raw_parts(frame.buf.cast(), frame.sz)
                });
            }
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: it was opened once and is closed once.
        unsafe { aom::aom_codec_destroy(&mut *self.context) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_av1d::{Decoder, PlanarImageComponent, Settings as Decoding};

    const WIDTH: usize = 330;
    const HEIGHT: usize = 214;

    fn encoder() -> Encoder {
        let settings = Settings {
            width: WIDTH as u16,
            height: HEIGHT as u16,
            frames_per_second: 60,
            threads: 2,
        };
        Encoder::new(settings).unwrap()
    }

    fn decoder() -> Decoder {
        let mut settings = Decoding::new();
        settings.set_max_frame_delay(1);
        Decoder::with_settings(&settings).unwrap()
    }

    /// Something like text, which is different for each `number`.
    fn picture(number: usize) -> Vec<u8> {
        let pixels = (0..WIDTH * HEIGHT).map(|i| {
            let (x, y) = (i % WIDTH / 3, i / WIDTH / 3);
            let mixed = (x * 7919 + y * 104_729 + number * 31).wrapping_mul(2_654_435_761);
            if mixed >> 13 & 3 == 0 { 40 } else { 220 }
        });
        pixels.collect()
    }

    /// The average error in some rows of Y.
    fn error(decoder: &mut Decoder, data: &[u8], wanted: &[u8], rows: Range<usize>) -> f64 {
        decoder.send_data(data.into(), None, None, None).unwrap();
        let decoded = decoder.get_picture().unwrap();
        let plane = decoded.plane(PlanarImageComponent::Y);
        let stride = decoded.stride(PlanarImageComponent::Y) as usize;
        let count = rows.len() * WIDTH;
        let errors = rows.map(|row| {
            let new = &plane[row * stride..][..WIDTH];
            let pairs = new.iter().zip(&wanted[row * WIDTH..]);
            pairs.map(|(a, b)| u64::from(a.abs_diff(*b))).sum::<u64>()
        });
        errors.sum::<u64>() as f64 / count as f64
    }

    #[test]
    fn every_frame_comes_out_at_once_and_within_its_limit() {
        let mut encoder = encoder();
        let mut decoder = decoder();
        let (mut large, mut small) = (0, 0);
        for number in 0..12 {
            let new = picture(number);
            let largest = if number < 6 { 100_000 } else { 3_000 };
            let data = encoder.show([&new; 3], number == 0, largest, None).unwrap();
            if number > 0 {
                *if number < 6 { &mut large } else { &mut small } += data.len();
            }
            let error = error(&mut decoder, data, &new, 0..HEIGHT);
            assert!(number >= 6 || error < 6.0, "{number}: {error}");
        }
        assert!(large / 5 > 3_000 && small / 6 < 4_500, "{large}, {small}");
    }

    #[test]
    fn something_new_is_small_from_the_start() {
        let sizes = [None, Some(WIDTH * HEIGHT / 256)].map(|new_blocks| {
            let mut encoder = encoder();
            let blank = vec![235; WIDTH * HEIGHT];
            encoder.show([&blank; 3], true, 100_000, None).unwrap();
            for _ in 0..3 {
                encoder.show([&blank; 3], false, 3_000, None).unwrap();
            }
            let new = picture(1);
            let data = encoder.show([&new; 3], false, 3_000, new_blocks);
            data.unwrap().len()
        });
        assert!(sizes[1] * 2 < sizes[0], "{sizes:?}");
    }

    #[test]
    fn only_the_chosen_rows_improve() {
        let mut encoder = encoder();
        let mut decoder = decoder();
        let new = picture(0);
        let data = encoder.show([&new; 3], true, 1_000, None).unwrap();
        let before = error(&mut decoder, data, &new, 0..HEIGHT);
        let data = encoder.improve([&new; 3], 0..64, 4).unwrap().to_vec();
        let above = error(&mut decoder, &data, &new, 0..60);
        assert!(above < 1.5 && above < before / 2.0, "{before}, {above}");
        // The rest is as it was, so improving it takes data again.
        let rest = encoder.improve([&new; 3], 64..HEIGHT as u16, 4).unwrap();
        assert!(rest.len() > data.len(), "{}, {}", data.len(), rest.len());
        let below = error(&mut decoder, rest, &new, 64..HEIGHT);
        assert!(below < 1.5, "{below}");
    }
}
