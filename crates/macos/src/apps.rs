//! Decides whether a process is a regular GUI app (Dock-visible).
//!
//! Method: the process executable lives in the innermost `*.app/Contents/MacOS/` bundle, and
//! that bundle's `Info.plist` does not set `LSUIElement` or `LSBackgroundOnly`. This is static
//! per executable, so it needs no run loop, works from any thread, and is fresh because
//! every launch is a new pid (see `processes.rs`).

/// Bundle directory of the innermost `.app` that holds the executable, if any.
pub fn innermost_bundle(exe: &str) -> Option<&str> {
    const MARKER: &str = ".app/Contents/MacOS/";
    let at = exe.rfind(MARKER)?;
    Some(&exe[..at + ".app".len()])
}

/// Regular GUI app from the bundle's `LSUIElement` and `LSBackgroundOnly` flags.
pub fn is_regular_app(ui_element: bool, background_only: bool) -> bool {
    !ui_element && !background_only
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_innermost_bundle_of_a_helper() {
        let exe = "/Applications/Brave Browser.app/Contents/Frameworks/Brave Browser Framework.framework/Helpers/Brave Browser Helper.app/Contents/MacOS/Brave Browser Helper";
        assert_eq!(
            innermost_bundle(exe),
            Some(
                "/Applications/Brave Browser.app/Contents/Frameworks/Brave Browser Framework.framework/Helpers/Brave Browser Helper.app"
            )
        );
    }

    #[test]
    fn finds_the_bundle_of_a_main_executable() {
        assert_eq!(
            innermost_bundle("/System/Applications/Calculator.app/Contents/MacOS/Calculator"),
            Some("/System/Applications/Calculator.app")
        );
    }

    #[test]
    fn plain_binaries_have_no_bundle() {
        assert_eq!(innermost_bundle("/usr/bin/yes"), None);
        assert_eq!(innermost_bundle("/Applications/Thing.app/Helper"), None);
    }

    #[test]
    fn ui_element_and_background_only_are_not_regular_apps() {
        assert!(is_regular_app(false, false));
        assert!(!is_regular_app(true, false));
        assert!(!is_regular_app(false, true));
    }
}
