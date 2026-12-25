//! Process search: the query and the pure filter over grouped processes. No GPUI here.
//!
//! The filter runs once per snapshot, sort or query change (see `ProcessList`), never per frame.

use monitor_core::{ProcessGroup, ProcessSample};

/// The groups and members that one query shows, in display order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// Index into the group slice the filter was given.
    pub group: usize,
    /// `None`: every member is shown. `Some`: only these process indices, in group order.
    pub members: Option<Vec<usize>>,
    /// The filter opened the group because a member matched, not the user. The stored expanded
    /// state is left alone, so it returns when the query is cleared.
    pub forced_open: bool,
}

/// A parsed search query. Empty after trimming means "no filter".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// Trimmed query as typed, for display.
    text: String,
    /// Lower-cased `text`; matched case-insensitively against names.
    needle: String,
    /// Only ASCII digits: the query also matches the start of a PID.
    digits: bool,
}

impl Filter {
    pub fn new(query: &str) -> Self {
        let text = query.trim().to_owned();
        let needle = text.to_lowercase();
        let digits = !needle.is_empty() && needle.bytes().all(|b| b.is_ascii_digit());
        Self {
            text,
            needle,
            digits,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.needle.is_empty()
    }

    /// The trimmed query as typed.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// True when a group name matches, or everything when the filter is empty.
    pub fn matches_name(&self, name: &str) -> bool {
        contains_folded(name, &self.needle)
    }

    /// True when the process name matches, or its PID starts with an all-digit query.
    pub fn matches_process(&self, process: &ProcessSample) -> bool {
        self.matches_name(&process.name)
            || (self.digits && pid_starts_with(process.pid, &self.needle))
    }

    /// Which groups the query shows, in the order of `groups`.
    ///
    /// - A group whose name matches is shown with all its members.
    /// - Otherwise, a group with matching members is shown with only those members, forced open.
    pub fn shown(&self, groups: &[ProcessGroup], processes: &[ProcessSample]) -> Vec<Shown> {
        if self.is_empty() {
            return (0..groups.len())
                .map(|group| Shown {
                    group,
                    members: None,
                    forced_open: false,
                })
                .collect();
        }
        groups
            .iter()
            .enumerate()
            .filter_map(|(group, g)| {
                if self.matches_name(&g.name) {
                    return Some(Shown {
                        group,
                        members: None,
                        forced_open: false,
                    });
                }
                let members: Vec<usize> = g
                    .members
                    .iter()
                    .copied()
                    .filter(|&m| processes.get(m).is_some_and(|p| self.matches_process(p)))
                    .collect();
                (!members.is_empty()).then_some(Shown {
                    group,
                    members: Some(members),
                    forced_open: true,
                })
            })
            .collect()
    }
}

/// Case-insensitive substring test without allocating. `needle` must already be lower-cased.
/// Both sides are folded with `char::to_lowercase`, so accented letters match in any case.
fn contains_folded(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack.char_indices().any(|(start, _)| {
        let mut folded = haystack[start..].chars().flat_map(char::to_lowercase);
        needle.chars().all(|wanted| folded.next() == Some(wanted))
    })
}

/// True when the decimal form of `pid` starts with `prefix`. Formats into a stack buffer, so no
/// allocation happens per process. `prefix` must be ASCII digits.
fn pid_starts_with(pid: i32, prefix: &str) -> bool {
    let Ok(mut n) = u32::try_from(pid) else {
        return false;
    };
    let mut digits = [0u8; 10];
    let mut len = 0;
    loop {
        digits[len] = b'0' + (n % 10) as u8;
        len += 1;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    let prefix = prefix.as_bytes();
    prefix.len() <= len
        && prefix
            .iter()
            .enumerate()
            .all(|(i, &b)| digits[len - 1 - i] == b)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use monitor_core::{GroupKind, Usage};

    use super::*;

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

    fn group(key: &str, kind: GroupKind, members: Vec<usize>) -> ProcessGroup {
        ProcessGroup {
            key: Arc::from(key),
            name: Arc::from(key),
            kind,
            usage: Usage::default(),
            members,
        }
    }

    /// Brave with two helpers (indices 0..3), a lone tool (3), and a Notes app (4).
    fn sample() -> (Vec<ProcessSample>, Vec<ProcessGroup>) {
        let processes = vec![
            process(100, "Brave Browser"),
            process(101, "Brave Helper (GPU)"),
            process(102, "Brave Helper (Renderer)"),
            process(2345, "tool"),
            process(7, "Notes"),
        ];
        let groups = vec![
            group("Brave", GroupKind::App, vec![0, 1, 2]),
            group("Notes", GroupKind::App, vec![4]),
            group("tool", GroupKind::Background, vec![3]),
        ];
        (processes, groups)
    }

    #[test]
    fn empty_or_blank_query_shows_every_group_with_all_members() {
        let (processes, groups) = sample();
        for query in ["", "   "] {
            let filter = Filter::new(query);
            assert!(filter.is_empty(), "{query:?} is empty after trimming");
            assert_eq!(
                filter.shown(&groups, &processes),
                vec![
                    Shown {
                        group: 0,
                        members: None,
                        forced_open: false
                    },
                    Shown {
                        group: 1,
                        members: None,
                        forced_open: false
                    },
                    Shown {
                        group: 2,
                        members: None,
                        forced_open: false
                    },
                ]
            );
        }
    }

    #[test]
    fn query_is_trimmed_and_matches_case_insensitively() {
        let filter = Filter::new("  BrAvE ");
        assert_eq!(filter.text(), "BrAvE");
        assert!(filter.matches_name("brave helper"));
        assert!(!filter.matches_name("notes"));
    }

    #[test]
    fn accented_names_match_regardless_of_case() {
        let filter = Filter::new("SEÑ");
        assert!(filter.matches_name("señal"));
        assert!(filter.matches_name("Señal Desktop"));
        assert!(!filter.matches_name("senal"));
    }

    #[test]
    fn group_name_match_shows_all_members_without_forcing_open() {
        let (processes, groups) = sample();

        let shown = Filter::new("brave").shown(&groups, &processes);

        assert_eq!(
            shown,
            vec![Shown {
                group: 0,
                members: None,
                forced_open: false
            }]
        );
    }

    #[test]
    fn member_name_match_forces_group_open_with_only_matching_members() {
        let (processes, groups) = sample();

        let shown = Filter::new("gpu").shown(&groups, &processes);

        assert_eq!(
            shown,
            vec![Shown {
                group: 0,
                members: Some(vec![1]),
                forced_open: true
            }]
        );
    }

    #[test]
    fn no_match_shows_nothing() {
        let (processes, groups) = sample();
        assert!(
            Filter::new("zzz-nothing")
                .shown(&groups, &processes)
                .is_empty()
        );
    }

    #[test]
    fn digit_query_matches_pid_prefix_as_well_as_names() {
        let (processes, groups) = sample();

        // "23" is a prefix of pid 2345 ("tool", index 3), and matches no name.
        assert_eq!(
            Filter::new("23").shown(&groups, &processes),
            vec![Shown {
                group: 2,
                members: Some(vec![3]),
                forced_open: true
            }]
        );
        // "10" is a prefix of pids 100, 101 and 102: all three Brave processes.
        assert_eq!(
            Filter::new("10").shown(&groups, &processes),
            vec![Shown {
                group: 0,
                members: Some(vec![0, 1, 2]),
                forced_open: true
            }]
        );
    }

    #[test]
    fn pid_is_matched_by_prefix_only_and_only_for_digit_queries() {
        assert!(Filter::new("1").matches_process(&process(1234, "zzz")));
        assert!(!Filter::new("23").matches_process(&process(1234, "zzz")));
        assert!(!Filter::new("1a").matches_process(&process(1234, "zzz")));
        assert!(!Filter::new("234").matches_process(&process(-1, "zzz")));
    }

    #[test]
    fn section_order_and_groups_follow_the_input_order() {
        let (processes, groups) = sample();

        // "e" matches the names "Brave" and "Notes", not "tool" (and no PID, it is not digits).
        let shown = Filter::new("e").shown(&groups, &processes);

        let order: Vec<usize> = shown.iter().map(|s| s.group).collect();
        assert_eq!(order, vec![0, 1]);
    }
}
