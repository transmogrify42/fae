//! Converts pictures on the GPU to the color that video uses.

use smithay::backend::renderer::gles::ffi::{self, Gles2, types::GLuint};
use std::ffi::CStr;
use std::ptr::null;

/// One triangle that covers everything.
const VERTEX: &CStr = c"#version 300 es
void main() {
    vec2 corner = vec2(gl_VertexID % 2, gl_VertexID / 2);
    gl_Position = vec4(corner * 4.0 - 1.0, 0.0, 1.0);
}";

/// A picture in BT.709 color with limited range, as a texture with one byte per pixel: a Y
/// for each pixel, and below that a U and a V for every four pixels.
///
/// All its functions need the OpenGL context that it was made with to be current. It isn't
/// freed until that ends or `delete` is called.
pub struct Planes {
    program: GLuint,
    target: GLuint,
    pub texture: GLuint,
    /// Of the picture, not the texture.
    width: i32,
    height: i32,
}

impl Planes {
    /// # Safety
    /// `gl` has to belong to the current context.
    pub unsafe fn new(gl: &Gles2, width: i32, height: i32) -> Result<Self, String> {
        let mut planes = Self {
            program: 0,
            target: 0,
            texture: 0,
            width,
            height,
        };
        // SAFETY: guaranteed by the caller. All pointers are to live values, and what was
        // bound is unbound again, as the renderer expects.
        unsafe {
            planes.program = gl.CreateProgram();
            let fragment = concat!(include_str!("planes.frag"), "\0");
            let fragment = CStr::from_bytes_with_nul(fragment.as_bytes());
            let fragment = fragment.expect("the file has no zero byte");
            for (kind, source) in [
                (ffi::VERTEX_SHADER, VERTEX),
                (ffi::FRAGMENT_SHADER, fragment),
            ] {
                let shader = gl.CreateShader(kind);
                gl.ShaderSource(shader, 1, &source.as_ptr(), null());
                gl.CompileShader(shader);
                gl.AttachShader(planes.program, shader);
                // It stays until the program is gone.
                gl.DeleteShader(shader);
            }
            gl.LinkProgram(planes.program);
            let mut works = 0;
            gl.GetProgramiv(planes.program, ffi::LINK_STATUS, &mut works);

            gl.GenTextures(1, &mut planes.texture);
            gl.BindTexture(ffi::TEXTURE_2D, planes.texture);
            gl.TexStorage2D(ffi::TEXTURE_2D, 1, ffi::R8, width, height * 3 / 2);
            gl.BindTexture(ffi::TEXTURE_2D, 0);
            gl.GenFramebuffers(1, &mut planes.target);
            gl.BindFramebuffer(ffi::FRAMEBUFFER, planes.target);
            gl.FramebufferTexture2D(
                ffi::FRAMEBUFFER,
                ffi::COLOR_ATTACHMENT0,
                ffi::TEXTURE_2D,
                planes.texture,
                0,
            );
            let complete = gl.CheckFramebufferStatus(ffi::FRAMEBUFFER);
            gl.BindFramebuffer(ffi::FRAMEBUFFER, 0);
            if works == 0 || complete != ffi::FRAMEBUFFER_COMPLETE {
                planes.delete(gl);
                return Err("OpenGL can't convert color on this GPU".into());
            }
        }
        Ok(planes)
    }

    /// Converts this texture, which has the same size.
    ///
    /// # Safety
    /// `gl` has to belong to the context that this was made with, and it has to be current.
    pub unsafe fn draw(&self, gl: &Gles2, picture: GLuint) {
        // SAFETY: guaranteed by the caller. The renderer turns blending and clipping on
        // again when it needs them.
        unsafe {
            gl.BindFramebuffer(ffi::FRAMEBUFFER, self.target);
            gl.Viewport(0, 0, self.width, self.height * 3 / 2);
            gl.Disable(ffi::BLEND);
            gl.Disable(ffi::SCISSOR_TEST);
            gl.UseProgram(self.program);
            gl.ActiveTexture(ffi::TEXTURE0);
            gl.BindTexture(ffi::TEXTURE_2D, picture);
            // By default OpenGL expects smaller copies of the picture too, and without them
            // it is black.
            let nearest = ffi::NEAREST as i32;
            gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_MIN_FILTER, nearest);
            let place = |name: &CStr| gl.GetUniformLocation(self.program, name.as_ptr());
            gl.Uniform1i(place(c"picture"), 0);
            gl.Uniform2i(place(c"size"), self.width, self.height);
            gl.DrawArrays(ffi::TRIANGLES, 0, 3);
            gl.BindTexture(ffi::TEXTURE_2D, 0);
            gl.UseProgram(0);
            gl.BindFramebuffer(ffi::FRAMEBUFFER, 0);
        }
    }

    /// # Safety
    /// As for `draw`. It can't be used after this.
    pub unsafe fn delete(&self, gl: &Gles2) {
        // SAFETY: guaranteed by the caller. OpenGL ignores what wasn't created.
        unsafe {
            gl.DeleteProgram(self.program);
            gl.DeleteFramebuffers(1, &self.target);
            gl.DeleteTextures(1, &self.texture);
        }
    }
}
