//! The Explore settings page: the pane every way it is reached at a compact
//! width, as a routed page with a back arrow (x-web shows the same full-page
//! shape on mobile; ref-settings-explore-480.png).
//!
//! On a desktop window the gear opens the shell's dialog instead
//! (`shell::explore_settings_sheet`), which hosts the same pane entity.

use std::rc::Rc;

use gpui::{Context, Entity, Render, Window, div, prelude::*};

use crate::ui::components::ClickHandler;
use crate::ui::components::header::header;
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::explore_settings_pane::ExploreSettingsPane;
use crate::ui::theme;

/// The routed Explore settings page.
pub struct ExploreSettingsPage {
    pane: Entity<ExploreSettingsPane>,
}

impl ExploreSettingsPage {
    /// Builds the page around a fresh pane, which starts its settings read.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            pane: cx.new(ExploreSettingsPane::new),
        }
    }
}

impl Render for ExploreSettingsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        let back: ClickHandler = Rc::new(|_, cx| nav::navigate(cx, Route::Back));
        let header = header(
            "explore-settings-header",
            "Explore settings",
            None,
            Some(back),
            None,
            pal,
        );
        let body = div()
            .id("explore-settings-page")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(self.pane.clone())
            .into_any_element();
        common::page(pal, header, body)
    }
}
