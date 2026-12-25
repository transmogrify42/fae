//! How busy this computer is, so that a gateway can start new desktops where there is room.

use super::{STATE, limits, orders};
use fae_protocol::Load;
use nvml_wrapper::Nvml;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// How much is in use. One is all of it.
#[derive(Debug, Serialize)]
pub struct Shares {
    pub processors: usize,
    pub processor: Option<f32>,
    pub memory: Option<f32>,
    /// None without a GPU from NVIDIA or AMD. Intel's drivers don't say.
    pub graphics: Option<f32>,
    pub encoder: Option<f32>,
}

impl Shares {
    pub fn now() -> Self {
        let processors = std::thread::available_parallelism().map_or(1, usize::from);
        let (graphics, encoder) = graphics_shares().unzip();
        Self {
            processors,
            processor: processor_share(processors),
            memory: memory_share(),
            graphics,
            encoder,
        }
    }
}

pub fn now() -> Load {
    let shares = Shares::now();
    let used = [
        shares.processor,
        shares.memory,
        shares.graphics,
        shares.encoder,
    ];
    let desktops = limits::count(Path::new(STATE), "").map_or(0, |counts| counts.on_computer);
    Load {
        used: used.into_iter().flatten().fold(0.0, f32::max),
        desktops: desktops.try_into().unwrap_or(u16::MAX),
        processors: shares.processors.try_into().unwrap_or(u16::MAX),
        is_resting: orders::is_resting(),
    }
}

/// How many programs have wanted to run in the last minute, for each processor.
fn processor_share(processors: usize) -> Option<f32> {
    let text = fs::read_to_string("/proc/loadavg").ok()?;
    let wanted: f32 = text.split(' ').next()?.parse().ok()?;
    Some((wanted / processors as f32).min(1.0))
}

fn memory_share() -> Option<f32> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    share_in(&text)
}

fn share_in(meminfo: &str) -> Option<f32> {
    let find = |wanted: &str| -> Option<f32> {
        let mut lines = meminfo.lines();
        let line = lines.find_map(|line| line.strip_prefix(wanted)?.strip_prefix(':'))?;
        line.split_whitespace().next()?.parse().ok()
    };
    Some(1.0 - find("MemAvailable")? / find("MemTotal")?)
}

/// The same for GPUs with their memory, and for their encoders. The average of all of them, or None
/// without any.
fn graphics_shares() -> Option<(f32, f32)> {
    let mut shares = nvidia_shares().unwrap_or_default();
    shares.extend(amd_shares(Path::new("/sys/class/drm")));
    let mean = |sum: f32| sum / shares.len() as f32;
    (!shares.is_empty()).then(|| {
        (
            mean(shares.iter().map(|share| share.0).sum()),
            mean(shares.iter().map(|share| share.1).sum()),
        )
    })
}

/// AMD's driver has files for this. Older kernels have none for the encoder.
fn amd_shares(cards: &Path) -> Vec<(f32, f32)> {
    let share = |entry: fs::DirEntry| {
        let name = entry.file_name().into_string().ok()?;
        // The others are the monitors of a card, or the card again.
        name.strip_prefix("card")?.parse::<u32>().ok()?;
        let read = |file: &str| -> Option<f32> {
            let text = fs::read_to_string(entry.path().join("device").join(file));
            text.ok()?.trim().parse().ok()
        };
        let busy = read("gpu_busy_percent")? / 100.0;
        let memory = read("mem_info_vram_used").zip(read("mem_info_vram_total"));
        let memory = memory.map_or(0.0, |(used, total)| used / total.max(1.0));
        let encoding = read("vcn_busy_percent").unwrap_or(0.0) / 100.0;
        Some((busy.max(memory), encoding))
    };
    let cards = fs::read_dir(cards).into_iter().flatten().flatten();
    cards.filter_map(share).collect()
}

fn nvidia_shares() -> Option<Vec<(f32, f32)>> {
    let library = Nvml::init().ok()?;
    let count = library.device_count().ok()?;
    let shares = (0..count).filter_map(|index| {
        let device = library.device_by_index(index).ok()?;
        let busy = device.utilization_rates().ok()?.gpu;
        let encoding = device.encoder_utilization();
        let encoding = encoding.map_or(0, |used| used.utilization);
        let memory = device.memory_info().ok()?;
        let memory = memory.used as f32 / memory.total as f32;
        Some((memory.max(busy as f32 / 100.0), encoding as f32 / 100.0))
    });
    Some(shares.collect())
}

/// What the programs of an account use.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Use {
    /// How many processors they keep busy.
    pub processors: f64,
    /// In bytes, without what several programs share.
    pub memory: u64,
    /// The part of a GPU, and of its encoder.
    pub graphics: f64,
    pub encoder: f64,
}

/// Finds out what an account uses from one time to the next.
pub struct Meter {
    uid: u32,
    looked: Instant,
    /// How long the programs have run before, by their numbers.
    before: HashMap<u32, u64>,
}

impl Meter {
    pub fn new(uid: u32) -> Self {
        let mut meter = Self {
            uid,
            looked: Instant::now(),
            before: HashMap::new(),
        };
        meter.read();
        meter
    }

    pub fn read(&mut self) -> Use {
        let mut memory = 0;
        let mut worked = 0;
        let mut now = HashMap::new();
        for file in fs::read_dir("/proc").into_iter().flatten().flatten() {
            let number = file.file_name().to_str().and_then(|name| name.parse().ok());
            let Some(number) = number else { continue };
            if !file.metadata().is_ok_and(|about| about.uid() == self.uid) {
                continue;
            }
            let stat = fs::read_to_string(file.path().join("stat")).unwrap_or_default();
            // It can be gone already.
            let Some(ticks) = parse_stat(&stat) else {
                continue;
            };
            let pages = fs::read_to_string(file.path().join("statm")).unwrap_or_default();
            memory += own_pages(&pages).unwrap_or(0) * rustix::param::page_size() as u64;
            worked += ticks.saturating_sub(self.before.get(&number).copied().unwrap_or(0));
            now.insert(number, ticks);
        }
        let took = self.looked.elapsed().as_secs_f64().max(0.1);
        self.looked = Instant::now();
        let is_first = self.before.is_empty();
        let (graphics, encoder) = graphics_of(&now, took);
        self.before = now;
        let ticks = rustix::param::clock_ticks_per_second() as f64;
        Use {
            processors: if is_first {
                0.0
            } else {
                worked as f64 / ticks / took
            },
            memory,
            graphics,
            encoder,
        }
    }
}

/// How much memory a program has for itself, in pages.
fn own_pages(statm: &str) -> Option<u64> {
    let mut fields = statm.split_whitespace().skip(1);
    let mut next = || fields.next()?.parse::<u64>().ok();
    Some(next()?.saturating_sub(next()?))
}

/// How long a program has run, in ticks.
fn parse_stat(stat: &str) -> Option<u64> {
    // Its name can have anything in it, also spaces.
    let (_, rest) = stat.rsplit_once(')')?;
    let mut fields = rest.split_whitespace().skip(11);
    let mut next = || fields.next()?.parse::<u64>().ok();
    Some(next()? + next()?)
}

/// What these programs use of all NVIDIA GPUs together.
fn graphics_of(programs: &HashMap<u32, u64>, seconds: f64) -> (f64, f64) {
    let measure = || {
        let library = Nvml::init().ok()?;
        let since = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
        let since = since.as_micros() as u64 - (seconds * 1e6) as u64;
        let mut shares = (0.0, 0.0);
        for index in 0..library.device_count().ok()? {
            let device = library.device_by_index(index).ok()?;
            // There are several samples of each program. It fails if there are none.
            let samples = device.process_utilization_stats(since).unwrap_or_default();
            let mut means: HashMap<u32, (u32, u32, u32)> = HashMap::new();
            for sample in samples.iter().filter(|one| programs.contains_key(&one.pid)) {
                let mean = means.entry(sample.pid).or_default();
                mean.0 += sample.sm_util;
                mean.1 += sample.enc_util;
                mean.2 += 1;
            }
            for (graphics, encoder, count) in means.into_values() {
                shares.0 += f64::from(graphics) / f64::from(count) / 100.0;
                shares.1 += f64::from(encoder) / f64::from(count) / 100.0;
            }
        }
        Some(shares)
    };
    measure().unwrap_or_default()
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
            fs::create_dir_all(&device).unwrap();
            for (file, text) in files {
                fs::write(device.join(file), text).unwrap();
            }
        }
        let shares = amd_shares(&folder);
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(shares, [(0.6, 0.2)]);
    }

    #[test]
    fn a_meter_sees_what_programs_do() {
        let stat = "7 (a) b) S 1 7 7 0 -1 4194560 1 0 0 0 30 12 0 0 20 0 1 0 5";
        assert_eq!(parse_stat(stat), Some(42));
        assert_eq!(own_pages("1000 250 100 1 0 50 0\n"), Some(150));
        let mut meter = Meter::new(rustix::process::getuid().as_raw());
        let started = Instant::now();
        while started.elapsed().as_millis() < 300 {
            std::hint::black_box(());
        }
        let used = meter.read();
        assert!(used.processors > 0.3 && used.memory > 0, "{used:?}");
    }

    #[test]
    fn memory_counts_what_programs_could_still_have() {
        let text = "MemTotal:       1000 kB\nMemFree:  10 kB\nMemAvailable:   250 kB\n";
        assert_eq!(share_in(text), Some(0.75));
        assert_eq!(share_in("MemTotal: 1000 kB"), None);
        assert!(memory_share().is_some_and(|share| (0.0..=1.0).contains(&share)));
        assert!(processor_share(4).is_some_and(|share| (0.0..=1.0).contains(&share)));
    }
}
