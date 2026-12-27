# ActivityMonitorRs

A Windows-Task-Manager-style, view-only system monitor for macOS, written in Rust with [GPUI](https://crates.io/crates/gpui). It groups processes by app, so a browser and its helpers appear as one expandable row, and it puts CPU, memory, GPU, network and temperatures on one Performance-style page.

It never changes the system: there is no way to kill or renice a process.

## Run

```sh
cargo run --release -p activity-monitor
```

macOS only; developed on Apple silicon. The two pages, Processes and Stats, are tabs in the title bar. Drag the empty part of the bar to move the window, and double-click it for the system action.

Development only: `ACTIVITY_MONITOR_PAGE` opens a page directly, for example `processes`, `stats`, or `stats:gpu`.

## Build the app bundle

```sh
bash scripts/bundle.sh
```

This builds the release binary and writes `target/release/ActivityMonitorRs.app`: the executable, the icon, an `Info.plist` with the version from `Cargo.toml`, and an ad-hoc signature. It runs from any directory, deletes only its own output bundle, and installs nothing. The bundle is not notarized, so it runs on the Mac that built it. Check the signature with `codesign --verify --strict target/release/ActivityMonitorRs.app`.

To install it, copy it yourself:

```sh
cp -R target/release/ActivityMonitorRs.app /Applications/
```

The process, the executable, the window title and the menu all use the name `ActivityMonitorRs`. Quit it from the `ActivityMonitorRs` menu or with Cmd-Q.

## Search and shortcuts

On the Processes page, the search field at the right of the title bar filters the list by name or PID.

- Type to filter. Matching is case-insensitive and ignores surrounding spaces.
- A group whose app name matches shows all its members. Otherwise a group with matching members opens to show only those members. Clearing the search restores the groups you had open or closed.
- A query made of digits also matches the start of a PID, so `12` finds PIDs 12, 120 and 1234.
- Clicking a group that the search opened does nothing until the search is cleared.
- Esc clears the field; a second Esc returns the focus to the window.
- The "×" button also clears it.

| Shortcut | Action |
|---|---|
| Cmd-F | Show Processes and select the search text |
| Esc | Clear the search, or leave the field when it is empty |
| Cmd-A, Cmd-C, Cmd-X, Cmd-V | Select all, copy, cut, paste in the field (line breaks are removed on paste) |
| Shift-arrows, mouse drag | Select text in the field |
| Cmd-W | Close the window |
| Cmd-Q | Quit |

## App icon

The icon is drawn by `assets/icon/make_icon.swift` (CoreGraphics, one drawing function rendered at each size). It shows four bars in the monitor's resource colours (CPU, memory, network, GPU) on a dark blue-graphite tile, with one pulse line in front; the pulse is left out at 16 and 32 px. To regenerate it:

```sh
swift assets/icon/make_icon.swift /tmp/AppIcon.iconset assets/icon/icon-512.png
iconutil -c icns /tmp/AppIcon.iconset -o assets/icon/AppIcon.icns
```

![App icon](assets/icon/icon-512.png)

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

## License

[MIT](LICENSE). `crates/app/src/views/search_input.rs` contains portions derived from GPUI's `input` example, Copyright 2022 - 2025 Zed Industries, Inc., under the [Apache License 2.0](third_party/gpui/LICENSE-APACHE).
