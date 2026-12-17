use std::{
    collections::BTreeMap,
    ffi::{CStr, c_void},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    ptr, slice,
};

use crate::metrics::{DiskVolume, InterfaceInfo};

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
};

unsafe extern "C" {
    fn getmntinfo_r_np(mounts: *mut *mut StatFs, flags: i32) -> i32;
    fn free(pointer: *mut c_void);
}

/// # Safety
/// A non-null address must have a readable length byte and at least that
/// many initialized bytes in Darwin sockaddr layout.
unsafe fn interface_ip(address: *const libc::sockaddr) -> Option<IpAddr> {
    // Read only sa_len until we know the family byte is present.
    let bytes = address.cast::<u8>();
    let len = usize::from(unsafe { bytes.as_ref() }.copied()?);
    if len < 2 {
        return None;
    }
    // Darwin stores sa_family immediately after sa_len. The concrete
    // address may be unaligned in the variable-length interface list.
    match i32::from(unsafe { bytes.add(1).read() }) {
        libc::AF_INET if len >= size_of::<libc::sockaddr_in>() => {
            let addr = unsafe { address.cast::<libc::sockaddr_in>().read_unaligned() };
            Some(Ipv4Addr::from(addr.sin_addr.s_addr.to_ne_bytes()).into())
        }
        libc::AF_INET6 if len >= size_of::<libc::sockaddr_in6>() => {
            let addr = unsafe { address.cast::<libc::sockaddr_in6>().read_unaligned() };
            Some(Ipv6Addr::from(addr.sin6_addr.s6_addr).into())
        }
        _ => None,
    }
}

pub(super) fn interfaces() -> BTreeMap<String, InterfaceInfo> {
    const ACTIVE: u32 = (libc::IFF_UP | libc::IFF_RUNNING) as u32;
    let mut head = ptr::null_mut();
    // Darwin allocates the list and owns each sockaddr until freeifaddrs.
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        return BTreeMap::new();
    }
    let mut result = BTreeMap::<String, InterfaceInfo>::new();
    let mut current = head;
    // Read only from this list, which stays allocated through the loop.
    while let Some(record) = unsafe { current.as_ref() } {
        current = record.ifa_next;
        if record.ifa_name.is_null() || record.ifa_addr.is_null() {
            continue;
        }
        let name = unsafe { CStr::from_ptr(record.ifa_name) }.to_string_lossy();
        let info = result.entry(name.into_owned()).or_default();
        info.up = record.ifa_flags & ACTIVE == ACTIVE;
        // The address is borrowed from the list until freeifaddrs below.
        if let Some(ip) = unsafe { interface_ip(record.ifa_addr) }
            && !info.addresses.contains(&ip)
        {
            info.addresses.push(ip);
        }
    }
    if !head.is_null() {
        unsafe { libc::freeifaddrs(head) };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interface_ip_checks_lengths_and_address_families() {
        assert_eq!(unsafe { interface_ip(ptr::null()) }, None);
        for bytes in [
            [0, 0],
            [1, 0],
            [2, libc::AF_INET as u8],
            [2, libc::AF_INET6 as u8],
            [2, 255],
        ] {
            // Every declared length fits the two-byte test buffer.
            assert_eq!(unsafe { interface_ip(bytes.as_ptr().cast()) }, None);
        }
    }

    #[test]
    fn interface_ip_preserves_network_byte_order() {
        let mut v4 = [0_u8; size_of::<libc::sockaddr_in>()];
        v4[0] = v4.len() as u8;
        v4[1] = libc::AF_INET as u8;
        v4[4..8].copy_from_slice(&Ipv4Addr::LOCALHOST.octets());
        let mut v6 = [0_u8; size_of::<libc::sockaddr_in6>()];
        v6[0] = v6.len() as u8;
        v6[1] = libc::AF_INET6 as u8;
        v6[8..24].copy_from_slice(&Ipv6Addr::LOCALHOST.octets());
        // Both buffers contain complete Darwin addresses.
        assert_eq!(
            unsafe { interface_ip(v4.as_ptr().cast()) },
            Some(Ipv4Addr::LOCALHOST.into())
        );
        assert_eq!(
            unsafe { interface_ip(v6.as_ptr().cast()) },
            Some(Ipv6Addr::LOCALHOST.into())
        );
    }
}
