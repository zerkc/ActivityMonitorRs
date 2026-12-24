//! Physical memory breakdown, with Activity Monitor's definitions.

use monitor_core::MemoryStats;

use crate::ffi::{self, mach_host_self};
use crate::sysctl;

/// Reads system memory: `hw.memsize`, `vm.swapusage` and `host_statistics64(HOST_VM_INFO64)`.
/// `None` when any of the three queries fails.
pub fn read() -> Option<MemoryStats> {
    let total = sysctl::number(c"hw.memsize")?;
    let swap: libc::xsw_usage = sysctl::read(c"vm.swapusage")?;
    let (vm, page) = vm_counts()?;
    Some(breakdown(vm, page, total, swap.xsu_total, swap.xsu_used))
}

/// VM page counters and the real host page size (16 KiB on Apple Silicon).
fn vm_counts() -> Option<(VmCounts, u64)> {
    let host = unsafe { mach_host_self() };
    let mut page: libc::vm_size_t = 0;
    // SAFETY: `page` is a valid out-pointer for the call.
    if unsafe { ffi::host_page_size(host, &mut page) } != ffi::KERN_SUCCESS || page == 0 {
        return None;
    }
    // SAFETY: `vm_statistics64` is plain integers, so zeroed is a valid starting value.
    let mut stats: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut count = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: the buffer is `count` integers long (`HOST_VM_INFO64_COUNT` natural_t words); the
    // kernel writes at most that many and reports the count back.
    let kr = unsafe {
        libc::host_statistics64(
            host,
            libc::HOST_VM_INFO64,
            (&mut stats as *mut libc::vm_statistics64).cast(),
            &mut count,
        )
    };
    if kr != ffi::KERN_SUCCESS {
        return None;
    }
    let vm = VmCounts {
        internal: u64::from(stats.internal_page_count),
        purgeable: u64::from(stats.purgeable_count),
        wired: u64::from(stats.wire_count),
        compressor: u64::from(stats.compressor_page_count),
        external: u64::from(stats.external_page_count),
    };
    Some((vm, page as u64))
}

/// Page counters from `host_statistics64(HOST_VM_INFO64)`, in pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VmCounts {
    pub internal: u64,
    pub purgeable: u64,
    pub wired: u64,
    pub compressor: u64,
    pub external: u64,
}

/// Builds `MemoryStats` in bytes:
/// app = (internal - purgeable), wired, compressed = compressor pages,
/// used = app + wired + compressed, cached = external + purgeable.
pub fn breakdown(
    vm: VmCounts,
    page: u64,
    total: u64,
    swap_total: u64,
    swap_used: u64,
) -> MemoryStats {
    let app = vm.internal.saturating_sub(vm.purgeable) * page;
    let wired = vm.wired * page;
    let compressed = vm.compressor * page;
    MemoryStats {
        total,
        used: app + wired + compressed,
        app,
        wired,
        compressed,
        cached: (vm.external + vm.purgeable) * page,
        swap_used,
        swap_total,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_activity_monitor_definitions() {
        let vm = VmCounts {
            internal: 100,
            purgeable: 10,
            wired: 20,
            compressor: 30,
            external: 40,
        };
        let m = breakdown(vm, 16_384, 1_000_000, 4096, 1024);
        assert_eq!(m.total, 1_000_000);
        assert_eq!(m.app, 90 * 16_384);
        assert_eq!(m.wired, 20 * 16_384);
        assert_eq!(m.compressed, 30 * 16_384);
        assert_eq!(m.used, (90 + 20 + 30) * 16_384);
        assert_eq!(m.cached, (40 + 10) * 16_384);
        assert_eq!(m.swap_total, 4096);
        assert_eq!(m.swap_used, 1024);
    }

    #[test]
    fn purgeable_larger_than_internal_does_not_underflow() {
        let vm = VmCounts {
            internal: 5,
            purgeable: 9,
            ..Default::default()
        };
        assert_eq!(breakdown(vm, 4096, 1, 0, 0).app, 0);
    }
}
