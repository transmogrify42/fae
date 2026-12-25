//! Decodes H.264 on the GPU that also draws the picture, so that it never has to go there from
//! the CPU.

use gpu_video::parameters::{DecoderParameters, VideoDeviceDescriptor};
use gpu_video::{
    DecoderEvent, EncodedInputChunk, VideoAdapterExt, VideoDeviceExt, VideoTexture,
    WgpuTexturesDecoderH264,
};
use std::sync::mpsc::{Receiver, channel};

/// A GPU that can decode.
#[derive(Debug, Clone)]
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

impl Gpu {
    /// None if this one only draws, or if its driver fails.
    pub fn open(adapter: &wgpu::Adapter, limits: &wgpu::Limits) -> Option<Self> {
        adapter
            .video_adapter_info()?
            .decode_capabilities
            .h264
            .as_ref()?;
        let wanted = VideoDeviceDescriptor {
            wgpu_limits: limits.clone(),
            ..Default::default()
        };
        let (device, queue) = adapter.request_device_with_video_support(&wanted).ok()?;
        Some(Self { device, queue })
    }
}

/// What a video shows, on the GPU.
#[derive(Debug)]
pub struct Decoded {
    pub size: (usize, usize),
    pub luma: wgpu::TextureView,
    /// U and V together, half as wide and half as high.
    pub color: wgpu::TextureView,
}

impl From<VideoTexture> for Decoded {
    fn from(video: VideoTexture) -> Self {
        Self {
            size: (video.width() as usize, video.height() as usize),
            luma: video.y_plane().create_view(None),
            color: video.uv_plane().create_view(None),
        }
    }
}

pub struct Decoder {
    decoder: WgpuTexturesDecoderH264,
    decoded: Receiver<VideoTexture>,
}

impl Decoder {
    pub fn new(gpu: &Gpu) -> Option<Self> {
        let (to, decoded) = channel();
        let parameters = DecoderParameters {
            // A picture is there when `decode` returns. The next one needs it anyway.
            max_in_flight_submissions: 0,
            ..Default::default()
        };
        let decoder = gpu.device.video().ok()?;
        let decoder =
            decoder.create_wgpu_textures_decoder_h264(&gpu.queue, parameters, move |frame| {
                // This only fails after the decoder is gone.
                let _ = to.send(frame.data);
            });
        Some(Self {
            decoder: decoder.ok()?,
            decoded,
        })
    }

    /// Each picture of the desktop is a whole one of the video, and none comes later than others.
    pub fn decode(&mut self, data: &[u8]) -> Result<Decoded, ()> {
        let chunk = EncodedInputChunk { data, pts: None };
        self.decoder.decode(chunk).map_err(drop)?;
        // Otherwise it waits for the start of the next one.
        let end = self.decoder.process_event(DecoderEvent::SignalFrameEnd);
        end.map_err(drop)?;
        let last = self.decoded.try_iter().last();
        last.map(Decoded::from).ok_or(())
    }
}
