//! Per-core CPU usage, core kinds, brand, uptime and logical CPU count.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use monitor_core::{CoreKind, CoreStats};

use crate::cf::{as_bytes, as_i64};
use crate::ffi::{self, mach_host_self};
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
            mach_host_self(),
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
