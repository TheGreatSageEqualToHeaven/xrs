//! Linkified post text: @mentions, #hashtags, $cashtags and URLs.
//!
//! Entities render in the accent blue and are clickable through
//! `PostAction::OpenProfile`, `PostAction::OpenHashtag` and
//! `PostAction::OpenUrl`. Ranges are byte offsets on char boundaries, as
//! `StyledText` requires.

use super::Claim;
use super::post::PostAction;
use crate::ui::theme::Pal;
use crate::ui::tokens;
use gpui::{ElementId, HighlightStyle, InteractiveText, SharedString, StyledText};
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

/// A linkified range within post text.
#[derive(Debug, Clone)]
pub struct RichLink {
    /// Byte range of the entity within the text.
    pub range: Range<usize>,
    /// Action fired when the range is clicked.
    pub action: PostAction,
}

/// Maximum length of a mention after the "@" (X handle limit).
const MENTION_CHARS: usize = 15;

/// How many characters of a URL x-web prints before an ellipsis; its
/// `display_url` values clip at exactly this many
/// ("example.com/abcdefghijklm…").
const DISPLAY_URL_CHARS: usize = 25;

/// x-web's display form of a URL: no scheme, no "www.", no trailing slash,
/// clipped to [`DISPLAY_URL_CHARS`] with an ellipsis.
///
/// The payload's `display_url` is this same transformation
/// (`<https://example.com/abcdefghijklmnop>` becomes
/// "example.com/abcdefghijklm…"), so text that only carries the expanded
/// target can print the label x-web would.
pub fn display_url(url: &str) -> String {
    let trimmed = url.trim();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let without_www = without_scheme
        .strip_prefix("www.")
        .unwrap_or(without_scheme);
    clip(without_www.trim_end_matches('/'), DISPLAY_URL_CHARS)
}

/// Text cut to `max` characters, with an ellipsis when it was longer.
fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut clipped: String = text.chars().take(max).collect();
    clipped.push('…');
    clipped
}

/// The body to draw for `text`: x-web's shortened link labels, with each
/// link's click target still the full URL.
///
/// Mentions, hashtags and cashtags print as typed; only URLs are shortened.
/// The returned ranges index the shortened body.
pub fn shorten(text: &str) -> (String, Vec<RichLink>) {
    let links = scan(text);
    if links.is_empty() {
        return (text.to_owned(), links);
    }
    let mut body = String::with_capacity(text.len());
    let mut shortened = Vec::with_capacity(links.len());
    let mut copied = 0;
    for link in links {
        body.push_str(&text[copied..link.range.start]);
        let start = body.len();
        match &link.action {
            PostAction::OpenUrl(url) => body.push_str(&display_url(url)),
            _ => body.push_str(&text[link.range.clone()]),
        }
        shortened.push(RichLink {
            range: start..body.len(),
            action: link.action,
        });
        copied = link.range.end;
    }
    body.push_str(&text[copied..]);
    (body, shortened)
}

/// Scan text for @mentions, #hashtags, $cashtags and URLs.
///
/// Entities must start at a word boundary, ranges are sorted and
/// non-overlapping, and URLs drop trailing punctuation.
pub fn scan(text: &str) -> Vec<RichLink> {
    let mut links = Vec::new();
    let mut scanned_until = 0;
    for (offset, _ch) in text.char_indices() {
        if offset < scanned_until {
            continue;
        }
        if let Some((end, action)) = entity_at(text, offset) {
            links.push(RichLink {
                range: offset..end,
                action,
            });
            scanned_until = end;
        }
    }
    links
}

/// Try to read one entity starting at `offset`, returning its end and action.
fn entity_at(text: &str, offset: usize) -> Option<(usize, PostAction)> {
    let bytes = text.as_bytes();
    let sigil = *bytes.get(offset)?;
    let at_word_start = offset == 0 || !is_word_byte(bytes[offset - 1]);
    match sigil {
        b'@' if at_word_start => {
            let end = word_end(text, offset + 1, MENTION_CHARS);
            mention_action(text, offset + 1, end)
        }
        b'#' if at_word_start => {
            let end = word_end(text, offset + 1, usize::MAX);
            let tag = &text[offset + 1..end];
            (!tag.is_empty()).then(|| (end, PostAction::OpenHashtag(tag.to_owned())))
        }
        b'$' if at_word_start => {
            let end = word_end(text, offset + 1, usize::MAX);
            let tag = &text[offset + 1..end];
            (!tag.is_empty()).then(|| (end, PostAction::OpenHashtag(format!("${tag}"))))
        }
        _ => url_at(text, offset),
    }
}

/// Mentions need at least one character after the "@".
fn mention_action(text: &str, from: usize, end: usize) -> Option<(usize, PostAction)> {
    if end <= from {
        return None;
    }
    Some((end, PostAction::OpenProfile(text[from..end].to_owned())))
}

/// Find the end of a run of word characters, at most `max_chars` long.
fn word_end(text: &str, from: usize, max_chars: usize) -> usize {
    let mut end = from;
    for (count, (offset, ch)) in text[from..].char_indices().enumerate() {
        if count >= max_chars || !(ch.is_alphanumeric() || ch == '_') {
            break;
        }
        end = from + offset + ch.len_utf8();
    }
    end
}

/// Whether an ASCII byte can continue a handle or hashtag.
fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// URL entity starting at `offset`, if any ("http(s)://" or "www.").
fn url_at(text: &str, offset: usize) -> Option<(usize, PostAction)> {
    let rest = &text[offset..];
    let is_https = rest
        .get(..8)
        .is_some_and(|head| head.eq_ignore_ascii_case("https://"));
    let is_http = rest
        .get(..7)
        .is_some_and(|head| head.eq_ignore_ascii_case("http://"));
    let is_www = rest
        .get(..4)
        .is_some_and(|head| head.eq_ignore_ascii_case("www."))
        && rest
            .get(4..)
            .and_then(|tail| tail.chars().next())
            .is_some_and(char::is_alphanumeric);
    if !(is_https || is_http || is_www) {
        return None;
    }
    let end = url_end(text, offset);
    Some((end, PostAction::OpenUrl(text[offset..end].to_owned())))
}

/// End of a URL, stopping at whitespace and trimming trailing punctuation.
fn url_end(text: &str, from: usize) -> usize {
    let mut end = text.len();
    for (offset, ch) in text[from..].char_indices() {
        if ch.is_whitespace() {
            end = from + offset;
            break;
        }
    }
    while end > from {
        let Some(last) = text[..end].chars().next_back() else {
            break;
        };
        if TRAILING_PUNCTUATION.contains(last) {
            end -= last.len_utf8();
        } else {
            break;
        }
    }
    end
}

/// Punctuation X strips from the end of a pasted URL.
const TRAILING_PUNCTUATION: &str = ".,;:!?)]\"'";

thread_local! {
    /// The search term to bold while one search result row is built.
    static SEARCH_TERM: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Bolds `term` inside post text for the duration of `render`.
///
/// x-web prints the query in bold inside a search result, while every other
/// surface keeps plain text. The search page wraps the row build it owns, so
/// the post component needs no extra parameter and nothing else can leak the
/// term into a timeline.
pub fn with_search_term<R>(term: Option<&str>, render: impl FnOnce() -> R) -> R {
    let previous = SEARCH_TERM.with(|cell| cell.replace(term.map(str::to_owned)));
    let rendered = render();
    SEARCH_TERM.with(|cell| {
        cell.replace(previous);
    });
    rendered
}

/// The action handler every non-post surface uses for its links: a mention
/// opens the account, a hashtag or cashtag a search, and a URL the browser.
///
/// Profiles, user rows and list descriptions share it so a bio link behaves
/// the same wherever it is drawn.
pub fn nav_handler() -> super::post::PostActionHandler {
    Rc::new(|action, _window, cx| match action {
        PostAction::OpenProfile(handle) => {
            crate::ui::nav::navigate(cx, crate::ui::nav::Route::Profile(handle));
        }
        // As typed: a hashtag keeps #, a cashtag keeps $.
        PostAction::OpenHashtag(tag) => {
            crate::ui::nav::navigate(
                cx,
                crate::ui::nav::Route::Search(crate::ui::nav::tag_query(&tag)),
            );
        }
        PostAction::OpenUrl(url) => crate::shell::webview::open_link(&url, cx),
        _ => {}
    })
}

/// Render post text with its entities in accent blue, clickable via `handler`.
///
/// The base colour comes from the enclosing element; only the entity ranges
/// are highlighted, plus the search term while
/// [`with_search_term`] is in scope. `claim` suppresses the enclosing row's
/// open action when a link is clicked.
pub fn rich_text(
    id: ElementId,
    text: &str,
    pal: Pal,
    handler: super::post::PostActionHandler,
    claim: Claim,
) -> InteractiveText {
    render(id, text, None, pal, handler, claim)
}

/// Render text that x-web truncated, with its "Show more" link appended.
///
/// The timeline collapses a long post after a few lines and puts an accent
/// "Show more" at the end of the last one; the link opens the post, where the
/// full text lives.
pub fn rich_text_with_more(
    id: ElementId,
    text: &str,
    more: MoreLink<'_>,
    pal: Pal,
    handler: super::post::PostActionHandler,
    claim: Claim,
) -> InteractiveText {
    render(id, text, Some(more), pal, handler, claim)
}

/// The trailing link a truncated body ends in ("Show more", "Show less").
#[derive(Debug, Clone, Copy)]
pub struct MoreLink<'a> {
    /// The words x-web prints at the end of the last visible line.
    pub label: &'a str,
    /// What the link does when the reader activates it.
    pub action: &'a PostAction,
}

/// The label x-web appends to a truncated post.
pub const MORE_LABEL: &str = "Show more";

/// The label that folds an expanded post back to its opening lines.
pub const MORE_LESS_LABEL: &str = "Show less";

/// Render a body whose display text and link ranges were prepared earlier.
///
/// Rows cache both (see `components::row_text`), so a scrolling timeline does
/// not re-copy the text or rescan it for entities on every frame.
pub fn rich_text_prepared(
    id: ElementId,
    display: SharedString,
    links: Rc<[RichLink]>,
    pal: Pal,
    handler: super::post::PostActionHandler,
    claim: Claim,
) -> InteractiveText {
    let ranges: Vec<Range<usize>> = links.iter().map(|link| link.range.clone()).collect();
    // The term is borrowed for the duration of the styling pass, so a row
    // never copies the query string.
    let highlights = SEARCH_TERM.with(|cell| {
        let term = cell.borrow();
        style_runs(&display, &links, term.as_deref(), pal)
    });
    let actions: Vec<PostAction> = links.iter().map(|link| link.action.clone()).collect();
    let actions = Rc::new(actions);
    InteractiveText::new(id, StyledText::new(display).with_highlights(highlights)).on_click(
        ranges,
        move |ix, window, app| {
            if let Some(action) = actions.get(ix) {
                claim.set();
                handler(action.clone(), window, app);
            }
        },
    )
}

/// Shared renderer: the shortened body of `text`, plus an optional trailing
/// link.
fn render(
    id: ElementId,
    text: &str,
    more: Option<MoreLink<'_>>,
    pal: Pal,
    handler: super::post::PostActionHandler,
    claim: Claim,
) -> InteractiveText {
    // Every richly drawn body (post text, bio, quote, translation) passes
    // here, so the display stripper runs once, on the text and never on the
    // model: the menus still copy the payload's raw string.
    let text = crate::ui::text::sanitize(text);
    let (mut body, mut links) = shorten(&text);
    if let Some(MoreLink { label, action }) = more {
        let start = body.len() + MORE_SEPARATOR.len();
        body.push_str(MORE_SEPARATOR);
        body.push_str(label);
        links.push(RichLink {
            range: start..body.len(),
            action: action.clone(),
        });
    }
    let ranges: Vec<Range<usize>> = links.iter().map(|link| link.range.clone()).collect();
    let term = SEARCH_TERM.with(|cell| cell.borrow().clone());
    // Runs cover the body, which is the text plus any Show more link.
    let highlights = style_runs(&body, &links, term.as_deref(), pal);
    let actions: Vec<PostAction> = links.into_iter().map(|link| link.action).collect();
    let actions = Rc::new(actions);
    InteractiveText::new(id, StyledText::new(body).with_highlights(highlights)).on_click(
        ranges,
        move |ix, window, app| {
            if let Some(action) = actions.get(ix) {
                claim.set();
                handler(action.clone(), window, app);
            }
        },
    )
}

thread_local! {
    /// Scratch map reused by `style_runs`; returned on the next call.
    static KIND_SCRATCH: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// A byte belongs to a linkified entity.
const ENTITY: u8 = 1;
/// A byte belongs to the search term being shown bold.
const TERM: u8 = 2;

/// Coalesce the entity ranges and the bold search-term ranges into the sorted,
/// non-overlapping runs `StyledText` requires, composing both where they meet.
fn style_runs(
    text: &str,
    links: &[RichLink],
    term: Option<&str>,
    pal: Pal,
) -> Vec<(Range<usize>, HighlightStyle)> {
    // The per-byte map is reused across rows: it is only ever read after being
    // cleared and filled for this text, so a scrolling frame does not allocate
    // one per row.
    let mut kinds = KIND_SCRATCH.with(|scratch| {
        let mut buf = scratch.borrow_mut();
        buf.clear();
        buf.resize(text.len(), 0);
        std::mem::take(&mut *buf)
    });
    for link in links {
        for kind in &mut kinds[link.range.clone()] {
            *kind |= ENTITY;
        }
    }
    if let Some(term) = term {
        for range in term_ranges(text, term) {
            for kind in &mut kinds[range] {
                *kind |= TERM;
            }
        }
    }
    let mut runs = Vec::new();
    let mut start = 0;
    for ix in 1..=kinds.len() {
        if ix == kinds.len() || kinds[ix] != kinds[start] {
            if kinds[start] != 0 {
                runs.push((start..ix, style_for(kinds[start], pal)));
            }
            start = ix;
        }
    }
    // Hand the scratch map back so the next row reuses the allocation.
    KIND_SCRATCH.with(|scratch| *scratch.borrow_mut() = kinds);
    runs
}

/// The highlight for a run: accent for an entity, bold for the search term.
fn style_for(kind: u8, pal: Pal) -> HighlightStyle {
    HighlightStyle {
        color: (kind & ENTITY != 0).then(|| pal.accent.into()),
        font_weight: (kind & TERM != 0).then_some(tokens::weight::BOLD),
        ..Default::default()
    }
}

/// Every occurrence of `term` in `text`, matched case-insensitively.
///
/// Lowercasing has to keep the byte length for the offsets to line up (true for
/// ASCII); a term that expands when lowercased is skipped rather than
/// highlighted in the wrong place.
fn term_ranges(text: &str, term: &str) -> Vec<Range<usize>> {
    let term = term.trim();
    if term.is_empty() {
        return Vec::new();
    }
    let lowered_text = text.to_lowercase();
    let lowered_term = term.to_lowercase();
    if lowered_text.len() != text.len() || lowered_term.len() != term.len() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut from = 0;
    while let Some(offset) = lowered_text[from..].find(&lowered_term) {
        let start = from + offset;
        from = start + lowered_term.len();
        ranges.push(start..from);
    }
    ranges
}
/// What sits between a truncated post and its "Show more" link: x-web keeps
/// the ellipsis, a space and the link on the same line.
pub const MORE_SEPARATOR: &str = "… ";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_print_in_x_webs_short_form() {
        // The three shapes the payload's display_url takes: the scheme and
        // "www." go, a trailing slash goes, and long targets clip at 25
        // characters with an ellipsis.
        assert_eq!(display_url("https://godotengine.org"), "godotengine.org");
        assert_eq!(
            display_url("http://www.example.com/path/"),
            "example.com/path"
        );
        assert_eq!(
            display_url("https://example.com/abcdefghijklm"),
            "example.com/abcdefghijklm",
            "exactly 25 characters keeps the whole label"
        );
        assert_eq!(
            display_url("https://example.com/abcdefghijklmn"),
            "example.com/abcdefghijklm…"
        );
        assert_eq!(
            display_url("https://example.com/abcdefghijklmnop/thread"),
            "example.com/abcdefghijklm…",
            "a long target clips at the same 25 characters"
        );
    }

    #[test]
    fn shortening_keeps_the_click_target_on_the_full_url() {
        let text = "see https://example.com/abcdefghijklmnop/x now";
        let (body, links) = shorten(text);
        assert_eq!(body, "see example.com/abcdefghijklm… now");
        assert_eq!(links.len(), 1);
        assert_eq!(&body[links[0].range.clone()], "example.com/abcdefghijklm…");
        assert_eq!(
            links[0].action.clone(),
            PostAction::OpenUrl(String::from("https://example.com/abcdefghijklmnop/x"))
        );
    }

    #[test]
    fn shortening_leaves_mentions_hashtags_and_plain_text_alone() {
        let text = "@ada shipped #RustLang at https://godotengine.org";
        let (body, links) = shorten(text);
        assert_eq!(body, "@ada shipped #RustLang at godotengine.org");
        assert_eq!(links.len(), 3);
        assert_eq!(&body[links[0].range.clone()], "@ada");
        assert_eq!(&body[links[1].range.clone()], "#RustLang");
        assert_eq!(&body[links[2].range.clone()], "godotengine.org");
        assert_eq!(shorten("no links here").0, "no links here");
    }
    #[test]
    fn the_search_term_matches_case_insensitively() {
        assert_eq!(
            term_ranges("GPUI keeps gpui fast", "Gpui"),
            vec![0..4, 11..15]
        );
        assert_eq!(
            term_ranges("no hits here", "zzz"),
            Vec::<Range<usize>>::new()
        );
        assert_eq!(term_ranges("anything", "   "), Vec::<Range<usize>>::new());
    }

    #[test]
    fn a_term_inside_a_hashtag_keeps_both_styles() {
        let text = "#RAIDERS game";
        let links = scan(text);
        let runs = style_runs(text, &links, Some("Raiders"), Pal::dark());
        // The '#' stays an accent link; the word it introduces is accent and
        // bold, so a matched tag reads like x-web's.
        assert_eq!(
            runs.iter().map(|(run, _)| run.clone()).collect::<Vec<_>>(),
            [0..1, 1..8]
        );
        assert_eq!(runs[0].1.color, Some(Pal::dark().accent.into()));
        assert_eq!(runs[0].1.font_weight, None);
        assert_eq!(runs[1].1.color, Some(Pal::dark().accent.into()));
        assert_eq!(runs[1].1.font_weight, Some(tokens::weight::BOLD));
    }

    #[test]
    fn a_hashtag_search_bolds_the_tag_in_post_text() {
        // A tag clicked in a timeline opens `Route::Search("#tag")`, so the
        // term reaches here with its sigil and still has to match the tag.
        let text = "shipping #RustLang today";
        let links = scan(text);
        let runs = style_runs(text, &links, Some("#rustlang"), Pal::dark());
        assert_eq!(
            runs.iter().map(|(run, _)| run.clone()).collect::<Vec<_>>(),
            vec![9..18]
        );
        assert_eq!(runs[0].1.font_weight, Some(tokens::weight::BOLD));
        assert_eq!(runs[0].1.color, Some(Pal::dark().accent.into()));
    }
    #[test]
    fn a_cashtag_search_bolds_the_ticket_in_post_text() {
        // A cashtag click opens `Route::Search("$TSLA")`, so the term arrives
        // with its dollar sign and still has to match the ticket.
        let text = "buy $TSLA now";
        let links = scan(text);
        let runs = style_runs(text, &links, Some("$TSLA"), Pal::dark());
        assert_eq!(
            runs.iter().map(|(run, _)| run.clone()).collect::<Vec<_>>(),
            vec![4..9]
        );
        assert_eq!(runs[0].1.font_weight, Some(tokens::weight::BOLD));
        assert_eq!(runs[0].1.color, Some(Pal::dark().accent.into()));
    }

    #[test]
    fn runs_are_sorted_and_never_overlap() {
        let text = "hello @ada #gpui world";
        let links = scan(text);
        let runs = style_runs(text, &links, Some("gpui"), Pal::dark());
        let ranges: Vec<Range<usize>> = runs.iter().map(|(range, _)| range.clone()).collect();
        // The mention, then the tag split where the word inside it starts.
        assert_eq!(ranges, vec![6..10, 11..12, 12..16]);
    }
    fn scanned(text: &str) -> Vec<PostAction> {
        scan(text).into_iter().map(|link| link.action).collect()
    }

    #[test]
    fn scans_mentions_hashtags_and_cashtags() {
        assert_eq!(
            scanned("ping @xdev about #rust_lang and $TSLA ok"),
            vec![
                PostAction::OpenProfile(String::from("xdev")),
                PostAction::OpenHashtag(String::from("rust_lang")),
                PostAction::OpenHashtag(String::from("$TSLA")),
            ]
        );
    }

    #[test]
    fn scans_urls_and_trims_trailing_punctuation() {
        assert_eq!(
            scanned("see https://x.com/dev/post). now"),
            vec![PostAction::OpenUrl(String::from("https://x.com/dev/post"))]
        );
        assert_eq!(
            scanned("visit www.example.com, thanks"),
            vec![PostAction::OpenUrl(String::from("www.example.com"))]
        );
    }

    #[test]
    fn does_not_link_entities_mid_word() {
        assert_eq!(scanned("mail me a@b.com or c#1"), [] as [PostAction; 0]);
    }

    #[test]
    fn ignores_bare_sigils() {
        assert_eq!(scanned("@ # $"), [] as [PostAction; 0]);
    }

    #[test]
    fn mention_ranges_are_byte_offsets_on_char_boundaries() {
        let text = "caf\u{00e9} @x and #ok";
        let links = scan(text);
        assert_eq!(links.len(), 2);
        for link in &links {
            assert!(text.is_char_boundary(link.range.start));
            assert!(text.is_char_boundary(link.range.end));
        }
        assert_eq!(&text[links[0].range.clone()], "@x");
        assert_eq!(&text[links[1].range.clone()], "#ok");
    }

    #[test]
    fn caps_mentions_at_fifteen_characters() {
        assert_eq!(
            scanned("@a_long_handle_xxxxxxx extra"),
            vec![PostAction::OpenProfile(String::from("a_long_handle_x"))]
        );
    }

    #[test]
    fn urls_may_contain_mentions_without_double_linking() {
        assert_eq!(
            scanned("https://x.com/@dev ok"),
            vec![PostAction::OpenUrl(String::from("https://x.com/@dev"))]
        );
    }
}
