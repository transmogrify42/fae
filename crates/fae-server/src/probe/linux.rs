//! Linux: GPUs from sysfs, rendering through EGL, encoding through NVENC or VA-API.

mod egl;
mod nvenc;
mod vaapi;

use super::{Gpu, Problem, Rendering, Report, System, Vendor};
use std::ffi::{CStr, c_char};
use std::fs;
use std::io;
use std::path::Path;

pub fn run() -> Report {
    let mut problems = Vec::new();
    let mut gpus = find_gpus(Path::new("/sys"));
    if gpus.is_empty() {
        problems.push(Problem::new(
            "No GPU was found",
            "Check that this machine has an NVIDIA, AMD or Intel GPU, and that it is \
             passed through if this is a virtual machine or container",
        ));
        return Report {
            system: system(),
            gpus,
            problems,
        };
    }

    let renderers = egl::renderers();
    if let Err(reason) = &renderers {
        problems.push(Problem::new(
            format!("Could not check rendering: {reason}"),
            "Install the EGL library: mesa-libEGL on RHEL and Rocky, libegl1 on Ubuntu \
             and Debian",
        ));
    }
    let nvenc = if gpus.iter().any(|g| g.vendor == Vendor::Nvidia) {
        nvenc::encoders()
    } else {
        Ok(Vec::new())
    };
    if let Err(reason) = &nvenc {
        problems.push(Problem::new(
            format!("Could not check NVIDIA encoding: {reason}"),
            "Install NVIDIA's own driver with its CUDA and video encoding libraries, \
             then restart",
        ));
    }

    for gpu in &mut gpus {
        check_gpu(gpu, &renderers, &nvenc, &mut problems);
    }
    Report {
        system: system(),
        gpus,
        problems,
    }
}

fn check_gpu(
    gpu: &mut Gpu,
    renderers: &Result<Vec<egl::Device>, String>,
    nvenc: &Result<Vec<nvenc::Device>, String>,
    problems: &mut Vec<Problem>,
) {
    if gpu.vendor == Vendor::Nvidia
        && let Ok(devices) = nvenc
        && let Some(device) = devices
            .iter()
            .find(|d| Some(&d.pci_address) == gpu.pci_address.as_ref())
    {
        gpu.name.clone_from(&device.name);
        match &device.encoders {
            Ok(encoders) => gpu.encoders.clone_from(encoders),
            Err(reason) => problems.push(Problem::new(
                format!("{} can't encode video: {reason}", gpu.name),
                "Check that this GPU model has an NVENC encoder, that the driver is up to \
                 date and that other programs aren't using every encoding session",
            )),
        }
    }

    let Some(node) = gpu.render_node.clone() else {
        gpu.rendering = Rendering::Unavailable {
            reason: "no render device".into(),
        };
        problems.push(Problem::new(
            format!("{} has no render device in /dev/dri", gpu.name),
            match gpu.vendor {
                Vendor::Nvidia => {
                    "Install NVIDIA's driver and load it with nvidia-drm.modeset=1, then restart"
                }
                Vendor::Amd => "Load the amdgpu kernel driver. Older kernels may not know this GPU",
                Vendor::Intel => {
                    "Load the i915 or xe kernel driver. Older kernels may not know this GPU"
                }
                Vendor::Apple | Vendor::Other => "Install the kernel driver for this GPU",
            },
        ));
        return;
    };

    let file = match fs::OpenOptions::new().read(true).write(true).open(&node) {
        Ok(file) => file,
        Err(error) => {
            gpu.rendering = Rendering::Unavailable {
                reason: format!("can't open {node}: {error}"),
            };
            problems.push(Problem::new(
                format!("Can't open {node}: {error}"),
                if error.kind() == io::ErrorKind::PermissionDenied {
                    "Add your user to the group that owns the file, usually render or video, \
                     then log in again"
                } else {
                    "Make sure the device is available, including inside a container"
                },
            ));
            return;
        }
    };

    if let Ok(devices) = renderers {
        gpu.rendering = devices
            .iter()
            .find(|d| d.render_node.as_deref() == Some(node.as_str()))
            .map_or_else(
                || Rendering::Unavailable {
                    reason: "EGL does not offer this GPU".into(),
                },
                |d| d.rendering.clone(),
            );
        match &gpu.rendering {
            Rendering::Hardware { renderer } => {
                if gpu.vendor != Vendor::Nvidia {
                    gpu.name.clone_from(renderer);
                }
            }
            Rendering::Software { .. } | Rendering::Unavailable { .. } => {
                problems.push(Problem::new(
                    format!("Apps would not use {} for rendering", gpu.name),
                    match gpu.vendor {
                        Vendor::Nvidia => "Install the EGL and OpenGL parts of NVIDIA's driver",
                        _ => {
                            "Install Mesa's drivers: mesa-dri-drivers on RHEL and Rocky, \
                             libgl1-mesa-dri on Ubuntu and Debian"
                        }
                    },
                ))
            }
        }
    }

    // NVIDIA's driver encodes through NVENC, not VA-API.
    if gpu.vendor != Vendor::Nvidia {
        match vaapi::encoders(&file) {
            Ok(encoders) if encoders.is_empty() => problems.push(Problem::new(
                format!(
                    "The video driver for {} offers no encoder Fae can use",
                    gpu.name
                ),
                match gpu.vendor {
                    Vendor::Amd => {
                        "Some distributions, including RHEL and Fedora, leave H.264 and H.265 \
                         out of Mesa. Install a Mesa VA-API driver that includes them"
                    }
                    _ => "Install the full Intel media driver (intel-media-driver)",
                },
            )),
            Ok(encoders) => gpu.encoders = encoders,
            Err(reason) => problems.push(Problem::new(
                format!("Could not check video encoding on {}: {reason}", gpu.name),
                "Install libva and the VA-API driver for this GPU: mesa-va-drivers for AMD, \
                 intel-media-driver for Intel",
            )),
        }
    }
}

fn system() -> System {
    let os = fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|text| os_name(&text))
        .unwrap_or_else(|| "Linux".into());
    System {
        os,
        arch: std::env::consts::ARCH.into(),
        glibc: glibc_version(),
    }
}

fn os_name(os_release: &str) -> Option<String> {
    let value = os_release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))?;
    Some(value.trim_matches('"').to_owned())
}

fn glibc_version() -> Option<String> {
    type GetVersion = unsafe extern "C" fn() -> *const c_char;
    let this = libloading::os::unix::Library::this();
    // SAFETY: glibc declares this function with exactly this signature. Other C
    // libraries don't have it, in which case the lookup fails.
    let get = unsafe { this.get::<GetVersion>(c"gnu_get_libc_version") }.ok()?;
    // SAFETY: the function takes no arguments and returns a static string.
    unsafe { string(get()) }
}

/// Lists GPUs under a sysfs root.
///
/// Starts from PCI so that a GPU without a working driver still appears, then adds
/// render devices that aren't on PCI, as on many ARM machines.
fn find_gpus(sys: &Path) -> Vec<Gpu> {
    let mut gpus = Vec::new();
    for address in names(&sys.join("bus/pci/devices")) {
        let device = sys.join("bus/pci/devices").join(&address);
        let is_display = read(&device, "class").is_some_and(|c| c.starts_with("0x03"));
        let node = names(&device.join("drm"))
            .into_iter()
            .find(|n| n.starts_with("renderD"));
        let gpu = gpu(&device, Some(address), node);
        // Skip the basic display adapters of virtual machines and server boards.
        if is_display && (gpu.vendor != Vendor::Other || gpu.render_node.is_some()) {
            gpus.push(gpu);
        }
    }
    for node in names(&sys.join("class/drm")) {
        let path = format!("/dev/dri/{node}");
        let known = gpus.iter().any(|g| g.render_node.as_ref() == Some(&path));
        if node.starts_with("renderD") && !known {
            let device = sys.join("class/drm").join(&node).join("device");
            gpus.push(gpu(&device, None, Some(node)));
        }
    }
    gpus
}

fn gpu(device: &Path, pci_address: Option<String>, node: Option<String>) -> Gpu {
    let vendor_id = read(device, "vendor");
    let (vendor, label) = match vendor_id.as_deref() {
        Some("0x10de") => (Vendor::Nvidia, "NVIDIA GPU"),
        Some("0x1002") => (Vendor::Amd, "AMD GPU"),
        Some("0x8086") => (Vendor::Intel, "Intel GPU"),
        _ => (Vendor::Other, "Unknown GPU"),
    };
    let name = match (vendor_id, read(device, "device")) {
        (Some(v), Some(d)) => format!(
            "{label} ({}:{})",
            v.trim_start_matches("0x"),
            d.trim_start_matches("0x")
        ),
        _ => label.into(),
    };
    let driver = fs::read_link(device.join("driver"))
        .ok()
        .and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned()));
    Gpu {
        name,
        vendor,
        driver,
        pci_address,
        render_node: node.map(|n| format!("/dev/dri/{n}")),
        rendering: Rendering::Unavailable {
            reason: "not checked".into(),
        },
        encoders: Vec::new(),
    }
}

fn read(dir: &Path, file: &str) -> Option<String> {
    let text = fs::read_to_string(dir.join(file)).ok()?;
    Some(text.trim().to_owned())
}

/// Sorted names in a directory, or nothing if it can't be read.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Copies a C string.
///
/// # Safety
/// `text` must be null or point to a string that ends with a zero byte.
unsafe fn string(text: *const c_char) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: guaranteed by the caller.
    let text = unsafe { CStr::from_ptr(text) };
    Some(text.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    struct FakeSys(PathBuf);

    impl FakeSys {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("fae-{}-{name}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn pci(&self, address: &str, class: &str, vendor: &str, node: Option<&str>) {
            let device = self.0.join("bus/pci/devices").join(address);
            fs::create_dir_all(&device).unwrap();
            fs::write(device.join("class"), format!("{class}\n")).unwrap();
            fs::write(device.join("vendor"), format!("{vendor}\n")).unwrap();
            fs::write(device.join("device"), "0x1234\n").unwrap();
            if let Some(node) = node {
                fs::create_dir_all(device.join("drm").join(node)).unwrap();
                symlink("/drivers/testdriver", device.join("driver")).unwrap();
                let class = self.0.join("class/drm").join(node);
                fs::create_dir_all(&class).unwrap();
                symlink(&device, class.join("device")).unwrap();
            }
        }
    }

    impl Drop for FakeSys {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn finds_two_gpus_once_each_and_skips_other_devices() {
        let sys = FakeSys::new("two");
        sys.pci("0000:00:02.0", "0x030000", "0x8086", Some("renderD128"));
        sys.pci("0000:01:00.0", "0x030200", "0x10de", Some("renderD129"));
        sys.pci("0000:00:03.0", "0x030000", "0x1d0f", None);
        sys.pci("0000:00:1f.0", "0x020000", "0x8086", None);
        let gpus = find_gpus(&sys.0);
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].vendor, Vendor::Intel);
        assert_eq!(gpus[0].name, "Intel GPU (8086:1234)");
        assert_eq!(gpus[0].driver.as_deref(), Some("testdriver"));
        assert_eq!(gpus[1].vendor, Vendor::Nvidia);
        assert_eq!(gpus[1].render_node.as_deref(), Some("/dev/dri/renderD129"));
    }

    #[test]
    fn gpu_without_a_driver_is_reported_with_a_fix() {
        let sys = FakeSys::new("nodriver");
        sys.pci("0000:01:00.0", "0x030000", "0x1002", None);
        let mut gpus = find_gpus(&sys.0);
        assert_eq!(gpus.len(), 1);
        let mut problems = Vec::new();
        check_gpu(&mut gpus[0], &Ok(vec![]), &Ok(vec![]), &mut problems);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].fix.contains("amdgpu"));
    }

    #[test]
    fn no_sysfs_means_no_gpus() {
        assert!(find_gpus(Path::new("/nonexistent")).is_empty());
    }

    #[test]
    fn reads_the_os_name() {
        let text = "NAME=\"Rocky Linux\"\nPRETTY_NAME=\"Rocky Linux 8.10\"\n";
        assert_eq!(os_name(text).as_deref(), Some("Rocky Linux 8.10"));
        assert_eq!(os_name("NAME=x"), None);
    }
}
