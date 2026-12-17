use super::Memory;
use std::collections::BTreeMap;

#[cfg(target_os = "macos")]
mod details;
#[cfg(target_os = "macos")]
mod disk;
#[cfg(target_os = "macos")]
pub(super) mod processes;

pub(super) struct CpuTimes {
    pub(super) total: Counters,
    pub(super) cores: BTreeMap<usize, Counters>,
}

#[derive(Clone, Copy)]
pub(super) struct Counters([u64; 4]);

impl Counters {
    pub(super) fn busy_since(self, previous: Self) -> Option<u8> {
        let mut total = 0;
        for (now, before) in self.0.into_iter().zip(previous.0) {
            total += now.checked_sub(before)?;
        }
        // Mach reports user, system, idle, nice in that order.
        let idle = self.0[2] - previous.0[2];
        (total > 0).then(|| (((total - idle) * 100 + total / 2) / total) as u8)
    }
}

fn cpu_times(ticks: &[[u32; 4]]) -> Option<CpuTimes> {
    if ticks.is_empty() {
        return None;
    }
    let mut total = [0; 4];
    let cores = ticks
        .iter()
        .enumerate()
        .map(|(index, ticks)| {
            let counters = ticks.map(u64::from);
            for (total, count) in total.iter_mut().zip(counters) {
                *total += count;
            }
            (index, Counters(counters))
        })
        .collect();
    Some(CpuTimes {
        total: Counters(total),
        cores,
    })
}

fn memory_used(
    total_bytes: u64,
    page_size: u64,
    internal: u32,
    purgeable: u32,
    wired: u32,
    compressed: u32,
) -> Memory {
    let used_pages =
        u64::from(internal.saturating_sub(purgeable)) + u64::from(wired) + u64::from(compressed);
    Memory {
        total_kib: total_bytes / 1024,
        used_kib: used_pages.saturating_mul(page_size).min(total_bytes) / 1024,
    }
}

fn route_counters(mut table: &[u8]) -> Vec<(u16, [u64; 2], u64)> {
    const RTM_VERSION: u8 = 5;
    const RTM_IFINFO2: u8 = 0x12;
    const IFF_LOOPBACK: u32 = 0x8;
    // Darwin if_msghdr2 and if_data64 prefixes.
    const RX_OFFSET: usize = 96;
    const TX_OFFSET: usize = 104;
    let mut out = Vec::new();
    while let Some(header) = table.first_chunk::<4>() {
        let length = usize::from(u16::from_ne_bytes([header[0], header[1]]));
        if length < 4 || length > table.len() {
            break;
        }
        let (record, rest) = table.split_at(length);
        table = rest;
        if header[2] != RTM_VERSION || header[3] != RTM_IFINFO2 || length < TX_OFFSET + 8 {
            continue;
        }
        let flags = u32::from_ne_bytes(record[8..12].try_into().unwrap());
        if flags & IFF_LOOPBACK != 0 {
            continue;
        }
        let index = u16::from_ne_bytes(record[12..14].try_into().unwrap());
        let read = |offset| u64::from_ne_bytes(record[offset..offset + 8].try_into().unwrap());
        out.push((index, [read(RX_OFFSET), read(TX_OFFSET)], read(56)));
    }
    out
}

fn ip_octets(family: u8, len: usize) -> Option<std::ops::Range<usize>> {
    use std::mem::offset_of;

    let (offset, size) = match i32::from(family) {
        libc::AF_INET if len >= size_of::<libc::sockaddr_in>() => {
            (offset_of!(libc::sockaddr_in, sin_addr), 4)
        }
        libc::AF_INET6 if len >= size_of::<libc::sockaddr_in6>() => {
            (offset_of!(libc::sockaddr_in6, sin6_addr), 16)
        }
        _ => return None,
    };
    (offset + size <= len).then_some(offset..offset + size)
}

fn interface_counters(record: &[u8]) -> Option<[u64; 2]> {
    // Darwin ifmibdata embeds if_data64 at byte 52 (4-byte packing).
    // Accept extra trailing fields, while requiring both byte counters.
    let read = |offset| {
        Some(u64::from_ne_bytes(
            record.get(offset..offset + 8)?.try_into().ok()?,
        ))
    };
    Some([read(116)?, read(124)?])
}

#[cfg(target_os = "macos")]
pub(super) mod native {
    use std::{
        cell::{Cell, RefCell},
        collections::BTreeMap,
        ffi::{CStr, c_char, c_void},
        mem::size_of,
        ptr, slice,
        time::Instant,
    };

    use super::{CpuTimes, Memory, cpu_times, interface_counters, memory_used, route_counters};
    use crate::metrics::{
        DiskVolume, InterfaceInfo, MemoryDetails, Throughputs, processes::Reading,
        throughput::Collector,
    };

    const KERN_SUCCESS: i32 = 0;
    const PROCESSOR_CPU_LOAD_INFO: i32 = 2;
    const HOST_VM_INFO64: i32 = 4;
    const CTL_NET: i32 = 4;
    const AF_ROUTE: i32 = 17;
    const NET_RT_IFLIST2: i32 = 6;
    const PF_LINK: i32 = 18;
    const NETLINK_GENERIC: i32 = 0;
    const IFMIB_IFDATA: i32 = 2;
    const IFDATA_GENERAL: i32 = 1;
    const IF_NAMESIZE: usize = 16;

    // Stable prefix through HOST_VM_INFO64_REV1_COUNT.
    #[repr(C)]
    #[derive(Default)]
    struct VmStats {
        free_pages: u32,
        active_pages: u32,
        inactive_pages: u32,
        wired_pages: u32,
        event_counts: [u64; 9],
        purgeable_pages: u32,
        speculative_pages: u32,
        compression_counts: [u64; 4],
        compressor_pages: u32,
        throttled_pages: u32,
        file_backed_pages: u32,
        anonymous_pages: u32,
        uncompressed_pages: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct SwapUsage {
        total: u64,
        available: u64,
        used: u64,
        page_size: u32,
        encrypted: i32,
    }

    const _: () = {
        assert!(size_of::<VmStats>() == 152);
        assert!(std::mem::offset_of!(VmStats, compressor_pages) == 128);
        assert!(size_of::<SwapUsage>() == 32);
        assert!(std::mem::offset_of!(SwapUsage, used) == 16);
    };
    unsafe extern "C" {
        static mach_task_self_: u32;
        fn mach_host_self() -> u32;
        fn mach_port_deallocate(task: u32, port: u32) -> i32;
        fn mach_vm_deallocate(task: u32, address: u64, size: u64) -> i32;
        fn host_processor_info(
            host: u32,
            flavor: i32,
            cpus: *mut u32,
            info: *mut *mut u32,
            words: *mut u32,
        ) -> i32;
        fn host_statistics64(host: u32, flavor: i32, info: *mut i32, words: *mut u32) -> i32;
        fn sysctlbyname(
            name: *const c_char,
            old: *mut c_void,
            len: *mut usize,
            new: *mut c_void,
            new_len: usize,
        ) -> i32;
        fn sysctl(
            mib: *const i32,
            mib_len: u32,
            old: *mut c_void,
            len: *mut usize,
            new: *mut c_void,
            new_len: usize,
        ) -> i32;
        fn if_indextoname(index: u32, name: *mut c_char) -> *mut c_char;
        fn getloadavg(values: *mut f64, count: i32) -> i32;
        fn getpagesize() -> i32;
    }

    pub(in crate::metrics) struct Host {
        port: u32,
        total_memory: Option<u64>,
        page_size: u64,
        using_ifmib: Cell<Option<bool>>,
        process_collector: RefCell<super::processes::Collector>,
    }

    impl Host {
        pub(in crate::metrics) fn new() -> Self {
            Self {
                // Both calls return process-wide values and take no arguments.
                port: unsafe { mach_host_self() },
                page_size: unsafe { getpagesize() } as u64,
                total_memory: read_named(c"hw.memsize"),
                using_ifmib: Cell::new(None),
                process_collector: RefCell::new(super::processes::Collector::new()),
            }
        }
    }

    impl Drop for Host {
        fn drop(&mut self) {
            if self.port != 0 {
                // Release the send right acquired in Host::new.
                unsafe { mach_port_deallocate(mach_task_self_, self.port) };
            }
        }
    }

    impl Host {
        pub(in crate::metrics) fn cpu(&self) -> Option<CpuTimes> {
            let (mut cpus, mut words) = (0, 0);
            let mut info = ptr::null_mut();
            // The kernel allocates the returned buffer and reports its size in words.
            let result = unsafe {
                host_processor_info(
                    self.port,
                    PROCESSOR_CPU_LOAD_INFO,
                    &mut cpus,
                    &mut info,
                    &mut words,
                )
            };
            if result != KERN_SUCCESS || info.is_null() || words == 0 {
                return None;
            }
            let times = if cpus.checked_mul(4) == Some(words) {
                // The flavor returns exactly four unsigned tick counters per processor.
                let samples =
                    unsafe { slice::from_raw_parts(info.cast::<[u32; 4]>(), cpus as usize) };
                cpu_times(samples)
            } else {
                None
            };
            // Release the out-of-line memory returned by Mach, including on a shape mismatch.
            unsafe { mach_vm_deallocate(mach_task_self_, info as u64, u64::from(words) * 4) };
            times
        }

        pub(in crate::metrics) fn memory(&self) -> (Option<Memory>, Option<Memory>, MemoryDetails) {
            let mut details = MemoryDetails::default();
            let ram = self.total_memory.and_then(|total| {
                let mut stats = VmStats::default();
                let mut words = (size_of::<VmStats>() / size_of::<i32>()) as u32;
                let capacity = words;
                // The ABI takes a 32-bit word count, including for its 64-bit counters.
                let result = unsafe {
                    host_statistics64(
                        self.port,
                        HOST_VM_INFO64,
                        ptr::from_mut(&mut stats).cast(),
                        &mut words,
                    )
                };
                (result == KERN_SUCCESS && words == capacity).then(|| {
                    let kib =
                        |pages: u32| Some(u64::from(pages).saturating_mul(self.page_size) / 1024);
                    details = MemoryDetails {
                        wired_kib: kib(stats.wired_pages),
                        compressed_kib: kib(stats.compressor_pages),
                        cached_kib: kib(stats.file_backed_pages),
                    };
                    memory_used(
                        total,
                        self.page_size,
                        stats.anonymous_pages,
                        stats.purgeable_pages,
                        stats.wired_pages,
                        stats.compressor_pages,
                    )
                })
            });
            let swap = read_named::<SwapUsage>(c"vm.swapusage").map(|usage| Memory {
                total_kib: usage.total / 1024,
                used_kib: usage.used.min(usage.total) / 1024,
            });
            (ram, swap, details)
        }

        pub(in crate::metrics) fn network(
            &self,
            collector: &mut Collector,
        ) -> (Throughputs, BTreeMap<String, InterfaceInfo>) {
            let interfaces = route_table().map_or_else(Vec::new, |table| route_counters(&table));
            let mut info = super::details::interfaces();
            let exact = interfaces
                .iter()
                .filter_map(|&(index, _, speed)| {
                    let name = interface_name(index)?;
                    if let Some(info) = info.get_mut(&name) {
                        info.speed_bps = (speed > 0).then_some(speed);
                    }
                    let counters =
                        interface_table(index).and_then(|table| interface_counters(&table))?;
                    Some((name, counters))
                })
                .collect::<BTreeMap<_, _>>();
            let using_ifmib = !exact.is_empty();
            if self
                .using_ifmib
                .replace(Some(using_ifmib))
                .is_some_and(|previous| previous != using_ifmib)
            {
                // The routing API can expose truncated counters. A new source needs a new baseline.
                *collector = Collector::default();
            }
            let current = if using_ifmib {
                exact
            } else {
                interfaces
                    .into_iter()
                    .filter_map(|(index, counts, _)| Some((interface_name(index)?, counts)))
                    .collect()
            };
            let throughput = collector.update(
                current,
                Instant::now(),
                |name| {
                    name.strip_prefix("en").is_some_and(|suffix| {
                        !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
                    })
                },
                None,
            );
            (throughput, info)
        }

        pub(in crate::metrics) fn processes(&self) -> Vec<Reading> {
            self.process_collector.borrow_mut().sample()
        }
    }

    pub(in crate::metrics) fn load_average() -> Option<[f64; 3]> {
        let mut values = [0.0; 3];
        // getloadavg writes at most the requested three values.
        (unsafe { getloadavg(values.as_mut_ptr(), 3) } == 3).then_some(values)
    }

    pub(in crate::metrics) fn disk(collector: &mut Collector) -> (Throughputs, Vec<DiskVolume>) {
        (
            collector.update(
                super::disk::counters(),
                Instant::now(),
                |_| true,
                Some("disk0"),
            ),
            super::details::volumes(),
        )
    }

    pub(in crate::metrics) fn pressure() -> Option<super::super::MemoryPressure> {
        use super::super::MemoryPressure;
        match read_named::<u32>(c"kern.memorystatus_vm_pressure_level")? {
            1 => Some(MemoryPressure::Normal),
            2 => Some(MemoryPressure::Warning),
            4 => Some(MemoryPressure::Critical),
            _ => None,
        }
    }

    pub(in crate::metrics) fn uptime() -> Option<u64> {
        let mut time = std::mem::MaybeUninit::<libc::timespec>::uninit();
        // Darwin CLOCK_MONOTONIC counts time since boot, including sleep.
        if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, time.as_mut_ptr()) } != 0 {
            return None;
        }
        u64::try_from(unsafe { time.assume_init() }.tv_sec).ok()
    }

    pub(in crate::metrics) fn chip_name() -> Option<String> {
        let mut bytes = [0u8; 128];
        let mut len = bytes.len();
        // The sysctl returns a terminated model string in this bounded buffer.
        let result = unsafe {
            sysctlbyname(
                c"machdep.cpu.brand_string".as_ptr(),
                bytes.as_mut_ptr().cast(),
                &mut len,
                ptr::null_mut(),
                0,
            )
        };
        if result != 0 {
            return None;
        }
        let name = CStr::from_bytes_until_nul(&bytes).ok()?.to_str().ok()?;
        (!name.is_empty()).then(|| name.to_owned())
    }

    fn interface_name(index: u16) -> Option<String> {
        let mut name = [0; IF_NAMESIZE];
        // Darwin writes a nul-terminated name into an IF_NAMESIZE-byte buffer.
        let result = unsafe { if_indextoname(u32::from(index), name.as_mut_ptr()) };
        (!result.is_null()).then(|| {
            unsafe { CStr::from_ptr(name.as_ptr()) }
                .to_string_lossy()
                .into_owned()
        })
    }

    fn read_named<T: Default>(name: &CStr) -> Option<T> {
        let mut output = T::default();
        let mut len = size_of::<T>();
        // Callers use matching integer-only types with the native C layout.
        let result = unsafe {
            sysctlbyname(
                name.as_ptr(),
                ptr::from_mut(&mut output).cast(),
                &mut len,
                ptr::null_mut(),
                0,
            )
        };
        (result == 0 && len == size_of::<T>()).then_some(output)
    }

    fn route_table() -> Option<Vec<u8>> {
        read_table(&[CTL_NET, AF_ROUTE, 0, 0, NET_RT_IFLIST2, 0])
    }

    fn interface_table(index: u16) -> Option<Vec<u8>> {
        read_table(&[
            CTL_NET,
            PF_LINK,
            NETLINK_GENERIC,
            IFMIB_IFDATA,
            i32::from(index),
            IFDATA_GENERAL,
        ])
    }

    fn read_table(mib: &[i32]) -> Option<Vec<u8>> {
        let query = |output, len| {
            // Sysctl either sizes the buffer or writes no more than its supplied length.
            unsafe {
                sysctl(
                    mib.as_ptr(),
                    mib.len() as u32,
                    output,
                    len,
                    ptr::null_mut(),
                    0,
                )
            }
        };
        let mut len = 0;
        if query(ptr::null_mut(), &mut len) != 0 || len == 0 {
            return None;
        }
        let mut table = vec![0_u8; len];
        if query(table.as_mut_ptr().cast(), &mut len) != 0 || len > table.len() {
            return None;
        }
        table.truncate(len);
        Some(table)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mach_cpu_samples_use_the_darwin_counter_order() {
        let before = cpu_times(&[[10, 20, 100, 5], [30, 40, 100, 10]]).unwrap();
        let after = cpu_times(&[[20, 30, 170, 15], [40, 70, 150, 20]]).unwrap();
        assert_eq!(after.total.busy_since(before.total), Some(40));
        assert_eq!(after.cores[&0].busy_since(before.cores[&0]), Some(30));
        assert_eq!(after.cores[&1].busy_since(before.cores[&1]), Some(50));
    }

    #[test]
    fn mach_cpu_skips_stalled_and_reset_counters() {
        let previous = Counters([10, 20, 30, 40]);
        assert_eq!(previous.busy_since(previous), None);
        assert_eq!(Counters([12, 21, 0, 40]).busy_since(previous), None);
    }

    #[test]
    fn ram_counts_anonymous_wired_and_compressed_pages_except_purgeable() {
        assert_eq!(memory_used(1_000_000, 16_384, 10, 2, 4, 3).used_kib, 240);
    }

    #[test]
    fn route_messages_use_64_bit_byte_counters_and_skip_loopback() {
        let record = |index: u16, flags: u32| {
            let mut bytes = vec![0; 112];
            bytes[..2].copy_from_slice(&112_u16.to_ne_bytes());
            bytes[2..4].copy_from_slice(&[5, 0x12]);
            bytes[8..12].copy_from_slice(&flags.to_ne_bytes());
            bytes[12..14].copy_from_slice(&index.to_ne_bytes());
            bytes[96..104].copy_from_slice(&0x1_0000_1234_u64.to_ne_bytes());
            bytes[104..112].copy_from_slice(&43_u64.to_ne_bytes());
            bytes
        };
        let data = [record(1, 0x8), record(4, 0), vec![3, 0, 5, 0x12]].concat();
        assert_eq!(route_counters(&data), [(4, [0x1_0000_1234, 43], 0)]);
    }

    #[test]
    fn only_complete_ip_records_expose_address_bytes() {
        for (family, size, range) in [
            (libc::AF_INET, size_of::<libc::sockaddr_in>(), 4..8),
            (libc::AF_INET6, size_of::<libc::sockaddr_in6>(), 8..24),
        ] {
            for len in 0..size {
                assert_eq!(ip_octets(family as u8, len), None);
            }
            assert_eq!(ip_octets(family as u8, size), Some(range.clone()));
            assert_eq!(ip_octets(family as u8, 255), Some(range));
        }
        assert_eq!(ip_octets(255, 255), None);
    }

    #[test]
    fn ifmib_uses_both_full_width_byte_counters() {
        let mut record = [0_u8; 160];
        record[116..124].copy_from_slice(&0x1_0000_1235_u64.to_ne_bytes());
        record[124..132].copy_from_slice(&0x2_0000_0081_u64.to_ne_bytes());
        assert_eq!(
            interface_counters(&record),
            Some([0x1_0000_1235, 0x2_0000_0081])
        );
        assert_eq!(interface_counters(&record[..131]), None);
    }
}
