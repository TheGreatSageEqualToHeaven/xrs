//! Desktop left navigation rail: destinations, the Post button and the account
//! switcher.
//!
//! Geometry follows x-web's left column (x-web measurements, re-measured
//! against the live DOM): a 72px icon nav, 259px with labels when the window
//! is wide enough, 50px/58px destination rows stacked under a 58px logo row,
//! and the account cell pinned to the bottom. The destinations are x-web's
//! Nov-2026 primary navigation in its shipped order (dom/home.html).

use std::rc::Rc;

use crate::ui::a11y::Named;
use crate::{
    data::{BadgeCounts, User, fixtures},
    service::{self, AuthState},
    shell::{layout, more_menu},
    ui::{
        components::{
            avatar::avatar,
            badge,
            button::{ButtonSize, ButtonVariant, button},
        },
        icons::{Icon, icon_el},
        nav::{self, Route},
        theme::Pal,
        tokens::{self, WithTextStyle},
    },
};
use gpui::{
    AnyElement, App, IntoElement, MouseButton, ParentElement, Pixels, Point, Styled, Window, div,
    point,
    prelude::{FluentBuilder, InteractiveElement, StatefulInteractiveElement},
};

/// One rail destination: its label, the two glyphs it swaps between and where
/// it goes. Destinations x-web lists but we do not have a page for yet open the
/// closest route we do have (More is Settings).
pub(crate) struct Destination {
    label: &'static str,
    icon: Icon,
    selected_icon: Icon,
    route: Route,
    /// The row opens a popover instead of navigating (x-web's More menu).
    opens_menu: bool,
}

impl Destination {
    fn glyph(&self, selected: bool) -> Icon {
        if selected {
            self.selected_icon
        } else {
            self.icon
        }
    }
}

/// The compact layout's drawer rows: the same eleven destinations, without the
/// account switcher (that menu is out of scope), so the rail and the drawer can
/// never disagree about the app's navigation.
pub(crate) fn drawer_destinations() -> Vec<(&'static str, Icon, Icon, Route)> {
    destinations()
        .iter()
        .map(|destination| {
            (
                destination.label,
                destination.icon,
                destination.selected_icon,
                destination.route.clone(),
            )
        })
        .collect()
}

/// x-web's primary navigation, in its Nov-2026 order.
fn destinations() -> [Destination; 11] {
    [
        Destination {
            label: "Home",
            icon: Icon::Home,
            selected_icon: Icon::HomeFilled,
            route: Route::Home,
            opens_menu: false,
        },
        Destination {
            label: "Explore",
            icon: Icon::Search,
            selected_icon: Icon::SearchFilled,
            route: Route::Explore,
            opens_menu: false,
        },
        Destination {
            label: "Notifications",
            icon: Icon::Notifications,
            selected_icon: Icon::NotificationsFilled,
            route: Route::Notifications,
            opens_menu: false,
        },
        Destination {
            label: "Follow",
            icon: Icon::FollowPlus,
            selected_icon: Icon::FollowPlus,
            route: Route::Follow,
            opens_menu: false,
        },
        Destination {
            label: "Chat",
            icon: Icon::Messages,
            selected_icon: Icon::MessagesFilled,
            route: Route::WebPage(super::webview::CHAT_URL.to_owned()),
            opens_menu: false,
        },
        Destination {
            label: "Calls",
            icon: Icon::Calls,
            selected_icon: Icon::Calls,
            route: Route::Calls,
            opens_menu: false,
        },
        Destination {
            label: "Grok",
            icon: Icon::Grok,
            selected_icon: Icon::GrokFilled,
            route: Route::Grok,
            opens_menu: false,
        },
        Destination {
            label: "History",
            icon: Icon::History,
            selected_icon: Icon::BookmarksFilled,
            route: Route::History,
            opens_menu: false,
        },
        Destination {
            label: "Premium",
            icon: Icon::Premium,
            selected_icon: Icon::Premium,
            route: Route::Premium,
            opens_menu: false,
        },
        Destination {
            label: "Profile",
            icon: Icon::Profile,
            selected_icon: Icon::ProfileFilled,
            route: Route::Profile(String::new()),
            opens_menu: false,
        },
        Destination {
            label: "More",
            icon: Icon::MoreCircle,
            selected_icon: Icon::MoreCircle,
            route: Route::Settings,
            opens_menu: true,
        },
    ]
}

/// Focusable rail controls, in tab order: the logo, the eleven destinations, the
/// Post button and the account cell at the bottom (x-web's own Tab run ends
/// Home … More, Post, Account menu).
pub const FOCUS_COUNT: usize = 14;

/// The Post button's and the account cell's handles inside that range. They
/// are separate stops: the two rows used to share the last handle, so one of
/// them was dropped from the Tab run.
pub const POST_FOCUS: usize = FOCUS_COUNT - 2;
pub const ACCOUNT_FOCUS: usize = FOCUS_COUNT - 1;

/// How tall the rail's own chrome is: the logo row, the Post button and its
/// top margin, the account cell and the rail's bottom padding.
fn chrome_height() -> Pixels {
    tokens::size::RAIL_LOGO()
        + tokens::space::XL()
        + tokens::size::POST_BUTTON()
        + tokens::size::ACCOUNT_CELL()
        + tokens::space::MD()
}

/// The rail's vertical room: the window content less the titlebar and, while
/// it is up, the offline strip above the page.
fn available_height(window: &Window) -> Pixels {
    let chrome = tokens::size::TITLEBAR()
        + if service::is_offline() {
            tokens::size::OFFLINE_BANNER()
        } else {
            Pixels::ZERO
        };
    (window.viewport_size().height - chrome).max(Pixels::ZERO)
}

/// The row pitch and how many destinations fit above the Post button and the
/// account cell.
///
/// x-web keeps its 58.25px pitch while the whole set fits, then drops to the
/// 50.3px compact rows and removes destinations from the bottom as the window
/// shortens (live heights: 12 rows at 850, 11 at 800, 10 at 750, 9 at 700, 8
/// at 650, 7 at 600). Ours keeps More in the last slot, so the menu behind
/// Settings never falls off a snapped window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RailRows {
    /// The row pitch to stack destinations on.
    pub pitch: Pixels,
    /// How many destinations paint (the last one is More when truncated).
    pub shown: usize,
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the budget is clamped at zero and the count is floor()ed before the cast"
)]
pub(crate) fn fitting_rows(height: Pixels) -> RailRows {
    let budget = (height - chrome_height()).max(Pixels::ZERO);
    let count = destinations().len();
    let wide = tokens::size::NAV_ITEM_WIDE_PITCH();
    if f32::from(budget) >= f32::from(wide) * count as f32 {
        return RailRows {
            pitch: wide,
            shown: count,
        };
    }
    let compact = tokens::size::NAV_ITEM_PITCH();
    let fits = (f32::from(budget) / f32::from(compact)).floor() as usize;
    RailRows {
        pitch: compact,
        shown: fits.clamp(1, count),
    }
}

/// Draws the left rail: logo, destinations, Post button and account cell.
///
/// Every control is a tab stop that paints x-web's focus-visible ring, so the
/// whole rail can be driven from the keyboard.
#[expect(
    clippy::too_many_lines,
    reason = "the rail's rows, widths and pinned footer are built in one place"
)]
pub fn rail(
    active: &Route,
    expanded: bool,
    pal: Pal,
    focus: &[gpui::FocusHandle],
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let slot = if expanded {
        tokens::size::RAIL_EXPANDED()
    } else {
        tokens::size::RAIL_COLLAPSED()
    };
    // The nav column inside the slot: x-web's labelled nav is 259px and its
    // icon nav 72px, 3-4px wider than the slot the placement reserves, so it
    // runs into the gap and leaves x-web's 8-9px to the column (tokens).
    let nav = if expanded {
        tokens::size::RAIL_NAV_EXPANDED()
    } else {
        tokens::size::RAIL_NAV_COLLAPSED()
    };
    // The destinations shrink with the window: x-web drops from its 58.25
    // pitch to 50.25 and then removes rows from the bottom, so the account
    // cell never leaves the viewport (see `fitting_rows`).
    let available = available_height(window);
    let rows = fitting_rows(available);
    let row_height = if rows.pitch == tokens::size::NAV_ITEM_WIDE_PITCH() {
        tokens::size::NAV_ITEM_WIDE()
    } else {
        tokens::size::NAV_ITEM_PITCH()
    };
    let all = destinations();
    let visible: Vec<(usize, &Destination)> = if rows.shown >= all.len() {
        all.iter().enumerate().collect()
    } else {
        // More is the rail's only route to Settings, so it keeps the last
        // slot while the destinations above it fall away.
        all.iter()
            .enumerate()
            .take(rows.shown.saturating_sub(1))
            .chain(all.iter().enumerate().skip(all.len() - 1))
            .collect()
    };
    let block = if rows.pitch == tokens::size::NAV_ITEM_WIDE_PITCH() {
        destinations_height(expanded)
    } else {
        gpui::px(f32::from(rows.pitch) * rows.shown as f32)
    };
    let row_step = if rows.shown > 1 {
        f32::from(row_height)
            + (f32::from(block) - f32::from(row_height) * rows.shown as f32)
                / (rows.shown - 1) as f32
    } else {
        f32::from(row_height)
    };
    // The rail's left edge and the strip above it, for the two popovers' anchors:
    // x-web hangs both panels off the nav's left edge (live 1280 DOM).
    let width = window.viewport_size().width;
    let nav_left = layout::group_inset(width, layout::breakpoint(width), active);
    let chrome = tokens::size::TITLEBAR()
        + if service::is_offline() {
            tokens::size::OFFLINE_BANNER()
        } else {
            Pixels::ZERO
        };
    let account_anchor = account_menu_anchor(nav_left, available, chrome);
    // One read of the unread counts for the whole rail: the inbox and Chat
    // glyphs both take their bubble from it.
    let badges = service::badge::counts(cx);
    div()
        .id("rail")
        .w(slot)
        .h_full()
        .flex_none()
        // The rail paints its own fill: a partially repainted frame must never
        // leave a stale background behind the icons.
        .bg(pal.bg)
        .flex()
        .flex_col()
        .child(
            div()
                .id("rail-nav")
                .role(gpui::Role::Navigation)
                .aria_label("Main navigation")
                .accessibility_id("xrs-navigation")
                .w(nav)
                .h_full()
                .flex_none()
                .flex()
                .flex_col()
                .items_center()
                .pb(tokens::space::MD())
                .when(expanded, Styled::items_start)
                .child(logo(expanded, pal, focus.first(), window))
        // The destinations live in one fixed-height block: gpui rounds a row's
        // style height to a device pixel, so x-web's 50.25px pitch is spread by
        // justify-between over 11 * 50.25 rounded up (553), which puts the Post
        // button on the reference's row 619 instead of 616.
        .child(
            div()
                .w_full()
                .h(block)
                .flex_none()
                .flex()
                .flex_col()
                .items_center()
                .justify_between()
                .when(expanded, Styled::items_start)
                .children(visible.into_iter().enumerate().map(|(row, (ix, dest))| {
                    let menu_anchor = destination_menu_anchor(
                        nav_left,
                        chrome + tokens::size::RAIL_LOGO(),
                        row_step,
                        row,
                        row_height,
                    );
                    nav_item(
                        ix,
                        dest,
                        active,
                        expanded,
                        pal,
                        badges,
                        focus.get(ix + 1),
                        row_height,
                        menu_anchor,
                        window,
                    )
                })),
        )
        .child(compose_button(
            expanded,
            pal,
            focus.get(POST_FOCUS),
            window,
        ))
                .child(bottom_slot(
                    expanded,
                    pal,
                    focus.get(ACCOUNT_FOCUS),
                    account_anchor,
                    window,
                    cx,
                )),
        )
}

/// The height of the destinations block.
///
/// x-web pitches its destinations at 58.25px whether or not the labels show:
/// at 1000, 1100 and 1200 the icon-only rows still stand 58.3 apart, with a
/// 50.25 pill centred in each, and the block runs from 58 to 699. The block is
/// the rounded-up total so justify-between spreads the fraction (11 rows ->
/// 641), which puts the Post button on the reference's row.
pub fn destinations_height(_expanded: bool) -> Pixels {
    let count = destinations().len() as f32;
    gpui::px((f32::from(tokens::size::NAV_ITEM_WIDE_PITCH()) * count).ceil())
}

/// The account menu's anchor: the button's left edge, [`ACCOUNT_MENU_LIFT`]
/// above its top. x-web's live 1280 DOM puts the 300px panel's bottom-left on
/// the button's left (8) and 10px above the button's top (822.9), so the panel
/// floats just clear of the pill instead of hanging off the pointer.
///
/// [`ACCOUNT_MENU_LIFT`]: tokens::size::ACCOUNT_MENU_LIFT
fn account_menu_anchor(nav_left: Pixels, body_height: Pixels, chrome: Pixels) -> Point<Pixels> {
    point(
        nav_left,
        chrome + body_height
            - tokens::space::MD()
            - tokens::size::ACCOUNT_CELL()
            - tokens::size::ACCOUNT_MENU_LIFT(),
    )
}

/// A destination row's menu anchor: its bottom-left on the nav's left edge.
/// x-web's live 1280 More panel has its bottom-left on the row's left (8) and
/// the row's bottom (698.8), growing upwards from the last destination.
fn destination_menu_anchor(
    nav_left: Pixels,
    top: Pixels,
    row_step: f32,
    row: usize,
    row_height: Pixels,
) -> Point<Pixels> {
    point(
        nav_left,
        top + gpui::px(row_step * row as f32 + f32::from(row_height)),
    )
}

/// The X logo above the destinations; it always opens Home.
fn logo(
    expanded: bool,
    pal: Pal,
    focus: Option<&gpui::FocusHandle>,
    window: &Window,
) -> impl IntoElement {
    div()
        .id("rail-logo")
        .w_full()
        .h(tokens::size::RAIL_LOGO())
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .when(expanded, |el| el.justify_start().pl(tokens::space::MD()))
        .child(
            div()
                .id("rail-logo-button")
                .named(gpui::Role::Link, "X")
                .size(tokens::size::NAV_ITEM())
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .hover(move |style| style.bg(pal.hover))
                .when_some(focus, |el, handle| {
                    crate::ui::components::track_focus_ring(el, Some(handle), window, pal)
                })
                // The press lands before focus moves, so the ring clears
                // for this click exactly as x-web's :focus-visible drops it.
                .on_mouse_down(MouseButton::Left, |_, _, _| {
                    crate::ui::focus_visible::note_pointer();
                })
                .on_click(|_, _, cx| nav::navigate(cx, Route::Home))
                .child(icon_el(Icon::BrandX, pal.fg, tokens::icon::LOGO())),
        )
}

/// The `XRS_RAIL_STATE=hover:N|pressed:N` screenshot aid: a run has no
/// pointer, so one destination row's wash is otherwise unreachable. `N` is
/// the destination's index in `destinations()` (0 Home, 1 Explore, ...).
///
/// Both states paint the same wash: x-web's rail rows only ever paint the 10%
/// hover (r82), and neither the legacy bundle nor the x-commerce sheet carries
/// an `:active` rule for a rail row, so a held row keeps the hover fill
/// instead of deepening. The aid still parses `pressed` so a held capture can
/// be taken, and it reads the same as `hover`.
fn forced_rail_state(index: usize) -> Option<crate::ui::components::row_state::RowState> {
    rail_state_from(&crate::dev_aid::value("XRS_RAIL_STATE")?, index)
}

/// The alpha a pinned state paints. There is no held step: `pressed` reads
/// the same as `hover`, because x-web's rail draws no `:active` wash.
fn rail_state_wash(_state: crate::ui::components::row_state::RowState) -> f32 {
    tokens::alpha::WASH
}

/// The parse behind `forced_rail_state`, so the aid's grammar is testable
/// without touching the process environment.
pub(crate) fn rail_state_from(
    spec: &str,
    index: usize,
) -> Option<crate::ui::components::row_state::RowState> {
    use crate::ui::components::row_state::RowState;
    let (kind, value) = spec.trim().split_once(':')?;
    if value.trim().parse::<usize>().ok()? != index {
        return None;
    }
    match kind.trim() {
        "hover" => Some(RowState::Hover),
        "pressed" => Some(RowState::Pressed),
        _ => None,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "a destination row needs its data, selection, breakpoint, palette, badge and focus"
)]
fn nav_item(
    ix: usize,
    dest: &Destination,
    active: &Route,
    expanded: bool,
    pal: Pal,
    badges: BadgeCounts,
    focus: Option<&gpui::FocusHandle>,
    row_height: Pixels,
    menu_anchor: Point<Pixels>,
    window: &Window,
) -> impl IntoElement {
    let selected = same_route(active, &dest.route);
    let route = dest.route.clone();
    let opens_menu = dest.opens_menu;
    // Notifications and Chat are the two badged destinations.
    let badge = badge::route_count(&dest.route, badges);
    let glyph = |selected: bool| {
        let icon = icon_el(dest.glyph(selected), pal.fg, tokens::icon::NAV()).into_any_element();
        match badge {
            Some(count) => badge::badged(icon, count, pal),
            None => icon,
        }
    };
    // x-web's anchor spans the row, but the pill it paints on hover and
    // focus is the content box: a 26.25 glyph with 12px above and below
    // (50.25 tall) centred in the 58.25 row, so neighbouring washes keep
    // their gap.
    let pill = div()
        .flex()
        .items_center()
        .rounded(tokens::radius::PILL())
        .text_color(pal.fg)
        // x-web's dark rail row hovers to the foreground at 10%
        // (rgba(231,233,234,0.1)), not to white; the foreground mix is right in
        // every theme, and the live pill never deepens while held.
        .hover(move |style| style.bg(tokens::with_alpha(pal.fg, tokens::alpha::WASH)))
        .when_some(forced_rail_state(ix), move |el, state| {
            el.bg(tokens::with_alpha(pal.fg, rail_state_wash(state)))
        });
    let pill = if expanded {
        pill.max_w_full()
            .h(tokens::size::NAV_ITEM_PITCH())
            .px(tokens::space::MD())
            .gap(tokens::space::XL())
            .child(glyph(selected))
            .child(
                div()
                    .with_text(tokens::type_scale::TITLE())
                    .font_weight(if selected {
                        tokens::weight::BOLD
                    } else {
                        tokens::weight::REGULAR
                    })
                    .child(dest.label),
            )
    } else {
        // The icon-only rail keeps x-web's 50.25 circle inside the same 58px
        // row the labelled rail uses, so the pitch never changes.
        pill.w(tokens::size::NAV_ITEM_PITCH())
            .h(tokens::size::NAV_ITEM_PITCH())
            .justify_center()
            .child(glyph(selected))
    };
    let ring = focus.is_some_and(|handle| handle.is_focused(window))
        && crate::ui::focus_visible::ring_paints();
    let pill = pill.relative().when(ring, |el| {
        el.child(crate::ui::components::focus_outline(pal))
    });
    // The row's stop, handed to the More menu so Escape can return to it.
    let return_focus = focus.cloned();
    div()
        .id(("rail-nav", ix))
        // x-web's collapsed row carries no title tooltip; the destination is
        // named by its aria-label (the live DOM's nav links have no `title`).
        .named(if opens_menu { gpui::Role::Button } else { gpui::Role::Link }, dest.label)
        .when_some(focus, InteractiveElement::track_focus)
        .flex()
        .items_center()
        .h(row_height)
        .on_mouse_down(MouseButton::Left, |_, _, _| {
            crate::ui::focus_visible::note_pointer();
        })
        .on_click(move |_, _, cx| {
            if opens_menu {
                // Escape hands the keyboard back to this row.
                more_menu::open(menu_anchor, return_focus.clone(), cx);
            } else {
                nav::navigate(cx, route.clone());
            }
        })
        .child(pill)
}

/// The Post button: a full-width pill with labels, the round compose glyph when
/// collapsed. Its colours invert with the theme, like x-web's primary button.
fn compose_button(
    expanded: bool,
    pal: Pal,
    focus: Option<&gpui::FocusHandle>,
    window: &Window,
) -> impl IntoElement {
    // The capture aid (`XRS_PILL_STATE`) pins the pointer state, so the
    // Post pill's hover and held fills can be compared without a pointer.
    let rest = match crate::ui::components::button::forced_pill_state() {
        Some(crate::ui::components::button::PillState::Hover) => pal.inverted_hover,
        Some(crate::ui::components::button::PillState::Pressed) => pal.inverted_pressed,
        None => pal.inverted,
    };
    div()
        .id("rail-post")
        .named(gpui::Role::Button, "Post")
        // 19.5 under the destinations block in both rail widths (the live
        // icon-only rail puts the Post circle on 718.8).
        .flex_none()
        .mt(tokens::space::XL())
        .h(tokens::size::POST_BUTTON())
        .rounded(tokens::radius::PILL())
        .bg(rest)
        .flex()
        .items_center()
        .justify_center()
        .text_color(pal.bg)
        .with_text(tokens::type_scale::BODY_LARGE())
        .font_weight(tokens::weight::BOLD)
        // The live rail pill washes to rgb(39, 44, 48) — 10% white over the
        // fill — and its label keeps full contrast, so the hover is a fill
        // colour rather than an opacity on the whole pill.
        .hover(move |style| style.bg(pal.inverted_hover))
        // x-web's button table deepens the inverted fill while held: the
        // white pill goes 90% to 80% and the light theme's black one 80% to
        // 70% (web-ui.md S1.4), which is what `inverted_pressed` composites.
        .active(move |style| style.bg(pal.inverted_pressed))
        .when_some(focus, |el, handle| {
            el.track_focus(handle)
                .when(handle.is_focused(window), |el| {
                    el.shadow(tokens::shadow::focus_ring(tokens::ring_color(pal.fg)))
                })
        })
        .on_mouse_down(MouseButton::Left, |_, _, _| {
            crate::ui::focus_visible::note_pointer();
        })
        .on_click(|_, _, cx| {
            nav::navigate(
                cx,
                Route::Compose {
                    reply_to: None,
                    quote: None,
                },
            );
        })
        .when(expanded, |el| {
            el.w(tokens::size::POST_BUTTON_WIDE())
                .mr_auto()
                .child("Post")
        })
        .when(!expanded, |el| {
            el.w(tokens::size::POST_BUTTON()).child(icon_el(
                Icon::Compose,
                pal.bg,
                tokens::icon::NAV(),
            ))
        })
}

/// Everything pinned to the bottom of the rail: the Settings-only log-out
/// action, then either the account cell or the sign-in button.
fn bottom_slot(
    expanded: bool,
    pal: Pal,
    focus: Option<&gpui::FocusHandle>,
    account_anchor: Point<Pixels>,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let slot = div()
        .w_full()
        .flex_none()
        .mt_auto()
        .flex()
        .flex_col()
        .items_center()
        .when(expanded, Styled::items_start);
    slot.child(match service::auth_state(cx) {
        AuthState::LoggedOut | AuthState::Expired | AuthState::Unknown => {
            login_button(expanded, pal)
        }
        AuthState::LoggingIn => loading_label(expanded, pal),
        AuthState::Error(message) => error_label(&message, expanded, pal),
        AuthState::LoggedIn(_) => {
            account_switcher(cx, expanded, pal, focus, account_anchor, window)
        }
    })
    .into_any_element()
}

fn account_switcher(
    cx: &App,
    expanded: bool,
    pal: Pal,
    focus: Option<&gpui::FocusHandle>,
    anchor: Point<Pixels>,
    window: &Window,
) -> AnyElement {
    match account_identity(cx) {
        Some(user) => account_cell(&user, expanded, pal, focus, anchor, window),
        None => account_loading_cell(expanded, pal, anchor),
    }
}

/// Name, handle and avatar for the account cell: the live viewer once the
/// service resolved it, the sample account while signed out, and nothing while
/// a signed-in profile is still loading.
fn account_identity(cx: &App) -> Option<User> {
    if let Some(user) = service::viewer(cx) {
        return Some(user);
    }
    if service::is_logged_in(cx) {
        return None;
    }
    Some(fixtures::me())
}

fn account_cell(
    user: &User,
    expanded: bool,
    pal: Pal,
    focus: Option<&gpui::FocusHandle>,
    anchor: Point<Pixels>,
    window: &Window,
) -> AnyElement {
    // The cell's stop, handed to the switcher so Escape can return to it.
    let return_focus = focus.cloned();
    crate::ui::components::track_focus_ring(
        div()
        .id("account-switcher")
        .named(gpui::Role::Button, "Account menu")
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            crate::shell::account_menu::open(anchor, return_focus.clone(), cx);
        })
        // x-web's collapsed account pill is 64x64 (40px avatar + 12px a
        // side): its avatar's bottom edge sits 24px above the rail's bottom
        // (home.png, row 875 of 900). The old 8px padding put ours 4px low.
        // The labelled pill spans the rail's 259px nav, the icon pill stays
        // the 64px circle centred in the 72px rail (live 1280/1250 DOM).
        .when(expanded, Styled::w_full)
        .when(!expanded, |el| el.w(tokens::size::ACCOUNT_CELL()))
        .p(tokens::space::MD())
        .rounded(tokens::radius::PILL())
        .flex()
        .items_center()
        // x-web leaves 12px between the avatar and the two text lines (the
        // name starts on 79.5 after an avatar ending on 67.5).
        .gap(tokens::space::MD())
        .hover(move |style| style.bg(tokens::with_alpha(pal.fg, tokens::alpha::WASH)))
        .child(avatar(user, tokens::avatar::MD(), pal))
        .when(expanded, |el| {
            el.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .with_text(tokens::type_scale::BODY())
                            .font_weight(tokens::weight::BOLD)
                            .truncate()
                            .child(crate::ui::text::display(&user.name)),
                    )
                    .child(
                        div()
                            // Both lines are 15/20 on x-web; the handle is
                            // the secondary grey.
                            .with_text(tokens::type_scale::BODY())
                            .text_color(pal.fg_secondary)
                            .truncate()
                            .child(format!(
                                "@{}",
                                crate::ui::text::sanitize(&user.screen_name)
                            )),
                    ),
            )
            .child(icon_el(Icon::More, pal.fg_secondary, tokens::icon::SM()))
        }),
        focus,
        window,
        pal,
    )
    .into_any_element()
}

/// The account cell while a signed-in profile is still being fetched.
fn account_loading_cell(expanded: bool, pal: Pal, anchor: Point<Pixels>) -> AnyElement {
    div()
        .id("account-switcher")
        .named(gpui::Role::Button, "Account menu")
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            // The loading cell is a pointer-only state, so there is no stop to
            // hand back to.
            crate::shell::account_menu::open(anchor, None, cx);
        })
        .when(expanded, Styled::w_full)
        .when(!expanded, |el| el.w(tokens::size::ACCOUNT_CELL()))
        .p(tokens::space::MD())
        .rounded(tokens::radius::PILL())
        .flex()
        .items_center()
        .gap(tokens::space::SM())
        .child(avatar(&User::default(), tokens::avatar::MD(), pal))
        .when(expanded, |el| {
            el.child(
                div()
                    .with_text(tokens::type_scale::CAPTION())
                    .text_color(pal.fg_secondary)
                    .child("Loading account…"),
            )
        })
        .into_any_element()
}

/// Signed-out affordance where the account cell sits.
fn login_button(expanded: bool, pal: Pal) -> AnyElement {
    if expanded {
        button(
            "rail-login",
            "Log in",
            ButtonVariant::Primary,
            ButtonSize::Lg,
            pal,
            Some(Rc::new(|_, cx| service::login(cx))),
        )
    } else {
        div()
            .id("rail-login-icon")
            .size(tokens::size::BUTTON_LARGE())
            .rounded(tokens::radius::PILL())
            .bg(pal.fg)
            .flex()
            .items_center()
            .justify_center()
            .child(icon_el(Icon::Profile, pal.bg, tokens::icon::NAV()))
            .on_click(|_, _, cx| service::login(cx))
            .into_any_element()
    }
}

fn loading_label(expanded: bool, pal: Pal) -> AnyElement {
    div()
        .with_text(tokens::type_scale::SMALL())
        .text_color(pal.fg_secondary)
        .p(tokens::space::SM())
        .child(if expanded { "Logging in…" } else { "…" })
        .into_any_element()
}

fn error_label(message: &str, expanded: bool, pal: Pal) -> AnyElement {
    div()
        .with_text(tokens::type_scale::CAPTION())
        .text_color(pal.destructive)
        .p(tokens::space::SM())
        .child(if expanded {
            message.to_owned()
        } else {
            String::from("!")
        })
        .into_any_element()
}

fn same_route(a: &Route, b: &Route) -> bool {
    core::mem::discriminant(a) == core::mem::discriminant(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    #[test]
    fn the_rail_pitch_lands_on_the_reference_rows() {
        // The live rail pitches at 58.25 in both widths: 11 rows round up to
        // 641 (58..699), and the Post button follows 20px later on 719. The
        // icon-only rail at 1000, 1100 and 1200 measures exactly that.
        for expanded in [false, true] {
            assert_eq!(destinations_height(expanded), px(641.0));
            let post_top = f32::from(tokens::size::RAIL_LOGO())
                + f32::from(destinations_height(expanded))
                + f32::from(tokens::space::XL());
            assert!((post_top - 719.0).abs() <= 0.5, "post top {post_top}");
        }
    }

    #[test]
    fn the_tab_order_matches_x_webs_rail() {
        // x-web's Tab run at 1280: the logo, Home, Explore, Notifications,
        // Follow, Direct Messages, Calls, Grok, History, Premium, Profile, More,
        // then Post and the account menu.
        let labels: Vec<&str> = destinations().iter().map(|dest| dest.label).collect();
        assert_eq!(
            labels,
            [
                "Home",
                "Explore",
                "Notifications",
                "Follow",
                "Chat",
                "Calls",
                "Grok",
                "History",
                "Premium",
                "Profile",
                "More"
            ]
        );
        // logo + eleven destinations + Post + the account cell
        assert_eq!(FOCUS_COUNT, 14);
    }

    #[test]
    fn the_rail_state_aid_pins_one_row() {
        use super::{rail_state_from, rail_state_wash};
        use crate::ui::components::row_state::RowState;
        assert_eq!(rail_state_from("hover:2", 2), Some(RowState::Hover));
        assert_eq!(rail_state_from("pressed:0", 0), Some(RowState::Pressed));
        assert_eq!(rail_state_from("hover:2", 3), None);
        assert_eq!(rail_state_from("pressed", 0), None);
        assert_eq!(rail_state_from("hover:x", 0), None);
        // A held row keeps the hover wash: x-web's rail rows carry no
        // `:active` fill, so there is no deeper step to paint.
        assert_eq!(
            rail_state_wash(RowState::Pressed),
            rail_state_wash(RowState::Hover)
        );
        assert_eq!(rail_state_wash(RowState::Hover), tokens::alpha::WASH);
    }

    #[test]
    fn the_post_and_account_rows_take_their_own_tab_stops() {
        // The logo is 0, the destinations 1..=11, then Post and the account
        // cell; x-web's run ends "Home … More, Post, Account menu".
        use super::{ACCOUNT_FOCUS, FOCUS_COUNT, POST_FOCUS};
        assert_eq!(POST_FOCUS, 12);
        assert_eq!(ACCOUNT_FOCUS, 13);
        assert_eq!(ACCOUNT_FOCUS + 1, FOCUS_COUNT);
    }

    #[test]
    fn the_rail_shortens_like_x_webs() {
        // The rail's room is the window less the titlebar (32). x-web keeps
        // its 58.25 pitch while 11 rows fit and then drops to 50.25, removing
        // rows from the bottom (More keeps the last slot) as the window
        // shortens. One more row never fits in the same body.
        let wide = tokens::size::NAV_ITEM_WIDE_PITCH();
        let compact = tokens::size::NAV_ITEM_PITCH();
        for (body, pitch, shown) in [
            (868.0, wide, 11),    // 900 window
            (788.0, compact, 11), // 820, the app's default
            (718.0, compact, 10), // 750
            (668.0, compact, 9),  // 700
            (618.0, compact, 8),  // 650
            (568.0, compact, 7),  // 600
            (468.0, compact, 5),  // 500, the window minimum
        ] {
            let rows = fitting_rows(px(body));
            assert_eq!(rows.pitch, pitch, "body {body}");
            assert_eq!(rows.shown, shown, "body {body}");
            let used = chrome_height() + px(f32::from(pitch) * shown as f32);
            assert!(used <= px(body), "body {body} uses {used:?}");
            let one_more = chrome_height() + px(f32::from(pitch) * (shown + 1) as f32);
            assert!(one_more > px(body), "body {body} has room for more");
        }
    }

    #[test]
    fn the_rail_popovers_hang_off_the_navs_left_edge() {
        // x-web's live 1280 DOM: the account panel's bottom-left is [8, 812.9]
        // — the 259px button's left, 10px above its 822.9 top — and the More
        // panel's is [8, 698.8], the More row's bottom-left. Ours computes the
        // same corners from the rail's own geometry: a 1280x820 window has a
        // 788px body, so the account anchor is 32 + 788 - 12 - 64 - 10 = 734, and
        // an 11-row labelled rail puts the last row's bottom on
        // 58 + 641 = 699 below the body top.
        let nav_left = px(15.0);
        let chrome = tokens::size::TITLEBAR();
        assert_eq!(
            account_menu_anchor(nav_left, px(788.0), chrome),
            point(nav_left, px(734.0))
        );
        let block = destinations_height(true);
        let row_height = tokens::size::NAV_ITEM_WIDE();
        let step = f32::from(row_height) + (f32::from(block) - f32::from(row_height) * 11.0) / 10.0;
        let anchor = destination_menu_anchor(nav_left, px(58.0), step, 10, row_height);
        assert_eq!(anchor, point(nav_left, px(58.0) + block));
        // The two corners match x-web's within a pixel in page coordinates
        // (the account button is 1.1px shorter than x-web's 65.1).
        assert!((f32::from(anchor.y) - 699.0).abs() < 0.5);
        assert!(
            (f32::from(account_menu_anchor(nav_left, px(788.0), chrome).y - chrome) - 702.0).abs()
                < 0.01
        );
    }

    #[test]
    fn a_labelled_row_keeps_the_pill_inside_x_webs_pitch() {
        // x-web's labelled anchor is 58.25 tall and its hover/focus pill is
        // 50.25 (a 26.25 glyph plus 12px a side), centred with 3.875 to
        // spare. The row keeps the taller box; only the pill paints.
        let row = f32::from(tokens::size::NAV_ITEM_WIDE());
        let pill = f32::from(tokens::size::NAV_ITEM_PITCH());
        assert_eq!(row, 58.0);
        assert_eq!(pill, 50.25);
        assert!(((row - pill) / 2.0 - 3.875).abs() < 0.01);
    }
}
