//! x-web's logged-out landing: the big X mark, "Happening now", "Join today."
//! and a Sign in button that runs the existing `xrs-login` flow.
//!
//! Shown whenever there is no usable session and fixtures are not forced
//! (`XRS_FIXTURES=1` keeps the fixture shell for screenshot and demo runs). A
//! rejected session gets the same page with an expiry explanation, so a 401
//! asks for a new sign-in instead of silently falling back to sample data.

use gpui::{AnyElement, App, IntoElement, ParentElement, Styled, div, prelude::*};

use crate::service::{self, AuthState};
use crate::ui::{
    icons::{Icon, icon_el},
    theme::Pal,
    tokens::{self, WithTextStyle},
};

/// Which explanation the landing carries.
#[derive(Debug, Clone)]
pub enum Kind {
    /// No stored session.
    Welcome,
    /// X rejected the stored session (401).
    Expired,
    /// The sign-in helper is running.
    SigningIn,
    /// A sign-in attempt failed with this message (no secrets in it).
    Failed(String),
}

/// The landing to show, if the app has no timeline to draw.
pub fn state(cx: &App) -> Option<Kind> {
    from_auth(service::auth_state(cx), service::fixtures_forced(cx))
}

/// Chooses the landing for a state without opening a window.
pub(crate) fn from_auth(auth: AuthState, fixtures: bool) -> Option<Kind> {
    if fixtures {
        return None;
    }
    match auth {
        AuthState::LoggedIn(_) => None,
        AuthState::Unknown | AuthState::LoggedOut => Some(Kind::Welcome),
        AuthState::LoggingIn => Some(Kind::SigningIn),
        AuthState::Expired => Some(Kind::Expired),
        AuthState::Error(message) => Some(Kind::Failed(message)),
    }
}

/// The heading over the Sign in button.
fn explain(kind: &Kind) -> Option<(&'static str, &str)> {
    match kind {
        Kind::Welcome => None,
        Kind::Expired => Some(("Your session has expired", "Sign in to use this app.")),
        Kind::SigningIn => Some((
            "Waiting for sign-in",
            "Finish signing in in the window that just opened.",
        )),
        Kind::Failed(message) => Some(("Sign-in didn't finish", message.as_str())),
    }
}

/// The full-window landing.
pub fn view(kind: &Kind, pal: Pal, narrow: bool) -> AnyElement {
    let mut column = div()
        .w_full()
        .max_w(tokens::size::LANDING_COLUMN())
        .px(if narrow {
            tokens::space::XL()
        } else {
            tokens::space::XXXL()
        })
        .flex()
        .flex_col()
        .items_start()
        .child(div().size(tokens::size::LANDING_LOGO()).child(icon_el(
            Icon::BrandX,
            pal.fg,
            tokens::size::LANDING_LOGO(),
        )))
        .child(
            div()
                .mt(tokens::space::XXXL())
                .with_text(if narrow {
                    tokens::type_scale::DISPLAY_LARGE()
                } else {
                    tokens::type_scale::LANDING_TITLE()
                })
                .font_weight(tokens::weight::HEAVY)
                .child("Happening now"),
        )
        .child(
            div()
                .mt(tokens::space::XXL())
                .with_text(tokens::type_scale::COMMUNITY_TITLE())
                .font_weight(tokens::weight::HEAVY)
                .child("Join today."),
        );
    if let Some((heading, body)) = explain(kind) {
        column = column.child(explanation(pal, heading, body));
    }
    column
        .child(
            div()
                .mt(tokens::space::XXXL())
                .w_full()
                .child(auth_buttons(pal, kind, narrow)),
        )
        .child(
            div()
                .mt(tokens::space::XXL())
                .with_text(tokens::type_scale::CAPTION())
                .text_color(pal.fg_secondary)
                .child("xrs keeps your session in Windows Credential Manager; no password reaches the client."),
        )
        .into_any_element()
}

/// The expiry or failure explanation under the hero.
fn explanation(pal: Pal, heading: &str, body: &str) -> AnyElement {
    div()
        .mt(tokens::space::XXL())
        .flex()
        .flex_col()
        .child(
            div()
                .with_text(tokens::type_scale::BODY_LARGE())
                .font_weight(tokens::weight::BOLD)
                .child(heading.to_owned()),
        )
        .child(
            div()
                .mt(tokens::space::XS())
                .with_text(tokens::type_scale::BODY())
                .text_color(pal.fg_secondary)
                .child(body.to_owned()),
        )
        .into_any_element()
}

/// One button the landing draws under the hero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LandingButton {
    /// Stable element id, which is also the focus stop's name.
    pub id: &'static str,
    /// The label, as x-web's bundle spells it.
    pub label: &'static str,
    /// Filled rather than outlined.
    pub primary: bool,
    /// Whether it responds; the sign-in wait shows one inert pill.
    pub active: bool,
}

/// The buttons a landing kind draws, top to bottom.
///
/// Welcome offers x-web's pair, "Create an account" over "Sign in" (i18n keys
/// h0af9418 and e5b0e544). Every other kind has one way forward, and it is the
/// same sign-in route, so an expired session recovers exactly like a first
/// sign-in. While the helper runs the pair collapses to one inert pill.
pub fn buttons(kind: &Kind) -> Vec<LandingButton> {
    const SIGN_IN: LandingButton = LandingButton {
        id: "landing-sign-in",
        label: "Sign in",
        primary: true,
        active: true,
    };
    match kind {
        Kind::Welcome => vec![
            LandingButton {
                id: "landing-create-account",
                label: "Create an account",
                primary: true,
                active: true,
            },
            LandingButton {
                primary: false,
                ..SIGN_IN
            },
        ],
        Kind::SigningIn => vec![LandingButton {
            id: "landing-signing-in",
            label: "Signing in…",
            primary: true,
            active: false,
        }],
        Kind::Expired | Kind::Failed(_) => vec![SIGN_IN],
    }
}

/// The landing's auth buttons, drawn from [`buttons`].
fn auth_buttons(pal: Pal, kind: &Kind, narrow: bool) -> AnyElement {
    let mut column = div()
        .w_full()
        .flex()
        .flex_col()
        .items_start()
        .gap(tokens::space::MD());
    for button in buttons(kind) {
        column = column.child(auth_button(
            button.id,
            pal,
            button.label,
            button.primary,
            button.active,
            narrow,
        ));
    }
    column.into_any_element()
}

/// One landing button: the filled primary or the bordered secondary.
fn auth_button(
    id: &'static str,
    pal: Pal,
    label: &str,
    primary: bool,
    active: bool,
    narrow: bool,
) -> AnyElement {
    let mut button = div()
        .id(id)
        .h(tokens::size::BUTTON_LARGE())
        .w_full()
        .when(!narrow, |el| el.max_w(tokens::size::LANDING_BUTTON()))
        .rounded(tokens::radius::PILL())
        .flex()
        .items_center()
        .justify_center()
        .with_text(tokens::type_scale::BODY_LARGE())
        .font_weight(tokens::weight::BOLD)
        .child(label.to_owned());
    button = if primary {
        button
            .bg(if active { pal.accent } else { pal.accent_hover })
            .text_color(tokens::color::ON_ACCENT)
    } else {
        button
            .bg(pal.bg)
            .border_1()
            .border_color(pal.border)
            .text_color(pal.fg)
    };
    if active {
        button = if primary {
            button
                .cursor_pointer()
                .hover(|style| style.opacity(0.9))
                .on_click(|_, _, cx| service::login(cx))
        } else {
            button
                .cursor_pointer()
                .hover(move |style| style.bg(pal.hover))
                .on_click(|_, _, cx| service::login(cx))
        };
    }
    button.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Kind, LandingButton, buttons};

    const SIGN_IN: LandingButton = LandingButton {
        id: "landing-sign-in",
        label: "Sign in",
        primary: true,
        active: true,
    };

    #[test]
    fn an_expired_session_offers_the_sign_in_route_only() {
        // The expired prompt keeps x-web's Sign in as the one way forward, on
        // the same route a first sign-in takes (the shell's shared
        // `service::login` call), with no sign-up beside it.
        let expired = buttons(&Kind::Expired);
        assert_eq!(expired, vec![SIGN_IN]);
        assert_eq!(buttons(&Kind::Failed(String::from("no network"))), expired);
    }

    #[test]
    fn a_welcome_offers_sign_up_over_the_same_sign_in() {
        let welcome = buttons(&Kind::Welcome);
        assert_eq!(welcome.len(), 2);
        assert_eq!(welcome[0].id, "landing-create-account");
        assert!(welcome[0].active);
        // The second pill is the expired prompt's own button, outlined.
        assert_eq!(
            welcome[1],
            LandingButton {
                primary: false,
                ..SIGN_IN
            }
        );
    }

    #[test]
    fn a_running_sign_in_offers_nothing_to_press() {
        let waiting = buttons(&Kind::SigningIn);
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].id, "landing-signing-in");
        assert!(!waiting[0].active);
    }
}
