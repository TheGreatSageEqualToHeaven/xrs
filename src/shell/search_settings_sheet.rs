//! The Search settings dialog: x-web opens the two safe-search switches as a
//! 600x650 card on the modal scrim at desktop widths, and as a full page with
//! a back arrow below that (the 2026 probe shows the page at 686 and the card
//! at 690, so the switch sits at 688).
//!
//! The pane (`SearchSettingsPane`) owns the read and the writes; this entity
//! owns the open state and the frame. Escape closes it through the shell's
//! dismiss chain.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Global, Render, Window, div, prelude::*,
};

use crate::ui::components::ClickHandler;
use crate::ui::components::settings_dialog::settings_dialog;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::pages::search::SearchSettingsPane;
use crate::ui::theme;
use crate::ui::tokens::{
    WithTextStyle, breakpoint, icon as icon_size, radius, size, space, type_scale, weight,
};

/// The Search settings dialog; installed once by the shell.
pub struct SearchSettingsSheet {
    open: bool,
    pane: Entity<SearchSettingsPane>,
    focus: FocusHandle,
}

impl SearchSettingsSheet {
    /// A closed dialog holding one pane entity.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            open: false,
            pane: cx.new(SearchSettingsPane::new),
            focus: cx.focus_handle(),
        }
    }

    /// Hides the dialog.
    fn close(&mut self, cx: &mut Context<'_, Self>) {
        self.open = false;
        cx.notify();
    }

    /// The pane, sized to fill whichever frame it is drawn in.
    fn body(&self) -> AnyElement {
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.pane.clone())
            .into_any_element()
    }
}

impl Render for SearchSettingsSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let pal = theme::pal(cx);
        let close = close_handler(cx);
        if window.viewport_size().width >= breakpoint::SETTINGS_DIALOG {
            return settings_dialog(
                pal,
                theme::kind(cx),
                "Search settings",
                &self.focus,
                close,
                self.body(),
            );
        }
        // Below the compact breakpoint x-web draws the pane as a page.
        let back: ClickHandler = Rc::clone(&close);
        div()
            .id("search-settings-page")
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .bg(pal.bg)
            .text_color(pal.fg)
            .track_focus(&self.focus)
            .child(page_head(pal, back))
            .child(self.body())
            .into_any_element()
    }
}

/// The page's 53px head: x-web's back glyph in the same 56px slot the dialog
/// uses, then the 17/24 bold title at the card's 72nd pixel. The page draws
/// no hairline under it (fresh 480 probe: the bar's fill ends and the rows
/// begin with no divider).
fn page_head(pal: theme::Pal, on_back: ClickHandler) -> AnyElement {
    div()
        .id("search-settings-header")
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
                        .id("search-settings-back")
                        .size(size::BUTTON())
                        .ml(-space::SM())
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(radius::PILL())
                        .cursor_pointer()
                        .hover(move |style| style.bg(pal.hover))
                        .on_click(move |_, window, cx| on_back(window, cx))
                        .child(icon_el(Icon::ArrowLeft, pal.fg, icon_size::SM())),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .with_text(type_scale::PAGE_TITLE_COMPACT())
                .font_weight(weight::BOLD)
                .child("Search settings"),
        )
        .into_any_element()
}

/// A handler that closes the dialog.
fn close_handler(cx: &Context<'_, SearchSettingsSheet>) -> ClickHandler {
    let weak = cx.entity().downgrade();
    Rc::new(move |_, cx| {
        if let Some(sheet) = weak.upgrade() {
            sheet.update(cx, SearchSettingsSheet::close);
        }
    })
}

/// Global handle to the dialog entity, installed by the shell.
pub struct SearchSettingsSheetHandle(pub Entity<SearchSettingsSheet>);

impl Global for SearchSettingsSheetHandle {}

/// Opens the dialog; a no-op before the shell installs it.
///
/// The state is set without a window update: a screenshot run opens it before
/// the window's first frame, and a window update at that point runs nothing.
pub fn open(cx: &mut App) {
    let Some(sheet) = cx
        .try_global::<SearchSettingsSheetHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    sheet.update(cx, |sheet, cx| {
        sheet.open = true;
        sheet.pane.update(cx, SearchSettingsPane::reload);
        cx.notify();
    });
    if let Some(window) = cx.active_window() {
        drop(window.update(cx, |_, window, cx| {
            sheet.update(cx, |sheet, cx| {
                sheet.focus.focus(window, cx);
                cx.notify();
            });
        }));
    }
}

/// Closes the dialog if it is up; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(sheet) = cx
        .try_global::<SearchSettingsSheetHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if !sheet.read(cx).open {
        return false;
    }
    sheet.update(cx, SearchSettingsSheet::close);
    true
}
