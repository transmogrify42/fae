//! Asks NVIDIA's driver what each GPU can encode.

use super::super::{Chroma, Encoder, Format, Mode, Sessions};
use fae_nvenc::{Capability, Codec, Context, Session};
use std::sync::Arc;

/// Where counting sessions stops. Above NVIDIA's documented cap for consumer cards,
/// which is 12 for the whole system.
const MOST_SESSIONS: u32 = 32;

pub struct Device {
    pub name: String,
    pub pci_address: String,
    pub encoders: Result<Vec<Encoder>, String>,
    pub sessions: Option<Sessions>,
}

/// Lists NVIDIA GPUs with their encoders, and how many sessions each can open if asked.
pub fn encoders(count_sessions: bool) -> Result<Vec<Device>, String> {
    let devices = fae_nvenc::devices()?.into_iter().map(|device| {
        let context = Context::open(&device.pci_address);
        let encoders = context.as_ref().map_err(Clone::clone).and_then(list);
        let context = context.ok().filter(|_| count_sessions && encoders.is_ok());
        Device {
            name: device.name,
            pci_address: device.pci_address,
            encoders,
            sessions: context.map(|context| count(&context)),
        }
    });
    Ok(devices.collect())
}

fn list(context: &Arc<Context>) -> Result<Vec<Encoder>, String> {
    let session = Session::open(context)?;
    let encoder = |codec| {
        let format = match codec {
            Codec::H264 => Format::H264,
            Codec::H265 => Format::H265,
            Codec::Av1 => Format::Av1,
        };
        let ask = |capability| session.capability(codec, capability);
        let size = (ask(Capability::Width), ask(Capability::Height));
        Encoder {
            api: "NVENC",
            format,
            modes: modes(
                format,
                ask(Capability::FullColor) != 0,
                ask(Capability::TenBit) != 0,
            ),
            max_size: (size.0 > 0 && size.1 > 0).then_some(size),
        }
    };
    Ok(session.codecs()?.into_iter().map(encoder).collect())
}

/// Opens sessions until the driver refuses, then closes them all. The driver has no way to
/// ask for its limit.
fn count(context: &Arc<Context>) -> Sessions {
    let open: Vec<Session> = (0..MOST_SESSIONS)
        .map_while(|_| Session::open(context).ok())
        .collect();
    sessions(open.len() as u32)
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
