//! The libraries that let Chrome decode video on NVIDIA GPUs. They have to be in one folder.
//! Chrome finds them there if LD_LIBRARY_PATH and LIBVA_DRIVERS_PATH name it and
//! LIBVA_DRIVER_NAME is "nvidia".

#![cfg(target_os = "linux")]

macro_rules! built {
    ($name:literal) => {
        ($name, include_bytes!(concat!(env!("OUT_DIR"), "/", $name)))
    };
}

/// Their names and contents.
pub const LIBRARIES: [(&str, &[u8]); 3] = [
    built!("libva.so.2"),
    built!("libva-drm.so.2"),
    built!("nvidia_drv_video.so"),
];

#[cfg(test)]
mod tests {
    use libloading::{Library, Symbol};
    use std::ffi::{c_int, c_void};
    use std::path::Path;
    use std::ptr::null_mut;

    /// Without NVIDIA's driver this only shows that everything in them can be found.
    #[test]
    fn they_load() {
        let folder = Path::new(env!("OUT_DIR"));
        for name in ["libva.so.2", "libva-drm.so.2"] {
            // SAFETY: these were built from known source and do nothing when loaded.
            let library = unsafe { Library::new(folder.join(name)) }.unwrap();
            std::mem::forget(library);
        }
        // SAFETY: as above, and the type is the one from va_drm.h. It refuses what isn't a
        // render device.
        unsafe {
            let library = Library::new(folder.join("libva-drm.so.2")).unwrap();
            let open: Symbol<unsafe extern "C" fn(c_int) -> *mut c_void> =
                library.get(c"vaGetDisplayDRM").unwrap();
            assert_eq!(open(-1), null_mut());
            assert_eq!(open(0), null_mut());
        }
    }
}
