//! X pill buttons: primary (inverted), brand, outline and destructive
//! variants, plus the Follow/Following button.

use super::{Claim, ClickHandler, is_dark};
use crate::data::User;
use crate::ui::theme::Pal;
use crate::ui::tokens::{self, WithTextStyle, alpha, color, space, type_scale, weight};
use gpui::{AnyElement, ElementId, Pixels, Rgba, SharedString, div, prelude::*};
use std::rc::Rc;

/// Button colour variants (web-ui.md S1.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    /// Inverted: the foreground colour on the page background (Follow reads
    /// black on white in light themes, white on black in dark themes).
    Primary,
    /// Brand blue (the Post button).
    Brand,
    /// Transparent with a 1px border.
    Outline,
    /// Destructive red.
    Destructive,
}

/// Button heights: 32 / 36 / 52 (web-ui.md S2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonSize {
    /// 32px (Follow in sidebars).
    Sm,
    /// 36px (primary actions).
    Md,
    /// 52px (large pills).
    Lg,
}

impl ButtonSize {
    /// Height in pixels.
    fn height(self) -> Pixels {
        match self {
            ButtonSize::Sm => tokens::size::BUTTON_SMALL(),
            ButtonSize::Md => tokens::size::BUTTON(),
            ButtonSize::Lg => tokens::size::BUTTON_LARGE(),
        }
    }
}

/// The interaction state a capture can pin on a pill (`XRS_PILL_STATE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillState {
    /// The pointer is over the pill.
    Hover,
    /// The pill is held down.
    Pressed,
}

/// The `XRS_PILL_STATE` screenshot aid: a run has no pointer, so the Follow
/// and Following pills draw their hover or held style statically.
pub(crate) fn forced_pill_state() -> Option<PillState> {
    match crate::dev_aid::value("XRS_PILL_STATE")?.trim() {
        "hover" => Some(PillState::Hover),
        "pressed" => Some(PillState::Pressed),
        _ => None,
    }
}

/// The four states x-web's composer pills draw: the sheet's "Post" and the
/// reply sheet's "Reply".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ComposerPill {
    /// Empty composer: the foreground at 25% over the sheet.
    Disabled,
    /// Ready to post: the foreground fill.
    Enabled,
    /// Pointer over it: the fill one step toward the page.
    Hover,
    /// Held down: one step further.
    Pressed,
}

impl ComposerPill {
    /// The pill's fill.
    pub(crate) fn fill(self, pal: Pal) -> Rgba {
        match self {
            Self::Disabled => tokens::with_alpha(pal.fg, 0.25),
            Self::Enabled => pal.fg,
            Self::Hover => tokens::with_alpha(pal.fg, 0.90),
            Self::Pressed => tokens::with_alpha(pal.fg, 0.80),
        }
    }

    /// The label colour: the sheet's own background, so the light theme
    /// reads white on `#0F1419` and the dark theme black on white.
    #[expect(
        clippy::unused_self,
        reason = "the state and the colour read better together at the call site"
    )]
    pub(crate) fn label(self, pal: Pal) -> Rgba {
        pal.bg
    }
}

/// Which state a composer pill draws: disabled while empty, otherwise the
/// forced pointer state of the screenshot aid (see `forced_pill_state`).
pub(crate) fn composer_pill_state(enabled: bool, forced: Option<PillState>) -> ComposerPill {
    if !enabled {
        return ComposerPill::Disabled;
    }
    match forced {
        Some(PillState::Hover) => ComposerPill::Hover,
        Some(PillState::Pressed) => ComposerPill::Pressed,
        None => ComposerPill::Enabled,
    }
}

/// Render a pill button. A `None` handler renders a static pill.
pub fn button(
    id: impl Into<ElementId>,
    label: &str,
    variant: ButtonVariant,
    size: ButtonSize,
    pal: Pal,
    on_click: Option<ClickHandler>,
) -> AnyElement {
    // Every pill goes through the one aid helper, so `XRS_PILL_STATE` holds
    // the Edit profile pill exactly as it holds Follow and Following.
    button_state(id, label, variant, size, pal, forced_pill_state(), on_click)
}

/// The same pill with the pointer state a capture can force.
#[expect(
    clippy::too_many_arguments,
    reason = "a pill is its id, label, variant, size, palette, forced state and handler"
)]
pub fn button_state(
    id: impl Into<ElementId>,
    label: &str,
    variant: ButtonVariant,
    size: ButtonSize,
    pal: Pal,
    forced: Option<PillState>,
    on_click: Option<ClickHandler>,
) -> AnyElement {
    let mut el = div()
        .id(id)
        .h(size.height())
        .px(space::LG())
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        // x-web labels every pill at 15px bold, including its 32px Follow.
        .with_text(type_scale::BODY())
        .font_weight(weight::BOLD);
    el = match variant {
        ButtonVariant::Primary => {
            let rest = pal.inverted;
            let hover = pal.inverted_hover;
            let pressed = pal.inverted_pressed;
            let bg = match forced {
                Some(PillState::Hover) => hover,
                Some(PillState::Pressed) => pressed,
                None => rest,
            };
            el.bg(bg)
                .text_color(pal.bg)
                .hover(move |style| style.bg(hover))
                .active(move |style| style.bg(pressed))
        }
        ButtonVariant::Brand => el
            .bg(pal.accent)
            .text_color(color::ON_ACCENT)
            .hover(move |style| style.bg(pal.accent_hover)),
        ButtonVariant::Outline => {
            // x-web's outlined pill takes the same 10% foreground wash under
            // the pointer and the 20% one while held.
            let held = tokens::with_alpha(pal.fg, alpha::PRESSED_WASH);
            let el = el
                .bg(pal.bg)
                .text_color(pal.fg)
                .border_1()
                .border_color(outline_border(pal))
                .hover(move |style| style.bg(pal.hover))
                .active(move |style| style.bg(held));
            match forced {
                Some(PillState::Hover) => el.bg(pal.hover),
                Some(PillState::Pressed) => el.bg(held),
                None => el,
            }
        }
        ButtonVariant::Destructive => {
            el.bg(pal.destructive)
                .text_color(color::ON_ACCENT)
                .hover(move |style| {
                    style.bg(tokens::with_alpha(
                        pal.destructive,
                        alpha::PRIMARY_HOVER_LIGHT,
                    ))
                })
        }
    };
    if let Some(handler) = on_click {
        el = el.on_click(move |_, window, app| handler(window, app));
    }
    el.child(label.to_owned()).into_any_element()
}

/// The border of an outlined pill: x-web draws a visible grey line rather than
/// the faint hairline used for dividers (`pal.border`).
fn outline_border(pal: Pal) -> Rgba {
    let alpha = if is_dark(pal) {
        alpha::OUTLINE_DARK
    } else {
        alpha::OUTLINE_LIGHT
    };
    tokens::with_alpha(pal.fg, alpha)
}

/// The Follow/Following pill.
///
/// Not following: primary inverted "Follow". Following: an outlined
/// "Following" whose hover reveals a red "Unfollow", exactly like X. The
/// click claims `claim` so the enclosing row (if any) does not also open.
///
/// `size` is the surface's pill height: x-web's profile header uses the
/// 36px action size while a user row keeps the 32px one.
pub fn follow_button(
    id: impl Into<ElementId>,
    user: &User,
    size: ButtonSize,
    on_follow: ClickHandler,
    pal: Pal,
    claim: Claim,
) -> AnyElement {
    if !user.following {
        let wrapped: ClickHandler = wrap_follow_handler(on_follow, claim);
        // x-web asks a follower back with "Follow back" (its follower rows
        // label the pill that way), and plain "Follow" for a stranger.
        let label = if user.followed_by {
            "Follow back"
        } else {
            "Follow"
        };
        return button_state(
            id,
            label,
            ButtonVariant::Primary,
            size,
            pal,
            forced_pill_state(),
            Some(wrapped),
        );
    }
    let group: SharedString = format!("following-{}", user.screen_name).into();
    following_pill(
        id,
        group,
        size,
        Rc::clone(&on_follow),
        pal,
        forced_pill_state(),
        Some(claim),
    )
}

/// The outlined "Following" pill: x-web turns it into a red "Unfollow" under
/// the pointer, and a forced `PillState` paints that state for a capture.
///
/// `group` names the hover group; it must be unique per pill, or hovering one
/// pill would restyle every other "Following" on the page.
#[expect(
    clippy::too_many_arguments,
    reason = "a pill is its id, hover group, size, handler, palette, forced state and claim"
)]
pub fn following_pill(
    id: impl Into<ElementId>,
    group: SharedString,
    size: ButtonSize,
    on_click: ClickHandler,
    pal: Pal,
    forced: Option<PillState>,
    claim: Option<Claim>,
) -> AnyElement {
    let handler = Rc::clone(&on_click);
    let wash = match forced {
        Some(PillState::Pressed) => alpha::PRESSED_WASH,
        Some(PillState::Hover) => alpha::WASH,
        None => 0.0,
    };
    div()
        .id(id)
        .group(group.clone())
        .relative()
        .h(size.height())
        .px(space::LG())
        .rounded_full()
        .border_1()
        .border_color(outline_border(pal))
        .when(forced.is_some(), |el| {
            el.border_color(pal.destructive)
                .bg(tokens::with_alpha(pal.destructive, wash))
        })
        .flex()
        .items_center()
        .justify_center()
        .with_text(type_scale::BODY())
        .font_weight(weight::BOLD)
        .hover(move |style| {
            style
                .border_color(pal.destructive)
                .bg(tokens::with_alpha(pal.destructive, alpha::WASH))
        })
        .active(move |style| {
            style
                .border_color(pal.destructive)
                .bg(tokens::with_alpha(pal.destructive, alpha::PRESSED_WASH))
        })
        .on_click(move |_, window, app| {
            if let Some(claim) = claim.as_ref() {
                claim.set();
            }
            handler(window, app);
        })
        // The in-flow label gives the pill its width (the swapped one is
        // absolute, so it contributes none) and hides on hover.
        .child(
            div()
                .text_color(pal.fg)
                .group_hover(group.clone(), |style| style.opacity(0.0))
                .when(forced.is_some(), |el| el.opacity(0.0))
                .child("Following"),
        )
        // Painted over it on hover: x-web turns the pill into a red "Unfollow".
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .text_color(pal.destructive)
                .opacity(0.0)
                .group_hover(group, |style| style.opacity(1.0))
                .when(forced.is_some(), |el| el.opacity(1.0))
                .child("Unfollow"),
        )
        .into_any_element()
}
/// The click handler behind a Follow/Following pill.
///
/// A missing follow is dispatched immediately; an existing follow asks X's
/// "Unfollow @handle?" question first, because X never unfollows on the first
/// tap. The follow store flips the pill before the request leaves and restores
/// it when X refuses, so this handler never touches a local copy.
pub fn follow_handler(user: &User) -> ClickHandler {
    let id = user.id.clone();
    let handle = user.screen_name.clone();
    let following = user.following;
    Rc::new(move |_, cx| {
        if !following {
            crate::service::toggle_follow(&id, &handle, true, cx);
            return;
        }
        let target = id.clone();
        let subject = handle.clone();
        crate::shell::confirm::ask(
            &format!("Unfollow @{handle}?"),
            // x.com's sentence under the question (its i18n table).
            Some(
                "Their posts will no longer show up in your Following timeline. You can still view their profile, unless their posts are protected.",
            ),
            "Unfollow",
            false,
            move |cx| crate::service::toggle_follow(&target, &subject, false, cx),
            cx,
        );
    })
}

/// Wrap the follow handler so the click is claimed for the row.
fn wrap_follow_handler(on_follow: ClickHandler, claim: Claim) -> ClickHandler {
    Rc::new(move |window, app| {
        claim.set();
        on_follow(window, app);
    })
}

#[cfg(test)]
mod composer_pill_tests {
    use super::{ComposerPill, PillState, composer_pill_state};

    #[test]
    fn a_composer_pill_is_disabled_until_it_holds_text() {
        assert_eq!(composer_pill_state(false, None), ComposerPill::Disabled);
        assert_eq!(
            composer_pill_state(false, Some(PillState::Hover)),
            ComposerPill::Disabled,
            "an empty composer stays disabled under the pointer"
        );
        assert_eq!(
            composer_pill_state(false, Some(PillState::Pressed)),
            ComposerPill::Disabled
        );
    }

    #[test]
    fn a_ready_composer_pill_takes_the_pointer_states() {
        assert_eq!(composer_pill_state(true, None), ComposerPill::Enabled);
        assert_eq!(
            composer_pill_state(true, Some(PillState::Hover)),
            ComposerPill::Hover
        );
        assert_eq!(
            composer_pill_state(true, Some(PillState::Pressed)),
            ComposerPill::Pressed
        );
    }
}
