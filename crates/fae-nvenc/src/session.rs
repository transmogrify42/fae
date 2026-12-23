//! Opens the GPU's encoder and asks what it can do.

use crate::cuda::{Context, missing};
use crate::sys::{self, nvenc::*};
use libloading::Library;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::{Arc, OnceLock};

type Functions = NV_ENCODE_API_FUNCTION_LIST;
type Status = NVENCSTATUS;

fn functions() -> Result<&'static Functions, String> {
    static LOADED: OnceLock<Result<Loaded, String>> = OnceLock::new();
    let loaded = LOADED.get_or_init(|| load().map(Loaded));
    let functions = loaded.as_ref().map_err(Clone::clone)?;
    Ok(&functions.0)
}

struct Loaded(Functions);

// SAFETY: these are only addresses of functions, which never change.
unsafe impl Send for Loaded {}
// SAFETY: as above.
unsafe impl Sync for Loaded {}

fn load() -> Result<Functions, String> {
    // SAFETY: loading the driver runs its initializers, as for any app that uses it. The
    // types are the ones that nvEncodeAPI.h has for these names.
    unsafe {
        let library = Library::new("libnvidia-encode.so.1")
            .map_err(|_| "libnvidia-encode.so.1 is not installed")?;
        let newest: unsafe extern "C" fn(*mut u32) -> Status = *library
            .get(c"NvEncodeAPIGetMaxSupportedVersion")
            .map_err(missing)?;
        let create: unsafe extern "C" fn(*mut Functions) -> Status =
            *library.get(c"NvEncodeAPICreateInstance").map_err(missing)?;
        // The driver may leave threads or exit handlers behind, so never unload it.
        std::mem::forget(library);

        let mut version = 0;
        check(newest(&mut version), "say its version")?;
        if (version >> 4, version & 0xf) < sys::API {
            return Err("NVIDIA's driver is too old. Fae needs version 530 or later".into());
        }
        let mut functions = Functions {
            version: sys::FUNCTION_LIST_VER,
            ..Functions::default()
        };
        check(create(&mut functions), "start")?;
        Ok(functions)
    }
}

pub(crate) fn check(status: Status, task: &str) -> Result<(), String> {
    match status {
        NV_ENC_SUCCESS => Ok(()),
        status => Err(format!("NVENC could not {task} (error {status})")),
    }
}

/// Calls one of the driver's functions, all of which take the encoder first.
macro_rules! call {
    ($session:expr, $function:ident($($argument:expr),*), $task:literal) => {
        match $session.functions.$function {
            Some(function) => $crate::session::check(
                function($session.raw $(, $argument)*),
                $task,
            ),
            None => Err(concat!("This driver's encoder can't ", $task).into()),
        }
    };
}
pub(crate) use call;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    H264,
    H265,
    Av1,
}

impl Codec {
    fn guid(self) -> GUID {
        match self {
            Self::H264 => sys::CODEC_H264,
            Self::H265 => sys::CODEC_HEVC,
            Self::Av1 => sys::CODEC_AV1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    Width,
    Height,
    FullColor,
    TenBit,
}

/// One encoder. The driver limits how many there can be at once.
pub struct Session {
    pub(crate) functions: &'static Functions,
    pub(crate) raw: *mut c_void,
    pub(crate) context: Arc<Context>,
}

// SAFETY: every call goes through `Context::with`, which makes it work on any thread, and
// `Session` isn't `Sync`, so there is only one at a time.
unsafe impl Send for Session {}

impl Session {
    pub fn open(context: &Arc<Context>) -> Result<Self, String> {
        let functions = functions()?;
        let mut params = NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS {
            version: sys::OPEN_ENCODE_SESSION_EX_PARAMS_VER,
            deviceType: NV_ENC_DEVICE_TYPE_CUDA,
            device: context.raw(),
            apiVersion: sys::API_VERSION,
            ..Default::default()
        };
        let open = functions
            .nvEncOpenEncodeSessionEx
            .ok_or("This driver has no encoder")?;
        let mut raw = null_mut();
        // SAFETY: the session keeps the context alive.
        let opened =
            context.with(|| check(unsafe { open(&mut params, &mut raw) }, "open an encoder"));
        // NVIDIA's header says to close it even if opening failed, which `drop` does.
        let session = (!raw.is_null()).then(|| Self {
            functions,
            raw,
            context: Arc::clone(context),
        });
        opened?;
        session.ok_or_else(|| "NVENC returned no encoder".into())
    }

    pub fn codecs(&self) -> Result<Vec<Codec>, String> {
        let mut found = Vec::new();
        self.context.with(|| {
            let mut count = 0;
            // SAFETY: the list has as many places as the call is told.
            unsafe {
                call!(
                    self,
                    nvEncGetEncodeGUIDCount(&mut count),
                    "list its formats"
                )?;
                found.resize(count as usize, GUID::default());
                let list = found.as_mut_ptr();
                call!(
                    self,
                    nvEncGetEncodeGUIDs(list, count, &mut count),
                    "list its formats"
                )?;
            }
            found.truncate(count as usize);
            Ok(())
        })?;
        let all = [Codec::H264, Codec::H265, Codec::Av1];
        let same = |a: GUID, b: GUID| {
            (a.Data1, a.Data2, a.Data3, a.Data4) == (b.Data1, b.Data2, b.Data3, b.Data4)
        };
        Ok(all
            .into_iter()
            .filter(|codec| found.iter().any(|guid| same(*guid, codec.guid())))
            .collect())
    }

    /// 0 if the driver doesn't know.
    pub fn capability(&self, codec: Codec, capability: Capability) -> u32 {
        let mut params = NV_ENC_CAPS_PARAM {
            version: sys::CAPS_PARAM_VER,
            capsToQuery: match capability {
                Capability::Width => NV_ENC_CAPS_WIDTH_MAX,
                Capability::Height => NV_ENC_CAPS_HEIGHT_MAX,
                Capability::FullColor => NV_ENC_CAPS_SUPPORT_YUV444_ENCODE,
                Capability::TenBit => NV_ENC_CAPS_SUPPORT_10BIT_ENCODE,
            },
            ..Default::default()
        };
        let mut value = 0;
        let asked = self.context.with(|| {
            // SAFETY: it reads the question and writes one number.
            unsafe {
                call!(
                    self,
                    nvEncGetEncodeCaps(codec.guid(), &mut params, &mut value),
                    "say what it can do"
                )
            }
        });
        asked.map_or(0, |()| value.try_into().unwrap_or(0))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: it was opened once and is closed once.
        let _ = self
            .context
            .with(|| unsafe { call!(self, nvEncDestroyEncoder(), "close") });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compared with what a C compiler gives for nvEncodeAPI.h 12.1.
    #[test]
    fn the_layouts_match_nvidias_header() {
        fn same<T>(size: usize, version: u32, expected: u32) {
            let name = std::any::type_name::<T>();
            assert_eq!((size_of::<T>(), version), (size, expected), "{name}");
        }
        same::<NV_ENC_CAPS_PARAM>(256, sys::CAPS_PARAM_VER, 0x7101_000c);
        same::<NV_ENC_CONFIG>(3584, sys::CONFIG_VER, 0xf108_000c);
        same::<NV_ENC_CREATE_BITSTREAM_BUFFER>(776, sys::CREATE_BITSTREAM_BUFFER_VER, 0x7101_000c);
        same::<NV_ENCODE_API_FUNCTION_LIST>(2552, sys::FUNCTION_LIST_VER, 0x7102_000c);
        same::<NV_ENC_INITIALIZE_PARAMS>(1808, sys::INITIALIZE_PARAMS_VER, 0xf106_000c);
        same::<NV_ENC_LOCK_BITSTREAM>(1552, sys::LOCK_BITSTREAM_VER, 0xf101_000c);
        same::<NV_ENC_MAP_INPUT_RESOURCE>(1544, sys::MAP_INPUT_RESOURCE_VER, 0x7104_000c);
        same::<NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS>(
            1552,
            sys::OPEN_ENCODE_SESSION_EX_PARAMS_VER,
            0x7101_000c,
        );
        same::<NV_ENC_PIC_PARAMS>(3360, sys::PIC_PARAMS_VER, 0xf106_000c);
        same::<NV_ENC_PRESET_CONFIG>(5128, sys::PRESET_CONFIG_VER, 0xf104_000c);
        same::<NV_ENC_RECONFIGURE_PARAMS>(1824, sys::RECONFIGURE_PARAMS_VER, 0xf101_000c);
        same::<NV_ENC_REGISTER_RESOURCE>(1536, sys::REGISTER_RESOURCE_VER, 0x7104_000c);
    }
}
