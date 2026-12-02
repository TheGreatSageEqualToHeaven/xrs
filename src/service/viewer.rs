//! Loads the signed-in account's profile once a session is installed.
//!
//! The login flow only captures cookies, so the viewer's name, handle and
//! avatar are fetched separately: the handle comes from `account/settings.json`
//! and is resolved with `UserByScreenName`. The result is republished as `AuthState::LoggedIn(Some(_))`
//! so the rail account cell and the compose sheet can show the real account.

use std::sync::Arc;

use gpui::{App, AppContext as _};
use log::{debug, warn};

use crate::{api::XClient, data::User};

use super::{AuthState, apply_auth, client, expire_session, fetch};

/// Fetches the viewer profile for `api` and stores it in the auth state.
///
/// Failure is not fatal: the session stays `LoggedIn(None)`, so reads keep
/// flowing and only the account cell keeps its placeholder.
pub(crate) fn load(cx: &mut App, api: Arc<XClient>) {
    let Some(user_id) = api.session().user_id().filter(|id| !id.is_empty()) else {
        warn!("the session has no twid cookie, so the viewer profile cannot be resolved");
        return;
    };
    debug!("loading the viewer profile of user {user_id}");
    let session_client = Arc::clone(&api);
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move { fetch::call_blocking(&api, XClient::viewer) })
            .await;
        cx.update(|cx| apply(cx, &session_client, result));
    })
    .detach();
}

/// Re-reads the signed-in account's profile, e.g. after a refused pin change
/// that needs the server's own `pinned_tweet_id`.
pub(crate) fn refresh(cx: &mut App) {
    if let Some(api) = client(cx) {
        load(cx, api);
    }
}

/// Stores a fetched profile unless the session it belongs to is already gone.
fn apply(cx: &mut App, session_client: &Arc<XClient>, result: anyhow::Result<User>) {
    if !client(cx).is_some_and(|current| Arc::ptr_eq(&current, session_client)) {
        debug!("dropping the viewer profile of a session that is gone");
        return;
    }
    match result {
        Ok(user) => {
            debug!("the viewer profile is @{}", user.screen_name);
            super::accounts::rename_active(user.clone(), cx);
            apply_auth(cx, AuthState::LoggedIn(Some(user)));
        }
        Err(err) => {
            let expired = fetch::is_auth_failure(&err);
            warn!("failed to load the viewer profile: {err:#}");
            if expired {
                expire_session(cx);
            }
        }
    }
}
