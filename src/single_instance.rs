//! One xrs per desktop session: the first launch owns a named mutex and
//! publishes its window; a second launch raises that window and exits.
//!
//! The window marker lives in the data directory as one line, `pid hwnd`. A
//! second process only raises a handle whose owning process id matches the
//! published pid, so a stale marker or another app's window is never touched.
//! Screenshot and probe runs carry an XRS_ override and bypass the rule: they
//! must be able to open their own window while the person's app is running.
//! `XRS_INSTANCE` instead gives a test run its own named mutex and marker, so
//! its second launch still forwards to that run's own window.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::{paths, win32};

/// The session-local mutex name.
const MUTEX: &str = "Local\\xrs-shell-6f1d2c31";
/// How long a second launch waits for the first to publish its window.
const FOCUS_WAIT: Duration = Duration::from_secs(2);
/// Environment overrides that mark a run as a screenshot or probe.
const BYPASS: [&str; 8] = [
    "XRS_WINDOW_SIZE",
    "XRS_ROUTE",
    "XRS_FIXTURES",
    "XRS_DATA_DIR",
    "XRS_PROBE",
    "XRS_VIDEO_TEST",
    "XRS_SIGNED_OUT",
    "XRS_OFFLINE",
];

/// What a launch should do.
#[derive(Debug)]
pub enum Start {
    /// Keep running; the instance keeps the mutex alive when one was claimed.
    Run(Option<win32::Instance>),
    /// Another xrs is already up; its window was raised (or could not be).
    Focused,
}

/// Claims the single-instance slot, or raises the running window and forwards
/// `link` to it (the deep link this launch was opened with, if any).
pub fn claim(link: Option<&str>, forward_only: bool) -> Start {
    let names = current_names();
    if bypass(&names) {
        return Start::Run(None);
    }
    if let Some(instance) = win32::claim(&names.mutex) {
        if forward_only {
            log::warn!("the fixture activation needs its own running window");
            return Start::Focused;
        }
        return Start::Run(Some(instance));
    }
    if !focus_existing(link, &names.marker, !forward_only) {
        log::warn!("another xrs is running but its window was not found");
    }
    Start::Focused
}

fn bypass(names: &InstanceNames) -> bool {
    should_bypass(
        BYPASS
            .iter()
            .any(|name| crate::dev_aid::aid(name).is_some()),
        names.isolated,
    )
}

fn should_bypass(has_screenshot_aid: bool, isolated: bool) -> bool {
    has_screenshot_aid && !isolated
}

fn current_names() -> InstanceNames {
    instance_names(crate::dev_aid::value("XRS_INSTANCE").as_deref())
}

/// Whether this run uses its own mutex and window marker, not the user's.
pub(crate) fn isolated() -> bool {
    current_names().isolated
}

/// The `WM_COPYDATA` payload for a link: the UTF-8 bytes and a NUL terminator,
/// so the receiver can be robust against a payload without one.
pub fn encode_link(link: &str) -> Vec<u8> {
    let mut bytes = link.trim().as_bytes().to_vec();
    bytes.push(0);
    bytes
}

/// Reads a link payload: the text before the first NUL, as UTF-8, non-empty.
pub fn decode_link(payload: &[u8]) -> Option<String> {
    let end = payload.iter().position(|byte| *byte == 0)?;
    let text = std::str::from_utf8(&payload[..end]).ok()?.trim();
    (!text.is_empty() && text.len() <= 8 * 1024).then(|| text.to_owned())
}

/// Publishes this process's window once, so a later launch can raise it and
/// forward its link.
pub fn publish_once(window: &gpui::Window) {
    static PUBLISHED: AtomicBool = AtomicBool::new(false);
    let names = current_names();
    if PUBLISHED.swap(true, Ordering::Relaxed) {
        return;
    }
    let Some(hwnd) = win32::window_hwnd(window) else {
        log::warn!("could not read the window handle; a second launch cannot raise it");
        return;
    };
    // Install the link receiver before the marker appears, so a second launch
    // that finds the marker always finds a window that can accept its link.
    if !win32::subclass_links(hwnd) {
        log::warn!("could not install the link receiver; a second launch's link will be dropped");
    }
    if bypass(&names) {
        return;
    }
    let marker = paths::data_path(&names.marker);
    let text = format!("{} {hwnd}\n", std::process::id());
    if let Err(err) = std::fs::write(&marker, text) {
        log::warn!("could not publish the window marker: {err}");
    }
}

/// Reads the marker, verifies the window belongs to the published process and
/// raises it, waiting for a first launch that is still opening its window.
#[expect(
    clippy::disallowed_methods,
    reason = "the second launch polls for the first window, then exits"
)]
fn focus_existing(link: Option<&str>, marker: &str, raise: bool) -> bool {
    let deadline = Instant::now() + FOCUS_WAIT;
    while Instant::now() < deadline {
        if let Some((pid, hwnd)) = read_marker(marker)
            && win32::owner_pid(hwnd) == Some(pid)
        {
            // Windows can deny the foreground without invalidating the HWND.
            // In particular, a fixture on Desktop 2 can accept the link
            // without bringing any window over to Desktop 1.
            let raised = raise && win32::focus(hwnd);
            if raised {
                log::info!("raised the running xrs window (pid {pid})");
            }
            if let Some(link) = link {
                let accepted = win32::send_link(hwnd, &encode_link(link));
                if accepted {
                    log::info!("forwarded the deep link to the running window");
                }
                return accepted;
            }
            return raised;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// The published pid and window handle, when the marker parses.
fn read_marker(marker: &str) -> Option<(u32, isize)> {
    let bytes = paths::read_small(&paths::data_path(marker)).ok()?;
    parse_marker(std::str::from_utf8(&bytes).ok()?)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct InstanceNames {
    mutex: String,
    marker: String,
    isolated: bool,
}

fn instance_names(name: Option<&str>) -> InstanceNames {
    let name = name.map(str::trim).filter(|name| {
        !name.is_empty()
            && name.len() <= 40
            && name.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '-' | '_')
            })
    });
    match name {
        Some(name) => InstanceNames {
            mutex: format!("{MUTEX}-{name}"),
            marker: format!("window-{name}"),
            isolated: true,
        },
        None => InstanceNames {
            mutex: MUTEX.to_owned(),
            marker: String::from("window"),
            isolated: false,
        },
    }
}

/// Parses the one-line marker: a process id and a window handle.
fn parse_marker(text: &str) -> Option<(u32, isize)> {
    let mut parts = text.split_whitespace();
    let pid = parts.next()?.parse().ok()?;
    let hwnd = parts.next()?.parse().ok()?;
    Some((pid, hwnd))
}

#[cfg(test)]
mod tests {
    use super::{MUTEX, decode_link, encode_link, instance_names, parse_marker, should_bypass};

    #[test]
    fn a_named_instance_namespaces_its_mutex_and_copydata_marker() {
        let names = instance_names(Some(" r17-webview "));
        assert_eq!(names.mutex, format!("{MUTEX}-r17-webview"));
        assert_eq!(names.marker, "window-r17-webview");
        assert_ne!(names, instance_names(Some("another")));
    }

    #[test]
    fn invalid_instance_names_keep_the_default_single_instance_slot() {
        let default = instance_names(None);
        assert_eq!(default.mutex, MUTEX);
        assert_eq!(default.marker, "window");
        for invalid in [Some(""), Some("../escape"), Some("a name")] {
            assert_eq!(instance_names(invalid), default, "{invalid:?}");
        }
        let too_long = "a".repeat(41);
        assert_eq!(instance_names(Some(&too_long)), default);
    }

    #[test]
    fn a_named_instance_keeps_the_guard_enabled_with_screenshot_aids() {
        assert!(should_bypass(true, false));
        assert!(!should_bypass(true, true));
        assert!(!should_bypass(false, false));
    }

    #[test]
    fn the_window_marker_parses_a_pid_and_handle() {
        assert_eq!(parse_marker("4242 131074\n"), Some((4242, 131_074)));
        assert_eq!(parse_marker("4242"), None);
        assert_eq!(parse_marker(""), None);
        assert_eq!(parse_marker("not a handle"), None);
    }

    #[test]
    fn a_link_payload_round_trips_through_utf8_and_a_terminator() {
        let link = "https://x.com/ada/status/42?q=1";
        let bytes = encode_link(link);
        assert_eq!(bytes.last(), Some(&0));
        assert_eq!(decode_link(&bytes).as_deref(), Some(link));
        // Leading and trailing whitespace from a shell argument is trimmed.
        assert_eq!(
            decode_link(&encode_link("  /ada  ")).as_deref(),
            Some("/ada")
        );
    }

    #[test]
    fn a_payload_stops_at_its_first_terminator() {
        let mut bytes = b"https://x.com/ada\0trailing".to_vec();
        assert_eq!(decode_link(&bytes).as_deref(), Some("https://x.com/ada"));
        bytes = b"https://x.com/ada".to_vec();
        assert_eq!(
            decode_link(&bytes),
            None,
            "an unterminated payload is dropped"
        );
        assert_eq!(decode_link(b"\0"), None, "an empty payload is dropped");
        assert_eq!(
            decode_link(&[0xff, 0xfe, 0]),
            None,
            "invalid UTF-8 is dropped"
        );
    }
}
