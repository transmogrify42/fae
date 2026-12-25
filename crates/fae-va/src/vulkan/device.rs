//! Finds a GPU that can encode, and gives it work.

use super::map;
use ash::vk;
use std::ffi::CStr;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::{Arc, Mutex};

const EXTENSIONS: [&CStr; 7] = [
    ash::khr::video_queue::NAME,
    ash::khr::video_encode_queue::NAME,
    ash::khr::video_encode_h264::NAME,
    map::NAME,
    ash::khr::external_memory_fd::NAME,
    ash::ext::external_memory_dma_buf::NAME,
    ash::ext::image_drm_format_modifier::NAME,
];

/// The oldest Vulkan that has everything else Fae needs.
const VERSION: u32 = vk::API_VERSION_1_3;

pub struct Device {
    pub(super) instance: ash::Instance,
    pub(super) gpu: vk::PhysicalDevice,
    pub(super) device: ash::Device,
    pub(super) ask: ash::khr::video_queue::InstanceFn,
    pub(super) video: ash::khr::video_queue::DeviceFn,
    pub(super) encode: ash::khr::video_encode_queue::DeviceFn,
    pub(super) memory: ash::khr::external_memory_fd::Device,
    pub(super) modifiers: ash::ext::image_drm_format_modifier::Device,
    pub(super) memories: vk::PhysicalDeviceMemoryProperties,
    pub(super) limits: Limits,
    pub(super) copying: Queue,
    pub(super) encoding: Queue,
    // Its functions are used until everything else is gone.
    _entry: ash::Entry,
}

/// What the GPU's encoder can do.
#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub largest: vk::Extent2D,
    pub smallest: vk::Extent2D,
    /// The video's memory is given in steps of this many bytes.
    pub video_step: u64,
    pub level: vk::native::StdVideoH264LevelIdc,
    /// How much worse a part of a picture can be than the rest.
    pub worst: i32,
    pub header: vk::ExtensionProperties,
}

pub(super) struct Queue {
    pub family: u32,
    /// Only one thread may give it work at a time.
    queue: Mutex<vk::Queue>,
}

/// Work that can be given to a queue again and again.
pub(super) struct Work {
    device: Arc<Device>,
    is_encoding: bool,
    pool: vk::CommandPool,
    pub commands: vk::CommandBuffer,
    done: vk::Fence,
}

pub(super) fn failed(what: &str) -> impl Fn(vk::Result) -> String {
    move |reason| format!("Vulkan can't {what}: {reason}")
}

/// Runs something with the kind of video that Fae makes. Everything that has to do with the video needs it.
pub(super) fn with_profile<T>(run: impl FnOnce(&vk::VideoProfileInfoKHR) -> T) -> T {
    // NVIDIA's driver refuses `ULTRA_LOW_LATENCY`, and AMD's does the same with both.
    let mut hints = vk::VideoEncodeUsageInfoKHR::default()
        .video_usage_hints(vk::VideoEncodeUsageFlagsKHR::STREAMING)
        .video_content_hints(vk::VideoEncodeContentFlagsKHR::DESKTOP)
        .tuning_mode(vk::VideoEncodeTuningModeKHR::LOW_LATENCY);
    let mut kind = vk::VideoEncodeH264ProfileInfoKHR::default()
        .std_profile_idc(vk::native::StdVideoH264ProfileIdc_STD_VIDEO_H264_PROFILE_IDC_HIGH);
    let profile = vk::VideoProfileInfoKHR::default()
        .video_codec_operation(vk::VideoCodecOperationFlagsKHR::ENCODE_H264)
        .chroma_subsampling(vk::VideoChromaSubsamplingFlagsKHR::TYPE_420)
        .luma_bit_depth(vk::VideoComponentBitDepthFlagsKHR::TYPE_8)
        .chroma_bit_depth(vk::VideoComponentBitDepthFlagsKHR::TYPE_8)
        .push_next(&mut kind)
        .push_next(&mut hints);
    run(&profile)
}

impl Device {
    /// Uses the GPU that has this file in /dev/dri. Fails if its driver lacks anything Fae needs.
    pub fn open(render_node: &Path) -> Result<Arc<Self>, String> {
        let about = std::fs::metadata(render_node).map_err(|reason| reason.to_string())?;
        let node = (
            i64::from(rustix::fs::major(about.rdev())),
            i64::from(rustix::fs::minor(about.rdev())),
        );
        // SAFETY: the library is Vulkan's own loader.
        let entry = unsafe { ash::Entry::load() }
            .map_err(|_| "Vulkan isn't installed. Its library is called libvulkan.so.1")?;
        let app = vk::ApplicationInfo::default().api_version(VERSION);
        let about = vk::InstanceCreateInfo::default().application_info(&app);
        // SAFETY: the structures live until the call returns.
        let instance = unsafe { entry.create_instance(&about, None) }.map_err(failed("start"))?;
        // SAFETY: the instance is new, and `open_on` doesn't keep it.
        match unsafe { Self::open_on(&entry, &instance, node) } {
            Ok(parts) => Ok(Arc::new(Self::from_parts(entry, instance, parts))),
            Err(reason) => {
                // SAFETY: nothing else was made with it.
                unsafe { instance.destroy_instance(None) };
                Err(reason)
            }
        }
    }

    unsafe fn open_on(
        entry: &ash::Entry,
        instance: &ash::Instance,
        node: (i64, i64),
    ) -> Result<Parts, String> {
        // SAFETY: the instance is valid, and the structures live as long as the calls.
        unsafe {
            let all = instance
                .enumerate_physical_devices()
                .map_err(failed("find GPUs"))?;
            let gpu = all.into_iter().find(|gpu| {
                let mut drm = vk::PhysicalDeviceDrmPropertiesEXT::default();
                let mut about = vk::PhysicalDeviceProperties2::default().push_next(&mut drm);
                instance.get_physical_device_properties2(*gpu, &mut about);
                let is_new = about.properties.api_version >= VERSION;
                is_new && drm.has_render != 0 && (drm.render_major, drm.render_minor) == node
            });
            let gpu = gpu.ok_or("The GPU has no driver for Vulkan 1.3")?;
            let there = instance
                .enumerate_device_extension_properties(gpu)
                .map_err(failed("list what the GPU can do"))?;
            let has = |name: &CStr| {
                let mut names = there.iter();
                names.any(|one| one.extension_name_as_c_str() == Ok(name))
            };
            if !EXTENSIONS.into_iter().all(has) {
                return Err("The GPU's Vulkan driver can't encode H.264".into());
            }

            let copying = vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE;
            let (copying, encoding) = {
                let count = instance.get_physical_device_queue_family_properties2_len(gpu);
                let mut video = vec![vk::QueueFamilyVideoPropertiesKHR::default(); count];
                let mut families: Vec<_> = video
                    .iter_mut()
                    .map(|video| vk::QueueFamilyProperties2::default().push_next(video))
                    .collect();
                instance.get_physical_device_queue_family_properties2(gpu, &mut families);
                let flags: Vec<_> = families
                    .iter()
                    .map(|family| family.queue_family_properties.queue_flags)
                    .collect();
                let h264 = vk::VideoCodecOperationFlagsKHR::ENCODE_H264;
                let encoding = flags.iter().zip(&video).position(|(flags, video)| {
                    flags.contains(vk::QueueFlags::VIDEO_ENCODE_KHR)
                        && video.video_codec_operations.contains(h264)
                });
                let copying = flags.iter().position(|flags| flags.intersects(copying));
                (copying, encoding)
            };
            let encoding = encoding.ok_or("The GPU's Vulkan driver can't encode H.264")? as u32;
            let copying = copying.ok_or("The GPU can't copy pictures")? as u32;
            let limits = Self::limits(entry, instance, gpu)?;

            let mut families = vec![copying, encoding];
            families.dedup();
            let queues: Vec<_> = families
                .iter()
                .map(|family| {
                    vk::DeviceQueueCreateInfo::default()
                        .queue_family_index(*family)
                        .queue_priorities(&[1.0])
                })
                .collect();
            let names = EXTENSIONS.map(CStr::as_ptr);
            let mut maps = map::feature();
            let mut newer = vk::PhysicalDeviceVulkan13Features::default().synchronization2(true);
            let about = vk::DeviceCreateInfo::default()
                .queue_create_infos(&queues)
                .enabled_extension_names(&names)
                .push_next(&mut newer)
                .push_next(&mut maps);
            let device = instance
                .create_device(gpu, &about, None)
                .map_err(failed("use the GPU"))?;
            Ok(Parts {
                gpu,
                device,
                limits,
                copying,
                encoding,
            })
        }
    }

    /// Fails if the encoder lacks something that Fae can't do without.
    unsafe fn limits(
        entry: &ash::Entry,
        instance: &ash::Instance,
        gpu: vk::PhysicalDevice,
    ) -> Result<Limits, String> {
        let ask = ash::khr::video_queue::Instance::new(entry, instance);
        let mut steps = map::steps();
        let mut h264 = vk::VideoEncodeH264CapabilitiesKHR::default();
        let mut encode = vk::VideoEncodeCapabilitiesKHR::default();
        let mut all = vk::VideoCapabilitiesKHR::default()
            .push_next(&mut encode)
            .push_next(&mut h264)
            .push_next(&mut steps);
        with_profile(|profile| {
            // SAFETY: the structures are chained as the encoder of H.264 asks.
            let found = unsafe {
                (ask.fp().get_physical_device_video_capabilities_khr)(gpu, profile, &mut all)
            };
            found.result().map_err(failed("encode this kind of video"))
        })?;
        let has_places = all.max_dpb_slots >= 2 && all.max_active_reference_pictures >= 1;
        let limits = Limits {
            largest: all.max_coded_extent,
            smallest: all.min_coded_extent,
            video_step: all.min_bitstream_buffer_size_alignment.max(1),
            header: all.std_header_version,
            level: h264.max_level_idc,
            worst: steps.value.most,
        };
        let fixed = vk::VideoEncodeRateControlModeFlagsKHR::DISABLED;
        // Some rows get better while the others stay as they are.
        if !has_places
            || !encode.flags.contains(map::CAN)
            || h264.max_p_picture_l0_reference_count < 1
            || !encode.rate_control_modes.contains(fixed)
            || h264.max_qp < crate::quality::WORST.into()
        {
            return Err("The GPU's Vulkan driver encodes in a way that Fae can't use".into());
        }
        Ok(limits)
    }

    fn from_parts(entry: ash::Entry, instance: ash::Instance, parts: Parts) -> Self {
        let Parts {
            gpu,
            device,
            limits,
            copying,
            encoding,
        } = parts;
        // SAFETY: the device has these queues and extensions.
        unsafe {
            let queue = |family| Queue {
                family,
                queue: Mutex::new(device.get_device_queue(family, 0)),
            };
            Self {
                memories: instance.get_physical_device_memory_properties(gpu),
                ask: ash::khr::video_queue::Instance::new(&entry, &instance)
                    .fp()
                    .clone(),
                video: ash::khr::video_queue::Device::new(&instance, &device)
                    .fp()
                    .clone(),
                encode: ash::khr::video_encode_queue::Device::new(&instance, &device)
                    .fp()
                    .clone(),
                memory: ash::khr::external_memory_fd::Device::new(&instance, &device),
                modifiers: ash::ext::image_drm_format_modifier::Device::new(&instance, &device),
                copying: queue(copying),
                encoding: queue(encoding),
                limits,
                gpu,
                device,
                instance,
                _entry: entry,
            }
        }
    }

    /// Finds memory of one of these kinds. The first of the wishes that exists wins.
    pub(super) fn kind_of_memory(
        &self,
        kinds: u32,
        wishes: &[vk::MemoryPropertyFlags],
    ) -> Result<u32, String> {
        let all = self.memories.memory_types_as_slice();
        let fits = |wish: &vk::MemoryPropertyFlags| {
            let mut all = all.iter().enumerate();
            all.position(|(i, kind)| kinds & 1 << i != 0 && kind.property_flags.contains(*wish))
        };
        let found = wishes.iter().find_map(fits);
        Ok(found.ok_or("The GPU has no memory of the kind that this needs")? as u32)
    }
}

struct Parts {
    gpu: vk::PhysicalDevice,
    device: ash::Device,
    limits: Limits,
    copying: u32,
    encoding: u32,
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: everything made with it keeps it, so nothing is left.
        unsafe {
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
        }
    }
}

impl Work {
    pub fn new(device: &Arc<Device>, is_encoding: bool) -> Result<Self, String> {
        let mut work = Self {
            device: device.clone(),
            is_encoding,
            pool: vk::CommandPool::null(),
            commands: vk::CommandBuffer::null(),
            done: vk::Fence::null(),
        };
        let pool = vk::CommandPoolCreateInfo::default()
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
            .queue_family_index(work.queue().family);
        let failed = failed("prepare work for the GPU");
        // SAFETY: the structures live as long as the calls. Dropping frees what was made.
        unsafe {
            let vulkan = &device.device;
            work.pool = vulkan.create_command_pool(&pool, None).map_err(&failed)?;
            let commands = vk::CommandBufferAllocateInfo::default()
                .command_pool(work.pool)
                .command_buffer_count(1);
            let commands = vulkan.allocate_command_buffers(&commands);
            work.commands = commands.map_err(&failed)?[0];
            let done = vulkan.create_fence(&vk::FenceCreateInfo::default(), None);
            work.done = done.map_err(&failed)?;
        }
        Ok(work)
    }

    fn queue(&self) -> &Queue {
        if self.is_encoding {
            &self.device.encoding
        } else {
            &self.device.copying
        }
    }

    /// Writes the commands, runs them and waits until they are done.
    pub fn run(&self, write: impl FnOnce(vk::CommandBuffer)) -> Result<(), String> {
        let (vulkan, commands) = (&self.device.device, self.commands);
        let once = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        // SAFETY: the last commands are done, because this waits for them.
        unsafe {
            vulkan
                .begin_command_buffer(commands, &once)
                .map_err(failed("prepare work for the GPU"))?;
            write(commands);
            vulkan
                .end_command_buffer(commands)
                .map_err(failed("prepare work for the GPU"))?;
            let list = [vk::CommandBufferSubmitInfo::default().command_buffer(commands)];
            let work = [vk::SubmitInfo2::default().command_buffer_infos(&list)];
            {
                let queue = self.queue().queue.lock();
                let queue = queue.expect("nothing panics while it holds this");
                vulkan
                    .queue_submit2(*queue, &work, self.done)
                    .map_err(failed("give work to the GPU"))?;
            }
            let done = [self.done];
            vulkan
                .wait_for_fences(&done, true, u64::MAX)
                .and_then(|()| vulkan.reset_fences(&done))
                .map_err(failed("finish work on the GPU"))
        }
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        // SAFETY: `run` waits, so nothing uses them anymore.
        unsafe {
            self.device.device.destroy_fence(self.done, None);
            self.device.device.destroy_command_pool(self.pool, None);
        }
    }
}
