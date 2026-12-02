//! The wash a clickable row paints under the pointer and while held, shared by
//! the Explore trend and story rows and the sidebar's card rows.

use crate::ui::theme::Pal;
use crate::ui::tokens::{self, alpha};
use gpui::Rgba;

/// The state a capture can pin on a row (`XRS_TREND_STATE`): a run has no
/// pointer, so the hover and held washes are otherwise unreachable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    /// The pointer is over the row.
    Hover,
    /// The row is held down.
    Pressed,
}

/// The `XRS_TREND_STATE` screenshot aid: `hover` or `pressed` pins the row's
/// wash without a pointer.
pub fn forced() -> Option<RowState> {
    match crate::dev_aid::value("XRS_TREND_STATE")?.trim() {
        "hover" => Some(RowState::Hover),
        "pressed" => Some(RowState::Pressed),
        _ => None,
    }
}

/// The wash a row paints in a given state. Rows rest on the 3% pointer wash
/// (`Pal::row_hover`, the r27 probe: rgba(0,0,0,0.03) in light and
/// rgba(255,255,255,0.03) in dark) and deepen to the 12% foreground wash a
/// held post row paints (`alpha::PRESSED`).
pub fn fill(pal: Pal, state: RowState) -> Rgba {
    match state {
        RowState::Hover => pal.row_hover,
        RowState::Pressed => tokens::with_alpha(pal.fg, alpha::PRESSED),
    }
}

#[cfg(test)]
mod tests {
    use super::{RowState, fill};
    use crate::ui::theme::Pal;
    use crate::ui::tokens::{alpha, with_alpha};

    #[test]
    fn a_held_row_deepens_the_3_percent_wash_to_12_percent() {
        for pal in [Pal::light(), Pal::dark(), Pal::dim()] {
            assert_eq!(fill(pal, RowState::Hover), pal.row_hover);
            assert_eq!(
                fill(pal, RowState::Pressed),
                with_alpha(pal.fg, alpha::PRESSED)
            );
            assert_ne!(fill(pal, RowState::Hover), pal.hover);
            assert_ne!(fill(pal, RowState::Pressed), pal.hover);
        }
    }
}
