//! Session lifecycle: load at startup, interactive sign-in, sign-out.

use std::sync::{Arc, OnceLock};

use gpui::{App, AppContext as _};
use log::{info, warn};
use parking_lot::{Condvar, Mutex};

use crate::{
    api::XClient,
    auth::{self, AuthError},
};

use super::{AuthState, apply_auth, auth_state, install_client};

/// The stored client, read on a thread of its own before the window exists.
struct Prefetch {
    /// Filled in once by the reading thread; `None` while it is still running.
    result: Mutex<Option<anyhow::Result<Option<Arc<XClient>>>>>,
    /// Signalled when `result` holds an answer.
    done: Condvar,
}

impl Prefetch {
    /// Waits for the reading thread, or gives up after `wait`.
    fn take(&self, wait: std::time::Duration) -> Option<anyhow::Result<Option<Arc<XClient>>>> {
        let until = std::time::Instant::now() + wait;
        let mut slot = self.result.lock();
        loop {
            if let Some(result) = slot.take() {
                return Some(result);
            }
            let remaining = until.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                return None;
            }
            let _timed_out = self.done.wait_for(&mut slot, remaining);
        }
    }
}

/// How long `start` waits for the prefetch before reading the store itself.
const PREFETCH_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

static PREFETCH: OnceLock<Arc<Prefetch>> = OnceLock::new();

/// Reads the stored session and builds its client before the window exists.
///
/// The keyring round trip (or the DPAPI file behind it) and the client's
/// certificate setup are the slowest parts of going live, and both used to
/// start only after the platform had booted. Starting them from `main`, on a
/// thread that runs alongside the platform boot, moves the first timeline
/// request earlier by exactly what that boot costs.
///
/// Runs once per process and only when a stored session is what this launch
/// wants: a fixture or forced-signed-out run must not read the machine's
/// credential store, so `main` asks `wants_stored_session` first.
pub(crate) fn prefetch() {
    let slot = PREFETCH.get_or_init(|| {
        let prefetch = Arc::new(Prefetch {
            result: Mutex::new(None),
            done: Condvar::new(),
        });
        let thread_slot = Arc::clone(&prefetch);
        let spawn = std::thread::Builder::new()
            .name("xrs-session".to_owned())
            .spawn(move || {
                let loaded = load_stored_client();
                crate::mark_phase("stored session read");
                *thread_slot.result.lock() = Some(loaded);
                thread_slot.done.notify_all();
            });
        if let Err(err) = spawn {
            warn!("could not start the session prefetch: {err}");
            *prefetch.result.lock() = Some(Err(anyhow::anyhow!(
                "the session prefetch thread could not start"
            )));
        }
        prefetch
    });
    let _ = slot;
}

/// Whether this launch would read the stored session at all.
pub(crate) fn wants_stored_session() -> bool {
    !super::fixtures_requested(crate::dev_aid::value("XRS_FIXTURES").as_deref())
        && crate::dev_aid::aid("XRS_SIGNED_OUT").is_none()
}

/// Reads the stored session and wraps it in a client.
fn load_stored_client() -> anyhow::Result<Option<Arc<XClient>>> {
    let Some(session) = auth::load_session()? else {
        return Ok(None);
    };
    // A stored session is one of the accounts the switcher lists.
    if let Err(err) = auth::accounts::remember(&session) {
        log::debug!("could not record the stored account: {err:#}");
    }
    Ok(Some(Arc::new(XClient::new(session)?)))
}

/// Looks for a stored session off-thread and installs a client if there is one.
///
/// Ends in `LoggedOut` (fixtures) when there is no session or it cannot be read.
pub fn start(cx: &mut App) {
    // Screenshot aid: start without reading the keyring, so the logged-out and
    // session-expired screens can be captured on a machine with a stored
    // session. XRS_SIGNED_OUT=expired starts in the expired state.
    if let Some(aid) = crate::dev_aid::aid("XRS_SIGNED_OUT") {
        let expired = aid.to_string_lossy().trim().eq_ignore_ascii_case("expired");
        log::info!("XRS_SIGNED_OUT is set; starting signed out (expired: {expired})");
        apply_auth(
            cx,
            if expired {
                AuthState::Expired
            } else {
                AuthState::LoggedOut
            },
        );
        return;
    }
    // A forced-fixture run is the sample account: reading the machine's
    // stored session would paint a real name and avatar into every screenshot
    // and leave the rail and the edit sheet showing different accounts.
    if super::fixtures_forced(cx) {
        info!("XRS_FIXTURES is set; starting as the sample account");
        apply_auth(cx, AuthState::LoggedIn(Some(crate::data::fixtures::me())));
        return;
    }
    apply_auth(cx, AuthState::Unknown);
    // The read was started from `main`, before the platform booted; this only
    // collects it, and falls back to reading here when nothing was prefetched.
    let prefetched = PREFETCH.get().map(Arc::clone);
    cx.spawn(async move |cx| {
        let loaded: anyhow::Result<Option<Arc<XClient>>> = cx
            .background_spawn(async move {
                if let Some(prefetched) = prefetched
                    && let Some(loaded) = prefetched.take(PREFETCH_WAIT)
                {
                    return loaded;
                }
                load_stored_client()
            })
            .await;
        cx.update(|cx| match loaded {
            Ok(Some(api)) => install_client(cx, api),
            Ok(None) => {
                info!("no stored session; reads are served from fixtures");
                apply_auth(cx, AuthState::LoggedOut);
            }
            Err(err) => {
                warn!("failed to load the stored session: {err:#}");
                apply_auth(cx, AuthState::LoggedOut);
            }
        });
    })
    .detach();
}

/// Runs the `WebView2` sign-in helper off-thread, stores the session and goes live.
///
/// Closing the helper returns to the previous sign-in, or the sign-in screen.
pub fn login(cx: &mut App) {
    let previous = auth_state(cx);
    if matches!(previous, AuthState::LoggingIn) {
        log::debug!("login is already running");
        return;
    }
    apply_auth(cx, AuthState::LoggingIn);
    cx.spawn(async move |cx| {
        let result: anyhow::Result<Arc<XClient>> = cx
            .background_spawn(async move {
                let session = auth::run_login_flow()?;
                auth::save_session(&session)?;
                // The sign-in is remembered as an account; the viewer fetch
                // names it once the profile lands.
                if let Err(err) = auth::accounts::remember(&session) {
                    log::warn!("could not record the signed-in account: {err:#}");
                }
                Ok(Arc::new(XClient::new(session)?))
            })
            .await;
        cx.update(|cx| match result {
            Ok(api) if super::client(cx).is_some() => {
                super::accounts::install_switched_client(cx, api);
            }
            Ok(api) => install_client(cx, api),
            Err(err) if is_cancelled(&err) => {
                info!("login cancelled");
                apply_auth(cx, cancelled_login_state(previous));
            }
            Err(err) => {
                warn!("login failed: {err:#}");
                if previous.is_logged_in() {
                    apply_auth(cx, previous);
                    crate::shell::toast::show_message(cx, "Could not add the account");
                } else {
                    apply_auth(cx, AuthState::Error(err.to_string()));
                }
            }
        });
    })
    .detach();
}

/// Drops the session immediately and clears the stored credentials off-thread.
pub fn logout(cx: &mut App) {
    super::accounts::reset_session_caches(cx);
    let previous = super::client(cx).map(|api| api.session());
    apply_auth(cx, signed_out_state());
    super::hand_session_to_window(cx, previous, None);
    cx.spawn(async move |cx| {
        let cleared = cx.background_spawn(async move { auth::logout() }).await;
        if let Err(err) = cleared {
            warn!("failed to clear the stored session: {err:#}");
        }
    })
    .detach();
}

const fn signed_out_state() -> AuthState {
    AuthState::LoggedOut
}

fn is_cancelled(err: &anyhow::Error) -> bool {
    matches!(err.downcast_ref::<AuthError>(), Some(AuthError::Cancelled))
}

fn cancelled_login_state(previous: AuthState) -> AuthState {
    match previous {
        AuthState::LoggedIn(_) | AuthState::Expired => previous,
        _ => AuthState::LoggedOut,
    }
}

#[cfg(test)]
mod tests {
    use super::{AuthError, AuthState, cancelled_login_state, is_cancelled, signed_out_state};

    #[test]
    fn closing_the_login_window_keeps_the_previous_sign_in_or_landing() {
        assert!(is_cancelled(&AuthError::Cancelled.into()));
        let user = crate::data::fixtures::me();
        let previous = AuthState::LoggedIn(Some(user.clone()));
        let AuthState::LoggedIn(Some(restored)) = cancelled_login_state(previous) else {
            panic!("adding an account must not sign out the previous viewer");
        };
        assert_eq!(restored.id, user.id);
        assert!(matches!(
            cancelled_login_state(AuthState::LoggedOut),
            AuthState::LoggedOut
        ));
        assert!(matches!(
            cancelled_login_state(AuthState::Expired),
            AuthState::Expired
        ));
    }

    #[test]
    fn the_final_sign_out_shows_the_welcome_screen() {
        use crate::shell::landing::{Kind, from_auth};
        assert!(matches!(
            from_auth(signed_out_state(), false),
            Some(Kind::Welcome)
        ));
    }
}
