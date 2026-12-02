//! Sticky 53px page headers: optional back button, title, optional subtitle
//! ("1,234 posts") and a trailing element, on a translucent background.

use super::{ClickHandler, is_dark};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::Pal;
use crate::ui::tokens::{self, WithTextStyle, alpha, size, space, type_scale, weight};
use gpui::{AnyElement, ElementId, FocusHandle, Pixels, Window, div, prelude::*};

/// The height of a bordered 53px row: the content box plus the 1px hairline
/// that x-web draws *below* it rather than replacing the box's last row.
pub fn header_row() -> Pixels {
    size::HEADER_LINE()
}

/// The pixel row a bordered row's hairline occupies: the last row of its box.
/// A lone header lands on 53 (communities.png); a header plus a tab strip
/// lands on 106 (explore.png, notifications.png, search.png).
pub fn hairline_row(total: Pixels) -> Pixels {
    total - size::HAIRLINE()
}

/// Render the page header with a bottom hairline.
pub fn header(
    id: impl Into<ElementId>,
    title: &str,
    subtitle: Option<&str>,
    back: Option<ClickHandler>,
    trailing: Option<AnyElement>,
    pal: Pal,
) -> AnyElement {
    header_inner(
        id,
        title,
        HeaderSpec {
            subtitle,
            back,
            trailing,
            bordered: true,
            title_opacity: 1.0,
            background: true,
            // The bordered header is not used by the profile's keyboard bar.
            back_focus: None,
            window: None,
        },
        pal,
    )
}

/// Render the page header without the bottom hairline, for stacking directly
/// above a tab bar that carries its own.
#[expect(
    clippy::too_many_arguments,
    reason = "a header is id, title, subtitle, back, trailing, the back's focus, the window and the palette"
)]
pub fn header_plain(
    id: impl Into<ElementId>,
    title: &str,
    subtitle: Option<&str>,
    back: Option<ClickHandler>,
    trailing: Option<AnyElement>,
    back_focus: Option<&FocusHandle>,
    window: Option<&Window>,
    pal: Pal,
) -> AnyElement {
    header_inner(
        id,
        title,
        HeaderSpec {
            subtitle,
            back,
            trailing,
            bordered: false,
            title_opacity: 1.0,
            background: true,
            back_focus,
            window,
        },
        pal,
    )
}

/// Render the page header without the bottom hairline, with its title block
/// faded to `title_opacity`.
///
/// The profile bar uses it on phones: x-web's app hides the account name while
/// the avatar is still below the bar and fades it in as it scrolls under.
#[expect(
    clippy::too_many_arguments,
    reason = "a header is id, title, subtitle, back, trailing, opacity and palette"
)]
pub fn header_plain_faded(
    id: impl Into<ElementId>,
    title: &str,
    subtitle: Option<&str>,
    back: Option<ClickHandler>,
    trailing: Option<AnyElement>,
    title_opacity: f32,
    back_focus: Option<&FocusHandle>,
    window: Option<&Window>,
    pal: Pal,
) -> AnyElement {
    header_inner(
        id,
        title,
        HeaderSpec {
            subtitle,
            back,
            trailing,
            bordered: false,
            title_opacity,
            background: true,
            back_focus,
            window,
        },
        pal,
    )
}

/// The optional parts of a page header.
struct HeaderSpec<'a> {
    subtitle: Option<&'a str>,
    back: Option<ClickHandler>,
    trailing: Option<AnyElement>,
    bordered: bool,
    /// Opacity of the title block; 1 for every header that does not scroll.
    title_opacity: f32,
    /// Whether the bar paints its translucent surface. The profile's bar
    /// floats over its banner and draws none until content is under it, so it
    /// cannot leave an edge across a banner's top.
    background: bool,
    /// The keyboard stop for the back arrow, when the page wants one, and the
    /// window the focus ring is measured in.
    back_focus: Option<&'a FocusHandle>,
    window: Option<&'a Window>,
}

/// Render the page header with no background and no hairline.
///
/// x-web's profile bar floats over the banner: at the top of the page it has no
/// surface of its own (the banner runs to its foot), so nothing draws an edge
/// at the bar's 53px line. Once the page scrolls the bar switches to the usual
/// translucent surface.
#[expect(
    clippy::too_many_arguments,
    reason = "a header is id, title, subtitle, back, trailing, opacity and palette"
)]
pub fn header_plain_floating(
    id: impl Into<ElementId>,
    title: &str,
    subtitle: Option<&str>,
    back: Option<ClickHandler>,
    trailing: Option<AnyElement>,
    title_opacity: f32,
    back_focus: Option<&FocusHandle>,
    window: Option<&Window>,
    pal: Pal,
) -> AnyElement {
    header_inner(
        id,
        title,
        HeaderSpec {
            subtitle,
            back,
            trailing,
            bordered: false,
            title_opacity,
            background: false,
            back_focus,
            window,
        },
        pal,
    )
}

/// Shared header body.
fn header_inner(
    id: impl Into<ElementId>,
    title: &str,
    spec: HeaderSpec<'_>,
    pal: Pal,
) -> AnyElement {
    let translucency = if is_dark(pal) {
        alpha::TRANSLUCENT_DARK
    } else {
        alpha::TRANSLUCENT_LIGHT
    };
    div()
        .id(id)
        .h(if spec.bordered {
            header_row()
        } else {
            size::HEADER()
        })
        .flex()
        .items_center()
        .gap(space::SM())
        .px(space::LG())
        .when(spec.background, |el| {
            el.bg(tokens::with_alpha(pal.bg, translucency))
        })
        .when(spec.bordered, |el| el.border_b_1().border_color(pal.border))
        .when_some(spec.back, |el, on_back| {
            el.child(back_button(on_back, spec.back_focus, spec.window, pal))
        })
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .opacity(spec.title_opacity)
                .child(
                    div()
                        .with_text(type_scale::TITLE())
                        .font_weight(weight::BOLD)
                        .truncate()
                        .child(title.to_owned()),
                )
                .when_some(spec.subtitle, |el, text| {
                    el.child(
                        div()
                            .with_text(type_scale::CAPTION())
                            .text_color(pal.fg_secondary)
                            .truncate()
                            .child(text.to_owned()),
                    )
                }),
        )
        .when_some(spec.trailing, ParentElement::child)
        .into_any_element()
}

/// The circular back affordance.
///
/// Every reference header draws the arrow's glyph from the column's 20th
/// pixel (post.png, search.png, communities.png, lists.png and
/// profile-likes.png all land it at 209 with the column at 189), which is a
/// 34px circle whose centre sits 27px in. The header's 16px padding plus a
/// 6px pull-in puts the circle there, and the 24px right margin keeps the
/// title on the reference's 76px from the same edge.
/// How far the 34px back circle is pulled into the header's 16px padding.
///
/// x-web draws the arrow's ink from the column's 20th row — post.png's glyph
/// at 209 in a 190 column, the Follow page's at 303 in a 283.5 one — and the
/// glyph's box starts 3.5 before its ink, at 16. A 7px pull-in puts the circle
/// at 9 and its centred 20px glyph at 16.
fn back_pull_in() -> Pixels {
    space::SM() - size::HAIRLINE()
}

/// The gap between the back circle and the title, chosen so the title stays on
/// x-web's line: 16 padding, a 9px circle offset, the 34px circle and this gap
/// put the title's box at 62 (the arrow's own +3 comes out of the gap).
fn back_gap() -> Pixels {
    space::XXL() - space::XS() - size::HAIRLINE()
}

fn back_button(
    on_back: ClickHandler,
    focus: Option<&FocusHandle>,
    window: Option<&Window>,
    pal: Pal,
) -> AnyElement {
    let button = div()
        .id("back")
        .size(size::ACTION_TARGET())
        .ml(-back_pull_in())
        .mr(back_gap())
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(pal.hover))
        .on_click(move |_, window, app| on_back(window, app))
        // Escape on the focused arrow lets go of it and leaves the page's own
        // Escape alone (the profile's other stops do the same).
        .on_key_down(|event: &gpui::KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                window.blur(cx);
                cx.stop_propagation();
            }
        })
        .child(icon_el(Icon::ArrowLeft, pal.fg, tokens::icon::SM()));
    // A page that wants the arrow in its tab order hands over the handle and
    // the window the ring is measured in; every other header keeps it out.
    match (focus, window) {
        (Some(focus), Some(window)) => {
            crate::ui::components::track_focus_ring(button, Some(focus), window, pal)
                .into_any_element()
        }
        _ => button.into_any_element(),
    }
}

/// Whether a routed page's header draws its back arrow: x-web draws one only
/// on a page reached from another page, so a fresh start or a deep link has
/// none. Explore, Bookmarks, History and Lists all read this rule.
pub fn shows_back(can_go_back: bool) -> bool {
    can_go_back
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    #[test]
    fn a_page_back_arrow_needs_a_screen_behind_it() {
        // x-web's app-bar back arrow appears only when the page was reached
        // from another page: a fresh load (no history) has none.
        assert!(!shows_back(false));
        assert!(shows_back(true));
    }

    #[test]
    fn the_back_glyph_sits_where_x_web_draws_it() {
        // x-web: the arrow's ink starts 19.5-20 rows into the column (Follow
        // 303 in 283.5; post.png 209 in 190) and the glyph's box 3.5 earlier.
        assert_eq!(back_pull_in(), px(7.0));
        assert_eq!(space::LG() - back_pull_in(), px(9.0)); // the circle's left
        let glyph_left =
            space::LG() - back_pull_in() + (size::ACTION_TARGET() - tokens::icon::SM()) / 2.0;
        assert_eq!(glyph_left, px(16.0));
        // The title's box stays where it was: 16 above, then the circle and gap.
        assert_eq!(
            space::LG() - back_pull_in() + size::ACTION_TARGET() + back_gap(),
            px(62.0)
        );
    }

    #[test]
    fn the_hairline_sits_below_the_53px_box() {
        // A lone bordered header: 53 rows of content and the divider on row 53.
        assert_eq!(header_row(), px(54.0));
        assert_eq!(hairline_row(header_row()), px(53.0));
        // The Explore header: a 60px search bar plus x-web's 46px tab strip
        // (explore.png, ref-explore-700.png), so 106 rows with the hairline on
        // the last one.
        assert_eq!(size::EXPLORE_HEADER(), px(106.0));
        // A plain 53px header above a bordered 53px tab strip
        // (notifications.png, search.png): only the strip draws the hairline,
        // on row 53 + 53 = 106.
        assert_eq!(hairline_row(size::HEADER() + header_row()), px(106.0));
    }
}
