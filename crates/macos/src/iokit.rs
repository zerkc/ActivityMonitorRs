//! RAII wrappers over IOKit registry objects. Each handle releases itself on drop.

use std::ffi::CStr;

use core_foundation::base::{CFType, TCFType};
use core_foundation::string::CFString;

use crate::cf::wrap_create;
use crate::ffi::{self, io_connect_t, io_iterator_t, io_object_t, kIOMainPortDefault};

/// Owned `io_object_t` (service, registry entry or iterator), released on drop.
#[derive(Debug)]
pub struct IoObject(io_object_t);

impl IoObject {
    /// Takes ownership of a raw object; `0` (MACH_PORT_NULL) means no object.
    fn from_raw(raw: io_object_t) -> Option<Self> {
        (raw != 0).then_some(Self(raw))
    }

    pub fn raw(&self) -> io_object_t {
        self.0
    }

    /// Reads one registry property. Missing keys return `None`.
    pub fn property(&self, key: &str) -> Option<CFType> {
        let key = CFString::new(key);
        // SAFETY: `self.0` is a live registry entry we own; `key` outlives the call; the
        // returned reference (if any) is owned by us and wrapped exactly once.
        unsafe {
            let raw = ffi::IORegistryEntryCreateCFProperty(
                self.0,
                key.as_concrete_TypeRef(),
                std::ptr::null(),
                0,
            );
            wrap_create(raw)
        }
    }
}

impl Drop for IoObject {
    fn drop(&mut self) {
        // SAFETY: we own this object reference and release it exactly once.
        unsafe {
            ffi::IOObjectRelease(self.0);
        }
    }
}

/// Owned iterator over registry objects. Each item is an owned `IoObject`.
#[derive(Debug)]
pub struct IoIter(IoObject);

impl Iterator for IoIter {
    type Item = IoObject;

    fn next(&mut self) -> Option<IoObject> {
        // SAFETY: the iterator is live and owned by `self`.
        let raw = unsafe { ffi::IOIteratorNext(self.0.raw()) };
        IoObject::from_raw(raw)
    }
}

/// All services matching `class` (e.g. `"IOAccelerator"`).
pub fn matching_services(class: &CStr) -> Option<IoIter> {
    // SAFETY: `class` is a valid NUL-terminated string. `IOServiceMatching` returns a +1
    // dictionary which `IOServiceGetMatchingServices` consumes, so it is not released here.
    unsafe {
        let dict = ffi::IOServiceMatching(class.as_ptr());
        if dict.is_null() {
            return None;
        }
        let mut iter: io_iterator_t = 0;
        let kr = ffi::IOServiceGetMatchingServices(kIOMainPortDefault, dict, &mut iter);
        if kr != ffi::KERN_SUCCESS {
            return None;
        }
        IoObject::from_raw(iter).map(IoIter)
    }
}

/// Direct children of `entry` in the IOService plane.
pub fn children(entry: &IoObject) -> Option<IoIter> {
    let mut iter: io_iterator_t = 0;
    // SAFETY: `entry` is live; the plane name is a valid C string; `iter` is written on success.
    let kr = unsafe {
        ffi::IORegistryEntryGetChildIterator(entry.raw(), c"IOService".as_ptr(), &mut iter)
    };
    if kr != ffi::KERN_SUCCESS {
        return None;
    }
    IoObject::from_raw(iter).map(IoIter)
}

/// Every entry below the registry root in `plane`, recursively.
pub fn all_in_plane(plane: &CStr) -> Option<IoIter> {
    // SAFETY: the root entry is owned by `root` and released on drop; `plane` is a valid C
    // string; `iter` is written only on success.
    unsafe {
        let root = IoObject::from_raw(ffi::IORegistryGetRootEntry(kIOMainPortDefault))?;
        let mut iter: io_iterator_t = 0;
        let kr = ffi::IORegistryEntryCreateIterator(
            root.raw(),
            plane.as_ptr(),
            ffi::kIORegistryIterateRecursively,
            &mut iter,
        );
        if kr != ffi::KERN_SUCCESS {
            return None;
        }
        IoObject::from_raw(iter).map(IoIter)
    }
}

/// Owned connection to a user client (used for AppleSMC).
#[derive(Debug)]
pub struct IoConnection(io_connect_t);

impl IoConnection {
    /// Opens a connection to a matched service with the given type.
    pub fn open(service: &IoObject, kind: u32) -> Option<Self> {
        let mut conn: io_connect_t = 0;
        // SAFETY: `service` is live; `mach_task_self` is this task's port; `conn` is written
        // only on success.
        let kr =
            unsafe { ffi::IOServiceOpen(service.raw(), ffi::mach_task_self(), kind, &mut conn) };
        (kr == ffi::KERN_SUCCESS && conn != 0).then_some(Self(conn))
    }

    /// Performs a struct-based external method call. Returns `true` on success.
    pub fn call_struct<I, O>(&self, selector: u32, input: &I, output: &mut O) -> bool {
        let mut out_len = std::mem::size_of::<O>();
        // SAFETY: `input` and `output` are plain `repr(C)` values whose sizes are passed
        // exactly; the kernel writes at most `out_len` bytes into `output`.
        let kr = unsafe {
            ffi::IOConnectCallStructMethod(
                self.0,
                selector,
                (input as *const I).cast(),
                std::mem::size_of::<I>(),
                (output as *mut O).cast(),
                &mut out_len,
            )
        };
        kr == ffi::KERN_SUCCESS
    }
}

impl Drop for IoConnection {
    fn drop(&mut self) {
        // SAFETY: we own this connection and close it exactly once.
        unsafe {
            ffi::IOServiceClose(self.0);
        }
    }
}
