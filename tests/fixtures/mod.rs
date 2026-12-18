use norra::metrics::{self, *};
const MEMORY_HISTORY: &[u8] = &[35, 38, 40, 42, 45, 50, 54];
pub struct Process {
    pub pid: u32,
    pub user: &'static str,
    pub cpu: f32,
    pub memory_mib: u32,
    pub io_read_kib: u32,
    pub io_write_kib: u32,
    pub time: &'static str,
    pub command: &'static str,
}

pub const PROCESSES: &[Process] = &[
    Process {
        pid: 42137,
        user: "user",
        cpu: 12.8,
        memory_mib: 1343,
        io_read_kib: 1229,
        io_write_kib: 64,
        time: "1:23:45",
        command: "Safari",
    },
    Process {
        pid: 398,
        user: "_windowserver",
        cpu: 6.4,
        memory_mib: 803,
        io_read_kib: 24,
        io_write_kib: 8,
        time: "0:42:17",
        command: "WindowServer",
    },
    Process {
        pid: 768,
        user: "user",
        cpu: 4.8,
        memory_mib: 425,
        io_read_kib: 512,
        io_write_kib: 160,
        time: "0:18:27",
        command: "Activity Monitor",
    },
    Process {
        pid: 31452,
        user: "user",
        cpu: 3.9,
        memory_mib: 1608,
        io_read_kib: 9626,
        io_write_kib: 3174,
        time: "0:37:02",
        command: "Xcode",
    },
    Process {
        pid: 1482,
        user: "user",
        cpu: 2.3,
        memory_mib: 296,
        io_read_kib: 1638,
        io_write_kib: 424,
        time: "0:07:31",
        command: "Finder",
    },
    Process {
        pid: 5021,
        user: "user",
        cpu: 1.9,
        memory_mib: 176,
        io_read_kib: 512,
        io_write_kib: 128,
        time: "0:05:46",
        command: "iTerm2",
    },
    Process {
        pid: 920,
        user: "user",
        cpu: 1.2,
        memory_mib: 48,
        io_read_kib: 96,
        io_write_kib: 32,
        time: "0:02:14",
        command: "norra",
    },
    Process {
        pid: 344,
        user: "root",
        cpu: 0.6,
        memory_mib: 384,
        io_read_kib: 0,
        io_write_kib: 0,
        time: "0:41:07",
        command: "kernel_task",
    },
    Process {
        pid: 4482,
        user: "user",
        cpu: 0.4,
        memory_mib: 24,
        io_read_kib: 16,
        io_write_kib: 8,
        time: "0:00:12",
        command: "corespotlightd",
    },
    Process {
        pid: 620,
        user: "user",
        cpu: 0.3,
        memory_mib: 128,
        io_read_kib: 64,
        io_write_kib: 64,
        time: "0:01:49",
        command: "Dock",
    },
];

pub const CPU_HISTORY: &[u8] = &[
    14, 14, 13, 23, 13, 13, 14, 31, 40, 30, 13, 14, 14, 14, 14, 30, 40, 31, 22, 22, 22, 22, 31, 39,
    40, 30, 31, 50, 60, 80, 80, 69, 69, 50, 40, 31, 31, 22, 39, 22, 13, 14, 14, 12, 23, 22, 31, 31,
    22, 30, 40, 40, 31, 31, 22, 14, 14, 14, 31, 40, 30, 22, 13, 39, 40, 31, 22, 31, 50, 69, 80, 98,
    69, 48, 31, 40, 22, 13, 30, 39, 31, 22, 13, 13, 22, 22, 31, 31, 22, 13, 13, 22, 31, 48, 48, 59,
    58, 39, 22, 38, 48,
];
pub const GPU_HISTORY: &[u8] = &[
    15, 18, 27, 38, 27, 16, 16, 16, 16, 37, 38, 27, 16, 27, 38, 27, 27, 38, 57, 57, 37, 38, 26, 16,
    15, 16, 18, 24, 37, 38, 27, 16, 16, 37, 48, 57, 68, 57, 38, 27, 16, 5,
];
pub const NETWORK_RX_HISTORY: &[u8] = &[
    31, 28, 11, 31, 11, 11, 34, 50, 28, 11, 11, 31, 31, 28, 11, 31, 50, 48, 31, 50, 75, 95, 75, 34,
    34, 11, 11, 28, 28, 8, 34, 31, 11, 14, 31, 53, 78, 56, 34, 28,
];
pub const NETWORK_TX_HISTORY: &[u8] = &[
    13, 13, 13, 33, 13, 13, 56, 39, 13, 13, 13, 33, 36, 13, 16, 13, 59, 85, 62, 39, 13, 36, 33, 13,
    13, 13, 13, 39, 36, 13, 13, 10, 13, 13, 36, 33, 13, 13, 39, 82, 59, 33, 33,
];
pub const DISK_READ_HISTORY: &[u8] = &[
    31, 31, 15, 15, 15, 33, 49, 31, 33, 13, 15, 28, 33, 31, 15, 15, 31, 51, 75, 90, 51, 31, 33, 15,
    13, 13, 13, 31, 49, 33, 33, 15, 15, 31, 28, 15, 33, 51, 75, 54, 33, 33,
];
pub const DISK_WRITE_HISTORY: &[u8] = &[
    13, 13, 13, 13, 34, 13, 13, 40, 60, 13, 13, 13, 37, 34, 17, 13, 13, 40, 81, 57, 13, 13, 37, 13,
    13, 13, 13, 40, 84, 57, 37, 13, 13, 13, 34, 30, 13, 13, 13, 40, 40, 13, 13,
];

pub fn snapshot() -> Snapshot {
    let device = |name: &str, rates, primary: &[u8], secondary: &[u8]| {
        let make = || Throughput {
            device: name.to_owned(),
            total_bytes: [0, 0],
            bytes_per_second: Some(rates),
            iops: None,
            history: [primary.to_vec(), secondary.to_vec()],
        };
        Throughputs {
            devices: vec![make()],
            all: Some(make()),
            active: Some(0),
        }
    };
    Snapshot {
        processes: PROCESSES
            .iter()
            .map(|p| metrics::Process {
                parent_pid: 0,
                id: ProcessId {
                    pid: p.pid,
                    started: 1,
                },
                user: Some(p.user.to_owned()),
                command: p.command.to_owned(),
                cpu_percent: Some(f64::from(p.cpu)),
                memory_bytes: Some(u64::from(p.memory_mib) * 1048576),
                disk_bytes: Some([
                    u64::from(p.io_read_kib) * 1024,
                    u64::from(p.io_write_kib) * 1024,
                ]),
                cpu_ns: Some(
                    p.time
                        .split(':')
                        .fold(0u64, |n, v| n * 60 + v.parse::<u64>().unwrap())
                        * 1_000_000_000,
                ),
            })
            .collect(),
        task_counts: Some(TaskCounts {
            threads: 1847,
            running: 4,
            partial: false,
        }),
        network: device(
            "en0",
            [2_800_000, 124_000],
            NETWORK_RX_HISTORY,
            NETWORK_TX_HISTORY,
        ),
        disk: device(
            "disk0",
            [36_200_000, 5_100_000],
            DISK_READ_HISTORY,
            DISK_WRITE_HISTORY,
        ),
        cpu_percent: Some(20),
        cpu_history: CPU_HISTORY.to_vec(),
        memory_history: MEMORY_HISTORY.to_vec(),
        load_average: Some([1.24, 0.82, 0.65]),
        ram: Some(Memory {
            total_kib: 16 * 1048576,
            used_kib: 9017754,
        }),
        swap: Some(Memory {
            total_kib: 4 * 1048576,
            used_kib: 320000,
        }),
        apple: Some(std::sync::Arc::new(AppleHardware {
            fan_rpm: Vec::new(),
            chip_name: Some("Apple M4".into()),
            uptime: Some(45240),
            cpu: Sensors {
                temperature_c: Some(42.),
                frequency_mhz: Some(3400),
                power_w: Some(8.1),
            },
            cpu_tiers: vec![
                CpuTier {
                    kind: CoreKind::Performance,
                    frequency_mhz: Some(3400),
                    active_percent: Some(28),
                    cores: vec![Some(24), Some(31), Some(28), Some(22)],
                },
                CpuTier {
                    kind: CoreKind::Efficiency,
                    frequency_mhz: Some(2100),
                    active_percent: Some(9),
                    cores: vec![Some(9); 6],
                },
            ],
            gpu: Gpu {
                core_count: Some(10),
                active_percent: Some(42),
                history: GPU_HISTORY.to_vec(),
                sensors: Sensors {
                    temperature_c: Some(54.),
                    frequency_mhz: Some(1380),
                    power_w: Some(4.6),
                },
            },
            memory_pressure: Some(MemoryPressure::Normal),
        })),
        ..Snapshot::default()
    }
}
