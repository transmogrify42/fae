//! Asks NVIDIA's driver what each GPU can encode, through CUDA and NVENC.

use super::super::{Chroma, Encoder, Format, Mode, Sessions};
use libloading::{Library, Symbol};
use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::ptr::null_mut;

// Values and layouts from NVIDIA's nvEncodeAPI.h, version 13.1.
const NEWEST_KNOWN: (u32, u32) = (13, 1);
const NV_ENC_DEVICE_TYPE_CUDA: u32 = 1;
const CAPS_WIDTH_MAX: u32 = 16;
const CAPS_HEIGHT_MAX: u32 = 17;
const CAPS_YUV444: u32 = 33;
const CAPS_10BIT: u32 = 39;
// Positions in the driver's function list.
const GET_GUID_COUNT: usize = 1;
const GET_GUIDS: usize = 4;
const GET_CAPS: usize = 7;
const DESTROY_ENCODER: usize = 27;
const OPEN_SESSION_EX: usize = 29;

/// Where counting sessions stops. Above NVIDIA's documented cap for consumer cards,
/// which is 12 for the whole system.
const MOST_SESSIONS: u32 = 32;

type Handle = *mut c_void;
type OpenSession = unsafe extern "C" fn(*mut OpenParams, *mut Handle) -> c_int;
type GuidCount = unsafe extern "C" fn(Handle, *mut u32) -> c_int;
type Guids = unsafe extern "C" fn(Handle, *mut Guid, u32, *mut u32) -> c_int;
type Caps = unsafe extern "C" fn(Handle, Guid, *mut CapsParams, *mut c_int) -> c_int;
type Destroy = unsafe extern "C" fn(Handle) -> c_int;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Guid(u32, u16, u16, [u8; 8]);

const H264: Guid = Guid(
    0x6bc8_2762,
    0x4e63,
    0x4ca4,
    [0xaa, 0x85, 0x1e, 0x50, 0xf3, 0x21, 0xf6, 0xbf],
);
const HEVC: Guid = Guid(
    0x790c_dc88,
    0x4522,
    0x4d7b,
    [0x94, 0x25, 0xbd, 0xa9, 0x97, 0x5f, 0x76, 0x03],
);
const AV1: Guid = Guid(
    0x0a35_2289,
    0x0aa7,
    0x4759,
    [0x86, 0x2d, 0x5d, 0x15, 0xcd, 0x16, 0xd2, 0x54],
);

#[repr(C)]
struct FunctionList {
    version: u32,
    reserved: u32,
    functions: [Option<unsafe extern "C" fn()>; 318],
}

#[repr(C)]
struct OpenParams {
    version: u32,
    device_type: u32,
    device: Handle,
    reserved: Handle,
    api_version: u32,
    reserved1: [u32; 253],
    reserved2: [Handle; 64],
}

#[repr(C)]
struct CapsParams {
    version: u32,
    caps: u32,
    reserved: [u32; 62],
}

pub struct Device {
    pub name: String,
    pub pci_address: String,
    pub encoders: Result<Vec<Encoder>, String>,
    pub sessions: Option<Sessions>,
}

/// NVIDIA's version number for the API itself, and for each of its structures.
fn api_version((major, minor): (u32, u32)) -> u32 {
    major | (minor << 24)
}

fn struct_version(api: u32, version: u32) -> u32 {
    api | (version << 16) | (7 << 28)
}

/// Lists NVIDIA GPUs with their encoders, and how many sessions each can open if asked.
pub fn encoders(count_sessions: bool) -> Result<Vec<Device>, String> {
    // SAFETY: loading the driver's libraries runs their initializers, as for any app
    // that uses them.
    let cuda =
        unsafe { Library::new("libcuda.so.1") }.map_err(|_| "libcuda.so.1 is not installed")?;
    // SAFETY: as above.
    let nvenc = unsafe { Library::new("libnvidia-encode.so.1") }
        .map_err(|_| "libnvidia-encode.so.1 is not installed")?;
    // SAFETY: the libraries are the ones `query` expects.
    let result = unsafe { query(&cuda, &nvenc, count_sessions) };
    // The driver may leave threads or exit handlers behind, so never unload it.
    std::mem::forget((cuda, nvenc));
    result
}

fn missing(error: libloading::Error) -> String {
    format!("NVIDIA's driver is missing a function: {error}")
}

/// # Safety
/// The libraries must be NVIDIA's CUDA driver and NVENC libraries.
unsafe fn query(
    cuda: &Library,
    nvenc: &Library,
    count_sessions: bool,
) -> Result<Vec<Device>, String> {
    // SAFETY: signatures follow cuda.h and nvEncodeAPI.h, buffers are as large as the
    // lengths passed with them, and each context is destroyed after its last use.
    unsafe {
        let init: Symbol<unsafe extern "C" fn(c_uint) -> c_int> =
            cuda.get(c"cuInit").map_err(missing)?;
        let count: Symbol<unsafe extern "C" fn(*mut c_int) -> c_int> =
            cuda.get(c"cuDeviceGetCount").map_err(missing)?;
        let get: Symbol<unsafe extern "C" fn(*mut c_int, c_int) -> c_int> =
            cuda.get(c"cuDeviceGet").map_err(missing)?;
        let name: Symbol<unsafe extern "C" fn(*mut c_char, c_int, c_int) -> c_int> =
            cuda.get(c"cuDeviceGetName").map_err(missing)?;
        let bus_id: Symbol<unsafe extern "C" fn(*mut c_char, c_int, c_int) -> c_int> =
            cuda.get(c"cuDeviceGetPCIBusId").map_err(missing)?;
        let create: Symbol<unsafe extern "C" fn(*mut Handle, c_uint, c_int) -> c_int> =
            cuda.get(c"cuCtxCreate_v2").map_err(missing)?;
        let destroy: Symbol<unsafe extern "C" fn(Handle) -> c_int> =
            cuda.get(c"cuCtxDestroy_v2").map_err(missing)?;

        let status = init(0);
        if status != 0 {
            return Err(format!("CUDA did not start (error {status})"));
        }
        let api = Nvenc::load(nvenc)?;
        let mut total = 0;
        let status = count(&mut total);
        if status != 0 {
            return Err(format!("CUDA could not list GPUs (error {status})"));
        }

        let mut devices = Vec::new();
        for index in 0..total {
            let mut device = 0;
            let mut text = [0u8; 256];
            let mut address = [0u8; 32];
            if get(&mut device, index) != 0
                || name(text.as_mut_ptr().cast(), 256, device) != 0
                || bus_id(address.as_mut_ptr().cast(), 32, device) != 0
            {
                continue;
            }
            let mut context = null_mut();
            let status = create(&mut context, 0, device);
            let mut sessions = None;
            let encoders = if status == 0 {
                let encoders = api.encoders(context);
                if count_sessions && encoders.is_ok() {
                    sessions = Some(api.count_sessions(context));
                }
                destroy(context);
                encoders
            } else {
                Err(format!("CUDA could not use the GPU (error {status})"))
            };
            devices.push(Device {
                name: text_of(&text),
                // Linux writes PCI addresses in lower case, CUDA in upper case.
                pci_address: text_of(&address).to_lowercase(),
                encoders,
                sessions,
            });
        }
        Ok(devices)
    }
}

fn text_of(buffer: &[u8]) -> String {
    CStr::from_bytes_until_nul(buffer)
        .map(|text| text.to_string_lossy().into_owned())
        .unwrap_or_default()
}

struct Nvenc {
    version: u32,
    open: OpenSession,
    guid_count: GuidCount,
    guids: Guids,
    caps: Caps,
    destroy: Destroy,
}

impl Nvenc {
    /// # Safety
    /// `library` must be NVIDIA's NVENC library.
    unsafe fn load(library: &Library) -> Result<Self, String> {
        // SAFETY: signatures, layouts and positions follow nvEncodeAPI.h.
        unsafe {
            let max_version: Symbol<unsafe extern "C" fn(*mut u32) -> c_int> = library
                .get(c"NvEncodeAPIGetMaxSupportedVersion")
                .map_err(missing)?;
            let create: Symbol<unsafe extern "C" fn(*mut FunctionList) -> c_int> =
                library.get(c"NvEncodeAPICreateInstance").map_err(missing)?;
            let mut newest = 0;
            let status = max_version(&mut newest);
            if status != 0 {
                return Err(format!("NVENC gave no version (error {status})"));
            }
            // Older drivers refuse newer versions, so use the older of the two.
            let version = api_version(NEWEST_KNOWN.min((newest >> 4, newest & 0xf)));
            let mut list = FunctionList {
                version: struct_version(version, 2),
                reserved: 0,
                functions: [None; 318],
            };
            let status = create(&mut list);
            if status != 0 {
                return Err(format!("NVENC did not start (error {status})"));
            }
            let function = |index: usize| {
                list.functions[index].ok_or("NVENC did not provide a function Fae needs")
            };
            type Raw = unsafe extern "C" fn();
            Ok(Self {
                version,
                open: std::mem::transmute::<Raw, OpenSession>(function(OPEN_SESSION_EX)?),
                guid_count: std::mem::transmute::<Raw, GuidCount>(function(GET_GUID_COUNT)?),
                guids: std::mem::transmute::<Raw, Guids>(function(GET_GUIDS)?),
                caps: std::mem::transmute::<Raw, Caps>(function(GET_CAPS)?),
                destroy: std::mem::transmute::<Raw, Destroy>(function(DESTROY_ENCODER)?),
            })
        }
    }

    /// Opens a session, which the caller must destroy.
    ///
    /// # Safety
    /// `context` must be a live CUDA context, and outlive the session.
    unsafe fn open_session(&self, context: Handle) -> Result<Handle, String> {
        let mut params = OpenParams {
            version: struct_version(self.version, 1),
            device_type: NV_ENC_DEVICE_TYPE_CUDA,
            device: context,
            reserved: null_mut(),
            api_version: self.version,
            reserved1: [0; 253],
            reserved2: [null_mut(); 64],
        };
        let mut session = null_mut();
        // SAFETY: the structure is filled in as nvEncodeAPI.h requires, and the caller
        // guarantees the context.
        let status = unsafe { (self.open)(&mut params, &mut session) };
        if status != 0 {
            // NVIDIA's header says to destroy the session even if opening it failed.
            if !session.is_null() {
                // SAFETY: the driver returned this session.
                unsafe { (self.destroy)(session) };
            }
            return Err(format!("NVENC could not open a session (error {status})"));
        }
        Ok(session)
    }

    /// Opens sessions until the driver refuses, then closes them all. The driver has no
    /// way to ask for its limit.
    ///
    /// # Safety
    /// `context` must be a live CUDA context.
    unsafe fn count_sessions(&self, context: Handle) -> Sessions {
        // SAFETY: the caller guarantees the context, and every session is destroyed
        // once, before this returns.
        unsafe {
            let open: Vec<Handle> = (0..MOST_SESSIONS)
                .map_while(|_| self.open_session(context).ok())
                .collect();
            for session in &open {
                (self.destroy)(*session);
            }
            sessions(open.len() as u32)
        }
    }

    /// # Safety
    /// `context` must be a live CUDA context.
    unsafe fn encoders(&self, context: Handle) -> Result<Vec<Encoder>, String> {
        // SAFETY: guaranteed by the caller.
        let session = unsafe { self.open_session(context) }?;
        let mut count = 0;
        // SAFETY: the session is open until `destroy`, and the list has `count` places.
        let guids = unsafe {
            (self.guid_count)(session, &mut count);
            let mut guids = vec![Guid::default(); count as usize];
            let mut filled = 0;
            (self.guids)(session, guids.as_mut_ptr(), count, &mut filled);
            guids.truncate(filled as usize);
            guids
        };
        let mut encoders = Vec::new();
        for (guid, format) in [
            (H264, Format::H264),
            (HEVC, Format::H265),
            (AV1, Format::Av1),
        ] {
            if guids.contains(&guid) {
                let ask = |caps| {
                    let mut params = CapsParams {
                        version: struct_version(self.version, 1),
                        caps,
                        reserved: [0; 62],
                    };
                    let mut value = 0;
                    // SAFETY: the session is still open and lists this format.
                    let status = unsafe { (self.caps)(session, guid, &mut params, &mut value) };
                    if status == 0 { value } else { 0 }
                };
                let size = (ask(CAPS_WIDTH_MAX), ask(CAPS_HEIGHT_MAX));
                encoders.push(Encoder {
                    api: "NVENC",
                    format,
                    modes: modes(format, ask(CAPS_YUV444) != 0, ask(CAPS_10BIT) != 0),
                    max_size: match (u32::try_from(size.0), u32::try_from(size.1)) {
                        (Ok(w), Ok(h)) if w > 0 && h > 0 => Some((w, h)),
                        _ => None,
                    },
                });
            }
        }
        // SAFETY: the session is open and not used again.
        unsafe { (self.destroy)(session) };
        Ok(encoders)
    }
}

fn sessions(opened: u32) -> Sessions {
    if opened < MOST_SESSIONS {
        Sessions::Limited { free: opened }
    } else {
        Sessions::AtLeast { free: opened }
    }
}

fn modes(format: Format, full_color: bool, ten_bit: bool) -> Vec<Mode> {
    let mode = |chroma, bits| Mode { chroma, bits };
    let mut modes = vec![mode(Chroma::Yuv420, 8)];
    if ten_bit {
        modes.push(mode(Chroma::Yuv420, 10));
    }
    if full_color {
        modes.push(mode(Chroma::Yuv444, 8));
        // The driver answers for each feature alone. Only H.265 is documented as
        // offering both together.
        if ten_bit && format == Format::H265 {
            modes.push(mode(Chroma::Yuv444, 10));
        }
    }
    modes
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    /// Compared with the sizes and values a C compiler gives for nvEncodeAPI.h 13.1.
    #[test]
    fn layouts_match_nvidias_header() {
        assert_eq!(size_of::<FunctionList>(), 2552);
        assert_eq!(size_of::<OpenParams>(), 1552);
        assert_eq!(size_of::<CapsParams>(), 256);
        assert_eq!(size_of::<Guid>(), 16);
        let api = api_version(NEWEST_KNOWN);
        assert_eq!(struct_version(api, 1), 0x7101_000d);
        assert_eq!(struct_version(api, 2), 0x7102_000d);
    }

    #[test]
    fn stopping_early_is_not_reported_as_a_limit() {
        assert_eq!(sessions(12), Sessions::Limited { free: 12 });
        assert_eq!(sessions(32), Sessions::AtLeast { free: 32 });
    }

    #[test]
    fn full_color_is_only_listed_when_the_driver_says_so() {
        let has_444 = |m: Vec<Mode>| m.iter().any(|m| m.chroma == Chroma::Yuv444);
        assert!(!has_444(modes(Format::H265, false, true)));
        assert!(has_444(modes(Format::H264, true, false)));
        assert_eq!(modes(Format::H265, true, true).len(), 4);
    }
}
