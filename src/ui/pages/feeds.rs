//! Shared machinery for the routed pages' data-backed lists.
//!
//! Pages render their timelines with gpui::list and a ListState; this module
//! owns the state bookkeeping, the scroll-driven load_more, the post-action
//! dispatch (the service store applies it optimistically to every view) and
//! the loading, error and empty footer rows so every page behaves like the
//! home timeline.

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, Context, Entity, ListAlignment, ListOffset, ListState, Pixels, Subscription,
    Window, div, list, prelude::*, px,
};
use log::debug;

use crate::data::{Post, User};
use crate::service::{self, Feed, FeedKind, MutationAction};
use crate::ui::components::ClickHandler;
use crate::ui::components::button::follow_handler;
use crate::ui::components::post::{PostAction, PostActionHandler, post_row_at};
use crate::ui::components::status;
use crate::ui::components::user_cell::user_cell;
use crate::ui::nav::{self, Route};
use crate::ui::theme::Pal;
use crate::ui::tokens::{self, WithTextStyle};

/// Rows from the end of the visible range that trigger the next page load.
const LOAD_MORE_MARGIN: usize = 5;

/// How long a `XRS_FEED_WALK` step waits by default, in milliseconds.
const WALK_STEP_MS: u64 = 60;

/// How many walk steps between two progress lines in the log.
const WALK_REPORT_TICKS: u64 = 25;

/// How many steps without movement mean the list has reached its end.
const WALK_IDLE_TICKS: u32 = 10;

thread_local! {
    /// The routed page list's scroll offset, shared with the discovery column.
    /// x-web's sidebar moves with the document, so the column reads this each
    /// time it draws.
    static PAGE_SCROLL: std::cell::Cell<Pixels> = const { std::cell::Cell::new(px(0.0)) };
    /// The routed page's list, so a wheel over the discovery column can scroll
    /// the page the way x-web's document scroll does.
    static PAGE_LIST: std::cell::RefCell<Option<ListState>> = const { std::cell::RefCell::new(None) };
    /// The feed behind that list, so the memory run's walk can page it the way
    /// the list's own scroll handler does. Weak, so leaving a page still frees
    /// its feed.
    static PAGE_FEED: std::cell::RefCell<Option<gpui::WeakEntity<Feed>>> =
        const { std::cell::RefCell::new(None) };
}

/// Remembers the feed behind the routed page's list.
pub(crate) fn note_page_feed(feed: &Entity<Feed>) {
    PAGE_FEED.with(|cell| *cell.borrow_mut() = Some(feed.downgrade()));
}

/// The feed behind the routed page's list, when that page still exists.
fn page_feed() -> Option<Entity<Feed>> {
    PAGE_FEED.with(|cell| cell.borrow().as_ref().and_then(gpui::WeakEntity::upgrade))
}

/// Scrolls the routed page's list from the discovery column's wheel.
pub(crate) fn scroll_page_by(delta: Pixels, cx: &mut App) {
    let state = PAGE_LIST.with(|cell| cell.borrow().clone());
    let Some(state) = state else {
        return;
    };
    state.scroll_by(delta);
    // The page owns the list's paint, so every view re-renders at the new
    // offset (a plain repaint would reuse the cached prepaint).
    cx.refresh_windows();
}

/// The page list's scroll offset (positive downwards), as last noted.
pub(crate) fn page_scroll() -> Pixels {
    PAGE_SCROLL.with(std::cell::Cell::get)
}

/// Notes the page list's scroll offset for the discovery column.
///
/// x-web's right column scrolls with the document until its bottom reaches the
/// viewport bottom, then sticks; the sidebar reproduces that by setting its own
/// scroller to this offset and letting the container clamp it to its maximum.
/// The sidebar is a separate entity, so it is notified when the value moves.
pub(crate) fn note_page_scroll(state: &ListState, cx: &mut App) {
    PAGE_LIST.with(|cell| *cell.borrow_mut() = Some(state.clone()));
    let offset = (-state.scroll_px_offset_for_scrollbar().y).max(px(0.0));
    let changed = PAGE_SCROLL.with(|cell| {
        let previous = cell.get();
        cell.set(offset);
        previous != offset
    });
    if changed && let Some(sidebar) = cx.try_global::<crate::shell::sidebar::SidebarHandle>() {
        cx.notify(sidebar.0.entity_id());
    }
}

/// One of x-web's four timeline-scrolling keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScrollKey {
    Home,
    End,
    PageUp,
    PageDown,
    /// One arrow-key press: about 40px, x-web's document scroll step.
    Up,
    Down,
}

/// What a scroll key asks a list to do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ScrollStep {
    /// Jump to the first row.
    Start,
    /// Jump to the last loaded row.
    End,
    /// Move the viewport by this many pixels (negative moves up).
    By(Pixels),
}

/// x-web's page step: most of a screen, with a tenth of overlap.
pub(crate) const PAGE_FRACTION: f32 = 0.9;

/// The movement one of the four keys asks for, given the list's viewport.
pub(crate) fn scroll_step(key: ScrollKey, viewport: Pixels) -> ScrollStep {
    match key {
        ScrollKey::Home => ScrollStep::Start,
        ScrollKey::End => ScrollStep::End,
        ScrollKey::PageUp => ScrollStep::By(px(-f32::from(viewport) * PAGE_FRACTION)),
        ScrollKey::PageDown => ScrollStep::By(px(f32::from(viewport) * PAGE_FRACTION)),
        ScrollKey::Up => ScrollStep::By(-tokens::size::SCROLL_LINE()),
        ScrollKey::Down => ScrollStep::By(tokens::size::SCROLL_LINE()),
    }
}

/// Applies a scroll key to a list state (Home and Explore own theirs directly).
pub(crate) fn apply_scroll(state: &ListState, key: ScrollKey) {
    let viewport = state.viewport_bounds().size.height;
    match scroll_step(key, viewport) {
        ScrollStep::Start => state.scroll_to(ListOffset {
            item_ix: 0,
            offset_in_item: px(0.0),
        }),
        ScrollStep::End => state.scroll_to_end(),
        ScrollStep::By(distance) => state.scroll_by(distance),
    }
}

/// Renders the item at an index; indexes past the data render the footer row.
pub(crate) type RowFn = Rc<dyn Fn(usize, &mut Window, &mut App) -> AnyElement>;

/// Builds a page's empty state for the footer row.
pub(crate) type EmptyFn = Rc<dyn Fn() -> AnyElement>;

/// A predicate choosing which of a feed's posts a tab shows.
pub(crate) type PostFilter = Rc<dyn Fn(&Post) -> bool>;

/// The virtualised list state for one page's timeline column.
pub(crate) struct FeedList {
    state: ListState,
    count: usize,
    /// Whether the `XRS_FEED_SCROLL` aid has moved the list once.
    aid_scrolled: bool,
}

impl Default for FeedList {
    fn default() -> Self {
        Self::new()
    }
}

impl FeedList {
    /// An empty, top-aligned list.
    pub(crate) fn new() -> Self {
        Self {
            state: ListState::new(0, ListAlignment::Top, tokens::space::XXL()),
            count: 0,
            aid_scrolled: false,
        }
    }

    /// Brings the list to the page's row count; call every render.
    pub(crate) fn sync(&mut self, count: usize) {
        if count != self.count {
            apply_count(&self.state, self.count, count);
            self.count = count;
        }
        self.apply_scroll_aid();
    }

    /// `XRS_FEED_SCROLL=<row>` scrolls the list once, after its first page laid
    /// out, so a capture can show the next page (and the footer) without a
    /// pointer. It goes through the same scroll handler a wheel does, so the
    /// load-more rule under test is the live one.
    fn apply_scroll_aid(&mut self) {
        if self.aid_scrolled {
            return;
        }
        let Some(row) = crate::dev_aid::value("XRS_FEED_SCROLL") else {
            return;
        };
        let Ok(row) = row.trim().parse::<usize>() else {
            return;
        };
        // Wait for the page that holds the row: the first frame is the empty
        // state's single row.
        if row >= self.count {
            return;
        }
        self.aid_scrolled = true;
        self.state.scroll_to(ListOffset {
            item_ix: row.min(self.count - 1),
            offset_in_item: px(0.0),
        });
    }

    /// Resets the list to `count` items and scrolls back to the first one,
    /// for a tab switch that keeps the header row in view.
    pub(crate) fn reset_to_top(&mut self, count: usize) {
        self.count = count;
        self.state.reset(count);
        self.state.scroll_to(ListOffset {
            item_ix: 0,
            offset_in_item: px(0.0),
        });
    }

    /// How far the list's first item has scrolled out of view, or a large
    /// sentinel once the list has moved past it.
    pub(crate) fn first_item_offset(&self) -> Pixels {
        let top = self.state.logical_scroll_top();
        if top.item_ix == 0 {
            top.offset_in_item
        } else {
            px(10_000.0)
        }
    }

    /// The list's current scroll position, for a page that keeps one per tab.
    pub(crate) fn position(&self) -> ListOffset {
        self.state.logical_scroll_top()
    }

    /// Scrolls back to a position the page saved earlier; a position past the
    /// end (a tab that has not loaded as many rows yet) lands on the last row.
    pub(crate) fn scroll_to_position(&mut self, position: ListOffset) {
        self.state.scroll_to(clamped_position(position, self.count));
    }

    /// Scrolls so the first item starts `offset` above the viewport's top.
    pub(crate) fn scroll_to_first_item_offset(&mut self, offset: Pixels) {
        self.state.scroll_to(ListOffset {
            item_ix: 0,
            offset_in_item: offset,
        });
    }

    /// Whether the list is scrolled to its first item.
    pub(crate) fn is_at_top(&self) -> bool {
        if self.count == 0 {
            return true;
        }
        let top = self.state.logical_scroll_top();
        top.item_ix == 0 && top.offset_in_item <= tokens::space::XS()
    }

    /// Scrolls back to the first item.
    pub(crate) fn scroll_to_top(&mut self) {
        self.state.scroll_to(ListOffset {
            item_ix: 0,
            offset_in_item: px(0.0),
        });
    }

    /// Applies one of x-web's four timeline-scrolling keys to this list.
    pub(crate) fn scroll_key(&self, key: ScrollKey) {
        apply_scroll(&self.state, key);
    }

    /// Scrolls the list so the row at `ix` is in view, used when the keyboard
    /// moves the selection past the visible range.
    pub(crate) fn scroll_to(&self, ix: usize) {
        self.state.scroll_to(ListOffset {
            item_ix: ix,
            offset_in_item: px(0.0),
        });
    }

    /// Loads the next page while the visible range nears the end of the list.
    pub(crate) fn set_load_more(&self, feed: &Entity<Feed>) {
        note_page_feed(feed);
        let feed = feed.clone();
        self.state.set_scroll_handler(move |event, _, cx| {
            if event.visible_range.end.saturating_add(LOAD_MORE_MARGIN) >= event.count
                && feed.read(cx).has_more()
            {
                feed.update(cx, Feed::load_more);
            }
        });
    }

    /// The virtualised column; row renders one item by index.
    ///
    /// The list fills the column it is mounted in: a shrink-to-fit list
    /// measures zero height until an item has been laid out, which leaves the
    /// page body blank on its first frame. Mounting also points the Tab run at
    /// this list, so tabbing past the painted rows scrolls it.
    /// The painted bounds of a row, once the list has laid it out.
    pub(crate) fn bounds_for_item(&self, ix: usize) -> Option<gpui::Bounds<Pixels>> {
        self.state.bounds_for_item(ix)
    }

    /// The page scrollbar overlay for this list, when it can scroll. Pages add
    /// it to their root with `.when_some(self.list.scrollbar_overlay(window, cx),
    /// ParentElement::child)`.
    pub(crate) fn scrollbar_overlay(&self, window: &Window, cx: &App) -> Option<AnyElement> {
        crate::ui::pages::scrollbar::overlay(&self.state, window, cx)
    }

    /// The virtualised column with the keyboard selection ring drawn over the
    /// selected row.
    pub(crate) fn render_selected(
        &self,
        row: RowFn,
        selected: Option<usize>,
        pal: Pal,
        cx: &mut App,
    ) -> impl IntoElement {
        self.render(
            Rc::new(move |ix, window, cx| {
                let element = row(ix, window, cx);
                if selected == Some(ix) {
                    selected_row(element, pal)
                } else {
                    element
                }
            }),
            cx,
        )
    }

    pub(crate) fn render(&self, row: RowFn, cx: &mut App) -> impl IntoElement {
        note_page_scroll(&self.state, cx);
        crate::ui::focus::attach_list(cx, self.state.clone(), 0);
        list(self.state.clone(), move |ix, window, cx| {
            row(ix, window, cx)
        })
        .size_full()
    }
}

/// Applies a new row count to `state`, keeping the reader where they are
/// when rows were only appended.
///
/// `ListState::reset` clears the scroll anchor, so a page that arrived while
/// the reader was near the end used to throw the timeline back to its first
/// row; `splice` adds the new rows after the anchor and leaves it alone.
/// Anything that is not an append (a tab switch, a shorter page) still resets.
pub(crate) fn apply_count(state: &ListState, old: usize, new: usize) {
    if new > old && old > 0 {
        state.splice(old..old, new - old);
    } else {
        state.reset(new);
    }
}

/// The routed page's list, when a page has drawn one.
fn page_list() -> Option<ListState> {
    PAGE_LIST.with(|cell| cell.borrow().clone())
}

/// The number of rows the routed page's list holds, or zero before one drew.
fn page_list_count() -> usize {
    page_list().map_or(0, |list| list.item_count())
}

/// An integer a run asked for by environment, when it is positive.
fn walk_integer(variable: &str) -> Option<u64> {
    crate::dev_aid::value(variable)?
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|value| *value > 0)
}

/// What one walk tick did, for the log and the stop rule.
struct WalkTick {
    /// Rows the list held when the tick started.
    count: usize,
    /// The row the tick landed on.
    at: usize,
    /// Whether the viewport moved at all.
    moved: bool,
    /// Whether the feed is fetching another page.
    paging: bool,
}

/// One walk tick: move the list, then ask the feed for the next page when the
/// last rows are in view, which is what the list's own scroll handler does on
/// a wheel.
fn walk_tick(list: &ListState, rows: usize, cx: &mut App) -> WalkTick {
    let count = list.item_count();
    let top = list.logical_scroll_top().item_ix;
    let at = top.saturating_add(rows).min(count.saturating_sub(1));
    list.scroll_to(ListOffset {
        item_ix: at,
        offset_in_item: px(0.0),
    });
    // The page owns the list's paint, so every row needs a frame.
    cx.refresh_windows();
    let feed = page_feed();
    let (wants_more, loading) = match &feed {
        Some(feed) => {
            let state = feed.read(cx);
            (
                state.has_more() && at.saturating_add(LOAD_MORE_MARGIN) >= count,
                state.is_loading_more(),
            )
        }
        None => (false, false),
    };
    if wants_more
        && !loading
        && let Some(feed) = &feed
    {
        feed.update(cx, Feed::load_more);
    }
    WalkTick {
        count,
        at,
        moved: at > top,
        paging: wants_more || loading,
    }
}

/// `XRS_FEED_WALK=<rows>` walks the routed page's list down that many rows per
/// tick, through the same list state a wheel scrolls, so a memory run can walk
/// a long timeline with no pointer and no synthetic input.
///
/// A tick every `XRS_FEED_WALK_MS` milliseconds (60 by default) lands the list
/// on the next row, which is what makes the run paint (and so decode) every row
/// it passes rather than jumping over them. The walk stops once the list has
/// neither grown nor moved for a few ticks, which is the feed's last page, and
/// logs `memrun:` lines so an outside sampler can follow it.
pub(crate) fn start_walk(cx: &mut App) {
    let Some(rows) = walk_integer("XRS_FEED_WALK") else {
        return;
    };
    let millis = walk_integer("XRS_FEED_WALK_MS").unwrap_or(WALK_STEP_MS);
    let interval = Duration::from_millis(millis);
    // A tick moves the list by whole rows; past the end it stays on the last.
    let rows = usize::try_from(rows).unwrap_or(usize::MAX).max(1);
    log::info!("memrun:walk-start rows={rows} ms={millis}");
    cx.spawn(async move |cx| {
        // The routed page publishes its list on its first frame, and its rows
        // arrive with the first page a moment later.
        while page_list_count() == 0 {
            cx.background_executor().timer(interval).await;
        }
        let mut idle = 0_u32;
        let mut ticks = 0_u64;
        let mut last_count = 0_usize;
        loop {
            cx.background_executor().timer(interval).await;
            let Some(list) = page_list() else {
                log::info!("memrun:walk-done ticks={ticks} rows=0 no-list");
                break;
            };
            let tick = cx.update(|cx| walk_tick(&list, rows, cx));
            ticks = ticks.saturating_add(1);
            // A page that just arrived moves the end of the list, so the walk
            // is not stuck even when this step could not move the viewport.
            if tick.moved || tick.count != last_count || tick.paging {
                idle = 0;
            } else {
                idle = idle.saturating_add(1);
            }
            last_count = tick.count;
            if ticks.is_multiple_of(WALK_REPORT_TICKS) {
                log::info!(
                    "memrun:walk ticks={ticks} rows={} at={}",
                    tick.count,
                    tick.at
                );
            }
            if idle >= WALK_IDLE_TICKS {
                log::info!("memrun:walk-done ticks={ticks} rows={}", tick.count);
                break;
            }
        }
    })
    .detach();
}

/// A keyboard command aimed at the selected post of a feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PostKey {
    Next,
    Previous,
    Open,
    Like,
    Reply,
    Repost,
    Bookmark,
    Share,
    ExpandMedia,
    Mute,
    Block,
}

/// The next selection after `current` when it moves `delta` rows.
///
/// The list wraps at both ends, the way x-web's j/k walk a timeline, and a
/// list with no rows has no selection. From nothing, j starts at the first row
/// and k at the last.
pub(crate) fn step_selection(current: Option<usize>, len: usize, delta: isize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let len = len.cast_signed();
    let next = match current {
        Some(ix) => (ix.cast_signed() + delta).rem_euclid(len),
        None if delta < 0 => len - 1,
        None => 0,
    };
    Some(next.cast_unsigned())
}

/// The keyboard selection over one feed list's posts.
#[derive(Debug, Default)]
pub(crate) struct PostSelection {
    selected: Option<usize>,
}

impl PostSelection {
    /// The selected row, when there is one.
    pub(crate) fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Sets the selection outright, for pages that own their list state.
    pub(crate) fn select(&mut self, selected: Option<usize>) {
        self.selected = selected;
    }

    /// Moves the selection, scrolling its row into view.
    fn step(&mut self, list: &FeedList, count: usize, delta: isize) -> Option<usize> {
        let next = step_selection(self.selected, count, delta);
        self.selected = next;
        if let Some(ix) = next {
            list.scroll_to(ix);
        }
        next
    }
}

/// Draws the focus ring over a selected row.
///
/// x-web rings the focused article with a 2px light-blue inset shadow, square
/// corners, not the pill or the accent the buttons use (`rgb(142, 205, 248)`;
/// live 1280 j/k probe).
pub(crate) fn selected_row(row: AnyElement, _pal: Pal) -> AnyElement {
    // The list clips each row to its own bounds, so the ring is drawn inside
    // them (0 spread) and painted over the row rather than under it, which is
    // what keeps it visible on the detail page's tall focal row.
    div()
        .relative()
        .child(row)
        .child(
            div()
                .absolute()
                .inset_0()
                .border_2()
                .border_color(tokens::color::SELECTION_RING),
        )
        .into_any_element()
}

/// Starts the first mostly-visible video row when autoplay is on.
///
/// One player at a time: while a row plays, nothing else starts, and the
/// existing watchdog stops it once the row scrolls out of the list's painted
/// range, after which the next visible video can take over.
pub(crate) fn autoplay_visible_video(
    feed: &Entity<Feed>,
    list: &FeedList,
    window: &Window,
    cx: &mut App,
) {
    if !crate::prefs::autoplay_videos(cx) || crate::ui::video::playing_url().is_some() {
        return;
    }
    let viewport = gpui::Bounds::new(gpui::point(px(0.0), px(0.0)), window.viewport_size());
    let candidate = feed
        .read(cx)
        .posts()
        .iter()
        .enumerate()
        .find_map(|(ix, post)| {
            let bounds = list.bounds_for_item(ix)?;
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

/// Runs a per-post key against the selected row of `feed`'s timeline.
///
/// Returns whether the key applied: false when nothing is selected, the feed
/// is empty, or the row's post has no target for that key.
pub(crate) fn handle_post_key(
    feed: &Entity<Feed>,
    list: &FeedList,
    selection: &mut PostSelection,
    key: PostKey,
    pal: Pal,
    cx: &mut App,
) -> bool {
    let count = feed.read(cx).posts().len();
    if matches!(key, PostKey::Next | PostKey::Previous) {
        let delta = if key == PostKey::Next { 1 } else { -1 };
        return selection.step(list, count, delta).is_some();
    }
    let Some(post) = selection
        .selected()
        .and_then(|ix| feed.read(cx).posts().get(ix).cloned())
    else {
        return false;
    };
    let anchor = selection.selected().and_then(|ix| list.bounds_for_item(ix));
    let _ = pal;
    act_on_post(&post, key, anchor, cx)
}

/// Applies a per-post key to `post`, the way the row's own controls would.
///
/// The engagement keys go through the service store, which applies the flip
/// optimistically to every view of the post; repost and share open their menus
/// anchored on the row's top-left corner when the row has bounds, so a
/// keyboard press lands the menu where a click would have.
pub(crate) fn act_on_post(
    post: &Post,
    key: PostKey,
    anchor: Option<gpui::Bounds<Pixels>>,
    cx: &mut App,
) -> bool {
    let menu_target = || {
        crate::shell::post_menu::MenuTarget::new(&post.id, &post.author.screen_name, &post.text)
            .with_author(post.author.clone())
            .with_feedback(post.feedback.clone())
            .with_engagement(post.reposted, post.bookmarked)
    };
    let position = anchor.map(|bounds| bounds.origin + gpui::point(px(8.0), px(8.0)));
    match key {
        PostKey::Next | PostKey::Previous => return false,
        PostKey::Open => nav::navigate(cx, Route::Post(post.id.clone())),
        PostKey::Reply => nav::navigate(
            cx,
            Route::Compose {
                reply_to: Some(post.id.clone()),
                quote: None,
            },
        ),
        PostKey::Like => service::toggle_like(&post.id, !post.liked, cx),
        PostKey::Bookmark => service::toggle_bookmark(&post.id, !post.bookmarked, cx),
        PostKey::Mute | PostKey::Block => {
            crate::shell::post_menu::moderate(&menu_target(), key == PostKey::Block, cx);
        }
        PostKey::Repost => match position {
            Some(position) => crate::shell::post_menu::open_with(
                crate::shell::post_menu::MenuKind::Repost,
                menu_target(),
                position,
                cx,
            ),
            None => service::toggle_repost(&post.id, !post.reposted, cx),
        },
        PostKey::Share => match position {
            Some(position) => crate::shell::post_menu::open_with(
                crate::shell::post_menu::MenuKind::Share,
                menu_target(),
                position,
                cx,
            ),
            None => share_post(post, cx),
        },
        PostKey::ExpandMedia => match post.media.first() {
            Some(_) => crate::shell::media_viewer::open(cx, post.media.clone(), 0),
            None => return false,
        },
    }
    true
}

/// A feed a page renders, with the subscription that re-renders the page.
pub(crate) struct TrackedFeed {
    /// The feed entity the page renders.
    pub(crate) feed: Entity<Feed>,
}

impl TrackedFeed {
    /// Opens the feed and registers its subscription on the page.
    pub(crate) fn open<V: 'static>(
        kind: FeedKind,
        cx: &mut Context<'_, V>,
        subscriptions: &mut Vec<Subscription>,
    ) -> Self {
        debug!("opening a {} feed", kind.label());
        let feed = Feed::open(kind, cx);
        Self::adopt(feed, cx, subscriptions)
    }

    /// Wraps a feed this session already opened, so a page that comes back to
    /// a cached route re-renders it without fetching another page.
    pub(crate) fn adopt<V: 'static>(
        feed: Entity<Feed>,
        cx: &mut Context<'_, V>,
        subscriptions: &mut Vec<Subscription>,
    ) -> Self {
        debug!("tracking a {} feed", feed.read(cx).kind().label());
        subscriptions.push(cx.observe(&feed, |_, _, cx| cx.notify()));
        Self { feed }
    }
}

/// The page-standard post-action handler: navigation actions route through the
/// navigator; like, repost and bookmark are dispatched to the service, whose
/// store carries the optimistic state to every row.
pub(crate) fn feed_action_handler(feed: &Entity<Feed>) -> PostActionHandler {
    let feed = feed.clone();
    Rc::new(move |action, _window, cx| match action {
        PostAction::Open(id) => nav::navigate(cx, Route::Post(id)),
        PostAction::OpenProfile(handle) => nav::navigate(cx, Route::Profile(handle)),
        PostAction::Reply(id) => nav::navigate(
            cx,
            Route::Compose {
                reply_to: Some(id),
                quote: None,
            },
        ),
        PostAction::OpenHashtag(tag) => nav::navigate(cx, Route::Search(nav::tag_query(&tag))),
        PostAction::Like(id) => dispatch(&feed, MutationAction::Like, &id, cx),
        PostAction::Repost(id) => dispatch(&feed, MutationAction::Repost, &id, cx),
        PostAction::Bookmark(id) => dispatch(&feed, MutationAction::Bookmark, &id, cx),
        PostAction::OpenUrl(url) => {
            crate::shell::webview::open_link(&url, cx);
        }
        PostAction::Share(id) => {
            let url = feed
                .read(cx)
                .posts()
                .iter()
                .find(|post| post.id == id)
                .map(|post| {
                    format!(
                        "https://x.com/{}/status/{}",
                        post.author.screen_name, post.id
                    )
                });
            if let Some(url) = url {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(url));
                crate::shell::toast::show(cx);
            }
        }
        PostAction::OpenMedia(media, index) => crate::shell::media_viewer::open(cx, media, index),
        PostAction::ThreadMore(id) => thread_more(&feed, id, cx),
        PostAction::Translate(id) => toggle_translation(&feed, id, cx),
        PostAction::Views(id) => {
            let post = feed
                .read(cx)
                .posts()
                .iter()
                .find(|post| post.id == id)
                .cloned();
            if let Some(post) = post {
                open_analytics(&post, cx);
            }
        }
        PostAction::ExpandText(id) => expand_text(&feed, id, cx),
        PostAction::OpenEditHistory(url) => {
            crate::shell::webview::open(&url, "Edit history", cx);
        }
    })
}

/// Toggle a long post's inline "Show more" and redraw the feed that shows it.
pub(crate) fn expand_text(feed: &Entity<Feed>, id: String, cx: &mut App) {
    service::store::toggle_expansion(&id, cx);
    feed.update(cx, |_, cx| cx.notify());
}

/// Opens X's analytics page for the post in the signed-in `WebView2` window.
pub(crate) fn open_analytics(post: &Post, cx: &mut App) {
    let url = format!(
        "https://x.com/{}/status/{}/analytics",
        post.author.screen_name, post.id
    );
    crate::shell::webview::open(&url, "Post analytics", cx);
}

/// Flips a post between its original and its translation, redrawing the feed
/// that shows it. The payload's Grok translation is already local, so this is a
/// reveal rather than a request.
pub(crate) fn toggle_translation(feed: &Entity<Feed>, id: String, cx: &mut App) {
    service::store::toggle_translation(&id, cx);
    feed.update(cx, |_, cx| cx.notify());
}

/// Pages a conversation module's "Show more replies" through the feed that
/// owns it, and opens the post when this client cannot page it.
///
/// The module cursor rides on the post that carries the prompt, and paging it
/// needs the live API: fixture timelines carry no module cursors, and a signed
/// out session has nothing to ask.
pub(crate) fn thread_more(feed: &Entity<Feed>, id: String, cx: &mut App) {
    let cursor = feed
        .read(cx)
        .posts()
        .iter()
        .find(|post| post.id == id)
        .and_then(|post| post.thread_cursor.clone());
    let pageable = !service::use_fixtures(cx) && service::client(cx).is_some();
    match (pageable, cursor) {
        (true, Some(cursor)) => {
            feed.update(cx, |feed, cx| feed.load_thread_more(&id, &cursor, cx));
        }
        _ => nav::navigate(cx, Route::Post(id)),
    }
}

/// The same handler for a page that draws posts without keeping a `Feed`:
/// the Explore page's "Posts for you" rows. Navigation goes through the
/// navigator, toggles through the service store and media to the shell viewer,
/// exactly like [`feed_action_handler`]; the toggle direction is read off
/// `post`, the row's own copy.
pub(crate) fn post_action_handler(post: Post) -> PostActionHandler {
    Rc::new(move |action, _window, cx| match action {
        // Without a feed there is nothing to page, so a module prompt opens
        // the conversation like the row itself does.
        PostAction::Open(id) | PostAction::ThreadMore(id) => nav::navigate(cx, Route::Post(id)),
        // The page that owns this row redraws on its next frame; the store
        // already holds the new translated view.
        PostAction::Translate(id) => service::store::toggle_translation(&id, cx),
        PostAction::OpenProfile(handle) => nav::navigate(cx, Route::Profile(handle)),
        PostAction::Reply(id) => nav::navigate(
            cx,
            Route::Compose {
                reply_to: Some(id),
                quote: None,
            },
        ),
        PostAction::OpenHashtag(tag) => nav::navigate(cx, Route::Search(nav::tag_query(&tag))),
        PostAction::Like(_) => toggle_post(&post, MutationAction::Like, cx),
        PostAction::Repost(_) => toggle_post(&post, MutationAction::Repost, cx),
        PostAction::Bookmark(_) => toggle_post(&post, MutationAction::Bookmark, cx),
        PostAction::OpenUrl(url) => {
            crate::shell::webview::open_link(&url, cx);
        }
        PostAction::Share(_) => share_post(&post, cx),
        PostAction::Views(_) => open_analytics(&post, cx),
        PostAction::OpenMedia(media, index) => crate::shell::media_viewer::open(cx, media, index),
        // The page that owns this row redraws on its next frame; the store
        // already holds the new expansion.
        PostAction::ExpandText(id) => service::store::toggle_expansion(&id, cx),
        PostAction::OpenEditHistory(url) => {
            crate::shell::webview::open(&url, "Edit history", cx);
        }
    })
}

/// Flips one engagement flag on `post` through the service store.
fn toggle_post(post: &Post, action: MutationAction, cx: &mut App) {
    let on = !service::store::engaged(post, action, cx);
    match action {
        MutationAction::Like => service::toggle_like(&post.id, on, cx),
        MutationAction::Repost => service::toggle_repost(&post.id, on, cx),
        MutationAction::Bookmark => service::toggle_bookmark(&post.id, on, cx),
        MutationAction::CreatePost | MutationAction::Delete => {}
    }
}

/// Copies a post's permalink and shows the shell's copy toast.
fn share_post(post: &Post, cx: &mut App) {
    let url = format!(
        "https://x.com/{}/status/{}",
        post.author.screen_name, post.id
    );
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(url));
    crate::shell::toast::show(cx);
}
/// Dispatches a toggle for the row's post.
///
/// The store is the source of truth and applies the change to every view, so
/// the page neither flips its copy nor remembers what it flipped: the next
/// state is the flip of what the row actually shows.
fn dispatch(feed: &Entity<Feed>, action: MutationAction, id: &str, cx: &mut App) {
    let on = feed
        .read(cx)
        .posts()
        .iter()
        .find(|post| post.id == id)
        .is_none_or(|post| !service::store::engaged(post, action, cx));
    match action {
        MutationAction::Like => service::toggle_like(id, on, cx),
        MutationAction::Repost => service::toggle_repost(id, on, cx),
        MutationAction::Bookmark => service::toggle_bookmark(id, on, cx),
        MutationAction::CreatePost | MutationAction::Delete => {}
    }
}

/// Rows for a (possibly filtered) slice of a feed's posts: a post row per
/// matching post, then the footer once the slice runs out.
pub(crate) fn post_rows(
    feed: &Entity<Feed>,
    filter: Option<PostFilter>,
    handler: PostActionHandler,
    pal: Pal,
    empty: EmptyFn,
) -> RowFn {
    post_rows_with(feed, filter, false, false, handler, pal, empty, |_| {})
}

/// Whether the feed's posts run from most to least liked, which is what the
/// profile's "Most liked" filter asks X for and what it answers with only when
/// its sort switch is honoured (it is not, as of the r36 live probe: the page
/// comes back in the plain timeline order).
pub(crate) fn posts_run_by_likes(posts: &[Post]) -> bool {
    posts
        .iter()
        .filter(|post| !post.is_pinned)
        .map(|post| post.metrics.likes)
        .collect::<Vec<_>>()
        .windows(2)
        .all(|pair| pair[0] >= pair[1])
}

/// The same check on a borrowed slice (the test's own pages).
#[cfg(test)]
fn page_posts_by_likes(posts: &[Post]) -> bool {
    posts_run_by_likes(posts)
}

/// The page's posts in the order a "Most liked" feed shows them: the pinned
/// post stays on top, the rest sort by likes (stable, so ties keep the
/// timeline's order).
fn likes_first(posts: &mut [Post]) {
    posts.sort_by_key(|post| (!post.is_pinned, std::cmp::Reverse(post.metrics.likes)));
}

/// Rows like `post_rows`, with a hook that adjusts each post before it draws.
///
/// The profile uses it for the labels a tab implies: the pinned post's
/// "Pinned" line and the bare "Reposted" line of the Reposts tab, neither of
/// which the timeline payload marks on its own.
#[expect(
    clippy::too_many_arguments,
    reason = "a row builder needs the feed, its filter and order, handlers and a palette"
)]
pub(crate) fn post_rows_with(
    feed: &Entity<Feed>,
    filter: Option<PostFilter>,
    most_liked: bool,
    poster_only: bool,
    handler: PostActionHandler,
    pal: Pal,
    empty: EmptyFn,
    decorate: impl Fn(&mut Post) + 'static,
) -> RowFn {
    let feed = feed.clone();
    let retry = feed_retry(feed.clone());
    Rc::new(move |ix, window, cx| {
        // The post is cloned first: the row needs the app mutably for the
        // focus handles on its action buttons.
        let post = page_posts(&feed, filter.as_ref(), most_liked, cx)
            .get(ix)
            .cloned();
        let Some(post) = post else {
            let state = feed.read(cx);
            return footer(state, pal, &retry, &empty);
        };
        let mut shown = service::store::render(&post, cx).into_owned();
        decorate(&mut shown);
        post_row_at(
            &shown,
            pal,
            Rc::clone(&handler),
            ix,
            poster_only,
            window,
            cx,
        )
    })
}

/// The feed's posts as the tab draws them: filtered, and ordered by likes when
/// the page asked for that order.
fn page_posts(
    feed: &Entity<Feed>,
    filter: Option<&PostFilter>,
    most_liked: bool,
    cx: &App,
) -> Vec<Post> {
    let state = feed.read(cx);
    let mut posts: Vec<Post> = state
        .posts()
        .iter()
        .filter(|post| keep(post, filter))
        .cloned()
        .collect();
    if most_liked {
        likes_first(&mut posts);
    }
    posts
}

/// The number of items `post_rows` renders for feed right now.
pub(crate) fn post_row_count(feed: &Feed, filter: Option<&PostFilter>) -> usize {
    let slice = feed
        .posts()
        .iter()
        .filter(|post| keep(post, filter))
        .count();
    slice + usize::from(slice == 0 || is_pending(feed))
}

/// Rows for the distinct authors of a feed's posts, rendered as user cells.
#[expect(
    dead_code,
    reason = "search asks X for the People product, so the post-derived people rows wait for a page that needs them"
)]
pub(crate) fn people_rows(feed: &Entity<Feed>, pal: Pal, empty: EmptyFn) -> RowFn {
    let feed = feed.clone();
    let retry = feed_retry(feed.clone());
    Rc::new(move |ix, window, cx| {
        let state = feed.read(cx);
        let people = distinct_authors(state);
        match people.get(ix) {
            Some(user) => {
                // The store carries a follow made from any other view, so the
                // pill here agrees with the profile header.
                let shown = service::follow_store::render(user, cx);
                let open = profile_open(&shown.screen_name);
                let follow = follow_handler(&shown);
                user_cell(
                    ("person", ix),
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
            }
            None => footer(state, pal, &retry, &empty),
        }
    })
}

/// The number of items `people_rows` renders for feed right now.
#[expect(dead_code, reason = "paired with people_rows, which no page uses yet")]
pub(crate) fn people_row_count(feed: &Feed) -> usize {
    let people = distinct_authors(feed).len();
    people + usize::from(people == 0 || is_pending(feed))
}

/// A handler that opens a profile route.
#[expect(dead_code, reason = "a helper of people_rows while it is unused")]
fn profile_open(screen_name: &str) -> ClickHandler {
    let handle = screen_name.to_owned();
    Rc::new(move |_, cx| nav::navigate(cx, Route::Profile(handle.clone())))
}

/// A retry handler that refreshes the feed, for pages that draw their own
/// rows (the profile media grid) and still need the shared footer.
pub(crate) fn feed_retry(feed: Entity<Feed>) -> ClickHandler {
    Rc::new(move |_, cx| feed.update(cx, Feed::refresh))
}

/// A retry handler that runs retry on the page, if the page still exists.
pub(crate) fn page_retry<V: 'static>(
    page: &Entity<V>,
    retry: impl Fn(&mut V, &mut Context<'_, V>) + 'static,
) -> ClickHandler {
    let weak = page.downgrade();
    Rc::new(move |_, cx| {
        if let Some(page) = weak.upgrade() {
            page.update(cx, |page, cx| retry(page, cx));
        }
    })
}

/// A saved scroll position clamped to a list of `count` rows.
///
/// Tabs keep their own scroll position; one that has fewer rows than when it
/// was left (its feed was refreshed) lands on its last row rather than past
/// the end.
fn clamped_position(position: ListOffset, count: usize) -> ListOffset {
    if position.item_ix >= count {
        ListOffset {
            item_ix: count,
            offset_in_item: px(0.0),
        }
    } else {
        position
    }
}
/// The first author per screen name, in feed order.
#[expect(dead_code, reason = "a helper of people_rows while it is unused")]
fn distinct_authors(feed: &Feed) -> Vec<User> {
    let mut people: Vec<User> = Vec::new();
    for post in feed.posts() {
        if people.iter().any(|user| {
            user.screen_name
                .eq_ignore_ascii_case(&post.author.screen_name)
        }) {
            continue;
        }
        people.push(post.author.clone());
    }
    people
}

/// What the footer's Retry asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RetryAction {
    /// Re-request the cursor that failed, keeping the rows on screen.
    LoadMore,
    /// Start the page again, for a first page that never loaded.
    Refresh,
}

/// The footer's Retry re-requests only the failed next page's cursor when rows
/// are already on screen, and a fresh first page when nothing loaded.
pub(crate) fn retry_action(loaded: usize) -> RetryAction {
    if loaded > 0 {
        RetryAction::LoadMore
    } else {
        RetryAction::Refresh
    }
}

/// Whether a failed page draws x-web's inline Retry row rather than the
/// page's centred error: a feed that already shows rows keeps them and offers
/// the retry underneath, while an empty one takes the full state.
pub(crate) fn inline_page_error(loaded: usize) -> bool {
    loaded > 0
}

/// Whether a footer row is showing (an error, or a load in flight).
pub(crate) fn is_pending(feed: &Feed) -> bool {
    feed.error().is_some() || feed.is_loading() || feed.is_loading_more()
}

/// The footer row: the error with Retry, the loading row, or the page's empty
/// state once the feed finished loading with nothing to show.
pub(crate) fn footer(feed: &Feed, pal: Pal, retry: &ClickHandler, empty: &EmptyFn) -> AnyElement {
    if let Some(message) = feed.error() {
        status::failed_state(message, Rc::clone(retry), pal)
    } else if feed.is_loading() || feed.is_loading_more() {
        status::loading_state(pal)
    } else {
        empty()
    }
}

/// A centered secondary empty-state message for a feed's footer row.
pub(crate) fn empty_message(pal: Pal, message: &str) -> EmptyFn {
    let message = message.to_owned();
    Rc::new(move || {
        div()
            .w_full()
            .p(tokens::space::XXXL())
            .text_color(pal.fg_secondary)
            .with_text(tokens::type_scale::BODY())
            .child(message.clone())
            .into_any_element()
    })
}

/// Whether post passes filter (None keeps everything).
fn keep(post: &Post, filter: Option<&PostFilter>) -> bool {
    filter.is_none_or(|keep| keep(post))
}

#[cfg(test)]
mod tests {
    use super::{
        RetryAction, ScrollKey, ScrollStep, apply_count, clamped_position, inline_page_error, keep,
        likes_first, page_posts_by_likes, retry_action, scroll_step, step_selection,
    };
    use crate::data::Post;
    use gpui::{ListOffset, px};
    use std::rc::Rc;

    #[test]
    fn retry_re_requests_the_failed_cursor_only() {
        // Nothing loaded: the page starts again. Rows on screen: only the
        // failed next page's cursor is asked for again.
        assert_eq!(retry_action(0), RetryAction::Refresh);
        assert_eq!(retry_action(1), RetryAction::LoadMore);
        assert_eq!(retry_action(20), RetryAction::LoadMore);
    }

    #[test]
    fn a_failed_page_picks_its_error_row_by_what_is_loaded() {
        // An empty feed takes the page's centred error; a feed that already
        // shows rows keeps them and takes the inline Retry row underneath.
        assert!(!inline_page_error(0));
        assert!(inline_page_error(1));
        assert!(inline_page_error(20));
    }

    #[test]
    fn every_scroll_key_maps_to_x_webs_steps() {
        // Home and End jump to the timeline's ends; PageUp/PageDown move by
        // 0.9 of the viewport, the same overlap Space uses.
        let viewport = px(800.0);
        assert_eq!(scroll_step(ScrollKey::Home, viewport), ScrollStep::Start);
        assert_eq!(scroll_step(ScrollKey::End, viewport), ScrollStep::End);
        assert_eq!(
            scroll_step(ScrollKey::PageDown, viewport),
            ScrollStep::By(px(720.0))
        );
        assert_eq!(
            scroll_step(ScrollKey::PageUp, viewport),
            ScrollStep::By(px(-720.0))
        );
        // A zero-height viewport (before the first layout) still pages by a
        // defined amount rather than panicking.
        assert_eq!(
            scroll_step(ScrollKey::PageDown, px(0.0)),
            ScrollStep::By(px(0.0))
        );
        // The arrows move a line: x-web scrolls about 40px per press.
        assert_eq!(
            scroll_step(ScrollKey::Down, viewport),
            ScrollStep::By(px(40.0))
        );
        assert_eq!(
            scroll_step(ScrollKey::Up, viewport),
            ScrollStep::By(px(-40.0))
        );
    }

    #[test]
    fn an_appended_page_keeps_the_readers_place() {
        // A reader parked on the last row: a page arriving under them (and the
        // footer row that loads it) must not move the list back to the top.
        let state = gpui::ListState::new(11, gpui::ListAlignment::Top, px(24.0));
        state.scroll_to(ListOffset {
            item_ix: 10,
            offset_in_item: px(0.0),
        });
        apply_count(&state, 11, 12);
        assert_eq!(state.logical_scroll_top().item_ix, 10);
        apply_count(&state, 12, 21);
        assert_eq!(state.logical_scroll_top().item_ix, 10);
        assert_eq!(state.item_count(), 21);
    }

    #[test]
    fn a_shorter_or_first_page_starts_at_the_top() {
        let state = gpui::ListState::new(0, gpui::ListAlignment::Top, px(24.0));
        apply_count(&state, 0, 11);
        assert_eq!(state.item_count(), 11);
        assert_eq!(state.logical_scroll_top().item_ix, 0);
        state.scroll_to(ListOffset {
            item_ix: 5,
            offset_in_item: px(0.0),
        });
        // A tab with fewer rows than the last one is a fresh list.
        apply_count(&state, 11, 3);
        assert_eq!(state.item_count(), 3);
        assert_eq!(state.logical_scroll_top().item_ix, 0);
    }

    #[test]
    fn a_saved_scroll_position_is_clamped_to_the_rows_a_tab_has() {
        let saved = |item_ix, offset| ListOffset {
            item_ix,
            offset_in_item: px(offset),
        };
        // Inside the list: kept as saved.
        assert_eq!(clamped_position(saved(3, 40.0), 10).item_ix, 3);
        assert_eq!(
            clamped_position(saved(3, 40.0), 10).offset_in_item,
            px(40.0)
        );
        // Past the end: the last row, at its top.
        assert_eq!(clamped_position(saved(8, 40.0), 4).item_ix, 4);
        assert_eq!(clamped_position(saved(8, 40.0), 4).offset_in_item, px(0.0));
    }

    #[test]
    fn most_liked_keeps_the_pinned_post_on_top_and_sorts_the_rest() {
        let post = |id: &str, likes: i64, pinned: bool| Post {
            id: String::from(id),
            is_pinned: pinned,
            metrics: crate::data::PostMetrics {
                likes,
                ..Default::default()
            },
            ..Post::default()
        };
        let mut posts = vec![
            post("a", 10, false),
            post("pin", 1, true),
            post("b", 90, false),
        ];
        assert!(
            !page_posts_by_likes(&posts),
            "the timeline order is not by likes"
        );
        likes_first(&mut posts);
        let ids: Vec<&str> = posts.iter().map(|post| post.id.as_str()).collect();
        assert_eq!(ids, ["pin", "b", "a"]);
        assert!(page_posts_by_likes(&posts));
    }

    #[test]
    fn the_selection_walks_the_rows_and_wraps() {
        assert_eq!(step_selection(None, 5, 1), Some(0), "j starts at the top");
        assert_eq!(step_selection(None, 5, -1), Some(4), "k starts at the end");
        assert_eq!(step_selection(Some(0), 5, 1), Some(1));
        assert_eq!(step_selection(Some(4), 5, 1), Some(0), "past the end wraps");
        assert_eq!(
            step_selection(Some(0), 5, -1),
            Some(4),
            "before the start wraps"
        );
        assert_eq!(step_selection(Some(2), 5, 3), Some(0));
        assert_eq!(step_selection(Some(2), 5, -3), Some(4));
    }
    #[test]
    fn an_empty_list_has_no_selection() {
        assert_eq!(step_selection(None, 0, 1), None);
        assert_eq!(step_selection(Some(0), 0, -1), None);
    }

    #[test]
    fn an_empty_filter_keeps_every_post() {
        let post = Post {
            id: "1".to_owned(),
            ..Post::default()
        };
        assert!(keep(&post, None));
    }

    #[test]
    fn a_filter_decision_decides_the_row() {
        let post = Post {
            id: "1".to_owned(),
            liked: true,
            ..Post::default()
        };
        let liked: super::PostFilter = Rc::new(|post: &Post| post.liked);
        assert!(keep(&post, Some(&liked)));
        assert!(!keep(&Post::default(), Some(&liked)));
    }
}
