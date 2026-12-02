//! x-web's settings switch row: a square tick box, a label and a short
//! explanation under it.
//!
//! The two panes this round draws draw the box on opposite sides (the Search
//! settings dialog leads with it, the Explore pane trails with it), so the side
//! is part of the row's description rather than two near-copies. The Search
//! rows also end their explanation with x-web's "Learn more" link
//! (ref-settings-search-1280.png), which opens the support article the served
//! bundle links to.

use gpui::{
    AnyElement, App, ClickEvent, Div, HighlightStyle, InteractiveText, Pixels, StyledText, Window,
    div, prelude::*,
};

use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::Pal;
use crate::ui::tokens::{WithTextStyle, icon as icon_size, radius, space, type_scale, weight};

/// How much air a row carries: x-web pads the Explore pane's rows 12px and the
/// Search pane's 16px (ref-settings-search-1280.png: the two rows' title ink
/// sits 88px apart, which is 16 + 20 + 4 + 16 + 16 + 16).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckDensity {
    /// The Explore settings rows (12px above and below).
    Compact,
    /// The Search settings rows (16px above and below).
    Airy,
}

impl CheckDensity {
    /// The row's vertical padding.
    fn padding(self) -> Pixels {
        match self {
            Self::Compact => space::MD(),
            Self::Airy => space::LG(),
        }
    }
}

/// Which edge the tick box sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckSide {
    /// Before the label, as the Search settings sheet used to draw it.
    Leading,
    /// After the label, flush with the row's right edge, as x-web's settings
    /// panes draw it (ref-settings-explore-480.png).
    Trailing,
}

/// Everything one switch row draws, so the call sites read as data.
#[derive(Debug, Clone, Copy)]
pub struct CheckRow<'a> {
    pub id: &'static str,
    pub label: &'a str,
    pub explanation: &'a str,
    pub on: bool,
    pub side: CheckSide,
    pub density: CheckDensity,
    /// Whether the label is bold. x-web's Search pane draws it at weight 400
    /// (fresh 1280 probe) while the Explore pane's rows are bold.
    pub label_bold: bool,
    /// The support article x-web links after the explanation ("Learn more").
    pub learn_more: Option<&'static str>,
}

/// The link's label, as x-web spells it.
const LEARN_MORE_LABEL: &str = "Learn more";

/// The explanation's body with the link appended after one space, and the
/// byte range the link occupies. One string rather than two boxes so the
/// wrapped line advances by exactly the 16px line height.
fn explanation_body(explanation: &str) -> (String, std::ops::Range<usize>) {
    let mut body = explanation.to_owned();
    body.push(' ');
    let start = body.len();
    body.push_str(LEARN_MORE_LABEL);
    let end = body.len();
    (body, start..end)
}

/// x-web's tick box on its own: a 20px rounded square, filled with the accent
/// and a white tick when on. The row owns the click, so the box itself is inert.
pub fn check_box(on: bool, p: Pal) -> Div {
    let element = div()
        .size(space::XL())
        .flex_shrink_0()
        .rounded(radius::SM())
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(if on { p.accent } else { p.border });
    if on {
        element
            .bg(p.accent)
            .child(icon_el(Icon::Check, p.on_accent, icon_size::SM()))
    } else {
        element
    }
}

/// One switch row. `on_click` receives the whole row's click, so the label and
/// its explanation flip the switch too.
pub fn check_row(
    row: CheckRow<'_>,
    p: Pal,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let box_style = check_box(row.on, p);
    // The explanation and its "Learn more" link are one text flow, as on
    // x-web: the link trails the last word when it fits and starts the next
    // line at the column's edge when the sentence fills the row, 16px on.
    let explanation = if row.learn_more.is_some() {
        let (body, link) = explanation_body(row.explanation);
        let article = row.learn_more.unwrap_or_default();
        let highlights = vec![(link.clone(), HighlightStyle::from(p.accent))];
        let text = InteractiveText::new(
            gpui::ElementId::Name(format!("{}-explanation", row.id).into()),
            StyledText::new(body).with_highlights(highlights),
        )
        .on_click(vec![link], move |_, _, cx: &mut App| {
            // The row's own click flips the switch; the article is not a tap
            // on the row.
            cx.stop_propagation();
            crate::shell::open_external_url(cx, article);
        });
        div()
            .min_w_0()
            .with_text(type_scale::CAPTION())
            .text_color(p.fg_secondary)
            .child(text)
    } else {
        div()
            .min_w_0()
            .with_text(type_scale::CAPTION())
            .text_color(p.fg_secondary)
            .child(row.explanation.to_owned())
    };
    let words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        // x-web's label ink sits 22px above the explanation's (ref-explore-480:
        // 121 -> 143), which is a 4px step between the 20 and 16 lines.
        .gap(space::XS())
        .child(
            div()
                .with_text(type_scale::BODY())
                .font_weight(if row.label_bold {
                    weight::BOLD
                } else {
                    weight::REGULAR
                })
                .child(row.label.to_owned()),
        )
        .child(explanation);
    let mut element = div()
        .id(row.id)
        .w_full()
        .flex()
        .items_start()
        .gap(space::MD())
        .px(space::LG())
        .py(row.density.padding())
        .hover(move |style| style.bg(p.hover))
        .on_click(on_click);
    element = match row.side {
        CheckSide::Leading => element.child(box_style).child(words),
        CheckSide::Trailing => element.child(words).child(box_style),
    };
    element.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{LEARN_MORE_LABEL, explanation_body};

    #[test]
    fn the_link_follows_the_explanation_after_one_space() {
        let (body, range) = explanation_body("Use this to eliminate search results.");
        assert_eq!(body, "Use this to eliminate search results. Learn more");
        assert_eq!(&body[range.clone()], LEARN_MORE_LABEL);
        assert_eq!(&body[range.start - 1..range.start], " ", "one space");
        assert_eq!(range.end, body.len());
        // The range is a char boundary, so StyledText can highlight it.
        assert!(body.is_char_boundary(range.start));
        assert!(body.is_char_boundary(range.end));
    }
}
