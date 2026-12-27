//! Offscreen captures of each page, for visual review without screen-recording
//! permission. Renders the same views through GPUI's visual-test context, so it
//! is not a screenshot of the release binary's window.
//!
//! Run: `cargo run -p activity-monitor --example capture_pages`
//!      `cargo run -p activity-monitor --example capture_pages -- --live`
//!
//! Default: the demo sampler, `demo-*.bmp` at 1000x700.
//! `--live`: the real `MacSampler`, 8 samples one second apart, then `live-*.bmp` at 1000x700
//! (Processes, the largest App group expanded, Stats CPU) and `small-*.bmp` at 760x480, then the
//! search captures `t7-processes`, `t7-search` (query "helper"), `t7-search-empty` and
//! `t7-small-search` (760x480).
//! Output goes to `$ACTIVITY_MONITOR_SHOTS`, or `target/capture` relative to the working directory.
//! Convert the BMP files to PNG with `sips -s format png`, which ships with macOS.

#![allow(dead_code)]

#[path = "../src/demo.rs"]
mod demo;
#[path = "../src/filter.rs"]
mod filter;
#[path = "../src/icons.rs"]
mod icons;
#[path = "../src/settings.rs"]
mod settings;
#[path = "../src/state.rs"]
mod state;
#[path = "../src/theme.rs"]
mod theme;
#[path = "../src/views/mod.rs"]
mod views;

use std::io::Write;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use gpui::{AnyWindowHandle, AppContext as _, VisualTestAppContext, WindowHandle, px, size};
use icons::{Icons, Loader};
use monitor_core::{GroupKind, Sampler, Snapshot};
use monitor_macos::{IconBitmap, MacSampler};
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
    let (handle, any) = open(cx, size(px(1000.), px(700.)), fake_loader());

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
    let (handle, any) = open(
        cx,
        size(px(1000.), px(700.)),
        Arc::new(monitor_macos::load_icon),
    );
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

    let (small, small_any) = open(
        cx,
        size(px(760.), px(480.)),
        Arc::new(monitor_macos::load_icon),
    );
    // Every sample, so the sparklines have the same history as the large window.
    for snapshot in samples.iter().cloned() {
        small
            .update(cx, |monitor, _, cx| monitor.apply(snapshot, cx))
            .expect("apply sample");
    }
    set_page(cx, small, Page::Processes, StatsCard::Cpu);
    shoot(cx, small_any, dir, "small-processes");
    set_page(cx, small, Page::Stats, StatsCard::Cpu);
    shoot(cx, small_any, dir, "small-stats-cpu");

    search_captures(cx, dir, &samples);
}

/// Search captures (`t7-*`) from the same real samples: no query, a query that opens a group with
/// only its matching members, a query with no match, and the matching query at 760x480.
/// The text is set through `SearchInput::set_text`, which emits the same event as typing.
fn search_captures(cx: &mut VisualTestAppContext, dir: &str, samples: &[Snapshot]) {
    let (handle, any) = open(
        cx,
        size(px(1000.), px(700.)),
        Arc::new(monitor_macos::load_icon),
    );
    for snapshot in samples {
        handle
            .update(cx, |monitor, _, cx| monitor.apply(snapshot.clone(), cx))
            .expect("apply sample");
    }
    shoot(cx, any, dir, "t7-processes");

    set_search(cx, handle, "helper");
    shoot(cx, any, dir, "t7-search");

    set_search(cx, handle, "zzz-no-match");
    shoot(cx, any, dir, "t7-search-empty");

    let (small, small_any) = open(
        cx,
        size(px(760.), px(480.)),
        Arc::new(monitor_macos::load_icon),
    );
    for snapshot in samples {
        small
            .update(cx, |monitor, _, cx| monitor.apply(snapshot.clone(), cx))
            .expect("apply sample");
    }
    set_search(cx, small, "helper");
    shoot(cx, small_any, dir, "t7-small-search");
}

fn set_search(cx: &mut VisualTestAppContext, handle: WindowHandle<Monitor>, text: &str) {
    handle
        .update(cx, |monitor, _, cx| {
            let search = monitor.search.clone();
            search.update(cx, |search, cx| search.set_text(text, cx));
        })
        .expect("set search text");
}

/// Stand-in for the macOS loader in the demo captures: one solid colour per bundle path.
fn fake_loader() -> Loader {
    Arc::new(|path: &str, size_px: u32| {
        let hash = path
            .bytes()
            .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
        let pixel = [
            hash as u8 | 0x40,
            (hash >> 8) as u8 | 0x40,
            (hash >> 16) as u8 | 0x40,
            255,
        ];
        Some(IconBitmap {
            width: size_px,
            height: size_px,
            bgra: pixel.repeat((size_px * size_px) as usize),
        })
    })
}

fn open(
    cx: &mut VisualTestAppContext,
    window_size: gpui::Size<gpui::Pixels>,
    loader: Loader,
) -> (WindowHandle<Monitor>, AnyWindowHandle) {
    // The poll task only needs a receiver; snapshots are applied directly by the captures.
    let (tx, rx) = mpsc::sync_channel(1);
    drop(tx);
    let handle = cx
        .open_offscreen_window(window_size, move |window, cx| {
            let icons = Icons::spawn(loader);
            cx.new(|cx| Monitor::new(rx, Page::Processes, StatsCard::Cpu, icons, window, cx))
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
    draw(cx, any);
    settle_icons(cx, any);
    draw(cx, any);
    let image = cx.capture_screenshot(any).expect("capture");
    let path = format!("{dir}/{name}.bmp");
    write_bmp(&path, image.width(), image.height(), image.as_raw());
    println!("wrote {path}");
}

fn draw(cx: &mut VisualTestAppContext, any: AnyWindowHandle) {
    cx.update_window(any, |_, window, _| window.refresh())
        .expect("refresh");
    cx.advance_clock(Duration::from_millis(50));
    cx.run_until_parked();
}

/// Offscreen windows have no poll task, so applies the icon worker's results here: until every
/// requested icon has loaded (or 15 s have passed), redrawing whenever one arrives.
fn settle_icons(cx: &mut VisualTestAppContext, any: AnyWindowHandle) {
    let Some(handle) = any.downcast::<Monitor>() else {
        return;
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        std::thread::sleep(Duration::from_millis(20));
        let (changed, pending) = handle
            .update(cx, |monitor, _, cx| {
                let changed = monitor.icons.drain();
                if changed {
                    cx.notify();
                }
                (changed, monitor.icons.pending())
            })
            .expect("drain icons");
        if changed {
            draw(cx, any);
        }
        if pending == 0 || std::time::Instant::now() > deadline {
            break;
        }
    }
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
