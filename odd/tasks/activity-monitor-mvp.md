# Activity Monitor MVP

## Objective

A Windows-Task-Manager-style, view-only system monitor for macOS, written in Rust with GPUI, with a low memory footprint.

## Problem and why

macOS Activity Monitor does not group processes per app (e.g. "Brave 5 GB" expanding into its renderers) and splits system stats across tabs. The user wants the Windows Task Manager experience.

## Authorized scope

- Exactly two sections: **Processes** and **Stats**. Originally a left sidebar; title bar tabs since T6, by user request.
- **Processes**: full process list grouped like Windows ("Apps" / "Background processes"), expandable groups, columns Name, CPU, Memory, GPU, Network. Sortable columns.
- **Stats**: Windows "Performance" layout: selectable cards with sparklines (CPU, Memory, Network, GPU) and a detail pane.
  - CPU: total, every core separated by Efficiency / Performance cluster with its usage, temperature.
  - Memory: usage breakdown and swap.
  - Network: receive / send throughput.
  - GPU: usage, memory, temperature.
- Out of scope: killing processes or any other mutation of the system, disk stats, settings, packaging/signing.

## Constraints

- No root, no privileged helper, no child process per tick except the `/bin/ps` fallback below.
- Unavailable metrics are `None` and render as `—`. Never invent a value.
- Memory: empty GPUI 1000x700 window measured at 51 MB footprint. Target: total <= 100 MB footprint with ~600 processes.
- UI copy, code and docs in English.
- GPUI 0.3.0 from crates.io with `gpui_platform` 0.3.0 and feature `runtime_shaders` (the Metal Toolchain is not installed on this machine).

## Verified platform facts (Apple M2, macOS 27.2, 2026-12-24)

| Metric | Source | Evidence |
|---|---|---|
| Per-process CPU, memory (own processes) | `proc_pid_rusage(RUSAGE_INFO_V4)`, `ri_phys_footprint` | 397 of 607 pids OK |
| Same, other users' processes | EPERM for 210 pids; fall back to one setuid `/bin/ps -axo pid=,rss=,time=` per tick | `ps` returned root processes |
| Per-process GPU | IORegistry, children of `IOAccelerator`: `IOUserClientCreator` = "pid N, name", `AppUsage[].accumulatedGPUTime` (ns, cumulative) | readable without root |
| Per-process network | private `NetworkStatistics.framework` (`NStatManager*`), in process | 124 sources queried in 6 ms; `nettop` one-shot takes 5 s, so do not use it |
| GPU total | `IOAccelerator` `PerformanceStatistics`: `Device Utilization %`, `Renderer Utilization %`, `Tiler Utilization %`, `In use system memory`, `Alloc system memory`; `model`, `gpu-core-count` | readable |
| Temperatures | AppleSMC user client, `flt ` keys: `Te*` efficiency cores, `Tp*` performance cores, `Tg*` GPU | 39 keys read without root |
| Core type | IODeviceTree `cpus/cpuN`: `logical-cpu-id`, `cluster-type` "E"/"P" | cpu0-3 = E, cpu4-7 = P |
| Swap | sysctl `vm.swapusage` | readable |

Working C / Objective-C probes: `/tmp/amr-probe/{t.c,n.m,s.c}` (temporary); minimal GPUI app: `/tmp/amr-probe/g`.

## Architecture

Cargo workspace, dependencies point inwards:

- `crates/core` (`monitor-core`): pure domain. Snapshot types, `Sampler` port, grouping, sorting, history ring buffer, formatting. No FFI, no GPUI, no dependencies.
- `crates/macos` (`monitor-macos`): `MacSampler` adapter implementing `Sampler`. All `unsafe` lives here.
- `crates/app` (`activity-monitor`): GPUI UI. Samples on one background thread, publishes `Snapshot`s to the UI.

### Contract (`monitor-core`)

```rust
pub trait Sampler: Send { fn sample(&mut self) -> Snapshot; }

#[derive(Clone, Debug, Default)]
pub struct Snapshot { pub processes: Vec<ProcessSample>, pub cpu: CpuStats, pub memory: MemoryStats, pub network: NetworkStats, pub gpu: Option<GpuStats> }

#[derive(Clone, Debug)]
pub struct ProcessSample {
    pub pid: i32, pub parent_pid: i32,
    pub responsible_pid: Option<i32>,   // process macOS holds responsible (e.g. Safari for WebContent)
    pub name: Arc<str>, pub exe: Option<Arc<str>>,
    pub is_app: bool,                   // regular GUI app (Dock-visible)
    pub usage: Usage,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub cpu_percent: Option<f32>,       // 0..=100 of the WHOLE machine, as Windows does
    pub memory_bytes: Option<u64>,
    pub gpu_percent: Option<f32>,       // 0..=100
    pub net_rx_bps: Option<f64>, pub net_tx_bps: Option<f64>, // BYTES per second
}
pub enum CoreKind { Efficiency, Performance, Unknown }
pub struct CoreStats { pub id: u32, pub kind: CoreKind, pub usage_percent: f32 }
pub struct CpuStats { pub brand: Arc<str>, pub total_percent: f32, pub cores: Vec<CoreStats>, pub efficiency_temp_c: Option<f32>, pub performance_temp_c: Option<f32>, pub process_count: u32, pub thread_count: Option<u32>, pub uptime_secs: u64 }
pub struct MemoryStats { pub total: u64, pub used: u64, pub app: u64, pub wired: u64, pub compressed: u64, pub cached: u64, pub swap_used: u64, pub swap_total: u64 }
pub struct NetworkStats { pub interface: Option<Arc<str>>, pub display_name: Option<Arc<str>>, pub ipv4: Option<Arc<str>>, pub rx_bps: f64, pub tx_bps: f64, pub rx_total: u64, pub tx_total: u64 }
pub struct GpuStats { pub name: Arc<str>, pub core_count: Option<u32>, pub usage_percent: f32, pub renderer_percent: Option<f32>, pub tiler_percent: Option<f32>, pub memory_used: Option<u64>, pub memory_allocated: Option<u64>, pub temp_c: Option<f32> }
```

Every metric struct is `Clone + Debug + Default` (`CoreStats` needs no `Default`).

Grouping rules, first match wins:

1. Outermost `*.app` bundle in the process's own `exe` path.
2. Outermost `*.app` bundle of the `responsible_pid` process.
3. Same `exe` path; without `exe`, same `name`.

A group is an "App" when any member has `is_app`; otherwise "Background". A bundle group is named after the bundle without `.app`. Group usage sums members; a sum is `None` only when every member is `None`.

## Tasks

- [x] T1 Workspace scaffold and `monitor-core` with tests. Route: delegated (new crate, >20 lines, TDD). Commit a1291a9.
- [x] T2 `monitor-macos` collectors. Route: delegated (FFI, >20 lines). Depends on T1. Commit 483fad2. Worker timed out before reporting; verified by the parent.
- [x] T3 `activity-monitor` UI against a demo sampler. Route: delegated (multi-file). Depends on T1; parallel with T2. Commit cd15f80.
- [x] T4 Wire `MacSampler`, cross-check values against system tools, measure footprint and CPU, tune. Depends on T2, T3. Route: delegated (multi-file). Includes 64-bit interface counters, thread count, scrollbar, interaction tests, README. Commit ce65699.
- [x] T5 Icons (requested by the user on 2026-12-24). Route: delegated (multi-file). Depends on T4. Commit 86ad277.
  - Real app icon on each group row, and on member rows whose own bundle has one; a neutral generic icon for processes without a bundle. Small icons for the Processes and Stats sidebar entries.
  - Source: `NSWorkspace.iconForFile` on the bundle, drawn to 32x32 BGRA. Load lazily for visible rows, off the UI thread, cached by bundle path, evicted (including `drop_image`) when the group disappears.
  - Measured with a probe over 55 installed apps: 4 KB per icon, about 8 ms each, +3 MB footprint for all 55.
- [x] T6 Title bar tabs and larger section titles (requested by the user on 2026-12-24). Route: delegated (multi-file). Depends on T5. Commit 0fff15f.
  - Remove the left sidebar. "Processes" and "Stats" become tabs inside the window title bar.
  - Larger "Apps" and "Background processes" section titles.
  - Defect: background services shipped as `.app` bundles (`privatecloudcomputed`, `sociallayerd`, `UserNotificationCenter`) are listed under Apps. Decide with the live activation policy, not only Info.plist flags.
- [x] T7 Process search, app icon and `ActivityMonitorRs` name (requested by the user on 2026-12-24). Route: delegated (multi-file). Depends on T6. Commit 17112ce.
  - Search field in the title bar on the Processes page; filters by name or PID.
  - Original app icon, generated by a script in the repository.
  - Executable, bundle and menu name `ActivityMonitorRs`; `scripts/bundle.sh` builds `ActivityMonitorRs.app` with the icon.
  - Packaging was out of scope at first; a local ad-hoc signed bundle is now in scope. Notarization and installers stay out.

## Acceptance criteria

- Brave (or any multi-process app) appears as one group whose memory is the sum of its helpers, and expands into them.
- Cores are listed under the correct cluster; a synthetic load is visible in the right columns.
- Totals are consistent with `top`, `vm_stat`, `sysctl vm.swapusage`, `netstat -ib`.
- `cargo test`, `cargo clippy -- -D warnings`, `cargo fmt --check` pass; release footprint <= 100 MB.

## Verification evidence

- T1: 31 tests pass (RED observed first), clippy and fmt clean.
- T2: 32 tests pass, clippy and fmt clean. `yes` load reads 12.4% (expected 12.5%); `curl --limit-rate 3M` reads 2.9 MB/s on the curl process; swap matches `sysctl`; sampler footprint stable at 5.5 MB from 12 s to 67 s; `sample()` takes 42-50 ms, 0.8% CPU.
- T2 defect found: `NET_RT_IFLIST2` totals are truncated to 32 bits without Apple's entitlement (3.9 GB vs 34.2 GB in `netstat`). `IFMIB_IFDATA` matches `netstat` exactly. Fix is in T4.
- T3: 16 tests pass, clippy and fmt clean. Offscreen renders reviewed for all five pages. RED was not observed before implementation for the state module.
- T4: 97 tests pass (core 31, app 30, macos 36), clippy and fmt clean. Release binary with real data: 59 MB footprint at 30 s and at 90 s on Processes, 56 MB on Stats; 1.9% of one core. Network totals match `netstat` (32.3 GiB). Thread count 3733-3998, consistent with `top`. Per-process network rechecked: `claude` 66 of 75 KB/s total.
- Not verified by a test: scrollbar drag. Real-window screenshots are blocked by the missing screen-recording permission; captures are offscreen renders.
- T5: all tests pass, clippy and fmt clean. Footprint 71 MB at 80 s, 68 MB at 110 s. CPU compared side by side with the previous commit, 60 s, both start orders: frontmost window 5.1% before / 6.2% after, background window 2.6% before / 3.3% after (percent of one core). The frontmost window costs more in both versions; the earlier 1.9% figure is not representative.
- T6: 117 tests pass (core 37, app 43, macos 37), clippy and fmt clean. Release footprint 66 MB at 40 s. Apps lists only regular apps; the three misplaced services moved out. Calculator launched during a dump was classified as an app.
- Needs a manual check in the real window: dragging by the title bar, double click on it, traffic light alignment, scrollbar drag.
- T7: 145 tests pass (core 37, app 71, macos 37), clippy and fmt clean. Bundle passes `plutil -lint` and `codesign --verify --strict`, starts with `open`, `lsappinfo` name is `ActivityMonitorRs`, footprint 66 MB at 45 s. Icon reviewed at 512, 128, 32 and 16 px.
- Our own group reads 107 MB: 66 MB for the app plus system services macOS attributes to it, mainly `MTLCompilerService` (about 24 MB, from `runtime_shaders`).
- `ps -o ucomm` shows `ActivityMonitorR`: the kernel limits that field to 16 characters.
- Also needs a manual check in the real window: typing and mouse selection in the search field.

## Next step

The user confirmed the merge to `main`, the MIT license and publication on 2026-12-26. Manual checks of the real window remain open.
