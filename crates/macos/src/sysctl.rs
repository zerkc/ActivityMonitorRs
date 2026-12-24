//! Reads of sysctl values by name, returning `None` when the key is missing or malformed.

use std::ffi::CStr;
use std::mem::{MaybeUninit, size_of};

use libc::{c_void, timeval, xsw_usage};

/// Marker for plain-old-data types whose all-zero bytes and any kernel-written bytes are valid.
///
/// # Safety
/// Implementors must be `repr(C)` aggregates of integers only, with no `bool`, enum or
/// pointer fields, so every bit pattern the kernel can write is a valid value.
pub unsafe trait Pod: Copy {}

// SAFETY: integers only.
unsafe impl Pod for u64 {}
// SAFETY: integers only.
unsafe impl Pod for u32 {}
// SAFETY: libc `timeval`: two `time_t`/`suseconds_t` integers.
unsafe impl Pod for timeval {}
// SAFETY: `xsw_usage` contains integers and `boolean_t` (`c_int`), not `bool`.
unsafe impl Pod for xsw_usage {}

/// Reads a sysctl into a `Pod` value. The kernel must return exactly `size_of::<T>()` bytes.
pub fn read<T: Pod>(name: &CStr) -> Option<T> {
    let mut out = MaybeUninit::<T>::zeroed();
    let mut len = size_of::<T>();
    // SAFETY: `out` is a writable buffer of `len` bytes; `name` is NUL-terminated; no new value
    // is supplied. The kernel writes at most `len` bytes, and we validate the returned length.
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            out.as_mut_ptr().cast::<c_void>(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || len != size_of::<T>() {
        return None;
    }
    // SAFETY: the kernel filled exactly `size_of::<T>()` bytes and `T: Pod` accepts any bits.
    Some(unsafe { out.assume_init() })
}

/// Reads an integer sysctl that the kernel reports as 4 or 8 bytes.
pub fn number(name: &CStr) -> Option<u64> {
    if let Some(v) = read::<u64>(name) {
        return Some(v);
    }
    read::<u32>(name).map(u64::from)
}

/// Reads a string sysctl (NUL-terminated in the kernel buffer).
pub fn string(name: &CStr) -> Option<String> {
    let mut len = 0usize;
    // SAFETY: querying the size only; a null output pointer is allowed by sysctlbyname.
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || len == 0 {
        return None;
    }
    let mut buf = vec![0u8; len];
    // SAFETY: `buf` has `len` writable bytes; the kernel writes at most that many.
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            buf.as_mut_ptr().cast::<c_void>(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    buf.truncate(len);
    while buf.last() == Some(&0) {
        buf.pop();
    }
    String::from_utf8(buf).ok()
}
