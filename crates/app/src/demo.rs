//! Demo sampler: a fixed process population with values that vary each tick.
//! Compiled only for tests and the `capture_pages` example, never into the release binary.
//! Never reads the system.

use std::sync::Arc;

use monitor_core::{
    CoreKind, CoreStats, CpuStats, GpuStats, MemoryStats, NetworkStats, ProcessSample, Sampler,
    Snapshot, Usage,
};

const GIB: u64 = 1024 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;
const TOTAL_PROCESSES: usize = 600;
const BRAVE_HELPERS: usize = 15;
const WEBCONTENT: usize = 4;

/// Static description of one process; values are derived per tick.
struct Spec {
    pid: i32,
    parent_pid: i32,
    responsible_pid: Option<i32>,
    name: Arc<str>,
    exe: Option<Arc<str>>,
    is_app: bool,
    /// Machine percent when fully busy.
    base_cpu: f32,
    base_memory: u64,
    /// Drives which metrics are unavailable and how values vary.
    seed: u64,
}

/// Deterministic-shape demo sampler.
pub struct DemoSampler {
    tick: u64,
    specs: Vec<Spec>,
    rx_total: u64,
    tx_total: u64,
    uptime_base: u64,
}

impl Default for DemoSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl DemoSampler {
    pub fn new() -> Self {
        Self {
            tick: 0,
            specs: build_specs(),
            rx_total: 3 * GIB,
            tx_total: GIB,
            uptime_base: 3 * 86_400 + 2 * 3_600,
        }
    }
}

impl Sampler for DemoSampler {
    fn sample(&mut self) -> Snapshot {
        self.tick += 1;
        let tick = self.tick;

        let processes: Vec<ProcessSample> = self.specs.iter().map(|s| s.sample(tick)).collect();

        let cores = demo_cores(tick);
        let total_percent = cores.iter().map(|c| c.usage_percent).sum::<f32>() / cores.len() as f32;

        let rx_bps = 40_000.0 + 2_500_000.0 * noise(0xA1, tick) as f64;
        let tx_bps = 8_000.0 + 600_000.0 * noise(0xA2, tick) as f64;
        self.rx_total += rx_bps as u64;
        self.tx_total += tx_bps as u64;

        let memory_total = 16 * GIB;
        let app = 5 * GIB + (noise(0xB1, tick) * GIB as f32) as u64;
        let wired = 2 * GIB;
        let compressed = GIB / 2 + (noise(0xB2, tick) * (GIB / 2) as f32) as u64;
        let cached = 2 * GIB + (noise(0xB3, tick) * GIB as f32) as u64;
        let used = app + wired + compressed;

        Snapshot {
            cpu: CpuStats {
                brand: "Apple M2".into(),
                total_percent,
                cores,
                efficiency_temp_c: Some(50.0 + 6.0 * noise(0xC1, tick)),
                performance_temp_c: Some(56.0 + 10.0 * noise(0xC2, tick)),
                process_count: processes.len() as u32,
                thread_count: Some(2_400 + (noise(0xC3, tick) * 300.0) as u32),
                uptime_secs: self.uptime_base + tick,
            },
            memory: MemoryStats {
                total: memory_total,
                used,
                app,
                wired,
                compressed,
                cached,
                swap_used: GIB / 4 + (noise(0xD1, tick) * (GIB / 2) as f32) as u64,
                swap_total: 2 * GIB,
            },
            network: NetworkStats {
                interface: Some("en0".into()),
                display_name: Some("Wi-Fi".into()),
                ipv4: Some("192.168.1.23".into()),
                rx_bps,
                tx_bps,
                rx_total: self.rx_total,
                tx_total: self.tx_total,
            },
            gpu: Some(GpuStats {
                name: "Apple M2".into(),
                core_count: Some(10),
                usage_percent: 2.0 + 30.0 * noise(0xE1, tick),
                renderer_percent: Some(1.0 + 25.0 * noise(0xE2, tick)),
                tiler_percent: Some(1.0 + 10.0 * noise(0xE3, tick)),
                memory_used: Some(900 * MIB + (noise(0xE4, tick) * (300 * MIB) as f32) as u64),
                memory_allocated: Some(2 * GIB),
                temp_c: Some(55.0 + 4.0 * noise(0xE5, tick)),
            }),
            processes,
        }
    }
}

impl Spec {
    fn sample(&self, tick: u64) -> ProcessSample {
        let n = noise(self.seed, tick);
        let cpu = (!self.seed.is_multiple_of(11)).then_some(self.base_cpu * (0.5 + n));
        let memory = (self.seed % 13 != 3)
            .then(|| self.base_memory + (n * self.base_memory as f32 / 8.0) as u64);
        let usage = if self.is_app {
            Usage {
                cpu_percent: cpu,
                memory_bytes: memory,
                gpu_percent: Some(3.0 * n),
                net_rx_bps: Some(f64::from(n) * 200_000.0),
                net_tx_bps: Some(f64::from(n) * 30_000.0),
            }
        } else {
            Usage {
                cpu_percent: cpu,
                memory_bytes: memory,
                ..Usage::default()
            }
        };
        ProcessSample {
            pid: self.pid,
            parent_pid: self.parent_pid,
            responsible_pid: self.responsible_pid,
            name: self.name.clone(),
            exe: self.exe.clone(),
            is_app: self.is_app,
            usage,
        }
    }
}

fn build_specs() -> Vec<Spec> {
    let mut specs = Vec::with_capacity(TOTAL_PROCESSES);
    let push = |specs: &mut Vec<Spec>, spec: Spec| specs.push(spec);

    // Brave Browser: main process plus helpers, all one app group.
    let brave = "/Applications/Brave Browser.app";
    push(
        &mut specs,
        Spec {
            pid: 1000,
            parent_pid: 1,
            responsible_pid: None,
            name: "Brave Browser".into(),
            exe: Some(format!("{brave}/Contents/MacOS/Brave Browser").into()),
            is_app: true,
            base_cpu: 4.0,
            base_memory: 420 * MIB,
            seed: 1,
        },
    );
    let helper_kinds = ["Renderer", "GPU", "Plugin", "Renderer", "Renderer"];
    for i in 0..BRAVE_HELPERS {
        let kind = helper_kinds[i % helper_kinds.len()];
        let name = format!("Brave Browser Helper ({kind})");
        let exe = format!(
            "{brave}/Contents/Frameworks/Brave Browser Framework.framework/Versions/A/Helpers/{name}.app/Contents/MacOS/{name}"
        );
        push(
            &mut specs,
            Spec {
                pid: 1001 + i as i32,
                parent_pid: 1000,
                responsible_pid: None,
                name: name.into(),
                exe: Some(exe.into()),
                is_app: false,
                base_cpu: 1.5 + (i % 4) as f32,
                base_memory: (60 + 35 * (i as u64 % 5)) * MIB,
                seed: 10 + i as u64,
            },
        );
    }

    // Safari: WebContent processes are attributed to Safari via responsible_pid.
    let safari_exe = "/Applications/Safari.app/Contents/MacOS/Safari";
    let webcontent_exe = "/System/Library/Frameworks/WebKit.framework/Versions/A/XPCServices/com.apple.WebKit.WebContent.xpc/Contents/MacOS/com.apple.WebKit.WebContent";
    push(
        &mut specs,
        Spec {
            pid: 2000,
            parent_pid: 1,
            responsible_pid: None,
            name: "Safari".into(),
            exe: Some(safari_exe.into()),
            is_app: true,
            base_cpu: 2.0,
            base_memory: 310 * MIB,
            seed: 30,
        },
    );
    for i in 0..WEBCONTENT {
        push(
            &mut specs,
            Spec {
                pid: 2001 + i as i32,
                parent_pid: 2000,
                responsible_pid: Some(2000),
                name: "com.apple.WebKit.WebContent".into(),
                exe: Some(webcontent_exe.into()),
                is_app: false,
                base_cpu: 3.0,
                base_memory: 180 * MIB,
                seed: 40 + i as u64,
            },
        );
    }
    // Exe-less WebKit helper: joins Safari through responsible_pid only.
    push(
        &mut specs,
        Spec {
            pid: 2005,
            parent_pid: 2000,
            responsible_pid: Some(2000),
            name: "com.apple.WebKit.Networking".into(),
            exe: None,
            is_app: false,
            base_cpu: 0.6,
            base_memory: 35 * MIB,
            seed: 50,
        },
    );

    // Other GUI apps, one process each unless noted.
    let apps: [(&str, &str, i32, u64); 4] = [
        (
            "Finder",
            "/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder",
            3000,
            120,
        ),
        (
            "Terminal",
            "/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal",
            3010,
            60,
        ),
        (
            "Notes",
            "/System/Applications/Notes.app/Contents/MacOS/Notes",
            3020,
            240,
        ),
        (
            "Slack",
            "/Applications/Slack.app/Contents/MacOS/Slack",
            3030,
            500,
        ),
    ];
    for (i, (name, exe, pid, mem)) in apps.into_iter().enumerate() {
        push(
            &mut specs,
            Spec {
                pid,
                parent_pid: 1,
                responsible_pid: None,
                name: name.into(),
                exe: Some(exe.into()),
                is_app: true,
                base_cpu: 1.0 + i as f32,
                base_memory: mem * MIB,
                seed: 60 + i as u64,
            },
        );
    }
    for i in 0..3 {
        let name = format!("Slack Helper ({}) ", ["Renderer", "GPU", "Utility"][i])
            .trim_end()
            .to_owned();
        push(
            &mut specs,
            Spec {
                pid: 3031 + i as i32,
                parent_pid: 3030,
                responsible_pid: None,
                name: name.clone().into(),
                exe: Some(
                    format!("/Applications/Slack.app/Contents/Frameworks/{name}.app/Contents/MacOS/{name}")
                        .into(),
                ),
                is_app: false,
                base_cpu: 1.2,
                base_memory: 150 * MIB,
                seed: 70 + i as u64,
            },
        );
    }

    // Background processes: daemons with a few instances each, plus exe-less ones.
    let mut i: u64 = 0;
    while specs.len() < TOTAL_PROCESSES {
        let instances = [1, 1, 2, 3, 1, 1, 4, 2][(i % 8) as usize];
        let name = format!("svc-{i:03}");
        let exe: Option<Arc<str>> = (i % 7 != 6).then(|| format!("/usr/libexec/{name}").into());
        for instance in 0..instances {
            if specs.len() >= TOTAL_PROCESSES {
                break;
            }
            let pid = 4000 + (i * 5 + instance) as i32;
            push(
                &mut specs,
                Spec {
                    pid,
                    parent_pid: 1,
                    responsible_pid: None,
                    name: name.as_str().into(),
                    exe: exe.clone(),
                    is_app: false,
                    base_cpu: 0.05 + (i % 9) as f32 * 0.2,
                    base_memory: (8 + (i * 37) % 180) * MIB / 4,
                    seed: 100 + i * 10 + instance,
                },
            );
        }
        i += 1;
    }
    specs
}

fn demo_cores(tick: u64) -> Vec<CoreStats> {
    (0..8u32)
        .map(|id| {
            let (kind, base) = if id < 4 {
                (CoreKind::Efficiency, 12.0)
            } else {
                (CoreKind::Performance, 35.0)
            };
            let wave = noise(0xF0 + u64::from(id), tick);
            CoreStats {
                id,
                kind,
                usage_percent: (base * 0.4 + base * 1.2 * wave).min(100.0),
            }
        })
        .collect()
}

/// Deterministic pseudo-random value in `0..1` from a seed and a tick.
fn noise(seed: u64, tick: u64) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ tick.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 31;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 29;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use monitor_core::{GroupKind, group_processes};

    #[test]
    fn demo_population_has_brave_safari_and_about_600_processes() {
        let snapshot = DemoSampler::new().sample();
        assert_eq!(snapshot.processes.len(), TOTAL_PROCESSES);

        let groups = group_processes(&snapshot.processes);
        let brave = groups
            .iter()
            .find(|g| &*g.key == "app:/Applications/Brave Browser.app")
            .expect("brave group");
        assert_eq!(brave.members.len(), 1 + BRAVE_HELPERS);
        assert_eq!(brave.kind, GroupKind::App);

        let safari = groups
            .iter()
            .find(|g| &*g.key == "app:/Applications/Safari.app")
            .expect("safari group");
        assert_eq!(safari.members.len(), 2 + WEBCONTENT);
    }

    #[test]
    fn demo_values_vary_between_ticks_and_include_unavailable_metrics() {
        let mut demo = DemoSampler::new();
        let a = demo.sample();
        let b = demo.sample();

        assert_ne!(a.processes[1].usage, b.processes[1].usage);
        assert_ne!(a.network.rx_bps, b.network.rx_bps);
        assert!(a.processes.iter().any(|p| p.usage.cpu_percent.is_none()));
        assert!(a.processes.iter().any(|p| p.usage.memory_bytes.is_none()));
        assert_eq!(a.cpu.cores.len(), 8);
        assert_eq!(
            a.cpu
                .cores
                .iter()
                .filter(|c| c.kind == CoreKind::Efficiency)
                .count(),
            4
        );
    }
}
