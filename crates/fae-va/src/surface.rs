//! Pictures in the encoder's memory. OpenGL can draw there.

use crate::display::{Display, call};
use crate::sys::*;
use std::ops::Range;
use std::os::fd::{FromRawFd, OwnedFd};
use std::ptr::null_mut;
use std::sync::Arc;

pub struct Surface {
    display: Arc<Display>,
    pub(crate) id: VASurfaceID,
    pub width: u16,
    pub height: u16,
}

/// A part of a picture, as OpenGL can use it.
pub struct Plane {
    /// The kind of its pixels, as in drm_fourcc.h.
    pub format: u32,
    /// How the driver arranges them.
    pub modifier: u64,
    pub memory: OwnedFd,
    /// Where it starts, and how far its rows are apart.
    pub offset: u32,
    pub pitch: u32,
}

impl Surface {
    /// For the encoder: a Y for each pixel, and a U and a V for every four.
    pub fn video(display: &Arc<Display>, width: u16, height: u16) -> Result<Self, String> {
        let hint = VA_SURFACE_ATTRIB_USAGE_HINT_ENCODER;
        let (kind, format) = (VA_RT_FORMAT_YUV420, VA_FOURCC_NV12);
        Self::new(display, width, height, kind, format, hint)
    }

    /// For reading: each pixel is blue, green, red and an unused byte.
    pub fn screen(display: &Arc<Display>, width: u16, height: u16) -> Result<Self, String> {
        let hint = VA_SURFACE_ATTRIB_USAGE_HINT_GENERIC;
        let (kind, format) = (VA_RT_FORMAT_RGB32, VA_FOURCC_BGRX);
        Self::new(display, width, height, kind, format, hint)
    }

    fn new(
        display: &Arc<Display>,
        width: u16,
        height: u16,
        kind: u32,
        format: u32,
        hint: u32,
    ) -> Result<Self, String> {
        let attribute = |type_, value: u32| VASurfaceAttrib {
            type_,
            flags: VA_SURFACE_ATTRIB_SETTABLE,
            value: VAGenericValue {
                type_: VAGenericValueTypeInteger,
                value: _VAGenericValue__bindgen_ty_1 { i: value as i32 },
            },
        };
        let mut attributes = [
            attribute(VASurfaceAttribPixelFormat, format),
            attribute(VASurfaceAttribUsageHint, hint),
        ];
        let mut id = VA_INVALID_SURFACE;
        // SAFETY: there is room for one surface, and there are two attributes.
        unsafe {
            call!(
                display,
                vaCreateSurfaces(
                    kind,
                    width.into(),
                    height.into(),
                    &mut id,
                    1,
                    attributes.as_mut_ptr(),
                    2
                ),
                "allocate a picture on the GPU"
            )?;
        }
        Ok(Self {
            display: display.clone(),
            id,
            width,
            height,
        })
    }

    /// Its parts, for drawing there. They stay valid after the surface is gone.
    pub fn planes(&self) -> Result<Vec<Plane>, String> {
        let mut found = VADRMPRIMESurfaceDescriptor::default();
        let access = VA_EXPORT_SURFACE_READ_WRITE | VA_EXPORT_SURFACE_SEPARATE_LAYERS;
        let kind = VA_SURFACE_ATTRIB_MEM_TYPE_DRM_PRIME_2;
        // SAFETY: this is the structure for that kind of memory.
        let objects: Vec<OwnedFd> = unsafe {
            let start = (&raw mut found).cast();
            call!(
                self.display,
                vaExportSurfaceHandle(self.id, kind, access, start),
                "share a picture with OpenGL"
            )?;
            // They belong to the caller now.
            let objects = found.objects.iter().take(found.num_objects as usize);
            objects
                .map(|object| OwnedFd::from_raw_fd(object.fd))
                .collect()
        };
        let layers = found.layers.iter().take(found.num_layers as usize);
        let plane = |layer: &_VADRMPRIMESurfaceDescriptor__bindgen_ty_2| {
            let object = layer.object_index[0] as usize;
            let memory = objects
                .get(object)
                .ok_or("The driver shares a picture without its memory")?;
            if layer.num_planes != 1 {
                return Err("The driver shares pictures in a way that Fae can't use".into());
            }
            Ok(Plane {
                format: layer.drm_format,
                modifier: found.objects[object].drm_format_modifier,
                memory: memory.try_clone().map_err(|reason| reason.to_string())?,
                offset: layer.offset[0],
                pitch: layer.pitch[0],
            })
        };
        layers.map(plane).collect()
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: it was made with this display and is not used again.
        unsafe {
            let display = &self.display;
            display
                .va
                .vaDestroySurfaces(display.display, &mut self.id, 1);
        }
    }
}

/// Copies pictures from `Surface::screen` to the CPU.
pub struct Reader {
    display: Arc<Display>,
    image: VAImage,
}

impl Reader {
    pub fn new(display: &Arc<Display>, width: u16, height: u16) -> Result<Self, String> {
        let mut format = VAImageFormat {
            fourcc: VA_FOURCC_BGRX,
            byte_order: VA_LSB_FIRST,
            bits_per_pixel: 32,
            depth: 24,
            red_mask: 0x00ff_0000,
            green_mask: 0x0000_ff00,
            blue_mask: 0x0000_00ff,
            ..Default::default()
        };
        let mut image = VAImage::default();
        // SAFETY: both structures are filled in as va.h asks.
        unsafe {
            call!(
                display,
                vaCreateImage(&mut format, width.into(), height.into(), &mut image),
                "allocate memory for a picture"
            )?;
        }
        Ok(Self {
            display: display.clone(),
            image,
        })
    }

    /// Copies these rows, without gaps between them. Waits until the picture is drawn.
    pub fn read(
        &self,
        surface: &Surface,
        rows: Range<usize>,
        pixels: &mut [u8],
    ) -> Result<(), String> {
        let image = &self.image;
        let line = usize::from(image.width) * 4;
        let fits = rows.end <= image.height.into() && pixels.len() == rows.len() * line;
        assert!(fits && (surface.width, surface.height) == (image.width, image.height));
        if rows.is_empty() {
            return Ok(());
        }
        let display = &self.display;
        // SAFETY: the rows are within both pictures. The driver's memory is valid until it is
        // unmapped, and has as many rows as were copied, from its start.
        unsafe {
            call!(
                display,
                vaGetImage(
                    surface.id,
                    0,
                    rows.start as i32,
                    image.width.into(),
                    rows.len() as u32,
                    image.image_id
                ),
                "copy a picture"
            )?;
            let mut start = null_mut();
            call!(
                display,
                vaMapBuffer(image.buf, &mut start),
                "read a picture"
            )?;
            let start = start.cast::<u8>().add(image.offsets[0] as usize);
            for (row, pixels) in pixels.chunks_exact_mut(line).enumerate() {
                let from = start.add(row * image.pitches[0] as usize);
                pixels.copy_from_slice(std::slice::from_raw_parts(from, line));
            }
            call!(display, vaUnmapBuffer(image.buf), "read a picture")
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // SAFETY: it was made with this display and is not used again.
        unsafe {
            let display = &self.display;
            display
                .va
                .vaDestroyImage(display.display, self.image.image_id);
        }
    }
}
