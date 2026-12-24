//! Offscreen captures of each page, for visual review without screen-recording
//! permission. Renders the same views through GPUI's visual-test context, so it
//! is not a screenshot of the release binary's window.
//!
//! Run: `cargo run -p activity-monitor --example capture_pages`
//! Output: `$ACTIVITY_MONITOR_SHOTS` or `/tmp/amr-shots/*.bmp`; convert with `sips`.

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

use gpui::{AppContext as _, VisualTestAppContext, px, size};
use monitor_core::Sampler;
use state::{Page, StatsCard};

const PAGES: [(&str, Page, StatsCard); 5] = [
    ("processes", Page::Processes, StatsCard::Cpu),
    ("stats-cpu", Page::Stats, StatsCard::Cpu),
    ("stats-memory", Page::Stats, StatsCard::Memory),
    ("stats-network", Page::Stats, StatsCard::Network),
    ("stats-gpu", Page::Stats, StatsCard::Gpu),
];

fn main() {
    let dir = std::env::var("ACTIVITY_MONITOR_SHOTS").unwrap_or_else(|_| "/tmp/amr-shots".into());
    std::fs::create_dir_all(&dir).expect("create output dir");
    let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));

    // A full minute of demo ticks so every chart is populated.
    let mut demo = demo::DemoSampler::new();
    let snapshots: Vec<_> = (0..state::HISTORY_LEN).map(|_| demo.sample()).collect();
    // The poll task only needs a receiver; snapshots are applied directly below.
    let (tx, rx) = mpsc::sync_channel(1);
    drop(tx);

    let handle = cx
        .open_offscreen_window(size(px(1000.), px(700.)), move |window, cx| {
            cx.new(|cx| views::Monitor::new(rx, Page::Processes, StatsCard::Cpu, window, cx))
        })
        .expect("open offscreen window");
    let any = handle.into();

    handle
        .update(&mut cx, |monitor, _, cx| {
            for snapshot in snapshots {
                monitor.apply(snapshot, cx);
            }
            if let Some(i) = monitor
                .processes
                .groups()
                .iter()
                .position(|g| &*g.key == "app:/Applications/Brave Browser.app")
            {
                monitor.toggle_group(i, cx);
            }
        })
        .expect("update monitor");

    for (name, page, card) in PAGES {
        handle
            .update(&mut cx, |monitor, _, cx| {
                monitor.page = page;
                monitor.card = card;
                cx.notify();
            })
            .expect("update page");
        cx.update_window(any, |_, window, _| window.refresh())
            .expect("refresh");
        cx.advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        let image = cx.capture_screenshot(any).expect("capture");
        let path = format!("{dir}/{name}.bmp");
        write_bmp(&path, image.width(), image.height(), image.as_raw());
        println!("wrote {path}");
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
