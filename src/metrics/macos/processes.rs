use std::{
    ffi::{c_char, c_void},
    io,
    mem::size_of,
    ptr,
};

use crate::metrics::{
    ProcessId,
    process_actions::{ProcessDetails, gone},
    processes::Reading,
};

use libc::{
    PROC_PIDTASKALLINFO, PROC_PIDTBSDINFO, proc_bsdinfo as BsdInfo, proc_taskallinfo as TaskAll,
    rusage_info_v2 as ResourceUsage,
};
const PROC_ALL_PIDS: u32 = 1;
const RUSAGE_INFO_V2: i32 = 2;

#[repr(C)]
#[derive(Default)]
struct Timebase {
    numerator: u32,
    denominator: u32,
}

const _: () = {
    assert!(size_of::<BsdInfo>() == 136);
    assert!(size_of::<ResourceUsage>() == 160);
    assert!(std::mem::offset_of!(BsdInfo, pbi_start_tvsec) == 120);
    assert!(std::mem::offset_of!(ResourceUsage, ri_diskio_bytesread) == 144);
    assert!(size_of::<TaskAll>() == 232);
    assert!(std::mem::offset_of!(TaskAll, ptinfo) == 136);
};

unsafe extern "C" {
    fn proc_listpids(kind: u32, kind_info: u32, data: *mut c_void, size: i32) -> i32;
    fn proc_pidinfo(pid: i32, flavor: i32, argument: u64, data: *mut c_void, size: i32) -> i32;
    fn proc_pid_rusage(pid: i32, flavor: i32, data: *mut ResourceUsage) -> i32;
    fn mach_timebase_info(info: *mut Timebase) -> i32;
}

#[derive(Default)]
pub(super) struct Collector {
    pids: Vec<i32>,
    timebase: Timebase,
}

impl Collector {
    pub(super) fn new() -> Self {
        let mut timebase = Timebase::default();
        // Mach fills the two-field timebase record on success.
        if unsafe { mach_timebase_info(&mut timebase) } != 0 {
            timebase = Timebase::default();
        }
        Self {
            timebase,
            pids: Vec::new(),
        }
    }

    pub(super) fn sample(&mut self) -> Vec<Reading> {
        // With a null buffer, libproc reports the number of bytes to allocate.
        let needed = unsafe { proc_listpids(PROC_ALL_PIDS, 0, ptr::null_mut(), 0) };
        if needed <= 0 {
            return Vec::new();
        }
        let entries = (needed as usize).div_ceil(size_of::<i32>()) + 64;
        self.pids.resize(entries, 0);
        // Keep some space for processes created since the size query.
        let capacity = (entries * size_of::<i32>()).min(i32::MAX as usize) as i32;
        let length =
            unsafe { proc_listpids(PROC_ALL_PIDS, 0, self.pids.as_mut_ptr().cast(), capacity) };
        let count = length.clamp(0, capacity) as usize / size_of::<i32>();
        self.pids[..count]
            .iter()
            .copied()
            .filter(|&pid| pid > 0)
            .filter_map(|pid| read_process(pid, &self.timebase))
            .collect()
    }
}

fn read_process(pid: i32, timebase: &Timebase) -> Option<Reading> {
    let (bsd, threads) = match read_info::<TaskAll>(pid) {
        Ok(info) => (
            info.pbsd,
            u32::try_from(info.ptinfo.pti_threadnum)
                .ok()
                .map(|n| (n, info.ptinfo.pti_numrunning > 0)),
        ),
        Err(_) => (read_info::<BsdInfo>(pid).ok()?, None),
    };
    // rusage_info_v2 consists solely of integer counters and UUID bytes.
    let mut usage: ResourceUsage = unsafe { std::mem::zeroed() };
    // Resource usage is permission-dependent; preserve any metadata already available.
    let available = unsafe { proc_pid_rusage(pid, RUSAGE_INFO_V2, &mut usage) } == 0;
    let version = started(&bsd);
    let name = bsd.pbi_name.map(|c| c as u8);
    let short = bsd.pbi_comm.map(|c| c as u8);
    let command = if name[0] != 0 { &name[..] } else { &short[..] };
    let end = command
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(command.len());
    let cpu_ns = (available && timebase.numerator > 0 && timebase.denominator > 0).then(|| {
        // proc_pid_rusage reports these counters in Mach absolute time units.
        let ticks = u128::from(usage.ri_user_time) + u128::from(usage.ri_system_time);
        (ticks * u128::from(timebase.numerator) / u128::from(timebase.denominator))
            .min(u128::from(u64::MAX)) as u64
    });

    Some(Reading {
        parent_pid: bsd.pbi_ppid,
        id: ProcessId {
            pid: pid as u32,
            started: version,
        },
        uid: bsd.pbi_uid,
        threads,
        command: String::from_utf8_lossy(&command[..end]).into_owned(),
        cpu_ns,
        memory_bytes: available.then_some(usage.ri_phys_footprint),
        disk_bytes: available.then_some([usage.ri_diskio_bytesread, usage.ri_diskio_byteswritten]),
    })
}

fn started(info: &BsdInfo) -> u64 {
    info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec
}

// Only integer-only records with a matching Darwin flavor may implement this trait.
/// # Safety
/// All bytes, including zero, must be valid for the record.
unsafe trait Record {
    const FLAVOR: i32;
}
unsafe impl Record for BsdInfo {
    const FLAVOR: i32 = PROC_PIDTBSDINFO;
}
unsafe impl Record for TaskAll {
    const FLAVOR: i32 = PROC_PIDTASKALLINFO;
}

fn read_info<T: Record>(pid: i32) -> io::Result<T> {
    let mut info = std::mem::MaybeUninit::<T>::zeroed();
    let size = size_of::<T>() as i32;
    // The Record implementation couples the output layout to the flavor.
    if unsafe { proc_pidinfo(pid, T::FLAVOR, 0, info.as_mut_ptr().cast(), size) } == size {
        Ok(unsafe { info.assume_init() })
    } else {
        Err(io::Error::last_os_error())
    }
}

pub(in crate::metrics) fn details(id: ProcessId) -> io::Result<ProcessDetails> {
    let pid = i32::try_from(id.pid).map_err(|_| gone())?;
    let (bsd, threads) = match read_info::<TaskAll>(pid) {
        Ok(info) => (info.pbsd, u32::try_from(info.ptinfo.pti_threadnum).ok()),
        Err(_) => (read_info::<BsdInfo>(pid)?, None),
    };
    if started(&bsd) != id.started {
        return Err(gone());
    }
    Ok(ProcessDetails {
        parent: Some(bsd.pbi_ppid),
        threads,
        state: match bsd.pbi_status {
            1 => Some("Starting"),
            2 => Some("Running"),
            3 => Some("Sleeping"),
            4 => Some("Stopped"),
            5 => Some("Zombie"),
            _ => None,
        },
        started_unix: (bsd.pbi_start_tvsec > 0).then_some(bsd.pbi_start_tvsec),
    })
}

pub(in crate::metrics) fn send_signal(id: ProcessId, signal: i32) -> io::Result<()> {
    #[repr(C)]
    struct BsdWithIdentity {
        bsd: BsdInfo,
        uuid: [u8; 16],
        unique: u64,
        parent: u64,
        generation: i32,
        reserved: u32,
        reserved_more: [u64; 2],
    }
    let pid = i32::try_from(id.pid).map_err(|_| gone())?;
    // XNU flavor 18 returns start time and PID generation from the same process reference.
    unsafe impl Record for BsdWithIdentity {
        const FLAVOR: i32 = 18;
    }
    const _: () = {
        assert!(size_of::<BsdWithIdentity>() == 192);
        assert!(std::mem::offset_of!(BsdWithIdentity, generation) == 168);
    };
    let info = read_info::<BsdWithIdentity>(pid)?;
    if started(&info.bsd) != id.started {
        return Err(gone());
    }
    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    let symbol = unsafe {
        dlsym(
            (-2_isize) as *mut c_void,
            c"proc_signal_with_audittoken".as_ptr(),
        )
    };
    if symbol.is_null() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Identity-safe signalling is unavailable",
        ));
    }
    let send = unsafe {
        std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut u32, i32) -> i32>(symbol)
    };
    let mut token = [0_u32; 8];
    token[5] = id.pid;
    token[7] = info.generation as u32;
    // The kernel checks the generation before delivering the signal.
    let error = unsafe { send(token.as_mut_ptr(), signal) };
    if error == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::process::ExitStatusExt, process::Command};

    #[test]
    fn native_process_identity_and_signals() {
        for signal in [15, 9] {
            let mut child = Command::new("/bin/sleep").arg("10").spawn().unwrap();
            let pid = child.id();
            let result = (|| -> io::Result<()> {
                let bsd = read_info::<BsdInfo>(pid as i32)?;
                let id = ProcessId {
                    pid,
                    started: started(&bsd),
                };
                let wrong = ProcessId {
                    pid,
                    started: id.started + 1,
                };
                assert_eq!(
                    send_signal(wrong, signal).unwrap_err().kind(),
                    io::ErrorKind::NotFound
                );
                assert!(child.try_wait()?.is_none());
                assert_eq!(details(id)?.parent, Some(std::process::id()));
                send_signal(id, signal)
            })();
            if result.is_err() {
                let _ = child.kill();
            }
            let status = child.wait().unwrap();
            result.unwrap();
            assert_eq!(status.signal(), Some(signal));
        }
    }
}
