//! App icons for process rows. A cache keyed by bundle path, filled by one background worker.
//!
//! The views never load icons themselves: they ask `Icons::request` (no I/O, just a queue entry)
//! and draw whatever `Icons::state` reports. The loader is injected, so tests and the demo
//! capture use a fake one.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use gpui::RenderImage;
use image::{Frame, RgbaImage};
use monitor_core::bundle::process_bundle;
use monitor_core::{ProcessGroup, ProcessSample};
use monitor_macos::IconBitmap;

/// Pixel size of a row icon: 16 pt drawn at 2x for Retina.
pub const ICON_PX: u32 = 32;

/// Loads the icon of a bundle at `size_px`. Runs on the worker thread only.
pub type Loader = Arc<dyn Fn(&str, u32) -> Option<IconBitmap> + Send + Sync>;

#[derive(Clone)]
pub enum IconState {
    Loading,
    Ready(Arc<RenderImage>),
    /// The loader failed. Stays until the bundle leaves the snapshot; never retried before that.
    Missing,
}

/// The state machine, without any threads. All transitions happen here.
#[derive(Default)]
pub struct IconCache {
    entries: HashMap<String, IconState>,
}

impl IconCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks `path` as loading. Returns `true` only the first time, when the caller must dispatch.
    pub fn request(&mut self, path: &str) -> bool {
        if self.entries.contains_key(path) {
            return false;
        }
        self.entries.insert(path.to_owned(), IconState::Loading);
        true
    }

    /// Records the loader's result. Returns `true` when the state changed.
    pub fn finish(&mut self, path: &str, bitmap: Option<IconBitmap>) -> bool {
        let Some(state) = self.entries.get_mut(path) else {
            // Evicted while loading: the result is no longer wanted.
            return false;
        };
        if !matches!(state, IconState::Loading) {
            return false;
        }
        *state = match bitmap.and_then(to_render_image) {
            Some(image) => IconState::Ready(Arc::new(image)),
            None => IconState::Missing,
        };
        true
    }

    pub fn state(&self, path: &str) -> Option<&IconState> {
        self.entries.get(path)
    }

    /// Number of loads still in flight.
    #[allow(dead_code)] // Read by the offscreen capture, which has no poll task.
    pub fn pending(&self) -> usize {
        self.entries
            .values()
            .filter(|state| matches!(state, IconState::Loading))
            .count()
    }

    /// Forgets every entry whose path is not in `keep`, except loads still in flight (their
    /// result is dropped when it arrives, on the next pass). Returns the images to `drop_image`.
    pub fn retain(&mut self, keep: &HashSet<&str>) -> Vec<Arc<RenderImage>> {
        let mut dropped = Vec::new();
        self.entries.retain(|path, state| {
            if keep.contains(path.as_str()) {
                return true;
            }
            match state {
                IconState::Loading => true,
                IconState::Ready(image) => {
                    dropped.push(image.clone());
                    false
                }
                IconState::Missing => false,
            }
        });
        dropped
    }
}

/// Bundles whose icons the current snapshot can show: every group's bundle and every process's
/// own bundle. Icons outside this set are evicted.
pub fn wanted_bundles<'a>(
    groups: &'a [ProcessGroup],
    processes: &'a [ProcessSample],
) -> HashSet<&'a str> {
    groups
        .iter()
        .filter_map(ProcessGroup::bundle)
        .chain(processes.iter().filter_map(process_bundle))
        .collect()
}

/// Wraps a BGRA bitmap in GPUI's frame type. GPUI expects straight alpha, which the macOS
/// loader already produces, so only the container changes here.
fn to_render_image(bitmap: IconBitmap) -> Option<RenderImage> {
    let expected = bitmap.width as usize * bitmap.height as usize * 4;
    if bitmap.bgra.len() != expected {
        return None;
    }
    let buffer = RgbaImage::from_raw(bitmap.width, bitmap.height, bitmap.bgra)?;
    Some(RenderImage::new(vec![Frame::new(buffer)]))
}

/// The cache plus its single worker thread. The UI thread never calls the loader.
pub struct Icons {
    cache: IconCache,
    requests: Sender<String>,
    results: Receiver<(String, Option<IconBitmap>)>,
}

impl Icons {
    /// Starts the worker. It exits when `Icons` is dropped.
    pub fn spawn(loader: Loader) -> Self {
        let (requests, queued) = mpsc::channel::<String>();
        let (done, results) = mpsc::channel();
        thread::Builder::new()
            .name("icons".into())
            .spawn(move || {
                for path in queued {
                    let bitmap = loader(&path, ICON_PX);
                    if done.send((path, bitmap)).is_err() {
                        break;
                    }
                }
            })
            .expect("failed to spawn the icon worker");
        Self {
            cache: IconCache::new(),
            requests,
            results,
        }
    }

    /// Queues `path` for loading on first use. Cheap: never touches the filesystem.
    pub fn request(&mut self, path: &str) {
        if self.cache.request(path) {
            // The worker lives as long as `self`, so this only fails during shutdown.
            let _ = self.requests.send(path.to_owned());
        }
    }

    pub fn state(&self, path: &str) -> Option<&IconState> {
        self.cache.state(path)
    }

    /// Loads still in flight. Used by the offscreen captures to wait for the worker.
    #[allow(dead_code)] // Read by the offscreen capture, which has no poll task.
    pub fn pending(&self) -> usize {
        self.cache.pending()
    }

    /// Applies every finished load. Returns `true` when at least one icon changed, so the
    /// caller redraws once for the whole batch.
    pub fn drain(&mut self) -> bool {
        let mut changed = false;
        while let Ok((path, bitmap)) = self.results.try_recv() {
            changed |= self.cache.finish(&path, bitmap);
        }
        changed
    }

    /// Evicts icons whose bundle is not in `keep`. Returns the images the window must release.
    pub fn retain(&mut self, keep: &HashSet<&str>) -> Vec<Arc<RenderImage>> {
        self.cache.retain(keep)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use super::*;

    fn bitmap() -> IconBitmap {
        IconBitmap {
            width: 2,
            height: 2,
            bgra: [0, 0, 255, 255].repeat(4),
        }
    }

    fn keep(paths: &[&'static str]) -> HashSet<&'static str> {
        paths.iter().copied().collect()
    }

    #[test]
    fn a_path_is_requested_only_once() {
        let mut cache = IconCache::new();
        assert!(cache.request("/a.app"));
        assert!(!cache.request("/a.app"));
        assert!(matches!(cache.state("/a.app"), Some(IconState::Loading)));
        assert_eq!(cache.pending(), 1);
    }

    #[test]
    fn a_loaded_bitmap_turns_loading_into_ready() {
        let mut cache = IconCache::new();
        cache.request("/a.app");
        assert!(cache.finish("/a.app", Some(bitmap())));
        assert!(matches!(cache.state("/a.app"), Some(IconState::Ready(_))));
    }

    #[test]
    fn a_failed_load_becomes_missing_and_is_not_retried() {
        let mut cache = IconCache::new();
        cache.request("/a.app");
        assert!(cache.finish("/a.app", None));
        assert!(matches!(cache.state("/a.app"), Some(IconState::Missing)));
        assert!(
            !cache.request("/a.app"),
            "a missing icon must not be retried"
        );
        assert!(matches!(cache.state("/a.app"), Some(IconState::Missing)));
    }

    #[test]
    fn a_bitmap_of_the_wrong_length_is_a_failed_load() {
        let mut cache = IconCache::new();
        cache.request("/a.app");
        let short = IconBitmap {
            width: 2,
            height: 2,
            bgra: vec![0; 3],
        };
        cache.finish("/a.app", Some(short));
        assert!(matches!(cache.state("/a.app"), Some(IconState::Missing)));
    }

    #[test]
    fn eviction_returns_the_images_to_drop_and_forgets_the_paths() {
        let mut cache = IconCache::new();
        for path in ["/a.app", "/b.app"] {
            cache.request(path);
            cache.finish(path, Some(bitmap()));
        }
        let dropped = cache.retain(&keep(&["/a.app"]));
        assert_eq!(dropped.len(), 1);
        assert!(matches!(cache.state("/a.app"), Some(IconState::Ready(_))));
        assert!(cache.state("/b.app").is_none());
        assert!(
            cache.request("/b.app"),
            "an evicted path may be requested again"
        );
    }

    #[test]
    fn eviction_of_missing_entries_drops_no_image() {
        let mut cache = IconCache::new();
        cache.request("/a.app");
        cache.finish("/a.app", None);
        assert!(cache.retain(&keep(&[])).is_empty());
        assert!(cache.state("/a.app").is_none());
    }

    #[test]
    fn a_load_in_flight_survives_eviction_and_is_not_requested_twice() {
        let mut cache = IconCache::new();
        cache.request("/a.app");
        assert!(cache.retain(&keep(&[])).is_empty());
        assert!(matches!(cache.state("/a.app"), Some(IconState::Loading)));
        assert!(!cache.request("/a.app"));
        cache.finish("/a.app", Some(bitmap()));
        assert_eq!(cache.retain(&keep(&[])).len(), 1);
    }

    /// Waits until `icons.drain()` reports a change, or gives up after a few seconds.
    fn wait_for_change(icons: &mut Icons) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if icons.drain() {
                return true;
            }
            thread::sleep(Duration::from_millis(2));
        }
        false
    }

    #[test]
    fn the_worker_loads_each_path_once_and_reports_one_change() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let loader: Loader = Arc::new(move |_, size| {
            counter.fetch_add(1, Ordering::SeqCst);
            assert_eq!(size, ICON_PX);
            Some(bitmap())
        });
        let mut icons = Icons::spawn(loader);
        for _ in 0..5 {
            icons.request("/a.app");
        }
        assert!(wait_for_change(&mut icons));
        assert!(
            !icons.drain(),
            "no further change once the batch is applied"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(matches!(icons.state("/a.app"), Some(IconState::Ready(_))));
    }

    #[test]
    fn the_worker_turns_a_failed_load_into_missing() {
        let loader: Loader = Arc::new(|_, _| None);
        let mut icons = Icons::spawn(loader);
        icons.request("/gone.app");
        assert!(wait_for_change(&mut icons));
        assert!(matches!(icons.state("/gone.app"), Some(IconState::Missing)));
    }
}
