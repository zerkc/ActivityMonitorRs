//! Finds `.app` bundles in executable paths. Shared by grouping and icon lookup.

use crate::model::ProcessSample;

/// Returns the path prefix ending at the outermost `*.app` component.
pub fn outermost_bundle(path: &str) -> Option<&str> {
    let mut start = 0;
    for component in path.split('/') {
        let end = start + component.len();
        if component.len() > ".app".len() && component.ends_with(".app") {
            return Some(&path[..end]);
        }
        start = end + 1;
    }
    None
}

/// Bundle directory of the innermost `.app` that holds the executable, if any.
pub fn innermost_bundle(exe: &str) -> Option<&str> {
    const MARKER: &str = ".app/Contents/MacOS/";
    let at = exe.rfind(MARKER)?;
    Some(&exe[..at + ".app".len()])
}

/// Bundle whose icon represents a process: the innermost `.app` of its own executable.
pub fn process_bundle(process: &ProcessSample) -> Option<&str> {
    process.exe.as_deref().and_then(innermost_bundle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Usage;
    use std::sync::Arc;

    fn process(exe: Option<&str>) -> ProcessSample {
        ProcessSample {
            pid: 1,
            parent_pid: 0,
            responsible_pid: None,
            name: Arc::from("x"),
            exe: exe.map(Arc::from),
            is_app: false,
            usage: Usage::default(),
        }
    }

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
    fn process_icon_is_its_own_innermost_bundle() {
        let helper = "/Applications/Brave Browser.app/Contents/Frameworks/Brave Browser Framework.framework/Helpers/Brave Browser Helper (Renderer).app/Contents/MacOS/Brave Browser Helper (Renderer)";
        assert_eq!(
            process_bundle(&process(Some(helper))),
            Some(
                "/Applications/Brave Browser.app/Contents/Frameworks/Brave Browser Framework.framework/Helpers/Brave Browser Helper (Renderer).app"
            )
        );
    }

    #[test]
    fn process_without_bundle_has_no_icon_bundle() {
        assert_eq!(process_bundle(&process(Some("/usr/bin/yes"))), None);
        assert_eq!(process_bundle(&process(None)), None);
    }
}
