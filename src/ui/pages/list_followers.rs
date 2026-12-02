//! One List's followers: the accounts subscribed to it, read-only.
//!
//! X's Android client opens this page from a list's follower count
//! (`ListSubscribersArgs`, the `ListSubscribersTimelineQuery` timeline) and
//! titles it "List followers"; the web client serves no page of its own for
//! it. Every row is the shared person cell, whose pill reads the service
//! follow store, so a follow made anywhere agrees with this list.

use std::rc::Rc;

use gpui::{Context, Entity, Render, Subscription, Window, div, prelude::*};

use crate::service::{self, Feed, FeedKind};
use crate::ui::components::ClickHandler;
use crate::ui::components::button::follow_handler;
use crate::ui::components::status;
use crate::ui::components::user_cell::user_cell;
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::feeds::{self, EmptyFn, FeedList, RowFn, TrackedFeed};
use crate::ui::theme::{self, Pal};

/// A List's followers as a paged account list.
pub struct ListFollowersPage {
    feed: TrackedFeed,
    _subscriptions: Vec<Subscription>,
    list: FeedList,
    /// Whether the `XRS_LIST_FOLLOWERS_FOCUS` aid has placed the keyboard.
    aid_focus_done: bool,
}

impl ListFollowersPage {
    /// Opens the followers feed for one list.
    pub fn new(list_id: String, cx: &mut Context<'_, Self>) -> Self {
        let mut subscriptions = Vec::new();
        let feed = TrackedFeed::open(FeedKind::ListSubscribers(list_id), cx, &mut subscriptions);
        Self {
            feed,
            _subscriptions: subscriptions,
            list: FeedList::new(),
            aid_focus_done: false,
        }
    }

    /// The number of list items: the accounts plus the footer row.
    fn item_count(&self, cx: &Context<'_, Self>) -> usize {
        let feed = self.feed.feed.read(cx);
        let rows = feed.users().len();
        rows + usize::from(rows == 0 || feeds::is_pending(feed))
    }
}

impl ListFollowersPage {
    /// Screenshot aid: `XRS_LIST_FOLLOWERS_FOCUS=row:<ix>|pill:<ix>` puts the
    /// keyboard on that row's stop once the accounts have loaded, so both
    /// rings can be captured with no pointer.
    fn aid_focus(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.aid_focus_done {
            return;
        }
        let Some(spec) = crate::dev_aid::value("XRS_LIST_FOLLOWERS_FOCUS") else {
            return;
        };
        let Some((kind, rest)) = spec.trim().split_once(':') else {
            return;
        };
        let Ok(ix) = rest.parse::<usize>() else {
            return;
        };
        let Some(user) = self.feed.feed.read(cx).users().get(ix).cloned() else {
            return;
        };
        let pill = kind == "pill";
        let id: gpui::ElementId = ("list-follower", ix).into();
        let (row_key, pill_key) =
            crate::ui::components::user_cell::stop_keys(&id, &user.screen_name);
        let key = if pill { &pill_key } else { &row_key };
        let handle = crate::ui::focus::handle(cx, key, follower_stop(ix, pill));
        self.aid_focus_done = true;
        crate::ui::focus_visible::note_keyboard();
        window.focus(&handle, cx);
    }
}

impl Render for ListFollowersPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        self.aid_focus(window, cx);
        let header = common::back_title_header(
            "list-followers-header",
            "List followers",
            None,
            None,
            pal,
            cx,
        );
        let empty: EmptyFn = Rc::new(move || {
            let (title, body) = empty_copy();
            status::empty_state(pal, title, body)
        });
        let rows = follower_rows(&self.feed.feed, empty, pal);
        self.list.sync(self.item_count(cx));
        self.list.set_load_more(&self.feed.feed);
        let body = div()
            .flex_1()
            .min_h_0()
            .child(self.list.render(rows, cx))
            .into_any_element();
        common::page(pal, header, body)
    }
}

/// The Tab stop of follower row `ix`: the row itself (0), then its Follow
/// pill (1), the shared person cell's pair.
fn follower_stop(ix: usize, pill: bool) -> isize {
    crate::ui::focus::row_index(ix, isize::from(pill))
}

/// The block the page shows once it loaded no followers: the bundle's
/// account-followers sentence adapted to this List, under its heading.
fn empty_copy() -> (&'static str, &'static str) {
    (
        "No followers yet",
        "When someone follows this List, they’ll show up here.",
    )
}

/// One follower row: the shared person cell with x-web's follow pill.
fn follower_rows(feed: &Entity<Feed>, empty: EmptyFn, pal: Pal) -> RowFn {
    let feed = feed.clone();
    let retry = feeds::feed_retry(feed.clone());
    Rc::new(move |ix, window, cx| {
        // The row is cloned first: the cell needs the app mutably for its
        // focus handle, which a live feed borrow would not allow.
        let user = feed.read(cx).users().get(ix).cloned();
        let Some(user) = user else {
            let state = feed.read(cx);
            return if state.error().is_some() {
                status::error_state(status::ERROR_SENTENCE, Rc::clone(&retry), pal)
            } else if feeds::is_pending(state) {
                status::loading_state(pal)
            } else {
                empty()
            };
        };
        let shown = service::follow_store::render(&user, cx);
        let handle = shown.screen_name.clone();
        let open: ClickHandler = Rc::new(move |_, cx| {
            nav::navigate(cx, Route::Profile(handle.clone()));
        });
        let follow = follow_handler(&shown);
        user_cell(
            ("list-follower", ix),
            &shown,
            true,
            true,
            open,
            follow,
            pal,
            ix,
            window,
            cx,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::{empty_copy, follower_stop};

    #[test]
    fn follower_rows_walk_the_row_then_its_follow_pill() {
        // The shared person cell gives each row the row stop (0) and its
        // Follow pill the next stop (1), so Tab reads row, pill, next row.
        for ix in 0..4 {
            let row = follower_stop(ix, false);
            let pill = follower_stop(ix, true);
            assert!(row < pill, "row {ix} comes before its pill");
            assert_eq!(pill - row, 1);
            assert!(
                pill < follower_stop(ix + 1, false),
                "row {ix} pill precedes the next row"
            );
        }
        // The band starts below the page chrome, where the row stops begin.
        assert!(follower_stop(0, false) >= crate::ui::focus::ROW_BASE);
    }

    #[test]
    fn the_empty_state_uses_the_short_cell_and_the_lists_sentence() {
        let (title, body) = empty_copy();
        assert_eq!(title, "No followers yet");
        // x-web's account-followers sentence (i18n b2b2c6ce) names the List
        // here, since this page lists the accounts following one.
        assert!(body.starts_with("When someone follows this List"));
        assert!(body.ends_with("show up here."));
    }
}
