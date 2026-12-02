//! Home timelines backed by lazy service feeds and a variable-height virtual list.

use std::rc::Rc;
use std::time::Duration;

use crate::ui::a11y::Named;
use crate::{
    service::{self, Feed, FeedKind, MutationAction, MutationOutcome, ServiceEvent},
    shell::inline_composer::InlineComposer,
    ui::{
        components::header::header_row,
        components::post::{PostAction, PostActionHandler, post_row_at},
        components::status,
        nav::{self, Route},
        pages::feeds::{self, PostKey, PostSelection},
        theme::Pal,
        tokens::{self, WithTextStyle},
    },
};
use gpui::{
    AnyElement, App, AppContext, Bounds, Entity, IntoElement, ListAlignment, ListOffset, ListState,
    MouseButton, ParentElement, Pixels, Render, Styled, Window, div, list, point,
    prelude::{FluentBuilder, InteractiveElement, StatefulInteractiveElement},
    px,
};

/// The first of the header's tab stops (For you, Following, add-column). The
/// rail owns `0..rail::FOCUS_COUNT` and the post rows start at
/// `ui::focus::ROW_BASE`, so the page's own stops sit between them.
pub(crate) const TAB_STOP_BASE: isize = 100;

/// The composer's tab stop: after the header's three, before the post rows,
/// which is where x-web's Tab run reaches it.
pub(crate) const COMPOSER_STOP: isize = 110;

/// The composer's toolbar stops, in x-web's left-to-right order: its eight
/// glyphs, the counter and the Post pill, all inside the composer row.
pub(crate) const COMPOSER_TOOL_STOP: isize =
    COMPOSER_STOP + super::compose_media::TAB_STOP_COUNT + 1;
pub(crate) const COMPOSER_COUNTER_STOP: isize = COMPOSER_TOOL_STOP + 8;
pub(crate) const COMPOSER_POST_STOP: isize = COMPOSER_COUNTER_STOP + 1;

/// The "Show N posts" pill's tab stop: after the composer's controls and
/// before the rows, the order x-web's Tab run has (the pill is a <button> over
/// the timeline).
pub(crate) const NEW_POSTS_STOP: isize = COMPOSER_POST_STOP + 1;

/// Home page with independently cached For you and Following feeds, the inline
/// composer and the new-posts pill.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags: visibility, the welcome module, the pinned pill and the focus aid"
)]
pub struct Home {
    /// Tab stops for the header: For you, Following and the add-column button.
    tab_focus: [gpui::FocusHandle; 3],
    feeds: [Option<Entity<Feed>>; 2],
    active_tab: usize,
    list: ListState,
    item_count: usize,
    composer: Entity<InlineComposer>,
    /// Posts that arrived above the reader's scroll position, waiting behind
    /// the "Show N posts" pill.
    new_posts: usize,
    /// The new posts' authors' avatars, newest first, for the pill's facepile.
    new_post_avatars: Vec<String>,
    /// Posts the poll found above the reader's position, held behind the pill
    /// until it is clicked (this is what keeps the scroll anchor).
    pending_posts: Vec<crate::data::Post>,
    /// Whether the window is on screen; polling pauses while it is hidden or
    /// minimised.
    window_visible: bool,
    /// The last frame's viewport height, so Space can page the timeline down
    /// by (most of) a screen.
    viewport_height: Pixels,
    /// Whether the startup timing for the first post has been logged.
    logged_first_post: bool,
    /// The post row the keyboard selected (list rows are offset by the
    /// composer, so this is the post index, not the row index).
    selection: PostSelection,
    /// The row `XRS_HOME_SCROLL=<post index>` asks the timeline to open on,
    /// once the feed has loaded. A screenshot aid, like the post page's and
    /// the profile's, so the scrollbar can be shot away from the top without
    /// synthetic input.
    startup_row: Option<usize>,
    /// Whether the "Show N posts" pill survives the reader being at the top:
    /// set only by `XRS_SEED_NEW_POSTS`, so a screenshot can show the pill.
    keep_new_posts: bool,
    /// The post row j/k just moved to: the next render puts the keyboard on its
    /// own stop, so the ring follows the selection.
    pending_focus: Option<usize>,
    /// The tab Left/Right just moved to: the next render puts the keyboard on
    /// its stop, so the ring follows the strip.
    pending_tab_focus: Option<usize>,
    /// The "Show N posts" pill's stop, so it can take the keyboard.
    new_posts_focus: gpui::FocusHandle,
    /// Whether `XRS_HOME_FOCUS` has placed the keyboard once.
    aid_focus_done: bool,
}

impl Home {
    /// Focuses the inline composer's draft box (the `XRS_FOCUS=composer` aid).
    pub fn focus_composer(&self, window: &mut Window, cx: &mut App) {
        self.composer
            .update(cx, |composer, cx| composer.focus_input(window, cx));
    }

    /// The header's tab stops: For you, Following and the add-column button, in
    /// that order. The screenshot aid and the Tab handler both read this.
    pub fn tab_focus(&self, index: usize) -> Option<&gpui::FocusHandle> {
        self.tab_focus.get(index)
    }

    /// Creates the initial For you feed; Following is opened on first selection.
    pub fn new(cx: &mut App) -> Entity<Self> {
        let first = Feed::open(FeedKind::Home { latest: false }, cx);
        let composer = InlineComposer::new(cx);
        let tab_focus = [
            crate::ui::components::tab_stop(cx, TAB_STOP_BASE),
            crate::ui::components::tab_stop(cx, TAB_STOP_BASE + 1),
            crate::ui::components::tab_stop(cx, TAB_STOP_BASE + 2),
        ];
        // Registered in the focus registry, so the XRS_FOCUS_STOP aid can land
        // on it like it lands on a row.
        let new_posts_focus = crate::ui::focus::handle(cx, "home-new-posts-pill", NEW_POSTS_STOP);
        let page = cx.new(|cx: &mut gpui::Context<'_, Self>| {
            let mut home = Self {
                tab_focus,
                feeds: [Some(first.clone()), None],
                active_tab: 0,
                list: ListState::new(0, ListAlignment::Top, tokens::space::XXL()),
                item_count: 0,
                composer: composer.clone(),
                new_posts: 0,
                new_post_avatars: Vec::new(),
                pending_posts: Vec::new(),
                window_visible: true,
                viewport_height: tokens::size::TIMELINE().max(px(0.0)),
                logged_first_post: false,
                selection: PostSelection::default(),
                startup_row: crate::dev_aid::value("XRS_HOME_SCROLL")
                    .and_then(|value| value.trim().parse::<usize>().ok()),
                keep_new_posts: false,
                pending_focus: None,
                pending_tab_focus: None,
                new_posts_focus,
                aid_focus_done: false,
            };
            // `XRS_SEED_NEW_POSTS=<n>` parks n new posts behind the pill for a
            // screenshot; a real run fills it from the poll instead.
            if let Some(count) = seed_new_posts() {
                home.new_posts = count;
                home.keep_new_posts = true;
                let mut avatars: Vec<String> = Vec::new();
                for post in crate::data::fixtures::sample_posts() {
                    if avatars.len() < 3 && !avatars.contains(&post.author.avatar_url) {
                        avatars.push(post.author.avatar_url);
                    }
                }
                home.new_post_avatars = avatars;
            }
            if let Some(tab) = startup_tab() {
                home.select_tab(tab, cx);
            }
            home
        });
        observe_feed(cx, &page, &first);
        start_new_posts_poll(page.clone(), cx);
        // The composer is the list's first row, so it scrolls away with the
        // timeline; re-measure it whenever its draft or focus changes height.
        let measured = page.clone();
        cx.observe(&composer, move |_, cx| {
            measured.update(cx, |home, cx| {
                home.list.remeasure_items(0..1);
                cx.notify();
            });
        })
        .detach();
        subscribe_mutations(cx, &page, [Some(first), None]);
        page
    }

    /// Re-reads the active timeline (the offline banner's Retry).
    pub fn refresh(&mut self, cx: &mut gpui::Context<'_, Self>) {
        if let Some(feed) = self.active_feed() {
            feed.update(cx, Feed::refresh);
        }
    }

    fn active_feed(&self) -> Option<Entity<Feed>> {
        self.feeds.get(self.active_tab).and_then(Clone::clone)
    }

    /// Steps the strip with Left/Right, clamped at its ends like x-web's strip:
    /// the add-column button is not a tab, so the walk stops at the last tab.
    pub fn step_tab(&mut self, delta: isize, cx: &mut gpui::Context<'_, Self>) {
        let next =
            crate::ui::components::tabs::step_clamped(self.active_tab, delta, self.feeds.len());
        if next != self.active_tab {
            self.select_tab(next, cx);
            self.pending_tab_focus = Some(next);
            cx.notify();
        }
    }

    fn select_tab(&mut self, tab: usize, cx: &mut gpui::Context<'_, Self>) {
        if tab >= self.feeds.len() {
            return;
        }
        self.active_tab = tab;
        if self.feeds[tab].is_none() {
            let feed = Feed::open(FeedKind::Home { latest: tab == 1 }, cx);
            let page = cx.entity();
            observe_feed(cx, &page, &feed);
            subscribe_mutations(cx, &page, [None, Some(feed.clone())]);
            self.feeds[tab] = Some(feed);
        }
        self.item_count = 0;
        cx.notify();
    }
}

/// Global handle to the Home page, so a shell action (Space, ".") can page
/// its timeline without reaching through the shell's fields.
pub struct HomeHandle(pub Entity<Home>);

impl gpui::Global for HomeHandle {}

impl Render for Home {
    #[expect(
        clippy::too_many_lines,
        reason = "the composer row, the post rows, the floating header and the page scrollbar are one layout"
    )]
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut gpui::Context<'_, Self>,
    ) -> impl IntoElement {
        self.window_visible = window.is_visible();
        self.viewport_height = window.viewport_size().height;
        let Some(feed) = self.active_feed() else {
            return div().flex_1();
        };
        let count = feed.read(cx).posts().len();
        self.log_first_post(count);
        let loading = feed.read(cx).is_loading() || feed.read(cx).is_loading_more();
        let has_error = feed.read(cx).error().is_some();
        let welcome = shows_welcome(self.active_tab, count, loading, has_error);
        // The composer, the posts (or the welcome), then the loading row.
        let next_count = count + 1 + usize::from(loading || has_error || welcome);
        if next_count != self.item_count {
            // A page that arrived (or the loading row under it) must not throw
            // the timeline back to the composer.
            feeds::apply_count(&self.list, self.item_count, next_count);
            self.item_count = next_count;
        }
        // Screenshot aid: hold the timeline on the requested post once the
        // feed has rows (the composer is row 0).
        if let Some(row) = self.startup_row
            && count > row
        {
            self.startup_row = None;
            self.list.scroll_to(ListOffset {
                item_ix: row + 1,
                offset_in_item: px(0.0),
            });
        }
        // The pill only outlives a scroll position that hides its posts.
        if self.new_posts > 0 && self.is_at_top() && !self.keep_new_posts {
            self.new_posts = 0;
        }
        self.set_load_more(&feed);
        log::trace!("rendering {} feed", feed.read(cx).kind().label());
        let handler = post_handler(feed.clone());
        let item_feed = feed.clone();
        let item_composer = self.composer.clone();
        let pal = crate::ui::theme::pal(cx);
        crate::ui::focus::attach_list(cx, self.list.clone(), 1);
        // j/k puts the keyboard on the row's own stop, so its ring follows the
        // selection. `XRS_HOME_FOCUS=<post index>` does the same for a capture;
        // it retries until the feed has that row, like a j/k press does.
        if !self.aid_focus_done
            && let Some(ix) = aid_home_focus()
        {
            self.pending_focus = Some(ix);
        }
        if let Some(ix) = self.pending_tab_focus.take() {
            let handle = self.tab_focus.get(ix).cloned();
            if let Some(handle) = handle {
                crate::ui::focus_visible::note_keyboard();
                window.focus(&handle, cx);
            }
        }
        if let Some(ix) = self.pending_focus
            && let Some(id) = feed.read(cx).posts().get(ix).map(|post| post.id.clone())
        {
            let handle = crate::ui::focus::handle(
                cx,
                &format!("post-{id}-row"),
                crate::ui::focus::row_index(ix, crate::ui::components::ROW_SLOT),
            );
            if !handle.is_focused(window) {
                crate::ui::focus_visible::note_keyboard();
                window.focus(&handle, cx);
            }
            self.pending_focus = None;
            self.aid_focus_done = true;
        }
        // The discovery column follows this list's scroll (x-web's sidebar
        // moves with the document and sticks at the bottom).
        feeds::note_page_scroll(&self.list, cx);
        self.autoplay(&feed, window, cx);
        let timeline = list(self.list.clone(), move |ix, window, cx| {
            if ix == 0 {
                // The sticky header floats over the list, so its height is
                // reserved here instead of by the layout.
                return div()
                    .pt(header_row())
                    .child(item_composer.clone())
                    .into_any_element();
            }
            if welcome && ix == 1 {
                return welcome_module(pal);
            }
            render_item(ix - 1, &item_feed, Rc::clone(&handler), pal, window, cx)
        })
        .size_full();
        div()
            .w_full()
            .max_w(tokens::size::TIMELINE())
            .h_full()
            .min_h_0()
            .relative()
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(timeline)
                    .when(self.new_posts > 0, |el| {
                        el.child(new_posts_pill(
                            self.new_posts,
                            &self.new_post_avatars,
                            &self.new_posts_focus,
                            window,
                            cx,
                        ))
                    }),
            )
            // The header floats over the list: scrolled posts pass beneath it
            // and show through its translucent fill, the way x-web's sticky
            // column header behaves. The composer opens with a header-sized
            // gap so the first row still starts below the bar.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .child(home_tabs(
                        self.active_tab,
                        window.viewport_size().width < tokens::breakpoint::NARROW_CHROME,
                        &self.tab_focus,
                        window,
                        cx,
                    )),
            )
            // The timeline claims the post keys only while no text field is
            // focused: a draft in the inline composer keeps its letters.
            .when(!self.composer.read(cx).is_focused(window, cx), |el| {
                el.key_context("posts")
            })
            // The page scrollbar rides over the column at the window's right
            // edge, like the browser's own bar (x-web draws Chromium's).
            .when_some(
                crate::ui::pages::scrollbar::overlay(&self.list, window, cx),
                ParentElement::child,
            )
    }
}

impl Home {
    /// Starts the first mostly-visible video row when autoplay is on.
    fn autoplay(&self, feed: &Entity<Feed>, window: &Window, cx: &mut App) {
        if !crate::prefs::autoplay_videos(cx) || crate::ui::video::playing_url().is_some() {
            return;
        }
        let viewport = Bounds::new(point(px(0.0), px(0.0)), window.viewport_size());
        let candidate = feed
            .read(cx)
            .posts()
            .iter()
            .enumerate()
            .find_map(|(ix, post)| {
                let bounds = self.list.bounds_for_item(ix + 1)?;
                if !crate::ui::video::is_mostly_visible(bounds, viewport) {
                    return None;
                }
                post.media
                    .iter()
                    .find(|media| media.playable_url().is_some())
                    .cloned()
            });
        if let Some(media) = candidate
            && let Err(error) = crate::ui::video::start_muted(&media, cx)
        {
            log::debug!("autoplay unavailable: {error:#}");
        }
    }

    /// Loads the next page while the timeline nears the end of the feed.
    fn set_load_more(&self, feed: &Entity<Feed>) {
        // A memory run's walk pages through the same feed.
        feeds::note_page_feed(feed);
        let feed_for_scroll = feed.clone();
        let list_state = self.list.clone();
        list_state.set_scroll_handler(move |event, _, cx| {
            if event.visible_range.end.saturating_add(5) >= event.count
                && feed_for_scroll.read(cx).has_more()
            {
                feed_for_scroll.update(cx, Feed::load_more);
            }
        });
    }

    /// Applies a per-post key to the row the keyboard selected.
    ///
    /// Home's list carries the composer as row 0, so the selection is a post
    /// index and every row lookup adds one.
    pub fn handle_post_key(&mut self, key: PostKey, cx: &mut gpui::Context<'_, Self>) -> bool {
        let Some(feed) = self.active_feed() else {
            return false;
        };
        let count = feed.read(cx).posts().len();
        if matches!(key, PostKey::Next | PostKey::Previous) {
            let delta = if key == PostKey::Next { 1 } else { -1 };
            let next = feeds::step_selection(self.selection.selected(), count, delta);
            self.selection.select(next);
            if let Some(ix) = next {
                self.pending_focus = Some(ix);
                self.list.scroll_to(ListOffset {
                    item_ix: ix + 1,
                    offset_in_item: Pixels::ZERO,
                });
            }
            cx.notify();
            return next.is_some();
        }
        let Some(post) = self
            .selection
            .selected()
            .and_then(|ix| feed.read(cx).posts().get(ix).cloned())
        else {
            return false;
        };
        let anchor = self
            .selection
            .selected()
            .and_then(|ix| self.list.bounds_for_item(ix + 1));
        let applied = feeds::act_on_post(&post, key, anchor, cx);
        if applied {
            cx.notify();
        }
        applied
    }

    /// Logs when Home first renders with posts, even if the splash is fading.
    fn log_first_post(&mut self, count: usize) {
        if count == 0 || self.logged_first_post {
            return;
        }
        self.logged_first_post = true;
        let elapsed = crate::startup_elapsed();
        log::info!(
            "first post: {:?} after process start, {:?} after the window",
            elapsed,
            elapsed.saturating_sub(crate::startup_window_elapsed())
        );
    }

    /// Whether the timeline holds any posts yet (fixtures or the first page).
    pub fn has_posts(&self, cx: &App) -> bool {
        self.active_feed()
            .is_some_and(|feed| !feed.read(cx).posts().is_empty())
    }

    /// Whether the timeline is scrolled to its first item.
    fn is_at_top(&self) -> bool {
        if self.item_count == 0 {
            return true;
        }
        let top = self.list.logical_scroll_top();
        top.item_ix == 0 && top.offset_in_item <= tokens::space::XS()
    }

    /// Applies one of x-web's timeline scroll keys (Home/End/PageUp/PageDown).
    pub(crate) fn scroll_keys(&mut self, key: feeds::ScrollKey, cx: &mut gpui::Context<'_, Self>) {
        feeds::apply_scroll(&self.list, key);
        cx.notify();
    }

    /// Scrolls the timeline back to the top and retires the new-posts pill;
    /// this is also x-web's "." (load new posts).
    pub(crate) fn show_new_posts(&mut self, cx: &mut gpui::Context<'_, Self>) {
        let pending = std::mem::take(&mut self.pending_posts);
        if !pending.is_empty()
            && let Some(feed) = self.active_feed()
        {
            feed.update(cx, |feed, cx| feed.prepend_many(pending, cx));
        }
        self.list.scroll_to(ListOffset {
            item_ix: 0,
            offset_in_item: Pixels::ZERO,
        });
        self.new_posts = 0;
        self.new_post_avatars.clear();
        // The keyboard follows the pill's press onto the first new row.
        self.pending_focus = Some(0);
        cx.notify();
    }

    /// Adds a poll's new posts behind the pill, without touching the loaded
    /// timeline (so the reader's scroll anchor stays put).
    fn add_pending(&mut self, fetched: Vec<crate::data::Post>, cx: &mut gpui::Context<'_, Self>) {
        let Some(feed) = self.active_feed() else {
            return;
        };
        let mut known: Vec<crate::data::Post> = feed.read(cx).posts().to_vec();
        known.extend(self.pending_posts.iter().cloned());
        let fresh = service::unseen_posts(&known, &fetched);
        if fresh.is_empty() {
            return;
        }
        for post in &fresh {
            let avatar = post.author.avatar_url.clone();
            if self.new_post_avatars.len() < 3 && !self.new_post_avatars.contains(&avatar) {
                self.new_post_avatars.push(avatar);
            }
        }
        self.pending_posts.extend(fresh);
        self.new_posts = self.new_posts.max(self.pending_posts.len());
        cx.notify();
    }
}

/// x-web's home poll interval (the bundle's `staleIntervalMs: 3e4`).
const NEW_POSTS_POLL: Duration = Duration::from_secs(30);

/// Polls the top of the active home timeline every 30 seconds.
///
/// The loop stops when the page is dropped, and each tick is skipped while the
/// window is hidden or minimised, exactly when x-web stops polling.
fn start_new_posts_poll(page: Entity<Home>, cx: &mut App) {
    let weak = page.downgrade();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(NEW_POSTS_POLL).await;
            let job = weak.read_with(cx, |home, app| {
                if !home.window_visible || service::use_fixtures(app) {
                    return None;
                }
                let api = service::client(app)?;
                let feed = home.active_feed()?;
                let seen: Vec<String> = feed
                    .read(app)
                    .posts()
                    .iter()
                    .take(50)
                    .map(|post| post.id.clone())
                    .collect();
                Some((api, seen))
            });
            let Ok(Some((api, seen))) = job else {
                continue;
            };
            let fetched = cx
                .background_spawn(async move { api.home_new_posts(&seen) })
                .await;
            let Ok(page) = fetched else {
                continue;
            };
            if weak
                .update(cx, |home, cx| home.add_pending(page.posts, cx))
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
}

/// x-web's "Show N posts" pill, floating over the top of the timeline.
fn new_posts_pill(
    count: usize,
    avatars: &[String],
    focus: &gpui::FocusHandle,
    window: &Window,
    cx: &mut gpui::Context<'_, Home>,
) -> impl IntoElement {
    let pal = crate::ui::theme::pal(cx);
    let page = cx.entity();
    let on_click: crate::ui::components::ClickHandler = Rc::new(move |_, cx| {
        page.update(cx, Home::show_new_posts);
    });
    div()
        .absolute()
        .top(tokens::size::HEADER() + tokens::space::LG())
        .left(tokens::space::SM())
        .right(tokens::space::SM())
        .flex()
        .justify_center()
        .child(crate::ui::components::new_posts::new_posts_pill(
            "home-new-posts",
            crate::ui::components::new_posts::new_posts_label(count),
            avatars,
            pal,
            Some((focus, window)),
            on_click,
        ))
}

/// Home's sticky header: the For you / Following tabs plus x-web's pinned
/// column button on the right (home.png).
///
/// The bar is translucent over the timeline, like x-web's backdrop-filtered
/// header (the alpha is raised to stand in for the blur GPUI lacks, see
/// `tokens::alpha`), and only draws its hairline once the list has scrolled
/// under it.
fn home_tabs(
    active: usize,
    narrow: bool,
    focus: &[gpui::FocusHandle; 3],
    window: &Window,
    cx: &mut gpui::Context<'_, Home>,
) -> impl IntoElement {
    let pal = crate::ui::theme::pal(cx);
    let translucency = if pal.is_dark() {
        tokens::alpha::TRANSLUCENT_DARK
    } else {
        tokens::alpha::TRANSLUCENT_LIGHT
    };
    div()
        .id("home-tabs")
        .named(gpui::Role::TabList, "Home timelines")
        .h(header_row())
        .w_full()
        .flex()
        // Left/Right are bound to this context, so they step the strip only
        // while a tab (or the add button) holds the keyboard.
        .key_context("home-tabs")
        .bg(tokens::with_alpha(pal.bg, translucency))
        // home.png draws the header's hairline at rest; it stays while the
        // timeline scrolls under the translucent bar.
        .border_b_1()
        .border_color(pal.divider)
        .child(tab_button("For you", 0, active, focus.first(), window, cx))
        .child(tab_button("Following", 1, active, focus.get(1), window, cx))
        .child(add_column_button(pal, narrow, focus.get(2), window))
}

/// One timeline tab: its label centred over a 56x4 rounded underline that only
/// the selected tab paints, exactly as x-web draws it.
fn tab_button(
    label: &'static str,
    tab: usize,
    active: usize,
    focus: Option<&gpui::FocusHandle>,
    window: &Window,
    cx: &mut gpui::Context<'_, Home>,
) -> impl IntoElement {
    let pal = crate::ui::theme::pal(cx);
    div()
        .id(("home-tab", tab))
        .named(gpui::Role::Tab, label)
        .aria_selected(tab == active)
        // x-web's tabs grow from their labels: the live 1280 strip gives "For
        // you" 263.8 and "Following" 281.3, each label plus an equal share of
        // the free space, so a longer label is a wider tab.
        .flex_grow(1.0)
        .flex_basis(gpui::Length::Auto)
        .h_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(pal.hover))
        // x-web takes the tab to 20% while it is held.
        .active(move |style| {
            style.bg(tokens::with_alpha(pal.fg, tokens::alpha::PRESSED_WASH))
        })
        .text_color(if tab == active {
            pal.fg
        } else {
            pal.fg_secondary
        })
        .font_weight(if tab == active {
            tokens::weight::BOLD
        } else {
            tokens::weight::REGULAR
        })
        // The label centres in the whole 53px strip and the underline is an
        // absolute child at the bottom, so the cap top lands 21px below the
        // strip's top like x-web's (home.png) instead of 19px when the label
        // centred in the strip minus the underline.
        .relative()
        .justify_center()
        // The label box carries x-web's 12px a side so the underline can be
        // the label's own advance width (never narrower than the 56 floor)
        // instead of a fixed 56: x-web's "Following" bar spans exactly its
        // label (814..882), while a fixed bar stayed 56 wide.
        .child(
            div()
                .relative()
                .h_full()
                .px(tokens::space::MD())
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(div().with_text(tokens::type_scale::BODY()).child(label)),
                )
                .when(tab == active, |el| {
                    el.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .px(tokens::space::MD())
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .w_full()
                                    .min_w(tokens::size::TAB_LABEL())
                                    .h(tokens::size::TAB_UNDERLINE())
                                    .rounded(tokens::radius::SM())
                                    .bg(pal.accent),
                            ),
                    )
                }),
        )
        // x-web's tab strip paints its ring inside the tab, square, across
        // the label and the underline (see track_focus_ring_inset).
        .when_some(focus, |el, handle| {
            crate::ui::components::track_focus_ring_inset(el, Some(handle), window, pal)
        })
        // A press clears the ring before the click moves focus, as x-web's
        // :focus-visible does.
        .on_mouse_down(MouseButton::Left, |_, _, _| {
            crate::ui::focus_visible::note_pointer();
        })
        .on_click(cx.listener(move |this, _, _, cx| this.select_tab(tab, cx)))
}

/// x-web's add-column button: it pins a list as an extra timeline column. Our
/// pinned columns land with the Lists page, so the button opens that list of
/// candidates (home.png, home-narrow.png).
fn add_column_button(
    pal: Pal,
    narrow: bool,
    focus: Option<&gpui::FocusHandle>,
    window: &Window,
) -> impl IntoElement {
    div()
        .id("home-add-column")
        .named(gpui::Role::Button, "Add column")
        .w(if narrow {
            tokens::size::TAB_ADD_COLUMN_NARROW()
        } else {
            tokens::size::TAB_ADD_COLUMN()
        })
        .flex_none()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(pal.hover))
        .when_some(focus, |el, handle| {
            crate::ui::components::track_focus_ring(el, Some(handle), window, pal)
        })
        .on_mouse_down(MouseButton::Left, |_, _, _| {
            crate::ui::focus_visible::note_pointer();
        })
        .on_click(|_, _, cx| nav::navigate(cx, Route::Lists))
        .child(crate::ui::icons::icon_el(
            crate::ui::icons::Icon::Plus,
            pal.fg,
            tokens::icon::SM(),
        ))
}

/// The new-post count a screenshot run parks behind the pill
/// (`XRS_SEED_NEW_POSTS`).
fn seed_new_posts() -> Option<usize> {
    crate::dev_aid::value("XRS_SEED_NEW_POSTS")?
        .trim()
        .parse()
        .ok()
}

/// The `XRS_HOME_FOCUS=<post index>` screenshot aid: the row whose own stop
/// should take the keyboard once, the way a j/k move leaves it.
fn aid_home_focus() -> Option<usize> {
    crate::dev_aid::value("XRS_HOME_FOCUS")?
        .trim()
        .parse::<usize>()
        .ok()
}

/// The tab a screenshot run opens Home on: `XRS_HOME_TAB=1` selects Following,
/// which a run cannot click.
fn startup_tab() -> Option<usize> {
    (crate::dev_aid::value("XRS_HOME_TAB")
        .as_deref()
        .map(str::trim)
        == Some("1"))
    .then_some(1)
}

/// Whether Home shows x-web's welcome module: the Following timeline has no
/// posts, nothing is loading and nothing failed.
fn shows_welcome(tab: usize, count: usize, loading: bool, failed: bool) -> bool {
    tab == 1 && count == 0 && !loading && !failed
}

/// x-web's welcome module for an empty Following timeline (its i18n's
/// defba9a4/c3fbf1da/bf17deda): the heading, the sentence and the "Let's go!"
/// pill, which opens the people-discovery page.
fn welcome_module(pal: Pal) -> AnyElement {
    div()
        .w_full()
        .px(tokens::space::XXXL())
        .py(tokens::space::XXXL())
        .flex()
        .flex_col()
        .items_center()
        .gap(tokens::space::LG())
        .child(
            div()
                .with_text(tokens::type_scale::EMPTY_TITLE())
                .font_weight(tokens::weight::HEAVY)
                .text_center()
                .child("Welcome to X!"),
        )
        .child(
            div()
                .with_text(tokens::type_scale::BODY())
                .text_color(pal.fg_secondary)
                .text_center()
                // U+2019, as x-web's bundle spells it.
                .child("This is the best place to see what\u{2019}s happening in your world. Find some people and topics to follow now."),
        )
        .child(
            div()
                .id("home-welcome-go")
                .h(tokens::size::BUTTON())
                .px(tokens::space::LG())
                .flex()
                .items_center()
                .justify_center()
                .rounded(tokens::radius::PILL())
                .bg(pal.accent)
                .text_color(crate::ui::components::on_accent(pal))
                .with_text(tokens::type_scale::BODY())
                .font_weight(tokens::weight::BOLD)
                .cursor_pointer()
                .hover(move |style| style.bg(pal.accent_hover))
                // x-web opens its people-discovery page (the bundle's
                // connect_people route, /i/connect_people).
                .on_click(|_, _, cx| nav::navigate(cx, Route::Follow))
                .child("Let\u{2019}s go!"),
        )
        .into_any_element()
}

fn render_item(
    ix: usize,
    feed: &Entity<Feed>,
    handler: PostActionHandler,
    pal: Pal,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    // The post is cloned out of the feed first: the row needs the app mutably
    // for the focus handles on its action buttons.
    let post = feed.read(cx).posts().get(ix).cloned();
    if let Some(post) = post {
        let shown = service::store::render(&post, cx);
        return post_row_at(&shown, pal, handler, ix, false, window, cx);
    }
    let (error, loading) = {
        let state = feed.read(cx);
        (state.error(), state.is_loading() || state.is_loading_more())
    };
    match () {
        // x-web draws its failed timeline as the shared module ("Something went
        // wrong. Try reloading." with the Retry pill), not an inline sentence,
        // so Home matches every other page.
        () if error.is_some() => {
            let detail = error.unwrap_or_default();
            let feed = feed.clone();
            let retry: crate::ui::components::ClickHandler =
                Rc::new(move |_, cx| feed.update(cx, Feed::refresh));
            status::failed_state(detail, retry, pal)
        }
        () if loading => status::loading_state(pal),
        () => div().into_any_element(),
    }
}

fn post_handler(feed: Entity<Feed>) -> PostActionHandler {
    Rc::new(move |action, _window, cx| match action {
        PostAction::Open(id) => nav::navigate(cx, Route::Post(id)),
        PostAction::OpenProfile(id) => nav::navigate(cx, Route::Profile(id)),
        PostAction::Reply(id) => nav::navigate(
            cx,
            Route::Compose {
                reply_to: Some(id),
                quote: None,
            },
        ),
        PostAction::Like(id) => mutate_like(&feed, &id, cx),
        PostAction::Repost(id) => mutate_repost(&feed, &id, cx),
        PostAction::Bookmark(id) => mutate_bookmark(&feed, &id, cx),
        PostAction::OpenMedia(media, index) => crate::shell::media_viewer::open(cx, media, index),
        PostAction::OpenUrl(url) => {
            crate::shell::webview::open_link(&url, cx);
        }
        PostAction::OpenHashtag(tag) => nav::navigate(cx, Route::Search(nav::tag_query(&tag))),
        PostAction::Share(id) => {
            if let Some(post) = feed.read(cx).posts().iter().find(|post| post.id == id) {
                let url = format!(
                    "https://x.com/{}/status/{}",
                    post.author.screen_name, post.id
                );
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(url));
                crate::shell::toast::show(cx);
            }
        }
        // "Show more replies" pages the module cursor into the timeline itself;
        // a post without one opens its conversation.
        PostAction::ThreadMore(id) => feeds::thread_more(&feed, id, cx),
        PostAction::Translate(id) => feeds::toggle_translation(&feed, id, cx),
        PostAction::Views(id) => {
            let post = feed
                .read(cx)
                .posts()
                .iter()
                .find(|post| post.id == id)
                .cloned();
            if let Some(post) = post {
                feeds::open_analytics(&post, cx);
            }
        }
        PostAction::ExpandText(id) => feeds::expand_text(&feed, id, cx),
        PostAction::OpenEditHistory(url) => {
            crate::shell::webview::open(&url, "Edit history", cx);
        }
    })
}

fn mutate_like(feed: &Entity<Feed>, id: &str, cx: &mut App) {
    let on = !engaged(feed, id, MutationAction::Like, cx);
    service::toggle_like(id, on, cx);
}

fn mutate_repost(feed: &Entity<Feed>, id: &str, cx: &mut App) {
    let on = !engaged(feed, id, MutationAction::Repost, cx);
    service::toggle_repost(id, on, cx);
}

fn mutate_bookmark(feed: &Entity<Feed>, id: &str, cx: &mut App) {
    let on = !engaged(feed, id, MutationAction::Bookmark, cx);
    service::toggle_bookmark(id, on, cx);
}

/// Whether the row for id shows `action` engaged, store overrides included.
fn engaged(feed: &Entity<Feed>, id: &str, action: MutationAction, cx: &App) -> bool {
    feed.read(cx)
        .posts()
        .iter()
        .find(|post| post.id == id)
        .is_some_and(|post| service::store::engaged(post, action, cx))
}

fn observe_feed(cx: &mut App, page: &Entity<Home>, feed: &Entity<Feed>) {
    let page = page.clone();
    cx.observe(feed, move |_, cx| page.update(cx, |_, cx| cx.notify()))
        .detach();
}

/// Puts a freshly published post at the top of both timelines. Toggle
/// outcomes need no handling here: the service store already rolled the
/// optimistic state back and refreshed the windows.
fn subscribe_mutations(cx: &mut App, page: &Entity<Home>, feeds: [Option<Entity<Feed>>; 2]) {
    let Some(bus) = service::bus(cx) else { return };
    let page = page.clone();
    cx.subscribe(&bus, move |_, event: &ServiceEvent, cx| {
        let ServiceEvent::Mutation {
            outcome: MutationOutcome::Created(post),
            ..
        } = event
        else {
            return;
        };
        for feed in feeds.iter().flatten() {
            feed.update(cx, |feed, cx| feed.prepend((**post).clone(), cx));
        }
        page.update(cx, |home, cx| {
            // x-web holds posts behind a "Show N posts" pill while the reader
            // is scrolled away from the top of the timeline.
            if !home.is_at_top() {
                home.new_posts = home.new_posts.saturating_add(1);
                let avatar = post.author.avatar_url.clone();
                if home.new_post_avatars.len() < 3
                    && !home.new_post_avatars.iter().any(|seen| seen == &avatar)
                {
                    home.new_post_avatars.push(avatar);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::{
        COMPOSER_COUNTER_STOP, COMPOSER_POST_STOP, COMPOSER_STOP, COMPOSER_TOOL_STOP,
        NEW_POSTS_STOP, TAB_STOP_BASE, shows_welcome,
    };

    #[test]
    fn the_rows_follow_the_composer_and_step_one_row_at_a_time() {
        use crate::ui::components::{ACTION_SLOTS, ROW_SLOT, action_slot, activates};
        use crate::ui::focus::{ROW_BASE, ROW_STRIDE, row_index};
        // Home's own stops are the three tabs, then the composer, then the
        // post rows' band.
        assert!(std::hint::black_box(TAB_STOP_BASE) < std::hint::black_box(COMPOSER_STOP));
        assert!(std::hint::black_box(COMPOSER_STOP) < std::hint::black_box(ROW_BASE));
        // The first post's own stop is the first row stop after the composer.
        assert_eq!(row_index(0, ROW_SLOT), ROW_BASE + ROW_SLOT);
        // Each row's own stop comes first in its band, then its six action
        // stops, and the next row's stop follows - so j/k (which lands on the
        // row's own stop) and Tab walk the same order down the page.
        for row in 0..5 {
            assert!(
                row_index(row, ROW_SLOT) < row_index(row, action_slot(0)),
                "row {row}"
            );
            assert!(
                row_index(row, action_slot(ACTION_SLOTS - 1)) < row_index(row + 1, ROW_SLOT),
                "the actions stay inside the row's band (row {row})"
            );
            assert_eq!(
                row_index(row + 1, ROW_SLOT) - row_index(row, ROW_SLOT),
                ROW_STRIDE
            );
        }
        // Enter and Space open the focused row; j and k only move.
        assert!(activates("enter") && activates("space"));
        assert!(!activates("j") && !activates("k"));
    }

    #[test]
    fn the_home_strip_steps_between_its_tabs_and_then_the_add_button() {
        use crate::ui::components::tabs::step_clamped;
        // The strip's stops are For you (100), Following (101) and x-web's
        // add-column button (102); the composer follows them, then the rows.
        assert!(
            std::hint::black_box(TAB_STOP_BASE + 2) < std::hint::black_box(COMPOSER_STOP),
            "the add button comes before the composer"
        );
        assert!(
            std::hint::black_box(COMPOSER_STOP) < std::hint::black_box(crate::ui::focus::ROW_BASE),
            "the composer comes before the rows"
        );
        // Left/Right walk the two tabs and clamp at either end; the add
        // button is not a tab, so the walk never lands on it.
        assert_eq!(step_clamped(0, 1, 2), 1);
        assert_eq!(step_clamped(1, 1, 2), 1);
        assert_eq!(step_clamped(1, -1, 2), 0);
        assert_eq!(step_clamped(0, -1, 2), 0);
        // A strip with pinned list columns walks them too, still clamped.
        assert_eq!(step_clamped(1, 1, 4), 2);
        assert_eq!(step_clamped(3, 1, 4), 3);
        assert_eq!(step_clamped(0, -1, 4), 0);
    }

    #[test]
    fn the_new_posts_pill_sits_between_the_composer_and_the_rows() {
        // x-web's pill is a button over the timeline, so its stop follows the
        // composer and comes before the first row's.
        assert!(std::hint::black_box(COMPOSER_STOP) < std::hint::black_box(NEW_POSTS_STOP));
        assert!(
            std::hint::black_box(NEW_POSTS_STOP) < std::hint::black_box(crate::ui::focus::ROW_BASE)
        );
    }

    #[test]
    fn the_composer_controls_follow_the_draft_and_precede_the_timeline() {
        // x-web's order inside the composer: the draft box, its eight tools,
        // the counter and Post; then the new-posts pill and the rows.
        assert!(std::hint::black_box(COMPOSER_STOP) < std::hint::black_box(COMPOSER_TOOL_STOP));
        for ix in 0..8 {
            assert_eq!(COMPOSER_TOOL_STOP + ix, 123 + ix);
        }
        assert_eq!(COMPOSER_COUNTER_STOP, COMPOSER_TOOL_STOP + 8);
        assert_eq!(COMPOSER_POST_STOP, COMPOSER_COUNTER_STOP + 1);
        assert!(std::hint::black_box(COMPOSER_POST_STOP) < std::hint::black_box(NEW_POSTS_STOP));
        assert!(
            std::hint::black_box(NEW_POSTS_STOP) < std::hint::black_box(crate::ui::focus::ROW_BASE)
        );
    }

    #[test]
    fn the_welcome_module_only_fills_an_empty_following_timeline() {
        // x-web's "Welcome to X!" block stands in for the Following tab's
        // posts when there are none, and only there.
        assert!(shows_welcome(1, 0, false, false));
        // Posts, a load in flight and a failure each keep it away.
        assert!(!shows_welcome(1, 3, false, false));
        assert!(!shows_welcome(1, 0, true, false));
        assert!(!shows_welcome(1, 0, false, true));
        // The For you tab never shows it.
        assert!(!shows_welcome(0, 0, false, false));
    }

    #[test]
    fn the_page_tab_order_follows_the_rail_and_then_the_composer() {
        // x-web's Tab run leaves the rail's account cell for the Home tabs
        // and only then reaches the composer; the post rows come after both.
        let rail_end = crate::shell::rail::FOCUS_COUNT.cast_signed();
        // black_box keeps the compiler from folding these into constant
        // assertions; the point is to pin the published indices.
        assert!(
            std::hint::black_box(TAB_STOP_BASE) > std::hint::black_box(rail_end),
            "the tabs follow the rail"
        );
        assert!(
            std::hint::black_box(COMPOSER_STOP) > std::hint::black_box(TAB_STOP_BASE + 2),
            "the composer follows the header's three stops"
        );
        assert!(
            std::hint::black_box(COMPOSER_STOP) < std::hint::black_box(crate::ui::focus::ROW_BASE),
            "and comes before the timeline's rows"
        );
    }
}
