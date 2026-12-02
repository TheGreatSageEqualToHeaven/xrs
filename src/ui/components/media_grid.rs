//! The square media grid the profile and search media tabs share.
//!
//! A cell is one media item of a post, and it keeps the whole post so a click
//! opens the same viewer the timeline does. Rows hold three square cells in a
//! 4px-padded, 4px-gapped grid, which is how x-web lays both grids out (live
//! 2026 capture: 194px cells, 4px gaps and a 4px inset inside the column).
//!
//! A video or GIF cell shows its duration in a dark chip at the bottom-left,
//! and a cell whose post carries more than one media item shows x-web's small
//! two-card badge at the bottom-right.

use gpui::{AnyElement, ObjectFit, Window, div, img, prelude::*};
use std::rc::Rc;

use super::post::{PostAction, PostActionHandler};
use crate::data::{Media, MediaKind};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::Pal;
use crate::ui::tokens::{self, WithTextStyle, icon as icon_size, radius, size, space, type_scale};

/// How many tracks a grid row has, in the u16 the grid layout wants.
const MEDIA_TRACKS: u16 = 3;

/// How many cells a grid row holds.
pub const MEDIA_COLUMNS: usize = MEDIA_TRACKS as usize;

/// One cell: the post's media list, and which of its items this cell draws.
#[derive(Clone)]
pub struct GridCell {
    media: Vec<Media>,
    index: usize,
    /// The post is flagged possibly-sensitive; the grid hides it while the
    /// "Hide sensitive content" search setting is on.
    sensitive: bool,
}

impl GridCell {
    /// A cell for `index` of `media`.
    pub fn new(media: Vec<Media>, index: usize, sensitive: bool) -> Self {
        Self {
            media,
            index,
            sensitive,
        }
    }

    /// Whether the post behind the cell is flagged as sensitive.
    pub fn sensitive(&self) -> bool {
        self.sensitive
    }

    /// The media item this cell draws.
    pub fn item(&self) -> Option<&Media> {
        self.media.get(self.index)
    }

    /// The image the cell shows: the poster frame, or the media URL.
    pub fn url(&self) -> &str {
        self.item().map_or("", |media| {
            media.preview_url.as_deref().unwrap_or(&media.url)
        })
    }

    /// Whether the cell draws a video or an animated GIF.
    pub fn is_video(&self) -> bool {
        self.item()
            .is_some_and(|media| media.kind != MediaKind::Photo)
    }

    /// Whether the post behind the cell carries more than one media item.
    pub fn has_more(&self) -> bool {
        self.media.len() > 1
    }
}

/// Every media item of `posts`, in feed order: one cell per item.
///
/// The profile, search and community Media tabs all flatten their posts this
/// way before slicing the result into rows.
pub fn cells_from_posts(posts: &[crate::data::Post]) -> Vec<GridCell> {
    let mut cells = Vec::new();
    for post in posts {
        for index in 0..post.media.len() {
            cells.push(GridCell::new(post.media.clone(), index, post.sensitive));
        }
    }
    cells
}

/// How many rows a grid of `cells` needs, with the footer row the pages draw
/// while the tab is empty or still loading.
pub fn row_count(cells: usize, pending: bool) -> usize {
    cells.div_ceil(MEDIA_COLUMNS) + usize::from(cells == 0 || pending)
}

/// One grid row: up to three square cells on the 4px media grid.
#[expect(
    clippy::too_many_arguments,
    reason = "a grid row carries the cells, their ids, the click handler, the palette, the sensitivity gate, the stops and the window"
)]
pub fn grid_row(
    prefix: &'static str,
    cells: &[GridCell],
    start: usize,
    handler: &PostActionHandler,
    pal: Pal,
    hide_sensitive: bool,
    // One focus handle per cell, for the pages that walk the grid by Tab;
    // an empty slice leaves the cells pointer-only.
    stops: &[gpui::FocusHandle],
    window: &Window,
) -> AnyElement {
    // x-web lays the grid out as three equal tracks with a 4px gap and a 4px
    // inset; a short row keeps its empty third column.
    let mut row = div()
        .w_full()
        .grid()
        .grid_cols(MEDIA_TRACKS)
        .gap(space::XS())
        .px(space::XS())
        .pt(space::XS());
    for (offset, cell) in cells.iter().take(MEDIA_COLUMNS).enumerate() {
        row = row.child(grid_cell(
            prefix,
            cell,
            start.saturating_add(offset),
            handler,
            pal,
            hide_sensitive,
            stops.get(offset),
            window,
        ));
    }
    row.into_any_element()
}

/// One square media cell; its click opens the viewer on that media item.
#[expect(
    clippy::too_many_arguments,
    reason = "a grid row carries the cells, their ids, the click handler, the palette, the sensitivity gate, the stops and the window"
)]
pub fn grid_cell(
    prefix: &'static str,
    cell: &GridCell,
    id: usize,
    handler: &PostActionHandler,
    pal: Pal,
    hide_sensitive: bool,
    stop: Option<&gpui::FocusHandle>,
    window: &Window,
) -> AnyElement {
    let handler = Rc::clone(handler);
    let media = cell.media.clone();
    let index = cell.index;
    let url = String::from(cell.url());
    let is_video = cell.is_video();
    // Grid cells are a third of the column, so a few hundred pixels is enough.
    crate::ui::image_cache::want(&url, crate::ui::image_cache::THUMB_EDGE);
    let duration = cell.item().and_then(|media| media.duration_ms);
    let chip = cell_chip(cell.item().map(|media| media.kind), duration);
    let more = cell.has_more();
    let mut element = div()
        .id((prefix, id))
        .w_full()
        .min_w_0()
        .aspect_ratio(tokens::ratio::SQUARE)
        .relative()
        .overflow_hidden()
        .bg(pal.bg_tertiary)
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            handler(PostAction::OpenMedia(media.clone(), index), window, cx);
        });
    let draw_ring =
        stop.is_some_and(|stop| stop.is_focused(window) && crate::ui::focus_visible::ring_paints());
    if let Some(stop) = stop {
        element = element.track_focus(stop);
    }
    if cell.sensitive() && hide_sensitive {
        // "Hide sensitive content" is on: the cell keeps its square but shows
        // a placeholder with a Show affordance. Clicking still opens the
        // viewer, which is the reveal.
        let cover = element.child(sensitive_cover(pal));
        return if draw_ring {
            cover.child(ring_frame(pal))
        } else {
            cover
        }
        .into_any_element();
    }
    if crate::data::models::image_url_allowed(&url).is_some() {
        element = element.child(img(url).size_full().object_fit(ObjectFit::Cover));
    }
    if is_video {
        element = element.child(match chip {
            CellChip::Duration(ms) => duration_chip(ms),
            CellChip::Gif => gif_chip(),
            CellChip::Play | CellChip::None => play_chip(),
        });
    }
    if more {
        element = element.child(media_stack_badge());
    }
    if draw_ring {
        element = element.child(ring_frame(pal));
    }
    element.into_any_element()
}

/// The cell's focus ring: a frame drawn over the picture, since a shadow
/// would sit under the image child and an outline outside the cell is clipped
/// by the grid inside its list.
fn ring_frame(pal: Pal) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .border_2()
        .border_color(tokens::ring_color(pal.fg))
        .into_any_element()
}

/// The dark chip at the bottom-left of a video or GIF cell: "`0:29`".
fn duration_chip(duration_ms: u64) -> AnyElement {
    div()
        .absolute()
        .left(space::SM())
        .bottom(space::SM())
        .px(space::SM())
        .py(space::XXS())
        .rounded(radius::SM())
        .bg(tokens::color::CHIP_BG)
        .child(
            div()
                .with_text(type_scale::CAPTION())
                .text_color(tokens::color::ON_ACCENT)
                .child(duration_label(duration_ms)),
        )
        .into_any_element()
}

/// The corner chip a cell draws: an animated GIF is labelled "GIF" where a
/// video shows its duration (x-web prints the same chip in both cases), and a
/// video with no duration falls back to a play glyph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CellChip {
    Duration(u64),
    Gif,
    Play,
    None,
}

pub(super) fn cell_chip(kind: Option<MediaKind>, duration: Option<u64>) -> CellChip {
    match kind {
        None | Some(MediaKind::Photo) => CellChip::None,
        Some(MediaKind::Gif) => CellChip::Gif,
        Some(MediaKind::Video) => duration.map_or(CellChip::Play, CellChip::Duration),
    }
}

/// The "GIF" chip: x-web's bottom-left label on an animated GIF (DOM at 1280:
/// the text is 21x15, 16px in from the cell's left and 11px up from its foot,
/// exactly where a duration sits).
fn gif_chip() -> AnyElement {
    div()
        .absolute()
        .left(space::SM())
        .bottom(space::SM())
        .px(space::SM())
        .py(space::XXS())
        .rounded(radius::SM())
        .bg(tokens::color::CHIP_BG)
        .child(
            div()
                .with_text(type_scale::CAPTION())
                .text_color(tokens::color::ON_ACCENT)
                .child("GIF"),
        )
        .into_any_element()
}

/// A video whose payload carries no duration still gets a play chip in the
/// same corner, so the cell reads as playable without a centre overlay.
fn play_chip() -> AnyElement {
    div()
        .absolute()
        .left(space::SM())
        .bottom(space::SM())
        .size(size::ACTION_TARGET() - space::XS())
        .rounded(radius::SM())
        .bg(tokens::color::CHIP_BG)
        .flex()
        .items_center()
        .justify_center()
        .child(icon_el(
            Icon::Play,
            tokens::color::ON_ACCENT,
            icon_size::SM(),
        ))
        .into_any_element()
}

/// x-web's bottom-right badge for a cell from a multi-media post: the white
/// two-card glyph at 20px, 8px in from the cell's corner, with no chip behind
/// it (live 2026 capture).
fn media_stack_badge() -> AnyElement {
    div()
        .absolute()
        .right(space::SM())
        .bottom(space::SM())
        .child(icon_el(
            Icon::MediaStack,
            tokens::color::ON_ACCENT,
            icon_size::SM(),
        ))
        .into_any_element()
}

/// The placeholder a sensitive cell shows while hiding is on: a lock, the
/// caption and an accent Show line; the cell's own click reveals the media.
fn sensitive_cover(p: Pal) -> AnyElement {
    super::sensitive::content_warning(p, true)
}

/// A duration as x-web prints it: `0:29`, or `1:02:03` past an hour.
fn duration_label(duration_ms: u64) -> String {
    let seconds = duration_ms / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, (seconds % 3600) / 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::{CellChip, cell_chip, duration_label};
    use crate::data::MediaKind;

    #[test]
    fn gifs_get_the_gif_label_and_videos_their_duration() {
        assert_eq!(cell_chip(Some(MediaKind::Gif), None), CellChip::Gif);
        // A GIF payload that carries a duration still reads "GIF".
        assert_eq!(cell_chip(Some(MediaKind::Gif), Some(4_000)), CellChip::Gif);
        assert_eq!(
            cell_chip(Some(MediaKind::Video), Some(18_000)),
            CellChip::Duration(18_000)
        );
        assert_eq!(cell_chip(Some(MediaKind::Video), None), CellChip::Play);
        assert_eq!(
            cell_chip(Some(MediaKind::Photo), Some(1_000)),
            CellChip::None
        );
        assert_eq!(cell_chip(None, None), CellChip::None);
    }

    #[test]
    fn durations_print_like_x_web() {
        assert_eq!(duration_label(0), "0:00");
        assert_eq!(duration_label(18_000), "0:18");
        assert_eq!(duration_label(65_000), "1:05");
        assert_eq!(duration_label(3_723_000), "1:02:03");
    }
}
