//! Background sampling. One thread owns the sampler and publishes snapshots to the UI.

use std::sync::mpsc::{self, Receiver, TrySendError};
use std::thread;
use std::time::{Duration, Instant};

use monitor_core::{Sampler, Snapshot};

/// Time between the starts of two samples.
pub const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);

/// Starts the sampling thread and returns the receiving end.
///
/// The sampler is built on the new thread by `factory`, so it never has to be
/// `Send`. The channel holds at most one snapshot: when the UI has not taken the
/// previous one yet, the new one is dropped, so nothing accumulates. The thread
/// exits as soon as the receiver is dropped.
pub fn spawn<F>(factory: F, interval: Duration) -> Receiver<Snapshot>
where
    F: FnOnce() -> Box<dyn Sampler> + Send + 'static,
{
    let (tx, rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("sampler".into())
        .spawn(move || {
            let mut sampler = factory();
            loop {
                let started = Instant::now();
                let snapshot = sampler.sample();
                match tx.try_send(snapshot) {
                    Ok(()) | Err(TrySendError::Full(_)) => {}
                    Err(TrySendError::Disconnected(_)) => break,
                }
                thread::sleep(interval.saturating_sub(started.elapsed()));
            }
        })
        .expect("failed to spawn the sampler thread");
    rx
}
