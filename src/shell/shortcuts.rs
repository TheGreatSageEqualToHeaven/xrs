//! Keyboard-shortcut help: the "?" sheet that lists every shell binding.
//!
//! x-web opens this sheet from "?" and lists its bindings in groups; the rows
//! here mirror the bindings registered in the shell actions module, so a new
//! binding is one row away from being discoverable. Like the confirm dialog it draws a scrim over the page, and
//! Escape, the close button or a click outside dismisses it.

use crate::ui::{
    icons::{Icon, icon_el},
    theme::{self, Pal},
    tokens::{self, WithTextStyle},
};
use gpui::{AnyElement, App, Context, Entity, Global, Render, Window, div, prelude::*};

/// One binding: the keys to press and what they do.
struct Shortcut {
    keys: &'static str,
    label: &'static str,
}

/// The sheet's rows, taken from the shell's binding table so the two cannot
/// drift: `actions::SHEET` is the single source of truth.
fn groups() -> Vec<(&'static str, Vec<Shortcut>)> {
    use crate::shell::actions::{SHEET, SheetGroup};

    SheetGroup::ALL
        .into_iter()
        .map(|group| {
            let rows = SHEET
                .iter()
                .filter(|row| row.group == group)
                .map(|row| Shortcut {
                    keys: row.keys,
                    label: row.label,
                })
                .collect();
            (group.label(), rows)
        })
        .collect()
}

/// The rows the sheet prints, flattened, so a test can compare them with the
/// binding table.
#[cfg(test)]
pub(crate) fn sheet_rows() -> Vec<(&'static str, &'static str)> {
    groups()
        .into_iter()
        .flat_map(|(_, rows)| rows.into_iter().map(|row| (row.keys, row.label)))
        .collect()
}

/// The help overlay; installed once by the shell.
#[derive(Default)]
pub struct Shortcuts {
    open: bool,
}

impl Shortcuts {
    /// A closed sheet, or the open one a screenshot run asks for
    /// (`XRS_SHORTCUTS=1`).
    pub fn new() -> Self {
        Self {
            open: crate::dev_aid::value("XRS_SHORTCUTS").is_some_and(|value| value.trim() == "1"),
        }
    }
}

impl Render for Shortcuts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let pal = theme::pal(cx);
        div()
            .id("shortcuts-scrim")
            .absolute()
            .inset_0()
            .bg(tokens::color::SCRIM)
            .flex()
            .items_center()
            .justify_center()
            // Clicking the scrim closes the sheet, like x-web's modal backdrop.
            .on_click(cx.listener(|this: &mut Self, _, _, cx| {
                this.open = false;
                cx.notify();
            }))
            .child(sheet(pal, window, cx))
            .into_any_element()
    }
}

/// The 600px sheet: a title row and the grouped bindings.
fn sheet(pal: Pal, window: &Window, cx: &mut Context<'_, Shortcuts>) -> AnyElement {
    // A capped sheet with scrolling rows, like x-web's modal on a short window.
    let height_cap = window.viewport_size().height - tokens::space::XXXL() * 2.0;
    let height = tokens::size::SHORTCUTS_SHEET().min(height_cap);
    let card = div()
        .id("shortcuts-card")
        .w(tokens::size::MODAL())
        .h(height)
        .overflow_hidden()
        .flex()
        .flex_col()
        .rounded(tokens::radius::MODAL())
        .bg(pal.bg)
        .border_1()
        .border_color(pal.card_border().unwrap_or(pal.border))
        // The card swallows clicks so reading it never dismisses it.
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(title_row(pal, cx));
    // The rows scroll, so a short window clips nothing (x-web's sheet scrolls
    // the same way).
    let mut body = div()
        .id("shortcuts-rows")
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_y_scroll();
    for (group, shortcuts) in groups() {
        body = body
            .child(
                // x-web's group heading is a 48px block of primary-coloured
                // 15px bold text: 12 above the line and 16 below it (live
                // /i/keyboard_shortcuts rows sit 48 apart at their headings).
                div()
                    .w_full()
                    .px(tokens::space::LG())
                    .pt(tokens::space::MD())
                    .pb(tokens::space::LG())
                    .with_text(tokens::type_scale::BODY())
                    .font_weight(tokens::weight::BOLD)
                    .text_color(pal.fg)
                    .child(group),
            )
            .children(shortcuts.iter().map(|shortcut| row(shortcut, pal)));
    }
    card.child(body.child(div().h(tokens::space::LG())))
        .into_any_element()
}

/// The sheet's header: the title and the close button.
fn title_row(pal: Pal, cx: &mut Context<'_, Shortcuts>) -> AnyElement {
    let close = |this: &mut Shortcuts,
                 _: &gpui::ClickEvent,
                 _: &mut Window,
                 cx: &mut Context<'_, Shortcuts>| {
        this.open = false;
        cx.notify();
    };
    div()
        .w_full()
        .h(tokens::size::HEADER())
        .flex_none()
        .flex()
        .items_center()
        .gap(tokens::space::XL())
        .px(tokens::space::LG())
        .child(
            div()
                .id("shortcuts-close")
                .size(tokens::size::BUTTON())
                .flex_none()
                .rounded(tokens::radius::PILL())
                .flex()
                .items_center()
                .justify_center()
                .hover(move |style| style.bg(pal.hover))
                .on_click(cx.listener(close))
                .child(icon_el(Icon::Close, pal.fg, tokens::icon::SM())),
        )
        .child(
            div()
                .with_text(tokens::type_scale::TITLE())
                .font_weight(tokens::weight::HEAVY)
                .child("Keyboard shortcuts"),
        )
        .into_any_element()
}

/// One binding: its description and the keys, right-aligned like x-web.
fn row(shortcut: &Shortcut, pal: Pal) -> AnyElement {
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(tokens::space::LG())
        .px(tokens::space::LG())
        // x-web's rows sit on a 28px pitch: a 24px line with 4 above and
        // below (live rows at 158.5, 186.5, 214.5 ...).
        .py(tokens::space::XS())
        .child(
            div()
                .min_w_0()
                .truncate()
                .with_text(tokens::type_scale::BODY())
                .child(shortcut.label),
        )
        .child(key_caps(shortcut.keys, pal))
        .into_any_element()
}

/// The key caps: each key in its own bordered cap.
fn key_caps(keys: &'static str, pal: Pal) -> AnyElement {
    let mut caps = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(tokens::space::XXS());
    for key in keys.split(' ') {
        if key == "+" {
            caps = caps.child(
                div()
                    .with_text(tokens::type_scale::CAPTION())
                    .text_color(pal.fg_secondary)
                    .child("+"),
            );
        } else {
            caps = caps.child(
                div()
                    .px(tokens::space::XS())
                    .h(tokens::space::XXL())
                    .flex()
                    .items_center()
                    .rounded(tokens::radius::SM())
                    .bg(pal.bg_tertiary)
                    .border_1()
                    .border_color(pal.border)
                    .with_text(tokens::type_scale::CAPTION())
                    .font_weight(tokens::weight::MEDIUM)
                    .child(key.to_owned()),
            );
        }
    }
    caps.into_any_element()
}

/// Global handle to the sheet, installed by the shell.
pub struct ShortcutsHandle(pub Entity<Shortcuts>);

impl Global for ShortcutsHandle {}

/// Opens the sheet.
pub fn open(cx: &mut App) {
    let Some(sheet) = cx
        .try_global::<ShortcutsHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    sheet.update(cx, |sheet, cx| {
        sheet.open = true;
        cx.notify();
    });
}

/// Closes the sheet if it is open; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(sheet) = cx
        .try_global::<ShortcutsHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if !sheet.read(cx).open {
        return false;
    }
    sheet.update(cx, |sheet, cx| {
        sheet.open = false;
        cx.notify();
    });
    true
}
