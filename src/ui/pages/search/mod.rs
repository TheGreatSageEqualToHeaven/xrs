//! Search results page: the query header and the Top, Latest, People, Media
//! and Lists tabs.
//!
//! Every tab is its own SearchTimeline feed carrying the product X expects
//! for it, so paging, retries and the empty state behave like the home
//! timeline instead of being derived from another tab. The page state lives
//! here; the advanced form and the tab rows have their own submodules.

mod advanced;
mod filters;
mod menu;
mod relevance;
mod settings_pane;

pub use settings_pane::SearchSettingsPane;
mod views;

use std::rc::Rc;
use std::time::Duration;

use crate::data::{Post, SearchProduct};
use crate::service::{self, Feed, FeedKind, ServiceEvent};
use crate::shell::actions::{NextPost, OpenSelected, PreviousPost};
use crate::shell::toast;
use crate::ui::components::media_grid::MEDIA_COLUMNS;
use crate::ui::components::search_suggest;
use crate::ui::components::search_suggest::SearchSuggestions;
use crate::ui::components::{ClickHandler, SelectHandler};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::input::{InputEvent, TextInput};
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::feeds::{self, FeedList, RowFn, ScrollKey, TrackedFeed};
use crate::ui::pages::search_filters::{
    AdvancedSearchRequest, SearchFilters, SearchFiltersHandle, advanced_search_requests, filters,
    set_filters,
};
use crate::ui::search_focus::{self, SearchFocusTarget};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{
    self, WithTextStyle, alpha, breakpoint, icon as icon_size, radius, search_header, size, space,
    type_scale, weight,
};
use gpui::{
    AnyElement, Context, Entity, FocusHandle, Length, MouseButton, Pixels, Render, Subscription,
    Window, div, prelude::*, px,
};

use self::advanced::{AdvancedForm, advanced_modal};
use self::views::{
    empty_state, list_rows, media_cells_from, media_row_count, media_rows, post_rows_highlighted,
    single_row, user_rows,
};

/// The key context that scopes the results list's j/k/Enter bindings.
const KEY_CONTEXT: &str = "search";

/// The five tab stops of the search strip. Home's header sits on 100, the
/// discovery column's field on 150, Explore's strip on 400 and the profile's
/// header on 500, so the search page takes the next free band.
const TAB_STOP_BASE: isize = 600;

/// The tabs of the search results page and the product each one asks X for.
const TABS: [(&str, SearchProduct); 5] = [
    ("Top", SearchProduct::Top),
    ("Latest", SearchProduct::Latest),
    ("People", SearchProduct::People),
    ("Media", SearchProduct::Media),
    ("Lists", SearchProduct::Lists),
];

/// How often the Latest tab asks for its newest results, so the reader can be
/// offered them behind x-web's pill instead of the list jumping.
const LATEST_REFRESH: Duration = Duration::from_secs(45);

/// How many recent Latest ids the refresh poller remembers for dedupe.
const LATEST_IDS_KEPT: usize = 100;

/// The Latest tab's index, which owns the refresh poller.
const LATEST_TAB: usize = 1;

/// The hint x-web prints under an empty result set, exactly as the 2026 DOM
/// spells it (including the typographic apostrophe). Its "Search settings"
/// phrase is a link on x-web; the settings pane is reachable from the header
/// menu here.
const SEARCH_HINT: &str = "Try searching for something else, or check your Search settings to see if they’re protecting you from potentially sensitive content.";

/// The search page before a query: the route's own name, from the served
/// bundle's label table ("Search"), over the sentence x-web prints under an
/// empty search field ("Try searching for people, lists, or keywords").
const SEARCH_HEADLINE: &str = "Search";

const SEARCH_HINT_EMPTY: &str = "Try searching for people, lists, or keywords";

/// What the advanced form says when it has nothing to search for.
const ADVANCED_EMPTY: &str = "Add a word, an account or a date to search for";

/// The empty result's headline. x-web's bundle builds it as
/// `'No results for "' + query + '"'` (straight quotes, no trimming), so a
/// query with stray spaces is trimmed first and nothing is escaped.
fn empty_headline(query: &str) -> String {
    format!("No results for \"{}\"", query.trim())
}

/// Search results: one paged feed per tab, with the query in the header pill.
#[expect(
    clippy::struct_excessive_bools,
    reason = "the dialogs, menu, settings pane and focus flag are independent switches"
)]
pub struct SearchPage {
    query: String,
    tab: usize,
    feeds: [Option<TrackedFeed>; TABS.len()],
    feed_subscriptions: Vec<Subscription>,
    input: Entity<TextInput>,
    _input_subscription: Subscription,
    /// The query to put in the input on the next render; the page can open
    /// from a trend or a tag without a window to set the text in.
    prefill: Option<String>,
    list: FeedList,
    /// The People and Location filters the discovery column sets.
    filters: SearchFilters,
    /// Tab stops for the strip: one per tab, in x-web's order.
    tab_focus: [FocusHandle; TABS.len()],
    /// `XRS_TAB_STEP=<delta>` steps the strip once after the first render, so
    /// a capture can show the moved tab and its focus ring.
    tab_step_aid: Option<isize>,
    /// `XRS_SEARCH_SUBMIT=<text>` submits once after the first render, so a
    /// capture can show a new query on the same tab.
    submit_aid: Option<String>,
    /// `XRS_FEED_MORE=1` asks for the next page once after the first one lands,
    /// so a capture can show the paging footer without scrolling.
    more_aid: bool,
    /// The query whose relevance question was answered; its row stays hidden
    /// until a different query runs (x-web removes it after an answer).
    relevance_answered: Option<String>,
    /// The dropdown under the header pill.
    suggest: Entity<SearchSuggestions>,
    /// Keeps the page repainting with the panel's open state.
    _suggest_subscription: Subscription,
    /// The advanced search form, while its dialog is open.
    advanced: Option<AdvancedForm>,
    /// The narrow filter sheet, while it is open.
    filters_open: bool,
    /// The header's overflow menu, while it is open.
    menu_open: bool,
    /// Set by the shell's slash request; the next render focuses the pill.
    focus_search: bool,
    /// The last slash-request generation this page acted on.
    focus_seen: u64,
    /// Keyboard focus for the results list, so j/k/Enter reach it.
    focus: FocusHandle,
    /// Whether the page has taken focus once, like the inbox/Explore lists.
    grabbed_focus: bool,
    /// A written safe-search switch clears the loaded tabs; held so the
    /// subscription lives as long as the page.
    _settings_subscription: Option<Subscription>,
    /// The row the keyboard selected, as an index into the current tab's rows.
    selected: Option<usize>,
    /// Enter in any form field submits the form.
    advanced_subscriptions: Vec<Subscription>,
    /// Set when the dialog opens, so the first field takes focus on the next
    /// render (a page cannot focus a field it has not painted).
    focus_advanced: bool,
    /// Set when the dialog closes, so the header's overflow button takes
    /// focus back on the next render (Escape returns it to its opener).
    focus_more_after_close: bool,
    /// The header's overflow button, the sheet's opener and its focus target
    /// on close.
    more_focus: FocusHandle,
    /// The last advanced search request the page acted on.
    advanced_seen: u64,
    /// How many Latest results arrived while the reader was scrolled away.
    new_posts: usize,
    /// The fresh posts' authors' avatars, for the pill's facepile.
    new_post_avatars: Vec<String>,
    /// The Latest feed's known ids, newest first, for the refresh poller.
    latest_ids: Vec<String>,
    /// Guards the poller when a reload starts a newer one.
    latest_generation: u64,
    _filters_subscription: Subscription,
    _advanced_subscription: Subscription,
    _focus_subscription: Subscription,
}

impl SearchPage {
    /// Builds the page for `query`, opening the Top tab.
    #[expect(
        clippy::too_many_lines,
        reason = "one constructor wires the input, filters, overlays and first tab"
    )]
    pub fn new(query: String, cx: &mut Context<'_, Self>) -> Self {
        // x-web's search pill puts the text 34px inside its left edge: 12px of
        // pill padding, the 20px magnifier box and no gap. The field carries
        // no padding of its own (the pill supplies it).
        let input = cx.new(|cx| TextInput::new(cx, "Search").padding(px(0.0)));
        let input_subscription = cx.subscribe(&input, |page, _, event: &InputEvent, cx| {
            match event {
                InputEvent::Submit(text) => page.run_query(text.clone(), cx),
                // A focused field is the one that takes the compact header's
                // overflow slot, so the page must repaint when focus moves.
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
                _ => {}
            }
        });
        let filters_subscription =
            cx.observe_global::<SearchFiltersHandle>(SearchPage::on_filters_changed);
        let advanced_subscription =
            cx.observe_global::<AdvancedSearchRequest>(SearchPage::on_advanced_request);
        let focus_subscription =
            cx.observe_global::<search_focus::SearchFocusRequest>(|page, cx| {
                let (generation, target) = search_focus::latest(cx);
                if target == SearchFocusTarget::Page && generation != page.focus_seen {
                    page.focus_seen = generation;
                    page.focus_search = true;
                    cx.notify();
                }
            });
        // A written safe-search switch changes what X returns, so the results
        // on screen are stale: drop them and ask again (x-web's
        // clearAllSearchResults).
        let settings_subscription = service::bus(cx).map(|bus| {
            cx.subscribe(&bus, |page: &mut Self, _bus, event: &ServiceEvent, cx| {
                if matches!(event, ServiceEvent::SearchSettingsChanged) {
                    page.clear_results(cx);
                }
            })
        });
        let suggest = cx.new(|cx| SearchSuggestions::new(input.clone(), cx));
        // The header pill widens while the dropdown is open, so the page must
        // repaint whenever the panel opens or closes (Escape, a click away).
        let suggest_subscription = cx.observe(&suggest, |_, _, cx| cx.notify());
        let mut page = Self {
            query,
            tab: 0,
            suggest,
            _suggest_subscription: suggest_subscription,
            feeds: std::array::from_fn(|_| None),
            feed_subscriptions: Vec::new(),
            input,
            _input_subscription: input_subscription,
            _settings_subscription: settings_subscription,
            prefill: None,
            list: FeedList::new(),
            filters: filters(cx),
            tab_step_aid: crate::dev_aid::value("XRS_TAB_STEP")
                .and_then(|delta| delta.trim().parse().ok()),
            tab_focus: std::array::from_fn(|ix| {
                crate::ui::components::tab_stop(cx, TAB_STOP_BASE + ix.cast_signed())
            }),
            submit_aid: crate::dev_aid::value("XRS_SEARCH_SUBMIT")
                .filter(|text| !text.trim().is_empty()),
            more_aid: crate::dev_aid::value("XRS_FEED_MORE").is_some(),
            relevance_answered: None,
            advanced: None,
            filters_open: false,
            menu_open: false,
            focus_search: false,
            focus_seen: 0,
            focus: cx.focus_handle(),
            grabbed_focus: false,
            selected: None,
            advanced_subscriptions: Vec::new(),
            focus_advanced: false,
            focus_more_after_close: false,
            more_focus: cx.focus_handle(),
            advanced_seen: advanced_search_requests(cx),
            new_posts: 0,
            new_post_avatars: Vec::new(),
            latest_ids: Vec::new(),
            latest_generation: 0,
            _filters_subscription: filters_subscription,
            _advanced_subscription: advanced_subscription,
            _focus_subscription: focus_subscription,
        };
        // `XRS_SEARCH_TAB` opens a tab directly (0 Top … 4 Lists), for shots.
        if let Ok(tab) = crate::dev_aid::value("XRS_SEARCH_TAB")
            .unwrap_or_default()
            .parse::<usize>()
        {
            page.tab = tab.min(TABS.len().saturating_sub(1));
        }
        // A deep link's `f=` parameter asks for a tab through the navigator's
        // one-shot intent; it wins over the screenshot aid.
        if let Some(tab) = nav::take_tab(cx) {
            log::debug!("search page: opening tab {tab} from a tab intent");
            page.tab = tab.min(TABS.len().saturating_sub(1));
        }
        page.prefill = Some(page.query.clone());
        page.open_tab(cx);
        // Screenshot aids: a run cannot type, so it can open the advanced form
        // or the suggestion panel on the first render.
        if crate::dev_aid::aid("XRS_SEARCH_ADVANCED").is_some() {
            page.open_advanced(cx);
        }
        // `XRS_SEARCH_FILTERS` opens the narrow filter sheet for a shot.
        if crate::dev_aid::aid("XRS_SEARCH_FILTERS").is_some() {
            page.filters_open = true;
        }
        // `XRS_SEARCH_MENU` and `XRS_SEARCH_SETTINGS` open those overlays.
        if crate::dev_aid::aid("XRS_SEARCH_MENU").is_some() {
            page.menu_open = true;
        }
        if crate::dev_aid::aid("XRS_SEARCH_SETTINGS").is_some() {
            crate::shell::search_settings_sheet::open(cx);
        }
        if let Some(text) = crate::dev_aid::aid("XRS_SUGGEST") {
            let text = text.to_string_lossy().into_owned();
            // A lone "-" opens the recents, the way an empty field does.
            let text = if text == "-" { String::new() } else { text };
            page.suggest
                .update(cx, |suggest, cx| suggest.seed(&text, cx));
        }
        // `XRS_SUGGEST_CLEAR` opens the recents' clear-all question, which
        // otherwise needs a click on the dropdown's Clear all row.
        if crate::dev_aid::aid("XRS_SUGGEST_CLEAR").is_some() {
            page.suggest.update(cx, SearchSuggestions::ask_clear);
        }
        page
    }

    /// The feed backing the selected tab, if the tab has been opened.
    fn active_feed(&self) -> Option<&TrackedFeed> {
        self.feeds.get(self.tab).and_then(Option::as_ref)
    }

    /// Switches tabs, opening the feed the tab needs on first use.
    /// Moves the strip one tab left or right, clamped at either end: the
    /// Left/Right keys x-web binds on its tablist. The tab is selected and
    /// takes the focus ring, so Tab continues from it.
    pub(super) fn move_tab(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let next = step_tab(self.tab, delta);
        if next == self.tab {
            return;
        }
        self.select_tab(next, cx);
        crate::ui::focus_visible::note_keyboard();
        self.tab_focus[next].focus(window, cx);
    }

    fn select_tab(&mut self, tab: usize, cx: &mut Context<'_, Self>) {
        if tab >= TABS.len() {
            return;
        }
        self.tab = tab;
        self.selected = None;
        self.new_post_avatars.clear();
        self.open_tab(cx);
        cx.notify();
    }

    /// Opens the selected tab's feed when it has none yet.
    fn open_tab(&mut self, cx: &mut Context<'_, Self>) {
        let Some(query) = usable_query(&self.query) else {
            return;
        };
        if self.feeds.get(self.tab).is_some_and(Option::is_some) {
            return;
        }
        let product = TABS
            .get(self.tab)
            .map_or(SearchProduct::Top, |(_, product)| *product);
        let mut subscriptions = std::mem::take(&mut self.feed_subscriptions);
        let tracked = TrackedFeed::open(
            FeedKind::Search {
                query: self.filters.apply(&query),
                product,
            },
            cx,
            &mut subscriptions,
        );
        self.feed_subscriptions = subscriptions;
        if product == SearchProduct::Latest {
            let feed = tracked.feed.clone();
            self.feed_subscriptions
                .push(cx.observe(&feed, move |page, feed, cx| {
                    page.note_latest(&feed, cx);
                }));
            self.start_latest_watch(query.clone(), cx);
        }
        if let Some(slot) = self.feeds.get_mut(self.tab) {
            *slot = Some(tracked);
        }
    }

    /// Drops every loaded result tab and reopens the selected one.
    fn clear_results(&mut self, cx: &mut Context<'_, Self>) {
        self.feeds = std::array::from_fn(|_| None);
        self.feed_subscriptions.clear();
        self.selected = None;
        self.open_tab(cx);
        cx.notify();
    }

    /// Remembers the Latest feed's first page ids, the baseline the refresh
    /// poller compares against.
    fn note_latest(&mut self, feed: &Entity<Feed>, cx: &mut Context<'_, Self>) {
        let posts = feed.read(cx).posts();
        if self.latest_ids.is_empty() && !posts.is_empty() {
            self.latest_ids = posts
                .iter()
                .take(LATEST_IDS_KEPT)
                .map(|post| post.id.clone())
                .collect();
        }
    }

    /// Polls the newest Latest results so they can arrive behind the pill
    /// instead of making the list jump.
    fn start_latest_watch(&mut self, query: String, cx: &mut Context<'_, Self>) {
        self.latest_generation = self.latest_generation.wrapping_add(1);
        let generation = self.latest_generation;
        let kind = FeedKind::Search {
            query: self.filters.apply(&query),
            product: SearchProduct::Latest,
        };
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LATEST_REFRESH).await;
                let task = cx.update(|cx| Feed::newest_page(&kind, cx));
                let Ok(newest) = task.await else {
                    continue;
                };
                let alive = this
                    .update(cx, |page, cx| {
                        page.apply_latest(generation, newest.posts, cx);
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    /// Prepends newest results the feed does not show yet, and counts them in
    /// the pill while the reader is scrolled away from the top.
    fn apply_latest(&mut self, generation: u64, posts: Vec<Post>, cx: &mut Context<'_, Self>) {
        if generation != self.latest_generation {
            return;
        }
        let Some(feed) = self
            .feeds
            .get(LATEST_TAB)
            .and_then(Option::as_ref)
            .map(|tracked| tracked.feed.clone())
        else {
            return;
        };
        if self.latest_ids.is_empty() {
            self.latest_ids = posts
                .iter()
                .take(LATEST_IDS_KEPT)
                .map(|post| post.id.clone())
                .collect();
            return;
        }
        let fresh = fresh_posts(&self.latest_ids, &posts);
        if fresh.is_empty() {
            return;
        }
        let count = fresh.len();
        let fresh_avatars: Vec<String> = fresh
            .iter()
            .take(3)
            .map(|post| post.author.avatar_url.clone())
            .filter(|url| !url.is_empty())
            .collect();
        for post in fresh.into_iter().rev() {
            feed.update(cx, |feed, cx| feed.prepend(post.clone(), cx));
        }
        self.latest_ids = posts
            .iter()
            .take(LATEST_IDS_KEPT)
            .map(|post| post.id.clone())
            .collect();
        if self.tab == LATEST_TAB && !self.list.is_at_top() {
            self.new_posts += count;
            for avatar in fresh_avatars {
                if self.new_post_avatars.len() < 3 && !self.new_post_avatars.contains(&avatar) {
                    self.new_post_avatars.push(avatar);
                }
            }
        }
        cx.notify();
    }

    /// Clears the pill and returns to the newest row.
    fn show_new_posts(&mut self, cx: &mut Context<'_, Self>) {
        self.list.scroll_to_top();
        self.new_posts = 0;
        self.new_post_avatars.clear();
        cx.notify();
    }

    /// Opens the Search settings dialog; the no-results hint links it.
    fn settings_action(cx: &mut Context<'_, Self>) -> ClickHandler {
        let _ = cx;
        Rc::new(|_, cx| crate::shell::search_settings_sheet::open(cx))
    }

    /// Runs a submitted query. The tab set restarts at Top for a new query,
    /// while resubmitting the current one refetches the tab on screen.
    fn run_query(&mut self, text: String, cx: &mut Context<'_, Self>) {
        let query = text.trim().to_owned();
        if query.is_empty() {
            return;
        }
        if query == self.query {
            if let Some(tracked) = self.active_feed() {
                tracked.feed.update(cx, Feed::refresh);
            }
            return;
        }
        // A different query is a different page, so Back returns to the one
        // that ran before it; its relevance question starts unanswered.
        self.query.clone_from(&query);
        self.relevance_answered = None;
        // x-web keeps the tab when the header's box submits a new query: the
        // URL keeps its f=, so the rebuilt page opens the same one.
        nav::request_tab(cx, self.tab);
        log::debug!(
            "search: submitting {query} on tab {} (f={})",
            self.tab,
            nav::search_tab_param(self.tab)
        );
        nav::navigate(cx, Route::Search(query));
    }

    /// Records an answer to the relevance question.
    ///
    /// x-web posts the answer to the endpoint the question names
    /// (`/2/timeline/feedback.json` with `SearchRelevant` or
    /// `SearchNotRelevant`), shows its confirmation and removes the row; the
    /// page does the same, and the question returns only for a new query.
    fn answer_relevance(
        &mut self,
        question: &crate::data::RelevancePrompt,
        answer: relevance::Relevance,
        cx: &mut Context<'_, Self>,
    ) {
        log::debug!(
            "search relevance answer {} for query {}",
            answer.feedback_type(),
            self.query
        );
        service::search_feedback(
            answer.endpoint(question),
            answer.feedback_type(),
            &question.confirmation,
            cx,
        );
        self.relevance_answered = Some(self.query.clone());
        cx.notify();
    }

    /// The keyboard shortcut's step: moves the selected row by `delta`,
    /// clamped to the tab's loaded rows. Typing in a field wins, so j/k stay
    /// letters there.
    fn step_selection(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        if crate::ui::input::any_focused(cx) {
            return;
        }
        let count = self.selectable_row_count(cx);
        self.selected = next_row(self.selected, count, delta);
        cx.notify();
    }

    /// Opens the row Enter selected the way clicking it would.
    fn open_selected(&mut self, cx: &mut Context<'_, Self>) {
        if crate::ui::input::any_focused(cx) {
            return;
        }
        let Some(ix) = self.selected else {
            return;
        };
        let Some(feed) = self.active_feed().map(|tracked| tracked.feed.clone()) else {
            return;
        };
        let route = {
            let state = feed.read(cx);
            match self.product() {
                SearchProduct::People => state.users().get(ix).map(people_route),
                SearchProduct::Lists => state
                    .lists()
                    .get(ix)
                    .map(|list| Route::List(list.id.clone())),
                SearchProduct::Media => media_row_post(state, ix).map(Route::Post),
                SearchProduct::Top | SearchProduct::Latest => state
                    .posts()
                    .get(ix)
                    .map(|post| Route::Post(post.id.clone())),
            }
        };
        if let Some(route) = route {
            nav::navigate(cx, route);
        }
    }

    /// How many rows the current tab has loaded, for the j/k selection.
    /// Applies one of x-web's timeline scroll keys to the results list.
    pub(crate) fn scroll_keys(&mut self, key: ScrollKey, cx: &mut Context<'_, Self>) {
        self.list.scroll_key(key);
        cx.notify();
    }

    fn selectable_row_count(&self, cx: &Context<'_, Self>) -> usize {
        let Some(tracked) = self.active_feed() else {
            return 0;
        };
        let feed = tracked.feed.read(cx);
        match self.product() {
            SearchProduct::People => feed.users().len(),
            SearchProduct::Lists => feed.lists().len(),
            SearchProduct::Media => media_cells_from(feed).len().div_ceil(MEDIA_COLUMNS),
            SearchProduct::Top | SearchProduct::Latest => feeds::post_row_count(feed, None),
        }
    }

    /// The rows the selected tab renders.
    fn rows(&self, p: Pal, cx: &mut Context<'_, Self>) -> RowFn {
        let settings = Self::settings_action(cx);
        let Some(tracked) = self.active_feed() else {
            return single_row(empty_state(
                p,
                SEARCH_HEADLINE,
                SEARCH_HINT_EMPTY,
                Rc::clone(&settings),
            ));
        };
        let empty = empty_state(p, &self.empty_message(), SEARCH_HINT, settings);
        let feed = &tracked.feed;
        // The relevance question the Top page carried stays where X put it
        // until it is answered (x-web posts the answer and removes the row).
        let relevance = (self.product() == SearchProduct::Top
            && relevance::shows_bar(self.relevance_answered.as_deref(), &self.query))
        .then(|| {
            let weak = cx.weak_entity();
            Rc::new(
                move |question: &crate::data::RelevancePrompt,
                      answer: relevance::Relevance,
                      _window: &mut Window,
                      cx: &mut gpui::App| {
                    if let Some(page) = weak.upgrade() {
                        page.update(cx, |page, cx| page.answer_relevance(question, answer, cx));
                    }
                },
            ) as relevance::AnswerHandler
        });
        let inner = match self.product() {
            SearchProduct::People => user_rows(feed, p, empty),
            SearchProduct::Lists => list_rows(feed, p, empty),
            SearchProduct::Media => media_rows(feed, p, empty),
            SearchProduct::Top => {
                post_rows_highlighted(feed, self.query.clone(), p, empty, relevance)
            }
            SearchProduct::Latest => {
                post_rows_highlighted(feed, self.query.clone(), p, empty, None)
            }
        };
        // j/k selection draws chrome's focus outline just outside the row, in
        // a relative wrapper so the list's metrics never change.
        let selected = self.selected;
        Rc::new(move |ix, window, cx| {
            let row = inner(ix, window, cx);
            if selected == Some(ix) {
                div()
                    .relative()
                    .w_full()
                    .child(row)
                    .child(crate::ui::components::focus_outline_shaped(p, Pixels::ZERO))
                    .into_any_element()
            } else {
                row
            }
        })
    }

    /// The product behind the selected tab.
    fn product(&self) -> SearchProduct {
        TABS.get(self.tab)
            .map_or(SearchProduct::Top, |(_, product)| *product)
    }

    /// The headline a tab shows once it loaded nothing. x-web uses the same
    /// one on every tab: `No results for "query"`.
    fn empty_message(&self) -> String {
        empty_headline(&self.query)
    }
    /// The first render's aids: the route's query, a requested focus, the
    /// list's one-time focus and the advanced form's first field.
    fn settle_first_render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(text) = self.submit_aid.take() {
            self.run_query(text, cx);
        }
        // The route supplies the query, but a page cannot write into the input
        // until it has a window; the first render does it.
        if let Some(text) = self.prefill.take() {
            self.input
                .update(cx, |input, cx| input.set_text(text, window, cx));
        }
        if self.focus_search {
            self.focus_search = false;
            self.input.update(cx, |input, cx| input.focus(window, cx));
        }
        // The results list takes keyboard focus once, so j/k and Enter reach
        // it without a click (the inbox and Explore do the same).
        if !self.grabbed_focus {
            self.grabbed_focus = true;
            self.focus.focus(window, cx);
        }
        let selectable = self.selectable_row_count(cx);
        if self.selected.is_some_and(|ix| ix >= selectable) {
            self.selected = None;
        }
        if self.focus_advanced
            && let Some(form) = self.advanced.as_ref()
        {
            self.focus_advanced = false;
            let first = form.all.clone();
            first.update(cx, |input, cx| input.focus(window, cx));
        }
        if self.focus_more_after_close {
            self.focus_more_after_close = false;
            crate::ui::focus_visible::note_keyboard();
            self.more_focus.focus(window, cx);
        }
        if let Some(delta) = self.tab_step_aid.take() {
            self.move_tab(delta, window, cx);
        }
    }

    /// `XRS_FEED_MORE=1`: asks for the next page once the first one has rows,
    /// so a capture can show the paging footer without a pointer.
    fn feed_more_aid(&mut self, cx: &mut Context<'_, Self>) {
        let more_due = self.more_aid
            && self.active_feed().is_some_and(|tracked| {
                let feed = tracked.feed.read(cx);
                feed.has_more() && !feed.is_loading() && !feed.is_loading_more()
            });
        if !more_due {
            return;
        }
        self.more_aid = false;
        if let Some(tracked) = self.active_feed() {
            tracked.feed.update(cx, Feed::load_more);
        }
    }

    /// The number of list items the selected tab renders right now.
    fn item_count(&self, cx: &Context<'_, Self>) -> usize {
        let Some(tracked) = self.active_feed() else {
            return 1;
        };
        let feed = tracked.feed.read(cx);
        let loaded = match self.product() {
            SearchProduct::People => feed.users().len(),
            SearchProduct::Lists => feed.lists().len(),
            SearchProduct::Media => return media_row_count(feed),
            SearchProduct::Top | SearchProduct::Latest => {
                return feeds::post_row_count(feed, None);
            }
        };
        loaded + usize::from(loaded == 0 || feeds::is_pending(feed))
    }

    /// Refetches when the discovery column changes the filters.
    fn on_filters_changed(&mut self, cx: &mut Context<'_, Self>) {
        let current = filters(cx);
        if current == self.filters {
            return;
        }
        self.filters = current;
        self.reload(cx);
    }

    /// Opens the advanced form when something asks for it.
    fn on_advanced_request(&mut self, cx: &mut Context<'_, Self>) {
        let seen = advanced_search_requests(cx);
        if seen == self.advanced_seen {
            return;
        }
        self.advanced_seen = seen;
        self.open_advanced(cx);
    }

    /// Opens a blank advanced search form, focused on its first field.
    fn open_advanced(&mut self, cx: &mut Context<'_, Self>) {
        let form = AdvancedForm::new(cx);
        let mut subscriptions = Vec::with_capacity(12);
        for input in form.inputs() {
            subscriptions.push(cx.subscribe(input, |page, _, event: &InputEvent, cx| {
                match event {
                    InputEvent::Submit(_) => page.submit_advanced(cx),
                    // A field swallows Escape as an action, so the sheet hears
                    // it here rather than through the key bubbling.
                    InputEvent::Escape => page.close_advanced(cx),
                    _ => {}
                }
            }));
        }
        self.advanced_subscriptions = subscriptions;
        self.advanced = Some(form);
        self.focus_advanced = true;
        cx.notify();
    }

    /// Empties every field of the open form.
    pub(super) fn clear_advanced(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(form) = self.advanced.as_mut() else {
            return;
        };
        for input in form.inputs() {
            input.update(cx, |input, cx| input.clear(window, cx));
        }
        cx.notify();
    }
    /// Closes the advanced form without searching.
    fn close_advanced(&mut self, cx: &mut Context<'_, Self>) {
        self.advanced = None;
        self.advanced_subscriptions.clear();
        // x-web returns focus to the button that opened the sheet.
        self.focus_more_after_close = true;
        cx.notify();
    }

    /// Runs the form: the composed query replaces the one in the header, and
    /// the filters reset because the form spells out its own narrowing.
    fn submit_advanced(&mut self, cx: &mut Context<'_, Self>) {
        let Some(query) = self.advanced.as_ref().map(|form| form.values(cx).query()) else {
            return;
        };
        if query.is_empty() {
            toast::show_message(cx, ADVANCED_EMPTY);
            return;
        }
        self.advanced = None;
        self.advanced_subscriptions.clear();
        set_filters(cx, SearchFilters::default());
        nav::navigate(cx, Route::Search(query));
    }

    /// Drops every feed and refetches the tab on screen.
    fn reload(&mut self, cx: &mut Context<'_, Self>) {
        if usable_query(&self.query).is_none() {
            cx.notify();
            return;
        }
        self.feeds = std::array::from_fn(|_| None);
        self.feed_subscriptions.clear();
        self.selected = None;
        self.new_post_avatars.clear();
        self.open_tab(cx);
        cx.notify();
    }
}

impl SearchPage {
    /// The sticky header: a back arrow, the query pill and the overflow
    /// button, on x-web's 8px insets (search.png). It carries no hairline
    /// because the tab bar draws one.
    fn header(
        &mut self,
        p: Pal,
        dark: bool,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let back: ClickHandler = Rc::new(|_, cx| nav::navigate(cx, Route::Back));
        // x-web's focused pill turns its hairline to the accent (the 480
        // typeahead shot borders it in rgb(29,155,240) and leaves the
        // magnifier grey); only the compact layout also widens it, and only
        // while the dropdown is open (Escape closes it and the dots return).
        let focused = self.input.read(cx).is_focused(window);
        let expanded = search_pill_expanded(self, window, cx);
        let translucency = if dark {
            alpha::TRANSLUCENT_DARK
        } else {
            alpha::TRANSLUCENT_LIGHT
        };
        div()
            .h(size::HEADER())
            .flex_shrink_0()
            .flex()
            // x-web starts the 44px pill at the header's 8px top padding, level
            // with the 36px buttons, and lets it run to the tabs.
            .items_start()
            .pl(space::SM())
            .pr(if expanded {
                space::LG()
            } else {
                search_header::RIGHT_INSET()
            })
            .pt(space::SM())
            .bg(tokens::with_alpha(p.bg, translucency))
            .child(round_button("search-back", Icon::ArrowLeft, p, back))
            // The margin replaces the row gap, so the pill keeps the flex growth
            // that lets it fill the space between the two buttons.
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ml(search_header::BACK_GAP())
                    .child(self.pill(p, focused, cx)),
            )
            .when(!expanded, |el| {
                el.child(
                    div()
                        .ml(search_header::MORE_GAP())
                        .child(self.more_button(p, window, cx)),
                )
            })
            .into_any_element()
    }

    /// The pill's clear cross: x-web shows it in a focused field with text and
    /// empties the query, which puts the recents back in the open panel.
    fn clear_query(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.input.update(cx, |input, cx| input.clear(window, cx));
        cx.notify();
    }

    /// The overflow button: x-web puts Advanced search and Search settings
    /// behind it (and, below the sidebar breakpoint, the filter sheet).
    fn more_button(&self, p: Pal, window: &Window, cx: &mut Context<'_, Self>) -> AnyElement {
        let button = div()
            .id("search-more")
            .size(search_header::BUTTON())
            .flex_shrink_0()
            .rounded(radius::PILL())
            .flex()
            .items_center()
            .justify_center()
            .hover(move |style| style.bg(p.hover))
            .on_click(cx.listener(|page, _, _, cx| {
                page.menu_open = !page.menu_open;
                cx.notify();
            }))
            .child(icon_el(Icon::More, p.fg, icon_size::SM()));
        // The button takes focus back when a sheet closes, so it carries
        // chrome's ring while it holds it.
        crate::ui::components::track_focus_ring(button, Some(&self.more_focus), window, p)
            .into_any_element()
    }

    /// The outlined 44px pill holding the search icon and the live input.
    fn pill(&self, p: Pal, focused: bool, cx: &mut Context<'_, Self>) -> AnyElement {
        div()
            .h(size::SEARCH_PILL())
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            // x-web's search text sits 34px in (14px of padding, the 16px
            // magnifier box and a 4px gap; its ink starts at 15.5) and its
            // clear cross 16px from the right edge.
            .pl(space::MD() + space::XXS())
            .pr(space::LG())
            .gap(space::XS())
            .rounded(radius::PILL())
            .bg(p.bg)
            .border_1()
            .border_color(if focused { p.accent } else { p.border })
            .child(icon_el(
                Icon::Search,
                p.fg_secondary,
                tokens::search_pill::ICON(),
            ))
            .child(div().flex_1().min_w_0().child(self.input.clone()))
            .when(focused && !self.input.read(cx).text().is_empty(), |el| {
                el.child(
                    div()
                        .id("search-clear")
                        .ml(space::XS())
                        .size(size::SEARCH_CLEAR())
                        .flex_shrink_0()
                        .rounded(radius::PILL())
                        .bg(p.fg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_click(cx.listener(|page, _, window, cx| page.clear_query(window, cx)))
                        .child(icon_el(Icon::Close, p.bg, icon_size::CLEAR_GLYPH())),
                )
            })
            .into_any_element()
    }

    /// The five equal-width tabs, the selected one underlined in the accent.
    fn tabs(&self, p: Pal, window: &Window, cx: &mut Context<'_, Self>) -> AnyElement {
        let weak = cx.weak_entity();
        let select: SelectHandler = Rc::new(move |tab, window, cx| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, |page, cx| {
                    page.select_tab(tab, cx);
                    if let Some(handle) = page.tab_focus.get(tab) {
                        handle.focus(window, cx);
                    }
                });
            }
        });
        let mut bar = div()
            .flex()
            .h(crate::ui::components::header::header_row())
            .flex_shrink_0()
            .w_full()
            .border_b_1()
            .border_color(p.divider);
        for (ix, (label, _)) in TABS.iter().enumerate() {
            bar = bar.child(tab_item(
                ix,
                label,
                ix == self.tab,
                &self.tab_focus[ix],
                p,
                window,
                Rc::clone(&select),
            ));
        }
        bar.into_any_element()
    }
}

impl Render for SearchPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        self.settle_first_render(window, cx);
        let p = theme::pal(cx);
        let dark = common::is_dark(cx);
        let narrow = window.viewport_size().width < breakpoint::SIDEBAR;
        let header = self.header(p, dark, window, cx);
        let rows = self.rows(p, cx);
        let count = self.item_count(cx);
        self.list.sync(count);
        self.feed_more_aid(cx);
        if let Some(tracked) = self.active_feed() {
            self.list.set_load_more(&tracked.feed);
        }
        let new_posts = self.new_posts;
        let new_posts_avatars = self.new_post_avatars.clone();
        let body = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.tabs(p, window, cx))
            .child(self.list.render(rows, cx))
            .when(self.tab == LATEST_TAB && new_posts > 0, |el| {
                el.child(new_posts_pill(new_posts, &new_posts_avatars, p, cx))
            });
        let page = common::page(p, header, body.into_any_element());
        // The advanced search form floats over the results.
        let overlay = self
            .advanced
            .as_ref()
            .map(|form| advanced_modal(form, p, window, cx));
        let filters = self.filters_open.then(|| filters::filter_sheet(p, cx));
        let menu = self.menu_open.then(|| menu::menu(p, narrow, cx));
        // The search dropdown hangs under the header pill and paints over the
        // tabs and results, so it is a sibling drawn last.
        let (left, right) = suggest_insets(search_pill_expanded(self, window, cx));
        div()
            .relative()
            .size_full()
            .child(page)
            .child(search_suggest::panel_at(
                // x-web hangs the dropdown 2px under the 53px header (fresh
                // 1100 probe: the first row starts at 55.5).
                size::HEADER() + space::XXS(),
                left,
                right,
                self.suggest.clone(),
            ))
            .when_some(overlay, ParentElement::child)
            .when_some(filters, ParentElement::child)
            .when_some(menu, ParentElement::child)
            .when_some(
                self.list.scrollbar_overlay(window, cx),
                ParentElement::child,
            )
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|page, _: &NextPost, _, cx| page.step_selection(1, cx)))
            .on_action(cx.listener(|page, _: &PreviousPost, _, cx| page.step_selection(-1, cx)))
            .on_action(cx.listener(|page, _: &OpenSelected, _, cx| page.open_selected(cx)))
            .on_action(
                cx.listener(|page, _: &crate::shell::actions::PreviousTab, window, cx| {
                    page.move_tab(-1, window, cx);
                }),
            )
            .on_action(
                cx.listener(|page, _: &crate::shell::actions::NextTab, window, cx| {
                    page.move_tab(1, window, cx);
                }),
            )
    }
}

/// x-web's new-posts pill over the top of the Latest results. The relative
/// box starts under the tabs, so the pill sits 16px into it like the live
/// page.
fn new_posts_pill(
    count: usize,
    avatars: &[String],
    p: Pal,
    cx: &mut Context<'_, SearchPage>,
) -> AnyElement {
    let page = cx.entity();
    let on_click: ClickHandler = Rc::new(move |_, cx| {
        page.update(cx, SearchPage::show_new_posts);
    });
    div()
        .absolute()
        // The body starts under the 53px search bar; the tabs are 54, so the
        // pill sits 16px below them (x-web lands on 122 for the live page).
        .top(crate::ui::components::header::header_row() + space::LG())
        .left(space::SM())
        .right(space::SM())
        .flex()
        .justify_center()
        .child(crate::ui::components::new_posts::new_posts_pill(
            "search-new-posts",
            crate::ui::components::new_posts::new_posts_label(count),
            avatars,
            p,
            None,
            on_click,
        ))
        .into_any_element()
}

/// Whether the compact header hands the overflow button's slot to the search
/// field. x-web does it while the field is focused and its dropdown is open,
/// below the sidebar breakpoint; Escape closes the panel and the dots return.
fn pill_expanded(narrow: bool, open: bool, focused: bool) -> bool {
    narrow && open && focused
}

/// The live reading of the predicate above.
fn search_pill_expanded(page: &SearchPage, window: &Window, cx: &Context<'_, SearchPage>) -> bool {
    pill_expanded(
        window.viewport_size().width < breakpoint::SIDEBAR,
        page.suggest.read(cx).is_open(),
        page.input.read(cx).is_focused(window),
    )
}

/// The header pill's horizontal offsets, so the dropdown lines up with it:
/// the 8px inset, the back button and the row gaps on each side. An expanded
/// pill drops the overflow button and its gap, so both take the header's 16px
/// right inset.
fn suggest_insets(expanded: bool) -> (Pixels, Pixels) {
    let left = space::SM() + search_header::BUTTON() + search_header::BACK_GAP();
    let right = if expanded {
        space::LG()
    } else {
        search_header::RIGHT_INSET() + search_header::BUTTON() + search_header::MORE_GAP()
    };
    (left, right)
}

/// A 36px circular icon button with the X hover wash (x-web's search header).
fn round_button(id: &'static str, icon: Icon, p: Pal, handler: ClickHandler) -> AnyElement {
    div()
        .id(id)
        .size(search_header::BUTTON())
        .flex_shrink_0()
        .rounded(radius::PILL())
        .flex()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(p.hover))
        .on_click(move |_, window, app| handler(window, app))
        .child(icon_el(icon, p.fg, icon_size::SM()))
        .into_any_element()
}

/// One search tab: a centred label with X's 56px accent underline, flush to
/// the bottom edge of the bar.
#[expect(
    clippy::too_many_arguments,
    reason = "one tab needs its label, state, stop, palette, window and select handler"
)]
fn tab_item(
    ix: usize,
    label: &str,
    selected: bool,
    focus: &FocusHandle,
    p: Pal,
    window: &Window,
    select: SelectHandler,
) -> AnyElement {
    // x-web sizes a tab by its label (16px side padding) and lets the row
    // share the rest equally: flex 1 1 auto, so "People" is wider than
    // "Top" while the row still fits. The shrink matters at a narrow window
    // with big text (480 at 125/150%): the five labels then need more than
    // the column, and x-web's cells give their padding back rather than run
    // off the edge. The accent underline is only the label plus 3px each side.
    let tab = div()
        .id(("search-tab", ix))
        .flex_grow(1.0)
        .flex_shrink(1.0)
        .flex_basis(Length::Auto)
        // x-web's tab has `min-width: 56px` (the label floor, not the 80px
        // floor of the scrollable Home bar), so a short label's cell is never
        // squeezed under it before the free space is shared out.
        .min_w(size::TAB_LABEL())
        .h(size::HEADER())
        .px(space::LG())
        .flex()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(p.hover))
        // A press clears the ring before the click moves focus, as x-web's
        // :focus-visible does.
        .on_mouse_down(MouseButton::Left, |_, _, _| {
            crate::ui::focus_visible::note_pointer();
        })
        .on_click(move |_, window, cx| select(ix, window, cx))
        .child(
            div()
                .relative()
                .h_full()
                .px(size::TAB_LABEL_PAD())
                .flex()
                .items_center()
                .child(
                    div()
                        .with_text(type_scale::BODY())
                        .font_weight(if selected {
                            weight::BOLD
                        } else {
                            weight::REGULAR
                        })
                        .text_color(if selected { p.fg } else { p.fg_secondary })
                        .child(label.to_owned()),
                )
                // x-web's underline is the label box but never narrower than
                // its 56px minimum: the bar is centred and may overflow a short
                // label by a few pixels either side, which the tab's padding
                // absorbs.
                .when(selected, |el| {
                    el.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .w_full()
                                    .min_w(size::TAB_LABEL())
                                    .h(size::TAB_UNDERLINE())
                                    .rounded(radius::SM())
                                    .bg(p.accent),
                            ),
                    )
                }),
        );
    // x-web's tab strip paints its ring inside the tab, square, across the
    // label and the underline; the tab is one of the strip's five Tab stops.
    crate::ui::components::track_focus_ring_inset(tab, Some(focus), window, p).into_any_element()
}
/// The tab after `delta` steps: x-web's strip stops at either end rather
/// than wrapping.
fn step_tab(selected: usize, delta: isize) -> usize {
    let last = TABS.len().saturating_sub(1);
    let current = selected.min(last);
    if delta >= 0 {
        current.saturating_add(delta.unsigned_abs()).min(last)
    } else {
        current.saturating_sub(delta.unsigned_abs())
    }
}

/// The route Enter opens for a People row: the account's profile, the same
/// target the row's own click uses. The Follow pill keeps its mouse click, so
/// Enter can never toggle the follow instead of opening the account.
fn people_route(user: &crate::data::User) -> Route {
    Route::Profile(user.screen_name.clone())
}

/// The row j/k moves to from `current`, clamped to `count` rows.
fn next_row(current: Option<usize>, count: usize, delta: isize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let last = count.cast_signed() - 1;
    Some(match current {
        Some(ix) => (ix.cast_signed() + delta).clamp(0, last).cast_unsigned(),
        None if delta < 0 => last.cast_unsigned(),
        None => 0,
    })
}

/// The post owning `row` of the Media tab's grid: the flattened cells split
/// into rows of three, so a row n starts at cell n*3.
fn media_row_post(feed: &Feed, row: usize) -> Option<String> {
    let target = row.saturating_mul(MEDIA_COLUMNS);
    let mut seen = 0;
    for post in feed.posts() {
        seen += post.media.len();
        if target < seen {
            return Some(post.id.clone());
        }
    }
    None
}

/// The leading posts whose ids are not in `seen`.
fn fresh_posts<'a>(seen: &[String], posts: &'a [Post]) -> Vec<&'a Post> {
    posts
        .iter()
        .take_while(|post| !seen.contains(&post.id))
        .collect()
}

/// The trimmed query, or None when the page was opened without one.
fn usable_query(query: &str) -> Option<String> {
    let query = query.trim();
    (!query.is_empty()).then(|| query.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{
        SEARCH_HINT, TABS, empty_headline, fresh_posts, next_row, people_route, pill_expanded,
        suggest_insets, usable_query,
    };
    use crate::data::{Post, SearchProduct};
    use crate::ui::tokens::{search_header, space};

    #[test]
    fn every_filter_choice_changes_the_feed_query_and_round_trips_its_url() {
        use crate::shell::deep_link;
        use crate::ui::pages::search_filters::{LocationFilter, PeopleFilter, SearchFilters};

        // The card's four choices. Each one must change the query the tab's
        // feed runs (the rows come from that string), and each must be the
        // one its x-web search URL's pf/lf flags decode back to, so a pasted
        // or reopened link lands on the same results.
        let choices = [
            (PeopleFilter::Anyone, LocationFilter::Anywhere, ""),
            (PeopleFilter::Following, LocationFilter::Anywhere, "pf=on"),
            (PeopleFilter::Anyone, LocationFilter::Near, "lf=on"),
            (PeopleFilter::Following, LocationFilter::Near, "pf=on&lf=on"),
        ];
        let mut queries = Vec::new();
        for (people, location, flags) in choices {
            let filters = SearchFilters { people, location };
            let feed_query = filters.apply("rust");
            assert!(
                !queries.contains(&feed_query),
                "{flags:?} repeats another choice's query"
            );
            queries.push(feed_query);
            let url = if flags.is_empty() {
                String::from("https://x.com/search?q=rust")
            } else {
                format!("https://x.com/search?q=rust&{flags}")
            };
            assert_eq!(
                deep_link::filters_from_arg(&url),
                Some(filters),
                "{url} carries its own filters"
            );
        }
        assert_eq!(queries.len(), 4, "four distinct result sets");
        assert_eq!(
            queries[0], "rust",
            "from anyone / anywhere leaves the query alone"
        );
    }

    #[test]
    fn header_tab_filters_and_deep_link_keep_the_search_url_together() {
        use crate::shell::deep_link;
        use crate::ui::nav::{self, Route};
        use crate::ui::pages::search_filters::{LocationFilter, PeopleFilter, SearchFilters};

        // Header submit trims and routes q; switching to People contributes
        // f=user; the filters card contributes pf/lf. src is attribution
        // metadata and must remain present without changing the parsed route.
        let submitted = nav::search_route("rust");
        assert_eq!(submitted, Route::Search(String::from("rust")));
        let tab = 2;
        let filters = SearchFilters {
            people: PeopleFilter::Following,
            location: LocationFilter::Near,
        };
        let url = format!(
            "https://x.com/search?q=rust&f={}&pf=on&lf=on&src=typed_query",
            nav::search_tab_param(tab)
        );

        assert!(url.contains("src=typed_query"));
        assert_eq!(deep_link::route_from_arg(&url), Some(submitted));
        assert_eq!(deep_link::search_tab_from_arg(&url), Some(tab));
        assert_eq!(deep_link::filters_from_arg(&url), Some(filters));
    }

    #[test]
    fn a_post_row_stop_comes_before_its_actions_and_the_next_row() {
        use crate::ui::components::{ACTION_SLOTS, ROW_SLOT, action_slot};
        use crate::ui::focus::{ROW_BASE, row_index};
        // x-web's article is one stop and its six action buttons follow, so
        // Tab (and j/k, which lands on the row's own stop) walks down the
        // page: row, reply, repost, like, views, bookmark, share, next row.
        for row in 0..3_usize {
            assert_eq!(row_index(row, ROW_SLOT), ROW_BASE + 10 * row.cast_signed());
            assert!(row_index(row, ROW_SLOT) < row_index(row, action_slot(0)));
            for slot in 1..ACTION_SLOTS {
                assert!(row_index(row, action_slot(slot - 1)) < row_index(row, action_slot(slot)));
            }
            assert!(
                row_index(row, action_slot(ACTION_SLOTS - 1)) < row_index(row + 1, ROW_SLOT),
                "the next row follows the share button"
            );
        }
        // The Media grid's cells sit past the post rows' slots, so the two
        // bands never share an index.
        let last_action = row_index(0, action_slot(ACTION_SLOTS - 1));
        assert!(super::views::media_cell_stop(0, 0) > last_action);
    }

    #[test]
    fn the_keyboard_walk_runs_from_the_pill_to_the_first_rows_actions() {
        use crate::ui::components::search_suggest::{
            KeyAction, KeyPress, Row, key_action, step_selection, suggestion_rows,
        };
        use crate::ui::components::{ACTION_SLOTS, ROW_SLOT, action_slot};
        use crate::ui::focus::{ROW_BASE, row_index};

        // The focused pill opens its typeahead. The first Down selects its
        // account row; Escape closes the dropdown and leaves the pill focused.
        let suggestions = suggestion_rows("rust", 1, 1, 0, false);
        assert_eq!(suggestions, [Row::User(0), Row::Topic(0)]);
        assert_eq!(
            key_action(KeyPress::Down, None, suggestions.len()),
            KeyAction::Move(1)
        );
        let selected = step_selection(None, suggestions.len(), 1).expect("one suggestion row");
        assert_eq!(suggestions[selected], Row::User(0));
        assert_eq!(
            key_action(KeyPress::Escape, Some(selected), suggestions.len()),
            KeyAction::Close
        );

        // Once the dropdown closes, Tab walks the five search tabs in order;
        // the results list starts after that band, then the article and its
        // six action controls follow in the same order as the rendered row.
        let mut tab = 0;
        let mut tabs = vec![tab];
        for _ in 1..TABS.len() {
            tab = super::step_tab(tab, 1);
            tabs.push(tab);
        }
        assert_eq!(tabs, [0, 1, 2, 3, 4]);
        let tab_stops: Vec<isize> = tabs
            .iter()
            .map(|tab| super::TAB_STOP_BASE + tab.cast_signed())
            .collect();
        assert!(tab_stops.last().is_some_and(|last| *last < ROW_BASE));

        let first_row = row_index(0, ROW_SLOT);
        assert_eq!(first_row, ROW_BASE);
        let actions: Vec<isize> = (0..ACTION_SLOTS)
            .map(|slot| row_index(0, action_slot(slot)))
            .collect();
        assert!(actions.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(tab_stops.last().is_some_and(|last| *last < first_row));
        assert!(actions.first().is_some_and(|first| first_row < *first));
    }

    #[test]
    fn the_compact_typeahead_takes_the_overflow_slot() {
        // The 480 desktop shot: the pill runs 140..463 focused and stops at
        // 406 with the 36px dots (and their 26px gap, 11px inset) at rest, so
        // the expanded panel ends at the header's 16px inset.
        let (left, resting) = suggest_insets(false);
        let (expanded_left, expanded) = suggest_insets(true);
        assert_eq!(left, expanded_left, "the dropdown keeps its left anchor");
        assert_eq!(
            resting,
            search_header::RIGHT_INSET() + search_header::BUTTON() + search_header::MORE_GAP()
        );
        assert_eq!(expanded, space::LG());
        assert!(expanded < resting, "the focused panel takes the dots' slot");
    }

    #[test]
    fn escaping_the_typeahead_hands_the_dots_back() {
        // Open + focused + compact is the only expanded case; Escape closes
        // the panel while the field keeps focus, so the resting pill returns.
        assert!(pill_expanded(true, true, true));
        assert!(
            !pill_expanded(true, false, true),
            "Escape closed the panel, so the dots are back"
        );
        assert!(!pill_expanded(true, true, false), "a blur rests the pill");
        assert!(
            !pill_expanded(false, true, true),
            "the wide header always keeps its dots"
        );
    }

    #[test]
    fn the_tab_strip_steps_left_and_right_without_wrapping() {
        use super::{TABS, step_tab};
        // One step each way from every tab, clamped at the ends.
        assert_eq!(step_tab(0, 1), 1);
        assert_eq!(step_tab(1, 1), 2);
        assert_eq!(step_tab(1, -1), 0);
        assert_eq!(step_tab(0, -1), 0, "the left end clamps");
        assert_eq!(
            step_tab(TABS.len() - 1, 1),
            TABS.len() - 1,
            "the right end clamps"
        );
        assert_eq!(step_tab(TABS.len() - 1, -1), TABS.len() - 2);
        // Walking right from Top visits the five tabs in x-web's order:
        // Top, Latest, People, Media, Lists.
        let mut tab = 0;
        let mut order = vec![tab];
        for _ in 0..TABS.len() {
            let next = step_tab(tab, 1);
            if next != tab {
                order.push(next);
            }
            tab = next;
        }
        assert_eq!(order, (0..TABS.len()).collect::<Vec<_>>());
        assert_eq!(order, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn the_empty_result_speaks_with_x_webs_i18n() {
        // The bundle's own fragment: "Try searching for something else, or
        // check your " + a "Search settings" link + " to see if they’re
        // protecting you from potentially sensitive content."
        let prefix = "Try searching for something else, or check your ";
        let link = "Search settings";
        let suffix = " to see if they’re protecting you from potentially sensitive content.";
        assert_eq!(SEARCH_HINT, format!("{prefix}{link}{suffix}"));
        assert_eq!(SEARCH_HINT.matches(link).count(), 1, "one link phrase");
        // The headline is the bundle's other fragment, with straight quotes.
        assert_eq!(empty_headline("rust"), "No results for \"rust\"");
        assert_eq!(
            empty_headline("  #rust  "),
            "No results for \"#rust\"",
            "the query is trimmed, the sigil kept"
        );
    }

    #[test]
    fn the_header_pill_sits_where_x_web_puts_it() {
        use crate::ui::tokens::{search_header, space};
        use gpui::px;
        // x-web's DOM at 1280: the back button is at 291.5..327.5 and the pill
        // at 356.5 in a 283.5 content column (72.5), and the pill ends 808.5
        // with the 36px overflow button at 834.5..870.5 (72.5 to the edge).
        assert_eq!(
            search_header::PILL_LEFT_INSET(),
            px(72.0),
            "left inset to the pill"
        );
        assert_eq!(space::SM(), px(8.0));
        assert_eq!(search_header::BUTTON(), px(36.0));
        assert_eq!(
            search_header::PILL_RIGHT_INSET(),
            px(73.0),
            "right inset to the pill"
        );
    }

    #[test]
    fn enter_on_a_people_row_with_a_follow_pill_opens_the_profile() {
        let followed = crate::data::User {
            screen_name: String::from("rustlang"),
            following: true,
            ..crate::data::User::default()
        };
        assert_eq!(
            people_route(&followed),
            crate::ui::nav::Route::Profile(String::from("rustlang")),
            "Enter opens the account even when the row draws a Following pill"
        );
    }

    #[test]
    fn keyboard_selection_starts_at_an_end_and_clamps() {
        assert_eq!(next_row(None, 3, 1), Some(0));
        assert_eq!(next_row(None, 3, -1), Some(2));
        assert_eq!(next_row(Some(0), 3, -1), Some(0));
        assert_eq!(next_row(Some(2), 3, 1), Some(2));
        assert_eq!(next_row(Some(1), 4, 1), Some(2));
        assert_eq!(next_row(None, 0, 1), None);
    }

    #[test]
    fn only_unseen_leading_posts_are_fresh() {
        let seen = vec![String::from("2"), String::from("1")];
        let post = |id: &str| Post {
            id: id.into(),
            ..Post::default()
        };
        let posts = [post("4"), post("3"), post("2"), post("1")];
        let fresh: Vec<&str> = fresh_posts(&seen, &posts)
            .iter()
            .map(|post| post.id.as_str())
            .collect();
        assert_eq!(fresh, ["4", "3"]);
        assert!(fresh_posts(&seen, &posts[2..]).is_empty());
    }

    #[test]
    fn the_five_tabs_match_their_products() {
        let products: Vec<SearchProduct> = TABS.iter().map(|(_, product)| *product).collect();
        assert_eq!(
            products,
            [
                SearchProduct::Top,
                SearchProduct::Latest,
                SearchProduct::People,
                SearchProduct::Media,
                SearchProduct::Lists,
            ]
        );
    }

    #[test]
    fn blank_queries_have_no_feed() {
        assert_eq!(usable_query("   "), None);
        assert_eq!(usable_query("  #rust "), Some(String::from("#rust")));
    }
}
