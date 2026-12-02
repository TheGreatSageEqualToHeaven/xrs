//! The 56px accent compose FAB for the narrow (Android-style) layout.

use super::ClickHandler;
use crate::ui::theme::Pal;
use crate::ui::tokens::{color, size};
use gpui::{AnyElement, ElementId, div, prelude::*};

/// Render the floating compose button: accent circle, feather glyph, hover
/// to the accent-hover colour.
pub fn compose_fab(id: impl Into<ElementId>, on_compose: ClickHandler, pal: Pal) -> AnyElement {
    div()
        .id(id)
        .size(size::FAB())
        .rounded_full()
        .bg(pal.accent)
        // x-web frames the mobile button with two soft layers rather than the
        // stock material elevation: a light slate glow in the light theme and
        // a grey one over the dark page (see `tokens::shadow::fab`).
        .shadow(crate::ui::tokens::shadow::fab(pal.is_dark()))
        .flex()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(pal.accent_hover))
        .on_click(move |_, window, app| on_compose(window, app))
        .child(crate::ui::icons::icon_el(
            crate::ui::icons::Icon::ComposeFeather,
            color::ON_ACCENT,
            crate::ui::tokens::icon::FAB(),
        ))
        .into_any_element()
}
