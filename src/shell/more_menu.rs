//! The rail's More popover: the destinations x-web tucks behind its last rail
//! item (Lists, Bookmarks, Communities, settings and display).
//!
//! Like the post overflow menu, the panel is a floating layer owned by the
//! shell: the More row hands it the click position, and it draws above
//! everything until a row, Escape or a click outside closes it.

use crate::ui::{
    icons::{Icon, icon_el},
    nav::{self, Route},
    theme::{self, Pal},
    tokens::{self, WithTextStyle, radius, shadow, size, space},
};
use gpui::{
    Anchor, AnimationExt as _, AnyElement, App, BoxShadow, Context, ElementId, Entity, FocusHandle,
    Global, KeyBinding, Pixels, Point, Render, Window, actions, anchored, deferred, div, point,
    prelude::*,
};

/// The key context that owns the menu's keys while it has focus.
const KEY_CONTEXT: &str = "more_menu";

actions!(
    more_menu,
    [
        /// Escape closes the menu before it can navigate.
        MenuDismiss
    ]
);

/// What a row does when it is picked.
#[derive(Clone)]
enum Action {
    /// Opens a destination.
    Go(Route),
    /// Opens the keyboard-shortcut sheet.
    Shortcuts,
    /// Hands an x.com page to the signed-in `WebView2` window, for the flows
    /// xrs does not draw itself.
    Web(&'static str),
    /// Opens a page on another site in the system browser, where the
    /// signed-in `WebView2` window refuses to go.
    Browser(&'static str),
}

/// One row: a stable id, its glyph, its label and what it does.
#[derive(Clone)]
struct Row {
    id: &'static str,
    icon: Icon,
    label: &'static str,
    action: Action,
}

/// x-web's More menu, in its order: its own rows keep the positions live
/// x.com gives them (Lists, Communities, the four business rows, then
/// Settings and privacy), with xrs's Bookmarks, Display and shortcuts rows
/// slotted between. The four business destinations are pages this client does
/// not draw: Creator Studio, Business and Create your Space are x.com pages,
/// so they open in the `WebView2` helper, while Ads lives on ads.x.com and
/// goes to the system browser the helper will not reach.
const ROWS: [Row; 10] = [
    Row {
        id: "more-lists",
        icon: Icon::Lists,
        label: "Lists",
        action: Action::Go(Route::Lists),
    },
    Row {
        id: "more-bookmarks",
        icon: Icon::Bookmarks,
        label: "Bookmarks",
        action: Action::Go(Route::Bookmarks),
    },
    Row {
        id: "more-communities",
        icon: Icon::Communities,
        label: "Communities",
        action: Action::Go(Route::Communities),
    },
    Row {
        id: "more-creators",
        icon: Icon::Pencil,
        label: "Creator Studio",
        action: Action::Web("https://x.com/i/jf/creators/studio"),
    },
    Row {
        id: "more-business",
        icon: Icon::Briefcase,
        label: "Business",
        action: Action::Web("https://x.com/i/verified-orgs-signup"),
    },
    Row {
        id: "more-ads",
        icon: Icon::BarChart,
        label: "Ads",
        action: Action::Browser("https://ads.x.com/?ref=gl-tw-tw-twitter-ads-rweb"),
    },
    Row {
        id: "more-space",
        icon: Icon::Mic,
        label: "Create your Space",
        action: Action::Web("https://x.com/i/spaces/start"),
    },
    Row {
        id: "more-display",
        icon: Icon::Sun,
        label: "Display",
        action: Action::Go(Route::Settings),
    },
    Row {
        id: "more-shortcuts",
        icon: Icon::Keyboard,
        label: "Keyboard shortcuts",
        action: Action::Shortcuts,
    },
    Row {
        id: "more-settings",
        icon: Icon::Settings,
        label: "Settings and privacy",
        action: Action::Go(Route::Settings),
    },
];

/// The open menu: where it was opened, its entrance-animation id and the
/// stop Escape hands the keyboard back to.
struct Open {
    position: Point<Pixels>,
    id: ElementId,
    return_focus: Option<FocusHandle>,
}

/// The floating More menu; installed once by the shell.
pub struct MoreMenu {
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

impl MoreMenu {
    /// A closed menu with a focus handle to claim when it opens.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let mut menu = Self {
            open: None,
            focus: cx.focus_handle(),
            focus_pending: false,
            highlight: None,
            opens: 0,
        };
        // Screenshot aid: XRS_MORE_MENU=1 opens the popover at startup, so a
        // capture can show it without a click. The anchor snaps it inside the
        // window, so the exact point only decides the corner.
        if crate::dev_aid::value("XRS_MORE_MENU").is_some_and(|value| value.trim() == "1") {
            menu.show(point(space::MD(), space::MD()), None);
        }
        menu
    }

    /// Opens the panel at a window position, replacing any open one, with the
    /// first row highlighted the way an ARIA menu opens.
    fn show(&mut self, position: Point<Pixels>, return_focus: Option<FocusHandle>) {
        self.opens = self.opens.wrapping_add(1);
        self.open = Some(Open {
            position,
            id: ElementId::Name(format!("more-menu-open-{}", self.opens).into()),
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

    /// Arrows, Enter/Space and Escape inside the open menu. The row walk is the
    /// shared `menu_step`, so Up/Down/Home/End behave like every other
    /// dropdown's.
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
            if let Some(action) = self
                .highlight
                .and_then(|ix| ROWS.get(ix))
                .map(|row| row.action.clone())
            {
                self.close(cx);
                act(action, cx);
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

impl Render for MoreMenu {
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
                // x-web hangs it off the More row's left edge and bottom, and
                // snaps inside the window when short.
                .anchor(Anchor::BottomLeft)
                .position(position)
                .snap_to_window_with_margin(space::SM())
                .child(menu_panel(menu_id, pal, &focus, self.highlight, cx)),
        )
        .priority(crate::shell::layer::Layer::Menu.priority())
        .into_any_element()
    }
}

/// The menu card: a bordered, shadowed column of destination rows.
fn menu_panel(
    id: ElementId,
    pal: Pal,
    focus: &FocusHandle,
    highlight: Option<usize>,
    cx: &mut Context<'_, MoreMenu>,
) -> AnyElement {
    let mut panel = div()
        .id("more-menu")
        .key_context(KEY_CONTEXT)
        .track_focus(focus)
        // The menu owns the keyboard while it is up: the arrows walk its rows,
        // Enter/Space picks the highlighted one and Escape gives the keyboard
        // back to the row that opened it.
        .on_key_down(cx.listener(MoreMenu::menu_key))
        .on_action(cx.listener(|this: &mut MoreMenu, _: &MenuDismiss, _, cx| this.close(cx)))
        .w(size::MORE_MENU_WIDTH())
        .flex()
        .flex_col()
        .rounded(radius::MENU())
        .bg(pal.bg)
        // x-web's panel carries no border: the shadow alone separates it.
        .shadow(menu_shadow())
        .overflow_hidden()
        .text_color(pal.fg)
        // A floating layer is a sibling of the page, so it must claim the
        // pointer and close when the click lands elsewhere.
        .occlude()
        .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close(cx)));
    for (ix, row) in ROWS.iter().enumerate() {
        panel = panel.child(menu_item(row, highlight == Some(ix), pal, cx));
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

/// The entrance animation shared with the post menu.
fn entrance() -> gpui::Animation {
    gpui::Animation::new(std::time::Duration::from_millis(tokens::motion::FAST_MS))
        .with_easing(gpui::ease_out_quint())
}

/// One 56px row: a 24px glyph, a 24px gap, then the label at x-web's 20/24
/// bold.
fn menu_item(row: &Row, highlighted: bool, pal: Pal, cx: &mut Context<'_, MoreMenu>) -> AnyElement {
    let action = row.action.clone();
    div()
        .id(row.id)
        .when(highlighted, move |el| {
            el.bg(tokens::with_alpha(pal.fg, tokens::alpha::WASH))
        })
        .h(size::MORE_MENU_ITEM())
        .w_full()
        .flex()
        .items_center()
        .gap(size::MORE_MENU_GAP())
        .px(space::LG())
        .cursor_pointer()
        .with_text(tokens::type_scale::TITLE())
        .font_weight(tokens::weight::BOLD)
        // x-web washes a menu row with 10% of the foreground and deepens it
        // to 20% while the press is held, the same two shared alphas the
        // rail rows and tabs use.
        .hover(move |style| {
            style.bg(tokens::with_alpha(pal.fg, tokens::alpha::WASH))
        })
        .active(move |style| {
            style.bg(tokens::with_alpha(
                pal.fg,
                tokens::alpha::PRESSED_WASH,
            ))
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.close(cx);
            act(action.clone(), cx);
        }))
        .child(icon_el(row.icon, pal.fg, size::MORE_MENU_ICON()))
        .child(row.label)
        .into_any_element()
}

/// Registers the menu's keys; they only fire while the menu has focus.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", MenuDismiss, Some(KEY_CONTEXT))]);
}

/// Global handle to the menu entity, installed by the shell.
pub struct MoreMenuHandle(pub Entity<MoreMenu>);

impl Global for MoreMenuHandle {}

/// Closes the menu if it is open; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(menu) = cx
        .try_global::<MoreMenuHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if menu.read(cx).open.is_none() {
        return false;
    }
    menu.update(cx, MoreMenu::close);
    true
}

/// Opens the menu at a click position; navigates to Settings when the shell has
/// not installed the menu yet.
pub fn open(position: Point<Pixels>, return_focus: Option<FocusHandle>, cx: &mut App) {
    let Some(menu) = cx
        .try_global::<MoreMenuHandle>()
        .map(|handle| handle.0.clone())
    else {
        nav::navigate(cx, Route::Settings);
        return;
    };
    menu.update(cx, |menu, cx| {
        menu.show(position, return_focus);
        cx.notify();
    });
}

/// Runs a picked row, whether the pointer clicked it or Enter/Space picked the
/// highlighted one.
fn act(action: Action, cx: &mut App) {
    match action {
        Action::Go(route) => nav::navigate(cx, route),
        Action::Shortcuts => crate::shell::shortcuts::open(cx),
        // x-web's own page, in the signed-in WebView2 window.
        Action::Web(url) => crate::shell::webview::open(url, "That page", cx),
        // Not an x.com host, so it goes to the system browser rather than the
        // signed-in web window.
        Action::Browser(url) => crate::shell::open_external_url(cx, url),
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, ROWS};
    use crate::ui::tokens::{self, size};

    #[test]
    fn the_menu_matches_x_webs_panel() {
        // Live 1280 probe of x.com's rail menu: a 318px panel, 56px rows, a
        // 24px glyph, 24px to the label, 20/24 bold text and 12px corners.
        assert_eq!(f32::from(size::MORE_MENU_WIDTH()), 318.0);
        assert_eq!(f32::from(size::MORE_MENU_ITEM()), 56.0);
        assert_eq!(f32::from(size::MORE_MENU_ICON()), 24.0);
        assert_eq!(f32::from(size::MORE_MENU_GAP()), 24.0);
        assert_eq!(f32::from(tokens::radius::MENU()), 12.0);
        // x-web's own rows keep its order: Lists and Communities first, the
        // four business rows next, Settings and privacy last.
        let labels: Vec<&str> = ROWS.iter().map(|row| row.label).collect();
        assert_eq!(
            labels,
            [
                "Lists",
                "Bookmarks",
                "Communities",
                "Creator Studio",
                "Business",
                "Ads",
                "Create your Space",
                "Display",
                "Keyboard shortcuts",
                "Settings and privacy"
            ]
        );
    }

    #[test]
    fn the_arrows_walk_the_rows_the_menu_draws() {
        use crate::ui::components::menu_step;
        let n = ROWS.len();
        // The panel draws all ten rows, so the walk is over ten.
        assert_eq!(n, 10);
        // Opening highlights the first row; Down/Up step without wrapping and
        // Home/End jump to the ends, the shared rule every dropdown follows.
        assert_eq!(menu_step(None, n, "down"), Some(0));
        assert_eq!(menu_step(None, n, "up"), Some(n - 1));
        assert_eq!(menu_step(Some(0), n, "up"), Some(0));
        assert_eq!(menu_step(Some(n - 1), n, "down"), Some(n - 1));
        assert_eq!(menu_step(Some(0), n, "end"), Some(n - 1));
        assert_eq!(menu_step(Some(n - 1), n, "home"), Some(0));
        // The ends are the menu's own first and last rows.
        assert_eq!(ROWS[0].label, "Lists");
        assert_eq!(ROWS[n - 1].label, "Settings and privacy");
    }

    #[test]
    fn the_business_rows_open_x_com_pages() {
        // The hrefs are the ones x.com's own menu carries (live 1280 probe).
        let pages: Vec<(&str, &str)> = ROWS
            .iter()
            .filter_map(|row| match &row.action {
                Action::Web(url) => Some((row.label, *url)),
                _ => None,
            })
            .collect();
        assert_eq!(
            pages,
            [
                ("Creator Studio", "https://x.com/i/jf/creators/studio"),
                ("Business", "https://x.com/i/verified-orgs-signup"),
                ("Create your Space", "https://x.com/i/spaces/start")
            ]
        );
        // The webview helper only accepts x.com hosts, so every row that hands
        // it a page must name one.
        for (label, url) in pages {
            assert!(
                url.starts_with("https://x.com/"),
                "{label} would be refused: {url}"
            );
        }
        // Ads leads off x.com (ads.x.com), where the signed-in web window
        // refuses to go, so it opens in the system browser instead.
        let ads = ROWS.iter().find(|row| row.label == "Ads").expect("ads row");
        assert!(matches!(
            ads.action,
            Action::Browser("https://ads.x.com/?ref=gl-tw-tw-twitter-ads-rweb")
        ));
    }
}
