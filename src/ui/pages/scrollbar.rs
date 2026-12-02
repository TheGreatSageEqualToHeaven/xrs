//! x-web's page scrollbar, drawn and driven by the pages that have one.
//!
//! x-web's bar is the browser's: a 15px strip at the window's right edge with
//! a #2C2C2C track and a 9px #9F9F9F thumb in the dark themes (a live 1280
//! capture) and Chromium's light pair otherwise. GPUI has no scrollbar
//! element, so a page hands its ListState here: the thumb is drawn from the
//! list's offset and max, dragging it moves the list, and a click on the track
//! pages towards the click, the way the native document scrollbar behaves.
//! The geometry and both mappings are pure functions below.

use std::cell::RefCell;

use gpui::{
    Anchor, AnyElement, App, Bounds, DispatchPhase, ListState, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Rgba, ScrollHandle, Window, anchored, canvas, deferred,
    div, point, prelude::*, px,
};

use crate::ui::{
    theme::{self, Pal, ThemeKind, kind},
    tokens,
};

/// The drag in flight: where the pointer went down and the list offset it
/// started from. One window means one drag at a time.
#[derive(Clone, Copy)]
struct Drag {
    start_pointer: Pixels,
    start_offset: Pixels,
}

thread_local! {
    static DRAG: RefCell<Option<Drag>> = const { RefCell::new(None) };
}

/// Whether a thumb drag is in flight; the thumb paints its pressed fill then.
fn is_dragging() -> bool {
    DRAG.with(|drag| drag.borrow().is_some())
}

/// The fraction of the viewport a track click scrolls: a page with a tenth of
/// overlap, the same step as the timeline's Space/PageDown.
pub(crate) const PAGE_FRACTION: f32 = 0.9;

/// The bar's thumb: its top and height inside a `track`-tall bar.
///
/// Chromium sizes the thumb to the visible fraction of the document and keeps
/// its 18px arrow-button bands at both ends free: a live 1280 capture of a
/// 900px viewport over an 11112px page draws a 72.9px thumb starting 18px
/// down, which sits on 72.2 after scrolling 700. A 20px floor keeps a very
/// tall document's thumb grabbable.
pub(crate) fn thumb(track: Pixels, offset: Pixels, max: Pixels) -> (Pixels, Pixels) {
    let track_f = f32::from(track);
    let max_f = f32::from(max);
    let total = track_f + max_f;
    if track_f <= 0.0 || max_f <= 0.0 {
        return (px(0.0), track);
    }
    let height = (track_f * track_f / total).clamp(20.0_f32.min(track_f), track_f);
    let travel = thumb_travel(track, px(height));
    let band = (track_f - height - f32::from(travel)) / 2.0;
    let fraction = (f32::from(offset) / max_f).clamp(0.0, 1.0);
    (px(band + f32::from(travel) * fraction), px(height))
}

/// The free range the thumb slides over: the track less the thumb and the two
/// arrow bands (18px each, capped by the space actually left).
fn thumb_travel(track: Pixels, height: Pixels) -> Pixels {
    let band = tokens::size::SCROLLBAR_BUTTON().min(((track - height) / 2.0).max(px(0.0)));
    (track - height - band * 2.0).max(px(0.0))
}

/// Where a thumb drag lands: the list offset for a pointer that started at
/// `start_pointer` with the list on `start_offset` and has now moved to
/// `pointer_y`.
///
/// Chromium maps the pointer's travel over the thumb's free range linearly
/// onto the document's scroll range; dragging past either end clamps.
pub(crate) fn dragged_offset(
    start_offset: Pixels,
    start_pointer: Pixels,
    pointer_y: Pixels,
    travel: Pixels,
    max: Pixels,
) -> Pixels {
    let max_f = f32::from(max);
    if f32::from(travel) <= 0.0 || max_f <= 0.0 {
        return start_offset.max(px(0.0)).min(max);
    }
    let moved = f32::from(pointer_y - start_pointer) / f32::from(travel);
    let target = f32::from(start_offset) + moved * max_f;
    px(target.clamp(0.0, max_f))
}

/// The offset a click on the track asks for: one page up when the click lands
/// above the thumb, one page down when below it, and no movement when the
/// click is on the thumb itself (that starts a drag instead).
pub(crate) fn track_clicked_offset(
    pointer_y: Pixels,
    thumb_top: Pixels,
    thumb_height: Pixels,
    offset: Pixels,
    max: Pixels,
    page: Pixels,
) -> Pixels {
    if pointer_y < thumb_top {
        (offset - page).max(px(0.0))
    } else if pointer_y > thumb_top + thumb_height {
        (offset + page).min(max)
    } else {
        offset.max(px(0.0)).min(max)
    }
}

thread_local! {
    /// Whether a covering sheet has asked the page bars to stay off.
    static BAR_HIDDEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Hides (or restores) every page scrollbar for the frame being built. The
/// shell calls this while a sheet covers the page; the bar is deferred, so a
/// sheet alone cannot paint over it.
pub(crate) fn set_page_bar_hidden(hidden: bool) {
    BAR_HIDDEN.with(|flag| flag.set(hidden));
}

fn page_bar_hidden() -> bool {
    BAR_HIDDEN.with(std::cell::Cell::get)
}

/// The page's scrollbar overlay, when its list can actually scroll.
///
/// x-web's bar belongs to the browser's document, not to a list, so it sits at
/// the window's right edge over whatever is there; ours rides the same strip
/// and otherwise leaves the column alone.
pub(crate) fn overlay(list: &ListState, window: &Window, cx: &App) -> Option<AnyElement> {
    overlay_target(Target::List(list.clone()), window, cx)
}

/// The same bar for a page that scrolls a plain `div` through a `ScrollHandle`
/// (Settings, Lists, Messages and the like). GPUI keeps the handle's max offset
/// from the container's last prepaint, so a page needs one frame of layout
/// before the bar can size its thumb.
pub(crate) fn overlay_scrolled(
    handle: &ScrollHandle,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    overlay_target(Target::Scrolled(handle.clone()), window, cx)
}

/// The bar for one pane of a split view, at that pane's own right edge.
///
/// x-web gives each pane of Settings and Messages its own scrollbar. The pane's
/// scroll container reports its window bounds from the last frame, so the bar
/// is anchored to that edge instead of the window's; a page asks for one extra
/// frame after its first layout so the bounds are there.
pub(crate) fn overlay_pane(handle: &ScrollHandle, cx: &App) -> Option<AnyElement> {
    let bounds = handle.bounds();
    if bounds.size.height <= px(0.0) {
        return None;
    }
    let max = handle.max_offset().y;
    if max <= px(0.0) {
        return None;
    }
    let offset = (-handle.offset().y).max(px(0.0)).min(max);
    let (thumb_top, thumb_height) = thumb(bounds.size.height, offset, max);
    Some(bar(
        Target::Scrolled(handle.clone()),
        bounds.right(),
        bounds.top(),
        bounds.size.height,
        thumb_top,
        thumb_height,
        offset,
        max,
        cx,
    ))
}

/// What the bar drives: a virtual list's state, or a div's `ScrollHandle`.
#[derive(Clone)]
enum Target {
    List(ListState),
    Scrolled(ScrollHandle),
}

impl Target {
    fn max(&self) -> Pixels {
        match self {
            Self::List(list) => list.max_offset_for_scrollbar().y,
            Self::Scrolled(handle) => handle.max_offset().y,
        }
    }

    fn offset(&self) -> Pixels {
        match self {
            Self::List(list) => (-list.scroll_px_offset_for_scrollbar().y).max(px(0.0)),
            Self::Scrolled(handle) => (-handle.offset().y).max(px(0.0)),
        }
    }

    fn set(&self, offset: Pixels) {
        match self {
            Self::List(list) => {
                list.set_offset_from_scrollbar(point(px(0.0), -offset));
            }
            Self::Scrolled(handle) => handle.set_offset(point(px(0.0), -offset)),
        }
    }

    fn drag_started(&self) {
        if let Self::List(list) = self {
            list.scrollbar_drag_started();
        }
    }

    fn drag_ended(&self) {
        if let Self::List(list) = self {
            list.scrollbar_drag_ended();
        }
    }
}

fn overlay_target(target: Target, window: &Window, cx: &App) -> Option<AnyElement> {
    // A sheet that covers the page hides the bar: x-web's document scrollbar
    // is gone while its composer modal is up (compose.png shows none over the
    // scrim), and ours is deferred, so it would otherwise paint over the sheet.
    if page_bar_hidden() {
        return None;
    }
    let max = target.max();
    if max <= px(0.0) {
        return None;
    }
    let offset = target.offset().min(max);
    let chrome = tokens::size::TITLEBAR()
        + if crate::service::is_offline() {
            tokens::size::OFFLINE_BANNER()
        } else {
            px(0.0)
        };
    let track = (window.viewport_size().height - chrome).max(px(0.0));
    let (thumb_top, thumb_height) = thumb(track, offset, max);
    Some(bar(
        target,
        window.viewport_size().width,
        chrome,
        track,
        thumb_top,
        thumb_height,
        offset,
        max,
        cx,
    ))
}

/// The bar itself: x-web's 15px track with its 9px thumb, anchored to the
/// window's top-right corner below the titlebar.
#[expect(
    clippy::too_many_arguments,
    reason = "the bar needs the list, its window position and the thumb's measured geometry"
)]
fn bar(
    target: Target,
    window_width: Pixels,
    top: Pixels,
    track: Pixels,
    thumb_top: Pixels,
    thumb_height: Pixels,
    offset: Pixels,
    max: Pixels,
    cx: &App,
) -> AnyElement {
    let (track_color, thumb_color, hover_color, active_color) = colors(cx);
    let page = track * PAGE_FRACTION;
    let travel = thumb_travel(track, thumb_height);
    let dragging = is_dragging();
    let paint_target = target.clone();
    deferred(
        anchored()
            .anchor(Anchor::TopRight)
            .position(point(window_width, top))
            .child(
                div()
                    .w(tokens::size::SCROLLBAR())
                    .h(track)
                    .bg(track_color)
                    .relative()
                    .child(
                        div()
                            .id("page-scrollbar-thumb")
                            .absolute()
                            .left(tokens::size::SCROLLBAR_INSET())
                            .top(thumb_top)
                            .w(tokens::size::SCROLLBAR_THUMB())
                            .h(thumb_height)
                            .bg(if dragging { active_color } else { thumb_color })
                            .hover(move |style| style.bg(hover_color)),
                    )
                    .child(
                        canvas(
                            move |_, _, _| (),
                            move |bounds, (), window, _cx| {
                                // A ScrollHandle learns its max offset in
                                // prepaint, after the page rendered its bar.
                                // One extra frame after the content lands is
                                // what lets the thumb appear.
                                if let Target::Scrolled(handle) = &paint_target
                                    && handle.max_offset().y != max
                                {
                                    window.refresh();
                                }
                                drag_listeners(
                                    &paint_target,
                                    bounds,
                                    thumb_top,
                                    thumb_height,
                                    offset,
                                    max,
                                    page,
                                    travel,
                                    window,
                                );
                            },
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    ),
            ),
    )
    .with_priority(crate::shell::layer::Layer::Scroll.priority())
    .into_any_element()
}

/// The mouse listeners that make the bar behave like a native one.
///
/// They are registered on the window (`Window::on_mouse_event`), not on the
/// 15px-wide element, because a drag keeps receiving moves after the pointer
/// leaves the strip. A repaint re-registers them; a reused frame carries them
/// over. Only the bubble phase acts, so a click counts once.
#[expect(
    clippy::too_many_arguments,
    reason = "the listener set needs the bar's bounds and the thumb geometry it was built with"
)]
fn drag_listeners(
    target: &Target,
    bounds: Bounds<Pixels>,
    thumb_top: Pixels,
    thumb_height: Pixels,
    offset: Pixels,
    max: Pixels,
    page: Pixels,
    travel: Pixels,
    window: &mut Window,
) {
    let view = window.current_view();
    {
        let target = target.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
            if phase != DispatchPhase::Bubble
                || event.button != MouseButton::Left
                || !bounds.contains(&event.position)
            {
                return;
            }
            let local = event.position.y - bounds.top();
            if local >= thumb_top && local <= thumb_top + thumb_height {
                target.drag_started();
                DRAG.with(|drag| {
                    *drag.borrow_mut() = Some(Drag {
                        start_pointer: event.position.y,
                        start_offset: offset,
                    });
                });
            } else {
                let clicked = track_clicked_offset(
                    event.position.y,
                    bounds.top() + thumb_top,
                    thumb_height,
                    offset,
                    max,
                    page,
                );
                target.set(clicked);
            }
            cx.notify(view);
        });
    }
    {
        let target = target.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase != DispatchPhase::Bubble || !event.dragging() {
                return;
            }
            let Some(drag) = DRAG.with(|drag| *drag.borrow()) else {
                return;
            };
            let dragged = dragged_offset(
                drag.start_offset,
                drag.start_pointer,
                event.position.y,
                travel,
                max,
            );
            target.set(dragged);
            cx.notify(view);
        });
    }
    {
        let target = target.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            if DRAG.with(|drag| drag.borrow_mut().take()).is_some() {
                target.drag_ended();
                cx.notify(view);
            }
        });
    }
}

/// The track, thumb, hover and pressed fills for the theme.
fn colors(cx: &App) -> (Rgba, Rgba, Rgba, Rgba) {
    if theme::high_contrast() {
        return forced(theme::pal(cx));
    }
    colors_for(kind(cx))
}

/// Chromium's forced-colours scrollbar.
///
/// In forced-colours mode Chromium stops using the Fluent pair and paints the
/// system palette instead (`CompleteControlsForcedColorsDefinition` ends by
/// calling `CompleteFluentScrollbarColorsDefinition` again, so the thumb
/// becomes the system button text, the hovered and held thumb the system
/// highlight, and the track the system button face). The palette carries the
/// scheme's button face as its own role, so the track is that colour, the thumb
/// the scheme's text and both pointer states its highlight.
fn forced(pal: Pal) -> (Rgba, Rgba, Rgba, Rgba) {
    (pal.button_face, pal.fg, pal.accent, pal.accent)
}

/// The same four fills for an explicit theme, so the pair can be read without
/// app state in a test.
///
/// These are Chromium's Fluent scrollbar colours: the track is the scrollbar
/// corner (0xFCFCFC light, 0x2C2C2C dark), the thumb is the arrow foreground
/// (0x8B8B8B / 0x9F9F9F), and hovered and held both take the arrow's pressed
/// foreground (0x636363 / 0xD1D1D1) — Chromium gives the held state the same
/// fill as the hovered one, so a capture of either reads the same.
fn colors_for(theme: ThemeKind) -> (Rgba, Rgba, Rgba, Rgba) {
    match theme {
        ThemeKind::Light => (
            tokens::color::SCROLLBAR_TRACK_LIGHT,
            tokens::color::SCROLLBAR_THUMB_LIGHT,
            tokens::color::SCROLLBAR_THUMB_HOVER_LIGHT,
            tokens::color::SCROLLBAR_THUMB_ACTIVE_LIGHT,
        ),
        _ => (
            tokens::color::SCROLLBAR_TRACK_DARK,
            tokens::color::SCROLLBAR_THUMB_DARK,
            tokens::color::SCROLLBAR_THUMB_HOVER_DARK,
            tokens::color::SCROLLBAR_THUMB_ACTIVE_DARK,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{dragged_offset, thumb, track_clicked_offset};
    use gpui::px;

    #[test]
    fn the_high_contrast_bar_takes_the_scheme_colours() {
        use super::forced;
        // Window black, text white, highlight lime, highlight-text black and a
        // light-grey button face (COLORREFs: black, white, 0x00FF00, black,
        // 0xF0F0F0).
        let pal = crate::ui::theme::high_contrast_pal([0, 16_777_215, 65_280, 0, 15_728_880]);
        let (track, thumb, hover, held) = forced(pal);
        // The track is the scheme's button face, the thumb its text, and both
        // pointer states its highlight.
        assert_eq!(
            (track, thumb, hover, held),
            (pal.button_face, pal.fg, pal.accent, pal.accent)
        );
        // Chromium's forced-colours track is the button face, which is not the
        // window colour the page takes.
        assert_ne!(track, pal.bg);
        assert_eq!(held, hover);
        // The three roles really are different colours, so the capture can tell
        // a thumb from a track.
        assert_ne!(thumb, track);
        assert_ne!(hover, thumb);
    }

    #[test]
    fn the_page_scrollbar_picks_chromiums_pair_for_the_theme() {
        use crate::ui::theme::ThemeKind;
        use crate::ui::tokens::color;
        // Chromium's Fluent scrollbar gives the held thumb the same fill as
        // the hovered one, so a capture of either reads the same; the values
        // themselves are pinned in `tokens::tests` where hex is allowed.
        let (track, thumb, hover, held) = super::colors_for(ThemeKind::Light);
        assert_eq!(track, color::SCROLLBAR_TRACK_LIGHT);
        assert_eq!(thumb, color::SCROLLBAR_THUMB_LIGHT);
        assert_eq!(hover, color::SCROLLBAR_THUMB_HOVER_LIGHT);
        assert_eq!(held, color::SCROLLBAR_THUMB_ACTIVE_LIGHT);
        assert_eq!(held, hover);
        let (track, thumb, hover, held) = super::colors_for(ThemeKind::Dark);
        assert_eq!(track, color::SCROLLBAR_TRACK_DARK);
        assert_eq!(thumb, color::SCROLLBAR_THUMB_DARK);
        assert_eq!(hover, color::SCROLLBAR_THUMB_HOVER_DARK);
        assert_eq!(held, color::SCROLLBAR_THUMB_ACTIVE_DARK);
        assert_eq!(held, hover);
        // The two themes paint different fills, so a light window cannot
        // pick up the dark bar.
        assert_ne!(color::SCROLLBAR_TRACK_LIGHT, color::SCROLLBAR_TRACK_DARK);
        assert_ne!(color::SCROLLBAR_THUMB_LIGHT, color::SCROLLBAR_THUMB_DARK);
    }

    #[test]
    fn the_scrollbar_thumb_matches_x_webs() {
        // A 900px viewport over an 11112px page (10212px of scroll) is the
        // live capture's case: a 72.9px thumb starting 18px down, on 72.2
        // after scrolling 700, and ending 18px above the track's bottom.
        let track = px(900.0);
        let max = px(10212.0);
        let (top, height) = thumb(track, px(0.0), max);
        assert!((f32::from(height) - 72.9).abs() < 0.2, "height {height:?}");
        assert!((f32::from(top) - 18.0).abs() < 0.01, "top {top:?}");
        let (top, _) = thumb(track, px(700.0), max);
        assert!((f32::from(top) - 72.2).abs() < 0.5, "scrolled top {top:?}");
        let (top, height) = thumb(track, max, max);
        assert!(
            (f32::from(top + height) - 882.0).abs() < 0.2,
            "bottom {top:?}+{height:?}"
        );
        // A document that fits keeps a full-track thumb at the top, and an
        // oversized offset never pushes the thumb out of the track.
        let (top, height) = thumb(track, px(0.0), px(0.0));
        assert_eq!(top, px(0.0));
        assert_eq!(height, track);
        let (top, height) = thumb(track, px(99999.0), px(1.0));
        assert!(top + height <= track);
    }

    #[test]
    fn a_thumb_drag_maps_pointer_travel_onto_the_scroll_range() {
        // A 900px track with a 90px thumb leaves 810px of travel; half a drag
        // asks for half of a 10000px range, and either end clamps.
        let travel = px(810.0);
        let max = px(10000.0);
        assert_eq!(
            dragged_offset(px(0.0), px(100.0), px(505.0), travel, max),
            px(5000.0)
        );
        assert_eq!(
            dragged_offset(px(0.0), px(100.0), px(910.0), travel, max),
            px(10000.0)
        );
        assert_eq!(
            dragged_offset(px(0.0), px(100.0), px(50.0), travel, max),
            px(0.0)
        );
        // The drag starts from wherever the list was.
        assert_eq!(
            dragged_offset(px(4000.0), px(100.0), px(181.0), travel, max),
            px(5000.0)
        );
        // A document that fits cannot move, and a zero travel is a dead drag.
        assert_eq!(
            dragged_offset(px(0.0), px(0.0), px(300.0), px(0.0), px(0.0)),
            px(0.0)
        );
        assert_eq!(
            dragged_offset(px(20.0), px(0.0), px(300.0), px(0.0), max),
            px(20.0)
        );
    }

    #[test]
    fn a_track_click_pages_towards_the_click() {
        let page = px(810.0);
        let max = px(4000.0);
        // Above the thumb (100..190) pages up, below pages down, on it stays.
        assert_eq!(
            track_clicked_offset(px(10.0), px(100.0), px(90.0), px(1000.0), max, page),
            px(190.0)
        );
        assert_eq!(
            track_clicked_offset(px(500.0), px(100.0), px(90.0), px(1000.0), max, page),
            px(1810.0)
        );
        assert_eq!(
            track_clicked_offset(px(150.0), px(100.0), px(90.0), px(1000.0), max, page),
            px(1000.0)
        );
        // Both ends clamp rather than going past the list.
        assert_eq!(
            track_clicked_offset(px(10.0), px(100.0), px(90.0), px(0.0), max, page),
            px(0.0)
        );
        assert_eq!(
            track_clicked_offset(px(900.0), px(100.0), px(90.0), px(3900.0), max, page),
            px(4000.0)
        );
    }
}
