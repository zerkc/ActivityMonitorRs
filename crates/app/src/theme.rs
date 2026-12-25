//! Windows 11 Task Manager dark palette, with one accent per resource.

use gpui::{Hsla, rgb};

pub const WINDOW_BG: u32 = 0x202020;
pub const PANEL_BG: u32 = 0x2b2b2b;
pub const CARD_BG: u32 = 0x2d2d2d;
pub const CARD_SELECTED_BG: u32 = 0x3a3a3a;
pub const HOVER_BG: u32 = 0x333333;
pub const GRID: u32 = 0x454545;
pub const CHART_BG: u32 = 0x252525;
/// Background of the title bar search field.
pub const SEARCH_BG: u32 = 0x2b2b2b;
pub const TEXT: u32 = 0xffffff;
pub const TEXT_DIM: u32 = 0xa6a6a6;
/// Accent of the selected title bar tab.
pub const ACCENT: u32 = 0x4cc2ff;
pub const SCROLLBAR_THUMB: u32 = 0x6e6e6e;
pub const SCROLLBAR_THUMB_HOVER: u32 = 0x9a9a9a;

pub const CPU: u32 = 0x4cc2ff;
pub const MEMORY: u32 = 0xb07cf0;
pub const NETWORK: u32 = 0xe0a040;
pub const NETWORK_SEND: u32 = 0x8c5a1e;
pub const GPU: u32 = 0x2ec4b6;

/// Base colour of the heat-map tint for each metric column.
pub const HEAT_CPU: u32 = 0xf2c94c;
pub const HEAT_MEMORY: u32 = 0xa570e8;
pub const HEAT_GPU: u32 = 0x2ec4b6;
pub const HEAT_NETWORK: u32 = 0xe0a040;

/// Opaque colour from a 24-bit RGB value.
pub fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// Colour with the given alpha, `0.0..=1.0`.
pub fn alpha(hex: u32, a: f32) -> Hsla {
    let mut c = color(hex);
    c.a = a.clamp(0.0, 1.0);
    c
}

/// Heat-map tint: transparent at zero, growing with `fraction` up to a limit
/// of 0.6 alpha. `fraction` is clamped to `0..=1`.
pub fn heat(hex: u32, fraction: f32) -> Hsla {
    alpha(hex, 0.6 * fraction.clamp(0.0, 1.0))
}

/// Fraction of `full` covered by `value`, clamped to `0..=1`. Missing or NaN
/// values give zero so they render untinted.
pub fn fraction(value: Option<f64>, full: f64) -> f32 {
    match value {
        Some(v) if v.is_finite() && full > 0.0 => (v / full).clamp(0.0, 1.0) as f32,
        _ => 0.0,
    }
}
