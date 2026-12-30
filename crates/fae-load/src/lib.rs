//! How busy this computer and its GPUs are.

use std::path::Path;
#[cfg(any(target_os = "linux", windows))]
use std::sync::OnceLock;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use sysinfo::{MINIMUM_CPU_UPDATE_INTERVAL, System};

/// How much is in use. One is all of it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Load {
    pub processor: Option<f32>,
    /// The average of all GPUs. None without one that says it: NVIDIA's do on Linux and Windows, and
    /// AMD's on Linux.
    pub graphics: Option<f32>,
}

/// Measures while someone asks, and never lets them wait.
pub struct Meter {
    last: Arc<Mutex<Option<(Instant, Load)>>>,
    /// None if this system isn't known.
    system: Arc<Mutex<Option<System>>>,
}

impl Default for Meter {
    fn default() -> Self {
        Self {
            last: Arc::default(),
            system: Arc::new(Mutex::new(System::new().ok())),
        }
    }
}

impl Meter {
    const STAYS_NEW: Duration = Duration::from_secs(5);

    /// The load when someone last asked. Nothing if that is too long ago.
    pub fn read(&self) -> Load {
        let is_new = |(time, _): &(Instant, Load)| time.elapsed() < Self::STAYS_NEW;
        let last = lock(&self.last).filter(is_new);
        if last.is_none_or(|(time, _)| time.elapsed() >= MINIMUM_CPU_UPDATE_INTERVAL) {
            let (to, system) = (Arc::clone(&self.last), Arc::clone(&self.system));
            // Finding the GPUs can take a while.
            thread::spawn(move || {
                // Another one is measuring already.
                let Ok(mut system) = system.try_lock() else {
                    return;
                };
                let processor = system.as_mut().map(|system| {
                    if last.is_none() {
                        system.refresh_cpu_usage();
                        thread::sleep(MINIMUM_CPU_UPDATE_INTERVAL);
                    }
                    system.refresh_cpu_usage();
                    system.global_cpu_usage() / 100.0
                });
                let load = Load {
                    processor,
                    graphics: mean(gpus().iter().map(|gpu| gpu.busy)),
                };
                *lock(&to) = Some((Instant::now(), load));
            });
        }
        last.map(|(_, load)| load).unwrap_or_default()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().expect("measuring doesn't panic")
}

/// The average. None without any.
pub fn mean(shares: impl ExactSizeIterator<Item = f32>) -> Option<f32> {
    let count = shares.len() as f32;
    (count > 0.0).then(|| shares.sum::<f32>() / count)
}

/// How much of a GPU is in use. One is all of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gpu {
    pub busy: f32,
    pub memory: f32,
    pub encoder: f32,
}

/// Those that say how busy they are.
pub fn gpus() -> Vec<Gpu> {
    let mut gpus = nvidia_gpus().unwrap_or_default();
    gpus.extend(amd_gpus(Path::new("/sys/class/drm")));
    gpus
}

/// AMD's driver for Linux has files for this. Older kernels have none for the encoder.
fn amd_gpus(cards: &Path) -> Vec<Gpu> {
    let gpu = |entry: std::fs::DirEntry| {
        let name = entry.file_name().into_string().ok()?;
        // The others are the monitors of a card, or the card again.
        name.strip_prefix("card")?.parse::<u32>().ok()?;
        let read = |file: &str| -> Option<f32> {
            let text = std::fs::read_to_string(entry.path().join("device").join(file));
            text.ok()?.trim().parse().ok()
        };
        let memory = read("mem_info_vram_used").zip(read("mem_info_vram_total"));
        Some(Gpu {
            busy: read("gpu_busy_percent")? / 100.0,
            memory: memory.map_or(0.0, |(used, total)| used / total.max(1.0)),
            encoder: read("vcn_busy_percent").unwrap_or(0.0) / 100.0,
        })
    };
    let cards = std::fs::read_dir(cards).into_iter().flatten().flatten();
    cards.filter_map(gpu).collect()
}

#[cfg(any(target_os = "linux", windows))]
fn nvidia_gpus() -> Option<Vec<Gpu>> {
    // The driver leaves a file open each time that it is started, and a program may only have so many.
    static LIBRARY: OnceLock<nvml_wrapper::Nvml> = OnceLock::new();
    let library = match LIBRARY.get() {
        Some(library) => library,
        None => {
            let new = nvml_wrapper::Nvml::init().ok()?;
            LIBRARY.get_or_init(|| new)
        }
    };
    let count = library.device_count().ok()?;
    let gpus = (0..count).filter_map(|index| {
        let device = library.device_by_index(index).ok()?;
        let encoder = device.encoder_utilization();
        let encoder = encoder.map_or(0, |used| used.utilization);
        let memory = device.memory_info().ok()?;
        Some(Gpu {
            busy: device.utilization_rates().ok()?.gpu as f32 / 100.0,
            memory: memory.used as f32 / memory.total as f32,
            encoder: encoder as f32 / 100.0,
        })
    });
    Some(gpus.collect())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn nvidia_gpus() -> Option<Vec<Gpu>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amd_gpus_say_how_busy_they_are() {
        let folder = std::env::temp_dir().join(format!("fae-amd-{}", std::process::id()));
        for (card, files) in [
            (
                "card0",
                &[
                    ("gpu_busy_percent", "30\n"),
                    ("mem_info_vram_used", "600\n"),
                    ("mem_info_vram_total", "1000\n"),
                    ("vcn_busy_percent", "20\n"),
                ][..],
            ),
            ("card0-DP-1", &[("gpu_busy_percent", "90\n")]),
            ("card1", &[("vendor", "0x8086\n")]),
        ] {
            let device = folder.join(card).join("device");
            std::fs::create_dir_all(&device).unwrap();
            for (file, text) in files {
                std::fs::write(device.join(file), text).unwrap();
            }
        }
        let gpus = amd_gpus(&folder);
        std::fs::remove_dir_all(&folder).unwrap();
        let gpu = Gpu {
            busy: 0.3,
            memory: 0.6,
            encoder: 0.2,
        };
        assert_eq!(gpus, [gpu]);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn asking_again_leaves_no_files_open() {
        let count = || std::fs::read_dir("/proc/self/fd").unwrap().count();
        gpus();
        let before = count();
        (0..50).for_each(|_| drop(gpus()));
        // Other tests may open a few meanwhile.
        assert!(count() < before + 25);
    }

    #[test]
    fn a_meter_knows_the_load_soon_after_the_first_question() {
        let meter = Meter::default();
        assert_eq!(meter.read(), Load::default());
        thread::sleep(MINIMUM_CPU_UPDATE_INTERVAL * 5);
        let processor = meter.read().processor;
        assert!(processor.is_some_and(|share| (0.0..=1.0).contains(&share)));
    }
}
