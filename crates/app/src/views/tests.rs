//! Interaction tests on the real views, driven by GPUI's simulated input. Elements are found
//! through their debug selectors, and clicks are delivered at the element's rendered bounds.

use std::sync::{Arc, Mutex, mpsc};

use gpui::{
    AppContext as _, Entity, Modifiers, MouseButton, Pixels, TestAppContext, VisualContext as _,
    VisualTestContext, px,
};
use monitor_core::{Sampler, SortColumn};
use monitor_macos::signal::Signal;

use super::Monitor;
use super::context_menu::{self, SignalSender};
use crate::demo::DemoSampler;
use crate::icons::Icons;
use crate::state::{MemoryDisplay, MenuTarget, Page, ProcessList, Row, StatsCard};

/// Height of one row of the process list, as laid out in `processes::ROW_HEIGHT`.
const ROW_HEIGHT: f32 = 28.;

/// Opens a Monitor in a test window with one demo snapshot applied and drawn. Signals go nowhere.
fn open(
    cx: &mut TestAppContext,
    page: Page,
    card: StatsCard,
) -> (Entity<Monitor>, &mut VisualTestContext) {
    open_with_sender(cx, page, card, context_menu::noop_sender())
}

/// Like `open`, with `sender` in place of the real `kill`.
fn open_with_sender(
    cx: &mut TestAppContext,
    page: Page,
    card: StatsCard,
    sender: SignalSender,
) -> (Entity<Monitor>, &mut VisualTestContext) {
    cx.update(crate::views::install_keybindings);
    // Keep the sender alive for the whole test; the monitor only drains the channel.
    let (tx, rx) = mpsc::sync_channel(1);
    std::mem::forget(tx);
    let (monitor, cx) = cx.add_window_view(move |window, cx| {
        Monitor::new(rx, page, card, no_icons(), window, cx).with_signal_sender(sender)
    });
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

/// Centre of the row at `index` of the process list (0 is the first section header).
fn row_point(cx: &mut VisualTestContext, index: usize) -> gpui::Point<Pixels> {
    let list = cx
        .debug_bounds("process-list")
        .expect("process list is rendered");
    let y = list.origin.y + px(ROW_HEIGHT * (index as f32 + 0.5));
    let x = list.origin.x + list.size.width / 2.;
    gpui::point(x, y)
}

/// Clicks the row at `index` of the process list.
fn click_row(cx: &mut VisualTestContext, index: usize) {
    let at = row_point(cx, index);
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

/// Right-clicks the row at `index`: mouse down and up with the right button.
fn right_click_row(cx: &mut VisualTestContext, index: usize) {
    let at = row_point(cx, index);
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
}

/// Target of the open context menu, or `None` when no menu is open.
fn menu_target(monitor: &Entity<Monitor>, cx: &mut VisualTestContext) -> Option<MenuTarget> {
    monitor.read_with(cx, |m, _| m.context_menu.as_ref().map(|c| c.target.clone()))
}

/// Pids of the group `key` as the snapshot holds them, in member order.
fn group_pids(monitor: &Entity<Monitor>, cx: &mut VisualTestContext, key: &str) -> Vec<i32> {
    monitor.read_with(cx, |m, _| {
        let group = m
            .processes
            .groups()
            .iter()
            .find(|g| &*g.key == key)
            .expect("group exists");
        group
            .members
            .iter()
            .map(|&i| m.snapshot.processes[i].pid)
            .collect()
    })
}

/// Pid of the process row at `index`, which must be a member row.
fn process_row_pid(monitor: &Entity<Monitor>, cx: &mut VisualTestContext, index: usize) -> i32 {
    monitor.read_with(cx, |m, _| match m.processes.rows()[index] {
        Row::Process { process } => m.snapshot.processes[process].pid,
        ref other => panic!("row {index} is not a member row: {other:?}"),
    })
}

/// Records `(pid, signal)` for each call instead of sending anything.
type Sent = Arc<Mutex<Vec<(i32, Signal)>>>;

fn recorder() -> (SignalSender, Sent) {
    let sent: Sent = Arc::new(Mutex::new(Vec::new()));
    let sink = sent.clone();
    let sender: SignalSender = Arc::new(move |pid, signal| {
        sink.lock().unwrap().push((pid, signal));
        Ok(())
    });
    (sender, sent)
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
fn clicking_the_memory_total_toggles_the_display_mode(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    assert_eq!(
        monitor.read_with(cx, |m, _| m.memory_display),
        MemoryDisplay::Percent,
        "the default is the percent"
    );

    click(cx, "memory-display-toggle");
    assert_eq!(
        monitor.read_with(cx, |m, _| m.memory_display),
        MemoryDisplay::Used
    );

    click(cx, "memory-display-toggle");
    assert_eq!(
        monitor.read_with(cx, |m, _| m.memory_display),
        MemoryDisplay::Percent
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

#[gpui::test]
fn right_clicking_a_group_row_targets_every_member_process(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    let (key, expandable) = monitor.read_with(cx, |m, _| group_row_key(&m.processes, 1));
    assert!(expandable, "the first app group has several members");
    let expected = group_pids(&monitor, cx, &key);

    right_click_row(cx, 1);

    let target = menu_target(&monitor, cx).expect("the menu opens");
    assert_eq!(target.pids, expected);
    assert!(target.pids.len() > 1);
    assert!(
        cx.debug_bounds("context-menu").is_some(),
        "the menu is drawn"
    );
}

#[gpui::test]
fn right_clicking_a_member_row_targets_only_that_process(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    click_row(cx, 1);
    let pid = process_row_pid(&monitor, cx, 2);

    right_click_row(cx, 2);

    assert_eq!(
        menu_target(&monitor, cx).expect("the menu opens").pids,
        vec![pid]
    );
}

#[gpui::test]
fn right_clicking_a_section_header_opens_no_menu(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);

    right_click_row(cx, 0);

    assert!(menu_target(&monitor, cx).is_none());
    assert!(cx.debug_bounds("context-menu").is_none());
}

#[gpui::test]
fn the_menu_opens_at_the_click_position(cx: &mut TestAppContext) {
    let (_monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    let at = row_point(cx, 1);

    right_click_row(cx, 1);

    let panel = cx.debug_bounds("context-menu").expect("the menu is drawn");
    assert!((f32::from(panel.origin.x) - f32::from(at.x)).abs() < 1.);
    assert!((f32::from(panel.origin.y) - f32::from(at.y)).abs() < 1.);
}

#[gpui::test]
fn escape_closes_the_menu(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    right_click_row(cx, 1);
    assert!(menu_target(&monitor, cx).is_some());

    cx.simulate_keystrokes("escape");

    assert!(menu_target(&monitor, cx).is_none());
}

#[gpui::test]
fn escape_closes_the_menu_while_the_search_field_has_focus(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    cx.simulate_keystrokes("cmd-f");
    right_click_row(cx, 1);
    assert!(menu_target(&monitor, cx).is_some());

    cx.simulate_keystrokes("escape");

    assert!(menu_target(&monitor, cx).is_none());
}

#[gpui::test]
fn clicking_outside_the_menu_closes_it(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    right_click_row(cx, 1);
    let list = cx
        .debug_bounds("process-list")
        .expect("process list is rendered");
    // The left edge is far from the menu, which opens at the middle of the row.
    let at = gpui::point(list.origin.x + px(5.), row_point(cx, 1).y);

    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();

    assert!(menu_target(&monitor, cx).is_none());
}

#[gpui::test]
fn end_task_sends_sigterm_to_every_member_and_closes_the_menu(cx: &mut TestAppContext) {
    let (sender, sent) = recorder();
    let (monitor, cx) = open_with_sender(cx, Page::Processes, StatsCard::Cpu, sender);
    let (key, _) = monitor.read_with(cx, |m, _| group_row_key(&m.processes, 1));
    let expected = group_pids(&monitor, cx, &key);
    right_click_row(cx, 1);
    assert!(
        sent.lock().unwrap().is_empty(),
        "opening the menu signals nothing"
    );

    click(cx, "context-menu-end-task");

    let want: Vec<(i32, Signal)> = expected.iter().map(|&p| (p, Signal::Terminate)).collect();
    assert_eq!(*sent.lock().unwrap(), want);
    assert!(menu_target(&monitor, cx).is_none());
}

#[gpui::test]
fn kill_task_sends_sigkill_to_the_single_process(cx: &mut TestAppContext) {
    let (sender, sent) = recorder();
    let (monitor, cx) = open_with_sender(cx, Page::Processes, StatsCard::Cpu, sender);
    click_row(cx, 1);
    let pid = process_row_pid(&monitor, cx, 2);
    right_click_row(cx, 2);

    click(cx, "context-menu-kill-task");

    assert_eq!(*sent.lock().unwrap(), vec![(pid, Signal::Kill)]);
    assert!(menu_target(&monitor, cx).is_none());
}

#[gpui::test]
fn a_failed_signal_is_reported_and_the_other_members_still_get_theirs(cx: &mut TestAppContext) {
    // Like EPERM on another user's process: every call fails, and every pid must still be tried.
    let sent: Sent = Arc::new(Mutex::new(Vec::new()));
    let sink = sent.clone();
    let sender: SignalSender = Arc::new(move |pid, signal| {
        sink.lock().unwrap().push((pid, signal));
        Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
    });
    let (monitor, cx) = open_with_sender(cx, Page::Processes, StatsCard::Cpu, sender);
    let (key, _) = monitor.read_with(cx, |m, _| group_row_key(&m.processes, 1));
    let expected = group_pids(&monitor, cx, &key);
    right_click_row(cx, 1);

    click(cx, "context-menu-kill-task");

    let want: Vec<(i32, Signal)> = expected.iter().map(|&p| (p, Signal::Kill)).collect();
    assert_eq!(*sent.lock().unwrap(), want);
    assert!(menu_target(&monitor, cx).is_none());
}

#[gpui::test]
fn changing_the_page_closes_the_menu(cx: &mut TestAppContext) {
    let (monitor, cx) = open(cx, Page::Processes, StatsCard::Cpu);
    right_click_row(cx, 1);

    monitor.update_in(cx, |m, window, cx| m.show_page(Page::Stats, window, cx));
    cx.run_until_parked();

    assert!(menu_target(&monitor, cx).is_none());
}
