//! Encodes a desktop as H.264 with the least delay.

use super::device::{Device, Work, failed, with_profile};
use super::image::{ALL, Buffer, Image, Picture, Reader, layer, turn, whole};
use super::map::{self, Map};
use crate::headers::{self, Place, QUANTIZER, blocks};
use crate::quality::{Quality, WORST};
use crate::{Settings, full};
use ash::vk::{self, native::*};
use std::ops::Range;
use std::ptr::null;
use std::sync::Arc;

/// A Y for each pixel, and a U and a V for every four.
pub(super) const FORMAT: vk::Format = vk::Format::G8_B8R8_2PLANE_420_UNORM;

const TILING: vk::ImageTiling = vk::ImageTiling::OPTIMAL;

const FEEDBACK: vk::VideoEncodeFeedbackFlagsKHR = vk::VideoEncodeFeedbackFlagsKHR::from_raw(
    vk::VideoEncodeFeedbackFlagsKHR::BITSTREAM_BUFFER_OFFSET.as_raw()
        | vk::VideoEncodeFeedbackFlagsKHR::BITSTREAM_BYTES_WRITTEN.as_raw(),
);

/// `STD_VIDEO_H264_NO_REFERENCE_PICTURE` in Vulkan's headers.
const NO_PICTURE: u8 = 0xff;

pub struct Encoder {
    session: Session,
    copying: Work,
    encoding: Work,
    reader: Reader,
    /// What the encoder reads.
    picture: View,
    /// The last picture as decoders have it, and room for the next one.
    decoded: [View; 2],
    video: Buffer,
    room: u64,
    /// Says how large a picture became.
    sizes: Sizes,
    /// Says which rows get better.
    map: Map,
    /// Describes all pictures. Comes before each whole one.
    headers: Vec<u8>,
    size: vk::Extent2D,
    quality: Quality,
    /// Of the next picture. None before the first one.
    place: Option<Place>,
    data: Vec<u8>,
}

/// The driver's encoder, with its memory and settings.
struct Session {
    device: Arc<Device>,
    session: vk::VideoSessionKHR,
    settings: vk::VideoSessionParametersKHR,
    memory: Vec<vk::DeviceMemory>,
}

/// A layer of an image, as the encoder gets it.
pub(super) struct View {
    pub image: Arc<Image>,
    pub view: vk::ImageView,
    /// Also the encoder's number for it.
    layer: u32,
}

struct Sizes {
    device: Arc<Device>,
    pool: vk::QueryPool,
}

impl Encoder {
    /// Both sides have to be even. Fails if the GPU can't encode that size.
    pub fn new(device: &Arc<Device>, settings: Settings) -> Result<Self, String> {
        let Settings { width, height, .. } = settings;
        if width % 2 == 1 || height % 2 == 1 {
            return Err("The desktop's size isn't even".into());
        }
        let size = vk::Extent2D {
            width: full(width).into(),
            height: full(height).into(),
        };
        let limits = &device.limits;
        let (least, most) = (limits.smallest, limits.largest);
        if size.width > most.width || size.height > most.height {
            return Err("The desktop is too large for the GPU's encoder".into());
        }
        if size.width < least.width || size.height < least.height {
            return Err("The desktop is too small for the GPU's encoder".into());
        }
        let from = vk::ImageUsageFlags::VIDEO_ENCODE_SRC_KHR | vk::ImageUsageFlags::TRANSFER_DST;
        let kept = vk::ImageUsageFlags::VIDEO_ENCODE_DPB_KHR;
        device.check(from)?;
        device.check(kept)?;
        let picture = Arc::new(Image::for_encoder(device, FORMAT, TILING, size, 1, from)?);
        let places = Arc::new(Image::for_encoder(device, FORMAT, TILING, size, 2, kept)?);

        let map = Map::new(device, size)?;
        let session = Session::new(device, settings, size, &map)?;
        // No picture needs more than its pixels. The rest is for headers.
        let largest = u64::from(size.width) * u64::from(size.height) * 3 / 2 + 65_536;
        let room = largest.next_multiple_of(limits.video_step);
        let video = with_profile(|profile| {
            let profiles = [*profile];
            let mut profiles = vk::VideoProfileListInfoKHR::default().profiles(&profiles);
            let about = vk::BufferCreateInfo::default()
                .size(room)
                .usage(vk::BufferUsageFlags::VIDEO_ENCODE_DST_KHR)
                .push_next(&mut profiles);
            Buffer::new(device, &about)
        })?;
        let encoder = Self {
            headers: session.headers()?,
            copying: Work::new(device, false)?,
            encoding: Work::new(device, true)?,
            reader: Reader::new(device, width, height)?,
            picture: View::new(&picture, FORMAT, 0)?,
            decoded: [
                View::new(&places, FORMAT, 0)?,
                View::new(&places, FORMAT, 1)?,
            ],
            video,
            room,
            sizes: Sizes::new(device)?,
            map,
            session,
            size,
            quality: Quality::default(),
            place: None,
            data: Vec::new(),
        };
        encoder.start(places.image)?;
        Ok(encoder)
    }

    /// The driver doesn't change the quality by itself from here on.
    fn start(&self, places: vk::Image) -> Result<(), String> {
        let device = &self.session.device;
        self.encoding.run(|commands| {
            let (from, to) = (
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::VIDEO_ENCODE_DPB_KHR,
            );
            turn(device, commands, &[places], from, to);
            let begin = vk::VideoBeginCodingInfoKHR::default()
                .video_session(self.session.session)
                .video_session_parameters(self.session.settings);
            let mut fixed = fixed_quality();
            let change = vk::VideoCodingControlInfoKHR::default()
                .flags(
                    vk::VideoCodingControlFlagsKHR::RESET
                        | vk::VideoCodingControlFlagsKHR::ENCODE_RATE_CONTROL,
                )
                .push_next(&mut fixed);
            let end = vk::VideoEndCodingInfoKHR::default();
            // SAFETY: the session belongs to this device, and the structures live long enough.
            unsafe {
                (device.video.cmd_begin_video_coding_khr)(commands, &begin);
                (device.video.cmd_control_video_coding_khr)(commands, &change);
                (device.video.cmd_end_video_coding_khr)(commands, &end);
            }
        })
    }

    /// Takes a picture that OpenGL has drawn. The others show and improve it.
    pub fn load(&mut self, picture: &Picture) -> Result<(), String> {
        assert!(picture.full == self.size);
        let device = &self.session.device;
        let (light, colors) = (picture.light.image, picture.colors.image);
        let to = self.picture.image.image;
        let half = vk::Extent2D {
            width: self.size.width / 2,
            height: self.size.height / 2,
        };
        let copy = |part, size| {
            [vk::ImageCopy {
                src_subresource: layer(vk::ImageAspectFlags::COLOR),
                dst_subresource: layer(part),
                extent: whole(size),
                ..Default::default()
            }]
        };
        self.copying.run(|commands| {
            use vk::ImageLayout as Layout;
            let drawn = [light, colors];
            turn(device, commands, &drawn, Layout::GENERAL, Layout::GENERAL);
            let ready = Layout::TRANSFER_DST_OPTIMAL;
            turn(device, commands, &[to], Layout::UNDEFINED, ready);
            // SAFETY: all have the sizes that are given, and are ready for this.
            unsafe {
                let vulkan = &device.device;
                let general = Layout::GENERAL;
                let part = copy(vk::ImageAspectFlags::PLANE_0, self.size);
                vulkan.cmd_copy_image(commands, light, general, to, ready, &part);
                let part = copy(vk::ImageAspectFlags::PLANE_1, half);
                vulkan.cmd_copy_image(commands, colors, general, to, ready, &part);
            }
            turn(device, commands, &[to], ready, Layout::VIDEO_ENCODE_SRC_KHR);
        })
    }

    /// Copies rows of the screen to the CPU, without gaps between them.
    pub fn read(
        &self,
        picture: &Picture,
        rows: Range<usize>,
        pixels: &mut [u8],
    ) -> Result<(), String> {
        self.reader.read(picture, rows, pixels)
    }

    /// Encodes the picture as well as that is possible with about this many bytes. A `whole`
    /// frame can be decoded without those before it.
    pub fn show(&mut self, whole: bool, largest: usize) -> Result<&[u8], String> {
        let place = Place::next(self.place, whole);
        let mut quality = std::mem::take(&mut self.quality);
        let found = quality.find(place.number == 0, largest, |quantizer| {
            self.encode(place, quantizer, false)
        });
        self.quality = quality;
        found?;
        self.go_on(place);
        Ok(&self.data)
    }

    /// Improves only these rows of the last picture. Blocks of 16 rows belong together. The
    /// quantizer sets the quality, from 0 (best) to 51.
    pub fn improve(&mut self, rows: Range<u16>, quantizer: u8) -> Result<&[u8], String> {
        let place = self.place.ok_or("There is no picture to improve")?;
        let quantizer = quantizer.min(WORST);
        // The others get worse, because NVIDIA's driver can't make parts better.
        let step = i32::from(WORST - quantizer);
        let step = step.min(self.session.device.limits.worst);
        let rows = rows.start.into()..rows.end.into();
        self.map.draw(&self.copying, rows, step)?;
        self.encode(place, quantizer, true)?;
        self.go_on(place);
        Ok(&self.data)
    }

    /// The next picture is based on this one.
    fn go_on(&mut self, place: Place) {
        self.decoded.swap(0, 1);
        self.place = Some(place.after());
    }

    /// Encodes into `data` and returns how much that is. The same picture can be encoded again
    /// until `go_on`.
    /// With `mapped`, the map changes the quantizer.
    fn encode(&mut self, place: Place, quantizer: u8, mapped: bool) -> Result<usize, String> {
        let device = &self.session.device;
        let is_whole = place.number == 0;
        let resource = |view: &View| {
            vk::VideoPictureResourceInfoKHR::default()
                .coded_extent(self.size)
                .image_view_binding(view.view)
        };
        let picture = resource(&self.picture);
        let places = self.decoded.each_ref().map(resource);

        // The driver is told about the last picture and about this one.
        let last = Place {
            number: place.number.wrapping_sub(1),
            ..place
        };
        let about = [reference(last), reference(place)];
        let mut described = about
            .each_ref()
            .map(|about| vk::VideoEncodeH264DpbSlotInfoKHR::default().std_reference_info(about));
        let [last, next] = &mut described;
        let slot = |i: usize| {
            vk::VideoReferenceSlotInfoKHR::default()
                .slot_index(self.decoded[i].layer as i32)
                .picture_resource(&places[i])
        };
        let last = slot(0).push_next(last);
        let next = slot(1).push_next(next);
        // It has no picture yet.
        let new = vk::VideoReferenceSlotInfoKHR::default()
            .slot_index(-1)
            .picture_resource(&places[1]);
        let used = [new, last];
        let used = if is_whole { &used[..1] } else { &used[..] };
        let based_on = [last];
        let based_on = if is_whole { &[] } else { &based_on[..] };

        let header = start(is_whole, quantizer);
        let slices = [vk::VideoEncodeH264NaluSliceInfoKHR::default()
            .constant_qp(quantizer.into())
            .std_slice_header(&header)];
        let lists = references(self.decoded[0].layer as u8);
        let order = picture_settings(place, &lists);
        let mut h264 = vk::VideoEncodeH264PictureInfoKHR::default()
            .nalu_slice_entries(&slices)
            .std_picture_info(&order);
        let mut map = self.map.shown();
        let mut encode = vk::VideoEncodeInfoKHR::default()
            .dst_buffer(self.video.buffer)
            .dst_buffer_range(self.room)
            .src_picture_resource(picture)
            .setup_reference_slot(&next)
            .reference_slots(based_on)
            .push_next(&mut h264);
        if mapped {
            encode = encode.flags(map::PICTURE).push_next(&mut map);
        }

        let mut fixed = fixed_quality();
        let begin = vk::VideoBeginCodingInfoKHR::default()
            .video_session(self.session.session)
            .video_session_parameters(self.session.settings)
            .reference_slots(used)
            .push_next(&mut fixed);
        let end = vk::VideoEndCodingInfoKHR::default();
        self.encoding.run(|commands| {
            let before = [memory(
                vk::PipelineStageFlags2::ALL_COMMANDS,
                vk::AccessFlags2::MEMORY_WRITE,
                vk::PipelineStageFlags2::VIDEO_ENCODE_KHR,
                vk::AccessFlags2::VIDEO_ENCODE_READ_KHR | vk::AccessFlags2::VIDEO_ENCODE_WRITE_KHR,
            )];
            let before = vk::DependencyInfo::default().memory_barriers(&before);
            let after = [memory(
                vk::PipelineStageFlags2::VIDEO_ENCODE_KHR,
                vk::AccessFlags2::VIDEO_ENCODE_WRITE_KHR,
                vk::PipelineStageFlags2::HOST,
                vk::AccessFlags2::HOST_READ,
            )];
            let after = vk::DependencyInfo::default().memory_barriers(&after);
            let (vulkan, pool) = (&device.device, self.sizes.pool);
            // SAFETY: everything belongs to this device and lives until the work is done, which
            // `run` waits for.
            unsafe {
                vulkan.cmd_reset_query_pool(commands, pool, 0, 1);
                vulkan.cmd_pipeline_barrier2(commands, &before);
                (device.video.cmd_begin_video_coding_khr)(commands, &begin);
                vulkan.cmd_begin_query(commands, pool, 0, vk::QueryControlFlags::empty());
                (device.encode.cmd_encode_video_khr)(commands, &encode);
                vulkan.cmd_end_query(commands, pool, 0);
                (device.video.cmd_end_video_coding_khr)(commands, &end);
                vulkan.cmd_pipeline_barrier2(commands, &after);
            }
        })?;
        let video = self.sizes.get()?;
        let video = self.video.read(video)?;
        self.data.clear();
        if is_whole {
            self.data.extend_from_slice(&self.headers);
        }
        self.data.extend_from_slice(video);
        Ok(self.data.len())
    }
}

fn memory<'a>(
    from: vk::PipelineStageFlags2,
    written: vk::AccessFlags2,
    to: vk::PipelineStageFlags2,
    used: vk::AccessFlags2,
) -> vk::MemoryBarrier2<'a> {
    vk::MemoryBarrier2::default()
        .src_stage_mask(from)
        .src_access_mask(written)
        .dst_stage_mask(to)
        .dst_access_mask(used)
}

/// Each picture says its own quantizers.
fn fixed_quality<'a>() -> vk::VideoEncodeRateControlInfoKHR<'a> {
    vk::VideoEncodeRateControlInfoKHR::default()
        .rate_control_mode(vk::VideoEncodeRateControlModeFlagsKHR::DISABLED)
}

fn kind(is_whole: bool) -> StdVideoH264PictureType {
    if is_whole {
        StdVideoH264PictureType_STD_VIDEO_H264_PICTURE_TYPE_IDR
    } else {
        StdVideoH264PictureType_STD_VIDEO_H264_PICTURE_TYPE_P
    }
}

/// The start of a slice.
fn start(is_whole: bool, quantizer: u8) -> StdVideoEncodeH264SliceHeader {
    // SAFETY: zero is valid for all of it, and means the usual.
    let mut start: StdVideoEncodeH264SliceHeader = unsafe { std::mem::zeroed() };
    start.slice_type = if is_whole {
        StdVideoH264SliceType_STD_VIDEO_H264_SLICE_TYPE_I
    } else {
        StdVideoH264SliceType_STD_VIDEO_H264_SLICE_TYPE_P
    };
    start.slice_qp_delta = quantizer as i8 - QUANTIZER as i8;
    start
}

fn reference(place: Place) -> StdVideoEncodeH264ReferenceInfo {
    // SAFETY: as in `start`.
    let mut about: StdVideoEncodeH264ReferenceInfo = unsafe { std::mem::zeroed() };
    about.primary_pic_type = kind(place.number == 0);
    about.FrameNum = place.counter().into();
    about.PicOrderCnt = place.number.wrapping_mul(2) as i32;
    about
}

/// Pictures are based on the one in this slot.
fn references(slot: u8) -> StdVideoEncodeH264ReferenceListsInfo {
    // SAFETY: as in `start`.
    let mut lists: StdVideoEncodeH264ReferenceListsInfo = unsafe { std::mem::zeroed() };
    lists.RefPicList0 = [NO_PICTURE; 32];
    lists.RefPicList1 = lists.RefPicList0;
    lists.RefPicList0[0] = slot;
    lists
}

fn picture_settings(
    place: Place,
    lists: &StdVideoEncodeH264ReferenceListsInfo,
) -> StdVideoEncodeH264PictureInfo {
    let is_whole = place.number == 0;
    // SAFETY: as in `start`.
    let mut settings: StdVideoEncodeH264PictureInfo = unsafe { std::mem::zeroed() };
    settings.flags.set_IdrPicFlag(is_whole.into());
    settings.flags.set_is_reference(1);
    settings.idr_pic_id = place.whole_number();
    settings.primary_pic_type = kind(is_whole);
    settings.frame_num = place.counter().into();
    settings.PicOrderCnt = place.number.wrapping_mul(2) as i32;
    settings.pRefLists = if is_whole { null() } else { lists };
    settings
}

/// The same as `headers::all`, for the driver, which writes it.
fn color() -> StdVideoH264SequenceParameterSetVui {
    // SAFETY: as in `start`.
    let mut color: StdVideoH264SequenceParameterSetVui = unsafe { std::mem::zeroed() };
    color.flags.set_video_signal_type_present_flag(1);
    color.flags.set_color_description_present_flag(1);
    color.flags.set_bitstream_restriction_flag(1);
    color.video_format = 5;
    color.colour_primaries = 1;
    color.transfer_characteristics = 1;
    color.matrix_coefficients = 1;
    color.max_dec_frame_buffering = 1;
    color
}

fn sequence(
    settings: Settings,
    level: StdVideoH264LevelIdc,
    color: &StdVideoH264SequenceParameterSetVui,
) -> StdVideoH264SequenceParameterSet {
    let Settings { width, height, .. } = settings;
    let (right, bottom) = (full(width) - width, full(height) - height);
    let wanted = match headers::level(width, height) {
        52 => StdVideoH264LevelIdc_STD_VIDEO_H264_LEVEL_IDC_5_2,
        _ => StdVideoH264LevelIdc_STD_VIDEO_H264_LEVEL_IDC_6_2,
    };
    // SAFETY: as in `start`.
    let mut all: StdVideoH264SequenceParameterSet = unsafe { std::mem::zeroed() };
    all.flags.set_direct_8x8_inference_flag(1);
    all.flags.set_frame_mbs_only_flag(1);
    let is_cut = right > 0 || bottom > 0;
    all.flags.set_frame_cropping_flag(is_cut.into());
    all.flags.set_vui_parameters_present_flag(1);
    all.profile_idc = StdVideoH264ProfileIdc_STD_VIDEO_H264_PROFILE_IDC_HIGH;
    all.level_idc = wanted.min(level);
    all.chroma_format_idc = StdVideoH264ChromaFormatIdc_STD_VIDEO_H264_CHROMA_FORMAT_IDC_420;
    all.log2_max_frame_num_minus4 = headers::COUNTER_BITS as u8 - 4;
    all.log2_max_pic_order_cnt_lsb_minus4 = headers::COUNTER_BITS as u8 - 4;
    all.max_num_ref_frames = 1;
    all.pic_width_in_mbs_minus1 = u32::from(blocks(width)) - 1;
    all.pic_height_in_map_units_minus1 = u32::from(blocks(height)) - 1;
    all.frame_crop_right_offset = u32::from(right) / 2;
    all.frame_crop_bottom_offset = u32::from(bottom) / 2;
    all.pSequenceParameterSetVui = color;
    all
}

fn picture_defaults() -> StdVideoH264PictureParameterSet {
    // SAFETY: as in `start`.
    let mut all: StdVideoH264PictureParameterSet = unsafe { std::mem::zeroed() };
    all.flags.set_entropy_coding_mode_flag(1);
    all.flags.set_transform_8x8_mode_flag(1);
    all.flags.set_deblocking_filter_control_present_flag(1);
    all.pic_init_qp_minus26 = QUANTIZER as i8 - 26;
    all
}

impl Session {
    fn new(
        device: &Arc<Device>,
        settings: Settings,
        size: vk::Extent2D,
        map: &Map,
    ) -> Result<Self, String> {
        let failed = failed("start the GPU's encoder");
        let mut made = Self {
            device: device.clone(),
            session: vk::VideoSessionKHR::null(),
            settings: vk::VideoSessionParametersKHR::null(),
            memory: Vec::new(),
        };
        let handle = device.device.handle();
        with_profile(|profile| {
            let about = vk::VideoSessionCreateInfoKHR::default()
                .flags(map::SESSION)
                .queue_family_index(device.encoding.family)
                .video_profile(profile)
                .picture_format(FORMAT)
                .reference_picture_format(FORMAT)
                .max_coded_extent(size)
                .max_dpb_slots(2)
                .max_active_reference_pictures(1)
                .std_header_version(&device.limits.header);
            // SAFETY: the structures live as long as the call.
            let answer = unsafe {
                (device.video.create_video_session_khr)(handle, &about, null(), &mut made.session)
            };
            answer.result().map_err(&failed)
        })?;
        made.allocate()?;

        let color = color();
        let all = [sequence(settings, device.limits.level, &color)];
        let pictures = [picture_defaults()];
        let all = vk::VideoEncodeH264SessionParametersAddInfoKHR::default()
            .std_sp_ss(&all)
            .std_pp_ss(&pictures);
        let mut h264 = vk::VideoEncodeH264SessionParametersCreateInfoKHR::default()
            .max_std_sps_count(1)
            .max_std_pps_count(1)
            .parameters_add_info(&all);
        let mut texel = map.texel();
        let about = vk::VideoSessionParametersCreateInfoKHR::default()
            .flags(map::SETTINGS)
            .video_session(made.session)
            .push_next(&mut texel)
            .push_next(&mut h264);
        // SAFETY: the structures live as long as the call.
        let answer = unsafe {
            (device.video.create_video_session_parameters_khr)(
                handle,
                &about,
                null(),
                &mut made.settings,
            )
        };
        answer.result().map_err(&failed)?;
        Ok(made)
    }

    /// Gives the driver's encoder the memory that it asks for.
    fn allocate(&mut self) -> Result<(), String> {
        let failed = failed("allocate memory for the GPU's encoder");
        let (device, handle) = (&self.device, self.device.device.handle());
        let ask = device.video.get_video_session_memory_requirements_khr;
        let mut count = 0;
        // SAFETY: the list has as much room as the first call asks for. Memory is kept until the
        // session is gone.
        unsafe {
            let answer = ask(handle, self.session, &mut count, std::ptr::null_mut());
            answer.result().map_err(&failed)?;
            let mut needs = vec![vk::VideoSessionMemoryRequirementsKHR::default(); count as usize];
            let answer = ask(handle, self.session, &mut count, needs.as_mut_ptr());
            answer.result().map_err(&failed)?;
            let mut parts = Vec::new();
            for need in &needs {
                let wants = need.memory_requirements;
                let wishes = [
                    vk::MemoryPropertyFlags::DEVICE_LOCAL,
                    vk::MemoryPropertyFlags::empty(),
                ];
                let about = vk::MemoryAllocateInfo::default()
                    .allocation_size(wants.size)
                    .memory_type_index(device.kind_of_memory(wants.memory_type_bits, &wishes)?);
                let memory = device.device.allocate_memory(&about, None);
                let memory = memory.map_err(&failed)?;
                self.memory.push(memory);
                parts.push(
                    vk::BindVideoSessionMemoryInfoKHR::default()
                        .memory_bind_index(need.memory_bind_index)
                        .memory(memory)
                        .memory_size(wants.size),
                );
            }
            let bind = device.video.bind_video_session_memory_khr;
            let answer = bind(handle, self.session, parts.len() as u32, parts.as_ptr());
            answer.result().map_err(&failed)
        }
    }

    /// What decoders need to know about all pictures, as the driver writes it.
    fn headers(&self) -> Result<Vec<u8>, String> {
        let failed = failed("describe the video");
        let mut both = vk::VideoEncodeH264SessionParametersGetInfoKHR::default()
            .write_std_sps(true)
            .write_std_pps(true);
        let about = vk::VideoEncodeSessionParametersGetInfoKHR::default()
            .video_session_parameters(self.settings)
            .push_next(&mut both);
        let (device, nothing) = (&self.device, std::ptr::null_mut());
        let ask = device.encode.get_encoded_video_session_parameters_khr;
        let (handle, mut size) = (device.device.handle(), 0);
        // SAFETY: the list has as much room as the first call asks for.
        unsafe {
            let answer = ask(handle, &about, nothing, &mut size, std::ptr::null_mut());
            answer.result().map_err(&failed)?;
            let mut data = vec![0_u8; size];
            let answer = ask(handle, &about, nothing, &mut size, data.as_mut_ptr().cast());
            answer.result().map_err(&failed)?;
            data.truncate(size);
            Ok(data)
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let device = &self.device;
        let handle = device.device.handle();
        // SAFETY: work on the GPU is always waited for, so nothing uses them anymore.
        unsafe {
            (device.video.destroy_video_session_parameters_khr)(handle, self.settings, null());
            (device.video.destroy_video_session_khr)(handle, self.session, null());
            for memory in &self.memory {
                device.device.free_memory(*memory, None);
            }
        }
    }
}

impl View {
    pub fn new(image: &Arc<Image>, format: vk::Format, layer: u32) -> Result<Self, String> {
        let about = vk::ImageViewCreateInfo::default()
            .image(image.image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(vk::ImageSubresourceRange {
                base_array_layer: layer,
                layer_count: 1,
                ..ALL
            });
        // SAFETY: the image has this layer, and is kept with the view.
        let view = unsafe { image.device.device.create_image_view(&about, None) };
        Ok(Self {
            image: image.clone(),
            view: view.map_err(failed("prepare a picture"))?,
            layer,
        })
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: work on the GPU is always waited for, so nothing uses it anymore.
        unsafe { self.image.device.device.destroy_image_view(self.view, None) };
    }
}

impl Sizes {
    fn new(device: &Arc<Device>) -> Result<Self, String> {
        let pool = with_profile(|profile| {
            let mut profile = *profile;
            let mut wanted = vk::QueryPoolVideoEncodeFeedbackCreateInfoKHR::default()
                .encode_feedback_flags(FEEDBACK);
            let about = vk::QueryPoolCreateInfo::default()
                .query_type(vk::QueryType::VIDEO_ENCODE_FEEDBACK_KHR)
                .query_count(1);
            // The profile already has others after it, so it goes last.
            wanted.p_next = (&raw mut profile).cast();
            let mut about = about;
            about.p_next = (&raw const wanted).cast();
            // SAFETY: the structures live as long as the call.
            unsafe { device.device.create_query_pool(&about, None) }
        });
        Ok(Self {
            device: device.clone(),
            pool: pool.map_err(failed("measure the video"))?,
        })
    }

    /// Where the last picture is in the buffer.
    fn get(&self) -> Result<Range<usize>, String> {
        let failed = failed("encode a picture");
        let mut found = [0_u32, 0, 0];
        let flags = vk::QueryResultFlags::WITH_STATUS_KHR | vk::QueryResultFlags::WAIT;
        // SAFETY: a query has the two values that `FEEDBACK` asks for, and then its status.
        unsafe {
            let ask = self.device.device.fp_v1_0().get_query_pool_results;
            let (handle, size) = (self.device.device.handle(), size_of_val(&found));
            let to = found.as_mut_ptr().cast();
            let answer = ask(handle, self.pool, 0, 1, size, to, size as u64, flags);
            answer.result().map_err(failed)?;
        }
        let [start, size, status] = found;
        if status as i32 != vk::QueryResultStatusKHR::COMPLETE.as_raw() {
            return Err(format!(
                "The GPU couldn't encode a picture ({})",
                status as i32
            ));
        }
        Ok(start as usize..start as usize + size as usize)
    }
}

impl Drop for Sizes {
    fn drop(&mut self) {
        // SAFETY: work on the GPU is always waited for, so nothing uses it anymore.
        unsafe { self.device.device.destroy_query_pool(self.pool, None) };
    }
}

impl Device {
    /// Whether the encoder can use such pictures.
    fn check(&self, usage: vk::ImageUsageFlags) -> Result<(), String> {
        let all = self.formats(usage)?;
        let fits = |found: &map::Format| found.format == FORMAT && found.tiling == TILING;
        if all.iter().any(fits) {
            Ok(())
        } else {
            Err("The GPU's encoder needs pictures of another kind".into())
        }
    }
}
