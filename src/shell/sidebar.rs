//! Desktop discovery column: search, promo, news, trends, follow suggestions
//! and the footer links.
//!
//! Content and order follow x-web (home.png, explore.png, bookmarks.png,
//! notifications.png): the search pill spans the column, the marketing and news
//! cards can be dismissed and only appear on the timelines that show them, and
//! the footer links close the column. Both cards follow the service: fixtures
//! before a session exists, the live calls afterwards, refetched whenever a
//! `ServiceEvent::Auth` flips the data source.

use std::rc::Rc;

use crate::ui::focus::RowStops;
use gpui::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Div, Entity, FocusHandle, IntoElement,
    ObjectFit, ParentElement, Render, Stateful, Styled, StyledImage as _, Subscription, Window,
    div, img,
    prelude::{FluentBuilder as _, InteractiveElement, StatefulInteractiveElement as _},
};
use log::debug;

use crate::{
    data::{ExploreEntry, ExploreTab, NewsStory, Trend, User},
    prefs,
    service::{self, AuthState, ServiceEvent, ServiceEventBus},
    ui::{
        components::{
            ClickHandler, SearchSuggestions,
            button::follow_handler,
            format,
            row_state::{self, RowState},
            search_box::search_box,
            status,
            trend_row::{TrendRowSize, trend_row},
            user_cell::user_cell,
        },
        icons::{Icon, icon_el},
        input::TextInput,
        nav::{self, Route},
        pages::feeds,
        pages::search_filters::{self, LocationFilter, PeopleFilter, SearchFilters},
        search_focus::{self, SearchFocusTarget},
        theme::{self, Pal},
        tokens::{self, WithTextStyle},
    },
};

/// How many suggested accounts the "Who to follow" card shows, like x-web.
const SUGGESTION_COUNT: usize = 3;

/// X web's trends card lists five rows before its Show more link.
const TREND_ROW_LIMIT: usize = 5;

/// Stored searches the column lists, like the search dropdown.
const RECENT_SEARCH_LIMIT: usize = 8;

/// Headlines the "Today's News" card shows, like x-web.
const NEWS_ITEM_COUNT: usize = 3;

/// Facepile avatars a news row stacks (x-web overlaps three).
const FACEPILE_LIMIT: usize = 3;

/// Lines a news headline may take before it is clipped.
const NEWS_TITLE_LINES: usize = 2;

/// The marketing card's copy, as x-web ships it (dom/home.html, the "Get Grok Bot
/// with X Premium" aside); the payload carries no offer data of its own.
const PROMO_TITLE: &str = "Get Grok Bot with X Premium";
const PROMO_BODY: &str = "It finds the best price on your holiday shopping and buys it for you.";
const PROMO_CTA: &str = "Get 2 months for €31";

/// The Explore tab whose page carries both discovery cards, and the tab used
/// when that page has no news module.
const DISCOVERY_TAB: ExploreTab = ExploreTab::ForYou;
const NEWS_FALLBACK_TAB: ExploreTab = ExploreTab::News;

/// The links in x-web's footer, in its order, with the page each opens (the
/// live 1280 DOM's hrefs). "More" opens a menu rather than a page, so it has
/// none, and the copyright is drawn after them.
const FOOTER_LINKS: [(&str, Option<&str>); 6] = [
    ("Terms", Some("https://x.com/tos")),
    ("Privacy", Some("https://x.com/privacy")),
    ("Cookies", Some("https://support.x.com/articles/20170514")),
    (
        "Accessibility",
        Some("https://help.x.com/resources/accessibility"),
    ),
    (
        "Ads Info",
        Some(
            "https://business.x.com/help/troubleshooting/how-twitter-ads-work.html?ref=web-twc-ao-gbl-adsinfo&utm_source=twc&utm_medium=web&utm_campaign=ao&utm_content=adsinfo",
        ),
    ),
    ("More", None),
];
/// The footer's last item: the copyright, on its own after the ellipsis.
const FOOTER_COPYRIGHT: &str = "© 2026 X Corp.";
/// The tiny separator x-web prints after every footer link.
const FOOTER_DOT: &str = "·";
/// The link after which x-web starts the footer's second line: Accessibility.
const FOOTER_BREAK_AFTER: usize = 4;

/// The discovery column's search pill's Tab stop. The shell's run is the
/// rail, the Home tabs and the composer, then search and the other discovery
/// controls. Virtualised post rows have a separate band.
pub const SEARCH_STOP: isize = 150;
const RULES_MORE_STOP: isize = 200;
const TREND_STOP_BASE: isize = 210;
const TRENDS_MORE_STOP: isize = TREND_STOP_BASE + 2 * TREND_ROW_LIMIT.cast_signed();
const USER_STOP_BASE: isize = TRENDS_MORE_STOP + 1;
const USERS_MORE_STOP: isize = USER_STOP_BASE + 2 * SUGGESTION_COUNT.cast_signed();

const fn discovery_row(base: isize, row: usize) -> RowStops {
    RowStops::at(base + 2 * row.cast_signed())
}

/// Global handle to the discovery column, so the page's scroll can stir it
/// (x-web's sidebar follows the document).
pub(crate) struct SidebarHandle(pub Entity<Sidebar>);
impl gpui::Global for SidebarHandle {}

/// The discovery column: search, promo, news, trends and follow suggestions.
#[expect(
    clippy::struct_excessive_bools,
    reason = "dismissed cards and the slash-request flag are independent"
)]
pub struct Sidebar {
    /// The cards' scroll. Its offset follows the page's, clamped at its own
    /// maximum, which is x-web's move-and-stick behaviour.
    cards_scroll: gpui::ScrollHandle,
    search: Entity<TextInput>,
    /// The dropdown under the search pill.
    suggest: Entity<SearchSuggestions>,
    trends: Option<Vec<Trend>>,
    /// "Today's News" stories; empty until the discovery call answers.
    news: Option<Vec<NewsStory>>,
    loading: bool,
    error: Option<String>,
    generation: u64,
    suggestions: Option<Vec<User>>,
    suggestion_generation: u64,
    /// Whether the current trends came from the live API (Some(false): fixtures).
    /// None until a load has started, e.g. while the stored session is reading.
    source_live: Option<bool>,
    /// Route the shell shows; Explore hides the search pill because its own
    /// header carries one, and the split-view pages hide the column entirely.
    route: Route,
    /// The marketing card hides for the rest of the session once dismissed.
    promo_dismissed: bool,
    /// The news card hides for the rest of the session once dismissed.
    news_dismissed: bool,
    /// Tab stops for the "Show more" links (trends, suggestions, rules).
    show_more_focus: [FocusHandle; 2],
    /// The community rules card's "Show more" link.
    rules_focus: FocusHandle,
    /// Refetches the trends when the session switches between fixtures and live data.
    _auth_subscription: Option<Subscription>,
    /// Set by the shell's slash request; the next render focuses the pill.
    focus_search: bool,
    /// The last slash-request generation this column acted on.
    focus_seen: u64,
    /// Keeps the slash-request observer alive.
    _focus_subscription: Subscription,
}

impl Sidebar {
    /// Creates the column and starts its first trends load.
    pub fn new(search: Entity<TextInput>, cx: &mut Context<'_, Self>) -> Self {
        let auth_subscription =
            service::bus(cx).map(|bus| cx.subscribe(&bus, Self::on_service_event));
        let focus_subscription =
            cx.observe_global::<search_focus::SearchFocusRequest>(|sidebar, cx| {
                let (generation, target) = search_focus::latest(cx);
                if target == SearchFocusTarget::Sidebar && generation != sidebar.focus_seen {
                    sidebar.focus_seen = generation;
                    sidebar.focus_search = true;
                    cx.notify();
                }
            });
        let suggest = cx.new(|cx| SearchSuggestions::new(search.clone(), cx));
        // `XRS_SIDEBAR_SEARCH=<text>` seeds the discovery column's field for a
        // capture: a run cannot type into it (pair it with XRS_SUGGEST_FOCUS
        // so the seeded text reaches the field).
        if let Some(text) = crate::dev_aid::value("XRS_SIDEBAR_SEARCH") {
            suggest.update(cx, |suggest, cx| suggest.seed(&text, cx));
        }
        let mut sidebar = Self {
            cards_scroll: gpui::ScrollHandle::new(),
            search,
            suggest,
            trends: None,
            news: None,
            loading: true,
            error: None,
            generation: 0,
            suggestions: None,
            suggestion_generation: 0,
            focus_search: false,
            focus_seen: 0,
            source_live: None,
            route: Route::Home,
            promo_dismissed: false,
            news_dismissed: false,
            show_more_focus: [
                crate::ui::components::tab_stop(cx, TRENDS_MORE_STOP),
                crate::ui::components::tab_stop(cx, USERS_MORE_STOP),
            ],
            rules_focus: crate::ui::components::tab_stop(cx, RULES_MORE_STOP),
            _auth_subscription: auth_subscription,
            _focus_subscription: focus_subscription,
        };
        sidebar.start_fetch(cx);
        sidebar
    }

    /// Tells the column which route the shell shows, re-rendering it when the
    /// route changes which cards belong in it.
    pub fn show_route(&mut self, route: &Route, cx: &mut Context<'_, Self>) {
        // A deep link brings its own pf/lf flags; they are waiting for the
        // search route to arrive.
        let requested = matches!(route, Route::Search(_))
            .then(|| search_filters::take_requested(cx))
            .flatten();
        if self.route == *route {
            if let Some(filters) = requested {
                search_filters::set_filters(cx, filters);
            }
            return;
        }
        // A search reached from anywhere else starts unfiltered, like x-web's
        // fresh search URL, unless the link carried filter flags; picking a
        // filter inside the page keeps it.
        let entering_search =
            matches!(route, Route::Search(_)) && !matches!(self.route, Route::Search(_));
        self.route = route.clone();
        if entering_search {
            search_filters::set_filters(cx, requested.unwrap_or_default());
        }
        cx.notify();
    }

    /// Whether the marketing card belongs on this route: x-web shows it on the
    /// Home timeline only.
    fn shows_promo(&self) -> bool {
        self.route == Route::Home && !self.promo_dismissed
    }

    /// Whether the news card belongs on this route: Home, Explore and search.
    fn shows_news(&self) -> bool {
        matches!(self.route, Route::Home | Route::Explore | Route::Search(_))
            && !self.news_dismissed
    }

    /// Whether the column shows x-web's search filters: the search results
    /// page, which leads its column with them (search.png).
    fn shows_filters(&self) -> bool {
        matches!(self.route, Route::Search(_))
    }

    /// Whether the column carries trends: everything but Explore, whose column
    /// shows the news card instead (explore.png).
    fn shows_trends(&self) -> bool {
        self.route != Route::Explore
    }

    /// Whether the search pill belongs in the column.
    fn shows_search(&self) -> bool {
        keeps_search_pill(&self.route)
    }

    /// Refetches when the session switches between fixtures and live data;
    /// profile updates within a session change nothing here.
    fn on_service_event(
        &mut self,
        _bus: Entity<ServiceEventBus>,
        event: &ServiceEvent,
        cx: &mut Context<'_, Self>,
    ) {
        if matches!(event, ServiceEvent::SessionSwitched) {
            self.trends = None;
            self.news = None;
            self.suggestions = None;
            self.promo_dismissed = false;
            self.news_dismissed = false;
            self.start_fetch(cx);
            return;
        }
        let ServiceEvent::Auth(state) = event else {
            return;
        };
        if matches!(**state, AuthState::Unknown | AuthState::LoggingIn) {
            return;
        }
        if self.source_live != Some(!service::use_fixtures(cx)) {
            self.start_fetch(cx);
        }
    }

    /// Runs the trends and suggestions queries, dropping stale answers via
    /// their generation guards.
    fn start_fetch(&mut self, cx: &mut Context<'_, Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.loading = true;
        self.error = None;
        self.source_live = Some(!service::use_fixtures(cx));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let fetched = fetch_discovery(cx).await;
            if let Err(err) = this.update(cx, |sidebar, cx| {
                sidebar.apply_fetch(generation, fetched, cx);
            }) {
                debug!("sidebar closed before its discovery cards arrived: {err}");
            }
        })
        .detach();
        self.start_suggestions_fetch(cx);
    }

    /// Runs the "Who to follow" query; a failed or empty answer hides the card.
    fn start_suggestions_fetch(&mut self, cx: &mut Context<'_, Self>) {
        self.suggestion_generation = self.suggestion_generation.wrapping_add(1);
        let generation = self.suggestion_generation;
        cx.spawn(async move |this, cx| {
            let task = cx.update(|cx| service::fetch_suggested_users(cx, SUGGESTION_COUNT));
            let fetched = task.await;
            if let Err(err) = this.update(cx, |sidebar, cx| {
                sidebar.apply_suggestions(generation, fetched, cx);
            }) {
                debug!("sidebar closed before its suggestions arrived: {err}");
            }
        })
        .detach();
    }

    /// Applies a finished suggestions query when it is still the latest one.
    fn apply_suggestions(
        &mut self,
        generation: u64,
        fetched: Result<Vec<User>, String>,
        cx: &mut Context<'_, Self>,
    ) {
        if generation != self.suggestion_generation {
            debug!("dropping stale sidebar suggestions from generation {generation}");
            return;
        }
        self.suggestions = match fetched {
            Ok(users) => {
                // A refetch may already carry a follow made from another view.
                service::follow_store::reconcile(cx, users.iter());
                Some(users)
            }
            Err(message) => {
                debug!("who to follow is unavailable: {message}");
                None
            }
        };
        cx.notify();
    }

    /// Applies a finished discovery query when it is still the latest one.
    fn apply_fetch(
        &mut self,
        generation: u64,
        fetched: Result<(Vec<Trend>, Vec<NewsStory>), String>,
        cx: &mut Context<'_, Self>,
    ) {
        if generation != self.generation {
            debug!("dropping stale sidebar discovery cards from generation {generation}");
            return;
        }
        self.loading = false;
        match fetched {
            Ok((trends, news)) => {
                self.trends = Some(trends);
                self.news = Some(news);
            }
            Err(message) => self.error = Some(message),
        }
        cx.notify();
    }

    /// The "Today's News" rows: x-web's stories when the discovery page carried
    /// them, otherwise headlines built from the trends so the card is never an
    /// empty shell.
    fn news_rows(&self, pal: Pal) -> Vec<AnyElement> {
        if let Some(stories) = self.news.as_deref().filter(|stories| !stories.is_empty()) {
            return stories
                .iter()
                .take(NEWS_ITEM_COUNT)
                .enumerate()
                .map(|(ix, story)| story_row(("sidebar-news", ix), story, pal))
                .collect();
        }
        self.trends
            .as_deref()
            .unwrap_or_default()
            .iter()
            .take(NEWS_ITEM_COUNT)
            .enumerate()
            .map(|(ix, trend)| trend_headline(("sidebar-news", ix), trend, pal))
            .collect()
    }

    /// The rows of the trends card, in x-web's order.
    fn trend_rows_source(&self) -> &[Trend] {
        self.trends.as_deref().unwrap_or_default()
    }

    /// The trends card, or None when the live call returned no trends at all.
    fn trends_card(
        &self,
        pal: Pal,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<AnyElement> {
        if !self.shows_trends() {
            return None;
        }
        let retry = feeds::page_retry(&cx.entity(), Sidebar::start_fetch);
        let rows = match (&self.trends, self.error.as_deref()) {
            (_, Some(message)) => {
                log::debug!("the trends card failed: {message}");
                vec![status::inline_error(retry, pal)]
            }
            (Some(trends), None) if trends.is_empty() => return None,
            (Some(_), None) => trend_rows(self.trend_rows_source(), pal, window, cx),
            (None, None) if self.loading => vec![status::inline_loading(pal)],
            (None, None) => vec![message_row("Nothing trending right now", pal)],
        };
        // x-web ends the card with its Show more link even when the list holds
        // no more rows than it draws: the link opens Explore, it is not a
        // pager (ref-home-1100-tall.png shows four rows and the link).
        let more = self
            .trend_rows_source()
            .iter()
            .any(|trend| !service::trend_store::hidden(&trend.name, cx));
        Some(
            card("What’s happening", rows, pal)
                .when(more, |el| {
                    el.child(show_more(
                        "trends-show-more",
                        pal,
                        &self.show_more_focus[0],
                        window,
                        Route::Explore,
                    ))
                })
                .into_any_element(),
        )
    }

    /// The news card, hidden while the discovery call is still loading.
    fn news_card(&self, pal: Pal, close: AnyElement) -> Option<AnyElement> {
        let rows = self.news_rows(pal);
        if rows.is_empty() {
            return None;
        }
        Some(card_with_close("Today’s News", rows, Some(close), pal).into_any_element())
    }

    /// The suggestion card's title: x-web labels it "You might like" on a
    /// profile and "Who to follow" on the timelines (profile-wide.png,
    /// home.png).
    fn suggestions_title(&self) -> &'static str {
        if matches!(self.route, Route::Profile(_)) {
            "You might like"
        } else {
            "Who to follow"
        }
    }

    /// The suggestions card, hidden until the first answer arrives and whenever
    /// the answer was empty or failed.
    fn users_card(
        &self,
        pal: Pal,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<AnyElement> {
        let users = self.suggestions.as_ref()?;
        if users.is_empty() {
            return None;
        }
        let rows = users
            .iter()
            .take(SUGGESTION_COUNT)
            .enumerate()
            .map(|(ix, user)| {
                let shown = service::follow_store::render(user, cx);
                let screen_name = shown.screen_name.clone();
                let open: ClickHandler = Rc::new(move |_, cx| {
                    nav::navigate(cx, Route::Profile(screen_name.clone()));
                });
                let follow = follow_handler(&shown);
                user_cell(
                    ("suggested-user", ix),
                    &shown,
                    false,
                    false,
                    open,
                    follow,
                    pal,
                    discovery_row(USER_STOP_BASE, ix),
                    window,
                    cx,
                )
            })
            .collect();
        Some(
            card(self.suggestions_title(), rows, pal)
                .child(show_more(
                    "users-show-more",
                    pal,
                    &self.show_more_focus[1],
                    window,
                    Route::Follow,
                ))
                .into_any_element(),
        )
    }

    /// The stored searches, on the column only while the search page has no
    /// query: x-web lists them where the results would go.
    fn recents_card(&self, pal: Pal, cx: &mut Context<'_, Self>) -> Option<AnyElement> {
        let Route::Search(query) = &self.route else {
            return None;
        };
        if !query.trim().is_empty() {
            return None;
        }
        let recents = prefs::recent_searches(cx);
        if recents.is_empty() {
            return None;
        }
        let mut rows: Vec<AnyElement> = Vec::new();
        if !recents.is_empty() {
            rows.push(column_label("Recent", pal));
            for (ix, query) in recents.iter().take(RECENT_SEARCH_LIMIT).enumerate() {
                rows.push(recent_row(ix, query, pal, cx));
            }
            let clear = div()
                .id("column-recents-clear")
                .w_full()
                .px(tokens::space::LG())
                .py(tokens::space::SM())
                .with_text(tokens::type_scale::BODY())
                .text_color(pal.accent)
                .hover(move |style| style.bg(pal.hover))
                .on_click(cx.listener(|_, _, _, cx| {
                    prefs::clear_searches(cx);
                    cx.notify();
                }))
                .child("Clear all");
            rows.push(clear.into_any_element());
        }
        Some(card("Recent", rows, pal).into_any_element())
    }
}

impl Sidebar {
    /// Appends the promo and Today's News cards, each with its own dismiss button.
    fn dismissible_cards(
        &self,
        mut cards: Stateful<Div>,
        pal: Pal,
        cx: &mut Context<'_, Self>,
    ) -> Stateful<Div> {
        if self.shows_promo() {
            let close = dismiss_button(
                "sidebar-promo-close",
                tokens::color::PROMO_FG,
                pal,
                cx.listener(|this: &mut Self, _, _, cx| {
                    this.promo_dismissed = true;
                    cx.notify();
                }),
            );
            cards = cards.child(promo_card(close));
        }
        if self.shows_news() {
            let close = dismiss_button(
                "sidebar-news-close",
                pal.fg_secondary,
                pal,
                cx.listener(|this: &mut Self, _, _, cx| {
                    this.news_dismissed = true;
                    cx.notify();
                }),
            );
            if let Some(card) = self.news_card(pal, close) {
                cards = cards.child(card);
            }
        }
        cards
    }
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if self.focus_search {
            self.focus_search = false;
            self.search.update(cx, |input, cx| input.focus(window, cx));
        }
        // Follow the page: the cards move up with the timeline until the
        // scroller clamps at its own maximum, which is where x-web sticks
        // them at the bottom of the window.
        self.cards_scroll
            .set_offset(gpui::point(gpui::px(0.0), -feeds::page_scroll()));
        let pal = theme::pal(cx);
        let mut column = div()
            .id("sidebar")
            .w_full()
            .h_full()
            .flex_none()
            .flex()
            .flex_col();
        // x-web pins the search pill above the column and lets only the cards
        // scroll, so the field never shrinks with the content.
        let mut shows_search = false;
        if self.shows_search() {
            shows_search = true;
            column = column
                .relative()
                .child(self.search_pill_row(pal, window, cx));
        }
        let mut cards = div()
            .id("sidebar-cards")
            // x-web's scroller keeps 12px above its first card on every
            // route; the pill row above adds the rest on Home.
            .pt(tokens::size::SIDEBAR_CARDS_TOP())
            .h_full()
            .w_full()
            .flex()
            .flex_col()
            .gap(tokens::space::LG())
            .pb(tokens::space::XXL())
            .overflow_y_scroll()
            .track_scroll(&self.cards_scroll);
        // x-web's Explore column opens with an empty card slot: a 2px box
        // with its top hairline, then the stack's 16px gap, which puts the
        // news card on 30 instead of 12 (live 1280 DOM, explore.png).
        if matches!(self.route, Route::Explore) {
            cards = cards.child(empty_card_slot(pal));
        }
        // An empty search leads its column with the stored searches, like
        // x-web's fresh /search page.
        if let Some(card) = self.recents_card(pal, cx) {
            cards = cards.child(card);
        }
        if self.shows_filters() {
            for card in search_filters_card(pal, cx) {
                cards = cards.child(card);
            }
        }
        cards = self.dismissible_cards(cards, pal, cx);
        cards = with_rules_card(cards, &self.route, pal, &self.rules_focus, window, cx);
        // x-web puts the suggestions above the trends on a profile and below
        // them on the timelines (profile-wide.png versus home.png).
        let suggestions_first = matches!(self.route, Route::Profile(_));
        if suggestions_first {
            cards = cards.children(self.users_card(pal, window, cx));
        }
        if let Some(card) = self.trends_card(pal, window, cx) {
            cards = cards.child(card);
        }
        if !suggestions_first {
            cards = cards.children(self.users_card(pal, window, cx));
        }
        let mut column = column.child(scrolling_cards(cards, window, pal));
        // The dropdown paints over the cards, so it is the column's last child.
        if shows_search {
            column = column.child(
                div()
                    .absolute()
                    .top(tokens::space::SM() + tokens::size::SEARCH() + tokens::space::XS())
                    .left(tokens::space::XS())
                    .right(tokens::space::XS())
                    .child(self.suggest.clone()),
            );
        }
        column
    }
}

/// Loads both discovery cards: the trends from x-web's own sidebar operation
/// and the news from the Explore "For You" page.
///
/// `ExploreSidebar` is the read x-web's discovery column makes, and its rows
/// carry the feedback choices the card's ⋯ menu needs; the For You page's
/// trends and the legacy trends endpoint are the fallbacks, so one failing
/// call never empties both cards.
async fn fetch_discovery(cx: &mut AsyncApp) -> Result<(Vec<Trend>, Vec<NewsStory>), String> {
    let mut trends = Vec::new();
    let mut stories = Vec::new();
    let mut failure = None;
    match cx.update(service::fetch_explore_sidebar).await {
        Ok(list) => trends = list,
        Err(message) => failure = Some(message),
    }
    match cx
        .update(|cx| service::fetch_explore(DISCOVERY_TAB, None, cx))
        .await
    {
        Ok(page) => {
            let mut page_trends = Vec::new();
            collect_page(page.items, &mut page_trends, &mut stories);
            if trends.is_empty() {
                trends = page_trends;
            }
        }
        Err(message) => failure = failure.or(Some(message)),
    }
    if trends.is_empty() {
        match cx.update(service::fetch_trends).await {
            Ok(list) => trends = list,
            Err(message) => failure = failure.or(Some(message)),
        }
    }
    if stories.is_empty() {
        match cx
            .update(|cx| service::fetch_explore(NEWS_FALLBACK_TAB, None, cx))
            .await
        {
            Ok(page) => stories = page.items.into_iter().filter_map(story_of).collect(),
            Err(message) => failure = failure.or(Some(message)),
        }
    }
    if trends.is_empty() && stories.is_empty() {
        return Err(failure.unwrap_or_else(|| String::from("no discovery cards")));
    }
    Ok((trends, stories))
}

/// Splits one Explore page into the two card feeds.
fn collect_page(items: Vec<ExploreEntry>, trends: &mut Vec<Trend>, stories: &mut Vec<NewsStory>) {
    for entry in items {
        match entry {
            ExploreEntry::Trend(trend) => trends.push(trend),
            ExploreEntry::Story(story) => stories.push(story),
            ExploreEntry::Heading(_)
            | ExploreEntry::Banner(_)
            | ExploreEntry::Scores(_)
            | ExploreEntry::Post(_)
            | ExploreEntry::User(_)
            | ExploreEntry::ShowMore { .. }
            | ExploreEntry::Divider => {}
        }
    }
}

/// The story inside an Explore entry, when it is one.
fn story_of(entry: ExploreEntry) -> Option<NewsStory> {
    match entry {
        ExploreEntry::Story(story) => Some(story),
        ExploreEntry::Trend(_)
        | ExploreEntry::Heading(_)
        | ExploreEntry::Banner(_)
        | ExploreEntry::Scores(_)
        | ExploreEntry::Post(_)
        | ExploreEntry::User(_)
        | ExploreEntry::ShowMore { .. }
        | ExploreEntry::Divider => None,
    }
}

/// The search pill; Explore's header carries one, so it hides there.
/// The empty card x-web leaves above Explore's first card: 2px tall, the
/// card's corner radius, and its hairline on top. The stack's own gap takes
/// the other 16px, so the news card lands 18px lower than on Search.
fn empty_card_slot(pal: Pal) -> AnyElement {
    div()
        .w_full()
        .h(tokens::size::SIDEBAR_EMPTY_MODULE())
        .rounded(tokens::radius::CARD())
        .bg(pal.bg)
        .border_t_1()
        .border_color(pal.divider)
        .into_any_element()
}

/// Whether `route`'s column starts with the search pill: Explore's header
/// carries its own pill, and the search results page leads its column with
/// the Search filters card (search.png), so the pill hides on both.
fn keeps_search_pill(route: &Route) -> bool {
    !matches!(route, Route::Explore | Route::Search(_))
}

impl Sidebar {
    /// The pinned search pill row: the field's own 44px box, with x-web's
    /// clear cross while the focused field has text.
    fn search_pill_row(&self, pal: Pal, window: &Window, cx: &mut Context<'_, Self>) -> AnyElement {
        let clear: ClickHandler = {
            let weak = cx.entity().downgrade();
            Rc::new(move |window, cx| {
                if let Some(sidebar) = weak.upgrade() {
                    sidebar.update(cx, |sidebar, cx| {
                        sidebar
                            .search
                            .update(cx, |input, cx| input.clear(window, cx));
                    });
                }
            })
        };
        div()
            .flex_none()
            .w_full()
            // The pill's top border is row 7 and the first card's border row
            // 65 in every 1280 reference (home.png).
            .pt(tokens::size::SIDEBAR_SEARCH_TOP())
            .pb(tokens::size::SIDEBAR_SEARCH_GAP())
            .child(search_field(
                self.search.clone(),
                pal,
                self.search.read(cx).is_focused(window),
                !self.search.read(cx).text().is_empty(),
                clear,
            ))
            .into_any_element()
    }
}

fn search_field(
    search: Entity<TextInput>,
    pal: Pal,
    focused: bool,
    has_text: bool,
    clear: ClickHandler,
) -> AnyElement {
    search_box(
        "sidebar-search",
        "Search",
        Some(search.into_any_element()),
        pal,
        focused,
        (focused && has_text).then_some(clear),
    )
}

fn trend_rows(trends: &[Trend], pal: Pal, window: &Window, cx: &mut App) -> Vec<AnyElement> {
    let visible: Vec<&Trend> = trends
        .iter()
        // A trend the viewer gave feedback on leaves the card at once.
        .filter(|trend| !service::trend_store::hidden(&trend.name, cx))
        .take(TREND_ROW_LIMIT)
        .collect();
    visible
        .into_iter()
        .enumerate()
        .map(|(ix, trend)| {
            // The same route Explore's trend rows open, so a trend searches
            // identically from either column.
            let route = crate::ui::components::trend_row::trend_route(trend);
            let click: ClickHandler = Rc::new(move |_, cx| {
                nav::navigate(cx, route.clone());
            });
            // x-web's trends card shows the context line and the topic only,
            // without the rank or post count the Explore list adds.
            let mut row = trend.clone();
            row.rank = 0;
            row.post_count = None;
            trend_row(
                ("sidebar-trend", ix),
                &row,
                TrendRowSize::Compact,
                click,
                pal,
                discovery_row(TREND_STOP_BASE, ix),
                window,
                cx,
            )
        })
        .collect()
}

/// x-web's search filters, in the shape search.png shows: a title-only card,
/// then the card holding the People and Location groups and the advanced
/// search link.
///
/// The radios are wired to the shared filter state, so picking one refetches
/// the results with the operator X uses (`filter:follows`, `near:me`).
fn search_filters_card(pal: Pal, cx: &mut Context<'_, Sidebar>) -> Vec<AnyElement> {
    let current = search_filters::filters(cx);
    let people = [
        ("From anyone", PeopleFilter::Anyone),
        ("People you follow", PeopleFilter::Following),
    ];
    let location = [
        ("Anywhere", LocationFilter::Anywhere),
        ("Near you", LocationFilter::Near),
    ];
    let mut rows: Vec<AnyElement> = Vec::new();
    // x-web starts the card with a 36px block before its first row and keeps
    // 40 before the later groups (the card is 79 tall to "People" but 40
    // between the groups), so the first title carries 4 less on top.
    rows.push(group_title("People", true));
    for (label, choice) in people {
        let selected = current.people == choice;
        rows.push(filter_row(
            label,
            selected,
            pal,
            cx.listener(move |_this, _, _, cx| {
                let next = SearchFilters {
                    people: choice,
                    ..search_filters::filters(cx)
                };
                search_filters::set_filters(cx, next);
                cx.notify();
            }),
        ));
    }
    rows.push(group_title("Location", false));
    for (label, choice) in location {
        let selected = current.location == choice;
        rows.push(filter_row(
            label,
            selected,
            pal,
            cx.listener(move |_this, _, _, cx| {
                let next = SearchFilters {
                    location: choice,
                    ..search_filters::filters(cx)
                };
                search_filters::set_filters(cx, next);
                cx.notify();
            }),
        ));
    }
    rows.push(advanced_search_link(pal, cx));
    vec![
        card("Search filters", Vec::new(), pal).into_any_element(),
        card_body(rows, pal),
    ]
}

/// The top padding of a group title: the card opens on its first group, so
/// that one carries 4 less than the groups that follow a row.
fn group_pt(first: bool) -> gpui::Pixels {
    if first {
        tokens::space::MD()
    } else {
        tokens::space::LG()
    }
}

/// One filter row's box: x-web's rows sit on a 28px pitch.
fn filter_row_height() -> gpui::Pixels {
    tokens::space::XXL() + tokens::space::XS()
}

/// The advanced link's padding above and below its own line.
fn advanced_padding() -> (gpui::Pixels, gpui::Pixels) {
    (
        tokens::space::XXL() + tokens::space::XS(),
        tokens::space::SM(),
    )
}

/// A filter group's bold heading, inset like a row.
///
/// The first group opens the card, so its block is 36 tall (12 above its line
/// and 4 below); a later group sits 40 below the row above it (16 and 4), which
/// is x-web's measured spacing at both 1600 and 1920.
fn group_title(title: &str, first: bool) -> AnyElement {
    div()
        .w_full()
        .pt(group_pt(first))
        .pb(tokens::space::XS())
        .with_text(tokens::type_scale::BODY())
        .font_weight(tokens::weight::BOLD)
        .child(title.to_owned())
        .into_any_element()
}

/// One choice: its label and the radio X prints at the far right.
fn filter_row(
    label: &str,
    selected: bool,
    pal: Pal,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(label.to_lowercase().replace(' ', "-"))
        .w_full()
        .h(filter_row_height())
        .flex()
        .items_center()
        .justify_between()
        .with_text(tokens::type_scale::BODY())
        .hover(move |style| style.bg(pal.hover))
        .on_click(on_click)
        .child(label.to_owned())
        .child(radio(selected, pal))
        .into_any_element()
}

/// The 20px radio: an accent disc with a white check, or a hollow ring.
fn radio(selected: bool, pal: Pal) -> AnyElement {
    let disc = div()
        .size(tokens::space::XL())
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full();
    if selected {
        return disc
            .bg(pal.accent)
            .child(icon_el(
                Icon::Check,
                crate::ui::components::on_accent(pal),
                tokens::icon::RADIO(),
            ))
            .into_any_element();
    }
    disc.border_2()
        .border_color(pal.fg_secondary)
        .into_any_element()
}

/// The accent "Advanced search" link: it opens the search page's form.
fn advanced_search_link(pal: Pal, cx: &mut Context<'_, Sidebar>) -> AnyElement {
    div()
        .id("search-advanced")
        .w_full()
        // x-web leaves 56 from the last row's label to the link's (Near you
        // 247, Advanced search 303).
        // x-web's link sits 28 under the last filter row's box and leaves 8
        // under its line, so the card's own 12 ends it on the reference edge.
        .pt(advanced_padding().0)
        .pb(advanced_padding().1)
        .with_text(tokens::type_scale::BODY())
        .text_color(pal.accent)
        .hover(Styled::underline)
        .on_click(cx.listener(|_this, _, _, cx| {
            search_filters::request_advanced_search(cx);
        }))
        .child("Advanced search")
        .into_any_element()
}

/// A sidebar card without a title row.
fn card_body(rows: Vec<AnyElement>, pal: Pal) -> AnyElement {
    div()
        .w_full()
        .flex_shrink_0()
        .rounded(tokens::radius::CARD())
        // x-web's discovery cards are the page colour inside (white in Light,
        // black in the dark themes), with its 1px border around.
        .bg(pal.bg)
        .border_1()
        .border_color(pal.border)
        .overflow_hidden()
        // The card's content is inset 16, so a label's ink starts 18 from the
        // card's outer edge (x-web: card 913, "People" 931).
        .px(tokens::space::LG())
        .pb(tokens::space::MD())
        .children(rows)
        .into_any_element()
}
/// One "Today's News" story, exactly as home.png draws it: a two-line bold
/// headline over a facepile and X's meta line ("1 hour ago · Other · 1,028
/// posts"), with no thumbnail in the sidebar.
fn story_row(id: impl Into<gpui::ElementId>, story: &NewsStory, pal: Pal) -> AnyElement {
    let query = story.title.clone();
    div()
        .id(id)
        .w_full()
        .flex()
        .flex_col()
        // x-web leaves 4px under the headline and 2px above the meta row
        // (sidebar probe: title 378..418, meta 424..448).
        .gap(tokens::space::XS() + tokens::space::XXS())
        .px(tokens::space::LG())
        .py(tokens::space::LG())
        .hover(move |style| style.bg(pal.hover))
        .on_click(move |_, _, cx| nav::navigate(cx, Route::Search(query.clone())))
        .child(
            div()
                .with_text(tokens::type_scale::BODY())
                .font_weight(tokens::weight::BOLD)
                .line_clamp(NEWS_TITLE_LINES)
                .text_ellipsis()
                .child(story.title.clone()),
        )
        .child(story_meta(story, pal))
        .into_any_element()
}

/// The stacked faces and X's meta line under a news headline.
fn story_meta(story: &NewsStory, pal: Pal) -> AnyElement {
    let mut row = div()
        .flex()
        .items_center()
        .gap(tokens::space::SM())
        .min_w_0();
    if !story.avatars.is_empty() {
        row = row.child(facepile(&story.avatars, pal));
    }
    row.child(
        div()
            .min_w_0()
            .truncate()
            .with_text(tokens::type_scale::CAPTION())
            .text_color(pal.fg_secondary)
            .child(story.context.clone()),
    )
    .into_any_element()
}

/// Three overlapping 20px faces, each ringed in the card's colour like x-web.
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
                        .size(tokens::avatar::SIDEBAR_FACE())
                        .flex_shrink_0()
                        .rounded(tokens::radius::PILL())
                        .border_2()
                        .border_color(pal.bg)
                        .overflow_hidden()
                        // 24px faces 12px apart, x-web's sidebar step.
                        .when(ix > 0, |el| {
                            el.ml(tokens::space::MD() - tokens::avatar::SIDEBAR_FACE())
                        })
                        .child(
                            img(url.clone())
                                .size_full()
                                .rounded(tokens::radius::PILL())
                                .object_fit(ObjectFit::Cover),
                        )
                }),
        )
        .into_any_element()
}

/// A trend headline for the news card, the fallback when the discovery page
/// carried no stories: the topic in bold over its context line.
fn trend_headline(id: impl Into<gpui::ElementId>, trend: &Trend, pal: Pal) -> AnyElement {
    let query = trend.name.clone();
    let mut meta = Vec::with_capacity(2);
    meta.push(
        trend
            .category
            .clone()
            .unwrap_or_else(|| String::from("Trending now")),
    );
    if let Some(count) = trend.post_count {
        meta.push(format::labeled_count(count, "post"));
    }
    div()
        .id(id)
        .w_full()
        .flex()
        .flex_col()
        .gap(tokens::space::XS())
        .px(tokens::space::LG())
        .py(tokens::space::MD())
        .hover(move |style| style.bg(pal.hover))
        .on_click(move |_, _, cx| nav::navigate(cx, Route::Search(query.clone())))
        .child(
            div()
                .with_text(tokens::type_scale::BODY())
                .font_weight(tokens::weight::BOLD)
                .line_clamp(NEWS_TITLE_LINES)
                .text_ellipsis()
                .child(crate::ui::text::display(&trend.name)),
        )
        .child(
            div()
                .with_text(tokens::type_scale::CAPTION())
                .text_color(pal.fg_secondary)
                .truncate()
                .child(meta.join(" · ")),
        )
        .into_any_element()
}

fn message_row(message: &str, pal: Pal) -> AnyElement {
    div()
        .px(tokens::space::LG())
        .py(tokens::space::MD())
        .with_text(tokens::type_scale::BODY())
        .text_color(pal.fg_secondary)
        .child(message.to_owned())
        .into_any_element()
}

/// A small bold caption above a group of column rows.
fn column_label(title: &str, pal: Pal) -> AnyElement {
    div()
        .w_full()
        .px(tokens::space::LG())
        .pt(tokens::space::MD())
        .pb(tokens::space::XXS())
        .with_text(tokens::type_scale::CAPTION())
        .font_weight(tokens::weight::BOLD)
        .text_color(pal.fg_secondary)
        .child(title.to_owned())
        .into_any_element()
}

/// One stored search in the column: its clock glyph, the query, and the
/// cross that forgets it.
fn recent_row(ix: usize, query: &str, pal: Pal, cx: &mut Context<'_, Sidebar>) -> AnyElement {
    let run = query.to_owned();
    let forget = query.to_owned();
    div()
        .id(("column-recent", ix))
        .w_full()
        .flex()
        .items_center()
        .gap(tokens::space::MD())
        .px(tokens::space::LG())
        .py(tokens::space::XS())
        .min_h(tokens::size::BUTTON() + tokens::space::SM())
        .hover(move |style| style.bg(pal.hover))
        .on_click(cx.listener(move |_, _, _, cx| {
            nav::navigate(cx, Route::Search(run.clone()));
        }))
        .child(icon_el(Icon::Recent, pal.fg_secondary, tokens::icon::SM()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .with_text(tokens::type_scale::BODY())
                .truncate()
                .child(query.to_owned()),
        )
        .child(
            div()
                .id(("column-recent-forget", ix))
                .size(tokens::space::XXXL())
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .hover(move |style| style.bg(pal.border))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    prefs::forget_search(cx, &forget);
                    cx.notify();
                }))
                .child(icon_el(
                    Icon::Close,
                    pal.fg_secondary,
                    tokens::icon::ACTION() - tokens::space::XXS(),
                )),
        )
        .into_any_element()
}

/// Appends the community rules card when the route and tab call for it.
fn with_rules_card(
    cards: Stateful<Div>,
    route: &Route,
    pal: Pal,
    focus: &FocusHandle,
    window: &Window,
    cx: &mut App,
) -> Stateful<Div> {
    match community_rules_card(route, pal, focus, window, cx) {
        Some(card) => cards.child(card),
        None => cards,
    }
}

/// The community's rules card, drawn above the discovery cards on the
/// community's Top, Latest and Media tabs (ref-community.png: a "… Rules"
/// header, each rule's number in a 32px circle with its name and description,
/// then a Show more that opens the About tab).
fn community_rules_card(
    route: &Route,
    pal: Pal,
    focus: &FocusHandle,
    window: &Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let Route::Community(id) = route else {
        return None;
    };
    let note = cx.try_global::<nav::CommunityRulesNote>()?.clone();
    if note.id.as_deref() != Some(id.as_str()) || note.tab >= 3 || note.rules.is_empty() {
        return None;
    }
    let title = format!("{} Rules", note.title.as_deref().unwrap_or("Community"));
    let rows: Vec<AnyElement> = note
        .rules
        .iter()
        .enumerate()
        .map(|(ix, (name, description))| rule_row(ix, name, description, pal))
        .collect();
    let target = id.clone();
    let more = crate::ui::components::track_focus_ring(
        div()
            .id("community-rules-more")
            .px(tokens::space::LG())
            .py(tokens::space::LG())
            .with_text(tokens::type_scale::BODY())
            .text_color(pal.accent)
            .cursor_pointer()
            .hover(move |style| style.bg(pal.row_hover))
            .on_click(move |_, _, cx| {
                // The About tab is the full rules page, as x-web's link opens.
                nav::request_tab(cx, 3);
                nav::navigate(cx, Route::Community(target.clone()));
            })
            .child("Show more"),
        Some(focus),
        window,
        pal,
    );
    Some(card(&title, rows, pal).child(more).into_any_element())
}

/// One numbered rule: the number in a 32px circle beside the rule's bold name
/// and its muted description (the live card measures 32px circles 64px apart
/// for a two-line rule).
fn rule_row(ix: usize, name: &str, description: &str, pal: Pal) -> AnyElement {
    div()
        .px(tokens::space::LG())
        .py(tokens::space::MD())
        .flex()
        .items_start()
        .gap(tokens::space::MD())
        .child(
            div()
                .size(tokens::space::XXXL())
                .flex_shrink_0()
                .rounded_full()
                .bg(pal.bg_tertiary)
                .flex()
                .items_center()
                .justify_center()
                .with_text(tokens::type_scale::BODY())
                .child((ix + 1).to_string()),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(tokens::space::XS())
                .child(
                    div()
                        .with_text(tokens::type_scale::BODY())
                        .font_weight(tokens::weight::BOLD)
                        .child(name.to_owned()),
                )
                .when(!description.is_empty(), |el| {
                    el.child(
                        div()
                            .with_text(tokens::type_scale::BODY())
                            .text_color(pal.fg_secondary)
                            .child(description.to_owned()),
                    )
                }),
        )
        .into_any_element()
}

/// A sidebar card; cards keep their content height so none clips its last row.
fn card(title: &str, rows: Vec<AnyElement>, pal: Pal) -> Div {
    card_with_close(title, rows, None, pal)
}

/// A card whose header carries a dismiss button on the right.
fn card_with_close(title: &str, rows: Vec<AnyElement>, close: Option<AnyElement>, pal: Pal) -> Div {
    // x-web's discovery cards are white with a divider hairline on the light
    // theme and black with a 20%-white hairline on the dark ones
    // (ref-home-1280-dark.png: fill #000, border #2f3336).
    div()
        .w_full()
        // x-web insets its cards 1px on each side (348 in a 350 column, 288 in
        // a 290 one), so the column's edge never touches the card's border.
        .mx(tokens::size::SIDEBAR_CARD_INSET())
        .flex_shrink_0()
        .rounded(tokens::radius::CARD())
        .bg(pal.bg)
        .border_1()
        .border_color(if pal.is_dark() {
            pal.border
        } else {
            pal.divider
        })
        .overflow_hidden()
        .child(card_header(title, close))
        .children(rows)
}

/// The card's title row: the 20px bold title on the card's 16px inset with the
/// dismiss button (if any) centred on the same line, as in home.png.
fn card_header(title: &str, close: Option<AnyElement>) -> Div {
    div()
        .w_full()
        // x-web's dismissible header is taller than a plain one: the close
        // target needs 56 rows, while "What's happening" and "Who to follow"
        // sit in 48 (sidebar probe: the news header rect is 306..362, the
        // trends header 685..733).
        .h(if close.is_some() {
            tokens::size::CARD_HEADER_CLOSE()
        } else {
            tokens::size::CARD_HEADER()
        })
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .pl(tokens::space::LG())
        .pr(tokens::space::SM())
        .child(
            div()
                .with_text(tokens::type_scale::TITLE())
                .font_weight(tokens::weight::BOLD)
                .child(title.to_owned()),
        )
        .when_some(close, ParentElement::child)
}

/// The ✕ on a dismissible card: a 32px round target with its glyph.
fn dismiss_button(
    id: &'static str,
    color: gpui::Rgba,
    pal: Pal,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .size(tokens::space::XXXL())
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .hover(move |style| style.bg(pal.hover))
        .on_click(on_click)
        .child(icon_el(Icon::Close, color, tokens::icon::SM()))
        .into_any_element()
}

/// The always-dark marketing card x-web leads its column with (home.png): the
/// Grok Bot face on its white disc, the Grok mark bleeding off the top-right
/// corner, a bold pitch, one line of copy and a light call to action.
fn promo_card(close: AnyElement) -> AnyElement {
    div()
        .id("sidebar-promo")
        .relative()
        .w_full()
        .flex_shrink_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        // x-web's card is 224 tall: 16 of padding, then the 56px mark, the
        // title+body block (6 between them) and the 36px pill, 16 apart
        // (r23 DOM probe: mark 82..138, text 154..220, pill 236..272).
        .gap(tokens::space::LG())
        .p(tokens::space::LG())
        .rounded(tokens::radius::CARD())
        .bg(tokens::color::PROMO_BG)
        // The live card carries a 20%-white hairline in every theme; it is what
        // makes the black card read as a card on the black page, and its 1px is
        // why x-web's mark starts 17 rows under the card's top edge.
        .border_1()
        .border_color(tokens::with_alpha(
            tokens::color::PROMO_FG,
            tokens::alpha::PROMO_BORDER,
        ))
        .child(
            div()
                .absolute()
                .right(-tokens::size::PROMO_GIFT_RIGHT())
                .top(-tokens::size::PROMO_GIFT_TOP())
                .child(icon_el(
                    Icon::Gift,
                    tokens::with_alpha(tokens::color::PROMO_FG, tokens::alpha::PROMO_WATERMARK),
                    tokens::size::PROMO_GIFT(),
                )),
        )
        // The close target sits 10px in from the card's top-right corner in
        // x-web (its 32px box starts at card + 10.5), not on the mark's row.
        .child(
            div()
                .absolute()
                .top(tokens::space::SM() + tokens::space::XXS())
                .right(tokens::space::SM() + tokens::space::XXS())
                .child(close),
        )
        .child(grok_bot_mark())
        .child(
            div()
                .flex()
                .flex_col()
                .gap(tokens::space::SM() - tokens::space::XXS())
                .child(
                    div()
                        .with_text(tokens::type_scale::BODY_LARGE())
                        .font_weight(tokens::weight::BOLD)
                        .text_color(tokens::color::PROMO_FG)
                        .child(PROMO_TITLE),
                )
                .child(
                    div()
                        .with_text(tokens::type_scale::PROMO_BODY())
                        .text_color(tokens::color::PROMO_MUTED)
                        .child(PROMO_BODY),
                ),
        )
        .child(
            div()
                .id("sidebar-promo-cta")
                .w_full()
                .h(tokens::size::BUTTON())
                .rounded(tokens::radius::PILL())
                .bg(tokens::color::PROMO_CTA)
                .flex()
                .items_center()
                .justify_center()
                .with_text(tokens::type_scale::BODY())
                .font_weight(tokens::weight::BOLD)
                .text_color(tokens::color::PROMO_BG)
                .hover(move |style| style.opacity(0.9))
                .on_click(|_, _, cx| nav::navigate(cx, Route::Premium))
                .child(PROMO_CTA),
        )
        .into_any_element()
}

/// x-web's Grok Bot mark: a white ellipse with the eye glyph cut out of it. The
/// disc and the eyes are two layers because gpui tints an SVG with one colour.
fn grok_bot_mark() -> AnyElement {
    let size = tokens::size::PROMO_BOT_DISC();
    div()
        .size(tokens::size::PROMO_BOT())
        .flex_none()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .child(icon_el(Icon::GrokBotDisc, tokens::color::PROMO_FG, size))
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(icon_el(Icon::GrokBotEyes, tokens::color::PROMO_BG, size)),
        )
        .into_any_element()
}

fn show_more(
    id: &'static str,
    pal: Pal,
    focus: &FocusHandle,
    window: &Window,
    route: Route,
) -> impl IntoElement {
    let forced = row_state::forced();
    crate::ui::components::track_focus_ring(
        div()
            .id(id)
            .px(tokens::space::LG())
            // x-web's card footer is a 52px row (20px of text, 16 above and
            // below) at 15px regular, and it paints the same 3% row wash as
            // the rows above it (the r27 Explore probe), deepening while held
            // like every other row.
            .py(tokens::space::LG())
            .with_text(tokens::type_scale::BODY())
            .text_color(pal.accent)
            .cursor_pointer()
            .hover(move |style| style.bg(row_state::fill(pal, RowState::Hover)))
            .active(move |style| style.bg(row_state::fill(pal, RowState::Pressed)))
            .when_some(forced, |el, state| el.bg(row_state::fill(pal, state)))
            .on_click(move |_, _, cx| nav::navigate(cx, route.clone()))
            .child("Show more"),
        Some(focus),
        window,
        pal,
    )
}

/// The card stack and its footer: the footer is a child of the scrolling
/// stack, so it would take the stack's 16px gap; x-web leaves 12 above it, and
/// the stack measures its children without a width, so the footer is given the
/// column's own width to wrap against.
fn cards_with_footer(cards: Stateful<Div>, window: &Window, pal: Pal) -> Stateful<Div> {
    cards.child(
        div()
            .w(column_width(window))
            .mt(tokens::space::FOOTER_PULL())
            .child(footer(pal)),
    )
}

/// The clipped card stack with the page-scroll wheel listener over it.
///
/// x-web's column is not its own scroller: a wheel over it scrolls the page.
/// The cards stay clipped by their scroller, and a window-level capture
/// listener forwards the wheel to the routed page list, stopping it before the
/// scroller can drift the cards on their own.
fn scrolling_cards(cards: Stateful<Div>, window: &Window, pal: Pal) -> Div {
    let cards = cards_with_footer(cards, window, pal);
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .child(cards.h_full())
        .child(
            gpui::canvas(
                |_, _, _| (),
                move |bounds, (), window, _cx| {
                    window.on_mouse_event(move |event: &gpui::ScrollEvent, phase, _, cx| {
                        if phase != gpui::DispatchPhase::Capture
                            || !bounds.contains(&event.position)
                        {
                            return;
                        }
                        let delta = event.delta.pixel_delta(tokens::space::XL());
                        if delta.y == gpui::px(0.0) {
                            return;
                        }
                        feeds::scroll_page_by(delta.y, cx);
                        cx.stop_propagation();
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
}

/// The width of the column this sidebar is drawn in, from the shell's own
/// layout rule, so the footer wraps at the card stack's edge.
fn column_width(window: &Window) -> gpui::Pixels {
    let viewport = window.viewport_size().width;
    crate::shell::layout::sidebar_width(viewport, crate::shell::layout::breakpoint(viewport))
}

/// x-web's footer: the policy links and the copyright, separated by middots
/// and broken into two lines the way x-web draws them.
fn footer(pal: Pal) -> AnyElement {
    // x-web breaks the footer after Accessibility in both a 350px and a 290px
    // column (its live 1280 and 1100 layouts are identical), so the break is
    // fixed here rather than left to the flex wrapper: the card stack measures
    // its children without a width, which let the links run past the column.
    let mut rows: Vec<AnyElement> = Vec::new();
    let mut row = footer_row();
    for (ix, (label, url)) in FOOTER_LINKS.iter().enumerate() {
        if ix == FOOTER_BREAK_AFTER {
            rows.push(row.into_any_element());
            row = footer_row();
        }
        // x-web ends each link with its middot, so a wrapped footer keeps the
        // dot at the end of the line instead of starting the next one with it
        // (live 1280 footer: "… Accessibility ·" / "Ads Info · More · © …").
        let mut parts = div()
            .flex()
            .items_center()
            // 8px in front of the middot; the 12px under it is the wrap gap.
            .gap(tokens::space::SM())
            .child(footer_text(label, pal));
        if ix + 1 < FOOTER_LINKS.len() {
            parts = parts.child(footer_text(FOOTER_DOT, pal));
        } else {
            // "More" ends with x-web's ellipsis instead of a dot.
            parts = parts.child(icon_el(
                Icon::More,
                pal.fg_secondary,
                tokens::icon::CONTEXT(),
            ));
        }
        row = row.child(match url {
            Some(url) => parts
                .id(("footer-link", ix))
                .cursor_pointer()
                .on_click(move |_, _, cx: &mut App| crate::shell::open_external_url(cx, url))
                .into_any_element(),
            // "More" opens x-web's small menu of other X pages rather than a
            // page of its own.
            None => parts
                .id(("footer-link", ix))
                .cursor_pointer()
                .on_click(move |event, _, cx| {
                    // The footer link is pointer-only, so there is no stop to
                    // hand back to.
                    crate::shell::footer_menu::open(event.position(), None, cx);
                })
                .into_any_element(),
        });
    }
    row = row.child(
        div()
            // x-web leaves 27px between "More" and the copyright: the gap
            // plus 16.
            .ml(tokens::space::MD() + tokens::space::XS())
            .child(footer_text(FOOTER_COPYRIGHT, pal)),
    );
    rows.push(row.into_any_element());
    div()
        .id("sidebar-footer")
        .w_full()
        .px(tokens::space::LG())
        .flex()
        .flex_col()
        // 12px between the two lines: x-web's 24px pitch.
        .gap(tokens::space::MD())
        .children(rows)
        .into_any_element()
}

/// One footer line: its cells sit 12px apart, the way x-web spaces a link,
/// its middot and the next link.
fn footer_row() -> Div {
    div().flex().items_center().gap(tokens::space::MD())
}

/// One piece of footer text: x-web prints every policy line at 11/12 in the
/// secondary grey (the live 1280 footer measures 11px/12px).
fn footer_text(text: &str, pal: Pal) -> AnyElement {
    div()
        .with_text(tokens::type_scale::MICRO())
        .text_color(pal.fg_secondary)
        .child(text.to_owned())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{FOOTER_LINKS, keeps_search_pill};
    use crate::ui::{nav::Route, tokens};

    #[test]
    fn tab_walks_from_the_rail_through_home_to_discovery_and_back() {
        use crate::shell::home::{
            COMPOSER_COUNTER_STOP, COMPOSER_POST_STOP, COMPOSER_STOP, COMPOSER_TOOL_STOP,
            TAB_STOP_BASE,
        };
        use crate::ui::focus::row_index;

        // Wide Home, empty draft, no panels open. The counter is absent and
        // the first sample trend has no overflow action in this walk.
        let mut expected: Vec<_> = (0..crate::shell::rail::FOCUS_COUNT.cast_signed()).collect();
        expected.extend(TAB_STOP_BASE..TAB_STOP_BASE + 3);
        expected.push(COMPOSER_STOP);
        expected.extend(COMPOSER_TOOL_STOP..COMPOSER_COUNTER_STOP);
        expected.extend([COMPOSER_POST_STOP, super::SEARCH_STOP]);
        for row in 0..super::TREND_ROW_LIMIT {
            let stops = super::discovery_row(super::TREND_STOP_BASE, row);
            expected.push(stops.index(0));
            if row > 0 {
                expected.push(stops.index(1));
            }
        }
        expected.push(super::TRENDS_MORE_STOP);
        for row in 0..super::SUGGESTION_COUNT {
            let stops = super::discovery_row(super::USER_STOP_BASE, row);
            expected.extend([stops.index(0), stops.index(1)]);
        }
        expected.push(super::USERS_MORE_STOP);
        // Two visible timeline rows must not reuse discovery stops.
        for row in 0..2 {
            expected.extend((0..7).map(|slot| row_index(row, slot)));
        }

        // GPUI advances to the nearest eligible index; indices of controls
        // that are not painted (such as the counter) aren't in the walk.
        let tab = |current: isize| {
            expected
                .iter()
                .copied()
                .filter(|stop| *stop > current)
                .min()
        };
        let shift_tab = |current: isize| {
            expected
                .iter()
                .copied()
                .filter(|stop| *stop < current)
                .max()
        };
        let forward: Vec<_> =
            std::iter::successors(expected.first().copied(), |stop| tab(*stop)).collect();
        let backward: Vec<_> =
            std::iter::successors(expected.last().copied(), |stop| shift_tab(*stop)).collect();
        assert_eq!(forward, expected);
        assert_eq!(backward, expected.iter().rev().copied().collect::<Vec<_>>());
    }

    #[test]
    fn the_search_pill_sits_between_the_composer_and_the_cards() {
        // The shell's Tab run: the rail, the page's tabs (100..) and composer
        // (110), the sidebar's search pill, then its cards. x-web reaches the sidebar
        // search after the timeline's composer.
        use super::SEARCH_STOP;
        assert!(
            std::hint::black_box(SEARCH_STOP)
                > std::hint::black_box(crate::shell::home::COMPOSER_STOP)
        );
        assert!(std::hint::black_box(SEARCH_STOP) < std::hint::black_box(200));
    }

    #[test]
    fn the_filters_card_keeps_x_webs_vertical_rhythm() {
        use super::{advanced_padding, filter_row_height, group_pt};
        use crate::ui::tokens::type_scale;
        use gpui::px;
        use std::hint::black_box;
        // x-web at a 1600 window (a captured x-web reference)
        // r87-ref-search-1600.png): the card's border sits on 78, its first
        // row's box on 115, the rows on a 28 pitch, a later group 40 after the
        // row above it, the advanced link's row 28 under the last row with 8
        // under its line, and the card's bottom edge on 335.
        let line = type_scale::BODY().line_height;
        let title = |first: bool| group_pt(first) + line + tokens::space::XS();
        assert_eq!(black_box(title(true)), px(36.0));
        assert_eq!(black_box(title(false)), px(40.0));
        assert_eq!(black_box(filter_row_height()), px(28.0));
        let content = px(79.0);
        let first_row = content + title(true);
        let second_row = first_row + filter_row_height();
        let location = second_row + filter_row_height();
        let third_row = location + title(false);
        let fourth_row = third_row + filter_row_height();
        assert_eq!(black_box(first_row), px(115.0));
        assert_eq!(black_box(third_row), px(211.0));
        assert_eq!(
            black_box(fourth_row + filter_row_height()),
            px(267.0),
            "the last row's box ends on 267"
        );
        let (above, below) = advanced_padding();
        let link = above + line + below;
        assert_eq!(black_box(link), px(56.0));
        let bottom = fourth_row + filter_row_height() + link + tokens::space::MD();
        assert_eq!(black_box(bottom), px(335.0), "the card's bottom edge");
    }

    #[test]
    fn explore_opens_with_x_webs_empty_two_pixel_card() {
        // Explore: 12 of stack padding, the 2px empty card and the stack's
        // 16px gap put the news card on 30; Search's first card stays on 12.
        let explore = tokens::size::SIDEBAR_CARDS_TOP()
            + tokens::size::SIDEBAR_EMPTY_MODULE()
            + tokens::space::LG();
        assert_eq!(f32::from(explore), 30.0);
        assert_eq!(f32::from(tokens::size::SIDEBAR_EMPTY_MODULE()), 2.0);
        assert_eq!(f32::from(tokens::space::LG()), 16.0);
    }

    #[test]
    fn a_card_sits_one_pixel_inside_the_column() {
        // Live 1280 and 988 DOM: 348 in a 350 column, 288 in a 290 one.
        let inset = tokens::size::SIDEBAR_CARD_INSET();
        assert_eq!(f32::from(inset), 1.0);
        assert_eq!(
            f32::from(tokens::size::SIDEBAR()) - f32::from(inset) * 2.0,
            348.0
        );
        assert_eq!(
            f32::from(tokens::size::SIDEBAR_MIN()) - f32::from(inset) * 2.0,
            288.0
        );
    }

    #[test]
    fn the_footer_links_open_x_web_pages() {
        // The live 1280 DOM carries these five hrefs; "More" opens a menu, so
        // it has none.
        let pages: Vec<(&str, &str)> = FOOTER_LINKS
            .iter()
            .filter_map(|(label, url)| url.map(|url| (*label, url)))
            .collect();
        assert_eq!(
            pages,
            [
                ("Terms", "https://x.com/tos"),
                ("Privacy", "https://x.com/privacy"),
                ("Cookies", "https://support.x.com/articles/20170514"),
                (
                    "Accessibility",
                    "https://help.x.com/resources/accessibility"
                ),
                (
                    "Ads Info",
                    "https://business.x.com/help/troubleshooting/how-twitter-ads-work.html?ref=web-twc-ao-gbl-adsinfo&utm_source=twc&utm_medium=web&utm_campaign=ao&utm_content=adsinfo"
                )
            ]
        );
        for (label, url) in &pages {
            assert!(url.starts_with("https://"), "{label} needs https: {url}");
        }
        assert_eq!(FOOTER_LINKS[5], ("More", None));
    }

    #[test]
    fn the_first_card_starts_twelve_below_the_column_or_under_the_pill_row() {
        // x-web's 1280 DOM: the card scroller has 12px of top padding, the
        // Search filters card sits on 12, and on Home the fixed pill row (7 +
        // 44 + 2) carries the first card down to 65.
        let stack = tokens::size::SIDEBAR_CARDS_TOP();
        assert_eq!(f32::from(stack), 12.0);
        let pill_row = tokens::size::SIDEBAR_SEARCH_TOP()
            + tokens::size::SEARCH()
            + tokens::size::SIDEBAR_SEARCH_GAP();
        assert_eq!(f32::from(pill_row), 53.0);
        assert_eq!(f32::from(pill_row + stack), 65.0);
    }

    #[test]
    fn the_search_pill_hides_on_explore_and_the_results_page() {
        assert!(keeps_search_pill(&Route::Home));
        assert!(keeps_search_pill(&Route::Notifications));
        assert!(keeps_search_pill(&Route::Profile(String::new())));
        assert!(!keeps_search_pill(&Route::Explore));
        assert!(!keeps_search_pill(&Route::Search(String::new())));
    }
}
