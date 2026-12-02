//! Switching the signed-in account.
//!
//! A switch has three parts: the new account's session becomes the live one
//! (the auth slot every read already uses), the caches that belong to the old
//! session are dropped, and every feed is told to read again. The caches are
//! named in one list so a new one cannot be forgotten.

use std::sync::Arc;

use gpui::{App, AppContext as _};

use crate::{api::XClient, auth};

use super::{ServiceEvent, events, install_client, store};

type ClearCache = fn(&mut App);

/// The shared session-scoped caches, in the order a switch clears them.
/// Keeping the name and reset together makes this the list the switch runs.
const SESSION_CACHES: [(&str, ClearCache); 10] = [
    ("post store", |cx| store::clear_session(cx)),
    ("follow store", super::follow_store::clear),
    ("moderation store", |cx| super::moderation::clear(cx)),
    ("unread Notifications and Messages", super::badge::clear),
    ("hidden trends", super::trend_store::clear),
    ("resolved profiles", |_| super::queries::clear_profiles()),
    ("profile pages and feeds", |_| {
        crate::ui::pages::profile::clear_profiles();
    }),
    ("translated bios", |_| {
        crate::ui::pages::profile::clear_bio_translations();
    }),
    ("FollowersYouKnow", |_| super::queries::clear_mutuals()),
    ("post title", crate::shell::focal::clear),
];

/// Clears every session-scoped cache; the next reads belong to another
/// account, so nothing from the previous one may survive.
pub(super) fn reset_session_caches(cx: &mut App) {
    for (name, clear) in SESSION_CACHES {
        log::debug!("clearing session cache: {name}");
        clear(cx);
    }
}

/// Commits a new account in memory before asking the shell and feeds to reload.
pub(super) fn install_switched_client(cx: &mut App, api: Arc<XClient>) {
    reset_session_caches(cx);
    install_client(cx, api);
    events::emit(cx, ServiceEvent::SessionSwitched);
}

/// Signs in as a stored account: its session becomes the live one, the caches
/// are cleared and every feed reads again.
pub fn switch(cx: &mut App, id: &str) {
    let id = id.to_owned();
    let wanted = id.clone();
    cx.spawn(async move |cx| {
        let loaded: anyhow::Result<Arc<XClient>> = cx
            .background_spawn(async move {
                let session = auth::accounts::activate(&wanted)?;
                Ok(Arc::new(XClient::new(session)?))
            })
            .await;
        cx.update(|cx| match loaded {
            Ok(api) => {
                log::info!("switched to account {id}");
                install_switched_client(cx, api);
            }
            Err(err) => {
                log::warn!("could not switch to account {id}: {err:#}");
                crate::shell::toast::show_notice(cx, switch_failure_message(&err));
            }
        });
    })
    .detach();
}

fn switch_failure_message(error: &anyhow::Error) -> &'static str {
    if error.is::<auth::accounts::Unavailable>() {
        "That saved sign-in was unavailable and removed. Add the account again to sign in."
    } else {
        "Could not switch accounts"
    }
}

/// Forgets the signed-in account and moves to another stored one, or signs out
/// when it was the last.
pub fn logout_active(cx: &mut App) {
    if super::fixtures_forced(cx) {
        crate::shell::toast::show_notice(cx, "Sample account: no sign-in was changed");
        return;
    }
    cx.spawn(async move |cx| {
        let next = cx
            .background_spawn(async { auth::accounts::forget_active() })
            .await;
        cx.update(|cx| match next {
            Ok(Some(account)) => switch_after_logout(cx, account.id),
            Ok(None) => super::lifecycle::logout(cx),
            Err(err) => {
                log::warn!("could not forget the signed-in account: {err:#}");
                crate::shell::toast::show_notice(cx, "Could not log out");
            }
        });
    })
    .detach();
}

fn switch_after_logout(cx: &mut App, first: String) {
    cx.spawn(async move |cx| {
        let (removed, next) = cx
            .background_spawn(async move {
                let mut candidate = Some(first);
                let mut removed = false;
                while let Some(id) = candidate {
                    match auth::accounts::activate(&id) {
                        Ok(session) => {
                            return (
                                removed,
                                XClient::new(session).map(|api| Some(Arc::new(api))),
                            );
                        }
                        Err(error) if error.is::<auth::accounts::Unavailable>() => {
                            removed = true;
                            candidate = auth::accounts::load()
                                .accounts
                                .into_iter()
                                .next()
                                .map(|row| row.id);
                        }
                        Err(error) => return (removed, Err(error)),
                    }
                }
                (removed, Ok(None))
            })
            .await;
        cx.update(|cx| {
            match next {
                Ok(Some(api)) => install_switched_client(cx, api),
                Ok(None) => super::lifecycle::logout(cx),
                Err(error) => {
                    log::warn!("could not resume another account after sign-out: {error:#}");
                    super::lifecycle::logout(cx);
                    crate::shell::toast::show_notice(
                        cx,
                        "Couldn't switch to another saved account",
                    );
                    return;
                }
            }
            if removed {
                crate::shell::toast::show_notice(cx, "An unavailable saved sign-in was removed");
            }
        });
    })
    .detach();
}

/// Records the profile the viewer fetch just resolved on the active account,
/// so the switcher can name it.
pub(super) fn rename_active(user: crate::data::User, cx: &App) {
    cx.background_spawn(async move {
        if let Err(err) = auth::accounts::rename(&user) {
            log::debug!("could not name the active account: {err:#}");
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use gpui::App;

    use crate::{
        data::{BadgeCounts, User},
        service::{badge, follow_store, moderation, queries, store, trend_store},
        shell::{focal, window_title},
        ui::{nav::Route, pages::profile},
    };

    use super::{SESSION_CACHES, reset_session_caches, switch_failure_message};

    const KEY: &str = "previous-account-fixture";
    const UNREAD: BadgeCounts = BadgeCounts {
        notifications: 17,
        dms: 4,
    };

    #[test]
    fn a_removed_account_explains_how_to_sign_in_again() {
        let error = crate::auth::accounts::Unavailable.into();
        assert_eq!(
            switch_failure_message(&error),
            "That saved sign-in was unavailable and removed. Add the account again to sign in."
        );
        assert_eq!(
            switch_failure_message(&anyhow::anyhow!("fixture failure")),
            "Could not switch accounts"
        );
    }

    #[test]
    fn every_session_cache_is_listed_once() {
        assert_eq!(
            SESSION_CACHES.map(|(name, _)| name),
            [
                "post store",
                "follow store",
                "moderation store",
                "unread Notifications and Messages",
                "hidden trends",
                "resolved profiles",
                "profile pages and feeds",
                "translated bios",
                "FollowersYouKnow",
                "post title",
            ]
        );
    }

    fn seed_shared_stores(cx: &mut App, user: &User) {
        store::install(cx);
        follow_store::install(cx);
        moderation::install(cx);
        trend_store::install(cx);
        badge::install(cx);

        store::hide(KEY, cx);
        follow_store::optimistic(cx, &user.id, &user.screen_name, true);
        let key = moderation::account_key(&user.id, &user.screen_name);
        moderation::store(cx).unwrap().begin(
            &key,
            moderation::Flags::default(),
            moderation::Flags {
                muting: true,
                blocking: true,
            },
        );
        trend_store::hide(KEY, cx);
        badge::apply(UNREAD, cx);
        focal::report(KEY, "Sample name", "Sample post", cx);
    }

    fn cached_state(cx: &App, user: &User) -> [bool; 5] {
        [
            store::is_hidden(KEY, cx),
            follow_store::render(user, cx).following,
            moderation::render(user, cx).muting,
            trend_store::hidden(KEY, cx),
            focal::current(cx).is_some(),
        ]
    }

    #[test]
    fn switching_clears_the_old_session_caches_and_unread_title() {
        // No window, account files, API client or network: only the same
        // in-memory stores and reset that a successful switch uses.
        gpui_platform::headless().run(|cx| {
            let viewer = User {
                id: KEY.to_owned(),
                screen_name: KEY.to_owned(),
                ..User::default()
            };
            seed_shared_stores(cx, &viewer);
            let queries_cached = queries::seed_caches(&viewer);
            let page_cached = profile::seed_cache(KEY, viewer.clone());
            let title = |cx: &App| {
                window_title(
                    &Route::Notifications,
                    None,
                    focal::current(cx),
                    badge::counts(cx),
                )
            };
            assert_eq!(cached_state(cx, &viewer), [true; 5]);
            assert_eq!(queries_cached(), [true; 2]);
            assert!(page_cached());
            assert_eq!(badge::counts(cx), UNREAD);
            assert_eq!(title(cx), "(21) Notifications / X");

            reset_session_caches(cx);

            assert_eq!(cached_state(cx, &viewer), [false; 5]);
            assert_eq!(queries_cached(), [false; 2]);
            assert!(!page_cached());
            assert_eq!(badge::counts(cx), BadgeCounts::default());
            assert_eq!(title(cx), "Notifications / X");
            assert_eq!(
                window_title(&Route::Home, None, focal::current(cx), badge::counts(cx)),
                "Home / X"
            );
            cx.quit();
        });
    }
}
