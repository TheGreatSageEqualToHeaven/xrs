//! Login and credential storage.
//!
//! Sign-in runs in a separate helper binary (`src/bin/xrs-login.rs`, tao + wry/`WebView2`)
//! so the `WebView2` message pump never fights the GPUI event loop and a crash inside
//! `WebView2` cannot take the app down. The helper writes one line of JSON shaped like
//! `Session` to stdout; this module spawns it, parses that line and persists the result in
//! the Windows Credential Manager, with a DPAPI-encrypted file as fallback.
//!
//! FROZEN CONTRACT:
//!
//! ```text
//! auth::load_session() -> anyhow::Result<Option<Session>>
//! auth::save_session(&Session) -> anyhow::Result<()>
//! auth::clear_session() -> anyhow::Result<()>
//! auth::run_login_flow() -> anyhow::Result<Session>   // blocking; spawns the xrs-login helper
//! auth::open_in_webview(url, &WebPlacement, session)   // non-blocking; opens any x.com page
//! ```
//!
//! Secrets never reach a log line: errors carry paths, exit codes and `std::io::Error`
//! messages only, and `Session`'s `Debug` impl redacts the cookies.
#![expect(
    dead_code,
    reason = "the app shell wires login into the UI in a follow-up"
)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;
use thiserror::Error;

pub mod accounts;

use crate::data::Session;

const HELPER_NAME: &str = if cfg!(windows) {
    "xrs-login.exe"
} else {
    "xrs-login"
};

const KEYRING_SERVICE: &str = "xrs";
const KEYRING_USER: &str = "x.com-session";

/// Windows Credential Manager stores at most 2560 bytes (5 x 512) per
/// credential; keep headroom for the blob header.
const CREDENTIAL_BLOB_BUDGET: usize = 2400;

/// Exit code the helper uses when the user closes the sign-in window.
const HELPER_CANCELLED: i32 = 2;

/// Everything that can go wrong while signing in or handling stored credentials.
#[derive(Debug, Error)]
pub enum AuthError {
    /// The sign-in window was closed before the user finished.
    #[error("login cancelled: the sign-in window was closed")]
    Cancelled,
    /// The helper binary is not next to the app and not on `PATH`.
    #[error("the login helper {name} was not found next to the app or on PATH")]
    HelperMissing {
        /// File name that was searched for.
        name: &'static str,
    },
    /// The helper process could not be started.
    #[error("failed to start the login helper")]
    HelperSpawn(#[source] std::io::Error),
    /// The helper exited with an unexpected non-zero code.
    #[error("the login helper failed with exit code {code}: {stderr}")]
    HelperFailed {
        /// Process exit code.
        code: i32,
        /// Captured stderr, already trimmed.
        stderr: String,
    },
    /// The helper was killed before it could print a session.
    #[error("the login helper was terminated before it could hand over the session")]
    HelperTerminated,
    /// The helper exited successfully without printing anything.
    #[error("the login helper returned no session")]
    EmptyHelperOutput,
    /// The helper's JSON line did not parse into a `Session`.
    #[error("the login helper returned an invalid session")]
    InvalidHelperOutput(#[source] serde_json::Error),
    /// The helper's session lacks `auth_token` or `ct0`.
    #[error("the login helper returned an incomplete session")]
    IncompleteSession,
    /// `save_session` was called with empty credentials.
    #[error("refusing to store a session without auth_token/ct0")]
    MissingCredentials,
    /// The Windows Credential Manager rejected the operation.
    #[error("the Windows Credential Manager is unavailable")]
    CredentialStore(#[source] keyring::Error),
    /// The credential read back from the store is not valid JSON.
    #[error("the session stored in the Windows Credential Manager is corrupt")]
    CorruptCredential(#[source] serde_json::Error),
    /// The smallest possible payload still exceeds the Credential Manager limit.
    #[error("the session is too large for the Windows Credential Manager ({size} bytes)")]
    SessionTooLarge {
        /// Size of the compact payload that did not fit.
        size: usize,
    },
    /// The DPAPI fallback file could not be read or written.
    #[error("failed to access the fallback session file {path}")]
    FallbackIo {
        /// Display form of the fallback path.
        path: String,
        #[source]
        source: std::io::Error,
    },
    /// The DPAPI fallback file is not shaped like a session document.
    #[error("the fallback session file {path} is malformed")]
    FallbackMalformed {
        /// Display form of the fallback path.
        path: String,
    },
    /// The DPAPI fallback file exists but cannot be turned into a session.
    #[error("failed to read the session stored in {path}")]
    FallbackUnreadable {
        /// Display form of the fallback path.
        path: String,
        #[source]
        source: serde_json::Error,
    },
    /// Windows DPAPI failed.
    #[error("DPAPI failed to {operation} the session")]
    Dpapi {
        /// "encrypt" or "decrypt".
        operation: &'static str,
        #[source]
        source: std::io::Error,
    },
    /// Neither the Credential Manager nor the fallback file accepted the session.
    #[error(
        "could not store the session ({credential_store}); the DPAPI fallback failed too ({fallback})"
    )]
    StoreFailed {
        /// Why the Credential Manager path failed.
        credential_store: String,
        /// Why the fallback path failed.
        fallback: String,
    },
    /// Neither store could be cleared.
    #[error("could not clear the stored session ({details})")]
    ClearFailed {
        /// Per-store failure descriptions.
        details: String,
    },
    /// The helper's `--logout` run failed.
    #[error("the login helper failed to clear the WebView2 profile (exit code {code}): {stderr}")]
    ProfileClearFailed {
        /// Process exit code.
        code: i32,
        /// Captured stderr, already trimmed.
        stderr: String,
    },
}

// ---------------------------------------------------------------------------
// Public contract
// ---------------------------------------------------------------------------

/// Runs the embedded `WebView2` sign-in and returns the harvested session.
///
/// Blocking: call it from a background thread, never from the GPUI main thread.
/// Fails with `AuthError::Cancelled` ("login cancelled") when the user closes the
/// helper window before signing in.
pub fn run_login_flow() -> anyhow::Result<Session> {
    spawn_login().map_err(anyhow::Error::from)
}

/// How and where the web window should open, gathered by the shell from the
/// window the person is looking at. `Default` answers "nowhere in particular",
/// which leaves every choice to the helper.
#[derive(Debug, Clone, Copy, Default)]
pub struct WebPlacement {
    /// The app's theme as x.com's `night_mode` cookie value (0 light, 1 dim,
    /// 2 dark). `None` leaves the web window on x.com's own default.
    pub night_mode: Option<u8>,
    /// The main window's rectangle in physical pixels, to centre the web
    /// window over; the command line carries the four numbers rounded.
    pub over: Option<(f32, f32, f32, f32)>,
    /// The main window's scale factor, so the web window's size reads the
    /// same at high DPI.
    pub scale: Option<f32>,
    /// The main window's virtual desktop, 1-based like `XRS_DESKTOP`, so the
    /// web window opens on the desktop the app is on.
    pub desktop: Option<usize>,
    /// The app's page zoom, for a window that has no zoom of its own yet.
    pub zoom: Option<f32>,
}

/// What the helper needs to put a lost web-window sign-in back: the cookies
/// the app's own session holds, and nothing else.
#[derive(Serialize)]
struct WebSession<'a> {
    auth_token: &'a str,
    ct0: &'a str,
    twid: Option<&'a str>,
}

/// Opens an x.com page in a normal window on the signed-in `WebView2` profile.
///
/// Non-blocking: the helper is spawned and left to run, and the caller keeps
/// painting. This is how the app hands a flow it does not implement itself to
/// the real web client (creator subscriptions, reports), with the login the
/// helper already captured.
///
/// Only x.com hosts are accepted, so a mistyped or hostile URL cannot turn the
/// signed-in window into a browser for another site. The shell gathers the
/// placement from its own window; the helper applies it when it creates the
/// window (a window that already runs keeps its own place and theme, and only
/// its page changes).
pub fn open_in_webview(
    url: &str,
    placement: &WebPlacement,
    session: Option<&Session>,
    status: Option<&Path>,
) -> anyhow::Result<std::process::Child> {
    if !is_x_web_url(url)
        && !fixture_page_allowed(
            url,
            crate::dev_aid::value("XRS_WEBVIEW_FIXTURE_PAGE").as_deref(),
        )
    {
        anyhow::bail!("only x.com pages open in the webview");
    }
    let helper = find_helper().ok_or(AuthError::HelperMissing { name: HELPER_NAME })?;
    let mut command = detached_command(&helper);
    command.arg("--open").arg(url);
    if let Some(mode) = placement.night_mode {
        command.arg("--theme").arg(mode.to_string());
    }
    if let Some((x, y, width, height)) = placement.over {
        command.arg("--over").arg(format!(
            "{},{},{},{}",
            x.round(),
            y.round(),
            width.round(),
            height.round()
        ));
    }
    if let Some(scale) = placement.scale {
        command.arg("--scale").arg(scale.to_string());
    }
    if let Some(desktop) = placement.desktop {
        command.arg("--desktop").arg(desktop.to_string());
    }
    if let Some(zoom) = placement.zoom {
        command.arg("--zoom").arg(zoom.to_string());
    }
    if let Some(status) = status {
        // Where the helper leaves the page it closed on, so the app can refresh
        // the Messages badge after a chat window.
        command.arg("--status").arg(status);
    }
    // The app's own executable, so the window can offer a page it has a native
    // view for: launching this again is the deep link that raises the app.
    if let Ok(app) = std::env::current_exe() {
        command.arg("--app").arg(app);
    }
    let session = session.filter(|session| !session.auth_token.is_empty());
    if session.is_some() {
        // The window may land on x.com's sign-in flow although the app is
        // signed in; the helper puts these back, once, instead of looping.
        // They travel over stdin so they never reach the command line.
        command.arg("--session-stdin");
        command.stdin(Stdio::piped());
    }
    let mut child = command
        .spawn()
        .map_err(|source| anyhow::Error::from(AuthError::HelperSpawn(source)))?;
    if let Some(session) = session
        && let Some(mut stdin) = child.stdin.take()
    {
        let handoff = WebSession {
            auth_token: &session.auth_token,
            ct0: &session.ct0,
            twid: session.twid.as_deref(),
        };
        if let Ok(line) = serde_json::to_string(&handoff) {
            use std::io::Write as _;
            if let Err(err) = stdin.write_all(line.as_bytes()) {
                log::warn!("could not hand the session to the web window: {err}");
            }
        }
    }
    // The job keeps the helper tied to this app, so closing xrs closes the web
    // window with it; the handle goes back to the caller, which may want to
    // hear when the window closes.
    crate::win32::keep_with_app(&mut child);
    Ok(child)
}

fn fixture_page_allowed(url: &str, aid: Option<&str>) -> bool {
    aid.is_some_and(|value| matches!(value.trim(), "1" | "true" | "yes"))
        && url
            .trim()
            .to_ascii_lowercase()
            .starts_with("data:text/html,")
}

/// What a changed app session means for a web window that may be open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionHandoff {
    /// Nothing changed, or there was no session on either side.
    Nothing,
    /// New cookies for the same account: hand them to the window, which sets
    /// them and reloads, exactly as the spawn-time restore does.
    Push,
    /// A different account (or none any more): the window's pages and history
    /// belong to the old one, so it is closed rather than relabelled.
    Close,
}

/// Decides what to do with an open web window when the app's session changes.
///
/// `current` is the session the app held before, `next` the one it holds now.
pub fn session_handoff(current: Option<&Session>, next: Option<&Session>) -> SessionHandoff {
    let (Some(current), Some(next)) = (current, next) else {
        return match (current, next) {
            // Signing out while a window is open: it must not keep showing the
            // old account's pages.
            (Some(_), None) => SessionHandoff::Close,
            // No session before means no window could have been opened (the
            // handoff refuses without one), so a first sign-in changes none;
            // the same goes for two sessions (handled below).
            (None, _) | (Some(_), Some(_)) => SessionHandoff::Nothing,
        };
    };
    if current.auth_token == next.auth_token && current.ct0 == next.ct0 {
        return SessionHandoff::Nothing;
    }
    // The same account keeps its window; a switched account does not.
    if current.user_id().is_some() && current.user_id() == next.user_id() {
        SessionHandoff::Push
    } else {
        SessionHandoff::Close
    }
}

/// Hands `session` to the web window that is open, over its own channel.
///
/// The helper copy this spawns carries the cookies on stdin (never the
/// command line), forwards them to the running window and exits; with no
/// window up it does nothing.
pub fn push_session(session: &Session) -> anyhow::Result<()> {
    helper_session_call("--session-push", session)
}

/// Closes the web window that is open, if any: a switched account must not
/// keep the old one's pages.
pub fn close_webview() -> anyhow::Result<()> {
    let helper = find_helper().ok_or(AuthError::HelperMissing { name: HELPER_NAME })?;
    let mut command = detached_command(&helper);
    command.arg("--close-window");
    let mut child = command
        .spawn()
        .map_err(|source| anyhow::Error::from(AuthError::HelperSpawn(source)))?;
    crate::win32::keep_with_app(&mut child);
    drop(child);
    Ok(())
}

/// Runs the helper once with `flag`, handing it the session on stdin.
fn helper_session_call(flag: &str, session: &Session) -> anyhow::Result<()> {
    let helper = find_helper().ok_or(AuthError::HelperMissing { name: HELPER_NAME })?;
    let mut command = detached_command(&helper);
    command
        .arg(flag)
        .arg("--session-stdin")
        .stdin(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|source| anyhow::Error::from(AuthError::HelperSpawn(source)))?;
    if let Some(mut stdin) = child.stdin.take() {
        let handoff = WebSession {
            auth_token: &session.auth_token,
            ct0: &session.ct0,
            twid: session.twid.as_deref(),
        };
        if let Ok(line) = serde_json::to_string(&handoff) {
            use std::io::Write as _;
            let _written = stdin.write_all(line.as_bytes());
        }
    }
    crate::win32::keep_with_app(&mut child);
    drop(child);
    Ok(())
}

/// Repaints the web window that is already open in `night_mode`.
///
/// The shell calls this when the person switches theme. Non-blocking and
/// silent when no web window is open: the helper copy it spawns only hands the
/// value to the window that is up, and never opens one of its own.
pub fn retheme_webview(night_mode: u8) -> anyhow::Result<()> {
    let helper = find_helper().ok_or(AuthError::HelperMissing { name: HELPER_NAME })?;
    let mut command = detached_command(&helper);
    command.arg("--theme").arg(night_mode.to_string());
    let mut child = command
        .spawn()
        .map_err(|source| anyhow::Error::from(AuthError::HelperSpawn(source)))?;
    crate::win32::keep_with_app(&mut child);
    drop(child);
    Ok(())
}

/// Whether a URL is an x.com page the webview may open.
///
/// Shared with the shell's webview hand-offs, so a row that names an
/// off-domain link (help.x.com, grok.com) can send it to the browser
/// instead of asking the signed-in window for it.
pub(crate) fn is_x_web_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    [
        "https://x.com",
        "https://www.x.com",
        "https://mobile.x.com",
        "https://twitter.com",
    ]
    .iter()
    .any(|prefix| lower == *prefix || lower.starts_with(&format!("{prefix}/")))
}

/// Persists the session, preferring the Windows Credential Manager.
///
/// Falls back to the DPAPI-protected `%LOCALAPPDATA%\xrs\session.json` when the
/// credential store is unavailable or the blob does not fit its size limit.
pub fn save_session(session: &Session) -> anyhow::Result<()> {
    let _guard = SESSION_STORAGE.lock();
    store_session(session).map_err(anyhow::Error::from)
}

/// Prevents an old request from persisting cookies in the middle of a switch.
static SESSION_STORAGE: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// Loads the stored session, if there is one.
pub fn load_session() -> anyhow::Result<Option<Session>> {
    read_session().map_err(anyhow::Error::from)
}

/// Deletes the stored session from every store this module writes to.
pub fn clear_session() -> anyhow::Result<()> {
    let _guard = SESSION_STORAGE.lock();
    clear_stored_session().map_err(anyhow::Error::from)
}

/// Signs out: wipes the stored session and the persistent `WebView2` profile.
///
/// Both halves are attempted even when one fails. A missing helper binary is
/// only a warning: the stored credentials are gone either way.
pub fn logout() -> anyhow::Result<()> {
    let session_result = clear_session();
    let profile_result = clear_webview_profile();
    session_result?;
    profile_result?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Login helper process
// ---------------------------------------------------------------------------

fn spawn_login() -> Result<Session, AuthError> {
    let helper = find_helper().ok_or(AuthError::HelperMissing { name: HELPER_NAME })?;
    let output = helper_command(&helper)
        .output()
        .map_err(AuthError::HelperSpawn)?;
    parse_helper_output(output.status.code(), &output.stdout, &output.stderr)
}

fn parse_helper_output(
    code: Option<i32>,
    stdout: &[u8],
    stderr: &[u8],
) -> Result<Session, AuthError> {
    match code {
        Some(0) => {
            let text = String::from_utf8_lossy(stdout);
            let line = text
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .ok_or(AuthError::EmptyHelperOutput)?;
            let session: Session =
                serde_json::from_str(line).map_err(AuthError::InvalidHelperOutput)?;
            if session.auth_token.is_empty() || session.ct0.is_empty() {
                return Err(AuthError::IncompleteSession);
            }
            Ok(session)
        }
        Some(HELPER_CANCELLED) => Err(AuthError::Cancelled),
        Some(code) => Err(AuthError::HelperFailed {
            code,
            stderr: String::from_utf8_lossy(stderr).trim().to_owned(),
        }),
        None => Err(AuthError::HelperTerminated),
    }
}

fn clear_webview_profile() -> Result<(), AuthError> {
    let Some(helper) = find_helper() else {
        log::warn!("{HELPER_NAME} not found; the WebView2 profile was not cleared");
        return Ok(());
    };

    let output = helper_command(&helper)
        .arg("--logout")
        .output()
        .map_err(AuthError::HelperSpawn)?;
    if output.status.success() {
        return Ok(());
    }

    Err(AuthError::ProfileClearFailed {
        code: output.status.code().unwrap_or(-1),
        stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
    })
}

/// Builds the helper invocation with piped output and no console window.
fn helper_command(helper: &Path) -> Command {
    let mut command = Command::new(helper);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    // The helper is GUI-subsystem in release builds but a console binary in
    // debug builds; never flash a console window for the latter.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    command
}

/// A helper invocation that runs on its own: no pipes to drain, no console.
fn detached_command(helper: &Path) -> Command {
    let mut command = Command::new(helper);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// The helper sits next to the running executable, and only there.
///
/// The PATH search below is a developer convenience: in a release build a
/// planted `xrs-login.exe` earlier on the path would be handed the cookies the
/// real helper harvests.
fn find_helper() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // Canonicalised so a link inside the install directory is resolved before
    // the helper runs with the person's session.
    let candidate = std::fs::canonicalize(helper_path(&exe)?).ok()?;
    if candidate.is_file() {
        return Some(candidate);
    }
    #[cfg(debug_assertions)]
    let dev = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join(HELPER_NAME))
            .find(|candidate| candidate.is_file())
    });
    #[cfg(not(debug_assertions))]
    let dev = None;
    dev
}

/// The helper a copy of the app at `exe` runs: the same directory, the helper's
/// own name.
fn helper_path(exe: &Path) -> Option<PathBuf> {
    Some(exe.parent()?.join(HELPER_NAME))
}

// ---------------------------------------------------------------------------
// Credential Manager
// ---------------------------------------------------------------------------

fn keyring_entry() -> Result<keyring::Entry, AuthError> {
    keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(AuthError::CredentialStore)
}

/// Compact JSON that fits a Credential Manager blob.
#[derive(Serialize)]
struct StoredSession<'a> {
    auth_token: &'a str,
    ct0: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    twid: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_agent: Option<&'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    extra_cookies: Vec<(&'a str, &'a str)>,
}

fn store_session(session: &Session) -> Result<(), AuthError> {
    if session.auth_token.trim().is_empty() || session.ct0.trim().is_empty() {
        return Err(AuthError::MissingCredentials);
    }

    let credential_error: AuthError;
    match compact_payload(session) {
        Ok(payload) => match keyring_entry() {
            Ok(entry) => match entry.set_password(&payload) {
                Ok(()) => {
                    remove_fallback_file();
                    return Ok(());
                }
                Err(err) => credential_error = AuthError::CredentialStore(err),
            },
            Err(err) => credential_error = err,
        },
        Err(err) => credential_error = err,
    }

    match save_fallback(session) {
        Ok(()) => {
            log::warn!(
                "storing the session in the Windows Credential Manager failed: {credential_error}"
            );
            log::info!("session stored in the DPAPI-protected fallback file");
            Ok(())
        }
        Err(fallback_error) => Err(AuthError::StoreFailed {
            credential_store: credential_error.to_string(),
            fallback: fallback_error.to_string(),
        }),
    }
}

fn read_session() -> Result<Option<Session>, AuthError> {
    let credential_error = match keyring_entry() {
        Ok(entry) => match entry.get_password() {
            Ok(payload) => {
                let session =
                    serde_json::from_str(&payload).map_err(AuthError::CorruptCredential)?;
                return Ok(Some(session));
            }
            Err(keyring::Error::NoEntry) => None,
            Err(err) => Some(AuthError::CredentialStore(err)),
        },
        Err(err) => Some(err),
    };

    match load_fallback()? {
        Some(session) => Ok(Some(session)),
        None => match credential_error {
            None => Ok(None),
            Some(err) => Err(err),
        },
    }
}

fn clear_stored_session() -> Result<(), AuthError> {
    let mut problems: Vec<String> = Vec::new();

    match keyring_entry() {
        Ok(entry) => match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(err) => problems.push(format!("credential store: {err}")),
        },
        Err(err) => problems.push(format!("credential store: {err}")),
    }

    let path = fallback_path();
    if let Err(err) = std::fs::remove_file(&path)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        problems.push(format!("{}: {err}", path.display()));
    }

    if problems.is_empty() {
        Ok(())
    } else {
        Err(AuthError::ClearFailed {
            details: problems.join("; "),
        })
    }
}

/// Compact JSON that fits a Credential Manager blob, dropping optional fields
/// in order of importance.
fn compact_payload(session: &Session) -> Result<String, AuthError> {
    let build = |with_extras: bool, with_user_agent: bool| -> Result<String, AuthError> {
        let payload = StoredSession {
            auth_token: &session.auth_token,
            ct0: &session.ct0,
            twid: session.twid.as_deref().filter(|twid| !twid.is_empty()),
            user_agent: session
                .user_agent
                .as_deref()
                .filter(|agent| !agent.is_empty() && with_user_agent),
            extra_cookies: if with_extras {
                session
                    .extra_cookies
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.as_str()))
                    .collect()
            } else {
                Vec::new()
            },
        };
        serde_json::to_string(&payload).map_err(AuthError::InvalidHelperOutput)
    };

    let mut payload = build(true, true)?;
    if payload.len() > CREDENTIAL_BLOB_BUDGET {
        payload = build(false, true)?;
    }
    if payload.len() > CREDENTIAL_BLOB_BUDGET {
        payload = build(false, false)?;
    }
    if payload.len() > CREDENTIAL_BLOB_BUDGET {
        return Err(AuthError::SessionTooLarge {
            size: payload.len(),
        });
    }
    Ok(payload)
}

// ---------------------------------------------------------------------------
// DPAPI-protected file fallback
// ---------------------------------------------------------------------------

fn session_dir() -> PathBuf {
    crate::paths::data_dir()
}

fn fallback_path() -> PathBuf {
    session_dir().join("session.json")
}

fn remove_fallback_file() {
    let path = fallback_path();
    if let Err(err) = std::fs::remove_file(&path)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!(
            "failed to remove stale fallback session {}: {err}",
            path.display()
        );
    }
}

fn save_fallback(session: &Session) -> Result<(), AuthError> {
    let plain = serde_json::to_vec(session).map_err(AuthError::InvalidHelperOutput)?;
    let sealed = dpapi::protect(&plain)?;

    let dir = session_dir();
    std::fs::create_dir_all(&dir).map_err(|source| AuthError::FallbackIo {
        path: dir.display().to_string(),
        source,
    })?;

    let document = serde_json::json!({
        "version": 1,
        "protection": "dpapi-current-user",
        "payload": hex_encode(&sealed),
    });
    let bytes = serde_json::to_vec_pretty(&document).map_err(AuthError::InvalidHelperOutput)?;

    let path = fallback_path();
    std::fs::write(&path, bytes).map_err(|source| AuthError::FallbackIo {
        path: path.display().to_string(),
        source,
    })
}

fn load_fallback() -> Result<Option<Session>, AuthError> {
    let path = fallback_path();
    let display = path.display().to_string();
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(AuthError::FallbackIo {
                path: display,
                source,
            });
        }
    };

    let document: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_| AuthError::FallbackMalformed {
            path: display.clone(),
        })?;
    let payload = document
        .get("payload")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| AuthError::FallbackMalformed {
            path: display.clone(),
        })?;
    let sealed = hex_decode(payload).ok_or_else(|| AuthError::FallbackMalformed {
        path: display.clone(),
    })?;

    let (plain, needs_reseal) = dpapi::unprotect_upgradable(&sealed)?;
    let session =
        serde_json::from_slice(&plain).map_err(|source| AuthError::FallbackUnreadable {
            path: display,
            source,
        })?;
    if needs_reseal {
        // The file was sealed before this build bound the app entropy to it;
        // seal it again so the next read is the strong one.
        log::info!("re-sealing a session file written by an older build");
        if let Err(err) = save_fallback(&session) {
            log::warn!("could not re-seal the session file: {err}");
        }
    }
    Ok(Some(session))
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[usize::from(byte >> 4)] as char);
        out.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    out
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    fn nibble(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }

    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let (pairs, _) = bytes.as_chunks::<2>();
    pairs
        .iter()
        .map(|pair| Some((nibble(pair[0])? << 4) | nibble(pair[1])?))
        .collect()
}

#[cfg(windows)]
mod dpapi {
    //! Windows DPAPI wrappers for the fallback session file.
    //!
    //! This is the only `unsafe` code in the crate: small, audited calls into `crypt32`.

    use std::io;
    use std::ptr;

    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    use super::AuthError;

    /// Extra entropy every new seal is bound to: a blob moved into another
    /// DPAPI context cannot be opened with the machine's default scope alone.
    const ENTROPY: &[u8] = b"xrs/session/v2";

    fn entropy() -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(ENTROPY.len()).unwrap_or(u32::MAX),
            pbData: ENTROPY.as_ptr().cast_mut(),
        }
    }

    /// Encrypts `plain` for the current Windows user and this app.
    pub fn protect(plain: &[u8]) -> Result<Vec<u8>, AuthError> {
        protect_with(plain, true)
    }

    /// A seal the build before the entropy change wrote, for the fallback test.
    #[cfg(test)]
    pub fn protect_without_entropy(plain: &[u8]) -> Result<Vec<u8>, AuthError> {
        protect_with(plain, false)
    }

    /// Encrypts `plain`, optionally without the app entropy.
    #[expect(
        unsafe_code,
        reason = "DPAPI is a raw Win32 API and has no maintained safe wrapper crate"
    )]
    fn protect_with(plain: &[u8], with_entropy: bool) -> Result<Vec<u8>, AuthError> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(plain.len()).map_err(|_| dpapi_error("encrypt"))?,
            pbData: plain.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };
        let entropy = entropy();
        let entropy = if with_entropy {
            &raw const entropy
        } else {
            ptr::null()
        };

        // SAFETY: input borrows plain for the whole call, entropy lives for
        // the call, output is a valid out-parameter only read after success.
        let ok = unsafe {
            CryptProtectData(
                &raw const input,
                ptr::null(),
                entropy,
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &raw mut output,
            )
        };
        if ok == 0 {
            return Err(dpapi_error("encrypt"));
        }
        Ok(take_blob(output))
    }

    /// Decrypts a blob produced by `protect` for the current Windows user.
    pub fn unprotect(sealed: &[u8]) -> Result<Vec<u8>, AuthError> {
        unprotect_upgradable(sealed).map(|(plain, _)| plain)
    }

    /// Decrypts a blob, trying the app entropy first and then the none an
    /// older build sealed with; the flag asks the caller to seal it again.
    pub fn unprotect_upgradable(sealed: &[u8]) -> Result<(Vec<u8>, bool), AuthError> {
        match unprotect_with(sealed, true) {
            Ok(plain) => Ok((plain, false)),
            Err(first) => unprotect_with(sealed, false)
                .map(|plain| (plain, true))
                .map_err(|_| first),
        }
    }

    /// Decrypts a blob, with or without the app entropy.
    #[expect(
        unsafe_code,
        reason = "DPAPI is a raw Win32 API and has no maintained safe wrapper crate"
    )]
    fn unprotect_with(sealed: &[u8], with_entropy: bool) -> Result<Vec<u8>, AuthError> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(sealed.len()).map_err(|_| dpapi_error("decrypt"))?,
            pbData: sealed.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };
        let mut description: *mut u16 = ptr::null_mut();
        let entropy = entropy();
        let entropy = if with_entropy {
            &raw const entropy
        } else {
            ptr::null()
        };

        // SAFETY: input borrows sealed for the whole call, entropy lives for
        // the call, output and description are valid out-parameters only read
        // after the call reports success.
        let ok = unsafe {
            CryptUnprotectData(
                &raw const input,
                &raw mut description,
                entropy,
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &raw mut output,
            )
        };
        free_description(description);
        if ok == 0 {
            return Err(dpapi_error("decrypt"));
        }
        Ok(take_blob(output))
    }

    /// Copies an out-blob into a `Vec` and releases the `LocalAlloc`'d buffer.
    #[expect(
        unsafe_code,
        reason = "the buffer is owned by DPAPI and must be freed with LocalFree"
    )]
    fn take_blob(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        if blob.pbData.is_null() || blob.cbData == 0 {
            return Vec::new();
        }
        // SAFETY: on success DPAPI wrote cbData initialised bytes into the
        // buffer it allocated for us.
        let bytes = unsafe { std::slice::from_raw_parts(blob.pbData, blob.cbData as usize) };
        let bytes = bytes.to_vec();
        // SAFETY: the buffer came from LocalAlloc inside DPAPI, is not aliased
        // anywhere else, and is not used after this call.
        unsafe {
            LocalFree(blob.pbData.cast());
        }
        bytes
    }

    /// Frees the optional description string DPAPI allocates.
    #[expect(
        unsafe_code,
        reason = "DPAPI hands back a LocalAlloc'd description that must be freed"
    )]
    fn free_description(description: *mut u16) {
        if description.is_null() {
            return;
        }
        // SAFETY: description is either null (handled above) or a LocalAlloc'd
        // string owned by this call, and it is not used afterwards.
        unsafe {
            LocalFree(description.cast());
        }
    }

    fn dpapi_error(operation: &'static str) -> AuthError {
        AuthError::Dpapi {
            operation,
            source: io::Error::last_os_error(),
        }
    }
}

#[cfg(not(windows))]
mod dpapi {
    //! Stand-in for the Windows DPAPI wrappers so the module builds elsewhere.

    use super::AuthError;

    pub fn protect(_plain: &[u8]) -> Result<Vec<u8>, AuthError> {
        Err(AuthError::Dpapi {
            operation: "encrypt",
            source: std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "session encryption is only implemented on Windows",
            ),
        })
    }

    pub fn unprotect_upgradable(_sealed: &[u8]) -> Result<(Vec<u8>, bool), AuthError> {
        Err(AuthError::Dpapi {
            operation: "decrypt",
            source: std::io::Error::other("DPAPI is only available on Windows"),
        })
    }

    pub fn unprotect(_sealed: &[u8]) -> Result<Vec<u8>, AuthError> {
        Err(AuthError::Dpapi {
            operation: "decrypt",
            source: std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "session decryption is only implemented on Windows",
            ),
        })
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    #[test]
    fn the_helper_is_taken_only_from_the_apps_own_directory() {
        assert_eq!(
            helper_path(Path::new(r"C:\Program Files\xrs\xrs.exe")),
            Some(PathBuf::from(r"C:\Program Files\xrs").join(HELPER_NAME))
        );
        assert_eq!(
            helper_path(Path::new("xrs.exe")),
            Some(PathBuf::from(HELPER_NAME))
        );
        assert_eq!(helper_path(Path::new("")), None, "no directory, no helper");
    }

    use super::*;

    #[test]
    fn only_x_pages_open_in_the_webview() {
        // The open window is the signed-in session, so it may only ever show
        // X's own pages.
        assert!(is_x_web_url("https://x.com"));
        assert!(is_x_web_url("https://x.com/XDevelopers"));
        assert!(is_x_web_url("https://mobile.x.com/i/safety/report_story"));
        assert!(is_x_web_url("https://twitter.com/ada"));
        assert!(!is_x_web_url("https://x.com.evil.example/"));
        assert!(!is_x_web_url("https://evil.example/x.com"));
        assert!(!is_x_web_url("http://x.com/ada"));
        assert!(!is_x_web_url("javascript:alert(1)"));
    }

    #[test]
    fn fixture_page_is_opt_in_and_limited_to_data_html() {
        assert!(fixture_page_allowed("data:text/html,fixture", Some("1")));
        assert!(!fixture_page_allowed("data:text/html,fixture", None));
        assert!(!fixture_page_allowed("file:///tmp/page.html", Some("1")));
        assert!(!fixture_page_allowed("https://evil.example/", Some("1")));
    }

    fn sample_session() -> Session {
        Session {
            auth_token: "auth-token-value".to_owned(),
            ct0: "0123456789abcdef0123456789abcdef".to_owned(),
            twid: Some("u%3D1234567890".to_owned()),
            extra_cookies: vec![
                ("guest_id".to_owned(), "v1%3A123".to_owned()),
                ("lang".to_owned(), "en".to_owned()),
            ],
            user_agent: Some("Mozilla/5.0 test agent".to_owned()),
        }
    }

    #[test]
    fn a_changed_session_is_pushed_or_the_window_is_closed() {
        use super::{SessionHandoff, session_handoff};
        let old = sample_session();
        // Nothing on either side, or the same cookies: nothing to do.
        assert_eq!(session_handoff(None, None), SessionHandoff::Nothing);
        // A first session cannot have a window open: the handoff refuses
        // without one, so nothing is pushed.
        assert_eq!(session_handoff(None, Some(&old)), SessionHandoff::Nothing);
        assert_eq!(
            session_handoff(Some(&old), Some(&old)),
            SessionHandoff::Nothing
        );
        // Fresh cookies for the same account: the window can carry on with
        // them, exactly as the spawn-time restore does.
        let mut refreshed = sample_session();
        refreshed.auth_token = "new-auth-token".to_owned();
        assert_eq!(refreshed.user_id(), old.user_id());
        assert_eq!(
            session_handoff(Some(&old), Some(&refreshed)),
            SessionHandoff::Push
        );
        // A different account: its pages and history are not the new one's.
        let mut switched = sample_session();
        switched.auth_token = "other-account-token".to_owned();
        switched.twid = Some("u%3D999".to_owned());
        assert_ne!(switched.user_id(), old.user_id());
        assert_eq!(
            session_handoff(Some(&old), Some(&switched)),
            SessionHandoff::Close
        );
        // Signed out, or the session expired, while the window is open.
        assert_eq!(session_handoff(Some(&old), None), SessionHandoff::Close);
        // An unknown id on either side cannot prove it is the same account.
        let mut anonymous = sample_session();
        anonymous.auth_token = "anonymous-token".to_owned();
        anonymous.twid = None;
        assert_eq!(
            session_handoff(Some(&old), Some(&anonymous)),
            SessionHandoff::Close
        );
    }

    #[test]
    fn helper_json_round_trips_into_session() {
        // Exactly what src/bin/xrs-login.rs prints on success.
        let line = r#"{"auth_token":"tok","ct0":"0123456789abcdef0123456789abcdef","twid":"u%3D42","extra_cookies":[["guest_id","v1%3A1"],["lang","en"]],"user_agent":"Mozilla/5.0 test agent"}"#;
        let session = parse_helper_output(Some(0), line.as_bytes(), b"").expect("parses");

        assert_eq!(session.auth_token, "tok");
        assert_eq!(session.ct0, "0123456789abcdef0123456789abcdef");
        assert_eq!(session.twid.as_deref(), Some("u%3D42"));
        assert_eq!(session.user_id().as_deref(), Some("42"));
        assert_eq!(session.extra_cookies.len(), 2);
        assert_eq!(
            session.user_agent.as_deref(),
            Some("Mozilla/5.0 test agent")
        );

        // The same shape serializes back to an equivalent session.
        let again = serde_json::to_string(&session).expect("serializes");
        let reparsed: Session = serde_json::from_str(&again).expect("round-trips");
        assert_eq!(reparsed.auth_token, session.auth_token);
        assert_eq!(reparsed.ct0, session.ct0);
        assert_eq!(reparsed.twid, session.twid);
        assert_eq!(reparsed.extra_cookies, session.extra_cookies);
        assert_eq!(reparsed.user_agent, session.user_agent);

        // Missing optional fields default instead of failing.
        let minimal = r#"{"auth_token":"tok","ct0":"csrf"}"#;
        let session = parse_helper_output(Some(0), minimal.as_bytes(), b"").expect("parses");
        assert_eq!(session.twid, None);
        assert_eq!(session.extra_cookies, Vec::new());
        assert_eq!(session.user_agent, None);
    }

    #[test]
    fn helper_exit_codes_are_mapped() {
        let cancelled = parse_helper_output(Some(HELPER_CANCELLED), b"", b"")
            .expect_err("cancelled")
            .to_string();
        assert!(cancelled.contains("login cancelled"), "{cancelled}");

        let failed = parse_helper_output(Some(1), b"", b"no webview2\r\n")
            .expect_err("failed")
            .to_string();
        assert!(failed.contains("no webview2"), "{failed}");

        let empty = parse_helper_output(Some(0), b"\n", b"")
            .expect_err("empty")
            .to_string();
        assert!(empty.contains("no session"), "{empty}");
    }

    #[test]
    fn compact_payload_drops_extras_to_fit_a_credential() {
        let mut session = sample_session();
        let full = compact_payload(&session).expect("fits");
        assert!(full.contains("extra_cookies"), "{full}");

        // Blow the budget with a large extra cookie, keep the credentials.
        session.extra_cookies = vec![("huge".to_owned(), "x".repeat(CREDENTIAL_BLOB_BUDGET))];
        let trimmed = compact_payload(&session).expect("fits after trimming");
        assert!(trimmed.len() <= CREDENTIAL_BLOB_BUDGET);
        assert!(!trimmed.contains("huge"), "{trimmed}");
        assert!(trimmed.contains("auth-token-value"));

        let parsed: Session = serde_json::from_str(&trimmed).expect("still a session");
        assert_eq!(parsed.auth_token, session.auth_token);
        assert_eq!(parsed.extra_cookies, Vec::new());
    }

    #[test]
    fn hex_codec_round_trips() {
        let bytes: Vec<u8> = (0u8..=255).collect();
        let encoded = hex_encode(&bytes);
        assert_eq!(encoded.len(), bytes.len() * 2);
        assert_eq!(hex_decode(&encoded), Some(bytes));
        assert_eq!(hex_decode("abc"), None);
        assert_eq!(hex_decode("zz"), None);
    }

    #[cfg(windows)]
    #[test]
    fn an_old_seal_without_entropy_opens_once_and_is_marked_for_resealing() {
        let plain = b"{\"auth_token\":\"fixture\"}";
        let old = dpapi::protect_without_entropy(plain).expect("legacy CryptProtectData");
        let (opened, needs_reseal) = dpapi::unprotect_upgradable(&old).expect("legacy opens");
        assert_eq!(opened, plain);
        assert!(needs_reseal, "an old seal is re-sealed on the next write");
        let fresh = dpapi::protect(plain).expect("CryptProtectData");
        let (opened, needs_reseal) = dpapi::unprotect_upgradable(&fresh).expect("opens");
        assert_eq!(opened, plain);
        assert!(!needs_reseal);
        assert_eq!(dpapi::unprotect(&fresh).expect("unprotect"), plain);
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_round_trips_a_session() {
        let session = sample_session();
        let plain = serde_json::to_vec(&session).expect("serializes");
        let sealed = dpapi::protect(&plain).expect("CryptProtectData");
        assert_ne!(sealed, plain);
        let opened = dpapi::unprotect(&sealed).expect("CryptUnprotectData");
        let restored: Session = serde_json::from_slice(&opened).expect("parses");
        assert_eq!(restored.auth_token, session.auth_token);
        assert_eq!(restored.ct0, session.ct0);
    }

    /// Real Credential Manager round-trip. Run it with
    /// `cargo test --bin xrs keyring_round_trip -- --ignored`.
    #[ignore = "touches the real Windows Credential Manager"]
    #[test]
    fn keyring_round_trip() {
        let entry = keyring_entry().expect("Credential Manager available");
        let secret = "{\"auth_token\":\"test\",\"ct0\":\"test\"}";
        entry.set_password(secret).expect("set_password");

        let read = entry.get_password().expect("get_password");
        assert_eq!(read, secret);

        entry.delete_credential().expect("delete_credential");
        assert!(matches!(entry.get_password(), Err(keyring::Error::NoEntry)));
    }
}
