//! Process list: pids, names, parents, responsible pid, GUI-app flag, and per-process CPU and
//! memory. Static data (name, exe, responsible pid, app flag) is cached per pid and start time
//! and refreshed when the executable changes (exec).

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::Arc;

use core_foundation::base::{CFType, TCFType};
use core_foundation::string::CFString;
use core_foundation::url::CFURL;

use crate::apps::is_regular_app;
use crate::cache::{StartTime, needs_refresh, retain_live};
use crate::cf::{as_bool, as_string, wrap_create};
use crate::ffi::{self, ResponsibleForPid};
use crate::ps::{self, PsRow};
use crate::rates::{counter_delta, cpu_percent, ticks_to_ns};
use monitor_core::bundle::innermost_bundle;

const PATH_BUF_LEN: usize = 4096;

/// One process as read in this tick, before grouping.
#[derive(Clone, Debug)]
pub struct ProcessRow {
    pub pid: i32,
    pub parent_pid: i32,
    pub responsible_pid: Option<i32>,
    pub name: Arc<str>,
    pub exe: Option<Arc<str>>,
    pub is_app: bool,
    pub cpu_percent: Option<f32>,
    pub memory_bytes: Option<u64>,
}

/// Static, per-process data cached until the pid is reused or the executable changes.
#[derive(Debug)]
struct Statics {
    start: StartTime,
    name: Arc<str>,
    exe: Option<Arc<str>>,
    responsible_pid: Option<i32>,
    is_app: bool,
}

/// Cumulative CPU nanoseconds from the previous tick.
#[derive(Clone, Copy, Debug)]
struct CpuPrev {
    start: StartTime,
    ns: u64,
}

pub struct ProcessReader {
    statics: HashMap<i32, Statics>,
    cpu_prev: HashMap<i32, CpuPrev>,
    /// `mach_timebase_info` ratio; `ri_user_time` and `ri_system_time` are in these units.
    timebase: (u32, u32),
    responsible: Option<ResponsibleForPid>,
    logical_cpus: u32,
    pid_buf: Vec<i32>,
    path_buf: Box<[u8; PATH_BUF_LEN]>,
}

/// Result of one tick.
pub struct ProcessReading {
    pub rows: Vec<ProcessRow>,
}

impl ProcessReader {
    pub fn new(logical_cpus: u32) -> Self {
        let mut info = ffi::MachTimebase::default();
        // SAFETY: `info` is a valid, writable `mach_timebase_info_data_t`.
        let timebase = if unsafe { ffi::mach_timebase_info(&mut info) } == 0 && info.denom != 0 {
            (info.numer, info.denom)
        } else {
            (1, 1)
        };
        Self {
            statics: HashMap::new(),
            cpu_prev: HashMap::new(),
            timebase,
            responsible: resolve_responsible(),
            logical_cpus: logical_cpus.max(1),
            pid_buf: Vec::new(),
            path_buf: Box::new([0; PATH_BUF_LEN]),
        }
    }

    /// Reads every process. `elapsed_secs` is the measured time since the previous tick.
    pub fn read(&mut self, elapsed_secs: Option<f64>) -> ProcessReading {
        self.list_pids();
        let mut raw = Vec::with_capacity(self.pid_buf.len());
        let mut live = HashSet::with_capacity(self.pid_buf.len());
        let pids = std::mem::take(&mut self.pid_buf);
        for &pid in &pids {
            if let Some(row) = self.read_one(pid) {
                live.insert(pid);
                raw.push(row);
            }
        }
        self.pid_buf = pids;

        let needs_ps = raw.iter().any(|r| r.rusage.is_none());
        let ps_rows: HashMap<i32, PsRow> = if needs_ps {
            ps::read_all().into_iter().map(|r| (r.pid, r)).collect()
        } else {
            HashMap::new()
        };

        let mut rows = Vec::with_capacity(raw.len());
        for r in raw {
            let (cpu_ns, memory_bytes) = match r.rusage {
                Some(ru) => (
                    Some(ticks_to_ns(
                        ru.user_ticks.saturating_add(ru.system_ticks),
                        self.timebase.0,
                        self.timebase.1,
                    )),
                    Some(ru.footprint),
                ),
                None => match ps_rows.get(&r.pid) {
                    Some(p) => (
                        Some((p.cpu_secs * 1e9) as u64),
                        Some(p.rss_kib.saturating_mul(1024)),
                    ),
                    None => (None, None),
                },
            };
            let cpu_percent_value = match (cpu_ns, elapsed_secs) {
                (Some(cur), Some(secs)) => self.cpu_delta_percent(r.pid, r.start, cur, secs),
                _ => None,
            };
            match cpu_ns {
                Some(cur) => {
                    self.cpu_prev.insert(
                        r.pid,
                        CpuPrev {
                            start: r.start,
                            ns: cur,
                        },
                    );
                }
                // No reading this tick: a later baseline would span too much time.
                None => {
                    self.cpu_prev.remove(&r.pid);
                }
            }
            let Some(st) = self.statics.get(&r.pid) else {
                continue;
            };
            rows.push(ProcessRow {
                pid: r.pid,
                parent_pid: r.parent_pid,
                responsible_pid: st.responsible_pid,
                name: Arc::clone(&st.name),
                exe: st.exe.clone(),
                is_app: st.is_app,
                cpu_percent: cpu_percent_value,
                memory_bytes,
            });
        }

        retain_live(&mut self.statics, &live);
        retain_live(&mut self.cpu_prev, &live);
        ProcessReading { rows }
    }

    /// Fills `pid_buf` with the current pids.
    fn list_pids(&mut self) {
        // SAFETY: a NULL buffer with size 0 asks the kernel for the number of pids.
        let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
        if count <= 0 {
            self.pid_buf.clear();
            return;
        }
        let capacity = count as usize + 64;
        self.pid_buf.clear();
        self.pid_buf.resize(capacity, 0);
        let bytes = (capacity * std::mem::size_of::<i32>()) as libc::c_int;
        // SAFETY: `pid_buf` has `bytes` writable bytes; the kernel writes at most that many.
        let n = unsafe { libc::proc_listallpids(self.pid_buf.as_mut_ptr().cast(), bytes) };
        let n = usize::try_from(n).unwrap_or(0).min(capacity);
        self.pid_buf.truncate(n);
        self.pid_buf.retain(|&p| p > 0);
    }

    /// Reads one pid, refreshing its static data when needed. `None` if the pid has gone.
    fn read_one(&mut self, pid: i32) -> Option<RawRow> {
        // Full BSD info gives the start time, which identifies a pid across reuse. The kernel
        // refuses it for other users' processes (EPERM), so those fall back to the short info,
        // which has ppid and name but no start time: their identity is `(pid, exe)` instead.
        let (parent_pid, start, bsd_name) = match bsd_info(pid) {
            Some(b) => {
                let name = if b.pbi_name[0] != 0 {
                    c_string(&b.pbi_name)
                } else {
                    c_string(&b.pbi_comm)
                };
                (
                    b.pbi_ppid as i32,
                    (b.pbi_start_tvsec, b.pbi_start_tvusec),
                    name,
                )
            }
            None => {
                let s = short_bsd_info(pid)?;
                (s.pbsi_ppid as i32, (0, 0), c_string(&s.pbsi_comm))
            }
        };
        let path_len = exe_path(pid, &mut self.path_buf[..]);
        let path_bytes = &self.path_buf[..path_len];
        let cached_exe_bytes: &[u8] = self
            .statics
            .get(&pid)
            .and_then(|s| s.exe.as_deref())
            .map(str::as_bytes)
            .unwrap_or(&[]);
        let stale = needs_refresh(self.statics.get(&pid).map(|s| s.start), start)
            || cached_exe_bytes != path_bytes;
        if stale {
            let exe =
                (!path_bytes.is_empty()).then(|| String::from_utf8_lossy(path_bytes).into_owned());
            let name = name_for(&bsd_name, exe.as_deref());
            let responsible_pid = self
                .responsible
                .map(|f| {
                    // SAFETY: `f` is the framework function resolved with dlsym; it takes an int.
                    unsafe { f(pid) }
                })
                .filter(|p| *p > 0);
            let is_app = exe.as_deref().is_some_and(is_gui_app);
            self.statics.insert(
                pid,
                Statics {
                    start,
                    name: Arc::from(name.as_str()),
                    exe: exe.map(|e| Arc::from(e.as_str())),
                    responsible_pid,
                    is_app,
                },
            );
        }

        let rusage = rusage(pid).map(|ru| RusageRow {
            user_ticks: ru.ri_user_time,
            system_ticks: ru.ri_system_time,
            footprint: ru.ri_phys_footprint,
        });
        Some(RawRow {
            pid,
            parent_pid,
            start,
            rusage,
        })
    }

    fn cpu_delta_percent(&self, pid: i32, start: StartTime, cur_ns: u64, secs: f64) -> Option<f32> {
        let prev = self.cpu_prev.get(&pid)?;
        if prev.start != start {
            return None;
        }
        let delta = counter_delta(prev.ns, cur_ns)?;
        Some(cpu_percent(delta, secs, self.logical_cpus))
    }
}

/// Fields read from `proc_pid_rusage(RUSAGE_INFO_V4)`.
#[derive(Clone, Copy, Debug)]
struct RusageRow {
    user_ticks: u64,
    system_ticks: u64,
    footprint: u64,
}

#[derive(Debug)]
struct RawRow {
    pid: i32,
    parent_pid: i32,
    start: StartTime,
    rusage: Option<RusageRow>,
}

/// `proc_bsdshortinfo` for one pid: ppid and name, readable for every pid.
fn short_bsd_info(pid: i32) -> Option<libc::proc_bsdshortinfo> {
    // SAFETY: plain integers and byte arrays, so a zeroed value is valid.
    let mut info: libc::proc_bsdshortinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdshortinfo>() as libc::c_int;
    // SAFETY: `info` is a writable buffer of exactly `size` bytes.
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDT_SHORTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdshortinfo).cast::<c_void>(),
            size,
        )
    };
    (n == size).then_some(info)
}

/// `proc_bsdinfo` for one pid (includes the start time), or `None` if not permitted or gone.
fn bsd_info(pid: i32) -> Option<libc::proc_bsdinfo> {
    // SAFETY: `proc_bsdinfo` is plain integers and byte arrays, so a zeroed value is valid.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: `info` is a writable buffer of exactly `size` bytes.
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast::<c_void>(),
            size,
        )
    };
    (n == size).then_some(info)
}

/// Writes the executable path into `buf`; returns its length (0 when unavailable).
fn exe_path(pid: i32, buf: &mut [u8]) -> usize {
    // SAFETY: `buf` is writable for `buf.len()` bytes; the kernel writes a NUL-terminated path.
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 {
        return 0;
    }
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    len.min(n as usize)
}

/// `proc_pid_rusage` for one pid; `None` on EPERM or exit.
fn rusage(pid: i32) -> Option<libc::rusage_info_v4> {
    // SAFETY: `rusage_info_v4` is plain integers and byte arrays, so zeroed is valid.
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is a writable `rusage_info_v4` for RUSAGE_INFO_V4.
    let rc = unsafe {
        libc::proc_pid_rusage(
            pid,
            libc::RUSAGE_INFO_V4,
            (&mut info as *mut libc::rusage_info_v4).cast(),
        )
    };
    (rc == 0).then_some(info)
}

/// Process name: the executable's file name, or the BSD name when there is no path.
fn name_for(bsd_name: &str, exe: Option<&str>) -> String {
    if let Some(base) = exe
        .and_then(|e| e.rsplit('/').next())
        .filter(|b| !b.is_empty())
    {
        return base.to_owned();
    }
    bsd_name.to_owned()
}

/// Converts a NUL-terminated fixed C array into a `String` (lossy).
fn c_string(raw: &[libc::c_char]) -> String {
    let bytes: Vec<u8> = raw
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// True for a regular, Dock-visible app: its innermost bundle is not `LSUIElement` or
/// `LSBackgroundOnly`. See `apps.rs`.
fn is_gui_app(exe: &str) -> bool {
    let Some(bundle_path) = innermost_bundle(exe) else {
        return false;
    };
    let Some(url) = CFURL::from_path(bundle_path, true) else {
        return false;
    };
    // SAFETY: `url` is a valid CFURL for the call; CFBundleCreate returns an owned reference.
    let bundle = unsafe {
        wrap_create(ffi::CFBundleCreate(
            std::ptr::null(),
            url.as_concrete_TypeRef(),
        ))
    };
    let Some(bundle) = bundle else {
        return false;
    };
    let ui_element = info_flag(&bundle, "LSUIElement");
    let background_only = info_flag(&bundle, "LSBackgroundOnly");
    is_regular_app(ui_element, background_only)
}

/// Reads a boolean-ish key from a bundle's Info.plist.
fn info_flag(bundle: &CFType, key: &str) -> bool {
    let key = CFString::new(key);
    // SAFETY: `bundle` is a live CFBundle and `key` a live CFString for the call. The result is
    // borrowed (the Get rule), so it is retained by `wrap_under_get_rule` below.
    let raw = unsafe {
        ffi::CFBundleGetValueForInfoDictionaryKey(bundle.as_CFTypeRef(), key.as_concrete_TypeRef())
    };
    if raw.is_null() {
        return false;
    }
    // SAFETY: `raw` is a valid CF object borrowed from the bundle; the get rule retains it.
    let value = unsafe { CFType::wrap_under_get_rule(raw) };
    as_bool(&value).unwrap_or(false)
        || as_string(&value).is_some_and(|s| matches!(s.as_str(), "1" | "YES" | "true"))
}

/// Looks up `responsibility_get_pid_responsible_for_pid` with `dlsym`.
fn resolve_responsible() -> Option<ResponsibleForPid> {
    let name = c"responsibility_get_pid_responsible_for_pid";
    // SAFETY: `RTLD_DEFAULT` searches all loaded images; `name` is a valid C string.
    let p = unsafe { libc::dlsym(ffi::RTLD_DEFAULT, name.as_ptr()) };
    if p.is_null() {
        return None;
    }
    // SAFETY: the symbol is `int f(int pid)`, matching `ResponsibleForPid`.
    Some(unsafe { std::mem::transmute::<*mut c_void, ResponsibleForPid>(p) })
}
