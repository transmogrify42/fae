//! Finds out what this machine's GPUs can render and encode.
//!
//! The report says what each driver claims. It does not encode a test video, so a
//! claim here is not proof that the format works.

use serde::Serialize;
use std::fmt;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

/// Everything the probe found.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub system: System,
    pub gpus: Vec<Gpu>,
    /// Things that are missing or wrong, each with a suggested fix.
    pub problems: Vec<Problem>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct System {
    pub os: String,
    pub arch: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glibc: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Gpu {
    pub name: String,
    pub vendor: Vendor,
    /// Kernel driver, such as `nvidia`, `amdgpu` or `i915`.
    pub driver: Option<String>,
    pub pci_address: Option<String>,
    /// Device file that apps use for rendering, such as `/dev/dri/renderD128`.
    pub render_node: Option<String>,
    pub rendering: Rendering,
    pub encoders: Vec<Encoder>,
    /// Why the encoders could not be checked. If this is set, an empty `encoders`
    /// says nothing about what the GPU can do.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoders_unknown: Option<String>,
    /// Only filled in when [`run`] is asked to count.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoder_sessions: Option<Sessions>,
}

/// How many videos the GPU's encoder accepts at once, on top of those that other
/// programs are encoding already.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Sessions {
    /// The driver refused to open more than this.
    Limited {
        free: u32,
    },
    /// All of these opened, and Fae stopped trying.
    AtLeast {
        free: u32,
    },
    Unknown {
        reason: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Vendor {
    Nvidia,
    Amd,
    Intel,
    Apple,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Rendering {
    Hardware { renderer: String },
    Software { renderer: String },
    Unavailable { reason: String },
}

/// One hardware encoder, as described by its driver.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Encoder {
    /// `NVENC`, `VA-API` or `VideoToolbox`.
    pub api: &'static str,
    pub format: Format,
    pub modes: Vec<Mode>,
    pub max_size: Option<(u32, u32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    H264,
    H265,
    Av1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Mode {
    pub chroma: Chroma,
    pub bits: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Chroma {
    #[serde(rename = "4:2:0")]
    Yuv420,
    #[serde(rename = "4:2:2")]
    Yuv422,
    #[serde(rename = "4:4:4")]
    Yuv444,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub what: String,
    pub fix: String,
}

impl Problem {
    fn new(what: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            what: what.into(),
            fix: fix.into(),
        }
    }
}

impl Gpu {
    /// The name, with the PCI address if there is one, because two GPUs can share a
    /// name.
    pub fn label(&self) -> String {
        match &self.pci_address {
            Some(address) => format!("{} at {address}", self.name),
            None => self.name.clone(),
        }
    }

    /// Whether any encoder claims full 4:4:4 color.
    pub fn encodes_444(&self) -> bool {
        self.encoders
            .iter()
            .any(|e| e.modes.iter().any(|m| m.chroma == Chroma::Yuv444))
    }
}

/// Probes this machine. Never fails: anything that goes wrong is in the report.
///
/// Counting encoder sessions opens as many as the driver allows for a moment, so other
/// programs may fail to start encoding meanwhile.
pub fn run(count_sessions: bool) -> Report {
    let mut report = probe(count_sessions);
    if count_sessions {
        for gpu in &mut report.gpus {
            gpu.encoder_sessions
                .get_or_insert_with(|| Sessions::Unknown {
                    reason: "Fae can only count them on NVIDIA GPUs with a working encoder".into(),
                });
        }
    }
    report
}

#[cfg_attr(not(target_os = "linux"), expect(unused_variables))]
fn probe(count_sessions: bool) -> Report {
    #[cfg(target_os = "linux")]
    return linux::run(count_sessions);
    #[cfg(target_os = "macos")]
    return macos::run();
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    return Report {
        system: System {
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            glibc: None,
        },
        gpus: Vec::new(),
        problems: vec![Problem::new(
            "fae probe does not support this operating system yet",
            "Run it on Linux or macOS for now",
        )],
    };
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Format::H264 => "H.264",
            Format::H265 => "H.265",
            Format::Av1 => "AV1",
        })
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let chroma = match self.chroma {
            Chroma::Yuv420 => "4:2:0",
            Chroma::Yuv422 => "4:2:2",
            Chroma::Yuv444 => "4:4:4",
        };
        write!(f, "{chroma} {}-bit", self.bits)
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "System     {} ({})", self.system.os, self.system.arch)?;
        if let Some(glibc) = &self.system.glibc {
            write!(f, ", glibc {glibc}")?;
        }
        writeln!(f)?;
        for gpu in &self.gpus {
            writeln!(f, "\nGPU        {}", gpu.name)?;
            if let Some(address) = &gpu.pci_address {
                writeln!(f, "  PCI        {address}")?;
            }
            if let Some(driver) = &gpu.driver {
                writeln!(f, "  Driver     {driver}")?;
            }
            if let Some(node) = &gpu.render_node {
                writeln!(f, "  Device     {node}")?;
            }
            match &gpu.rendering {
                Rendering::Hardware { renderer } => {
                    writeln!(f, "  Rendering  hardware ({renderer})")?
                }
                Rendering::Software { renderer } => {
                    writeln!(f, "  Rendering  SOFTWARE ONLY ({renderer})")?
                }
                Rendering::Unavailable { reason } => {
                    writeln!(f, "  Rendering  unavailable: {reason}")?
                }
            }
            if let Some(reason) = &gpu.encoders_unknown {
                writeln!(f, "  Encoding   not checked: {reason}")?;
            } else if gpu.encoders.is_empty() {
                writeln!(f, "  Encoding   no hardware encoder found")?;
            }
            for encoder in &gpu.encoders {
                let modes: Vec<_> = encoder.modes.iter().map(Mode::to_string).collect();
                write!(
                    f,
                    "  Encoding   {} with {}: {}",
                    encoder.format,
                    encoder.api,
                    modes.join(", ")
                )?;
                if let Some((w, h)) = encoder.max_size {
                    write!(f, ", up to {w}x{h}")?;
                }
                writeln!(f)?;
            }
            match &gpu.encoder_sessions {
                Some(Sessions::Limited { free }) => writeln!(
                    f,
                    "  Sessions   {free} more at once, then the driver refused"
                )?,
                Some(Sessions::AtLeast { free }) => {
                    writeln!(f, "  Sessions   at least {free} more at once")?
                }
                Some(Sessions::Unknown { reason }) => {
                    writeln!(f, "  Sessions   not counted: {reason}")?
                }
                None => {}
            }
            let full_color = if gpu.encodes_444() {
                "claimed by the hardware encoder"
            } else if gpu.encoders_unknown.is_some() {
                "unknown, because the encoders could not be checked"
            } else {
                "not offered by a hardware encoder"
            };
            writeln!(f, "  4:4:4      {full_color}")?;
        }
        if !self.problems.is_empty() {
            writeln!(f, "\nProblems")?;
            for problem in &self.problems {
                writeln!(f, "  - {}\n    Fix: {}", problem.what, problem.fix)?;
            }
        }
        writeln!(
            f,
            "\nEncoding lists what the drivers claim. No test video was encoded."
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu(chroma: Chroma) -> Gpu {
        Gpu {
            name: "Test GPU".into(),
            vendor: Vendor::Amd,
            driver: Some("amdgpu".into()),
            pci_address: None,
            render_node: None,
            rendering: Rendering::Software {
                renderer: "llvmpipe".into(),
            },
            encoders: vec![Encoder {
                api: "VA-API",
                format: Format::H265,
                modes: vec![Mode { chroma, bits: 8 }],
                max_size: Some((8192, 4352)),
            }],
            encoders_unknown: None,
            encoder_sessions: None,
        }
    }

    fn report(chroma: Chroma) -> Report {
        Report {
            system: System {
                os: "Test OS".into(),
                arch: "x86_64".into(),
                glibc: Some("2.28".into()),
            },
            gpus: vec![gpu(chroma)],
            problems: vec![Problem::new("It broke", "Mend it")],
        }
    }

    #[test]
    fn text_report_is_plain_about_software_rendering_and_color() {
        let text = report(Chroma::Yuv420).to_string();
        assert!(text.contains("SOFTWARE ONLY (llvmpipe)"));
        assert!(text.contains("H.265 with VA-API: 4:2:0 8-bit, up to 8192x4352"));
        assert!(text.contains("not offered by a hardware encoder"));
        assert!(text.contains("It broke\n    Fix: Mend it"));
        let text = report(Chroma::Yuv444).to_string();
        assert!(text.contains("claimed by the hardware encoder"));
    }

    #[test]
    fn unchecked_encoders_are_never_reported_as_missing() {
        let mut report = report(Chroma::Yuv420);
        report.gpus[0].encoders.clear();
        report.gpus[0].encoders_unknown = Some("no access".into());
        let text = report.to_string();
        assert!(text.contains("Encoding   not checked: no access"));
        assert!(text.contains("4:4:4      unknown"));
        assert!(!text.contains("no hardware encoder found"));
        assert!(!text.contains("not offered"));
    }

    #[test]
    fn probing_this_machine_never_panics() {
        let report = run(true);
        assert!(!report.system.os.is_empty());
        assert!(report.gpus.iter().all(|g| g.encoder_sessions.is_some()));
    }

    #[test]
    fn session_counts_say_whether_a_limit_was_reached() {
        let mut report = report(Chroma::Yuv420);
        assert!(!report.to_string().contains("Sessions"));
        report.gpus[0].encoder_sessions = Some(Sessions::Limited { free: 12 });
        assert!(
            report
                .to_string()
                .contains("12 more at once, then the driver refused")
        );
        report.gpus[0].encoder_sessions = Some(Sessions::AtLeast { free: 32 });
        assert!(report.to_string().contains("at least 32 more at once"));
    }
}
