//! Reusable text input widget for compose boxes and search fields.
//!
//! [`TextInput`] is an entity that owns its text, selection and undo history; the
//! element in [`element`] draws it, and [`actions`] maps keystrokes to its editing
//! commands. Call [`bind_keys`] once at startup, then render the entity and
//! subscribe to its [`InputEvent`]s.

mod actions;
mod element;
mod history;
mod text_input;
mod text_util;

use gpui::{App, Global};

/// How many text inputs hold focus right now.
///
/// The shell's global shortcuts (the slash focus-search key) stand down while
/// this is non-zero, so a typed slash stays a character in the field.
#[derive(Default)]
struct FocusedInputs(usize);

impl Global for FocusedInputs {}

/// Whether any text input has focus in this app.
pub fn any_focused(cx: &App) -> bool {
    cx.try_global::<FocusedInputs>()
        .is_some_and(|focused| focused.0 > 0)
}

/// Tracks a field gaining or losing focus, for [`any_focused`].
pub(crate) fn note_focus(cx: &mut App, gained: bool) {
    let mut focused = cx.try_global::<FocusedInputs>().map_or(0, |f| f.0);
    focused = if gained {
        focused.saturating_add(1)
    } else {
        focused.saturating_sub(1)
    };
    cx.set_global(FocusedInputs(focused));
}

/// The key context that scopes the text input key bindings.
pub const KEY_CONTEXT: &str = "TextInput";

pub use actions::bind_keys;
pub use text_input::InputEvent;
pub use text_input::TextInput;
pub(crate) use text_input::composer_entities::key as composer_suggestion_key;
