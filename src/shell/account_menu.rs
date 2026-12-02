//! The rail's account switcher: the popover x-web opens from the account cell
//! at the bottom of the rail ("Add an existing account" and "Log out @handle").
//!
//! Like the More menu it is a floating layer owned by the shell: the account
//! cell hands it the click position, and it draws above everything until a row,
//! Escape or a click outside closes it. Logging out goes through the confirm
//! dialog, exactly like the web client's destructive actions.

use gpui::{
    Anchor, AnimationExt as _, AnyElement, App, AppContext as _, BoxShadow, Context, ElementId,
    Entity, FocusHandle, Global, KeyBinding, Pixels, Point, Render, Window, actions, anchored,
    deferred, div, prelude::*,
};

use crate::{
    auth::accounts::{self, Account, Accounts},
    data::{User, fixtures},
    service,
    ui::{
        components::{avatar::avatar, menu_step},
        icons::{Icon, icon_el},
        theme::{self, Pal},
        tokens::{self, WithTextStyle, radius, shadow, size, space, type_scale},
    },
};

/// The key context that owns the menu's keys while it has focus.
const KEY_CONTEXT: &str = "account_menu";

actions!(
    account_menu,
    [
        /// Escape closes the menu before it can navigate.
        MenuDismiss,
        MenuPick,
        MenuUp,
        MenuDown,
        MenuHome,
        MenuEnd
    ]
);

/// The open menu: where it was opened, its entrance-animation id and the stop
/// Escape hands the keyboard back to.
struct Open {
    position: Point<Pixels>,
    id: ElementId,
    return_focus: Option<FocusHandle>,
}

/// The floating account switcher; installed once by the shell.
pub struct AccountMenu {
    open: Option<Open>,
    focus: FocusHandle,
    /// Set on open; the render that follows claims focus, since opening has no
    /// window to focus with.
    focus_pending: bool,
    /// The row the arrows highlight; the first row takes it as the menu opens.
    highlight: Option<usize>,
    manifest: Accounts,
    /// How many times the menu has opened, so its animation id stays unique.
    opens: u64,
}

impl AccountMenu {
    /// A closed menu with a focus handle to claim when it opens.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let mut menu = Self {
            open: None,
            focus: cx.focus_handle(),
            focus_pending: false,
            highlight: None,
            manifest: fixture_accounts(fixture_count(
                service::fixtures_forced(cx),
                crate::dev_aid::value("XRS_ACCOUNTS").as_deref(),
            )),
            opens: 0,
        };
        // Screenshot aid: XRS_ACCOUNT_MENU=1 opens the switcher at startup, so
        // its rows can be captured without a click.
        if crate::dev_aid::value("XRS_ACCOUNT_MENU").is_some_and(|value| value.trim() == "1") {
            menu.show(gpui::point(space::MD(), space::MD()), None, cx);
        }
        menu
    }

    /// Opens the panel at a window position, replacing any open one, with the
    /// first row highlighted the way an ARIA menu opens.
    fn show(
        &mut self,
        position: Point<Pixels>,
        return_focus: Option<FocusHandle>,
        cx: &mut Context<'_, Self>,
    ) {
        self.opens = self.opens.wrapping_add(1);
        self.open = Some(Open {
            position,
            id: ElementId::Name(format!("account-menu-open-{}", self.opens).into()),
            return_focus,
        });
        self.highlight = Some(0);
        self.focus_pending = true;
        if !service::fixtures_forced(cx) {
            self.load_manifest(cx);
        }
    }

    fn load_manifest(&self, cx: &mut Context<'_, Self>) {
        let open = self.opens;
        cx.spawn(async move |this, cx| {
            let manifest = cx.background_spawn(async { accounts::load() }).await;
            drop(this.update(cx, |this, cx| {
                if this.opens == open && this.open.is_some() {
                    this.manifest = manifest;
                    this.highlight = Some(0);
                    cx.notify();
                }
            }));
        })
        .detach();
    }

    fn rows(&self, cx: &App) -> Vec<Row> {
        rows_for(&self.manifest, &viewer_handle(cx))
    }

    /// Closes the menu without moving focus (for clicks outside and teardown).
    fn close(&mut self, cx: &mut Context<'_, Self>) {
        self.open = None;
        self.highlight = None;
        cx.notify();
    }

    fn close_to_opener(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(focus) = self
            .open
            .as_ref()
            .and_then(|open| open.return_focus.as_ref())
        {
            window.focus(focus, cx);
        }
        self.close(cx);
    }

    /// Moves through exactly the rows the panel draws, without scrolling the page.
    fn step(&mut self, key: &str, cx: &mut Context<'_, Self>) {
        self.highlight = menu_step(self.highlight, self.rows(cx).len(), key);
        cx.notify();
        cx.stop_propagation();
    }

    fn pick_highlighted(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(action) = self
            .highlight
            .and_then(|ix| self.rows(cx).get(ix).map(|row| row.action.clone()))
        {
            self.pick(action, window, cx);
        }
        cx.stop_propagation();
    }

    fn pick(&mut self, action: RowAction, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.close_to_opener(window, cx);
        if service::fixtures_forced(cx) {
            if let RowAction::Switch(id) = action {
                self.manifest.activate(&id);
            }
        } else {
            run(action, cx);
        }
    }
}

impl Render for AccountMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(open) = self.open.as_ref() else {
            // A closed menu must not keep the keyboard trapped.
            if self.focus.is_focused(window) {
                window.blur(cx);
            }
            return div().into_any_element();
        };
        if self.focus_pending {
            window.focus(&self.focus, cx);
            self.focus_pending = false;
        }
        let position = open.position;
        let menu_id = open.id.clone();
        let focus = self.focus.clone();
        let pal = theme::pal(cx);
        deferred(
            anchored()
                // The panel's bottom-left is the anchor the rail hands us:
                // x-web hangs it off the account button's left edge, 10px
                // above its top, and snaps inside the window when short.
                .anchor(Anchor::BottomLeft)
                .position(position)
                .snap_to_window_with_margin(space::SM())
                .child(menu_panel(menu_id, pal, &focus, self.highlight, self.rows(cx), cx)),
        )
        .priority(crate::shell::layer::Layer::Menu.priority())
        .into_any_element()
    }
}

/// The menu card: account rows, Add and Log out.
fn menu_panel(
    id: ElementId,
    pal: Pal,
    focus: &FocusHandle,
    highlight: Option<usize>,
    rows: Vec<Row>,
    cx: &mut Context<'_, AccountMenu>,
) -> AnyElement {
    let mut panel = div()
        .id("account-menu")
        .key_context(KEY_CONTEXT)
        .track_focus(focus)
        // The menu owns the keyboard while it is up: arrows walk its rows,
        // Enter/Space picks the highlighted one and Escape returns the
        // keyboard to the account cell.
        .on_action(cx.listener(|this: &mut AccountMenu, _: &MenuUp, _, cx| this.step("up", cx)))
        .on_action(cx.listener(|this: &mut AccountMenu, _: &MenuDown, _, cx| this.step("down", cx)))
        .on_action(cx.listener(|this: &mut AccountMenu, _: &MenuHome, _, cx| this.step("home", cx)))
        .on_action(cx.listener(|this: &mut AccountMenu, _: &MenuEnd, _, cx| this.step("end", cx)))
        .on_action(cx.listener(|this: &mut AccountMenu, _: &MenuPick, window, cx| {
            this.pick_highlighted(window, cx);
        }))
        .on_action(cx.listener(|this: &mut AccountMenu, _: &MenuDismiss, window, cx| {
            this.close_to_opener(window, cx);
            cx.stop_propagation();
        }))
        .w(size::ACCOUNT_MENU_WIDTH())
        // x-web pads the panel 12px above and below its contents.
        .py(space::MD())
        .flex()
        .flex_col()
        .rounded(radius::CARD())
        .bg(pal.bg)
        // The live panel has no border: the shadow alone separates it.
        .shadow(menu_shadow())
        .overflow_hidden()
        .text_color(pal.fg)
        // A floating layer is a sibling of the page, so it must claim the
        // pointer and close when the click lands elsewhere.
        .occlude()
        .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close(cx)));
    for (ix, row) in rows.into_iter().enumerate() {
        panel = panel.child(menu_item(&row, highlight == Some(ix), pal, cx));
    }
    panel
        .with_animation(id, entrance(), Styled::opacity)
        .into_any_element()
}

/// What a row does when it is picked.
#[derive(Clone, PartialEq, Eq, Debug)]
enum RowAction {
    /// Runs the sign-in helper as another account.
    Add,
    /// Signs in as a stored account, clearing the previous session's caches.
    Switch(String),
    /// The checked row is already signed in.
    Current,
    /// Forgets the signed-in account, moving to another one when it is left.
    Logout,
}

/// One row of the panel.
#[derive(Debug, PartialEq, Eq)]
struct Row {
    /// The element id, stable per account.
    id: String,
    /// The line the menu draws.
    label: String,
    action: RowAction,
    /// Identity shown by account rows, rather than a plain action label.
    account: Option<Account>,
}

fn fixture_count(forced: bool, value: Option<&str>) -> usize {
    if !forced {
        return 0;
    }
    value
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or_default()
        .min(5)
}

fn fixture_accounts(count: usize) -> Accounts {
    if count == 0 {
        return Accounts::default();
    }
    let viewer = fixtures::me();
    let mut manifest = Accounts {
        active: Some(viewer.id.clone()),
        accounts: vec![Account {
            id: viewer.id,
            handle: viewer.screen_name,
            name: viewer.name,
            avatar_url: String::new(),
        }],
    };
    for number in 2..=count {
        manifest.add(Account {
            id: format!("fixture-{number}"),
            handle: format!("xrs_sample_{number}"),
            name: format!("Sample Account {number}"),
            avatar_url: String::new(),
        });
    }
    manifest
}

/// The rows for a given manifest and live handle, so the list can be tested
/// without a window or a store.
fn rows_for(manifest: &Accounts, handle: &str) -> Vec<Row> {
    let mut rows = Vec::with_capacity(2 + manifest.accounts.len());
    let mut active_handle = handle;
    for account in &manifest.accounts {
        let is_active = manifest.active.as_deref() == Some(account.id.as_str());
        if is_active && !account.handle.is_empty() {
            active_handle = &account.handle;
        }
        let row_handle = if account.handle.is_empty() {
            &account.id
        } else {
            &account.handle
        };
        rows.push(Row {
            id: format!("account-{}", account.id),
            label: format!("@{row_handle}"),
            action: if is_active {
                RowAction::Current
            } else {
                RowAction::Switch(account.id.clone())
            },
            account: Some(account.clone()),
        });
    }
    rows.push(Row {
        id: "account-add".to_owned(),
        label: "Add an existing account".to_owned(),
        action: RowAction::Add,
        account: None,
    });
    rows.push(Row {
        id: "account-logout".to_owned(),
        label: format!("Log out @{active_handle}"),
        action: RowAction::Logout,
        account: None,
    });
    rows
}

/// The handle the log-out row names: the live viewer's, or the sample
/// account's while signed out.
fn viewer_handle(cx: &App) -> String {
    if let Some(user) = service::viewer(cx) {
        return user.screen_name;
    }
    fixtures::me().screen_name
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

/// The entrance animation shared with the other rail menus.
fn entrance() -> gpui::Animation {
    gpui::Animation::new(std::time::Duration::from_millis(tokens::motion::FAST_MS))
        .with_easing(gpui::ease_out_quint())
}

/// One actionable row; account rows have a two-line identity and a check.
fn menu_item(
    row: &Row,
    highlighted: bool,
    pal: Pal,
    cx: &mut Context<'_, AccountMenu>,
) -> AnyElement {
    let action = row.action.clone();
    div()
        .id(row.id.clone())
        .when(highlighted, move |el| el.bg(pal.hover))
        .h(if row.account.is_some() {
            size::ACCOUNT_CELL()
        } else {
            size::MENU_ITEM()
        })
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .px(space::LG())
        .cursor_pointer()
        .with_text(type_scale::BODY())
        .hover(move |style| style.bg(pal.hover))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.pick(action.clone(), window, cx);
        }))
        .when_some(row.account.as_ref(), |el, account| {
            el.child(account_identity(account, &row.label, pal))
        })
        .when(row.account.is_none(), |el| el.child(row.label.clone()))
        .when(row.action == RowAction::Current, |el| {
            el.child(div().flex_none().child(icon_el(
                Icon::Check,
                pal.accent,
                tokens::icon::RADIO(),
            )))
        })
        .into_any_element()
}

fn account_identity(account: &Account, handle: &str, pal: Pal) -> impl IntoElement {
    let name = if account.name.is_empty() {
        handle
    } else {
        &account.name
    };
    let user = User {
        avatar_url: account.avatar_url.clone(),
        ..User::default()
    };
    div()
        .flex()
        .items_center()
        .min_w_0()
        .gap(space::MD())
        .mr(space::MD())
        .child(
            div()
                .flex_none()
                .child(avatar(&user, tokens::avatar::MD(), pal)),
        )
        .child(
            div()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .with_text(type_scale::BODY())
                        .font_weight(tokens::weight::BOLD)
                        .child(name.to_owned()),
                )
                .child(
                    div()
                        .truncate()
                        .text_color(pal.fg_secondary)
                        .child(handle.to_owned()),
                ),
        )
}

/// Runs a picked row: the add row runs the sign-in helper as another account,
/// a stored account signs in (clearing the previous session's caches) and the
/// log-out row asks first, then forgets only the signed-in account.
fn run(action: RowAction, cx: &mut App) {
    match action {
        RowAction::Add => service::login(cx),
        RowAction::Switch(id) => service::accounts::switch(cx, &id),
        RowAction::Current => {}
        RowAction::Logout => crate::shell::confirm::ask(
            "Log out of X?",
            Some("You can log back in anytime."),
            "Log out",
            true,
            service::accounts::logout_active,
            cx,
        ),
    }
}

/// Registers the menu's keys; they only fire while the menu has focus.
pub fn bind_keys(cx: &mut App) {
    let context = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("escape", MenuDismiss, context),
        KeyBinding::new("up", MenuUp, context),
        KeyBinding::new("down", MenuDown, context),
        KeyBinding::new("home", MenuHome, context),
        KeyBinding::new("end", MenuEnd, context),
        KeyBinding::new("enter", MenuPick, context),
        KeyBinding::new("space", MenuPick, context),
    ]);
}

/// Global handle to the menu entity, installed by the shell.
pub struct AccountMenuHandle(pub Entity<AccountMenu>);

impl Global for AccountMenuHandle {}

/// Opens the menu at the account cell's click position.
pub fn open(position: Point<Pixels>, return_focus: Option<FocusHandle>, cx: &mut App) {
    let Some(menu) = cx
        .try_global::<AccountMenuHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    menu.update(cx, |menu, cx| {
        menu.show(position, return_focus, cx);
        cx.notify();
    });
}

/// Closes the menu if it is open; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(menu) = cx
        .try_global::<AccountMenuHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    let mut closed = false;
    menu.update(cx, |menu, cx| {
        if menu.open.is_some() {
            menu.close(cx);
            closed = true;
        }
    });
    closed
}

#[cfg(test)]
mod tests {
    use crate::ui::tokens::{self, size};

    #[test]
    fn fixture_accounts_are_opt_in_and_change_the_menu_without_auth() {
        use super::{RowAction, fixture_accounts, fixture_count, rows_for};

        assert_eq!(fixture_count(false, Some("3")), 0);
        assert_eq!(fixture_count(true, Some("bad")), 0);
        assert_eq!(fixture_count(true, Some("90")), 5);
        let mut manifest = fixture_accounts(fixture_count(true, Some("3")));
        let rows = rows_for(&manifest, "default");
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].action, RowAction::Current);
        assert_eq!(rows[1].label, "@xrs_sample_2");
        assert_eq!(rows[1].account.as_ref().unwrap().name, "Sample Account 2");
        assert_eq!(rows[2].action, RowAction::Switch("fixture-3".to_owned()));
        assert_eq!(rows[3].label, "Add an existing account");
        assert_eq!(rows[4].action, RowAction::Logout);
        assert!(manifest.activate("fixture-3"));
        let switched = rows_for(&manifest, "default");
        assert_eq!(switched[2].action, RowAction::Current);
        assert_eq!(switched[4].label, "Log out @xrs_sample_3");
    }

    #[test]
    fn menu_step_walks_every_visible_row_in_order() {
        use super::{fixture_accounts, menu_step, rows_for};

        let rows = rows_for(&fixture_accounts(3), "default");
        let n = rows.len();
        assert_eq!(menu_step(None, n, "down"), Some(0));
        assert_eq!(menu_step(Some(0), n, "up"), Some(0));
        for ix in 1..n {
            assert_eq!(menu_step(Some(ix - 1), n, "down"), Some(ix));
            assert_eq!(menu_step(Some(ix), n, "up"), Some(ix - 1));
        }
        assert_eq!(menu_step(Some(0), n, "end"), Some(n - 1));
        assert_eq!(menu_step(Some(n - 1), n, "down"), Some(n - 1));
        assert_eq!(menu_step(Some(n - 1), n, "home"), Some(0));
    }

    #[test]
    fn the_account_menu_matches_x_webs_panel() {
        // Live 1280 probe: a 300px panel, 12px above and below two 44px rows,
        // which is the 112px it measures.
        let panel = f32::from(size::ACCOUNT_MENU_WIDTH());
        let row = f32::from(size::MENU_ITEM());
        let pad = f32::from(tokens::space::MD());
        assert_eq!(panel, 300.0);
        assert_eq!(row, 44.0);
        assert_eq!(pad, 12.0);
        assert_eq!(pad * 2.0 + row * 2.0, 112.0);
    }
}
