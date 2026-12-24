//! Groups processes the way Windows Task Manager does: apps and background processes.

use std::collections::HashMap;
use std::sync::Arc;

use crate::bundle::outermost_bundle;
use crate::model::{ProcessSample, Usage};

/// Whether a group is shown under "Apps" or "Background processes".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind {
    App,
    Background,
}

/// A set of processes shown as one row.
#[derive(Clone, Debug)]
pub struct ProcessGroup {
    /// Stable across ticks; prefixed `app:`, `exe:` or `name:` so kinds never collide.
    pub key: Arc<str>,
    pub name: Arc<str>,
    pub kind: GroupKind,
    /// Sum of member usage; each field is `None` only when every member is `None`.
    pub usage: Usage,
    /// Indices into the input slice, ascending.
    pub members: Vec<usize>,
}

/// Groups processes by the first matching rule:
/// 1. outermost `*.app` bundle in the process's own `exe`;
/// 2. outermost `*.app` bundle of the `responsible_pid` process;
/// 3. same `exe`; without `exe`, same `name`.
pub fn group_processes(processes: &[ProcessSample]) -> Vec<ProcessGroup> {
    /// Borrowed identity of a group; avoids allocating per process.
    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
    enum Identity<'a> {
        Bundle(&'a str),
        Exe(&'a str),
        Name(&'a str),
    }

    let by_pid: HashMap<i32, usize> = processes
        .iter()
        .enumerate()
        .map(|(i, p)| (p.pid, i))
        .collect();

    let mut index: HashMap<Identity<'_>, usize> = HashMap::new();
    let mut groups: Vec<ProcessGroup> = Vec::new();

    for (i, p) in processes.iter().enumerate() {
        let own_bundle = p.exe.as_deref().and_then(outermost_bundle);
        let responsible_bundle = p
            .responsible_pid
            .and_then(|pid| by_pid.get(&pid))
            .and_then(|&j| processes[j].exe.as_deref())
            .and_then(outermost_bundle);
        let identity = if let Some(bundle) = own_bundle.or(responsible_bundle) {
            Identity::Bundle(bundle)
        } else if let Some(exe) = p.exe.as_deref() {
            Identity::Exe(exe)
        } else {
            Identity::Name(&p.name)
        };

        let gi = *index.entry(identity).or_insert_with(|| {
            let (key, name) = match identity {
                Identity::Bundle(path) => (format!("app:{path}"), bundle_name(path).into()),
                Identity::Exe(path) => (format!("exe:{path}"), p.name.clone()),
                Identity::Name(name) => (format!("name:{name}"), p.name.clone()),
            };
            groups.push(ProcessGroup {
                key: Arc::from(key),
                name,
                kind: GroupKind::Background,
                usage: Usage::default(),
                members: Vec::new(),
            });
            groups.len() - 1
        });

        let group = &mut groups[gi];
        if p.is_app {
            group.kind = GroupKind::App;
        }
        group.usage = add_usage(group.usage, p.usage);
        group.members.push(i);
    }

    groups
}

/// Name shown for a bundle group: the bundle file name without `.app`.
fn bundle_name(bundle: &str) -> &str {
    let file = bundle.rsplit('/').next().unwrap_or(bundle);
    file.strip_suffix(".app").unwrap_or(file)
}

/// Field-wise sum where a field stays `None` only if every addend is `None`.
fn add_usage(acc: Usage, next: Usage) -> Usage {
    fn sum<T>(a: Option<T>, b: Option<T>, add: impl Fn(T, T) -> T) -> Option<T> {
        match (a, b) {
            (Some(x), Some(y)) => Some(add(x, y)),
            (x, None) => x,
            (None, y) => y,
        }
    }
    Usage {
        cpu_percent: sum(acc.cpu_percent, next.cpu_percent, |a, b| a + b),
        memory_bytes: sum(acc.memory_bytes, next.memory_bytes, u64::saturating_add),
        gpu_percent: sum(acc.gpu_percent, next.gpu_percent, |a, b| a + b),
        net_rx_bps: sum(acc.net_rx_bps, next.net_rx_bps, |a, b| a + b),
        net_tx_bps: sum(acc.net_tx_bps, next.net_tx_bps, |a, b| a + b),
    }
}

impl ProcessGroup {
    /// Bundle that represents the group; `None` for groups without a bundle.
    pub fn bundle(&self) -> Option<&str> {
        self.key.strip_prefix("app:")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    const BRAVE_MAIN: &str = "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser";
    const BRAVE_HELPER: &str = "/Applications/Brave Browser.app/Contents/Frameworks/Brave Browser Framework.framework/Versions/A/Helpers/Brave Browser Helper (Renderer).app/Contents/MacOS/Brave Browser Helper (Renderer)";
    const SAFARI: &str = "/Applications/Safari.app/Contents/MacOS/Safari";
    const WEBCONTENT: &str = "/System/Library/Frameworks/WebKit.framework/Versions/A/XPCServices/com.apple.WebKit.WebContent.xpc/Contents/MacOS/com.apple.WebKit.WebContent";

    fn usage(cpu: Option<f32>, mem: Option<u64>) -> Usage {
        Usage {
            cpu_percent: cpu,
            memory_bytes: mem,
            ..Usage::default()
        }
    }

    fn proc(pid: i32, name: &str, exe: Option<&str>) -> ProcessSample {
        ProcessSample {
            pid,
            parent_pid: 1,
            responsible_pid: None,
            name: name.into(),
            exe: exe.map(Into::into),
            is_app: false,
            usage: usage(Some(0.0), Some(0)),
        }
    }

    fn find<'a>(groups: &'a [ProcessGroup], key: &str) -> &'a ProcessGroup {
        groups
            .iter()
            .find(|g| &*g.key == key)
            .unwrap_or_else(|| panic!("no group with key {key:?}"))
    }

    #[test]
    fn brave_main_and_nested_helpers_form_one_app_group_with_summed_usage() {
        let mut main = proc(100, "Brave Browser", Some(BRAVE_MAIN));
        main.is_app = true;
        main.usage = usage(Some(1.0), Some(100));
        let mut helper = proc(101, "Brave Browser Helper (Renderer)", Some(BRAVE_HELPER));
        helper.usage = usage(Some(2.0), Some(50));
        let procs = [main, helper];

        let groups = group_processes(&procs);

        assert_eq!(groups.len(), 1);
        let g = &groups[0];
        assert_eq!(&*g.key, "app:/Applications/Brave Browser.app");
        assert_eq!(&*g.name, "Brave Browser");
        assert_eq!(g.kind, GroupKind::App);
        assert_eq!(g.usage.cpu_percent, Some(3.0));
        assert_eq!(g.usage.memory_bytes, Some(150));
        assert_eq!(g.members, vec![0, 1]);
    }

    #[test]
    fn webkit_content_process_joins_its_responsible_app_via_responsible_pid() {
        let mut safari = proc(200, "Safari", Some(SAFARI));
        safari.is_app = true;
        let mut content = proc(201, "com.apple.WebKit.WebContent", Some(WEBCONTENT));
        content.responsible_pid = Some(200);
        let procs = [safari, content];

        let groups = group_processes(&procs);

        assert_eq!(groups.len(), 1);
        assert_eq!(&*groups[0].key, "app:/Applications/Safari.app");
        assert_eq!(&*groups[0].name, "Safari");
        assert_eq!(groups[0].kind, GroupKind::App);
        assert_eq!(groups[0].members, vec![0, 1]);
    }

    #[test]
    fn responsible_pid_lookup_does_not_depend_on_input_order() {
        let mut safari = proc(200, "Safari", Some(SAFARI));
        safari.is_app = true;
        let mut content = proc(201, "com.apple.WebKit.WebContent", Some(WEBCONTENT));
        content.responsible_pid = Some(200);
        let procs = [content, safari];

        let groups = group_processes(&procs);

        assert_eq!(groups.len(), 1);
        assert_eq!(&*groups[0].key, "app:/Applications/Safari.app");
        assert_eq!(groups[0].members, vec![0, 1]);
    }

    #[test]
    fn process_without_exe_joins_its_responsible_app_bundle() {
        let mut safari = proc(200, "Safari", Some(SAFARI));
        safari.is_app = true;
        let mut orphan = proc(202, "com.apple.WebKit.Networking", None);
        orphan.responsible_pid = Some(200);
        let procs = [safari, orphan];

        let groups = group_processes(&procs);

        assert_eq!(groups.len(), 1);
        assert_eq!(&*groups[0].key, "app:/Applications/Safari.app");
        assert_eq!(groups[0].members, vec![0, 1]);
    }

    #[test]
    fn identical_daemons_merge_by_exe() {
        let procs = [
            proc(300, "foo", Some("/usr/libexec/foo")),
            proc(301, "foo", Some("/usr/libexec/foo")),
            proc(302, "bar", Some("/usr/libexec/bar")),
        ];

        let groups = group_processes(&procs);

        assert_eq!(groups.len(), 2);
        let foo = find(&groups, "exe:/usr/libexec/foo");
        assert_eq!(foo.kind, GroupKind::Background);
        assert_eq!(foo.members, vec![0, 1]);
        assert_eq!(find(&groups, "exe:/usr/libexec/bar").members, vec![2]);
    }

    #[test]
    fn missing_exe_falls_back_to_name() {
        let procs = [
            proc(400, "kernel_task", None),
            proc(401, "kernel_task", None),
            proc(402, "kernel_task", Some("/kernel/kernel_task")),
        ];

        let groups = group_processes(&procs);

        assert_eq!(groups.len(), 2);
        let by_name = find(&groups, "name:kernel_task");
        assert_eq!(by_name.members, vec![0, 1]);
        assert_eq!(&*by_name.name, "kernel_task");
        assert_eq!(find(&groups, "exe:/kernel/kernel_task").members, vec![2]);
    }

    #[test]
    fn responsible_pid_missing_from_list_falls_through_to_exe_rule() {
        let mut p = proc(500, "thing", Some("/usr/bin/thing"));
        p.responsible_pid = Some(9999);
        let procs = [p];

        let groups = group_processes(&procs);

        assert_eq!(groups.len(), 1);
        assert_eq!(&*groups[0].key, "exe:/usr/bin/thing");
        assert_eq!(groups[0].members, vec![0]);
    }

    #[test]
    fn responsible_process_without_bundle_falls_through_to_exe_rule() {
        let daemon = proc(502, "daemon", Some("/usr/sbin/daemon"));
        let mut child = proc(501, "helper", Some("/usr/bin/helper"));
        child.responsible_pid = Some(502);
        let procs = [child, daemon];

        let groups = group_processes(&procs);

        assert_eq!(groups.len(), 2);
        assert_eq!(find(&groups, "exe:/usr/bin/helper").members, vec![0]);
        assert_eq!(find(&groups, "exe:/usr/sbin/daemon").members, vec![1]);
    }

    #[test]
    fn group_sum_is_none_only_when_every_member_is_none() {
        let mut a = proc(600, "same", Some("/bin/same"));
        a.usage = Usage {
            cpu_percent: None,
            memory_bytes: Some(10),
            net_rx_bps: Some(1.5),
            ..Usage::default()
        };
        let mut b = proc(601, "same", Some("/bin/same"));
        b.usage = Usage {
            cpu_percent: Some(2.0),
            memory_bytes: None,
            net_rx_bps: Some(2.5),
            ..Usage::default()
        };
        let mut c = proc(602, "idle", Some("/bin/idle"));
        c.usage = usage(None, None);
        let procs = [a, b, c];

        let groups = group_processes(&procs);

        let same = find(&groups, "exe:/bin/same");
        assert_eq!(same.usage.cpu_percent, Some(2.0));
        assert_eq!(same.usage.memory_bytes, Some(10));
        assert_eq!(same.usage.net_rx_bps, Some(4.0));
        assert_eq!(same.usage.net_tx_bps, None);
        let idle = find(&groups, "exe:/bin/idle");
        assert_eq!(idle.usage.cpu_percent, None);
        assert_eq!(idle.usage.memory_bytes, None);
    }

    #[test]
    fn keys_of_different_kinds_never_collide() {
        let procs = [
            proc(700, "Foo", Some("/Applications/Foo.app/Contents/MacOS/Foo")),
            proc(701, "app:/Applications/Foo.app", None),
            proc(702, "exe:/bin/tool", None),
            proc(703, "tool", Some("/bin/tool")),
        ];

        let groups = group_processes(&procs);

        let mut keys: Vec<&str> = groups.iter().map(|g| &*g.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), groups.len());
        assert!(find(&groups, "app:/Applications/Foo.app").members == vec![0]);
        assert!(find(&groups, "name:app:/Applications/Foo.app").members == vec![1]);
        assert!(find(&groups, "name:exe:/bin/tool").members == vec![2]);
        assert!(find(&groups, "exe:/bin/tool").members == vec![3]);
    }

    #[test]
    fn keys_and_membership_are_stable_when_input_order_changes() {
        let mut main = proc(100, "Brave Browser", Some(BRAVE_MAIN));
        main.is_app = true;
        let helper = proc(101, "Brave Browser Helper (Renderer)", Some(BRAVE_HELPER));
        let daemon = proc(300, "foo", Some("/usr/libexec/foo"));

        let by_key = |procs: &[ProcessSample]| -> BTreeMap<String, Vec<i32>> {
            group_processes(procs)
                .into_iter()
                .map(|g| {
                    let mut pids: Vec<i32> = g.members.iter().map(|&i| procs[i].pid).collect();
                    pids.sort_unstable();
                    (g.key.to_string(), pids)
                })
                .collect()
        };

        let first = [main.clone(), helper.clone(), daemon.clone()];
        let reversed = [daemon, helper, main];
        assert_eq!(by_key(&first), by_key(&reversed));
    }

    #[test]
    fn bundle_group_reports_its_bundle_and_exe_group_has_none() {
        let mut main = proc(100, "Brave Browser", Some(BRAVE_MAIN));
        main.is_app = true;
        let groups = group_processes(&[
            main,
            proc(200, "Brave Browser Helper", Some(BRAVE_HELPER)),
            proc(300, "yes", Some("/usr/bin/yes")),
        ]);
        assert_eq!(
            find(&groups, "app:/Applications/Brave Browser.app").bundle(),
            Some("/Applications/Brave Browser.app")
        );
        assert_eq!(find(&groups, "exe:/usr/bin/yes").bundle(), None);
    }

    #[test]
    fn outermost_bundle_is_the_first_app_component() {
        assert_eq!(
            outermost_bundle(BRAVE_HELPER),
            Some("/Applications/Brave Browser.app")
        );
        assert_eq!(outermost_bundle("/usr/bin/thing"), None);
        assert_eq!(outermost_bundle("/a/.app/b"), None);
        assert_eq!(
            outermost_bundle("/Applications/Safari.app"),
            Some("/Applications/Safari.app")
        );
    }
}
