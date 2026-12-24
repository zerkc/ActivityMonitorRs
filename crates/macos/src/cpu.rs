//! Per-core CPU usage, core kinds, brand, uptime and logical CPU count.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use monitor_core::{CoreKind, CoreStats};

use crate::cf::{as_bytes, as_i64};
use crate::ffi;
use crate::iokit;
use crate::rates::core_percent;
use crate::sysctl;

/// One sample of the per-core counters.
#[derive(Debug)]
pub struct CpuReading {
    /// Average of the per-core percentages.
    pub total_percent: f32,
    pub cores: Vec<CoreStats>,
    pub uptime_secs: u64,
}

/// Owns the previous tick counters and the static CPU description.
#[derive(Debug)]
pub struct CpuReader {
    brand: Arc<str>,
    /// Logical CPU count (`hw.logicalcpu`).
    logical_cpus: u32,
    /// Kind of each logical core, by `logical-cpu-id`, read once at startup.
    kinds: HashMap<u32, CoreKind>,
    /// Previous `[user, system, idle, nice]` tick counters per core. Starts at zero, so the
    /// first reading is the average since boot rather than an empty value.
    prev: Vec<[u32; 4]>,
}

impl CpuReader {
    pub fn new() -> Self {
        let brand = sysctl::string(c"machdep.cpu.brand_string").unwrap_or_default();
        let logical_cpus = sysctl::number(c"hw.logicalcpu")
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
            .unwrap_or(1);
        Self {
            brand: Arc::from(brand.as_str()),
            logical_cpus,
            kinds: read_core_kinds(),
            prev: Vec::new(),
        }
    }

    pub fn brand(&self) -> Arc<str> {
        Arc::clone(&self.brand)
    }

    pub fn logical_cpus(&self) -> u32 {
        self.logical_cpus
    }

    /// Reads the per-core tick counters once and returns usage since the previous call.
    /// Returns `None` if the kernel refuses the query.
    pub fn read(&mut self) -> Option<CpuReading> {
        let ticks = processor_ticks()?;
        self.prev.resize(ticks.len(), [0; 4]);
        let mut cores = Vec::with_capacity(ticks.len());
        for (i, cur) in ticks.iter().enumerate() {
            let usage = core_percent(self.prev[i], *cur);
            let id = u32::try_from(i).unwrap_or(u32::MAX);
            cores.push(CoreStats {
                id,
                kind: self.kinds.get(&id).copied().unwrap_or(CoreKind::Unknown),
                usage_percent: usage,
            });
        }
        self.prev = ticks;
        let total_percent = if cores.is_empty() {
            0.0
        } else {
            cores.iter().map(|c| c.usage_percent).sum::<f32>() / cores.len() as f32
        };
        Some(CpuReading {
            total_percent,
            cores,
            uptime_secs: uptime_secs().unwrap_or(0),
        })
    }
}

/// `[user, system, idle, nice]` tick counters for every logical core.
fn processor_ticks() -> Option<Vec<[u32; 4]>> {
    let mut count: libc::natural_t = 0;
    let mut info: *mut libc::integer_t = std::ptr::null_mut();
    let mut info_count: libc::mach_msg_type_number_t = 0;
    // SAFETY: the host port is this host; the out-pointers are valid; on success the kernel
    // hands us `info_count` integers that we must release with `vm_deallocate` below.
    let kr = unsafe {
        libc::host_processor_info(
            ffi::host_port(),
            libc::PROCESSOR_CPU_LOAD_INFO,
            &mut count,
            &mut info,
            &mut info_count,
        )
    };
    if kr != crate::ffi::KERN_SUCCESS || info.is_null() {
        return None;
    }
    let cpus = count as usize;
    let words = info_count as usize;
    let mut out = Vec::with_capacity(cpus);
    if words >= cpus * 4 {
        // SAFETY: the kernel guarantees `cpus` records of 4 `integer_t` (CPU_STATE_MAX) in the
        // buffer, and `words` bounds them; `integer_t` and `u32` have the same size.
        let slice = unsafe { std::slice::from_raw_parts(info.cast::<u32>(), cpus * 4) };
        out.extend(slice.as_chunks::<4>().0.iter().copied());
    }
    // SAFETY: `info` was returned by `host_processor_info` in this task's address space and is
    // no longer used after this point.
    unsafe {
        libc::vm_deallocate(
            ffi::mach_task_self(),
            info as libc::vm_address_t,
            words * std::mem::size_of::<libc::integer_t>(),
        );
    }
    (!out.is_empty()).then_some(out)
}

/// Number of threads on the machine, from the default processor set's load statistics.
/// Works without root. `None` if the kernel refuses either call.
pub fn thread_count() -> Option<u32> {
    let pset = default_processor_set()?;
    let mut info = ProcessorSetLoadInfo::default();
    // The kernel takes the length in `integer_t` words.
    let mut words =
        (std::mem::size_of::<ProcessorSetLoadInfo>() / std::mem::size_of::<i32>()) as u32;
    // SAFETY: `info` is `repr(C)` with four `integer_t` fields, matching `processor_set_load_info`;
    // `words` is its length in those words, so the kernel cannot write past it.
    let kr = unsafe {
        ffi::processor_set_statistics(
            pset,
            libc::PROCESSOR_SET_LOAD_INFO,
            (&mut info as *mut ProcessorSetLoadInfo).cast(),
            &mut words,
        )
    };
    if kr != ffi::KERN_SUCCESS {
        return None;
    }
    u32::try_from(info.thread_count).ok()
}

/// `processor_set_load_info` from `mach/processor_info.h`.
#[repr(C)]
#[derive(Default)]
struct ProcessorSetLoadInfo {
    task_count: i32,
    thread_count: i32,
    load_average: i32,
    mach_factor: i32,
}

/// The default processor set's name port, looked up once. `processor_set_default` hands out a
/// new send right on every call, so calling it per tick would leak references.
fn default_processor_set() -> Option<libc::mach_port_t> {
    static PSET: OnceLock<Option<libc::mach_port_t>> = OnceLock::new();
    *PSET.get_or_init(|| {
        let mut pset: libc::mach_port_t = 0;
        // SAFETY: `pset` is a valid out-pointer; the host port is this host's.
        let kr = unsafe { ffi::processor_set_default(ffi::host_port(), &mut pset) };
        (kr == ffi::KERN_SUCCESS && pset != 0).then_some(pset)
    })
}

fn uptime_secs() -> Option<u64> {
    let boot: libc::timeval = sysctl::read(c"kern.boottime")?;
    let boot = u64::try_from(boot.tv_sec).ok()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    now.checked_sub(boot)
}

/// Maps `logical-cpu-id` to its cluster kind from the IODeviceTree `cpu` nodes.
/// Missing or malformed entries are simply absent, so those cores report `Unknown`.
fn read_core_kinds() -> HashMap<u32, CoreKind> {
    let mut kinds = HashMap::new();
    let Some(entries) = iokit::all_in_plane(c"IODeviceTree") else {
        return kinds;
    };
    for entry in entries {
        // `device_type` is CFData (`<"cpu">`), NUL-terminated, not a CFString.
        let is_cpu = entry
            .property("device_type")
            .and_then(|v| as_bytes(&v))
            .is_some_and(|b| b.starts_with(b"cpu"));
        if !is_cpu {
            continue;
        }
        // `logical-cpu-id` is a CFNumber on this platform; accept 4-byte CFData too.
        let id = entry
            .property("logical-cpu-id")
            .and_then(|v| {
                as_i64(&v).or_else(|| {
                    as_bytes(&v)
                        .filter(|b| b.len() >= 4)
                        .map(|b| i64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])))
                })
            })
            .and_then(|n| u32::try_from(n).ok());
        let cluster = entry
            .property("cluster-type")
            .and_then(|v| as_bytes(&v))
            .and_then(|b| b.first().copied());
        if let (Some(id), Some(cluster)) = (id, cluster) {
            let kind = match cluster {
                b'E' => CoreKind::Efficiency,
                b'P' => CoreKind::Performance,
                _ => CoreKind::Unknown,
            };
            kinds.insert(id, kind);
        }
    }
    kinds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_count_is_read_without_root() {
        let threads = thread_count().expect("processor_set_statistics works for any user");
        assert!(threads > 0, "a running system has threads");
    }

    #[test]
    fn repeated_reads_reuse_the_cached_port() {
        // Calling the sampler API many times must not fail once the port is cached.
        for _ in 0..50 {
            assert!(thread_count().is_some());
        }
    }
}
