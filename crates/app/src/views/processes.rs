//! Processes page, laid out like the Windows "Processes" tab.

use std::ops::Range;

use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, Hsla, ImageSource, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Stateful, Styled, UniformListScrollState, div,
    img, point, prelude::*, px, uniform_list,
};
use monitor_core::bundle::process_bundle;
use monitor_core::format;
use monitor_core::{GroupKind, ProcessGroup, SortColumn, Usage};

use super::Monitor;
use super::scrollbar;
use crate::icons::{IconState, Icons};
use crate::state::{Row, format_memory_total, process_target};
use crate::theme;

const DASH: &str = "—";
const ROW_HEIGHT: f32 = 28.;
/// Section titles ('Apps (N)', 'Background processes (N)') are larger than the 14 px rows.
const SECTION_TITLE_SIZE: f32 = 18.;
const INDENT: f32 = 36.;
const CPU_W: f32 = 84.;
const MEMORY_W: f32 = 112.;
const GPU_W: f32 = 84.;
const NETWORK_W: f32 = 124.;
/// Row icons are 16 pt; the slot is the same width whether it holds an icon or the placeholder.
const ICON_SIZE: f32 = 16.;
const ICON_GAP: f32 = 6.;

/// Values at which each heat-map tint reaches full strength.
const HEAT_CPU_FULL: f64 = 20.0;
const HEAT_MEMORY_FULL: f64 = 2.0 * 1024.0 * 1024.0 * 1024.0;
const HEAT_GPU_FULL: f64 = 20.0;
const HEAT_NETWORK_FULL: f64 = 5.0 * 1024.0 * 1024.0;

pub fn render(monitor: &Monitor, cx: &mut Context<Monitor>) -> impl IntoElement {
    let count = monitor.processes.rows().len();
    let list = uniform_list(
        "process-rows",
        count,
        cx.processor(|this: &mut Monitor, range: Range<usize>, _window, cx| {
            range
                .map(|ix| row(this, ix, cx))
                .collect::<Vec<AnyElement>>()
        }),
    )
    .track_scroll(&monitor.list_scroll)
    .size_full();

    // The thumb is an overlay on the list's right edge. Dragging is handled on the wrapper so the
    // pointer may leave the thumb while still dragging.
    let list_area = div()
        .debug_selector(|| "process-list".into())
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .child(list)
        .children(scrollbar_thumb(monitor, cx))
        .on_mouse_move(cx.listener(drag_scrollbar))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this: &mut Monitor, _: &MouseUpEvent, _, cx| {
                this.scrollbar_grab = None;
                cx.notify();
            }),
        );

    // A query that matches nothing replaces the list with a message, centred in its area.
    let body = if count == 0 && !monitor.processes.query().is_empty() {
        no_matches(monitor.processes.query()).into_any_element()
    } else {
        list_area.into_any_element()
    };

    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .p_3()
        .child(totals_row(monitor, cx))
        .child(header_row(monitor, cx))
        .child(body)
}

/// Shown in place of the list when the search matches nothing.
fn no_matches(query: &str) -> Div {
    div()
        .debug_selector(|| "no-matches".into())
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(theme::color(theme::TEXT_DIM))
        .child(format!("No processes match \"{query}\""))
}

/// Content height of the process list as laid out last frame, `0` before the first layout.
fn content_height(state: &UniformListScrollState) -> f32 {
    state
        .last_item_size
        .map_or(0., |size| f32::from(size.contents.height))
}

/// Overlay thumb of the list, or nothing when the list fits. Geometry comes from the scroll
/// state of the last layout; the scroll offset is updated by wheel and drag events directly.
fn scrollbar_thumb(monitor: &Monitor, cx: &mut Context<Monitor>) -> Option<Stateful<Div>> {
    let state = monitor.list_scroll.0.borrow();
    let base = &state.base_handle;
    let bounds = base.bounds();
    let viewport = f32::from(bounds.size.height);
    let scrolled = -f32::from(base.offset().y);
    let thumb = scrollbar::thumb_geometry(viewport, viewport, content_height(&state), scrolled)?;
    let thumb_top = bounds.origin.y + px(thumb.top);
    Some(
        div()
            .id("process-scrollbar-thumb")
            .absolute()
            .top(px(thumb.top))
            .right_0()
            .w(px(scrollbar::THUMB_WIDTH))
            .h(px(thumb.len))
            .rounded_sm()
            .bg(theme::color(theme::SCROLLBAR_THUMB))
            .hover(|s| s.bg(theme::color(theme::SCROLLBAR_THUMB_HOVER)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this: &mut Monitor, ev: &MouseDownEvent, _, cx| {
                    this.scrollbar_grab = Some(f32::from(ev.position.y - thumb_top));
                    cx.notify();
                }),
            ),
    )
}

/// Moves the list while the thumb is dragged, keeping the grabbed point under the pointer.
fn drag_scrollbar(
    this: &mut Monitor,
    ev: &MouseMoveEvent,
    _: &mut gpui::Window,
    cx: &mut Context<Monitor>,
) {
    let Some(grab) = this.scrollbar_grab else {
        return;
    };
    if !ev.dragging() {
        this.scrollbar_grab = None;
        return;
    }
    let base = this.list_scroll.0.borrow().base_handle.clone();
    let bounds = base.bounds();
    let viewport = f32::from(bounds.size.height);
    let content = content_height(&this.list_scroll.0.borrow());
    let top = f32::from(ev.position.y - bounds.origin.y) - grab;
    let scrolled = scrollbar::scrolled_for_top(viewport, viewport, content, top);
    base.set_offset(point(px(0.), px(-scrolled)));
    cx.notify();
}

/// Overall usage above each metric column, as Windows shows it.
fn totals_row(monitor: &Monitor, cx: &mut Context<Monitor>) -> Div {
    let snapshot = &monitor.snapshot;
    let memory = &snapshot.memory;
    let memory_text = format_memory_total(monitor.memory_display, memory.used, memory.total)
        .unwrap_or_else(|| DASH.to_owned());
    let gpu = snapshot.gpu.as_ref().map(|g| f64::from(g.usage_percent));
    let network = snapshot.network.rx_bps + snapshot.network.tx_bps;

    div()
        .flex()
        .items_end()
        .h(px(40.))
        .px_2()
        .text_color(theme::color(theme::TEXT_DIM))
        .child(div().flex_1().min_w_0())
        .child(total_cell(
            format!("{:.0}%", snapshot.cpu.total_percent),
            CPU_W,
        ))
        // Clickable: the choice of display is remembered across launches (see settings.rs).
        .child(
            total_cell(memory_text, MEMORY_W)
                .id("memory-display-toggle")
                .debug_selector(|| "memory-display-toggle".into())
                .cursor_pointer()
                .hover(|s| s.bg(theme::color(theme::HOVER_BG)))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.toggle_memory_display(cx);
                })),
        )
        .child(total_cell(
            gpu.map_or(DASH.to_owned(), |g| format!("{g:.0}%")),
            GPU_W,
        ))
        .child(total_cell(format::rate(network), NETWORK_W))
}

fn total_cell(text: String, width: f32) -> Div {
    div()
        .w(px(width))
        .flex_none()
        .flex()
        .justify_end()
        .pr_2()
        .pb_1()
        .text_color(theme::color(theme::TEXT))
        .child(text)
}

fn header_row(monitor: &Monitor, cx: &mut Context<Monitor>) -> Div {
    let sort = monitor.processes.sort;
    div()
        .flex()
        .items_center()
        .h(px(ROW_HEIGHT))
        .px_2()
        .bg(theme::color(theme::PANEL_BG))
        .text_color(theme::color(theme::TEXT_DIM))
        .child(column_label("Name", SortColumn::Name, None, sort, cx).flex_1())
        .child(column_label("CPU", SortColumn::Cpu, Some(CPU_W), sort, cx))
        .child(column_label(
            "Memory",
            SortColumn::Memory,
            Some(MEMORY_W),
            sort,
            cx,
        ))
        .child(column_label("GPU", SortColumn::Gpu, Some(GPU_W), sort, cx))
        .child(column_label(
            "Network",
            SortColumn::Network,
            Some(NETWORK_W),
            sort,
            cx,
        ))
}

fn column_label(
    label: &'static str,
    column: SortColumn,
    width: Option<f32>,
    sort: monitor_core::Sort,
    cx: &mut Context<Monitor>,
) -> Stateful<Div> {
    let arrow = match (sort.column == column, sort.descending) {
        (false, _) => "",
        (true, true) => " ▼",
        (true, false) => " ▲",
    };
    let cell = div()
        .id(label)
        .debug_selector(|| format!("sort-{label}"))
        .h_full()
        .flex()
        .items_center()
        .cursor_pointer()
        .hover(|s| s.text_color(theme::color(theme::TEXT)))
        .child(format!("{label}{arrow}"))
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            this.click_column(column, cx);
        }));
    match width {
        Some(w) => cell.w(px(w)).flex_none().justify_end().pr_2(),
        None => cell,
    }
}

fn row(monitor: &mut Monitor, ix: usize, cx: &mut Context<Monitor>) -> AnyElement {
    match monitor.processes.rows()[ix] {
        Row::SectionHeader { kind, count } => {
            let label = match kind {
                GroupKind::App => "Apps",
                GroupKind::Background => "Background processes",
            };
            // Same 28 pt row as the others, so the list stays uniform. The title is centred in it
            // and the row is taller than the 18 px line box, so descenders are not clipped.
            div()
                .id(ix)
                .h(px(ROW_HEIGHT))
                .w_full()
                .flex()
                .items_center()
                .px_2()
                .text_size(px(SECTION_TITLE_SIZE))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::color(theme::TEXT))
                .child(format!("{label} ({count})"))
                .into_any_element()
        }
        Row::Group {
            group,
            expanded,
            expandable,
        } => {
            let g: &ProcessGroup = &monitor.processes.groups()[group];
            let members = g.members.len();
            // Only the name shrinks in a narrow window; the member count stays visible.
            let count = if members > 1 {
                format!(" ({members})")
            } else {
                String::new()
            };
            let chevron = match (expandable, expanded) {
                (false, _) => "",
                (true, true) => "▾",
                (true, false) => "▸",
            };
            let icon = icon_slot(&mut monitor.icons, g.bundle());
            // Keyed by the group's stable key, like the click. The menu takes every member's pid
            // from the list at the moment it opens.
            let menu_key = g.key.clone();
            let el = data_row(ix, 0., chevron, icon, g.name.to_string(), count, g.usage)
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this: &mut Monitor, ev: &MouseDownEvent, _, cx| {
                        this.open_group_menu(ev.position, &menu_key, cx);
                    }),
                );
            if expandable {
                // Toggle by key: the group index may change before the click arrives.
                let key = g.key.clone();
                el.cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.toggle_group(&key, cx);
                    }))
                    .into_any_element()
            } else {
                el.into_any_element()
            }
        }
        Row::Process { process } => {
            let p = &monitor.snapshot.processes[process];
            let icon = icon_slot(&mut monitor.icons, process_bundle(p));
            let target = process_target(p);
            data_row(
                ix,
                INDENT,
                "",
                icon,
                p.name.to_string(),
                String::new(),
                p.usage,
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this: &mut Monitor, ev: &MouseDownEvent, _, cx| {
                    this.open_context_menu(ev.position, target.clone(), cx);
                }),
            )
            .into_any_element()
        }
    }
}

/// Fixed-width slot for a row icon. It holds the app icon when it is ready, and the neutral
/// placeholder otherwise (no bundle, still loading, or missing), so text never moves.
fn icon_slot(icons: &mut Icons, bundle: Option<&str>) -> Div {
    let slot = div()
        .w(px(ICON_SIZE))
        .h(px(ICON_SIZE))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .mr(px(ICON_GAP));
    let ready = bundle.and_then(|path| {
        icons.request(path);
        match icons.state(path) {
            Some(IconState::Ready(image)) => Some(image.clone()),
            _ => None,
        }
    });
    match ready {
        Some(image) => slot.child(
            img(ImageSource::Render(image))
                .size(px(ICON_SIZE))
                .flex_none(),
        ),
        None => slot.child(placeholder()),
    }
}

/// The neutral icon for processes without a bundle, and while a bundle's icon is not ready.
fn placeholder() -> Div {
    div()
        .size(px(12.))
        .rounded_sm()
        .border_1()
        .border_color(theme::color(theme::TEXT_DIM))
}

/// One table row. `name` may shrink with an ellipsis; `suffix` (the member count) never does.
fn data_row(
    ix: usize,
    indent: f32,
    chevron: &'static str,
    icon: Div,
    name: String,
    suffix: String,
    usage: Usage,
) -> Stateful<Div> {
    div()
        .id(ix)
        .h(px(ROW_HEIGHT))
        .w_full()
        .flex()
        .items_center()
        .px_2()
        .hover(|s| s.bg(theme::color(theme::HOVER_BG)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .pl(px(indent))
                .child(
                    div()
                        .w(px(16.))
                        .flex_none()
                        .text_color(theme::color(theme::TEXT_DIM))
                        .child(chevron),
                )
                .child(icon)
                .child(div().min_w_0().truncate().child(name))
                .child(div().flex_none().child(suffix)),
        )
        .child(metric(
            format::percent(usage.cpu_percent),
            theme::heat(
                theme::HEAT_CPU,
                theme::fraction(usage.cpu_percent.map(f64::from), HEAT_CPU_FULL),
            ),
            CPU_W,
        ))
        .child(metric(
            usage.memory_bytes.map_or(DASH.to_owned(), format::bytes),
            theme::heat(
                theme::HEAT_MEMORY,
                theme::fraction(usage.memory_bytes.map(|b| b as f64), HEAT_MEMORY_FULL),
            ),
            MEMORY_W,
        ))
        .child(metric(
            format::percent(usage.gpu_percent),
            theme::heat(
                theme::HEAT_GPU,
                theme::fraction(usage.gpu_percent.map(f64::from), HEAT_GPU_FULL),
            ),
            GPU_W,
        ))
        .child(metric(
            network_text(usage),
            theme::heat(
                theme::HEAT_NETWORK,
                theme::fraction(network_total(usage), HEAT_NETWORK_FULL),
            ),
            NETWORK_W,
        ))
}

/// A right-aligned value on a heat-map tinted background.
fn metric(text: String, tint: Hsla, width: f32) -> Div {
    div()
        .w(px(width))
        .h_full()
        .flex_none()
        .flex()
        .items_center()
        .justify_end()
        .px_2()
        .bg(tint)
        .child(text)
}

/// Receive plus transmit. `None` only when both directions are unavailable.
fn network_total(usage: Usage) -> Option<f64> {
    match (usage.net_rx_bps, usage.net_tx_bps) {
        (None, None) => None,
        (rx, tx) => Some(rx.unwrap_or(0.0) + tx.unwrap_or(0.0)),
    }
}

fn network_text(usage: Usage) -> String {
    network_total(usage).map_or(DASH.to_owned(), format::rate)
}
