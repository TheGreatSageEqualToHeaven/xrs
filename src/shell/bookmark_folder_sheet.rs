//! The Create Folder / Edit Folder dialog for the saved-posts strip.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable, Global, KeyBinding, Render,
    Subscription, Window, actions, deferred, div, prelude::*,
};

use crate::service::BookmarkFolderChange;
use crate::ui::components::button::{ButtonSize, ButtonVariant, button};
use crate::ui::components::{ClickHandler, activates, track_focus_ring};
use crate::ui::input::{InputEvent, TextInput};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle, radius, size, space, type_scale, weight};

const MAX_NAME: usize = 25;
const EMPTY_ERROR: &str = "Name field cannot be empty";
const LONG_ERROR: &str = "Bookmark folder names cannot exceed 25 characters";
const DUPLICATE_ERROR: &str = "Bookmark Folder with that name already exists";
const KEY_CONTEXT: &str = "bookmark-folder-sheet";

actions!(bookmark_folder_sheet, [NextField, PrevField]);

type Done = Rc<dyn Fn(&mut App, BookmarkFolderChange)>;

fn validate(raw: &str, existing: &[String]) -> Result<String, &'static str> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(EMPTY_ERROR);
    }
    if name.encode_utf16().count() > MAX_NAME {
        return Err(LONG_ERROR);
    }
    if existing
        .iter()
        .any(|folder| folder.eq_ignore_ascii_case(name))
    {
        return Err(DUPLICATE_ERROR);
    }
    Ok(name.to_owned())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Field,
    Accept,
    Cancel,
}

fn next_stop(from: Stop, forward: bool) -> Stop {
    match (from, forward) {
        (Stop::Field, true) | (Stop::Cancel, false) => Stop::Accept,
        (Stop::Accept, true) | (Stop::Field, false) => Stop::Cancel,
        (Stop::Accept, false) | (Stop::Cancel, true) => Stop::Field,
    }
}

struct Open {
    folder_id: Option<String>,
    existing: Vec<String>,
    return_focus: FocusHandle,
    done: Done,
    error: Option<&'static str>,
}

/// The shell's one name dialog.
pub(crate) struct FolderSheet {
    open: Option<Open>,
    input: Entity<TextInput>,
    accept_focus: FocusHandle,
    cancel_focus: FocusHandle,
    wants_focus: bool,
    _subscription: Subscription,
}

impl FolderSheet {
    /// Starts with a closed dialog.
    pub(crate) fn new(cx: &mut Context<'_, Self>) -> Self {
        let input = cx.new(|cx| TextInput::new(cx, "").padding(space::SM()));
        let subscription = cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Submit(_) => with_sheet_window(cx, Self::submit),
            InputEvent::Escape => with_sheet_window(cx, Self::close),
            InputEvent::Changed(_) => {
                if let Some(open) = this.open.as_mut() {
                    open.error = None;
                    cx.notify();
                }
            }
            _ => {}
        });
        Self {
            open: None,
            input,
            accept_focus: cx.focus_handle(),
            cancel_focus: cx.focus_handle(),
            wants_focus: false,
            _subscription: subscription,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(open) = self.open.as_mut() else {
            return;
        };
        let name = match validate(self.input.read(cx).text(), &open.existing) {
            Ok(name) => name,
            Err(sentence) => {
                open.error = Some(sentence);
                cx.notify();
                return;
            }
        };
        let change = match open.folder_id.clone() {
            Some(id) => BookmarkFolderChange::Rename { id, name },
            None => BookmarkFolderChange::Create(name),
        };
        let done = Rc::clone(&open.done);
        self.close(window, cx);
        done(cx, change);
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(open) = self.open.take() {
            window.focus(&open.return_focus, cx);
            cx.notify();
        }
    }

    fn step(&self, forward: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        let current = if self.accept_focus.is_focused(window) {
            Stop::Accept
        } else if self.cancel_focus.is_focused(window) {
            Stop::Cancel
        } else {
            Stop::Field
        };
        match next_stop(current, forward) {
            Stop::Accept => window.focus(&self.accept_focus, cx),
            Stop::Cancel => window.focus(&self.cancel_focus, cx),
            Stop::Field => window.focus(&self.input.read(cx).focus_handle(cx), cx),
        }
        cx.stop_propagation();
    }

    fn field(&self, pal: Pal) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(space::XS())
            .child(
                div()
                    .with_text(type_scale::CAPTION())
                    .text_color(pal.fg_secondary)
                    .child("Folder Name"),
            )
            .child(
                div()
                    .min_h(size::BUTTON())
                    .px(space::SM())
                    .flex()
                    .items_center()
                    .rounded(radius::SM())
                    .border_1()
                    .border_color(pal.border)
                    .child(self.input.clone()),
            )
            .into_any_element()
    }

    fn buttons(
        &self,
        confirm: &'static str,
        pal: Pal,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let cancel = button_stop(
            "folder-cancel",
            "Cancel",
            ButtonVariant::Outline,
            &self.cancel_focus,
            Self::close,
            pal,
            window,
            cx,
        );
        let accept = button_stop(
            "folder-accept",
            confirm,
            ButtonVariant::Primary,
            &self.accept_focus,
            Self::submit,
            pal,
            window,
            cx,
        );
        div()
            .flex()
            .justify_end()
            .gap(space::SM())
            .child(cancel)
            .child(accept)
            .into_any_element()
    }
}

type SheetAction = fn(&mut FolderSheet, &mut Window, &mut Context<'_, FolderSheet>);

fn with_sheet_window(cx: &mut Context<'_, FolderSheet>, run: SheetAction) {
    let weak = cx.weak_entity();
    // The input event is delivered after its key dispatch; re-enter the window
    // after GPUI has put it back in the app map.
    super::with_compose_window(cx, move |window, cx| {
        if let Some(sheet) = weak.upgrade() {
            sheet.update(cx, |sheet, cx| run(sheet, window, cx));
        }
    });
}

#[expect(
    clippy::too_many_arguments,
    reason = "a button owns its label, focus, action and presentation"
)]
fn button_stop(
    id: &'static str,
    label: &'static str,
    variant: ButtonVariant,
    focus: &FocusHandle,
    run: SheetAction,
    pal: Pal,
    window: &Window,
    cx: &Context<'_, FolderSheet>,
) -> AnyElement {
    let weak = cx.weak_entity();
    let press: ClickHandler = Rc::new(move |window, cx| {
        if let Some(sheet) = weak.upgrade() {
            sheet.update(cx, |sheet, cx| run(sheet, window, cx));
        }
    });
    let element = div().rounded(radius::PILL()).child(button(
        id,
        label,
        variant,
        ButtonSize::Sm,
        pal,
        Some(Rc::clone(&press)),
    ));
    track_focus_ring(element, Some(focus), window, pal)
        .on_key_down(move |event, window, cx| {
            if activates(&event.keystroke.key) {
                press(window, cx);
                cx.stop_propagation();
            }
        })
        .into_any_element()
}

impl Render for FolderSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(open) = self.open.as_ref() else {
            return div().into_any_element();
        };
        if self.wants_focus {
            self.wants_focus = false;
            window.focus(&self.input.read(cx).focus_handle(cx), cx);
        }
        let (title, confirm) = if open.folder_id.is_some() {
            ("Edit Folder", "Save")
        } else {
            ("Create a new Bookmark Folder", "Create")
        };
        let pal = theme::pal(cx);
        let card = div()
            .id("bookmark-folder-sheet")
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(|this, _: &NextField, window, cx| this.step(true, window, cx)))
            .on_action(cx.listener(|this, _: &PrevField, window, cx| this.step(false, window, cx)))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close(window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_click(|_, _, cx| cx.stop_propagation())
            .w_full()
            .max_w(size::MODAL_SMALL())
            .flex()
            .flex_col()
            .gap(space::MD())
            .p(space::XL())
            .rounded(radius::MODAL())
            .bg(pal.bg)
            .text_color(pal.fg)
            .child(
                div()
                    .with_text(type_scale::TITLE())
                    .font_weight(weight::BOLD)
                    .child(title),
            )
            .child(self.field(pal))
            .when_some(open.error, |el, error| {
                el.child(
                    div()
                        .with_text(type_scale::CAPTION())
                        .text_color(pal.destructive)
                        .child(error),
                )
            })
            .child(self.buttons(confirm, pal, window, cx));
        deferred(
            div()
                .id("bookmark-folder-sheet-scrim")
                .absolute()
                .inset_0()
                .px(space::LG())
                .flex()
                .items_center()
                .justify_center()
                .bg(tokens::color::SCRIM)
                .occlude()
                .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
                .child(card),
        )
        .priority(crate::shell::layer::Layer::Sheet.priority())
        .into_any_element()
    }
}

/// The shell's handle to the name dialog.
pub(crate) struct FolderSheetHandle(pub(crate) Entity<FolderSheet>);

impl Global for FolderSheetHandle {}

/// Keeps Tab in the sheet while it owns focus.
pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", NextField, Some(KEY_CONTEXT)),
        KeyBinding::new("shift-tab", PrevField, Some(KEY_CONTEXT)),
    ]);
}

/// Closes the dialog if it is open; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(sheet) = cx
        .try_global::<FolderSheetHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if sheet.read(cx).open.is_none() {
        return false;
    }
    super::with_compose_window(cx, move |window, cx| {
        sheet.update(cx, |sheet, cx| sheet.close(window, cx));
    });
    true
}

/// Opens the dialog, pre-filling the existing folder name when editing.
pub(crate) fn open(
    editing: Option<&crate::data::BookmarkFolder>,
    existing: Vec<String>,
    return_focus: FocusHandle,
    done: Done,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(sheet) = cx
        .try_global::<FolderSheetHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    sheet.update(cx, |sheet, cx| {
        let name = editing.map_or_else(String::new, |folder| folder.name.clone());
        sheet
            .input
            .update(cx, |input, cx| input.set_text(name, window, cx));
        sheet.open = Some(Open {
            folder_id: editing.map(|folder| folder.id.clone()),
            existing,
            return_focus,
            done,
            error: None,
        });
        sheet.wants_focus = true;
        cx.notify();
    });
}

#[cfg(test)]
mod tests {
    use super::{DUPLICATE_ERROR, EMPTY_ERROR, LONG_ERROR, MAX_NAME, Stop, next_stop, validate};

    #[test]
    fn folder_names_are_trimmed_and_checked_like_x_web() {
        assert_eq!(validate("  Design  ", &[]), Ok(String::from("Design")));
        assert_eq!(validate("   ", &[]), Err(EMPTY_ERROR));
        assert_eq!(validate("", &[]), Err(EMPTY_ERROR));
        let long = "a".repeat(MAX_NAME + 1);
        assert_eq!(validate(&long, &[]), Err(LONG_ERROR));
        let longest = "a".repeat(MAX_NAME);
        assert_eq!(validate(&longest, &[]), Ok(longest.clone()));
        // The duplicate check folds case, so "design" cannot join "Design".
        assert_eq!(
            validate("design", &[String::from("Design")]),
            Err(DUPLICATE_ERROR)
        );
    }

    #[test]
    fn tab_walks_the_field_and_the_two_pills() {
        // Field -> Create -> Cancel -> field, and backwards the other way.
        assert_eq!(next_stop(Stop::Field, true), Stop::Accept);
        assert_eq!(next_stop(Stop::Accept, true), Stop::Cancel);
        assert_eq!(next_stop(Stop::Cancel, true), Stop::Field);
        assert_eq!(next_stop(Stop::Field, false), Stop::Cancel);
        assert_eq!(next_stop(Stop::Cancel, false), Stop::Accept);
        assert_eq!(next_stop(Stop::Accept, false), Stop::Field);
    }
}
