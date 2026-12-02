//! x-web's profile hover card: the card a pointer opens on an avatar or name.
//!
//! The card is a floating layer owned by the shell, like the post menu and the
//! More popover. A timeline row hands it the author's handle when the pointer
//! rests on the avatar or the display name; after `OPEN_DELAY` the card shows
//! the resolved profile - avatar, follow pill, name, handle, bio and counts -
//! and stays while the pointer is over it.
//!
//! Profiles come from `service::queries`: its session cache answers instantly,
//! and a handle it has not seen is fetched once before the card opens.

use std::time::Duration;

use gpui::{
    Anchor, AnyElement, App, Bounds, BoxShadow, Context, ElementId, Entity, Global, Pixels, Point,
    Render, Size, Window, anchored, deferred, div, point, prelude::*, px, size,
};

use crate::data::User;
use crate::service;
use crate::ui::components::Claim;
use crate::ui::components::avatar::{avatar, name_badges};
use crate::ui::components::button::follow_handler;
use crate::ui::components::button::{ButtonSize, ButtonVariant, button};
use crate::ui::components::rich_text::{nav_handler, rich_text};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle};

/// How long the pointer rests on an avatar or name before the card opens.
///
/// x-web's popover opens its card after 300ms when the caller asks for a
/// "short" delay and 600ms otherwise (and at once on a coarse pointer); the
/// profile's cards are the short kind.
const OPEN_DELAY: Duration = Duration::from_millis(300);

/// How long the card survives the pointer leaving the avatar or name.
///
/// The same popover starts a 300ms timer on the anchor's hover-out, so the
/// pointer can travel from the name onto the card without it vanishing; the
/// card's own hover-out runs the same timer.
const CLOSE_DELAY: Duration = Duration::from_millis(300);

/// What the pointer is resting on, and where the card should appear.
struct Pending {
    handle: String,
    position: Point<Pixels>,
    /// Identifies this hover, so a cancelled one cannot open a late card.
    sequence: u64,
}

/// The open card.
struct Open {
    user: User,
    position: Point<Pixels>,
    /// The viewer's mutual follows, which x-web names under the bio ("Followed
    /// by @a, @b and 2 others"), and whether that query has answered.
    followed_by: Vec<User>,
    followed_by_loaded: bool,
}

/// The floating profile card; installed once by the shell.
pub struct HoverCard {
    pending: Option<Pending>,
    open: Option<Open>,
    /// Whether the pointer is over the card itself, which keeps it open while
    /// it travels from the avatar to the card.
    over_card: bool,
    /// Set by the screenshot aid: a headless window has no pointer, so the
    /// card must not close itself on the first hover-out it sees.
    pinned: bool,
    sequence: u64,
    /// The panel's last laid-out size, recorded when it prepaints: the
    /// placement rule needs the height to know whether the card still fits
    /// below the pointer, and only the paint pass knows it.
    measured: Option<(Pixels, Pixels)>,
}

impl HoverCard {
    /// A closed card.
    pub fn new(_cx: &mut Context<'_, Self>) -> Self {
        Self {
            pending: None,
            open: None,
            over_card: false,
            pinned: false,
            sequence: 0,
            measured: None,
        }
    }

    /// Starts the open delay for a handle the pointer just entered.
    fn hover_in(&mut self, handle: &str, position: Point<Pixels>, cx: &mut Context<'_, Self>) {
        self.sequence = self.sequence.wrapping_add(1);
        let sequence = self.sequence;
        let subject = handle.to_owned();
        self.pending = Some(Pending {
            handle: subject.clone(),
            position,
            sequence,
        });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(OPEN_DELAY).await;
            let Some(position) = this
                .update(cx, |card, _| {
                    card.pending
                        .as_ref()
                        .filter(|pending| pending.sequence == sequence)
                        .map(|pending| pending.position)
                })
                .ok()
                .flatten()
            else {
                return;
            };
            cx.update(|cx| card_show(cx, &subject, position));
        })
        .detach();
    }

    /// Cancels the pending card, and closes the open one unless the pointer
    /// moved onto it.
    fn hover_out(&mut self, handle: &str, cx: &mut Context<'_, Self>) {
        if self.pinned {
            return;
        }
        self.sequence = self.sequence.wrapping_add(1);
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.handle.eq_ignore_ascii_case(handle))
        {
            self.pending = None;
        }
        let showing = self
            .open
            .as_ref()
            .is_some_and(|open| open.user.screen_name.eq_ignore_ascii_case(handle));
        if !showing {
            return;
        }
        // x-web's 300ms anchor (and card) hover-out timer: the card stays just
        // long enough for the pointer to reach it. A new hover bumps the
        // sequence, which keeps the timer from closing a later card.
        let sequence = self.sequence;
        let subject = handle.to_owned();
        cx.spawn(async move |card, cx| {
            cx.background_executor().timer(CLOSE_DELAY).await;
            card.update(cx, |card, cx| {
                if card.sequence != sequence || card.over_card {
                    return;
                }
                let showing = card
                    .open
                    .as_ref()
                    .is_some_and(|open| open.user.screen_name.eq_ignore_ascii_case(&subject));
                if showing {
                    card.open = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Shows the resolved card, replacing whatever was open.
    fn show(&mut self, user: User, position: Point<Pixels>, cx: &mut Context<'_, Self>) {
        if self.pending.is_none() && self.open.is_none() {
            return;
        }
        self.pending = None;
        self.over_card = false;
        self.open = Some(Open {
            user: user.clone(),
            position,
            followed_by: Vec::new(),
            followed_by_loaded: false,
        });
        Self::fetch_followed_by(user, cx);
        cx.notify();
    }

    /// Loads the viewer's mutual follows for the open card, the way the profile
    /// header does; the line is drawn only once the query answers.
    fn fetch_followed_by(user: User, cx: &mut Context<'_, Self>) {
        let viewer = match service::auth_state(cx) {
            service::AuthState::LoggedIn(Some(me)) => me.id,
            _ => String::new(),
        };
        if user.id.is_empty() || user.id == viewer {
            return;
        }
        let id = user.id.clone();
        cx.spawn(async move |card, cx| {
            let task = cx.update(|cx| service::fetch_followers_you_know(&id, cx));
            let users = task.await.unwrap_or_default();
            card.update(cx, |card, cx| {
                if let Some(open) = card.open.as_mut().filter(|open| open.user.id == id) {
                    open.followed_by = users;
                    open.followed_by_loaded = true;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Closes the card.
    fn close(&mut self, cx: &mut Context<'_, Self>) {
        self.pending = None;
        self.open = None;
        self.over_card = false;
        self.measured = None;
        cx.notify();
    }
}

impl Render for HoverCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        // x-web's narrow layout has no hover cards, and hiding it here also
        // covers a window shrunk while a card is open.
        if !hover_card_allowed(window.viewport_size().width) {
            return div().into_any_element();
        }
        let Some(open) = self.open.as_ref() else {
            return div().into_any_element();
        };

        let user = service::follow_store::render(&open.user, cx).into_owned();
        let measured = self.measured;
        // The card floats 12px off the pointer. Its placement flips to the
        // other side when the card would cross the window (see
        // `card_origin`); the height comes from the last paint, which is why
        // the wrapper below records it.
        let height = measured.map_or(Pixels::ZERO, |(_, height)| height);
        let position = card_origin(
            open.position,
            size(tokens::size::HOVER_CARD(), height),
            window.viewport_size(),
        );
        let pal = theme::pal(cx);
        let id = ElementId::Name(format!("hover-card-{}", user.screen_name).into());
        let panel = card_panel(&user, id, pal, open, cx);
        // A wrapper adds no layout; it only measures the panel so the next
        // paint can flip a card that does not fit. The update is skipped when
        // the size is unchanged, so the extra paint cannot loop.
        let weak = cx.weak_entity();
        let measuring = div()
            .on_children_prepainted(move |children: Vec<Bounds<Pixels>>, _, app| {
                let Some(bounds) = children.first() else {
                    return;
                };
                let size = (bounds.size.width, bounds.size.height);
                let Some(card) = weak.upgrade() else {
                    return;
                };
                card.update(app, |card, cx| {
                    if card.measured != Some(size) {
                        card.measured = Some(size);
                        cx.notify();
                    }
                });
            })
            .child(panel);
        deferred(
            anchored()
                .anchor(Anchor::TopLeft)
                .position(position)
                .snap_to_window_with_margin(tokens::space::SM())
                .child(measuring),
        )
        .priority(crate::shell::layer::Layer::HoverCard.priority())
        .into_any_element()
    }
}

/// Where the card's top-left goes for a pointer at `pointer` and a card of
/// `card`'s size.
///
/// x-web's popover prefers to open below-right of its anchor, but its
/// `_updatePosition` flips to the other side when the content does not fit on
/// the preferred one: horizontally it orients "start" (left of the anchor) when
/// the right side cannot hold the width, and vertically "up" when the space
/// below cannot hold the height. Our anchor is the pointer, so the card opens
/// at pointer + 12 and flips to end at pointer - 12 when the card would cross
/// the window's right or bottom edge. When neither side fits (a card larger
/// than the window) it is clamped inside, keeping `SM` clear.
///
/// The height is the panel's measured size; before the first paint it is zero,
/// which leaves the vertical side to the anchored layer's snap.
fn card_origin(pointer: Point<Pixels>, card: Size<Pixels>, window: Size<Pixels>) -> Point<Pixels> {
    let offset = tokens::size::HOVER_CARD_OFFSET();
    let margin = tokens::space::SM();
    let right = pointer.x + offset;
    let left = pointer.x - offset - card.width;
    let x = if right + card.width + margin <= window.width {
        right
    } else if left >= margin {
        left
    } else {
        clamped_axis(right, card.width, window.width)
    };
    let below = pointer.y + offset;
    let above = pointer.y - offset - card.height;
    // Before the first paint the height is zero: nothing to fit below, and the
    // anchored layer's snap covers the frame until the panel is measured.
    let y = if card.height <= Pixels::ZERO || below + card.height + margin <= window.height {
        below
    } else if above >= margin {
        above
    } else {
        clamped_axis(below, card.height, window.height)
    };
    point(x, y)
}

/// One axis of the clamp: the panel starts where the pointer (plus its offset)
/// puts it and is pulled back inside the window, keeping `SM` clear of both
/// edges.
fn clamped_axis(start: Pixels, extent: Pixels, window: Pixels) -> Pixels {
    let margin = tokens::space::SM();
    let far = (window - extent - margin).max(margin);
    start.clamp(margin, far)
}

/// The card itself: avatar and follow pill, identity, bio and counts.
fn card_panel(
    user: &User,
    id: ElementId,
    pal: Pal,
    open: &Open,
    cx: &mut Context<'_, HoverCard>,
) -> AnyElement {
    let claim = Claim::new();
    let bio_id = ElementId::Name(format!("hover-card-bio-{}", user.screen_name).into());
    div()
        .id(id)
        .w(tokens::size::HOVER_CARD())
        .flex()
        .flex_col()
        .gap(tokens::space::MD())
        // x-web's card draws no hairline, so its 16px inset is measured from
        // the card's outer edge; this one has a 1px border inside its 300px
        // box, and the padding below it is 15 so the avatar and the follow
        // pill still sit 16 from the edge, as they do on x.com.
        .p(tokens::space::LG())
        .px(tokens::space::LG() - tokens::space::HAIRLINE())
        .rounded(tokens::radius::CARD())
        .bg(pal.bg)
        .border_1()
        .border_color(pal.border)
        .shadow(card_shadow())
        .text_color(pal.fg)
        // A floating layer owns the pointer while it is open, and the card
        // stays up while the pointer is over it.
        .occlude()
        .on_hover(cx.listener(|card, hovered: &bool, _, cx| {
            if card.pinned {
                return;
            }
            card.over_card = *hovered;
            if !*hovered {
                // The card's own hover-out runs x-web's same 300ms timer.
                let handle = card
                    .open
                    .as_ref()
                    .map(|open| open.user.screen_name.clone())
                    .unwrap_or_default();
                card.hover_out(&handle, cx);
            }
        }))
        .child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .child(avatar(user, tokens::size::HOVER_CARD_AVATAR(), pal))
                .child(follow_pill(user, pal)),
        )
        .child(identity_block(user, pal))
        .when_some(user.bio.as_deref(), |element, bio| {
            element.child(
                div().with_text(tokens::type_scale::BODY()).child(rich_text(
                    bio_id,
                    bio,
                    pal,
                    nav_handler(),
                    claim.clone(),
                )),
            )
        })
        .when(
            open.followed_by_loaded && !open.followed_by.is_empty(),
            |element| {
                element.child(followed_by_line(
                    &open.followed_by,
                    &user.screen_name,
                    pal,
                ))
            },
        )
        .child(counts_row(user, pal))
        .child(profile_summary_pill(user, pal))
        .into_any_element()
}

/// The name, badges and handle under the card's avatar.
fn identity_block(user: &User, pal: Pal) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(tokens::space::XXS())
        .child(
            div()
                .flex()
                .items_center()
                .gap(tokens::space::XXS())
                .min_w_0()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        // x-web's card names the account at 15px bold, the
                        // same size as the bio and counts under it.
                        .with_text(tokens::type_scale::BODY())
                        .font_weight(tokens::weight::BOLD)
                        .child(crate::ui::text::display(&user.name)),
                )
                .child(name_badges(user, pal)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(tokens::space::XS())
                .child(
                    div()
                        .with_text(tokens::type_scale::BODY())
                        .text_color(pal.fg_secondary)
                        .child(format!("@{}", crate::ui::text::sanitize(&user.screen_name))),
                )
                .when(user.followed_by, |element| {
                    element.child(
                        div()
                            .px(tokens::space::XS())
                            .rounded(tokens::radius::SM())
                            .bg(pal.bg_tertiary)
                            .text_color(pal.fg_secondary)
                            .with_text(tokens::type_scale::CAPTION())
                            .child("Follows you"),
                    )
                }),
        )
        .into_any_element()
}

/// The "N Following  M Followers" row at the card's foot.
fn counts_row(user: &User, pal: Pal) -> AnyElement {
    div()
        .flex()
        .items_baseline()
        // x-web puts 20px between the two counts on the card, as on the
        // profile header.
        .gap(tokens::space::XL())
        .child(card_count(user.following_count, "Following", pal))
        .child(card_count(user.followers_count, "Followers", pal))
        .into_any_element()
}

/// "Followed by Ada, Bob and 2 others": x-web names the viewer's mutual
/// follows under the card's bio, with the first one's picture in front.
fn followed_by_line(users: &[User], handle: &str, pal: Pal) -> AnyElement {
    let text = followed_by_text(users);
    div()
        .id(ElementId::Name(
            format!("hover-card-followed-by-{handle}").into(),
        ))
        .flex()
        .items_center()
        .gap(tokens::space::SM())
        .when_some(users.first(), |el, first| {
            el.child(avatar(first, tokens::avatar::CARD_MUTUAL(), pal))
        })
        .child(
            div()
                .min_w_0()
                .with_text(tokens::type_scale::CAPTION())
                .text_color(pal.fg_secondary)
                .child(text),
        )
        .into_any_element()
}

/// The words for the card's mutual-follows line: one name, two, three, then
/// the count of the rest ("Ada, Bob and 2 others you follow"). x-web prints
/// the accounts' names on the card, not their handles.
fn followed_by_text(users: &[User]) -> String {
    let name = |ix: usize| {
        users
            .get(ix)
            .map(|user| crate::ui::text::sanitize(&user.name).into_owned())
            .unwrap_or_default()
    };
    match users.len() {
        0 => String::new(),
        1 => format!("Followed by {}", name(0)),
        2 => format!("Followed by {} and {}", name(0), name(1)),
        3 => format!("Followed by {}, {}, and {}", name(0), name(1), name(2)),
        rest => format!(
            "Followed by {}, {}, and {} others you follow",
            name(0),
            name(1),
            rest - 2
        ),
    }
}

/// x-web's "Profile Summary" pill at the card's foot: the X mark and the
/// label in a full-width outlined pill.
///
/// x-web keeps the summary in a Grok drawer over the page; the drawer's own
/// link hands the profile to x.com's `/i/grok` page, so the pill opens that
/// page in the signed-in web window instead of drawing a second client.
fn profile_summary_pill(user: &User, pal: Pal) -> AnyElement {
    let url = crate::shell::webview::profile_summary_url(&user.screen_name);
    div()
        .id("hover-card-profile-summary")
        .h(tokens::size::BUTTON())
        .w_full()
        .rounded_full()
        .border_1()
        .border_color(pal.border)
        .flex()
        .items_center()
        .justify_center()
        .gap(tokens::space::SM())
        .cursor_pointer()
        .hover(move |style| style.bg(pal.hover))
        .on_click(move |_, _, cx| {
            crate::shell::webview::open(&url, "Profile Summary", cx);
        })
        .child(icon_el(Icon::BrandX, pal.fg, tokens::icon::SM()))
        .child(
            div()
                .with_text(tokens::type_scale::BODY())
                .font_weight(tokens::weight::BOLD)
                .child("Profile Summary"),
        )
        .into_any_element()
}

/// The card's follow pill; the click goes through the shared follow store so
/// every other pill moves with it.
fn follow_pill(user: &User, pal: Pal) -> AnyElement {
    button(
        "hover-card-follow",
        if user.following {
            "Following"
        } else {
            "Follow"
        },
        if user.following {
            ButtonVariant::Outline
        } else {
            ButtonVariant::Primary
        },
        // x-web's card pill is the 36px one, a size up from the row pills.
        ButtonSize::Md,
        pal,
        Some(follow_handler(user)),
    )
}

/// One bold count with its secondary label.
fn card_count(value: i64, label: &str, pal: Pal) -> AnyElement {
    div()
        .flex()
        .items_baseline()
        .gap(tokens::space::XS())
        .child(
            div()
                .with_text(tokens::type_scale::BODY())
                .font_weight(tokens::weight::BOLD)
                .child(crate::ui::components::format::abbreviated_count(value)),
        )
        .child(
            div()
                .with_text(tokens::type_scale::BODY())
                .text_color(pal.fg_secondary)
                .child(label.to_owned()),
        )
        .into_any_element()
}

/// x-web's two-layer card shadow, shared with the dropdown menus.
fn card_shadow() -> Vec<BoxShadow> {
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

/// Opens the card for a screenshot run (`XRS_HOVER_CARD=@ada`).
///
/// A headless run cannot hover, so the shell asks for the card during its own
/// render: a card opened from a timer alone never reached the paint pass.
pub fn aid_open(handle: &str, position: Point<Pixels>, cx: &mut App) -> bool {
    let Some(card) = cx
        .try_global::<HoverCardHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    let handle = handle.trim_start_matches('@');
    let Some(user) = service::cached_user(handle) else {
        return false;
    };
    // The session cache is seeded with an offline placeholder (id == handle)
    // while the live profile loads; a screenshot wants the real card, so keep
    // waiting for the resolved account unless the run is on fixtures.
    if !service::use_fixtures(cx) && user.id.eq_ignore_ascii_case(&user.screen_name) {
        return false;
    }
    card.update(cx, |card, cx| {
        card.pinned = true;
        card.pending = Some(Pending {
            handle: user.screen_name.clone(),
            position,
            sequence: card.sequence,
        });
        card.show(user, position, cx);
        card.pinned = true;
    });
    true
}

/// The handle a screenshot run asks the card to open (`XRS_HOVER_CARD=@ada`).
pub fn startup_handle() -> Option<String> {
    let handle = crate::dev_aid::value("XRS_HOVER_CARD")?;
    let handle = handle.trim().trim_start_matches('@');
    (!handle.is_empty()).then(|| handle.to_owned())
}

/// Where a screenshot run rests the pointer (`XRS_HOVER_CARD_POS=x,y`), so the
/// card's clamp at the window's edge can be captured.
pub fn startup_position() -> Option<Point<Pixels>> {
    let value = crate::dev_aid::value("XRS_HOVER_CARD_POS")?;
    let (x, y) = value.trim().split_once(',')?;
    Some(point(
        px(x.trim().parse().ok()?),
        px(y.trim().parse().ok()?),
    ))
}

/// Global handle to the card entity, installed by the shell.
pub struct HoverCardHandle(pub Entity<HoverCard>);

impl Global for HoverCardHandle {}

/// Whether a profile hover card may open at this window width.
///
/// x-web mounts hover cards only in its desktop layout: its breakpoints put
/// `small` at 500px, and the narrow (sub-`small`) layout does not draw them.
/// They also need a pointer that can hover (`matchMedia("(hover: hover)")`);
/// a GPUI window always has one, so the width is the only gate here.
pub fn hover_card_allowed(width: Pixels) -> bool {
    width >= tokens::breakpoint::HOVER_CARD_MIN
}

/// The `on_hover` listener that arms the card for a handle.
///
/// Rows attach it to their avatar and display name; the pointer position comes
/// from the window, so the card opens where the pointer rests.
pub fn hover_target(screen_name: &str) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    let handle = screen_name.to_owned();
    move |hovered: &bool, window: &mut Window, cx: &mut App| {
        if *hovered {
            if !hover_card_allowed(window.viewport_size().width) {
                return;
            }
            card_hover_in(&handle, window.mouse_position(), cx);
        } else {
            card_hover_out(&handle, cx);
        }
    }
}

/// Arms the card for a handle the pointer just entered.
fn card_hover_in(handle: &str, position: Point<Pixels>, cx: &mut App) {
    let Some(card) = cx
        .try_global::<HoverCardHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    card.update(cx, |card, cx| card.hover_in(handle, position, cx));
}

/// Cancels the pending card, closing an open one unless the pointer is on it.
fn card_hover_out(handle: &str, cx: &mut App) {
    let Some(card) = cx
        .try_global::<HoverCardHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    card.update(cx, |card, cx| card.hover_out(handle, cx));
}

/// Closes the card if one is open; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(card) = cx
        .try_global::<HoverCardHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    let open = card.read(cx).open.is_some();
    if open {
        card.update(cx, HoverCard::close);
    }
    open
}

/// Resolves the handle (cache first, then the profile query) and shows the
/// card when the hover is still the current one. Called from the timer.
fn card_show(cx: &mut App, handle: &str, position: Point<Pixels>) {
    let Some(card) = cx
        .try_global::<HoverCardHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    if let Some(user) = service::cached_user(handle) {
        card.update(cx, |card, cx| card.show(user, position, cx));
        return;
    }
    let subject = handle.to_owned();
    cx.spawn(async move |cx| {
        let task = cx.update(|cx| service::fetch_user(&subject, cx));
        let fetched = task.await;
        if let Ok(user) = fetched {
            card.update(cx, |card, cx| card.show(user, position, cx));
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::{CLOSE_DELAY, OPEN_DELAY, card_origin, clamped_axis, followed_by_text};
    use crate::data::User;
    use crate::ui::tokens;
    use gpui::{Pixels, point, px, size};

    #[test]
    fn the_card_opens_only_in_the_desktop_layout() {
        // x-web's narrow layout (below its 500px `small` breakpoint) has no
        // hover cards; the desktop layouts do.
        assert!(!super::hover_card_allowed(px(480.0)));
        assert!(!super::hover_card_allowed(px(499.0)));
        assert!(super::hover_card_allowed(px(500.0)));
        assert!(super::hover_card_allowed(px(1280.0)));
    }

    #[test]
    fn the_card_waits_half_a_second_before_it_opens() {
        assert_eq!(OPEN_DELAY.as_millis(), 300);
        assert_eq!(CLOSE_DELAY.as_millis(), 300);
    }

    #[test]
    fn the_card_flips_and_clamps_inside_the_window() {
        let width = tokens::size::HOVER_CARD();
        let offset = tokens::size::HOVER_CARD_OFFSET();
        let margin = tokens::space::SM();
        let card = size(width, px(400.0));
        let window = size(px(1280.0), px(900.0));

        // Comfortably inside: below-right of the pointer.
        assert_eq!(
            card_origin(point(px(400.0), px(300.0)), card, window),
            point(px(400.0) + offset, px(300.0) + offset)
        );

        // Near the right edge it flips to the left of the pointer rather than
        // sliding along the window: the card ends 12px before the pointer.
        let flipped = card_origin(point(px(1200.0), px(300.0)), card, window);
        assert_eq!(flipped.x, px(1200.0) - offset - width);
        assert!(flipped.x + width + offset <= px(1200.0));

        // Near the bottom edge it flips above the pointer, so the card never
        // sits on the hand that opened it.
        let above = card_origin(point(px(400.0), px(700.0)), card, window);
        assert_eq!(above.y, px(700.0) - offset - px(400.0));

        // Neither side fits - a window narrower than the card horizontally and
        // a card taller than the window vertically - so it is clamped inside
        // with the margin rather than flipped off-screen.
        let narrow = size(px(200.0), px(900.0));
        assert_eq!(
            card_origin(point(px(40.0), px(300.0)), card, narrow).x,
            margin
        );
        let tall = size(width, px(950.0));
        assert_eq!(
            card_origin(point(px(400.0), px(850.0)), tall, window).y,
            margin
        );

        // Before the first paint the height is unknown: the vertical side is
        // left to the anchored layer's snap.
        assert_eq!(
            card_origin(
                point(px(400.0), px(850.0)),
                size(width, Pixels::ZERO),
                window
            )
            .y,
            px(850.0) + offset
        );

        // The clamp itself, used when neither side fits.
        assert_eq!(clamped_axis(px(500.0), px(300.0), window.height), px(500.0));
        assert_eq!(
            clamped_axis(px(880.0), px(300.0), window.height),
            window.height - px(300.0) - margin
        );
    }

    #[test]
    fn a_long_bio_card_grows_above_or_inside_but_never_clips() {
        let width = tokens::size::HOVER_CARD();
        let offset = tokens::size::HOVER_CARD_OFFSET();
        let margin = tokens::space::SM();
        let window = size(px(1280.0), px(900.0));
        // The long-bio fixture's card laid out 567px tall (r48-card-top).
        let tall = size(width, px(567.0));
        // A pointer at the very top opens the card downward, wholly inside.
        let top = card_origin(point(px(400.0), Pixels::ZERO), tall, window);
        assert_eq!(top.y, offset);
        assert!(top.y + px(567.0) + margin <= window.height);
        // Near the bottom it flips above the pointer, again wholly inside.
        let bottom = card_origin(point(px(400.0), px(850.0)), tall, window);
        assert_eq!(bottom.y, px(850.0) - offset - px(567.0));
        assert!(bottom.y >= margin);
        // In the middle neither side fits: the clamp lands the card's foot on
        // the window's margin, so the whole content is still on screen.
        let middle = card_origin(point(px(400.0), px(450.0)), tall, window);
        assert_eq!(middle.y, window.height - px(567.0) - margin);
        assert!(middle.y >= margin);
        assert!(middle.y + px(567.0) + margin <= window.height);
    }

    #[test]
    fn the_followed_by_line_names_one_two_or_the_rest() {
        let user = |name: &str| User {
            name: String::from(name),
            ..User::default()
        };
        assert_eq!(followed_by_text(&[]), "");
        assert_eq!(followed_by_text(&[user("Ada")]), "Followed by Ada");
        assert_eq!(
            followed_by_text(&[user("Ada"), user("Bob")]),
            "Followed by Ada and Bob"
        );
        assert_eq!(
            followed_by_text(&[user("Ada"), user("Bob"), user("Cy")]),
            "Followed by Ada, Bob, and Cy"
        );
        assert_eq!(
            followed_by_text(&[user("Ada"), user("Bob"), user("Cy"), user("Dee")]),
            "Followed by Ada, Bob, and 2 others you follow"
        );
    }
}
