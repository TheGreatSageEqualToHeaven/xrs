//! The blue unread count bubble x-web pins to the notification and chat icons.
//!
//! This is the only count bubble: the notification rows' 8px dot lives with
//! them, and no page owns a second geometry or cap rule.
//!
//! The shell draws it over the rail's Notifications and Chat glyphs and over
//! the compact bar's bell and mail icons; the numbers come from
//! `service::badge`, which only reads X's badge endpoint.

use gpui::{AnyElement, Pixels, div, prelude::*};

use crate::data::BadgeCounts;
use crate::ui::nav::Route;
use crate::ui::theme::Pal;
use crate::ui::tokens::{self, WithTextStyle, radius, size, space, type_scale, weight};

/// The bubble's height, and its minimum width (18px, x-web's badge).
fn badge_size() -> Pixels {
    size::BADGE_MIN()
}

/// Counts at or above this print as "99+" so the bubble cannot outgrow its spot.
const MAX_COUNT: i64 = 99;

/// The label inside the bubble.
pub fn badge_label(count: i64) -> String {
    if count > MAX_COUNT {
        format!("{MAX_COUNT}+")
    } else {
        count.to_string()
    }
}

/// The unread count a destination's glyph carries, if it carries one.
///
/// Only the inbox and Chat are badged, and only when there is something
/// unread, so a zero count draws no bubble at all.
pub fn route_count(route: &Route, counts: BadgeCounts) -> Option<i64> {
    let count = match route {
        Route::Notifications => counts.notifications,
        // X's chat is the Messages destination, and it is a web page now.
        Route::WebPage(url) if crate::shell::webview::is_chat_page(url) => counts.dms,
        _ => return None,
    };
    (count > 0).then_some(count)
}

/// Render the unread count bubble, or `None` when there is nothing unread.
pub fn count_badge(count: i64, pal: Pal) -> Option<AnyElement> {
    if count <= 0 {
        return None;
    }
    Some(
        div()
            .h(badge_size())
            .min_w(badge_size())
            .px(space::XS())
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius::PILL())
            .bg(pal.accent)
            .text_color(tokens::color::ON_ACCENT)
            .with_text(type_scale::MICRO())
            .font_weight(weight::BOLD)
            .child(badge_label(count))
            .into_any_element(),
    )
}

/// Wrap `icon` so the unread bubble hangs over its top-right corner, the way
/// x-web pins it to the rail's bell.
pub fn badged(icon: AnyElement, count: i64, pal: Pal) -> AnyElement {
    let badge = count_badge(count, pal);
    div()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .child(icon)
        .when_some(badge, |el, badge| {
            el.child(
                div()
                    .absolute()
                    .top(-space::XS() - space::XXS())
                    .right(-space::SM())
                    .child(badge),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{badge_label, route_count};
    use crate::data::BadgeCounts;
    use crate::ui::nav::Route;

    #[test]
    fn only_the_inbox_and_chat_carry_unread_counts() {
        let counts = BadgeCounts {
            notifications: 3,
            dms: 2,
        };
        assert_eq!(route_count(&Route::Notifications, counts), Some(3));
        let chat = Route::WebPage(crate::shell::webview::CHAT_URL.to_owned());
        assert_eq!(route_count(&chat, counts), Some(2));
        assert_eq!(route_count(&Route::Home, counts), None);
        assert_eq!(route_count(&Route::Calls, counts), None);
        assert_eq!(route_count(&Route::Search(String::new()), counts), None);
        // A zero count draws no bubble.
        assert_eq!(
            route_count(&Route::Notifications, BadgeCounts::default()),
            None
        );
        assert_eq!(
            route_count(
                &chat,
                BadgeCounts {
                    notifications: 5,
                    dms: 0
                }
            ),
            None
        );
    }

    #[test]
    fn badge_labels_cap_at_ninety_nine_plus() {
        assert_eq!(badge_label(1), "1");
        assert_eq!(badge_label(42), "42");
        assert_eq!(badge_label(99), "99");
        assert_eq!(badge_label(100), "99+");
        assert_eq!(badge_label(12_345), "99+");
    }
}
