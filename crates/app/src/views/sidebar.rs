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
        .child(entry("Processes", Page::Processes, monitor.page, cx))
        .child(entry("Stats", Page::Stats, monitor.page, cx))
}

fn entry(
    label: &'static str,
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
        .text_color(theme::color(theme::TEXT))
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
