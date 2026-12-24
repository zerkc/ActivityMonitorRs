//! Pid-keyed cache helpers. A pid is only the same process while its start time is unchanged,
//! because the kernel reuses pids.

use std::collections::{HashMap, HashSet};

/// Process start time as `(seconds, microseconds)` from `proc_bsdinfo`.
pub type StartTime = (u64, u64);

/// True when cached static data must be (re)built for a process.
pub fn needs_refresh(cached: Option<StartTime>, current: StartTime) -> bool {
    cached != Some(current)
}

/// Drops every entry whose pid is not in `live`.
pub fn retain_live<V>(map: &mut HashMap<i32, V>, live: &HashSet<i32>) {
    map.retain(|pid, _| live.contains(pid));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_on_miss_or_start_time_change() {
        assert!(needs_refresh(None, (1, 2)));
        assert!(!needs_refresh(Some((1, 2)), (1, 2)));
        // Same pid, different start time: a reused pid, so the cache is stale.
        assert!(needs_refresh(Some((1, 2)), (1, 3)));
    }

    #[test]
    fn retain_live_evicts_dead_pids() {
        let mut map: HashMap<i32, &str> = HashMap::from([(1, "a"), (2, "b"), (3, "c")]);
        let live = HashSet::from([1, 3, 99]);
        retain_live(&mut map, &live);
        let mut keys: Vec<i32> = map.keys().copied().collect();
        keys.sort_unstable();
        assert_eq!(keys, vec![1, 3]);
    }
}
