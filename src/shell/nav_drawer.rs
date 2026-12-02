//! The phone layout's navigation drawer.
//!
//! Below x-web's mobile cutover the left rail is gone, so the avatar in the top
//! bar opens this panel instead: the same eleven destinations the rail carries,
//! as a list, with the current page marked. The account switcher is
//! deliberately not part of it.
//!
//! The open flag is process-wide so the top bar, the shell and the drawer's
//! rows can all read it without threading an entity through the compact shell.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{
    IntoElement, ParentElement, Styled, div,
    prelude::{InteractiveElement, StatefulInteractiveElement},
};

use crate::{
    shell::rail,
    ui::nav::Route,
    ui::theme::Pal,
    ui::tokens::{self, WithTextStyle},
};

/// Rows keep the rail's height so both navigations feel the same.
const ROW_HEIGHT: f32 = 50.0;

static OPEN: AtomicBool = AtomicBool::new(false);

/// Screenshot aid: `XRS_DRAWER_OPEN` starts the drawer open, so a capture can
/// show it without a click. Read once at startup, never again.
pub fn install() {
    if forced_open(crate::dev_aid::aid("XRS_DRAWER_OPEN").as_deref()) {
        OPEN.store(true, Ordering::Relaxed);
    }
}

/// Whether the aid asked for an open drawer.
fn forced_open(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|value| value != "0" && !value.is_empty())
}

/// Whether the drawer is on screen.
pub fn is_open() -> bool {
    OPEN.load(Ordering::Relaxed)
}

/// Opens or closes the drawer and returns the new state.
pub fn toggle() -> bool {
    !OPEN.fetch_xor(true, Ordering::Relaxed)
}

/// Closes the drawer (a row was picked, or Escape).
pub fn close() {
    OPEN.store(false, Ordering::Relaxed);
}

/// The drawer's panel: a full-height column of the rail's destinations over the
/// page. Rows navigate and close the panel; the current page keeps its filled
/// glyph and the accent colour.
pub fn panel(route: &Route, pal: Pal) -> impl IntoElement {
    let mut rows = Vec::new();
    for (label, icon, selected_icon, destination) in rail::drawer_destinations() {
        let selected = destination == *route;
        let glyph = if selected { selected_icon } else { icon };
        let colour = if selected { pal.accent } else { pal.fg };
        let target = destination.clone();
        rows.push(
            div()
                .id(label)
                .h(gpui::px(ROW_HEIGHT))
                .px(tokens::space::LG())
                .flex()
                .items_center()
                .gap(tokens::space::LG())
                .cursor_pointer()
                .hover(move |style| style.bg(pal.hover))
                .on_click(move |_, _, cx| {
                    close();
                    crate::ui::nav::navigate(cx, target.clone());
                })
                .child(crate::ui::icons::icon_el(glyph, colour, tokens::icon::SM()))
                .child(
                    div()
                        .with_text(tokens::type_scale::TITLE())
                        .text_color(colour)
                        .child(label),
                )
                .into_any_element(),
        );
    }
    div()
        .id("nav-drawer")
        .absolute()
        .left_0()
        .top_0()
        .bottom_0()
        .w(tokens::breakpoint::COMPACT_DRAWER)
        .bg(pal.bg)
        .border_r_1()
        .border_color(pal.divider)
        .flex()
        .flex_col()
        .pt(tokens::size::COMPACT_HEADER())
        .overflow_hidden()
        .children(rows)
}

#[cfg(test)]
mod tests {
    use super::forced_open;
    use std::ffi::OsStr;

    #[test]
    fn the_aid_opens_the_drawer_unless_it_is_empty_or_zero() {
        assert!(forced_open(Some(OsStr::new("1"))));
        assert!(forced_open(Some(OsStr::new("yes"))));
        assert!(!forced_open(Some(OsStr::new("0"))));
        assert!(!forced_open(Some(OsStr::new(""))));
        assert!(!forced_open(None));
    }
}
