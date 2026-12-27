//! UI state that does not depend on GPUI: navigation, sorting, expanded groups,
//! the flattened row list and sparkline histories.

use std::collections::HashSet;
use std::sync::Arc;

use monitor_core::{
    GroupKind, History, ProcessGroup, ProcessSample, Snapshot, Sort, SortColumn, group_processes,
    sort_groups, sort_members,
};

use crate::filter::{Filter, Shown};

/// Samples kept per chart: one minute at one sample per second.
pub const HISTORY_LEN: usize = 60;

/// Top-level section, selected by a title bar tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Processes,
    Stats,
}

/// Selected card on the Stats page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatsCard {
    Cpu,
    Memory,
    Network,
    Gpu,
}

/// What the Memory total in the Processes totals row shows. Saved in the settings file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemoryDisplay {
    /// Share of total memory in use, e.g. `45%`.
    #[default]
    Percent,
    /// Used and total memory in GB, e.g. `7.2/16.0 GB`.
    Used,
}

impl MemoryDisplay {
    pub fn toggle(self) -> Self {
        match self {
            Self::Percent => Self::Used,
            Self::Used => Self::Percent,
        }
    }

    /// Parses the name written to the settings file. Any other value is `None`.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "percent" => Some(Self::Percent),
            "used" => Some(Self::Used),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Percent => "percent",
            Self::Used => "used",
        }
    }
}

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// The Memory total as text. `None` when the total is unknown (zero), which the caller shows as a
/// dash. Used/total uses the same one-decimal GB as the Stats page.
pub fn format_memory_total(mode: MemoryDisplay, used: u64, total: u64) -> Option<String> {
    if total == 0 {
        return None;
    }
    Some(match mode {
        MemoryDisplay::Percent => format!("{:.0}%", used as f64 / total as f64 * 100.0),
        MemoryDisplay::Used => format!("{:.1}/{:.1} GB", used as f64 / GIB, total as f64 / GIB),
    })
}

/// One visible row of the Processes list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// "Apps (N)" or "Background processes (N)".
    SectionHeader { kind: GroupKind, count: usize },
    /// A group row. `group` indexes `ProcessList::groups`.
    Group {
        group: usize,
        expanded: bool,
        /// False for single-process groups, which have no chevron.
        expandable: bool,
    },
    /// A member of an expanded group. `process` indexes `Snapshot::processes`.
    Process { process: usize },
}

/// Parses the dev-only `ACTIVITY_MONITOR_PAGE` override, e.g. `stats:gpu`.
pub fn parse_page(value: &str) -> Option<(Page, StatsCard)> {
    let (page, card) = match value.split_once(':') {
        Some((page, card)) => (page, Some(card)),
        None => (value, None),
    };
    let page = match page.trim() {
        "processes" => Page::Processes,
        "stats" => Page::Stats,
        _ => return None,
    };
    let card = match card.map(str::trim) {
        None | Some("cpu") => StatsCard::Cpu,
        Some("memory") => StatsCard::Memory,
        Some("network") => StatsCard::Network,
        Some("gpu") => StatsCard::Gpu,
        Some(_) => return None,
    };
    Some((page, card))
}

/// Number of shown groups in the Apps and Background sections, in that order.
pub fn section_counts(groups: &[ProcessGroup], shown: &[Shown]) -> (usize, usize) {
    shown
        .iter()
        .fold((0, 0), |(apps, background), s| match groups[s.group].kind {
            GroupKind::App => (apps + 1, background),
            GroupKind::Background => (apps, background + 1),
        })
}

/// Sort after clicking `column`: a new column starts descending (ascending for
/// Name); clicking the active column again flips the direction.
pub fn toggle_sort(current: Sort, column: SortColumn) -> Sort {
    if current.column == column {
        Sort {
            column,
            descending: !current.descending,
        }
    } else {
        Sort {
            column,
            descending: column != SortColumn::Name,
        }
    }
}

/// Flattens the shown groups into visible rows: an Apps section, then a Background section.
/// `groups` must already be in display order, and `shown` follows it (see `Filter::shown`).
/// Empty sections get no header. Members appear only when the group is expanded and has more
/// than one member. A group forced open by the search shows the members the search kept.
pub fn flatten(groups: &[ProcessGroup], shown: &[Shown], expanded: &HashSet<Arc<str>>) -> Vec<Row> {
    let mut rows = Vec::with_capacity(shown.len());
    let (apps, background) = section_counts(groups, shown);
    for (kind, count) in [(GroupKind::App, apps), (GroupKind::Background, background)] {
        if count == 0 {
            continue;
        }
        rows.push(Row::SectionHeader { kind, count });
        for s in shown.iter().filter(|s| groups[s.group].kind == kind) {
            let group = &groups[s.group];
            let expandable = group.members.len() > 1;
            let is_expanded = expandable && (s.forced_open || expanded.contains(&group.key));
            rows.push(Row::Group {
                group: s.group,
                expanded: is_expanded,
                expandable,
            });
            if is_expanded {
                match &s.members {
                    Some(members) => {
                        rows.extend(members.iter().map(|&process| Row::Process { process }))
                    }
                    None => rows.extend(
                        group
                            .members
                            .iter()
                            .map(|&process| Row::Process { process }),
                    ),
                }
            }
        }
    }
    rows
}

/// Drops expanded keys whose group no longer exists, so a group that comes back
/// later starts collapsed.
pub fn evict_stale(expanded: &mut HashSet<Arc<str>>, groups: &[ProcessGroup]) {
    expanded.retain(|key| groups.iter().any(|g| g.key == *key));
}

/// The Processes list model. Regrouped and re-filtered once per snapshot, sort or query change.
#[derive(Debug)]
pub struct ProcessList {
    pub sort: Sort,
    /// The user's expanded groups. The search never changes this set.
    pub expanded: HashSet<Arc<str>>,
    filter: Filter,
    /// Every group, in display order, whether or not the query shows it.
    groups: Vec<ProcessGroup>,
    /// The groups the query shows, in `groups` order.
    shown: Vec<Shown>,
    rows: Vec<Row>,
}

impl Default for ProcessList {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessList {
    /// Empty list sorted by Memory, descending, like Windows.
    pub fn new() -> Self {
        Self {
            sort: Sort {
                column: SortColumn::Memory,
                descending: true,
            },
            expanded: HashSet::new(),
            filter: Filter::default(),
            groups: Vec::new(),
            shown: Vec::new(),
            rows: Vec::new(),
        }
    }

    /// Groups, sorts and flattens a new snapshot's processes.
    pub fn regroup(&mut self, processes: &[ProcessSample]) {
        self.groups = group_processes(processes);
        for group in &mut self.groups {
            sort_members(&mut group.members, processes, self.sort);
        }
        sort_groups(&mut self.groups, self.sort);
        evict_stale(&mut self.expanded, &self.groups);
        self.reshow(processes);
    }

    /// Sets the search query and filters the groups again. Groups hidden by the query keep their
    /// expanded state. The query is trimmed, and an empty query shows everything.
    pub fn set_query(&mut self, query: &str, processes: &[ProcessSample]) {
        self.filter = Filter::new(query);
        self.reshow(processes);
    }

    /// The trimmed query as typed. Empty when nothing is filtered.
    pub fn query(&self) -> &str {
        self.filter.text()
    }

    /// Applies the query to the groups, then rebuilds the rows.
    fn reshow(&mut self, processes: &[ProcessSample]) {
        self.shown = self.filter.shown(&self.groups, processes);
        self.rebuild_rows();
    }

    /// Applies the click-to-sort rule and regroups with the new order.
    pub fn click_column(&mut self, column: SortColumn, processes: &[ProcessSample]) {
        self.sort = toggle_sort(self.sort, column);
        self.regroup(processes);
    }

    /// Expands or collapses the group with this stable key. Keys survive regrouping, while
    /// indices into `groups()` do not, so a click always hits the group the user saw.
    /// Unknown keys and single-process groups are left alone.
    /// While the search forces a group open, the click does nothing: the stored state stays as the
    /// user left it, and it applies again once the query is cleared.
    pub fn toggle_group(&mut self, key: &str) {
        let Some(index) = self.groups.iter().position(|g| &*g.key == key) else {
            return;
        };
        if self.groups[index].members.len() < 2 {
            return;
        }
        if self.shown.iter().any(|s| s.group == index && s.forced_open) {
            return;
        }
        let key = self.groups[index].key.clone();
        if !self.expanded.remove(&key) {
            self.expanded.insert(key);
        }
        self.rebuild_rows();
    }

    pub fn groups(&self) -> &[ProcessGroup] {
        &self.groups
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    fn rebuild_rows(&mut self) {
        self.rows = flatten(&self.groups, &self.shown, &self.expanded);
    }
}

/// What a right-click on a process row acts on. The pids are copied when the menu opens, so the
/// menu keeps its target after the list refreshes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuTarget {
    pub name: String,
    pub pids: Vec<i32>,
}

impl MenuTarget {
    /// The menu's header line. A group says how many processes it covers, e.g. `Safari (12 processes)`.
    pub fn title(&self) -> String {
        if self.pids.len() > 1 {
            format!("{} ({} processes)", self.name, self.pids.len())
        } else {
            self.name.clone()
        }
    }
}

/// Target of a right-click on a single process row.
pub fn process_target(process: &ProcessSample) -> MenuTarget {
    MenuTarget {
        name: process.name.to_string(),
        pids: vec![process.pid],
    }
}

/// Target of a right-click on a group row: every member process, looked up by the stable group
/// key in the current list. `None` when no group has that key.
pub fn group_target(
    groups: &[ProcessGroup],
    processes: &[ProcessSample],
    key: &str,
) -> Option<MenuTarget> {
    let group = groups.iter().find(|g| &*g.key == key)?;
    Some(MenuTarget {
        name: group.name.to_string(),
        pids: group
            .members
            .iter()
            .filter_map(|&i| processes.get(i))
            .map(|p| p.pid)
            .collect(),
    })
}

/// Fixed-length sparkline and chart histories, fed once per snapshot.
/// Missing values are stored as `NaN` so the time axis stays aligned.
#[derive(Debug)]
pub struct Histories {
    pub cpu: History,
    pub memory: History,
    pub net_rx: History,
    pub net_tx: History,
    pub gpu: History,
    /// One history per logical core, in `CpuStats::cores` order.
    pub cores: Vec<History>,
}

impl Default for Histories {
    fn default() -> Self {
        Self::new()
    }
}

impl Histories {
    pub fn new() -> Self {
        Self {
            cpu: History::new(HISTORY_LEN),
            memory: History::new(HISTORY_LEN),
            net_rx: History::new(HISTORY_LEN),
            net_tx: History::new(HISTORY_LEN),
            gpu: History::new(HISTORY_LEN),
            cores: Vec::new(),
        }
    }

    pub fn push(&mut self, snapshot: &Snapshot) {
        self.cpu.push(snapshot.cpu.total_percent);
        let memory = &snapshot.memory;
        let memory_percent = if memory.total == 0 {
            f32::NAN
        } else {
            memory.used as f32 / memory.total as f32 * 100.0
        };
        self.memory.push(memory_percent);
        self.net_rx.push(snapshot.network.rx_bps as f32);
        self.net_tx.push(snapshot.network.tx_bps as f32);
        self.gpu
            .push(snapshot.gpu.as_ref().map_or(f32::NAN, |g| g.usage_percent));

        if self.cores.len() != snapshot.cpu.cores.len() {
            self.cores = snapshot
                .cpu
                .cores
                .iter()
                .map(|_| History::new(HISTORY_LEN))
                .collect();
        }
        for (history, core) in self.cores.iter_mut().zip(&snapshot.cpu.cores) {
            history.push(core.usage_percent);
        }
    }
}

#[cfg(test)]
mod menu_target_tests {
    use super::*;
    use monitor_core::Usage;

    fn process(pid: i32, name: &str) -> ProcessSample {
        ProcessSample {
            pid,
            parent_pid: 1,
            responsible_pid: None,
            name: Arc::from(name),
            exe: None,
            is_app: false,
            usage: Usage::default(),
        }
    }

    #[test]
    fn a_single_process_is_titled_by_its_name() {
        let target = process_target(&process(42, "Notes"));
        assert_eq!(
            target,
            MenuTarget {
                name: "Notes".into(),
                pids: vec![42]
            }
        );
        assert_eq!(target.title(), "Notes");
    }

    #[test]
    fn a_group_title_counts_its_members() {
        let target = MenuTarget {
            name: "Safari".into(),
            pids: vec![1, 2, 3],
        };
        assert_eq!(target.title(), "Safari (3 processes)");
    }

    #[test]
    fn a_group_targets_the_pids_of_its_members_not_its_row_index() {
        let processes = vec![process(10, "a"), process(20, "b"), process(30, "c")];
        // Members are indices into `processes`; this group holds the first and last entries.
        let groups = vec![ProcessGroup {
            key: Arc::from("app:/x.app"),
            name: Arc::from("X"),
            kind: GroupKind::App,
            usage: Usage::default(),
            members: vec![2, 0],
        }];

        assert_eq!(
            group_target(&groups, &processes, "app:/x.app"),
            Some(MenuTarget {
                name: "X".into(),
                pids: vec![30, 10]
            })
        );
    }

    #[test]
    fn a_key_with_no_group_has_no_target() {
        assert_eq!(group_target(&[], &[], "app:/gone.app"), None);
    }
}

#[cfg(test)]
mod memory_display_tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn toggle_switches_between_the_two_modes() {
        assert_eq!(MemoryDisplay::default(), MemoryDisplay::Percent);
        assert_eq!(MemoryDisplay::Percent.toggle(), MemoryDisplay::Used);
        assert_eq!(MemoryDisplay::Used.toggle(), MemoryDisplay::Percent);
    }

    #[test]
    fn parse_accepts_only_the_stored_names() {
        assert_eq!(
            MemoryDisplay::parse("percent"),
            Some(MemoryDisplay::Percent)
        );
        assert_eq!(MemoryDisplay::parse("used"), Some(MemoryDisplay::Used));
        assert_eq!(MemoryDisplay::parse("Used"), None);
        assert_eq!(MemoryDisplay::parse(""), None);
    }

    #[test]
    fn as_str_round_trips_through_parse() {
        for mode in [MemoryDisplay::Percent, MemoryDisplay::Used] {
            assert_eq!(MemoryDisplay::parse(mode.as_str()), Some(mode));
        }
    }

    #[test]
    fn percent_mode_shows_the_rounded_share_of_total() {
        assert_eq!(
            format_memory_total(MemoryDisplay::Percent, 45, 100),
            Some("45%".to_owned())
        );
    }

    #[test]
    fn used_mode_shows_used_and_total_in_gib_with_one_decimal() {
        let used = (GIB as f64 * 7.2) as u64;
        assert_eq!(
            format_memory_total(MemoryDisplay::Used, used, 16 * GIB),
            Some("7.2/16.0 GB".to_owned())
        );
    }

    #[test]
    fn no_total_means_no_text_in_either_mode() {
        assert_eq!(format_memory_total(MemoryDisplay::Percent, 0, 0), None);
        assert_eq!(format_memory_total(MemoryDisplay::Used, 0, 0), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monitor_core::Usage;

    fn group(key: &str, kind: GroupKind, members: Vec<usize>) -> ProcessGroup {
        ProcessGroup {
            key: Arc::from(key),
            name: Arc::from(key),
            kind,
            usage: Usage::default(),
            members,
        }
    }

    fn process(pid: i32, name: &str, memory: u64) -> ProcessSample {
        ProcessSample {
            pid,
            parent_pid: 1,
            responsible_pid: None,
            name: Arc::from(name),
            exe: None,
            is_app: false,
            usage: Usage {
                memory_bytes: Some(memory),
                cpu_percent: Some(1.0),
                ..Usage::default()
            },
        }
    }

    fn keys(list: &[&str]) -> HashSet<Arc<str>> {
        list.iter().map(|k| Arc::from(*k)).collect()
    }

    /// Every group shown, as with an empty query.
    fn all(groups: &[ProcessGroup]) -> Vec<Shown> {
        Filter::new("").shown(groups, &[])
    }

    fn process_in_bundle(pid: i32, name: &str, memory: u64, bundle: &str) -> ProcessSample {
        ProcessSample {
            exe: Some(Arc::from(
                format!("{bundle}/Contents/MacOS/{name}").as_str(),
            )),
            is_app: true,
            ..process(pid, name, memory)
        }
    }

    /// Brave Browser (pid 10) with two helpers (11 and 12, the GPU one), and a lone tool (20).
    fn search_fixture() -> Vec<ProcessSample> {
        const BRAVE: &str = "/Applications/Brave Browser.app";
        vec![
            process_in_bundle(10, "Brave Browser", 300, BRAVE),
            process_in_bundle(11, "Brave Browser Helper", 200, BRAVE),
            process_in_bundle(12, "Brave Browser Helper (GPU)", 100, BRAVE),
            process(20, "tool", 10),
        ]
    }

    fn brave_key(list: &ProcessList) -> Arc<str> {
        list.groups()
            .iter()
            .find(|g| &*g.name == "Brave Browser")
            .expect("brave group")
            .key
            .clone()
    }

    #[test]
    fn flatten_lists_apps_then_background_with_members_only_when_expanded() {
        let groups = vec![
            group("app:brave", GroupKind::App, vec![0, 1, 2]),
            group("app:notes", GroupKind::App, vec![3]),
            group("exe:/usr/bin/x", GroupKind::Background, vec![4, 5]),
        ];

        let rows = flatten(
            &groups,
            &all(&groups),
            &keys(&["app:brave", "exe:/usr/bin/x"]),
        );

        assert_eq!(
            rows,
            vec![
                Row::SectionHeader {
                    kind: GroupKind::App,
                    count: 2
                },
                Row::Group {
                    group: 0,
                    expanded: true,
                    expandable: true
                },
                Row::Process { process: 0 },
                Row::Process { process: 1 },
                Row::Process { process: 2 },
                Row::Group {
                    group: 1,
                    expanded: false,
                    expandable: false
                },
                Row::SectionHeader {
                    kind: GroupKind::Background,
                    count: 1
                },
                Row::Group {
                    group: 2,
                    expanded: true,
                    expandable: true
                },
                Row::Process { process: 4 },
                Row::Process { process: 5 },
            ]
        );
    }

    #[test]
    fn collapsed_group_emits_no_member_rows() {
        let groups = vec![group("app:brave", GroupKind::App, vec![0, 1])];

        let rows = flatten(&groups, &all(&groups), &HashSet::new());

        assert_eq!(rows.len(), 2);
        assert!(matches!(
            rows[1],
            Row::Group {
                expanded: false,
                expandable: true,
                ..
            }
        ));
    }

    #[test]
    fn single_process_group_is_never_expandable() {
        let groups = vec![group("app:notes", GroupKind::App, vec![0])];

        let rows = flatten(&groups, &all(&groups), &keys(&["app:notes"]));

        assert_eq!(
            rows[1],
            Row::Group {
                group: 0,
                expanded: false,
                expandable: false
            }
        );
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn section_counts_count_groups_per_section() {
        let groups = vec![
            group("a", GroupKind::App, vec![0]),
            group("b", GroupKind::Background, vec![1]),
            group("c", GroupKind::Background, vec![2]),
            group("d", GroupKind::App, vec![3]),
            group("e", GroupKind::App, vec![4]),
        ];

        assert_eq!(section_counts(&groups, &all(&groups)), (3, 2));
        assert_eq!(section_counts(&[], &[]), (0, 0));

        // Filtered out groups are not counted.
        let only_second_app = vec![Shown {
            group: 3,
            members: None,
            forced_open: false,
        }];
        assert_eq!(section_counts(&groups, &only_second_app), (1, 0));
    }

    #[test]
    fn sort_toggles_direction_on_same_column_and_starts_name_ascending() {
        let memory_desc = Sort {
            column: SortColumn::Memory,
            descending: true,
        };

        let flipped = toggle_sort(memory_desc, SortColumn::Memory);
        assert_eq!(
            flipped,
            Sort {
                column: SortColumn::Memory,
                descending: false
            }
        );
        assert_eq!(toggle_sort(flipped, SortColumn::Memory), memory_desc);

        assert_eq!(
            toggle_sort(memory_desc, SortColumn::Cpu),
            Sort {
                column: SortColumn::Cpu,
                descending: true
            }
        );
        assert_eq!(
            toggle_sort(memory_desc, SortColumn::Name),
            Sort {
                column: SortColumn::Name,
                descending: false
            }
        );
    }

    #[test]
    fn default_sort_is_memory_descending() {
        assert_eq!(
            ProcessList::new().sort,
            Sort {
                column: SortColumn::Memory,
                descending: true
            }
        );
    }

    #[test]
    fn expansion_survives_a_new_snapshot_with_changed_values() {
        let mut list = ProcessList::new();
        let first = vec![
            process(10, "Brave", 100),
            process(11, "Brave", 50),
            process(20, "tool", 10),
        ];
        list.regroup(&first);
        let brave = list
            .groups()
            .iter()
            .position(|g| g.members.len() == 2)
            .expect("brave group");
        let brave_key = list.groups()[brave].key.clone();
        list.toggle_group(&brave_key);

        let second = vec![
            process(10, "Brave", 999),
            process(11, "Brave", 1),
            process(20, "tool", 10),
        ];
        list.regroup(&second);

        let key = &list.groups()[brave].key;
        assert!(list.expanded.contains(key));
        let member_rows = list
            .rows()
            .iter()
            .filter(|r| matches!(r, Row::Process { .. }))
            .count();
        assert_eq!(member_rows, 2);
    }

    #[test]
    fn toggling_twice_collapses_again_and_single_groups_ignore_toggle() {
        let mut list = ProcessList::new();
        list.regroup(&[process(10, "Brave", 100), process(11, "Brave", 50)]);
        let brave = list.groups()[0].key.clone();
        list.toggle_group(&brave);
        assert_eq!(list.rows().len(), 4);
        list.toggle_group(&brave);
        assert_eq!(list.rows().len(), 2);

        list.regroup(&[process(10, "solo", 100)]);
        let solo = list.groups()[0].key.clone();
        list.toggle_group(&solo);
        assert!(list.expanded.is_empty());
    }

    #[test]
    fn toggle_follows_the_group_key_when_the_order_changes() {
        let mut list = ProcessList::new();
        list.regroup(&[
            process(10, "Brave", 100),
            process(11, "Brave", 50),
            process(20, "tool", 10),
        ]);
        let brave = list
            .groups()
            .iter()
            .find(|g| g.members.len() == 2)
            .unwrap()
            .key
            .clone();
        // Another group now has more memory, so Brave is no longer first.
        list.regroup(&[
            process(20, "tool", 900),
            process(10, "Brave", 100),
            process(11, "Brave", 50),
        ]);
        list.toggle_group(&brave);
        assert!(list.expanded.contains(&brave));
        assert_eq!(list.expanded.len(), 1);
    }

    #[test]
    fn expanded_keys_of_vanished_groups_are_evicted_and_return_collapsed() {
        let mut list = ProcessList::new();
        list.regroup(&[process(10, "Brave", 100), process(11, "Brave", 50)]);
        let brave = list.groups()[0].key.clone();
        list.toggle_group(&brave);
        assert_eq!(list.expanded.len(), 1);

        list.regroup(&[process(20, "tool", 10)]);
        assert!(list.expanded.is_empty());

        list.regroup(&[process(10, "Brave", 100), process(11, "Brave", 50)]);
        assert!(matches!(
            list.rows()[1],
            Row::Group {
                expanded: false,
                ..
            }
        ));
    }

    #[test]
    fn click_column_regroups_in_the_new_order() {
        let mut list = ProcessList::new();
        let procs = [process(1, "small", 1), process(2, "big", 9)];
        list.regroup(&procs);
        assert_eq!(&*list.groups()[0].name, "big");

        list.click_column(SortColumn::Memory, &procs);
        assert_eq!(&*list.groups()[0].name, "small");
    }

    #[test]
    fn parse_page_accepts_dev_overrides_and_rejects_garbage() {
        assert_eq!(
            parse_page("processes"),
            Some((Page::Processes, StatsCard::Cpu))
        );
        assert_eq!(parse_page("stats"), Some((Page::Stats, StatsCard::Cpu)));
        assert_eq!(parse_page("stats:gpu"), Some((Page::Stats, StatsCard::Gpu)));
        assert_eq!(
            parse_page("stats:memory"),
            Some((Page::Stats, StatsCard::Memory))
        );
        assert_eq!(parse_page("stats:nope"), None);
        assert_eq!(parse_page("settings"), None);
    }

    #[test]
    fn query_forces_the_matching_member_group_open_without_touching_stored_state() {
        let mut list = ProcessList::new();
        let procs = search_fixture();
        list.regroup(&procs);
        let brave = brave_key(&list);
        assert!(list.expanded.is_empty(), "collapsed by default");

        list.set_query("gpu", &procs);

        let rows = list.rows();
        assert_eq!(
            rows[1],
            Row::Group {
                group: 0,
                expanded: true,
                expandable: true
            }
        );
        assert_eq!(
            rows.len(),
            3,
            "Apps header, group, one matching member; tool is hidden"
        );
        assert_eq!(rows[2], Row::Process { process: 2 });
        assert!(list.expanded.is_empty(), "stored state is untouched");
        assert!(!list.expanded.contains(&brave));
    }

    #[test]
    fn clearing_the_query_restores_the_stored_expanded_state() {
        let mut list = ProcessList::new();
        let procs = search_fixture();
        list.regroup(&procs);
        let brave = brave_key(&list);

        // Stored: collapsed. The search opens it, clearing closes it again.
        list.set_query("helper", &procs);
        assert_eq!(
            list.rows().len(),
            4,
            "Apps header, group, two helpers; tool is hidden"
        );
        list.set_query("", &procs);
        assert_eq!(
            list.rows().len(),
            4,
            "collapsed: Apps header, group, Background header, tool"
        );

        // Stored: expanded. The query leaves it expanded, and clearing shows every member.
        list.toggle_group(&brave);
        assert_eq!(list.rows().len(), 7);
        list.set_query("gpu", &procs);
        assert_eq!(list.rows().len(), 3);
        list.set_query("", &procs);
        assert!(list.expanded.contains(&brave));
        assert_eq!(list.rows().len(), 7, "all three members again");
    }

    #[test]
    fn clicking_a_group_forced_open_by_the_search_does_not_change_stored_state() {
        let mut list = ProcessList::new();
        let procs = search_fixture();
        list.regroup(&procs);
        let brave = brave_key(&list);
        list.set_query("gpu", &procs);
        let before = list.rows().to_vec();

        list.toggle_group(&brave);

        assert!(list.expanded.is_empty(), "no stored change");
        assert_eq!(list.rows(), before.as_slice(), "no visible change");
        list.set_query("", &procs);
        assert!(list.expanded.is_empty(), "comes back collapsed");
    }

    #[test]
    fn group_name_match_shows_all_members_in_the_stored_state() {
        let mut list = ProcessList::new();
        let procs = search_fixture();
        list.regroup(&procs);
        let brave = brave_key(&list);

        list.set_query("brave", &procs);
        assert_eq!(
            list.rows().len(),
            2,
            "collapsed: group row only, and the tool is hidden"
        );

        list.toggle_group(&brave);
        assert_eq!(list.rows().len(), 5, "expanded: all three members");
    }

    #[test]
    fn section_headers_count_only_the_shown_groups() {
        let mut list = ProcessList::new();
        let procs = search_fixture();
        list.regroup(&procs);

        list.set_query("tool", &procs);
        assert_eq!(
            list.rows()[0],
            Row::SectionHeader {
                kind: GroupKind::Background,
                count: 1
            }
        );
        assert_eq!(
            list.rows().len(),
            2,
            "no Apps section when nothing in it matches"
        );
    }

    #[test]
    fn query_with_no_match_leaves_no_rows() {
        let mut list = ProcessList::new();
        let procs = search_fixture();
        list.regroup(&procs);

        list.set_query("zzz-nothing", &procs);

        assert!(list.rows().is_empty());
        assert_eq!(list.query(), "zzz-nothing");
    }

    #[test]
    fn query_persists_across_snapshots_and_sorting() {
        let mut list = ProcessList::new();
        let procs = search_fixture();
        list.regroup(&procs);
        list.set_query("helper", &procs);

        // A new snapshot with different numbers, then a sort change.
        let next = vec![
            process_in_bundle(10, "Brave Browser", 1, "/Applications/Brave Browser.app"),
            process_in_bundle(
                11,
                "Brave Browser Helper",
                9,
                "/Applications/Brave Browser.app",
            ),
            process_in_bundle(
                12,
                "Brave Browser Helper (GPU)",
                5,
                "/Applications/Brave Browser.app",
            ),
            process(20, "tool", 999),
        ];
        list.regroup(&next);
        assert_eq!(list.query(), "helper");
        assert_eq!(list.rows().len(), 4);

        list.click_column(SortColumn::Cpu, &next);
        assert_eq!(list.query(), "helper");
        assert_eq!(list.rows().len(), 4);
    }

    #[test]
    fn histories_keep_sixty_samples_and_mark_missing_gpu_as_nan() {
        let mut histories = Histories::new();
        let snapshot = Snapshot::default();
        for _ in 0..HISTORY_LEN + 5 {
            histories.push(&snapshot);
        }

        assert_eq!(histories.cpu.len(), HISTORY_LEN);
        assert!(histories.gpu.latest().is_some_and(f32::is_nan));
        assert!(histories.memory.latest().is_some_and(f32::is_nan));
    }
}
