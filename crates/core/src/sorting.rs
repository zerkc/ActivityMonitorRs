//! Sorting for process groups and group members.
//! `None` values always sort last, in both directions. Ties break by
//! case-insensitive name, then by key (groups) or pid (processes).

use std::cmp::Ordering;

use crate::grouping::ProcessGroup;
use crate::model::{ProcessSample, Usage};

/// Column the process list is sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortColumn {
    Name,
    Cpu,
    Memory,
    Gpu,
    /// Receive plus transmit throughput.
    Network,
}

/// Active sort: a column and a direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub column: SortColumn,
    pub descending: bool,
}

/// Sorts groups in place.
pub fn sort_groups(groups: &mut [ProcessGroup], sort: Sort) {
    groups.sort_by(|a, b| {
        compare(sort, &a.name, a.usage, &b.name, b.usage)
            .then_with(|| cmp_name(&a.name, &b.name))
            .then_with(|| a.key.cmp(&b.key))
    });
}

/// Sorts group members (indices into `processes`) in place.
pub fn sort_members(members: &mut [usize], processes: &[ProcessSample], sort: Sort) {
    members.sort_by(|&a, &b| {
        let (pa, pb) = (&processes[a], &processes[b]);
        compare(sort, &pa.name, pa.usage, &pb.name, pb.usage)
            .then_with(|| cmp_name(&pa.name, &pb.name))
            .then_with(|| pa.pid.cmp(&pb.pid))
    });
}

fn compare(sort: Sort, name_a: &str, usage_a: Usage, name_b: &str, usage_b: Usage) -> Ordering {
    let direction = |o: Ordering| if sort.descending { o.reverse() } else { o };
    if sort.column == SortColumn::Name {
        return direction(cmp_name(name_a, name_b));
    }
    match (
        column_value(sort.column, usage_a),
        column_value(sort.column, usage_b),
    ) {
        // `None` stays last in both directions; only real values are reversed.
        (Some(x), Some(y)) => direction(x.total_cmp(&y)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// Numeric sort key for a column. NaN is treated as unavailable.
fn column_value(column: SortColumn, usage: Usage) -> Option<f64> {
    let value = match column {
        SortColumn::Name => None,
        SortColumn::Cpu => usage.cpu_percent.map(f64::from),
        SortColumn::Memory => usage.memory_bytes.map(|b| b as f64),
        SortColumn::Gpu => usage.gpu_percent.map(f64::from),
        SortColumn::Network => match (usage.net_rx_bps, usage.net_tx_bps) {
            (None, None) => None,
            (rx, tx) => Some(rx.unwrap_or(0.0) + tx.unwrap_or(0.0)),
        },
    };
    value.filter(|v| !v.is_nan())
}

/// Case-insensitive name order without allocating.
fn cmp_name(a: &str, b: &str) -> Ordering {
    a.chars()
        .flat_map(char::to_lowercase)
        .cmp(b.chars().flat_map(char::to_lowercase))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::grouping::GroupKind;

    fn usage(cpu: Option<f32>, rx: Option<f64>, tx: Option<f64>) -> Usage {
        Usage {
            cpu_percent: cpu,
            net_rx_bps: rx,
            net_tx_bps: tx,
            ..Usage::default()
        }
    }

    fn group(key: &str, name: &str, usage: Usage) -> ProcessGroup {
        ProcessGroup {
            key: Arc::from(key),
            name: Arc::from(name),
            kind: GroupKind::Background,
            usage,
            members: Vec::new(),
        }
    }

    fn keys(groups: &[ProcessGroup]) -> Vec<&str> {
        groups.iter().map(|g| &*g.key).collect()
    }

    fn sort(column: SortColumn, descending: bool) -> Sort {
        Sort { column, descending }
    }

    #[test]
    fn cpu_puts_none_last_in_both_directions() {
        let base = || {
            vec![
                group("a", "a", usage(Some(1.0), None, None)),
                group("b", "b", usage(None, None, None)),
                group("c", "c", usage(Some(3.0), None, None)),
                group("d", "d", usage(Some(2.0), None, None)),
            ]
        };

        let mut desc = base();
        sort_groups(&mut desc, sort(SortColumn::Cpu, true));
        assert_eq!(keys(&desc), ["c", "d", "a", "b"]);

        let mut asc = base();
        sort_groups(&mut asc, sort(SortColumn::Cpu, false));
        assert_eq!(keys(&asc), ["a", "d", "c", "b"]);
    }

    #[test]
    fn network_sorts_by_receive_plus_transmit() {
        let mut groups = vec![
            group("none", "none", usage(None, None, None)),
            group("g1", "g1", usage(None, Some(1.0), Some(5.0))),
            group("g2", "g2", usage(None, Some(4.0), Some(1.0))),
        ];

        sort_groups(&mut groups, sort(SortColumn::Network, true));
        assert_eq!(keys(&groups), ["g1", "g2", "none"]);

        sort_groups(&mut groups, sort(SortColumn::Network, false));
        assert_eq!(keys(&groups), ["g2", "g1", "none"]);
    }

    #[test]
    fn nan_does_not_panic_and_sorts_last() {
        let mut groups = vec![
            group("nan", "nan", usage(Some(f32::NAN), None, None)),
            group("low", "low", usage(Some(0.5), None, None)),
            group("high", "high", usage(Some(9.0), None, None)),
        ];

        sort_groups(&mut groups, sort(SortColumn::Cpu, true));
        assert_eq!(keys(&groups), ["high", "low", "nan"]);

        sort_groups(&mut groups, sort(SortColumn::Cpu, false));
        assert_eq!(keys(&groups), ["low", "high", "nan"]);
    }

    #[test]
    fn name_column_is_case_insensitive() {
        let mut groups = vec![
            group("b", "b", Usage::default()),
            group("A", "A", Usage::default()),
            group("c", "c", Usage::default()),
        ];

        sort_groups(&mut groups, sort(SortColumn::Name, false));
        assert_eq!(keys(&groups), ["A", "b", "c"]);
    }

    #[test]
    fn ties_break_by_case_insensitive_name_then_key() {
        let same = || usage(Some(1.0), None, None);
        let mut groups = vec![
            group("k3", "beta", same()),
            group("k2", "Alpha", same()),
            group("k1", "alpha", same()),
        ];

        sort_groups(&mut groups, sort(SortColumn::Cpu, true));

        assert_eq!(keys(&groups), ["k1", "k2", "k3"]);
    }

    fn process(pid: i32, name: &str, cpu: Option<f32>) -> ProcessSample {
        ProcessSample {
            pid,
            parent_pid: 1,
            responsible_pid: None,
            name: Arc::from(name),
            exe: None,
            is_app: false,
            usage: usage(cpu, None, None),
        }
    }

    #[test]
    fn members_sort_by_usage_with_none_last_and_pid_tiebreak() {
        let procs = [
            process(30, "zeta", Some(2.0)),
            process(10, "Zeta", Some(2.0)),
            process(20, "idle", None),
            process(40, "busy", Some(7.0)),
        ];
        let mut members = vec![0, 1, 2, 3];

        sort_members(&mut members, &procs, sort(SortColumn::Cpu, true));

        assert_eq!(members, vec![3, 1, 0, 2]);
    }

    #[test]
    fn members_nan_does_not_panic_and_sorts_last() {
        let procs = [process(1, "a", Some(f32::NAN)), process(2, "b", Some(1.0))];
        let mut members = vec![0, 1];

        sort_members(&mut members, &procs, sort(SortColumn::Cpu, true));

        assert_eq!(members, vec![1, 0]);
    }

    #[test]
    fn members_sort_by_name_case_insensitively() {
        let procs = [
            process(1, "charlie", None),
            process(2, "Bravo", None),
            process(3, "alpha", None),
        ];
        let mut members = vec![0, 1, 2];

        sort_members(&mut members, &procs, sort(SortColumn::Name, false));

        assert_eq!(members, vec![2, 1, 0]);
    }
}
