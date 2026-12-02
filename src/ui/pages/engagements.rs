//! A post's activity page, the modal x-web opens from "View post
//! engagements": Quotes, Reposts and Likes.
//!
//! Each tab is its own read-only feed: Quotes is a Search timeline for
//! `quoted_tweet_id:<id>`; Reposts and Likes are X's Retweeters and
//! Favoriters account timelines. x-web shows the Likes tab on your own post
//! (a public post's page has the first two only); this page is reached from
//! that same own-post menu row, so it offers all three. Nothing here writes;
//! the header is x-web's and the back arrow returns to the post.

use std::rc::Rc;

use gpui::{AnyElement, App, Context, Render, Subscription, Window, div, prelude::*};

use crate::data::User;
use crate::service::FeedKind;
use crate::ui::components::button::follow_handler;
use crate::ui::components::header::header_plain;
use crate::ui::components::status;
use crate::ui::components::tabs::tabs;
use crate::ui::components::user_cell::user_cell;
use crate::ui::components::{ClickHandler, SelectHandler};
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::feeds::{self, EmptyFn, FeedList, RowFn, TrackedFeed};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens;

/// The engagement lists, in x-web's order.
const TABS: [&str; 3] = ["Quotes", "Reposts", "Likes"];

/// One post's engagement lists.
pub struct EngagementsPage {
    post_id: String,
    tab: usize,
    feeds: [Option<TrackedFeed>; 3],
    subscriptions: Vec<Subscription>,
    list: FeedList,
}

impl EngagementsPage {
    /// Builds the page and opens its first tab.
    pub fn new(post_id: String, cx: &mut Context<'_, Self>) -> Self {
        let mut page = Self {
            post_id,
            tab: 0,
            feeds: std::array::from_fn(|_| None),
            subscriptions: Vec::new(),
            list: FeedList::new(),
        };
        // Screenshot aid: `XRS_ENGAGEMENTS_TAB=reposts` (or `likes`) starts
        // on that tab, which cannot be clicked in a headless capture.
        match crate::dev_aid::value("XRS_ENGAGEMENTS_TAB").as_deref() {
            Some("reposts") => page.tab = 1,
            Some("likes") => page.tab = 2,
            _ => {}
        }
        page.open_tab(page.tab, cx);
        page
    }

    /// The feed kind a tab reads.
    fn kind(&self, tab: usize) -> FeedKind {
        match tab {
            1 => FeedKind::PostReposters(self.post_id.clone()),
            2 => FeedKind::PostLikers(self.post_id.clone()),
            _ => FeedKind::Quotes(self.post_id.clone()),
        }
    }

    /// Opens a tab's feed on first use.
    fn open_tab(&mut self, tab: usize, cx: &mut Context<'_, Self>) {
        if self.feeds.get(tab).is_none_or(Option::is_some) {
            return;
        }
        let kind = self.kind(tab);
        let tracked = TrackedFeed::open(kind, cx, &mut self.subscriptions);
        if let Some(slot) = self.feeds.get_mut(tab) {
            *slot = Some(tracked);
        }
    }

    /// Switches tabs, opening the feed and scrolling back to the top.
    fn select_tab(&mut self, tab: usize, cx: &mut Context<'_, Self>) {
        if tab >= TABS.len() || tab == self.tab {
            return;
        }
        self.tab = tab;
        self.open_tab(tab, cx);
        self.list.reset_to_top(0);
        cx.notify();
    }

    /// The selected tab's feed, once opened.
    fn current_feed(&self) -> Option<&TrackedFeed> {
        self.feeds.get(self.tab).and_then(Option::as_ref)
    }

    /// x-web's empty-state wording for one tab (its own sentence each).
    fn empty_copy(tab: usize) -> (&'static str, &'static str) {
        match tab {
            1 => (
                "No Reposts yet",
                "Share someone else's post on your timeline by reposting it. When you do, it'll show up here.",
            ),
            2 => (
                "No likes yet",
                "When someone taps the heart to Like this post, it'll show up here.",
            ),
            _ => (
                "No Quotes yet",
                "You will find a list of everyone who quoted this post here.",
            ),
        }
    }

    /// Rows for the selected tab and the row count its list should hold.
    fn rows(&self, pal: Pal, cx: &mut App) -> (RowFn, usize) {
        let Some(tracked) = self.current_feed() else {
            return (Rc::new(|_, _, _| div().into_any_element()), 0);
        };
        let feed = tracked.feed.clone();
        let (title, body) = Self::empty_copy(self.tab);
        let empty: EmptyFn = Rc::new(move || common::empty_state(pal, title, body));
        if self.tab == 0 {
            let handler = feeds::feed_action_handler(&feed);
            let rows = feeds::post_rows(&feed, None, handler, pal, empty);
            let count = feeds::post_row_count(feed.read(cx), None);
            return (rows, count);
        }
        let count = {
            let read = feed.read(cx);
            let slice = read.users().len();
            slice + usize::from(slice == 0 || feeds::is_pending(read))
        };
        let users_feed = feed.clone();
        let retry = feeds::feed_retry(feed.clone());
        let rows: RowFn = Rc::new(move |ix, window, cx| {
            let user = users_feed.read(cx).users().get(ix).cloned();
            let Some(user) = user else {
                let state = users_feed.read(cx);
                return if state.error().is_some() {
                    status::error_state(status::ERROR_SENTENCE, Rc::clone(&retry), pal)
                } else if feeds::is_pending(state) {
                    status::loading_state(pal)
                } else {
                    empty()
                };
            };
            user_row(ix, &user, pal, window, cx)
        });
        (rows, count)
    }
}

/// One account row of the Reposts or Likes tab.
fn user_row(ix: usize, user: &User, pal: Pal, window: &mut Window, cx: &mut App) -> AnyElement {
    let shown = crate::service::follow_store::render(user, cx);
    let handle = shown.screen_name.clone();
    let open: ClickHandler = Rc::new(move |_, cx| {
        nav::navigate(cx, Route::Profile(handle.clone()));
    });
    let follow = follow_handler(&shown);
    // x-web separates the account rows with the tab strip's hairline.
    div()
        .w_full()
        .border_b_1()
        .border_color(pal.divider)
        .child(user_cell(
            ("engagement-user", ix),
            &shown,
            true,
            true,
            open,
            follow,
            pal,
            ix,
            window,
            cx,
        ))
        .into_any_element()
}

impl Render for EngagementsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        let back: ClickHandler = Rc::new(|_, cx| nav::navigate(cx, Route::Back));
        let filter = div()
            .id("engagements-filter")
            .size(tokens::size::ACTION_TARGET())
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            // x-web's trailing sliders sit 45px from the column edge; the
            // header's 16px padding leaves 17px of the 34px target, so the
            // remaining 12px is an explicit margin.
            .mr(tokens::space::SM())
            .child(crate::ui::icons::icon_el(
                crate::ui::icons::Icon::Sliders,
                pal.fg,
                tokens::size::ACTION_ICON(),
            ))
            .into_any_element();
        let header = header_plain(
            "engagements-header",
            "Post activity",
            None,
            Some(back),
            Some(filter),
            None,
            None,
            pal,
        );
        let select: SelectHandler = {
            let weak = cx.weak_entity();
            Rc::new(move |tab, _, cx| {
                if let Some(page) = weak.upgrade() {
                    page.update(cx, |page, cx| page.select_tab(tab, cx));
                }
            })
        };
        let tab_bar = tabs("engagements-tabs", &TABS, self.tab, select, pal);
        let (rows, count) = self.rows(pal, cx);
        self.list.sync(count);
        if let Some(tracked) = self.current_feed() {
            self.list.set_load_more(&tracked.feed);
        }
        let body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(tab_bar)
            .child(self.list.render(rows, cx));
        common::page(pal, header.into_any_element(), body.into_any_element())
    }
}
