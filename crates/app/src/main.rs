//! Activity Monitor: a Windows-Task-Manager-style view of macOS.
//!
//! Dev-only: `ACTIVITY_MONITOR_PAGE` opens directly on a page, e.g. `processes`,
//! `stats`, `stats:cpu`, `stats:memory`, `stats:network`, `stats:gpu`.

#[cfg(test)]
mod demo;
mod filter;
mod icons;
mod sampling;
mod settings;
mod state;
mod theme;
mod views;

use std::sync::Arc;

use gpui::{
    App, Bounds, Menu, MenuItem, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size,
};
use gpui_platform::application;

use state::{Page, StatsCard};
use views::{Monitor, Quit};

const PAGE_ENV: &str = "ACTIVITY_MONITOR_PAGE";
/// The executable, bundle, window and menu name. The process name is cut to 16 characters by the
/// kernel, so `ps -o comm` shows the full path and `ps -o ucomm` shows `ActivityMonitorR`.
const APP_NAME: &str = "ActivityMonitorRs";

fn main() {
    application().run(|cx: &mut App| {
        views::install_keybindings(cx);
        cx.on_action(|_: &Quit, cx: &mut App| cx.quit());
        cx.set_menus([
            Menu::new(APP_NAME).items([MenuItem::action(format!("Quit {APP_NAME}"), Quit)])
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

        // The sampler is built on its own thread, so it never has to be `Send`.
        let samples = sampling::spawn(
            || -> Box<dyn monitor_core::Sampler> { Box::new(monitor_macos::MacSampler::new()) },
            sampling::SAMPLE_INTERVAL,
        );

        // Icons load on their own worker thread through the real macOS loader.
        let icons = icons::Icons::spawn(Arc::new(monitor_macos::load_icon));

        // Read once, before the window opens. A missing or damaged file gives the defaults.
        let settings_path = settings::default_path();
        let saved = settings_path
            .as_deref()
            .map(settings::load)
            .unwrap_or_default();

        let bounds = Bounds::centered(None, size(px(1000.), px(700.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(760.), px(480.))),
            // The title stays set for Mission Control and accessibility; it is not drawn.
            titlebar: Some(TitlebarOptions {
                appears_transparent: true,
                traffic_light_position: Some(views::titlebar::traffic_light_position()),
                title: Some(APP_NAME.into()),
            }),
            // The title bar moves the window and handles double clicks itself (see titlebar.rs).
            app_owns_titlebar_drag: true,
            ..Default::default()
        };
        cx.open_window(options, move |window, cx| {
            cx.new(|cx| {
                Monitor::new(samples, page, card, icons, window, cx)
                    .with_memory_display(saved.memory_display)
                    .with_settings_path(settings_path)
                    // The only place the real `kill` is wired in; tests inject a recorder.
                    .with_signal_sender(Arc::new(monitor_macos::signal::send))
            })
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
