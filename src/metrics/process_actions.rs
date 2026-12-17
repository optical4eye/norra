use std::{
    collections::BTreeMap,
    ffi::CStr,
    io, ptr,
    sync::{Mutex, OnceLock},
};

use super::ProcessId;

pub fn account_name(uid: u32) -> Option<String> {
    static ACCOUNTS: OnceLock<Mutex<BTreeMap<u32, Option<String>>>> = OnceLock::new();
    let mut names = ACCOUNTS.get_or_init(Mutex::default).lock().ok()?;
    names
        .entry(uid)
        .or_insert_with(|| {
            // passwd contains only integer fields and nullable C pointers.
            let mut account: libc::passwd = unsafe { std::mem::zeroed() };
            let mut result = ptr::null_mut();
            let mut buffer = [0_u8; 4096];
            // The returned name points into the supplied buffer until it is copied.
            if unsafe {
                libc::getpwuid_r(
                    uid,
                    &mut account,
                    buffer.as_mut_ptr().cast(),
                    buffer.len(),
                    &mut result,
                )
            } != 0
                || !ptr::eq(result, &account)
            {
                return None;
            }
            let offset = account.pw_name.addr().checked_sub(buffer.as_ptr().addr())?;
            let name = CStr::from_bytes_until_nul(buffer.get(offset..)?).ok()?;
            Some(name.to_string_lossy().into_owned())
        })
        .clone()
}

#[derive(Default)]
pub struct ProcessDetails {
    pub parent: Option<u32>,
    pub threads: Option<u32>,
    pub state: Option<&'static str>,
    pub started_unix: Option<u64>,
}

#[derive(Clone, Copy)]
pub enum ProcessSignal {
    Term,
    Kill,
}

impl ProcessSignal {
    fn number(self) -> i32 {
        match self {
            Self::Term => 15,
            Self::Kill => 9,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Term => "SIGTERM",
            Self::Kill => "SIGKILL",
        }
    }
}

pub fn details(id: ProcessId) -> io::Result<ProcessDetails> {
    #[cfg(target_os = "macos")]
    {
        super::macos::processes::details(id)
    }
    #[cfg(target_os = "linux")]
    {
        let text = linux_stat(id)?;
        let (_, data) = text.rsplit_once(')').ok_or_else(gone)?;
        let fields: Vec<_> = data.split_whitespace().collect();
        let started_unix = std::fs::read_to_string("/proc/stat")
            .ok()
            .and_then(|system| {
                let boot: u64 = system
                    .lines()
                    .find_map(|line| line.strip_prefix("btime "))?
                    .parse()
                    .ok()?;
                let ticks = super::linux::ticks_per_second()?;
                boot.checked_add(id.started / ticks)
            });
        Ok(ProcessDetails {
            parent: fields.get(1).and_then(|value| value.parse().ok()),
            threads: fields.get(17).and_then(|value| value.parse().ok()),
            state: match fields.first().copied() {
                Some("R") => Some("Running"),
                Some("S" | "D" | "I") => Some("Sleeping"),
                Some("T" | "t") => Some("Stopped"),
                Some("Z") => Some("Zombie"),
                _ => None,
            },
            started_unix,
        })
    }
}

pub(crate) fn gone() -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        "Process exited or its PID was reused",
    )
}

pub fn send_signal(id: ProcessId, signal: ProcessSignal) -> io::Result<()> {
    if id.pid <= 1 || id.pid == std::process::id() || id.started == 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Protected process",
        ));
    }
    #[cfg(target_os = "macos")]
    {
        super::macos::processes::send_signal(id, signal.number())
    }
    #[cfg(target_os = "linux")]
    {
        use std::{
            ffi::c_long,
            os::fd::{AsRawFd, FromRawFd, OwnedFd},
        };
        unsafe extern "C" {
            fn syscall(number: c_long, ...) -> c_long;
        }
        // Linux assigns these numbers on x86_64 and aarch64. The fd pins the process instance.
        #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Process handles are unavailable",
        ));
        #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
        {
            let fd = unsafe { syscall(434, id.pid as i32, 0_u32) };
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
            linux_stat(id)?;
            let result = unsafe {
                syscall(
                    424,
                    fd.as_raw_fd(),
                    signal.number(),
                    ptr::null::<std::ffi::c_void>(),
                    0_u32,
                )
            };
            if result == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn linux_stat(id: ProcessId) -> io::Result<String> {
    let text = std::fs::read_to_string(format!("/proc/{}/stat", id.pid))?;
    let (_, tail) = text.rsplit_once(')').ok_or_else(gone)?;
    if tail
        .split_whitespace()
        .nth(19)
        .and_then(|field| field.parse().ok())
        == Some(id.started)
    {
        Ok(text)
    } else {
        Err(gone())
    }
}

#[cfg(all(
    test,
    target_os = "linux",
    any(target_arch = "aarch64", target_arch = "x86_64")
))]
mod tests {
    use super::*;
    use std::{os::unix::process::ExitStatusExt, process::Command};

    #[test]
    fn signal_targets_a_matching_child_instance_only() {
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let verify = {
            let pid = child.id();
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
            let started = stat
                .rsplit_once(')')
                .unwrap()
                .1
                .split_whitespace()
                .nth(19)
                .unwrap()
                .parse::<u64>()
                .unwrap();
            let wrong = send_signal(
                ProcessId {
                    pid,
                    started: started + 1,
                },
                ProcessSignal::Kill,
            )
            .unwrap_err();
            assert_eq!(wrong.kind(), io::ErrorKind::NotFound);
            assert!(child.try_wait().unwrap().is_none());
            send_signal(ProcessId { pid, started }, ProcessSignal::Term)
        };
        if verify.is_err() {
            let _ = child.kill();
        }
        let status = child.wait().unwrap();
        verify.unwrap();
        assert_eq!(status.signal(), Some(15));
    }
}

#[cfg(test)]
#[test]
fn root_account_name_is_read_from_the_supplied_buffer() {
    assert_eq!(account_name(0).as_deref(), Some("root"));
}
