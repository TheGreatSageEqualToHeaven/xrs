//! A profile's connection lists: its verified followers, the followers the
//! viewer knows, its followers and the accounts it follows, the pages x-web
//! serves under `/<handle>/verified_followers`, `/<handle>/followers_you_follow`,
//! `/<handle>/followers` and `/<handle>/following` (its Affiliates tab is not
//! drawn: this client has no team-timeline read for it).
//!
//! Each tab is its own paged feed of accounts (`FeedKind::Connections`), so
//! paging, retries and the empty state behave like the rest of the app; the
//! header names the profile and every row is the shared user cell with the
//! follow pill reading the service follow store.

use std::rc::Rc;

use gpui::{AnyElement, Context, Entity, Render, Subscription, Window, div, prelude::*};
use log::debug;

use crate::data::{ConnectionsTab, User};
use crate::service::{self, AuthState, Feed, FeedKind, ServiceEvent, ServiceEventBus};
use crate::ui::components::button::follow_handler;
use crate::ui::components::header::header;
use crate::ui::components::status;
use crate::ui::components::tabs::growing_tabs;
use crate::ui::components::user_cell::user_cell;
use crate::ui::components::{ClickHandler, SelectHandler};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::feeds::{self, EmptyFn, FeedList, RowFn, TrackedFeed};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle, size};

/// The page's tab labels, in the order x-web shows them.
const TAB_COUNT: usize = 4;

/// A profile's connection lists, one tab at a time.
pub struct ConnectionsPage {
    screen_name: String,
    tab: usize,
    user: Option<User>,
    feeds: [Option<TrackedFeed>; TAB_COUNT],
    subscriptions: Vec<Subscription>,
    list: FeedList,
    loading: bool,
    error: Option<String>,
    generation: u64,
    /// Whether the profile on screen came from the live API (`Some(false)`: fixtures).
    source_live: Option<bool>,
    /// Screenshot aid (`XRS_CONNECTIONS_EMPTY=1`): draw x-web's empty block
    /// for the selected tab instead of the fixture accounts.
    empty_fixture: bool,
    /// Whether the viewer follows anyone who follows this account, once the
    /// answer lands: x-web draws its "Followers you know" tab only then.
    mutuals: Option<bool>,
    /// Refetches when the session switches between fixtures and live data.
    _auth_subscription: Option<Subscription>,
}

/// The tabs the strip draws.
///
/// x-web puts "Followers you know" between "Verified Followers" and "Followers"
/// when the viewer follows people who follow the account — a fresh capture of
/// x.com/godotengine/followers at 1100 shows the four tabs, while an account
/// with no mutual follows keeps three — so the tab rides the answer to that
/// read (`FollowersYouKnow`, the same query the profile header uses).
fn strip(has_mutuals: bool) -> Vec<ConnectionsTab> {
    if has_mutuals {
        ConnectionsTab::ALL.to_vec()
    } else {
        ConnectionsTab::STRIP.to_vec()
    }
}

/// The prompt x-web adds under an empty list on the viewer's own page.
///
/// Its message catalogue pairs "Looking for followers?" (the Followers list)
/// with "Looking for people to follow?" (the Following list); both sit with
/// the empty-state sentences and both open the people-discovery page, x-web's
/// `/i/connect_people` route (this client's Follow page). The component's own
/// chunk is not in the captured bundle, so the prompt is drawn as x-web's
/// one-line module: the heading on a bordered card with the chevron that says
/// it opens that page.
fn follow_prompt(tab: ConnectionsTab, me: bool) -> Option<&'static str> {
    if !me {
        return None;
    }
    match tab {
        ConnectionsTab::Followers => Some("Looking for followers?"),
        ConnectionsTab::Following => Some("Looking for people to follow?"),
        ConnectionsTab::VerifiedFollowers | ConnectionsTab::FollowersYouKnow => None,
    }
}

/// One prompt row: the heading and a chevron on x-web's rounded module.
fn follow_prompt_card(pal: Pal, label: &str, open: ClickHandler) -> AnyElement {
    div()
        .id("connections-follow-prompt")
        .mx(tokens::space::XXXL())
        .mt(tokens::space::SM())
        .rounded(tokens::radius::MODAL())
        .border_1()
        .border_color(pal.divider)
        .px(tokens::space::LG())
        .py(tokens::space::MD())
        .flex()
        .items_center()
        .justify_between()
        .gap(tokens::space::MD())
        .cursor_pointer()
        .hover(move |style| style.bg(pal.hover))
        .on_click(move |_, window, cx| open(window, cx))
        .child(
            div()
                .with_text(tokens::type_scale::TITLE())
                .font_weight(tokens::weight::BOLD)
                .child(label.to_owned()),
        )
        .child(icon_el(
            Icon::ChevronRight,
            pal.fg_secondary,
            tokens::icon::CONTEXT(),
        ))
        .into_any_element()
}

/// The heading and sentence x-web shows for an empty connection list.
///
/// The strings are x-web's own (its i18n table: "doesn't have any verified
/// followers.", "doesn't have any followers you know yet", "isn't following
/// anyone", plus the followers sentence); the viewer's own page speaks in the
/// second person where x-web has a "You don't…" form.
fn empty_copy(tab: ConnectionsTab, handle: &str, me: bool) -> (String, &'static str) {
    match tab {
        ConnectionsTab::VerifiedFollowers => {
            let title = if me {
                String::from("You don’t have any verified followers yet")
            } else {
                format!("@{handle} doesn’t have any verified followers.")
            };
            let body = if me {
                "When a verified account follows you, you’ll see them here."
            } else {
                "When someone verified follows this account, they’ll show up here."
            };
            (title, body)
        }
        ConnectionsTab::FollowersYouKnow => (
            format!("@{handle} doesn’t have any followers you know yet"),
            "When someone you know follows them, they’ll be listed here.",
        ),
        ConnectionsTab::Followers => {
            let title = if me {
                String::from("You don’t have any followers yet")
            } else {
                format!("@{handle} doesn’t have any followers yet")
            };
            let body = if me {
                "When someone follows you, you’ll see them here."
            } else {
                "When someone follows this account, they’ll show up here. Posting and interacting with others helps boost followers."
            };
            (title, body)
        }
        ConnectionsTab::Following => {
            // x-web has no second-person form for this heading: the list
            // names the account even when the viewer owns it, so the sentence
            // changes but the heading does not.
            let body = if me {
                "Following accounts is an easy way to curate your timeline and know what’s happening with the topics and people you’re interested in."
            } else {
                "Once they follow accounts, they’ll show up here."
            };
            (format!("@{handle} isn’t following anyone"), body)
        }
    }
}

impl ConnectionsPage {
    /// Builds the page for a handle and tab and resolves the profile.
    pub fn new(screen_name: String, tab: ConnectionsTab, cx: &mut Context<'_, Self>) -> Self {
        let tab_ix = ConnectionsTab::ALL
            .iter()
            .position(|entry| *entry == tab)
            .unwrap_or(1);
        let mut page = Self {
            screen_name: screen_name.trim().to_owned(),
            tab: tab_ix,
            user: None,
            feeds: std::array::from_fn(|_| None),
            subscriptions: Vec::new(),
            list: FeedList::new(),
            loading: true,
            error: None,
            generation: 0,
            source_live: None,
            empty_fixture: crate::dev_aid::value("XRS_CONNECTIONS_EMPTY")
                .is_some_and(|value| value.trim() == "1"),
            mutuals: None,
            _auth_subscription: service::bus(cx)
                .map(|bus| cx.subscribe(&bus, Self::on_service_event)),
        };
        page.start_fetch(cx);
        page
    }

    /// Refetches when the session switches between fixtures and live data: the
    /// first load can run before the stored session is read, and a fixture
    /// profile's id is not the numeric id the connection timeline needs.
    fn on_service_event(
        &mut self,
        _bus: Entity<ServiceEventBus>,
        event: &ServiceEvent,
        cx: &mut Context<'_, Self>,
    ) {
        let ServiceEvent::Auth(state) = event else {
            return;
        };
        if matches!(**state, AuthState::Unknown | AuthState::LoggingIn) {
            return;
        }
        if self.source_live == Some(!service::use_fixtures(cx)) {
            return;
        }
        self.user = None;
        self.feeds = std::array::from_fn(|_| None);
        self.start_fetch(cx);
    }

    /// The tab on screen.
    fn current_tab(&self) -> ConnectionsTab {
        ConnectionsTab::ALL
            .get(self.tab)
            .copied()
            .unwrap_or_default()
    }

    /// The selected tab's feed, once it has been opened.
    fn current_feed(&self) -> Option<&TrackedFeed> {
        self.feeds.get(self.tab).and_then(Option::as_ref)
    }

    /// Resolves the profile, dropping stale answers via the generation guard.
    fn start_fetch(&mut self, cx: &mut Context<'_, Self>) {
        if self.screen_name.is_empty() {
            self.screen_name =
                service::viewer(cx).map_or_else(String::new, |user| user.screen_name);
        }
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let screen_name = self.screen_name.clone();
        self.source_live = Some(!service::use_fixtures(cx));
        self.loading = true;
        self.error = None;
        self.feeds = std::array::from_fn(|_| None);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let task = cx.update(|cx| service::fetch_user(&screen_name, cx));
            let fetched = task.await;
            if let Err(err) = this.update(cx, |page, cx| {
                page.apply_fetch(generation, fetched, cx);
            }) {
                debug!("connections page closed before its profile arrived: {err}");
            }
        })
        .detach();
    }

    /// Applies the resolved profile and opens the selected tab's feed.
    fn apply_fetch(
        &mut self,
        generation: u64,
        fetched: Result<User, String>,
        cx: &mut Context<'_, Self>,
    ) {
        if generation != self.generation {
            debug!("dropping a stale connections profile from generation {generation}");
            return;
        }
        self.loading = false;
        match fetched {
            Ok(user) => {
                self.user = Some(user);
                self.fetch_mutuals(cx);
                self.open_tab(self.tab, cx);
            }
            Err(message) => self.error = Some(message),
        }
        cx.notify();
    }

    /// Asks x-web's own `FollowersYouKnow` read for one mutual follow, the
    /// same read the profile header's "Followed by ..." row makes, and records
    /// whether there was one: x-web puts the "Followers you know" tab in the
    /// strip only when the viewer follows someone who follows the account.
    fn fetch_mutuals(&mut self, cx: &mut Context<'_, Self>) {
        let Some(user) = self.user.as_ref() else {
            return;
        };
        let me = service::viewer(cx)
            .is_some_and(|viewer| viewer.screen_name.eq_ignore_ascii_case(&user.screen_name));
        if me || user.id.is_empty() {
            self.mutuals = Some(false);
            return;
        }
        let id = user.id.clone();
        let subject = id.clone();
        cx.spawn(async move |this, cx| {
            let task = cx.update(|cx| service::fetch_followers_you_know(&subject, cx));
            let fetched = task.await;
            let any = fetched.is_ok_and(|users| !users.is_empty());
            if let Err(err) = this.update(cx, |page, cx| {
                if page.user.as_ref().is_some_and(|user| user.id == id) {
                    page.mutuals = Some(any);
                    cx.notify();
                }
            }) {
                debug!("connections page closed before its mutual follows arrived: {err}");
            }
        })
        .detach();
    }

    /// Opens the tab's feed on first use, keeping the ones already loaded.
    fn open_tab(&mut self, tab: usize, cx: &mut Context<'_, Self>) {
        if self.empty_fixture || self.feeds.get(tab).is_none_or(Option::is_some) {
            return;
        }
        let Some(user_id) = self.user.as_ref().map(|user| user.id.clone()) else {
            return;
        };
        let Some(&kind) = ConnectionsTab::ALL.get(tab) else {
            return;
        };
        let mut subscriptions = std::mem::take(&mut self.subscriptions);
        let tracked = TrackedFeed::open(
            FeedKind::Connections { tab: kind, user_id },
            cx,
            &mut subscriptions,
        );
        self.subscriptions = subscriptions;
        if let Some(slot) = self.feeds.get_mut(tab) {
            *slot = Some(tracked);
        }
    }

    /// Switches tabs, opening the feed the first time it is shown.
    fn select_tab(&mut self, tab: ConnectionsTab, cx: &mut Context<'_, Self>) {
        let Some(ix) = ConnectionsTab::ALL.iter().position(|entry| *entry == tab) else {
            return;
        };
        if ix >= TAB_COUNT || ix == self.tab {
            return;
        }
        self.tab = ix;
        self.list.sync(0);
        self.open_tab(ix, cx);
        cx.notify();
    }

    /// Runs the tab's first page again, which the retry row asks for.
    fn retry(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(tracked) = self.current_feed() {
            tracked.feed.update(cx, Feed::refresh);
            return;
        }
        if self.user.is_some() {
            let tab = self.tab;
            self.open_tab(tab, cx);
            return;
        }
        self.start_fetch(cx);
    }

    /// The number of list items: the tab's accounts plus a footer row.
    fn item_count(&self, cx: &Context<'_, Self>) -> usize {
        let Some(tracked) = self.current_feed() else {
            return 1;
        };
        let feed = tracked.feed.read(cx);
        let rows = feed.users().len();
        rows + usize::from(rows == 0 || feeds::is_pending(feed))
    }

    /// The rows of the selected tab.
    fn rows(&self, pal: Pal, cx: &Context<'_, Self>) -> RowFn {
        let me = service::viewer(cx)
            .is_some_and(|viewer| viewer.screen_name.eq_ignore_ascii_case(&self.screen_name));
        let open_follow: ClickHandler = Rc::new(|_, cx| nav::navigate(cx, Route::Follow));
        if self.empty_fixture && self.user.is_some() {
            // The screenshot aid: x-web's block for the selected tab even
            // though the fixture feeds carry sample accounts.
            let empty = self.empty_message(pal, me, Rc::clone(&open_follow));
            return Rc::new(move |_, _, _| empty());
        }
        let Some(tracked) = self.current_feed() else {
            // No feed yet: either the profile failed to load (with a retry) or
            // its first page is still in flight.
            let retry = feeds::page_retry(&cx.entity(), ConnectionsPage::retry);
            let error = self.error.clone();
            return Rc::new(move |_, _, _| match &error {
                // x-web's sentence and Retry; a rate limit keeps the pill inert
                // until its reset.
                Some(message) => status::failed_state(message, Rc::clone(&retry), pal),
                None => status::loading_state(pal),
            });
        };
        connection_rows(&tracked.feed, self.empty_message(pal, me, open_follow), pal)
    }

    /// The block the selected tab shows once it loaded nothing: x-web's
    /// heading and sentence for that list.
    fn empty_message(&self, pal: Pal, me: bool, open_follow: ClickHandler) -> EmptyFn {
        let handle = self
            .user
            .as_ref()
            .map_or_else(|| self.screen_name.clone(), |user| user.screen_name.clone());
        let (title, body) = empty_copy(self.current_tab(), &handle, me);
        let prompt = follow_prompt(self.current_tab(), me);
        Rc::new(move || {
            let block = div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .child(status::empty_state(pal, &title, body));
            let Some(label) = prompt else {
                return block.into_any_element();
            };
            block
                .child(follow_prompt_card(pal, label, Rc::clone(&open_follow)))
                .into_any_element()
        })
    }

    /// The header names the profile; the tab bar sits under it.
    fn header(&self, pal: Pal) -> impl IntoElement {
        let back: ClickHandler = Rc::new(|_, cx| nav::navigate(cx, Route::Back));
        // The bar names the account even while its profile is failing; the
        // raw error (a rate limit, say) belongs in the body's Retry state, not
        // in the header.
        let summary = match &self.user {
            Some(user) if !user.screen_name.is_empty() => format!("@{}", user.screen_name),
            _ => format!("@{}", self.screen_name),
        };
        let title = self
            .user
            .as_ref()
            .map(|user| crate::ui::text::sanitize(&user.name).into_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| summary.clone());
        header(
            "connections-header",
            &title,
            Some(&summary),
            Some(back),
            None,
            pal,
        )
    }
}

impl Render for ConnectionsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        let strip = strip(self.mutuals == Some(true));
        let clicked = strip.clone();
        let select: SelectHandler = {
            let weak = cx.weak_entity();
            Rc::new(move |ix, _, cx| {
                let Some(&tab) = clicked.get(ix) else {
                    return;
                };
                if let Some(page) = weak.upgrade() {
                    page.update(cx, |page, cx| page.select_tab(tab, cx));
                }
            })
        };
        let labels: Vec<&'static str> = strip.iter().map(|tab| tab.label()).collect();
        // A hidden tab (only reachable through its URL) leaves the strip with
        // no selection, as there is nothing to highlight.
        let selected = strip
            .iter()
            .position(|tab| *tab == self.current_tab())
            .unwrap_or(usize::MAX);
        let tabs = growing_tabs(
            "connections-tabs",
            &labels,
            selected,
            size::HEADER(),
            &[],
            None,
            window,
            select,
            pal,
        );
        // `XRS_ROW_FOCUS=row:<n>|pill:<n>` puts the keyboard on that row's
        // stop (or its Follow pill's) once the row has painted, so the ring
        // can be captured without a Tab walk.
        if let Some(which) = crate::dev_aid::value("XRS_ROW_FOCUS")
            && let Some((kind, index)) = which.trim().split_once(':')
            && let Ok(ix) = index.parse::<usize>()
            && let Some(user) = self
                .current_feed()
                .and_then(|tracked| tracked.feed.read(cx).users().get(ix).cloned())
        {
            let slot: isize = isize::from(kind == "pill");

            // The cell keys its stops by its own element id as well (the same
            // account can appear in two lists), so the aid builds the same one.
            let element: gpui::ElementId = ("connection", ix).into();
            let key_id = format!("{element:?}");
            let key = if slot == 1 {
                format!("user-cell-follow-{key_id}-{}", user.screen_name)
            } else {
                format!("user-cell-{key_id}-{}", user.screen_name)
            };
            let handle = crate::ui::focus::handle(cx, &key, crate::ui::focus::row_index(ix, slot));
            if !handle.is_focused(window) {
                crate::ui::focus_visible::note_keyboard();
                window.focus(&handle, cx);
            }
        }
        let rows = self.rows(pal, cx);
        let count = self.item_count(cx);
        self.list.sync(count);
        if let Some(tracked) = self.current_feed() {
            self.list.set_load_more(&tracked.feed);
        }
        let body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(tabs)
            .child(self.list.render(rows, cx));
        common::page(
            pal,
            self.header(pal).into_any_element(),
            body.into_any_element(),
        )
    }
}

/// Rows for the accounts of a connection list.
fn connection_rows(feed: &Entity<Feed>, empty: EmptyFn, pal: Pal) -> RowFn {
    let feed = feed.clone();
    let retry = feeds::feed_retry(feed.clone());
    Rc::new(move |ix, window, cx| {
        // The row is cloned first: the cell needs the app mutably for its
        // focus handle, which a live feed borrow would not allow.
        let user = feed.read(cx).users().get(ix).cloned();
        let Some(user) = user else {
            let state = feed.read(cx);
            // The feed's own states: a failure gets x-web's sentence and
            // Retry pill, a page in flight the spinner, and an empty list the
            // tab's sentence.
            return if state.error().is_some() {
                status::error_state(status::ERROR_SENTENCE, Rc::clone(&retry), pal)
            } else if feeds::is_pending(state) {
                status::loading_state(pal)
            } else {
                empty()
            };
        };
        // The store carries a follow made from any other view, so the pill
        // here agrees with the profile header.
        let shown = service::follow_store::render(&user, cx);
        let handle = shown.screen_name.clone();
        let open: ClickHandler = Rc::new(move |_, cx| {
            nav::navigate(cx, Route::Profile(handle.clone()));
        });
        let follow = follow_handler(&shown);
        // x-web's follower rows do draw the account's bio under the handle
        // (fresh 1100 capture: a 2-line bio makes a 109px cell), so the cell
        // grows past the compact height with it.
        user_cell(
            ("connection", ix),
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
    use super::{empty_copy, follow_prompt};
    use crate::data::ConnectionsTab;

    #[test]
    fn the_follow_prompt_only_shows_on_the_viewers_own_follower_lists() {
        assert_eq!(
            follow_prompt(ConnectionsTab::Followers, true),
            Some("Looking for followers?")
        );
        assert_eq!(
            follow_prompt(ConnectionsTab::Following, true),
            Some("Looking for people to follow?")
        );
        assert_eq!(follow_prompt(ConnectionsTab::VerifiedFollowers, true), None);
        assert_eq!(follow_prompt(ConnectionsTab::FollowersYouKnow, true), None);
        for tab in ConnectionsTab::ALL {
            assert_eq!(follow_prompt(tab, false), None, "{tab:?}");
        }
    }

    #[test]
    fn the_strip_adds_followers_you_know_only_when_mutuals_exist() {
        // Three tabs without a mutual follow, four with one: the strip rides
        // the answer to the FollowersYouKnow read (fresh 1100 capture of
        // x.com/godotengine/followers shows the fourth tab).
        let plain = super::strip(false);
        assert_eq!(plain.len(), 3);
        assert!(!plain.contains(&ConnectionsTab::FollowersYouKnow));
        let mutuals = super::strip(true);
        assert_eq!(
            mutuals,
            [
                ConnectionsTab::VerifiedFollowers,
                ConnectionsTab::FollowersYouKnow,
                ConnectionsTab::Followers,
                ConnectionsTab::Following
            ]
        );
        // The route stays reachable from either strip.
        assert_eq!(
            ConnectionsTab::from_path("followers_you_follow"),
            Some(ConnectionsTab::FollowersYouKnow)
        );
    }

    #[test]
    fn the_fixed_strip_keeps_three_tabs_and_their_indices() {
        assert_eq!(ConnectionsTab::STRIP.len(), 3);
        assert!(!ConnectionsTab::STRIP.contains(&ConnectionsTab::FollowersYouKnow));
        assert_eq!(ConnectionsTab::FollowersYouKnow.strip_index(), None);
        assert_eq!(ConnectionsTab::VerifiedFollowers.strip_index(), Some(0));
        assert_eq!(ConnectionsTab::Followers.strip_index(), Some(1));
        assert_eq!(ConnectionsTab::Following.strip_index(), Some(2));
        assert_eq!(
            ConnectionsTab::from_path("followers_you_follow"),
            Some(ConnectionsTab::FollowersYouKnow)
        );
        assert_eq!(
            ConnectionsTab::from_path("followers_you_know"),
            Some(ConnectionsTab::FollowersYouKnow)
        );
    }

    #[test]
    fn an_empty_connection_list_uses_x_webs_heading_and_sentence() {
        let (title, body) = empty_copy(ConnectionsTab::VerifiedFollowers, "XEng", false);
        assert_eq!(title, "@XEng doesn’t have any verified followers.");
        assert_eq!(
            body,
            "When someone verified follows this account, they’ll show up here."
        );

        let (title, body) = empty_copy(ConnectionsTab::FollowersYouKnow, "XEng", false);
        assert_eq!(title, "@XEng doesn’t have any followers you know yet");
        assert_eq!(
            body,
            "When someone you know follows them, they’ll be listed here."
        );

        let (title, body) = empty_copy(ConnectionsTab::Followers, "XEng", false);
        assert_eq!(title, "@XEng doesn’t have any followers yet");
        assert_eq!(
            body,
            "When someone follows this account, they’ll show up here. Posting and interacting with others helps boost followers."
        );

        let (title, body) = empty_copy(ConnectionsTab::Following, "XEng", false);
        assert_eq!(title, "@XEng isn’t following anyone");
        assert_eq!(body, "Once they follow accounts, they’ll show up here.");
    }

    #[test]
    fn the_viewers_own_lists_speak_in_the_second_person() {
        let (title, body) = empty_copy(ConnectionsTab::VerifiedFollowers, "XEng", true);
        assert_eq!(title, "You don’t have any verified followers yet");
        assert_eq!(
            body,
            "When a verified account follows you, you’ll see them here."
        );

        let (title, body) = empty_copy(ConnectionsTab::Followers, "XEng", true);
        assert_eq!(title, "You don’t have any followers yet");
        assert_eq!(body, "When someone follows you, you’ll see them here.");

        let (title, body) = empty_copy(ConnectionsTab::Following, "XEng", true);
        assert_eq!(title, "@XEng isn’t following anyone");
        assert_eq!(
            body,
            "Following accounts is an easy way to curate your timeline and know what’s happening with the topics and people you’re interested in."
        );
    }
}
