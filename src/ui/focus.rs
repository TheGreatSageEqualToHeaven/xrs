//! Stable focus handles for elements that have no entity of their own.
//!
//! Timeline rows, trend rows and user cells are rebuilt every frame from data,
//! so a handle created during one render would be gone by the next and the Tab
//! order (and the focus ring) would keep resetting. This registry keeps one
//! handle per named element for the life of the app: the same key always maps
//! to the same handle, so focus survives re-renders and the tab order stays put.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{App, FocusHandle, Global, ListState, Window};

/// The first tab index a row may claim; bands keep page chrome below it.
pub const ROW_BASE: isize = 1_000;
/// How many tab stops one row may hold (six post actions, plus slack).
pub const ROW_STRIDE: isize = 10;
/// Rows past this cap share the last band; a page that long cannot be visited
/// by Tab anyway, and the cap keeps the index inside a sane range.
const MAX_ROWS: usize = 9_000;

/// How long a Tab that scrolled the list waits for the new row to paint.
const WANTED_TIMEOUT: Duration = Duration::from_millis(600);

/// How many element stops the registry remembers before it drops the ones
/// looked up longest ago.
///
/// A timeline scrolls new row ids past the registry forever, and each row owns
/// one stop per action; without a bound a long session keeps a handle for every
/// post it ever painted, and the Tab walk scans them all.
const HANDLE_CAPACITY: usize = 2_048;

/// How many lookups count as "now": a screenful of rows being drawn is never
/// dropped, which keeps a row's stop stable for the whole frame that paints it.
const RECENT_LOOKUPS: u64 = 256;

/// The virtualised list the Tab run walks into, and where its rows start.
#[derive(Clone, Debug)]
pub struct ListLink {
    /// The list's scroll state.
    pub list: ListState,
    /// How many list items precede row 0 (Home keeps its composer there).
    pub item_offset: usize,
}

/// Where a Tab that ran off the painted end should go.
#[derive(Debug, PartialEq, Eq)]
pub struct RowAdvance {
    /// The tab index to focus once the row paints.
    pub index: isize,
    /// The list item to scroll into view.
    pub item: usize,
}

/// A stop the Tab run (or a screenshot aid) asked for.
#[derive(Clone, Debug)]
struct Wanted {
    /// The tab index to focus.
    index: isize,
    /// The focus key's text when an aid names the surface it means: two
    /// surfaces can share a band (the discovery column's user cells sit on the
    /// page rows' indices).
    key: Option<String>,
    /// When the request was made.
    since: Instant,
}

/// One named element's stop and when it was last looked up.
#[derive(Debug)]
struct Stop {
    handle: FocusHandle,
    /// The lookup tick at which this stop was last asked for.
    seen: u64,
}

/// One stable handle per named element.
#[derive(Debug, Default)]
pub struct Registry {
    handles: HashMap<String, Stop>,
    /// The list Tab can scroll when it reaches the painted end.
    list: Option<ListLink>,
    /// The stop to focus once its row paints.
    wanted: Option<Wanted>,
    /// The lookup clock the stops are aged by.
    tick: u64,
}

impl Registry {
    /// The stop `key` names, touched so it stays off the eviction list.
    fn recall(&mut self, key: &str, index: isize) -> Option<FocusHandle> {
        self.tick = self.tick.saturating_add(1);
        let tick = self.tick;
        let stop = self.handles.get_mut(key)?;
        stop.seen = tick;
        let handle = stop.handle.clone();
        Some(if handle.tab_index == index {
            handle
        } else {
            handle.tab_index(index)
        })
    }

    /// Keeps a new stop, dropping the ones looked up longest ago when the
    /// table is full.
    fn remember(&mut self, key: &str, handle: FocusHandle) {
        self.tick = self.tick.saturating_add(1);
        let tick = self.tick;
        if self.handles.len() >= HANDLE_CAPACITY {
            let seen: Vec<(String, u64)> = self
                .handles
                .iter()
                .map(|(key, stop)| (key.clone(), stop.seen))
                .collect();
            for victim in stale_stops(&seen, HANDLE_CAPACITY, key, tick) {
                self.handles.remove(&victim);
            }
        }
        self.handles
            .insert(key.to_owned(), Stop { handle, seen: tick });
    }
}

/// The keys to drop from a stop table of `(key, last looked up)` so at most
/// `capacity` remain: the ones looked up longest ago, outside the window the
/// frame being drawn still reads, and never `keep` itself.
///
/// An empty answer means every stop was touched just now (a fresh screen of
/// rows): the table is left over capacity rather than dropping a handle the
/// frame is painting, and the next insert trims it.
fn stale_stops(stops: &[(String, u64)], capacity: usize, keep: &str, now: u64) -> Vec<String> {
    let excess = stops.len().saturating_sub(capacity);
    if excess == 0 {
        return Vec::new();
    }
    let floor = now.saturating_sub(RECENT_LOOKUPS);
    let mut eligible: Vec<&(String, u64)> = stops
        .iter()
        .filter(|(key, seen)| key != keep && *seen <= floor)
        .collect();
    eligible.sort_by_key(|(_, seen)| *seen);
    eligible
        .into_iter()
        .take(excess)
        .map(|(key, _)| key.clone())
        .collect()
}

impl Global for Registry {}

/// Points the Tab run at the list the page is showing. Rows rebuild their
/// handles every frame, so each page calls this while it renders.
pub fn attach_list(cx: &mut App, list: ListState, item_offset: usize) {
    if cx.has_global::<Registry>() {
        cx.global_mut::<Registry>().list = Some(ListLink { list, item_offset });
    }
}

/// The next row's stop and list item, when Tab runs off the painted end of
/// `list`. Pure band maths, so the walk can be tested without a window.
pub fn row_advance(focused: isize, forward: bool, list: &ListLink) -> Option<RowAdvance> {
    let offset = focused - ROW_BASE;
    if offset < 0 {
        return None;
    }
    let row = (offset / ROW_STRIDE).cast_unsigned();
    let next_row = if forward {
        row + 1
    } else {
        row.checked_sub(1)?
    };
    // Both directions land on the row's first stop, which every row has.
    let next_slot = 0;
    let item = next_row + list.item_offset;
    if item >= list.list.item_count() {
        return None;
    }
    Some(RowAdvance {
        index: row_index(next_row, next_slot),
        item,
    })
}

/// Whether a live handle already holds `index` (the row is painted).
fn painted(cx: &App, index: isize) -> bool {
    cx.try_global::<Registry>().is_some_and(|registry| {
        registry
            .handles
            .values()
            .any(|stop| stop.handle.tab_index == index)
    })
}

/// Advances the Tab run one stop: when the focused stop is the painted end of
/// a virtualised list, the list scrolls to the next row and the row is focused
/// as soon as it paints. Returns whether it handled the move; when it returns
/// false the caller runs its normal focus walk.
pub fn advance(window: &mut Window, cx: &mut App, forward: bool) -> bool {
    let Some(focused) = window.focused(cx) else {
        return false;
    };
    let next = focused.tab_index + if forward { 1 } else { -1 };
    if focused.tab_index < ROW_BASE || next < ROW_BASE || painted(cx, next) {
        return false;
    }
    let Some(list) = cx.try_global::<Registry>().and_then(|r| r.list.clone()) else {
        return false;
    };
    let Some(target) = row_advance(focused.tab_index, forward, &list) else {
        return false;
    };
    let viewport = list.list.viewport_bounds();
    if painted(cx, target.index)
        && list
            .list
            .bounds_for_item(target.item)
            .is_some_and(|bounds| {
                bounds.bottom() > viewport.top() && bounds.top() < viewport.bottom()
            })
    {
        // The adjacent row already has stops. Let GPUI choose the nearest
        // one, including the last action when walking backwards.
        return false;
    }
    // A row past the painted range has no measured height yet, so reveal has
    // nothing to scroll to; anchoring the list on the item always moves.
    list.list.scroll_to(gpui::ListOffset {
        item_ix: target.item,
        offset_in_item: gpui::Pixels::ZERO,
    });
    if cx.has_global::<Registry>() {
        cx.global_mut::<Registry>().wanted = Some(Wanted {
            index: target.index,
            key: None,
            since: Instant::now(),
        });
    }
    // Focus lands on the next frame, once the row has painted its handles.
    window.refresh();
    true
}

/// Applies a jump the Tab walk asked for, once its row has painted. Called at
/// the end of each shell render.
pub fn apply_wanted(window: &mut Window, cx: &mut App) {
    let Some(wanted) = cx
        .try_global::<Registry>()
        .and_then(|registry| registry.wanted.clone())
    else {
        return;
    };
    let Wanted { index, key, since } = wanted;
    let handle = cx.try_global::<Registry>().and_then(|registry| {
        registry
            .handles
            .iter()
            .filter(|(_, stop)| stop.handle.tab_index == index)
            // Two surfaces can share a band (the discovery column's user cells
            // sit on the page rows' indices), so an aid may name the key it
            // wants; without one the first handle wins.
            .find(|(handle_key, _)| key.as_deref().is_none_or(|want| handle_key.contains(want)))
            .map(|(_, stop)| &stop.handle)
            .cloned()
    });
    match handle {
        Some(handle) => {
            cx.global_mut::<Registry>().wanted = None;
            window.focus(&handle, cx);
            window.refresh();
        }
        None if since.elapsed() >= WANTED_TIMEOUT => {
            cx.global_mut::<Registry>().wanted = None;
        }
        // The row paints after this render, so ask for the frame that applies it.
        None => window.refresh(),
    }
}

/// Asks for the stop `XRS_FOCUS_STOP=<n>` names until it holds focus, so a
/// screenshot run can show a row's or a pill's keyboard ring without pressing
/// Tab.
///
/// The list builds its row handles during the same render, so the request
/// rides `wanted`: the shell's end-of-render pass focuses the stop as soon as
/// it paints. Re-arming every frame keeps the ask alive until it lands (a
/// slow first paint can outlast the one-shot timeout).
pub fn apply_startup_stop(window: &Window, cx: &mut App) -> bool {
    let Some(index) = crate::dev_aid::value("XRS_FOCUS_STOP")
        .and_then(|value| value.trim().parse::<isize>().ok())
    else {
        return false;
    };
    if window
        .focused(cx)
        .is_some_and(|handle| handle.tab_index == index)
    {
        return true;
    }
    if cx.has_global::<Registry>() {
        cx.global_mut::<Registry>().wanted = Some(Wanted {
            index,
            key: crate::dev_aid::value("XRS_FOCUS_STOP_KEY").filter(|k| !k.is_empty()),
            since: Instant::now(),
        });
    }
    // The aid stands in for a keyboard walk, so the ring must paint.
    crate::ui::focus_visible::note_keyboard();
    false
}
/// Installs the registry; call once from the shell, before its first render.
pub fn install(cx: &mut App) {
    if !cx.has_global::<Registry>() {
        cx.set_global(Registry::default());
    }
}

/// The tab index of a row's slot-th stop: rows sort by their ordinal and each
/// row's stops follow their own order, so Tab walks the timeline top to bottom.
pub fn row_index(row: usize, slot: isize) -> isize {
    ROW_BASE + row.min(MAX_ROWS).cast_signed() * ROW_STRIDE + slot
}

/// The first stop of a row. Sidebar cards use their own band, separate
/// from the virtualised page rows tracked by `row_index`.
#[derive(Clone, Copy)]
pub struct RowStops(isize);

impl RowStops {
    pub const fn at(first: isize) -> Self {
        Self(first)
    }

    pub const fn index(self, slot: isize) -> isize {
        self.0 + slot
    }
}

impl From<usize> for RowStops {
    fn from(row: usize) -> Self {
        Self::at(row_index(row, 0))
    }
}

/// The stable handle for a named element, creating and indexing it on first
/// use. Keys are page-scoped names such as post-42-like.
pub fn handle(cx: &mut App, key: &str, index: isize) -> FocusHandle {
    if !cx.has_global::<Registry>() {
        return cx.focus_handle().tab_stop(true).tab_index(index);
    }
    // The row's ordinal can change as the list scrolls or grows, so the index
    // follows the key instead of being fixed at creation.
    if let Some(handle) = cx.global_mut::<Registry>().recall(key, index) {
        return handle;
    }
    let handle = cx.focus_handle().tab_stop(true).tab_index(index);
    cx.global_mut::<Registry>().remember(key, handle.clone());
    handle
}

#[cfg(test)]
mod tests {
    use super::{
        ListLink, RECENT_LOOKUPS, ROW_BASE, ROW_STRIDE, row_advance, row_index, stale_stops,
    };

    #[test]
    fn the_least_recently_used_stop_leaves_first() {
        // Six stops, capacity three, nothing touched this frame: the three
        // oldest go, oldest first, and the key being inserted stays.
        let stops: Vec<(String, u64)> = [("a", 1), ("b", 2), ("c", 3), ("d", 4), ("e", 5)]
            .iter()
            .map(|(key, seen)| ((*key).to_owned(), *seen))
            .chain(std::iter::once((String::from("new"), 6)))
            .collect();
        let now = 6 + RECENT_LOOKUPS + 1;
        assert_eq!(
            stale_stops(&stops, 3, "new", now),
            vec![String::from("a"), String::from("b"), String::from("c")]
        );
        // A stop drawn in the last RECENT_LOOKUPS is never dropped: the table
        // stays over capacity rather than blanking a row's ring mid-frame.
        let fresh: Vec<(String, u64)> = (0..6).map(|ix| (format!("k{ix}"), 100 + ix)).collect();
        assert_eq!(stale_stops(&fresh, 3, "k5", 105).len(), 0);
    }
    use gpui::{ListAlignment, ListState, px};

    /// A list of `count` items with no scroll history.
    fn list(count: usize, offset: usize) -> ListLink {
        ListLink {
            list: ListState::new(count, ListAlignment::Top, px(24.0)),
            item_offset: offset,
        }
    }

    #[test]
    fn a_row_and_its_more_button_have_ordered_stops() {
        // Each row owns two stops: the row itself, then its ⋯ button; the next
        // row's stop follows both, so Tab walks row → ⋯ → next row.
        for row in 0..5 {
            assert!(row_index(row, 0) < row_index(row, 1));
            assert!(row_index(row, 1) < row_index(row + 1, 0));
        }
    }

    #[test]
    fn tab_past_the_last_stop_moves_to_the_next_row() {
        // Last stop of row 0 goes to the first stop of row 1.
        let link = list(10, 0);
        let target = row_advance(row_index(0, 5), true, &link).expect("next row");
        assert_eq!(target.index, row_index(1, 0));
        assert_eq!(target.item, 1);
        // Home keeps its composer at item 0, so rows start one item later.
        let home = list(10, 1);
        let target = row_advance(row_index(2, 5), true, &home).expect("next row");
        assert_eq!(target.item, 4);
        // Shift-Tab walks back to the previous row's first stop.
        let target = row_advance(row_index(3, 2), false, &link).expect("previous row");
        assert_eq!(target.index, row_index(2, 0));
        assert_eq!(target.item, 2);
    }

    #[test]
    fn the_walk_stops_at_the_ends_of_the_list() {
        // The last row's stop has nothing to reveal.
        let link = list(3, 0);
        assert_eq!(row_advance(row_index(2, 5), true, &link), None);
        // Row 0 has no row above it.
        assert_eq!(row_advance(row_index(0, 0), false, &link), None);
        // Page chrome is not part of a row.
        assert_eq!(row_advance(ROW_BASE - 10, true, &link), None);
    }

    #[test]
    fn rows_walk_top_to_bottom_with_their_slots_in_between() {
        assert_eq!(row_index(0, 0), ROW_BASE);
        assert_eq!(row_index(1, 0), ROW_BASE + ROW_STRIDE);
        assert!(row_index(3, 6) < row_index(4, 0));
        // Absurd ordinals clamp instead of overflowing the band.
        assert_eq!(row_index(usize::MAX, 0), row_index(9_000, 0));
    }
}
