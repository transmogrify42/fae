//! How busy this computer is, so that a gateway can start new desktops where there is room.

use super::{STATE, limits};
use fae_protocol::Load;
use nvml_wrapper::Nvml;
use std::fs;
use std::path::Path;

pub fn now() -> Load {
    let processors = std::thread::available_parallelism().map_or(1, usize::from);
    let shares = [
        processor_share(processors),
        memory_share(),
        graphics_share(),
    ];
    let used = shares.into_iter().flatten().fold(0.0, f32::max);
    let desktops = limits::count(Path::new(STATE), "").map_or(0, |counts| counts.on_computer);
    Load {
        used,
        desktops: desktops.try_into().unwrap_or(u16::MAX),
        processors: processors.try_into().unwrap_or(u16::MAX),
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

/// The same for NVIDIA GPUs, their memory and their encoders. The average of all of them, or None
/// without any.
fn graphics_share() -> Option<f32> {
    let library = Nvml::init().ok()?;
    let count = library.device_count().ok()?;
    let shares = (0..count).filter_map(|index| {
        let device = library.device_by_index(index).ok()?;
        let busy = device.utilization_rates().ok()?.gpu;
        let encoding = device
            .encoder_utilization()
            .map_or(0, |used| used.utilization);
        let memory = device.memory_info().ok()?;
        let memory = memory.used as f32 / memory.total as f32;
        Some(memory.max(busy.max(encoding) as f32 / 100.0))
    });
    let shares: Vec<f32> = shares.collect();
    (!shares.is_empty()).then(|| shares.iter().sum::<f32>() / shares.len() as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_counts_what_programs_could_still_have() {
        let text = "MemTotal:       1000 kB\nMemFree:  10 kB\nMemAvailable:   250 kB\n";
        assert_eq!(share_in(text), Some(0.75));
        assert_eq!(share_in("MemTotal: 1000 kB"), None);
        assert!(memory_share().is_some_and(|share| (0.0..=1.0).contains(&share)));
        assert!(processor_share(4).is_some_and(|share| (0.0..=1.0).contains(&share)));
    }
}
