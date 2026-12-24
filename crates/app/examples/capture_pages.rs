//! Offscreen captures of each page, for visual review without screen-recording
//! permission. Renders the same views through GPUI's visual-test context, so it
//! is not a screenshot of the release binary's window.
//!
//! Run: `cargo run -p activity-monitor --example capture_pages`
//!      `cargo run -p activity-monitor --example capture_pages -- --live`
//!
//! Default: the demo sampler, `demo-*.bmp` at 1000x700.
//! `--live`: the real `MacSampler`, 8 samples one second apart, then `live-*.bmp` at 1000x700
//! (Processes, the largest App group expanded, Stats CPU) and `small-*.bmp` at 760x480.
//! Output goes to `$ACTIVITY_MONITOR_SHOTS`, or `target/capture` relative to the working directory.
//! Convert the BMP files to PNG with `sips -s format png`, which ships with macOS.

#![allow(dead_code)]

#[path = "../src/demo.rs"]
mod demo;
#[path = "../src/state.rs"]
mod state;
#[path = "../src/theme.rs"]
mod theme;
#[path = "../src/views/mod.rs"]
mod views;

use std::io::Write;
use std::sync::mpsc;
use std::time::Duration;

use gpui::{AnyWindowHandle, AppContext as _, VisualTestAppContext, WindowHandle, px, size};
use monitor_core::{GroupKind, Sampler, Snapshot};
use monitor_macos::MacSampler;
use state::{Page, StatsCard};
use views::Monitor;

const PAGES: [(&str, Page, StatsCard); 5] = [
    ("processes", Page::Processes, StatsCard::Cpu),
    ("stats-cpu", Page::Stats, StatsCard::Cpu),
    ("stats-memory", Page::Stats, StatsCard::Memory),
    ("stats-network", Page::Stats, StatsCard::Network),
    ("stats-gpu", Page::Stats, StatsCard::Gpu),
];

/// Samples taken by `--live`, one second apart.
const LIVE_SAMPLES: usize = 8;

fn main() {
    let dir = std::env::var("ACTIVITY_MONITOR_SHOTS").unwrap_or_else(|_| "target/capture".into());
    std::fs::create_dir_all(&dir).expect("create output dir");
    let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));
    if std::env::args().any(|a| a == "--live") {
        live_captures(&mut cx, &dir);
    } else {
        demo_captures(&mut cx, &dir);
    }
}

fn demo_captures(cx: &mut VisualTestAppContext, dir: &str) {
    // A full minute of demo ticks so every chart is populated.
    let mut demo = demo::DemoSampler::new();
    let snapshots: Vec<_> = (0..state::HISTORY_LEN).map(|_| demo.sample()).collect();
    let (handle, any) = open(cx, size(px(1000.), px(700.)));

    handle
        .update(cx, |monitor, _, cx| {
            for snapshot in snapshots {
                monitor.apply(snapshot, cx);
            }
            if let Some(key) = monitor
                .processes
                .groups()
                .iter()
                .find(|g| &*g.key == "app:/Applications/Brave Browser.app")
                .map(|g| g.key.clone())
            {
                monitor.toggle_group(&key, cx);
            }
        })
        .expect("update monitor");

    for (name, page, card) in PAGES {
        set_page(cx, handle, page, card);
        shoot(cx, any, dir, &format!("demo-{name}"));
    }
}

/// Real samples from `MacSampler`, then the Processes page with the largest App group expanded,
/// and Stats CPU. Finishes with the Processes page and Stats CPU at 760x480.
fn live_captures(cx: &mut VisualTestAppContext, dir: &str) {
    let mut sampler = MacSampler::new();
    let mut samples: Vec<Snapshot> = Vec::with_capacity(LIVE_SAMPLES);
    let (handle, any) = open(cx, size(px(1000.), px(700.)));
    for i in 0..LIVE_SAMPLES {
        let snapshot = sampler.sample();
        handle
            .update(cx, |monitor, _, cx| monitor.apply(snapshot.clone(), cx))
            .expect("apply sample");
        samples.push(snapshot);
        if i + 1 < LIVE_SAMPLES {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    shoot(cx, any, dir, "live-processes");

    // Groups are sorted by the active column, so the first App group is the largest one.
    let largest_app = handle
        .update(cx, |monitor, _, _| {
            monitor
                .processes
                .groups()
                .iter()
                .find(|g| g.kind == GroupKind::App && g.members.len() > 1)
                .map(|g| g.key.clone())
        })
        .expect("read groups");
    if let Some(key) = largest_app {
        handle
            .update(cx, |monitor, _, cx| monitor.toggle_group(&key, cx))
            .expect("expand group");
        shoot(cx, any, dir, "live-processes-expanded");
        handle
            .update(cx, |monitor, _, cx| monitor.toggle_group(&key, cx))
            .expect("collapse group");
    }

    set_page(cx, handle, Page::Stats, StatsCard::Cpu);
    shoot(cx, any, dir, "live-stats-cpu");

    let (small, small_any) = open(cx, size(px(760.), px(480.)));
    // Every sample, so the sparklines have the same history as the large window.
    for snapshot in samples {
        small
            .update(cx, |monitor, _, cx| monitor.apply(snapshot, cx))
            .expect("apply sample");
    }
    set_page(cx, small, Page::Processes, StatsCard::Cpu);
    shoot(cx, small_any, dir, "small-processes");
    set_page(cx, small, Page::Stats, StatsCard::Cpu);
    shoot(cx, small_any, dir, "small-stats-cpu");
}

fn open(
    cx: &mut VisualTestAppContext,
    window_size: gpui::Size<gpui::Pixels>,
) -> (WindowHandle<Monitor>, AnyWindowHandle) {
    // The poll task only needs a receiver; snapshots are applied directly by the captures.
    let (tx, rx) = mpsc::sync_channel(1);
    drop(tx);
    let handle = cx
        .open_offscreen_window(window_size, move |window, cx| {
            cx.new(|cx| Monitor::new(rx, Page::Processes, StatsCard::Cpu, window, cx))
        })
        .expect("open offscreen window");
    (handle, handle.into())
}

fn set_page(
    cx: &mut VisualTestAppContext,
    handle: WindowHandle<Monitor>,
    page: Page,
    card: StatsCard,
) {
    handle
        .update(cx, |monitor, _, cx| {
            monitor.page = page;
            monitor.card = card;
            cx.notify();
        })
        .expect("update page");
}

/// Renders the window's current state and writes it as `<dir>/<name>.bmp`.
fn shoot(cx: &mut VisualTestAppContext, any: AnyWindowHandle, dir: &str, name: &str) {
    cx.update_window(any, |_, window, _| window.refresh())
        .expect("refresh");
    cx.advance_clock(Duration::from_millis(50));
    cx.run_until_parked();
    let image = cx.capture_screenshot(any).expect("capture");
    let path = format!("{dir}/{name}.bmp");
    write_bmp(&path, image.width(), image.height(), image.as_raw());
    println!("wrote {path}");
}

/// Writes a top-down 32-bit BMP; `sips -s format png` converts it on macOS.
fn write_bmp(path: &str, width: u32, height: u32, raw: &[u8]) {
    let (w, h) = (width as usize, height as usize);
    let data_len = (w * h * 4) as u32;
    let mut out = Vec::with_capacity(54 + raw.len());
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + data_len).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(-(h as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    for px in raw.as_chunks::<4>().0 {
        out.extend_from_slice(&[px[2], px[1], px[0], 255]);
    }
    std::fs::File::create(path)
        .and_then(|mut f| f.write_all(&out))
        .expect("write bmp");
}
