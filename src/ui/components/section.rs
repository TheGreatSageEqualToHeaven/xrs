//! The right-sidebar card: title, divided rows and a "Show more" footer.

use super::ClickHandler;
use crate::ui::theme::Pal;
use crate::ui::tokens::{WithTextStyle, radius, space, type_scale, weight};
use gpui::{AnyElement, div, prelude::*};

/// Render a rounded-16 sidebar card with `title` (20px bold), `rows`
/// separated by hairlines and, when `on_more` is given, an accent
/// "Show more" row.
pub fn section(
    title: &str,
    rows: Vec<AnyElement>,
    on_more: Option<ClickHandler>,
    pal: Pal,
) -> AnyElement {
    let last_ix = rows.len().saturating_sub(1);
    div()
        .flex()
        .flex_col()
        .rounded(radius::CARD())
        .bg(pal.bg_secondary)
        .overflow_hidden()
        .child(
            div()
                .px(space::LG())
                .py(space::MD())
                .with_text(type_scale::TITLE())
                .font_weight(weight::BOLD)
                .child(title.to_owned()),
        )
        .children(
            rows.into_iter()
                .enumerate()
                .map(|(ix, row)| row_wrapper(ix, row, last_ix, pal)),
        )
        .when_some(on_more, |el, handler| el.child(more_row(handler, pal)))
        .into_any_element()
}

/// Wrap one row with a bottom hairline unless it is the last.
fn row_wrapper(ix: usize, row: AnyElement, last_ix: usize, pal: Pal) -> AnyElement {
    div()
        .when(ix < last_ix, |el| el.border_b_1().border_color(pal.divider))
        .child(row)
        .into_any_element()
}

/// The accent "Show more" footer row.
fn more_row(handler: ClickHandler, pal: Pal) -> AnyElement {
    div()
        .id("show-more")
        .px(space::LG())
        .py(space::MD())
        .with_text(type_scale::BODY())
        .font_weight(weight::BOLD)
        .text_color(pal.accent)
        .hover(move |style| style.bg(pal.hover))
        .on_click(move |_, window, app| handler(window, app))
        .child("Show more")
        .into_any_element()
}
