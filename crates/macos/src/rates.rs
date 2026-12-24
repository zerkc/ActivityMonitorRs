//! Pure arithmetic shared by the collectors: counter deltas, rates, percentages,
//! temperature filtering and interface/pid name parsing. No FFI.

/// Difference `cur - prev` for a counter that only grows. `None` when the counter went
/// backwards (reset, or a different process reusing the same pid).
pub fn counter_delta(prev: u64, cur: u64) -> Option<u64> {
    cur.checked_sub(prev)
}

/// Difference `cur - prev` that never goes negative: a backwards counter counts as 0.
pub fn saturating_delta(prev: u64, cur: u64) -> u64 {
    cur.saturating_sub(prev)
}

/// Converts mach absolute time units into nanoseconds using `mach_timebase_info` values.
pub fn ticks_to_ns(ticks: u64, numer: u32, denom: u32) -> u64 {
    if denom == 0 {
        return 0;
    }
    let ns = u128::from(ticks) * u128::from(numer) / u128::from(denom);
    u64::try_from(ns).unwrap_or(u64::MAX)
}

/// Process CPU percent of the WHOLE machine: `delta_ns / wall_ns / ncpu`, clamped to 0..=100.
pub fn cpu_percent(delta_ns: u64, elapsed_secs: f64, ncpu: u32) -> f32 {
    if elapsed_secs <= 0.0 || ncpu == 0 {
        return 0.0;
    }
    let pct = delta_ns as f64 / (elapsed_secs * 1e9) / f64::from(ncpu) * 100.0;
    clamp_percent(pct)
}

/// GPU percent of one client-owning process: `delta_ns / wall_ns`, clamped to 0..=100.
pub fn gpu_percent(delta_ns: u64, elapsed_secs: f64) -> f32 {
    if elapsed_secs <= 0.0 {
        return 0.0;
    }
    clamp_percent(delta_ns as f64 / (elapsed_secs * 1e9) * 100.0)
}

/// Bytes per second from a byte delta and the measured elapsed time in seconds.
pub fn bytes_per_sec(delta: u64, elapsed_secs: f64) -> f64 {
    if elapsed_secs <= 0.0 {
        return 0.0;
    }
    delta as f64 / elapsed_secs
}

/// Busy percent of one core from two `host_processor_info` tick snapshots.
/// Order is `[user, system, idle, nice]`. Counters are `u32` and may wrap.
pub fn core_percent(prev: [u32; 4], cur: [u32; 4]) -> f32 {
    let d = |i: usize| f64::from(cur[i].wrapping_sub(prev[i]));
    let total = d(0) + d(1) + d(2) + d(3);
    if total <= 0.0 {
        return 0.0;
    }
    let busy = total - d(2);
    clamp_percent(busy / total * 100.0)
}

/// True for a temperature that is plausible for an Apple Silicon sensor (10..=130 °C).
pub fn plausible_temp(celsius: f32) -> bool {
    (10.0..=130.0).contains(&celsius)
}

/// Average of the plausible temperatures; `None` when none is plausible.
pub fn average_temp(values: impl IntoIterator<Item = f32>) -> Option<f32> {
    let (sum, n) = values
        .into_iter()
        .filter(|v| plausible_temp(*v))
        .fold((0.0f64, 0u32), |(s, n), v| (s + f64::from(v), n + 1));
    (n > 0).then(|| (sum / f64::from(n)) as f32)
}

/// Physical interfaces are `en` followed by digits (`en0`, `en12`).
pub fn physical_interface(name: &str) -> bool {
    name.strip_prefix("en")
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// Parses the pid out of an `IOUserClientCreator` value such as `"pid 413, WindowServer"`.
pub fn parse_pid_creator(creator: &str) -> Option<i32> {
    let rest = creator.strip_prefix("pid ")?;
    let digits = rest.split(',').next()?;
    digits.trim().parse().ok()
}

fn clamp_percent(pct: f64) -> f32 {
    if pct.is_nan() {
        0.0
    } else {
        pct.clamp(0.0, 100.0) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn counter_delta_is_none_when_counter_goes_backwards() {
        assert_eq!(counter_delta(10, 15), Some(5));
        assert_eq!(counter_delta(15, 15), Some(0));
        assert_eq!(counter_delta(15, 10), None);
    }

    #[test]
    fn saturating_delta_counts_backwards_as_zero() {
        assert_eq!(saturating_delta(10, 25), 15);
        assert_eq!(saturating_delta(25, 10), 0);
    }

    #[test]
    fn ticks_convert_with_timebase_ratio() {
        // Apple Silicon timebase is 125/3: 24 MHz ticks, so 24e6 ticks is one second.
        assert_eq!(ticks_to_ns(3, 125, 3), 125);
        assert_eq!(ticks_to_ns(24_000_000, 125, 3), 1_000_000_000);
        // Identity timebase keeps the value.
        assert_eq!(ticks_to_ns(777, 1, 1), 777);
    }

    #[test]
    fn cpu_percent_is_relative_to_whole_machine() {
        // One full core busy for 1 s on an 8-core machine is 12.5 % of the machine.
        assert!(close(cpu_percent(1_000_000_000, 1.0, 8) as f64, 12.5));
        assert!(close(cpu_percent(8_000_000_000, 1.0, 8) as f64, 100.0));
        // Over-counting (e.g. measurement jitter) is clamped.
        assert!(close(cpu_percent(90_000_000_000, 1.0, 8) as f64, 100.0));
        assert!(close(cpu_percent(0, 1.0, 8) as f64, 0.0));
    }

    #[test]
    fn gpu_percent_is_clamped() {
        assert!(close(gpu_percent(500_000_000, 1.0) as f64, 50.0));
        assert!(close(gpu_percent(2_000_000_000, 1.0) as f64, 100.0));
    }

    #[test]
    fn bytes_per_sec_uses_measured_elapsed() {
        assert!(close(bytes_per_sec(1000, 0.5), 2000.0));
        assert!(close(bytes_per_sec(0, 2.0), 0.0));
    }

    #[test]
    fn core_percent_is_busy_share_of_tick_delta() {
        // user 10 + system 10 busy, idle 80 => 20 %.
        assert!(close(
            core_percent([0, 0, 0, 0], [10, 10, 80, 0]) as f64,
            20.0
        ));
        // Nice ticks count as busy.
        assert!(close(
            core_percent([0, 0, 0, 0], [0, 0, 50, 50]) as f64,
            50.0
        ));
        // No ticks elapsed.
        assert!(close(core_percent([5, 5, 5, 5], [5, 5, 5, 5]) as f64, 0.0));
    }

    #[test]
    fn core_percent_handles_u32_wraparound() {
        // user counter wrapped from u32::MAX - 5 to 4: 10 user ticks, all busy.
        assert!(close(
            core_percent([u32::MAX - 5, 0, 0, 0], [4, 0, 0, 0]) as f64,
            100.0
        ));
    }

    #[test]
    fn plausible_temp_bounds() {
        assert!(!plausible_temp(9.9));
        assert!(plausible_temp(10.0));
        assert!(plausible_temp(130.0));
        assert!(!plausible_temp(130.1));
        assert!(!plausible_temp(f32::NAN));
    }

    #[test]
    fn average_temp_ignores_implausible_values() {
        assert_eq!(average_temp([50.0, 60.0, 5.0, 200.0]), Some(55.0));
        assert_eq!(average_temp([5.0, 200.0]), None);
        assert_eq!(average_temp(std::iter::empty()), None);
    }

    #[test]
    fn only_en_interfaces_are_physical() {
        assert!(physical_interface("en0"));
        assert!(physical_interface("en12"));
        assert!(!physical_interface("en"));
        assert!(!physical_interface("en0x"));
        assert!(!physical_interface("lo0"));
        assert!(!physical_interface("utun3"));
        assert!(!physical_interface("awdl0"));
    }

    #[test]
    fn parses_pid_from_io_user_client_creator() {
        assert_eq!(parse_pid_creator("pid 413, WindowServer"), Some(413));
        assert_eq!(parse_pid_creator("pid 7, a, b"), Some(7));
        assert_eq!(parse_pid_creator("WindowServer"), None);
        assert_eq!(parse_pid_creator("pid x, y"), None);
    }
}
