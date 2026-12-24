//! Activity Monitor: a Windows-Task-Manager-style view of macOS.
//!
//! Dev-only: `ACTIVITY_MONITOR_PAGE` opens directly on a page, e.g. `processes`,
//! `stats`, `stats:cpu`, `stats:memory`, `stats:network`, `stats:gpu`.

mod demo;
mod sampling;
mod state;
mod theme;
mod views;

use gpui::{
    App, Bounds, KeyBinding, Menu, MenuItem, TitlebarOptions, WindowBounds, WindowOptions,
    prelude::*, px, size,
};
use gpui_platform::application;

use state::{Page, StatsCard};
use views::{CloseWindow, Monitor, Quit};

const PAGE_ENV: &str = "ACTIVITY_MONITOR_PAGE";

fn main() {
    application().run(|cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-w", CloseWindow, None),
        ]);
        cx.on_action(|_: &Quit, cx: &mut App| cx.quit());
        cx.set_menus([
            Menu::new("Activity Monitor").items([MenuItem::action("Quit Activity Monitor", Quit)])
        ]);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let (page, card) = std::env::var(PAGE_ENV)
            .ok()
            .and_then(|value| state::parse_page(&value))
            .unwrap_or((Page::Processes, StatsCard::Cpu));

        let samples = sampling::spawn(
            || -> Box<dyn monitor_core::Sampler> { Box::new(demo::DemoSampler::new()) },
            sampling::SAMPLE_INTERVAL,
        );

        let bounds = Bounds::centered(None, size(px(1000.), px(700.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(760.), px(480.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Activity Monitor".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        cx.open_window(options, move |window, cx| {
            cx.new(|cx| Monitor::new(samples, page, card, window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
