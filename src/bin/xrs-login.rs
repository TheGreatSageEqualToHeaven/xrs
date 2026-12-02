//! Standalone `WebView2` sign-in helper for xrs.
//!
//! Opens a small tao window with a dedicated `WebView2` profile, lets the user finish
//! x.com's login flow (2FA included, it is a real browser flow), and writes exactly
//! one line of JSON to stdout once both the `auth_token` and `ct0` cookies exist:
//!
//! ```text
//! {"auth_token":"...","ct0":"...","twid":"...","extra_cookies":[["name","value"]],"user_agent":"..."}
//! ```
//!
//! That line is shaped like `xrs::data::Session` (serde). This binary links none of the
//! xrs modules: `xrs::auth::run_login_flow` spawns it and parses its stdout, so it has
//! to work even while the GPUI app owns the main thread and the COM apartment.
//!
//! Exit codes:
//! - 0: a session was written to stdout
//! - 1: internal error, logged to stderr
//! - 2: the window was closed before signing in
//!
//! `--logout` deletes the dedicated `WebView2` profile folder (inside the app's
//! data directory) instead of signing in.
//!
//! `--open <url>` opens one x.com page in a normal window on the same signed-in
//! profile, for flows the app hands to the real web client (Messages, Grok and
//! Calls, a settings row, the report flow, a profile's creator subscription
//! page). Each copy of this helper keeps **one** such window: while it is up,
//! a later `--open` hands its URL to the running window through `WM_COPYDATA`
//! and exits, so the app never stacks web windows.
//!
//! The app also names how the window should open: its theme (`--theme`, x.com's
//! `night_mode` value, painted as the window's own background so the first
//! frame is already dark), the rectangle to centre over and its scale
//! (`--over`, `--scale`) and its virtual desktop (`--desktop`). The window's
//! title follows the page (`document.title`), Alt+Left/Right step back and
//! forward through `WebView2`'s own accelerator keys, and a link to another
//! site leaves for the system browser instead of loading here. `XRS_DESKTOP=<n>`
//! (inherited from the app) still moves it to that virtual desktop. It never
//! reads the cookie jar and exits when the window closes, or with the app that
//! opened it (the app keeps it in a job object).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[path = "../dev_aid.rs"]
mod dev_aid;

use anyhow::Context;
use parking_lot::Mutex;
use serde::Serialize;
use tao::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::platform::windows::{WindowBuilderExtWindows as _, WindowExtWindows as _};
use tao::window::{Theme, WindowBuilder};
use wry::{
    NewWindowResponse, RGBA, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows as _,
};

const LOGIN_URL: &str = "https://x.com/i/flow/login";
const WINDOW_TITLE: &str = "Log in to X";
const POLL_INTERVAL: Duration = Duration::from_millis(500);
const CANCELLED_CODE: u8 = 2;

/// Windows device names, which no file may be called whatever extension it
/// carries ("con.txt" opens the console redirection device, not a file).
const RESERVED_STEMS: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Longest suggested name kept. A download is named after the page's link, so
/// a crafted one could be far longer than any filesystem wants; 120 characters
/// leaves room for the folder and the " (2)" a second copy gets.
const MAX_DOWNLOAD_CHARS: usize = 120;

fn download_path(downloads: &Path, suggested: &str, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let name = safe_download_name(suggested);
    let original = downloads.join(&name);
    if !exists(&original) {
        return original;
    }
    let path = Path::new(&name);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("download");
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map_or_else(String::new, |extension| format!(".{extension}"));
    (2u32..=u32::MAX)
        .map(|index| downloads.join(format!("{stem} ({index}){extension}")))
        .find(|candidate| !exists(candidate))
        .unwrap_or_else(|| downloads.join("download"))
}

/// The leaf a suggested name may be saved under: no path, no character Windows
/// refuses, no device name, and no more than [`MAX_DOWNLOAD_CHARS`] characters.
fn safe_download_name(suggested: &str) -> String {
    let leaf = suggested.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = leaf
        .chars()
        .map(|ch| {
            if ch.is_control() || "<>:\"|?*".contains(ch) {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let name = name.trim_matches([' ', '.']);
    let name = if name.is_empty() { "download" } else { name };
    capped(escaped_device_name(name))
}

/// Prefixes a device name with `_`, which makes it an ordinary name Windows
/// accepts. The check reads the part before the first dot, as Windows does.
fn escaped_device_name(name: &str) -> String {
    let base = name
        .trim_start_matches('.')
        .split('.')
        .next()
        .unwrap_or_default();
    if RESERVED_STEMS
        .iter()
        .any(|stem| stem.eq_ignore_ascii_case(base))
    {
        format!("_{name}")
    } else {
        name.to_owned()
    }
}

/// Caps a name at [`MAX_DOWNLOAD_CHARS`] characters, keeping its extension.
fn capped(name: String) -> String {
    if name.chars().count() <= MAX_DOWNLOAD_CHARS {
        return name;
    }
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name.as_str(), String::new()),
    };
    let extension = if extension.chars().count() < MAX_DOWNLOAD_CHARS {
        extension
    } else {
        String::new()
    };
    let room = MAX_DOWNLOAD_CHARS - extension.chars().count();
    let stem: String = stem.chars().take(room).collect();
    let stem = stem.trim_end_matches([' ', '.']);
    let stem = if stem.is_empty() { "download" } else { stem };
    format!("{stem}{extension}")
}

fn helper_text_scale() -> f64 {
    text_scale_from_percent(dev_aid::value("XRS_TEXT_SCALE").as_deref())
}

fn text_scale_from_percent(percent: Option<&str>) -> f64 {
    f64::from(
        percent
            .and_then(|percent| percent.trim().parse::<u32>().ok())
            .unwrap_or(100)
            .clamp(100, 225),
    ) / 100.0
}

fn text_scale_script() -> String {
    format!("window.__xrsTextScale={:.2};", helper_text_scale())
}

#[cfg(test)]
mod download_path_tests {
    #[test]
    fn the_helper_text_scale_uses_the_windows_aid_range() {
        assert_eq!(super::text_scale_from_percent(None), 1.0);
        assert_eq!(super::text_scale_from_percent(Some("125")), 1.25);
        assert_eq!(super::text_scale_from_percent(Some("bad")), 1.0);
        assert_eq!(super::text_scale_from_percent(Some("80")), 1.0);
        assert_eq!(super::text_scale_from_percent(Some("300")), 2.25);
        assert!(super::FIND_SCRIPT.contains("window.__xrsTextScale"));
        assert!(super::APP_OFFER_SCRIPT.contains("window.__xrsTextScale"));
        assert!(super::notice_script_with_contrast("test", false).contains("Math.round(14*scale)"));
    }

    #[test]
    fn download_path_is_sanitized_and_stays_inside_downloads() {
        let downloads = std::path::Path::new(r"C:\Users\test\Downloads");
        assert_eq!(
            super::download_path(downloads, r"..\..\video:one?.mp4", |_| false),
            downloads.join("video_one_.mp4")
        );
    }

    #[test]
    fn a_windows_device_name_is_prefixed_so_the_file_can_be_created() {
        let downloads = std::path::Path::new(r"C:\Users\test\Downloads");
        for (suggested, expected) in [
            ("CON", "_CON"),
            ("con.txt", "_con.txt"),
            ("COM1.mp4", "_COM1.mp4"),
            ("Lpt9.tar.gz", "_Lpt9.tar.gz"),
            ("nul", "_nul"),
            ("aux.", "_aux"),
        ] {
            assert_eq!(
                super::download_path(downloads, suggested, |_| false),
                downloads.join(expected),
                "{suggested}"
            );
        }
        // Only a whole device name is escaped: these are ordinary names.
        for suggested in ["console.mp4", "com10.txt", "connect", "lp.txt"] {
            assert_eq!(
                super::download_path(downloads, suggested, |_| false),
                downloads.join(suggested),
                "{suggested}"
            );
        }
    }

    #[test]
    fn a_long_suggested_name_is_capped_and_keeps_its_extension() {
        let downloads = std::path::Path::new(r"C:\Users\test\Downloads");
        let long = format!("{}.mp4", "a".repeat(300));
        let name = super::download_path(downloads, &long, |_| false);
        let name = name
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        assert_eq!(name.chars().count(), 120);
        assert_eq!(
            name.rsplit_once('.').map(|(_, ext)| ext),
            Some("mp4"),
            "{name}"
        );
        assert!(name.starts_with("aaa"), "{name}");
    }
}
/// Title of the `--open` window: the app it is showing, not the page's own.
const OPEN_TITLE: &str = "X";

/// Reads the `WebView2`'s own user agent. It is never overridden: a spoofed UA that
/// disagrees with the client-hint headers is a bot signal that makes X refuse the login.
const USER_AGENT_SCRIPT: &str = "navigator.userAgent";

/// Cheap, asynchronous sign-in probe. `twid` is a script-visible cookie that only
/// exists for a signed-in account; reaching `/home` is the fallback signal.
const SIGNED_IN_SCRIPT: &str =
    "document.cookie.split('; ').some(c => c.startsWith('twid=')) || location.pathname === '/home'";

/// One line of stdout, serde-compatible with `xrs::data::Session`.
#[derive(Serialize)]
struct OutSession<'a> {
    auth_token: &'a str,
    ct0: &'a str,
    twid: Option<&'a str>,
    extra_cookies: &'a [(String, String)],
    user_agent: Option<&'a str>,
}

/// Credentials read out of the cookie jar.
struct Harvest {
    auth_token: String,
    ct0: String,
    twid: Option<String>,
    extra_cookies: Vec<(String, String)>,
    user_agent: Option<String>,
}

/// What the event loop produced before it stopped.
enum Outcome {
    /// Both cookies were present; the session is ready to print.
    Captured(Harvest),
    /// The window was closed first.
    Cancelled,
}

fn main() -> ExitCode {
    // Errors are logged to stderr, which the parent captures and reports.
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn"))
        .try_init();

    let mut args = std::env::args().skip(1);
    let mut open_url: Option<String> = None;
    let mut clear_profile = false;
    let mut session_stdin = false;
    let mut session_push = false;
    let mut close_window = false;
    let mut app_exe: Option<PathBuf> = None;
    let mut status: Option<PathBuf> = None;
    let mut placement = OpenPlacement::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--logout" => clear_profile = true,
            "--session-stdin" => session_stdin = true,
            "--session-push" => session_push = true,
            "--close-window" => close_window = true,
            "--app" => app_exe = args.next().map(PathBuf::from),
            "--status" => status = args.next().map(PathBuf::from),
            "--open" => open_url = args.next(),
            "--theme" => placement.theme = args.next().and_then(|v| v.parse().ok()),
            "--over" => placement.over = args.next().and_then(|v| parse_rect(&v)),
            "--scale" => placement.scale = args.next().and_then(|v| v.parse().ok()),
            "--zoom" => placement.zoom = args.next().and_then(|v| v.parse().ok()),
            "--desktop" => placement.desktop = args.next().and_then(|v| v.parse().ok()),
            _ => {}
        }
    }

    // The status file is written once the window closes, so only the app's
    // own directory may name it; a caller-chosen path is dropped here.
    let status = status.filter(|path| {
        let allowed = status_allowed(path);
        if !allowed {
            log::warn!("ignoring a --status file outside the app's data directory");
        }
        allowed
    });

    if clear_profile {
        return match logout() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                log::error!("failed to clear the WebView2 profile: {err:#}");
                ExitCode::FAILURE
            }
        };
    }

    // The app's session changed: hand the new cookies to the window that is
    // open (a re-login), or close it when the account changed or went away.
    if session_push || close_window {
        return hand_over_session(session_push, close_window);
    }

    if let Some(url) = open_url {
        // The app hands its session over stdin, never the command line; the
        // window uses it only if x.com shows its sign-in flow.
        let session = session_stdin.then(read_session).flatten();
        return match open_page(&url, &placement, session, status, app_exe) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                log::error!("failed to open {}: {err:#}", redact_url(&url));
                ExitCode::FAILURE
            }
        };
    }

    // A theme with no page is the app saying the person switched theme: hand
    // it to the window that is already open and never sign in or open one.
    if let Some(theme) = placement.theme {
        retint(theme);
        return ExitCode::SUCCESS;
    }

    match run() {
        Ok(Outcome::Captured(harvest)) => match emit_session(&harvest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                log::error!("failed to write the session to stdout: {err}");
                ExitCode::FAILURE
            }
        },
        Ok(Outcome::Cancelled) => ExitCode::from(CANCELLED_CODE),
        Err(err) => {
            log::error!("sign-in helper failed: {err:#}");
            ExitCode::FAILURE
        }
    }
}

/// Reads the session the app wrote to stdin: one JSON line, then EOF.
///
/// A window that is only forwarding a page never looks at it, and nothing here
/// is ever logged.
fn read_session() -> Option<WebSession> {
    use std::io::BufRead as _;
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line).ok()?;
    serde_json::from_str(line.trim()).ok()
}

/// Asks the app to open `url`: launching it again is its deep-link path, so
/// the running window is raised by `WM_COPYDATA` and lands on that route.
fn spawn_in_app(app: Option<&Path>, url: &str) {
    if !app_link_allowed(url) {
        log::warn!("not handing {} to the app", redact_url(url));
        return;
    }
    let Some(app) = app else {
        log::warn!(
            "the app's path was not handed over; cannot open {} in xrs",
            redact_url(url)
        );
        return;
    };
    match std::process::Command::new(app).arg(url).spawn() {
        Ok(_) => log::debug!("asked the app to open {}", redact_url(url)),
        Err(err) => log::warn!("could not ask the app to open {}: {err}", redact_url(url)),
    }
}

/// Whether the page on screen may be handed to the app: an https x.com
/// address, and never one whose leading `-` would read as a switch on the
/// app's command line.
fn app_link_allowed(url: &str) -> bool {
    !url.starts_with('-')
        && address(url).is_some_and(|address| address.https && is_x_host(&address.host))
}

/// Answers the app's session-change calls: push the new cookies to the open
/// window, or close it. Neither ever opens or signs in to anything.
fn hand_over_session(session_push: bool, close_window: bool) -> ExitCode {
    if session_push {
        let Some(session) = read_session() else {
            log::warn!("no session arrived on stdin to push");
            return ExitCode::FAILURE;
        };
        if push_session_to_window(session) {
            log::debug!("handed the app's new session to the web window");
        }
        return ExitCode::SUCCESS;
    }
    if close_window {
        let names = win::OpenNames::of_exe(&data_dir());
        if win::forward(win::Request::Close, &names.marker, THEME_FORWARD_WAIT) {
            log::debug!("closed the running web window");
        }
    }
    ExitCode::SUCCESS
}

/// Hands the app's new cookies to the window that is open, the same way the
/// spawn-time restore does; false when no window answered.
fn push_session_to_window(session: WebSession) -> bool {
    let names = win::OpenNames::of_exe(&data_dir());
    win::forward(
        win::Request::Session(session),
        &names.marker,
        THEME_FORWARD_WAIT,
    )
}

/// `%LOCALAPPDATA%\xrs\webview`: the dedicated `WebView2` profile.
///
/// Persisting it keeps the session between runs and keeps xrs cookies out of
/// the user's Edge profile.
#[expect(
    clippy::disallowed_methods,
    reason = "a machine with no per-user profile cannot run the helper at all"
)]
fn data_dir() -> PathBuf {
    if let Some(dir) = data_dir_for(
        dev_aid::aid("XRS_WEBVIEW_DATA_DIR").filter(|dir| !dir.is_empty()),
        std::env::var_os("LOCALAPPDATA").filter(|dir| !dir.is_empty()),
    ) {
        return dir;
    }
    // The profile holds this window's xrs cookies; a temp folder is shared
    // with every process on the machine, so the helper refuses to start
    // rather than write there.
    log::error!("LOCALAPPDATA is not set; refusing to keep the web profile in the temp folder");
    std::process::exit(1);
}

fn runtime_lookup_fault_requested() -> bool {
    runtime_lookup_fault(dev_aid::value("XRS_TEST_WEBVIEW2_RUNTIME_MISSING").as_deref())
}

fn runtime_lookup_fault(value: Option<&str>) -> bool {
    value.is_some_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes"
        )
    })
}

fn data_dir_for(
    override_dir: Option<std::ffi::OsString>,
    local_app_data: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    if let Some(path) = override_dir {
        return Some(PathBuf::from(path));
    }
    local_app_data.map(|local| PathBuf::from(local).join("xrs").join("webview"))
}

/// The app's data directories: `XRS_DATA_DIR` when a screenshot run set one,
/// and the per-user `%LOCALAPPDATA%\xrs` the app uses otherwise.
///
/// Both name small files the app and this helper exchange (the status file the
/// app reads back), and the `WebView2` profile nests one level below them.
fn data_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(dir) = dev_aid::aid("XRS_DATA_DIR").filter(|dir| !dir.is_empty()) {
        roots.push(PathBuf::from(dir));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|dir| !dir.is_empty()) {
        let default = PathBuf::from(local).join("xrs");
        if !roots.contains(&default) {
            roots.push(default);
        }
    }
    roots
}

/// Whether a `--status` path may be written: it must sit inside one of the
/// app's data directories, where the app reads it back.
fn status_allowed(path: &Path) -> bool {
    data_roots().iter().any(|root| path_within(path, root))
}

/// Whether `path` is a child of `root`, compared as text: both are made
/// absolute and lowercased, `.` and `..` are resolved, and a path that climbs
/// above its own root is refused. Lowercasing matches Windows file names.
fn path_within(path: &Path, root: &Path) -> bool {
    let (Some(path), Some(root)) = (folded_components(path), folded_components(root)) else {
        return false;
    };
    path.len() > root.len() && path.starts_with(&root)
}

/// `path`'s components, lowercased, with `.` dropped and `..` popping one
/// normal name; `None` for a relative path or one that climbs out of its root.
fn folded_components(path: &Path) -> Option<Vec<String>> {
    let mut parts: Vec<String> = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => {
                parts.push(prefix.as_os_str().to_string_lossy().to_ascii_lowercase());
            }
            // The root is a separator, not a name: kept as an empty part so
            // `..` can never pop it.
            Component::RootDir => parts.push(String::new()),
            Component::CurDir => {}
            Component::ParentDir => {
                if parts.last().is_none_or(String::is_empty) {
                    return None;
                }
                parts.pop();
            }
            Component::Normal(name) => parts.push(name.to_string_lossy().to_ascii_lowercase()),
        }
    }
    // Only a drive or share path is absolute enough to compare.
    let absolute = path
        .components()
        .next()
        .is_some_and(|first| matches!(first, Component::Prefix(_)));
    (absolute && path.has_root()).then_some(parts)
}

/// Whether `dir` is the `WebView2` profile this helper may delete: a folder
/// named `webview` directly inside one of the app's data directories.
///
/// `XRS_WEBVIEW_DATA_DIR` may move a test run's profile, but it can never aim
/// `--logout` at an unrelated folder.
fn is_webview_profile(dir: &Path, root: &Path) -> bool {
    let (Some(dir), Some(root)) = (folded_components(dir), folded_components(root)) else {
        return false;
    };
    dir.len() == root.len() + 1
        && dir.last().is_some_and(|name| name == "webview")
        && dir.starts_with(&root)
}

/// Deletes the dedicated `WebView2` profile folder.
fn logout() -> anyhow::Result<()> {
    let dir = data_dir();
    let allowed = data_roots()
        .iter()
        .any(|root| is_webview_profile(&dir, root));
    if !allowed {
        anyhow::bail!(
            "refusing to delete {}: not the WebView2 profile folder inside the app's data directory",
            dir.display()
        );
    }
    if !dir.exists() {
        return Ok(());
    }
    std::fs::remove_dir_all(&dir).with_context(|| format!("failed to remove {}", dir.display()))
}

#[cfg(test)]
mod path_tests {
    use super::{folded_components, is_webview_profile, path_within};
    use std::path::Path;

    const ROOT: &str = r"C:\Users\me\AppData\Local\xrs";

    #[test]
    fn only_a_child_of_the_data_directory_is_within_it() {
        let root = Path::new(ROOT);
        assert!(path_within(&root.join("web-window-last-page"), root));
        assert!(!path_within(root, root), "the directory is not a file");
        assert!(!path_within(
            Path::new(r"C:\Users\me\AppData\Local\xrs2\file"),
            root
        ));
        assert!(!path_within(
            Path::new(r"C:\Users\me\AppData\Local\xrs\..\evil"),
            root
        ));
        assert!(!path_within(Path::new("status.txt"), root));
        assert!(!path_within(Path::new(r"\status.txt"), root));
        assert!(!path_within(Path::new(r"D:\xrs\status.txt"), root));
    }

    #[test]
    fn windows_file_names_compare_without_case() {
        assert!(path_within(
            Path::new(r"c:\users\ME\appdata\local\XRS\open-window-1.rect"),
            Path::new(ROOT)
        ));
    }

    #[test]
    fn a_dot_dot_above_the_root_is_not_resolved() {
        assert_eq!(folded_components(Path::new(r"C:\..\xrs")), None);
        assert_eq!(folded_components(Path::new(r"..\xrs")), None);
    }

    #[test]
    fn only_the_webview_folder_one_level_down_may_be_deleted() {
        let root = Path::new(ROOT);
        assert!(is_webview_profile(&root.join("webview"), root));
        assert!(is_webview_profile(&root.join("WebView"), root));
        assert!(!is_webview_profile(root, root));
        assert!(!is_webview_profile(&root.join("logs"), root));
        assert!(!is_webview_profile(
            &root.join("webview").join("cache"),
            root
        ));
        assert!(!is_webview_profile(
            Path::new(r"D:\somewhere\webview"),
            root
        ));
        assert!(!is_webview_profile(
            Path::new(r"C:\Users\me\AppData\Local\webview"),
            root
        ));
    }
}

/// An absolute http(s) URL split into the parts the classifier needs.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Address {
    /// Whether the scheme is https; plain http counts as leaving, because the
    /// signed-in window only shows X's https pages.
    https: bool,
    /// The host without a port, without any `user@` prefix and lowercased,
    /// so two spellings of one host compare equal.
    host: String,
}

/// Splits `url` into its scheme and host; `None` for anything but http(s).
fn address(url: &str) -> Option<Address> {
    let url = url.trim();
    // A backslash, a control character or any inner whitespace is refused
    // outright: the webview and Windows do not agree on where such an address
    // ends (`https://evil.example\@x.com` is evil.example to a browser and
    // x.com to a naive split), so it never names a page this window may show.
    if url
        .chars()
        .any(|ch| ch == '\\' || ch.is_control() || ch.is_whitespace())
    {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    let https = match scheme.to_ascii_lowercase().as_str() {
        "https" => true,
        "http" => false,
        _ => return None,
    };
    // The authority ends at the first path, query or fragment marker.
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = match authority.strip_prefix('[') {
        // A bracketed IPv6 literal is never one of X's hosts.
        Some(rest) => rest.split_once(']').map(|(host, _)| host)?,
        None => authority.split(':').next()?,
    };
    (!host.is_empty()).then_some(Address {
        https,
        host: host.to_ascii_lowercase(),
    })
}

/// A URL reduced to the parts that may be logged: scheme, host and path.
///
/// A query or a fragment carries tokens (a `redirect_after_login`, a share
/// code) and userinfo is a password when it is there, so neither ever reaches
/// the log; an address with no authority keeps only its scheme.
fn redact_url(url: &str) -> String {
    let url = url.trim();
    let Some((scheme, rest)) = url.split_once("://") else {
        let scheme = url.split(':').next().unwrap_or_default();
        return if scheme.is_empty() {
            String::new()
        } else {
            format!("{scheme}:")
        };
    };
    let raw_authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = raw_authority
        .rsplit_once('@')
        .map_or(raw_authority, |(_, host)| host);
    let path = rest
        .get(raw_authority.len()..)
        .unwrap_or_default()
        .split(['?', '#'])
        .next()
        .unwrap_or_default();
    format!("{scheme}://{authority}{path}")
}

/// Most requests a window keeps queued for its event loop; beyond this the
/// oldest is dropped so a flood cannot grow the queue without bound.
const MAX_QUEUED_REQUESTS: usize = 32;

/// Pushes `request` onto the window's queue, dropping the oldest when it is
/// full; true when one was dropped.
fn queue_request(queue: &mut Vec<win::Request>, request: win::Request) -> bool {
    let dropped = queue.len() >= MAX_QUEUED_REQUESTS;
    if dropped {
        queue.remove(0);
    }
    queue.push(request);
    dropped
}

/// The two binaries that may legitimately forward a request to the open
/// window: the app itself, and another copy of this helper.
const SENDER_IMAGES: [&str; 2] = ["xrs.exe", "xrs-login.exe"];

/// Whether a `WM_COPYDATA` request came from a process whose image is one of
/// ours, in this executable's own directory.
///
/// The path Windows reports is the image the process was started from, so a
/// copy planted in another folder (or another program that sends the same
/// payload) never matches. Both paths are compared case-insensitively, as
/// Windows file names are.
fn sender_is_ours(sender: &str, ours: &str) -> bool {
    let sender = Path::new(sender);
    let ours = Path::new(ours);
    let Some(name) = sender.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    if !SENDER_IMAGES
        .iter()
        .any(|image| image.eq_ignore_ascii_case(name))
    {
        return false;
    }
    match (sender.parent(), ours.parent()) {
        (Some(sender_dir), Some(our_dir)) => sender_dir
            .to_string_lossy()
            .eq_ignore_ascii_case(&our_dir.to_string_lossy()),
        _ => false,
    }
}

/// `path` as Windows sees it, so the two spellings one executable can have
/// (`C:\Apps\xrs.exe` and `\\?\C:\Apps\xrs.exe`) compare equal.
fn resolved_image(path: &Path) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .display()
        .to_string()
}

/// Whether the sender of the message on `sender` is one of ours; `None` when
/// the handle does not name a window a process image can be read from.
fn sender_allowed(sender: isize, image: impl Fn(isize) -> Option<String>) -> bool {
    if sender == 0 {
        return false;
    }
    let Some(sender) = image(sender) else {
        return false;
    };
    let Ok(ours) = std::env::current_exe() else {
        return false;
    };
    sender_is_ours(&resolved_image(Path::new(&sender)), &resolved_image(&ours))
}

/// Whether `host` is one of the client's own page hosts: x.com and the
/// www/mobile names it is served under, plus the twitter.com alias x.com's
/// links still use. X's other hosts (help.x.com, api.x.com, t.co) are other
/// sites, and the window leaves for the browser to show them.
fn is_x_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    matches!(
        host.as_str(),
        "x.com"
            | "www.x.com"
            | "mobile.x.com"
            | "twitter.com"
            | "www.twitter.com"
            | "mobile.twitter.com"
    )
}

/// Single-segment pages xrs draws itself. A link inside the web window to one
/// of these (or to a profile, a post, search or settings, matched below) gets
/// the app-offer chip; anything else — chat, Grok, Calls, Premium, a Space, a
/// creator tool, another site — stays in the window.
const NATIVE_PAGES: [&str; 7] = [
    "home",
    "explore",
    "notifications",
    "bookmarks",
    "lists",
    "communities",
    "search",
];

/// Single-segment paths that look like handles but are x.com's own pages, not
/// accounts; a link to one is not offered to the app.
const NOT_HANDLES: [&str; 13] = [
    "i", "login", "signup", "tos", "privacy", "about", "download", "jobs", "help",
    // x.com's web-only destinations: they stay in the window.
    "messages", "premium", "grok", "calls",
];

/// Whether `segment` can be an account handle (letters, digits and `_`).
fn is_handle(segment: &str) -> bool {
    !segment.is_empty()
        && segment.len() <= 15
        && segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The page xrs draws that \`url\` names, as a URL its deep link can parse.
///
/// A profile, a post, search and the other pages the app has are offered as a
/// jump to the app; \`None\` for X's web-only surfaces (chat, Grok, Calls,
/// Premium, Spaces, creator tools) and for anything off x.com, which stay in
/// the window. The modern \`/i/web/status/<id>\` post link is rewritten to the
/// \`/status/<id>\` form the app's own parser accepts.
fn native_page_target(url: &str) -> Option<String> {
    let address = address(url)?;
    if !address.https || !is_x_host(&address.host) {
        return None;
    }
    let rest = url.trim().split_once("://")?.1;
    let (_, after_host) = rest.split_once('/')?;
    let path = after_host
        .split_once('?')
        .map_or(after_host, |(path, _)| path);
    let path = path.split('#').next().unwrap_or(path);
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if let ["i", "web", "status", id] = segments.as_slice() {
        return (!id.is_empty()).then(|| format!("https://x.com/status/{id}"));
    }
    let native = match segments.as_slice() {
        [page] if NATIVE_PAGES.contains(page) => true,
        [page, ..] if *page == "settings" || *page == "compose" => true,
        ["i", page] if *page == "connect_people" || *page == "history" => true,
        ["i", section, id] if matches!(*section, "lists" | "communities") => !id.is_empty(),
        ["status", id] => !id.is_empty(),
        [handle, "status", id] => is_handle(handle) && !id.is_empty(),
        // A single segment that is not one of x.com's own pages is a profile.
        [page] => is_handle(page) && !NOT_HANDLES.contains(page),
        _ => false,
    };
    native.then(|| url.trim().to_owned())
}

/// Offers the app for the page on screen: the chip appears when the page is
/// one xrs draws, and the shared slot remembers which URL it is offering.
fn apply_app_offer(webview: &WebView, offer: &Rc<RefCell<Option<String>>>) {
    let target = webview.url().ok().and_then(|url| native_page_target(&url));
    if *offer.borrow() == target {
        return;
    }
    let show = target.is_some();
    let call = format!("window.__xrsAppOffer&&window.__xrsAppOffer({show})");
    match webview.evaluate_script(&call) {
        Ok(()) => *offer.borrow_mut() = target,
        Err(err) => log::debug!("could not update the app offer: {err}"),
    }
}

/// Whether a URL is an https page on one of X's own hosts, the only site the
/// open window may show.
fn stays_on_site(url: &str) -> bool {
    address(url).is_some_and(|address| address.https && is_x_host(&address.host))
}

/// What the web window does with a URL it is asked to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Destination {
    /// An X page: load it in the window.
    Site,
    /// An http(s) page on another host: hand it to the system browser.
    Browser,
    /// Neither (a `mailto:` and the like): load nothing.
    Ignore,
}

/// Reads a URL the way the window acts on it: X's own pages stay, any other
/// http(s) host leaves for the system browser, and the webview's first blank
/// document is let through.
fn destination(url: &str) -> Destination {
    let fixture_aid = dev_aid::value("XRS_WEBVIEW_FIXTURE_PAGE");
    destination_for(url, fixture_aid.as_deref(), is_own_page)
}

/// The classifier behind [`destination`], with the fixture aid and the set of
/// pages this helper wrote passed in so the rule is testable.
///
/// A `data:` or `blob:` document is not a page on X: an opener can wrap any
/// content in one, so only the documents this helper wrote itself (its
/// sign-in and failure messages) and an explicit fixture page load here.
fn destination_for(
    url: &str,
    fixture_aid: Option<&str>,
    own_page: impl Fn(&str) -> bool,
) -> Destination {
    let url = url.trim();
    let lowered = url.to_ascii_lowercase();
    if url.is_empty() || lowered == "about:blank" {
        return Destination::Site;
    }
    if lowered.starts_with("blob:") || lowered.starts_with("data:") {
        return if own_page(url) || fixture_page_allowed(url, fixture_aid) {
            Destination::Site
        } else {
            Destination::Ignore
        };
    }
    if stays_on_site(url) {
        Destination::Site
    } else if address(url).is_some() {
        Destination::Browser
    } else {
        Destination::Ignore
    }
}

// The documents this helper wrote itself: its sign-in and failure messages.
// They are `data:` URLs, so they are only let back in by name, never by
// scheme.
thread_local! {
    static OWN_PAGES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Records one page this helper wrote, so its own load (and a step back to it)
/// still counts as the window's own document.
fn remember_own_page(url: &str) {
    OWN_PAGES.with_borrow_mut(|pages| {
        if pages.iter().any(|page| page == url) {
            return;
        }
        if pages.len() >= 8 {
            pages.remove(0);
        }
        pages.push(url.to_owned());
    });
}

fn is_own_page(url: &str) -> bool {
    OWN_PAGES.with_borrow(|pages| pages.iter().any(|page| page == url))
}

#[cfg(test)]
mod url_tests {
    use super::{
        Destination, address, destination, destination_for, fixture_page_allowed, is_x_host,
        redact_url, sender_is_ours, stays_on_site,
    };

    #[test]
    fn only_web_addresses_reach_the_system_browser() {
        for bad in [
            "file:///C:/x",
            "ms-settings:",
            "javascript:alert(1)",
            "\\\\server\\share",
            "C:\\x.exe",
            "shell:startup",
        ] {
            assert!(address(bad).is_none(), "{bad}");
        }
        assert!(address("https://example.com/a").is_some());
        assert!(address("http://example.com").is_some());
    }

    #[test]
    fn only_x_pages_open_in_the_web_window() {
        // The open window rides the signed-in session, so it may only ever
        // show X's own pages.
        assert!(stays_on_site("https://x.com"));
        assert!(stays_on_site("https://x.com/i/chat/1-2"));
        assert!(stays_on_site("https://mobile.x.com/i/grok"));
        assert!(stays_on_site("https://www.x.com/i/grok"));
        assert!(stays_on_site("https://twitter.com/ada"));
        assert!(stays_on_site("HTTPS://X.COM/ada"), "the host is case-blind");
        assert!(
            stays_on_site("https://x.com."),
            "a trailing dot is the same host"
        );
        assert!(!stays_on_site("https://x.com.evil.example/"));
        assert!(!stays_on_site("https://evil.example/x.com"));
        assert!(!stays_on_site("https://evil.examplehttps://x.com"));
        assert!(!stays_on_site("http://x.com/i/grok"));
        assert!(!stays_on_site("javascript:alert(1)"));
    }

    #[test]
    fn fixture_page_requires_explicit_test_aid_and_data_html() {
        assert!(fixture_page_allowed("data:text/html,fixture", Some("1")));
        assert!(fixture_page_allowed("data:text/html,fixture", Some("true")));
        assert!(!fixture_page_allowed("data:text/html,fixture", None));
        assert!(!fixture_page_allowed("data:text/html,fixture", Some("0")));
        assert!(!fixture_page_allowed("file:///tmp/page.html", Some("1")));
        assert!(!fixture_page_allowed("https://evil.example/", Some("1")));
    }

    #[test]
    fn the_host_is_read_past_the_port_and_any_userinfo() {
        assert_eq!(
            address("https://x.com:8443/i/grok")
                .map(|a| a.host)
                .as_deref(),
            Some("x.com")
        );
        assert_eq!(
            address("https://x.com/@ada").map(|a| a.host).as_deref(),
            Some("x.com")
        );
        assert_eq!(
            address("https://ada:pw@evil.example/x")
                .map(|a| a.host)
                .as_deref(),
            Some("evil.example"),
            "userinfo never names the host"
        );
        assert_eq!(
            address("https://[::1]/x").map(|a| a.host).as_deref(),
            Some("::1")
        );
        assert_eq!(
            address("HTTPS://X.COM/ada").map(|a| a.host).as_deref(),
            Some("x.com"),
            "the host compares lowercased"
        );
        assert!(!is_x_host("::1"), "an address literal is not a site");
        assert!(address("https://x.com:bad/x").is_some());
        assert_eq!(address("file:///c:/x"), None);
        assert_eq!(address("x.com/i/grok"), None);
        assert_eq!(address("https:///path"), None);
    }

    #[test]
    fn the_request_queue_keeps_the_newest_requests_and_drops_the_oldest() {
        let mut queue: Vec<super::win::Request> =
            (0u8..32).map(super::win::Request::Theme).collect();
        assert!(
            super::queue_request(&mut queue, super::win::Request::Close),
            "a full queue drops one"
        );
        assert_eq!(queue.len(), 32);
        assert_eq!(queue.first(), Some(&super::win::Request::Theme(1)));
        assert_eq!(queue.last(), Some(&super::win::Request::Close));
        // Below the cap nothing is dropped.
        let mut short = vec![super::win::Request::Theme(1)];
        assert!(!super::queue_request(
            &mut short,
            super::win::Request::Theme(2)
        ));
        assert_eq!(
            short,
            [super::win::Request::Theme(1), super::win::Request::Theme(2)]
        );
    }

    #[test]
    fn a_session_never_prints_its_cookies() {
        let request = super::win::Request::Session(super::WebSession {
            auth_token: String::from("secret-token"),
            ct0: String::from("secret-ct0"),
            twid: Some(String::from("u%3D7")),
        });
        let printed = format!("{request:?}");
        assert!(!printed.contains("secret"), "{printed}");
        assert!(printed.contains("u%3D7"), "{printed}");
    }

    #[test]
    fn only_our_own_binaries_may_forward_requests() {
        let ours = r"C:\Users\me\AppData\Local\xrs\xrs-login.exe";
        assert!(sender_is_ours(ours, ours));
        assert!(
            sender_is_ours(r"c:\users\me\appdata\local\xrs\XRS.EXE", ours),
            "the app's own executable, in any case, is one of ours"
        );
        assert!(!sender_is_ours(r"C:\Windows\System32\xrs-login.exe", ours));
        assert!(!sender_is_ours(
            r"C:\Users\me\AppData\Local\xrs\xrs-login64.exe",
            ours
        ));
        assert!(!sender_is_ours(
            r"C:\Users\me\AppData\Local\xrs\other.exe",
            ours
        ));
        assert!(!sender_is_ours("", ours));
    }

    #[test]
    fn only_an_x_page_is_handed_to_the_app() {
        assert!(super::app_link_allowed("https://x.com/ada/status/42"));
        assert!(super::app_link_allowed("https://mobile.x.com/home"));
        assert!(!super::app_link_allowed("https://evil.example/ada"));
        assert!(!super::app_link_allowed("http://x.com/ada"));
        assert!(!super::app_link_allowed("javascript:alert(1)"));
        assert!(!super::app_link_allowed("-https://x.com"), "never a switch");
        assert!(!super::app_link_allowed("--open"));
    }

    #[test]
    fn a_logged_url_keeps_only_scheme_host_and_path() {
        assert_eq!(
            redact_url("https://x.com/i/grok?redirect=%2Fhome#top"),
            "https://x.com/i/grok"
        );
        assert_eq!(
            redact_url("https://ada:pw@evil.example:8443/a?b=1"),
            "https://evil.example:8443/a",
            "userinfo and the query never reach the log"
        );
        assert_eq!(redact_url("https://x.com"), "https://x.com");
        assert_eq!(redact_url("data:text/html,secret"), "data:");
        assert_eq!(redact_url("mailto:help@x.com"), "mailto:");
        assert_eq!(redact_url("  "), "");
    }

    #[test]
    fn an_address_a_browser_would_read_differently_is_refused() {
        // A backslash lets a browser and a naive split disagree on the host,
        // so an address carrying one never becomes a page here.
        assert_eq!(address(r"https://evil.example\@x.com/"), None);
        assert_eq!(address(r"https://x.com/\@evil.example"), None);
        assert_eq!(address("https://x.com/a b"), None, "inner whitespace");
        assert_eq!(address("https://x.co\tm/"), None, "a tab");
        assert_eq!(address("https://x.com/\u{7}"), None, "a control character");
        assert_eq!(address(r"\\server\share"), None);
    }

    #[test]
    fn off_site_links_leave_for_the_browser() {
        // A link to another site opens in the system browser instead of
        // loading on the signed-in session.
        for url in [
            "https://help.x.com/using-x",
            "https://support.x.com/articles/1",
            "https://grok.com/?referrer=x_footer",
            "https://t.co/abc123",
            "https://x.com.evil.example/",
            "http://x.com/i/grok",
        ] {
            assert_eq!(destination(url), Destination::Browser, "{url}");
        }
        // X's own pages load here, with the webview's blank first page.
        for url in [
            "https://x.com/i/grok",
            "https://mobile.x.com/i/calls",
            "https://twitter.com/ada",
            "",
            "about:blank",
        ] {
            assert_eq!(destination(url), Destination::Site, "{url}");
        }
        // Anything that is not a page at all never becomes a navigation.
        for url in [
            "mailto:help@x.com",
            "javascript:void(0)",
            "tel:+1",
            "x.com",
            // An inline document is not a page on X unless it is one this
            // helper wrote (see below), so a link to one never navigates.
            "blob:https://x.com/2f0a",
            "data:image/png;base64,AAAA",
            "data:text/html,<h1>hi</h1>",
        ] {
            assert_eq!(destination(url), Destination::Ignore, "{url}");
        }
    }

    #[test]
    fn inline_documents_need_to_be_ours_or_an_explicit_fixture() {
        assert_eq!(
            destination_for("data:text/html,<h1>hi</h1>", Some("1"), |_| false),
            Destination::Site,
            "an explicit fixture page is the one exception"
        );
        assert_eq!(
            destination_for("data:text/html,<h1>hi</h1>", None, |_| false),
            Destination::Ignore
        );
        assert_eq!(
            destination_for("blob:https://x.com/2f0a", Some("1"), |_| false),
            Destination::Ignore,
            "a fixture aid never admits a blob"
        );
        // The sign-in and failure messages the helper writes are its own
        // documents, and they load only once they were written.
        let page = super::sign_in_message(Some(2));
        assert_eq!(
            destination_for(&page, None, |_| false),
            Destination::Ignore,
            "not yet a page of ours"
        );
        super::remember_own_page(&page);
        assert!(super::is_own_page(&page));
        assert_eq!(destination(&page), Destination::Site);
        assert_eq!(
            destination_for(&page, None, |_| false),
            Destination::Ignore,
            "the registry is what admits it, never the scheme"
        );
    }
}

#[cfg(test)]
mod placement_tests {
    use super::{
        Rect, SMALL_FILE_LIMIT, bounded_bytes, centred_start, fit_to_work_area, format_geometry,
        parse_geometry, parse_rect, placed_rect, theme_look,
    };

    #[test]
    fn a_state_file_is_read_up_to_the_limit_and_no_further() {
        let small = [b'x'; 32];
        assert_eq!(
            bounded_bytes(&small[..], SMALL_FILE_LIMIT)
                .expect("a small file")
                .len(),
            32
        );
        let exact = vec![b'x'; usize::try_from(SMALL_FILE_LIMIT).expect("a usize limit")];
        assert!(bounded_bytes(&exact[..], SMALL_FILE_LIMIT).is_ok());
        let over = vec![b'x'; usize::try_from(SMALL_FILE_LIMIT).expect("a usize limit") + 1];
        let error = bounded_bytes(&over[..], SMALL_FILE_LIMIT).expect_err("one byte over");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    }

    #[test]
    fn the_runtime_lookup_fault_aid_only_accepts_truthy_values() {
        assert!(super::runtime_lookup_fault(Some("1")));
        assert!(super::runtime_lookup_fault(Some("true")));
        assert!(super::runtime_lookup_fault(Some(" YES ")));
        for value in [None, Some(""), Some("0"), Some("false"), Some("anything")] {
            assert!(!super::runtime_lookup_fault(value), "{value:?}");
        }
    }

    #[test]
    fn a_fault_injection_data_directory_wins_without_touching_the_user_profile() {
        let isolated = std::ffi::OsString::from(r"C:\temp\xrs-helper-fault");
        assert_eq!(
            super::data_dir_for(
                Some(isolated.clone()),
                Some(std::ffi::OsString::from(r"C:\Users\someone\AppData\Local")),
            ),
            Some(std::path::PathBuf::from(isolated))
        );
        // No profile location means no quiet temp fallback.
        assert_eq!(
            super::data_dir_for(None, None),
            None,
            "a missing LOCALAPPDATA is refused, never replaced by %TEMP%"
        );
    }

    /// A 1920x1040 work area at the primary monitor's origin.
    fn work() -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: 1920,
            h: 1040,
        }
    }

    #[test]
    fn a_frame_saved_on_a_screen_that_is_gone_centres_over_the_app() {
        use super::{Rect, remembered_frame};
        let saved = Rect {
            x: 2200,
            y: 300,
            w: 800,
            h: 700,
        };
        // The screen it was on is still attached: the frame is fitted to it.
        let work = Rect {
            x: 1920,
            y: 0,
            w: 1920,
            h: 1040,
        };
        assert_eq!(
            remembered_frame(Some(saved), Some(work)),
            Some(Rect {
                x: 2200,
                y: 300,
                w: 800,
                h: 700
            })
        );
        // Its screen was unplugged, so there is no work area to fit it to and
        // the frame is dropped: the caller then centres over the app.
        assert_eq!(remembered_frame(Some(saved), None), None);
        // Nothing was saved in the first place.
        assert_eq!(remembered_frame(None, Some(work)), None);
        assert_eq!(remembered_frame(None, None), None);
    }

    #[test]
    fn a_remembered_frame_on_screen_is_kept_as_it_is() {
        let inside = Rect {
            x: 300,
            y: 200,
            w: 1000,
            h: 800,
        };
        assert_eq!(fit_to_work_area(inside, work()), inside);
    }

    #[test]
    fn an_oversized_remembered_frame_is_capped_to_the_work_area() {
        // Wider than the work area: the width is capped and the frame starts
        // at the area's left edge.
        let wide = Rect {
            x: 900,
            y: 100,
            w: 2400,
            h: 800,
        };
        assert_eq!(
            fit_to_work_area(wide, work()),
            Rect {
                x: 0,
                y: 100,
                w: 1920,
                h: 800
            }
        );
        // Taller than the work area: the same on the vertical.
        let tall = Rect {
            x: 100,
            y: 900,
            w: 800,
            h: 1500,
        };
        assert_eq!(
            fit_to_work_area(tall, work()),
            Rect {
                x: 100,
                y: 0,
                w: 800,
                h: 1040
            }
        );
        // A degenerate saved frame still comes back as a frame.
        let tiny = Rect {
            x: 10,
            y: 10,
            w: 0,
            h: 0,
        };
        assert_eq!(
            fit_to_work_area(tiny, work()),
            Rect {
                x: 10,
                y: 10,
                w: 1,
                h: 1
            }
        );
    }

    #[test]
    fn a_remembered_frame_off_the_screen_is_pulled_back_inside() {
        // Off the right and bottom edges: pulled inside, keeping its size.
        let corner = Rect {
            x: 1850,
            y: 1000,
            w: 600,
            h: 400,
        };
        assert_eq!(
            fit_to_work_area(corner, work()),
            Rect {
                x: 1320,
                y: 640,
                w: 600,
                h: 400
            }
        );
        // A monitor left of the primary keeps its negative origin, so a frame
        // saved on the right screen comes back onto the left one.
        let left = Rect {
            x: -1920,
            y: 0,
            w: 1920,
            h: 1040,
        };
        let stray = Rect {
            x: 200,
            y: 100,
            w: 800,
            h: 600,
        };
        assert_eq!(
            fit_to_work_area(stray, left),
            Rect {
                x: -800,
                y: 100,
                w: 800,
                h: 600
            }
        );
    }

    #[test]
    fn only_x_coms_own_sign_in_pages_count_as_a_lost_sign_in() {
        // The two pages x.com sends a window to when the jar has no session.
        for url in [
            "https://x.com/i/flow/login",
            "https://x.com/i/flow/login/",
            "https://x.com/i/flow/login?redirect_after_login=%2Fhome",
            "https://x.com/login",
            "https://mobile.x.com/login/",
            "https://twitter.com/login?lang=en",
            // The shell x.com actually lands on today when the jar is empty.
            "https://x.com/i/jf/onboarding/web?redirect_after_login=%2Fsettings%2Fpassword&mode=login",
        ] {
            assert!(super::is_sign_in_url(url), "{url}");
        }
        // Everything else is an ordinary page, including the sign-up flow and
        // a login-looking path on another host.
        for url in [
            "https://x.com/i/flow/signup",
            // The same onboarding shell while some*one signs up* is not a lost
            // sign-in, and neither is it with no mode named.
            "https://x.com/i/jf/onboarding/web?mode=signup",
            "https://x.com/i/jf/onboarding/web",
            "https://x.com/i/flow/loginx",
            "https://x.com/login/help",
            "https://x.com/home",
            "https://help.x.com/login",
            "https://evil.example/login",
            "about:blank",
            "https://x.com",
        ] {
            assert!(!super::is_sign_in_url(url), "{url}");
        }
    }

    #[test]
    fn the_sign_in_message_is_a_data_url_that_says_what_happened() {
        let page = super::sign_in_message(Some(2));
        assert!(page.starts_with("data:text/html;charset=utf-8,"), "{page}");
        // The sentence survives the percent-encoding.
        let html = super::percent_decode(&page);
        assert!(html.contains("xrs couldn't restore your X sign-in"));
        assert!(html.contains("background:rgb(0,0,0)"), "the dark backdrop");
        let light = super::percent_decode(&super::sign_in_message(Some(0)));
        assert!(
            light.contains("background:rgb(255,255,255)"),
            "the light one"
        );
        // The encoder leaves only unreserved bytes alone.
        assert_eq!(super::data_url("a b"), "data:text/html;charset=utf-8,a%20b");
        assert_eq!(
            super::data_url("<p>"),
            "data:text/html;charset=utf-8,%3Cp%3E"
        );
    }

    #[test]
    fn the_window_groups_under_the_apps_taskbar_button() {
        // The helper links none of the app's modules, so the id is copied;
        // this pins it to APP_USER_MODEL_ID in src/main.rs, where the app sets
        // the same one. The icon resource id (1) is what build.rs embeds and
        // what `dress_window` loads.
        assert_eq!(super::win::APP_USER_MODEL_ID, "xrs.desktop");
        assert_eq!(windows::Win32::UI::WindowsAndMessaging::ICON_SMALL, 0);
        assert_eq!(windows::Win32::UI::WindowsAndMessaging::ICON_BIG, 1);
    }

    #[test]
    fn the_context_menu_keeps_the_items_the_window_means() {
        use super::blocked_menu_item;
        // The three the window never offers: a devtools door, a file from a
        // page that is only a view, and the print dialog behind Ctrl+P.
        for name in ["Inspect", "Save as…", "Save as", "Print…", "Print"] {
            assert!(blocked_menu_item(name), "{name}");
        }
        // The rest of WebView2's menu stays, because the window does it.
        for name in [
            "Copy",
            "Paste",
            "Copy link",
            "Select all",
            "Back",
            "Forward",
            "Reload",
            "Open link in new window",
            "Add to dictionary",
        ] {
            assert!(!blocked_menu_item(name), "{name}");
        }
        // Matching is case-blind and ignores the localisation's padding.
        assert!(blocked_menu_item("  inspect "));
        assert!(!blocked_menu_item("Printing help"));
    }

    #[test]
    fn the_mouse_side_buttons_step_the_history() {
        use super::{HistoryAction, xbutton_action};
        // XBUTTON1 is the back button and XBUTTON2 the forward one, as in
        // every browser; WM_XBUTTONDOWN carries them in wparam's high word.
        assert_eq!(xbutton_action(1), Some(HistoryAction::Back));
        assert_eq!(xbutton_action(2), Some(HistoryAction::Forward));
        // No other button is history: moving the pointer must never navigate.
        for button in [0, 3, 4, 0xffff] {
            assert_eq!(xbutton_action(button), None, "{button}");
        }
        // The high word is what the window reads: a plain WM_LBUTTONDOWN
        // (wparam 0) and a drag (wparam with a low word) are both ignored.
        assert_eq!(
            xbutton_action((0x0001_0000_u32 >> 16) & 0xffff),
            Some(HistoryAction::Back)
        );
        assert_eq!(
            xbutton_action((0x0002_0000_u32 >> 16) & 0xffff),
            Some(HistoryAction::Forward)
        );
        assert_eq!(
            xbutton_action((0x0001_0001_u32 >> 16) & 0xffff),
            Some(HistoryAction::Back),
            "the low word is the key state, not the button"
        );
    }

    #[test]
    fn the_windows_own_keys_map_to_their_actions() {
        use super::{KeyAction, key_action};
        assert_eq!(key_action("w", true, false), Some(KeyAction::Close));
        assert_eq!(
            key_action("W", true, false),
            Some(KeyAction::Close),
            "the key name is case-blind"
        );
        assert_eq!(key_action("r", true, false), Some(KeyAction::Reload));
        assert_eq!(key_action("f5", false, false), Some(KeyAction::Reload));
        assert_eq!(key_action("l", true, false), Some(KeyAction::CopyUrl));
        assert_eq!(
            key_action("o", true, true),
            Some(KeyAction::OpenInBrowser),
            "Ctrl+Shift+O, so the page keeps Ctrl+O"
        );
        // Ctrl+P asks WebView2 for its built-in print preview.
        assert_eq!(key_action("p", true, false), Some(KeyAction::Print));
        // Ctrl+F is not ours: WebView2 has no find bar to open, so the key
        // stays with the page.
        assert_eq!(key_action("f", true, false), None);
        // Escape is a close, but only once the page has said it is free.
        assert_eq!(key_action("escape", false, false), Some(KeyAction::Close));
        // Everything else stays the page's, including the same keys without
        // their modifier and Ctrl+O (the page's own open dialog).
        for (key, ctrl, shift) in [
            ("w", false, false),
            ("r", false, false),
            ("l", false, false),
            ("o", true, false),
            ("o", false, true),
            ("escape", true, false),
            ("f5", true, false),
            ("a", true, true),
            ("", false, false),
        ] {
            assert_eq!(key_action(key, ctrl, shift), None, "{key} {ctrl} {shift}");
        }
    }

    #[test]
    fn the_web_window_key_ladder_has_one_owner_per_chord() {
        use super::{WebKeyLadder as A, web_key_ladder};
        let chords = [
            ("w", (true, false, false, false), A::Close),
            ("Escape", (false, false, false, false), A::Close),
            ("Escape", (false, false, false, true), A::FindClose),
            ("r", (true, false, false, false), A::Reload),
            ("F5", (false, false, false, false), A::Reload),
            ("l", (true, false, false, false), A::CopyUrl),
            ("f", (true, false, false, false), A::FindOpen),
            ("p", (true, false, false, false), A::Print),
            ("ArrowLeft", (false, false, true, false), A::HistoryBack),
            ("ArrowRight", (false, false, true, false), A::HistoryForward),
            ("+", (true, true, false, false), A::ZoomIn),
            ("=", (true, false, false, false), A::ZoomIn),
            ("-", (true, false, false, false), A::ZoomOut),
            ("_", (true, true, false, false), A::ZoomOut),
            ("0", (true, false, false, false), A::ZoomReset),
        ];
        for (key, modifiers, expected) in chords {
            assert_eq!(
                web_key_ladder(key, modifiers),
                Some(expected),
                "{key} modifiers={modifiers:?}"
            );
        }

        // Each intercepted chord travels through exactly one host protocol:
        // Ctrl+F is explicitly bypassed by KEYS_SCRIPT, zoom has its own
        // parser, and Alt+arrows stay native in WebView2.
        use super::{FindRequest, ZoomAction, find_request, key_message, zoom_action};
        assert_eq!(key_message("xrs:key f c"), None);
        assert_eq!(find_request("xrs:find-open"), Some(FindRequest::Open));
        assert_eq!(key_message("xrs:key + cs"), None);
        assert!(matches!(zoom_action("xrs:zoom-in"), Some(ZoomAction::In)));
        assert_eq!(key_message("xrs:key arrowleft a"), None);
        assert!(super::KEYS_SCRIPT.contains("if (event.altKey || event.metaKey) return"));
        assert!(super::KEYS_SCRIPT.contains("lower === 'f' && !event.shiftKey) return"));
        assert!(super::FIND_SCRIPT.contains("key === 'f')"));
        assert!(super::KEYS_SCRIPT.contains("window.__xrsFindClose()"));
    }

    #[test]
    fn the_page_posts_keys_in_one_shape_and_escape_waits_its_turn() {
        use super::{KeyAction, key_message};
        assert_eq!(key_message("xrs:key w c"), Some(KeyAction::Close));
        assert_eq!(key_message(" xrs:key f5 "), Some(KeyAction::Reload));
        assert_eq!(key_message("xrs:key o cs"), Some(KeyAction::OpenInBrowser));
        assert_eq!(key_message("xrs:key escape "), Some(KeyAction::Close));
        assert_eq!(
            key_message(
                "xrs:key l c
"
            ),
            Some(KeyAction::CopyUrl)
        );
        // Zoom messages are not keys, and junk is not either.
        for message in [
            "xrs:zoom-in",
            "xrs:key",
            "xrs:key ",
            "key w c",
            "xrs:key w x",
            "xrs:key z c",
        ] {
            assert_eq!(key_message(message), None, "{message}");
        }
        // The script posts the shape the parser expects, and Escape is only
        // posted after the page has been asked whether it is free.
        for needle in [
            "'xrs:key ' + lower",
            "'xrs:key f5 '",
            "xrs:key escape ",
            "thePageIsUsingIt",
            "isContentEditable",
            "[role=dialog]",
            "defaultPrevented",
        ] {
            assert!(super::KEYS_SCRIPT.contains(needle), "{needle}");
        }
    }

    #[test]
    fn the_notice_is_a_quoted_js_string_and_goes_away_by_itself() {
        let script = super::notice_script(super::DOWNLOAD_NOTICE);
        assert!(script.contains("xrs-notice"), "one notice at a time");
        // The sentence lands as a quoted literal, so quotes in it cannot break
        // out of the script.
        let quoted = format!("{:?}", super::DOWNLOAD_NOTICE);
        assert!(script.contains(&quoted), "{script}");
        assert!(script.contains("setTimeout"), "it hides itself again");
        assert!(script.contains("6000"));
        // A text with a quote in it is still escaped.
        let tricky = super::notice_script("say \"hi\"");
        assert!(tricky.contains(r#"\"hi\""#), "{tricky}");
    }

    #[test]
    fn the_high_contrast_notice_uses_system_colours() {
        let script = super::notice_script_with_contrast("Downloading", true);
        assert!(script.contains("background:Canvas;color:CanvasText"));
        assert!(script.contains("border:2px solid CanvasText"));
    }

    #[test]
    fn the_file_picker_is_stopped_before_windows_shows_it() {
        // The script runs on every document and covers the three ways a page
        // opens a picker: the input's own click, a click inside it, and a
        // label that points at it.
        for needle in [
            "type).toLowerCase() === 'file'",
            "composedPath",
            "label.control",
            "preventDefault",
            "xrs:file-picker",
        ] {
            assert!(super::FILE_PICKER_SCRIPT.contains(needle), "{needle}");
        }
        // The host listens for exactly that message.
        assert!(super::FILE_PICKER_NOTICE.contains("Choosing files isn't available"));
        assert!(super::DOWNLOAD_NOTICE.contains("to Downloads"));
    }

    #[test]
    fn a_failed_page_is_a_failure_and_the_failure_page_does_not_heal_it() {
        use super::{LoadPhase, load_after};
        assert_eq!(load_after(true, false), LoadPhase::Ready);
        assert_eq!(load_after(false, false), LoadPhase::Failed);
        // The page we put up after a failure is our own: its successful load
        // neither recovers the window nor earns another failure page.
        assert_eq!(load_after(true, true), LoadPhase::Failed);
        assert_eq!(load_after(false, true), LoadPhase::Failed);
        assert_eq!(LoadPhase::default(), LoadPhase::Loading);
    }

    #[test]
    fn the_failure_page_is_themed_and_offers_a_retry() {
        let page = super::failure_page(Some(2), "https://x.com/i/grok");
        assert!(page.starts_with("data:text/html;charset=utf-8,"), "{page}");
        let html = super::percent_decode(&page);
        assert!(html.contains("This page didn't load."));
        assert!(html.contains("Check your connection, then try again."));
        assert!(html.contains("https://x.com/i/grok"));
        assert!(html.contains("id=\"xrs-retry\""), "one Retry button");
        assert!(html.contains("xrs:retry"), "and it asks the host");
        assert!(html.contains("background:rgb(0,0,0)"), "the dark backdrop");
        assert!(
            super::percent_decode(&super::failure_page(Some(0), "https://x.com"))
                .contains("background:rgb(255,255,255)"),
            "and the light one"
        );
        // The placeholder is the window's own cover, in the same palette.
        for needle in ["xrs-loading", "'Loading…'", "xrs_theme", "#15202b"] {
            assert!(super::LOADING_SCRIPT.contains(needle), "{needle}");
        }
        let high_contrast = super::percent_decode(&super::failure_page_with_contrast(
            Some(0),
            "https://x.com/i/grok",
            true,
        ));
        assert!(high_contrast.contains("class=\"high-contrast\""));
        assert!(high_contrast.contains("background:Canvas;color:CanvasText"));
        assert!(high_contrast.contains("background:Highlight;color:HighlightText"));
        assert!(super::LOADING_SCRIPT.contains("CanvasText"));
        assert!(super::HIGH_CONTRAST_SCRIPT.contains("__xrsHighContrast = true"));
    }

    #[test]
    fn native_pages_are_offered_to_the_app_and_web_only_ones_are_not() {
        use super::native_page_target;
        // Pages xrs draws: offered, with the URL it can parse.
        for url in [
            "https://x.com/home",
            "https://x.com/explore",
            "https://x.com/notifications",
            "https://x.com/search?q=rust&f=live",
            "https://x.com/bookmarks",
            "https://x.com/lists",
            "https://x.com/i/lists/42",
            "https://x.com/communities",
            "https://x.com/i/communities/7",
            "https://x.com/i/connect_people",
            "https://x.com/i/history",
            "https://x.com/settings",
            "https://x.com/settings/privacy",
            "https://x.com/compose/post",
            "https://x.com/ada",
            "https://mobile.x.com/ada?ref=link",
            "https://twitter.com/ada",
            "https://x.com/ada/status/42",
            "https://x.com/status/42",
            "https://x.com/i/web/status/42",
        ] {
            assert!(native_page_target(url).is_some(), "{url}");
        }
        // The modern post link is rewritten to the form the app parses.
        assert_eq!(
            native_page_target("https://x.com/i/web/status/42").as_deref(),
            Some("https://x.com/status/42")
        );
        // x.com's web-only surfaces stay in the window.
        for url in [
            "https://x.com/i/chat",
            "https://x.com/messages",
            "https://x.com/i/grok",
            "https://x.com/i/calls",
            "https://x.com/i/premium_sign_up",
            "https://x.com/i/spaces/1abc",
            "https://x.com/i/jf/creators/studio",
            "https://x.com/i/article/123",
            "https://x.com/login",
            "https://x.com/i",
        ] {
            assert_eq!(native_page_target(url), None, "{url}");
        }
        // Another site, a non-https URL and junk are never offered.
        for url in [
            "https://evil.example/ada",
            "http://x.com/ada",
            "https://help.x.com/ada",
            "not a url",
            "",
        ] {
            assert_eq!(native_page_target(url), None, "{url}");
        }
        // The chip's button is wired to the host message, and the offer is
        // only shown for the pages above.
        for needle in [
            "'xrs:app-open'",
            "__xrsAppOffer",
            "This page has an xrs view",
            "Open in xrs",
        ] {
            assert!(super::APP_OFFER_SCRIPT.contains(needle), "{needle}");
        }
    }

    #[test]
    fn the_find_bar_posts_what_the_host_can_act_on() {
        use super::{FindRequest, find_request};
        assert_eq!(super::match_count_label(3, 12), "3 of 12");
        assert_eq!(super::match_count_label(0, 0), "0 of 0");
        assert_eq!(find_request("xrs:find-open"), Some(FindRequest::Open));
        assert_eq!(find_request("xrs:find-next"), Some(FindRequest::Next));
        assert_eq!(find_request(" xrs:find-prev "), Some(FindRequest::Previous));
        assert_eq!(find_request("xrs:find-close"), Some(FindRequest::Close));
        // A term rides after a space; an emptied box posts the bare message.
        assert_eq!(
            find_request("xrs:find grok"),
            Some(FindRequest::Search(String::from("grok")))
        );
        assert_eq!(
            find_request("xrs:find  two words"),
            Some(FindRequest::Search(String::from(" two words")))
        );
        assert_eq!(
            find_request("xrs:find "),
            Some(FindRequest::Search(String::new()))
        );
        for message in ["xrs:zoom-in", "xrs:key w c", "find grok", "xrs:fi"] {
            assert_eq!(find_request(message), None, "{message}");
        }
        // The bar posts exactly these, and shows WebView2's own 1-based index.
        for needle in [
            "'xrs:find-open'",
            "'xrs:find '",
            "'xrs:find-next'",
            "'xrs:find-prev'",
            "'xrs:find-close'",
            "__xrsFindCount",
            "__xrsFindCount = function (label)",
        ] {
            assert!(super::FIND_SCRIPT.contains(needle), "{needle}");
        }
    }

    #[test]
    fn find_keyboard_ladder_steps_tabs_and_closes_in_order() {
        use super::{FindKeyAction as A, find_key_action};
        assert_eq!(find_key_action("Enter", false), Some(A::Next));
        assert_eq!(find_key_action("Enter", true), Some(A::Previous));
        assert_eq!(find_key_action("Tab", false), Some(A::TabForward));
        assert_eq!(find_key_action("Tab", true), Some(A::TabBackward));
        assert_eq!(find_key_action("Escape", false), Some(A::Close));
        assert_eq!(find_key_action("Escape", true), Some(A::Close));
        assert_eq!(find_key_action("a", false), None);
        let order = ["input", "previous", "next", "close"];
        assert_eq!(order.first(), Some(&"input"));
        assert_eq!(order.last(), Some(&"close"));
        for key in ["Tab", "Enter", "Escape"] {
            assert!(super::FIND_SCRIPT.contains(key), "{key}");
        }
        assert!(super::KEYS_SCRIPT.contains("window.__xrsFindClose()"));
    }

    #[test]
    fn another_destination_replaces_the_one_window_s_page() {
        use super::{Handoff, handoff};
        // The policy, stated once: Grok and Messages share the one window, so
        // opening either while the other is up replaces the page (and with it
        // the title and the loading state) instead of asking for a second
        // window, which the app never opens. The same destination twice is a
        // no-op, so the shared window's history keeps one stop per page.
        const GROK: &str = "https://x.com/i/grok";
        const MESSAGES: &str = "https://x.com/i/chat";
        assert_eq!(handoff(MESSAGES, GROK), Handoff::NewPage);
        assert_eq!(handoff(GROK, MESSAGES), Handoff::NewPage);
        assert_eq!(handoff(GROK, GROK), Handoff::SamePage);
    }

    #[test]
    fn a_second_open_of_another_destination_is_a_new_page() {
        // Grok then Messages: a different page, so it loads and resets.
        assert_eq!(
            super::handoff("https://x.com/i/grok", "https://x.com/i/chat"),
            super::Handoff::NewPage
        );
        // The same page asked for twice is the same page: no reload, no new
        // history entry, so Back never stacks duplicate stops.
        assert_eq!(
            super::handoff("https://x.com/i/chat", "https://x.com/i/chat"),
            super::Handoff::SamePage
        );
        // Case and a fragment do not make a new page.
        assert_eq!(
            super::handoff("https://x.com/i/chat/1-2", "HTTPS://X.COM/i/chat/1-2"),
            super::Handoff::SamePage
        );
        assert_eq!(
            super::handoff("https://x.com/ada", "https://x.com/ada#replies"),
            super::Handoff::SamePage
        );
        // A different query is a different page (a settings section, a tab).
        assert_eq!(
            super::handoff("https://x.com/settings", "https://x.com/settings/password"),
            super::Handoff::NewPage
        );
        assert_eq!(
            super::handoff("https://x.com/search?q=a", "https://x.com/search?q=b"),
            super::Handoff::NewPage
        );
        // An empty current page (the window before its first load) is not a
        // page: anything handed to it is new.
        assert_eq!(
            super::handoff("", "https://x.com/i/grok"),
            super::Handoff::NewPage
        );
        assert_eq!(super::handoff("", ""), super::Handoff::SamePage);
    }

    #[test]
    fn the_zoom_ladder_matches_the_apps_and_stops_at_its_ends() {
        // The same stops as tokens::ZOOM_STEPS, so the two windows agree.
        assert_eq!(
            super::ZOOM_STEPS,
            [0.8, 0.9, 1.0, 1.1, 1.25, 1.5],
            "keep in step with src/ui/tokens.rs"
        );
        assert_eq!(super::next_zoom(1.0, 1), 1.1);
        assert_eq!(super::next_zoom(1.0, -1), 0.9);
        // A value between stops snaps to the stop below before it moves, as
        // the app's own `tokens::next_zoom` does.
        assert_eq!(super::next_zoom(1.05, 1), 1.1);
        assert_eq!(super::next_zoom(1.05, -1), 0.9);
        // The ends hold rather than wrap.
        assert_eq!(super::next_zoom(1.5, 1), 1.5);
        assert_eq!(super::next_zoom(0.8, -1), 0.8);
        // A value off the ladder (a hand-edited file) still walks from the
        // stop below it, as the app's own helper does.
        assert_eq!(super::next_zoom(0.5, 1), 0.9);
        assert_eq!(super::next_zoom(3.0, 1), 1.5);
    }

    #[test]
    fn each_zoom_stop_has_its_percent_label() {
        let labels: Vec<String> = super::ZOOM_STEPS
            .iter()
            .copied()
            .map(super::zoom_label)
            .collect();
        assert_eq!(labels, ["80%", "90%", "100%", "110%", "125%", "150%"]);
    }

    #[test]
    fn the_saved_zoom_round_trips_and_junk_falls_back() {
        assert_eq!(super::format_zoom(1.25), "1.25");
        assert_eq!(super::parse_zoom("1.25"), Some(1.25));
        assert_eq!(
            super::parse_zoom(
                " 1.10
"
            ),
            Some(1.1)
        );
        assert_eq!(super::parse_zoom(""), None);
        assert_eq!(super::parse_zoom("big"), None);
        assert_eq!(super::parse_zoom("0"), None, "no zoom is not a zoom");
        assert_eq!(super::parse_zoom("-1"), None);
        // Beyond the ladder the saved value is pulled back onto it.
        assert_eq!(super::parse_zoom("9"), Some(1.5));
        assert_eq!(super::parse_zoom("0.1"), Some(0.8));
    }

    #[test]
    fn only_the_windows_own_zoom_messages_count() {
        assert!(matches!(
            super::zoom_action("xrs:zoom-in"),
            Some(super::ZoomAction::In)
        ));
        assert!(matches!(
            super::zoom_action(" xrs:zoom-out "),
            Some(super::ZoomAction::Out)
        ));
        assert!(matches!(
            super::zoom_action("xrs:zoom-reset"),
            Some(super::ZoomAction::Reset)
        ));
        // The page can send anything; only these three do anything.
        for message in ["", "zoom-in", "xrs:zoom", "xrs:zoom-reset-now", "hello"] {
            assert!(super::zoom_action(message).is_none(), "{message}");
        }
        // The script posts exactly those strings.
        for message in ["xrs:zoom-in", "xrs:zoom-out", "xrs:zoom-reset"] {
            assert!(super::KEYS_SCRIPT.contains(message), "{message}");
        }
    }

    #[test]
    fn the_saved_frame_round_trips_and_junk_falls_back() {
        let rect = Rect {
            x: -120,
            y: 40,
            w: 1016,
            h: 839,
        };
        assert_eq!(format_geometry(rect), "-120,40,1016,839");
        assert_eq!(parse_geometry(&format_geometry(rect)), Some(rect));
        // The file ends with a newline when an editor saves it.
        assert_eq!(parse_geometry("  -120,40,1016,839\n"), Some(rect));
        // A half-written or hand-edited file counts as nothing saved.
        assert_eq!(parse_geometry(""), None);
        assert_eq!(parse_geometry("junk"), None);
        assert_eq!(parse_geometry("1,2,3"), None);
        assert_eq!(parse_geometry("1,2,3,4,5"), None);
        assert_eq!(parse_geometry("1,2,0,4"), None, "a frame has a width");
    }

    #[test]
    fn centring_keeps_a_larger_window_on_the_outer_edge() {
        // A 1280 box centres a 1000 one: 140 either side.
        assert_eq!(centred_start(100, 1280, 1000), 240);
        // A window as large or larger keeps the outer box's start; a signed
        // saturating subtraction would have hung it off the left edge.
        assert_eq!(centred_start(100, 1280, 1280), 100);
        assert_eq!(centred_start(100, 1280, 1500), 100);
        assert_eq!(centred_start(-1920, 1920, 1000), -1920 + 460);
    }

    #[test]
    fn the_over_argument_parses_four_numbers() {
        assert_eq!(
            parse_rect("10,20,1280,900"),
            Some(Rect {
                x: 10,
                y: 20,
                w: 1280,
                h: 900
            })
        );
        // A monitor left of the primary has negative coordinates.
        assert_eq!(
            parse_rect("-1920,0,1920,1040").map(|rect| rect.x),
            Some(-1920)
        );
        assert_eq!(parse_rect("10,20,1280"), None, "too few numbers");
        assert_eq!(parse_rect("10,20,0,900"), None, "a window has no width");
        assert_eq!(parse_rect("10,20,-5,900"), None, "nor a negative size");
        assert_eq!(parse_rect(""), None);
        assert_eq!(parse_rect("a,b,c,d"), None);
        assert_eq!(
            parse_rect("10,20,2147483647,900"),
            None,
            "overflowing edges"
        );
    }

    #[test]
    fn the_app_theme_paints_the_window_before_the_page() {
        // The background and frame come from the app's theme, so the first
        // frame is not a white flash in the dark themes. A value the helper
        // does not know keeps the dark default.
        for (mode, background, dark) in [
            (Some(0), (0xff, 0xff, 0xff, 0xff), false),
            (Some(1), (0x15, 0x20, 0x2b, 0xff), true),
            (Some(2), (0x00, 0x00, 0x00, 0xff), true),
            (None, (0x00, 0x00, 0x00, 0xff), true),
            (Some(7), (0x00, 0x00, 0x00, 0xff), true),
        ] {
            let look = theme_look(mode);
            assert_eq!(look.background, background, "{mode:?}");
            assert_eq!(look.dark, dark, "{mode:?}");
        }
    }

    #[test]
    fn the_theme_script_replaces_x_coms_own_cookie() {
        // x.com's page reads night_mode before anything else runs, so the
        // script has to clear both forms a page may have left (the host-only
        // one x.com writes itself and the .x.com one this window once wrote)
        // and then write the app's value from the single xrs_theme cookie.
        for needle in [
            "xrs_theme",
            "night_mode=; Max-Age=0; path=/; domain=.x.com",
            "night_mode=; Max-Age=0; path=/",
            "'night_mode=' + m[1] + '; path=/'",
        ] {
            assert!(super::THEME_SCRIPT.contains(needle), "{needle}");
        }
        assert!(
            super::THEME_SCRIPT.contains("xrs_theme=(\\d)"),
            "only a single night_mode digit is accepted"
        );
        // The script is the only writer of night_mode, so it must not carry a
        // value of its own that would outlive a theme change.
        assert!(!super::THEME_SCRIPT.contains("night_mode=2"));
    }

    #[test]
    fn the_frame_is_what_gets_centred_not_the_client_box() {
        // The client box sits centred, but the 31px title bar above it and the
        // 8px border below put the frame's centre 19px low and, with the side
        // borders, 8px right; the window steps back by that much.
        let frame = Rect {
            x: 873,
            y: 320,
            w: 1016,
            h: 839,
        };
        assert_eq!(super::frame_nudge(frame, (1373, 720)), (-8, -19));
        // An already centred frame does not move.
        assert_eq!(super::frame_nudge(frame, (1381, 739)), (0, 0));
    }

    #[test]
    fn the_web_window_centres_over_the_app_inside_its_monitor() {
        let monitor = Rect {
            x: 0,
            y: 0,
            w: 1920,
            h: 1040,
        };
        let over = Rect {
            x: 100,
            y: 40,
            w: 1280,
            h: 900,
        };
        let placed = placed_rect(Some(over), monitor, 1.0);
        assert_eq!((placed.w, placed.h), (1000, 800), "about 1000x800");
        // Its centre is the app window's centre.
        assert_eq!(placed.x + placed.w / 2, over.x + over.w / 2);
        assert_eq!(placed.y + placed.h / 2, over.y + over.h / 2);
        // The size scales with the app's DPI factor, then fits the monitor.
        let scaled = placed_rect(Some(over), monitor, 1.5);
        assert_eq!(
            (scaled.w, scaled.h),
            (1500, 1040),
            "capped to the work area"
        );
        assert_eq!(scaled.x, 100, "still centred over the app");
        assert_eq!(
            scaled.y, 0,
            "a window taller than the screen sits at its top"
        );
        // A monitor smaller than the window shrinks it to fit.
        let small = Rect {
            x: 0,
            y: 0,
            w: 900,
            h: 700,
        };
        let fitted = placed_rect(Some(small), small, 1.0);
        assert_eq!((fitted.w, fitted.h), (900, 700));
        assert_eq!((fitted.x, fitted.y), (0, 0));
        // Without an app rectangle the window centres on the monitor.
        let centred = placed_rect(None, monitor, 1.0);
        assert_eq!((centred.x, centred.y), (460, 120));
        // A monitor left of the primary keeps its negative coordinates.
        let left = Rect {
            x: -1920,
            y: 0,
            w: 1920,
            h: 1040,
        };
        let placed_left = placed_rect(None, left, 1.0);
        assert_eq!(placed_left.x, -1920 + 460);
    }
}

/// How long a later `--open` waits for the running window to answer before
/// it opens a window of its own.
const OPEN_FORWARD_WAIT: Duration = Duration::from_secs(2);

/// How long a theme change waits for the running window: a repaint is a
/// courtesy, and no window answering means there is nothing to repaint.
const THEME_FORWARD_WAIT: Duration = Duration::from_millis(500);

/// How often the open window's loop wakes to drain a handed-over page.
const TICK: Duration = Duration::from_millis(250);

/// A saved frame narrower or shorter than this is not a window worth
/// remembering; the window's own minimum size is larger still.
const MIN_SAVED: i32 = 200;

/// About how large the web window is meant to read, in logical pixels.
const WINDOW_WIDTH: f64 = 1000.0;
const WINDOW_HEIGHT: f64 = 800.0;

/// A rectangle on the screen, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

/// Where the app asked the web window to appear: its theme as x.com's
/// `night_mode` cookie value, its own rectangle to centre over, the scale
/// factor to size with and its virtual desktop (1-based, like `XRS_DESKTOP`).
#[derive(Debug, Clone, Copy, Default)]
struct OpenPlacement {
    theme: Option<u8>,
    over: Option<Rect>,
    scale: Option<f32>,
    desktop: Option<usize>,
    /// The app's page zoom, for the first open before the window has a
    /// remembered one of its own.
    zoom: Option<f32>,
}

/// The app's own session, handed over stdin when it opens a web window so a
/// window that lands on x.com's sign-in flow can be put back once.
///
/// `Debug` redacts both cookies, so a session can never reach a log line.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct WebSession {
    auth_token: String,
    ct0: String,
    #[serde(default)]
    twid: Option<String>,
}

impl std::fmt::Debug for WebSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebSession")
            .field("auth_token", &"<redacted>")
            .field("ct0", &"<redacted>")
            .field("twid", &self.twid)
            .finish()
    }
}

/// What the window does when its cookie jar loses the sign-in the app still
/// has: put the app's cookies back once, then explain instead of looping.
struct SignIn {
    /// The cookies to put back; `None` when the app had no session to hand
    /// over, so the window explains straight away. A re-login in the app
    /// replaces them, so a later lost sign-in gets the current ones.
    session: RefCell<Option<WebSession>>,
    /// Whether the cookies were already put back once.
    resynced: Cell<bool>,
    /// Whether the message was already shown.
    explained: Cell<bool>,
    /// The last x.com page the window was on, which a retry goes back to.
    last_site: RefCell<String>,
    /// What the event loop still has to do for the last landing.
    pending: RefCell<Vec<SignInAction>>,
}

impl SignIn {
    /// Takes the app's new cookies after a re-login, so a later lost sign-in
    /// restores the current ones and may try once more.
    fn adopt(&self, session: WebSession) {
        *self.session.borrow_mut() = Some(session);
        self.resynced.set(false);
    }

    /// A window that has not met x.com's sign-in flow yet.
    fn new(session: Option<WebSession>, url: &str) -> Self {
        Self {
            session: RefCell::new(session),
            resynced: Cell::new(false),
            explained: Cell::new(false),
            last_site: RefCell::new(url.to_owned()),
            pending: RefCell::new(Vec::new()),
        }
    }
}

/// The follow-up a sign-in landing asks of the event loop.
enum SignInAction {
    /// Put the app's cookies back and load this page again.
    Retry(String),
    /// Show the message that the window could not be signed in.
    Explain,
}

/// The title the window wears while it explains, so the taskbar says what
/// happened even when the page is behind another window.
const SIGN_IN_TITLE: &str = "Sign in to X — xrs";

/// The title while the failure page is showing.
const FAILURE_TITLE: &str = "Page didn't load — xrs";

/// What the window says when Ctrl+L copies the page's address.
const ADDRESS_COPIED: &str = "Address copied.";

/// What the window says when a link in it tries to download a file.
const DOWNLOAD_NOTICE: &str = "Downloading media to Downloads.";

/// What the window says when a page in it asks for a file.
const FILE_PICKER_NOTICE: &str =
    "Choosing files isn't available in this window. Open the page in your browser to upload files.";

/// The document-start script that stops a page's file picker before the
/// Windows dialog can open, and asks the host to say why.
///
/// The window is a signed-in view of x.com, not a place to upload your files
/// from, and a stray dialog would sit over whatever the person is doing.
const FILE_PICKER_SCRIPT: &str = r"(function () {
  try {
    function isFileInput(node) {
      return node && node.tagName === 'INPUT' && String(node.type).toLowerCase() === 'file';
    }
    function block(event) {
      event.preventDefault();
      event.stopPropagation();
      if (window.chrome && window.chrome.webview) window.chrome.webview.postMessage('xrs:file-picker');
    }
    function labelControl(node) {
      var label = node && node.closest ? node.closest('label') : null;
      return label && label.control;
    }
    document.addEventListener('click', function (event) {
      var path = event.composedPath ? event.composedPath() : [event.target];
      for (var i = 0; i < path.length; i++) {
        if (isFileInput(path[i])) { block(event); return; }
      }
      if (isFileInput(labelControl(event.target))) block(event);
    }, true);
  } catch (err) {}
})();";

/// How the window paints before the page arrives: the background colour and
/// whether the frame is dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ThemeLook {
    /// The colour the window erases itself with until the page paints.
    background: RGBA,
    /// Whether Windows should draw the dark title bar and frame.
    dark: bool,
}

/// x.com's `night_mode` value as the colours the window opens with: 0 paints
/// white, 1 the blue-grey dim and 2 the black dark. Those are `Pal::light()`,
/// `Pal::dim()` and `Pal::dark()`'s `bg` in src/ui/theme.rs, which this
/// standalone binary cannot link; a missing value keeps the app's own dark
/// default so a hand-run helper is never a white flash in dark.
fn theme_look(mode: Option<u8>) -> ThemeLook {
    match mode {
        Some(0) => ThemeLook {
            background: (0xff, 0xff, 0xff, 0xff),
            dark: false,
        },
        Some(1) => ThemeLook {
            background: (0x15, 0x20, 0x2b, 0xff),
            dark: true,
        },
        _ => ThemeLook {
            background: (0x00, 0x00, 0x00, 0xff),
            dark: true,
        },
    }
}

/// Reads a "x,y,w,h" argument.
fn parse_rect(text: &str) -> Option<Rect> {
    let mut parts = text.split(',');
    let x = parts.next()?.parse::<i32>().ok()?;
    let y = parts.next()?.parse::<i32>().ok()?;
    let w = parts.next()?.parse::<i32>().ok()?;
    let h = parts.next()?.parse::<i32>().ok()?;
    (parts.next().is_none()
        && w > 0
        && h > 0
        && x.checked_add(w).is_some()
        && y.checked_add(h).is_some())
    .then_some(Rect { x, y, w, h })
}

/// Converts a screen coordinate to whole pixels: monitor edges sit far
/// inside an `i32`, so the clamp only guards a nonsensical scale argument.
fn screen_i32(value: f64) -> i32 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "clamped to the i32 range before the cast"
    )]
    let bounded = value
        .round()
        .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    bounded
}

/// The start coordinate that centres `inner_len` inside a box starting at
/// `outer_start`. A box larger than its parent keeps the parent's start, so
/// an oversized window never hangs off the app's left or top edge.
fn centred_start(outer_start: i32, outer_len: i32, inner_len: i32) -> i32 {
    if outer_len > inner_len {
        outer_start + (outer_len - inner_len) / 2
    } else {
        outer_start
    }
}

/// The frame's four numbers as the geometry file keeps them.
fn format_geometry(rect: Rect) -> String {
    format!("{},{},{},{}", rect.x, rect.y, rect.w, rect.h)
}

/// Reads a saved frame; anything malformed counts as nothing saved, so a
/// hand-edited or half-written file simply falls back to centring.
/// The most a small state file this helper exchanges may carry: the window
/// frame, the zoom and the open-window marker are a few dozen bytes each.
const SMALL_FILE_LIMIT: u64 = 64 * 1024;

/// A small state file's text: `None` when it is missing, not UTF-8, or larger
/// than the limit (which is never read whole).
fn read_small(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    String::from_utf8(bounded_bytes(file, SMALL_FILE_LIMIT).ok()?).ok()
}

/// Up to `limit` bytes from `reader`; one byte more is an error, and the read
/// stops there, so a huge file never lands in memory.
fn bounded_bytes(mut reader: impl io::Read, limit: u64) -> io::Result<Vec<u8>> {
    use io::Read as _;
    let mut bytes = Vec::new();
    reader.by_ref().take(limit + 1).read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the state file is larger than it may be",
        ));
    }
    Ok(bytes)
}

fn parse_geometry(text: &str) -> Option<Rect> {
    parse_rect(text.trim())
}

/// Fits a remembered frame inside the work area it belongs to, so a window
/// comes back no larger than the screen and never with its title bar or its
/// right edge off it. A frame at least one pixel across is kept as a frame.
fn fit_to_work_area(rect: Rect, work: Rect) -> Rect {
    let w = rect.w.min(work.w).max(1);
    let h = rect.h.min(work.h).max(1);
    Rect {
        x: rect.x.clamp(work.x, (work.x + work.w - w).max(work.x)),
        y: rect.y.clamp(work.y, (work.y + work.h - h).max(work.y)),
        w,
        h,
    }
}

/// Whether the URL is x.com's own sign-in flow: the page a window is sent to
/// when its cookie jar has no session, even though the app's does.
fn is_sign_in_url(url: &str) -> bool {
    if !stays_on_site(url) {
        return false;
    }
    let rest = url.trim().split_once("://").map_or("", |(_, rest)| rest);
    let path = rest
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .split_once('/')
        .map_or("", |(_, path)| path);
    let path = path.trim_end_matches('/');
    // A jar with no session lands on one of x.com's sign-in shells: the older
    // /i/flow/login and /login pages, or the newer onboarding shell, which the
    // signed-in client never shows and which names `mode=login` in its query.
    if path == "i/jf/onboarding/web" {
        return rest
            .split(['?', '#'])
            .nth(1)
            .is_some_and(|query| query.split('&').any(|pair| pair == "mode=login"));
    }
    matches!(path, "i/flow/login" | "login")
}

/// `html` as a `data:` URL a webview may load, with everything outside the
/// unreserved set percent-encoded.
fn data_url(html: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::from("data:text/html;charset=utf-8,");
    for byte in html.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(*byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// The HTML inside a `data:` URL, decoded; only the tests need it.
#[cfg(test)]
fn percent_decode(url: &str) -> String {
    let body = url.split_once(',').map_or("", |(_, body)| body);
    let bytes = body.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && let Some(hex) = body.get(index + 1..index + 3)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            index += 3;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The page the window shows when the app's session could not put the sign-in
/// back: one clear sentence in the app's palette, and no page to loop on.
fn sign_in_message(theme: Option<u8>) -> String {
    let look = theme_look(theme);
    let (r, g, b, _) = look.background;
    let (fr, fg, fb) = if look.dark {
        (0xe7, 0xe9, 0xea)
    } else {
        (0x0f, 0x14, 0x19)
    };
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{SIGN_IN_TITLE}</title></head>\
         <body style=\"margin:0;height:100vh;display:flex;align-items:center;justify-content:center;\
         background:rgb({r},{g},{b});color:rgb({fr},{fg},{fb});\
         font:400 15px/20px system-ui,'Segoe UI',sans-serif;\">\
         <p style=\"max-width:420px;text-align:center;\">xrs couldn't restore your X sign-in in this window. Close it and open the page again from xrs.</p>\
         </body></html>"
    );
    data_url(&html)
}

/// Decides what happens when a page starts loading: X's sign-in flow is handled
/// here, an X page loads, and anything else follows the window's own rules.
fn sign_in_guard(state: &SignIn, url: &str) -> bool {
    if is_sign_in_url(url) {
        land_on_sign_in(state);
        return false;
    }
    if stays_on_site(url) {
        url.trim().clone_into(&mut state.last_site.borrow_mut());
    }
    follow_navigation(url)
}

/// The landing itself: put the app's cookies back the first time, and explain
/// the second time (or when there was nothing to put back), so the window
/// never bounces between x.com's sign-in flow and itself.
fn land_on_sign_in(state: &SignIn) {
    if state.session.borrow().is_some() && !state.resynced.replace(true) {
        let target = state.last_site.borrow().clone();
        state.pending.borrow_mut().push(SignInAction::Retry(target));
    } else if !state.explained.replace(true) {
        state.pending.borrow_mut().push(SignInAction::Explain);
    }
}

/// Puts the app's cookies back into the window's jar. Only cookie *names*
/// reach the log.
fn put_session_back(webview: &WebView, session: Option<&WebSession>) {
    let Some(session) = session else {
        return;
    };
    let cookies = [
        ("auth_token", Some(session.auth_token.as_str())),
        ("ct0", Some(session.ct0.as_str())),
        ("twid", session.twid.as_deref()),
    ];
    for (name, value) in cookies {
        let Some(value) = value.filter(|value| !value.is_empty()) else {
            continue;
        };
        // The flags are the ones x.com sets: the session cookie is HTTPS-only
        // and out of script's reach, while ct0 is read by the page itself, so
        // it must stay readable. Both ride only cross-site requests (None).
        let result = webview.set_cookie(
            &wry::cookie::Cookie::build((name, value.to_owned()))
                .domain(".x.com")
                .path("/")
                .secure(true)
                .http_only(name == "auth_token")
                .same_site(wry::cookie::SameSite::None)
                .build(),
        );
        if let Err(err) = result {
            log::warn!("could not put the {name} cookie back: {err}");
        }
    }
}

/// The app-offer chip: when the page on screen is one xrs draws itself (a
/// profile, a post, search, settings), a small strip offers to open it in the
/// app. The button posts \`xrs:app-open\`; the host sends the URL through the
/// app's own deep link, which brings it forward on that route.
const APP_OFFER_SCRIPT: &str = r"(function () {
  try {
    if (window.__xrsAppOfferReady) return;
    window.__xrsAppOfferReady = true;
    var bar = null;
    function close() {
      if (bar) { bar.remove(); bar = null; }
    }
    function post(text) {
      if (window.chrome && window.chrome.webview) window.chrome.webview.postMessage(text);
    }
    window.__xrsAppOffer = function (show) {
      if (!show) { close(); return; }
      if (bar) return;
      var scale = Number(window.__xrsTextScale) || 1;
      var mode = window.__xrsFixtureTheme;
      try {
        mode = (document.cookie.match(/(?:^|;\s*)xrs_theme=(\d)/) || [])[1] || mode;
      } catch (err) {}
      var contrast = !!window.__xrsHighContrast;
      var fg = contrast ? 'CanvasText' : (mode === '0' ? '#0f1419' : '#e7e9ea');
      var bg = contrast ? 'Canvas' : (mode === '0' ? '#ffffff' : (mode === '1' ? '#15202b' : '#000000'));
      var edge = contrast ? 'CanvasText' : (mode === '0' ? '#cfd9de' : '#333639');
      bar = document.createElement('div');
      bar.id = 'xrs-app-offer';
      bar.style.cssText = 'position:fixed;left:16px;bottom:16px;z-index:2147483647;display:flex;' +
        'align-items:center;flex-wrap:wrap;gap:8px;max-width:calc(100vw - 32px);box-sizing:border-box;' +
        'padding:8px 8px 8px 12px;border-radius:16px;border:' + (contrast ? '2px' : '1px') + ' solid ' +
        edge + ';background:' + bg + ';color:' + fg + ';font:400 ' + Math.round(13*scale) + 'px/' +
        Math.round(17*scale) + 'px system-ui,sans-serif;' +
        'box-shadow:0 6px 20px rgba(0,0,0,.35);';
      var label = document.createElement('span');
      label.textContent = 'This page has an xrs view';
      label.style.cssText = 'min-width:0;max-width:100%;overflow-wrap:anywhere;';
      var button = document.createElement('button');
      button.type = 'button';
      button.textContent = 'Open in xrs';
      button.style.cssText = 'max-width:100%;border:' + (contrast ? '1px solid ButtonText;' : '0;') +
        'border-radius:9999px;padding:' + Math.round(6*scale) + 'px ' + Math.round(12*scale) +
        'px;background:' + (contrast ? 'Highlight' : '#1d9bf0') + ';color:' +
        (contrast ? 'HighlightText' : '#fff') + ';font:600 ' + Math.round(13*scale) +
        'px/' + Math.round(17*scale) + 'px system-ui,sans-serif;cursor:pointer;white-space:normal;';
      button.addEventListener('click', function (event) {
        event.preventDefault();
        event.stopPropagation();
        post('xrs:app-open');
        close();
      });
      bar.append(label, button);
      document.documentElement.append(bar);
    };
  } catch (e) {}
})();";

/// The find bar: a small strip in the window's palette with an input and a
/// match count. Ctrl+F opens it, Enter and Shift+Enter step, Escape closes;
/// the search itself is `ICoreWebView2Find` in the host, which posts the counts
/// back through \`__xrsFindCount\`.
const FIND_SCRIPT: &str = r"(function () {
  try {
    var bar = null, input = null, count = null;
    function post(text) {
      if (window.chrome && window.chrome.webview) window.chrome.webview.postMessage(text);
    }
    function close() {
      if (!bar) return;
      bar.remove();
      bar = input = count = null;
      window.__xrsFindClose = null;
      post('xrs:find-close');
    }
    function open() {
      if (bar) { input.focus(); input.select(); return; }
      var scale = Number(window.__xrsTextScale) || 1;
      window.__xrsFindClose = close;
      var mode = window.__xrsFixtureTheme;
      try {
        mode = (document.cookie.match(/(?:^|;\s*)xrs_theme=(\d)/) || [])[1] || mode;
      } catch (err) {}
      var fg = mode === '0' ? '#0f1419' : '#e7e9ea';
      var bg = mode === '0' ? '#ffffff' : (mode === '1' ? '#15202b' : '#000000');
      var edge = mode === '0' ? '#cfd9de' : '#333639';
      bar = document.createElement('div');
      bar.id = 'xrs-find';
      bar.style.cssText = 'position:fixed;top:12px;right:16px;z-index:2147483647;display:flex;' +
        'align-items:center;flex-wrap:wrap;gap:8px;max-width:calc(100vw - 32px);box-sizing:border-box;' +
        'padding:6px 12px;border-radius:16px;border:1px solid ' + edge +
        ';background:' + bg + ';color:' + fg + ';font:400 ' + Math.round(14*scale) + 'px/' +
        Math.round(18*scale) + 'px system-ui,sans-serif;';
      input = document.createElement('input');
      input.id = 'xrs-find-input';
      input.type = 'search';
      input.placeholder = 'Find in page';
      input.style.cssText = 'width:min(' + Math.round(170*scale) + 'px,42vw);min-width:' +
        Math.round(80*scale) + 'px;max-width:100%;box-sizing:border-box;' +
        'border:0;outline:0;background:transparent;color:' + fg + ';font:inherit;';
      count = document.createElement('span');
      count.id = 'xrs-find-count';
      count.textContent = '0 of 0';
      count.style.cssText = 'opacity:.65;font-variant-numeric:tabular-nums;white-space:nowrap;';
      function button(label, text, action) {
        var node = document.createElement('button');
        node.type = 'button';
        node.setAttribute('aria-label', label);
        node.textContent = text;
        node.style.cssText = 'min-width:' + Math.round(28*scale) + 'px;min-height:' + Math.round(28*scale) +
          'px;padding:' + Math.round(2*scale) + 'px ' + Math.round(7*scale) + 'px;border:0;border-radius:9999px;' +
          'background:transparent;color:inherit;font:600 ' + Math.round(15*scale) + 'px/' +
          Math.round(20*scale) + 'px system-ui,sans-serif;cursor:pointer;';
        node.addEventListener('click', function () { post(action); });
        return node;
      }
      bar.append(input, count,
        button('Previous match', '↑', 'xrs:find-prev'),
        button('Next match', '↓', 'xrs:find-next'),
        button('Close find', '×', 'xrs:find-close'));
      document.documentElement.append(bar);
      input.focus();
      input.addEventListener('input', function () { post('xrs:find ' + input.value); });
      bar.addEventListener('keydown', function (event) {
        if (event.key !== 'Tab') return;
        var items = Array.prototype.slice.call(bar.querySelectorAll('input,button'));
        var index = items.indexOf(document.activeElement);
        if ((event.shiftKey && index === 0) || (!event.shiftKey && index === items.length - 1)) {
          event.preventDefault();
          items[event.shiftKey ? items.length - 1 : 0].focus();
        }
      });
      input.addEventListener('keydown', function (event) {
        if (event.key === 'Enter') {
          event.preventDefault();
          post(event.shiftKey ? 'xrs:find-prev' : 'xrs:find-next');
        } else if (event.key === 'Escape') {
          event.preventDefault();
          close();
        }
      });
    }
    // The data: fixture page is test-only; let its CDP capture open the same
    // bar and host Find API without sending keys to the desktop.
    if (location.protocol === 'data:') {
      window.__xrsFindOpen = function () { open(); post('xrs:find-open'); };
    }
    window.__xrsFindCount = function (label) {
      if (count) count.textContent = label;
    };
    document.addEventListener('keydown', function (event) {
      var key = String(event.key || '').toLowerCase();
      if (event.ctrlKey && !event.shiftKey && !event.altKey && key === 'f') {
        event.preventDefault();
        event.stopPropagation();
        open();
        post('xrs:find-open');
      } else if (key === 'escape' && bar && !input.contains(document.activeElement)) {
        close();
      }
    }, true);
  } catch (err) {}
})();";

/// A one-line notice the window draws over the page for a few seconds.
///
/// `text` is quoted through Rust's `{:?}`, so it lands in JavaScript as a
/// proper string literal and nothing in it can break out.
fn notice_script(text: &str) -> String {
    notice_script_with_contrast(text, high_contrast_enabled())
}

fn notice_script_with_contrast(text: &str, high_contrast: bool) -> String {
    let palette = if high_contrast {
        "border:2px solid CanvasText;background:Canvas;color:CanvasText;forced-color-adjust:auto;"
    } else {
        "background:#1d9bf0;color:#fff;"
    };
    format!(
        "(function(){{try{{
          var id='xrs-notice';
          var old=document.getElementById(id);
          if(old) old.remove();
          var el=document.createElement('div');
          el.id=id;
          el.textContent={text:?};
          var scale=Number(window.__xrsTextScale)||1;
          el.style.cssText='position:fixed;left:50%;bottom:24px;transform:translateX(-50%);'+
          'max-width:min(90vw,560px);box-sizing:border-box;overflow-wrap:anywhere;padding:'+Math.round(12*scale)+'px '+Math.round(16*scale)+'px;border-radius:12px;{palette}'+
            'font:400 '+Math.round(14*scale)+'px/'+Math.round(18*scale)+'px system-ui,\"Segoe UI\",sans-serif;'+
            'z-index:2147483647;box-shadow:0 6px 20px rgba(0,0,0,.35);';
          document.documentElement.appendChild(el);
          var offer=document.getElementById('xrs-app-offer');
          if(offer) offer.style.bottom=(el.getBoundingClientRect().height+40)+'px';
          setTimeout(function(){{if(el.parentNode) el.parentNode.removeChild(el);var offer=document.getElementById('xrs-app-offer');if(offer)offer.style.bottom='16px';}},6000);
        }}catch(e){{}}}})();"
    )
}

fn high_contrast_enabled() -> bool {
    dev_aid::aid("XRS_HIGH_CONTRAST").is_some_and(|value| value != "0")
}

/// What the window knows about the page on screen, for the placeholder and
/// the "this page did not load" page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum LoadPhase {
    /// Nothing has finished loading yet: the themed placeholder is showing.
    #[default]
    Loading,
    /// A page loaded.
    Ready,
    /// A page failed, and the window is showing the failure page instead.
    Failed,
}

/// The phase a finished navigation leaves.
///
/// An error is a failure, and the failure page that replaces it is not the
/// window recovering: only a page that is not our own failure page can make
/// the window ready again.
fn load_after(finished_ok: bool, is_failure_page: bool) -> LoadPhase {
    match (finished_ok, is_failure_page) {
        (true, false) => LoadPhase::Ready,
        _ => LoadPhase::Failed,
    }
}

/// Everything one turn of the event loop acts on, gathered so the turn can be
/// one small function instead of a screenful inside the loop.
struct Tick<'a> {
    window: &'a tao::window::Window,
    webview: &'a WebView,
    pending_navigation: &'a Rc<RefCell<Option<String>>>,
    zoom_actions: &'a Rc<RefCell<Vec<ZoomAction>>>,
    retry_requests: &'a Rc<RefCell<bool>>,
    load_events: &'a Rc<RefCell<Vec<bool>>>,
    notices: &'a Rc<RefCell<Vec<String>>>,
    keys: &'a Rc<RefCell<Vec<KeyAction>>>,
    find_requests: &'a Rc<RefCell<Vec<FindRequest>>>,
    find: &'a mut Option<win::Find>,
    app_offer: &'a Rc<RefCell<Option<String>>>,
    sign_in: &'a Rc<SignIn>,
    zoom_file: &'a Path,
    theme: &'a mut Option<u8>,
    showing: &'a mut Showing,
    zoom: &'a mut f64,
}

/// Acts on everything the window heard since the last turn: a popup it opened,
/// a page a later helper handed over, the app's new theme, a zoom key, the
/// Retry button, and any navigation that finished.
fn drain(tick: Tick<'_>) {
    if let Some(url) = tick.pending_navigation.borrow_mut().take() {
        open_destination(tick.webview, &url, "popup");
    }
    for request in win::take_open_requests() {
        apply_request(
            tick.webview,
            tick.window,
            request,
            tick.theme,
            tick.showing,
            tick.sign_in,
        );
    }
    let theme = *tick.theme;
    settle_load(
        tick.webview,
        tick.window,
        tick.load_events,
        tick.showing,
        theme,
    );
    apply_sign_in(tick.webview, tick.window, tick.sign_in, theme);
    for action in win::take_history_actions() {
        win::go_history(tick.webview, action);
    }
    apply_find(tick.webview, tick.find_requests, tick.find);
    apply_app_offer(tick.webview, tick.app_offer);
    let actions: Vec<KeyAction> = tick
        .keys
        .borrow_mut()
        .drain(..)
        .chain(win::take_key_actions())
        .collect();
    for action in actions {
        match action {
            KeyAction::Close => win::close_window(tick.window.hwnd()),
            KeyAction::Reload => {
                if let Err(err) = tick.webview.reload() {
                    log::warn!("could not reload the web window: {err}");
                }
            }
            KeyAction::CopyUrl => copy_address(tick.webview, tick.notices),
            KeyAction::OpenInBrowser => open_in_browser(tick.webview),
            // Printing is not offered in this window: the page is a signed-in
            // x.com view, and printing it belongs in a browser.
            KeyAction::Print => {
                if !win::show_print_ui(tick.webview) {
                    log::debug!("the WebView2 runtime cannot show its print UI");
                }
            }
        }
    }
    // Taken out of the RefCell first: evaluate_script pumps the message loop,
    // and a handler re-entering this cell while it is borrowed would panic.
    let notices: Vec<String> = std::mem::take(&mut *tick.notices.borrow_mut());
    for notice in notices {
        if let Err(err) = tick.webview.evaluate_script(&notice_script(&notice)) {
            log::warn!("could not show a notice in the web window: {err}");
        }
    }
    let zoom_actions: Vec<ZoomAction> = std::mem::take(&mut *tick.zoom_actions.borrow_mut());
    for action in zoom_actions {
        *tick.zoom = apply_zoom(
            tick.webview,
            action,
            *tick.zoom,
            tick.zoom_file,
            *tick.theme,
        );
    }
    if std::mem::take(&mut *tick.retry_requests.borrow_mut()) {
        let target = tick.showing.retry_target();
        tick.showing.phase = LoadPhase::Loading;
        tick.showing.failed = None;
        tick.showing.failure_url = None;
        open_destination(tick.webview, &target, "retry");
    }
}

/// What the event loop keeps about the page on screen.
struct Showing {
    /// The page the window was last asked for, which a forwarded request and
    /// the Retry button both go back to.
    requested: String,
    /// Where the window is in loading that page.
    phase: LoadPhase,
    /// The page that failed, for the failure page's text and its Retry.
    failed: Option<String>,
    /// The failure page it put up, so its own load is not mistaken for a
    /// fresh failure (or a recovery).
    failure_url: Option<String>,
}

impl Showing {
    fn new(url: &str) -> Self {
        Self {
            requested: url.to_owned(),
            phase: LoadPhase::Loading,
            failed: None,
            failure_url: None,
        }
    }

    /// Starts a new destination: nothing of the old page's state survives.
    fn destination(&mut self, url: &str) {
        url.clone_into(&mut self.requested);
        self.phase = LoadPhase::Loading;
        self.failed = None;
        self.failure_url = None;
    }

    /// The page Retry goes back to: the one that failed, or the page the
    /// window was asked for when the failure did not name one.
    fn retry_target(&self) -> String {
        self.failed
            .as_deref()
            .unwrap_or(self.requested.as_str())
            .to_owned()
    }
}

/// Applies the navigations that finished since the last tick: a page that
/// failed is replaced, once, by the plain-language page with its Retry button.
fn settle_load(
    webview: &WebView,
    window: &tao::window::Window,
    events: &Rc<RefCell<Vec<bool>>>,
    showing: &mut Showing,
    theme: Option<u8>,
) {
    let finished: Vec<bool> = events.borrow_mut().drain(..).collect();
    for ok in finished {
        let is_failure_page = showing.failure_url.as_deref() == webview.url().ok().as_deref();
        showing.phase = load_after(ok, is_failure_page);
        if showing.phase != LoadPhase::Failed || is_failure_page {
            continue;
        }
        let failed = webview.url().unwrap_or_else(|_| showing.requested.clone());
        log::info!("the web window could not load {}", redact_url(&failed));
        let page = failure_page(theme, &failed);
        remember_own_page(&page);
        if let Err(err) = webview.load_url(&page) {
            log::warn!("could not show the failure page: {err}");
            continue;
        }
        showing.failed = Some(failed);
        showing.failure_url = Some(page);
        window.set_title(FAILURE_TITLE);
    }
}

/// The document-start placeholder: a themed cover with one word on it, shown
/// until the page itself is ready to paint.
///
/// The colours come from `xrs_theme`, the cookie `THEME_SCRIPT` keeps, so the
/// cover is the app's palette rather than the page's own default.
const LOADING_SCRIPT: &str = r"(function () {
  try {
    var mode = (document.cookie.match(/(?:^|;\s*)xrs_theme=(\d)/) || [])[1];
    var contrast = !!window.__xrsHighContrast;
    var bg = contrast ? 'Canvas' : (mode === '0' ? '#ffffff' : (mode === '1' ? '#15202b' : '#000000'));
    var fg = contrast ? 'CanvasText' : (mode === '0' ? '#0f1419' : '#e7e9ea');
    var cover = document.createElement('div');
    cover.id = 'xrs-loading';
    cover.setAttribute('aria-hidden', 'true');
    cover.style.cssText = 'position:fixed;left:0;top:0;right:0;bottom:0;display:flex;' +
      'align-items:center;justify-content:center;background:' + bg + ';color:' + fg + ';' +
      'font:400 15px/20px system-ui,\'Segoe UI\',sans-serif;z-index:2147483647;pointer-events:none;' +
      (contrast ? 'forced-color-adjust:auto;border:2px solid CanvasText;box-sizing:border-box;' : '');
    cover.textContent = 'Loading…';
    function place() {
      var root = document.documentElement;
      if (!root) return false;
      if (!cover.parentNode) root.appendChild(cover);
      return true;
    }
    if (!place()) {
      var timer = setInterval(function () { if (place()) clearInterval(timer); }, 10);
    }
    document.addEventListener('DOMContentLoaded', function () {
      if (cover.parentNode) cover.parentNode.removeChild(cover);
    });
  } catch (err) {}
})();";

/// The page the window replaces a failed navigation with: one plain sentence,
/// the address that failed, and a Retry button that asks the host to try
/// again (the host owns the target, the page only asks).
fn failure_page(theme: Option<u8>, url: &str) -> String {
    failure_page_with_contrast(theme, url, high_contrast_enabled())
}

fn failure_page_with_contrast(theme: Option<u8>, url: &str, high_contrast: bool) -> String {
    let look = theme_look(theme);
    let (r, g, b, _) = look.background;
    let (fr, fg, fb) = if look.dark {
        (0xe7, 0xe9, 0xea)
    } else {
        (0x0f, 0x14, 0x19)
    };
    let (sr, sg, sb) = if look.dark {
        (0x71, 0x76, 0x7b)
    } else {
        (0x53, 0x64, 0x71)
    };
    let contrast_class = if high_contrast { "high-contrast" } else { "" };
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{FAILURE_TITLE}</title>\
         <style>body{{margin:0;height:100vh;display:flex;align-items:center;justify-content:center;\
         background:rgb({r},{g},{b});color:rgb({fr},{fg},{fb});\
         font:400 15px/20px system-ui,'Segoe UI',sans-serif;}}main{{max-width:440px;text-align:center;}}\
         body.high-contrast{{background:Canvas;color:CanvasText;forced-color-adjust:auto;}}\
         h1{{font-size:20px;line-height:26px;margin:0 0 8px;}}.url{{color:rgb({sr},{sg},{sb});\
         word-break:break-all;margin:0 0 20px;font-size:13px;line-height:18px;}}\
         body.high-contrast .url{{color:GrayText;}}\
         button{{font:inherit;font-weight:700;border:0;border-radius:9999px;padding:10px 20px;\
         background:rgb(0x1d,0x9b,0xf0);color:#fff;cursor:pointer;}}button:hover{{background:#1a8cd8;}}\
         body.high-contrast button{{background:Highlight;color:HighlightText;border:1px solid ButtonText;}}\
         </style></head><body class=\"{contrast_class}\"><main><h1>This page didn't load.</h1>\
         <p class=\"url\">{url}</p>\
         <p>Check your connection, then try again.</p>\
         <button id=\"xrs-retry\" type=\"button\">Try again</button></main>\
         <script>document.getElementById('xrs-retry').addEventListener('click',function(){{\
         if (window.chrome && window.chrome.webview) window.chrome.webview.postMessage('xrs:retry');\
         }});</script></body></html>"
    );
    data_url(&html)
}

/// A URL as the window compares pages: no fragment, and case folded, because
/// x.com's handles and paths do not care about case.
fn page_identity(url: &str) -> String {
    let trimmed = url.trim();
    let without_fragment = trimmed.split('#').next().unwrap_or("");
    without_fragment.trim_end_matches('/').to_ascii_lowercase()
}

/// What handing a page to a window that already shows one means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Handoff {
    /// The window is already on that page: nothing to reload.
    SamePage,
    /// A different page: load it, and start its title and loading state fresh.
    NewPage,
}

/// Whether a handed-over page is the page the window already shows.
///
/// Two destinations are not merged: only the very same page (ignoring a
/// fragment) counts as one, so opening Messages after Grok always loads
/// Messages, while asking for Messages twice does not reload it and does not
/// add a history entry.
fn handoff(current: &str, next: &str) -> Handoff {
    if page_identity(current) == page_identity(next) {
        Handoff::SamePage
    } else {
        Handoff::NewPage
    }
}

/// The zoom ladder, the same stops as `ZOOM_STEPS` in src/ui/tokens.rs (this
/// binary cannot link the app's modules), so Ctrl+plus and Ctrl+minus walk the
/// page the way the app's own Ctrl+plus and Ctrl+minus walk the shell.
const ZOOM_STEPS: [f64; 6] = [0.8, 0.9, 1.0, 1.1, 1.25, 1.5];

/// The next zoom stop in `direction` (1 = in, -1 = out) from `current`: a
/// value between stops snaps to the stop below before it moves, exactly as the
/// app's `tokens::next_zoom` does.
fn next_zoom(current: f64, direction: i32) -> f64 {
    let index = ZOOM_STEPS
        .iter()
        .rposition(|step| *step <= current + 0.001)
        .unwrap_or(0);
    let next = if direction > 0 {
        (index + 1).min(ZOOM_STEPS.len() - 1)
    } else {
        index.saturating_sub(1)
    };
    ZOOM_STEPS[next]
}

fn zoom_label(zoom: f64) -> String {
    format!("{:.0}%", zoom * 100.0)
}

/// A factor kept on the ladder's ends, so a hand-written file cannot zoom the
/// page beyond what the window offers.
fn clamp_zoom(factor: f64) -> f64 {
    factor.clamp(ZOOM_STEPS[0], ZOOM_STEPS[ZOOM_STEPS.len() - 1])
}

/// The zoom file's one number.
fn format_zoom(factor: f64) -> String {
    format!("{factor:.2}")
}

/// Reads a remembered zoom; anything malformed counts as nothing remembered.
fn parse_zoom(text: &str) -> Option<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|factor| factor.is_finite() && *factor > 0.0)
        .map(clamp_zoom)
}

/// The zoom the window is asked for: by the page over its IPC channel, or by
/// a fresh document that `WebView2` reset the zoom for.
enum ZoomAction {
    In,
    Out,
    Reset,
    /// A document just arrived; put the window's zoom on it again.
    Reapply,
}

/// Reads one IPC message from the page; anything else is ignored.
fn zoom_action(message: &str) -> Option<ZoomAction> {
    match message.trim() {
        "xrs:zoom-in" => Some(ZoomAction::In),
        "xrs:zoom-out" => Some(ZoomAction::Out),
        "xrs:zoom-reset" => Some(ZoomAction::Reset),
        _ => None,
    }
}

/// What the find bar asks of the host.
#[derive(Debug, Clone, PartialEq, Eq)]
enum FindRequest {
    /// The bar is up: get the find object ready.
    Open,
    /// Search for this term (an empty one ends the search).
    Search(String),
    /// Step to the next match, or the previous one.
    Next,
    Previous,
    /// The bar is gone: stop highlighting.
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(test)]
enum FindKeyAction {
    Next,
    Previous,
    Close,
    TabForward,
    TabBackward,
}

#[cfg(test)]
fn find_key_action(key: &str, shift: bool) -> Option<FindKeyAction> {
    match (key.to_ascii_lowercase().as_str(), shift) {
        ("enter", false) => Some(FindKeyAction::Next),
        ("enter", true) => Some(FindKeyAction::Previous),
        ("escape", _) => Some(FindKeyAction::Close),
        ("tab", false) => Some(FindKeyAction::TabForward),
        ("tab", true) => Some(FindKeyAction::TabBackward),
        _ => None,
    }
}

/// Reads a message from the find bar.
fn find_request(message: &str) -> Option<FindRequest> {
    let message = message.trim();
    match message {
        "xrs:find-open" => Some(FindRequest::Open),
        "xrs:find-next" => Some(FindRequest::Next),
        "xrs:find-prev" => Some(FindRequest::Previous),
        "xrs:find-close" => Some(FindRequest::Close),
        // An emptied box posts the bare message.
        "xrs:find" => Some(FindRequest::Search(String::new())),
        _ => message
            .strip_prefix("xrs:find ")
            .map(|term| FindRequest::Search(term.to_owned())),
    }
}

fn match_count_label(index: i32, total: i32) -> String {
    if total > 0 {
        format!("{} of {total}", index.max(1))
    } else {
        String::from("0 of 0")
    }
}

/// Whether a context menu item is one the window does not offer.
///
/// `WebView2`'s default menu carries "Inspect" (a devtools door on a
/// signed-in page), "Save as" (a file from a page that is only a view) and
/// "Print" (covered by Ctrl+P's rule); Copy, Paste, Copy link, Select all,
/// Back, Forward and Reload stay, because the window really does those.
fn blocked_menu_item(name: &str) -> bool {
    // WebView2's `Name` is the unlocalised tool name ("Print", not "Print…"),
    // so an exact comparison after dropping a trailing ellipsis is enough and
    // keeps items that merely start with the same letters.
    let name = name.trim().to_ascii_lowercase();
    let name = name.trim_end_matches(['…', '.']).trim();
    matches!(name, "inspect" | "save as" | "save page as" | "print")
}

/// A step through the window's history, as a mouse's side buttons ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HistoryAction {
    /// The back button (XBUTTON1).
    Back,
    /// The forward button (XBUTTON2).
    Forward,
}

/// The history step a mouse side button asks for, from the button id in
/// `WM_XBUTTONDOWN`'s high word: XBUTTON1 goes back and XBUTTON2 forward, as
/// in every browser, and any other button is not history at all.
fn xbutton_action(button: u32) -> Option<HistoryAction> {
    match button {
        1 => Some(HistoryAction::Back),
        2 => Some(HistoryAction::Forward),
        _ => None,
    }
}

/// What a key press in the web window does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyAction {
    /// Close the window, and with it the helper.
    Close,
    /// Load the page on screen again.
    Reload,
    /// Copy the address of the page on screen.
    CopyUrl,
    /// Open the page on screen in the system browser.
    OpenInBrowser,
    /// Ask `WebView2` for its print preview; unsupported runtimes leave it swallowed.
    Print,
}

/// The action a key press maps to, given the key's name and its modifiers.
///
/// Only combinations the window owns are taken, so the page keeps the rest:
/// Ctrl+W closes, Ctrl+R and F5 reload, Ctrl+L copies the address and
/// Ctrl+Shift+O opens it in the browser. Escape is decided by the page, which
/// posts it only when no dialog or text field is using it (see `KEYS_SCRIPT`).
fn key_action(key: &str, ctrl: bool, shift: bool) -> Option<KeyAction> {
    match (key.to_ascii_lowercase().as_str(), ctrl, shift) {
        // Escape posts the same Close as Ctrl+W; the page decides when it may.
        ("w", true, false) | ("escape", false, false) => Some(KeyAction::Close),
        ("r", true, false) | ("f5", false, false) => Some(KeyAction::Reload),
        ("l", true, false) => Some(KeyAction::CopyUrl),
        ("o", true, true) => Some(KeyAction::OpenInBrowser),
        ("p", true, false) => Some(KeyAction::Print),
        _ => None,
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WebKeyLadder {
    Close,
    FindClose,
    Reload,
    CopyUrl,
    FindOpen,
    Print,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    HistoryBack,
    HistoryForward,
}

#[cfg(test)]
fn web_key_ladder(key: &str, modifiers: (bool, bool, bool, bool)) -> Option<WebKeyLadder> {
    let (ctrl, shift, alt, find_open) = modifiers;
    let key = key.to_ascii_lowercase();
    if alt {
        return match (key.as_str(), ctrl, shift) {
            ("arrowleft", false, false) => Some(WebKeyLadder::HistoryBack),
            ("arrowright", false, false) => Some(WebKeyLadder::HistoryForward),
            _ => None,
        };
    }
    if key == "escape" && !ctrl && !shift {
        return Some(if find_open {
            WebKeyLadder::FindClose
        } else {
            WebKeyLadder::Close
        });
    }
    if ctrl {
        return match (key.as_str(), shift) {
            ("w", false) => Some(WebKeyLadder::Close),
            ("r", false) => Some(WebKeyLadder::Reload),
            ("l", false) => Some(WebKeyLadder::CopyUrl),
            ("f", false) => Some(WebKeyLadder::FindOpen),
            ("p", false) => Some(WebKeyLadder::Print),
            ("+", _) | ("=", false) => Some(WebKeyLadder::ZoomIn),
            ("-", _) | ("_", true) => Some(WebKeyLadder::ZoomOut),
            ("0", false) => Some(WebKeyLadder::ZoomReset),
            _ => None,
        };
    }
    (key == "f5" && !shift).then_some(WebKeyLadder::Reload)
}

/// Reads the message the page posts for a key press: `xrs:key <key> <mods>`,
/// where the modifiers are `c` for Ctrl and `s` for Shift.
fn key_message(message: &str) -> Option<KeyAction> {
    let rest = message.trim().strip_prefix("xrs:key ")?;
    let mut parts = rest.split_whitespace();
    let key = parts.next()?;
    let modifiers = parts.next().unwrap_or("");
    key_action(key, modifiers.contains('c'), modifiers.contains('s'))
}

/// The document-start script that reads the window's own keys and posts them
/// to the host: Ctrl+plus, Ctrl+minus and Ctrl+0 zoom the page, Ctrl+W closes
/// the window, Ctrl+R and F5 reload it, Ctrl+L copies its address and
/// Ctrl+Shift+O opens it in the browser.
///
/// Escape is only posted when the page is not using it: a dialog or a text
/// field keeps it, which is why the page, not the host, decides (the host
/// cannot see the page's focus from outside).
const KEYS_SCRIPT: &str = r"(function () {
  try {
    function post(text) {
      if (window.chrome && window.chrome.webview) window.chrome.webview.postMessage(text);
    }
    function modifiers(event) {
      return (event.ctrlKey ? 'c' : '') + (event.shiftKey ? 's' : '');
    }
    function thePageIsUsingIt(event) {
      if (event.defaultPrevented) return true;
      var el = document.activeElement;
      if (!el) return false;
      var tag = String(el.tagName || '').toLowerCase();
      if (tag === 'input' || tag === 'textarea' || tag === 'select') return true;
      if (el.isContentEditable) return true;
      return !!(el.closest && el.closest('[role=dialog],[aria-modal=true]'));
    }
    function take(event, message) {
      event.preventDefault();
      event.stopPropagation();
      post(message);
    }
    window.addEventListener('keydown', function (event) {
      if (event.altKey || event.metaKey) return;
      var key = String(event.key || '');
      var lower = key.toLowerCase();
      if (event.ctrlKey && !event.altKey && !event.metaKey) {
        if ((key === '=' && !event.shiftKey) || key === '+') return take(event, 'xrs:zoom-in');
        if (key === '-' || key === '_') return take(event, 'xrs:zoom-out');
        if (key === '0' && !event.shiftKey) return take(event, 'xrs:zoom-reset');
      }
      if (lower === 'escape') {
        if (document.getElementById('xrs-find') && typeof window.__xrsFindClose === 'function') {
          event.preventDefault();
          event.stopPropagation();
          window.__xrsFindClose();
          return;
        }
        if (thePageIsUsingIt(event)) return;
        event.preventDefault();
        post('xrs:key escape ');
        return;
      }
      if (lower === 'f5') return take(event, 'xrs:key f5 ');
      // Ctrl+F belongs to the find bar (FIND_SCRIPT).
      if (event.ctrlKey && lower === 'f' && !event.shiftKey) return;
      if (event.ctrlKey) take(event, 'xrs:key ' + lower + ' ' + modifiers(event));
    }, true);
  } catch (err) {}
})();";

/// The frame to restore, given what was saved and the work area of the
/// monitor under it.
///
/// A frame saved on a screen that is no longer attached has no work area to
/// be fitted to, and is dropped rather than clamped onto a screen it was never
/// on: the window then opens centred over the app, as on a first run.
fn remembered_frame(saved: Option<Rect>, work: Option<Rect>) -> Option<Rect> {
    let (saved, work) = (saved?, work?);
    Some(fit_to_work_area(saved, work))
}

/// The offset that centres a window's frame on `target`, a point in screen
/// pixels. The builder centres the client box, and the frame around it is
/// taller above than below, so the frame steps by however far it is off.
fn frame_nudge(frame: Rect, target: (i32, i32)) -> (i32, i32) {
    (
        target.0 - (frame.x + frame.w / 2),
        target.1 - (frame.y + frame.h / 2),
    )
}

/// The web window's rectangle, in physical pixels: about 1000x800 at the
/// app's scale, centred over the app's own window (`over`) or the monitor,
/// and clamped inside the monitor's work area.
fn placed_rect(over: Option<Rect>, monitor: Rect, scale: f64) -> Rect {
    let (w, h) = (
        screen_i32((WINDOW_WIDTH * scale).min(f64::from(monitor.w))),
        screen_i32((WINDOW_HEIGHT * scale).min(f64::from(monitor.h))),
    );
    let center = over.unwrap_or(monitor);
    let x = centred_start(center.x, center.w, w);
    let y = centred_start(center.y, center.h, h);
    Rect {
        x: x.clamp(monitor.x, (monitor.x + monitor.w - w).max(monitor.x)),
        y: y.clamp(monitor.y, (monitor.y + monitor.h - h).max(monitor.y)),
        w,
        h,
    }
}

/// Opens one x.com page in the shared web window on the signed-in profile.
///
/// This is the app's way out to flows it does not implement itself (Messages,
/// Grok, Calls, a settings row, the report flow, a creator subscription
/// page): the real web client draws them with the same login. One window per
/// helper copy: while it is up, the URL is handed to it instead of opening
/// another. Nothing is harvested and no navigation is forced on the page;
/// closing the window ends the helper.
fn open_page(
    url: &str,
    placement: &OpenPlacement,
    session: Option<WebSession>,
    status: Option<PathBuf>,
    app_exe: Option<PathBuf>,
) -> anyhow::Result<()> {
    if !stays_on_site(url)
        && !fixture_page_allowed(url, dev_aid::value("XRS_WEBVIEW_FIXTURE_PAGE").as_deref())
    {
        anyhow::bail!("only x.com pages may open in the webview");
    }

    let data_dir = data_dir();
    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("failed to create {}", data_dir.display()))?;
    let names = win::OpenNames::of_exe(&data_dir);
    if let Some(instance) = win::claim(&names.mutex) {
        // This invocation owns the web window until it closes.
        return run_open_window(
            url,
            &names,
            Some(instance),
            placement,
            session,
            status,
            app_exe,
        );
    }
    let page = win::Page {
        theme: placement.theme,
        url: url.to_owned(),
    };
    if win::forward(win::Request::Page(page), &names.marker, OPEN_FORWARD_WAIT) {
        log::info!("handed the page to the running web window");
        return Ok(());
    }
    // The owner exited during the wait (a crash leaves its marker behind;
    // the mutex frees with the process), so claim the slot back before
    // opening a fresh window at once.
    if let Some(instance) = win::claim(&names.mutex) {
        return run_open_window(
            url,
            &names,
            Some(instance),
            placement,
            session,
            status,
            app_exe,
        );
    }
    // Still held but not answering: a window of our own beats leaving the
    // person without their page.
    log::warn!("the running web window did not answer; opening another");
    run_open_window(url, &names, None, placement, session, status, app_exe)
}

fn fixture_page_allowed(url: &str, aid: Option<&str>) -> bool {
    aid.is_some_and(|value| matches!(value.trim(), "1" | "true" | "yes"))
        && url
            .trim()
            .to_ascii_lowercase()
            .starts_with("data:text/html,")
}

/// The web window's builder: painted in the app's theme, and placed where the
/// last run left it, or over the app's rectangle when it named one, otherwise
/// a sensible size the window manager places itself.
fn window_builder(placement: &OpenPlacement, remembered: Option<Rect>) -> WindowBuilder {
    let look = theme_look(placement.theme);
    let mut builder = WindowBuilder::new()
        .with_title(OPEN_TITLE)
        // tao's default class name is shared with every tao window on the
        // machine; a forwarder checks this one before it messages a window it
        // found through the marker.
        .with_window_classname(win::WINDOW_CLASS)
        // The dark frame is Windows' own immersive dark mode, which tao sets
        // from this theme.
        .with_theme(Some(if look.dark {
            Theme::Dark
        } else {
            Theme::Light
        }))
        // tao fills this in on WM_ERASEBKGND, so the frame before the page
        // paints is the theme's background, not the class brush's white.
        .with_background_color(look.background)
        .with_min_inner_size(LogicalSize::new(420.0, 600.0));
    if let Some(frame) = remembered {
        // Roughly the remembered frame for the first paint; `restore_frame`
        // sets the exact one as soon as the window exists.
        return builder
            .with_position(PhysicalPosition::new(frame.x, frame.y))
            .with_inner_size(PhysicalSize::new(frame.w, frame.h));
    }
    match placement
        .over
        .and_then(|over| win::monitor_of(over).map(|monitor| (over, monitor)))
    {
        Some((over, monitor)) => {
            let rect = placed_rect(
                Some(over),
                monitor,
                f64::from(placement.scale.unwrap_or(1.0)),
            );
            builder = builder
                .with_position(PhysicalPosition::new(rect.x, rect.y))
                .with_inner_size(PhysicalSize::new(rect.w, rect.h));
        }
        None => {
            builder = builder.with_inner_size(LogicalSize::new(WINDOW_WIDTH, WINDOW_HEIGHT));
        }
    }
    builder
}

/// The `DevTools` port a screenshot run asked for, named by
/// `XRS_WEBVIEW_CDP`; it is how an off-site link click is checked without
/// sending input to the desktop.
///
/// A debugging port is a development aid: a release build never opens one,
/// whatever its environment says.
fn cdp_port() -> Option<String> {
    dev_aid::value("XRS_WEBVIEW_CDP")
        .filter(|_| cfg!(debug_assertions))
        .filter(|port| !port.trim().is_empty())
        .map(|port| format!("--remote-debugging-port={}", port.trim()))
}

/// The window's webview: the theme script, the navigation rules, its popups
/// kept in the same window, and the optional devtools port a test may ask for.
#[expect(
    clippy::too_many_arguments,
    reason = "the window's webview takes the queues its handlers feed and its build options"
)]
fn open_webview(
    web_context: &mut WebContext,
    window: &Arc<tao::window::Window>,
    placement: &OpenPlacement,
    pending_navigation: Rc<RefCell<Option<String>>>,
    sign_in: Rc<SignIn>,
    zoom_actions: Rc<RefCell<Vec<ZoomAction>>>,
    retry_requests: Rc<RefCell<bool>>,
    notices: Rc<RefCell<Vec<String>>>,
    keys: Rc<RefCell<Vec<KeyAction>>>,
    find_requests: Rc<RefCell<Vec<FindRequest>>>,
    app_offer: Rc<RefCell<Option<String>>>,
    app_exe: Option<PathBuf>,
) -> anyhow::Result<WebView> {
    if runtime_lookup_fault_requested() {
        anyhow::bail!(
            "WebView2 runtime is unavailable (injected by XRS_TEST_WEBVIEW2_RUNTIME_MISSING)"
        );
    }
    let look = theme_look(placement.theme);
    let title_window = Arc::clone(window);
    let pending = Rc::clone(&pending_navigation);
    let cdp = cdp_port();
    // The page is loaded after the theme cookie is in the jar, so the first
    // navigation already boots in the app's palette.
    let builder = WebViewBuilder::new_with_web_context(web_context)
        // Runs before x.com's own code on every document, so the app's theme
        // is the one the page boots in.
        .with_initialization_script(THEME_SCRIPT)
        // Ctrl+plus, Ctrl+minus and Ctrl+0 arrive here as IPC messages, and the
        // event loop applies them to the page (see `apply_zoom`).
        .with_initialization_script(KEYS_SCRIPT)
        .with_initialization_script(text_scale_script())
        .with_initialization_script(FIND_SCRIPT)
        .with_initialization_script(APP_OFFER_SCRIPT)
        .with_initialization_script(if high_contrast_enabled() {
            HIGH_CONTRAST_SCRIPT
        } else {
            ""
        })
        // A themed cover until the page is ready to paint, and the Retry
        // button of the failure page talking back through the same channel.
        .with_initialization_script(LOADING_SCRIPT)
        // A page's file picker is stopped here, before Windows' dialog opens.
        .with_initialization_script(FILE_PICKER_SCRIPT)
        .with_ipc_handler({
            let zoom_actions = Rc::clone(&zoom_actions);
            let retry_requests = Rc::clone(&retry_requests);
            let notices = Rc::clone(&notices);
            let keys = Rc::clone(&keys);
            let find_requests = Rc::clone(&find_requests);
            let app_offer = Rc::clone(&app_offer);
            move |request| {
                let message = request.body();
                if message.trim() == "xrs:app-open" {
                    // The chip offers the page xrs draws; the app opens it
                    // through its own deep link (a second launch forwards it
                    // with WM_COPYDATA, raises the window and exits).
                    if let Some(url) = app_offer.borrow().clone() {
                        spawn_in_app(app_exe.as_deref(), &url);
                    }
                } else if let Some(found) = find_request(message) {
                    find_requests.borrow_mut().push(found);
                } else if let Some(action) = key_message(message) {
                    keys.borrow_mut().push(action);
                } else if let Some(action) = zoom_action(message) {
                    zoom_actions.borrow_mut().push(action);
                } else if message.trim() == "xrs:retry" {
                    *retry_requests.borrow_mut() = true;
                } else if message.trim() == "xrs:file-picker" {
                    notices.borrow_mut().push(FILE_PICKER_NOTICE.to_owned());
                }
            }
        })
        // The window only ever shows X's own pages: a link to another site
        // leaves for the system browser, where x-web would open its new tab,
        // and x.com's sign-in flow is put back from the app's session once.
        .with_navigation_handler(move |url| sign_in_guard(&sign_in, &url))
        .with_new_window_req_handler(move |url, _features| {
            match destination(&url) {
                Destination::Site => *pending.borrow_mut() = Some(url),
                Destination::Browser => win::open_external(&url),
                Destination::Ignore => log::debug!("dropped a popup to {}", redact_url(&url)),
            }
            NewWindowResponse::Deny
        })
        // Behind and around the document, so no white shows while it paints.
        .with_background_color(look.background)
        // The title follows the page the way a browser tab's does (x.com's
        // own document.title: "Messages / X", "Grok / X", ...). A title means
        // a document is live, which is when the window's zoom can be put back.
        .with_document_title_changed_handler(move |title| {
            if !title.trim().is_empty() {
                title_window.set_title(&title);
            }
            // A theme change reloads this document even when its URL is
            // unchanged; let the offer script install itself in the new one.
            *app_offer.borrow_mut() = None;
            zoom_actions.borrow_mut().push(ZoomAction::Reapply);
        })
        // The window draws no controls of its own, so WebView2's browser
        // accelerators stay on: Alt+Left/Right step back and forward.
        .with_browser_accelerator_keys(true);
    let builder = match cdp {
        Some(arguments) => builder.with_additional_browser_args(&arguments),
        None => builder,
    };
    let webview = builder
        .build(window)
        .context(
            "failed to start WebView2; check that the runtime is installed and the user-data folder is available",
        )?;
    mark_startup("webview");
    Ok(webview)
}

/// Registers the `WebView2` events the window needs: a navigation that
/// finished (so a failure can be explained) and a download starting (which is
/// stopped, and answered with a notice).
fn hook_events(
    webview: &WebView,
    load_events: &Rc<RefCell<Vec<bool>>>,
    notices: &Rc<RefCell<Vec<String>>>,
) {
    let finished = Rc::clone(load_events);
    let painted = Rc::new(Cell::new(false));
    win::on_navigation_completed(webview, move |ok| {
        if ok && !painted.replace(true) {
            mark_startup("paint");
        }
        finished.borrow_mut().push(ok);
    });
    let talk = Rc::clone(notices);
    win::on_download_starting(webview, move |notice| {
        talk.borrow_mut().push(notice.to_owned());
    });
    win::trim_context_menu(webview);
}

/// Records one startup mark for the timing aid: milliseconds from the app's
/// spawn (this process's creation) to `what`. Only `XRS_WEBVIEW_TIMING` runs
/// write anything, and only into the helper's own data directory.
fn mark_startup(what: &str) {
    if dev_aid::aid("XRS_WEBVIEW_TIMING").is_none() {
        return;
    }
    use std::io::Write as _;
    let path = data_dir().join("open-timing.log");
    let line = format!("{what} {}\n", win::ms_since_process_start());
    if let Err(err) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(line.as_bytes()))
    {
        log::debug!("could not record a startup mark: {err}");
    }
}

/// Leaves the page the window closed on where the app asked for it, so the
/// Messages badge can be read once when it was X's chat that closed.
fn leave_last_page(status: Option<&Path>, webview: &WebView) {
    let (Some(path), Ok(page)) = (status, webview.url()) else {
        return;
    };
    if let Err(err) = std::fs::write(path, page.trim()) {
        log::debug!("could not leave the closed page behind: {err}");
    }
}

/// The window's zoom, applied at once: what the last run left, or the app's
/// zoom on a first open (the remembered value wins, like the frame).
fn initial_zoom(webview: &WebView, path: &Path, app_zoom: Option<f32>) -> f64 {
    let zoom = win::saved_zoom(path)
        .or(app_zoom.map(f64::from))
        .unwrap_or(1.0);
    if let Err(err) = webview.zoom(zoom) {
        log::warn!("could not set the web window's zoom: {err}");
    }
    zoom
}

/// Puts a created window where it belongs: on the frame a previous run left,
/// or centred over the app, and on the app's virtual desktop.
fn place_window(window: &tao::window::Window, placement: &OpenPlacement, remembered: Option<Rect>) {
    match remembered {
        // The remembered frame is the whole frame, which the builder can only
        // approximate from a client size, so it is set exactly in one move.
        Some(frame) => win::restore_frame(window.hwnd(), frame),
        // The builder centred the client box; the frame around it is
        // asymmetric, so the window steps once its real frame is known.
        None => win::centre_frame(window.hwnd(), placement),
    }
    // The window opens beside the app: on its virtual desktop when the app
    // named one, then wherever XRS_DESKTOP asks (the test aid wins).
    if let Some(index) = placement.desktop.filter(|index| *index > 0)
        && let Err(err) = win::move_to_index(window.hwnd(), index - 1)
    {
        log::warn!("could not join the app's desktop {index}: {err}");
    }
    win::move_if_asked(window.hwnd());
    win::dress_window(window.hwnd());
    mark_startup("window");
}

/// Runs the shared web window: the page, its popups and any page a later
/// `--open` forwards all land in this one webview.
#[expect(
    clippy::too_many_arguments,
    reason = "the window's page, slot, placement, session, status and app are each its own"
)]
#[expect(
    clippy::too_many_lines,
    reason = "the window's build, load and event loop read as one sequence"
)]
fn run_open_window(
    url: &str,
    names: &win::OpenNames,
    instance: Option<win::Instance>,
    placement: &OpenPlacement,
    session: Option<WebSession>,
    status: Option<PathBuf>,
    app_exe: Option<PathBuf>,
) -> anyhow::Result<()> {
    let mut event_loop = EventLoop::new();
    let remembered = win::saved_frame(&names.geometry);
    let window = Arc::new(
        window_builder(placement, remembered)
            .build(&event_loop)
            .context("failed to create the web window")?,
    );
    place_window(&window, placement, remembered);

    // The same profile the sign-in helper writes, so the window is signed in.
    let mut web_context = WebContext::new(Some(data_dir()));

    // x.com opens some flows in a popup; keep them in this one window instead
    // of a second top-level window nobody manages.
    let pending_navigation: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let sign_in = Rc::new(SignIn::new(session, url));
    let zoom_actions: Rc<RefCell<Vec<ZoomAction>>> = Rc::new(RefCell::new(Vec::new()));
    let retry_requests: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));
    // Notices the page cannot draw itself, and the keys the window owns.
    let notices: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let keys: Rc<RefCell<Vec<KeyAction>>> = Rc::new(RefCell::new(Vec::new()));
    let find_requests: Rc<RefCell<Vec<FindRequest>>> = Rc::new(RefCell::new(Vec::new()));
    // The page xrs draws that is on screen, when the window is offering the
    // app for it (the chip's button posts back through the same IPC).
    let app_offer: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let webview = open_webview(
        &mut web_context,
        &window,
        placement,
        Rc::clone(&pending_navigation),
        Rc::clone(&sign_in),
        Rc::clone(&zoom_actions),
        Rc::clone(&retry_requests),
        Rc::clone(&notices),
        Rc::clone(&keys),
        Rc::clone(&find_requests),
        Rc::clone(&app_offer),
        app_exe,
    )?;
    // Every finished navigation tells the window whether the page loaded, so
    // a failure can be replaced with the plain-language page.
    let load_events: Rc<RefCell<Vec<bool>>> = Rc::new(RefCell::new(Vec::new()));
    hook_events(&webview, &load_events, &notices);

    let mut zoom = initial_zoom(&webview, &names.zoom, placement.zoom);

    set_theme_cookie(&webview, placement.theme);
    if let Err(err) = webview.load_url(url) {
        log::warn!(
            "could not load {} in the web window: {err}",
            redact_url(url)
        );
    }

    // The theme the cookie jar currently holds; a forwarded page names the
    // app's theme as it is now, so a reused window repaints when it changed.
    let mut theme = placement.theme;
    // The page the window was last asked to show, which a forwarded request
    // is compared against (see `apply_request`), and what it knows about
    // loading it.
    let mut showing = Showing::new(url);
    // The find bar's search, made when the bar is first opened.
    let mut find: Option<win::Find> = None;

    // Pages a later `--open` forwards arrive as WM_COPYDATA on this window;
    // the receiver is installed before the marker appears, so a forwarder
    // that finds the marker always finds a window that accepts its page.
    win::subclass_open_requests(window.hwnd(), &names.geometry);
    // "Open in browser" is also on the title bar's system menu.
    win::add_system_menu_item(window.hwnd());
    win::publish(names, window.hwnd());

    event_loop.run_return(|event, _target, control_flow| {
        // A page handed over by `WM_COPYDATA` is a message *sent* by another
        // process, which does not always wake a waiting loop on its own; the
        // tick drains the queue within a moment whatever the window is doing.
        *control_flow = ControlFlow::WaitUntil(Instant::now() + TICK);
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            Event::MainEventsCleared => {
                if let Some(url) = pending_navigation.borrow_mut().take() {
                    open_destination(&webview, &url, "popup");
                }
                drain(Tick {
                    window: &window,
                    webview: &webview,
                    pending_navigation: &pending_navigation,
                    zoom_actions: &zoom_actions,
                    retry_requests: &retry_requests,
                    load_events: &load_events,
                    notices: &notices,
                    keys: &keys,
                    find_requests: &find_requests,
                    find: &mut find,
                    app_offer: &app_offer,
                    sign_in: &sign_in,
                    zoom_file: &names.zoom,
                    theme: &mut theme,
                    showing: &mut showing,
                    zoom: &mut zoom,
                });
            }
            _ => {}
        }
    });

    leave_last_page(status.as_deref(), &webview);
    // Remember where the person left the window, so the next open returns to
    // it instead of centring again.
    win::save_frame(&names.geometry, window.hwnd());
    win::unpublish(names);
    drop(instance);
    Ok(())
}

/// Acts on the find bar: opens the search, runs the term, steps through the
/// matches or stops, and posts the counts back to the bar the page draws.
fn apply_find(
    webview: &WebView,
    requests: &Rc<RefCell<Vec<FindRequest>>>,
    find: &mut Option<win::Find>,
) {
    let wanted: Vec<FindRequest> = requests.borrow_mut().drain(..).collect();
    for request in wanted {
        log::debug!("find: {request:?}");
        if matches!(request, FindRequest::Open) && find.is_none() {
            *find = win::find(webview);
            if find.is_none() {
                log::warn!("this WebView2 runtime has no find API");
            }
        }
        let Some(active) = find.as_ref() else {
            continue;
        };
        match request {
            FindRequest::Open => {}
            FindRequest::Search(term) if term.is_empty() => active.stop(),
            FindRequest::Search(term) => active.search(&term),
            FindRequest::Next => active.step(true),
            FindRequest::Previous => active.step(false),
            FindRequest::Close => {
                active.stop();
                *find = None;
            }
        }
    }
    // The count events say when to look; ActiveMatchIndex counts from one, so
    // the bar shows it as it comes.
    if let Some(active) = find.as_ref()
        && active.take_changed()
    {
        let (index, total) = active.counts();
        let label = match_count_label(index, total);
        log::debug!("find counts {label}");
        if let Err(err) = webview.evaluate_script(&format!("window.__xrsFindCount({label:?})")) {
            log::debug!("could not update the find bar: {err}");
        }
    }
}

/// Copies the address of the page on screen and says so, the way Ctrl+L does
/// in a browser.
fn copy_address(webview: &WebView, notices: &Rc<RefCell<Vec<String>>>) {
    match webview.url() {
        Ok(url) if !url.trim().is_empty() => {
            win::copy_text(url.trim());
            notices.borrow_mut().push(ADDRESS_COPIED.to_owned());
        }
        Ok(_) => log::debug!("the web window has no address to copy yet"),
        Err(err) => log::warn!("could not read the web window's address: {err}"),
    }
}

/// Opens the page on screen in the system browser (Ctrl+Shift+O, or the system
/// menu's "Open in browser").
fn open_in_browser(webview: &WebView) {
    match webview.url() {
        Ok(url) if stays_on_site(&url) => win::open_external(url.trim()),
        Ok(url) => log::debug!(
            "not opening the window's {} in the browser",
            redact_url(&url)
        ),
        Err(err) => log::warn!("could not read the web window's address: {err}"),
    }
}

/// Applies one zoom request from the page and remembers the result, so the
/// window zooms the way the app's own Ctrl+plus, Ctrl+minus and Ctrl+0 do.
fn apply_zoom(
    webview: &WebView,
    action: ZoomAction,
    zoom: f64,
    path: &Path,
    theme: Option<u8>,
) -> f64 {
    let previous = zoom;
    let zoom = match action {
        ZoomAction::In => next_zoom(zoom, 1),
        ZoomAction::Out => next_zoom(zoom, -1),
        ZoomAction::Reset => 1.0,
        // WebView2 resets a document's zoom factor on every navigation, so
        // the window's zoom is put back whenever a new document arrives.
        ZoomAction::Reapply => zoom,
    };
    if let Err(err) = webview.zoom(zoom) {
        log::warn!("could not zoom the web window: {err}");
    }
    if !matches!(action, ZoomAction::Reapply) {
        win::save_zoom(path, zoom);
        if (zoom - previous).abs() > 0.0001
            && let Err(err) = webview.evaluate_script(&zoom_indicator_script(zoom, theme))
        {
            log::debug!("could not show zoom indicator: {err}");
        }
    }
    zoom
}

fn zoom_indicator_script(zoom: f64, theme: Option<u8>) -> String {
    let (background, foreground, border) = if high_contrast_enabled() {
        ("Canvas", "CanvasText", "CanvasText")
    } else {
        match theme {
            Some(0) => ("#ffffff", "#0f1419", "#cfd9de"),
            Some(1) => ("#15202b", "#e7e9ea", "#333639"),
            _ => ("#000000", "#e7e9ea", "#333639"),
        }
    };
    let scale = helper_text_scale();
    let font = (13.0 * scale).round();
    let line = (18.0 * scale).round();
    let pad_y = (7.0 * scale).round();
    let pad_x = (12.0 * scale).round();
    format!(
        "(function(){{var id='xrs-zoom-pill',n=document.getElementById(id);if(!n){{n=document.createElement('div');n.id=id;n.style.cssText='position:fixed;top:12px;right:16px;z-index:2147483647;max-width:calc(100vw - 32px);box-sizing:border-box;overflow-wrap:anywhere;padding:{pad_y}px {pad_x}px;border-radius:9999px;border:1px solid {border};background:{background};color:{foreground};font:500 {font}px/{line}px system-ui,sans-serif;box-shadow:0 2px 8px rgba(0,0,0,.2);transition:opacity .18s ease';document.documentElement.append(n)}}var find=document.getElementById('xrs-find');n.style.top=find?(find.getBoundingClientRect().bottom+10)+'px':'12px';n.textContent={:?};n.style.opacity='1';clearTimeout(window.__xrsZoomTimer);window.__xrsZoomTimer=setTimeout(function(){{n.style.opacity='0';setTimeout(function(){{n.remove()}},200)}},1300)}})()",
        zoom_label(zoom)
    )
}

/// Does what the last sign-in landing asked for: put the app's cookies back
/// and retry the page once, or replace the sign-in flow with one clear
/// sentence instead of bouncing through it again.
fn apply_sign_in(
    webview: &WebView,
    window: &tao::window::Window,
    state: &SignIn,
    theme: Option<u8>,
) {
    let actions: Vec<SignInAction> = state.pending.borrow_mut().drain(..).collect();
    for action in actions {
        match action {
            SignInAction::Retry(url) => {
                log::info!("the web window lost its sign-in; putting the app's cookies back");
                put_session_back(webview, state.session.borrow().as_ref());
                open_destination(webview, &url, "sign-in retry");
            }
            SignInAction::Explain => {
                log::warn!("the web window could not be signed in again");
                let page = sign_in_message(theme);
                remember_own_page(&page);
                if let Err(err) = webview.load_url(&page) {
                    log::warn!("could not show the sign-in message: {err}");
                }
                window.set_title(SIGN_IN_TITLE);
            }
        }
    }
}

/// Applies one request another helper copy handed to the open window: a page
/// to show, or the app's new theme to repaint the page on screen with.
fn apply_request(
    webview: &WebView,
    window: &tao::window::Window,
    request: win::Request,
    theme: &mut Option<u8>,
    showing: &mut Showing,
    sign_in: &SignIn,
) {
    match request {
        win::Request::Page(page) => {
            // The page the window was *asked* for, not the page x.com ended up
            // on: chat redirects to its PIN screen, and asking for chat again
            // must still not stack a history entry.
            if handoff(&showing.requested, &page.url) == Handoff::SamePage {
                // Asking for the page the window already shows does not
                // reload it or stack another history entry; only a theme
                // change still repaints it.
                log::debug!("the web window is already on {}", redact_url(&page.url));
                if page.theme != *theme {
                    *theme = page.theme;
                    set_theme_cookie(webview, *theme);
                    repaint_if_on_site(webview);
                }
                return;
            }
            log::debug!("showing a forwarded page in theme {:?}", page.theme);
            *theme = page.theme;
            showing.destination(&page.url);
            set_theme_cookie(webview, *theme);
            // The title belongs to the new destination: the old page's must
            // not linger while the new one loads.
            window.set_title(OPEN_TITLE);
            open_destination(webview, &page.url, "forwarded page");
        }
        win::Request::Theme(mode) => {
            log::debug!("repainting the web window in theme {mode}");
            *theme = Some(mode);
            set_theme_cookie(webview, *theme);
            repaint_if_on_site(webview);
        }
        win::Request::Session(session) => {
            // A re-login in the app: the same account with fresh cookies, so
            // the window carries on with them instead of the stale pair.
            log::info!("the app's session changed; handing it to the web window");
            put_session_back(webview, Some(&session));
            sign_in.adopt(session);
            if let Err(err) = webview.reload() {
                log::warn!("could not reload the web window: {err}");
            }
        }
        win::Request::Close => {
            // A different account (or a sign-out): the pages and history on
            // screen belong to the old one and must not stay.
            log::info!("the app's session is gone; closing the web window");
            win::close_window(window.hwnd());
        }
    }
}

/// Repaints the already-open web window in `theme`.
///
/// The app sends this when the person picks another theme: one more helper
/// copy hands the value to the window that is up and exits, so switching the
/// theme never opens a window and does nothing when none is running.
fn retint(theme: u8) {
    let names = win::OpenNames::of_exe(&data_dir());
    if win::forward(
        win::Request::Theme(theme),
        &names.marker,
        THEME_FORWARD_WAIT,
    ) {
        log::debug!("handed theme {theme} to the running web window");
    }
}

/// The document-start script that gives x.com the app's theme.
///
/// x.com reads `night_mode` from its cookie at boot, but that cookie is also
/// written by x.com's own theme switch and left behind by older runs: with two
/// values in the jar the page can read the wrong one. The app keeps its choice
/// in `xrs_theme` (one value, one writer), and this script, which runs before
/// any of x.com's own code on every document, replaces `night_mode` with it —
/// both the host-only form and the `.x.com` form a page may have left.
const THEME_SCRIPT: &str = r"(function () {
  try {
    var m = document.cookie.match(/(?:^|;\s*)xrs_theme=(\d)/);
    if (!m) return;
    document.cookie = 'night_mode=; Max-Age=0; path=/; domain=.x.com';
    document.cookie = 'night_mode=; Max-Age=0; path=/';
    document.cookie = 'night_mode=' + m[1] + '; path=/';
  } catch (e) {}
})();";

const HIGH_CONTRAST_SCRIPT: &str = "window.__xrsHighContrast = true;";

/// Writes the app's theme as the `xrs_theme` session cookie; `THEME_SCRIPT`
/// turns it into the `night_mode` value x.com reads when a page boots.
///
/// A session cookie, so it paints this window's pages and never reaches the
/// account's own theme setting, and written before every document load because
/// a reused window would otherwise keep its first theme.
fn set_theme_cookie(webview: &WebView, mode: Option<u8>) {
    let Some(mode) = mode else {
        return;
    };
    let result = webview.set_cookie(
        &wry::cookie::Cookie::build(("xrs_theme", mode.to_string()))
            .domain(".x.com")
            .path("/")
            .build(),
    );
    if let Err(err) = result {
        log::warn!("could not set the web window's theme cookie: {err}");
    }
}

/// Repaints the page the window is showing, but only when it is one of X's
/// own: a page that was handed to the browser is never reloaded here.
fn repaint_if_on_site(webview: &WebView) {
    match webview.url() {
        Ok(url) if destination(&url) == Destination::Site => {
            if let Err(err) = webview.reload() {
                log::warn!("could not repaint the web window: {err}");
            }
        }
        Ok(url) => log::debug!("left {} alone when the theme changed", redact_url(&url)),
        Err(err) => log::warn!("could not read the web window's page: {err}"),
    }
}

/// Whether a navigation may load in the window; a link to another site is
/// handed to the system browser first and never loads on the signed-in
/// session.
fn follow_navigation(url: &str) -> bool {
    match destination(url) {
        Destination::Site => true,
        Destination::Browser => {
            win::open_external(url);
            false
        }
        Destination::Ignore => {
            log::debug!("blocked a navigation to {}", redact_url(url));
            false
        }
    }
}

/// Loads one URL in the web window, or hands an off-site one to the system
/// browser; `kind` names the source that the log lines speak of.
fn open_destination(webview: &WebView, url: &str, kind: &str) {
    match destination(url) {
        Destination::Site => {
            if let Err(err) = webview.load_url(url) {
                log::warn!("failed to open a {kind} in the web window: {err}");
            }
        }
        Destination::Browser => win::open_external(url),
        Destination::Ignore => {
            log::debug!("dropped a {kind} that is not a page: {}", redact_url(url));
        }
    }
}

/// Runs the window and the `WebView2` until the session appears or the user cancels.
fn run() -> anyhow::Result<Outcome> {
    let data_dir = data_dir();
    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("failed to create {}", data_dir.display()))?;

    let mut event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title(WINDOW_TITLE)
        .with_inner_size(LogicalSize::new(480.0, 720.0))
        .with_min_inner_size(LogicalSize::new(360.0, 480.0))
        .build(&event_loop)
        .context("failed to create the sign-in window")?;

    // A dedicated data directory => a persistent cookie jar that does not
    // collide with the user's browser.
    let mut web_context = WebContext::new(Some(data_dir));

    // OAuth / SSO buttons on x.com open popups. A `WebView2` popup would be a
    // separate top-level window we cannot harvest from, so deny it and load
    // the popup URL in the same webview instead.
    let pending_navigation: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let popup_handler = Rc::clone(&pending_navigation);

    let webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(LOGIN_URL)
        .with_new_window_req_handler(move |url, _features| {
            *popup_handler.borrow_mut() = Some(url);
            NewWindowResponse::Deny
        })
        .build(&window)
        .context("failed to start WebView2; is the Microsoft Edge WebView2 runtime installed?")?;

    let mut next_poll = Instant::now() + POLL_INTERVAL;
    let mut captured: Option<Harvest> = None;
    let user_agent: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let signed_in: Arc<Mutex<bool>> = Arc::new(Mutex::new(false));

    event_loop.run_return(|event, _target, control_flow| {
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
                return;
            }
            Event::MainEventsCleared => {
                let pending = pending_navigation.borrow_mut().take();
                if let Some(url) = pending
                    && (url.starts_with("https://") || url.starts_with("http://"))
                    && let Err(err) = webview.load_url(&url)
                {
                    log::warn!("failed to open a popup url in the sign-in view: {err}");
                }

                if Instant::now() >= next_poll {
                    next_poll = Instant::now() + POLL_INTERVAL;
                    if user_agent.lock().is_none() {
                        request_user_agent(&webview, &user_agent);
                    }
                    probe_signed_in(&webview, &signed_in);
                    // Reading cookies pumps the Win32 message queue from inside this
                    // handler; a repaint arriving then re-enters tao and panics. So the
                    // cookie jar is only read once the page reports a signed-in account,
                    // with the window hidden so no WM_PAINT can be dispatched.
                    if std::mem::take(&mut *signed_in.lock()) {
                        window.set_visible(false);
                        if let Some(mut harvest) = harvest(&webview) {
                            harvest.user_agent.clone_from(&user_agent.lock());
                            captured = Some(harvest);
                            *control_flow = ControlFlow::Exit;
                            return;
                        }
                        window.set_visible(true);
                    }
                }
            }
            _ => {}
        }

        // Wake up regularly to probe the page; otherwise sleep.
        *control_flow = ControlFlow::WaitUntil(next_poll);
    });

    Ok(match captured {
        Some(harvest) => Outcome::Captured(harvest),
        None => Outcome::Cancelled,
    })
}

/// Asks the page whether an account is signed in; the answer arrives asynchronously.
fn probe_signed_in(webview: &WebView, flag: &Arc<Mutex<bool>>) {
    let flag = Arc::clone(flag);
    let result = webview.evaluate_script_with_callback(SIGNED_IN_SCRIPT, move |json| {
        if json.trim() == "true" {
            *flag.lock() = true;
        }
    });
    if let Err(err) = result {
        log::debug!("sign-in probe failed: {err}");
    }
}

/// Asks the page for `navigator.userAgent` and stores the answer once it arrives.
fn request_user_agent(webview: &WebView, slot: &Arc<Mutex<Option<String>>>) {
    let slot = Arc::clone(slot);
    let result = webview.evaluate_script_with_callback(USER_AGENT_SCRIPT, move |json| {
        if let Ok(ua) = serde_json::from_str::<String>(&json)
            && !ua.is_empty()
        {
            *slot.lock() = Some(ua);
        }
    });
    if let Err(err) = result {
        log::debug!("could not read the webview user agent yet: {err}");
    }
}

/// Collects x.com cookies and picks out the credentials once they exist.
fn harvest(webview: &WebView) -> Option<Harvest> {
    // Last value wins: X rotates ct0 and may ship several variants for
    // different paths or domains, and we want the newest one.
    let mut cookies: HashMap<String, String> = HashMap::new();
    let mut order: Vec<String> = Vec::new();

    fn record(
        cookies: &mut HashMap<String, String>,
        order: &mut Vec<String>,
        name: String,
        value: String,
    ) {
        if name.is_empty() {
            return;
        }
        if cookies.insert(name.clone(), value).is_none() {
            order.push(name);
        }
    }

    let relevant = |domain: &str| {
        let domain = domain.to_ascii_lowercase();
        domain.is_empty() || domain.ends_with("x.com") || domain.ends_with("twitter.com")
    };

    for url in ["https://x.com/", "https://api.x.com/"] {
        if let Ok(list) = webview.cookies_for_url(url) {
            for cookie in list {
                if relevant(cookie.domain().unwrap_or_default()) {
                    record(
                        &mut cookies,
                        &mut order,
                        cookie.name().to_owned(),
                        cookie.value().to_owned(),
                    );
                }
            }
        }
    }

    // Fall back to the full jar if the URL-scoped lookup came back empty.
    if cookies.is_empty()
        && let Ok(list) = webview.cookies()
    {
        for cookie in list {
            if relevant(cookie.domain().unwrap_or_default()) {
                record(
                    &mut cookies,
                    &mut order,
                    cookie.name().to_owned(),
                    cookie.value().to_owned(),
                );
            }
        }
    }

    let auth_token = cookies.get("auth_token")?.clone();
    // ct0 also exists for logged-out visitors, so auth_token is the real signal
    // that the login completed; still refuse to emit without a csrf token.
    let ct0 = cookies.get("ct0")?.clone();
    if auth_token.is_empty() || ct0.is_empty() {
        return None;
    }

    let twid = cookies
        .get("twid")
        .filter(|value| !value.is_empty())
        .cloned();
    let mut extra_cookies = Vec::new();
    for name in order {
        if name == "auth_token" || name == "ct0" || name == "twid" {
            continue;
        }
        if let Some(value) = cookies.get(&name).filter(|value| !value.is_empty()) {
            extra_cookies.push((name, value.clone()));
        }
    }

    Some(Harvest {
        auth_token,
        ct0,
        twid,
        extra_cookies,
        user_agent: None,
    })
}

/// Writes the captured session as one JSON line, the protocol with the parent.
///
/// This is the only place in the binary that writes to stdout.
#[expect(
    clippy::print_stdout,
    reason = "stdout is the IPC protocol with the parent process"
)]
fn emit_session(harvest: &Harvest) -> io::Result<()> {
    let session = OutSession {
        auth_token: &harvest.auth_token,
        ct0: &harvest.ct0,
        twid: harvest.twid.as_deref(),
        extra_cookies: &harvest.extra_cookies,
        user_agent: harvest.user_agent.as_deref(),
    };
    let line = serde_json::to_string(&session).map_err(io::Error::other)?;
    println!("{line}");
    io::stdout().flush()
}

/// The Win32 pieces of the open window: the one-window claim, forwarding and
/// the `XRS_DESKTOP` move. The helper links none of the app's modules, so
/// these mirror the shell's `win32`/`desktop` code in this standalone binary.
///
/// Only handles this process created, or the window its own marker published,
/// are ever touched: a forwarded request also checks that the marker's window
/// carries this helper's class name and that one of our executables owns it,
/// so a stale or planted marker cannot aim a session push at another program.
mod win {
    #![expect(
        unsafe_code,
        reason = "the mutex, WM_COPYDATA forwarding and virtual-desktop APIs have no safe std equivalent"
    )]

    use std::cell::Cell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use super::{DOWNLOAD_NOTICE, download_path};

    use parking_lot::Mutex;
    use windows::Win32::Foundation::{
        HWND as WHwnd, LPARAM as WLparam, LRESULT as WLresult, WPARAM as WWparam,
    };
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_COPYDATA};
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    /// The window class this helper registers. The marker only names a window
    /// of this class, so a forwarder never messages another program's window
    /// that happened to reuse a stale handle.
    pub const WINDOW_CLASS: &str = "xrs-web-window";

    /// Identifies a forwarded page inside `WM_COPYDATA` ("xwv1").
    const OPEN_TAG: usize = 0x7877_7631;
    /// The subclass id the receiver installs under.
    const OPEN_SUBCLASS: usize = 0x7877_7631;
    /// Longest page URL accepted from another process; anything larger drops.
    const MAX_URL_BYTES: usize = 8 * 1024;
    /// Longest payload accepted from another process. A page is a URL and a
    /// session push is a few hundred bytes of JSON, so anything larger is not
    /// one of ours.
    const MAX_PAYLOAD_BYTES: usize = 16 * 1024;

    /// Requests handed over by a later run, waiting for the event loop.
    static OPEN_REQUESTS: Mutex<Vec<Request>> = Mutex::new(Vec::new());

    /// Where this window remembers its frame; installed with the subclass so a
    /// move or a resize is saved the moment it happens.
    static GEOMETRY: Mutex<Option<PathBuf>> = Mutex::new(None);

    /// Key actions the system menu asked for, waiting for the event loop.
    static KEY_ACTIONS: Mutex<Vec<super::KeyAction>> = Mutex::new(Vec::new());

    /// The icon handles this window's title bar and taskbar button use. The
    /// window owns them until `WM_DESTROY`, where they are destroyed.
    static WINDOW_ICONS: Mutex<Vec<isize>> = Mutex::new(Vec::new());

    /// History steps the mouse's side buttons asked for, waiting for the loop.
    static HISTORY_ACTIONS: Mutex<Vec<super::HistoryAction>> = Mutex::new(Vec::new());

    /// The system menu's "Open in browser" id, far from the ids Windows uses.
    pub const OPEN_IN_BROWSER_ID: usize = 0x1010;

    /// The frame the window wrote last, so a repaint-driven position message
    /// does not rewrite the same numbers.
    static SAVED_FRAME: Mutex<Option<super::Rect>> = Mutex::new(None);

    /// Whether the window moved or resized since the frame was last written.
    /// A drag sends `WM_WINDOWPOSCHANGED` continuously, so the disk write waits
    /// for the move to end instead of following every message.
    static FRAME_PENDING: AtomicBool = AtomicBool::new(false);

    /// The names the shared profile's open window is claimed and published
    /// under, so different helper copies coordinate before opening the same
    /// `WebView2` user-data folder.
    pub struct OpenNames {
        /// The session-local mutex that owns the open window.
        pub mutex: String,
        /// The marker file that names the open window ("pid hwnd").
        pub marker: PathBuf,
        /// The file that remembers the window's frame between runs.
        pub geometry: PathBuf,
        /// The file that remembers the window's zoom between runs.
        pub zoom: PathBuf,
    }

    impl OpenNames {
        /// Derives one mutex and marker for the shared profile.
        pub fn of_exe(data_dir: &Path) -> Self {
            let key = format!("{:016x}", hash_path(&data_dir.display().to_string()));
            Self {
                mutex: format!("Local\\xrs-webview-open-{key}"),
                marker: data_dir.join(format!("open-window-{key}")),
                geometry: data_dir.join(format!("open-window-{key}.rect")),
                zoom: data_dir.join(format!("open-window-{key}.zoom")),
            }
        }
    }

    /// A stable 64-bit FNV-1a of `text`.
    fn hash_path(text: &str) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in text.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    /// The held mutex handle; dropped (released) when the process exits.
    #[derive(Debug)]
    pub struct Instance {
        handle: isize,
    }

    impl Drop for Instance {
        fn drop(&mut self) {
            if self.handle == 0 {
                return;
            }
            // SAFETY: the handle came from CreateMutexW and is closed once.
            unsafe {
                CloseHandle(self.handle as *mut core::ffi::c_void);
            }
        }
    }

    /// NUL-terminated UTF-16 for the W APIs.
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    /// Claims the named mutex: the holder when this call created it, `None`
    /// when another process already holds it.
    pub fn claim(name: &str) -> Option<Instance> {
        let name = wide(name);
        // SAFETY: a null security descriptor inherits the default, and the
        // name is a valid NUL-terminated UTF-16 string for the call.
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            // Without the mutex this copy still opens its own window; the
            // marker's pid check keeps forwarding honest.
            log::warn!("could not create the open-window mutex");
            return Some(Instance { handle: 0 });
        }
        // SAFETY: no Win32 call ran between CreateMutexW and this read, so the
        // thread's last error is the mutex creation result.
        let created = unsafe { GetLastError() };
        if created == ERROR_ALREADY_EXISTS {
            // SAFETY: handle is a valid mutex handle from CreateMutexW.
            unsafe {
                CloseHandle(handle);
            }
            return None;
        }
        Some(Instance {
            handle: handle as isize,
        })
    }

    /// Whether the handle names a live window.
    fn is_window(hwnd: isize) -> bool {
        use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;
        // SAFETY: IsWindow only reads the window table; any value is accepted.
        unsafe { IsWindow(hwnd as HWND) != 0 }
    }

    /// The process that owns the window, when it is live.
    fn owner_pid(hwnd: isize) -> Option<u32> {
        use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
        if !is_window(hwnd) {
            return None;
        }
        let mut pid = 0u32;
        // SAFETY: the window is live and pid points at a writable u32.
        unsafe {
            GetWindowThreadProcessId(hwnd as HWND, &raw mut pid);
        }
        (pid != 0).then_some(pid)
    }

    /// Raises the window: restores it when minimised and brings it to the
    /// front (a background process may be refused; the page still lands).
    fn focus(hwnd: isize) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
        };
        if !is_window(hwnd) {
            return;
        }
        // SAFETY: this is a live window of the current user's session.
        unsafe {
            if IsIconic(hwnd as HWND) != 0 {
                ShowWindow(hwnd as HWND, SW_RESTORE);
            }
            SetForegroundWindow(hwnd as HWND);
        }
    }

    /// A page handed to the running window: where to go, and the theme the app
    /// was wearing when it asked, so a reused window repaints in it.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Page {
        /// The app's `night_mode` value, when it named one.
        pub theme: Option<u8>,
        /// The x.com URL to load.
        pub url: String,
    }

    /// What a later helper run asks of the window that already runs.
    ///
    /// `Debug` goes through `WebSession`'s own, which redacts the cookies.
    #[derive(Clone, PartialEq, Eq)]
    pub enum Request {
        /// Show this page, in this theme when it names one.
        Page(Page),
        /// Repaint the page on screen in this theme, without moving off it.
        Theme(u8),
        /// New cookies for the same account: set them and reload the page.
        Session(super::WebSession),
        /// The app has no session for this window any more: close it.
        Close,
    }

    impl std::fmt::Debug for Request {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Page(page) => f.debug_tuple("Page").field(page).finish(),
                Self::Theme(mode) => f.debug_tuple("Theme").field(mode).finish(),
                Self::Session(session) => f.debug_tuple("Session").field(session).finish(),
                Self::Close => f.write_str("Close"),
            }
        }
    }

    /// The wire payload: an optional `t<mode>` header line, then the URL, then
    /// a NUL. A header with no URL asks for a repaint of the page on screen.
    pub fn encode_request(request: &Request) -> Vec<u8> {
        // A session and a close are their own small payloads: "s" then the
        // cookies as JSON, or "c". Cookie values never reach a command line.
        match request {
            Request::Session(session) => {
                let mut bytes = Vec::from("s".as_bytes());
                if let Ok(json) = serde_json::to_vec(session) {
                    bytes.extend_from_slice(&json);
                }
                bytes.push(0);
                return bytes;
            }
            Request::Close => return b"c\0".to_vec(),
            Request::Page(_) | Request::Theme(_) => {}
        }
        let (theme, url) = match request {
            Request::Page(page) => (page.theme, page.url.as_str()),
            Request::Theme(mode) => (Some(*mode), ""),
            Request::Session(_) | Request::Close => (None, ""),
        };
        let mut bytes = Vec::with_capacity(url.len() + 8);
        if let Some(mode) = theme {
            // A literal newline keeps the payload readable in a hex dump and
            // is what a hand-sent page uses in the tests.
            bytes.extend_from_slice(format!("t{mode}\n").as_bytes());
        }
        bytes.extend_from_slice(url.trim().as_bytes());
        bytes.push(0);
        bytes
    }

    /// Reads a payload: the header when it is there, then the text before the
    /// first NUL. A header with nothing after it is a repaint request; a page
    /// needs a URL no larger than one may be.
    fn decode_request(payload: &[u8]) -> Option<Request> {
        let end = payload.iter().position(|byte| *byte == 0)?;
        let text = std::str::from_utf8(&payload[..end]).ok()?;
        // A URL always starts with http(s); the other two are the session and
        // close requests from a re-login or a sign-out.
        if text == "c" {
            return Some(Request::Close);
        }
        if let Some(json) = text.strip_prefix('s') {
            return serde_json::from_str(json).ok().map(Request::Session);
        }
        let (theme, url) = match text.split_once('\n') {
            Some((header, rest)) => (Some(header.strip_prefix('t')?.parse().ok()?), rest),
            None => (None, text),
        };
        let url = url.trim();
        if url.is_empty() {
            return theme.map(Request::Theme);
        }
        (url.len() <= MAX_URL_BYTES).then(|| {
            Request::Page(Page {
                theme,
                url: url.to_owned(),
            })
        })
    }

    /// The window subclass that receives forwarded pages.
    ///
    /// Runs on the UI thread inside the window's message loop: it only copies
    /// the URL into the queue and returns TRUE, so nothing here can unwind
    /// into the window procedure.
    unsafe extern "system" fn open_messages(
        hwnd: WHwnd,
        message: u32,
        wparam: WWparam,
        lparam: WLparam,
        _id: usize,
        _data: usize,
    ) -> WLresult {
        if message == windows::Win32::UI::WindowsAndMessaging::WM_XBUTTONDOWN {
            // The high word of wparam names the button (XBUTTON1 or XBUTTON2).
            let button = u32::try_from(wparam.0 >> 16).unwrap_or(0) & 0xffff;
            if let Some(action) = super::xbutton_action(button) {
                HISTORY_ACTIONS.lock().push(action);
                // Taken here, so the page never sees the side button.
                return WLresult(1);
            }
        }
        // The low nibble of a system-menu id is the command's own, so both
        // sides are compared with it masked off.
        if message == windows::Win32::UI::WindowsAndMessaging::WM_SYSCOMMAND
            && (wparam.0 & 0xfff0) == (OPEN_IN_BROWSER_ID & 0xfff0)
        {
            KEY_ACTIONS.lock().push(super::KeyAction::OpenInBrowser);
            return WLresult(0);
        }
        if message == windows::Win32::UI::WindowsAndMessaging::WM_DESTROY {
            destroy_icons();
        }
        if message == windows::Win32::UI::WindowsAndMessaging::WM_WINDOWPOSCHANGED {
            // Every move and resize ends here, whether the person dragged the
            // window or something moved it for them, but a drag sends this
            // continuously: note the change, and write it once the move ends
            // or the window closes, while the helper is still alive.
            FRAME_PENDING.store(true, Ordering::Relaxed);
        }
        if writes_frame(message) {
            save_pending_frame(hwnd.0 as isize);
        }
        if message == WM_COPYDATA {
            // Only the app and another copy of this helper may steer the
            // signed-in window; anyone can find the handle in the marker and
            // send a page or a session to it, so the sender's own image is
            // checked before the payload is looked at.
            let trusted = super::sender_allowed(wparam.0.cast_signed(), process_image);
            // SAFETY: for WM_COPYDATA the sender keeps the COPYDATASTRUCT
            // and its payload alive until this returns.
            let copy = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
            if trusted && copy.dwData == OPEN_TAG && !copy.lpData.is_null() {
                let len = copy.cbData as usize;
                if len > 0 && len <= MAX_PAYLOAD_BYTES {
                    // SAFETY: the sender guarantees cbData readable bytes.
                    let bytes =
                        unsafe { std::slice::from_raw_parts(copy.lpData.cast::<u8>(), len) };
                    if let Some(request) = decode_request(bytes) {
                        push_request(request);
                    }
                }
            } else if !trusted {
                log::warn!("dropped a forwarded request from another program");
            }
            return WLresult(1);
        }
        // SAFETY: chaining to the previous subclass or window proc with the
        // same arguments is what the subclass contract requires.
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }

    /// Destroys the icons the window loaded; the window is going away and
    /// nothing else holds them.
    fn destroy_icons() {
        let icons: Vec<isize> = std::mem::take(&mut *WINDOW_ICONS.lock());
        for icon in icons {
            // SAFETY: each handle came from LoadImageW for this window and is
            // not used after the window's WM_DESTROY.
            unsafe {
                drop(windows::Win32::UI::WindowsAndMessaging::DestroyIcon(
                    windows::Win32::UI::WindowsAndMessaging::HICON(icon as *mut core::ffi::c_void),
                ));
            }
        }
    }

    /// Queues one forwarded request, warning when the queue was full.
    fn push_request(request: Request) {
        if super::queue_request(&mut OPEN_REQUESTS.lock(), request) {
            log::warn!("the request queue was full; dropped the oldest");
        }
    }

    /// Whether a message ends a move or closes the window, so the frame left
    /// behind is written then rather than on every position message.
    fn writes_frame(message: u32) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{WM_CLOSE, WM_DESTROY, WM_EXITSIZEMOVE};
        message == WM_EXITSIZEMOVE || message == WM_CLOSE || message == WM_DESTROY
    }

    /// Writes the frame a move left behind, once the move has ended.
    fn save_pending_frame(hwnd: isize) {
        if !FRAME_PENDING.swap(false, Ordering::Relaxed) {
            return;
        }
        let path = GEOMETRY.lock().clone();
        if let Some(path) = path {
            save_frame(&path, hwnd);
        }
    }

    /// Installs the forwarded-page receiver on the window this process created,
    /// and remembers the file its frame is saved in.
    pub fn subclass_open_requests(hwnd: isize, geometry: &Path) {
        *GEOMETRY.lock() = Some(geometry.to_path_buf());
        // SAFETY: hwnd is this process's own window, the callback is a valid
        // extern "system" function, and the subclass lives until the window
        // is destroyed.
        let installed = unsafe {
            SetWindowSubclass(
                WHwnd(hwnd as *mut core::ffi::c_void),
                Some(open_messages),
                OPEN_SUBCLASS,
                0,
            )
        };
        if !installed.as_bool() {
            log::warn!("could not install the page receiver; a later open starts another window");
        }
    }

    /// The window handle `WM_COPYDATA` names as the sender.
    ///
    /// Windows reads the sender's process from it, which is the only way the
    /// receiver can tell one of ours from a program that found the marker and
    /// sent a payload of its own.
    struct Sender(WHwnd);

    impl Sender {
        /// A hidden message-only window, owned by this process and never shown.
        fn create() -> Option<Self> {
            use windows::Win32::UI::WindowsAndMessaging::{
                CreateWindowExW, HWND_MESSAGE, WINDOW_EX_STYLE, WS_POPUP,
            };
            // SAFETY: a system class (no registration), a message-only parent
            // and no styles needing a client area; the handle is destroyed by
            // Drop.
            let hwnd = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    windows::core::w!("STATIC"),
                    windows::core::w!("xrs-login sender"),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    None,
                    None,
                )
            };
            hwnd.ok().map(Self)
        }
    }

    impl Drop for Sender {
        fn drop(&mut self) {
            // SAFETY: the handle is this process's own message-only window and
            // is not used again after Drop.
            unsafe {
                drop(windows::Win32::UI::WindowsAndMessaging::DestroyWindow(
                    self.0,
                ));
            }
        }
    }

    /// The executable behind a window handle, read from the process that owns
    /// it; `None` when the window or its process cannot be opened.
    fn process_image(hwnd: isize) -> Option<String> {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        };
        use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
        use windows::core::PWSTR;
        let hwnd = WHwnd(hwnd as *mut core::ffi::c_void);
        let mut pid = 0u32;
        // SAFETY: hwnd is a live window another process or the marker named,
        // and pid is a valid out-parameter.
        if unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) } == 0 || pid == 0 {
            return None;
        }
        // SAFETY: a read-only query of a live process id is what the access
        // right allows; the handle is closed below.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        let mut buffer = [0u16; 1024];
        let mut len = u32::try_from(buffer.len()).ok()?;
        // SAFETY: the buffer is writable for len UTF-16 units, and the call
        // reports how many it wrote.
        let queried = unsafe {
            QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &raw mut len,
            )
        };
        // SAFETY: the handle came from OpenProcess above and is not used again.
        unsafe {
            drop(CloseHandle(process));
        }
        queried.ok()?;
        Some(String::from_utf16_lossy(
            &buffer[..usize::try_from(len).ok()?],
        ))
    }

    /// The window class name Windows reports for `hwnd`.
    fn class_name(hwnd: isize) -> Option<String> {
        use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;
        let mut buffer = [0u16; 128];
        // SAFETY: hwnd is a live window and the buffer is writable for its
        // whole length; the call reports how many units it wrote.
        let len = unsafe { GetClassNameW(WHwnd(hwnd as *mut core::ffi::c_void), &mut buffer) };
        usize::try_from(len)
            .ok()
            .filter(|len| *len > 0)
            .map(|len| String::from_utf16_lossy(&buffer[..len]))
    }

    /// Whether a window found through the marker is this helper's own: the
    /// class it registers, and an `xrs.exe`/`xrs-login.exe` beside us behind
    /// it. A reused handle, or a window another program publishes, fails one
    /// of the two.
    ///
    /// Both image paths are resolved the same way before they are compared:
    /// the one Windows reports for a running process and the one `current_exe`
    /// answers with can be spelled differently.
    fn marker_window_allowed(class: Option<&str>, image: Option<&str>, ours: &Path) -> bool {
        class.is_some_and(|class| class.eq_ignore_ascii_case(WINDOW_CLASS))
            && image.is_some_and(|image| {
                super::sender_is_ours(
                    &super::resolved_image(Path::new(image)),
                    &super::resolved_image(ours),
                )
            })
    }

    /// Whether the live window a marker names is still the helper's own.
    fn window_is_ours(hwnd: isize) -> bool {
        let Ok(ours) = std::env::current_exe() else {
            return false;
        };
        let class = class_name(hwnd);
        let image = process_image(hwnd);
        marker_window_allowed(class.as_deref(), image.as_deref(), &ours)
    }

    /// Sends a page payload to the running window; true when it was accepted.
    fn send_url(hwnd: isize, payload: &[u8]) -> bool {
        if payload.len() > MAX_URL_BYTES {
            return false;
        }
        // A sender window names this process, which the receiver checks before
        // it reads the payload.
        let Some(sender) = Sender::create() else {
            log::warn!("could not create a window to send the request from");
            return false;
        };
        let mut data = COPYDATASTRUCT {
            dwData: OPEN_TAG,
            cbData: u32::try_from(payload.len()).unwrap_or(u32::MAX),
            lpData: payload.as_ptr().cast_mut().cast(),
        };
        // SAFETY: WM_COPYDATA copies the payload synchronously before it
        // returns, so the stack frame and the caller's bytes are valid.
        let result = unsafe {
            SendMessageW(
                WHwnd(hwnd as *mut core::ffi::c_void),
                WM_COPYDATA,
                Some(WWparam(sender.0.0 as usize)),
                Some(WLparam((&raw mut data) as isize)),
            )
        };
        result.0 == 1
    }

    /// Drains the requests forwarded to this window.
    pub fn take_open_requests() -> Vec<Request> {
        std::mem::take(&mut *OPEN_REQUESTS.lock())
    }

    /// Publishes this process's window, so a later `--open` can hand it pages.
    pub fn publish(names: &OpenNames, hwnd: isize) {
        let text = format!("{} {hwnd}\n", std::process::id());
        if let Err(err) = std::fs::write(&names.marker, text) {
            log::warn!("could not publish the open-window marker: {err}");
        }
    }

    /// Removes this process's marker when the window closed; a marker another
    /// (fallback) window overwrote in the meantime stays theirs.
    pub fn unpublish(names: &OpenNames) {
        let ours = super::read_small(&names.marker)
            .and_then(|text| parse_marker(&text))
            .is_some_and(|(pid, _)| pid == std::process::id());
        if ours
            && let Err(err) = std::fs::remove_file(&names.marker)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!("could not remove the open-window marker: {err}");
        }
    }

    /// Hands `request` to the running open window, waiting up to `wait` for it
    /// to publish; true when the window accepted it.
    #[expect(
        clippy::disallowed_methods,
        reason = "the forwarding invocation polls for the window, then exits"
    )]
    pub fn forward(request: Request, marker: &Path, wait: Duration) -> bool {
        let payload = encode_request(&request);
        let deadline = Instant::now() + wait;
        loop {
            let published = super::read_small(marker)
                .and_then(|text| parse_marker(&text))
                .and_then(|(pid, hwnd)| marker_target(pid, hwnd, owner_pid(hwnd)))
                .filter(|hwnd| window_is_ours(*hwnd));
            if let Some(hwnd) = published
                && send_url(hwnd, &payload)
            {
                focus(hwnd);
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The window a marker points at, when it is still the one that published
    /// it: the owning process is the one in the marker and still owns the
    /// handle. A marker left behind by a crash names either a dead process or
    /// a handle another process has since been given, and a page forwarded
    /// there would go nowhere. The caller also checks the window's class and
    /// image before it sends anything.
    fn marker_target(pid: u32, hwnd: isize, owner: Option<u32>) -> Option<isize> {
        (owner == Some(pid)).then_some(hwnd)
    }

    /// The published pid and window handle, when the marker parses.
    fn parse_marker(text: &str) -> Option<(u32, isize)> {
        let mut parts = text.split_whitespace();
        let pid = parts.next()?.parse().ok()?;
        let hwnd = parts.next()?.parse().ok()?;
        Some((pid, hwnd))
    }

    /// Calls `settled` with whether a navigation finished well, every time
    /// one does.
    ///
    /// wry only surfaces the *start* of a navigation, and the window has to
    /// know when a page failed to load so it can say so instead of sitting on
    /// a half-loaded page. The handler is registered on this window's own
    /// webview and the runtime keeps it alive with the webview.
    pub fn on_navigation_completed(webview: &wry::WebView, settled: impl Fn(bool) + 'static) {
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
        use webview2_com::NavigationCompletedEventHandler;
        use windows::core::Interface as _;
        let core = wry::WebViewExtWindows::webview(webview);
        let Ok(core) = core.cast::<ICoreWebView2>() else {
            log::warn!("could not hook the web window's navigation events");
            return;
        };
        let handler = NavigationCompletedEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut success = windows::core::BOOL(0);
            // SAFETY: the arguments belong to the event being delivered and
            // `success` is a writable BOOL for the call.
            match unsafe { args.IsSuccess(&raw mut success) } {
                Ok(()) => settled(success.as_bool()),
                Err(err) => log::warn!("could not read a navigation result: {err}"),
            }
            Ok(())
        }));
        let mut token = 0;
        // SAFETY: the event is registered on this window's own webview, and the
        // runtime holds the handler for as long as the webview lives.
        let added = unsafe { core.add_NavigationCompleted(&handler, &raw mut token) };
        if let Err(err) = added {
            log::warn!("could not watch the web window's navigations: {err}");
        }
    }

    /// The window's find bar search, on `WebView2`'s own find API.
    pub struct Find {
        search: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Find,
        options: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2FindOptions,
        /// Set by the two count events, cleared when the counts are read.
        changed: Rc<Cell<bool>>,
    }

    /// The window's find object, when this runtime has the find API.
    pub fn find(webview: &wry::WebView) -> Option<Find> {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_28, ICoreWebView2Environment15,
        };
        use webview2_com::{
            FindActiveMatchIndexChangedEventHandler, FindMatchCountChangedEventHandler,
        };
        use windows::core::Interface as _;
        let core = wry::WebViewExtWindows::webview(webview)
            .cast::<ICoreWebView2_28>()
            .ok()?;
        // SAFETY: Find belongs to this window's own webview.
        let find = unsafe { core.Find() }.ok()?;
        // Options come from the environment, not the webview.
        let env = wry::WebViewExtWindows::environment(webview);
        // SAFETY: the environment belongs to this window's own webview.
        let options = unsafe {
            env.cast::<ICoreWebView2Environment15>()
                .ok()?
                .CreateFindOptions()
        }
        .ok()?;
        let changed = Rc::new(Cell::new(false));
        let counts = Rc::clone(&changed);
        let on_count = FindMatchCountChangedEventHandler::create(Box::new(move |_find, _args| {
            counts.set(true);
            Ok(())
        }));
        let index = Rc::clone(&changed);
        let on_index =
            FindActiveMatchIndexChangedEventHandler::create(Box::new(move |_find, _args| {
                index.set(true);
                Ok(())
            }));
        let mut token = 0;
        // SAFETY: both events belong to this window's own find object, and the
        // runtime holds the handlers for as long as it lives.
        unsafe {
            let _watched = find.add_MatchCountChanged(&on_count, &raw mut token);
            let _watched = find.add_ActiveMatchIndexChanged(&on_index, &raw mut token);
        }
        Some(Find {
            search: find,
            options,
            changed,
        })
    }

    impl Find {
        /// Whether the counts moved since they were last read.
        pub fn take_changed(&self) -> bool {
            self.changed.replace(false)
        }

        /// The active match and the total, as last reported.
        pub fn counts(&self) -> (i32, i32) {
            let (mut index, mut total) = (0, 0);
            // SAFETY: both out-parameters are writable and belong to the call.
            unsafe {
                let _read = self.search.ActiveMatchIndex(&raw mut index);
                let _read = self.search.MatchCount(&raw mut total);
            }
            (index, total)
        }

        /// Searches the page for `term`, highlighting every match.
        pub fn search(&self, term: &str) {
            use windows::core::HSTRING;
            // SAFETY: the term lives for the call, and Start only reads the
            // options this window made.
            unsafe {
                let _set = self.options.SetFindTerm(&HSTRING::from(term));
                let _set = self.options.SetShouldHighlightAllMatches(true);
                let done =
                    webview2_com::FindStartCompletedHandler::create(Box::new(|_code| Ok(())));
                if let Err(err) = self.search.Start(&self.options, &done) {
                    log::debug!("the web window's find did not start: {err}");
                }
            }
        }

        /// Steps to the next or the previous match.
        pub fn step(&self, forward: bool) {
            // SAFETY: both calls only move this window's own find cursor.
            let moved = unsafe {
                if forward {
                    self.search.FindNext()
                } else {
                    self.search.FindPrevious()
                }
            };
            match moved {
                Ok(()) => log::debug!("find stepped {}", if forward { "next" } else { "previous" }),
                Err(err) => log::warn!("the web window's find did not step: {err}"),
            }
        }

        /// Stops the search and its highlights.
        pub fn stop(&self) {
            // SAFETY: the call only ends this window's own search.
            if let Err(err) = unsafe { self.search.Stop() } {
                log::debug!("the web window's find did not stop: {err}");
            }
        }
    }

    /// Trims the page's default context menu to what the window offers.
    ///
    /// `WebView2` builds the menu itself — Copy, Paste, Select all, Back,
    /// Reload, Save as, Print, Inspect and "Copy link" for a link — so the
    /// items the window does not mean to offer are removed from the collection
    /// before it is shown, together with a separator left dangling at an edge.
    pub fn trim_context_menu(webview: &wry::WebView) {
        use webview2_com::ContextMenuRequestedEventHandler;
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_11;
        use windows::core::Interface as _;
        let core = wry::WebViewExtWindows::webview(webview);
        // The context menu event arrived with the eleventh piece of the
        // WebView2 surface.
        let Ok(core) = core.cast::<ICoreWebView2_11>() else {
            log::warn!("could not reach the web window's context menu");
            return;
        };
        let handler = ContextMenuRequestedEventHandler::create(Box::new(|_sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            // SAFETY: the arguments describe the menu about to be shown and are
            // only read and pruned here, before it appears.
            unsafe { prune_menu(&args) };
            Ok(())
        }));
        let mut token = 0;
        // SAFETY: the event is registered on this window's own webview, and the
        // runtime holds the handler for as long as the webview lives.
        let added = unsafe { core.add_ContextMenuRequested(&handler, &raw mut token) };
        match added {
            Ok(()) => log::debug!("watching the web window's context menu"),
            Err(err) => log::warn!("could not watch the web window's context menu: {err}"),
        }
    }

    /// Removes the blocked items, then any separator left at an edge or
    /// doubled by a removal.
    ///
    /// # Safety
    ///
    /// The caller passes the event's own arguments, still inside the event
    /// callback, and nothing outlives it.
    unsafe fn prune_menu(
        args: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2ContextMenuRequestedEventArgs,
    ) {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR, ICoreWebView2ContextMenuItem,
        };
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::core::PWSTR;
        // SAFETY: the collection belongs to the event and lives for this call.
        let Ok(items) = (unsafe { args.MenuItems() }) else {
            return;
        };
        let mut count = 0u32;
        // SAFETY: the out-parameter is a writable count for the call.
        if unsafe { items.Count(&raw mut count) }.is_err() {
            return;
        }
        let name_of = |item: &ICoreWebView2ContextMenuItem| {
            let mut raw = PWSTR::null();
            // SAFETY: the out-parameter is a writable PWSTR the item fills
            // with a CoTaskMem string, freed once it has been copied.
            unsafe {
                if item.Name(&raw mut raw).is_err() {
                    return String::new();
                }
                let text = raw.to_string().unwrap_or_default();
                CoTaskMemFree(Some(raw.0.cast()));
                text
            }
        };
        let is_separator = |item: &ICoreWebView2ContextMenuItem| {
            let mut kind = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR;
            // SAFETY: the out-parameter is a writable kind for the call.
            let read = unsafe { item.Kind(&raw mut kind) };
            read.is_ok() && kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR
        };
        // Walk backwards so a removal cannot shift an index still to visit.
        let mut index = count;
        while index > 0 {
            index -= 1;
            // SAFETY: the index is inside the collection's own count.
            let Ok(item) = (unsafe { items.GetValueAtIndex(index) }) else {
                continue;
            };
            let name = name_of(&item);
            if super::blocked_menu_item(&name) {
                // SAFETY: as above; the collection is the event's own.
                let _removed = unsafe { items.RemoveValueAtIndex(index) };
                log::debug!("context menu: removed {name}");
                count -= 1;
            }
        }
        // Separators at an edge, or two in a row after a removal, go too.
        let mut index = count;
        while index > 0 {
            index -= 1;
            // SAFETY: the index is inside the collection's own count.
            let Ok(item) = (unsafe { items.GetValueAtIndex(index) }) else {
                continue;
            };
            if !is_separator(&item) {
                continue;
            }
            let neighbour_is_separator = if index + 1 >= count {
                true
            } else {
                // SAFETY: the neighbour index is inside the collection.
                unsafe { items.GetValueAtIndex(index + 1) }.is_ok_and(|next| is_separator(&next))
            };
            if index == 0 || neighbour_is_separator {
                // SAFETY: as above.
                let _removed = unsafe { items.RemoveValueAtIndex(index) };
                count -= 1;
            }
        }
    }

    /// Saves an x.com download in Downloads and notifies the app window.
    pub fn on_download_starting(webview: &wry::WebView, notify: impl Fn(&'static str) + 'static) {
        use webview2_com::DownloadStartingEventHandler;
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_4;
        use windows::core::Interface as _;
        let core = wry::WebViewExtWindows::webview(webview);
        // Downloads arrived in the fourth piece of the WebView2 surface.
        let Ok(core) = core.cast::<ICoreWebView2_4>() else {
            log::warn!("could not hook the web window's downloads");
            return;
        };
        let handler = DownloadStartingEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let saved = (|| -> anyhow::Result<()> {
                let downloads = downloads_directory()
                    .ok_or_else(|| anyhow::anyhow!("Downloads folder is unavailable"))?;
                std::fs::create_dir_all(&downloads)?;
                let destination =
                    download_path(&downloads, &suggested_download_path(&args), Path::exists);
                let destination =
                    windows::core::HSTRING::from(destination.to_string_lossy().as_ref());
                // SAFETY: the event arguments are live for this callback.
                unsafe {
                    args.SetResultFilePath(&destination)?;
                    args.SetHandled(true)?;
                }
                Ok(())
            })();
            if let Err(error) = saved {
                log::warn!("could not save download in Downloads: {error}");
                // SAFETY: cancellation is applied to this event's live args.
                let _cancelled = unsafe { args.SetCancel(true) };
                notify("Couldn't find Downloads; the download was cancelled.");
            } else {
                notify(DOWNLOAD_NOTICE);
            }
            Ok(())
        }));
        let mut token = 0;
        // SAFETY: the event is registered on this window's own webview, and the
        // runtime holds the handler for as long as the webview lives.
        let added = unsafe { core.add_DownloadStarting(&handler, &raw mut token) };
        if let Err(err) = added {
            log::warn!("could not watch the web window's downloads: {err}");
        }
    }

    /// Opens `WebView2`'s browser print preview if the runtime supports it.
    pub fn show_print_ui(webview: &wry::WebView) -> bool {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER, ICoreWebView2_16,
        };
        use windows::core::Interface as _;

        let core = wry::WebViewExtWindows::webview(webview);
        let Ok(core) = core.cast::<ICoreWebView2_16>() else {
            return false;
        };
        // SAFETY: the interface is owned by this helper's live WebView2 control.
        match unsafe { core.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER) } {
            Ok(()) => true,
            Err(error) => {
                log::warn!("WebView2 could not open its print UI: {error}");
                false
            }
        }
    }

    fn downloads_directory() -> Option<PathBuf> {
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::Win32::UI::Shell::{
            FOLDERID_Downloads, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath,
        };

        // SAFETY: this uses the static Downloads GUID and frees its CoTaskMem result.
        let path = unsafe { SHGetKnownFolderPath(&FOLDERID_Downloads, KNOWN_FOLDER_FLAG(0), None) }
            .ok()?;
        // SAFETY: `path` is the null-terminated CoTaskMem string from the call above.
        let text = unsafe {
            let text = path.to_string();
            CoTaskMemFree(Some(path.0.cast()));
            text
        };
        Some(PathBuf::from(text.ok()?))
    }

    fn suggested_download_path(
        args: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DownloadStartingEventArgs,
    ) -> String {
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::core::PWSTR;

        let mut path = PWSTR::null();
        // SAFETY: this out-pointer is owned by the live event and its returned
        // CoTaskMem string is copied and freed here.
        if unsafe { args.ResultFilePath(&raw mut path) }.is_err() || path.is_null() {
            return String::from("download");
        }
        // SAFETY: `path` is the null-terminated CoTaskMem string returned above.
        let suggested = unsafe {
            let suggested = path.to_string();
            CoTaskMemFree(Some(path.0.cast()));
            suggested
        };
        suggested.unwrap_or_default()
    }

    /// Milliseconds from this process's creation (the app's spawn) to now.
    ///
    /// The timing aid needs a clock both processes share; a `FILETIME` pair
    /// gives the window's age without asking the app for anything.
    pub fn ms_since_process_start() -> u128 {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // SAFETY: the process handle is this process, the four out-parameters
        // are writable FILETIMEs and nothing outlives the call.
        let read = unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &raw mut created,
                &raw mut exited,
                &raw mut kernel,
                &raw mut user,
            )
        };
        if read.is_err() {
            return 0;
        }
        let ticks =
            |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
        let now = || {
            use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
            // SAFETY: the call only reads the system clock.
            ticks(unsafe { GetSystemTimeAsFileTime() })
        };
        // FILETIME counts 100-nanosecond ticks since 1601.
        u128::from(now().saturating_sub(ticks(created))) / 10_000
    }

    /// The app's taskbar identity, so the web window groups under xrs's own
    /// button instead of a second one. Kept in step with `APP_USER_MODEL_ID`
    /// in src/main.rs (this binary links none of the app's modules).
    pub const APP_USER_MODEL_ID: &str = "xrs.desktop";

    /// Gives the window the xrs icon and the app's taskbar identity.
    ///
    /// The icon comes from this executable's own resources — build.rs embeds
    /// `assets/app/xrs.rc`, whose icon sits at id 1 so the window toolkit's
    /// class icon finds it — and is also set on the window itself, which is
    /// what the title bar and the taskbar button draw.
    pub fn dress_window(hwnd: isize) {
        use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
        use windows::Win32::UI::WindowsAndMessaging::{
            ICON_BIG, ICON_SMALL, LR_DEFAULTCOLOR, SendMessageW, WM_SETICON,
        };
        use windows::core::PCWSTR;
        let id: Vec<u16> = APP_USER_MODEL_ID.encode_utf16().chain(Some(0)).collect();
        // SAFETY: the id is a valid NUL-terminated UTF-16 string for the call.
        let named = unsafe { SetCurrentProcessExplicitAppUserModelID(PCWSTR(id.as_ptr())) };
        match named {
            Ok(()) => log::debug!("taskbar identity: {APP_USER_MODEL_ID}"),
            Err(_) => log::warn!("could not give the web window the app's taskbar identity"),
        }
        if !is_window(hwnd) {
            return;
        }
        // SAFETY: the icon is looked up in this process's own executable
        // (resource id 1, the one build.rs embeds), and WM_SETICON only reads
        // the handle it is given.
        unsafe {
            use windows::Win32::Foundation::{HINSTANCE, LPARAM, WPARAM};
            use windows::Win32::System::LibraryLoader::GetModuleHandleW;
            use windows::Win32::UI::WindowsAndMessaging::{IMAGE_ICON, LoadImageW};
            let Ok(module) = GetModuleHandleW(None) else {
                return;
            };
            for (which, side) in [(ICON_BIG, 32), (ICON_SMALL, 16)] {
                let icon = LoadImageW(
                    Some(HINSTANCE(module.0)),
                    // `MAKEINTRESOURCE(1)`: the resource id *is* the pointer's
                    // value, so this is an integer, not a dangling address.
                    PCWSTR(std::ptr::without_provenance::<u16>(1)),
                    IMAGE_ICON,
                    side,
                    side,
                    LR_DEFAULTCOLOR,
                );
                if let Ok(icon) = icon
                    && !icon.is_invalid()
                {
                    SendMessageW(
                        WHwnd(hwnd as *mut core::ffi::c_void),
                        WM_SETICON,
                        Some(WPARAM(usize::try_from(which).unwrap_or(0))),
                        Some(LPARAM(icon.0 as isize)),
                    );
                    WINDOW_ICONS.lock().push(icon.0 as isize);
                }
            }
        }
    }

    /// Asks the window to close, the same way the title bar's ✕ does, so the
    /// frame is still saved on the way out.
    pub fn close_window(hwnd: isize) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        if !is_window(hwnd) {
            return;
        }
        // SAFETY: PostMessage only queues a message to this process's own
        // window, and nothing outlives the call.
        unsafe {
            PostMessageW(hwnd as HWND, WM_CLOSE, 0, 0);
        }
    }

    /// Puts `text` on the clipboard as plain Unicode text.
    pub fn copy_text(text: &str) {
        use windows_sys::Win32::Foundation::{GetLastError, GlobalFree};
        use windows_sys::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
        };
        use windows_sys::Win32::System::Memory::{
            GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
        };
        /// `CF_UNICODETEXT` from winuser.h: the clipboard's UTF-16 text format.
        const CF_UNICODETEXT: u32 = 13;
        let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        let bytes = wide.len() * 2;
        // SAFETY: every handle comes from the call above it and is released on
        // every path; the global block holds the UTF-16 text until the
        // clipboard takes it over.
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                log::warn!("could not open the clipboard");
                return;
            }
            let copied = (|| {
                if EmptyClipboard() == 0 {
                    return false;
                }
                let block = GlobalAlloc(GMEM_MOVEABLE, bytes);
                if block.is_null() {
                    return false;
                }
                let target = GlobalLock(block).cast::<u16>();
                if target.is_null() {
                    GlobalFree(block);
                    return false;
                }
                std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
                if GlobalUnlock(block) == 0 && GetLastError() != 0 {
                    // 0 is also the success this call makes (the lock count
                    // reached zero); a set last-error means it failed.
                    GlobalFree(block);
                    return false;
                }
                if SetClipboardData(CF_UNICODETEXT, block).is_null() {
                    // The clipboard did not take it, so the block is ours.
                    GlobalFree(block);
                    return false;
                }
                true
            })();
            CloseClipboard();
            if !copied {
                log::warn!("could not put the address on the clipboard");
            }
        }
    }

    /// Adds "Open in browser" to the window's system menu (the one Alt+Space
    /// and the title bar show), so the action is reachable without the
    /// keyboard. The subclass turns its click into a key action.
    pub fn add_system_menu_item(hwnd: isize) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            AppendMenuW, GetSystemMenu, MF_SEPARATOR, MF_STRING,
        };
        if !is_window(hwnd) {
            return;
        }
        let label: Vec<u16> = "Open in browser".encode_utf16().chain(Some(0)).collect();
        // SAFETY: the system menu belongs to this process's own window, and
        // the label outlives both calls.
        unsafe {
            let menu = GetSystemMenu(hwnd as HWND, 0);
            if menu.is_null() {
                return;
            }
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            AppendMenuW(menu, MF_STRING, OPEN_IN_BROWSER_ID, label.as_ptr());
        }
    }

    /// The key actions the system menu asked for, waiting for the loop.
    pub fn take_key_actions() -> Vec<super::KeyAction> {
        std::mem::take(&mut *KEY_ACTIONS.lock())
    }

    /// The history steps the mouse's side buttons asked for.
    pub fn take_history_actions() -> Vec<super::HistoryAction> {
        std::mem::take(&mut *HISTORY_ACTIONS.lock())
    }

    /// Steps the window's history, the same navigation the Alt+Left and
    /// Alt+Right accelerators drive, so mouse and keyboard agree.
    pub fn go_history(webview: &wry::WebView, action: super::HistoryAction) {
        use windows::core::Interface as _;
        let core = wry::WebViewExtWindows::webview(webview);
        let Ok(core) = core.cast::<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2>()
        else {
            log::warn!("could not reach the web window's history");
            return;
        };
        // SAFETY: both calls only move this window's own history, and say so
        // with an error at either end of it.
        let moved = unsafe {
            match action {
                super::HistoryAction::Back => core.GoBack(),
                super::HistoryAction::Forward => core.GoForward(),
            }
        };
        if let Err(err) = moved {
            log::debug!("no history {action:?} to step: {err}");
        }
    }

    /// Hands a page to the system browser, where x-web opens a link to
    /// another site in a new tab: the signed-in window only shows X's pages.
    pub fn open_external(url: &str) {
        if super::address(url).is_none() || url.trim().chars().any(char::is_control) {
            log::warn!("refused to hand a non-web address to the system browser");
            return;
        }
        // Test aid: `XRS_WEBVIEW_EXTERNAL_DRY` decides and logs without
        // opening anything, so a test of the action never disturbs the person's
        // browser (the real handoff was proved with a click in r5).
        if crate::dev_aid::aid("XRS_WEBVIEW_EXTERNAL_DRY").is_some() {
            log::info!(
                "would hand {} to the system browser",
                super::redact_url(url)
            );
            return;
        }
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::{HSTRING, PCWSTR};
        let shown = super::redact_url(url);
        let target = HSTRING::from(url.trim());
        // SAFETY: an "open" verb with no parameters asks the shell for the
        // page's own handler; the strings live for the call and the window is
        // deliberately the default one.
        let result = unsafe {
            ShellExecuteW(
                None,
                windows::core::w!("open"),
                &target,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        // ShellExecuteW answers a handle above 32 on success.
        if result.0 as isize <= 32 {
            log::warn!("could not hand {shown} to the system browser");
        } else {
            log::info!("handed {shown} to the system browser");
        }
    }

    /// The window's frame as Windows reports it, in physical pixels.
    fn frame_rect(hwnd: isize) -> Option<super::Rect> {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
        if !is_window(hwnd) {
            return None;
        }
        let mut rect = RECT::default();
        // SAFETY: the window is this process's own and rect is a writable RECT.
        if unsafe { GetWindowRect(hwnd as HWND, &raw mut rect) } == 0 {
            return None;
        }
        Some(super::Rect {
            x: rect.left,
            y: rect.top,
            w: rect.right - rect.left,
            h: rect.bottom - rect.top,
        })
    }

    /// The frame a previous run left, fitted inside the work area it belongs
    /// to; `None` when nothing was saved or the screen it was on is gone, in
    /// which case the window centres over the app.
    pub fn saved_frame(path: &Path) -> Option<super::Rect> {
        let text = super::read_small(path)?;
        let saved = super::parse_geometry(&text)?;
        super::remembered_frame(Some(saved), monitor_at(saved))
    }

    /// Remembers the window's frame for the next run.
    ///
    /// A maximised or minimised window, or one too small to be a window, keeps
    /// whatever was saved before: the frame that was asked for is the useful
    /// memory, not the one Windows momentarily shows.
    pub fn save_frame(path: &Path, hwnd: isize) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsZoomed};
        if !is_window(hwnd) {
            return;
        }
        // SAFETY: both calls only read the window's own state.
        let (zoomed, iconic) = unsafe { (IsZoomed(hwnd as HWND), IsIconic(hwnd as HWND)) };
        if zoomed != 0 || iconic != 0 {
            return;
        }
        let Some(frame) = frame_rect(hwnd) else {
            return;
        };
        if frame.w < super::MIN_SAVED || frame.h < super::MIN_SAVED {
            return;
        }
        let mut last = SAVED_FRAME.lock();
        if *last == Some(frame) {
            return;
        }
        *last = Some(frame);
        drop(last);
        if let Err(err) = std::fs::write(path, super::format_geometry(frame)) {
            log::warn!("could not remember the web window's frame: {err}");
        }
    }

    /// The zoom a previous run left, or `None` when nothing usable was saved.
    pub fn saved_zoom(path: &Path) -> Option<f64> {
        super::parse_zoom(&super::read_small(path)?)
    }

    /// Remembers the page zoom for the next run.
    pub fn save_zoom(path: &Path, factor: f64) {
        if let Err(err) = std::fs::write(path, super::format_zoom(factor)) {
            log::warn!("could not remember the web window's zoom: {err}");
        }
    }

    /// Puts the created window's frame exactly where the last run left it, so
    /// the remembered rectangle is the one the next close saves again.
    pub fn restore_frame(hwnd: isize, frame: super::Rect) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
        };
        // SAFETY: hwnd is this process's own window; the z-order and activation
        // are left alone.
        let moved = unsafe {
            SetWindowPos(
                hwnd as HWND,
                std::ptr::null_mut(),
                frame.x,
                frame.y,
                frame.w,
                frame.h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        if moved == 0 {
            log::debug!("could not restore the web window's frame");
        }
    }

    /// Centres the created window's frame over the app's rectangle. The builder
    /// centres the client box, but the frame around it is asymmetric (a title
    /// bar above the client and a thin border below), so the visible window
    /// steps once, now that its real size is known.
    pub fn centre_frame(hwnd: isize, placement: &super::OpenPlacement) {
        let Some(over) = placement.over else {
            return;
        };
        let Some(frame) = frame_rect(hwnd) else {
            return;
        };
        let target = (over.x + over.w / 2, over.y + over.h / 2);
        let (dx, dy) = super::frame_nudge(frame, target);
        if dx == 0 && dy == 0 {
            return;
        }
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
        };
        // SAFETY: hwnd is this process's own window; the size, z-order and
        // activation are all left alone.
        let moved = unsafe {
            SetWindowPos(
                hwnd as HWND,
                std::ptr::null_mut(),
                frame.x + dx,
                frame.y + dy,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        if moved == 0 {
            log::debug!("could not centre the web window over the app");
        }
    }

    /// The work area of the screen `rect`'s centre sits on, or `None` when no
    /// attached screen covers that point (a screen that was unplugged since).
    pub fn monitor_at(rect: super::Rect) -> Option<super::Rect> {
        monitor_work(rect, false)
    }

    /// The work area of the monitor `rect` sits on (its centre picks it),
    /// in physical pixels; the web window clamps inside it.
    pub fn monitor_of(rect: super::Rect) -> Option<super::Rect> {
        monitor_work(rect, true)
    }

    /// The work area of the screen under `rect`'s centre; `nearest` answers
    /// with the closest screen when that point is on none.
    fn monitor_work(rect: super::Rect, nearest: bool) -> Option<super::Rect> {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO,
            MonitorFromPoint,
        };
        let point = POINT {
            x: rect.x.saturating_add(rect.w) / 2,
            y: rect.y.saturating_add(rect.h) / 2,
        };
        let flags = if nearest {
            MONITOR_DEFAULTTONEAREST
        } else {
            MONITOR_DEFAULTTONULL
        };
        // SAFETY: the point is plain values, and the flag decides whether a
        // point on no screen answers with the nearest one or with null.
        let monitor = unsafe { MonitorFromPoint(point, flags) };
        if monitor.is_null() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: u32::try_from(size_of::<MONITORINFO>()).ok()?,
            ..Default::default()
        };
        // SAFETY: the handle came from MonitorFromPoint and info is a
        // writable MONITORINFO of the size its cbSize declares.
        if unsafe { GetMonitorInfoW(monitor, &raw mut info) } == 0 {
            return None;
        }
        let work = info.rcWork;
        Some(super::Rect {
            x: work.left,
            y: work.top,
            w: work.right - work.left,
            h: work.bottom - work.top,
        })
    }

    /// Moves this process's own window to the desktop at `index` (0-based) in
    /// the shell's desktop list; the app names its own so the web window
    /// opens beside it.
    pub fn move_to_index(hwnd: isize, index: usize) -> Result<(), String> {
        imp::move_to(hwnd, index)
    }

    /// Moves this process's own window to the `XRS_DESKTOP` desktop (1-based),
    /// so a test run never pops up on the desktop the person is working on.
    pub fn move_if_asked(hwnd: isize) {
        let Some(index) = wanted_index(crate::dev_aid::value("XRS_DESKTOP").as_deref()) else {
            return;
        };
        match imp::move_to(hwnd, index) {
            Ok(()) => log::info!("moved the web window to virtual desktop {}", index + 1),
            Err(error) => log::warn!("XRS_DESKTOP={}: {error}", index + 1),
        }
    }

    /// Parses `XRS_DESKTOP` into a 0-based desktop index.
    fn wanted_index(value: Option<&str>) -> Option<usize> {
        value?.trim().parse::<usize>().ok()?.checked_sub(1)
    }

    /// Splits the registry blob into 16-byte GUID chunks and picks one.
    fn guid_bytes(blob: &[u8], index: usize) -> Option<[u8; 16]> {
        blob.as_chunks::<16>().0.get(index).copied()
    }

    #[cfg(windows)]
    mod imp {
        use std::ffi::c_void;

        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Com::{
            CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        };
        use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
        use windows::core::GUID;
        use windows_sys::Win32::System::Registry::{
            HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW,
        };

        fn wide(text: &str) -> Vec<u16> {
            text.encode_utf16().chain(Some(0)).collect()
        }

        fn desktop_ids() -> Result<Vec<u8>, String> {
            let key =
                wide("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VirtualDesktops");
            let name = wide("VirtualDesktopIDs");
            let mut blob = vec![0_u8; 16 * 64];
            let mut size = u32::try_from(blob.len()).map_err(|e| e.to_string())?;
            // SAFETY: key/name are NUL-terminated UTF-16 that outlive the call;
            // blob is writable for `size` bytes and size is updated in place.
            let status = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    RRF_RT_REG_BINARY,
                    std::ptr::null_mut(),
                    blob.as_mut_ptr().cast::<c_void>(),
                    &raw mut size,
                )
            };
            if status != 0 {
                return Err(format!("VirtualDesktopIDs not readable (status {status})"));
            }
            blob.truncate(size as usize);
            Ok(blob)
        }

        pub fn move_to(hwnd: isize, index: usize) -> Result<(), String> {
            let blob = desktop_ids()?;
            let bytes = super::guid_bytes(&blob, index)
                .ok_or_else(|| format!("only {} virtual desktop(s) exist", blob.len() / 16))?;
            // The registry stores GUIDs in their in-memory (mixed-endian)
            // layout, which is exactly GUID's field layout on little-endian
            // Windows.
            let guid = GUID {
                data1: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
                data2: u16::from_le_bytes([bytes[4], bytes[5]]),
                data3: u16::from_le_bytes([bytes[6], bytes[7]]),
                data4: [
                    bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14],
                    bytes[15],
                ],
            };
            // SAFETY: COM calls on the UI thread; the manager is dropped here
            // and hwnd is this process's own live window.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let manager: IVirtualDesktopManager =
                    CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL)
                        .map_err(|e| format!("VirtualDesktopManager: {e:?}"))?;
                manager
                    .MoveWindowToDesktop(HWND(hwnd as *mut c_void), &raw const guid)
                    .map_err(|e| format!("MoveWindowToDesktop: {e:?}"))
            }
        }
    }

    #[cfg(not(windows))]
    mod imp {
        pub fn move_to(_hwnd: isize, _index: usize) -> Result<(), String> {
            Err("virtual desktops are Windows-only".to_owned())
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{
            MAX_URL_BYTES, OpenNames, Page, Request, decode_request, encode_request, hash_path,
            parse_marker, wanted_index,
        };

        /// A page request with the app's theme attached.
        fn page(theme: Option<u8>, url: &str) -> Request {
            Request::Page(Page {
                theme,
                url: url.to_owned(),
            })
        }

        #[test]
        fn a_stale_marker_is_not_a_target() {
            use super::marker_target;
            // The marker's own process still owns the window: usable.
            assert_eq!(marker_target(4242, 131_074, Some(4242)), Some(131_074));
            // The process is gone (owner unknown), so the handle is not ours
            // to message.
            assert_eq!(marker_target(4242, 131_074, None), None);
            // The handle now belongs to another process (Windows reused it):
            // the marker is stale and must not be forwarded to.
            assert_eq!(marker_target(4242, 131_074, Some(9999)), None);
        }

        #[test]
        fn a_marker_only_names_a_window_of_this_helper() {
            use super::{WINDOW_CLASS, marker_window_allowed};
            use std::path::Path;
            let ours = Path::new(r"C:\Users\me\AppData\Local\xrs\xrs-login.exe");
            let image = r"C:\Users\me\AppData\Local\xrs\xrs-login.exe";
            assert!(marker_window_allowed(Some(WINDOW_CLASS), Some(image), ours));
            // Windows class names compare without case.
            assert!(marker_window_allowed(
                Some("XRS-WEB-WINDOW"),
                Some(image),
                ours
            ));
            // Another program's class, even for a window in our process.
            assert!(!marker_window_allowed(
                Some("Window Class"),
                Some(image),
                ours
            ));
            // Our class, but a copy of the helper somewhere else.
            assert!(!marker_window_allowed(
                Some(WINDOW_CLASS),
                Some(r"C:\Windows\System32\xrs-login.exe"),
                ours
            ));
            assert!(!marker_window_allowed(
                Some(WINDOW_CLASS),
                Some(r"C:\Games\other.exe"),
                ours
            ));
            // A handle that is gone answers neither question.
            assert!(!marker_window_allowed(None, None, ours));
        }
        #[test]
        fn the_marker_parses_a_pid_and_handle() {
            assert_eq!(parse_marker("4242 131074\n"), Some((4242, 131_074)));
            assert_eq!(parse_marker("4242"), None);
            assert_eq!(parse_marker(""), None);
            assert_eq!(parse_marker("not a handle"), None);
        }

        #[test]
        fn the_frame_is_written_when_a_move_ends_not_on_every_position_message() {
            use super::writes_frame;
            use windows::Win32::UI::WindowsAndMessaging::{
                WM_CLOSE, WM_DESTROY, WM_EXITSIZEMOVE, WM_WINDOWPOSCHANGED,
            };
            // A drag sends this continuously; it only marks the frame pending.
            assert!(!writes_frame(WM_WINDOWPOSCHANGED));
            assert!(writes_frame(WM_EXITSIZEMOVE));
            assert!(writes_frame(WM_CLOSE));
            assert!(writes_frame(WM_DESTROY));
        }

        #[test]
        fn a_page_payload_round_trips_and_is_bounded() {
            let url = "https://x.com/i/chat/1-2?x=1";
            let bytes = encode_request(&page(Some(2), url));
            assert_eq!(bytes.last(), Some(&0));
            assert_eq!(decode_request(&bytes), Some(page(Some(2), url)));
            // Without a theme the payload is the bare URL.
            assert_eq!(
                decode_request(&encode_request(&page(None, "https://x.com/i/grok"))),
                Some(page(None, "https://x.com/i/grok"))
            );
            // The payload stops at its terminator and drops junk, and the URL
            // is trimmed before it is kept.
            let trailing = b"https://x.com/i/calls\0rest".to_vec();
            assert_eq!(
                decode_request(&trailing),
                Some(page(None, "https://x.com/i/calls"))
            );
            assert_eq!(
                decode_request(&encode_request(&page(Some(1), "  /i/grok  "))),
                Some(page(Some(1), "/i/grok"))
            );
            assert_eq!(
                decode_request(b"https://x.com"),
                None,
                "unterminated is dropped"
            );
            assert_eq!(decode_request(b"\0"), None, "empty is dropped");
            assert_eq!(decode_request(b"t9"), None, "unterminated is dropped");
            assert_eq!(decode_request(b"tx\n/i/grok\0"), None, "a bad header drops");
            assert_eq!(
                decode_request(&[0xff, 0xfe, 0]),
                None,
                "invalid UTF-8 is dropped"
            );
            let huge = "x".repeat(MAX_URL_BYTES + 1);
            assert_eq!(
                decode_request(&encode_request(&page(None, &huge))),
                None,
                "oversized is dropped"
            );
        }

        #[test]
        fn a_session_push_and_a_close_round_trip() {
            use super::{Request, decode_request, encode_request};
            use crate::WebSession;
            let session = WebSession {
                auth_token: "new-token".to_owned(),
                ct0: "0123456789abcdef".to_owned(),
                twid: Some("u%3D42".to_owned()),
            };
            let bytes = encode_request(&Request::Session(session.clone()));
            // The cookies travel in the payload, never on a command line.
            assert_eq!(bytes[0], b's');
            assert_eq!(bytes.last(), Some(&0));
            assert_eq!(decode_request(&bytes), Some(Request::Session(session)));
            // A session without a twid is still a session.
            let minimal = WebSession {
                auth_token: "tok".to_owned(),
                ct0: "csrf".to_owned(),
                twid: None,
            };
            assert_eq!(
                decode_request(&encode_request(&Request::Session(minimal.clone()))),
                Some(Request::Session(minimal))
            );
            // A close is the smallest payload there is.
            assert_eq!(
                decode_request(&encode_request(&Request::Close)),
                Some(Request::Close)
            );
            // A malformed session is dropped, not turned into a page.
            assert_eq!(decode_request(b"snonsense\0"), None);
        }

        #[test]
        fn a_theme_payload_names_no_page() {
            // A header with no URL is the app saying "repaint what is there",
            // which is how a theme change reaches an open window.
            let bytes = encode_request(&Request::Theme(0));
            assert_eq!(bytes, b"t0\n\0".to_vec());
            assert_eq!(decode_request(&bytes), Some(Request::Theme(0)));
            // The bare header line is the whole payload, so nothing in it can
            // ever be read as a page to load.
            assert_eq!(decode_request(b"t2\n\0"), Some(Request::Theme(2)));
            // Anything that is not a mode number is not a request at all.
            assert_eq!(decode_request(b"tx\n\0"), None);
            assert_eq!(decode_request(b"t\n\0"), None);
            assert_eq!(decode_request(b"theme\n\0"), None);
            // A mode the helper does not know still parses as a number, and
            // the window keeps its dark default for it.
            assert_eq!(decode_request(b"t7\n\0"), Some(Request::Theme(7)));
        }

        #[test]
        fn helper_copies_share_the_user_data_lock_and_marker() {
            let dir = std::path::Path::new("C:\\webview");
            let a = OpenNames::of_exe(dir);
            let b = OpenNames::of_exe(dir);
            let c = OpenNames::of_exe(std::path::Path::new("C:\\other-profile"));
            assert_eq!(a.mutex, b.mutex);
            assert_eq!(a.marker, b.marker);
            assert_eq!(a.geometry, b.geometry);
            assert_ne!(a.mutex, c.mutex, "another profile keeps its own window");
            assert_ne!(a.geometry, c.geometry, "and its own remembered frame");
            assert_eq!(a.zoom, b.zoom);
            assert_ne!(a.zoom, c.zoom, "and its own remembered zoom");
            assert!(
                a.mutex.starts_with("Local\\xrs-webview-open-"),
                "{}",
                a.mutex
            );
            assert!(
                a.marker
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("open-window-")),
                "{:?}",
                a.marker
            );
        }

        #[test]
        fn the_path_hash_is_stable_and_discriminating() {
            assert_eq!(hash_path("same"), hash_path("same"));
            assert_ne!(hash_path("same"), hash_path("differs"));
            assert_eq!(hash_path(""), 0xcbf2_9ce4_8422_2325, "the FNV offset basis");
        }

        #[test]
        fn the_desktop_index_is_one_based() {
            assert_eq!(wanted_index(Some("2")), Some(1));
            assert_eq!(wanted_index(Some(" 1 ")), Some(0));
            assert_eq!(wanted_index(Some("0")), None);
            assert_eq!(wanted_index(Some("x")), None);
            assert_eq!(wanted_index(None), None);
        }

        #[test]
        fn desktop_guids_are_sixteen_byte_chunks() {
            let blob: Vec<u8> = (0..32).collect();
            assert_eq!(super::guid_bytes(&blob, 1).map(|g| g[0]), Some(16));
            assert_eq!(super::guid_bytes(&blob, 2), None);
        }
    }
}
