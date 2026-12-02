//! The placeholder drawn over sensitive media while the person hides
//! sensitive content.
//!
//! x-web's own sensitive-media DOM was not in any read-only capture (all the
//! sampled posts carry `possibly_sensitive` false), so the wording follows X's
//! long-standing web copy: a lock, "This media may contain sensitive
//! content", and an accent Show line. The media grid uses the short label
//! because a 194px cell is too small for the sentence.

use gpui::{AnyElement, div, prelude::*};

use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::Pal;
use crate::ui::tokens::{WithTextStyle, icon as icon_size, space, type_scale, weight};

/// Whether media should be covered: the post is sensitive and the local
/// hide-sensitive switch is on.
pub fn hidden(sensitive: bool, hide_sensitive: bool) -> bool {
    sensitive && hide_sensitive
}

/// The warning overlay; the caller owns the rounded, clipping container.
///
/// `compact` draws the media grid's short label instead of the sentence.
pub fn content_warning(pal: Pal, compact: bool) -> AnyElement {
    let label = if compact {
        "Sensitive media"
    } else {
        "This media may contain sensitive content"
    };
    div()
        .absolute()
        .inset_0()
        .bg(pal.bg_tertiary)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(space::XS())
        .px(space::LG())
        .child(icon_el(Icon::Lock, pal.fg_secondary, icon_size::SM()))
        .child(
            div()
                .with_text(type_scale::CAPTION())
                .text_color(pal.fg_secondary)
                .text_center()
                .child(label),
        )
        .child(
            div()
                .with_text(type_scale::CAPTION())
                .font_weight(weight::BOLD)
                .text_color(pal.accent)
                .child("Show"),
        )
        .into_any_element()
}
