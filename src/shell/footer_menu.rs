//! The discovery column's footer menu: the three links x-web tucks behind
//! the footer's "More".
//!
//! Like the rail's menus it is a floating layer owned by the shell: the footer
//! hands it the click position, and it draws above the cards until a row,
//! Escape or a click outside closes it. Each row opens its page in the system
//! browser, which is where x-web's footer links also lead.

use crate::ui::{
    theme::{self, Pal},
    tokens::{self, WithTextStyle, radius, shadow, size, space},
};
use gpui::{
    Anchor, AnimationExt as _, AnyElement, App, BoxShadow, Context, ElementId, Entity, FocusHandle,
    Global, KeyBinding, Pixels, Point, Render, Window, actions, anchored, deferred, div, point,
    prelude::*,
};

/// The key context that owns the menu's keys while it has focus.
const KEY_CONTEXT: &str = "footer_menu";

actions!(
    footer_menu,
    [
        /// Escape closes the menu before it can open a page.
        MenuDismiss
    ]
);

/// x-web's footer menu, in its order, with the page each row opens (the live
/// 1280 DOM's hrefs).
const ROWS: [(&str, &str); 3] = [
    ("About", "https://about.x.com"),
    ("Get App", "https://help.x.com/using-x/download-the-x-app"),
    ("Developers", "https://developer.x.com"),
];

/// The open menu: where it was opened, its entrance-animation id and the stop
/// Escape hands the keyboard back to (the footer link, when it has one).
struct Open {
    position: Point<Pixels>,
    id: ElementId,
    return_focus: Option<FocusHandle>,
}

/// The floating footer menu; installed once by the shell.
pub struct FooterMenu {
    open: Option<Open>,
    focus: FocusHandle,
    /// Set on open; the render that follows claims focus, since opening has no
    /// window to focus with.
    focus_pending: bool,
    /// The row the arrows highlight; the first row takes it as the menu opens.
    highlight: Option<usize>,
    /// How many times the menu has opened, so its animation id stays unique.
    opens: u64,
}

impl FooterMenu {
    /// A closed menu with a focus handle to claim when it opens.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let mut menu = Self {
            open: None,
            focus: cx.focus_handle(),
            focus_pending: false,
            highlight: None,
            opens: 0,
        };
        // Screenshot aid: XRS_FOOTER_MENU=1 opens the menu at startup, so a
        // capture can show it without a click. The anchor snaps it inside the
        // window, so the point only decides the corner.
        if crate::dev_aid::value("XRS_FOOTER_MENU").is_some_and(|value| value.trim() == "1") {
            menu.show(point(space::XL(), space::XL()), None);
        }
        menu
    }

    /// Opens the panel at a window position, replacing any open one, with the
    /// first row highlighted the way an ARIA menu opens.
    fn show(&mut self, position: Point<Pixels>, return_focus: Option<FocusHandle>) {
        self.opens = self.opens.wrapping_add(1);
        self.open = Some(Open {
            position,
            id: ElementId::Name(format!("footer-menu-open-{}", self.opens).into()),
            return_focus,
        });
        self.highlight = Some(0);
        self.focus_pending = true;
    }

    /// Closes the menu; focus returns to the page on the next render.
    fn close(&mut self, cx: &mut Context<'_, Self>) {
        self.open = None;
        self.highlight = None;
        cx.notify();
    }

    /// Arrows, Enter/Space and Escape inside the open menu. The walk is the
    /// shared `menu_step` over the three rows the panel draws.
    fn menu_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(open) = self.open.as_ref() else {
            return;
        };
        let return_focus = open.return_focus.clone();
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            self.close(cx);
            if let Some(focus) = return_focus {
                window.focus(&focus, cx);
            }
            cx.stop_propagation();
            return;
        }
        if crate::ui::components::activates(key) {
            if let Some((_, url)) = self.highlight.and_then(|ix| ROWS.get(ix)).copied() {
                self.close(cx);
                crate::shell::open_external_url(cx, url);
            }
            cx.stop_propagation();
            return;
        }
        if matches!(key, "up" | "down" | "home" | "end") {
            self.highlight = crate::ui::components::menu_step(self.highlight, ROWS.len(), key);
            cx.notify();
            cx.stop_propagation();
        }
    }
}

impl Render for FooterMenu {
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
                // x-web's footer menu opens above the link, growing upwards,
                // and snaps inside the window when short.
                .anchor(Anchor::BottomLeft)
                .position(position)
                .offset(point(-space::SM(), -space::SM()))
                .snap_to_window_with_margin(space::SM())
                .child(menu_panel(menu_id, pal, &focus, self.highlight, cx)),
        )
        .priority(crate::shell::layer::Layer::Menu.priority())
        .into_any_element()
    }
}

/// The menu card: three plain rows, sized to its widest label like x-web's.
fn menu_panel(
    id: ElementId,
    pal: Pal,
    focus: &FocusHandle,
    highlight: Option<usize>,
    cx: &mut Context<'_, FooterMenu>,
) -> AnyElement {
    let mut panel = div()
        .id("footer-menu")
        .key_context(KEY_CONTEXT)
        .track_focus(focus)
        // The menu owns the keyboard while it is up: arrows walk its rows,
        // Enter/Space opens the highlighted page and Escape returns the
        // keyboard to the footer link that opened it.
        .on_key_down(cx.listener(FooterMenu::menu_key))
        .on_action(cx.listener(|this: &mut FooterMenu, _: &MenuDismiss, _, cx| this.close(cx)))
        .flex()
        .flex_col()
        // x-web's panel is 114 wide and 12px round, with no border: it is as
        // wide as its widest row and the shadow alone separates it.
        .rounded(radius::MENU())
        .bg(pal.bg)
        .shadow(menu_shadow())
        .overflow_hidden()
        .text_color(pal.fg)
        // A floating layer is a sibling of the page, so it must claim the
        // pointer and close when the click lands elsewhere.
        .occlude()
        .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close(cx)));
    for (ix, (label, url)) in ROWS.into_iter().enumerate() {
        panel = panel.child(menu_item(label, url, highlight == Some(ix), pal, cx));
    }
    panel
        .with_animation(id, entrance(), Styled::opacity)
        .into_any_element()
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

/// The entrance animation shared with the other menus.
fn entrance() -> gpui::Animation {
    gpui::Animation::new(std::time::Duration::from_millis(tokens::motion::FAST_MS))
        .with_easing(gpui::ease_out_quint())
}

/// One row: a 44px line of 15px text, 16px in from the panel edge, opening its
/// page in the system browser.
fn menu_item(
    label: &'static str,
    url: &'static str,
    highlighted: bool,
    pal: Pal,
    cx: &mut Context<'_, FooterMenu>,
) -> AnyElement {
    div()
        .id(label)
        .when(highlighted, move |el| el.bg(pal.hover))
        .h(size::MENU_ITEM())
        .w_full()
        .flex()
        .items_center()
        .px(space::LG())
        .cursor_pointer()
        .with_text(tokens::type_scale::BODY())
        .hover(move |style| style.bg(pal.hover))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.close(cx);
            crate::shell::open_external_url(cx, url);
        }))
        .child(label)
        .into_any_element()
}

/// Registers the menu's keys; they only fire while the menu has focus.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", MenuDismiss, Some(KEY_CONTEXT))]);
}

/// Global handle to the menu entity, installed by the shell.
pub struct FooterMenuHandle(pub Entity<FooterMenu>);

impl Global for FooterMenuHandle {}

/// Opens the menu at the footer link's click position.
pub fn open(position: Point<Pixels>, return_focus: Option<FocusHandle>, cx: &mut App) {
    let Some(menu) = cx
        .try_global::<FooterMenuHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    menu.update(cx, |menu, cx| {
        menu.show(position, return_focus);
        cx.notify();
    });
}

/// Closes the menu if it is open; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(menu) = cx
        .try_global::<FooterMenuHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if menu.read(cx).open.is_none() {
        return false;
    }
    menu.update(cx, FooterMenu::close);
    true
}

#[cfg(test)]
mod tests {
    use super::ROWS;

    #[test]
    fn the_arrows_walk_the_rows_the_menu_draws() {
        use crate::ui::components::menu_step;
        let n = ROWS.len();
        assert_eq!(n, 3);
        // Opening highlights the first row; the walk covers all three and the
        // ends are the menu's own first and last links.
        assert_eq!(menu_step(None, n, "down"), Some(0));
        assert_eq!(menu_step(None, n, "up"), Some(n - 1));
        assert_eq!(menu_step(Some(0), n, "end"), Some(n - 1));
        assert_eq!(menu_step(Some(n - 1), n, "home"), Some(0));
        assert_eq!(ROWS[0].0, "About");
        assert_eq!(ROWS[n - 1].0, "Developers");
        // Enter opens the highlighted row's page, so the walk's index must
        // index the same array the panel draws.
        assert_eq!(ROWS[1].1, "https://help.x.com/using-x/download-the-x-app");
    }

    #[test]
    fn the_menu_lists_x_webs_footer_rows() {
        // The live 1280 DOM: About, Get App and Developers, each an x.com
        // page the system browser opens.
        assert_eq!(
            ROWS,
            [
                ("About", "https://about.x.com"),
                ("Get App", "https://help.x.com/using-x/download-the-x-app"),
                ("Developers", "https://developer.x.com")
            ]
        );
    }
}
