//! GPU totals from `IOAccelerator` `PerformanceStatistics`, and per-process GPU time from the
//! `AppUsage` of each user client (`IOUserClientCreator` = "pid N, name").

use std::collections::HashMap;
use std::sync::Arc;

use core_foundation::string::CFString;

use crate::cf::{as_array, as_dict, as_f64, as_i64, as_string, dict_get};
use crate::iokit::{IoObject, children, matching_services};
use crate::rates::{gpu_percent, parse_pid_creator};

/// Whole-GPU values from the first accelerator that reports `PerformanceStatistics`.
#[derive(Clone, Debug)]
pub struct GpuTotals {
    pub name: Arc<str>,
    pub core_count: Option<u32>,
    pub usage_percent: f32,
    pub renderer_percent: Option<f32>,
    pub tiler_percent: Option<f32>,
    pub memory_used: Option<u64>,
    pub memory_allocated: Option<u64>,
}

/// One tick of GPU data.
#[derive(Debug, Default)]
pub struct GpuReading {
    pub totals: Option<GpuTotals>,
    /// `Some` when the accelerator registry could be walked. A pid missing from the map had
    /// no GPU client; a pid present with `None` has no previous sample yet.
    pub clients: Option<HashMap<i32, Option<f32>>>,
}

/// Remembers the previous cumulative GPU time per pid.
#[derive(Debug, Default)]
pub struct GpuReader {
    prev_ns: HashMap<i32, u64>,
}

impl GpuReader {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads totals and per-pid GPU percentages. `elapsed_secs` is the measured time since the
    /// previous tick, or `None` on the first tick.
    pub fn read(&mut self, elapsed_secs: Option<f64>) -> GpuReading {
        let Some(accelerators) = matching_services(c"IOAccelerator") else {
            self.prev_ns.clear();
            return GpuReading::default();
        };
        let mut totals = None;
        let mut cumulative: HashMap<i32, u64> = HashMap::new();
        for accel in accelerators {
            if totals.is_none() {
                totals = read_totals(&accel);
            }
            add_client_usage(&accel, &mut cumulative);
        }
        let clients = self.percentages(cumulative, elapsed_secs);
        GpuReading {
            totals,
            clients: Some(clients),
        }
    }

    fn percentages(
        &mut self,
        cumulative: HashMap<i32, u64>,
        elapsed_secs: Option<f64>,
    ) -> HashMap<i32, Option<f32>> {
        let mut out = HashMap::with_capacity(cumulative.len());
        for (&pid, &cur) in &cumulative {
            let value = match (self.prev_ns.get(&pid), elapsed_secs) {
                (Some(&prev), Some(secs)) => {
                    // A sum that fell (a client went away) counts as no GPU time this tick.
                    let delta = cur.saturating_sub(prev);
                    Some(gpu_percent(delta, secs))
                }
                _ => None,
            };
            out.insert(pid, value);
        }
        // Keep only pids that still have a client, so a reused pid starts with no baseline.
        self.prev_ns = cumulative;
        out
    }
}

/// Reads `PerformanceStatistics`, `model` and `gpu-core-count` from one accelerator.
fn read_totals(accel: &IoObject) -> Option<GpuTotals> {
    let stats = accel
        .property("PerformanceStatistics")
        .and_then(|v| as_dict(&v))?;
    let usage = dict_get(&stats, "Device Utilization %").and_then(|v| as_f64(&v))?;
    let name = accel
        .property("model")
        .and_then(|v| as_string(&v))
        .unwrap_or_else(|| "GPU".to_string());
    let core_count = accel
        .property("gpu-core-count")
        .and_then(|v| as_i64(&v))
        .and_then(|n| u32::try_from(n).ok());
    let pct = |key: &str| {
        dict_get(&stats, key)
            .and_then(|v| as_f64(&v))
            .map(|x| x as f32)
    };
    let bytes = |key: &str| {
        dict_get(&stats, key)
            .and_then(|v| as_i64(&v))
            .and_then(|n| u64::try_from(n).ok())
    };
    Some(GpuTotals {
        name: Arc::from(name.as_str()),
        core_count,
        usage_percent: (usage as f32).clamp(0.0, 100.0),
        renderer_percent: pct("Renderer Utilization %"),
        tiler_percent: pct("Tiler Utilization %"),
        memory_used: bytes("In use system memory"),
        memory_allocated: bytes("Alloc system memory"),
    })
}

/// Sums `accumulatedGPUTime` (ns) of every user client under `accel`, per creator pid.
fn add_client_usage(accel: &IoObject, cumulative: &mut HashMap<i32, u64>) {
    let Some(clients) = children(accel) else {
        return;
    };
    for client in clients {
        let Some(pid) = client
            .property("IOUserClientCreator")
            .and_then(|v| as_string(&v))
            .and_then(|s| parse_pid_creator(&s))
        else {
            continue;
        };
        let total = app_usage_ns(&client);
        *cumulative.entry(pid).or_insert(0) += total;
    }
}

/// Sum of `accumulatedGPUTime` over the `AppUsage` array of one client.
fn app_usage_ns(client: &IoObject) -> u64 {
    let Some(usage) = client.property("AppUsage") else {
        return 0;
    };
    let Some(items) = as_array(&usage) else {
        return 0;
    };
    let key = CFString::new("accumulatedGPUTime");
    let mut total = 0u64;
    for i in 0..items.len() {
        let Some(item) = items.get(i) else {
            continue;
        };
        let Some(dict) = as_dict(&item) else {
            continue;
        };
        if let Some(ns) = dict
            .find(&key)
            .and_then(|v| as_i64(&v))
            .and_then(|n| u64::try_from(n).ok())
        {
            total = total.saturating_add(ns);
        }
    }
    total
}
