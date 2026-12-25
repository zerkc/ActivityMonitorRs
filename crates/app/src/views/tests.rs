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

fn row_count(monitor: &Entity<Monitor>, cx: &mut VisualTestContext) -> usize {
    monitor.read_with(cx, |m, _| m.processes.rows().len())
}

fn search_text(monitor: &Entity<Monitor>, cx: &mut VisualTestContext) -> String {
    monitor.read_with(cx, |m, cx| m.search.read(cx).text().to_owned())
}

/// Names of the process rows currently shown, lower-cased.
fn shown_process_names(monitor: &Entity<Monitor>, cx: &mut VisualTestContext) -> Vec<String> {
    monitor.read_with(cx, |m, _| {
        m.processes
            .rows()
            .iter()
            .filter_map(|row| match row {
                Row::Process { process } => {
                    Some(m.snapshot.processes[*process].name.to_lowercase())
                }
                _ => None,
            })
            .collect()
    })
}

fn brave_key(monitor: &Entity<Monitor>, cx: &mut VisualTestContext) -> std::sync::Arc<str> {
    monitor.read_with(cx, |m, _| {
        m.processes
            .groups()
            .iter()
            .find(|g| &*g.name == "Brave Browser")
            .expect("demo has a Brave group")
            .key
            .clone()
    })
}

#[gpui::test]
fn cmd_f_then_typing_filters_the_rows(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    let all = row_count(&monitor, cx);

    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("slack");

    assert_eq!(search_text(&monitor, cx), "slack");
    let filtered = row_count(&monitor, cx);
    assert!(filtered > 0 && filtered < all, "{filtered} of {all} rows");
}

#[gpui::test]
fn escape_clears_the_text_and_restores_the_rows(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    let all = row_count(&monitor, cx);
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("safari");
    assert!(row_count(&monitor, cx) < all);

    cx.simulate_keystrokes("escape");

    assert_eq!(search_text(&monitor, cx), "");
    assert_eq!(row_count(&monitor, cx), all);
}

#[gpui::test]
fn escape_on_an_empty_field_returns_focus_to_the_root(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("x");
    cx.simulate_keystrokes("escape");
    assert!(!monitor.update_in(cx, |m, window, _| m.focus.is_focused(window)));

    cx.simulate_keystrokes("escape");

    assert!(monitor.update_in(cx, |m, window, _| m.focus.is_focused(window)));
}

#[gpui::test]
fn search_for_a_helper_opens_the_group_with_only_the_matches(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    let brave = brave_key(&monitor, cx);

    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("gpu");

    let names = shown_process_names(&monitor, cx);
    assert!(!names.is_empty(), "the GPU helpers are shown");
    assert!(
        names.iter().all(|n| n.contains("gpu")),
        "only matching members, found {names:?}"
    );
    assert!(
        names.iter().any(|n| n.starts_with("brave")),
        "Brave's GPU helper is one of them"
    );
    assert!(
        !monitor.read_with(cx, |m, _| m.processes.expanded.contains(&brave)),
        "the search does not store an expanded state"
    );
}

#[gpui::test]
fn clearing_the_search_restores_the_previously_expanded_state(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    let brave = brave_key(&monitor, cx);
    monitor.update(cx, |m, cx| m.toggle_group(&brave, cx));
    cx.run_until_parked();
    let expanded_rows = row_count(&monitor, cx);

    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("gpu");
    assert!(row_count(&monitor, cx) < expanded_rows);

    cx.simulate_keystrokes("escape");

    assert!(monitor.read_with(cx, |m, _| m.processes.expanded.contains(&brave)));
    assert_eq!(row_count(&monitor, cx), expanded_rows);
}

#[gpui::test]
fn cmd_w_closes_the_window_while_the_search_is_focused(cx: &mut TestAppContext) {
    let (_monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    let window = cx.window_handle();
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("abc");

    cx.simulate_keystrokes("cmd-w");

    assert!(
        cx.update_window(window, |_, _, _| ()).is_err(),
        "the window must be gone after cmd-w"
    );
}

#[gpui::test]
fn a_query_with_no_match_shows_the_message_and_no_list(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("zzz-nothing");
    cx.run_until_parked();

    assert!(cx.debug_bounds("no-matches").is_some());
    assert!(cx.debug_bounds("process-list").is_none());
    assert_eq!(search_text(&monitor, cx), "zzz-nothing");
}

#[gpui::test]
fn cmd_f_on_the_stats_page_switches_to_processes(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Stats, StatsCard::Cpu);
    assert!(
        cx.debug_bounds("search-input").is_none(),
        "not drawn on Stats"
    );

    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("slack");

    assert_eq!(monitor.read_with(cx, |m, _| m.page), Page::Processes);
    assert_eq!(search_text(&monitor, cx), "slack");
}

#[gpui::test]
fn leaving_the_processes_page_clears_nothing_and_hides_the_field(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("slack");

    click(cx, "nav-Stats");

    assert!(cx.debug_bounds("search-input").is_none());
    assert_eq!(monitor.read_with(cx, |m, _| m.page), Page::Stats);
    assert!(monitor.update_in(cx, |m, window, _| m.focus.is_focused(window)));
    assert_eq!(search_text(&monitor, cx), "slack", "the query is kept");
}

#[gpui::test]
fn the_clear_button_empties_the_field(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    let all = row_count(&monitor, cx);
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("slack");
    cx.run_until_parked();

    click(cx, "search-clear");

    assert_eq!(search_text(&monitor, cx), "");
    assert_eq!(row_count(&monitor, cx), all);
}

#[gpui::test]
fn editing_keeps_multibyte_characters_whole(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("é🙂");

    cx.simulate_keystrokes("backspace");
    assert_eq!(search_text(&monitor, cx), "é");

    cx.simulate_input("ñ");
    cx.simulate_keystrokes("backspace");
    cx.simulate_keystrokes("backspace");
    assert_eq!(
        search_text(&monitor, cx),
        "",
        "each backspace removes one character"
    );
}

#[gpui::test]
fn paste_removes_line_breaks(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("bra\nve\r".into()));
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_keystrokes("cmd-v");

    assert_eq!(search_text(&monitor, cx), "brave");
}
