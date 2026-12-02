//! Explore page: the sticky search header, the five Explore tabs and the news
//! stories and trends each tab carries.
//!
//! Every tab loads lazily the first time it is selected and keeps its rows when
//! another tab is shown, exactly like x-web's segmented Explore page. Rows come
//! from `ExplorePage` (the "For You" tab) or `GenericTimelineById` (the topic
//! tabs), and each tab pages through its own bottom cursor.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, ListAlignment, ListState, ObjectFit, Rgba,
    Subscription, Window, div, img, list, prelude::*,
};
use log::{debug, warn};

use crate::data::{
    ExploreEntry, ExploreTab, ExploreTimeline, NewsStory, Post, ScoreCard, Trend, TrendingBanner,
    User,
};
use crate::service::{self, AuthState, ServiceEvent, ServiceEventBus};
use crate::ui::components::button::follow_handler;
use crate::ui::components::post::post_row_at;
use crate::ui::components::row_state::{self, RowState};
use crate::ui::components::search_suggest::SearchSuggestions;
use crate::ui::components::status;
use crate::ui::components::tabs::growing_tabs;
use crate::ui::components::trend_row::{TrendRowSize, trend_route, trend_row};
use crate::ui::components::user_cell::user_cell;
use crate::ui::components::{self, ClickHandler, SelectHandler};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::input::TextInput;
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::feeds::{self, RowFn};
use crate::ui::search_focus::{self, SearchFocusRequest, SearchFocusTarget};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{
    self, WithTextStyle, avatar as avatar_size, icon as icon_size, radius, shadow, size, space,
    type_scale, weight,
};

/// The Explore strip's tab stops: Home's sit on 100..102 and the sidebar's on
/// 200..202, so the page's own five start here.
const TAB_STOP_BASE: isize = 400;
/// Score-card focus stops sit after the tab strip and before timeline rows.
const SCORE_STOP_BASE: isize = 500;
const SCORE_FOCUS_CAPACITY: usize = 64;

/// Rows from the end of the visible range that trigger the next page.
/// Key context scoping Explore's j/k/Enter bindings.
const KEY_CONTEXT: &str = "explore";
const LOAD_MORE_MARGIN: usize = 5;

/// How many of a story's facepile avatars the row shows (x-web stacks three).
const FACEPILE_LIMIT: usize = 3;

/// Lines a story title may use before it is ellipsised.
const TITLE_LINES: usize = 2;

/// The number of Explore tabs; also the length of the per-tab state array.
const TAB_COUNT: usize = 5;

/// The empty tab's heading and explanation, both taken verbatim from x-web's
/// served i18n bundle: `e9f1fbcc` ("Nothing to see here — yet") sits directly
/// before `a3b80be6` ("Check back later to see posts about this."), the pair
/// x-web's empty timeline draws.
const EMPTY_TITLE: &str = "Nothing to see here — yet";
const EMPTY_BODY: &str = "Check back later to see posts about this.";

/// One tab's rows and request state.
#[derive(Default)]
struct TabState {
    timeline: Option<ExploreTimeline>,
    loading: bool,
    loading_more: bool,
    error: Option<String>,
    /// Id of this tab's newest request, so a late answer to an older one is
    /// dropped instead of overwriting it.
    request: u64,
}

/// The Explore page: search header, tab bar and the selected tab's rows.
pub struct ExplorePage {
    tabs: [TabState; TAB_COUNT],
    selected: usize,
    list: ListState,
    item_count: usize,
    search: Entity<TextInput>,
    /// The recent-searches and typeahead dropdown under the search pill.
    suggest: Entity<SearchSuggestions>,
    /// Set by the shell's slash request; the next render focuses the pill.
    focus_search: bool,
    /// The last slash-request generation this page acted on.
    focus_seen: u64,
    /// Source of the per-tab request ids; never reset, so a response to a
    /// request made before the session switched cannot match a newer one.
    requests: u64,
    /// Whether the rows on screen came from the live API (`Some(false)`: fixtures).
    /// `None` until a load has started.
    source_live: Option<bool>,
    /// The item index j/k selected, drawn with a ring until the tab changes.
    selection: Option<usize>,
    /// Keyboard focus for the page, so the `explore`-scoped j/k/Enter reach it.
    focus: FocusHandle,
    /// One tab stop per tab, so the strip can take keyboard focus and paint
    /// chrome's ring (the way Home's For you/Following stops do).
    tab_focus: Vec<FocusHandle>,
    /// The strip's horizontal scroller, so the selected tab can be scrolled
    /// into view the way x-web's `ScrollSnap` list does.
    strip_scroll: gpui::ScrollHandle,
    /// The tab the strip was last scrolled for, so a manual scroll is not
    /// snapped back until the selection changes.
    strip_selected: usize,
    /// The sports band scrolls sideways independently of the timeline.
    scores_scroll: gpui::ScrollHandle,
    /// Keyboard stops for the score cards, in carousel order.
    score_focus: Vec<FocusHandle>,
    /// `XRS_FOCUS_TAB=<n>` focuses that tab on the first frame. The shell's
    /// `XRS_FOCUS=tab:N` only reaches Home's strip, so Explore has its own aid.
    focus_tab: Option<usize>,
    /// The tab Left/Right just moved to: the next render puts the keyboard on
    /// its stop (the strip's roving stop), so Tab then leaves for the panel.
    pending_tab_focus: Option<usize>,
    /// Whether the page has taken focus once.
    grabbed_focus: bool,
    _subscriptions: Vec<Subscription>,
}

impl ExplorePage {
    /// Builds the page and starts the "For You" tab's first load.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(cx, "Search").padding(gpui::Pixels::ZERO));
        // The dropdown owns Enter (it records the query and opens the search
        // page), so the page itself listens only for the session changing.
        let suggest = cx.new(|cx| SearchSuggestions::new(search.clone(), cx));
        let mut subscriptions = Vec::new();
        if let Some(bus) = service::bus(cx) {
            subscriptions.push(cx.subscribe(&bus, Self::on_service_event));
        }
        subscriptions.push(cx.observe_global::<SearchFocusRequest>(|page, cx| {
            let (generation, target) = search_focus::latest(cx);
            if target == SearchFocusTarget::Explore && generation != page.focus_seen {
                page.focus_seen = generation;
                page.focus_search = true;
                cx.notify();
            }
        }));
        // `XRS_SUGGEST` seeds the dropdown (a lone "-" opens the recents), for
        // screenshots: a run cannot type.
        if let Some(seed) = crate::dev_aid::aid("XRS_SUGGEST") {
            let text = seed.to_string_lossy().into_owned();
            let text = if text == "-" { String::new() } else { text };
            suggest.update(cx, |suggest, cx| suggest.seed(&text, cx));
        }
        let mut page = Self {
            tabs: std::array::from_fn(|_| TabState::default()),
            selected: 0,
            list: ListState::new(0, ListAlignment::Top, space::XXL()),
            item_count: 0,
            search,
            suggest,
            focus_search: false,
            focus_seen: 0,
            requests: 0,
            source_live: None,
            selection: None,
            focus: cx.focus_handle(),
            tab_focus: (0..TAB_COUNT)
                .map(|ix| components::tab_stop(cx, TAB_STOP_BASE + ix.cast_signed()))
                .collect(),
            strip_scroll: gpui::ScrollHandle::new(),
            strip_selected: usize::MAX,
            scores_scroll: gpui::ScrollHandle::new(),
            score_focus: score_focus_handles(cx),
            focus_tab: focus_tab_aid(),
            pending_tab_focus: None,
            grabbed_focus: false,
            _subscriptions: subscriptions,
        };
        // `XRS_FIXTURE_STATE=empty` empties every Explore tab, the way it
        // empties the feeds, so a screenshot can show x-web's empty module on
        // any tab; it is set before the tab seed so the seeded tab does not
        // start a fetch that would replace the empty timeline.
        let empty = crate::dev_aid::value("XRS_FIXTURE_STATE")
            .as_deref()
            .map(str::trim)
            == Some("empty");
        if empty {
            page.empty_every_tab();
        }
        // `XRS_EXPLORE_TAB` seeds the selected tab (index, or a name such as
        // `news`, `sports`, `entertainment`) for screenshots: a run cannot
        // click the strip.
        if let Some(seed) = crate::dev_aid::aid("XRS_EXPLORE_TAB") {
            let seed = seed.to_string_lossy().to_ascii_lowercase();
            let index = seed.parse::<usize>().ok().unwrap_or_else(|| {
                ExploreTab::ALL
                    .iter()
                    .position(|tab| tab.label().to_ascii_lowercase() == seed)
                    .unwrap_or(0)
            });
            page.select_tab(index.min(ExploreTab::ALL.len() - 1), cx);
        }
        // `XRS_EXPLORE_SEARCH_FOCUS=1` focuses the pill for a screenshot of
        // its focused border and glyph: a run cannot click the field.
        if crate::dev_aid::value("XRS_EXPLORE_SEARCH_FOCUS")
            .as_deref()
            .map(str::trim)
            == Some("1")
        {
            page.focus_search = true;
        }
        // `XRS_EXPLORE_STATE=loading` or `error` pins the first tab in that
        // state for screenshots: the fixture call always answers, so a run
        // cannot make it hang or fail on its own.
        if !empty {
            match crate::dev_aid::value("XRS_EXPLORE_STATE").as_deref() {
                Some("loading") => page.tabs[0].loading = true,
                Some("error") => page.tabs[0].error = Some(String::from("fixture error")),
                _ => page.start_fetch(cx),
            }
        }
        page
    }

    /// Reloads everything when the session switches between fixtures and live
    /// data; profile updates within a session change nothing here.
    fn on_service_event(
        &mut self,
        _bus: Entity<ServiceEventBus>,
        event: &ServiceEvent,
        cx: &mut Context<'_, Self>,
    ) {
        if let ServiceEvent::TrendFeedback {
            name,
            applied: true,
        } = event
        {
            self.drop_trend(name, cx);
            return;
        }
        let ServiceEvent::Auth(state) = event else {
            return;
        };
        if matches!(**state, AuthState::Unknown | AuthState::LoggingIn) {
            return;
        }
        if self.source_live == Some(!service::use_fixtures(cx)) {
            return;
        }
        self.tabs = std::array::from_fn(|_| TabState::default());
        self.item_count = 0;
        self.start_fetch(cx);
    }

    /// Removes a trend the viewer has just given feedback on from every tab,
    /// the way x-web drops the entry from the timeline it came from.
    fn drop_trend(&mut self, name: &str, cx: &mut Context<'_, Self>) {
        let mut removed = false;
        for state in &mut self.tabs {
            let Some(timeline) = state.timeline.as_mut() else {
                continue;
            };
            let before = timeline.items.len();
            timeline.items.retain(|item| {
                !matches!(item, ExploreEntry::Trend(trend) if trend.name.eq_ignore_ascii_case(name))
            });
            removed |= timeline.items.len() != before;
        }
        if removed {
            self.selection = None;
            cx.notify();
        }
    }

    /// The `XRS_FIXTURE_STATE=empty` aid: give every tab an empty timeline, so a
    /// screenshot shows x-web's empty module on any of the five.
    fn empty_every_tab(&mut self) {
        for state in &mut self.tabs {
            state.timeline = Some(ExploreTimeline {
                items: Vec::new(),
                cursor_bottom: None,
            });
            state.loading = false;
            state.error = None;
        }
    }

    /// Retries the selected tab, which the retry row and the tab switch call.
    fn start_fetch(&mut self, cx: &mut Context<'_, Self>) {
        let ix = self.selected;
        self.fetch_first_page(ix, cx);
    }

    /// Runs a tab's first page, dropping stale answers via the request id.
    fn fetch_first_page(&mut self, ix: usize, cx: &mut Context<'_, Self>) {
        let Some(&tab) = ExploreTab::ALL.get(ix) else {
            return;
        };
        self.requests = self.requests.wrapping_add(1);
        let request = self.requests;
        self.source_live = Some(!service::use_fixtures(cx));
        if let Some(state) = self.tabs.get_mut(ix) {
            state.request = request;
            state.loading = true;
            state.error = None;
            state.loading_more = false;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let task = cx.update(|cx| service::fetch_explore(tab, None, cx));
            let fetched = task.await;
            if let Err(err) = this.update(cx, |page, cx| {
                page.apply_first_page(request, ix, fetched, cx);
            }) {
                debug!("explore page closed before its first page arrived: {err}");
            }
        })
        .detach();
    }

    /// Applies a finished first page when it is still the tab's newest request.
    fn apply_first_page(
        &mut self,
        request: u64,
        ix: usize,
        fetched: Result<ExploreTimeline, String>,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(state) = self.tabs.get_mut(ix) else {
            return;
        };
        if state.request != request {
            debug!("dropping a stale Explore page from request {request}");
            return;
        }
        state.loading = false;
        match fetched {
            Ok(mut timeline) => {
                // A trend the viewer gave feedback on stays gone across a
                // reload of the tab, as x-web's own dismissal does.
                timeline.items.retain(|item| {
                    !matches!(item, ExploreEntry::Trend(trend) if service::trend_store::hidden(&trend.name, cx))
                });
                state.timeline = Some(timeline);
            }
            Err(message) => state.error = Some(message),
        }
        cx.notify();
    }

    /// Loads the selected tab's next page when the list nears its end.
    fn load_more(&mut self, cx: &mut Context<'_, Self>) {
        let ix = self.selected;
        let Some(&tab) = ExploreTab::ALL.get(ix) else {
            return;
        };
        let Some(state) = self.tabs.get(ix) else {
            return;
        };
        if state.loading || state.loading_more || state.timeline.is_none() {
            return;
        }
        let Some(cursor) = state
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.cursor_bottom.clone())
        else {
            return;
        };
        self.requests = self.requests.wrapping_add(1);
        let request = self.requests;
        if let Some(state) = self.tabs.get_mut(ix) {
            state.request = request;
            state.loading_more = true;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let task = cx.update(|cx| service::fetch_explore(tab, Some(&cursor), cx));
            let fetched = task.await;
            if let Err(err) = this.update(cx, |page, cx| {
                page.apply_next_page(request, ix, fetched, cx);
            }) {
                debug!("explore page closed before its next page arrived: {err}");
            }
        })
        .detach();
    }

    /// Appends a finished page; a page that fails leaves the rows as they are.
    fn apply_next_page(
        &mut self,
        request: u64,
        ix: usize,
        fetched: Result<ExploreTimeline, String>,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(state) = self.tabs.get_mut(ix) else {
            return;
        };
        if state.request != request {
            return;
        }
        state.loading_more = false;
        match fetched {
            Ok(page) => {
                // A page that adds no rows (X answers later For You pages with
                // tweet modules this page does not draw) ends the tab instead of
                // asking for it again on every scroll.
                let empty = page.items.is_empty();
                match state.timeline.as_mut() {
                    Some(current) => {
                        current.items.extend(page.items);
                        current.cursor_bottom = page.cursor_bottom.filter(|_| !empty);
                    }
                    None => state.timeline = Some(page),
                }
            }
            Err(message) => warn!("the Explore page stopped paging: {message}"),
        }
        cx.notify();
    }

    /// Switches tabs, loading the tab the first time it is shown.
    fn select_tab(&mut self, ix: usize, cx: &mut Context<'_, Self>) {
        if ix >= TAB_COUNT || ix == self.selected {
            return;
        }
        self.selected = ix;
        // A new tab starts at the top of its own list, with nothing selected.
        self.item_count = 0;
        self.selection = None;
        cx.notify();
        let has_rows = self.tabs.get(ix).is_some_and(|state| {
            state.timeline.is_some() || state.loading || state.error.is_some()
        });
        if !has_rows {
            self.fetch_first_page(ix, cx);
        }
    }
}

impl ExplorePage {
    /// How many rows the list shows: the selected tab's items plus a footer.
    fn visible_rows(&self) -> usize {
        let Some(state) = self.tabs.get(self.selected) else {
            return 1;
        };
        let Some(timeline) = state.timeline.as_ref() else {
            return 1;
        };
        let rows = timeline.items.len();
        rows + usize::from(rows == 0 || state.loading_more || state.error.is_some())
    }

    /// The item indexes j/k steps through: the trend and story rows of the
    /// selected tab, in list order. Headings, dividers, the banner, accounts
    /// and post rows are skipped, so the selection always lands on something
    /// Enter can open.
    fn selection_rows(&self) -> Vec<usize> {
        let Some(timeline) = self
            .tabs
            .get(self.selected)
            .and_then(|state| state.timeline.as_ref())
        else {
            return Vec::new();
        };
        selectable_rows(timeline)
    }

    /// Moves the tab strip one tab left or right, clamped at either end: the
    /// Left/Right keys x-web binds on its strip.
    pub(crate) fn move_tab(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        let next = step_tab(self.selected, delta, TAB_COUNT);
        if next != self.selected {
            self.select_tab(next, cx);
            // The arrows land on the new tab's stop, so the ring follows and a
            // Tab from here leaves the strip for the panel's first row.
            self.pending_tab_focus = Some(next);
            cx.notify();
        }
    }

    /// Moves the selection one row forward or back, clamped at either end, and
    /// keeps the row on screen.
    /// Applies one of x-web's timeline scroll keys to the page's list.
    pub(crate) fn scroll_keys(&mut self, key: feeds::ScrollKey, cx: &mut Context<'_, Self>) {
        feeds::apply_scroll(&self.list, key);
        cx.notify();
    }

    pub(crate) fn move_selection(&mut self, forward: bool, cx: &mut Context<'_, Self>) {
        let rows = self.selection_rows();
        let delta = if forward { 1 } else { -1 };
        self.selection = step_selection(&rows, self.selection, delta);
        if let Some(ix) = self.selection {
            self.list.scroll_to_reveal_item(ix);
        }
        cx.notify();
    }

    /// Opens the selected row the way a click would: a trend or story searches
    /// for its topic.
    pub(crate) fn open_selected(&mut self, cx: &mut Context<'_, Self>) {
        let Some(ix) = self.selection else {
            return;
        };
        let entry = self
            .tabs
            .get(self.selected)
            .and_then(|state| state.timeline.as_ref())
            .and_then(|timeline| timeline.items.get(ix));
        match entry {
            Some(ExploreEntry::Trend(trend)) => {
                nav::navigate(cx, Route::Search(trend.search_query().to_owned()));
            }
            Some(ExploreEntry::Story(story)) => {
                nav::navigate(cx, Route::Search(story.title.clone()));
            }
            _ => {}
        }
    }

    /// The search row and the tab bar, both pinned above the list.
    ///
    /// A compact window already carries a settings gear in the shell top bar,
    /// so the page's own one would be a duplicate.
    #[expect(
        clippy::too_many_arguments,
        reason = "the header needs its palette, widths, focus, window and context"
    )]
    fn header(
        &self,
        pal: Pal,
        compact: bool,
        wide: bool,
        search_focused: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        // On x-web's phone layout the search box lives in the shell's top bar
        // and the page starts with its tab strip (ref-mobile-*-light.png); at
        // wider widths the page carries its own 60px search row.
        let mut header = div().flex().flex_col().flex_shrink_0().bg(pal.bg);
        if !compact {
            let show_back = explore_back(wide, nav::can_go_back(cx));
            header =
                header.child(self.search_bar(pal, compact, wide, search_focused, show_back, cx));
        }
        header
            .child(self.tab_bar(pal, compact, window, cx))
            .into_any_element()
    }

    /// The 44px search pill plus the settings gear, exactly x-web's header:
    /// a 24px left inset, a 496px pill in a 600px column, a 36px gap and the
    /// 36px gear button 8px from the right edge (explore.png). Narrower
    /// columns keep the 16px inset and 26px gap of explore-narrow.png.
    #[expect(
        clippy::too_many_arguments,
        clippy::fn_params_excessive_bools,
        reason = "the bar needs its palette, layout, focus and back flags and context"
    )]
    fn search_bar(
        &self,
        pal: Pal,
        compact: bool,
        wide: bool,
        search_focused: bool,
        show_back: bool,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        // x-web's focused search box turns its 1px border and its magnifier to
        // the accent and leaves the pill's surface where it was
        // (x-web measurements: "1px accent border").
        let (border, glyph) = pill_focus_colors(pal, search_focused);
        let mut bar = div()
            .h(size::SEARCH_HEADER())
            .flex()
            .items_center()
            .pl(space::LG());
        if wide {
            bar = bar
                .pl(size::EXPLORE_LEFT_INSET())
                .pr(size::EXPLORE_RIGHT_INSET())
                .gap(size::HEADER_GAP_WIDE());
        } else if compact {
            bar = bar.pr(space::LG());
        } else {
            // x-web's narrow desktop header keeps the same 8-row right inset
            // behind the gear (480px: pill 87..404, gear 436..472).
            bar = bar
                .pr(size::EXPLORE_RIGHT_INSET())
                .gap(size::HEADER_GAP_NARROW());
        }
        // A page reached from another page keeps x-web's back arrow before
        // the pill; the pill then flexes into the space it leaves.
        if show_back {
            bar = bar.child(back_cell(pal));
        }
        // x-web shows its clear cross while the focused field has text: a
        // 22px button whose right edge sits 14px from the pill's.
        let has_clear = search_focused && !self.search.read(cx).text().is_empty();
        let clear = search_clear_handler(cx);
        let pill = div()
            .h(size::SEARCH())
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .pr(if has_clear {
                tokens::search_pill::CLEAR_INSET()
            } else {
                space::SM()
            })
            .rounded(radius::PILL())
            .bg(pal.field_bg())
            .border_1()
            .border_color(border)
            .child(components::search_pill_leading(
                glyph,
                tokens::search_pill::HEADER_INSET(),
                tokens::search_pill::HEADER_TEXT(),
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.search.clone())
                    .into_any_element(),
            ))
            .when(has_clear, |el| {
                el.child(components::search_clear_button(
                    "explore-search-clear",
                    pal,
                    clear,
                ))
            });
        bar.child(pill)
            .when(!compact, |el| {
                el.child(
                    div()
                        .id("explore-settings")
                        .size(size::ACTION_TARGET_LARGE())
                        // x-web's 36px gear hangs 3 rows below the search
                        // pill's centre: in the live 1280 DOM the pill is
                        // 9.5..51.5 and the gear button 14.5..50.5, so its
                        // glyph lands at 24..41. Our header centres its
                        // children, and a 6px top margin moves the gear's
                        // centred box down the same 3 rows.
                        .mt(space::XS() + space::XXS())
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(radius::PILL())
                        .hover(move |style| style.bg(pal.hover))
                        .child(icon_el(Icon::Settings, pal.fg, icon_size::SM()))
                        // x-web opens these settings as a dialog over the
                        // page at desktop widths and as a page on mobile.
                        .on_click(|_, window, cx| {
                            if window.viewport_size().width > tokens::breakpoint::COMPACT {
                                crate::shell::explore_settings_sheet::open(cx);
                            } else {
                                nav::navigate(cx, Route::ExploreSettings);
                            }
                        }),
                )
            })
            .into_any_element()
    }
    /// The five content-sized tabs with the accent underline on the selection.
    fn tab_bar(
        &self,
        pal: Pal,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let labels: Vec<&'static str> = ExploreTab::ALL.iter().map(|tab| tab.label()).collect();
        let weak = cx.weak_entity();
        let select: SelectHandler = Rc::new(move |ix, _, cx| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, |page, cx| page.select_tab(ix, cx));
            }
        });
        growing_tabs(
            "explore-tabs",
            &labels,
            self.selected,
            if compact {
                size::EXPLORE_TABS_MOBILE()
            } else {
                size::EXPLORE_TABS()
            },
            &self.tab_focus,
            Some(&self.strip_scroll),
            window,
            select,
            pal,
        )
    }
    /// The row renderer for the selected tab.
    fn rows(
        pal: Pal,
        selection: Option<usize>,
        scores: bool,
        news_thumb: gpui::Pixels,
        scores_scroll: gpui::ScrollHandle,
        cx: &Context<'_, Self>,
    ) -> RowFn {
        let weak = cx.weak_entity();
        let retry = feeds::page_retry(&cx.entity(), ExplorePage::start_fetch);
        Rc::new(move |ix, window, cx| {
            let Some(page) = weak.upgrade() else {
                return div().into_any_element();
            };
            // The row is cloned out of the page before anything is rendered:
            // the user and trend cells need the app mutably for their focus
            // handles, which a live page borrow would not allow.
            let (entry, loading_more, score_focus) = {
                let page = page.read(cx);
                let Some(state) = page.tabs.get(page.selected) else {
                    return div().into_any_element();
                };
                if let Some(message) = state.error.as_deref() {
                    log::debug!("explore tab failed: {message}");
                    return status::error_state(status::ERROR_SENTENCE, Rc::clone(&retry), pal);
                }
                let Some(timeline) = state.timeline.as_ref() else {
                    return status::loading_state(pal);
                };
                (
                    timeline.items.get(ix).cloned(),
                    state.loading_more,
                    page.score_focus.clone(),
                )
            };
            let row = match entry {
                Some(ExploreEntry::Heading(text)) => heading_row(&text),
                Some(ExploreEntry::Story(story)) => {
                    story_row(ix, &story, pal, news_thumb, window, cx)
                }
                Some(ExploreEntry::Trend(trend)) => trend_cell(ix, &trend, pal, window, cx),
                Some(ExploreEntry::Banner(banner)) => banner_cell(ix, &banner, pal),
                // The carousel needs x-web's three cards to look like a
                // carousel; a narrower column drops it (explore-narrow.png),
                // which is also where X's own narrow payload leaves it out.
                Some(ExploreEntry::Scores(cards)) if scores => {
                    scores_shell(&cards, pal, &scores_scroll, &score_focus, window)
                }
                Some(ExploreEntry::Scores(_)) => div().into_any_element(),
                Some(ExploreEntry::Post(post)) => post_cell(ix, &post, pal, window, cx),
                Some(ExploreEntry::User(user)) => user_row(ix, &user, pal, window, cx),
                Some(ExploreEntry::ShowMore { label, link }) => {
                    show_more_row(ix, &label, link.as_deref(), pal)
                }
                Some(ExploreEntry::Divider) => section_divider(pal),
                None if loading_more => status::loading_state(pal),
                // An empty tab draws x-web's two-line empty module (31px
                // heading over its explanation), not a one-line message.
                None => common::empty_state(pal, EMPTY_TITLE, EMPTY_BODY),
            };
            if selection == Some(ix) {
                selection_ring(row, pal)
            } else {
                row
            }
        })
    }

    fn page_rows(
        &self,
        pal: Pal,
        scores: bool,
        news_thumb: gpui::Pixels,
        cx: &Context<'_, Self>,
    ) -> RowFn {
        Self::rows(
            pal,
            self.selection,
            scores,
            news_thumb,
            self.scores_scroll.clone(),
            cx,
        )
    }
}

/// Whether the Explore header shows its back arrow: x-web only draws it on a
/// desktop-width page reached from another page, never on a fresh start or a
/// deep link. The page-reached rule itself is the shared header's.
fn explore_back(wide: bool, can_go_back: bool) -> bool {
    wide && components::header::shows_back(can_go_back)
}

/// The header's back arrow: a 36px button pulled 7 rows into the inset with
/// x-web's 13-row gap before the pill (the pill keeps its width minus 56).
fn back_cell(pal: Pal) -> AnyElement {
    div()
        .id("explore-back")
        .size(size::ACTION_TARGET_LARGE())
        .ml(size::EXPLORE_BACK_PULL())
        // The header row's own gap already spaces the pill and the gear; the
        // back cell takes the difference out of its right side so the gap
        // lands on x-web's 13.
        .mr(size::EXPLORE_BACK_GAP() - size::HEADER_GAP_WIDE())
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(pal.hover))
        .on_click(|_, _, cx| nav::navigate(cx, Route::Back))
        .child(icon_el(Icon::ArrowLeft, pal.fg, icon_size::SM()))
        .into_any_element()
}

/// The Explore pill's border and magnifier colours: the accent pair while the
/// field holds focus, else the field's hairline and the secondary glyph.
/// The clear cross's click: empties the Explore field, which puts the empty
/// field's suggestions back.
fn search_clear_handler(cx: &mut Context<'_, ExplorePage>) -> ClickHandler {
    let weak = cx.entity().downgrade();
    Rc::new(move |window, cx| {
        if let Some(page) = weak.upgrade() {
            page.update(cx, |page, cx| {
                page.search.update(cx, |input, cx| input.clear(window, cx));
            });
        }
    })
}

fn pill_focus_colors(pal: Pal, focused: bool) -> (Rgba, Rgba) {
    if focused {
        (pal.accent, pal.accent)
    } else {
        (pal.field_border(), pal.fg_secondary)
    }
}

impl ExplorePage {
    /// `XRS_FOCUS_TAB=<n>` focuses that tab on the first frame: a run without
    /// synthetic input cannot click it.
    fn focus_requested_tab(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        // The `XRS_FOCUS_TAB` aid and the Left/Right keys both land the
        // keyboard on a tab's roving stop, so Tab then leaves for the panel.
        if let Some(index) = self.focus_tab.take().or(self.pending_tab_focus.take()) {
            // Only the selected tab keeps the strip's roving stop, so the aid
            // selects the tab it names before focusing it.
            if index != self.selected {
                self.select_tab(index, cx);
            }
            if let Some(handle) = self.tab_focus.get(index) {
                crate::ui::focus_visible::note_keyboard();
                handle.focus(window, cx);
            }
        }
    }

    /// x-web's `ScrollSnap` strip scrolls the selected tab into view; the
    /// offset only moves when the selection does, so a manual scroll stays put
    /// until the next selection.
    fn sync_strip_scroll(&mut self) {
        if self.strip_selected != self.selected {
            self.strip_scroll.scroll_to_item(self.selected);
            self.strip_selected = self.selected;
        }
    }
}

impl Render for ExplorePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        // The page takes keyboard focus once, so j/k and Enter reach it
        // while a text field still receives letters when focused.
        if !self.grabbed_focus {
            self.grabbed_focus = true;
            self.focus.focus(window, cx);
        }
        let pal = theme::pal(cx);
        if self.focus_search {
            self.focus_search = false;
            self.search.update(cx, |input, cx| input.focus(window, cx));
        }
        self.focus_requested_tab(window, cx);
        let compact = window.viewport_size().width < tokens::breakpoint::COMPACT;
        // The column x-web gives Explore in this window, which sizes both the
        // scores carousel's room and the search header's insets.
        let viewport = f32::from(window.viewport_size().width);
        let column = if compact {
            viewport
        } else {
            viewport - f32::from(size::RAIL_COLLAPSED()) - f32::from(size::RAIL_GAP())
        };
        let scores = column >= f32::from(size::SCORES_MIN_COLUMN());
        let wide = column >= f32::from(size::TIMELINE());
        // x-web's desktop CSS below 500px shrinks the story thumbnail to 76.
        let news_thumb = if viewport < f32::from(tokens::breakpoint::NEWS_THUMB_NARROW_BELOW) {
            size::NEWS_THUMB_NARROW()
        } else {
            size::NEWS_THUMB()
        };
        self.sync_strip_scroll();
        let search_focused = self.search.read(cx).is_focused(window);
        let header = self.header(pal, compact, wide, search_focused, window, cx);
        let rows = self.page_rows(pal, scores, news_thumb, cx);
        let count = self.visible_rows();
        if count != self.item_count {
            self.list.reset(count);
            self.item_count = count;
        }
        let weak = cx.weak_entity();
        self.list.set_scroll_handler(move |event, _, cx| {
            if event.visible_range.end.saturating_add(LOAD_MORE_MARGIN) >= event.count
                && let Some(page) = weak.upgrade()
            {
                page.update(cx, ExplorePage::load_more);
            }
        });
        crate::ui::focus::attach_list(cx, self.list.clone(), 0);
        // The discovery column follows this list's scroll, as on Home.
        feeds::note_page_scroll(&self.list, cx);
        let list = list(self.list.clone(), move |ix, window, cx| {
            rows(ix, window, cx)
        })
        .size_full();
        let body = div().flex_1().overflow_hidden().child(list);
        // The recent-search dropdown hangs under the pill, over the tabs and
        // the rows, so it is a sibling painted last.
        // The dropdown takes the pill's own box: the same left inset the
        // search bar uses, and on the right the bar's padding, the gap and
        // the settings button, so the two line up at every width.
        let (left, right) = if wide {
            (
                space::XXL(),
                space::SM() + size::HEADER_GAP_WIDE() + size::ACTION_TARGET_LARGE(),
            )
        } else if compact {
            (space::LG(), space::LG())
        } else {
            (
                space::LG(),
                size::HEADER_GAP_NARROW() + size::ACTION_TARGET_LARGE(),
            )
        };
        div()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .child(common::page(pal, header, body.into_any_element()))
            .child(components::search_suggest::panel_at(
                size::SEARCH_HEADER() + space::XS(),
                left,
                right,
                self.suggest.clone(),
            ))
            // The page scrollbar rides over the column at the window's right
            // edge, the same overlay Home draws (x-web's bar is the browser's).
            .when_some(
                crate::ui::pages::scrollbar::overlay(&self.list, window, cx),
                ParentElement::child,
            )
    }
}

/// The "Global Trending" hero card at the top of the Trending tab: artwork,
/// the two labels and the outlined action pill, all on the artwork.
fn banner_cell(ix: usize, banner: &TrendingBanner, pal: Pal) -> AnyElement {
    div()
        .id(("explore-banner", ix))
        .w_full()
        // x-web insets the card 8px from the column and pads its text 16px
        // (explore-trending.png: card 198..780 in a 189..788 column).
        .px(space::SM())
        .py(space::LG())
        .child(
            div()
                .relative()
                .w_full()
                .h(size::TRENDING_CARD())
                .rounded(radius::CARD())
                .overflow_hidden()
                .bg(pal.bg_tertiary)
                .when_some(
                    crate::data::models::image_url_allowed(&banner.image),
                    |el, url| {
                        // The artwork is clipped to the card's 16px corner,
                        // like x-web's rounded hero.
                        el.child(
                            img(String::from(url))
                                .absolute()
                                .inset_0()
                                .size_full()
                                .rounded(radius::CARD())
                                .object_fit(ObjectFit::Cover),
                        )
                    },
                )
                .child(
                    div()
                        .relative()
                        .size_full()
                        .flex()
                        .flex_col()
                        .justify_center()
                        // The card's copy sits a hair below the centre line
                        // x-web draws: its title ink starts 24px under the
                        // card's top edge, ours 23px without this nudge.
                        .pt(space::XXS())
                        .gap(space::XXS())
                        .px(space::LG())
                        .child(
                            div()
                                .with_text(type_scale::BODY_LARGE())
                                .font_weight(weight::BOLD)
                                .text_color(tokens::color::ON_ACCENT)
                                .child(banner.title.clone()),
                        )
                        .child(
                            div()
                                .with_text(type_scale::BODY())
                                .text_color(tokens::color::ON_ACCENT)
                                .child(banner.subtitle.clone()),
                        )
                        // The pill hugs its label: x-web draws it 76x38 under
                        // the subtitle, not across the card.
                        .child(
                            div().flex().child(
                                div()
                                    .mt(space::LG())
                                    .h(size::BANNER_BUTTON())
                                    .px(space::LG())
                                    .flex()
                                    .items_center()
                                    .rounded(radius::PILL())
                                    .border_1()
                                    .border_color(tokens::color::ON_ACCENT)
                                    .child(
                                        div()
                                            .with_text(type_scale::BODY())
                                            .font_weight(weight::BOLD)
                                            .text_color(tokens::color::ON_ACCENT)
                                            .child(banner.action.clone()),
                                    ),
                            ),
                        ),
                ),
        )
        .into_any_element()
}

/// The hairline X draws where one cell kind meets another: its 9px spacer cell
/// with a 1px line through the middle.
fn section_divider(pal: Pal) -> AnyElement {
    div()
        .w_full()
        .h(size::SECTION_GAP())
        .flex()
        .flex_col()
        .justify_center()
        .child(div().w_full().h(size::HAIRLINE()).bg(pal.divider))
        .into_any_element()
}

/// The accent "Show more" row a module ends with; the account module links to
/// the people-discovery page behind the rail's Follow destination.
fn show_more_row(ix: usize, label: &str, link: Option<&str>, pal: Pal) -> AnyElement {
    let label = label.to_owned();
    let route = footer_route(link);
    div()
        .id(("explore-show-more", ix))
        .w_full()
        .px(space::LG())
        // x-web's module footer cell is 52px (Explore DOM: 20px line + 16
        // above and below).
        .py(space::LG())
        .with_text(type_scale::BODY())
        .font_weight(weight::BOLD)
        .text_color(pal.accent)
        // x-web's "Show more" footer is a row link and takes the 3% row wash
        // (live probe reads rgba(0,0,0,0.03) in light).
        .hover(move |style| style.bg(pal.row_hover))
        .on_click(move |_, _, cx| nav::navigate(cx, route.clone()))
        .child(label)
        .into_any_element()
}

/// Where a module footer goes. X's only Explore module footer is the
/// Who-to-follow one, whose landing link is `twitter://connect_people` (the
/// Follow page, dom/explore-foryou.html); the stories and posts modules carry
/// no footer, so Today's News shows no "Show more". A footer that named
/// another Explore destination stays on Explore: its timeline lives on this
/// page's own tabs, not on a route of its own.
fn footer_route(link: Option<&str>) -> Route {
    match link {
        Some(link) if link.contains("connect_people") => Route::Follow,
        _ => Route::Explore,
    }
}

/// One "Who to follow" account row: the shared user cell, with the follow
/// pill and a profile route, both reading the service follow store so a
/// change made on any page shows here too.
fn user_row(ix: usize, user: &User, pal: Pal, window: &Window, cx: &mut App) -> AnyElement {
    let shown = service::follow_store::render(user, cx);
    let screen_name = shown.screen_name.clone();
    let open: ClickHandler = Rc::new(move |_, cx| {
        nav::navigate(cx, Route::Profile(screen_name.clone()));
    });
    let follow = follow_handler(&shown);
    user_cell(
        ("explore-user", ix),
        &shown,
        false,
        false,
        open,
        follow,
        pal,
        ix,
        window,
        cx,
    )
}

/// One "Posts for you" row, drawn by the shared post row and wired to the
/// service store so its toggles agree with every other view.
fn post_cell(ix: usize, post: &Post, pal: Pal, window: &Window, cx: &mut App) -> AnyElement {
    let shown = service::store::render(post, cx);
    // The row's own position orders its six action stops, so Tab walks from a
    // trend row into the post rows below it in page order.
    post_row_at(
        &shown,
        pal,
        feeds::post_action_handler(post.clone()),
        ix,
        false,
        window,
        cx,
    )
}

/// A section heading X prints above a module ("Today's News").
fn heading_row(text: &str) -> AnyElement {
    div()
        .w_full()
        .px(space::LG())
        .py(space::MD())
        .child(
            div()
                .with_text(type_scale::TITLE())
                .font_weight(weight::HEAVY)
                .child(text.to_owned()),
        )
        .into_any_element()
}

/// x-web's story row gap between the headline and the meta line: 6 at the
/// wide desktop sizes, 10 on its below-500 layout (where the thumbnail is 76).
fn story_meta_gap(thumb: gpui::Pixels) -> gpui::Pixels {
    if thumb < size::NEWS_THUMB() {
        space::XS() + space::XXS() + space::XS()
    } else {
        space::XS() + space::XXS()
    }
}

/// One "Today's News" row: title, facepile plus meta line, and the thumbnail.
///
/// The phone layout keeps x-web's 80px thumbnail: its mobile page is 80x80 at
/// a 104px pitch (ref-mobile-news-*.png). The 76px thumbnail belongs to x-web's
/// *desktop* CSS below 500px, which this client never paints (that width is
/// the phone layout now).
fn story_row(
    ix: usize,
    story: &NewsStory,
    pal: Pal,
    thumb: gpui::Pixels,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let query = story.title.clone();
    let open: ClickHandler = Rc::new(move |_, cx| nav::navigate(cx, Route::Search(query.clone())));
    // The story rows take the trend rows' keyboard rule: a tab stop per row
    // (slot 0) whose Enter or Space opens the row's search.
    let focus = crate::ui::focus::handle(
        cx,
        &format!("explore-story-{ix}"),
        crate::ui::focus::row_index(ix, 0),
    );
    let key_open = Rc::clone(&open);
    let forced = row_state::forced();
    components::track_focus_ring(
        div()
        .id(("explore-story", ix))
        .w_full()
        .flex()
        .items_start()
        .gap(space::MD())
        .px(space::LG())
        .py(space::MD())
        // x-web's row is 74px before its (80px) thumbnail is taller than the
        // text, so a story without artwork keeps that height.
        .min_h(size::NEWS_ROW())
        // x-web's story row is a link that paints the 3% row wash, not the
        // 10% button hover (live probe reads rgba(0,0,0,0.03) in light), and
        // deepens to the held row's 12% wash like the trend rows.
        .hover(move |style| style.bg(row_state::fill(pal, RowState::Hover)))
        .active(move |style| style.bg(row_state::fill(pal, RowState::Pressed)))
        .when_some(forced, |el, state| el.bg(row_state::fill(pal, state)))
        .on_click(move |_, window, app| open(window, app))
        .child(
            // x-web centres the headline and meta line in the row's 80px
            // content box, so a story with a one-line headline keeps its block
            // centred against the thumbnail (r20 probe: the text column is a
            // flex column with justify-content: center).
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                // The row's line box is the 80px thumbnail; stretching to it is
                // what lets the block centre against the picture.
                .self_stretch()
                .justify_center()
                // x-web leaves 4px under the headline and 2px above its meta
                // row (the served DOM's title margin-bottom 4 and meta
                // margin-top 2), so the gap is 6; at 4 the meta band sat 2
                // rows high. Its below-500 page leaves 10: the 480 row's
                // closing divider lands on 643 and the trends on 663 with the
                // larger gap, while the extra 4 hides under the 80px
                // thumbnail at wider widths, so the 1280/1100 landing does
                // not move.
                .gap(story_meta_gap(thumb))
                .child(
                    div()
                        .with_text(type_scale::STORY_TITLE())
                        .font_weight(weight::BOLD)
                        .line_clamp(TITLE_LINES)
                        .text_ellipsis()
                        .child(story.title.clone()),
                )
                .child(story_meta(story, pal)),
        )
        .when_some(
            story
                .thumbnail
                .as_deref()
                .and_then(crate::data::models::image_url_allowed),
            |el, url| {
                el.child(
                    img(String::from(url))
                        .flex_shrink_0()
                        .size(thumb)
                        .rounded(radius::THUMB())
                        .object_fit(ObjectFit::Cover),
                )
            },
        )
        // A keyboard-focused story row opens its search on Enter or Space,
        // like the trend rows, and stops the key so the page's Enter binding
        // does not also open its j/k selection.
        .on_key_down(move |event, window, app| {
            if components::activates(&event.keystroke.key) {
                key_open(window, app);
                app.stop_propagation();
            }
        }),
        Some(&focus),
        window,
        pal,
    )
    .into_any_element()
}

/// The stacked faces and X's meta line under a story title.
fn story_meta(story: &NewsStory, pal: Pal) -> AnyElement {
    let mut row = div().flex().items_center().gap(space::SM()).min_w_0();
    if !story.avatars.is_empty() {
        row = row.child(facepile(&story.avatars, pal));
    }
    row.child(
        div()
            .min_w_0()
            .truncate()
            .with_text(type_scale::CAPTION())
            .text_color(pal.fg_secondary)
            .child(story.context.clone()),
    )
    .into_any_element()
}

/// Three overlapping 20px avatars, each ringed in the page colour like x-web.
fn facepile(avatars: &[String], pal: Pal) -> AnyElement {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .children(
            avatars
                .iter()
                .filter(|url| crate::data::models::image_url_allowed(url).is_some())
                .take(FACEPILE_LIMIT)
                .enumerate()
                .map(|(ix, url)| {
                    div()
                        .size(avatar_size::FACE())
                        .rounded(radius::PILL())
                        .border_2()
                        .border_color(pal.bg)
                        .overflow_hidden()
                        .when(ix > 0, |el| el.ml(space::AVATAR_OVERLAP()))
                        .child(
                            img(url.clone())
                                .size_full()
                                .rounded(radius::PILL())
                                .object_fit(ObjectFit::Cover),
                        )
                }),
        )
        .into_any_element()
}

/// How many card outlines the score carousel's shell draws: enough to fill a
/// 600px column and be clipped at its edge like x-web's horizontal scroller.
const SCORE_SHELL_CARDS: usize = 4;

/// The score carousel's static shell. X keeps the cards in the frame's opaque
/// Jetfuel payload (see `parse.rs`), so the page draws the module chrome where
/// the frame sits: the "Sports" heading, then a clipped row of x-web's 168x120
/// cards (12 apart, a 24 corner, inset 8) and the divider under them.
fn scores_shell(
    cards: &[ScoreCard],
    pal: Pal,
    scroll: &gpui::ScrollHandle,
    score_focus: &[FocusHandle],
    window: &Window,
) -> AnyElement {
    // A live page carries no cards (the frame is binary), so it draws x-web's
    // empty shells; the fixture Sports tab fills them in as score cards.
    let mut row: Vec<AnyElement> = Vec::new();
    if cards.is_empty() {
        for ix in 0..SCORE_SHELL_CARDS {
            row.push(empty_score_card(ix, pal));
        }
    } else {
        let navigation = ScoreCardNavigation {
            focus: score_focus.iter().take(cards.len()).cloned().collect(),
            scroll: scroll.clone(),
        };
        for (ix, card) in cards.iter().enumerate() {
            row.push(score_card(
                ix,
                card,
                pal,
                score_focus.get(ix).cloned(),
                navigation.clone(),
                window,
            ));
        }
    }
    let card_count = if cards.is_empty() {
        SCORE_SHELL_CARDS
    } else {
        cards.len()
    };
    let content_width = size::SCORE_CARD() * card_count as f32
        + size::SCORE_GAP() * card_count.saturating_sub(1) as f32
        + size::SCORE_INSET() * 2.0;
    let should_scroll =
        score_scroll_offset(-content_width, content_width, scroll.bounds().size.width)
            < gpui::Pixels::ZERO;
    let carousel = div()
        .id("explore-scores-carousel")
        .w_full()
        .pt(size::SCORE_PAD_TOP())
        .pb(size::SCORE_PAD_BOTTOM())
        .flex()
        .items_start()
        .gap(size::SCORE_GAP())
        .px(size::SCORE_INSET())
        .children(row);
    let carousel = if should_scroll {
        carousel.overflow_x_scroll().track_scroll(scroll)
    } else {
        carousel.overflow_hidden()
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .child(heading_row("Sports"))
        .child(carousel)
        .into_any_element()
}

fn score_focus_handles(cx: &App) -> Vec<FocusHandle> {
    (0..SCORE_FOCUS_CAPACITY)
        .map(|ix| components::tab_stop(cx, SCORE_STOP_BASE + ix.cast_signed()))
        .collect()
}

fn focus_tab_aid() -> Option<usize> {
    crate::dev_aid::value("XRS_FOCUS_TAB")
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|index| *index < TAB_COUNT)
}

/// Clamps an x offset to the horizontal card content's scrollable range.
fn score_scroll_offset(
    offset: gpui::Pixels,
    content: gpui::Pixels,
    viewport: gpui::Pixels,
) -> gpui::Pixels {
    let maximum = (content - viewport).max(gpui::Pixels::ZERO);
    offset.clamp(-maximum, gpui::Pixels::ZERO)
}

/// x-web's card box: 168x120, a 24px corner, a filled and shadowed surface
/// with no border (live DOM: white in Light, rgb(20,20,20) in lights-out).
fn empty_score_card(ix: usize, pal: Pal) -> AnyElement {
    div()
        .id(("explore-scores-shell", ix))
        .flex_shrink_0()
        .w(size::SCORE_CARD())
        .h(size::SCORE_CARD_HEIGHT())
        .rounded(radius::SCORE())
        .bg(pal.card_bg())
        .shadow(score_card_shadow())
        .into_any_element()
}

/// One filled score card: x-web's status line over two team rows, each a flag,
/// the abbreviation and (once the game has a score) the goals flush right.
fn score_card(
    ix: usize,
    card: &ScoreCard,
    pal: Pal,
    focus: Option<FocusHandle>,
    navigation: ScoreCardNavigation,
    window: &Window,
) -> AnyElement {
    let link = score_card_link(&card.id);
    let (status, clock) =
        score_card_header(&card.status, card.time.as_deref(), card.clock.as_deref());
    let show_focus_ring = focus
        .as_ref()
        .is_some_and(|focus| focus.is_focused(window) && crate::ui::focus_visible::ring_paints());
    let teams = card.teams.iter().take(2).enumerate().fold(
        div().flex().flex_col().gap(space::SM()),
        |rows, (team_ix, team)| rows.child(score_team_row(ix, team_ix, team)),
    );
    div()
        .id(("explore-score-card", ix))
        .flex_shrink_0()
        .w(size::SCORE_CARD())
        .h(size::SCORE_CARD_HEIGHT())
        .rounded(radius::SCORE())
        .bg(pal.card_bg())
        .shadow(score_card_shadow())
        .flex()
        .flex_col()
        .px(space::LG())
        .pt(space::LG())
        .pb(space::LG())
        // x-web's header line sits 16 rows into the card and the team rows
        // start 54.5 in (live DOM at 1280).
        .gap(space::XL())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .with_text(type_scale::SCORE_STATUS())
                        .text_color(pal.fg)
                        .child(status),
                )
                .when_some(clock, |el, clock| {
                    el.child(
                        div()
                            .with_text(type_scale::SCORE_STATUS())
                            .text_color(pal.fg)
                            .child(clock),
                    )
                }),
        )
        .child(teams)
        .when_some(focus, |el, focus| {
            let el = el.track_focus(&focus);
            let el = if show_focus_ring {
                el.child(components::focus_outline_shaped(pal, gpui::px(0.0)))
            } else {
                el
            };
            el.on_key_down(score_card_keyboard_handler(ix, navigation, link))
        })
        .into_any_element()
}

/// x-web keeps the match state at the left and the kickoff time or live clock
/// at the right; completed games have no clock.
fn score_card_header(
    status: &str,
    time: Option<&str>,
    clock: Option<&str>,
) -> (String, Option<String>) {
    if status.eq_ignore_ascii_case("final") || status.eq_ignore_ascii_case("finished") {
        (String::from("Final"), None)
    } else if status.eq_ignore_ascii_case("live") || status.eq_ignore_ascii_case("in progress") {
        (String::from("Live"), clock.or(time).map(str::to_owned))
    } else {
        (status.to_owned(), time.map(str::to_owned))
    }
}

fn score_team_row(ix: usize, team_ix: usize, team: &crate::data::models::ScoreTeam) -> AnyElement {
    div()
        .id(("explore-score-team", ix * 2 + team_ix))
        .h(space::XL())
        .flex()
        .items_center()
        .gap(space::SM())
        .when_some(score_crest(team.logo.as_deref()), |el, logo| {
            el.child(
                img(logo)
                    .flex_shrink_0()
                    .w(size::SCORE_LOGO())
                    .h(size::SCORE_LOGO_HEIGHT())
                    .object_fit(ObjectFit::Contain),
            )
        })
        .child(
            div()
                .flex_shrink_0()
                .with_text(type_scale::BODY())
                .font_weight(weight::MEDIUM)
                .child(crate::ui::text::display(&team.name)),
        )
        .child(div().flex_1())
        .when_some(score_text(team.score), |el, score| {
            el.child(
                div()
                    .with_text(type_scale::BODY())
                    .font_weight(weight::MEDIUM)
                    .child(score),
            )
        })
        .into_any_element()
}

#[derive(Clone)]
struct ScoreCardNavigation {
    focus: Vec<FocusHandle>,
    scroll: gpui::ScrollHandle,
}

fn score_card_keyboard_handler(
    ix: usize,
    navigation: ScoreCardNavigation,
    link: Option<String>,
) -> impl Fn(&gpui::KeyDownEvent, &mut Window, &mut App) + 'static {
    move |event, window, app| {
        let key = event.keystroke.key.as_str();
        if key == "left" || key == "right" {
            app.stop_propagation();
            let delta = if key == "right" { 1 } else { -1 };
            if let Some(next) = score_card_step(ix, delta, navigation.focus.len()) {
                navigation.scroll.scroll_to_item(next);
                if let Some(handle) = navigation.focus.get(next) {
                    handle.focus(window, app);
                }
            }
        } else if key == "enter" {
            app.stop_propagation();
            if let Some(url) = link.as_deref() {
                nav::navigate(app, Route::WebPage(url.to_owned()));
            }
        }
    }
}

/// The sports event route x-web builds from the Jetfuel match id.
fn score_card_link(id: &str) -> Option<String> {
    (!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| format!("https://x.com/i/events/{id}"))
}

/// The carousel's Left/Right walk stops at its first and last card.
fn score_card_step(selected: usize, delta: isize, len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(
        (selected.cast_signed() + delta)
            .clamp(0, len.cast_signed() - 1)
            .cast_unsigned(),
    )
}

/// The available x-web bundle maps missing score values but contains no
/// score-card renderer or placeholder copy. Keep absent values blank.
fn score_text(score: Option<i64>) -> Option<String> {
    score.map(|score| score.to_string())
}

/// An absent crest stays absent; no neutral-crest asset or fallback is present
/// in the local bundle copies.
fn score_crest(logo: Option<&str>) -> Option<String> {
    logo.and_then(crate::data::models::image_url_allowed)
        .map(str::to_owned)
}

/// x-web's score-card shadow: two soft 10% black layers (live DOM:
/// `0 4px 6px -1px` and `0 2px 4px -2px`).
fn score_card_shadow() -> Vec<gpui::BoxShadow> {
    vec![
        gpui::BoxShadow::new(
            gpui::px(0.0),
            shadow::CARD_SHADOW_OFFSET(),
            shadow::CARD_SHADOW_COLOR.into(),
        )
        .blur_radius(shadow::CARD_SHADOW_BLUR())
        .spread_radius(shadow::CARD_SHADOW_SPREAD()),
        gpui::BoxShadow::new(
            gpui::px(0.0),
            shadow::CARD_SHADOW_CONTACT_OFFSET(),
            shadow::CARD_SHADOW_COLOR.into(),
        )
        .blur_radius(shadow::CARD_SHADOW_CONTACT_BLUR())
        .spread_radius(shadow::CARD_SHADOW_CONTACT_SPREAD()),
    ]
}

/// One trend row. X draws no hairline between trend rows; the ranked rows of
/// the Trending tab are 66px tall against the unranked "For You" rows' 62px
/// (explore-trending.png and the Explore DOM's cell offsets).
fn trend_cell(ix: usize, trend: &Trend, pal: Pal, window: &Window, cx: &mut App) -> AnyElement {
    let open = trend_open(trend);
    let size = if trend.rank > 0 {
        TrendRowSize::Ranked
    } else {
        TrendRowSize::Compact
    };
    div()
        .id(("explore-trend", ix))
        .w_full()
        .child(trend_row(
            ("explore-trend-row", ix),
            trend,
            size,
            open,
            pal,
            ix,
            window,
            cx,
        ))
        .into_any_element()
}

/// A handler that opens a trend's own search, the same route the sidebar's
/// card opens (see `trend_row::trend_route`).
fn trend_open(trend: &Trend) -> ClickHandler {
    let route = trend_route(trend);
    Rc::new(move |_, cx| nav::navigate(cx, route.clone()))
}

/// The item indexes j/k can land on: the trend and story rows, in list order.
fn selectable_rows(timeline: &ExploreTimeline) -> Vec<usize> {
    timeline
        .items
        .iter()
        .enumerate()
        .filter(|(_, entry)| matches!(entry, ExploreEntry::Trend(_) | ExploreEntry::Story(_)))
        .map(|(ix, _)| ix)
        .collect()
}

/// The tab `delta` steps from `selected`, clamped at the strip's ends: x-web's
/// arrow keys stop at the first and last tab instead of wrapping.
fn step_tab(selected: usize, delta: isize, len: usize) -> usize {
    components::tabs::step_clamped(selected, delta, len)
}

/// The selection after j/k: `delta` steps from the row holding `current`,
/// stopping at either end. With nothing selected, forward starts at the first
/// selectable row and back at the last.
fn step_selection(rows: &[usize], current: Option<usize>, delta: isize) -> Option<usize> {
    let last = rows.len().checked_sub(1)?;
    let start = if delta > 0 { 0 } else { last };
    let at = current
        .and_then(|current| rows.iter().position(|row| *row == current))
        .map_or(start, |at| {
            (at.cast_signed() + delta)
                .clamp(0, last.cast_signed())
                .cast_unsigned()
        });
    rows.get(at).copied()
}

/// The j/k selection ring: chrome's focus outline, drawn just outside the row
/// the way Tab draws it, in the row's own square shape. It lives in a relative
/// wrapper so selecting a row never changes the list's metrics.
fn selection_ring(row: AnyElement, pal: Pal) -> AnyElement {
    div()
        .relative()
        .w_full()
        .child(row)
        .child(components::focus_outline_shaped(pal, gpui::px(0.0)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        TAB_COUNT, TAB_STOP_BASE, explore_back, footer_route, pill_focus_colors, score_card_header,
        score_card_link, score_card_step, score_crest, score_scroll_offset, score_text,
        selectable_rows, step_selection, step_tab, story_meta_gap,
    };
    use crate::data::{ExploreEntry, ExploreTab, ExploreTimeline, NewsStory, Trend};
    use crate::ui::theme::Pal;

    #[test]
    fn anonymized_score_headers_show_live_clock_and_hide_final_clock() {
        assert_eq!(
            score_card_header("Live", None, Some("72:15")),
            (String::from("Live"), Some(String::from("72:15")))
        );
        assert_eq!(
            score_card_header("Final", Some("9:00 PM"), Some("FT")),
            (String::from("Final"), None)
        );
        assert_eq!(
            score_card_header("Today", Some("8:30 PM"), None),
            (String::from("Today"), Some(String::from("8:30 PM")))
        );
    }

    #[test]
    fn the_strip_sits_below_the_panel_so_tab_enters_its_first_row() {
        use crate::ui::focus::{ROW_BASE, row_index};
        // The strip's stops are TAB_STOP_BASE..+TAB_COUNT and only the selected
        // tab keeps one (x-web's roving tabindex), so a Tab from it leaves the
        // strip for the panel's first row stop, which sits in ROW_BASE's band.
        assert!(
            std::hint::black_box(TAB_STOP_BASE + TAB_COUNT.cast_signed())
                <= std::hint::black_box(ROW_BASE)
        );
        assert!(
            std::hint::black_box(TAB_STOP_BASE + TAB_COUNT.cast_signed() - 1)
                < std::hint::black_box(row_index(0, 0))
        );
    }

    #[test]
    fn story_rows_share_the_trend_rows_stop_and_key_rule() {
        // Both row kinds take stop 0 of their own row and activate on Enter or
        // Space, so the caret's slot 1 follows each row and Tab walks a tab's
        // rows top to bottom whichever kind it holds.
        for row in 0..4 {
            assert_eq!(
                crate::ui::focus::row_index(row, 0) + 1,
                crate::ui::focus::row_index(row, 1)
            );
        }
        use crate::ui::components::activates;
        assert!(activates("enter"));
        assert!(activates("space"));
        assert!(!activates("tab"));
    }

    #[test]
    fn the_story_meta_gap_widens_on_the_narrow_thumbnail_layout() {
        use crate::ui::tokens::size;
        use gpui::px;
        // 1280/1100 rows keep x-web's 6 (the served DOM's 4 + 2 margins).
        assert_eq!(story_meta_gap(size::NEWS_THUMB()), px(6.0));
        // Below 500 the row leaves 10, which puts the closing divider on 643.
        assert_eq!(story_meta_gap(size::NEWS_THUMB_NARROW()), px(10.0));
    }

    #[test]
    fn the_score_carousel_offset_stays_inside_its_scroll_range() {
        use crate::ui::tokens::size;
        use gpui::px;
        let content =
            size::SCORE_CARD() * 3.0 + size::SCORE_GAP() * 2.0 + size::SCORE_INSET() * 2.0;
        // At 480px, the 412px desktop column has 132px of carousel travel.
        assert_eq!(
            score_scroll_offset(px(-200.0), content, px(412.0)),
            px(-132.0)
        );
        assert_eq!(
            score_scroll_offset(px(-40.0), content, px(412.0)),
            px(-40.0)
        );
        assert_eq!(score_scroll_offset(px(24.0), content, px(412.0)), px(0.0));
        // A 600px desktop column fits these three cards and cannot scroll.
        assert_eq!(score_scroll_offset(px(-40.0), content, px(600.0)), px(0.0));
    }

    #[test]
    fn missing_score_and_crest_fields_stay_blank() {
        assert_eq!(score_text(Some(2)), Some(String::from("2")));
        assert_eq!(score_text(None), None);
        assert_eq!(
            score_crest(Some("https://pbs.twimg.com/crest.png")),
            Some(String::from("https://pbs.twimg.com/crest.png"))
        );
        assert_eq!(
            score_crest(Some("https://example.com/crest.png")),
            None,
            "a crest off X's hosts is dropped"
        );
        assert_eq!(score_crest(None), None);
        assert_eq!(score_crest(Some("")), None);
    }

    #[test]
    fn score_cards_walk_and_open_their_event_links() {
        assert_eq!(score_card_step(0, -1, 4), Some(0));
        assert_eq!(score_card_step(0, 1, 4), Some(1));
        assert_eq!(score_card_step(3, 1, 4), Some(3));
        assert_eq!(score_card_step(3, -1, 4), Some(2));
        assert_eq!(score_card_step(0, 1, 0), None);
        assert_eq!(
            score_card_link("1830000000000000001").as_deref(),
            Some("https://x.com/i/events/1830000000000000001")
        );
        assert_eq!(score_card_link(""), None);
        assert_eq!(score_card_link("not-an-event"), None);
    }

    #[test]
    fn the_back_arrow_shows_only_on_a_wide_page_reached_from_another() {
        // x-web draws the arrow only when the header has a screen behind it:
        // a fresh launch, a deep link and the narrow (phone) header have none.
        assert!(!explore_back(true, false));
        assert!(!explore_back(false, true));
        assert!(!explore_back(false, false));
        assert!(explore_back(true, true));
    }

    #[test]
    fn the_focused_pill_turns_its_border_and_magnifier_accent() {
        // x-web's focused search box: the 1px border and the magnifier go to
        // the accent; the pill's own surface is untouched. Every theme has a
        // different hairline, so the resting pair is per palette.
        for pal in [Pal::light(), Pal::dark(), Pal::dim()] {
            assert_eq!(pill_focus_colors(pal, true), (pal.accent, pal.accent));
            assert_eq!(
                pill_focus_colors(pal, false),
                (pal.field_border(), pal.fg_secondary)
            );
            assert_ne!(pal.accent, pal.field_border());
            assert_ne!(pal.accent, pal.fg_secondary);
        }
    }

    #[test]
    fn the_state_array_covers_every_tab() {
        assert_eq!(ExploreTab::ALL.len(), TAB_COUNT);
        assert!(
            ExploreTab::ALL
                .iter()
                .enumerate()
                .all(|(ix, tab)| ix == tab_index(*tab))
        );
    }

    /// The tab's position in `ExploreTab::ALL`.
    fn tab_index(tab: ExploreTab) -> usize {
        ExploreTab::ALL
            .iter()
            .position(|entry| *entry == tab)
            .unwrap_or(0)
    }

    /// A trend row with just enough on it to be selected.
    fn trend(name: &str) -> ExploreEntry {
        ExploreEntry::Trend(Trend {
            name: name.to_owned(),
            ..Trend::default()
        })
    }

    /// A story row with just enough on it to be selected.
    fn story(title: &str) -> ExploreEntry {
        ExploreEntry::Story(NewsStory {
            id: String::new(),
            title: title.to_owned(),
            context: String::new(),
            avatars: Vec::new(),
            thumbnail: None,
        })
    }

    /// A timeline holding `items` and no continuation.
    fn timeline(items: Vec<ExploreEntry>) -> ExploreTimeline {
        ExploreTimeline {
            items,
            cursor_bottom: None,
        }
    }

    #[test]
    fn a_module_footer_follows_its_landing_link() {
        // The Who-to-follow module's footer points at /i/connect_people, which
        // is the Follow page; the stories module has no footer at all.
        assert_eq!(
            footer_route(Some("twitter://connect_people")),
            crate::ui::nav::Route::Follow
        );
        assert_eq!(
            footer_route(Some("https://x.com/i/connect_people?user_id=1")),
            crate::ui::nav::Route::Follow
        );
        // Any other Explore footer keeps the person on Explore: its timeline
        // is one of this page's own tabs.
        assert_eq!(footer_route(None), crate::ui::nav::Route::Explore);
        assert_eq!(
            footer_route(Some("twitter://explore/tabs/news")),
            crate::ui::nav::Route::Explore
        );
    }

    #[test]
    fn left_and_right_step_the_tab_strip_and_stop_at_either_end() {
        // The five Explore tabs: right walks forward and stops on the last,
        // left walks back and stops on the first.
        assert_eq!(TAB_COUNT, 5);
        assert_eq!(step_tab(0, 1, TAB_COUNT), 1);
        assert_eq!(step_tab(2, 1, TAB_COUNT), 3);
        assert_eq!(step_tab(4, 1, TAB_COUNT), 4);
        assert_eq!(step_tab(0, -1, TAB_COUNT), 0);
        assert_eq!(step_tab(3, -1, TAB_COUNT), 2);
        // A selection beyond the strip clamps back into it.
        assert_eq!(step_tab(9, 1, TAB_COUNT), 4);
        // A strip with no tabs, or one tab, never moves.
        assert_eq!(step_tab(0, 1, 0), 0);
        assert_eq!(step_tab(2, 1, 1), 0);
        assert_eq!(step_tab(0, -1, 1), 0);
    }

    #[test]
    fn the_selection_walks_only_the_rows_enter_can_open() {
        let page = timeline(vec![
            ExploreEntry::Heading(String::from("Today's News")),
            ExploreEntry::Divider,
            trend("Advent"),
            story("A story"),
            ExploreEntry::ShowMore {
                label: String::from("Show more"),
                link: Some(String::from("twitter://connect_people")),
            },
            trend("Spain"),
        ]);
        assert_eq!(selectable_rows(&page), vec![2, 3, 5]);
        assert_eq!(selectable_rows(&timeline(Vec::new())), Vec::<usize>::new());
    }

    #[test]
    fn j_and_k_step_through_the_selection_and_stop_at_either_end() {
        let rows = [2, 3, 7];
        assert_eq!(step_selection(&rows, None, 1), Some(2));
        assert_eq!(step_selection(&rows, None, -1), Some(7));
        assert_eq!(step_selection(&rows, Some(2), 1), Some(3));
        assert_eq!(step_selection(&rows, Some(3), -1), Some(2));
        assert_eq!(step_selection(&rows, Some(7), 1), Some(7));
        assert_eq!(step_selection(&rows, Some(2), -1), Some(2));
    }

    #[test]
    fn a_selection_the_tab_no_longer_holds_restarts_at_an_end() {
        let rows = [2, 3, 7];
        assert_eq!(step_selection(&rows, Some(99), 1), Some(2));
        assert_eq!(step_selection(&rows, Some(99), -1), Some(7));
        assert_eq!(step_selection(&[], None, 1), None);
    }
}

#[cfg(test)]
mod header_tests {
    use crate::ui::tokens::size;

    #[test]
    fn the_wide_header_lands_on_x_webs_insets() {
        let column = gpui::px(598.0);
        // x-web's DOM at 1280: the visible pill's border box is 299.5..809.5
        // (510 wide; the transparent wrapper inside it is 300.5..808.5), the
        // Settings button 838.5..874.5 in the 283.5..881.5 column.
        assert_eq!(size::EXPLORE_LEFT_INSET(), gpui::px(16.0));
        assert_eq!(size::EXPLORE_RIGHT_INSET(), gpui::px(7.0));
        assert_eq!(size::HEADER_GAP_WIDE(), gpui::px(29.0));
        assert_eq!(size::ACTION_TARGET_LARGE(), gpui::px(36.0));
        assert_eq!(
            size::EXPLORE_PILL_WIDTH(column),
            gpui::px(510.0),
            "x-web's visible pill in its 598px column"
        );
        // The pill shrinks with the column and keeps every inset.
        assert_eq!(size::EXPLORE_PILL_WIDTH(gpui::px(500.0)), gpui::px(412.0));
    }
}
