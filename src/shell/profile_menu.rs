//! The profile header's ⋯ menu: copy the profile link, open it in a browser,
//! the real x.com flows this client hands to the webview, and the moderation
//! rows X performs itself.
//!
//! Like the post menu it is a floating layer owned by the shell: the header
//! hands it the account and the click position, it draws a shadowed panel over
//! everything, and a row, Escape or a click outside closes it. Mute, block and
//! the List picker act on the account the header snapshot carries; the labels
//! follow the moderation store, so an account that was muted opens with
//! "Unmute @handle".

use crate::data::User;
use crate::service;
use crate::shell::confirm;
use crate::shell::list_picker_sheet;
use crate::shell::toast;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::nav::{self, Route};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{
    WithTextStyle, icon as icon_size, radius, shadow, size, space, type_scale, weight,
};
use gpui::{
    Anchor, AnyElement, App, BoxShadow, ClipboardItem, Context, ElementId, Entity, FocusHandle,
    Global, KeyDownEvent, Pixels, Point, Render, Window, anchored, deferred, div, point,
    prelude::*,
};

/// What a row does with the profile's account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Move {
    /// x-web's "About this account" (its account-info page).
    About,
    /// Copy the profile's public URL.
    Link,
    /// Hand the profile to the Windows share sheet.
    Share,
    /// Open the Add/remove from Lists sheet for the account.
    Lists,
    /// Open the account's Lists page (x-web's "View Lists").
    ViewLists,
    /// Mute or unmute the account through the legacy mutes endpoints.
    Mute,
    /// Block or unblock the account through the legacy blocks endpoints.
    Block,
    /// Open x.com's report flow for the account in the signed-in webview.
    Report,
}

/// One row: its stable id and action; the label is built from the account.
#[derive(Debug, Clone, Copy)]
struct Row {
    id: &'static str,
    what: Move,
    icon: Icon,
    /// Whether x-web draws its thin divider after this row (after "About this
    /// account" and after "View Lists").
    divider_after: bool,
}

/// The rows in x-web's order, with the two dividers that split its menu into
/// "about", "lists" and "share and moderation" groups.
const ROWS: [Row; 8] = [
    Row {
        id: "profile-menu-about",
        what: Move::About,
        icon: Icon::Info,
        divider_after: true,
    },
    Row {
        id: "profile-menu-lists",
        what: Move::Lists,
        icon: Icon::Lists,
        divider_after: false,
    },
    Row {
        id: "profile-menu-view-lists",
        what: Move::ViewLists,
        icon: Icon::Lists,
        divider_after: true,
    },
    Row {
        id: "profile-menu-share",
        what: Move::Share,
        icon: Icon::Share,
        divider_after: false,
    },
    Row {
        id: "profile-menu-copy",
        what: Move::Link,
        icon: Icon::Link,
        divider_after: false,
    },
    Row {
        id: "profile-menu-mute",
        what: Move::Mute,
        icon: Icon::Mute,
        divider_after: false,
    },
    Row {
        id: "profile-menu-block",
        what: Move::Block,
        icon: Icon::Block,
        divider_after: false,
    },
    Row {
        id: "profile-menu-report",
        what: Move::Report,
        icon: Icon::Flag,
        divider_after: false,
    },
];

/// x-web's block confirmation body, with the handle filled in.
pub(crate) fn block_body(handle: &str) -> String {
    format!(
        "They will be able to see your public posts, but will no longer be able to engage with them. @{handle} will also not be able to follow or message you, and you will not see notifications from them."
    )
}

/// The open menu: the account it acts on, where it was opened and which stop
/// gets focus back when Escape closes it (the ⋯ button).
struct Open {
    target: User,
    position: Point<Pixels>,
    return_focus: Option<FocusHandle>,
}

/// The floating profile menu; installed once by the shell.
pub struct ProfileMenu {
    open: Option<Open>,
    /// The panel's keyboard focus, taken as soon as it opens.
    focus: FocusHandle,
    /// The row the arrows highlight, and whether the next paint should take
    /// focus (it always should, from a click or the keyboard).
    highlight: Option<usize>,
    wants_focus: bool,
}

impl ProfileMenu {
    /// A closed menu.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            open: None,
            // Not a Tab stop: the menu is focused programmatically when it
            // opens, and Tab inside it is not part of the page's walk.
            focus: cx.focus_handle(),
            highlight: None,
            wants_focus: false,
        }
    }

    /// Opens the menu for an account at a window position; the first row takes
    /// the keyboard, as an ARIA menu does.
    fn show(
        &mut self,
        target: &User,
        position: Point<Pixels>,
        return_focus: Option<FocusHandle>,
        cx: &mut Context<'_, Self>,
    ) {
        self.open = Some(Open {
            target: target.clone(),
            position,
            return_focus,
        });
        self.highlight = Some(0);
        self.wants_focus = true;
        cx.notify();
    }

    /// Closes the menu.
    fn close(&mut self, cx: &mut Context<'_, Self>) {
        self.open = None;
        self.highlight = None;
        cx.notify();
    }

    /// Arrows, Enter/Space and Escape inside the open menu.
    fn menu_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(open) = self.open.as_ref() else {
            return;
        };
        let target = open.target.clone();
        let return_focus = open.return_focus.clone();
        let me = service::viewer(cx)
            .is_some_and(|viewer| viewer.screen_name.eq_ignore_ascii_case(&target.screen_name));
        let rows = shown_rows(me);
        let key = event.keystroke.key.as_str();
        match key {
            "escape" => {
                // Back to the ⋯ button that opened it.
                self.close(cx);
                if let Some(focus) = return_focus {
                    window.focus(&focus, cx);
                }
            }
            "enter" | "space" => {
                if let Some(row) = self.highlight.and_then(|ix| rows.get(ix)).copied() {
                    self.close(cx);
                    act(row.what, &target, return_focus, window, cx);
                }
            }
            "up" | "down" | "home" | "end" => {
                self.highlight = crate::ui::components::menu_step(self.highlight, rows.len(), key);
                cx.notify();
            }
            // Tab stays in the menu (its own focus trap) rather than walking
            // the page behind it.
            _ if crate::ui::components::menu_traps(key) => {}
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for ProfileMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(open) = self.open.as_ref() else {
            return div().into_any_element();
        };
        // The menu owns the keyboard while it is up, so arrows, Enter and
        // Escape work whether a click or the ⋯ button's Enter opened it.
        if self.wants_focus {
            self.wants_focus = false;
            window.focus(&self.focus, cx);
        }
        let target = open.target.clone();
        let position = open.position;
        let return_focus = open.return_focus.clone();
        let highlight = self.highlight;
        let focus = self.focus.clone();
        let pal = theme::pal(cx);
        let id = ElementId::Name(format!("profile-menu-{}", target.screen_name).into());
        let panel = menu_panel(&target, id, highlight, &focus, return_focus, pal, cx);
        deferred(
            anchored()
                // The panel hangs under the ⋯ button's right edge, snapping
                // inside the window when it would not fit.
                .anchor(Anchor::TopRight)
                .position(position)
                .offset(point(space::XS(), space::XS()))
                .snap_to_window_with_margin(space::SM())
                .child(panel),
        )
        .priority(crate::shell::layer::Layer::Menu.priority())
        .into_any_element()
    }
}

/// The menu card: a bordered, shadowed column of rows.
#[expect(
    clippy::too_many_arguments,
    reason = "menu rendering needs its target, focus return, palette and app context"
)]
fn menu_panel(
    target: &User,
    id: ElementId,
    highlight: Option<usize>,
    focus: &FocusHandle,
    return_focus: Option<FocusHandle>,
    pal: Pal,
    cx: &mut Context<'_, ProfileMenu>,
) -> AnyElement {
    let mut panel = div()
        .id(id)
        .track_focus(focus)
        .on_key_down(cx.listener(ProfileMenu::menu_key))
        .min_w(size::MENU_MIN())
        .flex()
        .flex_col()
        .rounded(radius::CARD())
        .bg(pal.bg)
        .border_1()
        .border_color(pal.border)
        .shadow(menu_shadow())
        .overflow_hidden()
        .text_color(pal.fg)
        // A floating layer owns the pointer, and a click outside closes it.
        .occlude()
        .on_mouse_down_out(cx.listener(|menu, _, _, cx| menu.close(cx)));
    let me = service::viewer(cx)
        .is_some_and(|viewer| viewer.screen_name.eq_ignore_ascii_case(&target.screen_name));
    for (ix, row) in shown_rows(me).into_iter().enumerate() {
        panel = panel.child(menu_item(
            row,
            target,
            highlight == Some(ix),
            return_focus.clone(),
            pal,
            cx,
        ));
        // x-web splits its menu with hairline dividers after "About this
        // account" and after "View Lists".
        if row.divider_after {
            panel = panel.child(div().h(size::HAIRLINE()).w_full().bg(pal.divider));
        }
    }
    panel.into_any_element()
}

/// The rows the menu draws: x-web's whole list for another account, and
/// without Mute, Block and Report on your own profile (nobody moderates
/// themselves; x.com leaves those rows off there).
fn shown_rows(me: bool) -> Vec<Row> {
    ROWS.iter()
        .copied()
        .filter(|row| !me || !matches!(row.what, Move::Mute | Move::Block | Move::Report))
        .collect()
}

/// The row label x-web prints: the moderation rows name the account and flip
/// their verb from the current state.
fn row_label(what: Move, target: &User) -> String {
    let handle = &target.screen_name;
    match what {
        Move::About => String::from("About this account"),
        Move::Link => String::from("Copy link to profile"),
        // Verbatim from the bundle's message table, three dots and all.
        Move::Share => format!("Share @{handle} via..."),
        Move::ViewLists => String::from("View Lists"),
        Move::Lists => String::from("Add/remove from Lists"),
        // x-web's Mute row names no account until it is muted.
        Move::Mute if target.muting => format!("Unmute @{handle}"),
        Move::Mute => String::from("Mute"),
        Move::Block if target.blocking => format!("Unblock @{handle}"),
        Move::Block => format!("Block @{handle}"),
        Move::Report => format!("Report @{handle}"),
    }
}

/// One row.
fn menu_item(
    row: Row,
    target: &User,
    highlighted: bool,
    return_focus: Option<FocusHandle>,
    pal: Pal,
    cx: &mut Context<'_, ProfileMenu>,
) -> AnyElement {
    let label = row_label(row.what, target);
    let subject = target.clone();
    let what = row.what;
    let row_return_focus = return_focus.clone();
    div()
        .id(row.id)
        .h(size::MENU_ITEM())
        .w_full()
        .flex()
        .items_center()
        .gap(space::MD())
        .px(space::LG())
        .cursor_pointer()
        .with_text(type_scale::BODY())
        // x-web's rows are bold with a leading glyph, all in the page colour.
        .font_weight(weight::BOLD)
        // The keyboard's row takes the same wash as the pointer's.
        .when(highlighted, |el| el.bg(pal.hover))
        .hover(move |style| style.bg(pal.hover))
        .on_click(cx.listener(move |menu, _, window, cx| {
            menu.close(cx);
            act(what, &subject, row_return_focus.clone(), window, cx);
        }))
        // x-web's dropdown rows draw their glyphs at 18.8 (the same size its
        // trend menus use); the 16px social-context token came out 3px small
        // against the menu capture.
        .child(icon_el(row.icon, pal.fg, icon_size::MENU()))
        .child(label)
        .into_any_element()
}

/// Runs a row's action.
fn act(
    what: Move,
    target: &User,
    return_focus: Option<FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) {
    let handle = target.screen_name.clone();
    match what {
        Move::Link => {
            cx.write_to_clipboard(ClipboardItem::new_string(profile_url(&handle)));
            toast::show(cx);
        }
        // x-web's "About this account" page, read from AboutAccountQuery.
        Move::About => {
            crate::shell::focus_return::remember_handle(return_focus, cx);
            nav::navigate(cx, Route::AboutAccount(handle.clone()));
        }
        // Windows' own share sheet: the profile's URL lands in whatever app
        // the reader picks.
        Move::Share => {
            let url = profile_url(&handle);
            let title = format!("{} (@{handle})", target.name);
            if let Err(error) = crate::share::share(window, &url, "Profile on X", &title) {
                log::warn!("share sheet unavailable: {error}");
                toast::show_message(cx, "The Windows share sheet could not open");
            }
        }
        Move::Lists => list_picker_sheet::open(target, cx),
        Move::ViewLists => nav::navigate(cx, Route::ProfileLists(handle.clone())),
        // The two moderation rows hand their question (or the quick mute) to
        // the same path a click uses.
        Move::Mute | Move::Block => ask(what, target, cx),
        // The report flow is x-web's own and has no URL (it starts from
        // x-web's menus with the account in router state), so the row hands
        // the profile to the web window, where the flow sits behind its ⋯
        // menu; nothing is submitted from here.
        Move::Report => {
            let url = profile_url(&handle);
            crate::shell::webview::open(&url, "Report", cx);
        }
    }
}

/// The question a moderation row asks before acting; muting has none (the
/// i18n table carries only the Unmute question), so it acts at once and the
/// toast explains it.
fn ask(what: Move, target: &User, cx: &mut App) {
    let handle = target.screen_name.clone();
    match what {
        Move::Mute if target.muting => {
            let subject = target.clone();
            confirm::ask(
                &format!("Unmute @{handle}?"),
                Some("Posts from this account will now be allowed in your Home timeline."),
                "Unmute",
                false,
                move |cx| service::toggle_mute(&subject, false, cx),
                cx,
            );
        }
        Move::Mute => {
            let subject = target.clone();
            service::toggle_mute(&subject, true, cx);
        }
        Move::Block if target.blocking => {
            let subject = target.clone();
            confirm::ask(
                &format!("Unblock @{handle}?"),
                Some("They will be able to follow you and engage with your public posts."),
                "Unblock",
                false,
                move |cx| service::toggle_block(&subject, false, cx),
                cx,
            );
        }
        Move::Block => {
            let subject = target.clone();
            let body = block_body(&handle);
            confirm::ask(
                &format!("Block @{handle}?"),
                Some(&body),
                "Block",
                true,
                move |cx| service::toggle_block(&subject, true, cx),
                cx,
            );
        }
        _ => {}
    }
}

/// `XRS_MENU_ASK=block|unblock|mute|unmute`: a capture opens the menu and then
/// asks the question the named row asks, so the dialog's place over the menu
/// can be seen without a click.
pub fn aid_ask(target: &User, which: &str, cx: &mut App) {
    let row = match which.trim() {
        "block" => Move::Block,
        "mute" | "unmute" => Move::Mute,
        _ => return,
    };
    ask(row, target, cx);
}

/// A profile's public URL.
pub(crate) fn profile_url(handle: &str) -> String {
    format!("https://x.com/{handle}")
}

/// x-web's two-layer dropdown shadow.
fn menu_shadow() -> Vec<BoxShadow> {
    let color = shadow::MENU_COLOR.into();
    vec![
        BoxShadow::new(shadow::MENU_OFFSET(), shadow::MENU_OFFSET(), color)
            .blur_radius(shadow::MENU_BLUR()),
        BoxShadow::new(shadow::MENU_OFFSET(), shadow::MENU_OFFSET(), color)
            .blur_radius(shadow::MENU_CONTACT_BLUR())
            .spread_radius(shadow::MENU_CONTACT_SPREAD()),
    ]
}

/// Global handle to the menu entity, installed by the shell.
pub struct ProfileMenuHandle(pub Entity<ProfileMenu>);

impl Global for ProfileMenuHandle {}

/// Opens the profile menu for an account at a window position, remembering
/// the ⋯ button's focus stop to return to on Escape.
pub fn open(
    target: &User,
    position: Point<Pixels>,
    return_focus: Option<FocusHandle>,
    cx: &mut App,
) {
    let Some(menu) = cx
        .try_global::<ProfileMenuHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    menu.update(cx, |menu, cx| menu.show(target, position, return_focus, cx));
}

/// Closes the menu if it is open; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(menu) = cx
        .try_global::<ProfileMenuHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    let open = menu.read(cx).open.is_some();
    if open {
        menu.update(cx, ProfileMenu::close);
    }
    open
}

#[cfg(test)]
mod tests {
    use super::{Move, ROWS, block_body, profile_url, row_label, shown_rows};
    use crate::data::User;
    use crate::ui::components::menu_step;

    #[test]
    fn the_keyboard_walks_the_rows_the_menu_draws() {
        // The arrows walk exactly the rows on screen: the first lands on row 0,
        // the ends hold, and Home/End jump. The ⋯ menu and the profile's tab
        // filters share this rule.
        for me in [false, true] {
            let rows = shown_rows(me);
            let n = rows.len();
            assert!(n > 0);
            assert_eq!(menu_step(None, n, "down"), Some(0));
            for ix in 0..n {
                assert_eq!(menu_step(Some(ix), n, "down"), Some((ix + 1).min(n - 1)));
                assert_eq!(menu_step(Some(ix), n, "up"), Some(ix.saturating_sub(1)));
            }
            assert_eq!(menu_step(None, n, "end"), Some(n - 1));
            assert_eq!(menu_step(Some(n - 1), n, "home"), Some(0));
        }
        // On your own profile Mute, Block and Report are left off.
        assert_eq!(shown_rows(true).len() + 3, shown_rows(false).len());
    }

    fn account(muting: bool, blocking: bool) -> User {
        User {
            id: String::from("42"),
            screen_name: String::from("ada"),
            muting,
            blocking,
            ..User::default()
        }
    }

    #[test]
    fn the_rows_keep_x_webs_order_and_ids() {
        let ids: Vec<&str> = ROWS.iter().map(|row| row.id).collect();
        assert_eq!(
            ids,
            [
                "profile-menu-about",
                "profile-menu-lists",
                "profile-menu-view-lists",
                "profile-menu-share",
                "profile-menu-copy",
                "profile-menu-mute",
                "profile-menu-block",
                "profile-menu-report"
            ]
        );
        // The two dividers x.com draws: after "About this account" and after
        // "View Lists".
        let dividers: Vec<&str> = ROWS
            .iter()
            .filter(|row| row.divider_after)
            .map(|row| row.id)
            .collect();
        assert_eq!(dividers, ["profile-menu-about", "profile-menu-view-lists"]);
    }

    #[test]
    fn your_own_profile_menu_has_no_moderation_rows() {
        let mine: Vec<&str> = shown_rows(true).iter().map(|row| row.id).collect();
        assert_eq!(
            mine,
            [
                "profile-menu-about",
                "profile-menu-lists",
                "profile-menu-view-lists",
                "profile-menu-share",
                "profile-menu-copy"
            ]
        );
        let theirs: Vec<&str> = shown_rows(false).iter().map(|row| row.id).collect();
        assert_eq!(theirs.len(), 8);
        assert!(theirs.contains(&"profile-menu-block"));
    }

    #[test]
    fn the_moderation_rows_flip_their_verb_with_the_state() {
        let quiet = account(false, false);
        // x.com's Mute row names no account until it is muted.
        assert_eq!(row_label(Move::Mute, &quiet), "Mute");
        assert_eq!(row_label(Move::Block, &quiet), "Block @ada");
        assert_eq!(row_label(Move::Report, &quiet), "Report @ada");
        let loud = account(true, true);
        assert_eq!(row_label(Move::Mute, &loud), "Unmute @ada");
        assert_eq!(row_label(Move::Block, &loud), "Unblock @ada");
    }

    #[test]
    fn the_block_body_names_the_account() {
        assert!(block_body("ada").contains("@ada will also not be able"));
    }

    #[test]
    fn a_profile_url_is_the_public_page() {
        assert_eq!(profile_url("ada"), "https://x.com/ada");
    }
}
