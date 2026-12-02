//! Data service: session lifecycle, background API calls and paged feeds.
//!
//! The UI never touches `api::XClient` or `auth` directly. It reads the app-global
//! `Service` for the session, builds a `Feed` entity per timeline, and subscribes to
//! the `ServiceEventBus` entity for auth changes and optimistic-mutation outcomes.
//!
//! ```text
//! service::init(cx)                 // once, from main, before start
//! service::start(cx)                // load the stored session off-thread
//! service::login(cx)                // interactive WebView2 sign-in
//! service::logout(cx)
//! service::toggle_like(id, on, cx)  // plus toggle_repost, toggle_bookmark, create_post
//! service::toggle_follow(id, handle, on, cx)
//! service::toggle_mute(&user, on, cx)        // plus toggle_block
//! let feed = Feed::open(FeedKind::Home { latest: false }, cx);
//! ```
//!
//! Everything network-bound runs on `cx.background_spawn`; the UI thread only applies
//! finished results, guarded by each feed's generation counter.
pub mod accounts;
pub mod badge;
mod bookmark_folders;
pub mod connectivity;
mod events;
mod feed;
mod fetch;
pub mod follow_store;
mod lifecycle;
pub mod moderation;
mod mutations;
mod queries;
pub mod ratelimit;
pub mod store;
pub mod trend_store;
mod viewer;

use std::sync::Arc;

use gpui::{App, AppContext as _, Global};

use crate::{api::XClient, data::User};

pub use crate::api::CommunityRanking;
pub use accounts::logout_active as logout;
pub(crate) use bookmark_folders::{
    BookmarkFolderChange, FolderChoice, FoldersDone, MembershipDone, change_bookmark_folder,
    fixture_bookmark_folders, folder_choices, folder_name, folders_available, remember_folders,
    set_folder_membership,
};
pub use connectivity::{epoch as connectivity_epoch, is_offline};
pub use events::{
    FollowOutcome, MediaUploadUpdate, MutationAction, MutationOutcome, ProfileOutcome, SaveStage,
    ServiceEvent, ServiceEventBus, ServiceEvents, bus,
};
pub use feed::{Feed, FeedKind, unseen_posts};
pub use lifecycle::{login, start};
pub(crate) use lifecycle::{prefetch, wants_stored_session};
pub use mutations::{
    WriteDone, delete_post, not_interested, save_profile, search_feedback, set_list_member,
    set_pinned, set_reply_audience, toggle_block, toggle_bookmark, toggle_follow, toggle_like,
    toggle_mute, toggle_repost, upload_post_media, vote_poll, write,
};
pub(crate) use mutations::{create_post, publish};
pub(crate) use viewer::refresh as refresh_viewer;

pub(crate) use queries::fixture_typeahead;
pub use queries::{
    cached_user, delete_scheduled_post, fetch_about_account, fetch_bio_translation,
    fetch_bookmark_folders, fetch_community, fetch_community_about, fetch_created_lists,
    fetch_creators_for_you, fetch_discover_communities, fetch_explore, fetch_explore_locations,
    fetch_explore_settings, fetch_explore_sidebar, fetch_followers_you_know, fetch_list,
    fetch_list_choices, fetch_lists, fetch_member_lists, fetch_note_contributor,
    fetch_notification_cursors, fetch_notification_head, fetch_post_thread, fetch_quality_filter,
    fetch_scheduled_posts, fetch_search_settings, fetch_suggested_users, fetch_trends,
    fetch_typeahead, fetch_user, search_places, send_trend_feedback, set_explore_place,
    set_explore_setting, set_search_setting,
};
pub(crate) use queries::{
    delete_account_draft, edit_scheduled_post, fetch_account_drafts, publish_thread,
    save_account_draft,
};
pub(crate) use queries::{fetch_geo_enabled, update_published};

/// Where the session stands right now.
#[derive(Debug, Clone, Default)]
#[expect(
    clippy::large_enum_variant,
    reason = "the auth phase changes a handful of times per session and carries the profile"
)]
pub enum AuthState {
    /// `start` has not finished looking for a stored session yet.
    #[default]
    Unknown,
    /// No session: reads are served from fixtures and mutations only succeed locally.
    LoggedOut,
    /// X rejected the stored session (401). The shell asks the person to sign
    /// in again instead of silently dropping back to the fixture timeline.
    Expired,
    /// The sign-in helper is running; the UI should show a progress state.
    LoggingIn,
    /// A session is installed. The profile is fetched lazily, so it may still be `None`.
    LoggedIn(Option<User>),
    /// The last sign-in attempt failed with this message (no secrets in it).
    Error(String),
}

impl AuthState {
    /// Whether a live session is installed.
    pub fn is_logged_in(&self) -> bool {
        matches!(self, Self::LoggedIn(_))
    }
}

/// App-global session state: auth phase, the blocking client, and the fixture switch.
pub struct Service {
    auth: AuthState,
    client: Option<Arc<XClient>>,
    /// True while reads are served from `data::fixtures` instead of the network.
    use_fixtures: bool,
    /// `XRS_FIXTURES=1` forces fixtures even with a live session.
    forced_fixtures: bool,
    edit_subscription: Option<bool>,
    edit_subscription_pending: bool,
    fixture_folders: bookmark_folders::FixtureFolders,
    /// The bookmark folders the live session last read; the Add to Folder
    /// sheet opens on it and a folder edit replaces it.
    bookmark_folders: Vec<crate::data::BookmarkFolder>,
}

impl Global for Service {}

impl Service {
    fn new(forced_fixtures: bool) -> Self {
        Self {
            auth: AuthState::Unknown,
            client: None,
            // No session at boot, so sample data is the only thing there is to show.
            use_fixtures: true,
            forced_fixtures,
            edit_subscription: None,
            edit_subscription_pending: false,
            fixture_folders: bookmark_folders::FixtureFolders::default(),
            bookmark_folders: Vec::new(),
        }
    }

    /// Current authentication state.
    #[expect(
        dead_code,
        reason = "retained for service-layer consumers outside the shell"
    )]
    pub fn auth(&self) -> &AuthState {
        &self.auth
    }

    /// The blocking API client, once a session is installed.
    pub fn client(&self) -> Option<Arc<XClient>> {
        self.client.clone()
    }

    /// Whether reads are answered from fixtures.
    pub fn use_fixtures(&self) -> bool {
        self.use_fixtures
    }

    fn sync_fixtures(&mut self) {
        self.use_fixtures = self.forced_fixtures || self.client.is_none();
    }
}

/// Installs the service globals. Call once, right after `ui::nav::init`.
pub fn init(cx: &mut App) {
    let forced = fixtures_requested(crate::dev_aid::value("XRS_FIXTURES").as_deref());
    if forced {
        log::info!("XRS_FIXTURES is set; reads are served from fixtures");
    }
    // Screenshot aid: start with the offline banner visible so its layout can
    // be checked without pulling the network.
    if crate::dev_aid::aid("XRS_OFFLINE").is_some() {
        connectivity::force(true);
        log::info!("XRS_OFFLINE is set; the offline banner starts visible");
    }
    cx.set_global(Service::new(forced));
    store::install(cx);
    follow_store::install(cx);
    trend_store::install(cx);
    moderation::install(cx);
    badge::install(cx);
    let bus = cx.new(|_| ServiceEventBus);
    cx.set_global(ServiceEvents { bus });
}

/// Announces a written search safety switch, so the search page refetches the
/// tab it is showing.
pub fn emit_search_settings_changed(cx: &mut App) {
    events::emit(cx, ServiceEvent::SearchSettingsChanged);
}

/// Publishes a finished trend feedback choice, so every Explore list drops the
/// row it was about.
pub fn emit_trend_feedback(cx: &mut App, name: &str, applied: bool) {
    events::emit(
        cx,
        ServiceEvent::TrendFeedback {
            name: name.to_owned(),
            applied,
        },
    );
}

/// Current authentication state; `Unknown` when the service was never initialised.
pub fn auth_state(cx: &App) -> AuthState {
    cx.try_global::<Service>()
        .map_or(AuthState::Unknown, |service| service.auth.clone())
}

/// The live API client, if a session is installed.
pub fn client(cx: &App) -> Option<Arc<XClient>> {
    cx.try_global::<Service>().and_then(Service::client)
}

/// Whether a completed request still belongs to the installed session.
pub(super) fn is_current_client(cx: &App, request_client: &Arc<XClient>) -> bool {
    client(cx).is_some_and(|current| Arc::ptr_eq(&current, request_client))
}

/// Whether reads are served from fixtures. Defaults to true before `init`.
pub fn use_fixtures(cx: &App) -> bool {
    cx.try_global::<Service>().is_none_or(Service::use_fixtures)
}

/// Whether a live session is installed.
pub fn is_logged_in(cx: &App) -> bool {
    auth_state(cx).is_logged_in()
}

/// The signed-in account's profile, once `viewer::load` has resolved it.
pub fn viewer(cx: &App) -> Option<User> {
    match auth_state(cx) {
        AuthState::LoggedIn(user) => user,
        AuthState::Unknown
        | AuthState::LoggedOut
        | AuthState::Expired
        | AuthState::LoggingIn
        | AuthState::Error(_) => None,
    }
}

/// Stores a new auth phase, drops the client when the session is gone, and notifies
/// subscribers with `ServiceEvent::Auth`.
pub(crate) fn apply_auth(cx: &mut App, state: AuthState) {
    let signed_out = matches!(
        &state,
        AuthState::Unknown | AuthState::LoggedOut | AuthState::Expired | AuthState::Error(_)
    );
    if cx.has_global::<Service>() {
        let service = cx.global_mut::<Service>();
        if signed_out {
            service.client = None;
        }
        service.auth = state.clone();
        service.sync_fixtures();
    }
    // The viewer's mutuals belong to the account that asked for them, so a
    // different signed-in id drops them even without a sign-out.
    let viewer_id = match &state {
        AuthState::LoggedIn(Some(user)) if !user.id.is_empty() => Some(user.id.as_str()),
        _ => None,
    };
    queries::sync_viewer(viewer_id);
    if signed_out {
        // Engagement, follow and moderation overrides belong to the session
        // that made them.
        store::clear(cx);
        follow_store::clear(cx);
        moderation::clear(cx);
    }
    events::emit(cx, ServiceEvent::Auth(Box::new(state)));
    // The unread badge follows the session: it clears when signed out and
    // appears as soon as a client is installed.
    badge::refresh(cx);
}

/// Installs a freshly built client and moves the service to `LoggedIn`.
pub(crate) fn install_client(cx: &mut App, api: Arc<XClient>) {
    let previous = client(cx).map(|api| api.session());
    if cx.has_global::<Service>() {
        let service = cx.global_mut::<Service>();
        service.client = Some(Arc::clone(&api));
        service.edit_subscription = None;
        service.edit_subscription_pending = false;
    }
    log::info!("session installed; live X API enabled");
    apply_auth(cx, AuthState::LoggedIn(None));
    hand_session_to_window(cx, previous, Some(api.session()));
    viewer::load(cx, api);
}

/// Tells an open web window about a changed app session: fresh cookies for
/// the same account are pushed to it, and a different account (or a sign-out)
/// closes it, because its pages and history belong to the old one.
fn hand_session_to_window(
    cx: &mut App,
    previous: Option<crate::data::Session>,
    next: Option<crate::data::Session>,
) {
    match crate::auth::session_handoff(previous.as_ref(), next.as_ref()) {
        crate::auth::SessionHandoff::Nothing => {}
        crate::auth::SessionHandoff::Push => {
            let Some(next) = next else { return };
            if let Err(err) = crate::auth::push_session(&next) {
                log::warn!("could not hand the new session to the web window: {err:#}");
            }
        }
        crate::auth::SessionHandoff::Close => {
            if let Err(err) = crate::auth::close_webview() {
                log::debug!("no web window to close: {err:#}");
            } else {
                crate::shell::toast::show_message(
                    cx,
                    "Signed out or switched account; the x.com window was closed",
                );
            }
        }
    }
}

/// X rejected the stored session (401): keep the evidence, drop the client and
/// ask the person to sign in again. This does not fall back to fixtures, so a
/// dead session cannot loop silently against X.
pub(crate) fn expire_session(cx: &mut App) {
    if !is_logged_in(cx) {
        return;
    }
    log::warn!("X rejected the session; asking for a new sign-in");
    let previous = client(cx).map(|api| api.session());
    apply_auth(cx, AuthState::Expired);
    hand_session_to_window(cx, previous, None);
}

/// Whether the run forces fixtures (`XRS_FIXTURES=1`).
///
/// The screenshot/demo mode keeps the fixture shell even without a session;
/// normal launches show the logged-out landing instead.
pub fn fixtures_forced(cx: &App) -> bool {
    cx.try_global::<Service>()
        .is_some_and(|service| service.forced_fixtures)
}

fn fixtures_requested(value: Option<&str>) -> bool {
    value.is_some_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes"
        )
    })
}

/// Whether the current account is entitled to edit its published posts.
pub(crate) fn edit_subscription(cx: &App) -> bool {
    use_fixtures(cx) || cx.try_global::<Service>().and_then(|s| s.edit_subscription) == Some(true)
}

/// Lazily reads claims when an own post's overflow could offer Edit.
pub(crate) fn check_edit_subscription(cx: &mut App) {
    let Some(api) = client(cx).filter(|_| !use_fixtures(cx)) else {
        return;
    };
    let service = cx.global_mut::<Service>();
    if service.edit_subscription.is_some() || service.edit_subscription_pending {
        return;
    }
    service.edit_subscription_pending = true;
    let read = queries::fetch_edit_subscription(cx);
    cx.spawn(async move |cx| {
        let answer = read.await;
        cx.update(|cx| {
            if is_current_client(cx, &api) {
                let service = cx.global_mut::<Service>();
                service.edit_subscription_pending = false;
                service.edit_subscription = Some(answer.unwrap_or(false));
                cx.refresh_windows();
            }
        });
    })
    .detach();
}
#[cfg(test)]
mod tests {
    use super::{AuthState, fixtures_requested};
    use crate::data::User;

    #[test]
    fn only_logged_in_counts_as_signed_in() {
        assert!(AuthState::LoggedIn(None).is_logged_in());
        assert!(AuthState::LoggedIn(Some(User::default())).is_logged_in());
        assert!(!AuthState::Unknown.is_logged_in());
        assert!(!AuthState::LoggedOut.is_logged_in());
        assert!(!AuthState::LoggingIn.is_logged_in());
        assert!(!AuthState::Error("boom".to_owned()).is_logged_in());
    }

    #[test]
    fn fixtures_flag_accepts_common_truthy_values() {
        assert!(fixtures_requested(Some("1")));
        assert!(fixtures_requested(Some(" TRUE ")));
        assert!(fixtures_requested(Some("yes")));
        assert!(!fixtures_requested(Some("0")));
        assert!(!fixtures_requested(Some("")));
        assert!(!fixtures_requested(None));
    }
}
