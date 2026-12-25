//! Encodes on AMD's and Intel's GPUs. Pictures only leave the GPU where the CPU needs them.

use super::Size;
use super::converting::{Converted, Later};
use super::encoders::{DataEncoder, Pixels};
use super::gpu::OnGpu;
use super::shader::{Shader, Shaders};
use fae_va::{Display, Encoder, Reader, Settings, Surface};
use smithay::backend::allocator::dmabuf::{Dmabuf, DmabufFlags};
use smithay::backend::allocator::{Fourcc, Modifier};
use smithay::backend::renderer::ImportDma;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

/// What `Shaders` makes from a picture, where the encoder's thread can use it.
pub struct OnVa {
    /// None before the first picture.
    picture: Option<Arc<Picture>>,
    changed: Vec<u8>,
}

/// A picture in the encoder's memory.
struct Picture {
    video: Surface,
    screen: Surface,
}

pub struct Va {
    display: Arc<Display>,
    /// For the current size. Exists after `start`.
    drawing: Option<Drawing>,
}

struct Drawing {
    size: Size,
    shaders: Shaders,
    /// As many as are in use at once.
    places: Vec<Place>,
}

/// Lets OpenGL draw into a picture.
struct Place {
    picture: Arc<Picture>,
    light: Shader,
    colors: Shader,
    screen: Shader,
    // The shaders draw there.
    _textures: Vec<GlesTexture>,
}

impl Place {
    fn new(
        display: &Arc<Display>,
        renderer: &mut GlesRenderer,
        size: Size,
    ) -> Result<Self, String> {
        let picture = Picture {
            video: Encoder::picture(display, size.width, size.height)?,
            screen: Surface::screen(display, size.width, size.height)?,
        };
        let sources = [
            include_str!("light.frag"),
            include_str!("colors.frag"),
            include_str!("screen.frag"),
        ];
        let (full, exact) = (
            (picture.video.width.into(), picture.video.height.into()),
            (size.width.into(), size.height.into()),
        );
        let sizes = [full, (full.0 / 2, full.1 / 2), exact];
        let mut planes = picture.video.planes()?;
        planes.extend(picture.screen.planes()?);
        if planes.len() != sources.len() {
            return Err("The driver has pictures of an unknown kind".into());
        }
        let mut textures = Vec::new();
        for (plane, size) in planes.into_iter().zip(sizes) {
            let format = Fourcc::try_from(plane.format).map_err(|reason| reason.to_string())?;
            let modifier = Modifier::from(plane.modifier);
            let mut memory = Dmabuf::builder(size, format, modifier, DmabufFlags::empty());
            memory.add_plane(plane.memory, 0, plane.offset, plane.pitch);
            let memory = memory.build().ok_or("The driver shares no memory")?;
            let texture = renderer.import_dmabuf(&memory, None);
            textures
                .push(texture.map_err(|reason| {
                    format!("OpenGL can't use the encoder's memory: {reason}")
                })?);
        }
        let mut shaders = Vec::new();
        for ((source, texture), place) in sources.into_iter().zip(&textures).zip(sizes) {
            let made = renderer.with_context(|gl| {
                // SAFETY: the context is current in here, and the texture is kept with the shader.
                unsafe { Shader::onto(gl, source, texture.tex_id(), size, place) }
            });
            match made.map_err(|reason| reason.to_string()).flatten() {
                Ok(shader) => shaders.push(shader),
                Err(reason) => {
                    delete(renderer, &shaders);
                    return Err(reason);
                }
            }
        }
        let [light, colors, screen] = shaders.try_into().ok().expect("there are three sources");
        Ok(Self {
            picture: Arc::new(picture),
            light,
            colors,
            screen,
            _textures: textures,
        })
    }
}

fn delete<'a>(renderer: &mut GlesRenderer, shaders: impl IntoIterator<Item = &'a Shader>) {
    let _ = renderer.with_context(|gl| {
        for shader in shaders {
            // SAFETY: the context is current in here, and nothing uses them anymore.
            unsafe { shader.delete(gl) };
        }
    });
}

impl Va {
    /// Uses the GPU that has this file in /dev/dri.
    pub fn open(render_node: &Path) -> Result<Self, String> {
        Ok(Self {
            display: Display::open(render_node)?,
            drawing: None,
        })
    }

    /// Prepares for pictures of this size.
    pub fn start(
        &mut self,
        renderer: &mut GlesRenderer,
        size: Size,
        frames_per_second: u16,
    ) -> Result<(OnVa, VaEncoder), String> {
        self.stop(renderer);
        let settings = Settings {
            width: size.width,
            height: size.height,
            frames_per_second,
        };
        let (across, down) = size.blocks();
        let encoder = VaEncoder {
            encoder: Encoder::new(&self.display, settings)?,
            reader: Reader::new(&self.display, size.width, size.height)?,
            loaded: None,
            picture: Later::new(size),
        };
        let place = Place::new(&self.display, renderer, size)?;
        let shaders = renderer.with_context(|gl| {
            // SAFETY: the context is current in here. `stop` deletes them.
            unsafe { Shaders::new(gl, size) }
        });
        self.drawing = Some(Drawing {
            size,
            shaders: shaders.map_err(|reason| reason.to_string())??,
            places: vec![place],
        });
        let pixels = OnVa {
            picture: None,
            changed: vec![0; across * down],
        };
        Ok((pixels, encoder))
    }

    /// Prepares this texture for the encoder. It must get every one of these.
    pub fn capture(
        &mut self,
        renderer: &mut GlesRenderer,
        picture: u32,
        pixels: &mut OnVa,
    ) -> Result<(), String> {
        let drawing = self.drawing.as_mut().ok_or("The encoder has no size yet")?;
        // The encoder may still need the pictures that it has.
        pixels.picture = None;
        let places = &mut drawing.places;
        let is_free = |place: &Place| Arc::strong_count(&place.picture) == 1;
        let free = match places.iter().position(is_free) {
            Some(free) => free,
            None => {
                places.push(Place::new(&self.display, renderer, drawing.size)?);
                places.len() - 1
            }
        };
        let place = &places[free];
        let shaders = &drawing.shaders;
        let drawn = renderer.with_context(|gl| {
            // SAFETY: the context is current in here, and `changed` has a byte for each block.
            unsafe {
                shaders.draw(gl, picture);
                let planes = [(c"planes", shaders.planes.texture)];
                place.light.draw(gl, &planes);
                place.colors.draw(gl, &planes);
                place.screen.draw(gl, &[(c"picture", picture)]);
                // The encoder doesn't wait for OpenGL.
                gl.Finish();
                shaders.changed.read(gl, 1, &mut pixels.changed);
            }
        });
        drawn.map_err(|reason| reason.to_string())?;
        pixels.picture = Some(place.picture.clone());
        Ok(())
    }

    /// Frees what `start` made. OpenGL would otherwise keep it.
    pub fn stop(&mut self, renderer: &mut GlesRenderer) {
        if let Some(drawing) = self.drawing.take() {
            for place in &drawing.places {
                delete(renderer, [&place.light, &place.colors, &place.screen]);
            }
            let _ = renderer.with_context(|gl| {
                // SAFETY: the context is current in here, and nothing uses them anymore.
                unsafe { drawing.shaders.delete(gl) };
            });
        }
    }
}

/// The encoder of an AMD or Intel GPU, with the original pixels for whoever needs them.
pub struct VaEncoder {
    encoder: Encoder,
    reader: Reader,
    /// The last one from `OnVa`.
    loaded: Option<Arc<Picture>>,
    picture: Later,
}

const NOTHING: &str = "There is no picture yet";

impl DataEncoder for VaEncoder {
    fn load(&mut self, pixels: &Pixels) -> Result<(), String> {
        let Pixels::OnGpu(OnGpu::Va(pixels)) = pixels else {
            return Err("The picture isn't on this GPU".into());
        };
        self.loaded.clone_from(&pixels.picture);
        self.picture.load(&pixels.changed);
        Ok(())
    }

    fn changed(&self) -> (&[bool], &[bool]) {
        // Which colors have changed isn't known yet, so assume all.
        (&self.picture.changed, &self.picture.changed)
    }

    fn converted(&mut self) -> Result<&Converted, String> {
        let screen = &self.loaded.as_ref().ok_or(NOTHING)?.screen;
        let reader = &self.reader;
        self.picture
            .converted(|rows, pixels| reader.read(screen, rows, pixels))
    }

    fn show(&mut self, whole: bool, largest: usize) -> Result<&[u8], String> {
        let picture = self.loaded.as_ref().ok_or(NOTHING)?;
        self.encoder.show(&picture.video, whole, largest)
    }

    fn improve(&mut self, rows: Range<u16>, quantizer: u8) -> Result<&[u8], String> {
        let picture = self.loaded.as_ref().ok_or(NOTHING)?;
        self.encoder.improve(&picture.video, rows, quantizer)
    }
}

#[cfg(test)]
mod tests {
    use super::super::gpu::Gpu;
    use super::*;
    use smithay::backend::renderer::ImportMem;
    use smithay::backend::renderer::Texture;
    use smithay::backend::renderer::gles::ffi::{self, Gles2};

    const SIZE: (i32, i32) = (50, 34);

    /// Makes a texture for a result, as the driver does with its own memory.
    unsafe fn texture(gl: &Gles2, format: u32, size: (i32, i32)) -> u32 {
        let mut texture = 0;
        // SAFETY: the caller has made the context current.
        unsafe {
            gl.GenTextures(1, &mut texture);
            gl.BindTexture(ffi::TEXTURE_2D, texture);
            gl.TexStorage2D(ffi::TEXTURE_2D, 1, format, size.0, size.1);
            gl.BindTexture(ffi::TEXTURE_2D, 0);
        }
        texture
    }

    #[test]
    fn the_encoder_gets_every_pixel_and_the_last_ones_again() {
        let Ok(mut gpu) = Gpu::open(None, SIZE.into()) else {
            log!("Not checked, because nothing can draw here");
            return;
        };
        let (width, height) = (SIZE.0 as usize, SIZE.1 as usize);
        let pixels: Vec<u8> = (0..width * height * 4)
            .map(|i| (i * 37 % 251) as u8)
            .collect();
        let renderer = &mut gpu.renderer;
        let picture = renderer
            .import_memory(&pixels, Fourcc::Argb8888, SIZE.into(), false)
            .unwrap();
        assert_eq!(picture.width(), SIZE.0 as u32);
        let size = Size {
            width: SIZE.0 as u16,
            height: SIZE.1 as u16,
        };
        let made = renderer.with_context(|gl| {
            // SAFETY: the context is current in here.
            unsafe {
                let shaders = Shaders::new(gl, size).unwrap();
                shaders.draw(gl, picture.tex_id());
                let mut planes = vec![0; width * height * 3 / 2];
                shaders.planes.read(gl, 1, &mut planes);

                let planes_there = [(c"planes", shaders.planes.texture)];
                let picture = [(c"picture", picture.tex_id())];
                let make = |source, format, (across, down), values, textures: &[_]| {
                    let texture = texture(gl, format, (across, down));
                    let shader = Shader::onto(gl, source, texture, size, (across, down)).unwrap();
                    shader.draw(gl, textures);
                    let mut result = vec![0; (across * down) as usize * values];
                    shader.read(gl, values, &mut result);
                    shader.delete(gl);
                    gl.DeleteTextures(1, &texture);
                    result
                };
                let light = include_str!("light.frag");
                let light = make(light, ffi::R8, (64, 48), 1, &planes_there);
                let colors = include_str!("colors.frag");
                let colors = make(colors, ffi::RG8, (32, 24), 2, &planes_there);
                let screen = include_str!("screen.frag");
                let screen = make(screen, ffi::RGBA8, SIZE, 4, &picture);
                shaders.delete(gl);
                (planes, light, colors, screen)
            }
        });
        let (planes, light, colors, screen) = made.unwrap();
        for (i, value) in light.iter().enumerate() {
            let (x, y) = ((i % 64).min(width - 1), (i / 64).min(height - 1));
            assert_eq!(*value, planes[y * width + x], "light at {x}, {y}");
        }
        for (i, value) in colors.chunks_exact(2).enumerate() {
            let (x, y) = ((i % 32).min(width / 2 - 1), (i / 32).min(height / 2 - 1));
            let first = (height + y) * width + x * 2;
            assert_eq!(value, &planes[first..first + 2], "colors at {x}, {y}");
        }
        // Read as red, green and blue.
        let pairs = screen.chunks_exact(4).zip(pixels.chunks_exact(4));
        for (made, pixel) in pairs {
            assert_eq!([made[2], made[1], made[0]], pixel[..3]);
        }
    }
}
