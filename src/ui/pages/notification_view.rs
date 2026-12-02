//! The "Liked" page behind a multi-post like notification.
//!
//! x-web turns the notification's Urt endpoint into its `/i/timeline` page:
//! a back bar with the endpoint's title ("Liked") and subtitle ("by …"), then
//! the posts the endpoint lists as ordinary post rows. The endpoint is read
//! once, read-only; its timeline carries no cursor, so the page is one page.

use gpui::{Context, Render, Subscription, Window, div, prelude::*};

use crate::service::FeedKind;
use crate::ui::pages::common;
use crate::ui::pages::feeds::{self, FeedList, PostKey, PostSelection, TrackedFeed};
use crate::ui::theme::{self, Pal};

/// One notification's "Liked" page.
pub struct NotificationViewPage {
    title: String,
    subtitle: Option<String>,
    feed: TrackedFeed,
    _subscriptions: Vec<Subscription>,
    list: FeedList,
    selection: PostSelection,
}

impl NotificationViewPage {
    /// Opens the endpoint's page and starts its read.
    pub fn new(
        url: String,
        title: String,
        subtitle: Option<String>,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let mut subscriptions = Vec::new();
        let feed = TrackedFeed::open(FeedKind::NotificationView(url), cx, &mut subscriptions);
        Self {
            title,
            subtitle,
            feed,
            _subscriptions: subscriptions,
            list: FeedList::new(),
            selection: PostSelection::default(),
        }
    }

    /// The row count the list holds: one per post (a one-page read).
    fn item_count(&self, cx: &Context<'_, Self>) -> usize {
        let feed = self.feed.feed.read(cx);
        feeds::post_row_count(feed, None)
    }

    /// Applies a per-post key to the row the keyboard selected.
    pub(crate) fn handle_post_key(&mut self, key: PostKey, cx: &mut Context<'_, Self>) -> bool {
        let feed = self.feed.feed.clone();
        let pal = theme::pal(cx);
        let applied = feeds::handle_post_key(&feed, &self.list, &mut self.selection, key, pal, cx);
        if applied {
            cx.notify();
        }
        applied
    }

    /// Rows for the endpoint's posts.
    fn rows(&self, pal: Pal) -> feeds::RowFn {
        let feed = self.feed.feed.clone();
        let handler = feeds::feed_action_handler(&feed);
        let empty: feeds::EmptyFn = std::rc::Rc::new(move || {
            common::empty_state(pal, "Nothing to see here — yet", "No posts to show.")
        });
        feeds::post_rows(&feed, None, handler, pal, empty)
    }
}

impl Render for NotificationViewPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        let header = common::back_title_header_plain(
            "notification-view-header",
            self.title.clone(),
            self.subtitle.clone().map(Into::into),
            None,
            pal,
            cx,
        );
        self.list.sync(self.item_count(cx));
        let rows = self.rows(pal);
        let body = div()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(self.list.render(rows, cx));
        common::page(pal, header, body.into_any_element())
    }
}
