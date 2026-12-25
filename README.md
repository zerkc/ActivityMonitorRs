# Activity Monitor

A Windows-Task-Manager-style, view-only system monitor for macOS, written in Rust with [GPUI](https://crates.io/crates/gpui). It groups processes by app, so a browser and its helpers appear as one expandable row, and it puts CPU, memory, GPU, network and temperatures on one Performance-style page.

It never changes the system: there is no way to kill or renice a process.

## Run

```sh
cargo run --release -p activity-monitor
```

macOS only; developed on Apple silicon. The two pages, Processes and Stats, are tabs in the title bar. Drag the empty part of the bar to move the window, and double-click it for the system action.

Development only: `ACTIVITY_MONITOR_PAGE` opens a page directly, for example `processes`, `stats`, or `stats:gpu`.

## Architecture

The workspace has three crates, and dependencies point inwards:

| Crate | Package | Role |
|---|---|---|
| `crates/core` | `monitor-core` | Pure domain: snapshot types, the `Sampler` trait, grouping, sorting, history ring buffers, formatting. No FFI, no UI, no dependencies. |
| `crates/macos` | `monitor-macos` | `MacSampler`, the macOS adapter. Every `unsafe` call lives here. |
| `crates/app` | `activity-monitor` | The GPUI interface. A background thread samples once per second and sends the newest snapshot to the UI. |

Sampling happens on one thread, and the UI only drains a one-slot channel, so nothing accumulates when the UI is busy.

Other tools:

- `cargo run --release -p monitor-macos --example dump` prints what the adapter reads, for comparison with `top`, `vm_stat`, `netstat -ib`.
- `cargo run -p activity-monitor --example capture_pages -- --live` renders the pages offscreen from real samples, as BMP files.

## Metric sources

| Metric | Source |
|---|---|
| Per-process CPU and memory | `proc_pid_rusage` (`ri_phys_footprint`); other users' processes come from one `/bin/ps` call per tick |
| Per-process GPU | IORegistry `IOAccelerator` client accounting |
| Per-process network | Private `NetworkStatistics` framework, queried in process |
| Apps and background processes | `NSRunningApplication.activationPolicy` (live), for executables directly in a bundle's `Contents/MacOS` only; re-read about every 3 s |
| Total CPU and per-core usage | `host_processor_info` tick counters |
| Core kinds (efficiency / performance) | IODeviceTree `cluster-type` |
| Thread count | `processor_set_statistics` on the default processor set |
| Memory breakdown | `host_statistics64`, `hw.memsize` |
| Swap | `vm.swapusage` |
| Network totals and rates | Interface MIB (`IFMIB_IFDATA`), 64-bit counters, physical `en*` interfaces |
| GPU usage and memory | IORegistry `IOAccelerator` `PerformanceStatistics` |
| Temperatures | AppleSMC `flt ` keys |

Unavailable values are shown as `—`. They are never estimated.

## Limitations

- **CPU is relative to the whole machine**, as in Windows: 100% means every core is busy, so one busy core on an 8-core Mac shows about 12.5%.
- **Other users' processes** (for example root daemons) report memory as RSS from `ps`, not the physical footprint used for your own processes, so their numbers are not directly comparable.
- **Private Apple APIs** (`NetworkStatistics`, and the IORegistry and SMC layouts) are not stable. An OS update can change or remove them; the affected column then shows `—`.
- **Temperatures** depend on the SMC keys of each chip. They were verified only on an Apple M2 (macOS 27.2). On other chips, temperatures may be missing or wrong.
- **Interface counters** cover physical `en*` interfaces only. Byte totals are cumulative since boot, so they can differ from a tool that also counts virtual interfaces.
- **Apps are Dock-visible processes.** A bundle whose live activation policy is not Regular (background services, menu-bar agents) is listed under Background processes. A newly launched app appears within a few seconds, once AppKit knows it.
- **Apple silicon only.** Intel Macs are untested.
