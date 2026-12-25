//! Root view. Owns the UI state, applies snapshots and lays out the title bar and page.

pub mod chart;
pub mod processes;
pub mod scrollbar;
pub mod stats;
pub mod titlebar;

#[cfg(test)]
mod tests;

use std::sync::mpsc::Receiver;
use std::time::Duration;

use gpui::{
    App, Context, FocusHandle, IntoElement, KeyBinding, Render, ScrollHandle, Styled, Task,
    UniformListScrollHandle, Window, actions, div, prelude::*,
};
use monitor_core::{Snapshot, SortColumn};

use crate::icons::{self, Icons};
use crate::state::{Histories, Page, ProcessList, StatsCard};
use crate::theme;

actions!(activity_monitor, [Quit, CloseWindow]);

/// Binds the window and app shortcuts. Shared by the app and the interaction tests.
pub fn install_keybindings(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
    ]);
}

/// How often the UI checks for a new snapshot. Cheap: it only drains a channel.
const POLL_INTERVAL: Duration = Duration::from_millis(250);

pub struct Monitor {
    pub page: Page,
    pub card: StatsCard,
    pub snapshot: Snapshot,
    pub processes: ProcessList,
    pub icons: Icons,
    pub histories: Histories,
    pub list_scroll: UniformListScrollHandle,
    pub detail_scroll: ScrollHandle,
    /// Distance from the thumb's top to the pointer while the scrollbar thumb is dragged.
    pub scrollbar_grab: Option<f32>,
    focus: FocusHandle,
    _poll: Task<()>,
}

impl Monitor {
    pub fn new(
        samples: Receiver<Snapshot>,
        page: Page,
        card: StatsCard,
        icons: Icons,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);

        // Each tick: apply the newest snapshot, then the icons loaded since the last tick. Icons
        // arrive in one batch, so they cause at most one extra redraw per tick.
        let poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL_INTERVAL).await;
                let mut latest = None;
                while let Ok(snapshot) = samples.try_recv() {
                    latest = Some(snapshot);
                }
                let alive = this
                    .update(cx, |monitor, cx| {
                        if let Some(snapshot) = latest {
                            monitor.apply(snapshot, cx);
                        }
                        if monitor.icons.drain() {
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        });

        let mut processes = ProcessList::new();
        processes.regroup(&[]);
        Self {
            page,
            card,
            snapshot: Snapshot::default(),
            processes,
            icons,
            histories: Histories::new(),
            list_scroll: UniformListScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            scrollbar_grab: None,
            focus,
            _poll: poll,
        }
    }

    /// Applies a snapshot: regroups processes, pushes histories and evicts icons of bundles that
    /// left the snapshot. Evicted images are released from the GPU atlas.
    pub fn apply(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        self.processes.regroup(&snapshot.processes);
        self.histories.push(&snapshot);
        let dropped = {
            let keep = icons::wanted_bundles(self.processes.groups(), &snapshot.processes);
            self.icons.retain(&keep)
        };
        for image in dropped {
            cx.drop_image(image, None);
        }
        self.snapshot = snapshot;
        cx.notify();
    }

    /// Sorts the process list by `column` (click-to-sort rule) and redraws.
    pub fn click_column(&mut self, column: SortColumn, cx: &mut Context<Self>) {
        self.processes
            .click_column(column, &self.snapshot.processes);
        cx.notify();
    }

    /// Expands or collapses a group by its stable key (see `ProcessGroup::key`).
    pub fn toggle_group(&mut self, key: &str, cx: &mut Context<Self>) {
        self.processes.toggle_group(key);
        cx.notify();
    }
}

impl Render for Monitor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.page {
            Page::Processes => processes::render(self, cx).into_any_element(),
            Page::Stats => stats::render(self, cx).into_any_element(),
        };
        let title_bar = titlebar::render(self, window, cx);
        div()
            .id("root")
            .track_focus(&self.focus)
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::color(theme::WINDOW_BG))
            .text_color(theme::color(theme::TEXT))
            .text_sm()
            .child(title_bar)
            .child(div().flex_1().min_h_0().w_full().flex().child(body))
    }
}
