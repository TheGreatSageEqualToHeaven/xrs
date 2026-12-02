//! The narrow search page's filter sheet.
//!
//! Below the sidebar breakpoint the discovery column's "Search filters" card
//! is not on screen, so the header carries a filter button that opens the same
//! gates as a sheet: the People and Location radios plus the advanced form.

use std::rc::Rc;

use gpui::{AnyElement, Context, div, prelude::*};

use crate::ui::components::ClickHandler;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::pages::search_filters::{
    LocationFilter, PeopleFilter, SearchFilters, filters, set_filters,
};
use crate::ui::theme::Pal;
use crate::ui::tokens::{
    self, WithTextStyle, icon as icon_size, radius, size, space, type_scale, weight,
};

use super::SearchPage;

/// The sheet: a centred card over the search page with the filter groups.
pub(super) fn filter_sheet(p: Pal, cx: &mut Context<'_, SearchPage>) -> AnyElement {
    let rows = filter_rows(filters(cx), p, cx);
    sheet(p, close_action(cx), rows)
}

/// The People and Location groups plus the advanced search link.
fn filter_rows(
    current: SearchFilters,
    p: Pal,
    cx: &mut Context<'_, SearchPage>,
) -> Vec<AnyElement> {
    let mut rows: Vec<AnyElement> = vec![group_title("People")];
    for (label, choice) in [
        ("From anyone", PeopleFilter::Anyone),
        ("People you follow", PeopleFilter::Following),
    ] {
        let selected = current.people == choice;
        rows.push(filter_row(
            label,
            selected,
            p,
            cx.listener(move |_, _, _, cx| {
                let next = SearchFilters {
                    people: choice,
                    ..filters(cx)
                };
                set_filters(cx, next);
                cx.notify();
            }),
        ));
    }
    rows.push(group_title("Location"));
    for (label, choice) in [
        ("Anywhere", LocationFilter::Anywhere),
        ("Near you", LocationFilter::Near),
    ] {
        let selected = current.location == choice;
        rows.push(filter_row(
            label,
            selected,
            p,
            cx.listener(move |_, _, _, cx| {
                let next = SearchFilters {
                    location: choice,
                    ..filters(cx)
                };
                set_filters(cx, next);
                cx.notify();
            }),
        ));
    }
    rows.push(
        div()
            .id("search-filter-advanced")
            .w_full()
            .py(space::SM())
            .with_text(type_scale::BODY())
            .text_color(p.accent)
            .hover(move |style| style.bg(p.hover))
            .on_click(cx.listener(|page, _, _, cx| page.open_advanced(cx)))
            .child("Advanced search")
            .into_any_element(),
    );
    rows
}

/// Closes the sheet and repaints the page.
fn close_action(cx: &mut Context<'_, SearchPage>) -> ClickHandler {
    let weak = cx.entity().downgrade();
    Rc::new(move |_, cx| {
        if let Some(page) = weak.upgrade() {
            page.update(cx, |page, cx| {
                page.filters_open = false;
                cx.notify();
            });
        }
    })
}

/// The scrim, the card and its title row.
fn sheet(p: Pal, close: ClickHandler, rows: Vec<AnyElement>) -> AnyElement {
    let dismiss = Rc::clone(&close);
    div()
        .id("search-filters-scrim")
        .absolute()
        .inset_0()
        .bg(tokens::color::SCRIM)
        .flex()
        .items_start()
        .justify_center()
        .pt(space::XL())
        .on_click(move |_event, window, cx| dismiss(window, cx))
        .child(
            div()
                .id("search-filters-sheet")
                .w_full()
                .max_w(size::MODAL_SMALL())
                .mx(space::LG())
                .rounded(radius::MODAL())
                .bg(p.bg)
                .overflow_hidden()
                .flex()
                .flex_col()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(sheet_header(p, close))
                .child(div().px(space::LG()).pb(space::MD()).children(rows)),
        )
        .into_any_element()
}

/// The sheet's title row with its close button.
fn sheet_header(p: Pal, close: ClickHandler) -> AnyElement {
    div()
        .h(size::HEADER())
        .flex_none()
        .flex()
        .items_center()
        .gap(space::MD())
        .px(space::LG())
        .child(
            div()
                .id("search-filters-close")
                .size(size::ACTION_TARGET())
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius::PILL())
                .hover(move |style| style.bg(p.hover))
                .on_click(move |_event, window, cx| close(window, cx))
                .child(icon_el(Icon::Close, p.fg, icon_size::SM())),
        )
        .child(
            div()
                .flex_1()
                .with_text(type_scale::TITLE())
                .font_weight(weight::BOLD)
                .child("Search filters"),
        )
        .into_any_element()
}

/// A group's bold heading, inset like a row.
fn group_title(title: &str) -> AnyElement {
    div()
        .w_full()
        .pt(space::MD())
        .with_text(type_scale::BODY())
        .font_weight(weight::BOLD)
        .child(title.to_owned())
        .into_any_element()
}

/// One radio row: the label and the filled/hollow disc x-web uses.
fn filter_row(
    label: &str,
    selected: bool,
    p: Pal,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let disc = div()
        .size(space::XL())
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::PILL())
        .border_1()
        .border_color(if selected { p.accent } else { p.border });
    let disc = if selected {
        disc.bg(p.accent).child(icon_el(
            Icon::Check,
            tokens::color::ON_ACCENT,
            icon_size::SM(),
        ))
    } else {
        disc
    };
    div()
        .id(label.to_lowercase().replace(' ', "-"))
        .w_full()
        .h(space::XXL() + space::XS())
        .flex()
        .items_center()
        .justify_between()
        .with_text(type_scale::BODY())
        .hover(move |style| style.bg(p.hover))
        .on_click(on_click)
        .child(label.to_owned())
        .child(disc)
        .into_any_element()
}
