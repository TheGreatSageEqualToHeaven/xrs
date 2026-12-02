//! The `TextInput` entity: text, selection, editing commands and rendering.
//!
//! The entity owns the text as a byte-offset-addressed string and keeps the
//! selection ordered (`start <= end`) so painting and clipboard access never
//! need to sort it. Every offset that comes from the platform, the mouse or the
//! keyboard is clamped to a char boundary before it is used.

use std::{ops::Range, sync::Arc, time::Duration};

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Div, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, Render, SharedString, Subscription, Task, TextRun, TextStyle, UTF16Selection, Window,
    div, point, prelude::*,
};

use crate::ui::a11y::Named;
use crate::ui::{
    input::{
        KEY_CONTEXT,
        actions::{
            Backspace, Copy, Cut, Delete, DeleteWordBackward, DeleteWordForward, Down, End, Enter,
            Escape, Home, Left, Paste, Redo, Right, SelectAll, SelectDown, SelectEnd, SelectHome,
            SelectLeft, SelectRight, SelectUp, SelectWordLeft, SelectWordRight,
            ShowCharacterPalette, Submit, Undo, Up, WordLeft, WordRight,
        },
        element::{InputLayout, TextElement},
        history::{EditKind, History, Snapshot},
        text_util,
    },
    theme::{self, Pal},
    tokens::{self, TextStyle as TypeStyle, type_scale},
};

/// How long the caret stays in each blink state, in milliseconds.
#[path = "composer_entities.rs"]
pub(super) mod composer_entities;

type PasteHook = std::rc::Rc<dyn Fn(&mut ClipboardItem, &mut App) -> bool>;

const BLINK_INTERVAL: Duration = Duration::from_millis(530);

/// Events a `TextInput` emits to its subscribers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputEvent {
    /// The text changed; carries the whole new text.
    Changed(String),
    /// The user asked to submit the text.
    Submit(String),
    /// Up on a single-line field: the dropdown above the text moves its
    /// highlight instead of the caret.
    Previous,
    /// Down on a single-line field.
    Next,
    /// Escape: dismiss a dropdown without touching the text.
    Escape,
    /// The input received focus.
    Focus,
    /// The input lost focus.
    Blur,
}

/// A single-line or multi-line text input.
///
/// Create one with [`TextInput::new`], render it in a view and subscribe to its
/// [`InputEvent`]s. [`crate::ui::input::bind_keys`] must have been called once at
/// startup for the widget to receive keystrokes.
pub struct TextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    /// The selection in byte offsets, always ordered.
    selected_range: Range<usize>,
    /// Whether the caret is at the start of the selection instead of its end.
    selection_reversed: bool,
    /// The range of an in-progress IME composition, underlined while active.
    marked_range: Option<Range<usize>>,
    multiline: bool,
    suggestions: Option<composer_entities::State>,
    paste_hook: Option<PasteHook>,
    max_length: Option<usize>,
    /// Padding between the element bounds and the text.
    padding: Pixels,
    /// Type size and line height, when the input overrides the window's.
    text_style: Option<TypeStyle>,
    /// Minimum height of the text area, for composers that open tall.
    min_height: Option<Pixels>,
    history: History,
    /// Where the current mouse drag began, while the left button is held.
    drag_start: Option<usize>,
    blink_on: bool,
    blink_task: Option<Task<()>>,
    focus_subscriptions: Option<[Subscription; 3]>,
    layout: Option<Arc<InputLayout>>,
}

impl EventEmitter<InputEvent> for TextInput {}

impl TextInput {
    /// Creates an empty input that shows `placeholder` while it has no text.
    pub fn new(cx: &mut Context<'_, Self>, placeholder: impl Into<SharedString>) -> Self {
        Self {
            focus_handle: cx.focus_handle().tab_stop(true),
            content: SharedString::default(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            multiline: false,
            suggestions: None,
            paste_hook: None,
            max_length: None,
            padding: Pixels::ZERO,
            text_style: None,
            min_height: None,
            history: History::default(),
            drag_start: None,
            blink_on: true,
            blink_task: None,
            focus_subscriptions: None,
            layout: None,
        }
    }

    /// Places the input at a tab stop with the given index, so the caller owns
    /// its place in the window's Tab run.
    #[must_use]
    pub fn tab_index(mut self, index: isize) -> Self {
        self.focus_handle = self.focus_handle.tab_index(index);
        self
    }

    /// Seeds the input with `text`, for forms that open on existing values.
    ///
    /// The text goes through the same newline and length rules as typed text,
    /// and the caret lands at the end. Multi-line mode and the character
    /// budget must be set before this call.
    pub fn with_text(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        let sanitized = text_util::sanitize(&text, self.multiline);
        self.content = match self.max_length {
            Some(max_len) => text_util::truncate_to_chars(&sanitized, max_len).to_owned(),
            None => sanitized,
        }
        .into();
        let end = self.content.len();
        self.selected_range = end..end;
        self
    }

    /// Renders the text on soft-wrapped lines, where Enter inserts a newline and
    /// Ctrl+Enter (or Cmd+Enter) submits.
    pub fn multiline(mut self, multiline: bool) -> Self {
        self.multiline = multiline;
        self
    }

    /// Adds inline entity coloring and composer-only mention/tag suggestions.
    pub fn composer_entities(mut self) -> Self {
        self.suggestions = Some(composer_entities::State::default());
        self
    }

    /// Prefer an image to text when pasting into a composer with a media tray.
    pub fn composer_media(self) -> Self {
        self.on_media_paste(crate::shell::compose_media::input::paste_image)
    }

    pub(crate) fn on_media_paste(
        mut self,
        paste: impl Fn(&mut ClipboardItem, &mut App) -> bool + 'static,
    ) -> Self {
        self.paste_hook = Some(std::rc::Rc::new(paste));
        self
    }

    /// Limits the text to this many Unicode scalar values, not bytes.
    pub fn max_len(mut self, max_len: Option<usize>) -> Self {
        self.max_length = max_len;
        self
    }

    /// Sets the padding between the element bounds and the text.
    pub fn padding(mut self, padding: Pixels) -> Self {
        self.padding = padding;
        self
    }

    /// Renders the text at a caller-chosen size instead of the window default.
    ///
    /// Composer sheets use x-web's 20px editor type, which is larger than the
    /// body size the rest of the app renders at.
    pub fn text_style(mut self, style: TypeStyle) -> Self {
        self.text_style = Some(style);
        self
    }

    /// Reserves at least `min_height` for the text area.
    pub fn min_height(mut self, min_height: Pixels) -> Self {
        self.min_height = Some(min_height);
        self
    }

    /// The current text.
    pub fn text(&self) -> &str {
        self.content.as_str()
    }

    /// Whether the input is empty.
    pub fn is_empty(&self) -> bool {
        self.content.is_empty()
    }

    /// The number of characters currently entered.
    pub fn char_count(&self) -> usize {
        text_util::char_count(&self.content)
    }

    /// How many more characters fit before the limit, if there is a limit.
    pub fn remaining_chars(&self) -> Option<usize> {
        self.max_length
            .map(|max_len| max_len.saturating_sub(self.char_count()))
    }

    /// Replaces the whole text and moves the caret to its end.
    ///
    /// Newlines become spaces in single-line mode and the text is truncated to
    /// the character budget.
    pub fn set_text(
        &mut self,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let text = text.into();
        let sanitized = text_util::sanitize(&text, self.multiline);
        let truncated = match self.max_length {
            Some(max_len) => text_util::truncate_to_chars(&sanitized, max_len).to_owned(),
            None => sanitized,
        };
        if self.content.as_str() == truncated {
            return;
        }
        self.history.record(self.snapshot(), EditKind::Other);
        self.content = truncated.into();
        let end = self.content.len();
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
        self.reset_blink();
        self.notify_changed(window, cx);
    }

    /// Replaces the placeholder shown while the input is empty.
    ///
    /// The compose sheet is one input for both modes: a new post says "What's
    /// happening?" and a reply says "Post your reply", as x-web's two sheets do.
    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<'_, Self>,
    ) {
        let placeholder = placeholder.into();
        if self.placeholder == placeholder {
            return;
        }
        self.placeholder = placeholder;
        cx.notify();
    }

    /// Empties the input, which is undoable.
    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.set_text("", window, cx);
    }

    /// Focuses the input so it starts receiving keystrokes.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle, cx);
    }

    /// Whether the input currently has focus in `window`.
    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }

    /// Inserts `text` at the caret (or over the selection): the composer's
    /// emoji picker drops its glyph where the writer is typing.
    pub fn insert_at_cursor(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let range = self.selected_range.clone();
        self.apply_edit(range, text, Some(EditKind::Insert), window, cx);
    }

    /// Selects the whole text.
    pub fn select_all(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        self.history.break_group();
        self.reset_blink();
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    /// The selection in byte offsets, ordered.
    pub(super) fn selected_range(&self) -> Range<usize> {
        self.selected_range.clone()
    }

    /// The type size the text area draws at, when it overrides the default.
    pub(super) fn type_style(&self) -> Option<TypeStyle> {
        self.text_style
    }

    /// Whether the widget is in multi-line mode.
    pub(super) fn is_multiline(&self) -> bool {
        self.multiline
    }

    /// Whether the caret is currently in its visible blink phase.
    pub(super) fn blink_on(&self) -> bool {
        self.blink_on
    }

    /// Remembers the geometry the element computed for hit testing.
    pub(super) fn set_layout(&mut self, layout: Arc<InputLayout>) {
        self.layout = Some(layout);
    }
}

impl TextInput {
    /// The byte offset the caret is drawn at.
    pub(super) fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    /// The last painted caret location, for revealing an editor in a scroll panel.
    pub(crate) fn caret_position(&self) -> Option<Point<Pixels>> {
        self.layout
            .as_ref()
            .map(|layout| layout.point_for_index(self.cursor_offset()))
    }

    /// The text the element shapes: the content, or the placeholder while empty.
    pub(super) fn display_text(&self) -> SharedString {
        if self.content.is_empty() {
            self.placeholder.clone()
        } else {
            self.content.clone()
        }
    }

    /// The style runs for `display`, underlining an active IME composition.
    pub(super) fn display_runs(&self, display: &str, style: &TextStyle, pal: Pal) -> Vec<TextRun> {
        let color = if self.content.is_empty() {
            // x-web paints placeholder glyphs with its own colour, darker than
            // the secondary text gray the surrounding pills use.
            pal.placeholder
        } else {
            pal.fg
        };
        let mut run = style.to_run(display.len());
        run.color = color.into();
        run.background_color = None;
        run.underline = None;
        run.strikethrough = None;

        if self.content.is_empty() {
            return vec![run];
        }
        let accents = if self.suggestions.is_some() {
            composer_entities::accent_ranges(display)
        } else {
            Vec::new()
        };
        let marked = self.marked_range.as_ref().map(|marked| {
            text_util::floor_char_boundary(display, marked.start.min(display.len()))
                ..text_util::ceil_char_boundary(display, marked.end.min(display.len()))
        });
        let mut edges = vec![0, display.len()];
        for range in accents.iter().chain(marked.iter()) {
            edges.extend([range.start, range.end]);
        }
        edges.sort_unstable();
        edges.dedup();
        edges
            .windows(2)
            .map(|edge| {
                let mut part = run.clone();
                part.len = edge[1] - edge[0];
                if accents.iter().any(|range| range.contains(&edge[0])) {
                    part.color = pal.accent.into();
                }
                if marked
                    .as_ref()
                    .is_some_and(|range| range.contains(&edge[0]))
                {
                    part.underline = Some(gpui::UnderlineStyle {
                        color: Some(part.color),
                        thickness: tokens::size::HAIRLINE(),
                        wavy: false,
                    });
                }
                part
            })
            .collect()
    }

    /// The snapshot the undo history stores for the current state.
    fn snapshot(&self) -> Snapshot {
        Snapshot::new(
            self.content.clone(),
            self.selected_range.clone(),
            self.selection_reversed,
        )
    }

    /// `offset` moved back to the closest char boundary at or before it.
    fn clamp_offset(&self, offset: usize) -> usize {
        text_util::floor_char_boundary(&self.content, offset.min(self.content.len()))
    }

    /// `range` widened to char boundaries and clamped to the content.
    fn clamp_range(&self, range: Range<usize>) -> Range<usize> {
        let start =
            text_util::floor_char_boundary(&self.content, range.start.min(self.content.len()));
        let end = text_util::ceil_char_boundary(&self.content, range.end.min(self.content.len()));
        start..end.max(start)
    }

    /// The part of `new_text` that still fits in the character budget.
    fn truncate_to_budget(&self, range: &Range<usize>, new_text: &str) -> String {
        let Some(max_len) = self.max_length else {
            return new_text.to_owned();
        };
        let removed = self
            .content
            .get(range.clone())
            .map_or(0, text_util::char_count);
        let used = text_util::char_count(&self.content).saturating_sub(removed);
        text_util::truncate_to_chars(new_text, max_len.saturating_sub(used)).to_owned()
    }

    /// Applies an edit to the content and selection without notifying anyone.
    ///
    /// Returns the inserted range, or `None` when the edit changed nothing.
    fn splice(
        &mut self,
        range: Range<usize>,
        new_text: &str,
        kind: Option<EditKind>,
        mark: bool,
    ) -> Option<Range<usize>> {
        let range = self.clamp_range(range);
        let sanitized = text_util::sanitize(new_text, self.multiline);
        let new_text = self.truncate_to_budget(&range, &sanitized);
        if new_text.is_empty() && range.is_empty() {
            return None;
        }
        if let Some(kind) = kind {
            self.history.record(self.snapshot(), kind);
        }
        self.content = text_util::replace_range(&self.content, range.clone(), &new_text).into();
        let inserted = range.start..range.start + new_text.len();
        self.selected_range = inserted.end..inserted.end;
        self.selection_reversed = false;
        self.marked_range = (mark && !inserted.is_empty()).then_some(inserted.clone());
        self.reset_blink();
        Some(inserted)
    }

    /// Replaces `range` with `new_text` and notifies the platform.
    fn apply_edit(
        &mut self,
        range: Range<usize>,
        new_text: &str,
        kind: Option<EditKind>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.splice(range, new_text, kind, false).is_some() {
            self.notify_changed(window, cx);
        }
    }

    /// Replaces the selection, if there is one.
    fn delete_selection(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> bool {
        if self.selected_range.is_empty() {
            return false;
        }
        self.apply_edit(
            self.selected_range.clone(),
            "",
            Some(EditKind::Delete),
            window,
            cx,
        );
        true
    }

    /// Tells the platform the content changed and emits [`InputEvent::Changed`].
    fn notify_changed(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(InputEvent::Changed(self.content.to_string()));
        cx.notify();
    }

    /// Restores a history entry and repaints.
    fn restore(&mut self, entry: Snapshot, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.content = entry.text;
        let end = self.clamp_offset(entry.selection.end);
        let start = self.clamp_offset(entry.selection.start).min(end);
        self.selected_range = start..end;
        self.selection_reversed = entry.reversed;
        self.marked_range = None;
        self.reset_blink();
        self.notify_changed(window, cx);
    }

    /// Moves the caret to `offset` and collapses the selection.
    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<'_, Self>) {
        let offset = self.clamp_offset(offset);
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.history.break_group();
        self.reset_blink();
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    /// Extends the selection to `offset`.
    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<'_, Self>) {
        let offset = self.clamp_offset(offset);
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            let (start, end) = (self.selected_range.start, self.selected_range.end);
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = end..start;
        }
        self.history.break_group();
        self.reset_blink();
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    /// Moves one line up or down, or lets the key reach an outer handler.
    fn move_vertical(
        &mut self,
        rows: i8,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.multiline {
            cx.propagate();
            return;
        }
        let Some(layout) = self.layout.clone() else {
            let offset = if rows < 0 { 0 } else { self.content.len() };
            if extend {
                self.select_to(offset, window, cx);
            } else {
                self.move_to(offset, window, cx);
            }
            return;
        };
        let offset = layout.index_moved_by_lines(self.cursor_offset(), rows);
        if extend {
            self.select_to(offset, window, cx);
        } else {
            self.move_to(offset, window, cx);
        }
    }

    /// The byte offset of the mouse position, clamped into the content.
    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        let Some(layout) = self.layout.as_ref() else {
            return 0;
        };
        self.clamp_offset(layout.index_for_point(position))
    }

    /// Puts the caret back in its visible blink phase.
    fn reset_blink(&mut self) {
        self.blink_on = true;
    }

    /// Starts blinking the caret if it is not already blinking.
    fn start_blink(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        if !window.is_window_active() || self.blink_task.is_some() {
            return;
        }
        self.blink_on = true;
        self.blink_task = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(BLINK_INTERVAL).await;
                let alive = this
                    .update(cx, |input, cx| {
                        input.blink_on = !input.blink_on;
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        }));
    }

    /// Stops blinking and leaves the caret visible.
    fn stop_blink(&mut self) {
        self.blink_task = None;
        self.blink_on = true;
    }

    /// Subscribes to focus changes once, so the caret and events follow them.
    fn ensure_focus_subscriptions(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.focus_subscriptions.is_some() {
            return;
        }
        let on_focus = cx.on_focus(&self.focus_handle, window, |this, window, cx| {
            this.blink_on = true;
            this.start_blink(window, cx);
            crate::ui::input::note_focus(cx, true);
            cx.emit(InputEvent::Focus);
            cx.notify();
        });
        let on_blur = cx.on_blur(&self.focus_handle, window, |this, _window, cx| {
            this.stop_blink();
            crate::ui::input::note_focus(cx, false);
            cx.emit(InputEvent::Blur);
            cx.notify();
        });
        let on_activation = cx.observe_window_activation(window, |this, window, cx| {
            if this.focus_handle.is_focused(window) {
                if window.is_window_active() {
                    this.start_blink(window, cx);
                } else {
                    this.stop_blink();
                }
                cx.notify();
            }
        });
        self.focus_subscriptions = Some([on_focus, on_blur, on_activation]);
    }

    /// The byte range of the selection, when there is something to copy.
    fn selected_text(&self) -> Option<String> {
        self.content
            .get(self.selected_range.clone())
            .map(str::to_owned)
    }

    /// The offset of `offset_utf16` in the content, in UTF-8 bytes.
    fn offset_from_utf16(&self, offset_utf16: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for character in self.content.chars() {
            if utf16_count >= offset_utf16 {
                break;
            }
            utf16_count += character.len_utf16();
            utf8_offset += character.len_utf8();
        }
        utf8_offset
    }

    /// The UTF-16 offset of a content byte offset.
    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;
        for character in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += character.len_utf8();
            utf16_offset += character.len_utf16();
        }
        utf16_offset
    }

    /// `range` translated to UTF-16 offsets.
    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    /// `range` translated from UTF-16 offsets to content byte offsets.
    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    /// Places the selection at `selected`, a UTF-16 range inside `inserted`,
    /// which is where an IME composition asked for the caret.
    fn select_within(&mut self, inserted: Range<usize>, selected: &Range<usize>) {
        let length_utf16 = self
            .content
            .get(inserted.clone())
            .map_or(0, |text| text.encode_utf16().count());
        let start_utf16 = self.offset_to_utf16(inserted.start);
        let start = start_utf16 + selected.start.min(length_utf16);
        let end = start_utf16 + selected.end.min(length_utf16);
        self.selected_range = self.range_from_utf16(&(start..end));
        self.selection_reversed = false;
    }
}

impl TextInput {
    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.delete_selection(window, cx) {
            return;
        }
        let cursor = self.cursor_offset();
        let previous = text_util::prev_grapheme_boundary(&self.content, cursor);
        if previous == cursor {
            window.play_system_bell();
            return;
        }
        self.apply_edit(previous..cursor, "", Some(EditKind::Delete), window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.delete_selection(window, cx) {
            return;
        }
        let cursor = self.cursor_offset();
        let next = text_util::next_grapheme_boundary(&self.content, cursor);
        if next == cursor {
            window.play_system_bell();
            return;
        }
        self.apply_edit(cursor..next, "", Some(EditKind::Delete), window, cx);
    }

    fn delete_word_backward(
        &mut self,
        _: &DeleteWordBackward,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.delete_selection(window, cx) {
            return;
        }
        let cursor = self.cursor_offset();
        let previous = text_util::prev_word_boundary(&self.content, cursor);
        self.apply_edit(previous..cursor, "", Some(EditKind::Delete), window, cx);
    }

    fn delete_word_forward(
        &mut self,
        _: &DeleteWordForward,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.delete_selection(window, cx) {
            return;
        }
        let cursor = self.cursor_offset();
        let next = text_util::next_word_boundary(&self.content, cursor);
        self.apply_edit(cursor..next, "", Some(EditKind::Delete), window, cx);
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<'_, Self>) {
        let offset = if self.selected_range.is_empty() {
            text_util::prev_grapheme_boundary(&self.content, self.cursor_offset())
        } else {
            self.selected_range.start
        };
        self.move_to(offset, window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<'_, Self>) {
        let offset = if self.selected_range.is_empty() {
            text_util::next_grapheme_boundary(&self.content, self.cursor_offset())
        } else {
            self.selected_range.end
        };
        self.move_to(offset, window, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<'_, Self>) {
        let offset = text_util::prev_grapheme_boundary(&self.content, self.cursor_offset());
        self.select_to(offset, window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<'_, Self>) {
        let offset = text_util::next_grapheme_boundary(&self.content, self.cursor_offset());
        self.select_to(offset, window, cx);
    }

    fn select_all_action(
        &mut self,
        _: &SelectAll,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.select_all(window, cx);
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<'_, Self>) {
        let offset = text_util::line_start(&self.content, self.cursor_offset());
        self.move_to(offset, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<'_, Self>) {
        let offset = text_util::line_end(&self.content, self.cursor_offset());
        self.move_to(offset, window, cx);
    }

    fn select_home(&mut self, _: &SelectHome, window: &mut Window, cx: &mut Context<'_, Self>) {
        let offset = text_util::line_start(&self.content, self.cursor_offset());
        self.select_to(offset, window, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, window: &mut Window, cx: &mut Context<'_, Self>) {
        let offset = text_util::line_end(&self.content, self.cursor_offset());
        self.select_to(offset, window, cx);
    }

    fn word_left(&mut self, _: &WordLeft, window: &mut Window, cx: &mut Context<'_, Self>) {
        let offset = text_util::prev_word_boundary(&self.content, self.cursor_offset());
        self.move_to(offset, window, cx);
    }

    fn word_right(&mut self, _: &WordRight, window: &mut Window, cx: &mut Context<'_, Self>) {
        let offset = text_util::next_word_boundary(&self.content, self.cursor_offset());
        self.move_to(offset, window, cx);
    }

    fn select_word_left(
        &mut self,
        _: &SelectWordLeft,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let offset = text_util::prev_word_boundary(&self.content, self.cursor_offset());
        self.select_to(offset, window, cx);
    }

    fn select_word_right(
        &mut self,
        _: &SelectWordRight,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let offset = text_util::next_word_boundary(&self.content, self.cursor_offset());
        self.select_to(offset, window, cx);
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.multiline {
            // A single-line field has no line to move to, so Up belongs to a
            // dropdown the field may be driving.
            cx.emit(InputEvent::Previous);
        }
        self.move_vertical(-1, false, window, cx);
    }

    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.multiline {
            cx.emit(InputEvent::Next);
        }
        self.move_vertical(1, false, window, cx);
    }

    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.move_vertical(-1, true, window, cx);
    }

    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.move_vertical(1, true, window, cx);
    }

    fn escape(&mut self, _: &Escape, _window: &mut Window, cx: &mut Context<'_, Self>) {
        // Escape leaves the text alone; a dropdown listening to the event may
        // close, and the caret stops blinking until the next edit.
        self.stop_blink();
        cx.emit(InputEvent::Escape);
    }

    fn enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.multiline {
            self.apply_edit(
                self.selected_range.clone(),
                "\n",
                Some(EditKind::Other),
                window,
                cx,
            );
        } else {
            cx.emit(InputEvent::Submit(self.content.to_string()));
        }
    }

    fn submit(&mut self, _: &Submit, _window: &mut Window, cx: &mut Context<'_, Self>) {
        cx.emit(InputEvent::Submit(self.content.to_string()));
    }

    fn paste_action(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(mut clipboard) = cx.read_from_clipboard() else {
            return;
        };
        if self
            .paste_hook
            .as_ref()
            .is_some_and(|paste| paste(&mut clipboard, cx))
        {
            return;
        }
        let Some(text) = clipboard.text() else { return };
        self.apply_edit(
            self.selected_range.clone(),
            &text,
            Some(EditKind::Other),
            window,
            cx,
        );
    }

    fn copy(&mut self, _: &Copy, _window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.apply_edit(
                self.selected_range.clone(),
                "",
                Some(EditKind::Delete),
                window,
                cx,
            );
        }
    }

    #[expect(
        clippy::unused_self,
        reason = "gpui action listeners are bound through the entity"
    )]
    fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) {
        window.show_character_palette();
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<'_, Self>) {
        let current = self.snapshot();
        if let Some(entry) = self.history.undo(current) {
            self.restore(entry, window, cx);
        }
    }

    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<'_, Self>) {
        let current = self.snapshot();
        if let Some(entry) = self.history.redo(current) {
            self.restore(entry, window, cx);
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        window.request_virtual_keyboard();
        self.start_blink(window, cx);

        let index = self.index_for_mouse_position(event.position);
        self.drag_start = Some(index);
        if event.modifiers.shift {
            self.select_to(index, window, cx);
        } else if event.click_count >= 3 {
            self.select_all(window, cx);
        } else if event.click_count == 2 {
            let range = text_util::word_range_at(&self.content, index);
            self.move_to(range.start, window, cx);
            self.select_to(range.end, window, cx);
        } else {
            self.move_to(index, window, cx);
        }
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.drag_start.is_none() || event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let index = self.index_for_mouse_position(event.position);
        self.select_to(index, window, cx);
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _cx: &mut Context<'_, Self>) {
        self.drag_start = None;
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<String> {
        let range = self.clamp_range(self.range_from_utf16(&range_utf16));
        actual_range.replace(self.range_to_utf16(&range));
        self.content.get(range).map(str::to_owned)
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.selected_range = self.clamp_range(self.range_from_utf16(&range_utf16));
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<Range<usize>> {
        let marked = self.marked_range.clone()?;
        Some(self.range_to_utf16(&marked))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let range = range_utf16
            .map(|range| self.range_from_utf16(&range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        self.apply_edit(range, new_text, Some(EditKind::Insert), window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let range = range_utf16
            .map(|range| self.range_from_utf16(&range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        // Only the first call of a composition is an undo step.
        let kind = self.marked_range.is_none().then_some(EditKind::Other);
        let Some(inserted) = self.splice(range, new_text, kind, true) else {
            return;
        };
        if let Some(selected) = new_selected_range_utf16 {
            self.select_within(inserted, &selected);
        }
        self.notify_changed(window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let range = self.clamp_range(self.range_from_utf16(&range_utf16));
        let start = layout.point_for_index(range.start);
        let end = layout.point_for_index(range.end);
        Some(Bounds::from_corners(
            point(start.x.min(end.x), start.y.min(end.y)),
            point(
                end.x.max(start.x),
                end.y.max(start.y) + layout.line_height(),
            ),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Vec<Bounds<Pixels>> {
        let Some(layout) = self.layout.as_ref() else {
            return Vec::new();
        };
        let range = self.clamp_range(self.range_from_utf16(&range_utf16));
        layout.rects_for_range(range)
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        let offset = self.clamp_offset(layout.index_for_point(position));
        Some(self.offset_to_utf16(offset))
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        self.ensure_focus_subscriptions(window, cx);
        self.sync_suggestions(window, cx);
        let pal = theme::pal(cx);

        let style = self.text_style.unwrap_or(type_scale::BODY());
        let container = div()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .w_full()
            .p(self.padding)
            .when_some(self.min_height, Styled::min_h)
            .text_size(style.size)
            .line_height(style.line_height)
            .text_color(pal.fg)
            .when(!self.multiline, Styled::overflow_x_hidden)
            .child(TextElement { input: cx.entity() });

        let role = if self.multiline {
            gpui::Role::MultilineTextInput
        } else {
            gpui::Role::TextInput
        };
        with_action_listeners(container, cx)
            .id("text-input")
            .named(role, self.placeholder.clone())
            .when_some(self.suggestion_panel(window, cx), ParentElement::child)
    }
}

/// Wires the actions and mouse handlers the input listens for.
fn with_action_listeners(container: Div, cx: &mut Context<'_, TextInput>) -> Div {
    container
        .on_action(cx.listener(TextInput::backspace))
        .on_action(cx.listener(TextInput::delete))
        .on_action(cx.listener(TextInput::delete_word_backward))
        .on_action(cx.listener(TextInput::delete_word_forward))
        .on_action(cx.listener(TextInput::left))
        .on_action(cx.listener(TextInput::right))
        .on_action(cx.listener(TextInput::select_left))
        .on_action(cx.listener(TextInput::select_right))
        .on_action(cx.listener(TextInput::select_all_action))
        .on_action(cx.listener(TextInput::home))
        .on_action(cx.listener(TextInput::end))
        .on_action(cx.listener(TextInput::select_home))
        .on_action(cx.listener(TextInput::select_end))
        .on_action(cx.listener(TextInput::word_left))
        .on_action(cx.listener(TextInput::word_right))
        .on_action(cx.listener(TextInput::select_word_left))
        .on_action(cx.listener(TextInput::select_word_right))
        .on_action(cx.listener(TextInput::up))
        .on_action(cx.listener(TextInput::down))
        .on_action(cx.listener(TextInput::select_up))
        .on_action(cx.listener(TextInput::select_down))
        .on_action(cx.listener(TextInput::escape))
        .on_action(cx.listener(TextInput::enter))
        .on_action(cx.listener(TextInput::submit))
        .on_action(cx.listener(TextInput::paste_action))
        .on_action(cx.listener(TextInput::copy))
        .on_action(cx.listener(TextInput::cut))
        .on_action(cx.listener(TextInput::show_character_palette))
        .on_action(cx.listener(TextInput::undo))
        .on_action(cx.listener(TextInput::redo))
        .on_mouse_down(MouseButton::Left, cx.listener(TextInput::on_mouse_down))
        .on_mouse_move(cx.listener(TextInput::on_mouse_move))
        .on_mouse_up(MouseButton::Left, cx.listener(TextInput::on_mouse_up))
        .on_mouse_up_out(MouseButton::Left, cx.listener(TextInput::on_mouse_up))
}
