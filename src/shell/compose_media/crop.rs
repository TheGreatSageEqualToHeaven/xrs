//! Tray crop presets and the pure crop used for a replacement upload.

use std::{io::Cursor, sync::Arc};

use gpui::{
    AnyElement, Context, FocusHandle, ImageSource, MouseButton, MouseMoveEvent, Pixels, Point,
    RenderImage, ScrollHandle, Window, div, img, prelude::*, relative,
};

use super::ComposeMedia;
use crate::ui::{
    components::{activates, track_focus_ring},
    theme::Pal,
    tokens::{self, WithTextStyle, radius, space, type_scale},
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Aspect {
    #[default]
    Original,
    Wide,
    Square,
}

#[derive(Clone)]
pub(super) struct Photo {
    pub(super) original: Arc<[u8]>,
    pub(super) mime: &'static str,
    pub(super) framing: Framing,
    pub(super) preview: Option<Arc<RenderImage>>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Framing {
    aspect: Aspect,
    zoom: u32,
    pan: [f32; 2],
}

impl From<Aspect> for Framing {
    fn from(aspect: Aspect) -> Self {
        Self {
            aspect,
            zoom: 4,
            pan: [0.5; 2],
        }
    }
}

impl Framing {
    fn scale(&mut self, steps: i32) {
        self.zoom = self.zoom.saturating_add_signed(steps).clamp(4, 12);
    }

    fn pan(&mut self, delta: [f32; 2], travel: [f32; 2]) {
        for ((pan, delta), travel) in self.pan.iter_mut().zip(delta).zip(travel) {
            if travel > 0.0 {
                *pan = (*pan - delta / travel).clamp(0.0, 1.0);
            }
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "zoom scales down and origins clamp to nonnegative source pixels"
    )]
    fn rect(self, width: u32, height: u32) -> [u32; 4] {
        let [_, _, w, h] = crop_rect(width, height, self.aspect);
        let zoom = |side: u32| (u64::from(side) * 4).div_euclid(u64::from(self.zoom)) as u32;
        let (w, h) = (zoom(w).max(1).min(width), zoom(h).max(1).min(height));
        let offset = |room: u32, pan| ((room as f32 * pan) as u32).min(room);
        let x = offset(width - w, self.pan[0]);
        [x, offset(height - h, self.pan[1]), w, h]
    }
}

pub(super) type Draft = (Framing, Option<Point<Pixels>>);

const PRESETS: [(&str, Aspect); 3] = [
    ("Original", Aspect::Original),
    ("16:9", Aspect::Wide),
    ("Square", Aspect::Square),
];

fn crop_rect(width: u32, height: u32, aspect: Aspect) -> [u32; 4] {
    let (numerator, denominator) = match aspect {
        Aspect::Original => return [0, 0, width, height],
        Aspect::Wide => (16, 9),
        Aspect::Square => (1, 1),
    };
    let fit = |side, mul, div| {
        u32::try_from(u64::from(side) * mul / div)
            .unwrap_or(u32::MAX)
            .max(1)
    };
    let w = width.min(fit(height, numerator, denominator));
    let h = height.min(fit(width, denominator, numerator));
    [(width - w) / 2, (height - h) / 2, w, h]
}

/// Re-encodes the chosen crop in the input format; Original restores the exact bytes.
pub(super) fn encode(photo: &Photo) -> anyhow::Result<Vec<u8>> {
    if photo.framing.aspect == Aspect::Original && photo.framing.zoom == 4 {
        return Ok(photo.original.to_vec());
    }
    let format = image::guess_format(&photo.original)?;
    let image = crate::images::decode(&photo.original)
        .ok_or_else(|| anyhow::anyhow!("the photo is not a picture the client can decode"))?;
    let [x, y, width, height] = photo.framing.rect(image.width(), image.height());
    let mut output = Cursor::new(Vec::new());
    image
        .crop_imm(x, y, width, height)
        .write_to(&mut output, format)?;
    anyhow::ensure!(
        output.get_ref().len() as u64 <= super::MAX_IMAGE_BYTES,
        "photo crop exceeds the upload limit"
    );
    Ok(output.into_inner())
}

type Cx<'a> = Context<'a, ComposeMedia>;

/// The Edit stop keeps keyboard access when its tile becomes the crop editor.
pub(super) fn edit(
    key: u64,
    focus: &FocusHandle,
    pal: Pal,
    window: &Window,
    cx: &Cx<'_>,
) -> AnyElement {
    let click_focus = focus.clone();
    let button = div()
        .id(("crop-edit", key))
        .aria_label("Edit photo crop")
        .px(space::SM())
        .py(space::XXS())
        .rounded(radius::SM())
        .bg(tokens::color::MEDIA_DISC)
        .text_color(tokens::color::ON_ACCENT)
        .with_text(type_scale::CAPTION())
        .cursor_pointer()
        .child("Edit")
        .on_click(cx.listener(move |tray, _, window, cx| {
            window.focus(&click_focus, cx);
            tray.toggle_crop(key, cx);
        }))
        .on_key_down(cx.listener(move |tray, event: &gpui::KeyDownEvent, _, cx| {
            if activates(&event.keystroke.key) {
                tray.toggle_crop(key, cx);
                cx.stop_propagation();
            }
        }));
    div()
        .absolute()
        .top(space::SM())
        .left(space::SM())
        .child(track_focus_ring(button, Some(focus), window, pal))
        .into_any_element()
}

pub(super) fn editor(
    photo: &Photo,
    (framing, _): Draft,
    focus: &FocusHandle,
    pal: Pal,
    cx: &Cx<'_>,
) -> AnyElement {
    let action = |label: &'static str, name: &'static str| {
        div()
            .id(label)
            .px(space::XS())
            .cursor_pointer()
            .hover(move |s| s.bg(pal.row_hover))
            .child(label)
            .on_click(cx.listener(move |tray, _, _, cx| edit_key(tray, name, cx)))
    };
    div()
        .id("crop-frame")
        .track_focus(focus)
        .size_full()
        .bg(pal.bg)
        .flex()
        .flex_col()
        .on_key_down(cx.listener(move |tray, event: &gpui::KeyDownEvent, _, cx| {
            edit_key(tray, &event.keystroke.key, cx);
        }))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .justify_center()
                .items_center()
                .children(
                    photo
                        .preview
                        .clone()
                        .map(|image| preview(image, framing, cx)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(space::XXS())
                .with_text(type_scale::MICRO())
                .children(PRESETS.into_iter().zip(["1", "2", "3"]).map(
                    |((label, aspect), name)| {
                        action(label, name)
                            .when(framing.aspect == aspect, |el| el.bg(pal.row_pressed))
                    },
                ))
                .child(action("−", "-").aria_label("Zoom out"))
                .child(action("+", "+").aria_label("Zoom in"))
                .child(action("Apply", "enter"))
                .child(action("Cancel", "escape")),
        )
        .into_any_element()
}

fn edit_key(tray: &mut ComposeMedia, name: &str, cx: &mut Context<'_, ComposeMedia>) {
    let Some((key, (framing, _))) = &mut tray.crop_menu else {
        return;
    };
    match name {
        "1" | "2" | "3" => {
            *framing = Framing::from(PRESETS[usize::from(name.as_bytes()[0] - b'1')].1);
        }
        "+" | "=" => framing.scale(1),
        "-" => framing.scale(-1),
        "left" => framing.pan([0.1, 0.0], [1.0; 2]),
        "right" => framing.pan([-0.1, 0.0], [1.0; 2]),
        "up" => framing.pan([0.0, 0.1], [1.0; 2]),
        "down" => framing.pan([0.0, -0.1], [1.0; 2]),
        "enter" => {
            let (key, framing) = (*key, *framing);
            tray.apply_crop(key, framing, cx);
        }
        "escape" => tray.hide_crop(cx),
        _ => return,
    }
    cx.stop_propagation();
    cx.notify();
}

fn preview(image: Arc<RenderImage>, framing: Framing, cx: &Cx<'_>) -> impl IntoElement {
    let dimensions = image.size(0);
    let (iw, ih) = (u32::from(dimensions.width), u32::from(dimensions.height));
    let [x, y, w, h] = framing.rect(iw, ih);
    let handle = ScrollHandle::new();
    div()
        .id("crop-preview")
        .track_scroll(&handle)
        .w_full()
        .max_h_full()
        .aspect_ratio(w as f32 / h as f32)
        .relative()
        .overflow_hidden()
        .cursor(gpui::CursorStyle::OpenHand)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|tray, event: &gpui::MouseDownEvent, _, _| {
                if let Some((_, (_, drag))) = &mut tray.crop_menu {
                    *drag = Some(event.position);
                }
            }),
        )
        .on_mouse_move(cx.listener(move |tray, event: &MouseMoveEvent, _, cx| {
            if event.pressed_button == Some(MouseButton::Left)
                && let Some((_, (framing, drag))) = &mut tray.crop_menu
                && let Some(last) = drag.as_mut()
            {
                let delta = event.position - std::mem::replace(last, event.position);
                let frame = handle.bounds().size;
                let travel = [
                    f32::from(frame.width) * (iw - w) as f32 / w as f32,
                    f32::from(frame.height) * (ih - h) as f32 / h as f32,
                ];
                framing.pan([delta.x.into(), delta.y.into()], travel);
                cx.notify();
            }
        }))
        .capture_any_mouse_up(cx.listener(|tray, _, _, _| {
            if let Some((_, (_, drag))) = &mut tray.crop_menu {
                *drag = None;
            }
        }))
        .child(
            img(ImageSource::Render(image))
                .absolute()
                .left(relative(-(x as f32) / w as f32))
                .top(relative(-(y as f32) / h as f32))
                .w(relative(iw as f32 / w as f32))
                .h(relative(ih as f32 / h as f32)),
        )
}

#[cfg(test)]
mod tests {
    use super::{Aspect, Framing, crop_rect};

    #[test]
    fn crop_presets_and_clamps_stay_in_source_bounds() {
        let mut crop = Framing::from(Aspect::Square);
        crop.scale(100);
        assert_eq!(crop.rect(900, 600), [350, 200, 200, 200]);
        crop.pan([-2000.0, 2000.0], [700.0, 400.0]);
        assert_eq!(crop.rect(900, 600), [700, 0, 200, 200]);
        crop.scale(-100);
        assert_eq!(crop.rect(900, 600), [300, 0, 600, 600]);

        assert_eq!(crop_rect(1200, 900, Aspect::Original), [0, 0, 1200, 900]);
        assert_eq!(crop_rect(1200, 900, Aspect::Wide), [0, 112, 1200, 675]);
        assert_eq!(crop_rect(1200, 900, Aspect::Square), [150, 0, 900, 900]);
        assert_eq!(crop_rect(900, 1600, Aspect::Square), [0, 350, 900, 900]);
        assert_eq!(crop_rect(1, 1, Aspect::Wide), [0, 0, 1, 1]);
    }
}
