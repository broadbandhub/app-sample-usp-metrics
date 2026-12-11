//! The gateway's CPU and memory, read from /proc.
//!
//! A container shares the kernel, and unless the runtime virtualises
//! /proc these files describe the whole gateway, not the container.

use std::fs::read_to_string;

/// Cumulative CPU time from the first line of /proc/stat, in ticks.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cpu {
    pub total: u64,
    pub idle: u64,
}

pub fn cpu(stat: &str) -> Option<Cpu> {
    let line = stat.lines().next()?.strip_prefix("cpu ")?;
    let t: Vec<u64> = line
        .split_whitespace()
        .take(8)
        .filter_map(|v| v.parse().ok())
        .collect();
    // user nice system idle iowait irq softirq steal. Waiting on I/O is
    // not work, so it counts as idle.
    (t.len() >= 4).then(|| Cpu {
        total: t.iter().sum(),
        idle: t[3] + t.get(4).copied().unwrap_or(0),
    })
}

/// Percent of CPU time spent busy between two readings, across all cores.
pub fn usage(before: Cpu, after: Cpu) -> Option<u32> {
    let total = after.total.checked_sub(before.total).filter(|t| *t > 0)?;
    let idle = after.idle.saturating_sub(before.idle).min(total);
    Some(((total - idle) * 100 / total) as u32)
}

/// A field of /proc/meminfo, in KiB.
pub fn meminfo(meminfo: &str, field: &str) -> Option<u64> {
    meminfo.lines().find_map(|l| {
        l.strip_prefix(field)?
            .strip_prefix(':')?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    })
}

/// What one sample holds. A figure the container could not read is None,
/// never zero.
#[derive(Default, Clone, Debug)]
pub struct Sample {
    pub cpu_usage: Option<u32>,
    pub memory_total: Option<u64>,
    pub memory_free: Option<u64>,
    pub memory_available: Option<u64>,
    pub load_average: Option<String>,
    pub uptime: Option<u64>,
}

pub fn read_cpu() -> Option<Cpu> {
    cpu(&read_to_string("/proc/stat").ok()?)
}

pub fn sample(before: Option<Cpu>, after: Option<Cpu>) -> Sample {
    let mem = read_to_string("/proc/meminfo").unwrap_or_default();
    let first = |path: &str| {
        read_to_string(path)
            .ok()?
            .split_whitespace()
            .next()
            .map(str::to_string)
    };
    Sample {
        cpu_usage: before.zip(after).and_then(|(b, a)| usage(b, a)),
        memory_total: meminfo(&mem, "MemTotal"),
        memory_free: meminfo(&mem, "MemFree"),
        memory_available: meminfo(&mem, "MemAvailable"),
        load_average: first("/proc/loadavg"),
        uptime: first("/proc/uptime").and_then(|u| u.split('.').next()?.parse().ok()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_counts_iowait_as_idle() {
        let c = cpu("cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 2 3 4\n").unwrap();
        assert_eq!(
            c,
            Cpu {
                total: 1000,
                idle: 850
            }
        );
        assert_eq!(cpu("intr 1 2 3"), None);
    }

    #[test]
    fn usage_is_the_busy_share_between_readings() {
        let (a, b) = (
            Cpu {
                total: 1000,
                idle: 900,
            },
            Cpu {
                total: 1200,
                idle: 1050,
            },
        );
        assert_eq!(usage(a, b), Some(25));
        assert_eq!(usage(a, a), None);
    }

    #[test]
    fn meminfo_reads_a_field_in_kib() {
        let m = "MemTotal:        1014072 kB\nMemFree:          512340 kB\nMemAvailable:     700000 kB\n";
        assert_eq!(meminfo(m, "MemFree"), Some(512340));
        assert_eq!(meminfo(m, "Mem"), None);
        assert_eq!(meminfo(m, "SwapFree"), None);
    }
}
