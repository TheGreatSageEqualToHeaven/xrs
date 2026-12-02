//! Pure text helpers for the text input widget.
//!
//! Everything here is independent of `gpui` so it can be unit tested without a
//! window. Offsets are UTF-8 byte offsets, and every offset these functions
//! return is a char boundary of the text they were given.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

/// How a character word-navigates: clumps of word or punctuation characters are
/// separate runs, and whitespace between them is skipped.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Word,
    Whitespace,
    Punctuation,
}

fn class_of(character: char) -> CharClass {
    if character.is_whitespace() {
        CharClass::Whitespace
    } else if character.is_alphanumeric() || character == '_' {
        CharClass::Word
    } else {
        CharClass::Punctuation
    }
}

/// The largest char boundary of `text` that is less than or equal to `index`.
pub(crate) fn floor_char_boundary(text: &str, index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    let mut index = index;
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// The smallest char boundary of `text` that is greater than or equal to `index`.
pub(crate) fn ceil_char_boundary(text: &str, index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    let mut index = index;
    while index < text.len() && !text.is_char_boundary(index) {
        index += 1;
    }
    index
}

/// The grapheme cluster boundary before `offset`, or zero at the start.
pub(crate) fn prev_grapheme_boundary(text: &str, offset: usize) -> usize {
    let offset = floor_char_boundary(text, offset);
    text.grapheme_indices(true)
        .rev()
        .find_map(|(index, _)| (index < offset).then_some(index))
        .unwrap_or(0)
}

/// The grapheme cluster boundary after `offset`, or the end of the text.
pub(crate) fn next_grapheme_boundary(text: &str, offset: usize) -> usize {
    let offset = floor_char_boundary(text, offset);
    text.grapheme_indices(true)
        .find_map(|(index, _)| (index > offset).then_some(index))
        .unwrap_or(text.len())
}

/// The start of the word, whitespace run or punctuation run before `offset`.
pub(crate) fn prev_word_boundary(text: &str, offset: usize) -> usize {
    let offset = floor_char_boundary(text, offset);
    let mut index = offset;
    let characters = text.get(..offset).unwrap_or_default().chars().rev();

    let mut class = None;
    for character in characters {
        let this_class = class_of(character);
        match class {
            None if this_class == CharClass::Whitespace => index -= character.len_utf8(),
            None => {
                class = Some(this_class);
                index -= character.len_utf8();
            }
            Some(previous) if previous == this_class => index -= character.len_utf8(),
            Some(_) => break,
        }
    }

    index
}

/// The end of the word, whitespace run or punctuation run after `offset`.
pub(crate) fn next_word_boundary(text: &str, offset: usize) -> usize {
    let offset = floor_char_boundary(text, offset);
    let mut index = offset;
    let characters = text.get(offset..).unwrap_or_default().chars();

    let mut class = None;
    for character in characters {
        let this_class = class_of(character);
        match class {
            None if this_class == CharClass::Whitespace => index += character.len_utf8(),
            None => {
                class = Some(this_class);
                index += character.len_utf8();
            }
            Some(previous) if previous == this_class => index += character.len_utf8(),
            Some(_) => break,
        }
    }

    index
}

/// The byte range of the word, whitespace run or punctuation run at `offset`.
///
/// Double clicking inside a word selects the whole word; at the very end of the
/// text the last run is selected.
pub(crate) fn word_range_at(text: &str, offset: usize) -> Range<usize> {
    let offset = floor_char_boundary(text, offset);
    let (Some(head), Some(tail)) = (text.get(..offset), text.get(offset..)) else {
        return offset..offset;
    };
    let class = match tail.chars().next().or_else(|| head.chars().next_back()) {
        Some(character) => class_of(character),
        None => return 0..0,
    };

    let mut start = offset;
    for (index, character) in head.char_indices().rev() {
        if class_of(character) == class {
            start = index;
        } else {
            break;
        }
    }

    let mut end = offset;
    for (index, character) in tail.char_indices() {
        if class_of(character) == class {
            end = offset + index + character.len_utf8();
        } else {
            break;
        }
    }

    start..end
}

/// The byte offset of the first character of the line containing `offset`.
pub(crate) fn line_start(text: &str, offset: usize) -> usize {
    let offset = floor_char_boundary(text, offset.min(text.len()));
    text.get(..offset)
        .and_then(|head| head.rfind('\n'))
        .map_or(0, |index| index + 1)
}

/// The byte offset of the end of the line containing `offset`, before any newline.
pub(crate) fn line_end(text: &str, offset: usize) -> usize {
    let offset = floor_char_boundary(text, offset.min(text.len()));
    text.get(offset..)
        .and_then(|tail| tail.find('\n'))
        .map_or(text.len(), |index| offset + index)
}

/// The number of characters (Unicode scalar values) in `text`.
pub(crate) fn char_count(text: &str) -> usize {
    text.chars().count()
}

/// `text` truncated to at most `max_chars` characters.
pub(crate) fn truncate_to_chars(text: &str, max_chars: usize) -> &str {
    match text.char_indices().nth(max_chars) {
        Some((index, _)) => text.get(..index).unwrap_or(text),
        None => text,
    }
}

/// `text` with carriage returns removed and, when `multiline` is false,
/// newlines replaced by spaces.
pub(crate) fn sanitize(text: &str, multiline: bool) -> String {
    let mut sanitized = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\r' => {}
            '\n' if !multiline => sanitized.push(' '),
            character => sanitized.push(character),
        }
    }
    sanitized
}

/// `text` with `range` replaced by `replacement`.
///
/// Returns `text` unchanged when the range does not lie on char boundaries, so
/// callers never have to reason about slicing panics.
pub(crate) fn replace_range(text: &str, range: Range<usize>, replacement: &str) -> String {
    let (Some(head), Some(tail)) = (text.get(..range.start), text.get(range.end..)) else {
        return text.to_owned();
    };
    let mut replaced = String::with_capacity(head.len() + replacement.len() + tail.len());
    replaced.push_str(head);
    replaced.push_str(replacement);
    replaced.push_str(tail);
    replaced
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn char_boundaries_are_floored_and_ceiled() {
        let text = "e🙂漢";
        assert_eq!(floor_char_boundary(text, 0), 0);
        assert_eq!(floor_char_boundary(text, 1), 1);
        assert_eq!(floor_char_boundary(text, 4), 1);
        assert_eq!(floor_char_boundary(text, 5), 5);
        assert_eq!(floor_char_boundary(text, 99), text.len());
        assert_eq!(ceil_char_boundary(text, 2), 5);
        assert_eq!(ceil_char_boundary(text, 6), 8);
    }

    #[test]
    fn grapheme_boundaries_step_over_clusters() {
        // A family emoji is one grapheme made of many scalars.
        let text = "a👨‍👩‍👧‍👦b";
        let family_end = text.len() - 1;
        assert_eq!(next_grapheme_boundary(text, 0), 1);
        assert_eq!(next_grapheme_boundary(text, 1), family_end);
        assert_eq!(prev_grapheme_boundary(text, family_end), 1);
        assert_eq!(prev_grapheme_boundary(text, 1), 0);
        assert_eq!(prev_grapheme_boundary(text, 0), 0);
        assert_eq!(next_grapheme_boundary(text, text.len()), text.len());
    }

    #[test]
    fn backspace_over_a_combining_mark_removes_the_whole_cluster() {
        // "e" followed by a combining acute accent is a single grapheme.
        let text = "e\u{0301}x";
        let after_accent = "e\u{0301}".len();
        assert_eq!(next_grapheme_boundary(text, 0), after_accent);
        assert_eq!(prev_grapheme_boundary(text, after_accent), 0);
        assert_eq!(prev_grapheme_boundary(text, text.len()), after_accent);
    }

    #[test]
    fn grapheme_boundaries_are_clamped_not_split() {
        let text = "🙂";
        // An offset inside a multi-byte char floors back to its start.
        assert_eq!(floor_char_boundary(text, 2), 0);
        assert_eq!(ceil_char_boundary(text, 2), text.len());
        assert_eq!(prev_grapheme_boundary(text, 2), 0);
        assert_eq!(next_grapheme_boundary(text, 2), text.len());
    }

    #[test]
    fn word_boundaries_walk_words_and_punctuation() {
        let text = "hello world";
        assert_eq!(next_word_boundary(text, 0), 5);
        assert_eq!(next_word_boundary(text, 5), 11);
        assert_eq!(prev_word_boundary(text, 11), 6);
        assert_eq!(prev_word_boundary(text, 6), 0);
        assert_eq!(prev_word_boundary(text, 0), 0);

        let text = "foo, bar";
        assert_eq!(next_word_boundary(text, 3), 4);
        assert_eq!(next_word_boundary(text, 4), 8);
        assert_eq!(next_word_boundary(text, 5), 8);
        assert_eq!(prev_word_boundary(text, 8), 5);
    }

    #[test]
    fn word_boundaries_stay_on_multibyte_boundaries() {
        let text = "héllo wörld";
        assert_eq!(next_word_boundary(text, 0), 6);
        assert_eq!(prev_word_boundary(text, text.len()), 7);
        assert!(text.is_char_boundary(next_word_boundary(text, 0)));
        assert!(text.is_char_boundary(prev_word_boundary(text, text.len())));
    }

    #[test]
    fn word_range_selects_the_run_under_the_offset() {
        let text = "hello world";
        assert_eq!(word_range_at(text, 1), 0..5);
        assert_eq!(word_range_at(text, 5), 5..6);
        assert_eq!(word_range_at(text, 7), 6..11);
        assert_eq!(word_range_at(text, text.len()), 6..11);
        assert_eq!(word_range_at("", 0), 0..0);
    }

    #[test]
    fn word_range_of_an_emoji_word_covers_the_emoji() {
        // An emoji is punctuation for word purposes, so double clicking it
        // selects just the emoji and not the word next to it.
        let text = "hi🙂there";
        let range = word_range_at(text, 3);
        assert_eq!(&text[range], "🙂");
    }

    #[test]
    fn line_start_and_end_find_the_current_line() {
        let text = "one\ntwo\nthree";
        assert_eq!(line_start(text, 0), 0);
        assert_eq!(line_end(text, 0), 3);
        assert_eq!(line_start(text, 5), 4);
        assert_eq!(line_end(text, 5), 7);
        assert_eq!(line_start(text, text.len()), 8);
        assert_eq!(line_end(text, text.len()), text.len());
    }

    #[test]
    fn char_counting_and_truncation_respect_unicode() {
        assert_eq!(char_count("e🙂漢"), 3);
        assert_eq!(char_count(""), 0);
        assert_eq!(truncate_to_chars("e🙂漢", 2), "e🙂");
        assert_eq!(truncate_to_chars("e🙂漢", 9), "e🙂漢");
        assert_eq!(truncate_to_chars("e🙂漢", 0), "");
    }

    #[test]
    fn sanitize_handles_newlines_and_carriage_returns() {
        assert_eq!(sanitize("a\r\nb", false), "a b");
        assert_eq!(sanitize("a\r\nb", true), "a\nb");
        assert_eq!(sanitize("plain", true), "plain");
    }

    #[test]
    fn replace_range_splices_and_keeps_unicode_intact() {
        let text = "a🙂b";
        assert_eq!(replace_range(text, 1..5, "x"), "axb");
        assert_eq!(replace_range(text, 1..1, "漢"), "a漢🙂b");
        assert_eq!(replace_range(text, 6..6, "!"), "a🙂b!");
        assert_eq!(replace_range(text, 5..5, "!"), "a🙂!b");
        assert_eq!(replace_range(text, 0..text.len(), ""), "");
    }

    #[test]
    fn replace_range_refuses_to_split_a_char() {
        let text = "a🙂b";
        assert_eq!(replace_range(text, 2..5, "x"), text);
        assert_eq!(replace_range(text, 1..3, "x"), text);
        assert_eq!(replace_range(text, 0..99, "x"), text);
    }
}
