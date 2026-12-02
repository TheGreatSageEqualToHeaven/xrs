//! The Follow destination: x-web's people discovery page.
//!
//! x.com/i/connect_people draws two tabs under a Follow header: "Who to
//! follow", a list of accounts X suggests, and "Creators for you", the
//! creators list `/i/connect_people?is_creator_only=true` carries. Both are
//! the same read-only `ConnectTabTimeline` operation; the creators tab sends
//! that page's own `is_creator_only` context (a live probe of both contexts
//! answers different pools, and the creators one matches the served page's
//! handles). The served creators rows carry a "Subscribe" pill (a paid creator
//! subscription); xrs has no subscription flow and never writes one, so those
//! rows keep the Follow pill. The page never follows anyone on its own: the
//! pill hands a tap to the shared follow store.
use std::rc::Rc;

use gpui::{AnyElement, Context, Entity, Render, Subscription, Window, div, prelude::*};

use crate::data::User;
use crate::service::{self, ServiceEvent, ServiceEventBus};
use crate::ui::components::button::follow_handler;
use crate::ui::components::header::header_plain;
use crate::ui::components::status;
use crate::ui::components::tabs::tabs_growing_labels;
use crate::ui::components::user_cell::{user_cell, user_cell_subscribe};
use crate::ui::components::{ClickHandler, SelectHandler};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::feeds::{self, FeedList, RowFn};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle};

/// The "Who to follow" tab.
const TAB_SUGGESTED: usize = 0;
/// The "Creators for you" tab.
const TAB_CREATORS: usize = 1;

/// The tab labels, in x-web's order.
const TAB_LABELS: [&str; 2] = ["Who to follow", "Creators for you"];

/// The bold heading each tab opens with; x-web's own label for the list
/// differs from the tab that shows it, and the creators list opens with no
/// heading at all (ref-creators.png: the first account follows the tab bar).
const SECTION_TITLES: [Option<&str>; 2] = [Some("Suggested for you"), None];

/// How many accounts the page asks X for.
const SUGGESTION_COUNT: usize = 30;

/// The Follow page: a suggested-accounts list with two tabs.
pub struct FollowPage {
    tab: usize,
    users: Vec<User>,
    loading: bool,
    error: Option<String>,
    generation: u64,
    list: FeedList,
    /// Kept alive so the service events keep reaching the page.
    _subscriptions: Vec<Subscription>,
}

impl FollowPage {
    /// Loads the suggested accounts.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let mut subscriptions = Vec::new();
        if let Some(bus) = service::bus(cx) {
            // A follow made here or anywhere else must move every pill, and a
            // session landing after the page opened must refetch.
            subscriptions.push(cx.subscribe(&bus, Self::on_service_event));
        }
        // `XRS_FOLLOW_TAB=1` opens the Creators tab for screenshots: a run
        // cannot click the strip.
        let tab = if crate::dev_aid::value("XRS_FOLLOW_TAB")
            .as_deref()
            .map(str::trim)
            == Some("1")
        {
            TAB_CREATORS
        } else {
            TAB_SUGGESTED
        };
        let mut page = Self {
            tab,
            users: Vec::new(),
            loading: true,
            error: None,
            generation: 0,
            list: FeedList::new(),
            _subscriptions: subscriptions,
        };
        // `XRS_FOLLOW_EMPTY=1` shows the empty module without a read, for a
        // screenshot of a list with nothing in it.
        if crate::dev_aid::value("XRS_FOLLOW_EMPTY")
            .as_deref()
            .map(str::trim)
            == Some("1")
        {
            page.loading = false;
        } else {
            page.fetch(cx);
        }
        page
    }

    /// Refetches when the session changes, so live suggestions replace the
    /// sample ones.
    fn on_service_event(
        &mut self,
        _bus: Entity<ServiceEventBus>,
        event: &ServiceEvent,
        cx: &mut Context<'_, Self>,
    ) {
        if matches!(event, ServiceEvent::Auth(_)) {
            self.fetch(cx);
        }
    }

    /// Fetches the selected tab's accounts, dropping stale answers.
    ///
    /// x-web issues one read per tab; switching tabs loads that tab's list
    /// (and switching back re-reads it, exactly like the web client).
    fn fetch(&mut self, cx: &mut Context<'_, Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.loading = true;
        self.error = None;
        let source = tab_source(self.tab);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let task = cx.update(|cx| match source {
                TabSource::Suggested => service::fetch_suggested_users(cx, SUGGESTION_COUNT),
                TabSource::Creators => service::fetch_creators_for_you(cx, SUGGESTION_COUNT),
            });
            let fetched = task.await;
            if let Err(err) = this.update(cx, |page, cx| page.apply(generation, fetched, cx)) {
                log::debug!("follow page closed before its suggestions arrived: {err}");
            }
        })
        .detach();
    }

    /// Stores the accounts when they are still the latest answer.
    fn apply(
        &mut self,
        generation: u64,
        fetched: Result<Vec<User>, String>,
        cx: &mut Context<'_, Self>,
    ) {
        if generation != self.generation {
            log::debug!("dropping stale suggestions from generation {generation}");
            return;
        }
        self.loading = false;
        match fetched {
            Ok(users) => self.users = users,
            Err(message) => self.error = Some(message),
        }
        let count = self.item_count();
        self.list.reset_to_top(count);
        cx.notify();
    }

    /// The accounts the selected tab lists, as the tab's own read returned
    /// them.
    fn shown_users(&self) -> Vec<User> {
        self.users.clone()
    }

    /// The page's rows: the section title, one row per account, then a footer.
    fn rows(&self, pal: Pal, cx: &Context<'_, Self>) -> RowFn {
        let users = self.shown_users();
        let section = SECTION_TITLES.get(self.tab).copied().flatten();
        let self_tab = self.tab;
        let gap = top_gap(self_tab);
        let heading_rows = usize::from(section.is_some());
        let failed = self.error.is_some();
        let loading = self.loading;
        let retry = feeds::page_retry(&cx.entity(), FollowPage::fetch);
        Rc::new(move |ix, window, cx| {
            if heading_rows == 1 && ix == 0 {
                return section_title(section.unwrap_or_default());
            }
            if gap == 1 && ix == heading_rows {
                return div().h(tokens::size::SECTION_GAP()).into_any_element();
            }
            match users.get(ix - heading_rows - gap) {
                Some(user) => {
                    let shown = service::follow_store::render(user, cx).into_owned();
                    if self_tab == TAB_CREATORS {
                        // x-web's creators list offers a subscription, not a
                        // follow: the row's pill reads "Subscribe".
                        return user_cell_subscribe(
                            ("follow-row", ix),
                            &shown,
                            true,
                            true,
                            profile_open(&shown.screen_name),
                            subscribe_handler(),
                            pal,
                            ix,
                            window,
                            cx,
                        );
                    }
                    user_cell(
                        ("follow-row", ix),
                        &shown,
                        true,
                        true,
                        profile_open(&shown.screen_name),
                        follow_handler(&shown),
                        pal,
                        ix,
                        window,
                        cx,
                    )
                }
                None if failed => {
                    status::error_state(status::ERROR_SENTENCE, Rc::clone(&retry), pal)
                }
                None if loading => status::loading_state(pal),
                None => status::empty_state(pal, EMPTY_TITLE, EMPTY_BODY),
            }
        })
    }

    /// The number of list items: the tab's heading when it has one, the
    /// accounts, the footer.
    fn item_count(&self) -> usize {
        let users = self.shown_users().len();
        let heading = usize::from(self.heading().is_some());
        heading + top_gap(self.tab) + users + usize::from(self.footer_showing())
    }

    /// The heading the selected tab draws, if any.
    fn heading(&self) -> Option<&'static str> {
        SECTION_TITLES.get(self.tab).copied().flatten()
    }

    /// Whether the footer row is drawn: a failure, a load in flight, or an
    /// empty list.
    fn footer_showing(&self) -> bool {
        self.error.is_some() || self.loading || self.shown_users().is_empty()
    }

    /// A handler that switches tabs.
    fn select_handler(cx: &Context<'_, Self>) -> SelectHandler {
        let weak = cx.weak_entity();
        Rc::new(move |tab, _window, cx| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, |page, cx| page.select_tab(tab, cx));
            }
        })
    }

    /// Switches tabs and loads the tab's own list, like x-web.
    fn select_tab(&mut self, tab: usize, cx: &mut Context<'_, Self>) {
        if tab == self.tab {
            return;
        }
        self.tab = tab;
        self.users.clear();
        let count = self.item_count();
        self.list.reset_to_top(count);
        self.fetch(cx);
    }
}

impl Render for FollowPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        // `XRS_ROW_FOCUS=row:<n>|pill:<n>` focuses the nth account's stop (or
        // its Follow pill's) as the rows paint, so the ring can be captured
        // without a Tab walk.
        if crate::dev_aid::aid("XRS_ROW_FOCUS").is_some() {
            let users = self.shown_users();
            if let Some(which) = crate::dev_aid::value("XRS_ROW_FOCUS")
                && let Some((kind, index)) = which.trim().split_once(':')
                && let Ok(ix) = index.parse::<usize>()
                && let Some(user) = users.get(ix)
            {
                let slot: isize = isize::from(kind == "pill");
                let row = ix + usize::from(self.heading().is_some()) + top_gap(self.tab);
                // The cell keys its stops by its own element id as well (the
                // same account can appear in two lists), so the aid builds the
                // same key it does.
                let element: gpui::ElementId = ("follow-row", row).into();
                let key_id = format!("{element:?}");
                let key = if slot == 1 {
                    format!("user-cell-follow-{key_id}-{}", user.screen_name)
                } else {
                    format!("user-cell-{key_id}-{}", user.screen_name)
                };
                let handle =
                    crate::ui::focus::handle(cx, &key, crate::ui::focus::row_index(row, slot));
                if !handle.is_focused(window) {
                    crate::ui::focus_visible::note_keyboard();
                    window.focus(&handle, cx);
                }
            }
        }
        let back: ClickHandler = Rc::new(|_, cx| nav::navigate(cx, Route::Back));
        let settings: ClickHandler = Rc::new(|_, cx| nav::navigate(cx, Route::Settings));
        let header = header_plain(
            "follow-header",
            "Follow",
            None,
            Some(back),
            Some(icon_button(
                "follow-settings",
                Icon::Settings,
                pal,
                settings,
            )),
            None,
            None,
            pal,
        );
        self.list.sync(self.item_count());
        let rows = self.rows(pal, cx);
        let body = div()
            .flex_1()
            .overflow_hidden()
            // x-web grows these two tabs from their labels ("Who to follow"
            // 294 wide, "Creators for you" 305 in the 599 column), not halves,
            // and its bar is the label's own advance, so the bar inset is the
            // label box's own 12.
            .child(tabs_growing_labels(
                "follow-tabs",
                &TAB_LABELS,
                self.tab,
                crate::ui::components::tabs::TabInsets::label_advance(gpui::Pixels::ZERO),
                Self::select_handler(cx),
                pal,
            ))
            .child(self.list.render(rows, cx));
        common::page(pal, header, body.into_any_element())
    }
}

/// The bold section heading above the accounts, which scrolls with them.
fn section_title(title: &str) -> AnyElement {
    div()
        .w_full()
        .px(tokens::space::LG())
        // The live cell is 56 rows tall with its ink 25 rows in (131 against
        // the strip's 106): 20 above the line, 12 below, where 16/16 drew the
        // label 3 rows high.
        .pt(tokens::space::XL())
        .pb(tokens::space::MD())
        .with_text(tokens::type_scale::TITLE())
        .font_weight(tokens::weight::HEAVY)
        .child(title.to_owned())
        .into_any_element()
}

/// The bare 9-row cell the creators list opens with: x-web leaves the space
/// where the other tab's heading sits but draws no heading and no hairline, so
/// its first account starts at 115 under the 106 strip.
fn top_gap(tab: usize) -> usize {
    usize::from(tab == TAB_CREATORS)
}

/// x-web's empty-module copy for a list with nothing in it: the i18n's
/// e9f1fbcc/a3b80be6 pair, the same one Explore's empty timeline draws.
const EMPTY_TITLE: &str = "Nothing to see here — yet";
const EMPTY_BODY: &str = "Check back later to see posts about this.";

/// The creators list's Subscribe pill: this build has no subscription flow, so
/// the pill says so rather than pretending to follow.
fn subscribe_handler() -> ClickHandler {
    Rc::new(|_, cx| {
        crate::shell::toast::show_message(
            cx,
            "Subscribing to a creator isn't available in xrs yet",
        );
    })
}

/// A handler that opens a suggested account's profile.
fn profile_open(screen_name: &str) -> ClickHandler {
    let handle = screen_name.to_owned();
    Rc::new(move |_, cx| nav::navigate(cx, Route::Profile(handle.clone())))
}

/// One circular icon affordance of the page header.
fn icon_button(id: &'static str, icon: Icon, pal: Pal, on_click: ClickHandler) -> AnyElement {
    div()
        .id(id)
        .size(tokens::size::ACTION_TARGET())
        // x-web insets this circle 8 into the header's 16px padding (its gear
        // ink lands on 1008..1025 at 1600); the shared header pads 16.
        .mr(-tokens::space::SM())
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(pal.hover))
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(icon_el(icon, pal.fg, tokens::icon::SM()))
        .into_any_element()
}

/// The read a tab issues.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TabSource {
    /// `ConnectTabTimeline` with an empty context ("Who to follow").
    Suggested,
    /// The same read with `is_creator_only` ("Creators for you").
    Creators,
}

/// Which read a tab needs.
fn tab_source(tab: usize) -> TabSource {
    if tab == TAB_CREATORS {
        TabSource::Creators
    } else {
        TabSource::Suggested
    }
}

#[cfg(test)]
mod tests {
    use super::{
        SECTION_TITLES, TAB_CREATORS, TAB_LABELS, TAB_SUGGESTED, TabSource, tab_source, top_gap,
    };
    use crate::ui::tokens;

    #[test]
    fn the_creators_list_opens_without_a_heading_but_with_its_gap() {
        // The Who to follow tab opens on a 56-row heading cell; the creators
        // tab has no heading at all and just a 9-row spacer, so its first
        // account starts 9 rows under the strip.
        assert_eq!(top_gap(TAB_SUGGESTED), 0);
        assert_eq!(top_gap(TAB_CREATORS), 1);
        assert_eq!(SECTION_TITLES[0], Some("Suggested for you"));
        assert_eq!(SECTION_TITLES[1], None);
        assert_eq!(tokens::size::SECTION_GAP(), gpui::px(9.0));
    }

    #[test]
    fn the_follow_tabs_match_x_web() {
        assert_eq!(TAB_LABELS, ["Who to follow", "Creators for you"]);
        assert_eq!((TAB_SUGGESTED, TAB_CREATORS), (0, 1));
    }

    #[test]
    fn each_tab_reads_its_own_list() {
        // The creators tab is x-web's /i/connect_people?is_creator_only=true
        // read, not a filter of the suggestions.
        assert_eq!(tab_source(TAB_SUGGESTED), TabSource::Suggested);
        assert_eq!(tab_source(TAB_CREATORS), TabSource::Creators);
    }
}
