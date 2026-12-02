//! Optional per-user registration of the `xrs:` URL scheme.
//!
//! Only `HKCU\Software\Classes\xrs` is written: xrs never claims `http` or
//! `https`, so opening a link in a browser is unchanged. The registration is
//! opt-in from Settings > Additional resources > "Open x.com links in xrs".
//!
//! The key layout is a pure function so it can be tested without touching this
//! machine's registry; only `set_registered` performs the write, through
//! `win32`.

use std::path::Path;

use gpui::{App, AppContext as _, Global};

/// The scheme xrs claims. A registered link arrives as
/// `xrs:https://x.com/<path>`, which the deep-link parser strips before
/// parsing the URL.
pub const SCHEME: &str = "xrs";

/// The key the registration lives under, relative to `HKEY_CURRENT_USER`.
pub const ROOT_KEY: &str = "Software\\Classes\\xrs";
/// An internal scheme just for Windows toast clicks; independent of the
/// optional handler for x.com links.
pub(crate) const TOAST_SCHEME: &str = "xrs-toast";

/// One value under a registration key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Value {
    /// The value name; None is the key's default value.
    pub name: Option<&'static str>,
    pub data: String,
}

/// One key of the registration and the values it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The key path relative to `HKEY_CURRENT_USER`.
    pub key: &'static str,
    pub values: Vec<Value>,
}

/// Whether one command-line argument may be read as a link: it must not be
/// empty, and must not carry a quote (which would break the quoting the
/// registered command relies on) or a control character (which no clicked
/// link contains).
pub fn argument_allowed(arg: &str) -> bool {
    !arg.is_empty() && !arg.chars().any(|ch| ch == '"' || ch.is_control())
}

/// The command line xrs registers for the scheme: the executable, quoted, then
/// the URL placeholder.
pub fn command(exe: &Path) -> String {
    format!("\"{}\" \"%1\"", exe.display())
}

/// The full registration for `exe`, in write order: the scheme key, then the
/// open command. Nothing outside `Software\\Classes\\xrs` is named.
pub fn registration(exe: &Path) -> Vec<Entry> {
    scheme_registration(
        exe,
        SCHEME,
        ROOT_KEY,
        "Software\\Classes\\xrs\\shell\\open\\command",
    )
}

/// A separate handler so turning xrs: links off does not break toast clicks.
pub(crate) fn toast_registration(exe: &Path) -> Vec<Entry> {
    scheme_registration(
        exe,
        TOAST_SCHEME,
        "Software\\Classes\\xrs-toast",
        "Software\\Classes\\xrs-toast\\shell\\open\\command",
    )
}

fn scheme_registration(
    exe: &Path,
    scheme: &str,
    root: &'static str,
    open: &'static str,
) -> Vec<Entry> {
    vec![
        Entry {
            key: root,
            values: vec![
                Value {
                    name: None,
                    data: format!("URL:{scheme}"),
                },
                Value {
                    name: Some("URL Protocol"),
                    data: String::new(),
                },
            ],
        },
        Entry {
            key: open,
            values: vec![Value {
                name: None,
                data: command(exe),
            }],
        },
    ]
}

/// The registry status cached for the Settings row.
#[derive(Default)]
struct LinkRegistration {
    enabled: bool,
    pending: bool,
}

impl Global for LinkRegistration {}

/// Reads the local link registration without blocking the UI thread.
pub(crate) fn init(cx: &mut App) {
    if crate::service::fixtures_forced(cx) {
        return;
    }
    cx.set_global(LinkRegistration {
        enabled: false,
        pending: true,
    });
    cx.spawn(async move |cx| {
        let enabled = cx
            .background_spawn(async { crate::win32::protocol_registered() })
            .await;
        cx.update(|cx| {
            cx.set_global(LinkRegistration {
                enabled,
                pending: false,
            });
            cx.refresh_windows();
        });
    })
    .detach();
}

/// Whether this Windows account already maps the scheme to xrs.
pub fn registered(cx: &App) -> bool {
    if crate::service::fixtures_forced(cx) {
        return crate::prefs::fixture_links(cx);
    }
    cx.try_global::<LinkRegistration>()
        .is_some_and(|state| state.enabled)
}

/// Writes or removes the registration and says what happened in a toast.
pub fn set_registered(cx: &mut App, on: bool) {
    if crate::service::fixtures_forced(cx) {
        if crate::dev_aid::value("XRS_DATA_DIR").is_some_and(|path| !path.trim().is_empty()) {
            crate::prefs::set_fixture_links(cx, on);
            show_result(cx, on, Ok(()));
        }
        return;
    }
    if cx
        .try_global::<LinkRegistration>()
        .is_none_or(|state| state.pending)
    {
        return;
    }
    cx.global_mut::<LinkRegistration>().pending = true;
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move { write_registration(on) })
            .await;
        cx.update(|cx| {
            let state = cx.global_mut::<LinkRegistration>();
            state.pending = false;
            if result.is_ok() {
                state.enabled = on;
            }
            show_result(cx, on, result);
            cx.refresh_windows();
        });
    })
    .detach();
}

fn write_registration(on: bool) -> Result<(), String> {
    if on {
        std::env::current_exe()
            .map_err(|err| err.to_string())
            .and_then(|exe| crate::win32::register_protocol(&exe))
    } else {
        crate::win32::unregister_protocol()
    }
}

fn show_result(cx: &mut App, on: bool, result: Result<(), String>) {
    match result {
        Ok(()) => crate::shell::toast::show_notice(
            cx,
            if on {
                "xrs: links now open in xrs"
            } else {
                "xrs: links no longer open in xrs"
            },
        ),
        Err(err) => {
            log::warn!("protocol registration failed: {err}");
            crate::shell::toast::show_notice(cx, "Couldn't update the xrs: link handler");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, ROOT_KEY, SCHEME, argument_allowed, command, registration};

    #[test]
    fn a_link_argument_with_a_quote_or_control_character_is_refused() {
        assert!(argument_allowed("xrs:https://x.com/ada/status/42"));
        assert!(argument_allowed("/ada/status/42"));
        for bad in ["", "xrs:https://x.com/\" --evil", "a\u{0}b", "a\nb", "a\tb"] {
            assert!(!argument_allowed(bad), "{bad:?}");
        }
    }
    use std::path::Path;

    #[test]
    fn the_registration_only_claims_the_xrs_scheme() {
        assert_eq!(SCHEME, "xrs");
        assert_eq!(ROOT_KEY, "Software\\Classes\\xrs");
        for entry in registration(Path::new("C:\\xrs\\xrs.exe")) {
            assert!(
                entry.key == ROOT_KEY || entry.key.starts_with("Software\\Classes\\xrs\\"),
                "{} left the scheme's key",
                entry.key
            );
            assert!(!entry.key.contains("http"), "http must never be registered");
        }
    }

    #[test]
    fn toasts_use_a_separate_per_user_protocol_with_the_same_open_command() {
        let exe = Path::new("C:\\Program Files\\xrs\\xrs.exe");
        let entries = super::toast_registration(exe);
        assert_eq!(entries[0].key, "Software\\Classes\\xrs-toast");
        assert_eq!(entries[0].values[0].data, "URL:xrs-toast");
        assert_eq!(
            entries[1].key,
            "Software\\Classes\\xrs-toast\\shell\\open\\command"
        );
        assert_eq!(entries[1].values[0].data, command(exe));
    }

    #[test]
    fn the_scheme_key_marks_a_url_protocol() {
        let entries = registration(Path::new("C:\\xrs\\xrs.exe"));
        assert_eq!(entries.len(), 2);
        let Entry { key, values } = &entries[0];
        assert_eq!(*key, ROOT_KEY);
        assert_eq!(values[0].name, None);
        assert_eq!(values[0].data, "URL:xrs");
        assert_eq!(values[1].name, Some("URL Protocol"));
        assert_eq!(values[1].data, "");
    }

    #[test]
    fn the_command_quotes_the_executable_and_passes_the_url() {
        let entries = registration(Path::new("C:\\Program Files\\xrs\\xrs.exe"));
        let command_value = &entries[1].values[0];
        assert_eq!(
            entries[1].key,
            "Software\\Classes\\xrs\\shell\\open\\command"
        );
        assert_eq!(command_value.name, None);
        assert_eq!(
            command_value.data,
            "\"C:\\Program Files\\xrs\\xrs.exe\" \"%1\""
        );
        assert_eq!(
            command(Path::new("C:\\xrs\\xrs.exe")),
            "\"C:\\xrs\\xrs.exe\" \"%1\""
        );
    }
}
