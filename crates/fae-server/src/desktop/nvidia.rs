//! Brings pictures to NVIDIA's encoder without leaving the GPU.

use super::Size;
use super::planes::Planes;
use fae_nvenc::{Context, Encoder, Memory, Settings, Texture};
use smithay::backend::renderer::gles::GlesRenderer;
use std::path::Path;
use std::sync::Arc;

pub struct Nvidia {
    context: Arc<Context>,
    /// Both are for the current size, and exist after `start`.
    planes: Option<(Planes, Texture)>,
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
            planes: None,
        })
    }

    /// Prepares for pictures of this size.
    pub fn start(
        &mut self,
        renderer: &mut GlesRenderer,
        size: Size,
        frames_per_second: u16,
    ) -> Result<(Memory, Encoder), String> {
        self.stop(renderer);
        let settings = Settings {
            width: size.width,
            height: size.height,
            frames_per_second,
        };
        let encoder = Encoder::new(&self.context, settings)?;
        let memory = Encoder::memory(&self.context, size.width, size.height)?;
        let (width, height) = (size.width.into(), size.height.into());
        let made = renderer.with_context(|gl| {
            // SAFETY: the context is current in here. The texture is only used in
            // `with_context` too, and `stop` drops it before its OpenGL one.
            unsafe {
                let planes = Planes::new(gl, width, height)?;
                let rows = usize::from(size.height) * 3 / 2;
                let texture = self
                    .context
                    .texture(planes.texture, size.width.into(), rows);
                if texture.is_err() {
                    planes.delete(gl);
                }
                Ok::<_, String>((planes, texture?))
            }
        });
        self.planes = Some(made.map_err(|reason| reason.to_string())??);
        Ok((memory, encoder))
    }

    /// Converts this texture and copies it to where the encoder finds it.
    pub fn capture(
        &mut self,
        renderer: &mut GlesRenderer,
        picture: u32,
        memory: &mut Memory,
    ) -> Result<(), String> {
        let (planes, texture) = self.planes.as_mut().ok_or("The encoder has no size yet")?;
        let copied = renderer.with_context(|gl| {
            // SAFETY: the context is current in here.
            unsafe { planes.draw(gl, picture) };
            texture.copy_to(memory)
        });
        copied.map_err(|reason| reason.to_string())?
    }

    /// Frees what `start` made. OpenGL would otherwise keep it.
    pub fn stop(&mut self, renderer: &mut GlesRenderer) {
        if let Some((planes, texture)) = self.planes.take() {
            let _ = renderer.with_context(|gl| {
                drop(texture);
                // SAFETY: the context is current in here, and nothing uses it anymore.
                unsafe { planes.delete(gl) };
            });
        }
    }
}
