//! Stats page, laid out like the Windows "Performance" tab: cards on the left,
//! a detail pane for the selected resource on the right.

use gpui::{
    ClickEvent, Context, Div, IntoElement, Stateful, Styled, div, prelude::*, px, relative,
};
use monitor_core::{CoreKind, format};

use super::Monitor;
use super::chart::{self, Series, area_chart, sparkline};
use crate::state::StatsCard;
use crate::theme;

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
const DASH: &str = "\u{2014}";
const CARD_SPARK_H: f32 = 44.;
const CHART_H: f32 = 200.;
const CORE_SPARK_H: f32 = 48.;

/// Data for one card in the left column.
struct CardInfo {
    id: &'static str,
    kind: StatsCard,
    title: String,
    value: String,
    values: Vec<f32>,
    y_max: f32,
    accent: u32,
}

pub fn render(monitor: &Monitor, cx: &mut Context<Monitor>) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .child(cards(monitor, cx))
        .child(
            div()
                .id("stats-detail")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_y_scroll()
                .track_scroll(&monitor.detail_scroll)
                .p_4()
                .child(detail(monitor)),
        )
}

fn cards(monitor: &Monitor, cx: &mut Context<Monitor>) -> Div {
    let s = &monitor.snapshot;
    let h = &monitor.histories;
    let memory = &s.memory;

    let cpu = CardInfo {
        id: "card-cpu",
        kind: StatsCard::Cpu,
        title: "CPU".to_owned(),
        value: with_temp(
            format!("{:.0}%", s.cpu.total_percent),
            max_temp(s.cpu.efficiency_temp_c, s.cpu.performance_temp_c),
        ),
        values: h.cpu.iter().collect(),
        y_max: 100.0,
        accent: theme::CPU,
    };
    let mem = CardInfo {
        id: "card-memory",
        kind: StatsCard::Memory,
        title: "Memory".to_owned(),
        value: if memory.total == 0 {
            DASH.to_owned()
        } else {
            format!(
                "{}/{} GB ({:.0}%)",
                gb(memory.used),
                gb(memory.total),
                memory.used as f64 / memory.total as f64 * 100.0
            )
        },
        values: h.memory.iter().collect(),
        y_max: 100.0,
        accent: theme::MEMORY,
    };
    let net_peak = h
        .net_rx
        .max()
        .unwrap_or(0.0)
        .max(h.net_tx.max().unwrap_or(0.0));
    let net = CardInfo {
        id: "card-network",
        kind: StatsCard::Network,
        title: s
            .network
            .display_name
            .as_deref()
            .unwrap_or("Network")
            .to_owned(),
        value: format!(
            "S: {} R: {}",
            format::rate(s.network.tx_bps),
            format::rate(s.network.rx_bps)
        ),
        values: h.net_rx.iter().collect(),
        y_max: chart::nice_ceiling(net_peak),
        accent: theme::NETWORK,
    };
    let gpu = CardInfo {
        id: "card-gpu",
        kind: StatsCard::Gpu,
        title: "GPU".to_owned(),
        value: match &s.gpu {
            Some(g) => with_temp(format!("{:.0}%", g.usage_percent), g.temp_c),
            None => "Not available".to_owned(),
        },
        values: h.gpu.iter().collect(),
        y_max: 100.0,
        accent: theme::GPU,
    };

    let selected = monitor.card;
    div()
        .w(px(248.))
        .flex_none()
        .h_full()
        .flex()
        .flex_col()
        .gap_2()
        .p_2()
        .child(card(cpu, selected, cx))
        .child(card(mem, selected, cx))
        .child(card(net, selected, cx))
        .child(card(gpu, selected, cx))
}

fn card(info: CardInfo, selected: StatsCard, cx: &mut Context<Monitor>) -> Stateful<Div> {
    let is_selected = info.kind == selected;
    let accent = theme::color(info.accent);
    let kind = info.kind;
    let id = info.id;
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .w_full()
        .p_3()
        .flex()
        .flex_col()
        .gap_1()
        .rounded_sm()
        .cursor_pointer()
        .border_1()
        .border_color(if is_selected {
            accent
        } else {
            theme::color(theme::CARD_BG)
        })
        .bg(if is_selected {
            theme::color(theme::CARD_SELECTED_BG)
        } else {
            theme::color(theme::CARD_BG)
        })
        .child(
            div()
                .text_sm()
                .text_color(theme::color(theme::TEXT_DIM))
                .truncate()
                .child(info.title),
        )
        .child(div().text_base().truncate().child(info.value))
        .child(sparkline(info.values, accent, info.y_max, CARD_SPARK_H))
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            this.card = kind;
            cx.notify();
        }))
}

fn detail(monitor: &Monitor) -> Div {
    match monitor.card {
        StatsCard::Cpu => cpu_detail(monitor),
        StatsCard::Memory => memory_detail(monitor),
        StatsCard::Network => network_detail(monitor),
        StatsCard::Gpu => gpu_detail(monitor),
    }
}

fn cpu_detail(m: &Monitor) -> Div {
    let cpu = &m.snapshot.cpu;
    let threads = cpu.thread_count.map_or(DASH.to_owned(), |t| t.to_string());
    page()
        .child(header("CPU", cpu.brand.to_string()))
        .child(chart_block(
            m.histories.cpu.iter().collect(),
            theme::CPU,
            100.0,
        ))
        .child(core_block("Performance cores", CoreKind::Performance, m))
        .child(core_block("Efficiency cores", CoreKind::Efficiency, m))
        .when(
            cpu.cores.iter().any(|c| c.kind == CoreKind::Unknown),
            |page| page.child(core_block("Unknown cores", CoreKind::Unknown, m)),
        )
        .child(stat_grid(vec![
            ("Utilization", format!("{:.0}%", cpu.total_percent)),
            ("Processes", cpu.process_count.to_string()),
            ("Threads", threads),
            ("Up time", format::duration(cpu.uptime_secs)),
            (
                "P-core temperature",
                format::temperature(cpu.performance_temp_c),
            ),
            (
                "E-core temperature",
                format::temperature(cpu.efficiency_temp_c),
            ),
        ]))
}

fn core_block(title: &'static str, kind: CoreKind, m: &Monitor) -> Div {
    let mut grid = div().w_full().flex().flex_wrap();
    let mut any = false;
    for (index, core) in m.snapshot.cpu.cores.iter().enumerate() {
        if core.kind != kind {
            continue;
        }
        any = true;
        let values = m
            .histories
            .cores
            .get(index)
            .map(|h| h.iter().collect())
            .unwrap_or_default();
        grid = grid.child(
            div()
                // Quarter width, but never narrower than a label: narrow panes wrap to two columns
                // instead of clipping "CPU 2  25%".
                .w(relative(0.25))
                .min_w(px(120.))
                .p_1()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme::color(theme::TEXT_DIM))
                        .child(format!("CPU {}  {:.0}%", core.id, core.usage_percent)),
                )
                .child(sparkline(
                    values,
                    theme::color(theme::CPU),
                    100.0,
                    CORE_SPARK_H,
                )),
        );
    }
    if !any {
        grid = grid.child(muted("None reported"));
    }
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(section(title))
        .child(grid)
}

fn memory_detail(m: &Monitor) -> Div {
    let mem = &m.snapshot.memory;
    let free = mem.total.saturating_sub(mem.used + mem.cached);
    let segments = [
        ("App", mem.app, theme::MEMORY),
        ("Wired", mem.wired, 0x6e4aa0),
        ("Compressed", mem.compressed, 0x8f70c0),
        ("Cached", mem.cached, 0x4f7090),
        ("Free", free, 0x3a3a3a),
    ];
    let swap_fraction = if mem.swap_total == 0 {
        0.0
    } else {
        (mem.swap_used as f64 / mem.swap_total as f64).clamp(0.0, 1.0) as f32
    };

    page()
        .child(header("Memory", format!("{} GB", gb(mem.total))))
        .child(chart_block(
            m.histories.memory.iter().collect(),
            theme::MEMORY,
            100.0,
        ))
        .child(composition(&segments, mem.total))
        .child(stat_grid(vec![
            ("In use", format::bytes(mem.used)),
            (
                "Available",
                format::bytes(mem.total.saturating_sub(mem.used)),
            ),
            ("Cached", format::bytes(mem.cached)),
            ("Compressed", format::bytes(mem.compressed)),
        ]))
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_2()
                .child(section("Swap"))
                .child(bar(swap_fraction, theme::MEMORY))
                .child(muted(format!(
                    "{} of {} used",
                    format::bytes(mem.swap_used),
                    format::bytes(mem.swap_total)
                ))),
        )
}

fn network_detail(m: &Monitor) -> Div {
    let net = &m.snapshot.network;
    let h = &m.histories;
    let peak = h
        .net_rx
        .max()
        .unwrap_or(0.0)
        .max(h.net_tx.max().unwrap_or(0.0));
    let y_max = chart::nice_ceiling(peak);

    page()
        .child(header(
            "Network",
            net.display_name.as_deref().unwrap_or("Network").to_owned(),
        ))
        .child(area_chart(
            vec![
                Series {
                    values: h.net_rx.iter().collect(),
                    color: theme::color(theme::NETWORK),
                },
                Series {
                    values: h.net_tx.iter().collect(),
                    color: theme::color(theme::NETWORK_SEND),
                },
            ],
            y_max,
            3,
            CHART_H,
        ))
        .child(
            div()
                .w_full()
                .flex()
                .justify_between()
                .text_xs()
                .text_color(theme::color(theme::TEXT_DIM))
                .child("60 seconds")
                .child(format!("Scale: {}", format::rate(f64::from(y_max)))),
        )
        .child(stat_grid(vec![
            ("Receive", format::rate(net.rx_bps)),
            ("Send", format::rate(net.tx_bps)),
            ("Total received", format::bytes(net.rx_total)),
            ("Total sent", format::bytes(net.tx_total)),
            (
                "Interface",
                net.interface.as_deref().unwrap_or(DASH).to_owned(),
            ),
            ("IPv4", net.ipv4.as_deref().unwrap_or(DASH).to_owned()),
        ]))
}

fn gpu_detail(m: &Monitor) -> Div {
    match &m.snapshot.gpu {
        None => page()
            .child(header("GPU", "Not available".to_owned()))
            .child(muted("GPU statistics are not available on this machine.")),
        Some(g) => page()
            .child(header("GPU", g.name.to_string()))
            .child(chart_block(
                m.histories.gpu.iter().collect(),
                theme::GPU,
                100.0,
            ))
            .child(stat_grid(vec![
                ("Utilization", format!("{:.0}%", g.usage_percent)),
                ("Renderer", format::percent(g.renderer_percent)),
                ("Tiler", format::percent(g.tiler_percent)),
                ("Memory used", optional_bytes(g.memory_used)),
                ("Memory allocated", optional_bytes(g.memory_allocated)),
                (
                    "Cores",
                    g.core_count.map_or(DASH.to_owned(), |c| c.to_string()),
                ),
                ("Temperature", format::temperature(g.temp_c)),
            ])),
    }
}

/// Column of detail blocks with the usual gap.
fn page() -> Div {
    div().w_full().flex().flex_col().gap_4()
}

/// Title on the left, hardware name on the right.
fn header(title: &str, hardware: String) -> Div {
    div()
        .w_full()
        .flex()
        .justify_between()
        .items_baseline()
        .child(div().text_2xl().child(title.to_owned()))
        .child(
            div()
                .text_color(theme::color(theme::TEXT_DIM))
                .truncate()
                .child(hardware),
        )
}

fn section(title: &'static str) -> Div {
    div().font_weight(gpui::FontWeight::SEMIBOLD).child(title)
}

fn muted(text: impl Into<gpui::SharedString>) -> Div {
    div()
        .text_color(theme::color(theme::TEXT_DIM))
        .child(text.into())
}

fn chart_block(values: Vec<f32>, accent: u32, y_max: f32) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_1()
        .child(area_chart(
            vec![Series {
                values,
                color: theme::color(accent),
            }],
            y_max,
            3,
            CHART_H,
        ))
        .child(
            div()
                .text_xs()
                .text_color(theme::color(theme::TEXT_DIM))
                .child("60 seconds"),
        )
}

fn stat_grid(items: Vec<(&'static str, String)>) -> Div {
    let mut grid = div().w_full().flex().flex_wrap().gap_y_3();
    for (label, value) in items {
        grid = grid.child(
            div()
                .w(relative(0.33))
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme::color(theme::TEXT_DIM))
                        .child(label),
                )
                .child(div().text_lg().child(value)),
        );
    }
    grid
}

/// Stacked bar of `total` split into segments, with a legend.
fn composition(segments: &[(&'static str, u64, u32)], total: u64) -> Div {
    let mut bar_row = div()
        .w_full()
        .h(px(18.))
        .flex()
        .overflow_hidden()
        .rounded_sm()
        .bg(theme::color(theme::GRID));
    let mut legend = div().w_full().flex().flex_wrap().gap_x_4().gap_y_1();
    for &(label, value, hex) in segments {
        let fraction = if total == 0 {
            0.0
        } else {
            (value as f64 / total as f64).clamp(0.0, 1.0) as f32
        };
        bar_row = bar_row.child(div().h_full().w(relative(fraction)).bg(theme::color(hex)));
        legend = legend.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_xs()
                .child(div().size(px(9.)).rounded_sm().bg(theme::color(hex)))
                .child(format!("{label} {}", format::bytes(value))),
        );
    }
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(section("Composition"))
        .child(bar_row)
        .child(legend)
}

fn bar(fraction: f32, hex: u32) -> Div {
    div()
        .w_full()
        .h(px(8.))
        .flex()
        .overflow_hidden()
        .rounded_sm()
        .bg(theme::color(theme::GRID))
        .child(div().h_full().w(relative(fraction)).bg(theme::color(hex)))
}

fn with_temp(value: String, temp: Option<f32>) -> String {
    match temp.filter(|t| t.is_finite()) {
        Some(t) => format!("{value} {}", format::temperature(Some(t))),
        None => value,
    }
}

fn max_temp(a: Option<f32>, b: Option<f32>) -> Option<f32> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (x, None) => x,
        (None, y) => y,
    }
}

fn optional_bytes(value: Option<u64>) -> String {
    value.map_or(DASH.to_owned(), format::bytes)
}

/// Bytes as GB with one decimal, e.g. `8.0`.
fn gb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / GIB)
}
