use std::{collections::HashMap, time::Instant};

use super::{Process, ProcessId, TaskCounts};

pub(super) struct Reading {
    pub parent_pid: u32,
    pub uid: u32,
    pub threads: Option<(u32, bool)>,
    pub id: ProcessId,
    pub command: String,
    pub cpu_ns: Option<u64>,
    pub memory_bytes: Option<u64>,
    pub disk_bytes: Option<[u64; 2]>,
}

pub(super) fn task_counts(readings: &[Reading]) -> Option<TaskCounts> {
    let mut measured = 0;
    let mut threads = 0;
    let mut running = 0;
    for (count, active) in readings.iter().filter_map(|r| r.threads) {
        threads += u64::from(count);
        running += usize::from(active);
        measured += 1;
    }
    (measured > 0).then_some(TaskCounts {
        threads,
        running,
        partial: measured < readings.len(),
    })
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
                    user: Some(
                        super::account_name(reading.uid).unwrap_or_else(|| reading.uid.to_string()),
                    ),
                    id: reading.id,
                    parent_pid: reading.parent_pid,
                    command: if reading.command.contains(char::is_control) {
                        reading.command.replace(char::is_control, "�")
                    } else {
                        reading.command
                    },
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

    fn record(pid: u32, started: u64, cpu_ns: u64) -> Reading {
        Reading {
            parent_pid: 0,
            threads: None,
            id: ProcessId { pid, started },
            uid: 1000,
            command: "worker\nname".into(),
            cpu_ns: Some(cpu_ns),
            memory_bytes: None,
            disk_bytes: None,
        }
    }

    #[test]
    fn plain_commands_reuse_the_original_allocation() {
        let mut reading = record(5, 1, 0);
        reading.command = "Editor 测试".into();
        let original = reading.command.as_ptr();
        let rows = Sampler::default().update(vec![reading], Instant::now());
        assert_eq!(rows[0].command.as_ptr(), original);
    }

    #[test]
    fn task_counts_mark_missing_thread_data_as_partial() {
        let mut initial = vec![record(1, 1, 10), record(2, 1, 20)];
        assert!(task_counts(&initial).is_none());
        initial[0].threads = Some((4, true));
        let counts = task_counts(&initial).unwrap();
        assert_eq!(
            (counts.threads, counts.running, counts.partial),
            (4, 1, true)
        );
    }

    #[test]
    fn rates_sort_measured_processes_and_reset_on_pid_reuse() {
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
