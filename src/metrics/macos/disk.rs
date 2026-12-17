use super::super::throughput::IoCounters;

use std::{
    collections::BTreeMap,
    ffi::{CStr, c_char, c_void},
    ptr::{self, NonNull},
};

const UTF8: u32 = 0x0800_0100;
const CF_SINT64: isize = 4;
const RECURSIVE_PARENTS: u32 = 3;

type CfRef = *const c_void;

unsafe extern "C" {
    fn dlopen(name: *const c_char, mode: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> i32;
}

// Load system frameworks on macOS, where the frameworks actually live.
macro_rules! framework {
    ($loader:ident, $api:ident, $path:literal;
     $(fn $name:ident($($arg:ident: $ty:ty),*) -> $out:ty = $symbol:literal;)*) => {
        struct $api {
            $($name: unsafe extern "C" fn($($ty),*) -> $out,)*
        }

        fn $loader() -> Option<&'static $api> {
            static API: std::sync::OnceLock<Option<$api>> = std::sync::OnceLock::new();
            API.get_or_init(|| {
                // Absolute paths limit lookup to the OS frameworks. RTLD_LAZY is 1.
                let handle = unsafe { dlopen($path.as_ptr(), 1) };
                if handle.is_null() {
                    return None;
                }
                $(
                    let $name = unsafe { dlsym(handle, $symbol.as_ptr()) };
                    if $name.is_null() {
                        unsafe { dlclose(handle) };
                        return None;
                    }
                    // Each symbol uses the matching System SDK signature below.
                    let $name = unsafe {
                        std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($ty),*) -> $out>($name)
                    };
                )*
                // Once initialized, the framework stays loaded for the life of the process.
                Some($api { $($name,)* })
            }).as_ref()
        }

        $(
            unsafe fn $name($($arg: $ty),*) -> $out {
                let api = $loader().expect("framework checked before reading disk counters");
                unsafe { (api.$name)($($arg),*) }
            }
        )*
    };
}

framework! {
    io_kit, IoKit, c"/System/Library/Frameworks/IOKit.framework/IOKit";
    fn io_service_matching(name: *const c_char) -> CfRef = c"IOServiceMatching";
    fn io_service_get_matching_services(port: u32, matching: CfRef, iterator: *mut u32) -> i32 = c"IOServiceGetMatchingServices";
    fn io_iterator_next(iterator: u32) -> u32 = c"IOIteratorNext";
    fn io_object_release(object: u32) -> i32 = c"IOObjectRelease";
    fn io_registry_entry_get_child_iterator(entry: u32, plane: *const c_char, iterator: *mut u32) -> i32 = c"IORegistryEntryGetChildIterator";
    fn io_registry_entry_create_cf_property(entry: u32, key: CfRef, allocator: CfRef, options: u32) -> CfRef = c"IORegistryEntryCreateCFProperty";
    fn io_registry_entry_search_cf_property(entry: u32, plane: *const c_char, key: CfRef, allocator: CfRef, options: u32) -> CfRef = c"IORegistryEntrySearchCFProperty";
}

framework! {
    core_foundation, CoreFoundation, c"/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation";
    fn cf_release(value: CfRef) -> () = c"CFRelease";
    fn cf_get_type_id(value: CfRef) -> usize = c"CFGetTypeID";
    fn cf_string_get_type_id() -> usize = c"CFStringGetTypeID";
    fn cf_number_get_type_id() -> usize = c"CFNumberGetTypeID";
    fn cf_boolean_get_type_id() -> usize = c"CFBooleanGetTypeID";
    fn cf_dictionary_get_type_id() -> usize = c"CFDictionaryGetTypeID";
    fn cf_string_create_with_c_string(allocator: CfRef, text: *const c_char, encoding: u32) -> CfRef = c"CFStringCreateWithCString";
    fn cf_string_get_c_string(value: CfRef, output: *mut c_char, capacity: isize, encoding: u32) -> u8 = c"CFStringGetCString";
    fn cf_dictionary_get_value(dictionary: CfRef, key: CfRef) -> CfRef = c"CFDictionaryGetValue";
    fn cf_boolean_get_value(value: CfRef) -> u8 = c"CFBooleanGetValue";
    fn cf_number_get_value(value: CfRef, kind: isize, output: *mut c_void) -> u8 = c"CFNumberGetValue";
}

struct OwnedCf(NonNull<c_void>);

impl OwnedCf {
    fn from_create(value: CfRef) -> Option<Self> {
        NonNull::new(value.cast_mut()).map(Self)
    }

    fn key(value: &CStr) -> Option<Self> {
        // The C string outlives the create call and Core Foundation copies it.
        Self::from_create(unsafe {
            cf_string_create_with_c_string(ptr::null(), value.as_ptr(), UTF8)
        })
    }

    fn get(&self) -> CfRef {
        self.0.as_ptr()
    }

    fn lookup(&self, key: &CStr) -> Option<CfRef> {
        // A dictionary owns the borrowed value for as long as it is retained.
        if unsafe { cf_get_type_id(self.get()) != cf_dictionary_get_type_id() } {
            return None;
        }
        let key = Self::key(key)?;
        let value = unsafe { cf_dictionary_get_value(self.get(), key.get()) };
        (!value.is_null()).then_some(value)
    }
}

impl Drop for OwnedCf {
    fn drop(&mut self) {
        // The constructor accepts only values returned under the create rule.
        unsafe { cf_release(self.get()) };
    }
}

struct IoObject(u32);

impl IoObject {
    fn property(&self, name: &CStr) -> Option<OwnedCf> {
        let key = OwnedCf::key(name)?;
        // The property is returned with an owned Core Foundation reference.
        OwnedCf::from_create(unsafe {
            io_registry_entry_create_cf_property(self.0, key.get(), ptr::null(), 0)
        })
    }

    fn parent_property(&self, name: &CStr) -> Option<OwnedCf> {
        let key = OwnedCf::key(name)?;
        // Search the driver and its providers under the create rule.
        OwnedCf::from_create(unsafe {
            io_registry_entry_search_cf_property(
                self.0,
                c"IOService".as_ptr(),
                key.get(),
                ptr::null(),
                RECURSIVE_PARENTS,
            )
        })
    }
}

impl Drop for IoObject {
    fn drop(&mut self) {
        // Iterators and returned entries are retained by IOKit.
        unsafe { io_object_release(self.0) };
    }
}

struct IoIterator(IoObject);

impl Iterator for IoIterator {
    type Item = IoObject;

    fn next(&mut self) -> Option<Self::Item> {
        // IOKit returns zero at exhaustion, otherwise an owned object handle.
        let entry = unsafe { io_iterator_next(self.0.0) };
        (entry != 0).then(|| IoObject(entry))
    }
}

fn string(value: CfRef) -> Option<String> {
    let mut output = [0; 128];
    // Only string values can be copied into the nul-terminated result buffer.
    if unsafe {
        cf_get_type_id(value) != cf_string_get_type_id()
            || cf_string_get_c_string(value, output.as_mut_ptr(), output.len() as isize, UTF8) == 0
    } {
        return None;
    }
    Some(
        unsafe { CStr::from_ptr(output.as_ptr()) }
            .to_string_lossy()
            .into_owned(),
    )
}

fn counter(value: CfRef) -> Option<u64> {
    let mut result = 0_i64;
    // CF_SINT64 matches the output variable. Reject missing or negative counters.
    if unsafe {
        cf_get_type_id(value) != cf_number_get_type_id()
            || cf_number_get_value(value, CF_SINT64, ptr::from_mut(&mut result).cast()) == 0
    } {
        return None;
    }
    u64::try_from(result).ok()
}

fn whole_disk_name(driver: &IoObject) -> Option<String> {
    let mut children = 0;
    // On success the child iterator is owned by the caller.
    if unsafe {
        io_registry_entry_get_child_iterator(driver.0, c"IOService".as_ptr(), &mut children)
    } != 0
        || children == 0
    {
        return None;
    }
    IoIterator(IoObject(children)).find_map(|child| {
        let whole = child.property(c"Whole")?;
        // Whole comes from IOMedia as a CFBoolean.
        if unsafe {
            cf_get_type_id(whole.get()) != cf_boolean_get_type_id()
                || cf_boolean_get_value(whole.get()) == 0
        } {
            return None;
        }
        string(child.property(c"BSD Name")?.get())
    })
}

pub(super) fn counters() -> BTreeMap<String, IoCounters> {
    if io_kit().is_none() || core_foundation().is_none() {
        return BTreeMap::new();
    }
    let mut drivers = 0;
    // Matching consumes the dictionary even on failure. Port 0 is the default.
    let matching = unsafe { io_service_matching(c"IOBlockStorageDriver".as_ptr()) };
    if matching.is_null()
        || unsafe { io_service_get_matching_services(0, matching, &mut drivers) } != 0
        || drivers == 0
    {
        return BTreeMap::new();
    }

    IoIterator(IoObject(drivers))
        .filter_map(|driver| {
            let characteristics = driver.parent_property(c"Device Characteristics");
            if characteristics
                .as_ref()
                .and_then(|props| props.lookup(c"Product Name"))
                .and_then(string)
                .as_deref()
                == Some("Disk Image")
            {
                return None;
            }
            let name = whole_disk_name(&driver)?;
            let stats = driver.property(c"Statistics")?;
            let read = counter(stats.lookup(c"Bytes (Read)")?)?;
            let write = counter(stats.lookup(c"Bytes (Write)")?)?;
            let operations = stats
                .lookup(c"Operations (Read)")
                .and_then(counter)
                .zip(stats.lookup(c"Operations (Write)").and_then(counter))
                .map(|(read, write)| [read, write]);
            Some((
                name,
                IoCounters {
                    bytes: [read, write],
                    operations,
                },
            ))
        })
        .collect()
}
