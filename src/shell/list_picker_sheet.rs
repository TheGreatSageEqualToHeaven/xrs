//! The Add/remove from Lists sheet: the dialog x-web opens from a profile's
//! ⋯ menu.
//!
//! It lists the viewer's Lists with a check circle per row; tapping a row adds
//! or removes the profile through ListAddMember/ListRemoveMember. The row flips
//! at once and flips back if X refuses the change. Escape, the close button and
//! a click on the scrim all close the sheet.

use std::collections::HashSet;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Global, Render, Window, div, prelude::*,
};

use crate::data::{ListChoice, User};
use crate::service;
use crate::shell::toast;
use crate::ui::components::status;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{
    WithTextStyle, color, icon as icon_size, radius, shadow, size, space, type_scale, weight,
};

/// The picker; installed once by the shell.
pub struct ListPickerSheet {
    /// The profile the sheet adds to or removes from Lists while it is open.
    target: Option<User>,
    /// The viewer's Lists once the read lands; None while it is in flight.
    choices: Option<Vec<ListChoice>>,
    /// Why the read failed, when it did.
    error: Option<String>,
    /// Lists whose membership request is in flight, so a second tap waits.
    pending: HashSet<String>,
    /// Guards against a read for an older target landing late.
    generation: u64,
    focus: FocusHandle,
}

impl ListPickerSheet {
    /// A closed sheet with a focus handle to claim when it opens.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            target: None,
            choices: None,
            error: None,
            pending: HashSet::new(),
            generation: 0,
            focus: cx.focus_handle(),
        }
    }

    /// Whether the sheet is up.
    fn is_open(&self) -> bool {
        self.target.is_some()
    }

    /// Opens the sheet for a profile and reads its Lists.
    pub(crate) fn show(&mut self, target: &User, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.target = Some(target.clone());
        self.choices = None;
        self.error = None;
        self.pending.clear();
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let task = service::fetch_list_choices(&target.id, cx);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update(cx, |sheet, cx| {
                if sheet.generation == generation {
                    sheet.apply(result, cx);
                }
            }) {
                log::debug!("list picker closed before its Lists arrived: {err}");
            }
        })
        .detach();
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Applies a finished read.
    fn apply(&mut self, result: Result<Vec<ListChoice>, String>, cx: &mut Context<'_, Self>) {
        match result {
            Ok(choices) => {
                self.choices = Some(choices);
                self.error = None;
            }
            Err(error) => {
                log::debug!("list picker read failed: {error}");
                self.choices = Some(Vec::new());
                self.error = Some(error);
            }
        }
        cx.notify();
    }

    /// Reads the Lists again after a failure.
    fn refetch(&mut self, cx: &mut Context<'_, Self>) {
        let Some(target) = self.target.clone() else {
            return;
        };
        self.choices = None;
        self.error = None;
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let task = service::fetch_list_choices(&target.id, cx);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |sheet, cx| {
                if sheet.generation == generation {
                    sheet.apply(result, cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Closes the sheet.
    fn close(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.target = None;
        self.choices = None;
        self.error = None;
        self.pending.clear();
        if self.focus.is_focused(window) {
            window.blur(cx);
        }
        cx.notify();
    }

    /// Adds or removes the profile from one List, flipping the row first.
    fn toggle(&mut self, index: usize, cx: &mut Context<'_, Self>) {
        let Some(target) = self.target.clone() else {
            return;
        };
        let Some(choice) = self
            .choices
            .as_mut()
            .and_then(|choices| choices.get_mut(index))
        else {
            return;
        };
        let list_id = choice.list.id.clone();
        if list_id.is_empty() || !self.pending.insert(list_id.clone()) {
            return;
        }
        choice.is_member = !choice.is_member;
        let on = choice.is_member;
        let task = service::set_list_member(&list_id, &target.id, on, cx);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |sheet, cx| sheet.settle(&list_id, on, result, cx))
                .ok();
        })
        .detach();
        cx.notify();
    }

    /// Applies a finished membership change; a failure flips the row back.
    fn settle(
        &mut self,
        list_id: &str,
        on: bool,
        result: Result<(), String>,
        cx: &mut Context<'_, Self>,
    ) {
        self.pending.remove(list_id);
        if let Err(error) = result {
            log::warn!("list membership {on} failed: {error}");
            if let Some(choice) = self
                .choices
                .as_mut()
                .and_then(|choices| choices.iter_mut().find(|c| c.list.id == list_id))
            {
                choice.is_member = !on;
            }
            toast::show_message(cx, "Something went wrong. Try reloading.");
        }
        cx.notify();
    }
}

impl Render for ListPickerSheet {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !self.is_open() {
            return div().into_any_element();
        }
        let pal = theme::pal(cx);
        let body = self.body(pal, cx);
        let scrim = if crate::ui::components::is_dark(pal) {
            color::SCRIM_DARK
        } else {
            color::SCRIM
        };
        div()
            .id("list-picker-sheet")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(scrim)
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close(window, cx)),
            )
            .child(
                div()
                    .w_full()
                    .px(space::SM())
                    .flex()
                    .justify_center()
                    .child(card(pal, &self.focus, body, cx)),
            )
            .into_any_element()
    }
}

impl ListPickerSheet {
    /// The rows, the loading ring, the empty copy or the failure state.
    fn body(&self, pal: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        if let Some(error) = self.error.as_ref() {
            let weak = cx.entity().downgrade();
            let retry: crate::ui::components::ClickHandler = Rc::new(move |_, cx| {
                if let Some(sheet) = weak.upgrade() {
                    sheet.update(cx, ListPickerSheet::refetch);
                }
            });
            return status::failed_state(error, retry, pal);
        }
        let Some(choices) = self.choices.as_ref() else {
            return status::loading_state(pal);
        };
        if choices.is_empty() {
            return div()
                .w_full()
                .px(space::XXXL())
                .py(space::XXXL())
                .with_text(type_scale::BODY())
                .text_color(pal.fg_secondary)
                .text_center()
                .child("You haven’t created any Lists yet")
                .into_any_element();
        }
        let mut rows = div()
            .id("list-picker-rows")
            .flex()
            .flex_col()
            .overflow_y_scroll();
        for (index, choice) in choices.iter().enumerate() {
            rows = rows.child(row(
                index,
                choice,
                self.pending.contains(&choice.list.id),
                pal,
                cx,
            ));
        }
        rows.into_any_element()
    }
}

/// One List: its name and member tally, with the check circle on the right.
fn row(
    index: usize,
    choice: &ListChoice,
    pending: bool,
    pal: Pal,
    cx: &mut Context<'_, ListPickerSheet>,
) -> AnyElement {
    let member_count = crate::ui::components::format::compact_count(choice.list.member_count);
    div()
        .id(("list-picker-row", index))
        .h(size::MENU_ITEM() + space::LG())
        .w_full()
        .flex()
        .items_center()
        .gap(space::MD())
        .px(space::LG())
        .cursor_pointer()
        .when(!pending, |el| {
            el.hover(move |style| style.bg(pal.hover))
                .on_click(cx.listener(move |sheet, _, _, cx| sheet.toggle(index, cx)))
        })
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .with_text(type_scale::BODY())
                        .font_weight(weight::BOLD)
                        .child(crate::ui::text::display(&choice.list.name)),
                )
                .child(
                    div()
                        .with_text(type_scale::SMALL())
                        .text_color(pal.fg_secondary)
                        .child(format!("{member_count} members")),
                ),
        )
        .child(check_circle(choice.is_member, pending, pal))
        .into_any_element()
}

/// The row's check: an accent disc with a white tick when the profile is on the
/// List, an empty hairline circle when it is not.
fn check_circle(on: bool, pending: bool, pal: Pal) -> AnyElement {
    let mut circle = div()
        .size(space::XXL())
        .flex_shrink_0()
        .rounded(radius::PILL())
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .border_color(if on { pal.accent } else { pal.border })
        .when(on, |el| el.bg(pal.accent));
    if on {
        circle = circle.child(icon_el(Icon::Check, color::ON_ACCENT, icon_size::SM()));
    }
    circle
        .opacity(if pending { 0.5 } else { 1.0 })
        .into_any_element()
}

/// The dialog card: the title row, then the rows.
fn card(
    pal: Pal,
    focus: &FocusHandle,
    body: AnyElement,
    cx: &mut Context<'_, ListPickerSheet>,
) -> AnyElement {
    div()
        .id("list-picker-card")
        .track_focus(focus)
        .w_full()
        .max_w(size::LIST_MEMBERS())
        .max_h(size::LIST_MEMBERS_HEIGHT())
        .flex()
        .flex_col()
        .rounded(radius::CARD())
        .bg(pal.bg)
        .border_1()
        .border_color(pal.border)
        .shadow(shadow::menu())
        .overflow_hidden()
        .text_color(pal.fg)
        .occlude()
        .child(
            div()
                .h(size::HEADER())
                .w_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(space::MD())
                .px(space::LG())
                .border_b_1()
                .border_color(pal.divider)
                .child(
                    div()
                        .id("list-picker-close")
                        .w(size::BUTTON_SMALL())
                        .h(size::BUTTON_SMALL())
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(radius::PILL())
                        .cursor_pointer()
                        .hover(move |style| style.bg(pal.hover))
                        .child(icon_el(Icon::Close, pal.fg, icon_size::SM()))
                        .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                )
                .child(
                    div()
                        .with_text(type_scale::TITLE())
                        .font_weight(weight::BOLD)
                        .child("Add/remove from Lists"),
                ),
        )
        .child(div().flex_1().min_h_0().overflow_hidden().child(body))
        .into_any_element()
}

/// Global handle to the sheet, installed by the shell.
pub struct ListPickerHandle(pub Entity<ListPickerSheet>);

impl Global for ListPickerHandle {}

/// Opens the picker for a profile; a no-op before the shell installs it.
pub fn open(target: &User, cx: &mut App) {
    let Some(sheet) = cx.try_global::<ListPickerHandle>().map(|h| h.0.clone()) else {
        return;
    };
    if let Some(window) = cx.active_window() {
        drop(window.update(cx, |_, window, cx| {
            sheet.update(cx, |sheet, cx| sheet.show(target, window, cx));
        }));
    }
}

/// Closes the sheet if it is open; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(sheet) = cx.try_global::<ListPickerHandle>().map(|h| h.0.clone()) else {
        return false;
    };
    if !sheet.read(cx).is_open() {
        return false;
    }
    if let Some(window) = cx.active_window() {
        drop(window.update(cx, |_, window, cx| {
            sheet.update(cx, |sheet, cx| sheet.close(window, cx));
        }));
    }
    true
}
