//! The unread badge counts X shows on the notification and message icons.
//!
//! x-web reads them from `i/api/2/badge_count/badge_count.json`, which only
//! reports counts; nothing here marks a notification or a message read. The
//! counts are cached in a global and refreshed on a slow timer so the shell's
//! rail and bottom bar can read them without touching the network.

use std::{sync::Arc, time::Duration};

use gpui::{App, AppContext as _, Global};

use crate::data::BadgeCounts;

use super::{auth_state, client, fetch};

/// How often the counts are refreshed while the app runs.
const REFRESH: Duration = Duration::from_secs(120);

/// The first refresh waits only briefly, so the badge appears once the stored
/// session has been installed.
const FIRST_REFRESH: Duration = Duration::from_secs(5);

/// The counts fixture mode reports, so the offline build still exercises the
/// Notifications and Messages badge chrome without a live account.
const FIXTURE_COUNTS: BadgeCounts = BadgeCounts {
    notifications: 3,
    dms: 1,
};

/// The last counts X reported, shared with the shell.
#[derive(Default)]
pub struct Badges {
    counts: BadgeCounts,
    fixture_notifications_read: bool,
}

impl Global for Badges {}

/// Installs the cache and starts the refresh loop.
pub fn install(cx: &mut App) {
    cx.set_global(Badges::default());
    cx.spawn(async move |cx| {
        let mut delay = FIRST_REFRESH;
        loop {
            cx.background_executor().timer(delay).await;
            delay = REFRESH;
            cx.update(refresh);
        }
    })
    .detach();
}

/// The counts the last read reported, or zeroes before X has answered.
///
/// The shell reads this once per render and hands the counts to every badge
/// site, so one frame never mixes two reads.
pub fn counts(cx: &App) -> BadgeCounts {
    cx.try_global::<Badges>()
        .map_or(BadgeCounts::default(), |badges| badges.counts)
}

/// Reads the counts in the background and stores them.
///
/// Fixtures supply local counts; a signed-out live session clears stale counts.
pub fn refresh(cx: &mut App) {
    if super::use_fixtures(cx) {
        let unread = crate::dev_aid::value("XRS_FIXTURE_UNREAD");
        let read = cx
            .try_global::<Badges>()
            .is_some_and(|badges| badges.fixture_notifications_read);
        apply(fixture_counts(unread.as_deref(), read), cx);
        return;
    }
    if !auth_state(cx).is_logged_in() {
        clear(cx);
        return;
    }
    let Some(api) = client(cx) else {
        return;
    };
    let request_client = Arc::clone(&api);
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move {
                fetch::call_blocking(&api, crate::api::XClient::badge_counts)
            })
            .await;
        let counts = result.unwrap_or_else(|err| {
            log::debug!("badge counts were not readable: {err}");
            BadgeCounts::default()
        });
        log::debug!("badge counts read: {counts:?}");
        cx.update(|cx| {
            if super::is_current_client(cx, &request_client) {
                apply(counts, cx);
            }
        });
    })
    .detach();
}

/// A capture can hold both badges at zero or start with just notifications unread.
fn fixture_counts(unread: Option<&str>, read: bool) -> BadgeCounts {
    match unread {
        Some("0") => BadgeCounts::default(),
        Some("notifications") if read => BadgeCounts::default(),
        Some("notifications") => BadgeCounts {
            dms: 0,
            ..FIXTURE_COUNTS
        },
        _ => FIXTURE_COUNTS,
    }
}

/// Simulates the fixture-only mark-read response without calling X.
pub fn mark_fixture_notifications_read(cx: &mut App) {
    if !super::use_fixtures(cx)
        || crate::dev_aid::value("XRS_FIXTURE_UNREAD").is_none_or(|value| value != "notifications")
    {
        return;
    }
    // Keep the unread state visible long enough for both badge states to be
    // inspected, as if the mark-read request were in flight.
    refresh(cx);
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(600))
            .await;
        cx.update(|cx| {
            if cx.has_global::<Badges>() && super::use_fixtures(cx) {
                cx.global_mut::<Badges>().fixture_notifications_read = true;
                refresh(cx);
            }
        });
    })
    .detach();
}

/// Stores the counts and repaints the windows that show them.
pub(super) fn apply(counts: BadgeCounts, cx: &mut App) {
    let previous = cx
        .try_global::<Badges>()
        .map_or(BadgeCounts::default(), |badges| badges.counts);
    if previous == counts {
        return;
    }
    if !cx.has_global::<Badges>() {
        cx.set_global(Badges::default());
    }
    cx.global_mut::<Badges>().counts = counts;
    cx.refresh_windows();
    // A rise in the unread counts is a notification or a message that just
    // arrived; announce it only when the person asked for a desktop warning
    // and xrs is not the window they are looking at. Fixture runs never raise
    // one, so an offline test leaves the desktop alone.
    let increase = crate::toast::increase(previous, counts);
    if increase != BadgeCounts::default()
        && crate::prefs::notify_desktop(cx)
        && !super::use_fixtures(cx)
        && !crate::win32::foreground_is_ours()
    {
        crate::toast::announce(increase);
    }
}

/// Clears the counts, e.g. after signing out or when fixtures answer reads.
pub fn clear(cx: &mut App) {
    apply(BadgeCounts::default(), cx);
}

#[cfg(test)]
mod tests {
    use super::{FIRST_REFRESH, FIXTURE_COUNTS, REFRESH, fixture_counts};

    #[test]
    fn the_unread_capture_can_hold_the_fixture_badges_at_zero() {
        assert_eq!(fixture_counts(None, false), FIXTURE_COUNTS);
        assert_eq!(fixture_counts(Some("4"), false), FIXTURE_COUNTS);
        assert_eq!(
            fixture_counts(Some("0"), false),
            crate::data::BadgeCounts::default()
        );
    }

    #[test]
    fn the_notifications_fixture_stays_read_on_later_refreshes() {
        assert_eq!(
            fixture_counts(Some("notifications"), false),
            crate::data::BadgeCounts {
                notifications: 3,
                dms: 0
            }
        );
        assert_eq!(
            fixture_counts(Some("notifications"), true),
            crate::data::BadgeCounts::default()
        );
    }

    #[test]
    fn the_badge_refreshes_on_a_slow_timer_and_once_soon_after_start() {
        assert_eq!(REFRESH, std::time::Duration::from_secs(120));
        assert!(
            FIRST_REFRESH < REFRESH,
            "the first read must beat the slow tick"
        );
    }
}
