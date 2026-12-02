//! A user row: avatar, name, handle, optional bio and the Follow button.

use super::button::ButtonSize;
use super::{Claim, ClickHandler};
use crate::data::User;
use crate::ui::focus::RowStops;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::Pal;
use crate::ui::tokens::{self, WithTextStyle, avatar, space, type_scale, weight};
use gpui::{AnyElement, App, ClickEvent, ElementId, Window, div, prelude::*};
use std::rc::Rc;

/// The `XRS_ROW_STATE` screenshot aid: a People row draws its hover or held
/// wash statically, so a capture can show it without a pointer.
fn forced_row_wash(pal: Pal) -> Option<gpui::Rgba> {
    match crate::dev_aid::value("XRS_ROW_STATE")?.trim() {
        "hover" => Some(pal.row_hover),
        "pressed" => Some(pal.row_pressed),
        _ => None,
    }
}

/// Render a user row ("Who to follow", search results).
///
/// `show_bio` renders a 15px secondary bio under the handle. Clicking the row
/// fires `on_open` unless the Follow button claims the click. `row` is the
/// row's position in the page, which fixes its place in the Tab order.
#[expect(
    clippy::too_many_arguments,
    reason = "a user cell needs its data, handlers, palette, row and focus"
)]
pub fn user_cell(
    id: impl Into<ElementId>,
    user: &User,
    show_bio: bool,
    follows_you: bool,
    on_open: ClickHandler,
    on_follow: ClickHandler,
    pal: Pal,
    row: impl Into<RowStops>,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    user_cell_with_avatar(
        id,
        user,
        show_bio,
        follows_you,
        on_open,
        on_follow,
        avatar::MD(),
        pal,
        row.into(),
        window,
        cx,
        false,
        None,
        None,
    )
}

/// The creators list's row: the same cell with x-web's primary "Subscribe"
/// pill in place of Follow/Following.
#[expect(
    clippy::too_many_arguments,
    reason = "a user cell needs its data, handlers, palette, row and focus"
)]
pub fn user_cell_subscribe(
    id: impl Into<ElementId>,
    user: &User,
    show_bio: bool,
    follows_you: bool,
    on_open: ClickHandler,
    on_subscribe: ClickHandler,
    pal: Pal,
    row: usize,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    user_cell_with_avatar(
        id,
        user,
        show_bio,
        follows_you,
        on_open,
        on_subscribe,
        avatar::MD(),
        pal,
        row.into(),
        window,
        cx,
        false,
        Some("Subscribe"),
        None,
    )
}

/// The dense variant Search › People uses: x-web draws those rows on 15/18
/// lines (4px under the name, 6px under the handle), so the handle's box
/// starts 34 from the row's top and its ink at 37. The sidebar and every
/// other list keep the 15/20 default above.
#[expect(
    clippy::too_many_arguments,
    reason = "a user cell needs its data, handlers, palette, row and focus"
)]
pub fn user_cell_dense(
    id: impl Into<ElementId>,
    user: &User,
    show_bio: bool,
    follows_you: bool,
    on_open: ClickHandler,
    on_follow: ClickHandler,
    pal: Pal,
    row: usize,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    user_cell_with_avatar(
        id,
        user,
        show_bio,
        follows_you,
        on_open,
        on_follow,
        avatar::MD(),
        pal,
        row.into(),
        window,
        cx,
        true,
        None,
        None,
    )
}

/// The same row with x-web's dialog-sized (48px) avatar, for the List members
/// sheet; the default stays 40px.
#[expect(
    clippy::too_many_arguments,
    reason = "a user cell needs its data, handlers, palette, row and focus"
)]
pub fn user_cell_dialog(
    id: impl Into<ElementId>,
    user: &User,
    show_bio: bool,
    on_open: ClickHandler,
    on_follow: ClickHandler,
    pal: Pal,
    row: usize,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    user_cell_with_avatar(
        id,
        user,
        show_bio,
        false,
        on_open,
        on_follow,
        avatar::LG(),
        pal,
        row.into(),
        window,
        cx,
        false,
        None,
        None,
    )
}

/// The row itself, at the avatar size the caller measured from its reference.
/// The focus keys of a cell's two stops, the row then its Follow pill.
///
/// The same account can sit in two lists at once, so the key carries the cell
/// id; a screenshot aid or a test builds the keys through here rather than
/// re-formatting them.
pub(crate) fn stop_keys(id: &ElementId, screen_name: &str) -> (String, String) {
    let key_id = format!("{id:?}");
    (
        format!("user-cell-{key_id}-{screen_name}"),
        format!("user-cell-follow-{key_id}-{screen_name}"),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "a user cell needs its data, handlers, palette, row and focus"
)]
fn user_cell_with_avatar(
    id: impl Into<ElementId>,
    user: &User,
    show_bio: bool,
    follows_you: bool,
    on_open: ClickHandler,
    on_follow: ClickHandler,
    avatar_size: gpui::Pixels,
    pal: Pal,
    row: RowStops,
    window: &Window,
    cx: &mut App,
    dense: bool,
    pill_label: Option<&'static str>,
    role: Option<(&'static str, bool)>,
) -> AnyElement {
    let claim = Claim::new();
    let handler = Rc::clone(&on_open);
    let open_claim = claim.clone();
    // The same account can sit in two lists at once (the discovery column and
    // a followers page, say), so the focus key carries the row's own id: the
    // two copies are different stops and only the one Tab reached rings.
    let id = id.into();
    let (row_key, pill_key) = stop_keys(&id, &user.screen_name);
    let focus = crate::ui::focus::handle(cx, &row_key, row.index(0));
    // The Follow pill is the row's second stop: Tab reaches it after the row,
    // Enter/Space presses it, and a keyboard press does not open the row.
    let pill_focus = crate::ui::focus::handle(cx, &pill_key, row.index(1));
    let pill_click: ClickHandler = {
        let claim = claim.clone();
        let handler = Rc::clone(&on_follow);
        Rc::new(move |window, app| {
            claim.set();
            handler(window, app);
        })
    };
    // A row in a list rings from the inside: an outline drawn outside the
    // cell never paints (the list clips it at the cell's edge), so the ring is
    // an inset shadow, square like the Explore list's j/k selection. The pill
    // inside keeps its outside pill ring.
    super::track_focus_ring_inset(
        div()
        .id(id)
        .w_full()
        .flex()
        .items_start()
        // x-web puts 8px between the avatar and the name column (1280 probes
        // of the Reposts list and the discovery column's Who to follow).
        .gap(space::SM())
        .px(space::LG())
        .py(tokens::size::USER_PAD())
        // x-web's compact rows are 65px; a cell with a bio grows past it.
        .min_h(tokens::size::USER_ROW())
        // x-web tints a user row at 3% (its card rows), not the 10% a button
        // takes: the live cell reads rgba(255,255,255,0.03) in the dark theme,
        // and rgba(0,0,0,0.03) under the pointer in Light at 1280 and 1100.
        .hover(move |style| style.bg(pal.row_hover))
        // Held, the same live row reads rgba(0,0,0,0.07): one step above the
        // hover tint, the shared row-press grey.
        .active(move |style| style.bg(pal.row_pressed))
        .when_some(forced_row_wash(pal), Styled::bg)
        .on_click(move |event: &ClickEvent, window, app| {
            // Enter/Space on the focused row synthesise a keyboard click. It
            // always opens the account: the Follow pill's claim only exists
            // to stop the mouse click that pressed it from opening the row.
            if matches!(event, ClickEvent::Keyboard(_)) || !open_claim.take() {
                handler(window, app);
            }
        })
        // x-web arms its profile card on the avatar and the name, so a
        // Search › People row shows it the way a post row does.
        .child(
            div()
                .id(ElementId::Name(
                    format!("user-cell-avatar-{}", user.screen_name).into(),
                ))
                .flex_shrink_0()
                .on_hover(crate::shell::hover_card::hover_target(&user.screen_name))
                .child(super::avatar::avatar(user, avatar_size, pal)),
        )
        .child(user_identity(
            user,
            show_bio,
            follows_you,
            pal,
            claim.clone(),
            dense,
            role,
        ))
        // The id must be unique per account: every row's pill used to be
        // called "follow", which confuses the hover state of the list.
        // x-web sits the Follow pill a few pixels below the name's top edge;
        // aligning it with the content start left it 4px high.
        .child(div().mt(space::XS()).child(pill_stop(
            user,
            pill_label,
            pill_click,
            on_follow,
            claim,
            &pill_focus,
            pal,
            window,
        ))),
        Some(&focus),
        window,
        pal,
    )
    .into_any_element()
}

/// The row's Follow pill as its own keyboard stop: the pill, wrapped so Tab
/// lands on it after the row, with chrome's outside ring. Enter and Space
/// press it; the claim stays for the mouse click that bubbles to the row.
#[expect(
    clippy::too_many_arguments,
    reason = "the pill needs the account, label, handlers, claim, focus and palette"
)]
fn pill_stop(
    user: &User,
    pill_label: Option<&'static str>,
    pill_click: ClickHandler,
    on_follow: ClickHandler,
    claim: Claim,
    focus: &gpui::FocusHandle,
    pal: Pal,
    window: &Window,
) -> AnyElement {
    let pill = match pill_label {
        Some(label) => super::button::button(
            ElementId::Name(format!("subscribe-{}", user.screen_name).into()),
            label,
            super::button::ButtonVariant::Primary,
            ButtonSize::Sm,
            pal,
            Some(pill_click),
        ),
        None => super::button::follow_button(
            ElementId::Name(format!("follow-{}", user.screen_name).into()),
            user,
            ButtonSize::Sm,
            pill_click,
            pal,
            claim,
        ),
    };
    super::track_focus_ring(
        div()
            .flex()
            .child(pill)
            .on_key_down(move |event: &gpui::KeyDownEvent, window, app| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    on_follow(window, app);
                }
            }),
        Some(focus),
        window,
        pal,
    )
    .into_any_element()
}

/// The marks beside an account's name: the verification badge, a protected
/// account's padlock and a community role chip.
fn name_marks(user: &User, role: Option<(&'static str, bool)>, pal: Pal) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(space::XXS())
        .min_w_0()
        .overflow_hidden()
        .when_some(
            super::avatar::verified_badge(user, pal),
            ParentElement::child,
        )
        .when(user.protected, |el| {
            el.child(icon_el(Icon::Lock, pal.fg, tokens::icon::SM()))
        })
        .when_some(role, |el, (label, bright)| {
            el.child(role_chip(label, bright, pal))
        })
        .into_any_element()
}

/// One community role chip: the elevated roles invert the page colours, a
/// plain member chip takes the tertiary wash.
fn role_chip(label: &'static str, bright: bool, pal: Pal) -> AnyElement {
    div()
        .h(space::XL())
        .px(space::SM())
        .flex()
        .items_center()
        .rounded_full()
        .with_text(type_scale::MICRO())
        .font_weight(weight::BOLD)
        // The elevated label is x-web's inverted fill at about three
        // quarters: the live Dark members capture measures #B6B9BC, not the
        // solid #E7E9EA the Follow pill takes. A translucent fill keeps the
        // same relationship in Light and Dim.
        .when(bright, |chip| {
            chip.bg(tokens::with_alpha(pal.inverted, 0.76))
                .text_color(pal.bg)
        })
        .when(!bright, |chip| {
            chip.bg(pal.bg_tertiary).text_color(pal.fg_secondary)
        })
        .child(label)
        .into_any_element()
}
#[expect(
    clippy::too_many_arguments,
    reason = "an identity line is user, flags, palette, claim, density and role"
)]
/// The name, handle and optional bio beside the avatar.
fn user_identity(
    user: &User,
    show_bio: bool,
    follows_you: bool,
    pal: Pal,
    claim: Claim,
    dense: bool,
    role: Option<(&'static str, bool)>,
) -> AnyElement {
    let line = if dense {
        type_scale::USER_LINE()
    } else {
        type_scale::BODY()
    };
    // The name and the handle sit on consecutive 20px lines: x-web puts no
    // gap between them (ref-creators.png measures the handle's ink 23px under
    // the name's, the two lines plus the type's own leading).
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .flex()
                .items_center()
                .gap(space::XXS())
                .min_w_0()
                .overflow_hidden()
                .child(
                    div()
                        .id(ElementId::Name(
                            format!("user-cell-name-{}", user.screen_name).into(),
                        ))
                        .with_text(line)
                        .font_weight(weight::BOLD)
                        .truncate()
                        .on_hover(crate::shell::hover_card::hover_target(&user.screen_name))
                        .child(crate::ui::text::display(&user.name)),
                )
                .child(name_marks(user, role, pal))
                .when(dense, |el| el.pb(tokens::size::USER_NAME_GAP())),
        )
        .child(
            // The handle sits beside x-web's "Follows you" chip, both on the
            // handle's line (its follower rows carry the chip there).
            div()
                .flex()
                .items_center()
                .gap(space::XS())
                .min_w_0()
                .child(
                    // x-web draws the handle at the body size (15/20), not the
                    // caption size (live search and sidebar captures).
                    div()
                        .with_text(line)
                        .text_color(pal.fg_secondary)
                        .truncate()
                        .child(format!(
                            "@{}",
                            crate::ui::text::sanitize(&user.screen_name)
                        )),
                )
                // The chip is the caller's call: x-web's follower rows carry
                // it beside the handle, its sidebar cards do not.
                .when(follows_you && user.followed_by, |el| {
                    el.child(
                        div()
                            .px(space::XS())
                            .rounded(tokens::radius::SM())
                            .bg(pal.bg_tertiary)
                            .text_color(pal.fg_secondary)
                            .with_text(type_scale::CAPTION())
                            .child("Follows you"),
                    )
                })
                .when(dense, |el| el.pb(tokens::size::USER_HANDLE_GAP())),
        )
        .when(show_bio, |el| {
            el.when_some(user.bio.as_deref(), |el, bio| {
                // The row's own click opens the account; a link inside the
                // bio claims the click first, like x-web's cells.
                // x-web leaves a 3px step between the handle's line and the
                // bio's (ref-creators.png: ink 48px under the avatar's top).
                let id = ElementId::Name(format!("user-cell-bio-{}", user.screen_name).into());
                el.child(
                    div()
                        // x-web's list rows leave 5px between the handle's
                        // line box and the bio's (fresh 1100 followers capture:
                        // the bio's ink sits 25 under the handle's for 20px
                        // lines, which is what makes a two-line cell 109 tall);
                        // the discovery cards keep the 3px step.
                        .when(!dense, |el| el.mt(space::XS()))
                        .with_text(line)
                        .text_color(pal.fg)
                        .child(super::rich_text::rich_text(
                            id,
                            bio,
                            pal,
                            super::rich_text::nav_handler(),
                            claim.clone(),
                        )),
                )
            })
        })
        .into_any_element()
}

/// A community member row: the compact cell with no bio, 40px avatar and the
/// role chip x-web prints beside the name.
#[expect(
    clippy::too_many_arguments,
    reason = "a user cell needs its data, handlers, palette, row and focus"
)]
pub fn user_cell_in_community(
    id: impl Into<ElementId>,
    user: &User,
    on_open: ClickHandler,
    on_follow: ClickHandler,
    pal: Pal,
    row: usize,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let role = match user.community_role.as_deref() {
        Some("Admin") => Some(("Admin", true)),
        Some("Moderator" | "Mod") => Some(("Mod", true)),
        Some("Member") => Some(("Member", false)),
        _ => None,
    };
    user_cell_with_avatar(
        id,
        user,
        false,
        false,
        on_open,
        on_follow,
        avatar::MD(),
        pal,
        row.into(),
        window,
        cx,
        true,
        None,
        role,
    )
}

#[cfg(test)]
mod dense_tests {
    use crate::ui::focus::{ROW_STRIDE, row_index};
    use crate::ui::tokens::{size, type_scale};
    use gpui::px;

    #[test]
    fn the_row_and_its_pill_take_two_ordered_stops() {
        // Slot 0 is the row (Enter opens the account), slot 1 its Follow pill
        // (Enter/Space presses it); the pair sits inside one row's band and
        // before the next row, so Tab walks rows top to bottom.
        for row in [0_usize, 1, 17, 500] {
            assert!(row_index(row, 0) < row_index(row, 1), "row {row}");
            assert!(row_index(row, 1) < row_index(row + 1, 0), "row {row}");
        }
        // The two slots fit the shared stride, so no row can overlap the next.
        assert!(std::hint::black_box(1) < std::hint::black_box(ROW_STRIDE));
        assert_eq!(row_index(0, 1) - row_index(0, 0), 1);
    }

    #[test]
    fn the_dense_cell_puts_the_handle_37_from_the_row_top() {
        // x-web's People row (fresh 1280 DOM): the name box starts 12 below
        // the row, the handle's 18px box 4px under it (34, its ink at 37)
        // and the bio 6px under the handle (58).
        let line = type_scale::USER_LINE().line_height;
        let name = size::USER_PAD();
        let handle = name + line + size::USER_NAME_GAP();
        let bio = handle + line + size::USER_HANDLE_GAP();
        assert_eq!(type_scale::USER_LINE().size, px(15.0));
        assert_eq!(line, px(18.0));
        assert_eq!(name, px(12.0));
        assert_eq!(handle, px(34.0));
        assert_eq!(bio, px(58.0));
        // The ink sits about 3px into the 18px line: 34 + 3 = x-web's 37.
        assert_eq!(handle + px(3.0), px(37.0));
        // The default cell keeps its 15/20 lines, so the sidebar and every
        // other list are untouched.
        assert_eq!(type_scale::BODY().size, px(15.0));
        assert_eq!(type_scale::BODY().line_height, px(20.0));
        assert_eq!(size::USER_NAME_GAP(), px(4.0));
        assert_eq!(size::USER_HANDLE_GAP(), px(6.0));
    }
}
