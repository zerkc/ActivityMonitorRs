//! Per-process network throughput through the private `NetworkStatistics.framework`, loaded
//! with `dlopen`. One manager lives for the sampler; each tick queries every source and waits
//! at most 500 ms for the answer. If the framework or a symbol is missing, `NetProcesses::new`
//! returns `None` and the per-process network fields stay `None`.
//!
//! Attribution is done by `SourceLedger` (pure, tested). Here we only translate framework
//! callbacks into ledger events, on the dispatch queue, under one mutex.
//!
//! QUIC: `NStatManagerAddAllQUICWithFilter` is not exported on this macOS, so QUIC flows are
//! seen only through the UDP sources. The optional QUIC add call is used when present, and
//! sources are never counted twice because each framework source is observed once.

use std::collections::HashMap;
use std::ffi::{CString, c_int, c_void};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use block2::RcBlock;
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::string::CFString;

use crate::cf::{as_i64, dict_get};
use crate::ledger::SourceLedger;
use crate::rates::bytes_per_sec;

const FRAMEWORK: &str =
    "/System/Library/PrivateFrameworks/NetworkStatistics.framework/NetworkStatistics";
const QUERY_TIMEOUT: Duration = Duration::from_millis(500);

type CreateFn = unsafe extern "C" fn(*const c_void, *mut c_void, *const c_void) -> *mut c_void;
type AddFn = unsafe extern "C" fn(*mut c_void, c_int, c_int) -> c_int;
type SetBlockFn = unsafe extern "C" fn(*mut c_void, *const c_void);
type QueryFn = unsafe extern "C" fn(*mut c_void, *const c_void);
type DestroyFn = unsafe extern "C" fn(*mut c_void);

/// Function pointers resolved from the framework. Copyable; the framework is never unloaded.
#[derive(Clone, Copy)]
struct Api {
    create: CreateFn,
    add_tcp: AddFn,
    add_udp: AddFn,
    add_quic: Option<AddFn>,
    set_counts: SetBlockFn,
    set_removed: SetBlockFn,
    query_all: QueryFn,
    query_all_descriptions: QueryFn,
    destroy: Option<DestroyFn>,
}

/// State shared between the framework's dispatch queue and the sampler thread.
#[derive(Default)]
struct Shared {
    ledger: SourceLedger,
    /// False until the first successful tick; sources seen before it baseline on first sight.
    started: bool,
    next_id: u64,
}

/// Per-pid `(rx, tx)` throughput in bytes per second.
pub type PidRates = HashMap<i32, (f64, f64)>;

/// Owns the manager. Only used from the sampler thread; callbacks touch `Shared` only.
pub struct NetProcesses {
    api: Api,
    manager: *mut c_void,
    queue: *mut c_void,
    shared: Arc<Mutex<Shared>>,
    /// Keeps the new-source block alive for the manager's lifetime.
    _on_new_source: RcBlock<dyn Fn(*mut c_void, *const c_void)>,
    last_drain: Option<Instant>,
}

// SAFETY: the raw pointers are framework/libdispatch handles that are only touched by the one
// thread that owns the sampler (`sample` takes `&mut self`); framework callbacks never touch
// `self`, only `Arc<Mutex<Shared>>`. The `RcBlock` is only dropped by its owner.
unsafe impl Send for NetProcesses {}

impl NetProcesses {
    /// Loads the framework, creates a manager and adds TCP and UDP sources.
    /// `None` when the framework or a required symbol is missing.
    pub fn new() -> Option<Self> {
        let api = load_api()?;
        let shared = Arc::new(Mutex::new(Shared::default()));
        let label = CString::new("monitor-macos.nstat").ok()?;
        // SAFETY: `label` is a valid C string; a NULL attribute creates a serial queue.
        let queue = unsafe { crate::ffi::dispatch_queue_create(label.as_ptr(), std::ptr::null()) };
        if queue.is_null() {
            return None;
        }

        let shared_for_sources = Arc::clone(&shared);
        let on_new_source = RcBlock::new(move |source: *mut c_void, _dict: *const c_void| {
            register_source(api, &shared_for_sources, source);
        });
        // SAFETY: `on_new_source` is a valid block of the expected shape; the framework copies
        // the block, so it stays valid while `_on_new_source` (kept below) is alive.
        let manager = unsafe {
            (api.create)(
                std::ptr::null(),
                queue,
                RcBlock::as_ptr(&on_new_source).cast::<c_void>(),
            )
        };
        if manager.is_null() {
            return None;
        }
        // SAFETY: the manager is live; TCP and UDP sources are added with no filter.
        unsafe {
            (api.add_tcp)(manager, 0, 0);
            (api.add_udp)(manager, 0, 0);
            if let Some(add_quic) = api.add_quic {
                (add_quic)(manager, 0, 0);
            }
        }
        Some(Self {
            api,
            manager,
            queue,
            shared,
            _on_new_source: on_new_source,
            last_drain: None,
        })
    }

    /// Queries every source and returns per-pid rates since the previous successful call.
    /// `None` on the first call (no baseline yet), or when the framework did not answer
    /// within 500 ms. Pids with no traffic are absent from the map.
    pub fn sample(&mut self, now: Instant) -> Option<PidRates> {
        let answered = self.query();
        if !answered {
            return None;
        }
        let deltas = {
            let mut shared = self.shared.lock().ok()?;
            shared.started = true;
            shared.ledger.drain()
        };
        let previous = self.last_drain.replace(now)?;
        let elapsed = now.duration_since(previous).as_secs_f64();
        Some(
            deltas
                .into_iter()
                .map(|(pid, (rx, tx))| {
                    (
                        pid,
                        (bytes_per_sec(rx, elapsed), bytes_per_sec(tx, elapsed)),
                    )
                })
                .collect(),
        )
    }

    /// Asks the framework for descriptions, then counts, and waits for the counts answer.
    fn query(&self) -> bool {
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let manager = self.manager as usize;
        let api = self.api;
        // Runs on the dispatch queue after the description query: asks for counts, then
        // signals completion.
        let after_descriptions = RcBlock::new(move || {
            let finished = RcBlock::new({
                let done_tx = done_tx.clone();
                move || {
                    let _ = done_tx.send(());
                }
            });
            // SAFETY: `manager` is the live manager; the block is copied by the framework.
            unsafe {
                (api.query_all)(manager as *mut c_void, RcBlock::as_ptr(&finished).cast());
            }
        });
        // SAFETY: the manager is live; the block is copied by the framework.
        unsafe {
            (api.query_all_descriptions)(self.manager, RcBlock::as_ptr(&after_descriptions).cast());
        }
        done_rx.recv_timeout(QUERY_TIMEOUT).is_ok()
    }
}

impl Drop for NetProcesses {
    fn drop(&mut self) {
        if let Some(destroy) = self.api.destroy {
            // SAFETY: the manager was created by this struct and is destroyed exactly once.
            unsafe { destroy(self.manager) };
        }
        // SAFETY: the queue was created by `dispatch_queue_create` and is released once.
        unsafe { crate::ffi::dispatch_release(self.queue) };
    }
}

/// Called by the framework for each new source. Assigns an id, records it in the ledger and
/// installs the counts and removal blocks that feed the ledger.
fn register_source(api: Api, shared: &Arc<Mutex<Shared>>, source: *mut c_void) {
    let id = {
        let Ok(mut s) = shared.lock() else {
            return;
        };
        s.next_id += 1;
        let id = s.next_id;
        let started = s.started;
        s.ledger.add(id, started);
        id
    };

    let counts_shared = Arc::clone(shared);
    let counts = RcBlock::new(move |dict: *const c_void| {
        observe_counts(&counts_shared, id, dict.cast());
    });
    let removed_shared = Arc::clone(shared);
    let removed = RcBlock::new(move || {
        if let Ok(mut s) = removed_shared.lock() {
            s.ledger.remove(id);
        }
    });
    // SAFETY: `source` is the framework's live source reference passed to the new-source block;
    // the blocks are copied by the framework and remain valid after these locals drop.
    unsafe {
        (api.set_counts)(source, RcBlock::as_ptr(&counts).cast());
        (api.set_removed)(source, RcBlock::as_ptr(&removed).cast());
    }
}

/// Reads `processID`, `rxBytes` and `txBytes` from one counts dictionary.
fn observe_counts(shared: &Arc<Mutex<Shared>>, id: u64, dict: CFDictionaryRef) {
    if dict.is_null() {
        return;
    }
    // SAFETY: `dict` is borrowed from the framework for this call; the get rule retains it.
    let dict: CFDictionary<CFString, CFType> = unsafe { CFDictionary::wrap_under_get_rule(dict) };
    let num = |key: &str| {
        dict_get(&dict, key)
            .and_then(|v| as_i64(&v))
            .and_then(|n| u64::try_from(n).ok())
    };
    let (Some(rx), Some(tx)) = (num("rxBytes"), num("txBytes")) else {
        return;
    };
    let pid = dict_get(&dict, "processID")
        .and_then(|v| as_i64(&v))
        .and_then(|p| i32::try_from(p).ok())
        .filter(|p| *p > 0);
    if let Ok(mut s) = shared.lock() {
        s.ledger.observe(id, pid, rx, tx);
    }
}

fn load_api() -> Option<Api> {
    let path = CString::new(FRAMEWORK).ok()?;
    // SAFETY: `path` is a valid C string; the handle is intentionally never closed.
    let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW) };
    if handle.is_null() {
        return None;
    }
    let sym = |name: &str| -> Option<*mut c_void> {
        let c = CString::new(name).ok()?;
        // SAFETY: `handle` is a live dlopen handle; `c` is a valid C string.
        let p = unsafe { libc::dlsym(handle, c.as_ptr()) };
        (!p.is_null()).then_some(p)
    };
    // SAFETY (all transmutes): each symbol is a C function with exactly the signature named by
    // the target fn-pointer type. The signatures come from a standalone Objective-C probe of the
    // private NetworkStatistics framework, which is not part of this repository. `*mut c_void`
    // and fn pointers have the same size.
    unsafe {
        Some(Api {
            create: std::mem::transmute::<*mut c_void, CreateFn>(sym("NStatManagerCreate")?),
            add_tcp: std::mem::transmute::<*mut c_void, AddFn>(sym(
                "NStatManagerAddAllTCPWithFilter",
            )?),
            add_udp: std::mem::transmute::<*mut c_void, AddFn>(sym(
                "NStatManagerAddAllUDPWithFilter",
            )?),
            add_quic: sym("NStatManagerAddAllQUICWithFilter")
                .map(|p| std::mem::transmute::<*mut c_void, AddFn>(p)),
            set_counts: std::mem::transmute::<*mut c_void, SetBlockFn>(sym(
                "NStatSourceSetCountsBlock",
            )?),
            set_removed: std::mem::transmute::<*mut c_void, SetBlockFn>(sym(
                "NStatSourceSetRemovedBlock",
            )?),
            query_all: std::mem::transmute::<*mut c_void, QueryFn>(sym(
                "NStatManagerQueryAllSources",
            )?),
            query_all_descriptions: std::mem::transmute::<*mut c_void, QueryFn>(sym(
                "NStatManagerQueryAllSourcesDescriptions",
            )?),
            destroy: sym("NStatManagerDestroy")
                .map(|p| std::mem::transmute::<*mut c_void, DestroyFn>(p)),
        })
    }
}
