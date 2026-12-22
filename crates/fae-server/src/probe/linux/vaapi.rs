//! Asks a VA-API driver (AMD or Intel) what it can encode.

use super::super::{Chroma, Encoder, Format, Mode};
use super::string;
use libloading::{Library, Symbol};
use std::collections::BTreeMap;
use std::ffi::{c_char, c_int, c_void};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::ptr::null_mut;

// Values from libva's va.h.
const VA_STATUS_SUCCESS: c_int = 0;
const VA_ATTRIB_NOT_SUPPORTED: u32 = 0x8000_0000;
const ENTRYPOINT_ENC_SLICE: c_int = 6;
const ENTRYPOINT_ENC_SLICE_LP: c_int = 8;
const ATTRIB_RT_FORMAT: c_int = 0;
const ATTRIB_MAX_WIDTH: c_int = 18;
const ATTRIB_MAX_HEIGHT: c_int = 19;
const RT_YUV420: u32 = 0x1;
const RT_YUV444: u32 = 0x4;
const RT_YUV420_10: u32 = 0x100;
const RT_YUV444_10: u32 = 0x400;

type Display = *mut c_void;

#[repr(C)]
struct ConfigAttrib {
    kind: c_int,
    value: u32,
}

/// What a profile can carry: its format, and each mode with the surface it needs.
fn profile(id: c_int) -> Option<(Format, &'static [(Mode, u32)])> {
    const fn mode(chroma: Chroma, bits: u8) -> Mode {
        Mode { chroma, bits }
    }
    const M420: (Mode, u32) = (mode(Chroma::Yuv420, 8), RT_YUV420);
    const M420_10: (Mode, u32) = (mode(Chroma::Yuv420, 10), RT_YUV420_10);
    const M444: (Mode, u32) = (mode(Chroma::Yuv444, 8), RT_YUV444);
    const M444_10: (Mode, u32) = (mode(Chroma::Yuv444, 10), RT_YUV444_10);
    Some(match id {
        // H264Main, H264High, H264ConstrainedBaseline
        6 | 7 | 13 => (Format::H264, &[M420]),
        // H264High10
        36 => (Format::H264, &[M420_10]),
        // H264High444Predictive
        41 => (Format::H264, &[M444]),
        // HEVCMain, HEVCSccMain
        17 | 29 => (Format::H265, &[M420]),
        // HEVCMain10, HEVCSccMain10
        18 | 30 => (Format::H265, &[M420_10]),
        // HEVCMain444, HEVCSccMain444
        26 | 31 => (Format::H265, &[M444]),
        // HEVCMain444_10, HEVCSccMain444_10
        27 | 34 => (Format::H265, &[M444_10]),
        // AV1Profile0
        32 => (Format::Av1, &[M420, M420_10]),
        // AV1Profile1
        33 => (Format::Av1, &[M444, M444_10]),
        _ => return None,
    })
}

/// Lists the encoders of the GPU behind an open render device.
pub fn encoders(render_node: &File) -> Result<Vec<Encoder>, String> {
    // SAFETY: loading these libraries runs their initializers, as for any app that
    // uses them.
    let va = unsafe { Library::new("libva.so.2") }.map_err(|_| "libva.so.2 is not installed")?;
    // SAFETY: as above.
    let drm =
        unsafe { Library::new("libva-drm.so.2") }.map_err(|_| "libva-drm.so.2 is not installed")?;
    // SAFETY: every signature matches va.h and va_drm.h, the display is used only
    // between vaInitialize and vaTerminate, and `render_node` stays open throughout.
    let result = unsafe { query(&va, &drm, render_node) };
    // Drivers may leave threads or exit handlers behind, so never unload them.
    std::mem::forget((va, drm));
    result
}

/// # Safety
/// `va` and `drm` must be libva and libva-drm.
unsafe fn query(va: &Library, drm: &Library, node: &File) -> Result<Vec<Encoder>, String> {
    type SetCallback = unsafe extern "C" fn(Display, *const c_void, *mut c_void) -> *const c_void;
    type Count = unsafe extern "C" fn(Display) -> c_int;

    fn missing(error: libloading::Error) -> String {
        format!("libva is missing a function: {error}")
    }
    // SAFETY: guaranteed by the caller; types follow va.h and va_drm.h.
    unsafe {
        let get_display: Symbol<unsafe extern "C" fn(c_int) -> Display> =
            drm.get(c"vaGetDisplayDRM").map_err(missing)?;
        let initialize: Symbol<unsafe extern "C" fn(Display, *mut c_int, *mut c_int) -> c_int> =
            va.get(c"vaInitialize").map_err(missing)?;
        let terminate: Symbol<unsafe extern "C" fn(Display) -> c_int> =
            va.get(c"vaTerminate").map_err(missing)?;
        let error_text: Symbol<unsafe extern "C" fn(c_int) -> *const c_char> =
            va.get(c"vaErrorStr").map_err(missing)?;
        let max_profiles: Symbol<Count> = va.get(c"vaMaxNumProfiles").map_err(missing)?;
        let max_entrypoints: Symbol<Count> = va.get(c"vaMaxNumEntrypoints").map_err(missing)?;
        let query_profiles: Symbol<unsafe extern "C" fn(Display, *mut c_int, *mut c_int) -> c_int> =
            va.get(c"vaQueryConfigProfiles").map_err(missing)?;
        let query_entrypoints: Symbol<
            unsafe extern "C" fn(Display, c_int, *mut c_int, *mut c_int) -> c_int,
        > = va.get(c"vaQueryConfigEntrypoints").map_err(missing)?;
        let get_attributes: Symbol<
            unsafe extern "C" fn(Display, c_int, c_int, *mut ConfigAttrib, c_int) -> c_int,
        > = va.get(c"vaGetConfigAttributes").map_err(missing)?;

        let display = get_display(node.as_raw_fd());
        if display.is_null() {
            return Err("VA-API does not know this GPU".into());
        }
        // Keep libva's own log lines out of the report.
        for name in [c"vaSetInfoCallback", c"vaSetErrorCallback"] {
            if let Ok(set) = va.get::<SetCallback>(name) {
                set(display, std::ptr::null(), null_mut());
            }
        }
        let (mut major, mut minor) = (0, 0);
        let status = initialize(display, &mut major, &mut minor);
        if status != VA_STATUS_SUCCESS {
            let reason = string(error_text(status)).unwrap_or_else(|| "unknown error".into());
            terminate(display);
            return Err(format!("the VA-API driver did not start ({reason})"));
        }

        let mut found = Found::default();
        let mut profiles = vec![0; usize::try_from(max_profiles(display)).unwrap_or(0)];
        let mut count = 0;
        if query_profiles(display, profiles.as_mut_ptr(), &mut count) != VA_STATUS_SUCCESS {
            count = 0;
        }
        profiles.truncate(usize::try_from(count).unwrap_or(0));
        for id in profiles {
            let mut entrypoints = vec![0; usize::try_from(max_entrypoints(display)).unwrap_or(0)];
            let mut count = 0;
            if query_entrypoints(display, id, entrypoints.as_mut_ptr(), &mut count)
                != VA_STATUS_SUCCESS
            {
                continue;
            }
            entrypoints.truncate(usize::try_from(count).unwrap_or(0));
            for entrypoint in entrypoints {
                if entrypoint != ENTRYPOINT_ENC_SLICE && entrypoint != ENTRYPOINT_ENC_SLICE_LP {
                    continue;
                }
                let mut attributes = [ATTRIB_RT_FORMAT, ATTRIB_MAX_WIDTH, ATTRIB_MAX_HEIGHT]
                    .map(|kind| ConfigAttrib { kind, value: 0 });
                let status = get_attributes(display, id, entrypoint, attributes.as_mut_ptr(), 3);
                if status == VA_STATUS_SUCCESS {
                    let [surfaces, width, height] = attributes.map(|a| a.value);
                    found.add(id, surfaces, width, height);
                }
            }
        }
        terminate(display);
        Ok(found.encoders())
    }
}

/// Merges what each profile offers into one entry per format.
#[derive(Default)]
struct Found(BTreeMap<Format, Offer>);

/// Color modes, and the largest picture size.
type Offer = (Vec<Mode>, Option<(u32, u32)>);

impl Found {
    fn add(&mut self, id: c_int, surfaces: u32, width: u32, height: u32) {
        let Some((format, modes)) = profile(id) else {
            return;
        };
        if surfaces == VA_ATTRIB_NOT_SUPPORTED {
            return;
        }
        for (mode, surface) in modes {
            if surfaces & surface == 0 {
                continue;
            }
            let (known, size) = self.0.entry(format).or_default();
            if !known.contains(mode) {
                known.push(*mode);
            }
            let valid = |v| v != 0 && v != VA_ATTRIB_NOT_SUPPORTED;
            if valid(width) && valid(height) {
                *size = (*size).max(Some((width, height)));
            }
        }
    }

    fn encoders(self) -> Vec<Encoder> {
        let encoder = |(format, (mut modes, max_size)): (Format, Offer)| {
            modes.sort();
            Encoder {
                api: "VA-API",
                format,
                modes,
                max_size,
            }
        };
        self.0.into_iter().map(encoder).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_color_needs_both_the_profile_and_the_surface() {
        // HEVCMain accepting a 4:4:4 surface still encodes 4:2:0.
        let mut found = Found::default();
        found.add(17, RT_YUV420 | RT_YUV444, 8192, 4352);
        // HEVCMain444 without a 4:4:4 surface is not usable.
        found.add(26, RT_YUV420, 8192, 4352);
        let encoders = found.encoders();
        assert_eq!(encoders.len(), 1);
        assert_eq!(encoders[0].modes.len(), 1);
        assert_eq!(encoders[0].modes[0].chroma, Chroma::Yuv420);

        let mut found = Found::default();
        found.add(26, RT_YUV420 | RT_YUV444, 8192, 4352);
        assert_eq!(found.encoders()[0].modes[0].chroma, Chroma::Yuv444);
    }

    #[test]
    fn unsupported_answers_and_other_profiles_add_nothing() {
        let mut found = Found::default();
        found.add(17, VA_ATTRIB_NOT_SUPPORTED, 0, 0);
        found.add(12, RT_YUV420, 100, 100);
        assert!(found.encoders().is_empty());
    }

    /// Runs the real libva calls on a file that is not a GPU.
    #[test]
    fn a_file_that_is_not_a_gpu_gives_an_error() {
        let reason = encoders(&File::open("/dev/null").unwrap()).unwrap_err();
        println!("{reason}");
        assert!(!reason.is_empty());
    }
}
