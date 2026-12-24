//! Pure domain for the activity monitor: snapshot model, the `Sampler` port,
//! process grouping, sorting, history buffers and formatting.
//! No FFI, no GPUI, no dependencies.

#![forbid(unsafe_code)]

pub mod bundle;
pub mod format;
pub mod grouping;
pub mod history;
pub mod model;
pub mod sorting;

pub use grouping::{GroupKind, ProcessGroup, group_processes};
pub use history::History;
pub use model::{
    CoreKind, CoreStats, CpuStats, GpuStats, MemoryStats, NetworkStats, ProcessSample, Sampler,
    Snapshot, Usage,
};
pub use sorting::{Sort, SortColumn, sort_groups, sort_members};
