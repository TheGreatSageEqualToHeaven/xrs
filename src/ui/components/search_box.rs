//! The visual 44px search pill: magnifier plus an input slot owned by the
//! text-input layer, or a placeholder when no input is attached yet.

use crate::ui::theme::Pal;
use crate::ui::tokens::{self, WithTextStyle, size, space, type_scale};
use gpui::{AnyElement, ElementId, div, prelude::*};

/// Render the search pill. `input` is the caller's input element; when it is
/// `None` the pill shows the 15px secondary placeholder, exactly like the
/// x-web box before focus.
pub fn search_box(
    id: impl Into<ElementId>,
    placeholder: &str,
    input: Option<AnyElement>,
    pal: Pal,
    focused: bool,
    clear: Option<crate::ui::components::ClickHandler>,
) -> AnyElement {
    let content = match input {
        Some(element) => element,
        None => div()
            .with_text(type_scale::BODY())
            .text_color(pal.fg_secondary)
            .truncate()
            .child(placeholder.to_owned())
            .into_any_element(),
    };
    let has_clear = clear.is_some();
    let mut pill = div()
        .id(id)
        .relative()
        .h(size::SEARCH())
        .flex()
        .items_center()
        .pr(if has_clear {
            tokens::search_pill::CLEAR_INSET()
        } else {
            space::LG()
        })
        .rounded(tokens::radius::PILL())
        .bg(pal.field_bg());
    pill = pill.border_1().border_color(pal.field_border());
    let mut pill = pill.child(super::search_pill_leading(
        pal.fg_secondary,
        tokens::search_pill::SIDEBAR_INSET(),
        tokens::search_pill::SIDEBAR_TEXT(),
        content,
    ));
    if let Some(clear) = clear {
        pill = pill.child(super::search_clear_button("search-box-clear", pal, clear));
    }
    if focused {
        pill = pill.child(super::focus_outline(pal));
    }
    pill.into_any_element()
}
