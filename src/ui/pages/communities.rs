//! Communities: x-web's communities explore page — the header with its search
//! action, the topic chips and the ranked feed of community posts.

use std::rc::Rc;

use gpui::{AnyElement, App, Context, Render, Subscription, Window, div, prelude::*};

use crate::service::Feed;
use crate::service::FeedKind;
use crate::ui::components::header::header;
use crate::ui::components::post::PostActionHandler;
use crate::ui::components::{ClickHandler, activates, track_focus_ring};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::feeds::{self, EmptyFn, FeedList, RowFn, TrackedFeed};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{
    WithTextStyle, icon as icon_size, radius, size, space, type_scale, weight,
};

/// The topic chips above the feed, in x-web's order.
const TOPICS: [&str; 6] = [
    "Sports",
    "Technology",
    "Art",
    "Entertainment",
    "Gaming",
    "Politics",
];

/// The communities explore page: chips over the ranked community feed.
pub struct CommunitiesPage {
    feed: TrackedFeed,
    _subscriptions: Vec<Subscription>,
    list: FeedList,
    /// Whether the `XRS_CONTEXT_FOCUS` aid has put the ring on its line.
    aid_focus_done: bool,
}

impl CommunitiesPage {
    /// Opens the communities explore feed.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let mut subscriptions = Vec::new();
        let feed = TrackedFeed::open(FeedKind::Communities, cx, &mut subscriptions);
        Self {
            feed,
            _subscriptions: subscriptions,
            list: FeedList::new(),
            aid_focus_done: false,
        }
    }

    /// The header: back, the title and the search action.
    fn header(pal: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        let back: ClickHandler = Rc::new(|_, cx| nav::navigate(cx, Route::Back));
        let search = common::icon_button(
            "communities-search",
            Icon::Search,
            pal,
            icon_size::SM(),
            cx,
            // x-web's communities search action opens the communities search,
            // which is the Discover Communities page (its field reads "Search
            // for Communities and Posts").
            Route::CommunitiesDiscover,
        );
        header(
            "communities-header",
            "Communities",
            None,
            Some(back),
            Some(search),
            pal,
        )
    }

    /// The ranked community feed.
    fn timeline(&mut self, pal: Pal, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let handler = feeds::feed_action_handler(&self.feed.feed);
        // x-web's empty copy for this page (the served i18n: d7346632 and
        // b732a4cc), drawn as the shared empty-state block.
        let empty: EmptyFn = Rc::new(move || {
            common::empty_state(
                pal,
                "You haven’t joined any Communities yet",
                "When you do, you’ll see their posts here.",
            )
        });
        let rows = community_rows(&self.feed.feed, handler, pal, empty);
        let count = feeds::post_row_count(self.feed.feed.read(cx), None);
        self.list.sync(count);
        self.list.set_load_more(&self.feed.feed);
        self.list.render(rows, cx)
    }
}

impl Render for CommunitiesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        // Screenshot aid: `XRS_CONTEXT_FOCUS=<row>` puts the keyboard ring
        // on that post's community line once its row has loaded.
        if !self.aid_focus_done
            && let Some(value) = crate::dev_aid::value("XRS_CONTEXT_FOCUS")
            && let Ok(ix) = value.trim().parse::<usize>()
            && self.feed.feed.read(cx).posts().len() > ix
        {
            self.aid_focus_done = true;
            let focus =
                crate::ui::focus::handle(cx, &format!("community-context-{ix}"), context_stop(ix));
            crate::ui::focus_visible::note_keyboard();
            window.focus(&focus, cx);
        }
        let header = Self::header(pal, cx);
        let topics = topics(pal);
        let body = div()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(topics)
            .child(self.timeline(pal, cx));
        common::page(pal, header, body.into_any_element())
    }
}

/// Rows for the community feed: the community's name above every post that
/// carries one, as x-web labels community timelines.
fn community_rows(
    feed: &gpui::Entity<Feed>,
    handler: PostActionHandler,
    pal: Pal,
    empty: EmptyFn,
) -> RowFn {
    let inner = feeds::post_rows(feed, None, Rc::clone(&handler), pal, Rc::clone(&empty));
    let feed = feed.clone();
    Rc::new(move |ix, window, cx| {
        let community = feed.read(cx).posts().get(ix).and_then(|post| {
            post.community
                .clone()
                .map(|name| (name, post.community_id.clone()))
        });
        let row = inner(ix, window, cx);
        match community {
            Some((name, id)) => div()
                .flex()
                .flex_col()
                .w_full()
                .child(community_context(ix, name, id, pal, window, cx))
                // The context line already carries the row's top padding, so the
                // post row gives most of it back rather than doubling it.
                .child(div().mt(-space::SM()).child(row))
                .into_any_element(),
            None => row,
        }
    })
}

fn context_stop(ix: usize) -> isize {
    use crate::ui::components::{ACTION_SLOTS, action_slot};
    crate::ui::focus::row_index(ix, action_slot(ACTION_SLOTS - 1) + 1)
}

/// The people glyph and community name x-web prints above a community post;
/// clicking it opens the community's timeline, and it is the row's own Tab
/// stop. The shared post row claims the article and six action slots;
/// the community label takes the next free slot.
fn community_context(
    ix: usize,
    name: String,
    id: Option<String>,
    pal: Pal,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let focus = crate::ui::focus::handle(cx, &format!("community-context-{ix}"), context_stop(ix));
    let link = id.clone();
    let key_id = id.clone();
    let line = div()
        .id(("community-context", ix))
        .flex()
        .items_center()
        .gap(space::SM())
        // x-web hangs the glyph out of the post body's column so the community
        // name lines up with the post's own name: the row's 16px inset plus the
        // 24px the glyph's box takes before the name.
        .pl(space::LG() + space::XXL())
        .pr(space::LG())
        .pt(space::MD())
        .with_text(type_scale::CAPTION())
        .text_color(pal.fg_secondary)
        .when(link.is_some(), |el| {
            el.cursor_pointer()
                .hover(move |style| style.text_color(pal.fg))
        })
        .on_click(move |_, _, cx| {
            if let Some(id) = link.clone() {
                nav::navigate(cx, Route::Community(id));
            }
        })
        .child(icon_el(
            Icon::CommunitiesFilled,
            pal.fg_secondary,
            icon_size::CONTEXT(),
        ))
        .child(div().font_weight(weight::BOLD).truncate().child(name));
    track_focus_ring(div().w_full().child(line), Some(&focus), window, pal)
        // Enter or Space on the focused line opens the community and stops
        // there, so the post row beneath does not also open.
        .on_key_down(move |event, _window, cx| {
            if activates(&event.keystroke.key)
                && let Some(id) = key_id.clone()
            {
                nav::navigate(cx, Route::Community(id));
            }
            cx.stop_propagation();
        })
        .into_any_element()
}
/// The topic chip strip both communities pages draw: outlined pills that scroll
/// horizontally.
pub(crate) fn topics(pal: Pal) -> AnyElement {
    div()
        .id("communities-topics")
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(space::SM())
        // x-web insets the strip 12px horizontally (the first pill starts
        // 11px into the column at 1280) and leaves 11px above the 32px
        // chips; the extra few pixels our pill border adds at the top are
        // absorbed by the smaller vertical padding.
        .px(space::MD())
        .py(space::SM())
        .overflow_x_scroll()
        .children(TOPICS.map(|topic| chip(topic, pal)))
        .into_any_element()
}

/// One outlined topic chip.
fn chip(topic: &'static str, pal: Pal) -> AnyElement {
    div()
        .h(size::BUTTON_SMALL())
        .flex_shrink_0()
        .flex()
        .items_center()
        .px(space::LG())
        .rounded(radius::PILL())
        .border_1()
        .border_color(pal.border)
        .hover(move |style| style.bg(pal.hover))
        .child(
            div()
                .with_text(type_scale::BODY())
                .font_weight(weight::BOLD)
                .child(topic),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{TOPICS, context_stop};
    use crate::ui::components::{ACTION_SLOTS, ROW_SLOT, action_slot, activates};
    use crate::ui::focus::{ROW_BASE, ROW_STRIDE, row_index};

    #[test]
    fn the_topic_strip_keeps_x_webs_order() {
        assert_eq!(TOPICS[0], "Sports");
        assert_eq!(TOPICS[TOPICS.len() - 1], "Politics");
    }

    #[test]
    fn the_community_line_walks_after_the_posts_actions() {
        let share = action_slot(ACTION_SLOTS - 1);
        assert!(row_index(0, share) < context_stop(0));
        assert!(context_stop(0) < row_index(1, ROW_SLOT));
        assert_eq!(row_index(1, ROW_SLOT), ROW_BASE + ROW_STRIDE);
        // Enter and Space open the focused line; j does not.
        assert!(activates("enter") && activates("space") && !activates("j"));
    }
}
