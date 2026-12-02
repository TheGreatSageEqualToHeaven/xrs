//! The Explore settings dialog: x-web opens the pane as a 598x655 card on the
//! modal scrim at desktop widths (ref-settings-explore-1280.png), and the gear
//! on the Explore header opens this rather than navigating.
//!
//! The pane itself is shared with the routed page (`Route::ExploreSettings`,
//! which stays for compact windows and screenshot runs); this entity only owns
//! the dialog's open state, its focus handle and the close handler. Escape
//! closes it through the shell's dismiss chain.

use std::rc::Rc;

use gpui::{App, Context, Entity, FocusHandle, Global, Render, Window, div, prelude::*};

use crate::ui::components::ClickHandler;
use crate::ui::components::settings_dialog::settings_dialog;
use crate::ui::pages::explore_settings_pane::ExploreSettingsPane;
use crate::ui::theme;

/// The Explore settings dialog; installed once by the shell.
pub struct ExploreSettingsSheet {
    open: bool,
    /// The pane the dialog shows, shared with the routed page's shape.
    pane: Entity<ExploreSettingsPane>,
    /// Claimed while the dialog is up, so Escape reaches the dismiss chain.
    focus: FocusHandle,
}

impl ExploreSettingsSheet {
    /// A closed dialog holding one pane entity.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            open: false,
            pane: cx.new(ExploreSettingsPane::new),
            focus: cx.focus_handle(),
        }
    }

    /// Hides the dialog.
    fn close(&mut self, cx: &mut Context<'_, Self>) {
        self.open = false;
        cx.notify();
    }
}

impl Render for ExploreSettingsSheet {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let pal = theme::pal(cx);
        let close = close_handler(cx);
        settings_dialog(
            pal,
            theme::kind(cx),
            "Explore settings",
            &self.focus,
            close,
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(self.pane.clone())
                .into_any_element(),
        )
    }
}

/// A handler that closes the dialog.
fn close_handler(cx: &Context<'_, ExploreSettingsSheet>) -> ClickHandler {
    let weak = cx.entity().downgrade();
    Rc::new(move |_, cx| {
        if let Some(sheet) = weak.upgrade() {
            sheet.update(cx, ExploreSettingsSheet::close);
        }
    })
}

/// Global handle to the dialog entity, installed by the shell.
pub struct ExploreSettingsSheetHandle(pub Entity<ExploreSettingsSheet>);

impl Global for ExploreSettingsSheetHandle {}

/// Opens the dialog; a no-op before the shell installs it.
///
/// The state is set without a window update: a screenshot run opens it before
/// the window's first frame, and a window update at that point runs nothing.
pub fn open(cx: &mut App) {
    let Some(sheet) = cx
        .try_global::<ExploreSettingsSheetHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    sheet.update(cx, |sheet, cx| {
        sheet.open = true;
        sheet.pane.update(cx, ExploreSettingsPane::reload);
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
        .try_global::<ExploreSettingsSheetHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if !sheet.read(cx).open {
        return false;
    }
    sheet.update(cx, ExploreSettingsSheet::close);
    true
}
