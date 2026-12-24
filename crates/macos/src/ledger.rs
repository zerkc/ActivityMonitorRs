//! Attributes per-source network byte counters to pids. Pure: the FFI layer only feeds it
//! `observe`, `add` and `remove` events.
//!
//! Invariants: every byte is counted once (each observation only adds the growth since the
//! previous observation of the same source); a backwards counter adds nothing; a source's
//! first observation sets its baseline unless it was added with a zero baseline; a source
//! removed by the framework contributes its final growth on the next `drain`, then is dropped.

use std::collections::HashMap;

/// Per-pid `(rx_bytes, tx_bytes)` growth since the previous drain.
pub type PidDeltas = HashMap<i32, (u64, u64)>;

#[derive(Debug, Default)]
pub struct SourceLedger {
    sources: HashMap<u64, Entry>,
    pending: PidDeltas,
}

#[derive(Debug)]
struct Entry {
    pid: Option<i32>,
    last: Option<(u64, u64)>,
    removed: bool,
}

impl SourceLedger {
    /// Registers a source. With `zero_baseline`, its first observation counts in full.
    pub fn add(&mut self, id: u64, zero_baseline: bool) {
        let last = zero_baseline.then_some((0, 0));
        self.sources.insert(
            id,
            Entry {
                pid: None,
                last,
                removed: false,
            },
        );
    }

    /// Records the cumulative counters of a source.
    pub fn observe(&mut self, id: u64, pid: Option<i32>, rx: u64, tx: u64) {
        let entry = self.sources.entry(id).or_insert(Entry {
            pid: None,
            last: None,
            removed: false,
        });
        entry.pid = pid;
        if let Some((last_rx, last_tx)) = entry.last {
            let d_rx = rates_saturating(last_rx, rx);
            let d_tx = rates_saturating(last_tx, tx);
            if let (Some(pid), true) = (pid, d_rx > 0 || d_tx > 0) {
                let slot = self.pending.entry(pid).or_insert((0, 0));
                slot.0 += d_rx;
                slot.1 += d_tx;
            }
        }
        entry.last = Some((rx, tx));
    }

    /// Marks a source as closed by the framework. Its growth is still reported by `drain`.
    pub fn remove(&mut self, id: u64) {
        if let Some(entry) = self.sources.get_mut(&id) {
            entry.removed = true;
        }
    }

    /// Returns the per-pid growth since the last drain and forgets closed sources.
    pub fn drain(&mut self) -> PidDeltas {
        self.sources.retain(|_, e| !e.removed);
        std::mem::take(&mut self.pending)
    }
}

#[cfg(test)]
impl SourceLedger {
    /// Number of sources currently tracked.
    fn len(&self) -> usize {
        self.sources.len()
    }

    fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }
}

fn rates_saturating(prev: u64, cur: u64) -> u64 {
    crate::rates::saturating_delta(prev, cur)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_observation_is_a_baseline_not_a_spike() {
        let mut l = SourceLedger::default();
        l.add(1, false);
        l.observe(1, Some(10), 1_000_000, 5_000);
        assert!(l.drain().is_empty());
    }

    #[test]
    fn zero_baseline_counts_the_first_observation_in_full() {
        let mut l = SourceLedger::default();
        l.add(1, true);
        l.observe(1, Some(10), 300, 40);
        assert_eq!(l.drain().get(&10), Some(&(300, 40)));
    }

    #[test]
    fn growth_is_counted_once() {
        let mut l = SourceLedger::default();
        l.add(1, false);
        l.observe(1, Some(10), 100, 0);
        l.observe(1, Some(10), 250, 10);
        assert_eq!(l.drain().get(&10), Some(&(150, 10)));
        // Same counters again: nothing new, nothing duplicated.
        l.observe(1, Some(10), 250, 10);
        assert!(l.drain().is_empty());
    }

    #[test]
    fn backwards_counter_adds_nothing_and_rebaselines() {
        let mut l = SourceLedger::default();
        l.add(1, false);
        l.observe(1, Some(10), 500, 0);
        l.observe(1, Some(10), 100, 0); // went backwards
        assert!(l.drain().is_empty());
        l.observe(1, Some(10), 130, 0);
        assert_eq!(l.drain().get(&10), Some(&(30, 0)));
    }

    #[test]
    fn closed_source_still_reports_its_final_growth_once() {
        let mut l = SourceLedger::default();
        l.add(1, false);
        l.observe(1, Some(10), 100, 0);
        let _ = l.drain();
        l.observe(1, Some(10), 400, 0);
        l.remove(1);
        assert_eq!(l.drain().get(&10), Some(&(300, 0)));
        assert!(
            l.is_empty(),
            "closed sources are dropped after their final drain"
        );
        assert!(l.drain().is_empty(), "and never counted twice");
    }

    #[test]
    fn sources_without_pid_are_tracked_but_not_attributed() {
        let mut l = SourceLedger::default();
        l.add(1, true);
        l.observe(1, None, 100, 100);
        assert!(l.drain().is_empty());
        assert_eq!(l.len(), 1);
    }

    #[test]
    fn several_sources_of_one_pid_are_summed() {
        let mut l = SourceLedger::default();
        l.add(1, true);
        l.add(2, true);
        l.observe(1, Some(7), 10, 1);
        l.observe(2, Some(7), 20, 2);
        assert_eq!(l.drain().get(&7), Some(&(30, 3)));
    }
}
