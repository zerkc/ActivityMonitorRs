//! User settings persisted across launches, as a plain `key=value` text file.
//!
//! The format is deliberately tiny (no serde): one `key=value` per line, unknown keys and
//! malformed lines are ignored, and a missing or unreadable file means the defaults.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::state::MemoryDisplay;

const MEMORY_DISPLAY_KEY: &str = "memory_display";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub memory_display: MemoryDisplay,
}

/// Reads the settings from `text`. Unknown keys, malformed lines and bad values are skipped, so
/// a damaged file falls back to the defaults for those settings instead of failing to start.
pub fn parse(text: &str) -> Settings {
    let mut settings = Settings::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() == MEMORY_DISPLAY_KEY
            && let Some(mode) = MemoryDisplay::parse(value.trim())
        {
            settings.memory_display = mode;
        }
    }
    settings
}

pub fn serialize(settings: &Settings) -> String {
    format!(
        "{MEMORY_DISPLAY_KEY}={}\n",
        settings.memory_display.as_str()
    )
}

/// Reads the settings file. A missing or unreadable file gives the defaults.
pub fn load(path: &Path) -> Settings {
    fs::read_to_string(path).map_or_else(|_| Settings::default(), |text| parse(&text))
}

/// Writes the settings file, creating its directory first. The caller decides what a failure
/// means; the app only loses the saved choice for the next launch.
pub fn save(path: &Path, settings: &Settings) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, serialize(settings))
}

/// `~/Library/Application Support/ActivityMonitorRs/settings`, or `None` without a `HOME`.
pub fn default_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("ActivityMonitorRs")
            .join("settings"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// A fresh directory under the system temp dir, so no test touches the user's real file.
    fn temp_dir(name: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "activity-monitor-{name}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn missing_or_corrupt_text_gives_the_defaults() {
        let default = Settings::default();
        assert_eq!(default.memory_display, MemoryDisplay::Percent);
        assert_eq!(parse(""), default);
        assert_eq!(parse("not a setting at all"), default);
        assert_eq!(parse("memory_display=bogus"), default);
        assert_eq!(parse("=used"), default);
    }

    #[test]
    fn parse_reads_memory_display_and_ignores_other_lines() {
        let text = "# written by hand\nunknown=value\n  memory_display = used  \n";
        assert_eq!(parse(text).memory_display, MemoryDisplay::Used);
    }

    #[test]
    fn serialize_then_parse_round_trips() {
        for memory_display in [MemoryDisplay::Percent, MemoryDisplay::Used] {
            let settings = Settings { memory_display };
            assert_eq!(parse(&serialize(&settings)), settings);
        }
    }

    #[test]
    fn save_then_load_round_trips_and_creates_the_directory() {
        let root = temp_dir("settings");
        let path = root.join("nested").join("settings");
        let settings = Settings {
            memory_display: MemoryDisplay::Used,
        };

        save(&path, &settings).expect("save creates the parent directory");

        assert_eq!(load(&path), settings);
        std::fs::remove_dir_all(&root).expect("remove the test's own temp directory");
    }

    #[test]
    fn load_of_a_missing_file_gives_the_defaults() {
        let path = temp_dir("absent").join("settings");
        assert_eq!(load(&path), Settings::default());
    }

    #[test]
    fn default_path_is_in_the_application_support_folder() {
        let path = default_path().expect("HOME is set in the test environment");
        assert!(
            path.ends_with("Library/Application Support/ActivityMonitorRs/settings"),
            "{}",
            path.display()
        );
    }
}
