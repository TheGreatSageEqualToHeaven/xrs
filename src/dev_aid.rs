//! The one gate every `XRS_*` screenshot and test aid reads through.
//!
//! An aid changes what the app shows, reads a local file, writes to the
//! account or opens a debugging port, so a build that ships to anyone else
//! must not honour any of them. [`aid`] and [`value`] answer `None` unless this
//! is a debug build or the opt-in `dev-aids` cargo feature is on, which keeps
//! `scripts\check.cmd` (a debug build) working unchanged. A release build
//! reads no `XRS_*` variable at all, so setting one cannot make it dump a
//! response, write a photo to the account or open a CDP port.

use std::ffi::OsString;

/// Whether this build honours `XRS_*` aids: debug builds and the opt-in
/// `dev-aids` feature do, a shipped build does not.
pub const fn enabled() -> bool {
    cfg!(debug_assertions) || cfg!(feature = "dev-aids")
}

/// The raw value of the aid `name`, or `None` when this build does not honour
/// aids or the variable is unset. An empty value is still `Some`, as it was
/// when the aid read the environment directly.
pub fn aid(name: &str) -> Option<OsString> {
    if !enabled() {
        return None;
    }
    std::env::var_os(name)
}

/// The UTF-8 value of the aid `name`, or `None` when this build does not
/// honour aids, the variable is unset or its value is not valid Unicode.
pub fn value(name: &str) -> Option<String> {
    if !enabled() {
        return None;
    }
    std::env::var(name).ok()
}

#[cfg(test)]
mod tests {
    use super::{aid, enabled, value};

    #[test]
    fn a_debug_build_honours_aids() {
        assert!(enabled(), "the gate test runs in a debug build");
        // The test process has no such variable, so the gate answers None for
        // the same reason the environment would.
        assert_eq!(aid("XRS_AID_GATE_SENTINEL"), None);
        assert_eq!(value("XRS_AID_GATE_SENTINEL"), None);
    }
}
