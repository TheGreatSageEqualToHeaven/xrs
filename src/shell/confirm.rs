//! X-style confirmation dialog, used before an action X always confirms.
//!
//! Lives in the shell next to the toast and the post menu: an action calls
//! `ask` with its question, the dialog draws a scrim over the page with the
//! question and two pills, and the confirm callback runs only when the user
//! confirms. Escape, Cancel and a click on the scrim dismiss it without running
//! anything.

use std::rc::Rc;

use crate::ui::components::ClickHandler;
use crate::ui::components::button::{ButtonSize, ButtonVariant, button};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle};
use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Global, IntoElement, KeyBinding, Render, Window,
    actions, deferred, div, prelude::*,
};

actions!(
    confirm,
    [
        /// Tab and Shift-Tab move between the dialog's two pills.
        ConfirmNext,
        ConfirmPrev
    ]
);

/// The dialog's two stops, in x-web's order: the confirming pill first, then
/// Cancel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pill {
    Accept,
    Cancel,
}

/// The pill Tab moves to. The dialog has only the two pills, so either
/// direction lands on the other one and the page behind never takes the key.
fn next_pill(from: Pill) -> Pill {
    match from {
        Pill::Accept => Pill::Cancel,
        Pill::Cancel => Pill::Accept,
    }
}

/// The stops the dialog owns; they sit above the edit sheet's band (600..608).
pub(crate) const STOP_ACCEPT: isize = 700;
pub(crate) const STOP_CANCEL: isize = 701;

/// The key context the dialog owns while a pill holds focus.
const KEY_CONTEXT: &str = "confirm";

type DialogAction = Rc<dyn Fn(&mut App)>;

/// What a confirmable action asks.
#[derive(Clone)]
struct Ask {
    /// The question, e.g. "Unfollow @ada?".
    title: String,
    /// The sentence under the question, when the action needs one.
    body: Option<String>,
    /// The label of the pill that cancels (x-web says "Keep" on some dialogs).
    cancel_label: String,
    /// The label of the pill that confirms.
    confirm_label: String,
    /// Whether the confirming pill is destructive (red).
    destructive: bool,
    /// Runs when the user confirms; never runs twice.
    on_confirm: DialogAction,
    /// A secondary button action, separate from Escape and the scrim.
    on_alternate: Option<DialogAction>,
}

/// The floating dialog; installed once by the shell.
pub struct ConfirmDialog {
    open: Option<Ask>,
    /// The confirming pill, which takes focus when the question opens.
    accept_focus: FocusHandle,
    /// The cancelling pill.
    cancel_focus: FocusHandle,
    /// The stop that had focus when the question opened (the pill or row that
    /// asked); Escape and Cancel hand the keyboard back to it.
    return_focus: Option<FocusHandle>,
    /// Set when a question opens: the next frame captures the opener and
    /// focuses the confirming pill.
    wants_focus: bool,
}

impl ConfirmDialog {
    /// A dialog with nothing to ask.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            open: None,
            accept_focus: crate::ui::focus::handle(cx, "confirm-accept", STOP_ACCEPT),
            cancel_focus: crate::ui::focus::handle(cx, "confirm-cancel", STOP_CANCEL),
            return_focus: None,
            wants_focus: false,
        }
    }

    /// Closes the question and hands the keyboard back to its opener; a
    /// question opened by the pointer has no opener, so focus clears.
    fn close(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.open = None;
        if let Some(focus) = self.return_focus.take() {
            focus.focus(window, cx);
        } else if self.accept_focus.is_focused(window) || self.cancel_focus.is_focused(window) {
            window.blur(cx);
        }
        cx.notify();
    }

    /// Tab and Shift-Tab: to the other pill, wrapping, so the page behind the
    /// scrim never takes the keyboard.
    fn step_pill(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let from = if self.accept_focus.is_focused(window) {
            Pill::Accept
        } else {
            Pill::Cancel
        };
        match next_pill(from) {
            Pill::Accept => self.accept_focus.focus(window, cx),
            Pill::Cancel => self.cancel_focus.focus(window, cx),
        }
    }
}

impl Render for ConfirmDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(ask) = self.open.clone() else {
            return div().into_any_element();
        };
        // The frame after a question opens captures the opener (which still
        // holds the keyboard) and moves to the confirming pill, as x-web's
        // dialog does.
        if self.wants_focus {
            self.wants_focus = false;
            self.return_focus = window
                .focused(cx)
                .filter(|focus| *focus != self.accept_focus && *focus != self.cancel_focus);
            self.accept_focus.focus(window, cx);
        }
        let pal = theme::pal(cx);
        let dismiss = close_handler(cx);
        let cancel = ask.on_alternate.as_ref().map_or_else(
            || Rc::clone(&dismiss),
            |action| action_handler(Rc::clone(action), cx),
        );
        let accept = action_handler(Rc::clone(&ask.on_confirm), cx);
        // A question outranks every floating layer it can be asked from (the
        // menus are deferred at priority 3, the hover card at 2), so its scrim
        // and card paint over them rather than under.
        deferred(
            div()
                .id("confirm-scrim")
                .absolute()
                .inset_0()
                .bg(tokens::color::SCRIM)
                .flex()
                .items_center()
                .justify_center()
                // Clicking outside the card cancels, like x-web's dialog scrim.
                .on_click(move |_, window, cx| dismiss(window, cx))
                .child(dialog_card(
                    &ask,
                    pal,
                    cancel,
                    accept,
                    &self.accept_focus,
                    &self.cancel_focus,
                    window,
                    cx,
                )),
        )
        .priority(crate::shell::layer::Layer::Confirm.priority())
        .into_any_element()
    }
}

/// A handler that closes the dialog without running its action.
fn close_handler(cx: &Context<'_, ConfirmDialog>) -> ClickHandler {
    let weak = cx.entity().downgrade();
    Rc::new(move |window, cx| {
        if let Some(dialog) = weak.upgrade() {
            dialog.update(cx, |dialog, cx| dialog.close(window, cx));
        }
    })
}

/// A handler that closes the dialog and then runs the confirmed action.
fn action_handler(action: DialogAction, cx: &Context<'_, ConfirmDialog>) -> ClickHandler {
    let close = close_handler(cx);
    Rc::new(move |window, cx| {
        close(window, cx);
        action(cx);
    })
}

/// The dialog card: the question, an optional body and the two pills.
///
/// The card owns the dialog's key context, so Tab reaches the pills' own
/// bindings while focus sits on one of them.
#[expect(
    clippy::too_many_arguments,
    reason = "a card is its question, palette, two pill handlers, their stops, the window and context"
)]
fn dialog_card(
    ask: &Ask,
    pal: Pal,
    cancel: ClickHandler,
    accept: ClickHandler,
    accept_focus: &FocusHandle,
    cancel_focus: &FocusHandle,
    window: &Window,
    cx: &Context<'_, ConfirmDialog>,
) -> AnyElement {
    div()
        .id("confirm-card")
        .key_context("confirm")
        .on_action(cx.listener(|dialog, _: &ConfirmNext, window, cx| dialog.step_pill(window, cx)))
        .on_action(cx.listener(|dialog, _: &ConfirmPrev, window, cx| dialog.step_pill(window, cx)))
        .w(tokens::size::MODAL_SMALL())
        .flex()
        .flex_col()
        .gap(tokens::space::MD())
        .rounded(tokens::radius::MODAL())
        .bg(pal.bg)
        .p(tokens::space::XXL())
        // The card swallows clicks so its own text never dismisses a question
        // the user is still reading.
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .with_text(tokens::type_scale::TITLE())
                .font_weight(tokens::weight::HEAVY)
                .child(ask.title.clone()),
        )
        .when_some(ask.body.clone(), |element, body| {
            element.child(
                div()
                    .with_text(tokens::type_scale::BODY())
                    .text_color(pal.fg_secondary)
                    .child(body),
            )
        })
        // x.com's sheet stacks its pills full width with the action first and
        // Cancel under it (its Unfollow question: Unfollow, then Cancel).
        .child(
            div()
                .mt(tokens::space::SM())
                .flex()
                .flex_col()
                .gap(tokens::space::SM())
                .child(div().w_full().child(pill(
                    button(
                        "confirm-accept",
                        &ask.confirm_label,
                        if ask.destructive {
                            ButtonVariant::Destructive
                        } else {
                            ButtonVariant::Primary
                        },
                        ButtonSize::Md,
                        pal,
                        Some(Rc::clone(&accept)),
                    ),
                    accept_focus,
                    accept,
                    pal,
                    window,
                    cx,
                )))
                .child(div().w_full().child(pill(
                    button(
                        "confirm-cancel",
                        &ask.cancel_label,
                        ButtonVariant::Outline,
                        ButtonSize::Md,
                        pal,
                        Some(Rc::clone(&cancel)),
                    ),
                    cancel_focus,
                    cancel,
                    pal,
                    window,
                    cx,
                ))),
        )
        .into_any_element()
}

/// A pill as a keyboard stop: chrome's outside ring, Enter or Space pressing
/// it, and Escape cancelling the question from either pill.
fn pill(
    el: AnyElement,
    focus: &FocusHandle,
    press: ClickHandler,
    pal: Pal,
    window: &Window,
    cx: &Context<'_, ConfirmDialog>,
) -> AnyElement {
    crate::ui::components::track_focus_ring(
        div()
            .w_full()
            .rounded_full()
            .child(el)
            .on_key_down(
                cx.listener(move |dialog, event: &gpui::KeyDownEvent, window, cx| {
                    match event.keystroke.key.as_str() {
                        "enter" | "space" => press(window, cx),
                        "escape" => dialog.close(window, cx),
                        _ => {}
                    }
                }),
            ),
        Some(focus),
        window,
        pal,
    )
    .into_any_element()
}

/// Registers the dialog's keys; they fire while a pill holds focus, because
/// the card carries the `confirm` context above them.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", ConfirmNext, Some(KEY_CONTEXT)),
        KeyBinding::new("shift-tab", ConfirmPrev, Some(KEY_CONTEXT)),
    ]);
}

/// Global handle to the dialog entity, installed by the shell.
pub struct ConfirmHandle(pub Entity<ConfirmDialog>);

impl Global for ConfirmHandle {}

/// Asks for confirmation before running `on_confirm`.
///
/// A no-op (and no action) before the shell installs the dialog: a question
/// nobody can see must not run its action behind the user's back.
pub fn ask(
    title: &str,
    body: Option<&str>,
    confirm_label: &str,
    destructive: bool,
    on_confirm: impl Fn(&mut App) + 'static,
    cx: &mut App,
) {
    ask_custom(
        title,
        body,
        "Cancel",
        confirm_label,
        destructive,
        on_confirm,
        cx,
    );
}

/// Like `ask`, with the cancelling pill's own label ("Keep" next to x-web's
/// "Discard changes?").
#[expect(
    clippy::too_many_arguments,
    reason = "a dialog needs its two labels, its body, its weight and its action"
)]
pub fn ask_custom(
    title: &str,
    body: Option<&str>,
    cancel_label: &str,
    confirm_label: &str,
    destructive: bool,
    on_confirm: impl Fn(&mut App) + 'static,
    cx: &mut App,
) {
    show(
        Ask {
            title: title.to_owned(),
            body: body.map(str::to_owned),
            cancel_label: cancel_label.to_owned(),
            confirm_label: confirm_label.to_owned(),
            destructive,
            on_confirm: Rc::new(on_confirm),
            on_alternate: None,
        },
        cx,
    );
}

/// The composer can save or discard; Escape and the scrim do neither.
pub fn ask_save_post(
    save: impl Fn(&mut App) + 'static,
    discard: impl Fn(&mut App) + 'static,
    cx: &mut App,
) {
    show(
        Ask {
            title: String::from("Save post?"),
            body: Some(String::from(
                "You can save this to send later from your drafts.",
            )),
            cancel_label: String::from("Discard"),
            confirm_label: String::from("Save"),
            destructive: false,
            on_confirm: Rc::new(save),
            on_alternate: Some(Rc::new(discard)),
        },
        cx,
    );
}

fn show(ask: Ask, cx: &mut App) {
    let Some(dialog) = cx
        .try_global::<ConfirmHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    dialog.update(cx, |dialog, cx| {
        dialog.open = Some(ask);
        dialog.wants_focus = true;
        cx.notify();
    });
}

/// Whether a question is on screen; the sheet behind it stands down.
pub fn is_open(cx: &App) -> bool {
    cx.try_global::<ConfirmHandle>()
        .is_some_and(|handle| handle.0.read(cx).open.is_some())
}

/// Closes the dialog if it is open; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(dialog) = cx
        .try_global::<ConfirmHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if dialog.read(cx).open.is_none() {
        return false;
    }
    // Escape is cancel: close without running the action and hand the
    // keyboard back to whatever asked the question.
    if super::compose_window(cx).is_some() {
        super::with_compose_window(cx, move |window, cx| {
            dialog.update(cx, |dialog, cx| dialog.close(window, cx));
        });
    } else {
        dialog.update(cx, |dialog, cx| {
            dialog.open = None;
            cx.notify();
        });
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{Pill, next_pill};

    #[test]
    fn tab_cycles_between_the_two_pills() {
        // The confirming pill, then Cancel, then back; either direction lands
        // on the other pill, so the page behind never sees Tab.
        assert_eq!(next_pill(Pill::Accept), Pill::Cancel);
        assert_eq!(next_pill(Pill::Cancel), Pill::Accept);
        assert_eq!(next_pill(next_pill(Pill::Accept)), Pill::Accept);
        assert_ne!(Pill::Accept, Pill::Cancel);
    }
}
