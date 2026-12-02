//! Display hardening for untrusted text.
//!
//! Names, handles, bios, post bodies and card text all come from the payload,
//! so they can carry Unicode format characters: a right-to-left override
//! reorders the rest of the line, and a zero-width space splits a handle or a
//! domain, so the drawn string no longer reads like the one a click or a copy
//! acts on. Every such string is passed through [`sanitize`] before it is
//! drawn; the model keeps the raw value for the copy actions.
//!
//! [`url_host`] is the link side of the same rule: a badge or a label must
//! print the host a click will actually open, never a string the payload
//! supplied beside it.

use std::borrow::Cow;

use gpui::SharedString;

/// Untrusted text with its format characters removed.
///
/// This is every `Cf` (format) code point Unicode assigns today, including
/// the bidi overrides U+202A-U+202E and the bidi isolates U+2066-U+2069, with
/// two exceptions the text needs: U+200C ZWNJ and U+200D ZWJ keep emoji
/// sequences and Persian and Arabic words joined. Control characters such as
/// newlines and tabs are left alone: a post body draws its line breaks.
///
/// Borrows when there is nothing to strip, so drawing ordinary text does not
/// allocate.
pub(crate) fn sanitize(text: &str) -> Cow<'_, str> {
    if !text.chars().any(is_format) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(text.chars().filter(|ch| !is_format(*ch)).collect())
}

/// The [`sanitize`]d text as the `SharedString` a GPUI child takes.
pub(crate) fn display(text: &str) -> SharedString {
    match sanitize(text) {
        Cow::Borrowed(text) => SharedString::from(text),
        Cow::Owned(text) => SharedString::from(text),
    }
}

/// Whether `ch` is a format character that must not reach the screen.
///
/// The two joiners are the only `Cf` characters kept; see [`sanitize`].
fn is_format(ch: char) -> bool {
    // The `Cf` code points of Unicode 15, minus the two joiners above.
    matches!(
        ch,
        '\u{00AD}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061C}'
            | '\u{06DD}'
            | '\u{070F}'
            | '\u{0890}'..='\u{0891}'
            | '\u{08E2}'
            | '\u{180E}'
            | '\u{200B}'
            | '\u{200E}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{110BD}' | '\u{110CD}'
            | '\u{13430}'..='\u{1343F}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0001}'
            | '\u{E0020}'..='\u{E007F}'
    )
}

/// The host a click on `url` opens, lowercased and without its port.
///
/// Only a plain `http(s)` address with no user info yields a host:
/// `card://` and other schemes, a `user@host` authority and anything
/// carrying whitespace, a control character or a backslash return `None`,
/// so a caller that badges or labels a link can hide the text instead of
/// printing a lie. A trailing dot is dropped, as browsers treat
/// `example.com.` as `example.com`.
pub(crate) fn url_host(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty()
        || url
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || ch == '\\')
    {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    // User info can move the real host after the "@"; a browser strips it, and
    // the printed badge would otherwise show the part before it.
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = authority.split(':').next()?.trim_end_matches('.');
    let host = host.to_ascii_lowercase();
    // Bracketed IPv6 literals and an empty host have nothing a reader can check.
    if host.is_empty() || host.contains(['[', ']']) {
        return None;
    }
    Some(host)
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::{sanitize, url_host};

    #[test]
    fn bidi_overrides_and_isolates_are_stripped() {
        // A right-to-left override flips the tail of the line: the payload
        // string "invoicefdp.exe" draws as "invoiceexe.pdf", a fake document
        // name over a real executable.
        assert_eq!(
            sanitize("invoice\u{202E}fdp.exe").as_ref(),
            "invoicefdp.exe"
        );
        assert_eq!(sanitize("\u{202A}left\u{202C}").as_ref(), "left");
        assert_eq!(sanitize("\u{2066}isolate\u{2069}").as_ref(), "isolate");
    }

    #[test]
    fn zero_width_and_byte_order_marks_are_stripped() {
        assert_eq!(sanitize("ada\u{200B}lovelace").as_ref(), "adalovelace");
        assert_eq!(sanitize("\u{FEFF}hello").as_ref(), "hello");
        assert_eq!(sanitize("a\u{00AD}b").as_ref(), "ab");
        assert_eq!(sanitize("\u{2060}join\u{2063}ers").as_ref(), "joiners");
    }

    #[test]
    fn the_joiners_emoji_and_persian_need_are_kept() {
        // Family emoji: woman, ZWJ, girl. Stripping the joiner splits it.
        let family = "\u{1F469}\u{200D}\u{1F467}";
        assert_eq!(sanitize(family).as_ref(), family);
        // Persian "mikhanam": ZWNJ keeps the prefix apart from the stem.
        let persian = "\u{0645}\u{06CC}\u{200C}\u{062E}\u{0648}\u{0627}\u{0646}\u{0645}";
        assert_eq!(sanitize(persian).as_ref(), persian);
    }

    #[test]
    fn a_host_is_read_past_the_port_and_the_trailing_dot() {
        assert_eq!(
            url_host("https://Example.COM:8443/path?q=1").as_deref(),
            Some("example.com")
        );
        assert_eq!(
            url_host("http://www.example.com./x").as_deref(),
            Some("www.example.com")
        );
        // The fragment can carry anything; the host is what comes before it.
        assert_eq!(
            url_host("https://example.com#@evil.example").as_deref(),
            Some("example.com")
        );
    }

    #[test]
    fn addresses_that_do_not_name_a_plain_host_are_refused() {
        // Another scheme has no web host to print.
        assert_eq!(url_host("card://1234"), None);
        // User info hides the host a browser would open.
        assert_eq!(url_host("https://example.com@evil.example/x"), None);
        // Whitespace, controls and backslashes can change the parse.
        assert_eq!(url_host("https://exa mple.com"), None);
        assert_eq!(url_host(r"https://example.com\@evil.example"), None);
        assert_eq!(url_host("https://exam\u{0000}ple.com"), None);
        assert_eq!(url_host("example.com"), None);
        assert_eq!(url_host(""), None);
    }

    #[test]
    fn ordinary_text_and_line_breaks_are_untouched() {
        assert!(matches!(sanitize("Ada Lovelace, @ada"), Cow::Borrowed(_)));
        // Newlines are controls, not format characters: a body keeps its lines.
        assert_eq!(sanitize("one\ntwo\tthree").as_ref(), "one\ntwo\tthree");
    }
}
