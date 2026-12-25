//! Encodes a desktop as H.264 with the least delay.

use crate::display::{Buffer, Display, call};
use crate::headers::{self, Place, QUANTIZER, blocks};
use crate::quality::{Quality, WORST};
use crate::surface::Surface;
use crate::sys::*;
use std::ops::Range;
use std::sync::Arc;

/// Pictures after which the driver may expect a whole one. They only come when they are asked
/// for, and drivers don't check.
const APART: u32 = 60_000;

#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub width: u16,
    pub height: u16,
    pub frames_per_second: u16,
}

pub struct Encoder {
    // Dropped in this order: first what belongs to the session.
    video: Buffer,
    session: Session,
    /// The last picture as decoders have it, and room for the next one.
    decoded: [Surface; 2],
    settings: Settings,
    quality: Quality,
    /// Of the next picture. None before the first one.
    place: Option<Place>,
    data: Vec<u8>,
}

/// An encoder of the driver.
struct Session {
    display: Arc<Display>,
    config: VAConfigID,
    context: VAContextID,
    /// Which headers the driver wants. It writes the others itself.
    headers: u32,
}

/// What one try of a picture needs.
struct Picture<'a> {
    place: Place,
    quantizer: u8,
    /// These rows get another quantizer.
    better: Option<(&'a Range<u16>, u8)>,
}

impl Encoder {
    /// Both sides have to be even. Fails if the GPU can't encode that size.
    pub fn new(display: &Arc<Display>, settings: Settings) -> Result<Self, String> {
        let Settings { width, height, .. } = settings;
        if width % 2 == 1 || height % 2 == 1 {
            return Err("The desktop's size isn't even".into());
        }
        let decoded = || Surface::video(display, full(width), full(height));
        let decoded = [decoded()?, decoded()?];
        let session = Session::open(display, settings, &decoded)?;
        // No picture needs more than its pixels. The rest is for headers.
        let largest = usize::from(full(width)) * usize::from(full(height)) * 3 / 2 + 65_536;
        Ok(Self {
            video: Buffer::for_video(display, session.context, largest)?,
            session,
            decoded,
            settings,
            quality: Quality::default(),
            place: None,
            data: Vec::new(),
        })
    }

    /// Memory for a picture, in BT.709 color with limited range. It is a bit larger where the
    /// size isn't a multiple of 16, and the rest should repeat the last pixels.
    pub fn picture(display: &Arc<Display>, width: u16, height: u16) -> Result<Surface, String> {
        Surface::video(display, full(width), full(height))
    }

    /// Encodes the picture as well as that is possible with about this many bytes. A `whole`
    /// frame can be decoded without those before it.
    pub fn show(
        &mut self,
        picture: &Surface,
        whole: bool,
        largest: usize,
    ) -> Result<&[u8], String> {
        let place = match self.place {
            Some(place) if !whole => place,
            last => Place {
                number: 0,
                whole: last.map_or(0, |last| last.whole.wrapping_add(1)),
            },
        };
        let mut quality = std::mem::take(&mut self.quality);
        let found = quality.find(place.number == 0, largest, |quantizer| {
            self.encode(
                picture,
                &Picture {
                    place,
                    quantizer,
                    better: None,
                },
            )
        });
        self.quality = quality;
        found?;
        self.go_on(place);
        Ok(&self.data)
    }

    /// Improves only these rows of the last picture, which has to be the same. Blocks of 16 rows
    /// belong together. The quantizer sets the quality, from 0 (best) to 51.
    pub fn improve(
        &mut self,
        picture: &Surface,
        rows: Range<u16>,
        quantizer: u8,
    ) -> Result<&[u8], String> {
        let place = self.place.ok_or("There is no picture to improve")?;
        let better = Some((&rows, quantizer.min(WORST)));
        self.encode(
            picture,
            &Picture {
                place,
                quantizer: WORST,
                better,
            },
        )?;
        self.go_on(place);
        Ok(&self.data)
    }

    /// The next picture is based on this one.
    fn go_on(&mut self, place: Place) {
        self.decoded.swap(0, 1);
        self.place = Some(Place {
            // Never 0 again by itself, because that is a whole picture.
            number: place
                .number
                .checked_add(1)
                .unwrap_or(1 << headers::COUNTER_BITS),
            ..place
        });
    }

    /// Encodes into `data` and returns how much that is. The same picture can be encoded again
    /// until `go_on`.
    fn encode(&mut self, from: &Surface, picture: &Picture) -> Result<usize, String> {
        let buffers = self.describe(picture)?;
        let mut names: Vec<_> = buffers.iter().map(|buffer| buffer.id).collect();
        let Session {
            display, context, ..
        } = &self.session;
        // SAFETY: the buffers have what va_enc_h264.h asks for, and live until the picture is
        // done, which `vaSyncSurface` waits for.
        unsafe {
            call!(display, vaBeginPicture(*context, from.id), "encode")?;
            let given = call!(
                display,
                vaRenderPicture(*context, names.as_mut_ptr(), names.len() as i32),
                "encode"
            );
            // Always, because the driver would otherwise wait for more.
            let ended = call!(display, vaEndPicture(*context), "encode a picture");
            given.and(ended)?;
            call!(display, vaSyncSurface(from.id), "encode a picture")?;
        }
        self.data.clear();
        self.video.read(&mut self.data)?;
        Ok(self.data.len())
    }

    fn describe(&self, picture: &Picture) -> Result<Vec<Buffer>, String> {
        let Settings { width, height, .. } = self.settings;
        let is_whole = picture.place.number == 0;
        let mut buffers = Vec::new();
        if is_whole {
            let all = sequence(self.settings);
            buffers.push(self.buffer(VAEncSequenceParameterBufferType, &[all])?);
        }
        let settings = self.picture_settings(picture.place);
        buffers.push(self.buffer(VAEncPictureParameterBufferType, &[settings])?);

        let region = picture.better.map(|(rows, quantizer)| VAEncROI {
            roi_rectangle: VARectangle {
                x: 0,
                y: rows.start as i16,
                width: full(width),
                height: rows.end.min(full(height)).saturating_sub(rows.start),
            },
            roi_value: quantizer as i8 - picture.quantizer as i8,
        });
        // Without regions, those of the last picture end.
        let mut region = region.filter(|region| region.roi_rectangle.height > 0);
        let regions = WithKind {
            kind: VAEncMiscParameterTypeROI,
            data: VAEncMiscParameterBufferROI {
                num_roi: region.is_some().into(),
                max_delta_qp: WORST as i8,
                min_delta_qp: -(WORST as i8),
                roi: region
                    .as_mut()
                    .map_or(std::ptr::null_mut(), |region| region),
                ..Default::default()
            },
        };
        buffers.push(self.buffer(VAEncMiscParameterBufferType, &[regions])?);

        if is_whole && self.session.headers & VA_ENC_PACKED_HEADER_SEQUENCE != 0 {
            let all = headers::all(width, height);
            let bits = all.len() as u32 * 8;
            self.header(&mut buffers, VAEncPackedHeaderSequence, &all, bits)?;
        }
        if self.session.headers & VA_ENC_PACKED_HEADER_SLICE != 0 {
            let (start, bits) = headers::picture(picture.place, picture.quantizer);
            self.header(&mut buffers, VAEncPackedHeaderSlice, &start, bits)?;
        }
        let blocks = self.blocks(picture);
        buffers.push(self.buffer(VAEncSliceParameterBufferType, &[blocks])?);
        Ok(buffers)
    }

    fn buffer<T>(&self, kind: VABufferType, data: &[T]) -> Result<Buffer, String> {
        Buffer::new(&self.session.display, self.session.context, kind, data)
    }

    fn header(
        &self,
        buffers: &mut Vec<Buffer>,
        kind: u32,
        data: &[u8],
        bits: u32,
    ) -> Result<(), String> {
        let about = VAEncPackedHeaderParameterBuffer {
            type_: kind,
            bit_length: bits,
            has_emulation_bytes: 1,
            ..Default::default()
        };
        buffers.push(self.buffer(VAEncPackedHeaderParameterBufferType, &[about])?);
        buffers.push(self.buffer(VAEncPackedHeaderDataBufferType, data)?);
        Ok(())
    }

    /// The last picture, if this one is based on it.
    fn last(&self, place: Place) -> VAPictureH264 {
        match place.number.checked_sub(1) {
            Some(number) => {
                let mut last = decoded(&self.decoded[0], Place { number, ..place });
                last.flags = VA_PICTURE_H264_SHORT_TERM_REFERENCE;
                last
            }
            None => NO_PICTURE,
        }
    }

    fn picture_settings(&self, place: Place) -> VAEncPictureParameterBufferH264 {
        let mut settings = VAEncPictureParameterBufferH264 {
            CurrPic: decoded(&self.decoded[1], place),
            ReferenceFrames: [NO_PICTURE; 16],
            coded_buf: self.video.id,
            frame_num: place.counter(),
            pic_init_qp: QUANTIZER,
            ..Default::default()
        };
        settings.ReferenceFrames[0] = self.last(place);
        // SAFETY: both sides of the union are the same bits.
        let fields = unsafe { &mut settings.pic_fields.bits };
        fields.set_idr_pic_flag((place.number == 0).into());
        fields.set_reference_pic_flag(1);
        fields.set_entropy_coding_mode_flag(1);
        fields.set_transform_8x8_mode_flag(1);
        fields.set_deblocking_filter_control_present_flag(1);
        settings
    }

    fn blocks(&self, picture: &Picture) -> VAEncSliceParameterBufferH264 {
        let Settings { width, height, .. } = self.settings;
        let place = picture.place;
        let mut settings = VAEncSliceParameterBufferH264 {
            num_macroblocks: u32::from(blocks(width)) * u32::from(blocks(height)),
            macroblock_info: VA_INVALID_ID,
            slice_type: if place.number == 0 { 7 } else { 5 },
            idr_pic_id: place.whole_number(),
            pic_order_cnt_lsb: place.order(),
            RefPicList0: [NO_PICTURE; 32],
            RefPicList1: [NO_PICTURE; 32],
            slice_qp_delta: picture.quantizer as i8 - QUANTIZER as i8,
            ..Default::default()
        };
        settings.RefPicList0[0] = self.last(place);
        settings
    }
}

/// The sizes that the encoder uses.
fn full(pixels: u16) -> u16 {
    blocks(pixels) * 16
}

const NO_PICTURE: VAPictureH264 = VAPictureH264 {
    picture_id: VA_INVALID_SURFACE,
    frame_idx: 0,
    flags: VA_PICTURE_H264_INVALID,
    TopFieldOrderCnt: 0,
    BottomFieldOrderCnt: 0,
    va_reserved: [0; 4],
};

fn decoded(surface: &Surface, place: Place) -> VAPictureH264 {
    let order = place.number.wrapping_mul(2) as i32;
    VAPictureH264 {
        picture_id: surface.id,
        frame_idx: place.counter().into(),
        flags: 0,
        TopFieldOrderCnt: order,
        BottomFieldOrderCnt: order,
        ..NO_PICTURE
    }
}

/// The same as `headers::all`, for the driver.
fn sequence(settings: Settings) -> VAEncSequenceParameterBufferH264 {
    let Settings { width, height, .. } = settings;
    let (right, bottom) = (full(width) - width, full(height) - height);
    let mut all = VAEncSequenceParameterBufferH264 {
        level_idc: headers::level(width, height),
        intra_period: APART,
        intra_idr_period: APART,
        ip_period: 1,
        max_num_ref_frames: 1,
        picture_width_in_mbs: blocks(width),
        picture_height_in_mbs: blocks(height),
        frame_cropping_flag: (right > 0 || bottom > 0).into(),
        frame_crop_right_offset: u32::from(right) / 2,
        frame_crop_bottom_offset: u32::from(bottom) / 2,
        vui_parameters_present_flag: 1,
        num_units_in_tick: 1,
        time_scale: u32::from(settings.frames_per_second) * 2,
        ..Default::default()
    };
    // SAFETY: both sides of the unions are the same bits.
    unsafe {
        let fields = &mut all.seq_fields.bits;
        fields.set_chroma_format_idc(1);
        fields.set_frame_mbs_only_flag(1);
        fields.set_direct_8x8_inference_flag(1);
        fields.set_log2_max_frame_num_minus4(headers::COUNTER_BITS - 4);
        fields.set_log2_max_pic_order_cnt_lsb_minus4(headers::COUNTER_BITS - 4);
        let color = &mut all.vui_fields.bits;
        color.set_bitstream_restriction_flag(1);
        color.set_log2_max_mv_length_horizontal(15);
        color.set_log2_max_mv_length_vertical(15);
        color.set_motion_vectors_over_pic_boundaries_flag(1);
    }
    all
}

/// Settings that need their kind before them, as in `VAEncMiscParameterBuffer`. The driver expects
/// them right after it, so there can't be a gap.
#[repr(C, packed(4))]
struct WithKind<T> {
    kind: VAEncMiscParameterType,
    data: T,
}

impl Session {
    fn open(
        display: &Arc<Display>,
        settings: Settings,
        decoded: &[Surface; 2],
    ) -> Result<Self, String> {
        // Newer GPUs from Intel only have the second one.
        let entrypoint = [VAEntrypointEncSlice, VAEntrypointEncSliceLP]
            .into_iter()
            .find(|entrypoint| {
                let ask = |kind| display.attribute(VAProfileH264High, *entrypoint, kind);
                let has = |kind, needed| ask(kind).is_some_and(|value| value & needed == needed);
                has(VAConfigAttribRTFormat, VA_RT_FORMAT_YUV420)
                    && has(VAConfigAttribRateControl, VA_RC_CQP)
            })
            .ok_or("The GPU's driver can't encode H.264")?;
        let ask = |kind| display.attribute(VAProfileH264High, entrypoint, kind);
        let limits = [
            (settings.width, ask(VAConfigAttribMaxPictureWidth)),
            (settings.height, ask(VAConfigAttribMaxPictureHeight)),
        ];
        for (size, limit) in limits {
            if limit.is_some_and(|limit| limit > 0 && limit < size.into()) {
                return Err("The desktop is too large for the GPU's encoder".into());
            }
        }
        // The lowest 8 bits are how many regions with their own quality there can be.
        if ask(VAConfigAttribEncROI).unwrap_or(0) & 0xff == 0 {
            return Err("The GPU's driver can't improve parts of a picture".into());
        }
        let wanted = VA_ENC_PACKED_HEADER_SEQUENCE | VA_ENC_PACKED_HEADER_SLICE;
        let headers = ask(VAConfigAttribEncPackedHeaders).unwrap_or(0) & wanted;

        let attribute = |type_, value| VAConfigAttrib { type_, value };
        let mut attributes = vec![
            attribute(VAConfigAttribRTFormat, VA_RT_FORMAT_YUV420),
            attribute(VAConfigAttribRateControl, VA_RC_CQP),
        ];
        if headers != 0 {
            attributes.push(attribute(VAConfigAttribEncPackedHeaders, headers));
        }
        let mut session = Self {
            display: display.clone(),
            config: VA_INVALID_ID,
            context: VA_INVALID_ID,
            headers,
        };
        let mut targets = decoded.each_ref().map(|surface| surface.id);
        // SAFETY: the lists have the lengths that are given. If the second call fails, dropping
        // the session frees what the first one made.
        unsafe {
            call!(
                display,
                vaCreateConfig(
                    VAProfileH264High,
                    entrypoint,
                    attributes.as_mut_ptr(),
                    attributes.len() as i32,
                    &mut session.config
                ),
                "start the GPU's encoder"
            )?;
            call!(
                display,
                vaCreateContext(
                    session.config,
                    full(settings.width).into(),
                    full(settings.height).into(),
                    VA_PROGRESSIVE as i32,
                    targets.as_mut_ptr(),
                    2,
                    &mut session.context
                ),
                "start the GPU's encoder"
            )?;
        }
        Ok(session)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let Display { va, display, .. } = &*self.display;
        // SAFETY: both were made with this display and are not used again.
        unsafe {
            if self.context != VA_INVALID_ID {
                va.vaDestroyContext(*display, self.context);
            }
            if self.config != VA_INVALID_ID {
                va.vaDestroyConfig(*display, self.config);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;
    use std::path::Path;

    const SETTINGS: Settings = Settings {
        width: 1920,
        height: 1080,
        frames_per_second: 60,
    };

    #[test]
    fn settings_come_right_after_their_kind() {
        type Regions = WithKind<VAEncMiscParameterBufferROI>;
        assert_eq!(offset_of!(Regions, data), 4);
        assert_eq!(size_of::<VAEncMiscParameterBuffer>(), 4);
    }

    /// The kinds of the parts of a frame: 5 is a whole picture, 1 only the changes.
    fn kinds(data: &[u8]) -> Vec<u8> {
        let starts = data.windows(4).filter(|part| part[..3] == [0, 0, 1]);
        starts.map(|part| part[3] & 31).collect()
    }

    fn start() -> (Encoder, Surface) {
        let node = std::env::var("FAE_GPU").unwrap_or("/dev/dri/renderD128".into());
        let display = Display::open(Path::new(&node)).unwrap();
        let picture = Encoder::picture(&display, SETTINGS.width, SETTINGS.height).unwrap();
        (Encoder::new(&display, SETTINGS).unwrap(), picture)
    }

    #[test]
    #[ignore = "needs an AMD or Intel GPU"]
    fn every_frame_comes_out_at_once_and_only_asked_ones_are_whole() {
        let (mut encoder, picture) = start();
        for frame in 0..5 {
            let whole = frame == 0 || frame == 3;
            let kinds = kinds(encoder.show(&picture, whole, 100_000).unwrap());
            assert_eq!(kinds.contains(&5), whole, "{frame}: {kinds:?}");
            assert_eq!(kinds.contains(&7), whole, "{frame}: {kinds:?}");
            assert_eq!(kinds.contains(&1), !whole, "{frame}: {kinds:?}");
        }
        encoder.improve(&picture, 0..512, 12).unwrap();
    }

    #[test]
    #[ignore = "needs an AMD or Intel GPU"]
    fn a_picture_is_shared_in_two_parts() {
        let (_encoder, picture) = start();
        let planes = picture.planes().unwrap();
        let formats = planes.iter().map(|plane| plane.format.to_le_bytes());
        assert_eq!(formats.collect::<Vec<_>>(), [*b"R8  ", *b"GR88"]);
    }
}
