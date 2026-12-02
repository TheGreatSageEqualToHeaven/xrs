//! x-web's `:focus-visible` rule, as a pure state machine.
//!
//! The ring belongs to keyboard navigation: a Tab or an arrow key paints it, a
//! mouse press does not, and a press after a keyboard focus clears it again.
//! The shell and the rail's rows report what moved focus through the live flag
//! below, and the ring helper asks `ring_paints()` before drawing.

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the pure state machine is pinned by tests; the live flag and ring query are the wired half"
    )
)]

use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the focus ring paints right now. It starts set, so a focus the app
/// hands out on startup paints the ring until the first pointer press.
static RING: AtomicBool = AtomicBool::new(true);

/// What moved focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusCause {
    /// A mouse or touch press: no ring.
    #[default]
    Pointer,
    /// Tab, Shift-Tab or an arrow key: the ring shows.
    Keyboard,
}

/// The state the ring reads: the cause of the most recent focus change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FocusVisible {
    cause: FocusCause,
}

impl FocusVisible {
    /// A fresh state: nothing focused by the keyboard yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a keyboard focus change.
    pub fn on_keyboard(&mut self) {
        self.cause = FocusCause::Keyboard;
    }

    /// Records a pointer press, which always clears the ring.
    pub fn on_pointer(&mut self) {
        self.cause = FocusCause::Pointer;
    }

    /// Whether the focus ring should paint right now.
    #[must_use]
    pub fn ring(self) -> bool {
        paints_ring(self.cause)
    }
}

/// The rule itself: the keyboard shows the ring, the pointer does not.
#[must_use]
pub fn paints_ring(cause: FocusCause) -> bool {
    matches!(cause, FocusCause::Keyboard)
}

/// Whether the focus ring should paint now, for `components::track_focus_ring`.
#[must_use]
pub fn ring_paints() -> bool {
    RING.load(Ordering::Relaxed)
}

/// Records a keyboard focus change: Tab, Shift-Tab or an arrow key paints the
/// ring again.
pub fn note_keyboard() {
    RING.store(paints_ring(FocusCause::Keyboard), Ordering::Relaxed);
}

/// Records a pointer press, which clears the ring until the keyboard returns.
pub fn note_pointer() {
    RING.store(paints_ring(FocusCause::Pointer), Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::{FocusCause, FocusVisible, note_keyboard, note_pointer, paints_ring, ring_paints};

    #[test]
    fn only_keyboard_focus_paints_the_ring() {
        assert!(!paints_ring(FocusCause::Pointer));
        assert!(paints_ring(FocusCause::Keyboard));
    }

    #[test]
    fn a_pointer_press_clears_a_keyboard_ring() {
        let mut state = FocusVisible::new();
        assert!(!state.ring(), "nothing focused yet");
        state.on_keyboard();
        assert!(state.ring());
        state.on_pointer();
        assert!(!state.ring(), ":focus-visible drops after a click");
        state.on_keyboard();
        assert!(state.ring(), "and comes back with the keyboard");
    }

    #[test]
    fn the_live_flag_follows_the_last_cause() {
        note_keyboard();
        assert!(ring_paints(), "a key paints the ring");
        note_pointer();
        assert!(!ring_paints(), "a press clears it");
        note_keyboard();
        assert!(ring_paints(), "and the next key brings it back");
    }
}
