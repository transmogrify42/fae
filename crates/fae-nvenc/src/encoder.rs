//! Encodes a desktop as H.264 with the least delay.

use crate::cuda::{Context, Memory};
use crate::session::{Session, call};
use crate::sys::{self, nvenc::*};
use std::ops::Range;
use std::ptr::null_mut;
use std::sync::Arc;

/// The quality where a frame doesn't need less, from 0 (best) to 51. x264's default.
const QUALITY: u8 = 23;
/// No picture is made finer than this. With a limit for each picture, the encoder ignores `QUALITY`
/// and uses all that the limit allows: 39 Mbit/s for a film that looks as good with 6.
const FINEST: u32 = 19;
/// The same where there is enough data for more, even for the grain of a film.
const FINEST_IF_QUICK: u32 = 11;
/// How much finer colors are than light. Four pixels share one, so its mistakes are larger, and it
/// doesn't take much more data.
const FINER_COLORS: i8 = -3;

/// The worst quality. Small differences to the last frame are then left out.
const WORST: u8 = 51;

/// More than any frame needs, in bits per second.
const NO_LIMIT: u32 = 200_000_000;

#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub width: u16,
    pub height: u16,
    pub frames_per_second: u16,
}

pub struct Encoder {
    // Dropped in this order: first what belongs to the session.
    input: Input,
    output: NV_ENC_OUTPUT_PTR,
    session: Session,
    /// The last picture. Nothing else writes there, so it can be encoded again.
    picture: Memory,
    settings: Settings,
    config: Box<NV_ENC_CONFIG>,
    /// Added to the quality of each block of 16 by 16 pixels.
    offsets: Vec<i8>,
    data: Vec<u8>,
    /// How coarse the last frame is, from 0 to 51.
    quantizer: u8,
    /// Where each block of 16 by 16 pixels probably was in the last frame. It is only one of the places where the
    /// encoder looks.
    hints: Vec<NVENC_EXTERNAL_ME_HINT>,
}

/// The encoder's name for the memory with the picture.
struct Input(NV_ENC_REGISTERED_PTR);

// SAFETY: the pointers only mean something to the session, which can move between threads.
unsafe impl Send for Encoder {}

/// This quality for all kinds of frames.
fn same(quantizer: u32) -> NV_ENC_QP {
    NV_ENC_QP {
        qpInterP: quantizer,
        qpInterB: quantizer,
        qpIntra: quantizer,
    }
}

fn blocks(pixels: u16) -> usize {
    usize::from(pixels).div_ceil(16)
}

impl Encoder {
    /// Both sides have to be even. Fails if the GPU can't encode that size.
    pub fn new(context: &Arc<Context>, settings: Settings) -> Result<Self, String> {
        if settings.width % 2 == 1 || settings.height % 2 == 1 {
            return Err("The desktop's size isn't even".into());
        }
        let session = Session::open(context)?;
        let picture = Self::memory(context, settings.width, settings.height)?;
        let mut config = preset(&session)?;
        configure(&mut config);
        limit(&mut config, NO_LIMIT, NO_LIMIT);
        let mut encoder = Self {
            input: Input(null_mut()),
            output: null_mut(),
            session,
            picture,
            settings,
            config,
            offsets: vec![0; blocks(settings.width) * blocks(settings.height)],
            data: Vec::new(),
            quantizer: 0,
            hints: vec![hint(0); blocks(settings.width) * blocks(settings.height)],
        };
        encoder.start()?;
        Ok(encoder)
    }

    /// Memory for a picture in BT.709 color with limited range: one byte of Y for each
    /// pixel, and below that a U and a V for every four pixels.
    pub fn memory(context: &Arc<Context>, width: u16, height: u16) -> Result<Memory, String> {
        context.memory(width.into(), usize::from(height) * 3 / 2)
    }

    /// Of the pictures it was made for.
    pub fn height(&self) -> u16 {
        self.settings.height
    }

    fn start(&mut self) -> Result<(), String> {
        let session = &self.session;
        let mut params = initial(self.settings, &mut self.config);
        let mut input = NV_ENC_REGISTER_RESOURCE {
            version: sys::REGISTER_RESOURCE_VER,
            resourceType: NV_ENC_INPUT_RESOURCE_TYPE_CUDADEVICEPTR,
            width: self.settings.width.into(),
            height: self.settings.height.into(),
            pitch: self.picture.pitch() as u32,
            resourceToRegister: self.picture.address() as *mut _,
            bufferFormat: NV_ENC_BUFFER_FORMAT_NV12,
            bufferUsage: NV_ENC_INPUT_IMAGE,
            ..Default::default()
        };
        let mut output = NV_ENC_CREATE_BITSTREAM_BUFFER {
            version: sys::CREATE_BITSTREAM_BUFFER_VER,
            ..Default::default()
        };
        // SAFETY: the structures are filled in as nvEncodeAPI.h asks, and the picture has
        // the size that they say and lives as long as the session.
        session.context.with(|| unsafe {
            call!(
                session,
                nvEncInitializeEncoder(&mut params),
                "encode this size"
            )?;
            call!(
                session,
                nvEncRegisterResource(&mut input),
                "use the picture"
            )?;
            self.input = Input(input.registeredResource);
            call!(
                session,
                nvEncCreateBitstreamBuffer(&mut output),
                "allocate memory"
            )?;
            self.output = output.bitstreamBuffer;
            Ok(())
        })
    }

    /// Takes a new picture, from what `memory` returned for the same size.
    pub fn load(&mut self, picture: &Memory) -> Result<(), String> {
        self.picture.copy_from(picture)?;
        self.session.context.finish()
    }

    /// Copies the brightness of these columns of the picture off the GPU, row by row.
    pub fn brightness(&self, columns: Range<usize>, bytes: &mut [u8]) -> Result<(), String> {
        let rows = 0..self.settings.height.into();
        self.picture.download_part(columns, rows, bytes)
    }

    /// Says how many rows further down the content of the next frame was in the last one. By itself, the encoder
    /// only finds what has moved a few pixels.
    pub fn expect(&mut self, down: i32) {
        let down = if down.abs() <= FARTHEST { down } else { 0 };
        self.hints.fill(hint(down));
    }

    /// Encodes the picture as well as that is possible with about this many bytes. A
    /// `whole` frame can be decoded without those before it.
    pub fn show(&mut self, whole: bool, largest: usize) -> Result<&[u8], String> {
        // The driver describes the limit as a buffer that every frame may empty and that is
        // full again for the next one.
        let bits = u32::try_from(largest * 8).map_or(NO_LIMIT, |bits| bits.min(NO_LIMIT));
        let rate = bits.saturating_mul(self.settings.frames_per_second.into());
        self.offsets.fill(0);
        self.adjust(|config| limit(config, rate.min(NO_LIMIT), bits))?;
        self.encode(whole)
    }

    /// How coarse the last frame is on average, from 0 to 51.
    pub fn quantizer(&self) -> u8 {
        self.quantizer
    }

    /// Improves only these rows of the last picture. Blocks of 16 rows belong together. The
    /// quantizer sets the quality, from 0 (best) to 51.
    pub fn improve(&mut self, rows: Range<u16>, quantizer: u8) -> Result<&[u8], String> {
        self.expect(0);
        let quantizer = quantizer.min(WORST);
        let across = blocks(self.settings.width);
        for (row, offsets) in (0_u16..).step_by(16).zip(self.offsets.chunks_mut(across)) {
            offsets.fill(if rows.contains(&row) {
                0
            } else {
                (WORST - quantizer) as i8
            });
        }
        self.adjust(|config| {
            limit(config, NO_LIMIT, NO_LIMIT);
            // Setting the lowest and highest quality instead would also hold for the other
            // rows, whatever their offset.
            config.rcParams.rateControlMode = NV_ENC_PARAMS_RC_CONSTQP;
            config.rcParams.set_enableMinQP(0);
            config.rcParams.constQP = same(quantizer.into());
        })?;
        self.encode(false)
    }

    fn adjust(&mut self, change: impl FnOnce(&mut NV_ENC_CONFIG)) -> Result<(), String> {
        let limits = |config: &NV_ENC_CONFIG| {
            let rate = &config.rcParams;
            let quantizer = rate.constQP.qpInterP;
            (
                rate.maxBitRate,
                rate.vbvBufferSize,
                rate.rateControlMode,
                quantizer,
            )
        };
        let before = limits(&self.config);
        change(&mut self.config);
        if limits(&self.config) == before {
            return Ok(());
        }
        self.reconfigure(false)
    }

    /// Makes fine video that is quick to decode, or one that needs less data. The next frame must be whole.
    pub fn be_quick(&mut self, is_quick: bool) -> Result<(), String> {
        // SAFETY: `configure` has filled in this part.
        let h264 = unsafe { &mut self.config.encodeCodecConfig.h264Config };
        // Decoding takes half as long. At the same quality, a film needs a quarter more data.
        h264.entropyCodingMode = if is_quick {
            NV_ENC_H264_ENTROPY_CODING_MODE_CAVLC
        } else {
            NV_ENC_H264_ENTROPY_CODING_MODE_CABAC
        };
        // There are hardly any edges to smooth with enough data.
        h264.disableDeblockingFilterIDC = is_quick.into();
        self.config.rcParams.minQP = same(if is_quick { FINEST_IF_QUICK } else { FINEST });
        self.reconfigure(true)
    }

    fn reconfigure(&mut self, starts_over: bool) -> Result<(), String> {
        let session = &self.session;
        let mut params = NV_ENC_RECONFIGURE_PARAMS {
            version: sys::RECONFIGURE_PARAMS_VER,
            reInitEncodeParams: initial(self.settings, &mut self.config),
            ..Default::default()
        };
        params.set_resetEncoder(starts_over.into());
        params.set_forceIDR(starts_over.into());
        // SAFETY: the encoder has started with the same settings except for what can change.
        session.context.with(|| unsafe {
            call!(
                session,
                nvEncReconfigureEncoder(&mut params),
                "change its settings"
            )
        })
    }

    fn encode(&mut self, whole: bool) -> Result<&[u8], String> {
        let session = &self.session;
        let mut map = NV_ENC_MAP_INPUT_RESOURCE {
            version: sys::MAP_INPUT_RESOURCE_VER,
            registeredResource: self.input.0,
            ..Default::default()
        };
        // SAFETY: the input and output belong to this session. The input stays mapped until
        // the frame is done, which locking the output waits for.
        session.context.with(|| unsafe {
            call!(session, nvEncMapInputResource(&mut map), "use the picture")?;
            let mut each = [NVENC_EXTERNAL_ME_HINT_COUNTS_PER_BLOCKTYPE::default(); 2];
            each[0].set_numCandsPerBlk16x16(1);
            let mut params = NV_ENC_PIC_PARAMS {
                meHintCountsPerBlock: each,
                meExternalHints: self.hints.as_mut_ptr(),
                version: sys::PIC_PARAMS_VER,
                inputWidth: self.settings.width.into(),
                inputHeight: self.settings.height.into(),
                inputPitch: self.picture.pitch() as u32,
                inputBuffer: map.mappedResource,
                outputBitstream: self.output,
                bufferFmt: map.mappedBufferFmt,
                pictureStruct: NV_ENC_PIC_STRUCT_FRAME,
                encodePicFlags: if whole {
                    NV_ENC_PIC_FLAG_FORCEIDR | NV_ENC_PIC_FLAG_OUTPUT_SPSPPS
                } else {
                    0
                },
                qpDeltaMap: self.offsets.as_mut_ptr(),
                qpDeltaMapSize: self.offsets.len() as u32,
                ..Default::default()
            };
            let encoded = call!(session, nvEncEncodePicture(&mut params), "encode a frame")
                .and_then(|()| read(session, self.output, &mut self.data))
                .map(|quantizer| self.quantizer = quantizer);
            let mapped = map.mappedResource;
            encoded.and(call!(
                session,
                nvEncUnmapInputResource(mapped),
                "let go of the picture"
            ))
        })?;
        Ok(&self.data)
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        let session = &self.session;
        // SAFETY: both were made by this session and are not used again.
        let _ = session.context.with(|| unsafe {
            if !self.output.is_null() {
                let _ = call!(
                    session,
                    nvEncDestroyBitstreamBuffer(self.output),
                    "free memory"
                );
            }
            if !self.input.0.is_null() {
                let _ = call!(
                    session,
                    nvEncUnregisterResource(self.input.0),
                    "free memory"
                );
            }
            Ok(())
        });
    }
}

/// Waits for the frame and copies it.
///
/// # Safety
/// The output has to belong to the session, with a frame on its way there. Returns how coarse it is.
unsafe fn read(
    session: &Session,
    output: NV_ENC_OUTPUT_PTR,
    data: &mut Vec<u8>,
) -> Result<u8, String> {
    let mut lock = NV_ENC_LOCK_BITSTREAM {
        version: sys::LOCK_BITSTREAM_VER,
        outputBitstream: output,
        ..Default::default()
    };
    data.clear();
    // SAFETY: guaranteed by the caller. The bytes are valid until the output is unlocked.
    unsafe {
        call!(session, nvEncLockBitstream(&mut lock), "finish a frame")?;
        let size = lock.bitstreamSizeInBytes as usize;
        data.extend_from_slice(std::slice::from_raw_parts(
            lock.bitstreamBufferPtr.cast(),
            size,
        ));
        call!(session, nvEncUnlockBitstream(output), "finish a frame")?;
    }
    Ok(lock.frameAvgQP.min(WORST.into()) as u8)
}

/// The driver's own settings for encoding fast without delay. P4 takes 20% longer than P3 and makes nothing better. P2
/// is faster still, but makes text that scrolls larger.
fn preset(session: &Session) -> Result<Box<NV_ENC_CONFIG>, String> {
    let mut preset = Box::new(NV_ENC_PRESET_CONFIG {
        version: sys::PRESET_CONFIG_VER,
        presetCfg: NV_ENC_CONFIG {
            version: sys::CONFIG_VER,
            ..Default::default()
        },
        ..Default::default()
    });
    // SAFETY: the versions tell the driver which structure to fill in.
    session.context.with(|| unsafe {
        call!(
            session,
            nvEncGetEncodePresetConfigEx(
                sys::CODEC_H264,
                sys::PRESET_P3,
                NV_ENC_TUNING_INFO_ULTRA_LOW_LATENCY,
                &mut *preset
            ),
            "encode without delay"
        )
    })?;
    Ok(Box::new(preset.presetCfg))
}

/// Everything that stays the same.
fn configure(config: &mut NV_ENC_CONFIG) {
    config.profileGUID = sys::H264_PROFILE_HIGH;
    config.gopLength = sys::INFINITE_GOPLENGTH;
    config.frameIntervalP = 1;
    let rate = &mut config.rcParams;
    rate.targetQuality = QUALITY;
    rate.averageBitRate = 0;
    rate.multiPass = NV_ENC_TWO_PASS_QUARTER_RESOLUTION;
    rate.qpMapMode = NV_ENC_QP_MAP_DELTA;
    rate.set_enableAQ(0);
    rate.set_zeroReorderDelay(1);
    rate.cbQPIndexOffset = FINER_COLORS;
    rate.crQPIndexOffset = FINER_COLORS;
    rate.minQP = same(FINEST);

    let mut h264 = NV_ENC_CONFIG_H264::default();
    // SAFETY: the preset is for H.264, so that is what the driver has filled in.
    unsafe {
        h264.clone_from(&config.encodeCodecConfig.h264Config);
    }
    h264.idrPeriod = sys::INFINITE_GOPLENGTH;
    h264.set_repeatSPSPPS(1);
    let color = &mut h264.h264VUIParameters;
    color.videoSignalTypePresentFlag = 1;
    color.videoFormat = NV_ENC_VUI_VIDEO_FORMAT_UNSPECIFIED;
    color.videoFullRangeFlag = 0;
    color.colourDescriptionPresentFlag = 1;
    color.colourPrimaries = NV_ENC_VUI_COLOR_PRIMARIES_BT709;
    color.transferCharacteristics = NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT709;
    color.colourMatrix = NV_ENC_VUI_MATRIX_COEFFS_BT709;
    // Tells decoders that they never have to wait for a later frame.
    color.bitstreamRestrictionFlag = 1;
    config.encodeCodecConfig.h264Config = h264;
}

/// Sets the bits per second, and the bits that one frame may have.
fn limit(config: &mut NV_ENC_CONFIG, rate: u32, frame: u32) {
    config.rcParams.rateControlMode = NV_ENC_PARAMS_RC_VBR;
    config.rcParams.set_enableMinQP(1);
    config.rcParams.maxBitRate = rate;
    config.rcParams.vbvBufferSize = frame;
    config.rcParams.vbvInitialDelay = frame;
}

/// Measured: hints of more rows than this change nothing.
const FARTHEST: i32 = 127;

/// One place to look in: so many rows further down in the last frame.
fn hint(down: i32) -> NVENC_EXTERNAL_ME_HINT {
    let mut hint = NVENC_EXTERNAL_ME_HINT::default();
    hint.set_mvy(down);
    hint.set_lastofPart(1);
    hint.set_lastOfMB(1);
    hint
}

fn initial(settings: Settings, config: &mut NV_ENC_CONFIG) -> NV_ENC_INITIALIZE_PARAMS {
    let (width, height) = (settings.width.into(), settings.height.into());
    let mut each = [NVENC_EXTERNAL_ME_HINT_COUNTS_PER_BLOCKTYPE::default(); 2];
    each[0].set_numCandsPerBlk16x16(1);
    let mut params = NV_ENC_INITIALIZE_PARAMS {
        maxMEHintCountsPerBlock: each,
        version: sys::INITIALIZE_PARAMS_VER,
        encodeGUID: sys::CODEC_H264,
        presetGUID: sys::PRESET_P3,
        tuningInfo: NV_ENC_TUNING_INFO_ULTRA_LOW_LATENCY,
        encodeWidth: width,
        encodeHeight: height,
        darWidth: width,
        darHeight: height,
        frameRateNum: settings.frames_per_second.into(),
        frameRateDen: 1,
        enablePTD: 1,
        encodeConfig: config,
        ..Default::default()
    };
    params.set_enableExternalMEHints(1);
    params
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices;

    const SETTINGS: Settings = Settings {
        width: 1920,
        height: 1080,
        frames_per_second: 60,
    };

    struct Tester {
        encoder: Encoder,
        memory: Memory,
        seed: u32,
    }

    impl Tester {
        fn new() -> Self {
            let gpu = devices().unwrap().remove(0);
            let context = Context::open(&gpu.pci_address).unwrap();
            Self {
                encoder: Encoder::new(&context, SETTINGS).unwrap(),
                memory: Encoder::memory(&context, SETTINGS.width, SETTINGS.height).unwrap(),
                seed: 1,
            }
        }

        /// Loads a picture that no other one resembles.
        /// Weak enough that every limit in these tests can be kept.
        fn load_noise(&mut self) {
            let size = usize::from(SETTINGS.width) * usize::from(SETTINGS.height) * 3 / 2;
            let noise = (0..size).map(|_| {
                self.seed = self
                    .seed
                    .wrapping_mul(1_664_525)
                    .wrapping_add(1_013_904_223);
                (self.seed >> 27) as u8 + 60
            });
            self.memory.upload(&noise.collect::<Vec<_>>()).unwrap();
            self.encoder.load(&self.memory).unwrap();
        }
    }

    #[test]
    #[ignore = "needs an NVIDIA GPU"]
    fn it_can_become_quick_and_back() {
        let mut test = Tester::new();
        for is_quick in [false, true, false] {
            test.encoder.be_quick(is_quick).unwrap();
            for whole in [true, false] {
                test.load_noise();
                let frame = test.encoder.show(whole, 500_000).unwrap();
                // Says how the pictures are packed, after two numbers that are 0 and take a bit each.
                let settings = frame.windows(5).find(|part| part[..4] == [0, 0, 1, 0x68]);
                assert_eq!(settings.is_some(), whole);
                if let Some(settings) = settings {
                    assert_eq!(settings[4] & 0x20 == 0, is_quick);
                }
            }
        }
    }

    #[test]
    #[ignore = "needs an NVIDIA GPU"]
    fn some_rows_come_back_from_the_gpu() {
        let gpu = devices().unwrap().remove(0);
        let context = Context::open(&gpu.pci_address).unwrap();
        let mut memory = context.memory(100, 30).unwrap();
        let bytes: Vec<u8> = (0..3000).map(|i| (i % 251) as u8).collect();
        memory.upload(&bytes).unwrap();
        let mut copy = context.memory(100, 30).unwrap();
        copy.copy_from(&memory).unwrap();
        let mut rows = [0; 700];
        copy.download(5..12, &mut rows).unwrap();
        assert_eq!(rows, bytes[500..1200]);
    }

    /// The kinds of the parts of a frame: 5 is a whole picture, 1 only the changes.
    fn kinds(data: &[u8]) -> Vec<u8> {
        let starts = data.windows(4).filter(|part| part[..3] == [0, 0, 1]);
        starts.map(|part| part[3] & 31).collect()
    }

    #[test]
    #[ignore = "needs an NVIDIA GPU"]
    fn every_frame_comes_out_at_once_and_only_asked_ones_are_whole() {
        let mut test = Tester::new();
        for frame in 0..5 {
            test.load_noise();
            let whole = frame == 0 || frame == 3;
            let kinds = kinds(test.encoder.show(whole, 100_000).unwrap());
            assert_eq!(kinds.contains(&5), whole, "{frame}: {kinds:?}");
            assert_eq!(kinds.contains(&1), !whole, "{frame}: {kinds:?}");
        }
    }

    #[test]
    #[ignore = "needs an NVIDIA GPU"]
    fn frames_stay_within_the_limit() {
        let mut test = Tester::new();
        let limits = [500_000, 500_000, 200_000, 200_000, 500_000, 500_000];
        let sizes: Vec<_> = limits
            .into_iter()
            .enumerate()
            .map(|(frame, limit)| {
                test.load_noise();
                test.encoder.show(frame == 0, limit).unwrap().len()
            })
            .collect();
        println!("{sizes:?} of {limits:?}");
        for (size, limit) in sizes.into_iter().zip(limits) {
            assert!(
                size < limit * 5 / 4 && size > limit / 2,
                "{size} of {limit}"
            );
        }
    }

    #[test]
    #[ignore = "needs an NVIDIA GPU"]
    fn faint_grain_doesnt_use_all_that_it_may() {
        let mut test = Tester::new();
        let mut last = 0;
        for frame in 0..5 {
            let size = usize::from(SETTINGS.width) * usize::from(SETTINGS.height) * 3 / 2;
            let grain = (0..size).map(|_| {
                test.seed = (test.seed)
                    .wrapping_mul(1_664_525)
                    .wrapping_add(1_013_904_223);
                (test.seed >> 30) as u8 + 126
            });
            let grain: Vec<_> = grain.collect();
            test.memory.upload(&grain).unwrap();
            test.encoder.load(&test.memory).unwrap();
            last = test.encoder.show(frame == 0, 200_000).unwrap().len();
        }
        println!("{last}");
        assert!(last < 50_000, "{last}");
    }

    #[test]
    #[ignore = "needs an NVIDIA GPU"]
    fn only_the_chosen_rows_get_better() {
        let mut test = Tester::new();
        test.load_noise();
        test.encoder.show(true, 200_000).unwrap();
        let sizes = [0..0, 0..544, 0..544, 544..1080]
            .map(|rows| test.encoder.improve(rows, 12).unwrap().len());
        println!("{sizes:?}");
        let [nothing, half, again, other_half] = sizes;
        assert!(half > 3 * nothing && other_half > 3 * nothing);
        assert!(again < half / 3);
    }
}
