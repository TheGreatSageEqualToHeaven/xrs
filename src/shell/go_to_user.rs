//! x-web's "Go to user…" prompt (the `g u` chord).
//!
//! A small sheet with one handle field: Enter opens that profile, Escape or a
//! click on the scrim closes it, and a leading `@` is dropped before the
//! handle is addressed. x-web's own label for the chord is "Go to user…".

use gpui::{
    AnyElement, Context, Entity, FocusHandle, KeyDownEvent, Render, Subscription, Window, div,
    prelude::*,
};

use crate::ui::input::{InputEvent, TextInput};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{WithTextStyle, radius, size, space, type_scale, weight};

/// The handle a prompt entry names.
///
/// The text is trimmed, one leading `@` is dropped, and only the characters X
/// allows in a handle are accepted, so pasting `@ada ` opens `ada`.
pub fn handle_from(raw: &str) -> Option<String> {
    let handle = raw.trim().trim_start_matches('@').trim();
    let valid = !handle.is_empty()
        && handle.len() <= 15
        && handle
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_');
    valid.then(|| handle.to_owned())
}

/// The prompt overlay; installed once by the shell.
pub struct GoToUser {
    open: bool,
    input: Entity<TextInput>,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl GoToUser {
    /// A closed prompt with an empty field.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let input = cx.new(|cx| TextInput::new(cx, "@username").padding(space::SM()));
        let subscription = cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Submit(text) => this.submit(text, cx),
            InputEvent::Escape => this.close(cx),
            _ => cx.notify(),
        });
        Self {
            open: false,
            input,
            focus: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    /// Opens the prompt with a fresh field.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.open = true;
        self.input.update(cx, |input, cx| {
            input.clear(window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// Closes the prompt.
    pub fn close(&mut self, cx: &mut Context<'_, Self>) {
        self.open = false;
        cx.notify();
    }

    /// Opens the profile the field names, when it names one.
    fn submit(&mut self, text: &str, cx: &mut Context<'_, Self>) {
        let Some(handle) = handle_from(text) else {
            return;
        };
        self.open = false;
        crate::ui::nav::navigate(cx, crate::ui::nav::Route::Profile(handle));
        cx.notify();
    }

    /// Escape closes the sheet when the field does not hold focus.
    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<'_, Self>) {
        if event.keystroke.key == "escape" {
            self.close(cx);
        }
    }
}

impl Render for GoToUser {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let pal = theme::pal(cx);
        div()
            .id("go-to-user-scrim")
            .absolute()
            .inset_0()
            .bg(crate::ui::tokens::color::SCRIM)
            .flex()
            .items_start()
            .justify_center()
            .pt(size::HEADER() * 3.0)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this: &mut Self, event: &KeyDownEvent, _, cx| {
                this.key(event, cx);
            }))
            .on_click(cx.listener(|this: &mut Self, _, _, cx| this.close(cx)))
            .child(card(pal, self.input.clone()))
            .into_any_element()
    }
}

/// The prompt card: x-web's title, the handle field and a hint.
fn card(pal: Pal, input: Entity<TextInput>) -> AnyElement {
    div()
        .id("go-to-user-card")
        .w(size::GO_TO_USER())
        .rounded(radius::CARD())
        .border_1()
        .border_color(pal.border)
        .bg(pal.bg)
        .p(space::LG())
        .flex()
        .flex_col()
        .gap(space::MD())
        // The card swallows the scrim's click, so clicking inside keeps it open.
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .with_text(type_scale::TITLE())
                .font_weight(weight::BOLD)
                .child("Go to user…"),
        )
        .child(input)
        .child(
            div()
                .with_text(type_scale::BODY())
                .text_color(pal.fg_secondary)
                .child("Press Enter to open the profile."),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::handle_from;

    #[test]
    fn a_handle_is_trimmed_and_looses_its_at_sign() {
        assert_eq!(handle_from("ada"), Some(String::from("ada")));
        assert_eq!(handle_from("  @ada  "), Some(String::from("ada")));
        assert_eq!(
            handle_from("@ada_lovelace"),
            Some(String::from("ada_lovelace"))
        );
        assert_eq!(
            handle_from("@@ada"),
            Some(String::from("ada")),
            "every leading @ goes"
        );
    }

    #[test]
    fn anything_that_is_not_a_handle_is_rejected() {
        assert_eq!(handle_from(""), None);
        assert_eq!(handle_from("   "), None);
        assert_eq!(handle_from("@"), None);
        assert_eq!(handle_from("ada lovelace"), None);
        assert_eq!(handle_from("https://x.com/ada"), None);
        assert_eq!(
            handle_from("sixteen_chars_ok"),
            None,
            "16 characters is too long"
        );
    }
}
