//! A map says how much worse each part of a picture gets. `ash` doesn't have this part of Vulkan yet,
//! which is called VK_KHR_video_encode_quantization_map.

use super::device::{Device, Work, with_profile};
use super::encoder::View;
use super::image::{Buffer, Image, layer, turn, whole};
use ash::vk;
use std::ffi::{CStr, c_void};
use std::ops::Range;
use std::ptr::null_mut;
use std::sync::Arc;

pub const NAME: &CStr = c"VK_KHR_video_encode_quantization_map";

/// What the driver can do.
pub const CAN: vk::VideoEncodeCapabilityFlagsKHR = vk::VideoEncodeCapabilityFlagsKHR::from_raw(4);
/// Encoders have to say that they use maps.
pub const SESSION: vk::VideoSessionCreateFlagsKHR = vk::VideoSessionCreateFlagsKHR::from_raw(8);
pub const SETTINGS: vk::VideoSessionParametersCreateFlagsKHR =
    vk::VideoSessionParametersCreateFlagsKHR::from_raw(1);
/// This picture has one.
pub const PICTURE: vk::VideoEncodeFlagsKHR = vk::VideoEncodeFlagsKHR::from_raw(1);

const USE: vk::ImageUsageFlags = vk::ImageUsageFlags::from_raw(0x0200_0000);
const READY: vk::ImageLayout = vk::ImageLayout::from_raw(1_000_553_000);

/// A structure of this part of Vulkan. All of them have one thing to say.
#[repr(C)]
pub struct Tagged<T> {
    kind: vk::StructureType,
    next: *mut c_void,
    pub value: T,
}

impl<T> Tagged<T> {
    const fn new(kind: i32, value: T) -> Self {
        Self {
            kind: vk::StructureType::from_raw(1_000_553_000 + kind),
            next: null_mut(),
            value,
        }
    }
}

/// The least and the most that a map can change the quantizer by.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Steps {
    pub least: i32,
    pub most: i32,
}

#[repr(C)]
pub struct Shown {
    map: vk::ImageView,
    size: vk::Extent2D,
}

/// How many pixels a part of the map is for.
type Texel = Tagged<vk::Extent2D>;
type Feature = Tagged<vk::Bool32>;

// SAFETY: these are the structures that Vulkan allows there.
unsafe impl vk::ExtendsDeviceCreateInfo for Feature {}
// SAFETY: as above.
unsafe impl vk::ExtendsVideoCapabilitiesKHR for Tagged<Steps> {}
// SAFETY: as above.
unsafe impl vk::ExtendsVideoSessionParametersCreateInfoKHR for Texel {}
// SAFETY: as above.
unsafe impl vk::ExtendsVideoEncodeInfoKHR for Tagged<Shown> {}

/// Asks for the whole extension.
pub fn feature() -> Feature {
    Tagged::new(9, vk::TRUE)
}

pub fn steps() -> Tagged<Steps> {
    Tagged::new(3, Steps::default())
}

/// The encoder's map.
pub struct Map {
    kind: Kind,
    /// How many parts it has.
    size: vk::Extent2D,
    view: View,
    buffer: Buffer,
    bytes: Vec<u8>,
}

/// The kind of map that a GPU has.
#[derive(Clone, Copy)]
struct Kind {
    format: vk::Format,
    tiling: vk::ImageTiling,
    /// Bytes for each part.
    bytes: usize,
    texel: vk::Extent2D,
}

impl Kind {
    /// The finest one.
    fn find(device: &Device) -> Result<Self, String> {
        let all = device.formats(USE | vk::ImageUsageFlags::TRANSFER_DST)?;
        let kind = |found: &Format| {
            let bytes = match found.format {
                vk::Format::R8_SINT => 1,
                vk::Format::R16_SINT => 2,
                vk::Format::R32_SINT => 4,
                _ => return None,
            };
            let texel = found.texel;
            // NVIDIA's driver has only linear ones.
            let tilings = [vk::ImageTiling::OPTIMAL, vk::ImageTiling::LINEAR];
            let fits = tilings.contains(&found.tiling) && texel.width > 0 && texel.height > 0;
            fits.then_some(Self {
                format: found.format,
                tiling: found.tiling,
                bytes,
                texel,
            })
        };
        let finest = all
            .iter()
            .filter_map(kind)
            .min_by_key(|kind| kind.texel.height);
        finest.ok_or("The GPU's encoder has no map that Fae can write".into())
    }
}

impl Map {
    pub fn new(device: &Arc<Device>, picture: vk::Extent2D) -> Result<Self, String> {
        let kind = Kind::find(device)?;
        let size = vk::Extent2D {
            width: picture.width.div_ceil(kind.texel.width),
            height: picture.height.div_ceil(kind.texel.height),
        };
        let usage = USE | vk::ImageUsageFlags::TRANSFER_DST;
        let image = Arc::new(Image::for_encoder(
            device,
            kind.format,
            kind.tiling,
            size,
            1,
            usage,
        )?);
        let bytes = vec![0; size.width as usize * size.height as usize * kind.bytes];
        let about = vk::BufferCreateInfo::default()
            .size(bytes.len() as u64)
            .usage(vk::BufferUsageFlags::TRANSFER_SRC);
        Ok(Self {
            view: View::new(&image, kind.format, 0)?,
            buffer: Buffer::new(device, &about)?,
            kind,
            size,
            bytes,
        })
    }

    /// For the encoder's settings.
    pub fn texel(&self) -> Texel {
        Tagged::new(5, self.kind.texel)
    }

    /// For the picture that uses it.
    pub fn shown(&self) -> Tagged<Shown> {
        let shown = Shown {
            map: self.view.view,
            size: self.size,
        };
        Tagged::new(2, shown)
    }

    /// Adds `step` to the quantizer, except for these rows of pixels.
    pub fn draw(&mut self, work: &Work, rows: Range<u32>, step: i32) -> Result<(), String> {
        let line = self.size.width as usize * self.kind.bytes;
        let texel = self.kind.texel.height;
        let rows = rows.start / texel..rows.end.div_ceil(texel);
        for (row, bytes) in (0..).zip(self.bytes.chunks_exact_mut(line)) {
            let step = if rows.contains(&row) { 0 } else { step };
            for part in bytes.chunks_exact_mut(self.kind.bytes) {
                // The numbers that fit are the same with fewer bytes.
                part.copy_from_slice(&step.to_le_bytes()[..self.kind.bytes]);
            }
        }
        self.buffer.write(&self.bytes);
        let all = [vk::BufferImageCopy {
            image_subresource: layer(vk::ImageAspectFlags::COLOR),
            image_extent: whole(self.size),
            ..Default::default()
        }];
        let (device, image) = (&self.view.image.device, self.view.image.image);
        work.run(|commands| {
            use vk::ImageLayout as Layout;
            let to = Layout::TRANSFER_DST_OPTIMAL;
            turn(device, commands, &[image], Layout::UNDEFINED, to);
            // SAFETY: the buffer has all of the map, and both live until the work is done.
            unsafe {
                let (vulkan, from) = (&device.device, self.buffer.buffer);
                vulkan.cmd_copy_buffer_to_image(commands, from, image, to, &all);
            }
            turn(device, commands, &[image], to, READY);
        })
    }
}

/// A kind of picture that the encoder can use.
pub struct Format {
    pub format: vk::Format,
    pub tiling: vk::ImageTiling,
    /// Only for maps.
    texel: vk::Extent2D,
}

impl Device {
    /// What the encoder can use for this.
    pub(super) fn formats(&self, usage: vk::ImageUsageFlags) -> Result<Vec<Format>, String> {
        let ask = self.ask.get_physical_device_video_format_properties_khr;
        let failed = super::device::failed("list what the encoder can read");
        with_profile(|profile| {
            let profiles = [*profile];
            let mut profiles = vk::VideoProfileListInfoKHR::default().profiles(&profiles);
            let about = vk::PhysicalDeviceVideoFormatInfoKHR::default()
                .image_usage(usage)
                .push_next(&mut profiles);
            let mut count = 0;
            // SAFETY: the lists have as much room as the first call asks for.
            unsafe {
                let answer = ask(self.gpu, &about, &mut count, null_mut());
                answer.result().map_err(&failed)?;
                let mut texels: Vec<Texel> = (0..count)
                    .map(|_| Tagged::new(1, vk::Extent2D::default()))
                    .collect();
                let mut all: Vec<_> = texels
                    .iter_mut()
                    .map(|texel| vk::VideoFormatPropertiesKHR {
                        p_next: (&raw mut *texel).cast(),
                        ..Default::default()
                    })
                    .collect();
                let answer = ask(self.gpu, &about, &mut count, all.as_mut_ptr());
                answer.result().map_err(&failed)?;
                let found: Vec<_> = all
                    .iter()
                    .map(|one| (one.format, one.image_tiling))
                    .collect();
                let found = found.into_iter().zip(&texels).take(count as usize);
                let format = |((format, tiling), texel): (_, &Texel)| Format {
                    format,
                    tiling,
                    texel: texel.value,
                };
                Ok(found.map(format).collect())
            }
        })
    }
}
