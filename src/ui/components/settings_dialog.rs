//! x-web's settings dialog frame: the modal scrim, a 600x650 card and the
//! close glyph with the dialog's title on its 53px head row.
//!
//! In the lights-out theme x-web paints the card on its raised menu grey
//! (rgb(20, 20, 20)) and lets the pane's list block paint the page black
//! inside it; light draws both white and Dim uses its card grey.
//!
//! Both settings panes use it at desktop widths (ref-settings-explore-1280.png,
//! ref-settings-search-1280.png); the panes' own bodies scroll under the head.
//! The scrim is the served mask colour (`Pal::modal_scrim`), a click on it and
//! the close glyph run the caller's dismiss, and Escape reaches it through the
//! shell's dismiss chain.

use gpui::{AnyElement, FocusHandle, div, prelude::*};

use crate::ui::components::ClickHandler;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme;
use crate::ui::theme::Pal;
use crate::ui::tokens::{
    self, WithTextStyle, icon as icon_size, radius, size, space, type_scale, weight,
};

/// The dialog around `body`: scrim, card, head row, body.
///
/// The card tracks `focus` so the shell's `Escape` binding reaches the
/// dismiss chain while the dialog is up: a focus handle no element tracks
/// leaves key events with no path to the root.
pub fn settings_dialog(
    pal: Pal,
    kind: theme::ThemeKind,
    title: &str,
    focus: &FocusHandle,
    on_close: ClickHandler,
    body: AnyElement,
) -> AnyElement {
    let dismiss = std::rc::Rc::clone(&on_close);
    // The card floats on x-web's raised surface, the one its menus use.
    let card = theme::menu_bg(kind);
    div()
        .id("settings-dialog-scrim")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .px(space::LG())
        .py(space::XXL())
        .bg(pal.modal_scrim)
        // A click outside the card closes the dialog, like x-web.
        .on_click(move |_, window, cx| dismiss(window, cx))
        .child(
            div()
                .id("settings-dialog")
                .track_focus(focus)
                .relative()
                .w(size::SETTINGS_DIALOG())
                .max_w_full()
                .h(size::SETTINGS_DIALOG_HEIGHT())
                .max_h_full()
                .flex()
                .flex_col()
                .rounded(radius::MODAL())
                .bg(card)
                .overflow_hidden()
                .text_color(pal.fg)
                .when(theme::high_contrast(), |el| {
                    el.border_1().border_color(pal.border)
                })
                .shadow(if theme::high_contrast() {
                    Vec::new()
                } else {
                    tokens::shadow::menu()
                })
                // The card claims the pointer so a click inside is not a click
                // on the scrim behind it.
                .occlude()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(head(pal, title, on_close))
                .child(body),
        )
        .into_any_element()
}

/// The card's head: the close glyph, then the dialog's title, on x-web's 53px
/// row with a 16px inset.
///
/// The glyph sits in a 56px slot whose left edge is the 16px inset; the 36px
/// button is centred on the 20px glyph, so it overhangs the slot by 8 and the
/// title begins at the card's 72nd pixel (fresh 1280 probe: icon 356..376,
/// button 348..384, title 412).
fn head(pal: Pal, title: &str, on_close: ClickHandler) -> AnyElement {
    div()
        .h(size::HEADER())
        .flex_shrink_0()
        .flex()
        .items_center()
        .px(space::LG())
        .child(
            div()
                .w(size::SETTINGS_CLOSE())
                .h_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .child(
                    div()
                        .id("settings-dialog-close")
                        .size(size::BUTTON())
                        .ml(-space::SM())
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(radius::PILL())
                        .cursor_pointer()
                        .hover(move |style| style.bg(pal.hover))
                        .on_click(move |_, window, cx| on_close(window, cx))
                        .child(icon_el(Icon::Close, pal.fg, icon_size::SM())),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .with_text(type_scale::TITLE())
                .font_weight(weight::BOLD)
                .child(title.to_owned()),
        )
        .into_any_element()
}
