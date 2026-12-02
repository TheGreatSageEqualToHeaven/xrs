//! The search page's overflow menu and its Search settings pane.
//!
//! x-web puts Advanced search and Search settings behind the header's ellipsis.
//! Below the sidebar breakpoint the discovery column is off screen, so the menu
//! also carries the Search filters entry the column's card normally draws.
//!
//! The settings pane has x-web's two switches, backed by the account's real
//! search safety settings: the pane reads them when it opens and each switch
//! writes its own field, so following searches are filtered by the account
//! itself the way they are on the web.

use gpui::{AnyElement, Context, div, prelude::*};

use crate::ui::components::ClickHandler;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::Pal;
use crate::ui::tokens::{
    self, WithTextStyle, icon as icon_size, radius, size, space, type_scale, weight,
};

use super::SearchPage;

/// The overflow menu under the ellipsis.
pub(super) fn menu(p: Pal, narrow: bool, cx: &mut Context<'_, SearchPage>) -> AnyElement {
    let mut rows: Vec<AnyElement> = Vec::new();
    if narrow {
        rows.push(menu_row(
            "search-menu-filters",
            "Search filters",
            Icon::Filter,
            p,
            cx.listener(|page, _, _, cx| {
                page.menu_open = false;
                page.filters_open = true;
                cx.notify();
            }),
        ));
    }
    rows.push(menu_row(
        "search-menu-settings",
        "Search settings",
        Icon::Settings,
        p,
        cx.listener(|page, _, _, cx| {
            page.menu_open = false;
            cx.notify();
            crate::shell::search_settings_sheet::open(cx);
        }),
    ));
    rows.push(menu_row(
        "search-menu-advanced",
        "Advanced search",
        Icon::Search,
        p,
        cx.listener(|page, _, _, cx| {
            page.menu_open = false;
            page.open_advanced(cx);
        }),
    ));
    let close: ClickHandler = {
        let weak = cx.entity().downgrade();
        std::rc::Rc::new(move |_, cx| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, |page, cx| {
                    page.menu_open = false;
                    cx.notify();
                });
            }
        })
    };
    let dismiss = std::rc::Rc::clone(&close);
    // A transparent full-page scrim closes the menu on any outside click; the
    // card itself paints above it and stops the click.
    div()
        .id("search-menu-scrim")
        .absolute()
        .inset_0()
        .on_click(move |_event, window, cx| dismiss(window, cx))
        .child(
            div()
                .id("search-menu")
                .absolute()
                // x-web hangs the menu from the ellipsis button's own top
                // (8.5) plus a hairline, and its items start at the card's
                // edge: no vertical padding, 187 wide.
                .top(space::SM() + space::XXS())
                .right(space::MD())
                .w(size::SEARCH_MENU())
                .rounded(radius::CARD())
                .bg(p.bg_secondary)
                .border_1()
                .border_color(p.border)
                .shadow(tokens::shadow::menu())
                .on_click(|_, _, cx| cx.stop_propagation())
                .children(rows),
        )
        .into_any_element()
}

/// One row of the overflow menu.
fn menu_row(
    id: &'static str,
    label: &str,
    icon: Icon,
    p: Pal,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .w_full()
        .flex()
        .items_center()
        .gap(space::MD())
        .px(space::LG())
        .py(space::SM())
        .min_h(size::BUTTON() + space::SM())
        // x-web's dropdown rows take the same two shared alphas as the
        // sidebar's More menu: 10% of the foreground under the pointer and
        // 20% while the press is held.
        .hover(move |style| style.bg(p.hover))
        .active(move |style| {
            style.bg(tokens::with_alpha(p.fg, tokens::alpha::PRESSED_WASH))
        })
        .on_click(on_click)
        .child(icon_el(icon, p.fg, icon_size::SM()))
        .child(
            div()
                .with_text(type_scale::BODY())
                .font_weight(weight::BOLD)
                .child(label.to_owned()),
        )
        .into_any_element()
}
