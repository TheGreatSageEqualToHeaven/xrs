//! The stop a floating surface was opened from.
//!
//! Every sheet, dialog and viewer takes the keyboard when it opens, so its own
//! Tab walk, arrows and Escape work. When it closes, the keyboard has to go
//! back to the control that opened it: otherwise nothing is focused and the
//! page's Tab run starts again from the rail, which x-web never does.
//!
//! One slot is enough because an overlay's opener is always outside it; the
//! compose sheet, the list sheet and anything else that follows this rule share
//! the same slot rather than each keeping its own copy.

use gpui::{App, FocusHandle, Global};

/// The handle remembered when an overlay opened, if any.
#[derive(Default)]
struct ReturnFocus(Option<FocusHandle>);

impl Global for ReturnFocus {}

/// Remembers what has the keyboard right now, before an overlay takes it.
///
/// Called from the overlay's open path (which runs while the opener still has
/// focus); a launch with no window yet simply remembers nothing.
pub fn remember(cx: &mut App) {
    let focused = cx
        .active_window()
        .and_then(|window| window.update(cx, |_, window, cx| window.focused(cx)).ok())
        .flatten();
    remember_handle(focused, cx);
}

/// Remembers a known opener, even when a layered menu currently holds focus.
pub fn remember_handle(focus: Option<FocusHandle>, cx: &mut App) {
    let Some(focus) = focus else {
        return;
    };
    if !cx.has_global::<ReturnFocus>() {
        cx.set_global(ReturnFocus::default());
    }
    cx.global_mut::<ReturnFocus>().0 = Some(focus);
}

/// Takes the remembered handle, so a second close cannot reuse it.
fn take(cx: &mut App) -> Option<FocusHandle> {
    if !cx.has_global::<ReturnFocus>() {
        return None;
    }
    cx.global_mut::<ReturnFocus>().0.take()
}

/// Hands the keyboard back to the remembered opener, if the window is still
/// there. Called from the overlay's close path.
pub fn restore(cx: &mut App) {
    let Some(focus) = take(cx) else {
        return;
    };
    if let Some(window) = cx.active_window() {
        window
            .update(cx, |_, window, cx| window.focus(&focus, cx))
            .ok();
    }
}
