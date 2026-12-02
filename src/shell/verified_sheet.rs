//! The verified badge's popover: x.com's small card behind the check mark.
//!
//! Clicking a check opens a card under it with the account's kind ("Premium
//! account" for a subscription, "Verified account" otherwise), the reason
//! x.com gives, the date it was granted and, for Premium, the upgrade pill.
//! The wording is x.com's own (its i18n table: "Premium account", "This
//! account is Premium.", "Verified account", "This account is verified
//! because it's notable in government, news, entertainment, or another
//! designated category.", "Upgrade to Premium").

use std::rc::Rc;

use gpui::{
    Anchor, AnyElement, App, BoxShadow, Context, Entity, Global, Pixels, Point, Render, Window,
    anchored, deferred, div, point, prelude::*,
};

use crate::data::User;
use crate::ui::components::avatar::verified_badge;
use crate::ui::nav::{self, Route};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle};

/// The open card.
struct Open {
    user: User,
    position: Point<Pixels>,
}

/// The badge popover; the shell owns one instance.
pub struct VerifiedSheet {
    open: Option<Open>,
}

impl Default for VerifiedSheet {
    fn default() -> Self {
        Self::new()
    }
}

impl VerifiedSheet {
    /// A closed popover.
    pub fn new() -> Self {
        Self { open: None }
    }
}

/// Global handle to the popover entity, installed by the shell.
pub struct VerifiedHandle(pub Entity<VerifiedSheet>);

impl Global for VerifiedHandle {}

/// Opens the popover for an account at a point (the badge's click).
pub fn open(user: &User, position: Point<Pixels>, cx: &mut App) {
    let Some(sheet) = cx
        .try_global::<VerifiedHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    sheet.update(cx, |sheet, cx| {
        sheet.open = Some(Open {
            user: user.clone(),
            position,
        });
        cx.notify();
    });
}

/// Closes the popover if it is open; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(sheet) = cx
        .try_global::<VerifiedHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if sheet.read(cx).open.is_none() {
        return false;
    }
    sheet.update(cx, |sheet, cx| {
        sheet.open = None;
        cx.notify();
    });
    true
}

impl Render for VerifiedSheet {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(open) = self.open.as_ref() else {
            return div().into_any_element();
        };
        let pal = theme::pal(cx);
        let close = close_handler(cx);
        let catcher = Rc::clone(&close);
        let user = open.user.clone();
        let position = open.position;
        div()
            .id("verified-scrim")
            .absolute()
            .inset_0()
            .on_click(move |_, window, cx| catcher(window, cx))
            .child(
                deferred(
                    anchored()
                        .anchor(Anchor::TopLeft)
                        .position(position)
                        .offset(point(-tokens::space::XXL(), tokens::space::MD()))
                        .snap_to_window_with_margin(tokens::space::SM())
                        .child(card(&user, pal, cx)),
                )
                .priority(crate::shell::layer::Layer::Menu.priority()),
            )
            .into_any_element()
    }
}

/// A handler that closes the popover.
fn close_handler(cx: &Context<'_, VerifiedSheet>) -> crate::ui::components::ClickHandler {
    let weak = cx.entity().downgrade();
    Rc::new(move |_, cx| {
        if let Some(sheet) = weak.upgrade() {
            sheet.update(cx, |sheet, cx| {
                sheet.open = None;
                cx.notify();
            });
        }
    })
}

/// The card: the kind, x.com's reason, and the Premium upgrade pill.
fn card(user: &User, pal: Pal, cx: &mut Context<'_, VerifiedSheet>) -> AnyElement {
    let premium = user.is_blue || user.verified_type.as_deref() == Some("Blue");
    let title = if premium {
        "Premium account"
    } else {
        "Verified account"
    };
    // x-web's own sentence (its payload's `verification_info.reason`, which
    // ends with "Learn more"); the fixed sentence is the fallback for fixtures
    // and older payloads.
    let (reason, has_learn_more) = match user.verification_reason.as_deref() {
        Some(text) => match text.strip_suffix(" Learn more") {
            Some(sentence) => (sentence, true),
            None => (text, false),
        },
        None => (
            if premium {
                "This account is Premium."
            } else {
                "This account is verified because it's notable in government, news, entertainment, or another designated category."
            },
            false,
        ),
    };
    let learn_more = has_learn_more.then(|| {
        user.verification_learn_more
            .clone()
            .unwrap_or_else(|| String::from(VERIFIED_HELP_URL))
    });
    let mut body = div()
        .id("verified-card")
        .w(tokens::size::HOVER_CARD())
        .flex()
        .flex_col()
        .gap(tokens::space::SM())
        .rounded(tokens::radius::MODAL())
        .bg(pal.bg)
        .border_1()
        .border_color(pal.border)
        .p(tokens::space::LG())
        .on_click(|_, _, cx| cx.stop_propagation())
        .shadow(shadow())
        .child(
            div()
                .with_text(tokens::type_scale::TITLE())
                .font_weight(tokens::weight::BOLD)
                .child(title),
        )
        .children(card_reason(user, reason, learn_more, premium, pal));
    if premium {
        let weak = cx.entity().downgrade();
        body = body.child(
            div()
                .id("verified-upgrade")
                .mt(tokens::space::XS())
                .h(tokens::size::BUTTON())
                .w_full()
                .rounded_full()
                .bg(pal.fg)
                .text_color(pal.bg)
                .flex()
                .items_center()
                .justify_center()
                .with_text(tokens::type_scale::BODY())
                .font_weight(tokens::weight::BOLD)
                .cursor_pointer()
                .child("Upgrade to Premium")
                .on_click(move |_, _, cx| {
                    if let Some(sheet) = weak.upgrade() {
                        sheet.update(cx, |sheet, _| sheet.open = None);
                    }
                    nav::navigate(cx, Route::Premium);
                }),
        );
    }
    body.into_any_element()
}

/// The card's middle: the badge with x.com's sentence, the "Learn more" link
/// and the date line.
fn card_reason(
    user: &User,
    reason: &str,
    learn_more: Option<String>,
    premium: bool,
    pal: Pal,
) -> Vec<AnyElement> {
    let mut rows = vec![
        div()
            .flex()
            .items_center()
            .gap(tokens::space::SM())
            .when_some(verified_badge(user, pal), ParentElement::child)
            .child(
                div()
                    .min_w_0()
                    .with_text(tokens::type_scale::BODY())
                    .text_color(pal.fg_secondary)
                    .child(reason.to_owned()),
            )
            .into_any_element(),
    ];
    if let Some(url) = learn_more {
        rows.push(
            div()
                .id("verified-learn-more")
                .with_text(tokens::type_scale::BODY())
                .text_color(pal.accent)
                .cursor_pointer()
                .hover(move |style| style.text_color(pal.accent_hover))
                .on_click(move |_, _, cx| crate::shell::open_external_url(cx, &url))
                .child("Learn more")
                .into_any_element(),
        );
    }
    if let Some(line) = since_label(user.verified_since, premium) {
        rows.push(
            div()
                .with_text(tokens::type_scale::BODY())
                .text_color(pal.fg_secondary)
                .child(line)
                .into_any_element(),
        );
    }
    rows
}

/// The help page a badge's "Learn more" opens when the payload's sentence
/// carries no link of its own (x-web's own target for the profile labels).
const VERIFIED_HELP_URL: &str = "https://help.x.com/en/rules-and-policies/profile-labels";

/// "Verified since March 2013." / "Premium since June 2026." from the
/// payload's millisecond timestamp; None when there is no real date.
fn since_label(msec: Option<i64>, premium: bool) -> Option<String> {
    let date = chrono::DateTime::from_timestamp_millis(msec.filter(|value| *value > 0)?)?
        .with_timezone(&chrono::Utc);
    let kind = if premium { "Premium" } else { "Verified" };
    Some(format!("{kind} since {}.", date.format("%B %Y")))
}

/// x.com's two-layer card shadow, the same one the menus use.
fn shadow() -> Vec<BoxShadow> {
    let color = tokens::shadow::MENU_COLOR.into();
    vec![
        BoxShadow::new(
            tokens::shadow::MENU_OFFSET(),
            tokens::shadow::MENU_OFFSET(),
            color,
        )
        .blur_radius(tokens::shadow::MENU_BLUR()),
        BoxShadow::new(
            tokens::shadow::MENU_OFFSET(),
            tokens::shadow::MENU_OFFSET(),
            color,
        )
        .blur_radius(tokens::shadow::MENU_CONTACT_BLUR())
        .spread_radius(tokens::shadow::MENU_CONTACT_SPREAD()),
    ]
}

#[cfg(test)]
mod tests {
    use super::since_label;

    #[test]
    fn the_badge_date_prints_the_month_and_year() {
        // x.com's @X carries 1362700632470 (7 March 2013).
        assert_eq!(
            since_label(Some(1_362_700_632_470), false).as_deref(),
            Some("Verified since March 2013.")
        );
        assert_eq!(
            since_label(Some(1_362_700_632_470), true).as_deref(),
            Some("Premium since March 2013.")
        );
        // The affiliate shape ships a negative sentinel: no date line.
        assert_eq!(since_label(Some(-156_836_000_000_000), true), None);
        assert_eq!(since_label(None, true), None);
    }
}
