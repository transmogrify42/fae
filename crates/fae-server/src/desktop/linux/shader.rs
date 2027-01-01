//! Works on pictures of the desktop with the GPU.

use super::Size;
use super::converting::SIDE;
use smithay::backend::renderer::gles::ffi::{self, Gles2, types::GLuint};
use std::ffi::{CStr, CString};
use std::ptr::null;

/// One triangle that covers everything.
const VERTEX: &CStr = c"#version 300 es
void main() {
    vec2 corner = vec2(gl_VertexID % 2, gl_VertexID / 2);
    gl_Position = vec4(corner * 4.0 - 1.0, 0.0, 1.0);
}";

/// A small program that makes one texture from others.
///
/// All its functions need the OpenGL context that it was made with to be current. It isn't
/// freed until that ends or `delete` is called.
pub struct Shader {
    program: GLuint,
    target: GLuint,
    /// The texture that was made for the result, if it isn't someone else's.
    own: GLuint,
    /// The result. Black at first.
    pub texture: GLuint,
    /// Of the desktop.
    size: Size,
    /// Of the result.
    pub width: i32,
    pub height: i32,
}

/// Everything that is needed from a picture.
///
/// The same rules apply as for each `Shader`.
pub struct Shaders {
    /// BT.709 color with limited range, with one byte per pixel: a Y for each pixel, and
    /// below that a U and a V for every four pixels.
    pub planes: Shader,
    /// One byte for each block, from the top left. It isn't zero where the picture differs
    /// from the one before.
    pub changed: Shader,
    /// The picture itself. Each pixel is blue, green, red and an unused byte.
    pub stored: Shader,
}

impl Shaders {
    /// # Safety
    /// `gl` has to belong to the current context.
    pub unsafe fn new(gl: &Gles2, size: Size) -> Result<Self, String> {
        let (width, height) = (i32::from(size.width), i32::from(size.height));
        let side = SIDE as i32;
        let (across, down) = ((width + side - 1) / side, (height + side - 1) / side);
        let planes = include_str!("planes.frag");
        let changed = include_str!("changed.frag");
        let stored = include_str!("stored.frag");
        // SAFETY: guaranteed by the caller.
        unsafe {
            let planes = Shader::new(gl, planes, ffi::R8, size, (width, height * 3 / 2))?;
            let changed = Shader::new(gl, changed, ffi::R8, size, (across, down))
                .inspect_err(|_| planes.delete(gl))?;
            let stored =
                Shader::new(gl, stored, ffi::RGBA8, size, (width, height)).inspect_err(|_| {
                    planes.delete(gl);
                    changed.delete(gl);
                })?;
            Ok(Self {
                planes,
                changed,
                stored,
            })
        }
    }

    /// Works on this texture, which has the desktop's size.
    ///
    /// # Safety
    /// `gl` has to belong to the context that this was made with, and it has to be current.
    pub unsafe fn draw(&self, gl: &Gles2, picture: GLuint) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            self.planes.draw(gl, &[(c"picture", picture)]);
            let both = [(c"picture", picture), (c"last", self.stored.texture)];
            self.changed.draw(gl, &both);
            self.stored.draw(gl, &[(c"picture", picture)]);
        }
    }

    /// # Safety
    /// As for `draw`. It can't be used after this.
    pub unsafe fn delete(&self, gl: &Gles2) {
        for shader in [&self.planes, &self.changed, &self.stored] {
            // SAFETY: guaranteed by the caller.
            unsafe { shader.delete(gl) };
        }
    }
}

impl Shader {
    /// `format` and the last two numbers are the result's.
    unsafe fn new(
        gl: &Gles2,
        source: &str,
        format: GLuint,
        size: Size,
        (width, height): (i32, i32),
    ) -> Result<Self, String> {
        let mut texture = 0;
        // SAFETY: guaranteed by the caller. What was bound is unbound again.
        unsafe {
            gl.GenTextures(1, &mut texture);
            gl.BindTexture(ffi::TEXTURE_2D, texture);
            gl.TexStorage2D(ffi::TEXTURE_2D, 1, format, width, height);
            gl.BindTexture(ffi::TEXTURE_2D, 0);
            let made = Self::onto(gl, source, texture, size, (width, height));
            match made {
                Ok(shader) => Ok(Self {
                    own: texture,
                    ..shader
                }),
                Err(reason) => {
                    gl.DeleteTextures(1, &texture);
                    Err(reason)
                }
            }
        }
    }

    /// The same with a texture for the result, which has to exist for as long as this. The last
    /// two numbers are its size.
    ///
    /// # Safety
    /// As for `Shaders::new`.
    pub unsafe fn onto(
        gl: &Gles2,
        source: &str,
        texture: GLuint,
        size: Size,
        (width, height): (i32, i32),
    ) -> Result<Self, String> {
        let mut shader = Self {
            program: 0,
            target: 0,
            own: 0,
            texture,
            size,
            width,
            height,
        };
        let source = CString::new(source).expect("no file has a zero byte");
        // SAFETY: guaranteed by the caller. All pointers are to live values, and what was
        // bound is unbound again, as the renderer expects.
        unsafe {
            shader.program = gl.CreateProgram();
            for (kind, source) in [
                (ffi::VERTEX_SHADER, VERTEX),
                (ffi::FRAGMENT_SHADER, source.as_c_str()),
            ] {
                let part = gl.CreateShader(kind);
                gl.ShaderSource(part, 1, &source.as_ptr(), null());
                gl.CompileShader(part);
                gl.AttachShader(shader.program, part);
                // It stays until the program is gone.
                gl.DeleteShader(part);
            }
            gl.LinkProgram(shader.program);
            let mut works = 0;
            gl.GetProgramiv(shader.program, ffi::LINK_STATUS, &mut works);

            gl.GenFramebuffers(1, &mut shader.target);
            gl.BindFramebuffer(ffi::FRAMEBUFFER, shader.target);
            gl.FramebufferTexture2D(
                ffi::FRAMEBUFFER,
                ffi::COLOR_ATTACHMENT0,
                ffi::TEXTURE_2D,
                shader.texture,
                0,
            );
            let complete = gl.CheckFramebufferStatus(ffi::FRAMEBUFFER);
            if complete == ffi::FRAMEBUFFER_COMPLETE {
                gl.Disable(ffi::SCISSOR_TEST);
                gl.ClearColor(0.0, 0.0, 0.0, 1.0);
                gl.Clear(ffi::COLOR_BUFFER_BIT);
            }
            gl.BindFramebuffer(ffi::FRAMEBUFFER, 0);
            if works == 0 || complete != ffi::FRAMEBUFFER_COMPLETE {
                shader.delete(gl);
                return Err("OpenGL can't prepare pictures on this GPU".into());
            }
        }
        Ok(shader)
    }

    /// Gives the program these textures under these names.
    ///
    /// # Safety
    /// As for `Shaders::draw`.
    pub unsafe fn draw(&self, gl: &Gles2, textures: &[(&CStr, GLuint)]) {
        // SAFETY: guaranteed by the caller. The renderer turns blending and clipping on
        // again when it needs them.
        unsafe {
            gl.BindFramebuffer(ffi::FRAMEBUFFER, self.target);
            gl.Viewport(0, 0, self.width, self.height);
            gl.Disable(ffi::BLEND);
            gl.Disable(ffi::SCISSOR_TEST);
            gl.UseProgram(self.program);
            let place = |name: &CStr| gl.GetUniformLocation(self.program, name.as_ptr());
            for (unit, (name, texture)) in (0_u16..).zip(textures) {
                gl.ActiveTexture(ffi::TEXTURE0 + GLuint::from(unit));
                gl.BindTexture(ffi::TEXTURE_2D, *texture);
                // By default OpenGL expects smaller copies of the picture too, and without
                // them it is black.
                let nearest = ffi::NEAREST as i32;
                gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_MIN_FILTER, nearest);
                gl.Uniform1i(place(name), unit.into());
            }
            let (width, height) = (self.size.width.into(), self.size.height.into());
            gl.Uniform2i(place(c"size"), width, height);
            gl.DrawArrays(ffi::TRIANGLES, 0, 3);
            // The first one last, because the renderer expects that to be active.
            for unit in (0..textures.len()).rev() {
                gl.ActiveTexture(ffi::TEXTURE0 + unit as GLuint);
                gl.BindTexture(ffi::TEXTURE_2D, 0);
            }
            gl.UseProgram(0);
            gl.BindFramebuffer(ffi::FRAMEBUFFER, 0);
        }
    }

    /// Copies the result, with this many values for each pixel. Waits until it is drawn.
    ///
    /// # Safety
    /// As for `Shaders::draw`.
    pub unsafe fn read(&self, gl: &Gles2, values: usize, result: &mut [u8]) {
        // The only kind that every OpenGL can read.
        let mut pixels = vec![0_u8; (self.width * self.height * 4) as usize];
        // SAFETY: guaranteed by the caller, and there is room for all pixels.
        unsafe {
            gl.BindFramebuffer(ffi::FRAMEBUFFER, self.target);
            let to = pixels.as_mut_ptr().cast();
            let (width, height) = (self.width, self.height);
            gl.ReadPixels(0, 0, width, height, ffi::RGBA, ffi::UNSIGNED_BYTE, to);
            gl.BindFramebuffer(ffi::FRAMEBUFFER, 0);
        }
        for (result, pixel) in result
            .chunks_exact_mut(values)
            .zip(pixels.as_chunks::<4>().0)
        {
            result.copy_from_slice(&pixel[..values]);
        }
    }

    /// # Safety
    /// As for `Shaders::draw`. It can't be used after this.
    pub unsafe fn delete(&self, gl: &Gles2) {
        // SAFETY: guaranteed by the caller. OpenGL ignores what wasn't created.
        unsafe {
            gl.DeleteProgram(self.program);
            gl.DeleteFramebuffers(1, &self.target);
            gl.DeleteTextures(1, &self.own);
        }
    }
}
