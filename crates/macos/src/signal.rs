//! Sends `SIGTERM` (end task) and `SIGKILL` (kill task) to one process at a time.
//!
//! `kill(2)` treats pids `0` and `-1` as whole process groups, and pid `1` is launchd, so every
//! call is refused unless the pid is above 1. Failures (such as `EPERM` for another user's
//! process) are returned to the caller; this module prints nothing.

use std::io;

/// The two ways the UI can stop a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// Graceful: the process may clean up before it exits. `SIGTERM`.
    Terminate,
    /// Forced: the kernel ends the process at once and it cannot catch it. `SIGKILL`.
    Kill,
}

impl Signal {
    pub fn number(self) -> libc::c_int {
        match self {
            Self::Terminate => libc::SIGTERM,
            Self::Kill => libc::SIGKILL,
        }
    }
}

/// Whether `pid` names a single ordinary process that a signal may be sent to.
/// Pids 0 and below address process groups; pid 1 is launchd.
pub fn is_signalable(pid: i32) -> bool {
    pid > 1
}

/// Sends `signal` to exactly `pid`. Refused pids return `InvalidInput` and send nothing.
pub fn send(pid: i32, signal: Signal) -> io::Result<()> {
    if !is_signalable(pid) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("refusing to signal pid {pid}"),
        ));
    }
    // SAFETY: `kill` takes no pointers. The pid is above 1, so it names one process.
    let rc = unsafe { libc::kill(pid, signal.number()) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Child, Command, ExitStatus};
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn refuses_zero_one_and_negative_pids() {
        assert!(!is_signalable(0), "0 means the caller's process group");
        assert!(!is_signalable(-1), "-1 means every process we may signal");
        assert!(!is_signalable(1), "1 is launchd");
        assert!(!is_signalable(i32::MIN));
    }

    #[test]
    fn accepts_ordinary_pids() {
        assert!(is_signalable(2));
        assert!(is_signalable(501));
        assert!(is_signalable(i32::MAX));
    }

    #[test]
    fn send_refuses_pids_that_would_hit_groups_or_launchd() {
        for pid in [0, -1, 1] {
            let err = send(pid, Signal::Kill).expect_err("refused pid must not be signalled");
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "pid {pid}");
        }
    }

    /// Waits for `child` to exit, and kills it and fails the test if it does not within 5 s.
    /// The bound means a broken `send` fails the test instead of hanging the test run.
    fn wait_for_exit(child: &mut Child) -> ExitStatus {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(status) = child.try_wait().expect("try_wait") {
                return status;
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("child did not exit after the signal");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Only ever signals a `sleep` child this test spawned, never a pid it did not create.
    #[test]
    fn terminate_ends_a_child_with_sigterm() {
        let mut child = Command::new("sleep")
            .arg("60")
            .spawn()
            .expect("spawn sleep");
        send(child.id() as i32, Signal::Terminate).expect("send SIGTERM");

        let status = wait_for_exit(&mut child);
        assert_eq!(status.signal(), Some(libc::SIGTERM));
    }

    #[test]
    fn kill_ends_a_child_with_sigkill() {
        let mut child = Command::new("sleep")
            .arg("60")
            .spawn()
            .expect("spawn sleep");
        send(child.id() as i32, Signal::Kill).expect("send SIGKILL");

        let status = wait_for_exit(&mut child);
        assert_eq!(status.signal(), Some(libc::SIGKILL));
    }

    #[test]
    fn signal_numbers_match_libc() {
        assert_eq!(Signal::Terminate.number(), libc::SIGTERM);
        assert_eq!(Signal::Kill.number(), libc::SIGKILL);
    }
}
