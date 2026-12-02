//! x-web's "Professional Categories" sheet.
//!
//! The profile meta row's category ("Software Application") is a button on
//! x.com: it opens a centred card with a 26/32 title, x-web's own sentence
//! ("Categories are self-selected and not assigned, verified, or endorsed by
//! X.") with "Learn more." inline, and a 400x52 "Got it" pill. Measured on the
//! live page at 1280: card 600x228 at x 340..940, content 400 wide, padding
//! 32/100, title ink at 372, body 408..448, the pill 480..532.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, ElementId, FocusHandle, Global, KeyBinding, Render, Window, actions,
    div, prelude::*,
};

use crate::ui::components::Claim;
use crate::ui::components::post::PostAction;
use crate::ui::components::rich_text::{RichLink, nav_handler, rich_text_prepared};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle, radius, space, type_scale, weight};

/// x-web's sentence for the sheet, and the article its "Learn more." opens.
pub(crate) const CATEGORY_SENTENCE: &str =
    "Categories are self-selected and not assigned, verified, or endorsed by X.";
pub(crate) const CATEGORY_LEARN_MORE: &str = "Learn more.";
pub(crate) const CATEGORY_HELP_URL: &str = "https://help.x.com/rules-and-policies/profile-labels";

/// The key context the sheet owns while its pill holds focus.
const KEY_CONTEXT: &str = "category_sheet";

/// The sheet's one stop: its "Got it" pill.
pub(crate) const STOP_GOT_IT: isize = 710;

actions!(
    category_sheet,
    [
        /// Tab and Shift-Tab stay in the sheet; x-web traps focus in its
        /// dialogs (`withFocusTrapView`), and `traps_tab` is the rule.
        TrapTabFocus,
        /// Escape, pressed anywhere the sheet has focus.
        DismissSheet
    ]
);

/// What a key does in the sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SheetKey {
    /// Escape closes the sheet and hands the keyboard back to its opener.
    Dismiss,
    /// Tab stays on the pill, so the page behind never takes it.
    Trap,
}

/// The sheet's own keys; every other key belongs to someone else.
fn sheet_key(key: &str) -> Option<SheetKey> {
    match key {
        "escape" => Some(SheetKey::Dismiss),
        _ if crate::ui::components::traps_tab(key) => Some(SheetKey::Trap),
        _ => None,
    }
}

/// Whether the sheet is open.
pub struct CategorySheet {
    open: bool,
    /// The "Got it" pill, which takes focus when the sheet opens.
    got_it_focus: FocusHandle,
    /// The stop that had focus when the sheet opened; closing hands the
    /// keyboard back to it.
    return_focus: Option<FocusHandle>,
    /// Set when the sheet opens: the next frame captures the opener and
    /// focuses the pill.
    wants_focus: bool,
}

impl CategorySheet {
    /// A closed sheet.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            open: false,
            got_it_focus: crate::ui::focus::handle(cx, "category-sheet-got-it", STOP_GOT_IT),
            return_focus: None,
            wants_focus: false,
        }
    }

    /// Closes the sheet and hands the keyboard back to its opener; a sheet
    /// opened by the pointer has none, so focus clears.
    fn close(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.open = false;
        if let Some(focus) = self.return_focus.take() {
            focus.focus(window, cx);
        } else if self.got_it_focus.is_focused(window) {
            window.blur(cx);
        }
        cx.notify();
    }
}

/// Global handle to the sheet's entity, installed by the shell.
pub struct CategoryHandle(pub gpui::Entity<CategorySheet>);

impl Global for CategoryHandle {}

/// Opens the sheet (the category button's click).
pub fn open(cx: &mut App) {
    let Some(sheet) = cx.try_global::<CategoryHandle>().map(|h| h.0.clone()) else {
        return;
    };
    sheet.update(cx, |sheet, cx| {
        sheet.open = true;
        sheet.wants_focus = true;
        cx.notify();
    });
}

/// Closes the sheet if it is open; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(sheet) = cx.try_global::<CategoryHandle>().map(|h| h.0.clone()) else {
        return false;
    };
    if !sheet.read(cx).open {
        return false;
    }
    // Escape is a plain close: the action behind the sheet has already run.
    if let Some(window) = cx.active_window() {
        drop(window.update(cx, |_, window, cx| {
            sheet.update(cx, |sheet, cx| sheet.close(window, cx));
        }));
    } else {
        sheet.update(cx, |sheet, cx| {
            sheet.open = false;
            cx.notify();
        });
    }
    true
}

/// Registers the sheet's keys; they fire while its pill holds focus, because
/// the card carries the sheet's key context above it.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", TrapTabFocus, Some(KEY_CONTEXT)),
        KeyBinding::new("shift-tab", TrapTabFocus, Some(KEY_CONTEXT)),
        KeyBinding::new("escape", DismissSheet, Some(KEY_CONTEXT)),
    ]);
}

impl Render for CategorySheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        // The frame after the sheet opens captures its opener (which still
        // holds the keyboard) and moves to the "Got it" pill, as x-web's
        // dialog does.
        if self.wants_focus {
            self.wants_focus = false;
            self.return_focus = window
                .focused(cx)
                .filter(|focus| *focus != self.got_it_focus);
            self.got_it_focus.focus(window, cx);
        }
        let pal = theme::pal(cx);
        let close = close_handler(cx);
        let catcher = Rc::clone(&close);
        div()
            .id("category-sheet-scrim")
            .absolute()
            .inset_0()
            // x-web veils the page and closes on a click outside the card.
            .bg(pal.modal_scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_click(move |_, window, cx| catcher(window, cx))
            .child(card(pal, close, &self.got_it_focus, window, cx))
            .into_any_element()
    }
}

/// A handler that closes the sheet.
fn close_handler(cx: &Context<'_, CategorySheet>) -> crate::ui::components::ClickHandler {
    let weak = cx.entity().downgrade();
    Rc::new(move |window, cx| {
        if let Some(sheet) = weak.upgrade() {
            sheet.update(cx, |sheet, cx| sheet.close(window, cx));
        }
    })
}

/// The card: the title, x-web's sentence with its inline link, and the pill.
///
/// The card carries the sheet's key context, so Tab and Escape reach the
/// sheet's bindings while the pill holds focus.
fn card(
    pal: Pal,
    close: crate::ui::components::ClickHandler,
    got_it_focus: &FocusHandle,
    window: &Window,
    cx: &Context<'_, CategorySheet>,
) -> AnyElement {
    let title = div()
        .with_text(type_scale::SHEET_TITLE())
        .font_weight(weight::HEAVY)
        .child("Professional Categories");
    let body = div()
        .w_full()
        .with_text(type_scale::BODY())
        .text_color(pal.fg_secondary)
        .child(body_with_link(pal));
    let got_it = div()
        .id("category-sheet-got-it")
        .w_full()
        .h(tokens::size::CATEGORY_BUTTON())
        .rounded_full()
        // x-web's secondary pill is the same light grey in every theme, with
        // the near-black label.
        .bg(tokens::color::PROMO_CTA)
        .text_color(tokens::color::BUTTON_ON_LIGHT)
        .flex()
        .items_center()
        .justify_center()
        .with_text(type_scale::BODY())
        .font_weight(weight::BOLD)
        .cursor_pointer()
        .on_click(move |_, window, cx| close(window, cx))
        .on_key_down(
            cx.listener(|sheet, event: &gpui::KeyDownEvent, window, cx| {
                match sheet_key(event.keystroke.key.as_str()) {
                    Some(SheetKey::Dismiss) => sheet.close(window, cx),
                    Some(SheetKey::Trap) => cx.stop_propagation(),
                    None => {}
                }
            }),
        )
        .child("Got it");
    div()
        .id("category-sheet")
        .key_context(KEY_CONTEXT)
        .on_action(|_: &TrapTabFocus, _, cx| cx.stop_propagation())
        .on_action(cx.listener(|sheet, _: &DismissSheet, window, cx| sheet.close(window, cx)))
        .w(tokens::size::CATEGORY_CARD())
        // The content column is 400 wide inside the 600px card: 100px of side
        // padding, x-web's 32px top and bottom.
        .px((tokens::size::CATEGORY_CARD() - tokens::size::CATEGORY_BODY()) * 0.5)
        .py(space::XXXL())
        .flex()
        .flex_col()
        .items_start()
        .gap(space::SM())
        .rounded(radius::MODAL())
        .bg(pal.bg)
        .shadow(shadow())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(title)
        .child(body)
        .child(
            div()
                .mt(space::XXXL())
                .w_full()
                .child(crate::ui::components::track_focus_ring(
                    got_it,
                    Some(got_it_focus),
                    window,
                    pal,
                )),
        )
        .into_any_element()
}

/// x.com's two-layer card shadow, the same one the menus and the badge card
/// use.
fn shadow() -> Vec<gpui::BoxShadow> {
    let color = tokens::shadow::MENU_COLOR.into();
    vec![
        gpui::BoxShadow::new(
            tokens::shadow::MENU_OFFSET(),
            tokens::shadow::MENU_OFFSET(),
            color,
        )
        .blur_radius(tokens::shadow::MENU_BLUR()),
        gpui::BoxShadow::new(
            tokens::shadow::MENU_OFFSET(),
            tokens::shadow::MENU_OFFSET(),
            color,
        )
        .blur_radius(tokens::shadow::MENU_CONTACT_BLUR())
        .spread_radius(tokens::shadow::MENU_CONTACT_SPREAD()),
    ]
}

/// The sentence with "Learn more." trailing it as a link in the same run.
fn body_with_link(pal: Pal) -> AnyElement {
    let mut text = String::from(CATEGORY_SENTENCE);
    text.push(' ');
    let start = text.len();
    text.push_str(CATEGORY_LEARN_MORE);
    let links = vec![RichLink {
        range: start..text.len(),
        action: PostAction::OpenUrl(String::from(CATEGORY_HELP_URL)),
    }];
    rich_text_prepared(
        ElementId::Name("category-sheet-body".into()),
        text.into(),
        Rc::from(links),
        pal,
        nav_handler(),
        Claim::new(),
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{CATEGORY_HELP_URL, CATEGORY_LEARN_MORE, CATEGORY_SENTENCE, SheetKey, sheet_key};

    #[test]
    fn escape_dismisses_and_tab_stays_in_the_sheet() {
        // Escape closes it and hands the keyboard back to the opener.
        assert_eq!(sheet_key("escape"), Some(SheetKey::Dismiss));
        // Tab (and Shift-Tab, the same key) stays on the pill; a menu or a
        // dialog traps it the same way.
        assert_eq!(sheet_key("tab"), Some(SheetKey::Trap));
        // Enter and Space are the pill's own, and everything else is not the
        // sheet's.
        for other in ["enter", "space", "up", "down", "home", "end", "a"] {
            assert_eq!(sheet_key(other), None, "{other} is not the sheet's");
        }
    }

    #[test]
    fn the_sheet_carries_x_webs_own_words_and_article() {
        assert_eq!(
            CATEGORY_SENTENCE,
            "Categories are self-selected and not assigned, verified, or endorsed by X."
        );
        assert_eq!(CATEGORY_LEARN_MORE, "Learn more.");
        // x-web's "Learn more." opens the same profile-labels article its badge
        // card links.
        assert_eq!(
            CATEGORY_HELP_URL,
            "https://help.x.com/rules-and-policies/profile-labels"
        );
    }
}
