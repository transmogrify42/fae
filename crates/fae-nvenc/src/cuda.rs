//! Memory on the GPU, and the way there from OpenGL.

use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_ulonglong, c_void};
use std::ops::Range;
use std::ptr::{null, null_mut};
use std::sync::{Arc, OnceLock};

const SCHED_BLOCKING_SYNC: c_uint = 4;
const REGISTER_FLAGS_READ_ONLY: c_uint = 1;
const MEMORYTYPE_HOST: c_uint = 1;
const MEMORYTYPE_DEVICE: c_uint = 2;
const MEMORYTYPE_ARRAY: c_uint = 3;
const GL_TEXTURE_2D: c_uint = 0x0de1;

/// Contexts, graphics resources and arrays are all pointers to something of the driver's.
type Handle = *mut c_void;
type Address = c_ulonglong;

/// CUDA_MEMCPY2D: what to copy from where to where.
#[repr(C)]
struct Copy {
    from_x: usize,
    from_y: usize,
    from_type: c_uint,
    from_host: *const c_void,
    from_device: Address,
    from_array: Handle,
    from_pitch: usize,
    to_x: usize,
    to_y: usize,
    to_type: c_uint,
    to_host: *mut c_void,
    to_device: Address,
    to_array: Handle,
    to_pitch: usize,
    width: usize,
    height: usize,
}

const NOTHING: Copy = Copy {
    from_x: 0,
    from_y: 0,
    from_type: 0,
    from_host: null(),
    from_device: 0,
    from_array: null_mut(),
    from_pitch: 0,
    to_x: 0,
    to_y: 0,
    to_type: 0,
    to_host: null_mut(),
    to_device: 0,
    to_array: null_mut(),
    to_pitch: 0,
    width: 0,
    height: 0,
};

pub(crate) fn missing(error: libloading::Error) -> String {
    format!("NVIDIA's driver is missing a function: {error}")
}

macro_rules! functions {
    ($($field:ident($($argument:ty),*) = $name:literal;)*) => {
        struct Functions {
            $($field: unsafe extern "C" fn($($argument),*) -> c_int,)*
        }

        impl Functions {
            fn load() -> Result<Self, String> {
                // SAFETY: loading the driver runs its initializers, as for any app that
                // uses it.
                let library = unsafe { Library::new("libcuda.so.1") }
                    .map_err(|_| "libcuda.so.1 is not installed")?;
                let functions = Self {
                    $($field: {
                        // SAFETY: the arguments are the ones that cuda.h has for this name.
                        *unsafe { library.get($name) }.map_err(missing)?
                    },)*
                };
                // The driver may leave threads or exit handlers behind, so never unload it.
                std::mem::forget(library);
                Ok(functions)
            }
        }
    };
}

functions! {
    init(c_uint) = c"cuInit";
    device_count(*mut c_int) = c"cuDeviceGetCount";
    device(*mut c_int, c_int) = c"cuDeviceGet";
    device_name(*mut c_char, c_int, c_int) = c"cuDeviceGetName";
    device_address(*mut c_char, c_int, c_int) = c"cuDeviceGetPCIBusId";
    device_at(*mut c_int, *const c_char) = c"cuDeviceGetByPCIBusId";
    create(*mut Handle, c_uint, c_int) = c"cuCtxCreate_v2";
    destroy(Handle) = c"cuCtxDestroy_v2";
    push(Handle) = c"cuCtxPushCurrent_v2";
    pop(*mut Handle) = c"cuCtxPopCurrent_v2";
    synchronize() = c"cuCtxSynchronize";
    allocate(*mut Address, *mut usize, usize, usize, c_uint) = c"cuMemAllocPitch_v2";
    free(Address) = c"cuMemFree_v2";
    copy(*const Copy) = c"cuMemcpy2D_v2";
    register(*mut Handle, c_uint, c_uint, c_uint) = c"cuGraphicsGLRegisterImage";
    unregister(Handle) = c"cuGraphicsUnregisterResource";
    map(c_uint, *mut Handle, Handle) = c"cuGraphicsMapResources";
    unmap(c_uint, *mut Handle, Handle) = c"cuGraphicsUnmapResources";
    mapped(*mut Handle, Handle, c_uint, c_uint) = c"cuGraphicsSubResourceGetMappedArray";
}

fn functions() -> Result<&'static Functions, String> {
    static LOADED: OnceLock<Result<Functions, String>> = OnceLock::new();
    let loaded = LOADED.get_or_init(|| {
        let functions = Functions::load()?;
        // SAFETY: any thread may call this, as often as it likes.
        check(unsafe { (functions.init)(0) }, "start")?;
        Ok(functions)
    });
    loaded.as_ref().map_err(Clone::clone)
}

fn check(status: c_int, task: &str) -> Result<(), String> {
    match status {
        0 => Ok(()),
        status => Err(format!("CUDA could not {task} (error {status})")),
    }
}

/// A GPU that CUDA can use.
#[derive(Debug, Clone)]
pub struct Device {
    pub name: String,
    /// In lower case, as Linux writes it.
    pub pci_address: String,
}

pub fn devices() -> Result<Vec<Device>, String> {
    let cuda = functions()?;
    let mut count = 0;
    // SAFETY: it writes one number.
    check(unsafe { (cuda.device_count)(&mut count) }, "list GPUs")?;
    let device = |index| {
        let (mut device, mut name, mut address) = (0, [0_u8; 256], [0_u8; 32]);
        // SAFETY: the texts are as long as the lengths passed with them.
        let failed = unsafe {
            (cuda.device)(&mut device, index) != 0
                || (cuda.device_name)(name.as_mut_ptr().cast(), 256, device) != 0
                || (cuda.device_address)(address.as_mut_ptr().cast(), 32, device) != 0
        };
        let text = |bytes: &[u8]| {
            let text = CStr::from_bytes_until_nul(bytes).unwrap_or_default();
            text.to_string_lossy().into_owned()
        };
        (!failed).then(|| Device {
            name: text(&name),
            pci_address: text(&address).to_lowercase(),
        })
    };
    Ok((0..count).filter_map(device).collect())
}

/// One user of a GPU. It owns the memory there.
pub struct Context {
    cuda: &'static Functions,
    raw: Handle,
}

// SAFETY: every use of a context first makes it the current one of the calling thread, and
// CUDA lets several threads do that at once.
unsafe impl Send for Context {}
// SAFETY: as above.
unsafe impl Sync for Context {}

impl Context {
    pub fn open(pci_address: &str) -> Result<Arc<Self>, String> {
        let cuda = functions()?;
        let address = CString::new(pci_address).map_err(|_| "That is no PCI address")?;
        let mut device = 0;
        // SAFETY: the address ends with a zero byte.
        let status = unsafe { (cuda.device_at)(&mut device, address.as_ptr()) };
        check(status, "find the GPU")?;
        let mut raw = null_mut();
        // SAFETY: CUDA has just returned this device.
        let status = unsafe { (cuda.create)(&mut raw, SCHED_BLOCKING_SYNC, device) };
        check(status, "use the GPU")?;
        // It is now current on this thread. `with` does that when it's needed.
        // SAFETY: that is the context that this takes away.
        unsafe { (cuda.pop)(&mut null_mut()) };
        Ok(Arc::new(Self { cuda, raw }))
    }

    /// Only for what outlives no context: the driver's encoder.
    pub(crate) fn raw(&self) -> Handle {
        self.raw
    }

    /// Runs `work` with this as the thread's current context.
    pub(crate) fn with<T>(&self, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        // SAFETY: the context lives until this is dropped.
        check(unsafe { (self.cuda.push)(self.raw) }, "use the GPU")?;
        let result = work();
        // SAFETY: it takes away what was just added.
        unsafe { (self.cuda.pop)(&mut null_mut()) };
        result
    }

    /// Allocates rows of bytes on the GPU.
    pub fn memory(self: &Arc<Self>, width: usize, height: usize) -> Result<Memory, String> {
        let (mut address, mut pitch) = (0, 0);
        self.with(|| {
            // SAFETY: it writes one address and one number.
            let status =
                unsafe { (self.cuda.allocate)(&mut address, &mut pitch, width, height, 16) };
            check(status, "allocate memory")
        })?;
        Ok(Memory {
            context: Arc::clone(self),
            address,
            pitch,
            width,
            height,
        })
    }

    /// Gives access to an OpenGL texture with rows of this many bytes.
    ///
    /// # Safety
    /// The texture's OpenGL context must be current on this thread, here and whenever the
    /// result is used or dropped. The texture must exist until then, with this size.
    pub unsafe fn texture(
        self: &Arc<Self>,
        name: u32,
        width: usize,
        height: usize,
    ) -> Result<Texture, String> {
        let mut raw = null_mut();
        self.with(|| {
            // SAFETY: guaranteed by the caller.
            let status = unsafe {
                (self.cuda.register)(&mut raw, name, GL_TEXTURE_2D, REGISTER_FLAGS_READ_ONLY)
            };
            check(status, "read from OpenGL")
        })?;
        Ok(Texture {
            context: Arc::clone(self),
            raw,
            width,
            height,
        })
    }

    /// Both sides have to be alive and as large as this says.
    fn copy(&self, copy: &Copy) -> Result<(), String> {
        // SAFETY: only this file can call it, and checks that before.
        self.with(|| check(unsafe { (self.cuda.copy)(copy) }, "copy a picture"))
    }

    /// Waits for everything that was started.
    pub(crate) fn finish(&self) -> Result<(), String> {
        // SAFETY: it only waits.
        self.with(|| check(unsafe { (self.cuda.synchronize)() }, "copy a picture"))
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: everything in it holds on to it, so nothing is left.
        unsafe { (self.cuda.destroy)(self.raw) };
    }
}

/// Rows of bytes on the GPU.
pub struct Memory {
    context: Arc<Context>,
    address: Address,
    pitch: usize,
    width: usize,
    height: usize,
}

impl Memory {
    pub(crate) fn address(&self) -> Address {
        self.address
    }

    /// How far apart rows start.
    pub(crate) fn pitch(&self) -> usize {
        self.pitch
    }

    /// Copies all of another one, which has the same size.
    pub fn copy_from(&mut self, other: &Self) -> Result<(), String> {
        assert!(Arc::ptr_eq(&self.context, &other.context), "another GPU");
        self.fill(other.width, other.height, |copy| {
            copy.from_type = MEMORYTYPE_DEVICE;
            copy.from_device = other.address;
            copy.from_pitch = other.pitch;
        })
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// Copies these rows off the GPU, without gaps between them.
    pub fn download(&self, rows: Range<usize>, bytes: &mut [u8]) -> Result<(), String> {
        self.download_part(0..self.width, rows, bytes)
    }

    /// Copies only these bytes of each of these rows, without gaps between them.
    pub(crate) fn download_part(
        &self,
        columns: Range<usize>,
        rows: Range<usize>,
        bytes: &mut [u8],
    ) -> Result<(), String> {
        assert!(rows.start <= rows.end && rows.end <= self.height);
        assert!(columns.start <= columns.end && columns.end <= self.width);
        assert_eq!(bytes.len(), columns.len() * rows.len());
        self.context.copy(&Copy {
            from_y: rows.start,
            from_type: MEMORYTYPE_DEVICE,
            from_device: self.address + columns.start as Address,
            from_pitch: self.pitch,
            to_type: MEMORYTYPE_HOST,
            to_host: bytes.as_mut_ptr().cast(),
            to_pitch: columns.len(),
            width: columns.len(),
            height: rows.len(),
            ..NOTHING
        })
    }

    #[cfg(test)]
    pub(crate) fn upload(&mut self, bytes: &[u8]) -> Result<(), String> {
        assert_eq!(bytes.len(), self.width * self.height);
        self.fill(self.width, self.height, |copy| {
            copy.from_type = MEMORYTYPE_HOST;
            copy.from_host = bytes.as_ptr().cast();
            copy.from_pitch = self.width;
        })
    }

    /// Copies from what `set_source` describes, which has this size.
    fn fill(
        &self,
        width: usize,
        height: usize,
        set_source: impl FnOnce(&mut Copy),
    ) -> Result<(), String> {
        assert_eq!((width, height), (self.width, self.height), "another size");
        let mut copy = Copy {
            to_type: MEMORYTYPE_DEVICE,
            to_device: self.address,
            to_pitch: self.pitch,
            width,
            height,
            ..NOTHING
        };
        set_source(&mut copy);
        self.context.copy(&copy)
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        let free = self.context.cuda.free;
        // SAFETY: it was allocated once and is freed once.
        let _ = self
            .context
            .with(|| check(unsafe { free(self.address) }, "free memory"));
    }
}

/// An OpenGL texture that CUDA can read.
pub struct Texture {
    context: Arc<Context>,
    raw: Handle,
    width: usize,
    height: usize,
}

impl Texture {
    /// Copies it to memory of the same size, once OpenGL has finished drawing it.
    pub fn copy_to(&mut self, memory: &mut Memory) -> Result<(), String> {
        assert!(Arc::ptr_eq(&self.context, &memory.context), "another GPU");
        let cuda = self.context.cuda;
        self.context.with(|| {
            // SAFETY: whoever made this keeps the texture and its OpenGL context usable. It
            // is mapped only in here.
            unsafe {
                let status = (cuda.map)(1, &mut self.raw, null_mut());
                check(status, "read from OpenGL")?;
                let mut array = null_mut();
                let status = (cuda.mapped)(&mut array, self.raw, 0, 0);
                let copied = check(status, "read from OpenGL").and_then(|()| {
                    memory.fill(self.width, self.height, |copy| {
                        copy.from_type = MEMORYTYPE_ARRAY;
                        copy.from_array = array;
                    })
                });
                let status = (cuda.unmap)(1, &mut self.raw, null_mut());
                copied.and(check(status, "read from OpenGL"))
            }
        })
    }
}

impl Drop for Texture {
    fn drop(&mut self) {
        let unregister = self.context.cuda.unregister;
        // SAFETY: whoever made this keeps the OpenGL context current for it.
        let _ = self
            .context
            .with(|| check(unsafe { unregister(self.raw) }, "leave OpenGL"));
    }
}

#[cfg(test)]
mod tests {
    /// Compared with what a C compiler gives for cuda.h.
    #[test]
    fn the_layout_matches_nvidias_header() {
        assert_eq!(size_of::<super::Copy>(), 128);
        assert_eq!(std::mem::offset_of!(super::Copy, to_pitch), 104);
    }
}
