//! Title bar: the transparent native title bar, with the Processes and Stats tabs in it.
//!
//! The traffic lights are drawn by AppKit at `traffic_light_position`, centred vertically in the
//! 40 pt bar. The tabs start after them. Mouse handling (see `render`) is explicit because the
//! window sets `app_owns_titlebar_drag`: that stops AppKit from delaying clicks in the title bar
//! to tell double clicks apart, and the empty part of the bar then moves the window itself.

use gpui::{
    Context, Div, MouseButton, MouseDownEvent, Pixels, Point, Stateful, Styled, Window, div, point,
    prelude::*, px,
};

use super::Monitor;
use crate::state::Page;
use crate::theme;

/// Height of the bar, and of each tab (the whole height is clickable).
pub const BAR_HEIGHT: f32 = 40.;
/// Height of the selected tab's accent underline.
const UNDERLINE_H: f32 = 2.;

/// Traffic-light origin in the title bar. `y` is measured from the bottom of a container that is
/// `12 + 2 * y` tall, so `y = 14` centres the 12 pt buttons in the 40 pt bar.
pub fn traffic_light_position() -> Point<Pixels> {
    point(px(13.), px(14.))
}

/// Space the tabs start at: after the traffic lights, or a small margin in fullscreen, where the
/// lights are hidden.
pub fn leading_inset(fullscreen: bool) -> f32 {
    if fullscreen { 12. } else { 80. }
}

pub fn render(
    monitor: &Monitor,
    window: &mut Window,
    cx: &mut Context<Monitor>,
) -> impl IntoElement {
    let inset = leading_inset(window.is_fullscreen());
    div()
        .id("titlebar")
        .debug_selector(|| "titlebar".into())
        .h(px(BAR_HEIGHT))
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .pl(px(inset))
        .bg(theme::color(theme::WINDOW_BG))
        // Empty bar: drag the window, or do the system double-click action. Tabs stop the
        // mouse-down before it reaches here.
        .on_mouse_down(MouseButton::Left, |ev: &MouseDownEvent, window, _| {
            if ev.click_count >= 2 {
                window.titlebar_double_click();
            } else {
                window.start_window_move();
            }
        })
        .child(tab(
            "Processes",
            processes_icon(),
            Page::Processes,
            monitor.page,
            cx,
        ))
        .child(tab("Stats", stats_icon(), Page::Stats, monitor.page, cx))
        // Empty space between the tabs and the search field. It is part of the bar, so it drags.
        .child(div().flex_1().min_w_0())
        .when(monitor.page == Page::Processes, |bar| {
            bar.child(div().flex_none().pr_3().child(monitor.search.clone()))
        })
}

fn tab(
    label: &'static str,
    icon: Div,
    page: Page,
    current: Page,
    cx: &mut Context<Monitor>,
) -> Stateful<Div> {
    let selected = page == current;
    div()
        .id(label)
        .debug_selector(|| format!("nav-{label}"))
        .relative()
        .h_full()
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .text_color(theme::color(theme::TEXT))
        .child(icon)
        .child(label)
        // On mouse-down, not click: the page changes as soon as the button goes down.
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.show_page(page, window, cx);
            }),
        )
        .when(selected, |tab| {
            tab.bg(theme::color(theme::CARD_SELECTED_BG)).child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(UNDERLINE_H))
                    .bg(theme::color(theme::ACCENT)),
            )
        })
        .when(!selected, |tab| {
            tab.hover(|s| s.bg(theme::color(theme::HOVER_BG)))
        })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_start_after_the_traffic_lights_unless_fullscreen() {
        // Three 12 pt buttons with 6 pt gaps end near x = 61; the tabs start at 80.
        assert!(leading_inset(false) >= 76., "room for the traffic lights");
        assert!(leading_inset(false) <= 96., "not much more than the lights");
        assert!(leading_inset(true) < 24., "lights are hidden in fullscreen");
    }

    #[test]
    fn lights_are_centred_in_the_bar() {
        // Container height is 12 + 2 * y, and it must equal the bar height.
        let y = f32::from(traffic_light_position().y);
        assert_eq!(12. + 2. * y, BAR_HEIGHT);
    }
}
