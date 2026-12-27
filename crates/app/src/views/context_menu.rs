//! Right-click menu for process rows: "End task" (SIGTERM) and "Kill task" (SIGKILL).
//!
//! The menu is drawn over the whole window. A transparent backdrop behind the panel closes it on
//! any click outside, and the panel sits above the backdrop so its items still receive clicks.

use std::io;
use std::sync::Arc;

use gpui::{
    AnyElement, ClickEvent, Context, Div, MouseButton, MouseDownEvent, Pixels, Point, Size,
    Stateful, Styled, div, prelude::*, px,
};
use monitor_macos::signal::Signal;

use super::Monitor;
use crate::state::MenuTarget;
use crate::theme;

/// Sends one signal to one pid. The real one is `monitor_macos::signal::send`. Tests inject a
/// recorder, so they never signal a real process.
pub type SignalSender = Arc<dyn Fn(i32, Signal) -> io::Result<()> + Send + Sync>;

/// Sender used when none is injected. It does nothing, so a `Monitor` never signals by default.
pub fn noop_sender() -> SignalSender {
    Arc::new(|_, _| Ok(()))
}

/// An open menu: where it was opened, and what it acts on.
#[derive(Clone, Debug)]
pub struct ContextMenu {
    /// Window coordinates of the right-click.
    pub position: Point<Pixels>,
    pub target: MenuTarget,
}

/// Panel width in points. Its height is estimated for keeping the panel inside the window.
const MENU_WIDTH: f32 = 200.;
const MENU_HEIGHT: f32 = 92.;
const ITEM_HEIGHT: f32 = 28.;

/// The backdrop and the panel, in paint order. The panel is last, so it is drawn and hit first.
pub fn render(
    menu: &ContextMenu,
    viewport: Size<Pixels>,
    cx: &mut Context<Monitor>,
) -> Vec<AnyElement> {
    // Opened near an edge, the panel moves back so it stays inside the window.
    let left = inside(menu.position.x, viewport.width, MENU_WIDTH);
    let top = inside(menu.position.y, viewport.height, MENU_HEIGHT);

    let backdrop = div()
        .id("context-menu-backdrop")
        .debug_selector(|| "context-menu-backdrop".into())
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this: &mut Monitor, _: &MouseDownEvent, _, cx| {
                this.close_context_menu(cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this: &mut Monitor, _: &MouseDownEvent, _, cx| {
                this.close_context_menu(cx);
            }),
        );

    let panel = div()
        .id("context-menu")
        .debug_selector(|| "context-menu".into())
        .absolute()
        .left(left)
        .top(top)
        .w(px(MENU_WIDTH))
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(theme::color(theme::GRID))
        .bg(theme::color(theme::PANEL_BG))
        .shadow_md()
        // Without this, the backdrop behind the panel also gets the mouse-down and closes the
        // menu before the item's click is delivered.
        .occlude()
        .child(
            div()
                .h(px(ITEM_HEIGHT))
                .px_2()
                .flex()
                .items_center()
                .truncate()
                .text_color(theme::color(theme::TEXT_DIM))
                .child(menu.target.title()),
        )
        .child(item(
            "End task",
            "context-menu-end-task",
            Signal::Terminate,
            cx,
        ))
        .child(item(
            "Kill task",
            "context-menu-kill-task",
            Signal::Kill,
            cx,
        ));

    vec![backdrop.into_any_element(), panel.into_any_element()]
}

/// `at` moved back so that a box of `size` starting there fits in `window`.
fn inside(at: Pixels, window: Pixels, size: f32) -> Pixels {
    let max = (f32::from(window) - size).max(0.);
    px(f32::from(at).min(max))
}

/// One menu entry. It acts on click (mouse up), and the menu closes as the signal is sent.
fn item(
    label: &'static str,
    selector: &'static str,
    signal: Signal,
    cx: &mut Context<Monitor>,
) -> Stateful<Div> {
    div()
        .id(selector)
        .debug_selector(move || selector.into())
        .h(px(ITEM_HEIGHT))
        .px_2()
        .flex()
        .items_center()
        .cursor_pointer()
        .text_color(theme::color(theme::TEXT))
        .hover(|s| s.bg(theme::color(theme::HOVER_BG)))
        .child(label)
        .on_click(
            cx.listener(move |this: &mut Monitor, _: &ClickEvent, _, cx| {
                this.send_signal_to_menu(signal, cx);
            }),
        )
}
