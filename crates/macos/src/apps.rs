//! Decides whether a process is a regular GUI app (Dock-visible).
//!
//! Two checks, both needed:
//! 1. `is_bundle_executable`: the executable sits directly in a bundle's `Contents/MacOS`. Static
//!    per path, so it is checked once per process. Plain command-line tools are never apps.
//! 2. `activation_policy`: the live `NSRunningApplication.activationPolicy`. Background services
//!    shipped as `.app` bundles (`UserNotificationCenter`, `sociallayerd`, ...) are not regular
//!    even when their Info.plist does not say so, so the static flags are not enough. The policy
//!    can change shortly after launch, so `processes.rs` re-reads it every few ticks.

use objc2::rc::autoreleasepool;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};

/// `NSApplicationActivationPolicyRegular`: a Dock-visible app.
const ACTIVATION_POLICY_REGULAR: isize = 0;

// AppKit provides `NSRunningApplication`; linking it makes the class available at run time.
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

/// True when `exe` is directly inside `<name>.app/Contents/MacOS/`. Helpers nested deeper (for
/// example `Frameworks/.../Helper.app/Contents/MacOS/Helper`) are judged by their own bundle.
pub fn is_bundle_executable(exe: &str) -> bool {
    let path = std::path::Path::new(exe);
    let Some(macos) = path.parent() else {
        return false;
    };
    let Some(contents) = macos.parent() else {
        return false;
    };
    let Some(bundle) = contents.parent() else {
        return false;
    };
    component(macos) == Some("MacOS")
        && component(contents) == Some("Contents")
        && component(bundle).is_some_and(|name| name.ends_with(".app"))
}

fn component(path: &std::path::Path) -> Option<&str> {
    path.file_name()?.to_str()
}

/// True for the Dock-visible policy. Any other policy (accessory, prohibited) is not an app.
pub fn is_regular_policy(policy: isize) -> bool {
    policy == ACTIVATION_POLICY_REGULAR
}

/// Live activation policy of `pid`, or `None` when AppKit does not know the process yet (for
/// example a process that has just been exec'd and not registered with Launch Services).
///
/// Works without a run loop: the query reads Launch Services state, not AppKit's main-thread
/// objects (checked with the `dump` example). Each call creates its own autorelease pool, so it
/// is safe on the sampler thread.
pub fn activation_policy(pid: i32) -> Option<isize> {
    autoreleasepool(|_| {
        // SAFETY: `runningApplicationWithProcessIdentifier:` takes a `pid_t` and returns an
        // autoreleased object or nil. The pool above keeps it alive for the calls that follow.
        unsafe {
            let app: *mut AnyObject = msg_send![
                class!(NSRunningApplication),
                runningApplicationWithProcessIdentifier: pid
            ];
            if app.is_null() {
                return None;
            }
            let policy: isize = msg_send![app, activationPolicy];
            Some(policy)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executable_directly_in_a_bundle_is_a_bundle_executable() {
        assert!(is_bundle_executable(
            "/Applications/Calculator.app/Contents/MacOS/Calculator"
        ));
        assert!(is_bundle_executable(
            "/System/Library/CoreServices/UserNotificationCenter.app/Contents/MacOS/UserNotificationCenter"
        ));
    }

    #[test]
    fn helpers_and_tools_are_not_bundle_executables() {
        // A tool inside a bundle but not in its MacOS directory.
        assert!(!is_bundle_executable(
            "/Applications/Brave Browser.app/Contents/Frameworks/Brave Framework.framework/Helpers/Brave Helper.app/Contents/MacOS/x/y"
        ));
        assert!(!is_bundle_executable("/usr/bin/ssh"));
        assert!(!is_bundle_executable("/opt/x/MacOS/tool"));
        assert!(!is_bundle_executable("/Applications/X.app/Contents/tool"));
        assert!(!is_bundle_executable("/Applications/X/Contents/MacOS/tool"));
        assert!(!is_bundle_executable(""));
    }

    #[test]
    fn only_the_regular_policy_is_an_app() {
        assert!(is_regular_policy(0));
        assert!(!is_regular_policy(1), "accessory: menu bar or background");
        assert!(!is_regular_policy(2), "prohibited: never shown");
        assert!(!is_regular_policy(-1));
    }
}
