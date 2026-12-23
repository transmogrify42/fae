//! Linux: GPUs from sysfs, rendering through EGL, encoding through NVENC or VA-API.

mod egl;
mod nvenc;
mod vaapi;

use super::{Encoder, Gpu, Problem, Rendering, Report, System, Vendor};
use std::ffi::{CStr, c_char};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

/// The questions the probe asks of drivers. Tests put made-up answers here.
struct Drivers {
    renderers: fn() -> Result<Vec<egl::Device>, String>,
    nvenc: fn(bool) -> Result<Vec<nvenc::Device>, String>,
    vaapi: fn(&File) -> Result<Vec<Encoder>, String>,
}

pub fn run(count_sessions: bool) -> Report {
    let drivers = Drivers {
        renderers: egl::renderers,
        nvenc: nvenc::encoders,
        vaapi: vaapi::encoders,
    };
    probe(
        Path::new("/sys"),
        Path::new("/dev"),
        &drivers,
        count_sessions,
    )
}

fn probe(sys: &Path, dev: &Path, drivers: &Drivers, count_sessions: bool) -> Report {
    let mut problems = Vec::new();
    let mut gpus = find_gpus(sys, dev);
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

    let renderers = (drivers.renderers)();
    if let Err(reason) = &renderers {
        problems.push(Problem::new(
            format!("Could not check rendering: {reason}"),
            "Install the EGL library: mesa-libEGL on RHEL and Rocky, libegl1 on Ubuntu \
             and Debian",
        ));
    }
    let nvenc = if gpus.iter().any(|g| g.vendor == Vendor::Nvidia) {
        (drivers.nvenc)(count_sessions)
    } else {
        Ok(Vec::new())
    };
    if let Err(reason) = &nvenc {
        // CUDA only gives a number when it may not open these files.
        problems.push(match denied_nvidia_file(dev) {
            Some(file) => Problem::new(
                format!("Could not check NVIDIA encoding: no permission to open {file}"),
                "Allow your user to read and write the /dev/nvidia files. NVIDIA's driver \
                 normally gives every user access",
            ),
            None => Problem::new(
                format!("Could not check NVIDIA encoding: {reason}"),
                "Install NVIDIA's own driver with its CUDA and video encoding libraries, \
                 then restart",
            ),
        });
    }

    for gpu in &mut gpus {
        check_gpu(gpu, &renderers, &nvenc, drivers.vaapi, &mut problems);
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
    vaapi: fn(&File) -> Result<Vec<Encoder>, String>,
    problems: &mut Vec<Problem>,
) {
    if gpu.vendor == Vendor::Nvidia {
        check_nvenc(gpu, nvenc, problems);
    }

    let Some(node) = gpu.render_node.clone() else {
        gpu.rendering = Rendering::Unavailable {
            reason: "no render device".into(),
        };
        if gpu.vendor != Vendor::Nvidia {
            gpu.encoders_unknown = Some("no render device".into());
        }
        problems.push(Problem::new(
            format!("{} has no render device in /dev/dri", gpu.label()),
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

    let file = match open(Path::new(&node)) {
        Ok(file) => file,
        Err(error) => {
            let reason = format!("can't open {node}: {error}");
            if gpu.vendor != Vendor::Nvidia {
                gpu.encoders_unknown = Some(reason.clone());
            }
            gpu.rendering = Rendering::Unavailable { reason };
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
                    format!("Apps would not use {} for rendering", gpu.label()),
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
        match vaapi(&file) {
            Ok(encoders) if encoders.is_empty() => problems.push(Problem::new(
                format!(
                    "The video driver for {} offers no encoder Fae can use",
                    gpu.label()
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
            Err(reason) => {
                problems.push(Problem::new(
                    format!(
                        "Could not check video encoding on {}: {reason}",
                        gpu.label()
                    ),
                    "Install libva and the VA-API driver for this GPU: mesa-va-drivers for \
                     AMD, intel-media-driver for Intel",
                ));
                gpu.encoders_unknown = Some(reason);
            }
        }
    }
}

/// Fills in an NVIDIA GPU's name and encoders from what the driver said.
fn check_nvenc(
    gpu: &mut Gpu,
    nvenc: &Result<Vec<nvenc::Device>, String>,
    problems: &mut Vec<Problem>,
) {
    let devices = match nvenc {
        Ok(devices) => devices,
        // The caller already listed this problem, once for all GPUs.
        Err(reason) => {
            gpu.encoders_unknown = Some(reason.clone());
            return;
        }
    };
    let Some(device) = devices
        .iter()
        .find(|d| Some(&d.pci_address) == gpu.pci_address.as_ref())
    else {
        gpu.encoders_unknown = Some("CUDA does not list this GPU".into());
        problems.push(Problem::new(
            format!(
                "Could not check video encoding on {}: CUDA does not list it",
                gpu.label()
            ),
            "Check that this GPU is passed through if this is a container, that \
             CUDA_VISIBLE_DEVICES does not hide it, and that NVIDIA's driver supports it",
        ));
        return;
    };
    gpu.name.clone_from(&device.name);
    gpu.encoder_sessions.clone_from(&device.sessions);
    match &device.encoders {
        Ok(encoders) => gpu.encoders.clone_from(encoders),
        Err(reason) => {
            gpu.encoders_unknown = Some(reason.clone());
            problems.push(Problem::new(
                format!("{} can't encode video: {reason}", gpu.label()),
                "Check that this GPU model has an NVENC encoder, that the driver is up to \
                 date and that other programs aren't using every encoding session",
            ));
        }
    }
}

/// The first of NVIDIA's device files that this user may not open.
fn denied_nvidia_file(dev: &Path) -> Option<String> {
    let needed = |name: &String| {
        name.strip_prefix("nvidia").is_some_and(|rest| {
            matches!(rest, "ctl" | "-uvm")
                || (!rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
        })
    };
    names(dev)
        .into_iter()
        .filter(needed)
        .map(|name| dev.join(name))
        .find(|file| open(file).is_err_and(|error| error.kind() == io::ErrorKind::PermissionDenied))
        .map(|file| file.display().to_string())
}

/// Opens a device the way drivers do, for reading and writing.
fn open(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).open(path)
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

/// Lists GPUs under a sysfs root, with their device files under `dev`.
///
/// Starts from PCI so that a GPU without a working driver still appears, then adds
/// render devices that aren't on PCI, as on many ARM machines.
fn find_gpus(sys: &Path, dev: &Path) -> Vec<Gpu> {
    let mut gpus = Vec::new();
    let path = |node: String| dev.join("dri").join(node).display().to_string();
    for address in names(&sys.join("bus/pci/devices")) {
        let device = sys.join("bus/pci/devices").join(&address);
        let is_display = read(&device, "class").is_some_and(|c| c.starts_with("0x03"));
        let node = names(&device.join("drm"))
            .into_iter()
            .find(|n| n.starts_with("renderD"))
            .map(path);
        let gpu = gpu(&device, Some(address), node);
        // Skip the basic display adapters of virtual machines and server boards.
        if is_display && (gpu.vendor != Vendor::Other || gpu.render_node.is_some()) {
            gpus.push(gpu);
        }
    }
    for node in names(&sys.join("class/drm")) {
        let device = sys.join("class/drm").join(&node).join("device");
        let is_render = node.starts_with("renderD");
        let node = path(node);
        let known = gpus.iter().any(|g| g.render_node.as_ref() == Some(&node));
        if is_render && !known {
            gpus.push(gpu(&device, None, Some(node)));
        }
    }
    gpus
}

fn gpu(device: &Path, pci_address: Option<String>, render_node: Option<String>) -> Gpu {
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
        render_node,
        rendering: Rendering::Unavailable {
            reason: "not checked".into(),
        },
        encoders: Vec::new(),
        encoders_unknown: None,
        encoder_sessions: None,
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
    use super::super::{Chroma, Format, Mode, Sessions};
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::PathBuf;

    /// A made-up machine: `sys` and `dev` folders in a temporary directory.
    struct Machine(PathBuf);

    impl Machine {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("fae-{}-{name}", std::process::id()));
            fs::create_dir_all(dir.join("sys")).unwrap();
            fs::create_dir_all(dir.join("dev/dri")).unwrap();
            Self(dir)
        }

        fn sys(&self) -> PathBuf {
            self.0.join("sys")
        }

        fn dev(&self) -> PathBuf {
            self.0.join("dev")
        }

        /// Adds a PCI device. One with a render node also gets a driver and a
        /// device file.
        fn pci(&self, address: &str, class: &str, vendor: &str, node: Option<&str>) {
            let device = self.sys().join("bus/pci/devices").join(address);
            fs::create_dir_all(&device).unwrap();
            fs::write(device.join("class"), format!("{class}\n")).unwrap();
            fs::write(device.join("vendor"), format!("{vendor}\n")).unwrap();
            fs::write(device.join("device"), "0x1234\n").unwrap();
            if let Some(node) = node {
                fs::create_dir_all(device.join("drm").join(node)).unwrap();
                symlink("/drivers/testdriver", device.join("driver")).unwrap();
                let class = self.sys().join("class/drm").join(node);
                fs::create_dir_all(&class).unwrap();
                symlink(&device, class.join("device")).unwrap();
                fs::write(self.dev().join("dri").join(node), "").unwrap();
            }
        }

        fn deny(&self, file: &str) {
            let file = self.dev().join(file);
            fs::write(&file, "").unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        }

        fn probe(&self, drivers: &Drivers) -> Report {
            let report = probe(&self.sys(), &self.dev(), drivers, true);
            println!("{report}");
            report
        }
    }

    impl Drop for Machine {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Runs a check as a user that file permissions apply to. They don't apply to
    /// root, which is who runs tests in most containers.
    fn as_ordinary_user<T: Send>(check: impl FnOnce() -> T + Send) -> T {
        unsafe extern "C" {
            fn setfsuid(uid: u32) -> std::ffi::c_int;
        }
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    // SAFETY: this only changes which files this one thread may open,
                    // and the thread ends with the check. Without root it does nothing.
                    unsafe { setfsuid(65534) };
                    check()
                })
                .join()
                .unwrap()
        })
    }

    fn encoder(api: &'static str, chroma: Chroma) -> Encoder {
        Encoder {
            api,
            format: Format::H265,
            modes: vec![Mode { chroma, bits: 8 }],
            max_size: None,
        }
    }

    fn nvidia(name: &str, pci_address: &str) -> nvenc::Device {
        nvenc::Device {
            name: name.into(),
            pci_address: pci_address.into(),
            encoders: Ok(vec![encoder("NVENC", Chroma::Yuv444)]),
            sessions: Some(Sessions::Limited { free: 12 }),
        }
    }

    /// What a machine without any graphics or video libraries answers.
    const NOTHING_INSTALLED: Drivers = Drivers {
        renderers: || Err("libEGL.so.1 is not installed".into()),
        nvenc: |_| Err("libcuda.so.1 is not installed".into()),
        vaapi: |_| Err("libva.so.2 is not installed".into()),
    };

    const WORKING: Drivers = Drivers {
        renderers: || Ok(vec![]),
        nvenc: |_| {
            Ok(vec![
                nvidia("Tesla T4", "0000:3b:00.0"),
                nvidia("Tesla T4", "0000:af:00.0"),
            ])
        },
        vaapi: |_| Ok(vec![encoder("VA-API", Chroma::Yuv420)]),
    };

    fn problem<'a>(report: &'a Report, what: &str) -> &'a Problem {
        report
            .problems
            .iter()
            .find(|p| p.what.contains(what))
            .unwrap_or_else(|| panic!("no problem mentions {what:?}"))
    }

    #[test]
    fn no_gpu_is_the_only_problem_reported() {
        let machine = Machine::new("none");
        // A virtual machine's basic display adapter and an Intel network card.
        machine.pci("0000:00:03.0", "0x030000", "0x1d0f", None);
        machine.pci("0000:00:1f.0", "0x020000", "0x8086", None);
        let report = machine.probe(&NOTHING_INSTALLED);
        assert!(report.gpus.is_empty());
        assert_eq!(report.problems.len(), 1);
        assert_eq!(report.problems[0].what, "No GPU was found");
        assert!(report.problems[0].fix.contains("passed through"));
    }

    #[test]
    fn no_sysfs_means_no_gpus() {
        assert!(find_gpus(Path::new("/nonexistent"), Path::new("/dev")).is_empty());
    }

    #[test]
    fn missing_kernel_driver_names_the_driver_for_each_vendor() {
        let machine = Machine::new("nodriver");
        machine.pci("0000:01:00.0", "0x030200", "0x10de", None);
        machine.pci("0000:02:00.0", "0x030000", "0x1002", None);
        machine.pci("0000:03:00.0", "0x030000", "0x8086", None);
        let report = machine.probe(&NOTHING_INSTALLED);
        assert_eq!(report.gpus.len(), 3);
        for (address, fix) in [
            ("0000:01:00.0 has no render device", "NVIDIA's driver"),
            ("0000:02:00.0 has no render device", "amdgpu"),
            ("0000:03:00.0 has no render device", "i915"),
        ] {
            assert!(problem(&report, address).fix.contains(fix));
        }
        let cuda = problem(&report, "libcuda.so.1 is not installed");
        assert!(cuda.fix.contains("Install NVIDIA's own driver"));
        // Nothing was checked, so nothing may be reported as absent.
        assert!(report.gpus.iter().all(|g| g.encoders_unknown.is_some()));
        assert!(!report.to_string().contains("no hardware encoder found"));
    }

    #[test]
    fn missing_libraries_are_each_reported_with_a_fix() {
        let machine = Machine::new("nolibraries");
        machine.pci("0000:02:00.0", "0x030000", "0x1002", Some("renderD128"));
        let report = machine.probe(&NOTHING_INSTALLED);
        assert_eq!(report.problems.len(), 2);
        let egl = problem(&report, "libEGL.so.1 is not installed");
        assert!(egl.fix.contains("mesa-libEGL"));
        let va = problem(&report, "libva.so.2 is not installed");
        assert!(va.fix.contains("mesa-va-drivers"));
        assert_eq!(
            report.gpus[0].encoders_unknown.as_deref(),
            Some("libva.so.2 is not installed")
        );
    }

    #[test]
    fn two_gpus_from_different_vendors_keep_their_own_results() {
        let machine = Machine::new("two");
        machine.pci("0000:00:02.0", "0x030000", "0x8086", Some("renderD128"));
        machine.pci("0000:3b:00.0", "0x030200", "0x10de", Some("renderD129"));
        let renderers = || {
            let hardware = |node: &str, renderer: &str| egl::Device {
                render_node: Some(std::env::temp_dir().join(node).display().to_string()),
                rendering: Rendering::Hardware {
                    renderer: renderer.into(),
                },
            };
            let folder = format!("fae-{}-two/dev/dri", std::process::id());
            // EGL lists them in the other order from the kernel.
            Ok(vec![
                hardware(&format!("{folder}/renderD129"), "Tesla T4/PCIe/SSE2"),
                hardware(&format!("{folder}/renderD128"), "Mesa Intel UHD"),
            ])
        };
        let report = machine.probe(&Drivers {
            renderers,
            ..WORKING
        });
        assert_eq!(report.problems, []);
        assert_eq!(report.gpus.len(), 2);
        let [intel, nvidia] = &report.gpus[..] else {
            unreachable!()
        };
        assert_eq!(intel.vendor, Vendor::Intel);
        assert_eq!(intel.name, "Mesa Intel UHD");
        assert_eq!(intel.driver.as_deref(), Some("testdriver"));
        assert_eq!(intel.encoders[0].api, "VA-API");
        assert!(!intel.encodes_444());
        assert_eq!(nvidia.vendor, Vendor::Nvidia);
        assert_eq!(nvidia.name, "Tesla T4");
        assert_eq!(nvidia.encoders[0].api, "NVENC");
        assert!(nvidia.encodes_444());
        assert_eq!(
            nvidia.encoder_sessions,
            Some(Sessions::Limited { free: 12 })
        );
    }

    #[test]
    fn two_identical_gpus_can_be_told_apart() {
        let machine = Machine::new("twins");
        machine.pci("0000:3b:00.0", "0x030200", "0x10de", Some("renderD128"));
        machine.pci("0000:af:00.0", "0x030200", "0x10de", Some("renderD129"));
        let nvenc = |_| {
            let mut devices = (WORKING.nvenc)(true)?;
            devices[1].encoders = Err("NVENC could not open a session (error 10)".into());
            Ok(devices)
        };
        let report = machine.probe(&Drivers { nvenc, ..WORKING });
        assert!(report.gpus[0].encodes_444());
        assert!(report.gpus[1].encoders.is_empty());
        assert!(report.gpus[1].encoders_unknown.is_some());
        problem(&report, "Tesla T4 at 0000:af:00.0 can't encode video");
        assert!(report.to_string().contains("PCI        0000:3b:00.0"));
    }

    #[test]
    fn a_gpu_cuda_does_not_list_is_a_problem() {
        let machine = Machine::new("hidden");
        machine.pci("0000:3b:00.0", "0x030200", "0x10de", Some("renderD128"));
        machine.pci("0000:5e:00.0", "0x030200", "0x10de", Some("renderD129"));
        let report = machine.probe(&WORKING);
        assert_eq!(report.gpus[0].encoders_unknown, None);
        assert!(report.gpus[1].encoders_unknown.is_some());
        let hidden = problem(&report, "0000:5e:00.0: CUDA does not list it");
        assert!(hidden.fix.contains("CUDA_VISIBLE_DEVICES"));
    }

    #[test]
    fn no_permission_is_not_mistaken_for_no_encoder() {
        let machine = Machine::new("denied");
        machine.pci("0000:02:00.0", "0x030000", "0x1002", Some("renderD128"));
        machine.deny("dri/renderD128");
        let report = as_ordinary_user(|| machine.probe(&WORKING));
        assert_eq!(report.problems.len(), 1);
        let denied = problem(&report, "renderD128: Permission denied");
        assert!(denied.fix.contains("render or video"));
        let text = report.to_string();
        assert!(text.contains("Encoding   not checked: can't open"));
        assert!(text.contains("4:4:4      unknown"));
    }

    #[test]
    fn no_permission_for_nvidia_files_does_not_ask_for_a_reinstall() {
        let machine = Machine::new("deniednvidia");
        machine.pci("0000:3b:00.0", "0x030200", "0x10de", Some("renderD128"));
        machine.deny("nvidiactl");
        // Folders and files that Fae doesn't need must not matter.
        machine.deny("nvidia-modeset");
        let nvenc = |_| Err("CUDA did not start (error 304)".into());
        let drivers = Drivers { nvenc, ..WORKING };
        let report = as_ordinary_user(|| machine.probe(&drivers));
        let denied = problem(&report, "no permission to open");
        assert!(denied.what.contains("nvidiactl"));
        assert!(denied.fix.contains("read and write"));

        // The same failure without a permission problem keeps CUDA's own error.
        fs::remove_file(machine.dev().join("nvidiactl")).unwrap();
        let report = as_ordinary_user(|| machine.probe(&drivers));
        problem(&report, "CUDA did not start (error 304)");
    }

    #[test]
    fn a_device_file_missing_from_a_container_is_reported() {
        let machine = Machine::new("container");
        machine.pci("0000:02:00.0", "0x030000", "0x1002", Some("renderD128"));
        fs::remove_file(machine.dev().join("dri/renderD128")).unwrap();
        let report = machine.probe(&WORKING);
        assert!(problem(&report, "Can't open").fix.contains("container"));
        assert!(report.gpus[0].encoders_unknown.is_some());
    }

    #[test]
    fn reads_the_os_name() {
        let text = "NAME=\"Rocky Linux\"\nPRETTY_NAME=\"Rocky Linux 8.10\"\n";
        assert_eq!(os_name(text).as_deref(), Some("Rocky Linux 8.10"));
        assert_eq!(os_name("NAME=x"), None);
    }
}
