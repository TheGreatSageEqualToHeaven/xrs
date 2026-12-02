//! X media grids: 1/2/3/4 rules from the web client, with video, GIF, ALT
//! and duration badges.
//!
//! Geometry per web-ui.md S3.5: a 2px gap, 16px outer radius, 1px media-edge
//! border; one image keeps its own aspect (clamped), two sit side by side,
//! three are one big plus two stacked, four are a 2x2 grid. Only the grid's
//! outer corners are rounded; edges along the gaps stay square.

use super::ClickHandler;
use super::PostCtx;
use super::post::PostAction;
use crate::data::models::FocusRect;
use crate::data::{Media, MediaKind};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::Pal;
use crate::ui::tokens::{self, WithTextStyle};
use gpui::{AnyElement, Corners, ObjectFit, Pixels, Rgba, div, img, prelude::*};
use std::cell::RefCell;
use std::collections::HashMap;

/// Render the X media grid for a post's media (at most the first four items,
/// like the web client) inside a rounded, bordered container.
///
/// Clicking a cell fires `PostAction::OpenMedia` and stops the click there,
/// so the enclosing row or quote card never also opens.
pub fn media_grid(post_id: &str, media: &[Media], max_height: Pixels, ctx: &PostCtx) -> AnyElement {
    media_grid_in(post_id, media, max_height, Frame::Rounded, ctx)
}

/// Render the media of a quoted post: the same grid, but square-cornered and
/// borderless so it sits flush inside the quote card that clips it.
pub fn quote_media(
    post_id: &str,
    media: &[Media],
    max_height: Pixels,
    ctx: &PostCtx,
) -> AnyElement {
    // A single quoted attachment stays flush to the card's clipped bottom;
    // two photos use x-web's inset tile template (1280 focal-quote probe).
    if media.len() == 2 {
        return quote_pair(post_id, media, ctx);
    }
    media_grid_in(post_id, media, max_height, Frame::Flush, ctx)
}

/// How a post's media is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaLayout {
    /// The collage x-web draws in timeline rows and for a single item.
    Grid,
    /// The horizontal carousel x-web draws on a post page with more than
    /// one item.
    Carousel,
}

/// x-web lays a post page's multi-item media out as a horizontal carousel
/// and a timeline row's as the grid; one item keeps the single frame
/// everywhere.
pub(crate) fn media_layout(media: &[Media], focal: bool) -> MediaLayout {
    if focal && media.len() > 1 {
        MediaLayout::Carousel
    } else {
        MediaLayout::Grid
    }
}

/// How many carousel posts keep their scroll offset before the table
/// starts over. One handle is small, but a session that opens thousands of
/// carousels should not remember every one of them.
const CAROUSEL_CAPACITY: usize = 64;

thread_local! {
    /// One scroll handle per carousel post, so the arrow buttons can move
    /// the row and its offset survives the per-frame element rebuild.
    static CAROUSEL_SCROLL: RefCell<HashMap<String, gpui::ScrollHandle>> =
        RefCell::new(HashMap::new());
}

fn carousel_handle(post_id: &str) -> gpui::ScrollHandle {
    CAROUSEL_SCROLL.with(|handles| {
        let mut handles = handles.borrow_mut();
        if handles.len() >= CAROUSEL_CAPACITY && !handles.contains_key(post_id) {
            handles.clear();
        }
        handles.entry(post_id.to_owned()).or_default().clone()
    })
}

/// One arrow press: x-web steps a whole slide and stops at either end.
/// Offsets are negative as the row scrolls right; `max` is the positive
/// distance of the full overflow.
pub(crate) fn carousel_step(offset: f32, step: f32, max: f32, forward: bool) -> f32 {
    let target = if forward {
        offset - step
    } else {
        offset + step
    };
    target.clamp(-max.max(0.0), 0.0)
}

/// The post page's media carousel: x-web's slides are 79.65% of the content
/// width at a 1.177 aspect, a 4px gap, and scroll horizontally (1280 probe:
/// 450.8x382.9 slides in a 566px column).
pub(crate) fn media_carousel(post_id: &str, media: &[Media], ctx: &PostCtx) -> AnyElement {
    let media_ctx = MediaCtx::new(post_id, media, ctx);
    let pal = ctx.pal;
    let count = media_ctx.media.len();
    let handle = carousel_handle(post_id);
    // x-web reveals 36px arrow circles on hover (75% of the foreground, 2px
    // inside the carousel, the disabled one at half opacity) and has no 1/N
    // counter. Each arrow steps one slide through the row's scroll handle.
    div()
        .id("media-carousel-frame")
        .relative()
        .w_full()
        .child(
            div()
                .id("media-carousel")
                .w_full()
                .flex()
                .gap(tokens::space::XS())
                .overflow_x_scroll()
                .track_scroll(&handle)
                .children(media_ctx.media.iter().enumerate().map(|(ix, item)| {
                    div()
                        .w(gpui::relative(tokens::ratio::CAROUSEL_SLIDE_WIDTH))
                        .flex_shrink_0()
                        .aspect_ratio(tokens::ratio::CAROUSEL_SLIDE)
                        .rounded(tokens::radius::MEDIA())
                        .border_1()
                        .border_color(ctx.pal.border)
                        .overflow_hidden()
                        // The cell fills the slide: without a flex parent its
                        // height collapses to the image's intrinsic size.
                        // GPUI clips children to a rectangle, so round the
                        // image as well as its frame to avoid square corners.
                        .flex()
                        .child(cell(&media_ctx, item, ix, 0.0, None, all_outer()))
                        .into_any_element()
                }))
                .into_any_element(),
        )
        .when(count > 1, |el| {
            el.child(carousel_arrow(false, pal, handle.clone()))
                .child(carousel_arrow(true, pal, handle.clone()))
        })
        .into_any_element()
}

/// One carousel arrow: x-web's 36px circle at 75% of the foreground, 2px in
/// from the stage edge, vertically centred. It dims to x-web's half opacity
/// when the row cannot move further and otherwise steps one slide.
fn carousel_arrow(is_next: bool, pal: Pal, handle: gpui::ScrollHandle) -> AnyElement {
    let offset = f32::from(handle.offset().x);
    let max = f32::from(handle.max_offset().x);
    let disabled = if is_next {
        offset <= -max + 0.5
    } else {
        offset >= -0.5
    };
    let target = handle.clone();
    let (surface, ink) = overlay_surface(pal, tokens::with_alpha(pal.fg, 0.75));
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .when(is_next, |el| el.right(tokens::space::XXS()))
        .when(!is_next, |el| el.left(tokens::space::XXS()))
        .flex()
        .items_center()
        .child(
            surface
                .id(if is_next {
                    "media-carousel-next"
                } else {
                    "media-carousel-prev"
                })
                .size(tokens::size::BUTTON())
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .when(disabled, |el| el.opacity(0.5))
                .when(!disabled, Styled::cursor_pointer)
                .on_click(move |_, window, _| {
                    if disabled {
                        return;
                    }
                    let step = target
                        .bounds_for_item(0)
                        .map(|bounds| f32::from(bounds.size.width) + f32::from(tokens::space::XS()))
                        .unwrap_or_default();
                    if step <= 0.0 {
                        return;
                    }
                    let offset = f32::from(target.offset().x);
                    let max = f32::from(target.max_offset().x);
                    let next = carousel_step(offset, step, max, is_next);
                    target.set_offset(gpui::point(gpui::px(next), target.offset().y));
                    window.refresh();
                })
                .child(icon_el(
                    if is_next {
                        Icon::ChevronRight
                    } else {
                        Icon::ChevronLeft
                    },
                    ink,
                    tokens::icon::CONTROL(),
                )),
        )
        .into_any_element()
}

/// x-web's two-photo quoted grid: inset 12px inside the card with a 2px
/// vertical pad, two tiles that keep the photo's own aspect, an 8px radius
/// and a 1px divider border per tile, and a 4px gap.
fn quote_pair(post_id: &str, media: &[Media], ctx: &PostCtx) -> AnyElement {
    let media_ctx = MediaCtx::new(post_id, media, ctx);
    let pal = ctx.pal;
    div()
        .px(tokens::space::MD())
        .py(tokens::space::XXS())
        .flex()
        .gap(tokens::space::XS())
        .children(
            media_ctx
                .media
                .iter()
                .take(2)
                .enumerate()
                .map(|(ix, item)| {
                    let aspect = media_aspect(item).unwrap_or(tokens::ratio::WIDE);
                    let mut tile = div()
                        .rounded(tokens::radius::MD())
                        .border_1()
                        .border_color(pal.divider)
                        .overflow_hidden();
                    tile = if aspect < 1.0 {
                        // x-web holds a portrait tile to 4/3 of its half-column and
                        // lets its own aspect set the width, so the row keeps the
                        // spare space on the right instead of stretching the photo.
                        let height = tokens::size::QUOTE_TILE_HEIGHT();
                        // The width comes from the 4/3 cap; the aspect then
                        // drives the height, and the 48% phone guard clamps
                        // both (two 48% tiles plus the gap still fit).
                        tile.w(height * aspect)
                            .aspect_ratio(aspect)
                            .max_w(gpui::relative(0.48))
                            .flex()
                            .child(cell(&media_ctx, item, ix, 0.0, None, Corners::default()))
                    } else {
                        // A landscape tile fills its half; the height follows the
                        // aspect and never reaches the cap.
                        tile.flex_1().min_w_0().child(cell(
                            &media_ctx,
                            item,
                            ix,
                            aspect,
                            None,
                            Corners::default(),
                        ))
                    };
                    tile.into_any_element()
                }),
        )
        .into_any_element()
}

/// How a grid meets the surface around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Frame {
    /// A standalone attachment: 16px radius and a hairline border.
    Rounded,
    /// Media inside a quote card: no radius, no border, clipped by the card.
    Flush,
}

impl Frame {
    /// The clip container around the grid's cells.
    fn container(self, pal: Pal) -> gpui::Div {
        let container = div().w_full().overflow_hidden();
        match self {
            Self::Rounded => container
                .rounded(tokens::radius::MEDIA())
                .border_1()
                .border_color(pal.border),
            Self::Flush => container,
        }
    }

    /// The corners a cell actually rounds under this frame.
    fn corners(self, corners: Corners<bool>) -> Corners<bool> {
        match self {
            Self::Rounded => corners,
            Self::Flush => Corners::default(),
        }
    }
}

/// The grid builder shared by standalone and quoted media.
fn media_grid_in(
    post_id: &str,
    media: &[Media],
    max_height: Pixels,
    frame: Frame,
    ctx: &PostCtx,
) -> AnyElement {
    let media_ctx = MediaCtx::new(post_id, media, ctx);
    let shape = GridShape::for_count(media_ctx.media.len());
    let items: Vec<&Media> = media_ctx.media.iter().take(4).collect();
    let grid = match (shape, items.as_slice()) {
        (GridShape::Single, [single]) => single_grid(&media_ctx, single, max_height, frame),
        (GridShape::Pair, [first, second]) => pair_grid(&media_ctx, first, second, frame),
        (GridShape::Triple, [first, second, third]) => {
            triple_grid(&media_ctx, first, second, third, frame)
        }
        (GridShape::Quad, [first, second, third, fourth]) => {
            quad_grid(&media_ctx, first, second, third, fourth, frame)
        }
        // No items, so there is nothing to clip.
        _ => return div().into_any_element(),
    };
    frame
        .container(media_ctx.ctx.pal)
        .child(grid)
        .into_any_element()
}

/// The cell layout a media grid draws for a given number of items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GridShape {
    /// No media.
    Empty,
    /// One cell keeping its own aspect.
    Single,
    /// Two side-by-side halves.
    Pair,
    /// One large cell plus a stacked pair.
    Triple,
    /// The 2x2 square.
    Quad,
}

impl GridShape {
    /// X draws at most four cells, so extra media collapses into the 2x2 grid.
    fn for_count(count: usize) -> Self {
        match count {
            0 => Self::Empty,
            1 => Self::Single,
            2 => Self::Pair,
            3 => Self::Triple,
            _ => Self::Quad,
        }
    }
}

/// The one-image grid: a single cell keeping its own aspect, height-clamped.
fn single_grid(
    media_ctx: &MediaCtx<'_>,
    media: &Media,
    max_height: Pixels,
    frame: Frame,
) -> AnyElement {
    cell(
        media_ctx,
        media,
        0,
        media_aspect(media).unwrap_or(tokens::ratio::WIDE),
        Some(max_height),
        frame.corners(all_outer()),
    )
}

/// The two-image grid: side-by-side halves, rounded on their outer edges.
fn pair_grid(media_ctx: &MediaCtx<'_>, first: &Media, second: &Media, frame: Frame) -> AnyElement {
    div()
        .flex()
        .gap(tokens::size::MEDIA_GAP())
        .child(div().w_1_2().child(cell(
            media_ctx,
            first,
            0,
            tokens::ratio::TWO_GRID,
            None,
            frame.corners(left_edge()),
        )))
        .child(div().w_1_2().child(cell(
            media_ctx,
            second,
            1,
            tokens::ratio::TWO_GRID,
            None,
            frame.corners(right_edge()),
        )))
        .into_any_element()
}

/// The three-image grid: a big cell plus a stacked pair on the right.
fn triple_grid(
    media_ctx: &MediaCtx<'_>,
    first: &Media,
    second: &Media,
    third: &Media,
    frame: Frame,
) -> AnyElement {
    triple_tracks(tokens::size::MEDIA_GAP())
        .child(triple_track(true).child(cell(
            media_ctx,
            first,
            0,
            tokens::ratio::THREE_GRID,
            None,
            frame.corners(left_edge()),
        )))
        .child(
            triple_track(false)
                .flex()
                .flex_col()
                .gap(tokens::size::MEDIA_GAP())
                .min_h_0()
                .child(cell(
                    media_ctx,
                    second,
                    1,
                    0.0,
                    None,
                    frame.corners(Corners {
                        top_right: true,
                        ..Corners::default()
                    }),
                ))
                .child(cell(
                    media_ctx,
                    third,
                    2,
                    0.0,
                    None,
                    frame.corners(Corners {
                        bottom_right: true,
                        ..Corners::default()
                    }),
                )),
        )
        .into_any_element()
}

fn triple_tracks(gap: Pixels) -> gpui::Div {
    div().w_full().flex().gap(gap)
}

fn triple_track(large: bool) -> gpui::Div {
    // Divide the *remaining* width 2:1 after the scaled gap is reserved.
    // Percentage widths sum to 100% before adding the gap and leave GPUI to
    // resolve shrink and the images' intrinsic widths against each other.
    div()
        .flex_1()
        .flex_grow(if large { 2.0 } else { 1.0 })
        .min_w_0()
}

/// The four-image grid: a 2x2 square, one rounded outer corner each.
fn quad_grid(
    media_ctx: &MediaCtx<'_>,
    first: &Media,
    second: &Media,
    third: &Media,
    fourth: &Media,
    frame: Frame,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(tokens::size::MEDIA_GAP())
        .child(
            grid_row()
                .child(div().w_1_2().child(cell(
                    media_ctx,
                    first,
                    0,
                    tokens::ratio::SQUARE,
                    None,
                    frame.corners(Corners {
                        top_left: true,
                        ..Corners::default()
                    }),
                )))
                .child(div().w_1_2().child(cell(
                    media_ctx,
                    second,
                    1,
                    tokens::ratio::SQUARE,
                    None,
                    frame.corners(Corners {
                        top_right: true,
                        ..Corners::default()
                    }),
                ))),
        )
        .child(
            grid_row()
                .child(div().w_1_2().child(cell(
                    media_ctx,
                    third,
                    2,
                    tokens::ratio::SQUARE,
                    None,
                    frame.corners(Corners {
                        bottom_left: true,
                        ..Corners::default()
                    }),
                )))
                .child(div().w_1_2().child(cell(
                    media_ctx,
                    fourth,
                    3,
                    tokens::ratio::SQUARE,
                    None,
                    frame.corners(Corners {
                        bottom_right: true,
                        ..Corners::default()
                    }),
                ))),
        )
        .into_any_element()
}

/// Corners rounded on every side: the lone cell of a one-image grid.
fn all_outer() -> Corners<bool> {
    Corners {
        top_left: true,
        top_right: true,
        bottom_right: true,
        bottom_left: true,
    }
}

/// Corners rounded down the left edge: the left column of the two- and
/// three-image grids.
fn left_edge() -> Corners<bool> {
    Corners {
        top_left: true,
        bottom_left: true,
        ..Corners::default()
    }
}

/// Corners rounded down the right edge: the right column of the two-image
/// grid.
fn right_edge() -> Corners<bool> {
    Corners {
        top_right: true,
        bottom_right: true,
        ..Corners::default()
    }
}

/// Everything a media cell needs from its post.
struct MediaCtx<'a> {
    post_id: &'a str,
    media: Vec<Media>,
    ctx: PostCtx,
}

impl<'a> MediaCtx<'a> {
    fn new(post_id: &'a str, media: &[Media], ctx: &PostCtx) -> Self {
        Self {
            post_id,
            media: media.to_vec(),
            ctx: ctx.clone(),
        }
    }
}

/// A 2px-gapped row of two cells (the 2x2 grid).
fn grid_row() -> gpui::Div {
    div().flex().gap(tokens::size::MEDIA_GAP())
}

/// The media item's own aspect ratio, when dimensions are known.
fn media_aspect(media: &Media) -> Option<f32> {
    (media.width > 0 && media.height > 0).then(|| media.width as f32 / media.height as f32)
}

/// One clickable media cell with its surface and badges.
///
/// An `aspect` of 0 means "fill the available space" (the stacked cells of
/// the three-image grid); `max_height` clamps the one-image case. `corners`
/// names the outer corners that carry the grid radius.
fn cell(
    media_ctx: &MediaCtx<'_>,
    media: &Media,
    ix: usize,
    aspect: f32,
    max_height: Option<Pixels>,
    corners: Corners<bool>,
) -> AnyElement {
    let is_video = media.kind != MediaKind::Photo;
    let playable_url = media.playable_url().map(str::to_owned);
    let active_player = playable_url.as_deref().and_then(crate::ui::video::active);
    let is_playing = active_player.is_some();
    if is_playing {
        // Tell the watchdog this row is still on screen.
        crate::ui::video::touch();
    }
    let media_for_playback = media.clone();
    let ctx = media_ctx.ctx.clone();
    let action = PostAction::OpenMedia(media_ctx.media.clone(), ix);
    let url = media.preview_url.as_deref().unwrap_or(&media.url);
    let mut cell = div()
        .id(("media", ix))
        .relative()
        .cursor_pointer()
        .overflow_hidden();
    if is_playing {
        // The embedded player draws its own controls; swallow the click so
        // its surface never turns into an accidental post-open.
        cell = cell.on_click(|_, _, app| app.stop_propagation());
    } else {
        cell = cell.on_click(move |_, window, app| {
            app.stop_propagation();
            crate::shell::media_viewer::remember_post(&ctx.post_id);
            ctx.dispatch(action.clone(), window, app);
        });
    }
    if aspect > 0.0 {
        // A definite width lets the aspect ratio drive the height (and the
        // max-height clamp shrink the width back); content-based sizing
        // collapses to the poster's intrinsic size instead.
        cell = cell.w_full().aspect_ratio(aspect);
    } else {
        cell = cell.flex_1().min_h_0();
    }
    if let Some(max_height) = max_height {
        cell = cell.max_h(max_height);
    }
    cell.when_some(active_player, ParentElement::child)
        .when(!is_playing, |el| {
            el.child(media_surface(url, media_ctx.ctx.pal, corners, media.focus))
        })
        .when(!is_playing && is_video, |el| {
            let badge_media = media_for_playback.clone();
            let badge_url = playable_url
                .clone()
                .or_else(|| (!media.url.is_empty()).then(|| media.url.clone()));
            el.when(!media_ctx.ctx.poster_only, |el| {
                el.child(play_badge(media_ctx.ctx.pal, move |window, app| {
                    app.stop_propagation();
                    match crate::ui::video::start(&badge_media, app) {
                        Ok(player) => {
                            let focus = player.read(app).focus_handle();
                            focus.focus(window, app);
                        }
                        Err(error) => {
                            log::warn!("video playback unavailable, opening media URL: {error:#}");
                            crate::ui::video::stop(app);
                            if let Some(url) = badge_url.as_deref() {
                                crate::shell::open_external_url(app, url);
                            }
                        }
                    }
                }))
            })
        })
        // x-web's poster chrome: the duration (or the GIF badge) bottom-left
        // and the ALT badge bottom-right; playing hands the corners to the
        // player's own control bar.
        .when(!is_playing, |el| {
            el.when_some(corner_badge(media, media_ctx.ctx.pal), ParentElement::child)
        })
        .when(!is_playing, |el| {
            el.when_some(
                crate::shell::media_description::badge(
                    media, media_ctx.post_id, ix, media_ctx.ctx.pal, None,
                ),
                ParentElement::child,
            )
        })
        .into_any_element()
}

/// The preview of one media attachment inside a direct-message bubble.
///
/// A chat bubble shows one compact thumbnail instead of the post media grid:
/// the poster keeps its own aspect ratio, cropped to the bubble's width, and a
/// video keeps its play badge and duration. Clicking hands the media to the
/// shared viewer through `on_open`, and the click stops there so the bubble
/// never treats it as a tap on the message.
pub fn message_thumbnail(
    id: impl Into<gpui::ElementId>,
    media: &Media,
    pal: Pal,
    on_open: ClickHandler,
) -> AnyElement {
    let is_video = media.kind != MediaKind::Photo;
    let url = media.preview_url.as_deref().unwrap_or(&media.url);
    let aspect = media_aspect(media).filter(|aspect| *aspect > 0.0);
    let mut cell = div()
        .id(id)
        .relative()
        .w_full()
        .max_w(tokens::size::DM_MEDIA_MAX())
        .max_h(tokens::size::DM_MEDIA_MAX())
        .rounded(tokens::radius::MEDIA())
        .overflow_hidden()
        .border_1()
        .border_color(pal.border)
        .cursor_pointer()
        .on_click(move |_, window, app| {
            app.stop_propagation();
            on_open(window, app);
        });
    if let Some(aspect) = aspect {
        cell = cell.aspect_ratio(aspect);
    }
    cell.child(media_surface(url, pal, all_outer(), media.focus))
        .when(is_video, |el| el.child(play_badge(pal, |_, _| {})))
        // A direct-message thumbnail keeps the same corner chrome as a post.
        .when_some(corner_badge(media, pal), ParentElement::child)
        .into_any_element()
}

/// The image (or placeholder) filling a cell, with the grid's outer corners
/// rounded.
///
/// GPUI's overflow mask is rectangular, so the rounded container alone
/// leaves an img child square; the radius is applied to the image itself,
/// where `paint_image` rounds the sprite corners.
fn media_surface(
    url: &str,
    pal: Pal,
    corners: Corners<bool>,
    focus: Option<FocusRect>,
) -> AnyElement {
    // The URL comes from a payload and the image loader fetches whatever it is
    // given, so only an X media host becomes a source; anything else is the
    // placeholder.
    if url.is_empty() || !crate::data::models::media_url_allowed(url) {
        return rounded_outer(div().size_full().bg(pal.bg_tertiary), corners).into_any_element();
    }
    // A grid cell is at most ~600px wide, however large the source is.
    crate::ui::image_cache::want(url, crate::ui::image_cache::MEDIA_EDGE);
    let Some(focus) = focus.filter(FocusRect::is_usable) else {
        return rounded_outer(
            img(String::from(url))
                .size_full()
                .object_fit(ObjectFit::Cover),
            corners,
        )
        .into_any_element();
    };
    // x-web crops around X's chosen focus rect: the image is scaled until that
    // region covers the cell and shifted so its centre sits in the middle.
    let tightest: f32 = focus.width.max(focus.height);
    let zoom = (1.0 / tightest).clamp(1.0, 4.0);
    let (centre_x, centre_y) = focus.centre();
    let left = 0.5 - centre_x * zoom;
    let top = 0.5 - centre_y * zoom;
    rounded_outer(
        div().size_full().relative().overflow_hidden().child(
            div()
                .absolute()
                .left(gpui::relative(left))
                .top(gpui::relative(top))
                .w(gpui::relative(zoom))
                .h(gpui::relative(zoom))
                .child(
                    img(String::from(url))
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                ),
        ),
        corners,
    )
    .into_any_element()
}

/// Apply the media radius to a surface's outer corners.
fn rounded_outer<T: Styled + IntoElement>(surface: T, corners: Corners<bool>) -> T {
    surface
        .when(corners.top_left, |el| {
            el.rounded_tl(tokens::radius::MEDIA())
        })
        .when(corners.top_right, |el| {
            el.rounded_tr(tokens::radius::MEDIA())
        })
        .when(corners.bottom_right, |el| {
            el.rounded_br(tokens::radius::MEDIA())
        })
        .when(corners.bottom_left, |el| {
            el.rounded_bl(tokens::radius::MEDIA())
        })
}

/// Centered play affordance for video cells (Android media viewer).
fn play_badge(
    pal: Pal,
    on_click: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let (surface, ink) = overlay_surface(pal, tokens::color::PLAY_BADGE_BG);
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .child(
            surface
                .id("media-play-badge")
                .size(tokens::size::PLAY_BADGE())
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .on_click(move |_, window, app| on_click(window, app))
                .child(icon_el(Icon::Play, ink, tokens::size::PLAY_GLYPH())),
        )
        .into_any_element()
}

/// The bottom-left corner badge: the duration for a video, the GIF marker for
/// an animated GIF (x-web's poster chrome, communities.png).
fn corner_badge(media: &Media, pal: Pal) -> Option<AnyElement> {
    let badge = match media.kind {
        MediaKind::Gif => chip("GIF", pal),
        MediaKind::Video => duration_chip(media.duration_ms?, pal),
        MediaKind::Photo => return None,
    };
    Some(
        div()
            .absolute()
            // x-web keeps the duration 12px off the poster's corner
            // (video-post.png: a 0:26 chip 12-14px inside the media edge).
            .bottom(tokens::space::MD())
            .left(tokens::space::MD())
            .child(badge)
            .into_any_element(),
    )
}

/// Keep a scheme border around opaque ink so controls remain visible on any photo.
fn overlay_colors(pal: Pal, normal_bg: Rgba, high_contrast: bool) -> (Rgba, Rgba, bool) {
    if high_contrast {
        (pal.bg, pal.fg, true)
    } else {
        (normal_bg, tokens::color::ON_ACCENT, false)
    }
}

pub(crate) fn overlay_surface(pal: Pal, normal_bg: Rgba) -> (gpui::Div, Rgba) {
    let (bg, ink, outline) = overlay_colors(pal, normal_bg, crate::ui::theme::high_contrast());
    (
        div()
            .bg(bg)
            .text_color(ink)
            .when(outline, |el| el.border_1().border_color(ink)),
        ink,
    )
}

/// Shared paint for GIF, duration, ALT and the title over a link cover.
pub(crate) fn media_chip_surface(pal: Pal) -> gpui::Div {
    overlay_surface(pal, tokens::color::CHIP_BG).0
}

fn chip(label: &str, pal: Pal) -> AnyElement {
    media_chip_surface(pal)
        .px(tokens::space::XS())
        .h(tokens::size::BADGE_MIN())
        .flex()
        .items_center()
        .rounded(tokens::radius::SM())
        .with_text(tokens::type_scale::MICRO())
        .font_weight(tokens::weight::BOLD)
        .child(label.to_owned())
        .into_any_element()
}

/// One video's length badge, shared by the read and compose surfaces.
pub(crate) fn duration_chip(duration_ms: u64, pal: Pal) -> AnyElement {
    chip(&super::format::duration(duration_ms), pal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_overlays_take_opaque_windows_colors_in_high_contrast() {
        use crate::ui::theme::{high_contrast_pal, scheme_colours};
        let normal = tokens::color::CHIP_BG;
        let white = u32::from_le_bytes([255, 255, 255, 0]);
        for (window, text) in [(white, 0), (0, white)] {
            let pal = high_contrast_pal(scheme_colours(window, text, text, window));
            assert_eq!(overlay_colors(pal, normal, true), (pal.bg, pal.fg, true));
            assert_eq!(
                overlay_colors(pal, normal, false),
                (normal, tokens::color::ON_ACCENT, false)
            );
        }
    }

    #[test]
    fn an_empty_grid_draws_nothing() {
        assert_eq!(GridShape::for_count(0), GridShape::Empty);
    }

    #[test]
    fn grids_pick_their_shape_from_the_item_count() {
        assert_eq!(GridShape::for_count(1), GridShape::Single);
        assert_eq!(GridShape::for_count(2), GridShape::Pair);
        assert_eq!(GridShape::for_count(3), GridShape::Triple);
        assert_eq!(GridShape::for_count(4), GridShape::Quad);
    }

    #[test]
    fn a_triple_grid_fills_the_column_after_the_scaled_gutter() {
        use gpui::{Pixels, px, relative};

        let gutter = px(3.0); // 2px at 150% text scale
        let mut row = triple_tracks(gutter);
        assert_eq!(row.style().size.width, Some(relative(1.0).into()));
        assert_eq!(row.style().gap.width, Some(gutter.into()));
        let grow = |mut track: gpui::Div| {
            let style = track.style();
            assert_eq!(style.flex_basis, Some(relative(0.0).into()));
            assert_eq!(style.min_size.width, Some(Pixels::ZERO.into()));
            style.flex_grow.unwrap()
        };
        let (large, small) = (grow(triple_track(true)), grow(triple_track(false)));
        assert_eq!(large, small * 2.0);
    }

    /// The grid's geometry, pinned so a restyle cannot round the gaps away.
    ///
    /// These are the numbers the 2/3/4 grids are drawn with: cells sit 2px
    /// apart, two photos are 7:8 cells, the large cell of three is square and
    /// the group's own corners are 16px.
    #[test]
    fn the_media_grid_keeps_x_webs_gaps_and_ratios() {
        use gpui::px;
        assert_eq!(tokens::size::MEDIA_GAP(), px(2.0), "cells sit 2px apart");
        assert_eq!(tokens::ratio::TWO_GRID, 7.0 / 8.0, "two photos are 7:8");
        assert_eq!(
            tokens::ratio::THREE_GRID,
            1.0,
            "the big cell of three is square"
        );
        assert_eq!(
            tokens::radius::MEDIA(),
            px(16.0),
            "the group corners are 16px"
        );
    }

    #[test]
    fn carousel_arrows_step_one_slide_and_stop_at_both_ends() {
        assert_eq!(carousel_step(0.0, 452.0, 900.0, true), -452.0);
        assert_eq!(
            carousel_step(-452.0, 452.0, 900.0, true),
            -900.0,
            "the last press clamps at the full overflow"
        );
        assert_eq!(carousel_step(-452.0, 452.0, 900.0, false), 0.0);
        assert_eq!(
            carousel_step(0.0, 452.0, 900.0, false),
            0.0,
            "previous does nothing at the start"
        );
        assert_eq!(
            carousel_step(0.0, 452.0, 0.0, true),
            0.0,
            "no overflow means no step"
        );
    }

    #[test]
    fn a_post_page_uses_the_carousel_and_timeline_rows_the_grid() {
        let photo = || Media {
            kind: MediaKind::Photo,
            ..Media::default()
        };
        assert_eq!(
            media_layout(&[photo()], true),
            MediaLayout::Grid,
            "one item stays a single frame"
        );
        assert_eq!(
            media_layout(&[photo(), photo()], true),
            MediaLayout::Carousel
        );
        assert_eq!(
            media_layout(&[photo(), photo(), photo(), photo()], true),
            MediaLayout::Carousel
        );
        assert_eq!(
            media_layout(&[photo(), photo(), photo(), photo()], false),
            MediaLayout::Grid,
            "timeline rows keep the collage"
        );
        assert_eq!(
            media_layout(&[], true),
            MediaLayout::Grid,
            "no media keeps the grid path"
        );
    }

    #[test]
    fn extra_media_collapses_into_the_2x2_grid() {
        assert_eq!(
            GridShape::for_count(5),
            GridShape::Quad,
            "X shows the first four items"
        );
        assert_eq!(GridShape::for_count(12), GridShape::Quad);
    }
}
