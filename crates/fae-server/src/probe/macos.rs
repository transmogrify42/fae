//! macOS: the GPU from Metal, and encoders from VideoToolbox.

use super::{Chroma, Encoder, Format, Gpu, Mode, Problem, Rendering, Report, System, Vendor};
use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice};
use std::ffi::{c_char, c_long, c_void};
use std::process::Command;
use std::ptr::{null, null_mut};

type Ref = *const c_void;

const UTF8: u32 = 0x0800_0100;
const SINT32: c_long = 3;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: Ref);
    fn CFGetTypeID(value: Ref) -> usize;
    fn CFArrayGetTypeID() -> usize;
    fn CFArrayGetCount(array: Ref) -> c_long;
    fn CFArrayGetValueAtIndex(array: Ref, index: c_long) -> Ref;
    fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
    fn CFBooleanGetValue(value: Ref) -> u8;
    fn CFNumberGetValue(number: Ref, kind: c_long, value: *mut c_void) -> u8;
    fn CFStringGetCString(text: Ref, buffer: *mut c_char, size: c_long, encoding: u32) -> u8;
}

// Encoder lookups inside VideoToolbox need CoreMedia loaded.
#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {}

#[link(name = "VideoToolbox", kind = "framework")]
unsafe extern "C" {
    static kVTVideoEncoderList_CodecType: Ref;
    static kVTVideoEncoderList_EncoderID: Ref;
    static kVTVideoEncoderList_IsHardwareAccelerated: Ref;
    static kVTVideoEncoderSpecification_EncoderID: Ref;
    static kVTCompressionPropertyKey_ProfileLevel: Ref;
    static kVTPropertySupportedValueListKey: Ref;

    fn VTCopyVideoEncoderList(options: Ref, list: *mut Ref) -> i32;
    fn VTCopySupportedPropertyDictionaryForEncoder(
        width: i32,
        height: i32,
        codec: u32,
        specification: Ref,
        encoder_id: *mut Ref,
        properties: *mut Ref,
    ) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFDictionaryCreate(
        allocator: Ref,
        keys: *const Ref,
        values: *const Ref,
        count: c_long,
        key_callbacks: Ref,
        value_callbacks: Ref,
    ) -> Ref;
}

pub fn run() -> Report {
    let mut problems = Vec::new();
    let mut gpus = Vec::new();
    if let Some(device) = MTLCreateSystemDefaultDevice() {
        let name = device.name().to_string();
        gpus.push(Gpu {
            vendor: vendor(&name),
            driver: Some("Metal".into()),
            pci_address: None,
            render_node: None,
            rendering: Rendering::Hardware {
                renderer: name.clone(),
            },
            encoders: encoders(),
            encoders_unknown: None,
            encoder_sessions: None,
            name,
        });
    } else {
        problems.push(Problem::new(
            "macOS offers no GPU to this program",
            "Run it on a Mac with Metal support, not in a virtual machine without a GPU",
        ));
    }
    Report {
        system: System {
            os: os_name(),
            arch: std::env::consts::ARCH.into(),
            glibc: None,
        },
        gpus,
        problems,
    }
}

fn vendor(name: &str) -> Vendor {
    for (text, vendor) in [
        ("Apple", Vendor::Apple),
        ("AMD", Vendor::Amd),
        ("Intel", Vendor::Intel),
        ("NVIDIA", Vendor::Nvidia),
    ] {
        if name.contains(text) {
            return vendor;
        }
    }
    Vendor::Other
}

fn os_name() -> String {
    let version = Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .unwrap_or_default();
    format!("macOS {}", version.trim()).trim_end().to_owned()
}

/// Lists hardware encoders, with the color modes their profiles allow.
fn encoders() -> Vec<Encoder> {
    let mut found: Vec<Encoder> = Vec::new();
    let mut list: Ref = null();
    // SAFETY: signatures follow the VideoToolbox and CoreFoundation headers. Values read
    // out of the list belong to it, and it is released after its last use.
    unsafe {
        if VTCopyVideoEncoderList(null(), &mut list) != 0 || list.is_null() {
            return found;
        }
        for index in 0..CFArrayGetCount(list) {
            let entry = CFArrayGetValueAtIndex(list, index);
            let hardware = CFDictionaryGetValue(entry, kVTVideoEncoderList_IsHardwareAccelerated);
            if hardware.is_null() || CFBooleanGetValue(hardware) == 0 {
                continue;
            }
            let number = CFDictionaryGetValue(entry, kVTVideoEncoderList_CodecType);
            let mut codec = 0u32;
            if number.is_null() || CFNumberGetValue(number, SINT32, (&raw mut codec).cast()) == 0 {
                continue;
            }
            let format = match &codec.to_be_bytes() {
                b"avc1" => Format::H264,
                b"hvc1" => Format::H265,
                b"av01" => Format::Av1,
                _ => continue,
            };
            let id = CFDictionaryGetValue(entry, kVTVideoEncoderList_EncoderID);
            let modes = modes(format, &profiles(codec, id));
            match found.iter_mut().find(|e| e.format == format) {
                Some(encoder) => {
                    encoder.modes.extend(modes);
                    encoder.modes.sort();
                    encoder.modes.dedup();
                }
                None => found.push(Encoder {
                    api: "VideoToolbox",
                    format,
                    modes,
                    max_size: None,
                }),
            }
        }
        CFRelease(list);
    }
    found.sort_by_key(|e| e.format);
    found
}

/// Names of the profiles one encoder supports, such as `HEVC_Main10_AutoLevel`.
///
/// # Safety
/// `id` must be null or a live CFString.
unsafe fn profiles(codec: u32, id: Ref) -> Vec<String> {
    let mut names = Vec::new();
    if id.is_null() {
        return names;
    }
    // SAFETY: signatures follow Apple's headers, `id` is guaranteed by the caller, and
    // everything created here is released here.
    unsafe {
        let keys = [kVTVideoEncoderSpecification_EncoderID];
        let specification = CFDictionaryCreate(
            null(),
            keys.as_ptr(),
            &id,
            1,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        );
        let mut properties: Ref = null();
        let status = VTCopySupportedPropertyDictionaryForEncoder(
            1920,
            1080,
            codec,
            specification,
            null_mut(),
            &mut properties,
        );
        if !specification.is_null() {
            CFRelease(specification);
        }
        if status != 0 || properties.is_null() {
            return names;
        }
        let profile = CFDictionaryGetValue(properties, kVTCompressionPropertyKey_ProfileLevel);
        if !profile.is_null() {
            let values = CFDictionaryGetValue(profile, kVTPropertySupportedValueListKey);
            if !values.is_null() && CFGetTypeID(values) == CFArrayGetTypeID() {
                for index in 0..CFArrayGetCount(values) {
                    let mut text = [0u8; 128];
                    let value = CFArrayGetValueAtIndex(values, index);
                    if CFStringGetCString(value, text.as_mut_ptr().cast(), 128, UTF8) != 0 {
                        let end = text.iter().position(|b| *b == 0).unwrap_or(0);
                        names.push(String::from_utf8_lossy(&text[..end]).into_owned());
                    }
                }
            }
        }
        CFRelease(properties);
    }
    names
}

fn modes(format: Format, profiles: &[String]) -> Vec<Mode> {
    let mut modes = vec![Mode {
        chroma: Chroma::Yuv420,
        bits: 8,
    }];
    for profile in profiles {
        // Monochrome profiles carry no color at all.
        if profile.contains("Monochrome") {
            continue;
        }
        let chroma = if profile.contains("444") {
            Chroma::Yuv444
        } else if profile.contains("422") {
            Chroma::Yuv422
        } else {
            Chroma::Yuv420
        };
        // Profile names end their first part with the bit depth: Main10, Main42210.
        let ten_bit = format != Format::H264
            && profile
                .split('_')
                .any(|part| part.starts_with("Main") && part.ends_with("10"));
        let bits = if ten_bit { 10 } else { 8 };
        modes.push(Mode { chroma, bits });
    }
    modes.sort();
    modes.dedup();
    modes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_color_modes_from_profile_names() {
        let names = [
            "HEVC_Main_AutoLevel",
            "HEVC_Main10_AutoLevel",
            "HEVC_Main42210_AutoLevel",
            "HEVC_Monochrome10_AutoLevel",
        ]
        .map(String::from);
        let modes: Vec<_> = modes(Format::H265, &names)
            .iter()
            .map(Mode::to_string)
            .collect();
        assert_eq!(modes, ["4:2:0 8-bit", "4:2:0 10-bit", "4:2:2 10-bit"]);
    }
}
