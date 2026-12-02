//! Compact Android-style header, bottom navigation and compose button.
//!
//! The narrow shell stacks these around the page content: the top bar (avatar,
//! X logo, settings) above, the 56px bottom bar (Home, Explore, Grok,
//! Notifications, Messages) below, and the 56px compose FAB floating above
//! the bottom bar at the right.

use crate::{
    data::{BadgeCounts, fixtures},
    service,
    ui::{
        components::{avatar::avatar, badge, compose_fab},
        icons::{Icon, icon_el},
        nav::{self, Route},
        theme::Pal,
        tokens::{self, WithTextStyle},
    },
};
use gpui::{
    App, IntoElement, ParentElement, Styled, Window, div,
    prelude::{InteractiveElement, StatefulInteractiveElement},
};
use std::rc::Rc;

/// Pages that draw their own phone header (x-web's back arrow + title + its
/// actions) hide the shell's avatar/logo bar: History/Bookmarks, the Lists page
/// and the Settings panes all put a back arrow, a title and the handle there at
/// 480 in the phone captures.
pub fn hides_phone_top_bar(route: &Route) -> bool {
    matches!(
        route,
        Route::Bookmarks
            | Route::History
            | Route::Lists
            | Route::Post(_)
            | Route::Search(_)
            | Route::Settings
            | Route::SettingsSection(_)
    )
}

/// The top bar's right-hand action, page by page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TopBarAction {
    /// Home shows x-web's "Subscribe" pill, which opens the Premium sheet.
    Subscribe,
    /// Other pages keep the Settings gear.
    Settings,
    /// A profile carries x-web's share and search glyphs; the search opens the
    /// page's posts (from:handle).
    Profile(String),
}

/// The route a profile's search glyph opens: that account's posts.
pub fn profile_search(handle: &str) -> Route {
    Route::Search(format!("from:{handle}"))
}

/// The phone top bar's right slot: Home carries the "Subscribe" pill (x-web's
/// 480px phone capture), Settings itself has no action, and the rest keep the
/// gear until their own action is measured.
pub fn page_action(route: &Route) -> Option<TopBarAction> {
    match route {
        Route::Home => Some(TopBarAction::Subscribe),
        // x-web's profile bar carries a repost and a search glyph there; ours
        // has neither yet, so the slot stays empty rather than misleading.
        Route::Profile(handle) => Some(TopBarAction::Profile(handle.clone())),
        Route::Settings | Route::SettingsSection(_) => None,
        _ => Some(TopBarAction::Settings),
    }
}

/// What the phone bar shows in its middle slot. x-web's 480px captures: the
/// logo on Home, a filled search field on Explore, the page title on
/// Notifications and the profile's name on a profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TopBarCentre {
    Logo,
    Search,
    Title(&'static str),
}

/// The middle slot for a route.
pub fn top_bar_centre(route: &Route) -> TopBarCentre {
    match route {
        Route::Explore | Route::Search(_) => TopBarCentre::Search,
        Route::Notifications => TopBarCentre::Title("Notifications"),
        Route::Profile(_) => TopBarCentre::Title("Profile"),
        _ => TopBarCentre::Logo,
    }
}

/// The phone top bar: the account avatar (which opens the navigation drawer),
/// the X logo, and the page action.
#[expect(
    clippy::too_many_lines,
    reason = "the bar composes its three per-page slots (avatar, centre, action) in one place"
)]
pub fn top_bar(route: &Route, pal: Pal, _window: &mut Window, cx: &mut App) -> impl IntoElement {
    let viewer = service::viewer(cx).unwrap_or_else(fixtures::me);
    // The notifications title is the one centre slot that does not fill the
    // bar: x-web's 480px bar puts it right after the avatar (title ink on 73,
    // the avatar ending on 48), where the logo stays centred and the search
    // pill fills its slot.
    let title_hugs_avatar = matches!(route, Route::Notifications);
    div()
        .h(tokens::size::COMPACT_HEADER())
        .px(tokens::size::PHONE_BAR_INSET())
        .flex()
        .items_center()
        .border_b_1()
        .border_color(pal.divider)
        .child(
            // A fixed avatar slot, so the centre slot can fill the rest of the
            // bar (x-web's pill runs from just after the avatar to the action).
            div()
                .flex_none()
                .flex()
                .items_center()
                .justify_start()
                .child(
                    div()
                        .id("compact-avatar")
                        .on_click(|_, _, cx| {
                            super::nav_drawer::toggle();
                            cx.refresh_windows();
                        })
                        .child(avatar(&viewer, tokens::avatar::SM(), pal)),
                ),
        )
        .child(match top_bar_centre(route) {
            TopBarCentre::Logo => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(icon_el(Icon::BrandX, pal.fg, tokens::icon::LOGO()))
                .into_any_element(),
            TopBarCentre::Search => div()
                .flex_1()
                .min_w_0()
                // The pill starts on 72 like the title arm: 16 inset + the
                // 32px avatar + the 24px bar gap (x-web's 72..320 pill).
                .ml(tokens::size::PHONE_BAR_GAP())
                .h(tokens::size::PHONE_PILL())
                .px(tokens::space::LG())
                .flex()
                .items_center()
                .gap(tokens::space::MD())
                .rounded_full()
                .bg(pal.input)
                .child(icon_el(Icon::Search, pal.placeholder, tokens::icon::SM()))
                .child(
                    div()
                        .with_text(tokens::type_scale::BODY())
                        .text_color(pal.placeholder)
                        .child("Search"),
                )
                .into_any_element(),
            TopBarCentre::Title(title) => {
                let mut slot = div().flex().items_center();
                if title_hugs_avatar {
                    // The avatar slot ends on 48; x-web's 24px gap puts the
                    // title on 72 (its ink on 73).
                    slot = slot.ml(tokens::size::PHONE_BAR_GAP());
                } else {
                    slot = slot.flex_1();
                }
                slot.child(
                    div()
                        .with_text(tokens::type_scale::TITLE())
                        .font_weight(tokens::weight::BOLD)
                        .text_color(pal.fg)
                        .child(title),
                )
                .into_any_element()
            }
        })
        .child(
            div()
                .flex_none()
                .w(tokens::size::PHONE_BAR_ACTION())
                .flex()
                .items_center()
                .justify_end()
                .children(page_action(route).map(|action| {
                    match action {
                        TopBarAction::Subscribe => div()
                            .id("compact-subscribe")
                            .h(tokens::size::ACTION_TARGET())
                            .px(tokens::space::LG())
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .border_1()
                            .border_color(pal.border)
                            .cursor_pointer()
                            .hover(move |style| style.bg(pal.hover))
                            .on_click(|_, _, cx| nav::navigate(cx, Route::Premium))
                            .child(
                                div()
                                    .with_text(tokens::type_scale::BODY())
                                    .font_weight(tokens::weight::BOLD)
                                    .text_color(pal.fg)
                                    .child("Subscribe"),
                            )
                            .into_any_element(),
                        TopBarAction::Profile(handle) => {
                            let search = profile_search(&handle);
                            div()
                                .flex()
                                .items_center()
                                .gap(tokens::space::XS())
                                .child(
                                    div()
                                        .id("compact-share")
                                        .size(tokens::size::ACTION_TARGET())
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_full()
                                        .hover(move |style| style.bg(pal.hover))
                                        .on_click(move |_, _, cx| {
                                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                                crate::shell::profile_menu::profile_url(&handle),
                                            ));
                                            crate::shell::toast::show(cx);
                                        })
                                        .child(icon_el(Icon::Repost, pal.fg, tokens::icon::SM())),
                                )
                                .child(
                                    div()
                                        .id("compact-profile-search")
                                        .size(tokens::size::ACTION_TARGET())
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_full()
                                        .hover(move |style| style.bg(pal.hover))
                                        .on_click(move |_, _, cx| nav::navigate(cx, search.clone()))
                                        .child(icon_el(Icon::Search, pal.fg, tokens::icon::SM())),
                                )
                                .into_any_element()
                        }
                        TopBarAction::Settings => div()
                            .id("compact-action")
                            .size(tokens::size::ACTION_TARGET())
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .hover(move |style| style.bg(pal.hover))
                            .on_click(|_, _, cx| nav::navigate(cx, Route::Settings))
                            .child(icon_el(Icon::Settings, pal.fg, tokens::icon::SM()))
                            .into_any_element(),
                    }
                })),
        )
}

/// The 56px bottom navigation bar (web-ui.md S3.1: Home, Explore, Grok,
/// Notifications, Messages).
pub fn bottom_nav(
    active: &Route,
    pal: Pal,
    _window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    // One read of the unread counts for the whole bar: the bell and the mail
    // icon both take their bubble from it.
    let badges = service::badge::counts(cx);
    let items = [
        (Icon::Home, Icon::HomeFilled, "Home", Route::Home),
        (Icon::Search, Icon::SearchFilled, "Explore", Route::Explore),
        (Icon::Grok, Icon::GrokFilled, "Grok", Route::Grok),
        (
            Icon::Notifications,
            Icon::NotificationsFilled,
            "Notifications",
            Route::Notifications,
        ),
        (
            Icon::Messages,
            Icon::MessagesFilled,
            "Messages",
            Route::WebPage(super::webview::CHAT_URL.to_owned()),
        ),
    ];
    div()
        .id("bottom-navigation")
        .role(gpui::Role::Navigation)
        .aria_label("Main navigation")
        .accessibility_id("xrs-navigation")
        .h(tokens::size::BOTTOM_NAV())
        .w_full()
        .flex()
        .items_center()
        .justify_around()
        .border_t_1()
        .border_color(pal.divider)
        .children(
            items
                .iter()
                .enumerate()
                .map(|(ix, (icon, filled, _, route))| {
                    nav_item(ix, *icon, *filled, route, active, pal, badges)
                }),
        )
}

/// One bottom-nav tab: the filled glyph in the foreground colour when active,
/// the outline glyph in the secondary colour otherwise.
#[expect(
    clippy::too_many_arguments,
    reason = "a tab's glyphs, route, state and badge are all per-destination"
)]
fn nav_item(
    ix: usize,
    icon: Icon,
    filled: Icon,
    route: &Route,
    active: &Route,
    pal: Pal,
    badges: BadgeCounts,
) -> impl IntoElement {
    let selected = same_route(active, route);
    let badge = badge::route_count(route, badges);
    let route = route.clone();
    let glyph = icon_el(
        if selected { filled } else { icon },
        if selected { pal.fg } else { pal.fg_secondary },
        tokens::icon::NAV_COMPACT(),
    );
    div()
        .id(("bottom-nav", ix))
        .flex()
        .items_center()
        .justify_center()
        .size_full()
        .on_click(move |_, _, cx| nav::navigate(cx, route.clone()))
        .child(match badge {
            Some(count) => badge::badged(glyph.into_any_element(), count, pal),
            None => glyph.into_any_element(),
        })
}

/// The FAB's right inset: 20px, x-web's 480 button (404..460 in a 480
/// viewport).
pub fn fab_right_inset() -> gpui::Pixels {
    tokens::space::XL()
}

/// The FAB's bottom inset: 20px above the 53px bar, which puts its 56px
/// circle on x-web's rows 770.5..826.5.
pub fn fab_bottom_inset() -> gpui::Pixels {
    tokens::size::BOTTOM_NAV() + tokens::space::XL()
}

/// The compose FAB, floating above the bottom bar at the right edge.
pub fn compose_fab_button(pal: Pal) -> impl IntoElement {
    div()
        .id("compact-compose-fab-anchor")
        .absolute()
        .right(fab_right_inset())
        .bottom(fab_bottom_inset())
        .child(compose_fab(
            "compact-compose-fab",
            Rc::new(|_, cx| {
                nav::navigate(
                    cx,
                    Route::Compose {
                        reply_to: None,
                        quote: None,
                    },
                );
            }),
            pal,
        ))
}

/// Routes where the Android app drops the floating compose button because the
/// page owns the bottom edge: direct messages (their composer sits there) and
/// settings, whose list runs to the bottom bar.
pub fn hides_compose_fab(route: &Route) -> bool {
    matches!(route, Route::Settings | Route::SettingsSection(_))
}

fn same_route(a: &Route, b: &Route) -> bool {
    core::mem::discriminant(a) == core::mem::discriminant(b)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_bottom_bar_is_x_webs_53_pixels() {
        // The 480 phone capture (`ref-mobile-foryou-light.png`): the top
        // hairline sits on row 847 and the bar runs to 900, so 53px including
        // the divider; five 24px glyphs are spread around the width with
        // their centres 96px apart (48, 144, 240, 336, 432).
        use crate::ui::tokens::{icon, size};
        assert_eq!(f32::from(size::BOTTOM_NAV()), 53.0);
        assert_eq!(f32::from(icon::NAV_COMPACT()), 26.25);
        let width = 480.0_f32;
        for (index, measured) in [48.0_f32, 144.0, 240.0, 336.0, 432.0]
            .into_iter()
            .enumerate()
        {
            let centre = width / 5.0 * (index as f32 + 0.5);
            assert!((centre - measured).abs() < 0.01, "icon {index}");
        }
    }

    #[test]
    fn the_fab_sits_where_x_webs_480_button_does() {
        // The live 480 button (r81 probe): a 56px circle at 404..460 by
        // 770.5..826.5 over a bar whose nav starts on 847.5. That is 20 from
        // the right edge and 21 above the bar, so the token sum is 73.
        use super::{fab_bottom_inset, fab_right_inset};
        assert_eq!(f32::from(crate::ui::tokens::size::FAB()), 56.0);
        assert_eq!(f32::from(fab_right_inset()), 20.0);
        assert_eq!(f32::from(fab_bottom_inset()), 73.0);
        assert_eq!(
            f32::from(crate::ui::tokens::size::BOTTOM_NAV()) + f32::from(fab_right_inset()),
            f32::from(fab_bottom_inset())
        );
    }

    #[test]
    fn pages_with_their_own_header_hide_the_shell_bar() {
        use super::hides_phone_top_bar;
        use crate::ui::nav::Route;

        assert!(hides_phone_top_bar(&Route::Bookmarks));
        assert!(hides_phone_top_bar(&Route::History));
        assert!(hides_phone_top_bar(&Route::Lists));
        assert!(hides_phone_top_bar(&Route::Post(String::from("42"))));
        assert!(hides_phone_top_bar(&Route::Search(String::from("rust"))));
        assert!(hides_phone_top_bar(&Route::Settings));
        assert!(hides_phone_top_bar(&Route::SettingsSection(0)));
        assert!(!hides_phone_top_bar(&Route::Home));
        assert!(!hides_phone_top_bar(&Route::Explore));
    }

    #[test]
    fn a_profile_shares_its_canonical_url() {
        // The share glyph copies the same URL the profile menu's Link row does.
        let url = crate::shell::profile_menu::profile_url("ada");
        assert!(
            url == "https://x.com/ada" || url == "https://x.com/ada/",
            "{url}"
        );
    }

    use super::hides_compose_fab;
    use crate::ui::nav::Route;

    #[test]
    fn the_fab_stays_on_timelines_and_hides_on_pages_that_own_the_bottom_edge() {
        assert!(!hides_compose_fab(&Route::Home));
        assert!(!hides_compose_fab(&Route::Notifications));
        assert!(!hides_compose_fab(&Route::Profile(String::from("xeng"))));
        assert!(hides_compose_fab(&Route::Settings));
    }
}

#[cfg(test)]
mod bar_metrics_tests {
    use crate::ui::tokens;

    #[test]
    fn the_phone_bar_totals_480() {
        // 16 + 32 avatar + 24 gap + 248 pill + 144 action + 16 = 480, which is
        // x-web's 72..320 pill at a 480px client.
        let total = 16.0 + 32.0 + 24.0 + 248.0 + 144.0 + 16.0;
        assert_eq!(total, 480.0);
        assert_eq!(f32::from(tokens::size::PHONE_BAR_ACTION()), 144.0);
    }

    #[test]
    fn the_phone_bar_gap_puts_the_pill_on_72() {
        // 16 outset + 32 avatar + 24 gap = 72, x-web's pill left edge.
        let inset = f32::from(tokens::size::PHONE_BAR_INSET());
        let avatar = f32::from(tokens::avatar::SM());
        let gap = f32::from(tokens::size::PHONE_BAR_GAP());
        assert_eq!(inset + avatar + gap, 72.0);
    }

    #[test]
    fn the_phone_pill_sits_in_the_bar() {
        // 43px inside a 53px bar, centred, is x-web's 5..48.
        let bar = f32::from(tokens::size::COMPACT_HEADER());
        let pill = f32::from(tokens::size::PHONE_PILL());
        assert_eq!(bar, 53.0);
        assert_eq!(pill, 43.0);
        assert_eq!((bar - pill) / 2.0, 5.0);
        assert_eq!(f32::from(tokens::size::PHONE_BAR_INSET()), 16.0);
    }

    #[test]
    fn the_phone_bar_is_x_webs_height() {
        // x-web's mobile bar is 53px tall (the 480 captures), not the 49px our
        // earlier measurement gave.
        assert_eq!(f32::from(tokens::size::COMPACT_HEADER()), 53.0);
    }
}
