//! The ALT chip and description popover shared by post photos and the viewer.

use std::{cell::Cell, rc::Rc};

use gpui::{
    Anchor, AnyElement, App, Bounds, FocusHandle, Global, PathBuilder, Pixels, Point, SharedString,
    Window, anchored, canvas, deferred, div, point, prelude::*,
};

use crate::{
    data::{Media, MediaKind},
    ui::{
        components::{activates, track_focus_ring, traps_tab},
        theme::{self, Pal},
        tokens::{self, WithTextStyle, radius, size, space, type_scale, weight},
    },
};

pub(super) const LAYER: super::layer::Layer = super::layer::Layer::Menu;

#[derive(Clone, PartialEq, Eq)]
struct BadgeKey {
    post_id: SharedString,
    index: usize,
    viewer: bool,
}

struct Description {
    text: SharedString,
    badge: BadgeKey,
    anchor: Bounds<Pixels>,
    dismiss: FocusHandle,
    return_focus: Option<FocusHandle>,
}

#[derive(Default)]
struct DescriptionState(Option<Description>);

impl Global for DescriptionState {}

/// Only described photos advertise a description; whitespace alone is empty.
pub(crate) fn photo_description(media: &Media) -> Option<&str> {
    (media.kind == MediaKind::Photo)
        .then_some(media.alt_text.as_deref())
        .flatten()
        .filter(|text| !text.trim().is_empty())
}

/// A photo's bottom-right chip. The viewer supplies a stop for its Tab loop.
pub(crate) fn badge(
    media: &Media,
    post_id: &str,
    index: usize,
    pal: Pal,
    focus: Option<(&FocusHandle, &Window)>,
) -> Option<AnyElement> {
    let text = SharedString::from(photo_description(media)?.to_owned());
    let anchor = Rc::new(Cell::new(Bounds::default()));
    let for_pointer = Rc::clone(&anchor);
    let for_key = Rc::clone(&anchor);
    let pointer_text = text.clone();
    let key_text = text.clone();
    let viewer = focus.is_some();
    let key = BadgeKey {
        post_id: post_id.to_owned().into(),
        index,
        viewer,
    };
    let pointer_key = key.clone();
    let keyboard_key = key.clone();
    let chip = crate::ui::components::media::media_chip_surface(pal)
        .id("photo-description")
        .aria_label("Read image description")
        .px(space::XS())
        .h(size::BADGE_MIN())
        .flex()
        .items_center()
        .rounded(radius::SM())
        .with_text(type_scale::MICRO())
        .font_weight(weight::BOLD)
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            open(
                pointer_text.clone(),
                pointer_key.clone(),
                for_pointer.get(),
                window,
                cx,
            );
        })
        .on_key_down(move |event, window, cx| {
            if viewer && activates(&event.keystroke.key) {
                cx.stop_propagation();
                open(
                    key_text.clone(),
                    keyboard_key.clone(),
                    for_key.get(),
                    window,
                    cx,
                );
            }
        })
        .child("ALT");
    let chip = if let Some((focus, window)) = focus {
        track_focus_ring(chip, Some(focus), window, pal)
    } else {
        chip
    };
    Some(
        div()
            .absolute()
            .bottom(space::SM())
            .right(space::SM())
            .child(chip)
            .child(
                canvas(
                    |bounds, _, _| bounds,
                    move |bounds, _, window, cx| {
                        anchor.set(bounds);
                        follow_badge(&key, bounds, window, cx);
                        capture_aid(&text, &key, bounds, window, cx);
                    },
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element(),
    )
}

fn open(
    text: SharedString,
    badge: BadgeKey,
    anchor: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let dismiss = cx.focus_handle();
    let return_focus = window.focused(cx);
    window.focus(&dismiss, cx);
    cx.set_global(DescriptionState(Some(Description {
        text,
        badge,
        anchor,
        dismiss,
        return_focus,
    })));
    cx.refresh_windows();
}

fn follow_badge(key: &BadgeKey, anchor: Bounds<Pixels>, window: &Window, cx: &mut App) {
    // The viewer's thread can add a counts bar after the photo is painted.
    // Keep the popover attached when that or a feed scroll moves its chip.
    if cx
        .try_global::<DescriptionState>()
        .and_then(|state| state.0.as_ref())
        .is_some_and(|open| open.badge == *key && open.anchor != anchor)
    {
        let key = key.clone();
        window.defer(cx, move |_, cx| {
            if let Some(open) = cx.global_mut::<DescriptionState>().0.as_mut()
                && open.badge == key
                && open.anchor != anchor
            {
                open.anchor = anchor;
                cx.refresh_windows();
            }
        });
    }
}

pub(super) fn dismiss(cx: &mut App) -> bool {
    if cx
        .try_global::<DescriptionState>()
        .is_none_or(|state| state.0.is_none())
    {
        return false;
    }
    if let Some(window) = cx.active_window() {
        window.update(cx, |_, window, cx| close(window, cx)).ok();
    }
    true
}

fn close(window: &mut Window, cx: &mut App) {
    if !cx.has_global::<DescriptionState>() {
        return;
    }
    if let Some(open) = cx.global_mut::<DescriptionState>().0.take() {
        if let Some(focus) = open.return_focus {
            window.focus(&focus, cx);
        } else {
            window.blur(cx);
        }
        cx.refresh_windows();
    }
}

/// The popover lives above the timeline's clip and the photo viewer.
pub(super) fn layer(window: &Window, cx: &App) -> Option<AnyElement> {
    let open = cx.try_global::<DescriptionState>()?.0.as_ref()?;
    let narrow = window.viewport_size().width <= tokens::breakpoint::COMPACT;
    let card = panel(open, theme::pal(cx), window, narrow);
    let child = if narrow {
        let scrim = theme::pal(cx).modal_scrim;
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_end()
            .bg(scrim)
            .child(card)
            .into_any_element()
    } else {
        anchored()
            // x-web centers below the whole chip when there's room, and
            // flips above it when the measured card would run off screen.
            .anchor(Anchor::TopCenter)
            .attach(open.anchor, Anchor::BottomCenter)
            .offset(point(Pixels::ZERO, size::ALT_POPOVER_GAP()))
            .snap_to_window_with_margin(size::ALT_POPOVER_MARGIN())
            .child(card)
            .into_any_element()
    };
    Some(
        deferred(child)
            .with_priority(LAYER.priority())
            .into_any_element(),
    )
}

fn panel(open: &Description, pal: Pal, window: &Window, narrow: bool) -> impl IntoElement {
    let dismiss = div()
        .id("dismiss-photo-description")
        .h(size::BUTTON_LARGE())
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(pal.border)
        .with_text(type_scale::BODY())
        .font_weight(weight::BOLD)
        .cursor_pointer()
        .hover(|style| style.bg(pal.row_hover))
        .on_click(|_, window, cx| close(window, cx))
        .on_key_down(|event, window, cx| {
            let key = &event.keystroke.key;
            if activates(key) || key == "escape" {
                cx.stop_propagation();
                close(window, cx);
            } else if traps_tab(key) {
                cx.stop_propagation();
            }
        })
        .child("Dismiss");
    div()
        .id("media-description-panel")
        .relative()
        .aria_label("Image description")
        .occlude()
        .on_mouse_down_out(|_, window, cx| close(window, cx))
        .flex()
        .flex_col()
        .gap(space::SM())
        .bg(pal.bg)
        .text_color(pal.fg)
        .rounded(radius::MODAL())
        .border_1()
        .border_color(pal.border)
        .when(narrow, |el| el.w_full().p(space::XL()))
        .when(!narrow, |el| {
            el.w(size::ALT_POPOVER_WIDTH()).p(space::XXXL())
        })
        .child(
            div()
                .with_text(type_scale::TITLE())
                .font_weight(weight::BOLD)
                .child("Image description"),
        )
        .child(
            div()
                .id("media-description-copy")
                .max_h(size::COMPOSE_MEDIA_SINGLE())
                .overflow_y_scroll()
                .with_text(type_scale::BODY())
                .text_color(pal.fg_secondary)
                .pb(space::MD())
                .child(open.text.clone()),
        )
        .child(track_focus_ring(dismiss, Some(&open.dismiss), window, pal))
        .when(!narrow, |el| el.child(arrow(open.anchor, pal)))
}

/// Points from the actual card edge towards the chip after layout has flipped
/// or shifted the card to fit. Keep the base off the card's rounded corners.
fn arrow_points(card: Bounds<Pixels>, chip: Bounds<Pixels>) -> [Point<Pixels>; 3] {
    let half = space::SM();
    let guard = half + radius::MODAL();
    let center = chip.center();
    let x = center.x.max(card.left() + guard).min(card.right() - guard);
    let line = size::HAIRLINE();
    let (base, tip) = if center.y < card.center().y {
        (card.top() + line, card.top() - half)
    } else {
        (card.bottom() - line, card.bottom() + half)
    };
    [point(x - half, base), point(x, tip), point(x + half, base)]
}

fn arrow(chip: Bounds<Pixels>, pal: Pal) -> impl IntoElement {
    canvas(
        |bounds, _, _| bounds,
        move |card, _, window, _| {
            let [left, tip, right] = arrow_points(card, chip);
            let mut fill = PathBuilder::fill();
            fill.move_to(left);
            fill.line_to(tip);
            fill.line_to(right);
            fill.close();
            if let Ok(path) = fill.build() {
                window.paint_path(path, pal.bg);
            }
            // Leave the base open; the fill covers the panel border here.
            let mut outline = PathBuilder::stroke(size::HAIRLINE());
            outline.move_to(left);
            outline.line_to(tip);
            outline.line_to(right);
            if let Ok(path) = outline.build() {
                window.paint_path(path, pal.border);
            }
        },
    )
    .absolute()
    .inset_0()
}

fn capture_aid(
    text: &SharedString,
    key: &BadgeKey,
    at: Bounds<Pixels>,
    window: &Window,
    cx: &mut App,
) {
    thread_local! {
        static SPENT: Cell<bool> = const { Cell::new(false) };
    }
    if crate::dev_aid::aid("XRS_PHOTO_ALT").is_none()
        || !crate::service::use_fixtures(cx)
        || (crate::dev_aid::aid("XRS_MEDIA_VIEWER").is_some() != key.viewer)
        || SPENT.with(|spent| spent.replace(true))
    {
        return;
    }
    let text = text.clone();
    let key = key.clone();
    window.defer(cx, move |window, cx| open(text, key, at, window, cx));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arrow_points_back_to_the_chip_above_or_below() {
        use gpui::{px, size};

        let bounds = |left, top, width, height| {
            Bounds::new(point(px(left), px(top)), size(px(width), px(height)))
        };
        let card = bounds(100.0, 100.0, 360.0, 200.0);
        let [_, tip, _] = arrow_points(card, bounds(270.0, 70.0, 20.0, 20.0));
        assert_eq!(tip, point(px(280.0), px(92.0)));
        let [_, tip, _] = arrow_points(card, bounds(315.0, 310.0, 30.0, 20.0));
        assert_eq!(tip, point(px(330.0), px(308.0)));
    }

    #[test]
    fn only_a_nonblank_photo_description_gets_a_chip() {
        let mut media = Media {
            kind: MediaKind::Photo,
            ..Media::default()
        };
        assert_eq!(photo_description(&media), None);
        media.alt_text = Some(" \n ".into());
        assert_eq!(photo_description(&media), None);
        media.alt_text = Some("Road at dusk.\nMountains behind it.".into());
        assert_eq!(photo_description(&media), media.alt_text.as_deref());
        media.kind = MediaKind::Video;
        assert_eq!(photo_description(&media), None);
    }
}
