//! Snapshot types produced by platform samplers and consumed by the UI.
//! Every value that the platform cannot provide is `None`; never invent one.

use std::sync::Arc;

/// Port implemented by platform adapters (`monitor-macos`).
pub trait Sampler: Send {
    /// Takes one sample of the whole machine. Called once per tick.
    fn sample(&mut self) -> Snapshot;
}

/// Everything collected in one tick.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub processes: Vec<ProcessSample>,
    pub cpu: CpuStats,
    pub memory: MemoryStats,
    pub network: NetworkStats,
    /// `None` when no GPU is reported by the platform.
    pub gpu: Option<GpuStats>,
}

/// One process as seen in a single tick.
#[derive(Clone, Debug)]
pub struct ProcessSample {
    pub pid: i32,
    pub parent_pid: i32,
    /// Process macOS holds responsible for this one (e.g. Safari for WebContent).
    pub responsible_pid: Option<i32>,
    pub name: Arc<str>,
    /// Full executable path, when the platform exposes it.
    pub exe: Option<Arc<str>>,
    /// Regular GUI application (visible in the Dock).
    pub is_app: bool,
    pub usage: Usage,
}

/// Per-process (or per-group) resource usage.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    /// Percent of the WHOLE machine, 0..=100 (as Windows reports it).
    pub cpu_percent: Option<f32>,
    /// Physical footprint in bytes.
    pub memory_bytes: Option<u64>,
    /// Percent of the GPU, 0..=100.
    pub gpu_percent: Option<f32>,
    /// Receive throughput in BYTES per second.
    pub net_rx_bps: Option<f64>,
    /// Send throughput in BYTES per second.
    pub net_tx_bps: Option<f64>,
}

/// Whether a logical core is an efficiency or performance core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreKind {
    Efficiency,
    Performance,
    Unknown,
}

/// One logical CPU core.
#[derive(Clone, Debug)]
pub struct CoreStats {
    pub id: u32,
    pub kind: CoreKind,
    /// Percent of this core, 0..=100.
    pub usage_percent: f32,
}

/// Whole-machine CPU statistics.
#[derive(Clone, Debug, Default)]
pub struct CpuStats {
    pub brand: Arc<str>,
    /// Percent of the whole machine, 0..=100.
    pub total_percent: f32,
    pub cores: Vec<CoreStats>,
    /// Degrees Celsius, average of efficiency-core sensors.
    pub efficiency_temp_c: Option<f32>,
    /// Degrees Celsius, average of performance-core sensors.
    pub performance_temp_c: Option<f32>,
    pub process_count: u32,
    pub thread_count: Option<u32>,
    /// Seconds since boot.
    pub uptime_secs: u64,
}

/// Physical memory breakdown. All values in bytes.
#[derive(Clone, Debug, Default)]
pub struct MemoryStats {
    pub total: u64,
    pub used: u64,
    pub app: u64,
    pub wired: u64,
    pub compressed: u64,
    pub cached: u64,
    pub swap_used: u64,
    pub swap_total: u64,
}

/// Primary network interface throughput.
#[derive(Clone, Debug, Default)]
pub struct NetworkStats {
    /// BSD interface name, e.g. `en0`.
    pub interface: Option<Arc<str>>,
    pub display_name: Option<Arc<str>>,
    pub ipv4: Option<Arc<str>>,
    /// Bytes per second.
    pub rx_bps: f64,
    /// Bytes per second.
    pub tx_bps: f64,
    /// Bytes since boot.
    pub rx_total: u64,
    /// Bytes since boot.
    pub tx_total: u64,
}

/// GPU statistics.
#[derive(Clone, Debug, Default)]
pub struct GpuStats {
    pub name: Arc<str>,
    pub core_count: Option<u32>,
    /// Percent, 0..=100.
    pub usage_percent: f32,
    pub renderer_percent: Option<f32>,
    pub tiler_percent: Option<f32>,
    /// Bytes.
    pub memory_used: Option<u64>,
    /// Bytes.
    pub memory_allocated: Option<u64>,
    /// Degrees Celsius.
    pub temp_c: Option<f32>,
}
