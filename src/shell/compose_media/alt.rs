//! The compose tray's per-photo ALT badge and image description editor.

use std::sync::Arc;

use gpui::{
    AnyElement, Context, Entity, FocusHandle, ImageSource, ObjectFit, Render, RenderImage,
    Subscription, WeakEntity, Window, div, img, prelude::*,
};

use super::{Attachment, ComposeMedia};
use crate::ui::{
    components::{activates, track_focus_ring},
    icons::{Icon, icon_el},
    input::{InputEvent, TextInput},
    theme::{self, Pal},
    tokens::{self, WithTextStyle, color, radius, size, space, type_scale, weight},
};

const MAX_DESCRIPTION_CHARS: usize = 1000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EditorStop {
    Close,
    Description,
    Save,
}

impl EditorStop {
    fn step(self, forward: bool) -> Self {
        match (self, forward) {
            (Self::Close, true) | (Self::Save, false) => Self::Description,
            (Self::Description, true) | (Self::Close, false) => Self::Save,
            (Self::Save, true) | (Self::Description, false) => Self::Close,
        }
    }
}

/// Blank descriptions remove the ALT text. Count characters, not UTF-8 bytes.
pub(super) fn saved_description(text: &str) -> Option<String> {
    let text = text
        .char_indices()
        .nth(MAX_DESCRIPTION_CHARS)
        .and_then(|(end, _)| text.get(..end))
        .unwrap_or(text);
    (!text.trim().is_empty()).then(|| text.to_owned())
}

/// An unsaved description for just one photo.
pub(super) struct AltSheet {
    tray: WeakEntity<ComposeMedia>,
    input: Entity<TextInput>,
    preview: Option<Arc<RenderImage>>,
    close_focus: FocusHandle,
    save_focus: FocusHandle,
    _observe_input: Subscription,
    _input_events: Subscription,
}

impl AltSheet {
    /// Opens with the latest saved description and focuses the text box.
    pub(super) fn new(
        photo: &Attachment,
        text: &str,
        window: &mut Window,
        cx: &mut Context<'_, ComposeMedia>,
    ) -> Entity<Self> {
        let tray = cx.weak_entity();
        let input = cx.new(|cx| {
            TextInput::new(cx, "Describe your image...")
                .multiline(true)
                .max_len(Some(MAX_DESCRIPTION_CHARS))
                .min_height(size::COMPOSE_BODY())
                .padding(space::MD())
                .with_text(text.to_owned())
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        cx.new(|cx| {
            let observe = cx.observe(&input, |_, _, cx| cx.notify());
            let events = cx.subscribe(&input, |_, _, event, cx| {
                if matches!(event, InputEvent::Escape) {
                    super::dismiss_alt(cx);
                }
            });
            Self {
                tray,
                input,
                preview: photo.preview.clone(),
                close_focus: cx.focus_handle(),
                save_focus: cx.focus_handle(),
                _observe_input: observe,
                _input_events: events,
            }
        })
    }

    fn finish(&self, save: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(tray) = self.tray.upgrade() {
            let change = save.then(|| self.input.read(cx).text().to_owned());
            tray.update(cx, |tray, cx| tray.close_alt(change.as_deref(), window, cx));
        }
    }

    /// Cycle Close, the Description editor and Save, wrapping at both ends.
    pub(super) fn focus_step(
        &self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let current = if self.close_focus.is_focused(window) {
            EditorStop::Close
        } else if self.save_focus.is_focused(window) {
            EditorStop::Save
        } else {
            EditorStop::Description
        };
        match current.step(forward) {
            EditorStop::Description => {
                self.input.update(cx, |input, cx| input.focus(window, cx));
            }
            EditorStop::Close => window.focus(&self.close_focus, cx),
            EditorStop::Save => window.focus(&self.save_focus, cx),
        }
        cx.notify();
    }

    fn header(&self, pal: Pal, window: &Window, cx: &Context<'_, Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(space::SM())
            .px(space::LG())
            .py(space::SM())
            .border_b_1()
            .border_color(pal.divider)
            .child(self.header_button(false, pal, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .with_text(type_scale::SHEET_TITLE())
                    .font_weight(weight::BOLD)
                    .child("Edit image description"),
            )
            .child(self.header_button(true, pal, window, cx))
    }

    fn header_button(
        &self,
        save: bool,
        pal: Pal,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let focus = if save {
            &self.save_focus
        } else {
            &self.close_focus
        };
        let item = div()
            .id(if save {
                "save-photo-description"
            } else {
                "close-photo-description"
            })
            .h(size::BUTTON())
            .min_w(size::BUTTON())
            .rounded_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_click(cx.listener(move |sheet, _, window, cx| sheet.finish(save, window, cx)))
            .on_key_down(
                cx.listener(move |sheet, event: &gpui::KeyDownEvent, window, cx| {
                    if activates(&event.keystroke.key) {
                        cx.stop_propagation();
                        sheet.finish(save, window, cx);
                    }
                }),
            );
        let item = if save {
            item.bg(pal.inverted)
                .text_color(pal.bg)
                .hover(|style| style.bg(pal.inverted_hover))
                .px(space::LG())
                .with_text(type_scale::BODY())
                .font_weight(weight::BOLD)
                .child("Save")
        } else {
            item.hover(|style| style.bg(pal.hover)).child(icon_el(
                Icon::Close,
                pal.fg,
                tokens::icon::ACTION(),
            ))
        };
        track_focus_ring(item, Some(focus), window, pal)
    }

    fn description(&self, pal: Pal, cx: &Context<'_, Self>) -> impl IntoElement {
        let used = self.input.read(cx).char_count();
        div()
            .id("photo-description-content")
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll()
            .p(space::LG())
            .gap(space::SM())
            .with_text(type_scale::BODY())
            .when_some(self.preview.clone(), |el, preview| {
                el.child(
                    img(ImageSource::Render(preview))
                        .w_full()
                        .h(size::COMPOSE_MEDIA_SINGLE())
                        .rounded(radius::MEDIA())
                        .bg(pal.bg_tertiary)
                        .object_fit(ObjectFit::Contain),
                )
            })
            .child(div().font_weight(weight::BOLD).child("Description"))
            .child(
                div()
                    .text_color(pal.fg_secondary)
                    .child("Describe the image for people who can’t see it."),
            )
            .child(
                div()
                    .border_1()
                    .border_color(pal.border)
                    .rounded(radius::MD())
                    .child(self.input.clone()),
            )
            .child(
                div()
                    .self_end()
                    .text_color(pal.fg_secondary)
                    .with_text(type_scale::CAPTION())
                    .child(format!("{used} / {MAX_DESCRIPTION_CHARS}")),
            )
    }
}

impl Render for AltSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        let narrow = window.viewport_size().width < size::MODAL();
        let sheet = div()
            .id("photo-description-sheet")
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(pal.bg)
            .max_h_full()
            .when(narrow, Styled::size_full)
            .when(!narrow, |el| el.w(size::MODAL()).rounded(radius::MODAL()))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(self.header(pal, window, cx))
            .child(self.description(pal, cx));
        div()
            .id("photo-description-scrim")
            .absolute()
            .inset_0()
            .bg(pal.modal_scrim)
            .flex()
            .items_center()
            .justify_center()
            .when(!narrow, |el| el.p(space::LG()))
            .on_click(cx.listener(|sheet, _, window, cx| sheet.finish(false, window, cx)))
            .child(sheet)
    }
}

/// The ALT chip on one photo; it remains a button after text has been saved.
pub(super) fn badge(
    photo: &Attachment,
    focus: &FocusHandle,
    pal: Pal,
    window: &Window,
    cx: &Context<'_, ComposeMedia>,
) -> AnyElement {
    let key = photo.key;
    let button = div()
        .id(("photo-alt", key))
        .rounded(radius::SM())
        .px(space::SM())
        .py(space::XXS())
        .bg(color::MEDIA_DISC)
        .text_color(color::ON_ACCENT)
        .with_text(type_scale::CAPTION())
        .font_weight(weight::BOLD)
        .cursor_pointer()
        .hover(|style| style.bg(color::MEDIA_DISC_HOVER))
        .child(if photo.alt_text.is_some() {
            "ALT"
        } else {
            "+ ALT"
        })
        .on_click(cx.listener(move |tray, _, window, cx| tray.open_alt(key, None, window, cx)))
        .on_key_down(
            cx.listener(move |tray, event: &gpui::KeyDownEvent, window, cx| {
                if activates(&event.keystroke.key) {
                    cx.stop_propagation();
                    tray.open_alt(key, None, window, cx);
                }
            }),
        );
    div()
        .absolute()
        .bottom(space::SM())
        .left(space::SM())
        .child(track_focus_ring(button, Some(focus), window, pal))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_wraps_in_both_directions_inside_the_alt_editor() {
        use EditorStop::{Close, Description, Save};

        for (start, next) in [(Close, Description), (Description, Save), (Save, Close)] {
            assert_eq!(start.step(true), next);
            assert_eq!(next.step(false), start);
        }
    }

    #[test]
    fn saved_photo_descriptions_keep_line_breaks_and_cap_unicode_characters() {
        assert_eq!(saved_description(" \n "), None);
        assert_eq!(
            saved_description("sky\nwater").as_deref(),
            Some("sky\nwater")
        );
        let description = "🌤".repeat(MAX_DESCRIPTION_CHARS + 1);
        let saved = saved_description(&description).unwrap();
        assert_eq!(saved.chars().count(), MAX_DESCRIPTION_CHARS);
        assert!(description.starts_with(&saved));
    }
}
