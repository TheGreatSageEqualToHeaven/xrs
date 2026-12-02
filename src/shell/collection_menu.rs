//! The List and Community overflow menus.
//!
//! Both live in the collection page's top bar. The rows follow x-web's labels
//! ("Copy link to List", "Share List", "Show this List in For you",
//! "Report List"; "Copy link", "Share Community", "Report Community",
//! "Leave Community", "About Community"), plus an "Open in browser" row that
//! hands the same x.com URL to the system browser.
//!
//! Copy and open are real; everything else answers with the shared toast and
//! sends nothing to X, so no row can follow, join, leave or report anything.
//!
//! The shape is the trend menu's: rows are pure builders, the shell owns one
//! entity, and the button passes its position so the card can anchor there.

use std::time::Duration;

use crate::shell::toast;
use crate::ui::components::{activates, menu_step, menu_traps};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{
    WithTextStyle, color, icon, radius, shadow, size, space, type_scale, weight,
};
use gpui::{
    Anchor, Animation, AnimationExt as _, AnyElement, App, BoxShadow, Context, ElementId, Entity,
    FocusHandle, Global, Pixels, Point, Render, Window, anchored, deferred, div, ease_out_quint,
    point, prelude::*,
};

/// Which collection the menu belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    List,
    Community,
}

/// A page's answer to the menu's "About Community" row.
pub type AboutHandler = std::rc::Rc<dyn Fn(&mut App)>;

/// A row's handler: the page opens its sheet, confirms or writes.
pub type RowHandler = std::rc::Rc<dyn Fn(&mut App)>;

/// What the page behind the menu can do for rows that need it. A row is only
/// drawn when its handler is present, so a list the viewer does not own never
/// offers Edit or Delete.
#[derive(Clone, Default)]
pub struct Handlers {
    /// "About Community" switches the page's tab.
    pub about: Option<AboutHandler>,
    /// "Edit List" opens the edit sheet.
    pub edit: Option<RowHandler>,
    /// "Delete List" asks for confirmation and deletes.
    pub delete: Option<RowHandler>,
    /// "Leave Community" asks for confirmation and leaves.
    pub leave: Option<RowHandler>,
    /// "Pin List"/"Unpin List" pins the list to the profile.
    pub pin: Option<RowHandler>,
}

/// What a row does when picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    /// Copies the collection's x.com link and confirms it.
    CopyLink,
    /// Opens Windows' own share sheet with the collection's link.
    Share,
    /// Opens the same link in the system browser.
    OpenInBrowser,
    /// Switches the community page to its About tab (the page supplies the
    /// callback; without one the row explains itself).
    AboutTab,
    /// Opens the page's Edit List sheet.
    EditList,
    /// Deletes the list once the page has asked.
    DeleteList,
    /// Leaves the community once the page has asked.
    LeaveCommunity,
    /// Pins or unpins the list on the profile.
    PinList,
    /// Explains, locally, that xrs cannot do this.
    Unavailable(&'static str),
}

/// One menu row: a stable id, its x-web label and what picking it does.
#[derive(Debug, Clone, Copy)]
pub struct Row {
    id: &'static str,
    label: &'static str,
    action: Action,
    /// The leading glyph, as x-web draws beside every menu row.
    icon: Icon,
    /// x-web paints its emphasized row (Delete) in the destructive red.
    destructive: bool,
}

/// The rows of a List's menu, in x-web's order.
pub const LIST_ROWS: [Row; 8] = [
    Row {
        id: "list-menu-copy",
        label: "Copy link to List",
        action: Action::CopyLink,
        icon: Icon::Link,
        destructive: false,
    },
    Row {
        id: "list-menu-browser",
        label: "Open in browser",
        action: Action::OpenInBrowser,
        icon: Icon::ArrowUpRight,
        destructive: false,
    },
    Row {
        id: "list-menu-share",
        label: "Share List",
        action: Action::Share,
        icon: Icon::Share,
        destructive: false,
    },
    Row {
        id: "list-menu-for-you",
        label: "Show this List in For you",
        action: Action::Unavailable("Showing a List in For you isn't available in xrs yet"),
        icon: Icon::Lists,
        destructive: false,
    },
    Row {
        id: "list-menu-pin",
        label: "Pin List",
        action: Action::PinList,
        icon: Icon::Pin,
        destructive: false,
    },
    Row {
        id: "list-menu-edit",
        label: "Edit List",
        action: Action::EditList,
        icon: Icon::Pencil,
        destructive: false,
    },
    Row {
        id: "list-menu-delete",
        label: "Delete List",
        action: Action::DeleteList,
        icon: Icon::Trash,
        destructive: true,
    },
    Row {
        id: "list-menu-report",
        label: "Report List",
        action: Action::Unavailable("Reporting a List isn't available in xrs yet"),
        icon: Icon::Flag,
        destructive: false,
    },
];

/// The rows of a Community's menu. Leaving is listed but never sent.
pub const COMMUNITY_ROWS: [Row; 6] = [
    Row {
        id: "community-menu-copy",
        label: "Copy link",
        action: Action::CopyLink,
        icon: Icon::Link,
        destructive: false,
    },
    Row {
        id: "community-menu-browser",
        label: "Open in browser",
        action: Action::OpenInBrowser,
        icon: Icon::ArrowUpRight,
        destructive: false,
    },
    Row {
        id: "community-menu-share",
        label: "Share Community",
        action: Action::Share,
        icon: Icon::Share,
        destructive: false,
    },
    Row {
        id: "community-menu-report",
        label: "Report Community",
        action: Action::Unavailable("Reporting a Community isn't available in xrs yet"),
        icon: Icon::Flag,
        destructive: false,
    },
    Row {
        id: "community-menu-leave",
        label: "Leave Community",
        action: Action::LeaveCommunity,
        icon: Icon::Close,
        destructive: false,
    },
    Row {
        id: "community-menu-about",
        label: "About Community",
        action: Action::AboutTab,
        icon: Icon::Info,
        destructive: false,
    },
];

/// The rows for a collection kind.
fn rows(kind: Kind, _handlers: &Handlers) -> &'static [Row] {
    match kind {
        Kind::List => &LIST_ROWS,
        Kind::Community => &COMMUNITY_ROWS,
    }
}

/// Whether a row can run: the rows that need a page handler are hidden when
/// the page has none (a list the viewer does not own, a community they are not
/// in).
fn available(row: &Row, kind: Kind, handlers: &Handlers) -> bool {
    match (kind, row.action) {
        (_, Action::AboutTab) => handlers.about.is_some(),
        (Kind::List, Action::EditList) => handlers.edit.is_some(),
        (Kind::List, Action::DeleteList) => handlers.delete.is_some(),
        (Kind::Community, Action::LeaveCommunity) => handlers.leave.is_some(),
        (Kind::List, Action::PinList) => handlers.pin.is_some(),
        _ => true,
    }
}

/// One collection's public x.com URL.
pub fn url(kind: Kind, id: &str) -> String {
    match kind {
        Kind::List => format!("https://x.com/i/lists/{id}"),
        Kind::Community => format!("https://x.com/i/communities/{id}"),
    }
}

/// The open menu: what it belongs to and the position of its button.
struct Open {
    kind: Kind,
    id: String,
    position: Point<Pixels>,
    element: ElementId,
    /// The page's handlers for the rows that need one.
    handlers: Handlers,
    /// The rows this menu draws: the page's handlers decide which exist.
    rows: Vec<Row>,
    /// The ⋯ button that opened it; Escape gives it the keyboard back.
    return_focus: Option<FocusHandle>,
}

/// The floating collection menu; installed once by the shell.
pub struct CollectionMenu {
    open: Option<Open>,
    highlight: Option<usize>,
    /// Held so the panel can claim focus while it is open; Escape then reaches
    /// the shell's dismiss chain.
    focus: FocusHandle,
}

/// The rows an open menu draws, in order: the table minus rows its kind or
/// the page's handlers do not offer, with the pin label flipped for a pinned
/// list.
fn shown_rows(kind: Kind, handlers: &Handlers, pinned: bool) -> Vec<Row> {
    rows(kind, handlers)
        .iter()
        .copied()
        .filter(|row| available(row, kind, handlers))
        .map(|row| {
            if pinned && matches!(row.action, Action::PinList) {
                Row {
                    label: "Unpin List",
                    ..row
                }
            } else {
                row
            }
        })
        .collect()
}

impl CollectionMenu {
    /// A closed menu with a focus handle to claim when it opens.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            open: None,
            highlight: None,
            focus: cx.focus_handle(),
        }
    }

    /// Opens the menu for a collection at the button's position.
    #[expect(
        clippy::too_many_arguments,
        reason = "the menu is its kind, target, position, handlers, pin state and return focus"
    )]
    fn show(
        &mut self,
        kind: Kind,
        id: &str,
        position: Point<Pixels>,
        handlers: Handlers,
        pinned: bool,
        return_focus: Option<FocusHandle>,
    ) {
        let element = ElementId::Name(format!("collection-menu-{id}").into());
        let rows = shown_rows(kind, &handlers, pinned);
        self.open = Some(Open {
            kind,
            id: id.to_owned(),
            position,
            element,
            handlers,
            rows,
            return_focus,
        });
        self.highlight = None;
    }

    /// Arrows, Home/End, Enter/Space, Escape and Tab inside the open menu:
    /// the row walk is the shared `menu_step`, Enter/Space picks the
    /// highlighted row, Escape gives the keyboard back to the ⋯ button and Tab
    /// stays trapped in the panel.
    fn menu_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(open) = self.open.as_ref() else {
            return;
        };
        let len = open.rows.len();
        let return_focus = open.return_focus.clone();
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            self.close(cx);
            if let Some(focus) = return_focus {
                window.focus(&focus, cx);
            }
        } else if activates(key) {
            if let Some(row) = self.highlight.and_then(|ix| {
                self.open
                    .as_ref()
                    .and_then(|open| open.rows.get(ix))
                    .copied()
            }) {
                self.pick(row, window, cx);
            }
        } else if matches!(key, "up" | "down" | "home" | "end") {
            self.highlight = menu_step(self.highlight, len, key);
            cx.notify();
        } else if menu_traps(key) {
            // Tab stays in the menu rather than walking the page behind it.
        } else {
            return;
        }
        cx.stop_propagation();
    }

    /// Closes the menu.
    fn close(&mut self, cx: &mut Context<'_, Self>) {
        self.open = None;
        self.highlight = None;
        cx.notify();
    }

    /// Runs a row's action and closes the menu.
    fn pick(&mut self, row: Row, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(open) = self.open.take() else {
            return;
        };
        let link = url(open.kind, &open.id);
        cx.notify();
        match row.action {
            Action::CopyLink => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(link));
                toast::show(cx);
            }
            Action::OpenInBrowser => crate::shell::open_external_url(cx, &link),
            // Windows' own share sheet, the same surface a post's Share via…
            // row opens.
            Action::Share => {
                let title = match open.kind {
                    Kind::List => "List on X",
                    Kind::Community => "Community on X",
                };
                if let Err(error) = crate::share::share(window, &link, title, &link) {
                    log::warn!("share sheet unavailable: {error}");
                    toast::show_message(cx, "The Windows share sheet could not open");
                }
            }
            Action::AboutTab => match open.handlers.about {
                Some(about) => about(cx),
                None => toast::show_message(cx, "The About tab is on the Community page"),
            },
            Action::EditList => run(
                open.handlers.edit,
                cx,
                "Editing a List isn't available here",
            ),
            Action::DeleteList => run(
                open.handlers.delete,
                cx,
                "Deleting a List isn't available here",
            ),
            Action::LeaveCommunity => run(
                open.handlers.leave,
                cx,
                "Leaving a Community isn't available here",
            ),
            Action::PinList => run(open.handlers.pin, cx, "Pinning a List isn't available here"),
            Action::Unavailable(message) => toast::show_message(cx, message),
        }
    }
}

/// Runs a page handler, or explains the row when the page supplied none.
fn run(handler: Option<RowHandler>, cx: &mut App, message: &'static str) {
    match handler {
        Some(handler) => handler(cx),
        None => toast::show_message(cx, message),
    }
}

impl Render for CollectionMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(open) = self.open.as_ref() else {
            if self.focus.is_focused(window) {
                window.blur(cx);
            }
            return div().into_any_element();
        };
        // The panel takes focus so a click inside it is not a click outside and
        // so Escape can reach the shell's dismiss chain.
        if !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
        let position = open.position;
        let element = open.element.clone();
        let kind = open.kind;
        let highlight = self.highlight;
        let focus = self.focus.clone();
        let pal = theme::pal(cx);
        deferred(
            anchored()
                // Below the button's right edge, like the post menu, and
                // snapped inside the window when it would not fit.
                .anchor(Anchor::TopRight)
                .position(position)
                .offset(point(space::XS(), space::XS()))
                .snap_to_window_with_margin(space::SM())
                .child(panel(element, kind, &open.rows, pal, highlight, &focus, cx)),
        )
        .priority(crate::shell::layer::Layer::Menu.priority())
        .into_any_element()
    }
}

/// The menu card: the post menu's bordered, shadowed column of rows.
#[expect(
    clippy::too_many_arguments,
    reason = "the panel needs its element id, kind, rows, palette, highlight, focus and context"
)]
fn panel(
    id: ElementId,
    _kind: Kind,
    rows: &[Row],
    pal: Pal,
    highlight: Option<usize>,
    focus: &FocusHandle,
    cx: &mut Context<'_, CollectionMenu>,
) -> AnyElement {
    let mut card = div()
        .id("collection-menu")
        .track_focus(focus)
        // The menu owns the keyboard while it is up: arrows walk its rows,
        // Enter/Space picks the highlighted one, Escape hands the keyboard
        // back to the ⋯ and Tab stays inside.
        .on_key_down(cx.listener(CollectionMenu::menu_key))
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
        // A floating layer claims the pointer: otherwise the click that picks a
        // row would also open the row behind it.
        .occlude()
        .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close(cx)));
    for (index, row) in rows.iter().enumerate() {
        card = card.child(item(index, *row, Some(index) == highlight, pal, cx));
    }
    card.with_animation(id, entrance(), Styled::opacity)
        .into_any_element()
}

/// The entrance animation; the end state paints without scheduling frames when
/// reduce motion is on.
fn entrance() -> Animation {
    Animation::new(Duration::from_millis(crate::ui::tokens::motion::FAST_MS))
        .with_easing(ease_out_quint())
}

/// x-web's two-layer dropdown shadow (the post menu draws the same one).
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

/// One row: hover-washed, 15px label, its action on click.
fn item(
    index: usize,
    row: Row,
    highlighted: bool,
    pal: Pal,
    cx: &mut Context<'_, CollectionMenu>,
) -> AnyElement {
    // x-web's rows are bold with a leading glyph, all in the page colour;
    // the emphasized row (Delete, Leave) is the destructive red.
    let color = if row.destructive {
        color::DANGER
    } else {
        pal.fg
    };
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
        .font_weight(weight::BOLD)
        .text_color(color)
        .when(highlighted, |el| el.bg(pal.hover))
        .on_hover(
            cx.listener(move |this: &mut CollectionMenu, hovered: &bool, _, cx| {
                if *hovered && this.highlight != Some(index) {
                    this.highlight = Some(index);
                    cx.notify();
                }
            }),
        )
        .on_click(cx.listener(move |this, _, window, cx| this.pick(row, window, cx)))
        .child(icon_el(row.icon, color, icon::CONTEXT()))
        .child(row.label)
        .into_any_element()
}

/// Global handle to the menu entity, installed by the shell.
pub struct CollectionMenuHandle(pub Entity<CollectionMenu>);

impl Global for CollectionMenuHandle {}

/// Closes the menu if it is open; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(menu) = cx
        .try_global::<CollectionMenuHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if menu.read(cx).open.is_none() {
        return false;
    }
    menu.update(cx, CollectionMenu::close);
    true
}

/// Opens the menu for a collection at the button's position; a no-op before
/// the shell installs it.
#[expect(
    clippy::too_many_arguments,
    reason = "the menu is its kind, target, position, handlers, pin state, return focus and context"
)]
pub fn open(
    kind: Kind,
    id: &str,
    position: Point<Pixels>,
    handlers: Handlers,
    pinned: bool,
    return_focus: Option<FocusHandle>,
    cx: &mut App,
) {
    let Some(menu) = cx
        .try_global::<CollectionMenuHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    menu.update(cx, |menu, cx| {
        menu.show(kind, id, position, handlers, pinned, return_focus);
        cx.notify();
    });
}

#[cfg(test)]
mod tests {
    use super::{
        Action, COMMUNITY_ROWS, Handlers, Kind, LIST_ROWS, RowHandler, available, shown_rows, url,
    };
    use crate::ui::components::{menu_step, menu_traps, traps_tab};
    use std::rc::Rc;

    #[test]
    fn the_menu_walks_its_rows_and_traps_tab() {
        // A list the viewer owns draws said rows plus its page-owned ones.
        let handler: RowHandler = Rc::new(|_: &mut gpui::App| {});
        let handlers = Handlers {
            edit: Some(Rc::clone(&handler)),
            delete: Some(Rc::clone(&handler)),
            pin: Some(handler),
            ..Handlers::default()
        };
        let rows = shown_rows(Kind::List, &handlers, false);
        let n = rows.len();
        assert!(n >= 6, "an owned list draws its owner rows too");
        // Arrows walk without wrapping; from nothing Down starts at the top
        // and Up at the bottom.
        assert_eq!(menu_step(None, n, "down"), Some(0));
        assert_eq!(menu_step(None, n, "up"), Some(n - 1));
        assert_eq!(menu_step(Some(0), n, "down"), Some(1));
        assert_eq!(menu_step(Some(0), n, "up"), Some(0), "the top holds");
        assert_eq!(
            menu_step(Some(n - 1), n, "down"),
            Some(n - 1),
            "the end holds"
        );
        assert_eq!(menu_step(Some(2), n, "home"), Some(0));
        assert_eq!(menu_step(Some(0), n, "end"), Some(n - 1));
        // Tab is trapped by the panel and never moves the highlight.
        assert!(traps_tab("tab") && menu_traps("tab"));
        assert_eq!(menu_step(Some(1), n, "tab"), Some(1));
        // Enter/Space run whatever row the walk landed on.
        let landed = menu_step(Some(0), n, "down").unwrap();
        assert_eq!(rows[landed].label, rows[1].label);
        // A pinned list flips its pin row's label without moving it.
        let pinned = shown_rows(Kind::List, &handlers, true);
        let pin_at = pinned.iter().position(|row| row.label == "Unpin List");
        assert_eq!(pin_at, rows.iter().position(|row| row.label == "Pin List"));
    }

    #[test]
    fn copy_and_open_are_always_drawn_and_the_rest_need_a_handler() {
        for (kind, table) in [
            (Kind::List, &LIST_ROWS[..]),
            (Kind::Community, &COMMUNITY_ROWS[..]),
        ] {
            let live: Vec<&str> = table
                .iter()
                .filter(|row| matches!(row.action, Action::CopyLink | Action::OpenInBrowser))
                .map(|row| row.label)
                .collect();
            assert_eq!(live.len(), 2, "one copy row and one browser row");
            assert_eq!(live[1], "Open in browser");
            assert!(
                live[0].starts_with("Copy link"),
                "x-web labels the copy row 'Copy link to List' / 'Copy link'"
            );
            // With no page handlers, the page-owned rows stay hidden and every
            // remaining row either explains itself or is a link.
            let none = Handlers::default();
            for row in table {
                let page_owned = matches!(
                    row.action,
                    Action::AboutTab
                        | Action::EditList
                        | Action::DeleteList
                        | Action::LeaveCommunity
                        | Action::PinList
                );
                assert_eq!(
                    available(row, kind, &none),
                    !page_owned,
                    "{} needs a page handler",
                    row.label
                );
            }
        }
    }

    #[test]
    fn the_about_row_switches_the_page_instead_of_leaving_it() {
        let about = COMMUNITY_ROWS
            .iter()
            .find(|row| row.label == "About Community")
            .expect("the row is listed");
        assert!(matches!(about.action, Action::AboutTab));
        // Lists have no About row, so a list menu never grows one.
        assert!(LIST_ROWS.iter().all(|row| row.label != "About Community"));
    }

    #[test]
    fn leaving_a_community_is_only_offered_to_members() {
        let leave = COMMUNITY_ROWS
            .iter()
            .find(|row| row.label == "Leave Community")
            .expect("the row is listed");
        assert!(matches!(leave.action, Action::LeaveCommunity));
        // Without the page's handler the row is hidden: a visitor is never
        // offered "Leave Community".
        assert!(!available(leave, Kind::Community, &Handlers::default()));
        let member = Handlers {
            leave: Some(Rc::new(|_: &mut gpui::App| {}) as RowHandler),
            ..Handlers::default()
        };
        assert!(available(leave, Kind::Community, &member));
        // No row mentions following or joining: the header buttons own those.
        for row in LIST_ROWS.iter().chain(COMMUNITY_ROWS.iter()) {
            assert!(!row.label.contains("Follow"), "{}", row.label);
            assert!(!row.label.contains("Join"), "{}", row.label);
        }
        assert_eq!(
            LIST_ROWS.len(),
            8,
            "Pin, Edit and Delete joined the list rows"
        );
        assert_eq!(COMMUNITY_ROWS.len(), 6);
    }

    #[test]
    fn the_links_point_at_the_public_pages() {
        assert_eq!(url(Kind::List, "42"), "https://x.com/i/lists/42");
        assert_eq!(url(Kind::Community, "7"), "https://x.com/i/communities/7");
    }

    #[test]
    fn every_row_has_its_own_id() {
        let ids: Vec<&str> = LIST_ROWS
            .iter()
            .chain(COMMUNITY_ROWS.iter())
            .map(|row| row.id)
            .collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), ids.len(), "a hover cannot highlight two rows");
    }
}
