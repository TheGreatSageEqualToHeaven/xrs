//! Undo and redo history for the text input.
//!
//! The history stores whole snapshots of the text and the selection, which is
//! cheap because the text is a `SharedString`. Consecutive edits of the same
//! kind coalesce into one step, so undo removes a typed word instead of a
//! single character.

use std::ops::Range;

use gpui::SharedString;

/// The most undo steps kept before the oldest one is dropped.
const MAX_ENTRIES: usize = 200;

/// A point in time of the input that undo can return to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub(crate) text: SharedString,
    pub(crate) selection: Range<usize>,
    pub(crate) reversed: bool,
}

impl Snapshot {
    /// Captures the text and selection an edit is about to change.
    pub(crate) fn new(text: SharedString, selection: Range<usize>, reversed: bool) -> Self {
        Self {
            text,
            selection,
            reversed,
        }
    }
}

/// How an edit changes the text, which decides whether it coalesces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditKind {
    /// Inserted characters; a run of inserts is one undo step.
    Insert,
    /// Deleted characters; a run of deletes is one undo step.
    Delete,
    /// A paste, cut, newline or programmatic change; never coalesces.
    Other,
}

/// The undo and redo stacks plus the edit kind coalescing is open for.
#[derive(Debug, Default)]
pub(crate) struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    open_group: Option<EditKind>,
}

impl History {
    /// Records the state before an edit of `kind`, coalescing it with the
    /// previous edit while the group stays open.
    pub(crate) fn record(&mut self, before: Snapshot, kind: EditKind) {
        self.redo.clear();
        let coalesces = kind != EditKind::Other && self.open_group == Some(kind);
        self.open_group = match kind {
            EditKind::Other => None,
            kind => Some(kind),
        };
        if coalesces {
            return;
        }
        self.undo.push(before);
        if self.undo.len() > MAX_ENTRIES {
            self.undo.remove(0);
        }
    }

    /// Ends the current group so the next edit starts a new undo step.
    pub(crate) fn break_group(&mut self) {
        self.open_group = None;
    }

    /// Replaces the top of the undo stack with `current` and returns the state
    /// to restore, if there is anything to undo.
    pub(crate) fn undo(&mut self, current: Snapshot) -> Option<Snapshot> {
        let previous = self.undo.pop()?;
        self.push_redo(current);
        self.open_group = None;
        Some(previous)
    }

    /// Replaces the top of the redo stack with `current` and returns the state
    /// to restore, if there is anything to redo.
    pub(crate) fn redo(&mut self, current: Snapshot) -> Option<Snapshot> {
        let next = self.redo.pop()?;
        self.undo.push(current);
        if self.undo.len() > MAX_ENTRIES {
            self.undo.remove(0);
        }
        self.open_group = None;
        Some(next)
    }

    /// Forgets every step, for example when the input is reset programmatically.
    #[expect(
        dead_code,
        reason = "history reset is retained for input lifecycle consumers"
    )]
    pub(crate) fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.open_group = None;
    }

    /// The number of undo steps available.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "used by history tests and retained for input diagnostics"
        )
    )]
    pub(crate) fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    fn push_redo(&mut self, snapshot: Snapshot) {
        self.redo.push(snapshot);
        if self.redo.len() > MAX_ENTRIES {
            self.redo.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(text: &str) -> Snapshot {
        Snapshot::new(text.to_owned().into(), 0..0, false)
    }

    #[test]
    fn consecutive_inserts_are_one_undo_step() {
        let mut history = History::default();
        for text in ["", "a", "ab", "abc"] {
            history.record(snapshot(text), EditKind::Insert);
        }
        assert_eq!(history.undo_depth(), 1);

        let restored = history.undo(snapshot("abc"));
        assert_eq!(
            restored.map(|entry| entry.text.to_string()),
            Some(String::new())
        );
    }

    #[test]
    fn consecutive_deletes_are_one_undo_step() {
        let mut history = History::default();
        for text in ["abcd", "abc", "ab"] {
            history.record(snapshot(text), EditKind::Delete);
        }
        assert_eq!(history.undo_depth(), 1);
    }

    #[test]
    fn switching_from_inserting_to_deleting_starts_a_new_step() {
        let mut history = History::default();
        history.record(snapshot(""), EditKind::Insert);
        history.record(snapshot("a"), EditKind::Insert);
        history.record(snapshot("ab"), EditKind::Delete);
        assert_eq!(history.undo_depth(), 2);
    }

    #[test]
    fn breaking_the_group_starts_a_new_step() {
        let mut history = History::default();
        history.record(snapshot(""), EditKind::Insert);
        history.record(snapshot("a"), EditKind::Insert);
        history.break_group();
        history.record(snapshot("ab"), EditKind::Insert);
        assert_eq!(history.undo_depth(), 2);

        // Undo once restores the state before the second group.
        let restored = history.undo(snapshot("abc"));
        assert_eq!(
            restored.map(|entry| entry.text.to_string()),
            Some("ab".to_owned())
        );
    }

    #[test]
    fn other_edits_never_coalesce() {
        let mut history = History::default();
        history.record(snapshot(""), EditKind::Other);
        history.record(snapshot("paste"), EditKind::Other);
        assert_eq!(history.undo_depth(), 2);
    }

    #[test]
    fn undo_and_redo_round_trip() {
        let mut history = History::default();
        history.record(snapshot(""), EditKind::Other);
        history.record(snapshot("hello"), EditKind::Insert);

        assert_eq!(
            history
                .undo(snapshot("hello world"))
                .map(|entry| entry.text.to_string()),
            Some("hello".to_owned())
        );
        assert_eq!(
            history
                .undo(snapshot("hello"))
                .map(|entry| entry.text.to_string()),
            Some(String::new())
        );
        assert!(history.undo(snapshot("")).is_none());

        assert_eq!(
            history
                .redo(snapshot(""))
                .map(|entry| entry.text.to_string()),
            Some("hello".to_owned())
        );
        assert_eq!(
            history
                .redo(snapshot("hello"))
                .map(|entry| entry.text.to_string()),
            Some("hello world".to_owned())
        );
        assert!(history.redo(snapshot("hello world")).is_none());
    }

    #[test]
    fn a_new_edit_clears_the_redo_stack() {
        let mut history = History::default();
        history.record(snapshot("one"), EditKind::Other);
        let undone = history.undo(snapshot("one two")).is_some();
        assert!(undone);

        history.record(snapshot("one two three"), EditKind::Insert);
        assert!(history.redo(snapshot("")).is_none());
    }

    #[test]
    fn history_drops_the_oldest_steps_beyond_the_limit() {
        let mut history = History::default();
        for index in 0..=MAX_ENTRIES {
            history.record(snapshot(&format!("step {index}")), EditKind::Other);
        }
        assert_eq!(history.undo_depth(), MAX_ENTRIES);
    }
}
