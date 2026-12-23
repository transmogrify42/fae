//! The parts of NVIDIA's encoder interface that Fae uses.

#[allow(warnings, clippy::all)]
#[rustfmt::skip]
pub mod nvenc;

// The rest is written by hand, because bindgen leaves it out.

use nvenc::GUID;

/// Drivers accept every version up to their own.
pub const API: (u32, u32) = (12, 1);
pub const API_VERSION: u32 = API.0 | (API.1 << 24);

const fn version(number: u32) -> u32 {
    API_VERSION | (number << 16) | (7 << 28)
}

pub const CAPS_PARAM_VER: u32 = version(1);
pub const CONFIG_VER: u32 = version(8) | (1 << 31);
pub const CREATE_BITSTREAM_BUFFER_VER: u32 = version(1);
pub const FUNCTION_LIST_VER: u32 = version(2);
pub const INITIALIZE_PARAMS_VER: u32 = version(6) | (1 << 31);
pub const LOCK_BITSTREAM_VER: u32 = version(1) | (1 << 31);
pub const MAP_INPUT_RESOURCE_VER: u32 = version(4);
pub const OPEN_ENCODE_SESSION_EX_PARAMS_VER: u32 = version(1);
pub const PIC_PARAMS_VER: u32 = version(6) | (1 << 31);
pub const PRESET_CONFIG_VER: u32 = version(4) | (1 << 31);
pub const RECONFIGURE_PARAMS_VER: u32 = version(1) | (1 << 31);
pub const REGISTER_RESOURCE_VER: u32 = version(4);

pub const INFINITE_GOPLENGTH: u32 = u32::MAX;

const fn guid(a: u32, b: u16, c: u16, d: [u8; 8]) -> GUID {
    GUID {
        Data1: a,
        Data2: b,
        Data3: c,
        Data4: d,
    }
}

pub const CODEC_H264: GUID = guid(
    0x6bc8_2762,
    0x4e63,
    0x4ca4,
    [0xaa, 0x85, 0x1e, 0x50, 0xf3, 0x21, 0xf6, 0xbf],
);
pub const CODEC_HEVC: GUID = guid(
    0x790c_dc88,
    0x4522,
    0x4d7b,
    [0x94, 0x25, 0xbd, 0xa9, 0x97, 0x5f, 0x76, 0x03],
);
pub const CODEC_AV1: GUID = guid(
    0x0a35_2289,
    0x0aa7,
    0x4759,
    [0x86, 0x2d, 0x5d, 0x15, 0xcd, 0x16, 0xd2, 0x54],
);
pub const H264_PROFILE_HIGH: GUID = guid(
    0xe7cb_c309,
    0x4f7a,
    0x4b89,
    [0xaf, 0x2a, 0xd5, 0x37, 0xc9, 0x2b, 0xe3, 0x10],
);
pub const PRESET_P4: GUID = guid(
    0x90a7_b826,
    0xdf06,
    0x4862,
    [0xb9, 0xd2, 0xcd, 0x6d, 0x73, 0xa0, 0x86, 0x81],
);
