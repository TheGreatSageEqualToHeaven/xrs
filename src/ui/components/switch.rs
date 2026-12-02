//! x-web's pill switch: a 44x16 track with a 22px knob that slides from the
//! left edge to the right one when the option is on, as its Push notifications
//! header draws it. The knob overhangs the track by 3px on both sides.
//!
//! The component is visual only: the caller attaches its own click handler, so
//! the settings pane's preference setter, Explore's local switches and the
//! Search settings sheet all draw the same control.

use gpui::{Div, ElementId, Pixels, Styled, div, prelude::*};

use crate::ui::theme::Pal;
use crate::ui::tokens::{radius, size};

/// The switch's track and knob, with the knob on the right when the option is
/// on and on the left when it is off.
pub fn switch(id: impl Into<ElementId>, on: bool, pal: Pal) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .relative()
        .w(size::SWITCH_WIDTH())
        .h(size::SWITCH_KNOB())
        .flex_shrink_0()
        .cursor_pointer()
        .child(
            div()
                .absolute()
                .left(Pixels::ZERO)
                .right(Pixels::ZERO)
                .top(size::SWITCH_TRACK_INSET())
                .h(size::SWITCH_HEIGHT())
                .rounded(radius::PILL())
                .bg(if on { pal.accent } else { pal.switch_track }),
        )
        .child(
            div()
                .absolute()
                .top(Pixels::ZERO)
                .w(size::SWITCH_KNOB())
                .h(size::SWITCH_KNOB())
                .rounded(radius::PILL())
                .bg(pal.switch_knob)
                .when(on, |el| el.right(Pixels::ZERO))
                .when(!on, |el| el.left(Pixels::ZERO)),
        )
}
