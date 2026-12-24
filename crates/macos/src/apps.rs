//! Decides whether a process is a regular GUI app (Dock-visible).
//!
//! Method: the process executable lives in the innermost `*.app/Contents/MacOS/` bundle, and
//! that bundle's `Info.plist` does not set `LSUIElement` or `LSBackgroundOnly`. This is static
//! per executable, so it needs no run loop, works from any thread, and is fresh because
//! every launch is a new pid (see `processes.rs`).

/// Regular GUI app from the bundle's `LSUIElement` and `LSBackgroundOnly` flags.
pub fn is_regular_app(ui_element: bool, background_only: bool) -> bool {
    !ui_element && !background_only
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_element_and_background_only_are_not_regular_apps() {
        assert!(is_regular_app(false, false));
        assert!(!is_regular_app(true, false));
        assert!(!is_regular_app(false, true));
    }
}
