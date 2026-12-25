//! Interaction tests on the real views, driven by GPUI's simulated input. Elements are found
//! through their debug selectors, and clicks are delivered at the element's rendered bounds.

use std::sync::{Arc, mpsc};

use gpui::{
    AppContext as _, Entity, Modifiers, TestAppContext, VisualContext as _, VisualTestContext, px,
};
use monitor_core::{Sampler, SortColumn};

use super::Monitor;
use crate::demo::DemoSampler;
use crate::icons::Icons;
use crate::state::{Page, ProcessList, Row, StatsCard};

/// Height of one row of the process list, as laid out in `processes::ROW_HEIGHT`.
const ROW_HEIGHT: f32 = 28.;

/// Opens a Monitor in a test window with one demo snapshot applied and drawn.
fn open(
    cx: &mut TestAppContext,
    page: Page,
    card: StatsCard,
) -> (Entity<Monitor>, &mut VisualTestContext) {
    cx.update(crate::views::install_keybindings);
    // Keep the sender alive for the whole test; the monitor only drains the channel.
    let (tx, rx) = mpsc::sync_channel(1);
    std::mem::forget(tx);
    let (monitor, cx) =
        cx.add_window_view(move |window, cx| Monitor::new(rx, page, card, no_icons(), window, cx));
    let snapshot = DemoSampler::new().sample();
    monitor.update(cx, |m, cx| m.apply(snapshot, cx));
    cx.run_until_parked();
    (monitor, cx)
}

/// Icons that never load: every bundle shows the placeholder, so no real macOS call is made.
fn no_icons() -> Icons {
    Icons::spawn(Arc::new(|_, _| None))
}

/// Clicks the centre of the element with `selector`, then lets the frame settle.
fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("no rendered element with selector {selector:?}"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

/// Clicks the row at `index` of the process list (0 is the first section header).
fn click_row(cx: &mut VisualTestContext, index: usize) {
    let list = cx
        .debug_bounds("process-list")
        .expect("process list is rendered");
    let y = list.origin.y + px(ROW_HEIGHT * (index as f32 + 0.5));
    let x = list.origin.x + list.size.width / 2.;
    cx.simulate_click(gpui::point(x, y), Modifiers::none());
    cx.run_until_parked();
}

fn group_row_key(list: &ProcessList, index: usize) -> (std::sync::Arc<str>, bool) {
    match list.rows()[index] {
        Row::Group {
            group, expandable, ..
        } => (list.groups()[group].key.clone(), expandable),
        ref other => panic!("row {index} is not a group row: {other:?}"),
    }
}

#[gpui::test]
fn clicking_a_column_header_changes_the_sort(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    let before = monitor.read_with(cx, |m, _| m.processes.sort);
    assert_eq!(before.column, SortColumn::Memory);

    click(cx, "sort-CPU");

    let after = monitor.read_with(cx, |m, _| m.processes.sort);
    assert_eq!(after.column, SortColumn::Cpu);
    assert!(after.descending, "a new numeric column starts descending");

    click(cx, "sort-CPU");
    let flipped = monitor.read_with(cx, |m, _| m.processes.sort);
    assert_eq!(flipped.column, SortColumn::Cpu);
    assert!(
        !flipped.descending,
        "clicking the active column flips the direction"
    );
}

#[gpui::test]
fn clicking_a_group_row_expands_and_collapses_it(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    let (key, expandable) = monitor.read_with(cx, |m, _| group_row_key(&m.processes, 1));
    assert!(expandable, "the first app group has several members");
    let collapsed_rows = monitor.read_with(cx, |m, _| m.processes.rows().len());

    click_row(cx, 1);
    assert!(monitor.read_with(cx, |m, _| m.processes.expanded.contains(&key)));
    let expanded_rows = monitor.read_with(cx, |m, _| m.processes.rows().len());
    assert!(
        expanded_rows > collapsed_rows,
        "members appear under the group"
    );

    click_row(cx, 1);
    assert!(!monitor.read_with(cx, |m, _| m.processes.expanded.contains(&key)));
    assert_eq!(
        monitor.read_with(cx, |m, _| m.processes.rows().len()),
        collapsed_rows
    );
}

#[gpui::test]
fn clicking_stats_then_a_card_changes_the_page(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);

    click(cx, "nav-Stats");
    assert_eq!(monitor.read_with(cx, |m, _| m.page), Page::Stats);

    click(cx, "card-memory");
    assert_eq!(monitor.read_with(cx, |m, _| m.page), Page::Stats);
    assert_eq!(monitor.read_with(cx, |m, _| m.card), StatsCard::Memory);
}

#[gpui::test]
fn clicking_both_title_bar_tabs_back_and_forth_switches_pages(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    assert_eq!(monitor.read_with(cx, |m, _| m.page), Page::Processes);

    for _ in 0..2 {
        click(cx, "nav-Stats");
        assert_eq!(monitor.read_with(cx, |m, _| m.page), Page::Stats);
        assert!(
            cx.debug_bounds("card-cpu").is_some(),
            "the Stats page is rendered"
        );

        click(cx, "nav-Processes");
        assert_eq!(monitor.read_with(cx, |m, _| m.page), Page::Processes);
        assert!(
            cx.debug_bounds("process-list").is_some(),
            "the Processes page is rendered"
        );
    }
}

#[gpui::test]
fn no_sidebar_offset_remains_on_the_processes_page(cx: &mut TestAppContext) {
    let (_monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    let list = cx
        .debug_bounds("process-list")
        .expect("process list is rendered");
    // The page padding is 12 pt. A left sidebar would push the list to about x = 188.
    assert!(
        f32::from(list.origin.x) < 16.,
        "the list starts at the window's left edge, found x = {:?}",
        list.origin.x
    );
}

#[gpui::test]
fn cmd_w_closes_the_window(cx: &mut TestAppContext) {
    let (_monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    let window = cx.window_handle();
    assert!(cx.update_window(window, |_, _, _| ()).is_ok());

    cx.simulate_keystrokes("cmd-w");

    assert!(
        cx.update_window(window, |_, _, _| ()).is_err(),
        "the window must be gone after cmd-w"
    );
}
