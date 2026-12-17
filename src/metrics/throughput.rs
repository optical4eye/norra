use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

use super::HISTORY_LENGTH;

#[derive(Clone, Copy)]
pub(super) struct IoCounters {
    pub bytes: [u64; 2],
    pub operations: Option<[u64; 2]>,
}

impl From<[u64; 2]> for IoCounters {
    fn from(bytes: [u64; 2]) -> Self {
        Self {
            bytes,
            operations: None,
        }
    }
}

pub struct Throughput {
    pub device: String,
    pub total_bytes: [u64; 2],
    pub bytes_per_second: Option<[u64; 2]>,
    pub iops: Option<[f64; 2]>,
    pub history: [Vec<u8>; 2],
}

#[derive(Default)]
pub struct Throughputs {
    pub devices: Vec<Throughput>,
    pub all: Option<Throughput>,
    pub active: Option<usize>,
}

impl Throughputs {
    pub fn active(&self) -> Option<&Throughput> {
        self.active.and_then(|index| self.devices.get(index))
    }
}

#[derive(Default)]
pub(super) struct Collector {
    devices: BTreeMap<String, Device>,
    selected: Option<String>,
    last_sample: Option<Instant>,
    aggregate: VecDeque<[u64; 2]>,
}

struct Device {
    counters: IoCounters,
    iops: Option<[f64; 2]>,
    bytes_per_second: Option<[u64; 2]>,
    history: VecDeque<[u64; 2]>,
}

impl Collector {
    #[cfg(target_os = "linux")]
    pub(super) fn network(&mut self) -> Throughputs {
        let text = std::fs::read_to_string("/proc/net/dev").unwrap_or_default();
        self.update(
            parse_network(&text),
            Instant::now(),
            |name| name.starts_with("eth") || name.starts_with("en") || name.starts_with("wl"),
            None,
        )
    }

    #[cfg(target_os = "linux")]
    pub(super) fn disk(&mut self) -> Throughputs {
        let text = std::fs::read_to_string("/proc/diskstats").unwrap_or_default();
        let devices = parse_disk(&text)
            .filter(|(name, _)| {
                std::fs::read_link(format!("/sys/block/{name}"))
                    .is_ok_and(|path| !path.components().any(|part| part.as_os_str() == "virtual"))
            })
            .collect();
        self.update(devices, Instant::now(), |_| true, None)
    }

    pub(super) fn update(
        &mut self,
        current: BTreeMap<String, impl Into<IoCounters>>,
        now: Instant,
        aggregate_member: impl Fn(&str) -> bool,
        preferred: Option<&str>,
    ) -> Throughputs {
        let elapsed = self
            .last_sample
            .replace(now)
            .map(|previous| now.duration_since(previous));
        let mut previous = std::mem::take(&mut self.devices);
        for (name, counters) in current {
            let counters = counters.into();
            let device = if let Some(mut device) = previous.remove(&name) {
                device.bytes_per_second = elapsed.and_then(|elapsed| {
                    delta_rates(counters.bytes, device.counters.bytes, elapsed)
                });
                device.iops = counters
                    .operations
                    .zip(device.counters.operations)
                    .zip(elapsed)
                    .and_then(|((now, before), elapsed)| {
                        let seconds = elapsed.as_secs_f64();
                        if seconds == 0.0 {
                            return None;
                        }
                        Some([
                            now[0].checked_sub(before[0])? as f64 / seconds,
                            now[1].checked_sub(before[1])? as f64 / seconds,
                        ])
                    });
                if let Some(rates) = device.bytes_per_second {
                    push(&mut device.history, rates);
                } else {
                    device.history.clear();
                }
                device.counters = counters;
                device
            } else {
                Device {
                    counters,
                    iops: None,
                    bytes_per_second: None,
                    history: VecDeque::new(),
                }
            };
            self.devices.insert(name, device);
        }

        let mut totals: Option<[u64; 2]> = None;
        let mut rates = Some([0_u64; 2]);
        let mut iops = Some([0.0_f64; 2]);
        for (name, device) in &self.devices {
            if !aggregate_member(name) {
                continue;
            }
            totals = Some(add(totals.unwrap_or_default(), device.counters.bytes));
            rates = rates
                .zip(device.bytes_per_second)
                .map(|(sum, rates)| add(sum, rates));
            iops = iops
                .zip(device.iops)
                .map(|(sum, iops)| [sum[0] + iops[0], sum[1] + iops[1]]);
        }
        let all = if let Some(totals) = totals {
            if let Some(rates) = rates {
                push(&mut self.aggregate, rates);
            } else {
                self.aggregate.clear();
            }
            Some(reading("All", totals, rates, iops, &self.aggregate))
        } else {
            self.aggregate.clear();
            None
        };
        // Keep the current device on ties so idle samples don't change the pane.
        let active = self
            .devices
            .iter()
            .enumerate()
            .max_by_key(|(_, (name, device))| {
                (
                    preferred == Some(name.as_str()),
                    device.bytes_per_second.map(|[a, b]| a.saturating_add(b)),
                    self.selected.as_ref() == Some(*name),
                )
            });
        self.selected = active.map(|(_, (name, _))| name.clone());
        Throughputs {
            devices: self
                .devices
                .iter()
                .map(|(name, device)| {
                    reading(
                        name,
                        device.counters.bytes,
                        device.bytes_per_second,
                        device.iops,
                        &device.history,
                    )
                })
                .collect(),
            all,
            active: active.map(|(index, _)| index),
        }
    }
}

fn add(a: [u64; 2], b: [u64; 2]) -> [u64; 2] {
    [a[0].saturating_add(b[0]), a[1].saturating_add(b[1])]
}

fn push(history: &mut VecDeque<[u64; 2]>, rates: [u64; 2]) {
    if history.len() == HISTORY_LENGTH {
        history.pop_front();
    }
    history.push_back(rates);
}

fn reading(
    name: &str,
    total_bytes: [u64; 2],
    bytes_per_second: Option<[u64; 2]>,
    iops: Option<[f64; 2]>,
    samples: &VecDeque<[u64; 2]>,
) -> Throughput {
    let peak = samples.iter().flatten().copied().max().unwrap_or(0).max(1);
    let history = [0, 1].map(|series| {
        samples
            .iter()
            .map(|pair| (u128::from(pair[series]) * 100).div_ceil(u128::from(peak)) as u8)
            .collect()
    });
    Throughput {
        device: name.to_owned(),
        total_bytes,
        bytes_per_second,
        iops,
        history,
    }
}

fn delta_rates(counters: [u64; 2], previous: [u64; 2], elapsed: Duration) -> Option<[u64; 2]> {
    let nanos = elapsed.as_nanos();
    if nanos == 0 {
        return None;
    }
    let rate = |index: usize| {
        let delta = counters[index].checked_sub(previous[index])?;
        let bytes = u128::from(delta) * 1_000_000_000 / nanos;
        Some(bytes.min(u128::from(u64::MAX)) as u64)
    };
    Some([rate(0)?, rate(1)?])
}

#[cfg(target_os = "linux")]
fn parse_network(text: &str) -> BTreeMap<String, [u64; 2]> {
    text.lines()
        .filter_map(|line| {
            let (name, data) = line.rsplit_once(':')?;
            let name = name.trim();
            if name == "lo" || name.is_empty() {
                return None;
            }
            let mut columns = data.split_whitespace();
            let received = columns.next()?.parse().ok()?;
            let sent = columns.nth(7)?.parse().ok()?;
            Some((name.to_owned(), [received, sent]))
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn parse_disk(text: &str) -> impl Iterator<Item = (String, [u64; 2])> + '_ {
    text.lines().filter_map(|line| {
        let mut columns = line.split_whitespace();
        let name = columns.nth(2)?;
        let read = columns.nth(2)?.parse::<u64>().ok()?.checked_mul(512)?;
        let write = columns.nth(3)?.parse::<u64>().ok()?.checked_mul(512)?;
        Some((name.to_owned(), [read, write]))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn proc_columns_provide_cumulative_byte_counters() {
        let network = "lo: 6 0 0 0 0 0 0 0 6 0\neth0: 123 0 0 0 0 0 0 0 987 0";
        assert_eq!(
            parse_network(network),
            BTreeMap::from([("eth0".to_owned(), [123, 987])])
        );
        let disk = "8 0 sda 1 2 3 4 5 6 7 8 9 10 11";
        assert_eq!(
            parse_disk(disk).next(),
            Some(("sda".to_owned(), [1536, 3584]))
        );
    }

    #[test]
    fn rates_use_elapsed_time_and_device_histories_stay_separate() {
        let mut collector = Collector::default();
        let now = Instant::now();
        let pair = |a, b| BTreeMap::from([("a".to_owned(), a), ("b".to_owned(), b)]);
        let first = collector.update(pair([100, 100], [1000, 1000]), now, |_| true, None);
        assert_eq!(first.active().unwrap().bytes_per_second, None);
        let batch = collector.update(
            pair([500, 300], [1200, 1000]),
            now + Duration::from_secs(2),
            |_| true,
            None,
        );
        let reading = batch.active().unwrap();
        assert_eq!(reading.device, "a");
        assert_eq!(reading.bytes_per_second, Some([200, 100]));
        assert_eq!(reading.history, [vec![100], vec![50]]);
        assert_eq!(batch.all.unwrap().bytes_per_second, Some([300, 100]));

        let batch = collector.update(
            pair([1, 1], [1900, 1000]),
            now + Duration::from_secs(3),
            |name| name == "b",
            None,
        );
        let reading = batch.active().unwrap();
        assert_eq!(reading.device, "b");
        assert_eq!(reading.history, [vec![15, 100], vec![0, 0]]);
        assert_eq!(batch.all.unwrap().total_bytes, [1900, 1000]);

        let reset = collector.update(
            BTreeMap::from([("a".to_owned(), [2, 1])]),
            now + Duration::from_secs(4),
            |_| true,
            None,
        );
        let reset = reset.active().unwrap();
        assert_eq!(reset.bytes_per_second, Some([1, 0]));
        assert_eq!(reset.history, [vec![100], vec![0]]);
    }
}
