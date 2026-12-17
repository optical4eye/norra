use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        Arc, Condvar, Mutex,
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod apple;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "macos", test))]
mod macos;
mod process_actions;
mod processes;
mod throughput;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos::native as platform;
pub use process_actions::{
    ProcessDetails, ProcessSignal, account_name, details as process_details, send_signal,
};
pub use processes::{Process, ProcessId};
pub use throughput::{Throughput, Throughputs};

pub(crate) const HISTORY_LENGTH: usize = 120;

pub struct TaskCounts {
    pub threads: u64,
    pub running: usize,
    pub partial: bool,
}

pub struct Refresh {
    interval: Mutex<Duration>,
    changed: Condvar,
}

impl Refresh {
    pub fn new(milliseconds: u64) -> Self {
        Self {
            interval: Mutex::new(Duration::from_millis(milliseconds)),
            changed: Condvar::new(),
        }
    }

    pub fn set(&self, milliseconds: u64) {
        *self.interval.lock().unwrap() = Duration::from_millis(milliseconds);
        self.changed.notify_all();
    }

    fn wait(&self, since: Instant) {
        let mut interval = self.interval.lock().unwrap();
        while let Some(remaining) = interval.checked_sub(since.elapsed()) {
            interval = self.changed.wait_timeout(interval, remaining).unwrap().0;
        }
    }
}

#[derive(Default)]
pub struct Snapshot {
    pub pressure: Option<MemoryPressure>,
    pub host_chip: Option<String>,
    pub uptime: Option<u64>,
    pub sampled_at: Option<Instant>,
    pub sample_times: Vec<Instant>,
    pub task_counts: Option<TaskCounts>,
    pub cpu_percent: Option<u8>,
    pub cores: Vec<(usize, Option<u8>)>,
    pub cpu_history: Vec<u8>,
    pub load_average: Option<[f64; 3]>,
    pub ram: Option<Memory>,
    pub memory_details: MemoryDetails,
    pub memory_history: Vec<u8>,
    pub swap: Option<Memory>,
    pub network: Throughputs,
    pub disk: Throughputs,
    pub interface_info: BTreeMap<String, InterfaceInfo>,
    pub disk_volumes: Vec<DiskVolume>,
    pub processes: Vec<Process>,
    pub apple: Option<AppleHardware>,
}

#[derive(Clone, Default)]
pub struct AppleHardware {
    pub chip_name: Option<String>,
    pub uptime: Option<u64>,
    pub cpu: Sensors,
    pub cpu_tiers: Vec<CpuTier>,
    pub gpu: Gpu,
    pub memory_pressure: Option<MemoryPressure>,
}

#[derive(Clone, Copy, Default)]
pub struct Sensors {
    pub temperature_c: Option<f32>,
    pub frequency_mhz: Option<u32>,
    pub power_w: Option<f32>,
}

#[derive(Clone, Default)]
pub struct Gpu {
    pub core_count: Option<u8>,
    pub active_percent: Option<u8>,
    pub history: Vec<u8>,
    pub sensors: Sensors,
}

#[derive(Clone)]
pub struct CpuTier {
    pub kind: CoreKind,
    pub frequency_mhz: Option<u32>,
    pub active_percent: Option<u8>,
    pub cores: Vec<Option<u8>>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CoreKind {
    Super,
    Performance,
    Efficiency,
}

#[derive(Clone, Copy)]
pub enum MemoryPressure {
    Normal,
    Warning,
    Critical,
}

#[derive(Default)]
pub struct InterfaceInfo {
    pub addresses: Vec<std::net::IpAddr>,
    pub up: bool,
    pub speed_bps: Option<u64>,
}

pub struct DiskVolume {
    pub mount: String,
    pub total_kib: u64,
    pub used_kib: u64,
    pub free_kib: u64,
}

#[derive(Default)]
pub struct MemoryDetails {
    pub wired_kib: Option<u64>,
    pub compressed_kib: Option<u64>,
    pub cached_kib: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory {
    pub total_kib: u64,
    pub used_kib: u64,
}

impl Snapshot {
    pub fn memory_pressure(&self) -> Option<MemoryPressure> {
        self.apple
            .as_ref()
            .and_then(|a| a.memory_pressure)
            .or(self.pressure)
    }
}

impl Memory {
    pub fn percent(self) -> u8 {
        if self.total_kib == 0 {
            return 0;
        }
        let total = u128::from(self.total_kib);
        ((u128::from(self.used_kib) * 100 + total / 2) / total) as u8
    }
}

pub fn start(refresh: Arc<Refresh>) -> Option<Receiver<Snapshot>> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let (sender, receiver) = mpsc::sync_channel(1);
        thread::spawn(move || collect(sender, &refresh));
        Some(receiver)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    None
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn collect(sender: SyncSender<Snapshot>, refresh: &Arc<Refresh>) {
    let host = platform::Host::new();
    #[cfg(target_os = "macos")]
    let chip = platform::chip_name();
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    let mut apple = apple::Collector::new(refresh);
    let mut sample_times = VecDeque::with_capacity(HISTORY_LENGTH);
    let mut previous_cpu = None;
    let mut history = VecDeque::with_capacity(HISTORY_LENGTH);
    let mut memory_history = VecDeque::with_capacity(HISTORY_LENGTH);
    let mut network = throughput::Collector::default();
    let mut disk = throughput::Collector::default();
    let mut processes = processes::Sampler::default();
    loop {
        let start = Instant::now();
        if sample_times.len() == HISTORY_LENGTH {
            sample_times.pop_front();
        }
        sample_times.push_back(start);
        let cpu = host.cpu();
        let cpu_percent = cpu.as_ref().zip(previous_cpu.as_ref()).and_then(
            |(current, previous): (&CpuTimes, &CpuTimes)| current.total.busy_since(previous.total),
        );
        let cores = cpu.as_ref().map_or_else(Vec::new, |current| {
            current
                .cores
                .iter()
                .map(|(&id, &times)| {
                    let percent = previous_cpu
                        .as_ref()
                        .and_then(|previous| previous.cores.get(&id))
                        .and_then(|&previous| times.busy_since(previous));
                    (id, percent)
                })
                .collect()
        });
        previous_cpu = cpu;
        if let Some(percent) = cpu_percent {
            if history.len() == HISTORY_LENGTH {
                history.pop_front();
            }
            history.push_back(percent);
        } else {
            history.clear();
        }
        let (ram, swap, memory_details) = host.memory();
        if let Some(ram) = ram {
            if memory_history.len() == HISTORY_LENGTH {
                memory_history.pop_front();
            }
            memory_history.push_back(ram.percent());
        } else {
            memory_history.clear();
        }
        let (network, interface_info) = host.network(&mut network);
        let (disk, disk_volumes) = host.disk(&mut disk);
        let readings = host.processes();
        let mut measured = 0;
        let mut threads = 0;
        let mut running = 0;
        for (count, active) in readings.iter().filter_map(|r| r.threads) {
            threads += u64::from(count);
            running += usize::from(active);
            measured += 1;
        }
        let snapshot = Snapshot {
            #[cfg(target_os = "macos")]
            host_chip: chip.clone(),
            #[cfg(target_os = "macos")]
            uptime: platform::uptime(),
            #[cfg(target_os = "macos")]
            pressure: platform::pressure(),
            #[cfg(not(target_os = "macos"))]
            pressure: None,
            #[cfg(not(target_os = "macos"))]
            host_chip: None,
            #[cfg(not(target_os = "macos"))]
            uptime: None,
            sampled_at: Some(start),
            sample_times: sample_times.iter().copied().collect(),
            task_counts: (measured > 0).then_some(TaskCounts {
                threads,
                running,
                partial: measured < readings.len(),
            }),
            cpu_percent,
            cores,
            cpu_history: history.iter().copied().collect(),
            load_average: host.load_average(),
            ram,
            memory_details,
            memory_history: memory_history.iter().copied().collect(),
            swap,
            network,
            disk,
            interface_info,
            disk_volumes,
            processes: processes.update(readings, Instant::now()),
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            apple: apple.poll(refresh),
            #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
            apple: None,
        };
        if let Err(TrySendError::Disconnected(_)) = sender.try_send(snapshot) {
            break;
        }
        refresh.wait(start);
    }
}

struct CpuTimes {
    total: Counters,
    cores: BTreeMap<usize, Counters>,
}

#[derive(Clone, Copy)]
struct Counters([u64; 8]);

impl Counters {
    fn busy_since(self, previous: Self) -> Option<u8> {
        let mut total = 0;
        let mut idle = 0;
        for (index, (now, before)) in self.0.into_iter().zip(previous.0).enumerate() {
            // Linux iowait can decrease without a reset.
            let delta = if index == 4 {
                now.saturating_sub(before)
            } else {
                now.checked_sub(before)?
            };
            total += delta;
            if matches!(index, 3 | 4) {
                idle += delta;
            }
        }
        (total > 0).then(|| (((total - idle) * 100 + total / 2) / total) as u8)
    }
}
