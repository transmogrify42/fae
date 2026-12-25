//! Pictures on the GPU. OpenGL draws there, and the encoder or the CPU gets them.

use super::device::{Device, Work, failed, with_profile};
use crate::Plane;
use ash::vk;
use std::ops::Range;
use std::os::fd::{FromRawFd, OwnedFd};
use std::sync::Arc;

/// The kinds of pixels as Vulkan has them and as drm_fourcc.h does.
const LIGHT: (vk::Format, u32) = (vk::Format::R8_UNORM, u32::from_le_bytes(*b"R8  "));
const COLORS: (vk::Format, u32) = (vk::Format::R8G8_UNORM, u32::from_le_bytes(*b"GR88"));
const SCREEN: (vk::Format, u32) = (vk::Format::B8G8R8A8_UNORM, u32::from_le_bytes(*b"XR24"));

const SHARED: vk::ExternalMemoryHandleTypeFlags = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;

/// All of a picture with one layer.
pub(super) const ALL: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: vk::REMAINING_ARRAY_LAYERS,
};

pub(super) struct Image {
    pub device: Arc<Device>,
    pub image: vk::Image,
    memory: vk::DeviceMemory,
}

/// What OpenGL draws: the light and the colors for the encoder, and the screen for the CPU.
pub struct Picture {
    pub(super) light: Image,
    pub(super) colors: Image,
    pub(super) screen: Image,
    /// The encoder's size, and the desktop's.
    pub(super) full: vk::Extent2D,
    pub(super) exact: vk::Extent2D,
}

pub(super) fn whole(size: vk::Extent2D) -> vk::Extent3D {
    vk::Extent3D {
        width: size.width,
        height: size.height,
        depth: 1,
    }
}

/// One layer of a picture, for copying.
pub(super) fn layer(part: vk::ImageAspectFlags) -> vk::ImageSubresourceLayers {
    vk::ImageSubresourceLayers {
        aspect_mask: part,
        layer_count: 1,
        ..Default::default()
    }
}

/// Makes an image ready for its next use. What it had is lost if `from` is `UNDEFINED`.
pub(super) fn turn(
    device: &Device,
    commands: vk::CommandBuffer,
    images: &[vk::Image],
    from: vk::ImageLayout,
    to: vk::ImageLayout,
) {
    let turns: Vec<_> = images
        .iter()
        .map(|image| {
            vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .dst_access_mask(vk::AccessFlags2::MEMORY_READ | vk::AccessFlags2::MEMORY_WRITE)
                .old_layout(from)
                .new_layout(to)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(*image)
                .subresource_range(ALL)
        })
        .collect();
    let turns = vk::DependencyInfo::default().image_memory_barriers(&turns);
    // SAFETY: the images belong to this device, and the commands are being written.
    unsafe { device.device.cmd_pipeline_barrier2(commands, &turns) };
}

impl Image {
    /// `shared` memory can be used by OpenGL.
    fn new(
        device: &Arc<Device>,
        about: &vk::ImageCreateInfo,
        shared: bool,
    ) -> Result<Self, String> {
        let vulkan = &device.device;
        let failed = failed("allocate a picture");
        // SAFETY: the structures live as long as the calls. Dropping frees what was made.
        unsafe {
            let mut made = Self {
                device: device.clone(),
                image: vulkan.create_image(about, None).map_err(&failed)?,
                memory: vk::DeviceMemory::null(),
            };
            let needs = vulkan.get_image_memory_requirements(made.image);
            let kind = device.kind_of_memory(
                needs.memory_type_bits,
                &[
                    vk::MemoryPropertyFlags::DEVICE_LOCAL,
                    vk::MemoryPropertyFlags::empty(),
                ],
            )?;
            let mut only = vk::MemoryDedicatedAllocateInfo::default().image(made.image);
            let mut share = vk::ExportMemoryAllocateInfo::default().handle_types(SHARED);
            let mut memory = vk::MemoryAllocateInfo::default()
                .allocation_size(needs.size)
                .memory_type_index(kind)
                .push_next(&mut only);
            if shared {
                memory = memory.push_next(&mut share);
            }
            made.memory = vulkan.allocate_memory(&memory, None).map_err(&failed)?;
            vulkan
                .bind_image_memory(made.image, made.memory, 0)
                .map_err(&failed)?;
            Ok(made)
        }
    }

    /// One that OpenGL can draw to.
    fn shared(
        device: &Arc<Device>,
        format: vk::Format,
        size: vk::Extent2D,
    ) -> Result<Self, String> {
        let modifiers = device.modifiers_for(format, size);
        if modifiers.is_empty() {
            return Err("Vulkan can't share pictures with OpenGL on this GPU".into());
        }
        let mut arranged =
            vk::ImageDrmFormatModifierListCreateInfoEXT::default().drm_format_modifiers(&modifiers);
        let mut share = vk::ExternalMemoryImageCreateInfo::default().handle_types(SHARED);
        let about = plain(format, size)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(USES)
            .push_next(&mut arranged)
            .push_next(&mut share);
        Self::new(device, &about, true)
    }

    /// One that the encoder reads or writes. Queues that copy may use it too.
    pub fn for_encoder(
        device: &Arc<Device>,
        format: vk::Format,
        tiling: vk::ImageTiling,
        size: vk::Extent2D,
        layers: u32,
        usage: vk::ImageUsageFlags,
    ) -> Result<Self, String> {
        with_profile(|profile| {
            let profiles = [*profile];
            let mut profiles = vk::VideoProfileListInfoKHR::default().profiles(&profiles);
            let families = [device.copying.family, device.encoding.family];
            let mut about = plain(format, size)
                .array_layers(layers)
                .tiling(tiling)
                .usage(usage)
                .push_next(&mut profiles);
            if families[0] != families[1] {
                about = about
                    .sharing_mode(vk::SharingMode::CONCURRENT)
                    .queue_family_indices(&families);
            }
            Self::new(device, &about, false)
        })
    }

    /// How OpenGL can use its memory.
    fn plane(&self, format: u32) -> Result<Plane, String> {
        let device = &self.device;
        let failed = failed("share a picture with OpenGL");
        let about = vk::MemoryGetFdInfoKHR::default()
            .memory(self.memory)
            .handle_type(SHARED);
        let first = vk::ImageSubresource {
            aspect_mask: vk::ImageAspectFlags::MEMORY_PLANE_0_EXT,
            ..Default::default()
        };
        let mut arranged = vk::ImageDrmFormatModifierPropertiesEXT::default();
        // SAFETY: the memory was allocated to be shared like this, and the file belongs to the
        // caller.
        unsafe {
            let place = device
                .device
                .get_image_subresource_layout(self.image, first);
            device
                .modifiers
                .get_image_drm_format_modifier_properties(self.image, &mut arranged)
                .map_err(&failed)?;
            let memory = device.memory.get_memory_fd(&about).map_err(&failed)?;
            Ok(Plane {
                format,
                modifier: arranged.drm_format_modifier,
                memory: OwnedFd::from_raw_fd(memory),
                offset: place.offset as u32,
                pitch: place.row_pitch as u32,
            })
        }
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: work on the GPU is always waited for, so nothing uses them anymore.
        unsafe {
            self.device.device.destroy_image(self.image, None);
            self.device.device.free_memory(self.memory, None);
        }
    }
}

/// OpenGL draws there, and Vulkan copies from there.
const USES: vk::ImageUsageFlags = vk::ImageUsageFlags::from_raw(
    vk::ImageUsageFlags::COLOR_ATTACHMENT.as_raw() | vk::ImageUsageFlags::TRANSFER_SRC.as_raw(),
);

fn plain<'a>(format: vk::Format, size: vk::Extent2D) -> vk::ImageCreateInfo<'a> {
    vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(format)
        .extent(whole(size))
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
}

impl Device {
    /// The ways to arrange such pictures in memory that work in one piece.
    fn modifiers_for(&self, format: vk::Format, size: vk::Extent2D) -> Vec<u64> {
        let needs = vk::FormatFeatureFlags::COLOR_ATTACHMENT | vk::FormatFeatureFlags::TRANSFER_SRC;
        // SAFETY: the list has as much room as the first call asks for.
        unsafe {
            let mut count = vk::DrmFormatModifierPropertiesListEXT::default();
            let mut about = vk::FormatProperties2::default().push_next(&mut count);
            self.instance
                .get_physical_device_format_properties2(self.gpu, format, &mut about);
            let count = count.drm_format_modifier_count as usize;
            let mut all = vec![vk::DrmFormatModifierPropertiesEXT::default(); count];
            let mut list = vk::DrmFormatModifierPropertiesListEXT::default()
                .drm_format_modifier_properties(&mut all);
            let mut about = vk::FormatProperties2::default().push_next(&mut list);
            self.instance
                .get_physical_device_format_properties2(self.gpu, format, &mut about);
            let fits = |one: &&vk::DrmFormatModifierPropertiesEXT| {
                one.drm_format_modifier_plane_count == 1
                    && one.drm_format_modifier_tiling_features.contains(needs)
                    && self.can_share(format, size, one.drm_format_modifier)
            };
            let fitting = all.iter().filter(fits);
            fitting.map(|one| one.drm_format_modifier).collect()
        }
    }

    fn can_share(&self, format: vk::Format, size: vk::Extent2D, modifier: u64) -> bool {
        let mut arranged = vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::default()
            .drm_format_modifier(modifier)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let mut outside = vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(SHARED);
        let about = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(format)
            .ty(vk::ImageType::TYPE_2D)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(USES)
            .push_next(&mut arranged)
            .push_next(&mut outside);
        let mut shared = vk::ExternalImageFormatProperties::default();
        let mut found = vk::ImageFormatProperties2::default().push_next(&mut shared);
        // SAFETY: the structures are chained as the call asks.
        let answer = unsafe {
            self.instance
                .get_physical_device_image_format_properties2(self.gpu, &about, &mut found)
        };
        let largest = found.image_format_properties.max_extent;
        let can = shared
            .external_memory_properties
            .external_memory_features
            .contains(vk::ExternalMemoryFeatureFlags::EXPORTABLE);
        answer.is_ok() && can && largest.width >= size.width && largest.height >= size.height
    }
}

impl Picture {
    /// The size is the desktop's. What the encoder gets is a bit larger, where the size isn't a
    /// multiple of 16.
    pub fn new(device: &Arc<Device>, width: u16, height: u16) -> Result<Self, String> {
        let size = |width: u16, height: u16| vk::Extent2D {
            width: width.into(),
            height: height.into(),
        };
        let full = size(crate::full(width), crate::full(height));
        let half = vk::Extent2D {
            width: full.width / 2,
            height: full.height / 2,
        };
        let exact = size(width, height);
        let picture = Self {
            light: Image::shared(device, LIGHT.0, full)?,
            colors: Image::shared(device, COLORS.0, half)?,
            screen: Image::shared(device, SCREEN.0, exact)?,
            full,
            exact,
        };
        let images = [&picture.light, &picture.colors, &picture.screen].map(|one| one.image);
        Work::new(device, false)?.run(|commands| {
            let (from, to) = (vk::ImageLayout::UNDEFINED, vk::ImageLayout::GENERAL);
            turn(device, commands, &images, from, to);
        })?;
        Ok(picture)
    }

    /// Its parts, for drawing there: the light, the colors and the screen.
    pub fn planes(&self) -> Result<Vec<Plane>, String> {
        Ok(vec![
            self.light.plane(LIGHT.1)?,
            self.colors.plane(COLORS.1)?,
            self.screen.plane(SCREEN.1)?,
        ])
    }
}

/// Memory that both the GPU and the CPU can use.
pub(super) struct Buffer {
    device: Arc<Device>,
    pub buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    data: *mut u8,
    size: usize,
}

// SAFETY: the memory isn't tied to a thread, and is only read through `&self`.
unsafe impl Send for Buffer {}

impl Buffer {
    pub fn new(device: &Arc<Device>, about: &vk::BufferCreateInfo) -> Result<Self, String> {
        let failed = failed("allocate memory");
        let vulkan = &device.device;
        // SAFETY: the structures live as long as the calls. Dropping frees what was made.
        unsafe {
            let mut made = Self {
                device: device.clone(),
                buffer: vulkan.create_buffer(about, None).map_err(&failed)?,
                memory: vk::DeviceMemory::null(),
                data: std::ptr::null_mut(),
                size: about.size as usize,
            };
            let needs = vulkan.get_buffer_memory_requirements(made.buffer);
            // Without a cache, the CPU reads very slowly.
            let seen =
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
            let wishes = [seen | vk::MemoryPropertyFlags::HOST_CACHED, seen];
            let memory = vk::MemoryAllocateInfo::default()
                .allocation_size(needs.size)
                .memory_type_index(device.kind_of_memory(needs.memory_type_bits, &wishes)?);
            made.memory = vulkan.allocate_memory(&memory, None).map_err(&failed)?;
            vulkan
                .bind_buffer_memory(made.buffer, made.memory, 0)
                .map_err(&failed)?;
            let flags = vk::MemoryMapFlags::empty();
            let data = vulkan.map_memory(made.memory, 0, vk::WHOLE_SIZE, flags);
            made.data = data.map_err(&failed)?.cast();
            Ok(made)
        }
    }

    /// Fills the start of it. The GPU must be done with it.
    pub fn write(&mut self, bytes: &[u8]) {
        assert!(bytes.len() <= self.size);
        // SAFETY: the bytes fit into the memory, which stays mapped.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.data, bytes.len()) };
    }

    /// The GPU must be done with it.
    pub fn read(&self, bytes: Range<usize>) -> Result<&[u8], String> {
        if bytes.start > bytes.end || bytes.end > self.size {
            return Err("The GPU wrote more than there is room for".into());
        }
        // SAFETY: the bytes are within the memory, which stays mapped.
        Ok(unsafe { std::slice::from_raw_parts(self.data.add(bytes.start), bytes.len()) })
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: work on the GPU is always waited for. Freeing the memory also unmaps it.
        unsafe {
            self.device.device.destroy_buffer(self.buffer, None);
            self.device.device.free_memory(self.memory, None);
        }
    }
}

/// Copies the screen of pictures to the CPU.
pub(super) struct Reader {
    work: Work,
    buffer: Buffer,
}

impl Reader {
    pub fn new(device: &Arc<Device>, width: u16, height: u16) -> Result<Self, String> {
        let about = vk::BufferCreateInfo::default()
            .size(u64::from(width) * u64::from(height) * 4)
            .usage(vk::BufferUsageFlags::TRANSFER_DST);
        Ok(Self {
            work: Work::new(device, false)?,
            buffer: Buffer::new(device, &about)?,
        })
    }

    /// Copies these rows, without gaps between them.
    pub fn read(
        &self,
        picture: &Picture,
        rows: Range<usize>,
        pixels: &mut [u8],
    ) -> Result<(), String> {
        let line = picture.exact.width as usize * 4;
        let fits = rows.end <= picture.exact.height as usize && pixels.len() == rows.len() * line;
        assert!(fits && pixels.len() <= self.buffer.size);
        if rows.is_empty() {
            return Ok(());
        }
        let part = [vk::BufferImageCopy {
            image_subresource: layer(vk::ImageAspectFlags::COLOR),
            image_offset: vk::Offset3D {
                y: rows.start as i32,
                ..Default::default()
            },
            image_extent: vk::Extent3D {
                height: rows.len() as u32,
                ..whole(picture.exact)
            },
            ..Default::default()
        }];
        let device = &picture.screen.device;
        let general = vk::ImageLayout::GENERAL;
        self.work.run(|commands| {
            let images = [picture.screen.image];
            turn(device, commands, &images, general, general);
            let written = [vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::ALL_TRANSFER)
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::HOST)
                .dst_access_mask(vk::AccessFlags2::HOST_READ)];
            let written = vk::DependencyInfo::default().memory_barriers(&written);
            // SAFETY: the rows are within the picture, and the buffer has room for them.
            unsafe {
                let vulkan = &device.device;
                let (from, to) = (images[0], self.buffer.buffer);
                vulkan.cmd_copy_image_to_buffer(commands, from, general, to, &part);
                vulkan.cmd_pipeline_barrier2(commands, &written);
            }
        })?;
        pixels.copy_from_slice(self.buffer.read(0..pixels.len())?);
        Ok(())
    }
}
