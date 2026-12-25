//! Encodes on NVIDIA's GPUs. Pictures only leave the GPU where the CPU needs them.

use super::Size;
use super::converting::{Converted, Later};
use super::encoders::{DataEncoder, Pixels};
use super::gpu::OnGpu;
use super::shader::Shaders;
use fae_nvenc::{Context, Encoder, Memory, Settings, Texture};
use smithay::backend::renderer::gles::GlesRenderer;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

/// What `Shaders` makes from a picture, where the encoder's thread can use it.
pub struct OnNvidia {
    planes: Memory,
    changed: Memory,
    stored: Memory,
}

impl OnNvidia {
    fn new(context: &Arc<Context>, size: Size) -> Result<Self, String> {
        let (width, height) = (usize::from(size.width), usize::from(size.height));
        let (across, down) = size.blocks();
        Ok(Self {
            planes: Encoder::memory(context, size.width, size.height)?,
            changed: context.memory(across, down)?,
            stored: context.memory(width * 4, height)?,
        })
    }
}

pub struct Nvidia {
    context: Arc<Context>,
    /// For the current size. Exists after `start`.
    drawing: Option<(Shaders, Results)>,
}

/// What `Shaders` makes.
struct Results {
    planes: Texture,
    changed: Texture,
    stored: Texture,
}

impl Results {
    /// # Safety
    /// The shaders' context has to be current on this thread, here and whenever the result
    /// is used or dropped. They can't be deleted before that.
    unsafe fn new(context: &Arc<Context>, shaders: &Shaders, size: Size) -> Result<Self, String> {
        let (width, height) = (usize::from(size.width), usize::from(size.height));
        let (across, down) = size.blocks();
        // SAFETY: guaranteed by the caller. The sizes are those that `Shaders::new` uses.
        unsafe {
            Ok(Self {
                planes: context.texture(shaders.planes.texture, width, height * 3 / 2)?,
                changed: context.texture(shaders.changed.texture, across, down)?,
                stored: context.texture(shaders.stored.texture, width * 4, height)?,
            })
        }
    }
}

impl Nvidia {
    /// Uses the GPU that has this file in /dev/dri.
    pub fn open(render_node: &Path) -> Result<Self, String> {
        let name = render_node.file_name().unwrap_or_default();
        let device = Path::new("/sys/class/drm").join(name).join("device");
        let device = device
            .canonicalize()
            .map_err(|reason| format!("Can't find the GPU in {}: {reason}", device.display()))?;
        let address = device.file_name().unwrap_or_default().to_string_lossy();
        Ok(Self {
            context: Context::open(&address)?,
            drawing: None,
        })
    }

    /// Prepares for pictures of this size.
    pub fn start(
        &mut self,
        renderer: &mut GlesRenderer,
        size: Size,
        frames_per_second: u16,
    ) -> Result<(OnNvidia, Nvenc), String> {
        self.stop(renderer);
        let settings = Settings {
            width: size.width,
            height: size.height,
            frames_per_second,
        };
        let (across, down) = size.blocks();
        let encoder = Nvenc {
            encoder: Encoder::new(&self.context, settings)?,
            stored: OnNvidia::new(&self.context, size)?.stored,
            changed: vec![0; across * down],
            picture: Later::new(size),
        };
        let pixels = OnNvidia::new(&self.context, size)?;
        let made = renderer.with_context(|gl| {
            // SAFETY: the context is current in here. The textures are only used in
            // `with_context` too, and `stop` drops them before the shaders.
            unsafe {
                let shaders = Shaders::new(gl, size)?;
                let results = Results::new(&self.context, &shaders, size);
                if results.is_err() {
                    shaders.delete(gl);
                }
                Ok::<_, String>((shaders, results?))
            }
        });
        self.drawing = Some(made.map_err(|reason| reason.to_string())??);
        Ok((pixels, encoder))
    }

    /// Prepares this texture for the encoder. It must get every one of these.
    pub fn capture(
        &mut self,
        renderer: &mut GlesRenderer,
        picture: u32,
        pixels: &mut OnNvidia,
    ) -> Result<(), String> {
        let drawing = self.drawing.as_mut();
        let (shaders, results) = drawing.ok_or("The encoder has no size yet")?;
        let copied = renderer.with_context(|gl| {
            // SAFETY: the context is current in here.
            unsafe { shaders.draw(gl, picture) };
            results.planes.copy_to(&mut pixels.planes)?;
            results.changed.copy_to(&mut pixels.changed)?;
            results.stored.copy_to(&mut pixels.stored)
        });
        copied.map_err(|reason| reason.to_string())?
    }

    /// Frees what `start` made. OpenGL would otherwise keep it.
    pub fn stop(&mut self, renderer: &mut GlesRenderer) {
        if let Some((shaders, results)) = self.drawing.take() {
            let _ = renderer.with_context(|gl| {
                drop(results);
                // SAFETY: the context is current in here, and nothing uses them anymore.
                unsafe { shaders.delete(gl) };
            });
        }
    }
}

/// NVIDIA's encoder, with the original pixels for whoever needs them.
pub struct Nvenc {
    encoder: Encoder,
    stored: Memory,
    /// The last one from `OnNvidia`.
    changed: Vec<u8>,
    picture: Later,
}

impl DataEncoder for Nvenc {
    fn load(&mut self, pixels: &Pixels) -> Result<(), String> {
        let Pixels::OnGpu(OnGpu::Nvidia(pixels)) = pixels else {
            return Err("The picture isn't on the GPU".into());
        };
        self.stored.copy_from(&pixels.stored)?;
        let rows = 0..pixels.changed.height();
        pixels.changed.download(rows, &mut self.changed)?;
        self.picture.load(&self.changed);
        // Last, because it waits for the copies.
        self.encoder.load(&pixels.planes)
    }

    fn changed(&self) -> (&[bool], &[bool]) {
        // Which colors have changed isn't known yet, so assume all.
        (&self.picture.changed, &self.picture.changed)
    }

    fn converted(&mut self) -> Result<&Converted, String> {
        let stored = &self.stored;
        self.picture
            .converted(|rows, pixels| stored.download(rows, pixels))
    }

    fn show(&mut self, whole: bool, largest: usize) -> Result<&[u8], String> {
        self.encoder.show(whole, largest)
    }

    fn improve(&mut self, rows: Range<u16>, quantizer: u8) -> Result<&[u8], String> {
        self.encoder.improve(rows, quantizer)
    }
}
