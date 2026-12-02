//! A request that one of the search fields take focus.
//!
//! The shell's slash shortcut decides which field owns the key for the current
//! route (the discovery pill, Explore's own pill, or the search page's pill)
//! and publishes a target here; the page that owns the target focuses its
//! field on the next render.

use gpui::{App, Global};

/// Which search field should take focus.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SearchFocusTarget {
    /// The discovery column's search pill.
    #[default]
    Sidebar,
    /// The Explore page's own search pill.
    Explore,
    /// The search results page's header pill.
    Page,
}

/// The latest request: a generation the pages compare against, and the field.
#[derive(Debug, Clone, Copy, Default)]
pub struct SearchFocusRequest {
    pub generation: u64,
    pub target: SearchFocusTarget,
}

impl Global for SearchFocusRequest {}

/// Asks the target to take focus; every press bumps the generation, so a
/// repeat of the same target still moves focus back after it was lost.
pub fn request(cx: &mut App, target: SearchFocusTarget) {
    let generation = cx
        .try_global::<SearchFocusRequest>()
        .map_or(0, |request| request.generation)
        .wrapping_add(1);
    cx.set_global(SearchFocusRequest { generation, target });
}

/// The latest request, for the observing pages.
pub fn latest(cx: &App) -> (u64, SearchFocusTarget) {
    cx.try_global::<SearchFocusRequest>()
        .map_or((0, SearchFocusTarget::Sidebar), |request| {
            (request.generation, request.target)
        })
}
