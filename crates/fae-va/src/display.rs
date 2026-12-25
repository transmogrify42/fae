//! The driver of a GPU.

use crate::sys::*;
use libloading::Library;
use std::ffi::{CStr, c_int, c_void};
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::path::Path;
use std::ptr::null_mut;
use std::sync::Arc;

/// A driver that has started.
pub struct Display {
    pub va: Va,
    pub display: VADisplay,
    // The driver uses it until the end.
    _node: File,
}

// SAFETY: libva's functions may be called from any thread. The drivers lock what they share.
unsafe impl Send for Display {}
// SAFETY: as above.
unsafe impl Sync for Display {}

/// Calls a function of libva, and says what didn't work.
macro_rules! call {
    ($display:expr, $function:ident($($argument:expr),*), $what:expr) => {
        $display.check($display.va.$function($display.display, $($argument),*), $what)
    };
}
pub(crate) use call;

impl Display {
    /// Uses the GPU that has this file in /dev/dri.
    pub fn open(render_node: &Path) -> Result<Arc<Self>, String> {
        let node = OpenOptions::new().read(true).write(true).open(render_node);
        let node = node.map_err(|reason| format!("Can't open the GPU: {reason}"))?;
        // SAFETY: loading these libraries only runs their initializers. The signature is that of
        // va_drm.h, and the file stays open for as long as the display.
        let (va, display) = unsafe {
            let va = Va::new("libva.so.2").map_err(|_| "libva isn't installed")?;
            let drm = Library::new("libva-drm.so.2").map_err(|_| "libva-drm isn't installed")?;
            let open = drm.get::<unsafe extern "C" fn(c_int) -> VADisplay>(c"vaGetDisplayDRM");
            let open = open.map_err(|_| "libva-drm is too old")?;
            let display = open(node.as_raw_fd());
            // Drivers may leave threads behind, so this is never unloaded.
            std::mem::forget(drm);
            (va, display)
        };
        if display.is_null() {
            return Err("VA-API doesn't know this GPU".into());
        }
        let opened = Self {
            va,
            display,
            _node: node,
        };
        // SAFETY: the display was just made. Without functions, libva writes no messages.
        unsafe {
            opened.va.vaSetInfoCallback(display, None, null_mut());
            opened.va.vaSetErrorCallback(display, None, null_mut());
            let (mut major, mut minor) = (0, 0);
            call!(
                opened,
                vaInitialize(&mut major, &mut minor),
                "start the GPU's driver for video"
            )?;
        }
        Ok(Arc::new(opened))
    }

    pub fn check(&self, status: VAStatus, what: &str) -> Result<(), String> {
        if status as u32 == VA_STATUS_SUCCESS {
            return Ok(());
        }
        // SAFETY: libva returns a static text for every number.
        let reason = unsafe { CStr::from_ptr(self.va.vaErrorStr(status)) };
        Err(format!("Can't {what}: {}", reason.to_string_lossy()))
    }

    /// Asks for an attribute of an encoder. None if the driver doesn't have it.
    pub fn attribute(
        &self,
        profile: VAProfile,
        entrypoint: VAEntrypoint,
        kind: VAConfigAttribType,
    ) -> Option<u32> {
        let mut attribute = VAConfigAttrib {
            type_: kind,
            value: VA_ATTRIB_NOT_SUPPORTED,
        };
        // SAFETY: there is exactly one attribute.
        let asked = unsafe {
            call!(
                self,
                vaGetConfigAttributes(profile, entrypoint, &mut attribute, 1),
                "ask the driver"
            )
        };
        let value = attribute.value;
        (asked.is_ok() && value != VA_ATTRIB_NOT_SUPPORTED).then_some(value)
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        // SAFETY: everything that was made with it holds it, so nothing is left.
        unsafe { self.va.vaTerminate(self.display) };
    }
}

/// Memory of the driver for one kind of data.
pub struct Buffer {
    display: Arc<Display>,
    pub id: VABufferID,
}

impl Buffer {
    /// Copies what `data` has. The driver decides how to read it by its kind.
    pub fn new<T>(
        display: &Arc<Display>,
        context: VAContextID,
        kind: VABufferType,
        data: &[T],
    ) -> Result<Self, String> {
        let size = size_of_val(data);
        let start = data.as_ptr().cast_mut().cast();
        // SAFETY: the driver only reads that many bytes from there.
        unsafe { Self::with(display, context, kind, size, start) }
    }

    /// Memory for an encoded picture.
    pub fn for_video(
        display: &Arc<Display>,
        context: VAContextID,
        size: usize,
    ) -> Result<Self, String> {
        // SAFETY: without data, the driver copies nothing.
        unsafe { Self::with(display, context, VAEncCodedBufferType, size, null_mut()) }
    }

    /// # Safety
    /// `data` has to be null or that many bytes.
    unsafe fn with(
        display: &Arc<Display>,
        context: VAContextID,
        kind: VABufferType,
        size: usize,
        data: *mut c_void,
    ) -> Result<Self, String> {
        let mut id = VA_INVALID_ID;
        // SAFETY: guaranteed by the caller.
        unsafe {
            call!(
                display,
                vaCreateBuffer(context, kind, size as u32, 1, data, &mut id),
                "allocate memory on the GPU"
            )?;
        }
        Ok(Self {
            display: display.clone(),
            id,
        })
    }

    /// Adds what the encoder has written.
    pub fn read(&self, data: &mut Vec<u8>) -> Result<(), String> {
        let display = &self.display;
        let mut start = null_mut();
        // SAFETY: only buffers from `for_video` are read. They are a list of parts, whose memory
        // is valid until `vaUnmapBuffer`.
        unsafe {
            call!(display, vaMapBuffer(self.id, &mut start), "read the video")?;
            let mut next = start.cast::<VACodedBufferSegment>();
            let mut is_cut = false;
            while let Some(part) = next.as_ref() {
                is_cut |= part.status & VA_CODED_BUF_STATUS_SLICE_OVERFLOW_MASK != 0;
                let bytes = part.buf.cast_const().cast();
                data.extend_from_slice(std::slice::from_raw_parts(bytes, part.size as usize));
                next = part.next.cast();
            }
            call!(display, vaUnmapBuffer(self.id), "read the video")?;
            if is_cut {
                return Err("A picture was too large for the encoder".into());
            }
        }
        Ok(())
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: it was made with this display and is not used again.
        unsafe {
            self.display
                .va
                .vaDestroyBuffer(self.display.display, self.id)
        };
    }
}
