use std::{collections::HashMap, time::Instant};

#[derive(Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProcessId {
    pub pid: u32,
    pub started: u64,
}

pub(super) struct Reading {
    pub threads: Option<(u32, bool)>,
    pub id: ProcessId,
    pub uid: Option<u32>,
    pub command: String,
    pub cpu_ns: Option<u64>,
    pub memory_bytes: Option<u64>,
    pub disk_bytes: Option<[u64; 2]>,
}

pub struct Process {
    pub user: Option<String>,
    pub id: ProcessId,
    pub uid: Option<u32>,
    pub command: String,
    pub cpu_ns: Option<u64>,
    pub cpu_percent: Option<f64>,
    pub memory_bytes: Option<u64>,
    pub disk_bytes: Option<[u64; 2]>,
}

#[derive(Default)]
pub(super) struct Sampler {
    previous: HashMap<ProcessId, u64>,
    current: HashMap<ProcessId, u64>,
    last_sample: Option<Instant>,
}

impl Sampler {
    pub(super) fn update(&mut self, readings: Vec<Reading>, now: Instant) -> Vec<Process> {
        let elapsed = self
            .last_sample
            .replace(now)
            .map(|last| now.duration_since(last));
        self.current.clear();
        let mut rows = readings
            .into_iter()
            .map(|reading| {
                let cpu_percent = reading.cpu_ns.and_then(|total| {
                    self.current.insert(reading.id, total);
                    let before = *self.previous.get(&reading.id)?;
                    let elapsed = elapsed?.as_secs_f64();
                    (elapsed > 0.0)
                        .then_some(total.checked_sub(before)? as f64 / (elapsed * 10_000_000.0))
                });
                Process {
                    user: reading
                        .uid
                        .map(|uid| super::account_name(uid).unwrap_or_else(|| uid.to_string())),
                    id: reading.id,
                    uid: reading.uid,
                    command: reading.command.replace(char::is_control, "�"),
                    cpu_ns: reading.cpu_ns,
                    cpu_percent,
                    memory_bytes: reading.memory_bytes,
                    disk_bytes: reading.disk_bytes,
                }
            })
            .collect::<Vec<_>>();
        rows.sort_unstable_by(|a, b| {
            b.cpu_percent
                .unwrap_or(-1.0)
                .total_cmp(&a.cpu_percent.unwrap_or(-1.0))
                .then(a.id.cmp(&b.id))
        });
        std::mem::swap(&mut self.previous, &mut self.current);
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn rates_sort_measured_processes_and_reset_on_pid_reuse() {
        let record = |pid, started, cpu_ns| Reading {
            threads: None,
            id: ProcessId { pid, started },
            uid: Some(1000),
            command: "worker\nname".into(),
            cpu_ns: Some(cpu_ns),
            memory_bytes: None,
            disk_bytes: None,
        };
        let mut sampler = Sampler::default();
        let now = Instant::now();
        sampler.update(vec![record(1, 1, 10), record(2, 1, 20)], now);
        let rows = sampler.update(
            vec![record(1, 2, 5_000_000_000), record(2, 1, 3_000_000_020)],
            now + Duration::from_secs(2),
        );
        assert_eq!(rows[0].id.pid, 2);
        assert_eq!(rows[0].cpu_percent, Some(150.0));
        assert_eq!(rows[1].cpu_percent, None);
        assert_eq!(rows[0].command, "worker�name");
    }
}
