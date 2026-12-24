//! Fallback for processes the kernel will not describe to us (EPERM on
//! `proc_pid_rusage`): one setuid `/bin/ps` call per tick. Parsing is pure.

use std::process::Command;

/// One row of `ps -axo pid=,rss=,time=`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PsRow {
    pub pid: i32,
    /// Resident set size in KiB.
    pub rss_kib: u64,
    /// Cumulative CPU time in seconds (10 ms resolution).
    pub cpu_secs: f64,
}

/// Parses `[D-][[HH:]MM:]SS[.cc]`, e.g. `0:01.23`, `1234:56.78`, `1:02:03.45`, `2-03:04:05.06`.
pub fn parse_ps_time(text: &str) -> Option<f64> {
    let (days, clock) = match text.split_once('-') {
        Some((d, rest)) => (parse_digits(d)?, rest),
        None => (0.0, text),
    };
    let parts: Vec<&str> = clock.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let (last, earlier) = parts.split_last()?;
    let mut minutes_total = 0.0;
    for part in earlier {
        minutes_total = minutes_total * 60.0 + parse_digits(part)?;
    }
    let seconds = parse_seconds(last)?;
    Some(days * 86_400.0 + minutes_total * 60.0 + seconds)
}

/// Parses an unsigned integer made only of ASCII digits.
fn parse_digits(text: &str) -> Option<f64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Parses `SS` or `SS.cc`.
fn parse_seconds(text: &str) -> Option<f64> {
    match text.split_once('.') {
        Some((whole, frac)) => {
            if frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Some(parse_digits(whole)? + format!("0.{frac}").parse::<f64>().ok()?)
        }
        None => parse_digits(text),
    }
}

/// Parses the whole `ps` output, skipping malformed lines.
pub fn parse_ps_output(output: &str) -> Vec<PsRow> {
    output
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?.parse().ok()?;
            let rss_kib = fields.next()?.parse().ok()?;
            let cpu_secs = parse_ps_time(fields.next()?)?;
            if fields.next().is_some() {
                return None;
            }
            Some(PsRow {
                pid,
                rss_kib,
                cpu_secs,
            })
        })
        .collect()
}

/// Runs `/bin/ps` once for every process and parses the result.
/// Returns an empty list when the command cannot run; callers then report `None`.
pub fn read_all() -> Vec<PsRow> {
    match Command::new("/bin/ps")
        .args(["-axo", "pid=,rss=,time="])
        .output()
    {
        Ok(out) if out.status.success() => parse_ps_output(&String::from_utf8_lossy(&out.stdout)),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn parses_minutes_seconds_centiseconds() {
        assert!(close(parse_ps_time("0:01.23").unwrap(), 1.23));
        assert!(close(parse_ps_time("0:00.00").unwrap(), 0.0));
    }

    #[test]
    fn minutes_may_exceed_sixty() {
        assert!(close(parse_ps_time("1234:56.78").unwrap(), 74_096.78));
    }

    #[test]
    fn parses_hours_and_days() {
        assert!(close(parse_ps_time("1:02:03.45").unwrap(), 3_723.45));
        assert!(close(
            parse_ps_time("2-03:04:05.06").unwrap(),
            2.0 * 86_400.0 + 3.0 * 3_600.0 + 4.0 * 60.0 + 5.06
        ));
    }

    #[test]
    fn rejects_malformed_time() {
        assert_eq!(parse_ps_time(""), None);
        assert_eq!(parse_ps_time("abc"), None);
        assert_eq!(parse_ps_time("1:xx.00"), None);
        assert_eq!(parse_ps_time("1:00."), None);
        assert_eq!(parse_ps_time(":01"), None);
    }

    #[test]
    fn parses_ps_rows_and_skips_bad_lines() {
        let out = "    1  2048  0:01.50\n   42     0  0:00.00\nnot a row\n  7 x 0:00.10\n";
        let rows = parse_ps_output(out);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].pid, 1);
        assert_eq!(rows[0].rss_kib, 2048);
        assert!(close(rows[0].cpu_secs, 1.5));
        assert_eq!(rows[1].pid, 42);
        assert_eq!(rows[1].rss_kib, 0);
    }
}
