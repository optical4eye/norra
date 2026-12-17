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
    #[cfg(target_os = "macos")]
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

#[cfg(target_os = "macos")]
pub fn details(id: ProcessId) -> io::Result<ProcessDetails> {
    super::macos::processes::details(id)
}

#[cfg(not(target_os = "macos"))]
pub fn details(_: ProcessId) -> io::Result<ProcessDetails> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(target_os = "macos")]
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
    #[cfg(not(target_os = "macos"))]
    {
        let _ = signal;
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
#[test]
fn root_account_name_is_read_from_the_supplied_buffer() {
    assert_eq!(account_name(0).as_deref(), Some("root"));
}

#[cfg(test)]
#[test]
fn signals_reject_protected_pids_and_missing_identity() {
    for signal in [ProcessSignal::Term, ProcessSignal::Kill] {
        for (pid, started) in [(0, 1), (1, 1), (std::process::id(), 1), (42, 0)] {
            let error = send_signal(ProcessId { pid, started }, signal).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        }
    }
}
