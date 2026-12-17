use std::{
    collections::BTreeMap,
    ffi::{CStr, c_char, c_void},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    ptr, slice,
};

use crate::metrics::{DiskVolume, InterfaceInfo};

#[repr(C)]
struct IfAddrs {
    next: *const Self,
    name: *const c_char,
    flags: u32,
    address: *const u8,
    netmask: *const u8,
    destination: *const u8,
    data: *const c_void,
}

#[repr(C)]
struct StatFs {
    block_size: u32,
    io_size: i32,
    blocks: u64,
    free: u64,
    available: u64,
    files: u64,
    free_files: u64,
    fsid: [i32; 2],
    owner: u32,
    kind: u32,
    flags: u32,
    subtype: u32,
    fs_type: [u8; 16],
    mount: [u8; 1024],
    source: [u8; 1024],
    flags_ext: u32,
    reserved: [u32; 7],
}

const _: () = {
    assert!(size_of::<StatFs>() == size_of::<libc::statfs>());
    assert!(std::mem::offset_of!(StatFs, mount) == std::mem::offset_of!(libc::statfs, f_mntonname));
    assert!(size_of::<IfAddrs>() == size_of::<libc::ifaddrs>());
    assert!(
        std::mem::offset_of!(IfAddrs, address) == std::mem::offset_of!(libc::ifaddrs, ifa_addr)
    );
};

unsafe extern "C" {
    fn getifaddrs(addresses: *mut *const IfAddrs) -> i32;
    fn freeifaddrs(addresses: *const IfAddrs);
    fn getmntinfo_r_np(mounts: *mut *mut StatFs, flags: i32) -> i32;
    fn free(pointer: *mut c_void);
}

pub(super) fn interfaces() -> BTreeMap<String, InterfaceInfo> {
    const UP: u32 = 1;
    const RUNNING: u32 = 1 << 6;
    let mut head = ptr::null();
    // Darwin allocates the list and owns each sockaddr until freeifaddrs.
    if unsafe { getifaddrs(&mut head) } != 0 {
        return BTreeMap::new();
    }
    let mut result = BTreeMap::<String, InterfaceInfo>::new();
    let mut current = head;
    // Read only from this list, which stays allocated through the loop.
    while let Some(record) = unsafe { current.as_ref() } {
        current = record.next;
        if record.name.is_null() || record.address.is_null() {
            continue;
        }
        let name = unsafe { CStr::from_ptr(record.name) }.to_string_lossy();
        let info = result.entry(name.into_owned()).or_default();
        info.up = record.flags & (UP | RUNNING) == (UP | RUNNING);
        // Darwin stores sockaddr length and family in the first two bytes.
        let len = unsafe { *record.address } as usize;
        if len < 2 {
            continue;
        }
        let bytes = unsafe { slice::from_raw_parts(record.address, len) };
        let ip = match bytes[1] {
            2 => bytes
                .get(4..8)
                .and_then(|bytes| <[u8; 4]>::try_from(bytes).ok())
                .map(|bytes| IpAddr::V4(Ipv4Addr::from(bytes))),
            30 => bytes
                .get(8..24)
                .and_then(|bytes| <[u8; 16]>::try_from(bytes).ok())
                .map(|bytes| IpAddr::V6(Ipv6Addr::from(bytes))),
            _ => None,
        };
        if let Some(ip) = ip
            && !info.addresses.contains(&ip)
        {
            info.addresses.push(ip);
        }
    }
    if !head.is_null() {
        unsafe { freeifaddrs(head) };
    }
    result
}

pub(super) fn volumes() -> Vec<DiskVolume> {
    const MNT_NOWAIT: i32 = 2;
    let mut buffer = ptr::null_mut();
    // The reentrant Darwin API returns an independently allocated statfs array.
    let count = unsafe { getmntinfo_r_np(&mut buffer, MNT_NOWAIT) };
    if count <= 0 || buffer.is_null() {
        return Vec::new();
    }
    let stats = unsafe { slice::from_raw_parts(buffer, count as usize) };
    let volumes = stats
        .iter()
        .filter_map(|stat| {
            if CStr::from_bytes_until_nul(&stat.fs_type).ok()? != c"apfs" {
                return None;
            }
            let mount = CStr::from_bytes_until_nul(&stat.mount)
                .ok()?
                .to_string_lossy()
                .into_owned();
            let kib = |blocks: u64| blocks.saturating_mul(u64::from(stat.block_size)) / 1024;
            Some(DiskVolume {
                mount: mount.replace(char::is_control, "�"),
                total_kib: kib(stat.blocks),
                used_kib: kib(stat.blocks.saturating_sub(stat.free)),
                free_kib: kib(stat.available.min(stat.blocks)),
            })
        })
        .collect();
    unsafe { free(buffer.cast()) };
    volumes
}
