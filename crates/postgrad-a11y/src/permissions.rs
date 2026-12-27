// postgrad — derived from screenpipe (https://github.com/screenpipe/screenpipe); see LICENSE.md
//! macOS Accessibility (TCC) permission helpers.
//!
//! Reading another app's accessibility tree requires the user to grant this
//! process "Accessibility" in System Settings → Privacy & Security. On every
//! other platform these helpers compile but always report `false`.

/// Whether this process currently holds the macOS Accessibility permission.
///
/// Never prompts. Always `false` on non-macOS targets.
pub fn check_accessibility_permission() -> bool {
    #[cfg(target_os = "macos")]
    {
        cidre::ax::is_process_trusted()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Ask macOS for the Accessibility permission and return the current grant
/// status.
///
/// If the permission is not granted yet, macOS shows its system dialog
/// pointing the user at System Settings → Privacy & Security → Accessibility
/// (and lists this process there). The call does not wait for the user's
/// decision: it returns `false` until the grant exists, so poll
/// [`check_accessibility_permission`] afterwards. Always `false` on non-macOS
/// targets.
pub fn request_accessibility_permission() -> bool {
    #[cfg(target_os = "macos")]
    {
        cidre::ax::is_process_trusted_with_prompt(true)
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn permissions_are_never_granted_off_macos() {
        assert!(!check_accessibility_permission());
        assert!(!request_accessibility_permission());
    }
}
