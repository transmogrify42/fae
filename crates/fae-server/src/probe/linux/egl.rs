//! Asks EGL which GPUs apps can render on, with no monitor or display server.

use super::super::Rendering;
use super::string;
use libloading::Library;
use std::ffi::{CStr, c_char, c_void};
use std::ptr::{null, null_mut};

// Values from the Khronos EGL and OpenGL ES headers.
const EGL_NONE: i32 = 0x3038;
const EGL_EXTENSIONS: i32 = 0x3055;
const EGL_OPENGL_ES_API: u32 = 0x30A0;
const EGL_CONTEXT_CLIENT_VERSION: i32 = 0x3098;
const EGL_PLATFORM_DEVICE_EXT: u32 = 0x313F;
const EGL_DRM_RENDER_NODE_FILE_EXT: i32 = 0x3377;
const GL_RENDERER: u32 = 0x1F01;

type Handle = *mut c_void;
type GetProcAddress = unsafe extern "C" fn(*const c_char) -> Option<unsafe extern "C" fn()>;
type QueryDevices = unsafe extern "C" fn(i32, *mut Handle, *mut i32) -> u32;
type QueryDeviceString = unsafe extern "C" fn(Handle, i32) -> *const c_char;
type GetPlatformDisplay = unsafe extern "C" fn(u32, Handle, *const i32) -> Handle;
type Initialize = unsafe extern "C" fn(Handle, *mut i32, *mut i32) -> u32;
type Terminate = unsafe extern "C" fn(Handle) -> u32;
type BindApi = unsafe extern "C" fn(u32) -> u32;
type CreateContext = unsafe extern "C" fn(Handle, Handle, Handle, *const i32) -> Handle;
type MakeCurrent = unsafe extern "C" fn(Handle, Handle, Handle, Handle) -> u32;
type DestroyContext = unsafe extern "C" fn(Handle, Handle) -> u32;
type GetString = unsafe extern "C" fn(u32) -> *const u8;

pub struct Device {
    pub render_node: Option<String>,
    pub rendering: Rendering,
}

struct Egl {
    query_devices: QueryDevices,
    query_device_string: QueryDeviceString,
    get_platform_display: GetPlatformDisplay,
    initialize: Initialize,
    terminate: Terminate,
    bind_api: BindApi,
    create_context: CreateContext,
    make_current: MakeCurrent,
    destroy_context: DestroyContext,
    get_string: GetString,
}

/// Every device EGL offers, with the renderer apps would get on it.
pub fn renderers() -> Result<Vec<Device>, String> {
    let egl = Egl::load()?;
    let mut count = 0;
    // SAFETY: a null list asks only for the count.
    if unsafe { (egl.query_devices)(0, null_mut(), &mut count) } == 0 {
        return Err("EGL could not list its devices".into());
    }
    let mut devices = vec![null_mut(); usize::try_from(count).unwrap_or(0)];
    // SAFETY: the list has room for `count` devices.
    if unsafe { (egl.query_devices)(count, devices.as_mut_ptr(), &mut count) } == 0 {
        return Err("EGL could not list its devices".into());
    }
    devices.truncate(usize::try_from(count).unwrap_or(0));
    Ok(devices.into_iter().map(|d| egl.describe(d)).collect())
}

impl Egl {
    fn load() -> Result<Self, String> {
        // SAFETY: loading libEGL runs its initializers, as for any app that uses it.
        let library =
            unsafe { Library::new("libEGL.so.1") }.map_err(|_| "libEGL.so.1 is not installed")?;
        // SAFETY: the EGL specification gives this signature.
        let get_proc_address = *unsafe { library.get::<GetProcAddress>(c"eglGetProcAddress") }
            .map_err(|_| "libEGL.so.1 has no eglGetProcAddress")?;
        // Drivers may leave threads or exit handlers behind, so never unload them.
        std::mem::forget(library);

        /// Looks up a function and gives it its type.
        macro_rules! function {
            ($name:literal as $type:ty) => {{
                // SAFETY: the name ends with a zero byte.
                let found = unsafe { get_proc_address($name.as_ptr()) }
                    .ok_or_else(|| format!("EGL does not offer {}", display($name)))?;
                // SAFETY: each type below is the signature in the EGL or OpenGL ES
                // specification for this name.
                unsafe { std::mem::transmute::<unsafe extern "C" fn(), $type>(found) }
            }};
        }
        Ok(Self {
            query_devices: function!(c"eglQueryDevicesEXT" as QueryDevices),
            query_device_string: function!(c"eglQueryDeviceStringEXT" as QueryDeviceString),
            get_platform_display: function!(c"eglGetPlatformDisplayEXT" as GetPlatformDisplay),
            initialize: function!(c"eglInitialize" as Initialize),
            terminate: function!(c"eglTerminate" as Terminate),
            bind_api: function!(c"eglBindAPI" as BindApi),
            create_context: function!(c"eglCreateContext" as CreateContext),
            make_current: function!(c"eglMakeCurrent" as MakeCurrent),
            destroy_context: function!(c"eglDestroyContext" as DestroyContext),
            get_string: function!(c"glGetString" as GetString),
        })
    }

    fn describe(&self, device: Handle) -> Device {
        // SAFETY: the device came from EGL, and every device has an extension list.
        let extensions = unsafe { string((self.query_device_string)(device, EGL_EXTENSIONS)) }
            .unwrap_or_default();
        let render_node = has(&extensions, "EGL_EXT_device_drm_render_node")
            .then(|| {
                // SAFETY: the extension that defines this name is present.
                unsafe {
                    string((self.query_device_string)(
                        device,
                        EGL_DRM_RENDER_NODE_FILE_EXT,
                    ))
                }
            })
            .flatten();
        let rendering = match self.renderer(device) {
            Ok(renderer) => classify(renderer, &extensions),
            Err(reason) => Rendering::Unavailable { reason },
        };
        Device {
            render_node,
            rendering,
        }
    }

    /// Creates a context with no window and reads the renderer's name.
    fn renderer(&self, device: Handle) -> Result<String, String> {
        // SAFETY: the calls follow the order EGL requires, use only handles that EGL
        // returned, and release what they create.
        unsafe {
            let display = (self.get_platform_display)(EGL_PLATFORM_DEVICE_EXT, device, null());
            if display.is_null() {
                return Err("EGL has no display for this GPU".into());
            }
            if (self.initialize)(display, null_mut(), null_mut()) == 0 {
                return Err("the EGL driver did not start".into());
            }
            let attributes = [EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE];
            let mut result = Err("EGL could not create a rendering context".into());
            if (self.bind_api)(EGL_OPENGL_ES_API) != 0 {
                let context =
                    (self.create_context)(display, null_mut(), null_mut(), attributes.as_ptr());
                if !context.is_null() {
                    if (self.make_current)(display, null_mut(), null_mut(), context) != 0 {
                        result = string((self.get_string)(GL_RENDERER).cast())
                            .ok_or_else(|| "the driver gave no renderer name".into());
                        (self.make_current)(display, null_mut(), null_mut(), null_mut());
                    }
                    (self.destroy_context)(display, context);
                }
            }
            (self.terminate)(display);
            result
        }
    }
}

fn display(name: &CStr) -> std::borrow::Cow<'_, str> {
    name.to_string_lossy()
}

fn has(extensions: &str, name: &str) -> bool {
    extensions.split(' ').any(|e| e == name)
}

fn classify(renderer: String, device_extensions: &str) -> Rendering {
    let lower = renderer.to_lowercase();
    let software = has(device_extensions, "EGL_MESA_device_software")
        || ["llvmpipe", "softpipe", "swrast", "swiftshader"]
            .iter()
            .any(|name| lower.contains(name));
    if software {
        Rendering::Software { renderer }
    } else {
        Rendering::Hardware { renderer }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn software_renderers_are_never_called_hardware() {
        for name in ["llvmpipe (LLVM 19.1, 256 bits)", "Google SwiftShader"] {
            assert!(matches!(
                classify(name.into(), ""),
                Rendering::Software { .. }
            ));
        }
        assert!(matches!(
            classify("anything".into(), "EGL_X EGL_MESA_device_software"),
            Rendering::Software { .. }
        ));
        assert!(matches!(
            classify("Tesla T4/PCIe/SSE2".into(), "EGL_EXT_device_drm"),
            Rendering::Hardware { .. }
        ));
    }

    /// Runs the real EGL calls wherever this test runs, with or without a GPU.
    #[test]
    fn asking_the_installed_egl_never_crashes() {
        match renderers() {
            Ok(devices) => {
                for device in devices {
                    println!("{:?} {:?}", device.render_node, device.rendering);
                }
            }
            Err(reason) => println!("no EGL: {reason}"),
        }
    }
}
