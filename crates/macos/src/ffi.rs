//! Hand-written declarations for the system APIs that `libc` and `core-foundation` do not
//! cover: IOKit, SystemConfiguration, CFBundle, libdispatch and a few Mach host calls.
//! Everything here is raw; the safe wrappers live in `iokit.rs`, `cf.rs` and their users.

#![allow(non_upper_case_globals, non_camel_case_types, non_snake_case)]

use core_foundation::array::CFArrayRef;
use core_foundation::base::{CFAllocatorRef, CFTypeRef};
use core_foundation::dictionary::CFDictionaryRef;
use core_foundation::string::CFStringRef;
use core_foundation::url::CFURLRef;
use libc::{c_char, c_int, c_void, kern_return_t, mach_port_t, vm_size_t};

pub type io_object_t = u32;
pub type io_iterator_t = io_object_t;
pub type io_registry_entry_t = io_object_t;
pub type io_service_t = io_object_t;
pub type io_connect_t = io_object_t;
pub type IOOptionBits = u32;

/// `kIOMainPortDefault`: the default master port (MACH_PORT_NULL).
pub const kIOMainPortDefault: mach_port_t = 0;
pub const kIORegistryIterateRecursively: IOOptionBits = 1;
pub const KERN_SUCCESS: kern_return_t = 0;

/// This host's port, looked up once and kept for the life of the process. `mach_host_self`
/// adds a send right on every call, so calling it per tick would leak one reference per tick.
pub fn host_port() -> mach_port_t {
    static HOST: std::sync::OnceLock<mach_port_t> = std::sync::OnceLock::new();
    // SAFETY: `mach_host_self` has no preconditions.
    *HOST.get_or_init(|| unsafe { mach_host_self() })
}

/// `RTLD_DEFAULT` on Darwin is `(void *)-2`.
pub const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;

/// `mach_timebase_info_data_t`. Declared here because `libc` marks its copy deprecated.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct MachTimebase {
    pub numer: u32,
    pub denom: u32,
}

unsafe extern "C" {
    // Mach task and host ports. `libc` marks the statics and host helpers deprecated.
    pub fn mach_task_self() -> mach_port_t;
    pub fn mach_host_self() -> mach_port_t;
    pub fn mach_timebase_info(info: *mut MachTimebase) -> kern_return_t;
    pub fn host_page_size(host: mach_port_t, out: *mut vm_size_t) -> kern_return_t;
    // Processor sets. `processor_set_default` returns a new name-port send right per call.
    pub fn processor_set_default(host: mach_port_t, default_set: *mut mach_port_t)
    -> kern_return_t;
    pub fn processor_set_statistics(
        pset: mach_port_t,
        flavor: c_int,
        info_out: *mut c_int,
        info_count: *mut u32,
    ) -> kern_return_t;

    // libdispatch, used only to host the NetworkStatistics callbacks.
    pub fn dispatch_queue_create(label: *const c_char, attr: *const c_void) -> *mut c_void;
    pub fn dispatch_release(object: *mut c_void);
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    pub fn IOServiceMatching(name: *const c_char) -> CFDictionaryRef;
    pub fn IOServiceGetMatchingServices(
        main_port: mach_port_t,
        matching: CFDictionaryRef,
        existing: *mut io_iterator_t,
    ) -> kern_return_t;
    pub fn IOIteratorNext(iterator: io_iterator_t) -> io_object_t;
    pub fn IOObjectRelease(object: io_object_t) -> kern_return_t;
    pub fn IORegistryGetRootEntry(main_port: mach_port_t) -> io_registry_entry_t;
    pub fn IORegistryEntryGetChildIterator(
        entry: io_registry_entry_t,
        plane: *const c_char,
        iterator: *mut io_iterator_t,
    ) -> kern_return_t;
    pub fn IORegistryEntryCreateIterator(
        entry: io_registry_entry_t,
        plane: *const c_char,
        options: IOOptionBits,
        iterator: *mut io_iterator_t,
    ) -> kern_return_t;
    pub fn IORegistryEntryCreateCFProperty(
        entry: io_registry_entry_t,
        key: CFStringRef,
        allocator: CFAllocatorRef,
        options: IOOptionBits,
    ) -> CFTypeRef;
    pub fn IOServiceOpen(
        service: io_service_t,
        owning_task: mach_port_t,
        kind: u32,
        connect: *mut io_connect_t,
    ) -> kern_return_t;
    pub fn IOServiceClose(connect: io_connect_t) -> kern_return_t;
    pub fn IOConnectCallStructMethod(
        connect: io_connect_t,
        selector: u32,
        input: *const c_void,
        input_size: usize,
        output: *mut c_void,
        output_size: *mut usize,
    ) -> kern_return_t;
}

#[link(name = "SystemConfiguration", kind = "framework")]
unsafe extern "C" {
    pub fn SCDynamicStoreCreate(
        allocator: CFAllocatorRef,
        name: CFStringRef,
        callout: *const c_void,
        context: *const c_void,
    ) -> *const c_void;
    pub fn SCDynamicStoreCopyValue(store: *const c_void, key: CFStringRef) -> CFTypeRef;
    pub fn SCNetworkInterfaceCopyAll() -> CFArrayRef;
    pub fn SCNetworkInterfaceGetBSDName(interface: *const c_void) -> CFStringRef;
    pub fn SCNetworkInterfaceGetLocalizedDisplayName(interface: *const c_void) -> CFStringRef;
}

unsafe extern "C" {
    // CFBundle lives in CoreFoundation, which the core-foundation crate already links.
    pub fn CFBundleCreate(allocator: CFAllocatorRef, url: CFURLRef) -> CFTypeRef;
    pub fn CFBundleGetValueForInfoDictionaryKey(bundle: CFTypeRef, key: CFStringRef) -> CFTypeRef;
}

/// `responsibility_get_pid_responsible_for_pid`, resolved with `dlsym` because it is not in
/// any public header.
pub type ResponsibleForPid = unsafe extern "C" fn(c_int) -> c_int;
