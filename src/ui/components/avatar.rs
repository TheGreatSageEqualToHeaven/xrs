//! Avatars and verified badges: the identity atoms of a post or profile row.

use super::PostCtx;
use crate::data::User;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::Pal;
use crate::ui::tokens::{self, avatar};
use gpui::{AnyElement, ObjectFit, Pixels, Rgba, div, img, prelude::*, px};

/// Avatar corner radius for an account. X keeps personal avatars circular and
/// gives organisation (Business) accounts a rounded square.
pub(crate) fn avatar_radius(user: &User) -> Pixels {
    if user.verified_type.as_deref() == Some("Business") {
        tokens::radius::MD()
    } else {
        tokens::radius::PILL()
    }
}

/// A user's avatar from its URL, or the default grey avatar when the URL is
/// empty or the image fails to load.
///
/// GPUI clips `img` children with a rectangular content mask only, so a
/// rounded wrapper cannot shape the image: the radius is set on the `img`
/// itself, where `paint_image` rounds the sprite corners. Organisation
/// accounts keep X's rounded square instead of the circle.
pub fn avatar(user: &User, diameter: Pixels, pal: Pal) -> AnyElement {
    let radius = avatar_radius(user);
    // The URL comes from a payload; the image loader fetches whatever it is
    // given, so only an X media host is used.
    if !crate::data::models::media_url_allowed(&user.avatar_url) {
        return default_avatar(diameter, radius, pal);
    }
    // The CDN serves avatars at a few hundred pixels; the box is 32-64.
    super::super::image_cache::want(&user.avatar_url, super::super::image_cache::AVATAR_EDGE);
    div()
        .size(diameter)
        .rounded(radius)
        .bg(pal.bg_tertiary)
        .overflow_hidden()
        .child(
            img(user.avatar_url.clone())
                .size_full()
                .rounded(radius)
                .object_fit(ObjectFit::Cover)
                .with_fallback(move || default_avatar(diameter, radius, pal)),
        )
        .into_any_element()
}

/// The default avatar X shows when an account has no usable image: the
/// person silhouette in `fg_tertiary` on a `bg_tertiary` circle (or org
/// square), sized to `diameter`.
fn default_avatar(diameter: Pixels, radius: Pixels, pal: Pal) -> AnyElement {
    let glyph = px(f32::from(diameter) * avatar::PLACEHOLDER_RATIO);
    div()
        .size(diameter)
        .rounded(radius)
        .bg(pal.bg_tertiary)
        .flex()
        .items_center()
        .justify_center()
        .child(icon_el(Icon::Person, pal.fg_tertiary, glyph))
        .into_any_element()
}

/// Which verification badge an account carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeKind {
    /// A regular verified account.
    Blue,
    /// A business (gold) account.
    Gold,
    /// A government or affiliate (grey) account.
    Government,
}

/// The badge kind the payload asks for, or `None` for an unverified account.
///
/// x-web's payload marks the ordinary check with `verified`/`is_blue` and puts
/// the other two in `verified_type` (`Business`, `Government`).
pub fn badge_kind(user: &User) -> Option<BadgeKind> {
    match user.verified_type.as_deref() {
        Some("Business") => Some(BadgeKind::Gold),
        Some("Government") => Some(BadgeKind::Government),
        _ if user.verified || user.is_blue => Some(BadgeKind::Blue),
        _ => None,
    }
}

/// The colour x-web paints that badge: blue #1d9bf0, the gold the served
/// vector carries, or the government grey.
pub fn badge_colour(kind: BadgeKind) -> Rgba {
    match kind {
        BadgeKind::Blue => tokens::color::VERIFIED_BLUE,
        BadgeKind::Gold => tokens::color::VERIFIED_GOLD,
        BadgeKind::Government => tokens::color::VERIFIED_GOVERNMENT,
    }
}

/// Verified badge for a user: blue (regular), gold (Business) or grey
/// (Government). Returns `None` for unverified accounts.
///
/// The one-path burst in the served vector carries its check as a hole, so a
/// single tint paints the badge and lets the page colour through the check -
/// the same picture a live dark screenshot shows (a blue badge with a black
/// check on the black row). gpui tints every path of an svg with the element's
/// text colour, so the multi-path gold and government vectors cannot keep
/// their own colours and the shared burst is used for all three.
pub fn verified_badge(user: &User, _pal: Pal) -> Option<AnyElement> {
    let kind = badge_kind(user)?;
    Some(
        icon_el(
            Icon::VerifiedBlue,
            badge_colour(kind),
            tokens::icon::BADGE(),
        )
        .into_any_element(),
    )
}

/// The affiliate badge image x-web draws after the check when the account
/// belongs to a highlighted label (a business or brand affiliation).
///
/// The payload carries the badge as an image URL under
/// `affiliates_highlighted_label.label.badge.url`; an account without one gets
/// nothing.
pub fn affiliate_badge(user: &User, pal: Pal) -> Option<AnyElement> {
    let url = user
        .affiliate_badge_url
        .as_deref()
        .filter(|url| crate::data::models::media_url_allowed(url))?;
    super::super::image_cache::want(url, super::super::image_cache::THUMB_EDGE);
    Some(
        div()
            .size(tokens::icon::AFFILIATE())
            .rounded(tokens::radius::SM())
            .overflow_hidden()
            .bg(pal.bg_tertiary)
            .child(
                img(String::from(url))
                    .size_full()
                    .rounded(tokens::radius::SM())
                    .object_fit(ObjectFit::Cover),
            )
            .into_any_element(),
    )
}

/// Everything x-web draws after an account's name: the check and, when the
/// account has one, the affiliate's badge image.
pub fn name_badges(user: &User, pal: Pal) -> AnyElement {
    let verified = verified_badge(user, pal).is_some();
    let subject = user.clone();
    div()
        .id(gpui::ElementId::Name(
            format!("name-badges-{}", user.screen_name).into(),
        ))
        .flex()
        .items_center()
        .gap(tokens::space::XXS())
        .when(verified, |el| {
            // x.com opens its "Verified account" card from the check mark.
            el.cursor_pointer().on_click(move |event, _, cx| {
                crate::shell::verified_sheet::open(&subject, event.position(), cx);
            })
        })
        .children(verified_badge(user, pal))
        .children(affiliate_badge(user, pal))
        .into_any_element()
}
/// Avatar that opens a profile on click; used by post rows and user cells.
pub(crate) fn avatar_button(
    id: &'static str,
    user: &User,
    diameter: Pixels,
    ctx: &PostCtx,
) -> AnyElement {
    let ctx_for_click = ctx.clone();
    let action = super::post::PostAction::OpenProfile(user.screen_name.clone());
    div()
        .id(id)
        .flex_shrink_0()
        .cursor_pointer()
        .on_click(move |_, window, app| ctx_for_click.fire(action.clone(), window, app))
        // Resting on the avatar opens x-web's profile card (shell::hover_card).
        .on_hover(crate::shell::hover_card::hover_target(&user.screen_name))
        .child(avatar(user, diameter, ctx.pal))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{BadgeKind, badge_colour, badge_kind};
    use crate::data::User;

    fn user(verified: bool, is_blue: bool, verified_type: Option<&str>) -> User {
        User {
            verified,
            is_blue,
            verified_type: verified_type.map(str::to_owned),
            ..User::default()
        }
    }

    #[test]
    fn the_payload_picks_the_badge_kind() {
        // The ordinary check rides on the verified and is_blue flags; the
        // payload's verified_type names the other two kinds.
        assert_eq!(badge_kind(&user(true, false, None)), Some(BadgeKind::Blue));
        assert_eq!(badge_kind(&user(false, true, None)), Some(BadgeKind::Blue));
        assert_eq!(
            badge_kind(&user(true, false, Some("Business"))),
            Some(BadgeKind::Gold),
            "a business account is gold even with the plain flag"
        );
        assert_eq!(
            badge_kind(&user(true, false, Some("Government"))),
            Some(BadgeKind::Government)
        );
        assert_eq!(badge_kind(&user(false, false, None)), None);
        assert_eq!(badge_kind(&user(false, false, Some("Other"))), None);
    }

    #[test]
    fn each_badge_kind_has_x_webs_colour() {
        // Blue is x-web's accent, gold the colour the served vector carries
        // and government web-ui.md's grey.
        use crate::ui::tokens::color;
        assert_eq!(badge_colour(BadgeKind::Blue), color::VERIFIED_BLUE);
        assert_eq!(badge_colour(BadgeKind::Gold), color::VERIFIED_GOLD);
        assert_eq!(
            badge_colour(BadgeKind::Government),
            color::VERIFIED_GOVERNMENT
        );
        // The tokens carry x-web's #1d9bf0 and the served vector's #d18800;
        // the components pin them without reaching a private hex helper.
        let close = |c: gpui::Rgba, r: f32, g: f32, b: f32| {
            (c.r * 255.0 - r).abs() < 1.0
                && (c.g * 255.0 - g).abs() < 1.0
                && (c.b * 255.0 - b).abs() < 1.0
        };
        assert!(close(color::VERIFIED_BLUE, 29.0, 155.0, 240.0));
        assert!(close(color::VERIFIED_GOLD, 209.0, 136.0, 0.0));
    }
}
