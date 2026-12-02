//! Private helpers shared by the routed pages.
//!
//! These builders cover the chrome the components kit does not own: the page
//! column, the standard and back headers, the icon and search buttons, the
//! section heading, the empty state and the hairline divider.

use crate::ui::components::header::header_row;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::nav::{self, Route};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{TextStyle, icon as icon_size, radius, size, space, type_scale, weight};
use gpui::{
    AnyElement, App, Context, Div, ElementId, Pixels, Rgba, SharedString, Window, div, prelude::*,
};

/// Report whether the global theme is currently dark.
pub fn is_dark(cx: &App) -> bool {
    cx.try_global::<theme::Theme>()
        .is_some_and(theme::Theme::is_dark)
}

/// Apply a font size and its matching line height together.
pub fn text(element: Div, style: TextStyle) -> Div {
    element.text_size(style.size).line_height(style.line_height)
}

/// Return readable foreground for text drawn on an accent fill.
pub fn on_brand(p: Pal, dark: bool) -> Rgba {
    if dark { p.fg } else { p.bg }
}

/// Build the root column used by every routed page.
///
/// The concrete `Div` comes back so a page can hang its own key context,
/// focus handle and action handlers on the root without an extra wrapper (a
/// wrapper would break the column's height chain, which the virtual lists
/// depend on).
pub fn page(p: Pal, header: AnyElement, body: AnyElement) -> Div {
    div()
        // The page root is the positioning context for the scrollbar's
        // anchored overlay; without it the bar is clipped by the shell's
        // centre column instead of riding the window's right edge.
        .relative()
        .flex()
        .flex_col()
        .size_full()
        .bg(p.bg)
        .text_color(p.fg)
        .child(header)
        .child(body)
}

/// Build the 53px bar x-web draws on pages with a back button: the arrow sits at
/// the column's left edge (8px out of the padding) and the title starts 74px
/// into the column, with `trailing` pinned right.
pub fn back_title_header<V: Render + 'static, S: Into<SharedString>, I: Into<ElementId>>(
    id: I,
    title: S,
    subtitle: Option<SharedString>,
    trailing: Option<AnyElement>,
    p: Pal,
    cx: &mut Context<'_, V>,
) -> AnyElement {
    back_title_inner(id, title, subtitle, trailing, true, p, cx)
}

/// The same bar without its hairline, for pages whose tab strip below carries
/// the divider (x-web's History: the line sits under the tabs, not the title).
pub fn back_title_header_plain<V: Render + 'static, S: Into<SharedString>, I: Into<ElementId>>(
    id: I,
    title: S,
    subtitle: Option<SharedString>,
    trailing: Option<AnyElement>,
    p: Pal,
    cx: &mut Context<'_, V>,
) -> AnyElement {
    back_title_inner(id, title, subtitle, trailing, false, p, cx)
}

#[expect(
    clippy::too_many_arguments,
    reason = "a back-title bar is id, title, subtitle, trailing, border and context"
)]
fn back_title_inner<V: Render + 'static, S: Into<SharedString>, I: Into<ElementId>>(
    id: I,
    title: S,
    subtitle: Option<SharedString>,
    trailing: Option<AnyElement>,
    bordered: bool,
    p: Pal,
    cx: &mut Context<'_, V>,
) -> AnyElement {
    let back = crate::ui::components::header::shows_back(nav::can_go_back(cx));
    div()
        .id(id)
        // Only a bordered bar carries the 1px hairline below its 53px box; the
        // plain variant stays 53 so the tab strip below lands on 106.
        .h(if bordered {
            header_row()
        } else {
            size::HEADER()
        })
        .flex_shrink_0()
        .flex()
        .items_center()
        .px(space::LG())
        .when(bordered, |el| el.border_b_1().border_color(p.divider))
        .when(back, |el| {
            el.child(div().ml(-space::SM()).child(icon_button(
                "page-back",
                Icon::ArrowLeft,
                p,
                icon_size::SM(),
                cx,
                Route::Back,
            )))
        })
        .child(
            div()
                // Without the arrow the title takes the bar's own inset.
                .ml(if back { space::XXL() + space::XS() } else { Pixels::ZERO })
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    text(div(), type_scale::TITLE())
                        .font_weight(weight::BOLD)
                        .truncate()
                        .child(title.into()),
                )
                .when_some(subtitle, |element, subtitle| {
                    element.child(
                        text(div(), type_scale::CAPTION())
                            .text_color(p.fg_secondary)
                            .truncate()
                            .child(subtitle),
                    )
                }),
        )
        .when_some(trailing, ParentElement::child)
        .into_any_element()
}

/// x-web's back-title-handle bar: the back arrow, the title and the account
/// handle under it, with no hairline. The title is 17px on the phone layout and
/// 20px above it, as x-web draws it; `trailing` carries any action the page
/// keeps beside it.
pub fn back_title_handle<V: Render + 'static, S: Into<SharedString>, I: Into<ElementId>>(
    id: I,
    title: S,
    compact: bool,
    trailing: Option<AnyElement>,
    p: Pal,
    cx: &mut Context<'_, V>,
) -> AnyElement {
    let back = crate::ui::components::header::shows_back(nav::can_go_back(cx));
    div()
        .id(id)
        .h(size::HEADER())
        .flex_shrink_0()
        .flex()
        .items_center()
        .px(space::LG())
        .when(back, |el| {
            el.child(div().ml(-space::SM()).child(icon_button(
                "page-back",
                Icon::ArrowLeft,
                p,
                icon_size::SM(),
                cx,
                Route::Back,
            )))
        })
        .child(
            div()
                .ml(if back {
                    space::XXL() + space::XS()
                } else {
                    Pixels::ZERO
                })
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    text(
                        div(),
                        if compact {
                            type_scale::BODY_LARGE()
                        } else {
                            type_scale::TITLE()
                        },
                    )
                    .font_weight(weight::BOLD)
                    .truncate()
                    .child(title.into()),
                )
                .when_some(account_handle(cx), |element, handle| {
                    element.child(
                        text(div(), type_scale::CAPTION())
                            .text_color(p.fg_secondary)
                            .truncate()
                            .child(handle),
                    )
                }),
        )
        .when_some(trailing, ParentElement::child)
        .into_any_element()
}
/// The handle the bar prints under its title: the live viewer's, or the sample
/// account while signed out, the same rule the rail's cell uses. While a
/// signed-in profile is still loading the bar shows the title alone, so it
/// never names the wrong account.
fn account_handle(cx: &App) -> Option<SharedString> {
    let user = crate::service::viewer(cx)
        .or_else(|| (!crate::service::is_logged_in(cx)).then(crate::data::fixtures::me))?;
    Some(format!("@{}", user.screen_name).into())
}

/// Build a circular icon button that navigates to a route.
pub fn icon_button<V: Render + 'static, I: Into<ElementId>>(
    id: I,
    icon: Icon,
    p: Pal,
    diameter: Pixels,
    cx: &mut Context<'_, V>,
    route: Route,
) -> AnyElement {
    div()
        .id(id)
        .w(size::BUTTON())
        .h(size::BUTTON())
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::PILL())
        .hover(|style| style.bg(p.hover))
        .child(icon_el(icon, p.fg_secondary, diameter))
        .on_click(cx.listener(move |_, _, _, cx| nav::navigate(cx, route.clone())))
        .into_any_element()
}

/// Build the same circular icon button, handing its click to a caller action
/// instead of a route (e.g. the page that opens a surface in the webview).
pub fn icon_button_action<V: Render + 'static, I: Into<ElementId>>(
    id: I,
    icon: Icon,
    p: Pal,
    diameter: Pixels,
    cx: &mut Context<'_, V>,
    action: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .w(size::BUTTON())
        .h(size::BUTTON())
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::PILL())
        .hover(|style| style.bg(p.hover))
        .child(icon_el(icon, p.fg_secondary, diameter))
        .on_click(cx.listener(move |_, _, window, cx| action(window, cx)))
        .into_any_element()
}

/// Build x-web's empty state: a heavy 31px left-aligned heading over a 15px
/// secondary explanation, inside a 400px block centred in the column.
///
/// x-web insets that block by 32px on the timelines (bookmarks.png puts the
/// heading at the column's 133rd pixel) and by 20px on the profile's "account
/// doesn't exist" page (profile-other.png puts it at the 120th), so the inset
/// is a parameter.
pub fn empty_state(p: Pal, title: &str, body: &str) -> AnyElement {
    empty_state_inset(p, title, body, space::XXXL())
}

/// Build the same empty state with an explicit horizontal inset, for pages
/// whose reference draws the block tighter than a timeline does.
pub fn empty_state_inset(p: Pal, title: &str, body: &str, inset: Pixels) -> AnyElement {
    // Centred by a flex row rather than auto margins: the footer row of a
    // virtualised list is shrink-to-fit, so `mx_auto` has no free space to
    // distribute, while `w_full` on the row does resolve to the column width.
    div()
        .w_full()
        .flex()
        .justify_center()
        .child(
            div()
                .w(size::EMPTY_STATE_MAX())
                .max_w_full()
                .px(inset)
                .pt(space::XXXL())
                .flex()
                .flex_col()
                .child(
                    text(div(), type_scale::EMPTY_TITLE())
                        .font_weight(weight::HEAVY)
                        .text_color(p.fg)
                        .mb(space::SM())
                        .child(title.to_owned()),
                )
                .child(
                    text(div(), type_scale::BODY())
                        .text_color(p.fg_secondary)
                        .child(body.to_owned()),
                ),
        )
        .into_any_element()
}

/// Build a section heading row: x-web's 20px heavy label over 16px horizontal
/// padding, used by the lists and communities pages.
///
/// The top padding is 8px, not x-web's 12: our 20/24 line drops the ink about
/// five pixels lower in its box than Chirp does, so the smaller padding puts
/// the letters where the reference draws them (measured at 1280 and 480).
pub fn section_heading(title: &str) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .px(space::LG())
        .pt(space::SM())
        .pb(space::MD())
        .child(
            text(div(), type_scale::TITLE())
                .font_weight(weight::HEAVY)
                .child(title.to_owned()),
        )
        .into_any_element()
}

/// Build a hairline divider from the palette's divider colour.
pub fn divider(p: Pal) -> impl IntoElement {
    div().h(space::XXS()).w_full().bg(p.divider)
}
