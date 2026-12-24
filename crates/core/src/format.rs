//! Display formatting. Unavailable values render as an em dash `—`.

/// Byte count with 1024-based units: `512 B`, `312 MB`, `5.0 GB`.
const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

/// Byte count with 1024-based units: `512 B`, `312 MB`, `5.0 GB`.
pub fn bytes(value: u64) -> String {
    if value < 1024 {
        return format!("{value} B");
    }
    scaled(value as f64 / 1024.0, 1)
}

/// Throughput in bytes per second: `1.2 MB/s`, `0 KB/s`.
/// Anything below 0.05 KB/s (including negative or non-finite input) shows as `0 KB/s`.
pub fn rate(bytes_per_sec: f64) -> String {
    let kb = bytes_per_sec / 1024.0;
    if !kb.is_finite() || kb < 0.05 {
        return "0 KB/s".to_owned();
    }
    format!("{}/s", scaled(kb, 1))
}

/// Percent with one decimal: `12.3%`, or `—` when unavailable.
pub fn percent(value: Option<f32>) -> String {
    match value.filter(|v| v.is_finite()) {
        Some(v) => format!("{v:.1}%"),
        None => DASH.to_owned(),
    }
}

/// Degrees Celsius: `54 °C`, or `—` when unavailable.
pub fn temperature(value: Option<f32>) -> String {
    match value.filter(|v| v.is_finite()) {
        Some(v) => format!("{v:.0} °C"),
        None => DASH.to_owned(),
    }
}

/// Uptime as `d:hh:mm:ss` (days unpadded), like Windows: `1:02:03:04`.
pub fn duration(total_secs: u64) -> String {
    let days = total_secs / 86_400;
    let hours = (total_secs % 86_400) / 3_600;
    let minutes = (total_secs % 3_600) / 60;
    let seconds = total_secs % 60;
    format!("{days}:{hours:02}:{minutes:02}:{seconds:02}")
}

const DASH: &str = "—";

/// Scales `value` (already in units[`unit`]) up while it would need 1024 or more,
/// then rounds: whole numbers from 99.95 up, one decimal below.
fn scaled(mut value: f64, mut unit: usize) -> String {
    while value >= 1023.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    let number = if value >= 99.95 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    };
    format!("{number} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_uses_1024_based_units() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1023), "1023 B");
        assert_eq!(bytes(1536), "1.5 KB");
        assert_eq!(bytes(312 * 1024 * 1024), "312 MB");
        assert_eq!(bytes(5 * 1024 * 1024 * 1024), "5.0 GB");
    }

    #[test]
    fn rate_shows_kilobytes_per_second_when_idle() {
        assert_eq!(rate(0.0), "0 KB/s");
        assert_eq!(rate(-5.0), "0 KB/s");
        assert_eq!(rate(f64::NAN), "0 KB/s");
        assert_eq!(rate(1.2 * 1024.0 * 1024.0), "1.2 MB/s");
    }

    #[test]
    fn percent_formats_one_decimal_or_dash() {
        assert_eq!(percent(Some(12.34)), "12.3%");
        assert_eq!(percent(None), "—");
        assert_eq!(percent(Some(f32::NAN)), "—");
    }

    #[test]
    fn temperature_formats_whole_degrees_or_dash() {
        assert_eq!(temperature(Some(54.4)), "54 °C");
        assert_eq!(temperature(None), "—");
    }

    #[test]
    fn duration_is_d_hh_mm_ss() {
        assert_eq!(duration(0), "0:00:00:00");
        assert_eq!(duration(3723), "0:01:02:03");
        assert_eq!(duration(93_784), "1:02:03:04");
    }
}
