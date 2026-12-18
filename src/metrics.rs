use std::{
    collections::BTreeMap,
    sync::{Arc, Condvar, Mutex, mpsc::Receiver},
    time::{Duration, Instant},
};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod apple;
#[cfg(any(target_os = "macos", test))]
mod macos;
mod process_actions;
#[cfg(any(target_os = "macos", test))]
mod processes;
#[cfg(any(target_os = "macos", test))]
mod throughput;
pub use process_actions::{
    ProcessDetails, ProcessSignal, account_name, details as process_details, send_signal,
};

pub(crate) const HISTORY_LENGTH: usize = 120;

#[derive(Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProcessId {
    pub pid: u32,
    pub started: u64,
}

pub struct Process {
    pub parent_pid: u32,
    pub user: Option<String>,
    pub id: ProcessId,
    pub command: String,
    pub cpu_ns: Option<u64>,
    pub cpu_percent: Option<f64>,
    pub memory_bytes: Option<u64>,
    pub disk_bytes: Option<[u64; 2]>,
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

    #[cfg(target_os = "macos")]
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
    pub apple: Option<Arc<AppleHardware>>,
}

#[derive(Default)]
pub struct AppleHardware {
    pub fan_rpm: Vec<u32>,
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

#[cfg(not(target_os = "macos"))]
pub fn start(_: Arc<Refresh>) -> Option<Receiver<Snapshot>> {
    None
}

#[cfg(target_os = "macos")]
pub fn start(refresh: Arc<Refresh>) -> Option<Receiver<Snapshot>> {
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || collect(&sender, &refresh));
    Some(receiver)
}

#[cfg(target_os = "macos")]
fn collect(sender: &std::sync::mpsc::SyncSender<Snapshot>, refresh: &Arc<Refresh>) {
    use macos::{CpuTimes, native};
    use std::{collections::VecDeque, sync::mpsc::TrySendError};

    let host = native::Host::new();
    let chip = native::chip_name();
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
        #[cfg(target_arch = "aarch64")]
        let (hardware, initializing) = (apple.poll(refresh), apple.initializing());
        #[cfg(not(target_arch = "aarch64"))]
        let (hardware, initializing): (Option<Arc<AppleHardware>>, bool) = (None, false);
        // Generic C0, C1, ... labels are a fallback for unknown topology only.
        let generic = !initializing && hardware.as_ref().is_none_or(|hw| hw.cpu_tiers.is_empty());
        let cores = cpu
            .as_ref()
            .filter(|_| generic)
            .map_or_else(Vec::new, |current| {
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
        let (disk, disk_volumes) = native::disk(&mut disk);
        let readings = host.processes();
        let snapshot = Snapshot {
            host_chip: chip.clone(),
            uptime: native::uptime(),
            pressure: native::pressure(),
            sampled_at: Some(start),
            sample_times: sample_times.iter().copied().collect(),
            task_counts: processes::task_counts(&readings),
            cpu_percent,
            cores,
            cpu_history: history.iter().copied().collect(),
            load_average: native::load_average(),
            ram,
            memory_details,
            memory_history: memory_history.iter().copied().collect(),
            swap,
            network,
            disk,
            interface_info,
            disk_volumes,
            processes: processes.update(readings, Instant::now()),
            apple: hardware,
        };
        if let Err(TrySendError::Disconnected(_)) = sender.try_send(snapshot) {
            break;
        }
        refresh.wait(start);
    }
}
