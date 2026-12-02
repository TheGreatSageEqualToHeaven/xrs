//! The bookmark folder chip's overflow menu: Edit Folder, Delete Folder.
//!
//! x-web hangs "Edit Folder" and "Delete Folder" off each folder chip. The menu
//! is a floating `Layer::Menu` card anchored at the ⋯ button: it takes the
//! keyboard while it is up (arrows walk its rows, Enter or Space picks one, Tab
//! stays inside) and Escape hands the keyboard back to the button.

use crate::ui::components::{ClickHandler, activates, menu_step};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{WithTextStyle, icon, radius, size, space, type_scale, weight};
use gpui::{
    Anchor, AnyElement, App, Context, Entity, FocusHandle, Global, KeyBinding, Pixels, Point,
    Render, Window, actions, anchored, deferred, div, point, prelude::*,
};

/// The two rows, in x-web's order and words.
const ROWS: [&str; 2] = ["Edit Folder", "Delete Folder"];

/// Which row a pick runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FolderAction {
    Edit,
    Delete,
}

/// The row at `index`, for the menu's keyboard and its test.
fn action_at(index: usize) -> Option<FolderAction> {
    match index {
        0 => Some(FolderAction::Edit),
        1 => Some(FolderAction::Delete),
        _ => None,
    }
}

struct Open {
    position: Point<Pixels>,
    /// The ⋯ button that opened it; Escape gives it the keyboard back.
    return_focus: Option<FocusHandle>,
    edit: ClickHandler,
    delete: ClickHandler,
}

/// The shell's one folder menu.
pub struct FolderMenu {
    open: Option<Open>,
    highlight: Option<usize>,
    focus: FocusHandle,
}

impl FolderMenu {
    /// A closed menu.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            open: None,
            highlight: None,
            focus: cx.focus_handle(),
        }
    }

    /// Arrows, Home/End, Enter/Space, Escape and Tab inside the open menu.
    fn menu_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.open.is_none() {
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            self.close(window, cx);
        } else if activates(key) {
            if let Some(action) = self.highlight.and_then(action_at) {
                self.pick(action, window, cx);
            }
        } else if matches!(key, "up" | "down" | "home" | "end") {
            self.highlight = menu_step(self.highlight, ROWS.len(), key);
            cx.notify();
        } else {
            return;
        }
        cx.stop_propagation();
    }

    /// Runs the picked row and closes the menu.
    fn pick(&mut self, action: FolderAction, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(open) = self.open.take() else {
            return;
        };
        self.highlight = None;
        cx.notify();
        if let Some(focus) = open.return_focus {
            window.focus(&focus, cx);
        }
        match action {
            FolderAction::Edit => (open.edit)(window, cx),
            FolderAction::Delete => (open.delete)(window, cx),
        }
    }

    /// Closes the menu and restores the overflow button's focus.
    fn close(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(focus) = self.open.take().and_then(|open| open.return_focus) {
            window.focus(&focus, cx);
        }
        self.highlight = None;
        cx.notify();
    }
}

/// Closes the folder menu if it is open; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(menu) = cx
        .try_global::<FolderMenuHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if menu.read(cx).open.is_none() {
        return false;
    }
    super::with_compose_window(cx, move |window, cx| {
        menu.update(cx, |menu, cx| menu.close(window, cx));
    });
    true
}

/// The shell's handle to the one folder menu.
pub struct FolderMenuHandle(pub Entity<FolderMenu>);

impl Global for FolderMenuHandle {}

/// Opens the menu for a folder at the ⋯ button's position; a no-op before the
/// shell installs it.
pub fn open(
    position: Point<Pixels>,
    return_focus: Option<FocusHandle>,
    edit: ClickHandler,
    delete: ClickHandler,
    cx: &mut App,
) {
    let Some(menu) = cx
        .try_global::<FolderMenuHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    menu.update(cx, |menu, cx| {
        menu.open = Some(Open {
            position,
            return_focus,
            edit,
            delete,
        });
        menu.highlight = Some(0);
        cx.notify();
    });
}

impl Render for FolderMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(open) = self.open.as_ref() else {
            if self.focus.is_focused(window) {
                window.blur(cx);
            }
            return div().into_any_element();
        };
        // The panel takes focus so a click inside it is not a click outside
        // and so Escape can reach the shell's dismiss chain.
        if !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
        let pal = theme::pal(cx);
        let position = open.position;
        let focus = self.focus.clone();
        let highlight = self.highlight;
        let mut card = div()
            .id("bookmark-folder-menu")
            .track_focus(&focus)
            .key_context("bookmark-folder-menu")
            .on_action(|_: &StayInMenu, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(FolderMenu::menu_key))
            .min_w(size::MENU_MIN())
            .flex()
            .flex_col()
            .rounded(radius::CARD())
            .bg(pal.bg)
            .border_1()
            .border_color(pal.border)
            .overflow_hidden()
            .text_color(pal.fg)
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close(window, cx)));
        for (index, label) in ROWS.iter().enumerate() {
            card = card.child(row(index, label, Some(index) == highlight, pal, cx));
        }
        deferred(
            anchored()
                // Below the button's right edge, snapped inside the window.
                .anchor(Anchor::TopRight)
                .position(position)
                .offset(point(space::XS(), space::XS()))
                .snap_to_window_with_margin(space::SM())
                .child(card),
        )
        .priority(crate::shell::layer::Layer::Menu.priority())
        .into_any_element()
    }
}

/// One menu row, highlighted from the keyboard or the pointer.
fn row(
    index: usize,
    label: &str,
    highlighted: bool,
    pal: Pal,
    cx: &mut Context<'_, FolderMenu>,
) -> AnyElement {
    div()
        .id(("bookmark-folder-row", index))
        .flex()
        .items_center()
        .gap(space::MD())
        .px(space::LG())
        .py(space::SM())
        .cursor_pointer()
        .when(highlighted, |el| el.bg(pal.hover))
        .hover(move |style| style.bg(pal.hover))
        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            if *hovered && this.highlight != Some(index) {
                this.highlight = Some(index);
                cx.notify();
            }
        }))
        .on_click(cx.listener(move |this, _, window, cx| {
            if let Some(action) = action_at(index) {
                this.pick(action, window, cx);
            }
        }))
        .child(icon_el(
            if index == 0 {
                Icon::Pencil
            } else {
                Icon::Trash
            },
            pal.fg,
            icon::SM(),
        ))
        .child(
            div()
                .with_text(type_scale::BODY())
                .font_weight(weight::BOLD)
                .child(label.to_owned()),
        )
        .into_any_element()
}

actions!(bookmark_folder_menu, [StayInMenu]);

/// Keeps Tab in the menu while it owns focus.
pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys(
        ["tab", "shift-tab"]
            .map(|key| KeyBinding::new(key, StayInMenu, Some("bookmark-folder-menu"))),
    );
}

#[cfg(test)]
mod tests {
    use super::{FolderAction, ROWS, action_at};

    #[test]
    fn the_menu_lists_edit_then_delete() {
        // x-web hangs these two rows off a folder chip, in this order.
        assert_eq!(ROWS, ["Edit Folder", "Delete Folder"]);
        assert_eq!(action_at(0), Some(FolderAction::Edit));
        assert_eq!(action_at(1), Some(FolderAction::Delete));
        assert_eq!(action_at(2), None);
    }
}
