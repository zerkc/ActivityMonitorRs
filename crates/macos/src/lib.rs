//! macOS adapter for `monitor-core`. Every macOS API call lives in this crate; each source has
//! its own module, and `MacSampler` assembles them into a `Snapshot` once per tick.
//!
//! Unavailable data is `None` (or a zeroed default for non-optional fields) and never invented.

use std::time::Instant;

pub use icons::{IconBitmap, load_icon};
pub use monitor_core::Sampler;
use monitor_core::{CpuStats, GpuStats, NetworkStats, ProcessSample, Snapshot, Usage};
pub use signal::Signal;

mod apps;
mod cache;
mod cf;
mod cpu;
mod ffi;
mod gpu;
mod icons;
mod iokit;
mod ledger;
mod memory;
mod netif;
mod nstat;
mod processes;
mod ps;
mod rates;
pub mod signal;
mod smc;
mod sysctl;

use cpu::CpuReader;
use gpu::GpuReader;
use netif::NetInterfaces;
use nstat::{NetProcesses, PidRates};
use processes::ProcessReader;
use smc::Smc;

/// The macOS sampler. Create it on the thread that will call `sample`.
pub struct MacSampler {
    cpu: CpuReader,
    processes: ProcessReader,
    gpu: GpuReader,
    smc: Option<Smc>,
    net_processes: Option<NetProcesses>,
    net_interfaces: NetInterfaces,
    last_tick: Option<Instant>,
}

impl MacSampler {
    pub fn new() -> Self {
        let cpu = CpuReader::new();
        let processes = ProcessReader::new(cpu.logical_cpus());
        Self {
            cpu,
            processes,
            gpu: GpuReader::new(),
            smc: Smc::open(),
            net_processes: NetProcesses::new(),
            net_interfaces: NetInterfaces::new(),
            last_tick: None,
        }
    }
}

impl Default for MacSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Sampler for MacSampler {
    fn sample(&mut self) -> Snapshot {
        let now = Instant::now();
        let elapsed = self.last_tick.map(|t| now.duration_since(t).as_secs_f64());
        self.last_tick = Some(now);

        let temps = self.smc.as_ref().map(Smc::read_temps).unwrap_or_default();
        let cpu_reading = self.cpu.read();
        let memory = memory::read().unwrap_or_default();
        let rows = self.processes.read(elapsed).rows;
        let gpu_reading = self.gpu.read(elapsed);
        let net_by_pid: Option<PidRates> = self.net_processes.as_mut().and_then(|n| n.sample(now));
        let net = self.net_interfaces.read(elapsed);

        let processes: Vec<ProcessSample> = rows
            .into_iter()
            .map(|row| {
                // A pid without a GPU client is `Some(0.0)` when the source works.
                let gpu_percent = match &gpu_reading.clients {
                    Some(m) => m.get(&row.pid).copied().unwrap_or(Some(0.0)),
                    None => None,
                };
                let (net_rx_bps, net_tx_bps) = match &net_by_pid {
                    Some(m) => {
                        let (rx, tx) = m.get(&row.pid).copied().unwrap_or((0.0, 0.0));
                        (Some(rx), Some(tx))
                    }
                    None => (None, None),
                };
                ProcessSample {
                    pid: row.pid,
                    parent_pid: row.parent_pid,
                    responsible_pid: row.responsible_pid,
                    name: row.name,
                    exe: row.exe,
                    is_app: row.is_app,
                    usage: Usage {
                        cpu_percent: row.cpu_percent,
                        memory_bytes: row.memory_bytes,
                        gpu_percent,
                        net_rx_bps,
                        net_tx_bps,
                    },
                }
            })
            .collect();

        let process_count = u32::try_from(processes.len()).unwrap_or(u32::MAX);
        let cpu = match cpu_reading {
            Some(reading) => CpuStats {
                brand: self.cpu.brand(),
                total_percent: reading.total_percent,
                cores: reading.cores,
                efficiency_temp_c: temps.efficiency,
                performance_temp_c: temps.performance,
                process_count,
                thread_count: cpu::thread_count(),
                uptime_secs: reading.uptime_secs,
            },
            None => CpuStats {
                brand: self.cpu.brand(),
                efficiency_temp_c: temps.efficiency,
                performance_temp_c: temps.performance,
                process_count,
                ..Default::default()
            },
        };

        let gpu = gpu_reading.totals.map(|t| GpuStats {
            name: t.name,
            core_count: t.core_count,
            usage_percent: t.usage_percent,
            renderer_percent: t.renderer_percent,
            tiler_percent: t.tiler_percent,
            memory_used: t.memory_used,
            memory_allocated: t.memory_allocated,
            temp_c: temps.gpu,
        });

        let network = NetworkStats {
            interface: net.interface,
            display_name: net.display_name,
            ipv4: net.ipv4,
            rx_bps: net.rx_bps,
            tx_bps: net.tx_bps,
            rx_total: net.rx_total,
            tx_total: net.tx_total,
        };

        Snapshot {
            processes,
            cpu,
            memory,
            network,
            gpu,
        }
    }
}

// Compile-time check: the sampler must be movable to its background thread. Its only non-`Send`
// member, the NetworkStatistics blocks, is covered by `unsafe impl Send for NetProcesses`.
const _: fn() = || {
    fn assert_send<T: Send>() {}
    assert_send::<MacSampler>();
};
