//! The Add to Folder sheet opened from a post's share menu.
//!
//! It lists All Bookmarks and the viewer's folders, saves the post into the
//! folder that is picked (or removes it from one that already holds it) and
//! creates a folder inline; x-web closes it on either pick.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Global, KeyBinding, ObjectFit, Render, Window,
    actions, div, img, prelude::*,
};

use crate::service::{self, BookmarkFolderChange, FolderChoice};
use crate::ui::components::{ClickHandler, activates, track_focus_ring, track_focus_ring_inset};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle, icon, radius, size, space, type_scale, weight};

const KEY_CONTEXT: &str = "bookmark-folder-picker";

actions!(
    bookmark_folder_picker,
    [NextFolder, PreviousFolder, ClosePicker]
);

struct Open {
    post_id: String,
    choices: Vec<(FolderChoice, FocusHandle)>,
    return_focus: Option<FocusHandle>,
}

/// The shell's one Add to Folder picker.
pub(crate) struct FolderPicker {
    open: Option<Open>,
    close_focus: FocusHandle,
    create_focus: FocusHandle,
    pending_focus: bool,
    scroll: gpui::ScrollHandle,
}

impl FolderPicker {
    /// Starts with the picker closed.
    pub(crate) fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            open: None,
            close_focus: cx.focus_handle(),
            create_focus: cx.focus_handle(),
            pending_focus: false,
            scroll: gpui::ScrollHandle::new(),
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(open) = self.open.take() else {
            return;
        };
        self.pending_focus = false;
        if let Some(focus) = open.return_focus {
            window.focus(&focus, cx);
        } else {
            window.blur(cx);
        }
        cx.notify();
    }

    fn step(&self, next: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(open) = self.open.as_ref() else {
            return;
        };
        let mut stops = vec![&self.close_focus, &self.create_focus];
        stops.extend(open.choices.iter().map(|(_, handle)| handle));
        let current = stops
            .iter()
            .position(|focus| focus.is_focused(window))
            .unwrap_or_default();
        if let Some(handle) = stops.get(next_stop(current, stops.len(), next)) {
            crate::ui::focus_visible::note_keyboard();
            window.focus(handle, cx);
        }
        cx.stop_propagation();
    }

    fn pick(&mut self, choice: &FolderChoice, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(open) = self.open.as_ref() else {
            return;
        };
        save_membership(&open.post_id, &choice.folder.id, !choice.contains_post, cx);
        self.close(window, cx);
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(open) = self.open.as_ref() else {
            return;
        };
        let existing = open
            .choices
            .iter()
            .map(|(choice, _)| choice.folder.name.clone())
            .collect();
        let weak = cx.weak_entity();
        let post_id = open.post_id.clone();
        let done = Rc::new(move |cx: &mut App, change: BookmarkFolderChange| {
            let name = match &change {
                BookmarkFolderChange::Create(name) => name.clone(),
                _ => String::new(),
            };
            let post = post_id.clone();
            let after: service::FoldersDone = Rc::new(move |cx, outcome| match outcome {
                Ok(folders) => {
                    // The folder list is x-web's order, so the new folder is
                    // found by the name that was just typed.
                    let folder = folders
                        .iter()
                        .find(|folder| folder.name.eq_ignore_ascii_case(&name));
                    if let Some(folder) = folder {
                        save_membership(&post, &folder.id, true, cx);
                    }
                }
                Err(reason) => super::toast::show_message(cx, &reason),
            });
            service::change_bookmark_folder(change, after, cx);
            let weak = weak.clone();
            super::with_compose_window(cx, move |window, cx| {
                if let Some(picker) = weak.upgrade() {
                    picker.update(cx, |picker, cx| picker.close(window, cx));
                }
            });
        });
        super::bookmark_folder_sheet::open(
            None,
            existing,
            self.create_focus.clone(),
            done,
            window,
            cx,
        );
    }

    fn header(&self, pal: Pal, window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        let close = div()
            .id("bookmark-picker-close")
            .size(size::BUTTON())
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius::PILL())
            .child(icon_el(Icon::Close, pal.fg, icon::SM()));
        let close = button_stop(
            close,
            &self.close_focus,
            false,
            pal,
            window,
            handler(cx, Self::close),
        );
        div()
            .flex()
            .items_center()
            .gap(space::MD())
            .px(space::LG())
            .min_h(size::HEADER())
            .child(close)
            .child(
                div()
                    .with_text(type_scale::TITLE())
                    .font_weight(weight::BOLD)
                    .child("Add to Folder"),
            )
            .into_any_element()
    }

    fn contents(
        &self,
        open: &Open,
        pal: Pal,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let create = div()
            .id("bookmark-picker-create")
            .w_full()
            .p(space::LG())
            .text_color(pal.accent)
            .font_weight(weight::BOLD)
            .child("Create a new Bookmark Folder");
        if self.create_focus.is_focused(window) {
            self.scroll.scroll_to_item(0);
        }
        let mut list = div()
            .id("bookmark-picker-options")
            .track_scroll(&self.scroll)
            .min_h_0()
            .overflow_y_scroll()
            .child(button_stop(
                create,
                &self.create_focus,
                true,
                pal,
                window,
                handler(cx, Self::create),
            ))
            .child(row("All Bookmarks", None, true, true, pal));
        if open.choices.is_empty() {
            list = list.child(empty_state(pal));
        }
        for (index, (choice, focus)) in open.choices.iter().enumerate() {
            let weak = cx.weak_entity();
            let click: ClickHandler = Rc::new(move |window, cx| {
                if let Some(picker) = weak.upgrade() {
                    picker.update(cx, |picker, cx| picker.choose(index, window, cx));
                }
            });
            let item = row(
                &choice.folder.name,
                choice.thumbnail.clone(),
                choice.contains_post,
                false,
                pal,
            )
            .id(("bookmark-picker-option", index));
            if focus.is_focused(window) {
                self.scroll.scroll_to_item(index + 2);
            }
            list = list.child(button_stop(item, focus, true, pal, window, click));
        }
        list.into_any_element()
    }

    fn choose(&mut self, index: usize, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some((choice, _)) = self.open.as_ref().and_then(|open| open.choices.get(index)) {
            let choice = choice.clone();
            self.pick(&choice, window, cx);
        }
    }
}

impl Render for FolderPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(open) = self.open.as_ref() else {
            return div().into_any_element();
        };
        if self.pending_focus {
            self.pending_focus = false;
            window.focus(&self.close_focus, cx);
        }
        let pal = theme::pal(cx);
        div()
            .id("bookmark-picker-scrim")
            .absolute()
            .inset_0()
            .p(space::MD())
            .flex()
            .items_center()
            .justify_center()
            .bg(tokens::color::SCRIM)
            .occlude()
            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
            .child(
                div()
                    .id("bookmark-picker")
                    .key_context(KEY_CONTEXT)
                    .on_action(
                        cx.listener(|this, _: &NextFolder, window, cx| this.step(true, window, cx)),
                    )
                    .on_action(cx.listener(|this, _: &PreviousFolder, window, cx| {
                        this.step(false, window, cx);
                    }))
                    .on_action(
                        cx.listener(|this, _: &ClosePicker, window, cx| this.close(window, cx)),
                    )
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .w_full()
                    .max_w(size::MODAL())
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .rounded(radius::CARD())
                    .overflow_hidden()
                    .bg(pal.bg)
                    .text_color(pal.fg)
                    .with_text(type_scale::BODY())
                    .child(self.header(pal, window, cx))
                    .child(self.contents(open, pal, window, cx)),
            )
            .into_any_element()
    }
}

fn next_stop(current: usize, count: usize, forward: bool) -> usize {
    if forward {
        (current + 1) % count
    } else {
        current.checked_sub(1).unwrap_or(count - 1)
    }
}

fn empty_state(pal: Pal) -> AnyElement {
    div()
        .p(space::XL())
        .flex()
        .flex_col()
        .gap(space::SM())
        .child(div().font_weight(weight::BOLD).child("Bookmark posts to save them for later"))
        .child(div().text_color(pal.fg_secondary).child("Need more time to write a clever response or just want to save a post for later? Bookmark it!"))
        .into_any_element()
}

fn row(label: &str, thumbnail: Option<String>, checked: bool, all: bool, pal: Pal) -> gpui::Div {
    // A folder's thumbnail comes from a payload; only an X media host is drawn.
    let thumbnail = thumbnail.filter(|url| crate::data::models::image_url_allowed(url).is_some());
    let thumb = div()
        .size(size::LIST_THUMB())
        .flex_shrink_0()
        .rounded(radius::PILL())
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .bg(if all { pal.accent } else { pal.bg_tertiary });
    let foreground = if all {
        tokens::color::ON_ACCENT
    } else {
        pal.fg
    };
    let thumb = if let Some(url) = thumbnail {
        thumb.child(img(url).size_full().object_fit(ObjectFit::Cover))
    } else {
        thumb.child(icon_el(Icon::Bookmarks, foreground, icon::SM()))
    };
    div()
        .flex()
        .items_center()
        .gap(space::LG())
        .px(space::LG())
        .py(space::MD())
        .border_b_1()
        .border_color(pal.divider)
        .when(all, Styled::border_t_1)
        .child(thumb)
        .child(div().flex_1().min_w_0().child(label.to_owned()))
        .when(checked, |el| {
            el.child(icon_el(Icon::Check, pal.accent, icon::SM()))
        })
}

fn handler(
    cx: &Context<'_, FolderPicker>,
    run: fn(&mut FolderPicker, &mut Window, &mut Context<'_, FolderPicker>),
) -> ClickHandler {
    let weak = cx.weak_entity();
    Rc::new(move |window, cx| {
        if let Some(picker) = weak.upgrade() {
            picker.update(cx, |picker, cx| run(picker, window, cx));
        }
    })
}

fn button_stop(
    button: gpui::Stateful<gpui::Div>,
    focus: &FocusHandle,
    inset: bool,
    pal: Pal,
    window: &Window,
    click: ClickHandler,
) -> AnyElement {
    let activate = Rc::clone(&click);
    let button = if inset {
        track_focus_ring_inset(button, Some(focus), window, pal)
    } else {
        track_focus_ring(button, Some(focus), window, pal)
    };
    button
        .cursor_pointer()
        .hover(move |style| style.bg(pal.hover))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            click(window, cx);
        })
        .on_key_down(move |event, window, cx| {
            if activates(&event.keystroke.key) {
                cx.stop_propagation();
                activate(window, cx);
            }
        })
        .into_any_element()
}

/// Saves the post into the folder, or removes it, and says so in a toast the
/// way x-web does ("Saved to X").
fn save_membership(post: &str, folder: &str, add: bool, cx: &mut App) {
    let name = service::folder_name(folder, cx);
    let done: service::MembershipDone = Rc::new(move |cx, outcome| match outcome {
        Ok(()) => {
            let message = if add {
                format!("Saved to {name}")
            } else {
                format!("Removed from {name}")
            };
            super::toast::show_message(cx, &message);
        }
        Err(reason) => super::toast::show_message(cx, &reason),
    });
    service::set_folder_membership(folder, post, add, done, cx);
}

/// The shell's handle to the picker.
pub(crate) struct FolderPickerHandle(pub(crate) Entity<FolderPicker>);
impl Global for FolderPickerHandle {}

fn picker(cx: &App) -> Option<Entity<FolderPicker>> {
    cx.try_global::<FolderPickerHandle>()
        .map(|handle| handle.0.clone())
}

/// Opens the picker on the folders the last slice read listed. It makes no
/// request itself; a session that never read its folders opens on the empty
/// state with the create row.
pub(crate) fn open(post_id: &str, return_focus: Option<FocusHandle>, cx: &mut App) {
    let Some(picker) = picker(cx) else {
        return;
    };
    let options = service::folder_choices(post_id, cx);
    picker.update(cx, |picker, cx| {
        picker.open = Some(Open {
            post_id: post_id.to_owned(),
            choices: options
                .into_iter()
                .map(|choice| (choice, cx.focus_handle()))
                .collect(),
            return_focus,
        });
        picker.pending_focus = true;
        cx.notify();
    });
}

/// Dismisses the open picker and restores focus to the post that opened it.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(picker) = picker(cx) else {
        return false;
    };
    if picker.read(cx).open.is_none() {
        return false;
    }
    super::with_compose_window(cx, move |window, cx| {
        picker.update(cx, |picker, cx| picker.close(window, cx));
    });
    true
}

/// Keeps the picker's keys local while it holds focus.
pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", NextFolder, Some(KEY_CONTEXT)),
        KeyBinding::new("shift-tab", PreviousFolder, Some(KEY_CONTEXT)),
        KeyBinding::new("down", NextFolder, Some(KEY_CONTEXT)),
        KeyBinding::new("up", PreviousFolder, Some(KEY_CONTEXT)),
        KeyBinding::new("escape", ClosePicker, Some(KEY_CONTEXT)),
    ]);
}

#[cfg(test)]
mod tests {
    use super::next_stop;

    #[test]
    fn picker_wraps_from_close_through_create_and_the_folders() {
        assert_eq!(next_stop(0, 5, true), 1);
        assert_eq!(next_stop(1, 5, true), 2);
        assert_eq!(next_stop(4, 5, true), 0);
        assert_eq!(next_stop(0, 5, false), 4);
        assert_eq!(next_stop(1, 2, true), 0);
    }
}
