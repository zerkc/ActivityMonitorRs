//! Left navigation: exactly two entries, Processes and Stats.

use gpui::{Context, Div, IntoElement, Stateful, Styled, div, prelude::*, px};

use super::Monitor;
use crate::state::Page;
use crate::theme;

pub fn render(monitor: &Monitor, cx: &mut Context<Monitor>) -> impl IntoElement {
    div()
        .w(px(176.))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .bg(theme::color(theme::SIDEBAR_BG))
        .child(entry(
            "Processes",
            processes_icon(),
            Page::Processes,
            monitor.page,
            cx,
        ))
        .child(entry("Stats", stats_icon(), Page::Stats, monitor.page, cx))
}

fn entry(
    label: &'static str,
    icon: Div,
    page: Page,
    current: Page,
    cx: &mut Context<Monitor>,
) -> Stateful<Div> {
    let selected = page == current;
    let row = div()
        .id(label)
        .debug_selector(|| format!("nav-{label}"))
        .px_3()
        .py_2()
        .rounded_sm()
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_2()
        .text_color(theme::color(theme::TEXT))
        .child(icon)
        .child(label)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.page = page;
            cx.notify();
        }));
    if selected {
        row.bg(theme::color(theme::CARD_SELECTED_BG))
    } else {
        row.hover(|s| s.bg(theme::color(theme::HOVER_BG)))
    }
}

/// Three text lines: the process list.
fn processes_icon() -> Div {
    div()
        .size(px(14.))
        .flex_none()
        .flex()
        .flex_col()
        .justify_between()
        .child(line(14.))
        .child(line(14.))
        .child(line(9.))
}

/// Three bars of rising height: the statistics.
fn stats_icon() -> Div {
    div()
        .size(px(14.))
        .flex_none()
        .flex()
        .items_end()
        .justify_between()
        .child(bar(6.))
        .child(bar(10.))
        .child(bar(14.))
}

fn line(width: f32) -> Div {
    div()
        .w(px(width))
        .h(px(2.))
        .rounded_sm()
        .bg(theme::color(theme::TEXT))
}

fn bar(height: f32) -> Div {
    div()
        .w(px(3.))
        .h(px(height))
        .rounded_sm()
        .bg(theme::color(theme::TEXT))
}
