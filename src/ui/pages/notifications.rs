//! The X notification inbox: aggregated like, repost, follow and reply rows,
//! and the Mentions tab, which renders every mention as a full post row.
//!
//! Row anatomy follows x-web: a 24px kind glyph in a 40px column, the actors'
//! 32px avatars, the sentence with the leading name in bold and a muted
//! timestamp, then the target post's text (three lines, secondary) with its
//! 64px thumbnail on the right.

use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, HighlightStyle, ObjectFit, Pixels, Render, Rgba,
    StyledText, Subscription, Task, Window, div, img, prelude::*,
};

use crate::data::{NotificationItem, NotificationKind, Post, User};
use crate::service::{self, Feed, FeedKind};
use crate::shell::actions::{NextPost, OpenSelected, PreviousPost};
use crate::ui::components::format;
use crate::ui::components::header::header_plain;
use crate::ui::components::post::post_row_at;
use crate::ui::components::tabs::{TabInsets, tabs_growing_labels};
use crate::ui::components::{self, Claim, ClickHandler, PostActionHandler, SelectHandler};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::feeds::{self, EmptyFn, FeedList, RowFn, ScrollKey, TrackedFeed};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{
    self, WithTextStyle, alpha, avatar as avatar_size, icon as icon_size, radius, size, space,
    type_scale, weight,
};

/// x.com's notification settings page, which the header's gear opens in the
/// signed-in webview (x-web links the gear to it).
const NOTIFICATION_SETTINGS_URL: &str = "https://x.com/settings/notifications";

/// Tab labels, in display order.
const TABS: [&str; 2] = ["All", "Mentions"];

/// The key context the j/k/Enter bindings in `shell::actions` are scoped to.
const KEY_CONTEXT: &str = "notifications";

/// Actors shown in the face row of one aggregated notification (X caps it at 8).
const MAX_FACES: usize = 8;

/// How often the inbox checks X for notifications that arrived since the page
/// was read; x-web's inbox refreshes on the same slow cadence.
const REFRESH_INTERVAL: Duration = Duration::from_secs(120);

/// Lines of the target post shown under a notification message.
const TARGET_LINES: usize = 3;

/// The separator between a notification's sentence and its timestamp.
const SEPARATOR: &str = " · ";

/// The inbox's selected filter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    All,
    Mentions,
}

impl Tab {
    /// The tab at `index`; out-of-range values fall back to All.
    fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Mentions,
            _ => Self::All,
        }
    }

    /// The tab's position in the bar.
    fn index(self) -> usize {
        match self {
            Self::All => 0,
            Self::Mentions => 1,
        }
    }

    /// Whether this tab keeps `item`.
    fn keeps(self, item: &NotificationItem) -> bool {
        match self {
            Self::All => true,
            Self::Mentions => is_conversation(item.kind),
        }
    }

    /// The tab's empty-state sentence and explanation.
    fn empty(self) -> (&'static str, &'static str) {
        match self {
            Self::All => (
                "Nothing to see here — yet",
                "From likes to reposts and a whole lot more, this is where all the action happens.",
            ),
            Self::Mentions => (
                "Nothing to see here — yet",
                "When someone mentions you, you’ll find it here.",
            ),
        }
    }
}

/// The rows that arrived while the inbox was open. The pill holds them until
/// the reader asks for them; a press clears the hold, so the pill hides and
/// the page reloads from the top.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Arrivals(usize);

impl Arrivals {
    /// Holds the rows the head read found above the page's copy.
    fn hold(&mut self, count: usize) {
        self.0 = count;
    }

    /// Whether the pill is on screen.
    fn showing(self) -> bool {
        self.0 > 0
    }

    /// A press of the pill: true when it was showing, which is the page's
    /// signal to reload and jump to the top. Pressing an empty pill does
    /// nothing.
    fn press(&mut self) -> bool {
        let was = self.showing();
        self.0 = 0;
        was
    }
}

/// Notification inbox with All and Mentions views of one feed.
pub struct NotificationsPage {
    feed: TrackedFeed,
    tab: Tab,
    /// Notifications that arrived after the page's copy was read; the pill
    /// holds them until the reader asks for them.
    arrivals: Arrivals,
    /// The two-minute poll, kept alive for as long as the page is open.
    poll: Option<Task<()>>,
    /// The row the keyboard has selected, as an index into the tab's visible
    /// slice; cleared when the tab changes or the row leaves the list.
    selected: Option<usize>,
    /// Focus for the inbox's key bindings: the page takes it once, so j/k and
    /// Enter reach the list without the reader clicking first.
    focus: FocusHandle,
    grabbed_focus: bool,
    /// Whether this page has already marked the timeline read. x-web marks it
    /// once, when the page opens; a poll or a reload does not repeat it.
    marked_read: bool,
    /// Whether the `XRS_NOTIF_FOCUS` aid has put the ring on its row.
    aid_focus_done: bool,
    _subscriptions: Vec<Subscription>,
    list: FeedList,
}

impl NotificationsPage {
    /// Opens the notifications feed.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let mut subscriptions = Vec::new();
        let feed = TrackedFeed::open(FeedKind::Notifications, cx, &mut subscriptions);
        let mut page = Self {
            feed,
            tab: Tab::All,
            arrivals: Arrivals::default(),
            poll: None,
            selected: None,
            focus: cx.focus_handle(),
            grabbed_focus: false,
            aid_focus_done: false,
            marked_read: false,
            _subscriptions: subscriptions,
            list: FeedList::new(),
        };
        page.start_poll(cx);
        // `XRS_NOTIF_TAB=mentions` opens the Mentions tab directly: a shot
        // run cannot click, and the empty state is the part to compare.
        // A chord (or `XRS_NOTIF_TAB=mentions`) opens the Mentions tab
        // directly; either way the page still polls the whole inbox.
        if let Some(index) = nav::take_tab(cx) {
            page.tab = Tab::from_index(index);
        } else if crate::dev_aid::value("XRS_NOTIF_TAB").is_some_and(|tab| tab.trim() == "mentions")
        {
            page.tab = Tab::Mentions;
        }
        page
    }

    /// Checks the inbox every two minutes; the count of anything newer than the
    /// page's copy goes behind the pill instead of jumping the list.
    fn start_poll(&mut self, cx: &mut Context<'_, Self>) {
        // The screenshot aid brings the first check forward, so an arrival's
        // pill can be captured within one launch; after it the cadence is
        // x-web's two minutes.
        let first = if crate::dev_aid::value("XRS_NOTIF_ARRIVALS").is_some() {
            Duration::from_secs(3)
        } else {
            REFRESH_INTERVAL
        };
        self.poll = Some(cx.spawn(async move |this, cx| {
            let mut wait = first;
            loop {
                cx.background_executor().timer(wait).await;
                wait = REFRESH_INTERVAL;
                let task = cx.update(service::fetch_notification_head);
                let Ok(fresh) = task.await else {
                    continue;
                };
                if this
                    .update(cx, |page, cx| page.apply_new(fresh, cx))
                    .is_err()
                {
                    return;
                }
            }
        }));
    }

    /// Marks the notification timeline read once per page open, the way x-web
    /// does when its inbox mounts, and then refreshes the unread badge.
    ///
    /// The cursor is the newest entry's `sortIndex`; a page that has not loaded
    /// its first page yet waits for the next render.
    fn mark_read(&mut self, cx: &mut Context<'_, Self>) {
        if self.marked_read {
            return;
        }
        if self.feed.feed.read(cx).notifications().is_empty() {
            return;
        }
        self.marked_read = true;
        if service::use_fixtures(cx) {
            service::badge::mark_fixture_notifications_read(cx);
            return;
        }
        let kind = match self.tab {
            Tab::All => "all",
            Tab::Mentions => "mentions",
        };
        // The cursor is the page's top boundary token, the same opaque value X
        // pages with; the API rejects a bare sort index.
        let cursors = service::fetch_notification_cursors(cx);
        cx.spawn(async move |_, cx| {
            let Ok((top, _)) = cursors.await else {
                return;
            };
            let Some(cursor) = top else {
                return;
            };
            cx.update(|cx| {
                service::write(
                    "NotificationsLastSeen",
                    move |api| {
                        api.mark_notifications_seen(&cursor, kind)?;
                        Ok(String::new())
                    },
                    Rc::new(|cx, outcome| {
                        if let Err(reason) = outcome {
                            log::warn!("marking notifications read failed: {reason}");
                        }
                        // X clears the badge with the cursor; re-read the counts
                        // so the rail's bubble drops without waiting for the poll.
                        service::badge::refresh(cx);
                    }),
                    cx,
                );
            });
        })
        .detach();
    }

    /// Records how many freshly read notifications the page has never shown.
    fn apply_new(&mut self, fresh: Vec<NotificationItem>, cx: &mut Context<'_, Self>) {
        let feed = self.feed.feed.read(cx);
        // Before the first page lands there is no copy to compare against.
        if feed.notifications().is_empty() {
            return;
        }
        let count = new_count(feed.notifications(), &fresh);
        if count > 0 {
            self.arrivals.hold(count);
            cx.notify();
        }
    }

    /// The selected tab's rows, footer included, as the timeline counts them.
    fn item_count(&self, cx: &Context<'_, Self>) -> usize {
        let feed = self.feed.feed.read(cx);
        let visible = visible_indices(feed.notifications(), self.tab);
        visible.len() + usize::from(visible.is_empty() || feeds::is_pending(feed))
    }

    /// A press of the pill: it hides, the list jumps to the top and the feed
    /// reloads so the new rows are the ones on screen.
    fn show_new(&mut self, cx: &mut Context<'_, Self>) {
        if !self.arrivals.press() {
            return;
        }
        let count = self.item_count(cx);
        self.list.reset_to_top(count);
        self.feed.feed.update(cx, Feed::refresh);
        cx.notify();
    }

    /// Moves the selection by one row, scrolling the list to keep it in view
    /// and putting the keyboard focus on the row, so its ring follows j/k.
    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<'_, Self>) {
        let count = self.visible_count(cx);
        let next = step_selection(self.selected, count, by);
        if next == self.selected {
            return;
        }
        self.selected = next;
        if let Some(ix) = next {
            self.list.scroll_to(ix);
            self.focus_row(ix, window, cx);
        }
        cx.notify();
    }

    /// Puts the keyboard focus on the row at `ix`, so the ring paints on the
    /// row j/k just moved to (the handle is the one its render will claim).
    fn focus_row(&self, ix: usize, window: &mut Window, cx: &mut Context<'_, Self>) -> bool {
        let item = {
            let feed = self.feed.feed.read(cx);
            let visible = visible_indices(feed.notifications(), self.tab);
            visible
                .get(ix)
                .and_then(|index| feed.notifications().get(*index))
                .cloned()
        };
        let Some(item) = item else {
            return false;
        };
        let focus = crate::ui::focus::handle(cx, &row_focus_key(&item), row_focus_stop(&item, ix));
        crate::ui::focus_visible::note_keyboard();
        window.focus(&focus, cx);
        true
    }

    /// Opens the selected row's target, the way clicking it would.
    fn open_selected(&mut self, cx: &mut Context<'_, Self>) {
        let feed = self.feed.feed.read(cx);
        let visible = visible_indices(feed.notifications(), self.tab);
        let Some(target) = selection_target(feed.notifications(), &visible, self.selected) else {
            return;
        };
        nav::navigate(cx, target);
    }

    /// How many rows the current tab shows.
    fn visible_count(&self, cx: &App) -> usize {
        visible_indices(self.feed.feed.read(cx).notifications(), self.tab).len()
    }

    /// Applies one of x-web's timeline scroll keys to the inbox's list.
    pub(crate) fn scroll_keys(&mut self, key: ScrollKey, cx: &mut Context<'_, Self>) {
        self.list.scroll_key(key);
        cx.notify();
    }

    fn tabs(&self, pal: Pal, inset: Pixels, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let select: SelectHandler = Rc::new(move |index, _window, cx| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, |page, cx| {
                    page.tab = Tab::from_index(index);
                    // The selection is an index into the tab's own row slice.
                    page.selected = None;
                    cx.notify();
                });
            }
        });
        // x-web's notifications strip grows every tab from its label instead
        // of splitting the column evenly, so "All" is narrower than "Mentions",
        // and it stops 12px short inside a full-width column.
        tabs_growing_labels(
            "notifications-tabs",
            &TABS,
            self.tab.index(),
            TabInsets::standard(inset),
            select,
            pal,
        )
    }

    fn timeline(&mut self, pal: Pal, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let feed = self.feed.feed.clone();
        let visible = visible_indices(feed.read(cx).notifications(), self.tab);
        // A refresh can shorten the tab's slice under the selection. An empty
        // slice means the feed is still loading, not that the row is gone, so
        // the selection waits for the rows to come back.
        if !visible.is_empty() && self.selected.is_some_and(|ix| ix >= visible.len()) {
            self.selected = None;
        }
        let handler = feeds::feed_action_handler(&feed);
        let empty = Self::empty_state(self.tab, pal);
        let viewer = service::viewer(cx).map(|user| Rc::from(user.screen_name));
        let pending = feeds::is_pending(feed.read(cx));
        self.list
            .sync(visible.len() + usize::from(visible.is_empty() || pending));
        self.list.set_load_more(&feed);
        let rows = notification_rows(feed, visible, handler, viewer, pal, self.selected, empty);
        self.list.render(rows, cx)
    }

    /// The tab's empty state, drawn inside the footer row.
    fn empty_state(tab: Tab, pal: Pal) -> EmptyFn {
        let (title, body) = tab.empty();
        Rc::new(move || common::empty_state(pal, title, body))
    }
}

/// x-web's new-posts pill, floating over the top of the inbox: the same
/// accent button the timelines draw, labelled "See new posts" as the served
/// notifications page's pillLabel is (no count, no author faces).
fn new_pill(cx: &mut Context<'_, NotificationsPage>) -> AnyElement {
    let pal = theme::pal(cx);
    let page = cx.entity();
    let on_click: ClickHandler = Rc::new(move |_, cx| {
        page.update(cx, NotificationsPage::show_new);
    });
    div()
        .absolute()
        .top(space::SM())
        .left(space::SM())
        .right(space::SM())
        .flex()
        .justify_center()
        .child(components::new_posts::new_posts_pill(
            "notifications-new",
            "See new posts",
            &[],
            pal,
            None,
            on_click,
        ))
        .into_any_element()
}

impl Render for NotificationsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        // x-web tightens the row's right edge below 500px (at 480 the target
        // media ends 5px from the window, at 600+ it keeps the 16px gutter).
        // The phone layout (behind the shell's XRS_PHONE switch) draws the bar
        // itself, so the page skips its own header there.
        let compact = crate::shell::layout::breakpoint(window.viewport_size().width)
            == crate::shell::layout::Breakpoint::Compact;
        // The phone layout's top bar (the shell's) already carries the avatar,
        // the title and the gear, so the page adds no header of its own there;
        // x-web's 480px page begins with its tab strip.
        let header = if compact {
            div().into_any_element()
        } else {
            // x-web's gear is a link to /settings/notifications; xrs hands the
            // page to the signed-in webview, as it does for the other settings
            // pages it does not draw itself.
            // x-web keeps its gear 8px from the column's right edge (button
            // 655..691 of a column ending 698, and 624..660 of 667) where the
            // bar's own padding is 16; the 8px pull-in lands the glyph on
            // 664..681 and 633..650, one pixel from the live captures.
            let trailing = div()
                .mr(-space::SM())
                .child(common::icon_button_action(
                    "notifications-settings",
                    Icon::Settings,
                    pal,
                    icon_size::SM(),
                    cx,
                    |_, cx| crate::shell::webview::open(NOTIFICATION_SETTINGS_URL, "Settings", cx),
                ))
                .into_any_element();
            header_plain(
                "notifications-header",
                "Notifications",
                None,
                None,
                Some(trailing.into_any_element()),
                None,
                None,
                pal,
            )
        };
        // The tab strip is boxed before the timeline is built: both read the
        // page, and the timeline needs it mutably. Its right inset comes from
        // the shell's layout numbers, so the strip lines up with x-web's.
        let width = window.viewport_size().width;
        let inset = crate::shell::layout::tab_strip_inset(
            width,
            crate::shell::layout::breakpoint(width),
            &Route::Notifications,
        );
        let tabs = self.tabs(pal, inset, cx).into_any_element();
        // x-web marks the inbox read when it opens; the first render with a
        // loaded page sends the cursor once.
        self.mark_read(cx);
        let timeline = self.timeline(pal, cx);
        let body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(tabs)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(timeline)
                    .when(self.arrivals.showing(), |el| el.child(new_pill(cx))),
            );
        // Screenshot aid: `XRS_NOTIF_FOCUS=<visible row>` puts the keyboard
        // ring on that row once, the way a j/k move would, without input.
        if !self.aid_focus_done
            && let Some(value) = crate::dev_aid::value("XRS_NOTIF_FOCUS")
            && let Ok(ix) = value.trim().parse::<usize>()
        {
            self.aid_focus_done = self.focus_row(ix, window, cx);
        }
        // The inbox takes keyboard focus once, so j/k and Enter reach the list
        // without a click. The bindings are scoped to this context, so letters
        // typed into any other page's fields still arrive there.
        if !self.grabbed_focus {
            self.grabbed_focus = true;
            self.focus.focus(window, cx);
        }
        common::page(pal, header.into_any_element(), body.into_any_element())
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &NextPost, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousPost, window, cx| this.step(-1, window, cx)))
            .on_action(cx.listener(|this, _: &OpenSelected, _, cx| this.open_selected(cx)))
            .when_some(
                self.list.scrollbar_overlay(window, cx),
                ParentElement::child,
            )
    }
}

/// The row at each visible index of the tab's slice of the feed, then the
/// shared footer once the slice runs out.
#[expect(
    clippy::too_many_arguments,
    reason = "a row factory needs the feed, its slice, its actions and the frame's layout"
)]
fn notification_rows(
    feed: Entity<Feed>,
    visible: Vec<usize>,
    handler: PostActionHandler,
    viewer: Option<Rc<str>>,
    pal: Pal,
    selected: Option<usize>,
    empty: EmptyFn,
) -> RowFn {
    let retry: ClickHandler = {
        let feed = feed.clone();
        Rc::new(move |_, cx| feed.update(cx, Feed::refresh))
    };
    Rc::new(move |ix, window, cx| {
        // The item is cloned out of the feed first: the mention rows need the
        // app mutably for their focus handles.
        let item = {
            let state = feed.read(cx);
            visible
                .get(ix)
                .and_then(|index| state.notifications().get(*index))
                .cloned()
        };
        let Some(item) = item else {
            let state = feed.read(cx);
            return feeds::footer(state, pal, &retry, &empty);
        };
        row(
            ix,
            &item,
            pal,
            &handler,
            viewer.as_deref(),
            selected == Some(ix),
            window,
            cx,
        )
    })
}

/// The Tab stop a row's keyboard focus sits on: the timeline rows' band
/// (`ROW_BASE + row * ROW_STRIDE + slot`), which starts above every page
/// chrome stop and below the shell's own, so Tab walks the header, then the
/// rows top to bottom.
fn row_stop(ix: usize) -> isize {
    crate::ui::focus::row_index(ix, 0)
}

/// The stable focus key a row claims. An aggregated row is its own link, so
/// its key is the notification's and its stop the row band's first slot. A
/// mention is a full post row: like every timeline row it has a stop of its
/// own (the post row's `ROW_SLOT`, after its six action stops), so j/k and
/// Tab land on the article and Enter opens the post rather than pressing one
/// of its actions.
fn row_focus_key(item: &NotificationItem) -> String {
    if is_conversation(item.kind)
        && let Some(post) = item.post.as_ref()
    {
        return format!("post-{}-row", post.id);
    }
    format!("notification-{}", item.id)
}

/// The stop the row's focus sits on: a mention's is the post row's own
/// `ROW_SLOT` (the same stop Home's rows take), an aggregated row's the first
/// slot of its band.
fn row_focus_stop(item: &NotificationItem, ix: usize) -> isize {
    if is_conversation(item.kind) && item.post.is_some() {
        crate::ui::focus::row_index(ix, components::ROW_SLOT)
    } else {
        row_stop(ix)
    }
}

/// Where j/k moves the selection: one row at a time, clamped at the ends, and
/// the first (forward) or last (backward) row when nothing is selected yet.
fn step_selection(current: Option<usize>, count: usize, step: isize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let last = count - 1;
    Some(match current {
        Some(ix) => ix.saturating_add_signed(step).min(last),
        None if step > 0 => 0,
        None => last,
    })
}

/// The route Enter opens for the selected row: the row's own target, when it
/// has one. Follows and the system rows carry no target, so Enter leaves the
/// page where it is.
fn selection_target(
    items: &[NotificationItem],
    visible: &[usize],
    selected: Option<usize>,
) -> Option<Route> {
    let ix = selected?;
    let item = visible.get(ix).and_then(|index| items.get(*index))?;
    row_target(item)
}

/// How many of `fresh` the page has never shown: the leading run of
/// notifications whose id is not in the page's copy.
fn new_count(shown: &[NotificationItem], fresh: &[NotificationItem]) -> usize {
    if shown.is_empty() {
        return 0;
    }
    fresh
        .iter()
        .take_while(|item| !shown.iter().any(|seen| seen.id == item.id))
        .count()
}

/// What clicking a notification row opens.
///
/// An action on a post (like, repost, quote, reply) opens that post. A follow
/// has no post to open, so x-web opens the follower's profile instead. The
/// system rows (login, security, Premium, new posts) carry no actor and stay
/// inert.
fn row_target(item: &NotificationItem) -> Option<Route> {
    // A multi-post like opens the "Liked" page its Urt endpoint feeds, the way
    // x-web turns that link into `/i/timeline`; a single like opens its post.
    if let Some(view) = item.view.as_ref().filter(|view| !view.url.is_empty()) {
        return Some(Route::NotificationView {
            url: view.url.clone(),
            title: view.title.clone(),
            subtitle: view.subtitle.clone(),
        });
    }
    if let Some(post) = item.post.as_ref().filter(|post| !post.id.is_empty()) {
        return Some(Route::Post(post.id.clone()));
    }
    if item.kind == NotificationKind::Follow {
        return face_target(&item.actor);
    }
    notification_url_route(item.url.as_deref()?)
}

/// The page a notification's own link opens: x-web's `notification_url`
/// mapped onto the pages xrs has, with a Space handed to the web window.
/// Anything it has none of is inert, so the row does not become clickable for
/// nothing.
fn notification_url_route(url: &str) -> Option<Route> {
    let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = after_scheme.split_once('/').map_or("", |(_, path)| path);
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    match segments.as_slice() {
        ["i", "lists", id] => Some(Route::List((*id).to_owned())),
        ["i", "lists", id, "members"] => Some(Route::ListMembers((*id).to_owned())),
        ["i", "communities", id] => Some(Route::Community((*id).to_owned())),
        // A Space has no page here: its room opens in the web window.
        ["i", "spaces", id] if !id.is_empty() => {
            Some(Route::WebPage(format!("https://x.com/i/spaces/{id}")))
        }
        ["i", "spaces"] => Some(Route::WebPage(String::from("https://x.com/i/spaces"))),
        ["settings"] | ["settings", ..] => Some(Route::Settings),
        ["i", "premium_sign_up"] | ["premium_sign_up"] => Some(Route::Premium),
        [_handle, "status", id] => Some(Route::Post((*id).to_owned())),
        [handle] if !RESERVED_PATHS.contains(handle) => Some(Route::Profile((*handle).to_owned())),
        // Anything else has no page in xrs, so the row stays inert.
        _ => None,
    }
}

/// Paths that are pages of their own rather than account handles, so a bare
/// notification link to one never becomes a profile route.
const RESERVED_PATHS: [&str; 10] = [
    "home",
    "explore",
    "notifications",
    "messages",
    "bookmarks",
    "search",
    "i",
    "compose",
    "premium",
    "settings",
];

/// What clicking one actor's face opens: that actor's profile, when the
/// notification knows their handle.
fn face_target(user: &User) -> Option<Route> {
    let handle = user.screen_name.trim();
    (!handle.is_empty()).then(|| Route::Profile(handle.to_owned()))
}

/// One notification row: mentions are posts, everything else is aggregated.
#[expect(
    clippy::too_many_arguments,
    reason = "one row needs its item, index, the page's actions, the layout and the context"
)]
fn row(
    ix: usize,
    item: &NotificationItem,
    pal: Pal,
    handler: &PostActionHandler,
    viewer: Option<&str>,
    selected: bool,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    if is_conversation(item.kind)
        && let Some(post) = display_post(item, viewer)
    {
        let shown = service::store::render(&post, cx);
        // A mention is a whole post row, which paints its own fill, so the
        // selection shows as the accent bar along its edge.
        return highlighted(
            post_row_at(&shown, pal, Rc::clone(handler), ix, false, window, cx),
            selected,
            pal,
        );
    }
    aggregated_row(ix, item, pal, selected, window, cx)
}

/// Marks the keyboard-selected row with x-web's accent bar along the leading
/// edge, drawn over whatever fill the row already has.
fn highlighted(row: AnyElement, selected: bool, pal: Pal) -> AnyElement {
    if !selected {
        return row;
    }
    div()
        .flex()
        .flex_col()
        .w_full()
        .relative()
        .child(row)
        // The bar is painted last: the row's own fill would cover it otherwise.
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .w(space::XXS())
                .bg(pal.accent),
        )
        .into_any_element()
}

/// The X aggregated row: kind glyph, actor faces, the sentence with its
/// timestamp, the target post's text and thumbnail, opening the post on click.
#[expect(
    clippy::too_many_lines,
    reason = "one row builder draws the whole cell, its washes and its keyboard stop"
)]
fn aggregated_row(
    ix: usize,
    item: &NotificationItem,
    pal: Pal,
    selected: bool,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let claim = Claim::new();
    let target = item.post.as_ref();
    // The row is one Tab stop in the timeline rows' band; Enter or Space on
    // it opens the row's own target, and the key always stops here so the
    // page's Enter never opens a different (merely selected) row.
    let row_focus = crate::ui::focus::handle(cx, &row_focus_key(item), row_stop(ix));
    let key_target = row_target(item);
    let mut row = div()
        .id(("notification", ix))
        .w_full()
        .flex()
        .items_start()
        // x-web keeps the same 16px gutter on both sides at every width (the
        // 480px row's 64px target sits 17px from the window edge).
        .px(space::LG())
        .py(space::MD())
        .border_b_1()
        .border_color(pal.divider)
        .child(kind_glyph(item.kind, pal))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(space::SM())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .when(item.kind.shows_actors(), |el| {
                            el.child(facepile(item, pal, claim.clone()))
                        })
                        .child(message_line(item, pal, item.kind.shows_actors()))
                        .when_some(target.filter(|post| !post.text.is_empty()), |el, post| {
                            el.child(target_text(post, pal))
                        }),
                )
                .when_some(target.and_then(thumbnail_url), |el, url| {
                    el.child(thumbnail(url, pal))
                }),
        );
    // Rows X still marks unread carry its brand wash (--x-brand-subtle): the
    // accent mixed into the page at 10% in light themes and 14% in dark ones.
    // The keyboard selection takes the row over with the hover wash.
    if selected {
        row = row.bg(pal.hover);
    } else if !item.read {
        let alpha = if components::is_dark(pal) {
            alpha::BRAND_SUBTLE_DARK
        } else {
            alpha::BRAND_SUBTLE_LIGHT
        };
        row = row.bg(tokens::with_alpha(pal.accent, alpha));
    }
    // `XRS_ROW_STATE=hover|pressed` pins the row wash for a capture, like the
    // post and People rows; the row must still be one that navigates.
    let forced_wash = match crate::dev_aid::value("XRS_ROW_STATE")
        .as_deref()
        .map(str::trim)
    {
        Some("hover") => Some(pal.row_hover),
        Some("pressed") => Some(pal.row_pressed),
        _ => None,
    };
    if let Some(target) = key_target.clone() {
        // Only rows with somewhere to go read as clickable: x-web's system and
        // follow rows neither highlight nor navigate. The hover wash is x-web's
        // 3% one (a headless mouse move over a row reads
        // rgba(255, 255, 255, 0.03) in Lights out), which is Pal::row_hover,
        // not the 10% wash tabs and buttons use.
        row = row
            .cursor_pointer()
            .hover(move |style| style.bg(pal.row_hover))
            .on_click(move |_, _, app| {
                // A face (or any inner target) claims the click first.
                if !claim.take() {
                    nav::navigate(app, target.clone());
                }
            });
        if let Some(wash) = forced_wash {
            row = row.bg(wash);
        }
    }
    let row = highlighted(row.into_any_element(), selected, pal);
    components::track_focus_ring(
        div().relative().w_full().child(row),
        Some(&row_focus),
        window,
        pal,
    )
    .on_key_down(move |event, _, app| {
        if components::activates(&event.keystroke.key) {
            if let Some(target) = key_target.clone() {
                nav::navigate(app, target);
            }
            app.stop_propagation();
        }
    })
    .into_any_element()
}

/// The kind glyph in its 40px column, X's colour per kind. x-web right-aligns
/// the glyph in the column, so it sits against the actor row rather than in the
/// column's centre.
fn kind_glyph(kind: NotificationKind, pal: Pal) -> AnyElement {
    let (icon, color) = kind_appearance(kind, pal);
    div()
        .w(size::NOTIF_ICON())
        .h(avatar_size::SM())
        .flex_shrink_0()
        .mr(space::SM())
        .flex()
        .items_center()
        .justify_end()
        .child(icon_el(icon, color, icon_size::NOTIFICATION()))
        .into_any_element()
}

/// Icon and tint for a notification kind.
fn kind_appearance(kind: NotificationKind, pal: Pal) -> (Icon, Rgba) {
    match kind {
        NotificationKind::Like => (Icon::LikeFilled, pal.like),
        NotificationKind::Repost | NotificationKind::Quote => (Icon::Repost, pal.repost),
        NotificationKind::Follow => (Icon::Follow, pal.accent),
        NotificationKind::Reply | NotificationKind::Mention => (Icon::Reply, pal.accent),
        NotificationKind::Other => (Icon::Sparkle, pal.accent),
        // x-web's system rows share the accent tint: a person for the new
        // sign-in, a lock for a security notice, the Premium mark and the bell.
        NotificationKind::Login => (Icon::Person, pal.accent),
        NotificationKind::Security => (Icon::Lock, pal.accent),
        NotificationKind::Premium => (Icon::Premium, pal.accent),
        NotificationKind::NewPosts => (Icon::Notifications, pal.accent),
        // A Space is audio, a milestone is a star and a List you were added to
        // is the Lists glyph; the accent tint is the one x-web gives every row
        // that is not a like or a repost.
        NotificationKind::Spaces => (Icon::Mic, pal.accent),
        NotificationKind::Milestone => (Icon::Star, pal.accent),
        NotificationKind::ListAdded => (Icon::Lists, pal.accent),
    }
}

/// The first actor plus the others, as up to eight 32px avatars.
fn facepile(item: &NotificationItem, pal: Pal, claim: Claim) -> AnyElement {
    let faces: Vec<&User> = std::iter::once(&item.actor)
        .chain(item.others.iter())
        .filter(|user| !user.screen_name.is_empty())
        .take(MAX_FACES)
        .collect();
    div()
        .flex()
        .items_center()
        .gap(space::SM())
        .children(
            faces
                .into_iter()
                .enumerate()
                .map(|(face_ix, user)| face(face_ix, user, pal, claim.clone())),
        )
        .into_any_element()
}

/// One face; clicking it opens the actor's profile without opening the post.
fn face(face_ix: usize, user: &User, pal: Pal, claim: Claim) -> AnyElement {
    let target = face_target(user);
    div()
        .id(("notif-face", face_ix))
        .rounded_full()
        .when(target.is_some(), Styled::cursor_pointer)
        .on_click(move |_, _, app| {
            // The face owns the click: the row must not also open its post.
            if let Some(target) = target.clone() {
                claim.set();
                nav::navigate(app, target);
            }
        })
        .child(components::avatar::avatar(user, avatar_size::SM(), pal))
        .into_any_element()
}

/// "Ada and 2 others liked your post · Nov 28", with the leading name in bold
/// and the timestamp in secondary.
fn message_line(item: &NotificationItem, pal: Pal, after_faces: bool) -> AnyElement {
    let message = notification_text(item);
    let mut line = div().with_text(type_scale::BODY()).text_color(pal.fg);
    if after_faces {
        // 12px under the avatar row; a system row has no avatar row to clear.
        line = line.mt(space::MD());
    }
    if message.bold.is_empty() && message.muted.is_empty() {
        return line.child(message.text).into_any_element();
    }
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    if !message.bold.is_empty() {
        highlights.push((
            message.bold,
            HighlightStyle {
                font_weight: Some(weight::BOLD),
                ..HighlightStyle::from(pal.fg)
            },
        ));
    }
    if !message.muted.is_empty() {
        highlights.push((message.muted, HighlightStyle::from(pal.fg_secondary)));
    }
    line = line.child(StyledText::new(message.text).with_highlights(highlights));
    line.into_any_element()
}

/// The target post's text in secondary, clamped to three lines.
///
/// A text ellipsis is required for the clamp to apply at all. It also makes
/// GPUI truncate at the start of the last allowed line, so a post whose text
/// keeps x-web's blank line between paragraphs renders two filled lines plus
/// the ellipsis rather than three lines (the row is then one line shorter than
/// x-web's); posts that fit the clamp render every line.
fn target_text(post: &Post, pal: Pal) -> AnyElement {
    // x-web runs the preview straight on from the sentence's line box: the
    // live row's two text lines sit 20px apart, with no gap between them.
    div()
        .with_text(type_scale::BODY())
        .text_color(pal.fg_secondary)
        .line_clamp(TARGET_LINES)
        .text_ellipsis()
        .child(post.text.clone())
        .into_any_element()
}

/// The post's 64px preview thumbnail, rounded like x-web's notification cell.
fn thumbnail(url: String, pal: Pal) -> AnyElement {
    div()
        .w(size::NOTIF_THUMB())
        .h(size::NOTIF_THUMB())
        .flex_shrink_0()
        .rounded(radius::MEDIA())
        .overflow_hidden()
        .bg(pal.bg_tertiary)
        .child(img(url).size_full().object_fit(ObjectFit::Cover))
        .into_any_element()
}

/// The image a notification row previews: the first photo or video still of
/// the target post, at X's small size.
fn thumbnail_url(post: &Post) -> Option<String> {
    let media = post.media.first()?;
    let url = media
        .preview_url
        .as_deref()
        .filter(|url| !url.is_empty())
        .unwrap_or(media.url.as_str());
    if url.is_empty() {
        return None;
    }
    // The media URL comes from a payload; a host outside X's never reaches the
    // image loader.
    crate::data::models::image_url_allowed(url)?;
    Some(preview_size(url))
}

/// Rewrite a pbs.twimg.com URL to X's 120px thumbnail variant, which is what
/// the notification cell loads.
fn preview_size(url: &str) -> String {
    if !url.contains("pbs.twimg.com") {
        return url.to_owned();
    }
    let base = url.split('?').next().unwrap_or(url);
    format!("{base}?format=jpg&name=120x120")
}

/// A notification sentence and the byte ranges X renders bold and muted.
#[derive(Debug, PartialEq, Eq)]
struct NotificationText {
    text: String,
    bold: Range<usize>,
    muted: Range<usize>,
}

/// X's own sentence when it sent one (bolding the leading actor name and
/// muting the trailing timestamp), else a sentence built from the kind and
/// actor count.
fn notification_text(item: &NotificationItem) -> NotificationText {
    let name = actor_name(&item.actor);
    let base = item
        .message
        .as_deref()
        .map(str::trim)
        .filter(|message| !message.is_empty())
        .map_or_else(|| format!("{name}{}", predicate(item)), str::to_owned);
    let bold = if base.starts_with(name.as_str()) {
        0..name.len()
    } else {
        0..0
    };
    let stamp = format::relative_now(&item.created_at);
    if stamp.trim().is_empty() {
        return NotificationText {
            text: base,
            bold,
            muted: 0..0,
        };
    }
    let mut text = base;
    let start = text.len() + SEPARATOR.len();
    text.push_str(SEPARATOR);
    text.push_str(&stamp);
    let muted = start..text.len();
    NotificationText { text, bold, muted }
}

/// " and 2 others liked your post", built from the kind and the actor count.
fn predicate(item: &NotificationItem) -> String {
    let others = others_phrase(item.others.len());
    let action = action_phrase(item.kind);
    if others.is_empty() {
        format!(" {action}")
    } else {
        format!("{others} {action}")
    }
}

/// " and 1 other" / " and 2 others", or empty when the first actor is alone.
fn others_phrase(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => String::from(" and 1 other"),
        count => format!(" and {count} others"),
    }
}

/// What the actors did, in X's wording.
fn action_phrase(kind: NotificationKind) -> &'static str {
    match kind {
        NotificationKind::Like => "liked your post",
        NotificationKind::Repost => "reposted your post",
        NotificationKind::Follow => "followed you",
        NotificationKind::Reply => "replied to your post",
        NotificationKind::Mention => "mentioned you",
        NotificationKind::Quote => "quoted your post",
        NotificationKind::Other => "interacted with your post",
        NotificationKind::Login => "signed in from a new device",
        NotificationKind::Security => "sent you a security alert",
        NotificationKind::Premium => "shared an X Premium update",
        NotificationKind::NewPosts => "has new posts",
        NotificationKind::Spaces => "started a Space",
        NotificationKind::Milestone => "hit a milestone",
        NotificationKind::ListAdded => "added you to a list",
    }
}

/// The first actor's display name, falling back to the handle.
fn actor_name(user: &User) -> String {
    let name = user.name.trim();
    if !name.is_empty() {
        return name.to_owned();
    }
    let handle = user.screen_name.trim();
    if handle.is_empty() {
        String::from("Someone")
    } else {
        format!("@{handle}")
    }
}

/// The post row shown for a mention or reply: the context line the inbox row
/// already states is dropped, and reply rows point at the signed-in account
/// rather than at X's raw parent status id.
fn display_post(item: &NotificationItem, viewer: Option<&str>) -> Option<Post> {
    let mut post = item.post.clone()?;
    post.social_context = None;
    // The row is about the actor mentioning the viewer, not about whoever
    // reposted the post into the inbox.
    post.reposted_by = None;
    if item.kind == NotificationKind::Reply {
        post.replying_to = match viewer {
            Some(handle) => Some(handle.to_owned()),
            None => post.replying_to.filter(|parent| !is_status_id(parent)),
        };
    }
    Some(post)
}

/// Whether a value is a status id rather than a screen name.
fn is_status_id(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}

/// Whether a notification renders as a full post row (the Mentions tab).
fn is_conversation(kind: NotificationKind) -> bool {
    matches!(kind, NotificationKind::Mention | NotificationKind::Reply)
}

/// The indexes of the notifications the tab shows, in feed order.
fn visible_indices(items: &[NotificationItem], tab: Tab) -> Vec<usize> {
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| tab.keeps(item))
        .map(|(index, _)| index)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        NotificationText, Tab, display_post, face_target, is_status_id, kind_appearance, new_count,
        notification_text, preview_size, row_focus_key, row_focus_stop, row_stop, row_target,
        selection_target, step_selection, thumbnail_url, visible_indices,
    };
    use crate::data::{Media, NotificationItem, NotificationKind, Post, User};
    use crate::ui::icons::Icon;
    use crate::ui::nav::Route;

    fn user(name: &str, handle: &str, verified: bool) -> User {
        User {
            name: name.to_owned(),
            screen_name: handle.to_owned(),
            verified,
            ..User::default()
        }
    }

    fn like(actor: User, others: usize, message: Option<&str>) -> NotificationItem {
        NotificationItem {
            id: String::from("n1"),
            kind: NotificationKind::Like,
            actor,
            others: (0..others)
                .map(|ix| user(&format!("Other {ix}"), &format!("other{ix}"), false))
                .collect(),
            message: message.map(str::to_owned),
            post: Some(Post {
                id: String::from("p1"),
                text: String::from("a target post"),
                ..Post::default()
            }),
            ..NotificationItem::default()
        }
    }

    fn text(text: &str, bold: std::ops::Range<usize>) -> NotificationText {
        NotificationText {
            text: text.to_owned(),
            bold,
            muted: 0..0,
        }
    }

    #[test]
    fn messages_count_the_others_and_bold_the_actor() {
        let item = like(user("Ada", "ada", true), 2, None);
        assert_eq!(
            notification_text(&item),
            text("Ada and 2 others liked your post", 0..3)
        );

        let single = like(user("Ada", "ada", true), 1, None);
        assert_eq!(
            notification_text(&single),
            text("Ada and 1 other liked your post", 0..3)
        );

        let alone = like(user("Ada", "ada", true), 0, None);
        assert_eq!(notification_text(&alone), text("Ada liked your post", 0..3));
    }

    #[test]
    fn messages_prefer_x_sentence_and_bold_the_actor_when_it_leads() {
        let item = like(
            user("Ada", "ada", true),
            1,
            Some("Ada and 1 other liked your post"),
        );
        assert_eq!(
            notification_text(&item),
            text("Ada and 1 other liked your post", 0..3)
        );

        let unnamed = like(
            user("Ada", "ada", true),
            1,
            Some("Somebody liked your post"),
        );
        assert_eq!(
            notification_text(&unnamed),
            text("Somebody liked your post", 0..0)
        );
    }

    #[test]
    fn messages_fall_back_to_the_handle_when_the_name_is_empty() {
        let item = like(user("", "ada", false), 0, None);
        assert_eq!(notification_text(&item), text("@ada liked your post", 0..4));
    }

    #[test]
    fn messages_append_the_relative_timestamp_after_a_separator() {
        let mut item = like(user("Ada", "ada", true), 0, None);
        item.created_at = String::from("Sun Nov 29 10:00:00 +0000 2026");
        let message = notification_text(&item);
        assert!(message.text.starts_with("Ada liked your post · "));
        assert_eq!(message.bold, 0..3);
        assert_eq!(
            &message.text[message.muted.clone()],
            message
                .text
                .strip_prefix("Ada liked your post · ")
                .unwrap_or("")
        );
        assert!(!message.muted.is_empty());
    }

    #[test]
    fn tabs_filter_by_conversation_kinds() {
        let plain = like(user("Bob", "bob", false), 0, None);
        let mention = NotificationItem {
            kind: NotificationKind::Mention,
            ..plain.clone()
        };
        let reply = NotificationItem {
            kind: NotificationKind::Reply,
            ..plain.clone()
        };

        assert!(Tab::All.keeps(&plain));
        assert!(!Tab::Mentions.keeps(&plain));
        assert!(Tab::Mentions.keeps(&mention));
        assert!(Tab::Mentions.keeps(&reply));

        let items = [plain, mention, reply];
        assert_eq!(visible_indices(&items, Tab::Mentions), vec![1, 2]);
        assert_eq!(visible_indices(&items, Tab::All), vec![0, 1, 2]);
    }

    #[test]
    fn reply_rows_point_at_the_viewer_and_drop_the_context_line() {
        let mut item = like(user("Ada", "ada", true), 0, None);
        item.kind = NotificationKind::Reply;
        if let Some(post) = item.post.as_mut() {
            post.replying_to = Some(String::from("1234567890"));
            post.social_context = Some(String::from("@ada replied to you"));
        }

        let post = display_post(&item, Some("you")).expect("a post row");
        assert!(post.social_context.is_none());
        assert_eq!(post.replying_to.as_deref(), Some("you"));

        let post = display_post(&item, None).expect("a post row");
        assert!(post.replying_to.is_none());
    }

    #[test]
    fn status_ids_are_digits_only() {
        assert!(is_status_id("1234567890"));
        assert!(!is_status_id("ada"));
        assert!(!is_status_id(""));
        assert!(!is_status_id("123abc"));
    }

    #[test]
    fn thumbnails_use_the_first_media_preview_at_xs_size() {
        let mut post = Post::default();
        assert_eq!(thumbnail_url(&post), None);

        post.media.push(Media {
            url: String::from("https://pbs.twimg.com/media/ABC?format=png&name=large"),
            ..Media::default()
        });
        assert_eq!(
            thumbnail_url(&post).as_deref(),
            Some("https://pbs.twimg.com/media/ABC?format=jpg&name=120x120")
        );

        post.media[0].preview_url =
            Some(String::from("https://pbs.twimg.com/media/XYZ?name=small"));
        assert_eq!(
            thumbnail_url(&post).as_deref(),
            Some("https://pbs.twimg.com/media/XYZ?format=jpg&name=120x120")
        );

        post.media[0].preview_url = Some(String::from("https://example.com/thumb.jpg"));
        assert_eq!(
            thumbnail_url(&post),
            None,
            "a preview off X's hosts is dropped"
        );
    }

    #[test]
    fn preview_size_leaves_non_twimg_urls_alone() {
        assert_eq!(
            preview_size("https://example.com/a.png"),
            "https://example.com/a.png"
        );
        assert_eq!(
            preview_size("https://pbs.twimg.com/media/A"),
            "https://pbs.twimg.com/media/A?format=jpg&name=120x120"
        );
    }

    #[test]
    fn the_keyboard_moves_through_the_rows_and_stops_at_the_ends() {
        assert_eq!(step_selection(None, 3, 1), Some(0), "j starts at the top");
        assert_eq!(
            step_selection(None, 3, -1),
            Some(2),
            "k starts at the bottom"
        );
        assert_eq!(step_selection(Some(0), 3, -1), Some(0), "the top clamps");
        assert_eq!(step_selection(Some(2), 3, 1), Some(2), "the bottom clamps");
        assert_eq!(step_selection(Some(1), 3, 1), Some(2));
        assert_eq!(step_selection(Some(1), 3, -1), Some(0));
        // An empty tab has nothing to select.
        assert_eq!(step_selection(None, 0, 1), None);
        assert_eq!(step_selection(Some(0), 0, 1), None);
    }

    #[test]
    fn the_rows_take_tab_stops_in_order_and_above_the_page_chrome() {
        use crate::ui::focus::{ROW_BASE, ROW_STRIDE};
        // The first row opens the timeline rows' band, and every row sits one
        // stride under the one before, so Tab and j/k walk downwards.
        assert_eq!(row_stop(0), ROW_BASE);
        assert_eq!(row_stop(1), ROW_BASE + ROW_STRIDE);
        assert_eq!(row_stop(3) - row_stop(0), 3 * ROW_STRIDE);
        assert!(row_stop(0) < row_stop(1) && row_stop(1) < row_stop(2));
        // The band starts above every page stop: the list header ends at 601
        // and profile's at 515, so a row can never share their index.
        assert!(row_stop(0) > 601);

        // An aggregated row claims its own stop; a mention is a full post row
        // and takes the post row's own stop, the same one Home's rows use.
        let liked = like(user("Ada", "ada", false), 0, None);
        assert_eq!(row_focus_key(&liked), format!("notification-{}", liked.id));
        assert_eq!(row_focus_stop(&liked, 1), row_stop(1));
        let mut mention = liked.clone();
        mention.kind = NotificationKind::Reply;
        assert_eq!(row_focus_key(&mention), "post-p1-row");
    }

    #[test]
    fn a_mention_walks_its_row_then_its_actions_like_home() {
        use crate::ui::components::ROW_SLOT;
        use crate::ui::focus::{ROW_BASE, ROW_STRIDE, row_index};
        // Home's post rows claim ROW_SLOT (0) for the row itself, then slots
        // 1..6 for reply, repost, like, views, bookmark and share; a mention
        // row is the same post row, so its walk is the row then the actions.
        let mut mention = like(user("Ada", "ada", false), 0, None);
        mention.kind = NotificationKind::Reply;
        let row = row_focus_stop(&mention, 2);
        assert_eq!(row, row_index(2, ROW_SLOT));
        assert_eq!(ROW_SLOT, 0);
        assert!(row < row_index(2, 1), "the actions follow the row");
        assert!(
            row_index(2, 1) < row_index(2, 6),
            "the actions run in order"
        );
        assert!(
            row_index(2, 6) < row_index(3, 0),
            "and precede the next row"
        );
        assert_eq!(row_focus_key(&mention), format!("post-{}-row", "p1"));
        // Enter on the focused row opens the post, the same route the page's
        // Enter and a click take.
        assert_eq!(row_target(&mention), Some(Route::Post(String::from("p1"))));
        // The band still starts above the page chrome.
        assert!(row_index(2, 0) >= ROW_BASE + 2 * ROW_STRIDE);
    }

    #[test]
    fn a_row_opens_its_post_or_the_follower_it_names() {
        let liked = like(user("Ada", "ada", false), 0, None);
        assert_eq!(row_target(&liked), Some(Route::Post(String::from("p1"))));

        // A follow has no post: its row opens the follower's profile.
        let mut follow = liked.clone();
        follow.kind = NotificationKind::Follow;
        follow.post = None;
        assert_eq!(
            row_target(&follow),
            Some(Route::Profile(String::from("ada")))
        );

        // A follower with no handle has nowhere to go.
        let mut anon = follow.clone();
        anon.actor = User::default();
        assert_eq!(row_target(&anon), None);

        // The system rows carry no actor and stay inert.
        for kind in [
            NotificationKind::Login,
            NotificationKind::Security,
            NotificationKind::Premium,
            NotificationKind::NewPosts,
        ] {
            let mut row = liked.clone();
            row.kind = kind;
            row.post = None;
            assert_eq!(row_target(&row), None, "{kind:?} is inert");
        }

        // A post without an id is not a destination.
        let mut empty = liked.clone();
        empty.post = Some(Post::default());
        assert_eq!(row_target(&empty), None);
    }

    #[test]
    fn a_face_opens_its_actor_profile_when_the_handle_is_known() {
        assert_eq!(
            face_target(&user("Ada", "ada", false)),
            Some(Route::Profile(String::from("ada")))
        );
        assert_eq!(face_target(&user("Ada", "", false)), None);
        assert_eq!(face_target(&user("Ada", "   ", false)), None);
    }

    #[test]
    fn enter_opens_only_the_rows_that_carry_a_target() {
        let mut follow = like(user("Bo", "bo", false), 0, None);
        follow.kind = NotificationKind::Follow;
        follow.post = None;
        let mut system = like(user("", "", false), 0, None);
        system.kind = NotificationKind::Login;
        system.post = None;
        let items = vec![system, like(user("Ada", "ada", false), 0, None), follow];
        let visible = [0, 1, 2];
        // The system row has nowhere to go; the follow opens its actor.
        assert_eq!(selection_target(&items, &visible, Some(0)), None);
        assert_eq!(
            selection_target(&items, &visible, Some(1)),
            Some(Route::Post(String::from("p1")))
        );
        assert_eq!(
            selection_target(&items, &visible, Some(2)),
            Some(Route::Profile(String::from("bo")))
        );
        // No selection, or one past the end, opens nothing.
        assert_eq!(selection_target(&items, &visible, None), None);
        assert_eq!(selection_target(&items, &visible, Some(9)), None);
        // The index is the visible row, not the feed row (Mentions filters).
        assert_eq!(
            selection_target(&items, &[1], Some(0)),
            Some(Route::Post(String::from("p1")))
        );
    }

    #[test]
    fn a_press_hides_the_pill_and_asks_for_a_reload_only_while_it_holds_rows() {
        use super::Arrivals;
        let mut arrivals = Arrivals::default();
        assert!(!arrivals.showing());
        // Nothing held: a press is a no-op, so the page does not reload a
        // list the reader is already looking at.
        assert!(!arrivals.press());
        arrivals.hold(2);
        assert!(arrivals.showing());
        // A showing pill clears on the press, which is the page's signal to
        // jump to the top and reload; the second press does nothing.
        assert!(arrivals.press());
        assert!(!arrivals.showing());
        assert!(!arrivals.press());
        // A later read that finds nothing new keeps the pill away.
        arrivals.hold(0);
        assert!(!arrivals.showing());
    }

    #[test]
    fn the_pill_counts_only_the_ids_the_page_never_showed() {
        // Rows the page has already shown, newest first.
        let mut seen = vec![
            like(user("Ada", "ada", false), 0, None),
            like(user("Bo", "bo", false), 0, None),
        ];
        seen[0].id = String::from("seen1");
        seen[1].id = String::from("seen2");
        // Two arrivals above the page's top, then rows it already has.
        let mut fresh = vec![
            like(user("Cy", "cy", false), 0, None),
            like(user("Dee", "dee", false), 0, None),
        ];
        fresh[0].id = String::from("new2");
        fresh[1].id = String::from("new1");
        fresh.extend(seen.iter().cloned());
        assert_eq!(new_count(&seen, &fresh), 2);
        // Nothing new: the newest row is one the page already shows.
        assert_eq!(new_count(&seen, &seen), 0);
        // An empty page has no baseline, so nothing is counted.
        assert_eq!(new_count(&[], &fresh), 0);
    }

    #[test]
    fn every_kind_routes_to_what_x_web_opens() {
        let item = |kind, post: Option<&str>, handle: &str, url: Option<&str>| NotificationItem {
            kind,
            actor: user("Ada", handle, false),
            post: post.map(|id| Post {
                id: id.to_owned(),
                ..Post::default()
            }),
            url: url.map(str::to_owned),
            ..NotificationItem::default()
        };
        // A target post wins for every action on a post.
        for kind in [
            NotificationKind::Like,
            NotificationKind::Repost,
            NotificationKind::Reply,
            NotificationKind::Mention,
            NotificationKind::Quote,
            NotificationKind::Milestone,
        ] {
            assert_eq!(
                row_target(&item(kind, Some("p1"), "ada", None)),
                Some(Route::Post(String::from("p1"))),
                "{kind:?} opens its post"
            );
        }
        // A follow opens the account, the way x-web's follow rows do.
        assert_eq!(
            row_target(&item(NotificationKind::Follow, None, "ada", None)),
            Some(Route::Profile(String::from("ada")))
        );
        // Everything else opens the notification's own link when xrs has the
        // page for it.
        for (kind, url, route) in [
            (
                NotificationKind::ListAdded,
                "https://twitter.com/i/lists/42",
                Some(Route::List(String::from("42"))),
            ),
            (
                NotificationKind::ListAdded,
                "https://x.com/i/lists/42/members",
                Some(Route::ListMembers(String::from("42"))),
            ),
            (
                NotificationKind::Security,
                "https://x.com/settings/security",
                Some(Route::Settings),
            ),
            (
                NotificationKind::Premium,
                "https://x.com/i/premium_sign_up",
                Some(Route::Premium),
            ),
            (
                NotificationKind::Milestone,
                "https://x.com/ada",
                Some(Route::Profile(String::from("ada"))),
            ),
            // A Space has no page here, so the row opens its room in the
            // signed-in web window.
            (
                NotificationKind::Spaces,
                "https://x.com/i/spaces/7",
                Some(Route::WebPage(String::from("https://x.com/i/spaces/7"))),
            ),
            // A page that is not an account and has no route is inert too.
            (
                NotificationKind::Milestone,
                "https://x.com/search?q=x",
                None,
            ),
            (NotificationKind::Milestone, "not a url", None),
        ] {
            assert_eq!(
                row_target(&item(kind, None, "ada", Some(url))),
                route,
                "{kind:?} on {url}"
            );
        }
        // Nothing to open at all stays inert.
        assert_eq!(
            row_target(&item(NotificationKind::Login, None, "", None)),
            None
        );
    }

    #[test]
    fn every_kind_draws_its_own_glyph_and_tint() {
        use crate::ui::theme::ThemeKind;
        let pal = ThemeKind::Light.pal();
        // x-web's own tints, measured off a live inbox: the like heart is
        // #F91880 and every other row's accent is #1D9BF0, while the repost
        // arrows keep the repost green.
        assert_eq!(
            kind_appearance(NotificationKind::Like, pal),
            (Icon::LikeFilled, pal.like)
        );
        assert_eq!(
            kind_appearance(NotificationKind::Repost, pal),
            (Icon::Repost, pal.repost)
        );
        assert_eq!(
            kind_appearance(NotificationKind::Follow, pal),
            (Icon::Follow, pal.accent)
        );
        // No kind falls back to the generic sparkle any more: each has a
        // glyph of its own, and the seven that X tints with the accent share
        // that tint.
        for kind in [
            NotificationKind::Like,
            NotificationKind::Repost,
            NotificationKind::Reply,
            NotificationKind::Follow,
            NotificationKind::Mention,
            NotificationKind::Quote,
            NotificationKind::Login,
            NotificationKind::Security,
            NotificationKind::Premium,
            NotificationKind::NewPosts,
            NotificationKind::Spaces,
            NotificationKind::Milestone,
            NotificationKind::ListAdded,
        ] {
            assert_ne!(kind_appearance(kind, pal).0, Icon::Sparkle, "{kind:?}");
        }
        // The three kinds added for the inbox's newer rows have distinct
        // glyphs, not one shared placeholder.
        let glyphs = [
            kind_appearance(NotificationKind::Spaces, pal).0,
            kind_appearance(NotificationKind::Milestone, pal).0,
            kind_appearance(NotificationKind::ListAdded, pal).0,
        ];
        assert_eq!(
            glyphs,
            [Icon::Mic, Icon::Star, Icon::Lists],
            "a Space, a milestone and a List row each draw their own glyph"
        );
    }

    #[test]
    fn mention_rows_are_full_post_rows() {
        // The Mentions tab renders the post itself: the author, the body and
        // the actions row come from the target post, while the inbox's own
        // social-context line and any repost attribution are dropped.
        let mut item = like(user("Ada", "ada", false), 0, None);
        item.kind = NotificationKind::Mention;
        if let Some(post) = item.post.as_mut() {
            post.text = String::from("hello @you");
            post.author = user("Ada", "ada", false);
            post.social_context = Some(String::from("@ada mentioned you"));
            post.reposted_by = Some(user("Someone", "someone", false));
        }
        let post = display_post(&item, Some("you")).expect("a post row");
        assert_eq!(post.text, "hello @you");
        assert_eq!(post.author.screen_name, "ada");
        assert!(post.social_context.is_none());
        assert!(post.reposted_by.is_none());
    }

    #[test]
    fn a_multi_post_like_opens_its_liked_page() {
        use crate::data::NotificationView;
        let mut item = like(
            user("Ada", "ada", false),
            0,
            Some("Ada liked 2 of your posts"),
        );
        item.view = Some(NotificationView {
            url: String::from("/2/notifications/view/F55.json"),
            title: String::from("Liked"),
            subtitle: Some(String::from("by Ada")),
        });
        assert_eq!(
            row_target(&item),
            Some(Route::NotificationView {
                url: String::from("/2/notifications/view/F55.json"),
                title: String::from("Liked"),
                subtitle: Some(String::from("by Ada")),
            })
        );
    }

    #[test]
    fn the_gear_opens_x_coms_notification_settings_in_the_webview() {
        // x-web links the gear to /settings/notifications; an x.com URL is
        // handed to the signed-in webview rather than the browser.
        assert!(crate::auth::is_x_web_url(super::NOTIFICATION_SETTINGS_URL));
        assert_eq!(
            super::NOTIFICATION_SETTINGS_URL,
            "https://x.com/settings/notifications"
        );
    }
}
