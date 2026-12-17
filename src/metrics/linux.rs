use std::{collections::BTreeMap, fs};

use super::{
    Counters, CpuTimes, DiskVolume, InterfaceInfo, Memory, MemoryDetails, Throughputs,
    processes::{ProcessId, Reading},
    throughput::Collector,
};

pub(super) struct Host {
    ticks_per_second: u64,
}

unsafe extern "C" {
    fn sysconf(name: i32) -> std::ffi::c_long;
}

pub(super) fn ticks_per_second() -> Option<u64> {
    let ticks = unsafe { sysconf(2) };
    (ticks > 0).then_some(ticks as u64)
}

impl Host {
    pub(super) fn new() -> Self {
        let ticks_per_second = ticks_per_second().unwrap_or_default();
        Self { ticks_per_second }
    }

    pub(super) fn cpu(&self) -> Option<CpuTimes> {
        fs::read_to_string("/proc/stat")
            .ok()
            .and_then(|text| parse_cpu(&text))
    }

    pub(super) fn memory(&self) -> (Option<Memory>, Option<Memory>, MemoryDetails) {
        let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let (ram, swap) = parse_memory(&text);
        let cached_kib = text.lines().find_map(|line| {
            line.strip_prefix("Cached:")?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        });
        (
            ram,
            swap,
            MemoryDetails {
                cached_kib,
                ..MemoryDetails::default()
            },
        )
    }

    pub(super) fn load_average(&self) -> Option<[f64; 3]> {
        let text = fs::read_to_string("/proc/loadavg").ok()?;
        let mut fields = text.split_whitespace();
        Some([
            fields.next()?.parse().ok()?,
            fields.next()?.parse().ok()?,
            fields.next()?.parse().ok()?,
        ])
    }

    pub(super) fn network(
        &self,
        collector: &mut Collector,
    ) -> (Throughputs, BTreeMap<String, InterfaceInfo>) {
        (collector.network(), BTreeMap::new())
    }

    pub(super) fn disk(&self, collector: &mut Collector) -> (Throughputs, Vec<DiskVolume>) {
        (collector.disk(), Vec::new())
    }

    pub(super) fn processes(&self) -> Vec<Reading> {
        let Ok(entries) = fs::read_dir("/proc") else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|entry| {
                let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
                let directory = entry.path();
                let stat = fs::read(directory.join("stat")).ok()?;
                let (command, started, ticks) = process_stat(&String::from_utf8_lossy(&stat))?;
                let status = fs::read(directory.join("status")).ok();
                let status = status.as_deref().map(String::from_utf8_lossy);
                let status_field = |key| {
                    status
                        .as_deref()
                        .and_then(|text| text.lines().find_map(|line| line.strip_prefix(key)))
                };
                let io = fs::read_to_string(directory.join("io"))
                    .ok()
                    .and_then(|text| {
                        let counter = |key| {
                            text.lines()
                                .find_map(|line| line.strip_prefix(key))?
                                .trim()
                                .parse::<u64>()
                                .ok()
                        };
                        Some([counter("read_bytes:")?, counter("write_bytes:")?])
                    });
                let cpu_ns = (self.ticks_per_second != 0).then(|| {
                    (u128::from(ticks) * 1_000_000_000 / u128::from(self.ticks_per_second))
                        .min(u128::from(u64::MAX)) as u64
                });

                Some(Reading {
                    threads: status_field("Threads:")
                        .and_then(|v| v.trim().parse().ok())
                        .map(|n| {
                            (
                                n,
                                status_field("State:").is_some_and(|s| s.trim().starts_with('R')),
                            )
                        }),
                    id: ProcessId { pid, started },
                    uid: status_field("Uid:")
                        .and_then(|value| value.split_whitespace().nth(1))
                        .and_then(|value| value.parse().ok()),
                    command,
                    cpu_ns,
                    memory_bytes: status_field("VmRSS:")
                        .and_then(|value| value.split_whitespace().next())
                        .and_then(|value| value.parse::<u64>().ok())
                        .and_then(|value| value.checked_mul(1024)),
                    disk_bytes: io,
                })
            })
            .collect()
    }
}

fn process_stat(text: &str) -> Option<(String, u64, u64)> {
    let (_, tail) = text.split_once('(')?;
    let (command, tail) = tail.rsplit_once(')')?;
    // The remaining fields start at field 3 (state).
    let mut fields = tail.split_whitespace();
    let user = fields.nth(11)?.parse::<u64>().ok()?;
    let system = fields.next()?.parse::<u64>().ok()?;
    let started = fields.nth(6)?.parse().ok()?;
    Some((command.to_owned(), started, user.checked_add(system)?))
}

fn parse_cpu(text: &str) -> Option<CpuTimes> {
    let mut total = None;
    let mut cores = BTreeMap::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let Some(id) = fields.next().and_then(|label| label.strip_prefix("cpu")) else {
            continue;
        };
        let mut counters = [0; 8];
        for (index, counter) in counters.iter_mut().enumerate() {
            *counter = match fields.next() {
                Some(raw) => raw.parse().ok()?,
                None if index >= 4 => break,
                None => return None,
            };
        }
        // Guest time is already counted in user and nice.
        if id.is_empty() {
            total = Some(Counters(counters));
        } else if let Ok(index) = id.parse() {
            cores.insert(index, Counters(counters));
        }
    }
    Some(CpuTimes {
        total: total?,
        cores,
    })
}

fn parse_memory(text: &str) -> (Option<Memory>, Option<Memory>) {
    let (mut ram, mut available, mut swap, mut swap_free) = (None, None, None, None);
    for line in text.lines() {
        let Some((key, raw)) = line.split_once(':') else {
            continue;
        };
        let target = match key {
            "MemTotal" => &mut ram,
            "MemAvailable" => &mut available,
            "SwapTotal" => &mut swap,
            "SwapFree" => &mut swap_free,
            _ => continue,
        };
        *target = raw
            .split_whitespace()
            .next()
            .and_then(|value| value.parse::<u64>().ok());
    }
    let usage = |(total_kib, free): (u64, u64)| Memory {
        total_kib,
        used_kib: total_kib.saturating_sub(free),
    };
    (
        ram.zip(available).map(usage),
        swap.zip(swap_free).map(usage),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_stat_accepts_commands_containing_spaces_and_parentheses() {
        let text = "42 (worker ) pool) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20";
        assert_eq!(process_stat(text), Some(("worker ) pool".into(), 19, 23)));
    }

    #[test]
    fn cpu_uses_counter_deltas_without_double_counting_guest_time() {
        let before = parse_cpu("cpu 10 1 4 100 8 0 0 0 5 0\ncpu3 10 1 4 100 8 0 0 0 5 0").unwrap();
        let after =
            parse_cpu("cpu 30 1 4 175 13 0 0 0 15 0\ncpu3 30 1 4 175 13 0 0 0 15 0").unwrap();
        assert_eq!(after.total.busy_since(before.total), Some(20));
        assert_eq!(after.cores[&3].busy_since(before.cores[&3]), Some(20));
        assert_eq!(before.total.busy_since(after.total), None);
        assert_eq!(after.total.busy_since(after.total), None);
    }

    #[test]
    fn memory_uses_available_and_distinguishes_unavailable_from_no_swap() {
        let (ram, swap) = parse_memory(
            "MemTotal: 1000 kB\nMemFree: 100 kB\nMemAvailable: 600 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB",
        );
        assert_eq!(ram.unwrap().percent(), 40);
        assert_eq!(swap.unwrap().total_kib, 0);
        assert_eq!(parse_memory("MemTotal: 1000 kB"), (None, None));
    }
}
