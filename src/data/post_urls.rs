//! Offline port of the URL extractor in the saved twitter-text bundle
//! (vendor.4f2a6192272d3930a.js, module 360886).

use std::{ops::Range, sync::LazyLock};

use regex::Regex;

const SCHEME: &str = "https://";
const MAX_URL: usize = 4096;
const MAX_TCO_SLUG: usize = 40;
const LATIN_ACCENTS: &str = r"\u{c0}-\u{d6}\u{d8}-\u{f6}\u{f8}-\u{ff}\u{100}-\u{24f}\u{253}\u{254}\u{256}\u{257}\u{259}\u{25b}\u{263}\u{268}\u{26f}\u{272}\u{289}\u{28b}\u{2bb}\u{300}-\u{36f}\u{1e00}-\u{1eff}";
const QUERY: &str = r"\?[a-z0-9!?*'@();:&=+$/%#\[\]\-_.,~|]*[a-z0-9\-_&=#/]";

// TLD lookahead is applied after matching because Rust regexes do not
// support lookaround. Keep the alternatives in the bundle's order.
fn tld() -> String {
    let names = include_str!("post-url-tlds.pattern").trim();
    format!(r"(?:{names}|xn--[-0-9a-z]+)")
}

#[expect(clippy::expect_used, reason = "pure tests compile the bundled pattern")]
fn compile(pattern: &str) -> Regex {
    Regex::new(pattern).expect("twitter-text URL pattern")
}

static URL: LazyLock<Regex> = LazyLock::new(|| {
    let edge = r"[^!'#%&()*+,\\./:;<=>?@\[\]\^_{|}~$\-\x09-\x0d\x20\x85\xa0\u{1680}\u{180e}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{fffe}\u{ffff}\u{202a}-\u{202e}\u{061c}\u{200e}\u{200f}\u{2066}-\u{2069}]";
    let subdomain = format!(r"(?:{edge}(?:{edge}|[_-])*)?{edge}\.");
    let domain = format!(r"(?:{edge}(?:{edge}|-)*)?{edge}\.");
    let path_char =
        format!(r"[a-z{LATIN_ACCENTS}\u{{400}}-\u{{4ff}}0-9!*';:=+,.$/%#\[\]\-\u{{2013}}_~@|&]");
    let parens = format!(r"\((?:{path_char}+|{path_char}*\({path_char}+\){path_char}*)\)");
    let path_end = format!(r"[+\-a-z{LATIN_ACCENTS}\u{{400}}-\u{{4ff}}0-9=_#/]");
    compile(&format!(
        r"(?i)(?P<scheme>https?://)?(?P<host>(?:{subdomain})*{domain}{tld})(?::[0-9]+)?(?P<path>/(?:(?:{path_char}*(?:{parens}{path_char}*)*(?:{path_end}|{parens}))|(?:@{path_char}+/))?)?(?:{QUERY})?",
        tld = tld(),
    ))
});

static BARE: LazyLock<Regex> =
    LazyLock::new(|| compile(&format!(r"(?i)(?:[-a-z0-9{LATIN_ACCENTS}]+\.)+{}", tld())));

static TCO: LazyLock<Regex> =
    LazyLock::new(|| compile(&format!(r"(?i)^https?://t\.co/([a-z0-9]+)(?:{QUERY})?")));

/// Collects URL locations in source order. Ranges are UTF-8 byte offsets
/// even though the wire length limit is measured using JS's UTF-16 units.
pub(crate) fn ranges(text: &str) -> Vec<Range<usize>> {
    if !text.contains('.') {
        return Vec::new();
    }
    let mut result = Vec::new();
    let mut offset = 0;
    while let Some(capture) = URL.captures_at(text, offset) {
        let (Some(span), Some(host)) = (capture.get(0), capture.name("host")) else {
            break;
        };
        let scheme = capture.name("scheme");
        let previous = text[..span.start()].chars().next_back();
        if previous
            .is_some_and(|ch| ch.is_ascii_alphanumeric() || "@＠$#＃\u{fffe}\u{ffff}".contains(ch))
            || !tld_ends(&text[host.end()..])
        {
            // Unlike a regex with a preceding-char assertion, this broad
            // search can match inside a word. Retry after its first scalar.
            offset = span.start() + span.as_str().chars().next().map_or(1, char::len_utf8);
            continue;
        }
        offset = span.end();
        let scheme_len = scheme.map_or(SCHEME.len(), |value| value.len());
        if !valid_url(span.as_str(), host.as_str(), scheme_len) {
            continue;
        }
        if scheme.is_some() {
            if let Some(parts) = TCO.captures(span.as_str()) {
                if let (Some(short), Some(slug)) = (parts.get(0), parts.get(1))
                    && slug.len() <= MAX_TCO_SLUG
                {
                    result.push(span.start()..span.start() + short.end());
                }
            } else {
                result.push(span.range());
            }
        } else if !previous.is_some_and(|ch| "-_./".contains(ch)) {
            let first = result.len();
            for bare in bare_hosts(host.as_str()) {
                result.push(host.start() + bare.start..host.start() + bare.end);
            }
            // The bundle only extends the last bare domain when there is
            // a slash path; a plain port or query belongs to the prose.
            if capture.name("path").is_some()
                && let Some(last) = result.get_mut(first..).and_then(<[_]>::last_mut)
            {
                last.end = span.end();
            }
        }
    }
    result
}

fn tld_ends(tail: &str) -> bool {
    tail.chars()
        .next()
        .is_none_or(|next| !(next.is_ascii_alphanumeric() || "@+-".contains(next)))
}

fn bare_hosts(host: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    BARE.find_iter(host)
        .filter(move |bare| {
            tld_ends(&host[bare.end()..])
                && !bare
                    .as_str()
                    .rsplit_once('.')
                    .is_some_and(|(_, suffix)| suffix.eq_ignore_ascii_case("md"))
        })
        .map(|bare| bare.range())
}

fn valid_url(url: &str, host: &str, scheme_len: usize) -> bool {
    // twitter-text checks each label after Punycode, not using WHATWG URL
    // parsing (which would reject e.g. a port larger than 65535).
    if host.starts_with("xn--") && bare_hosts(host).next().is_none() {
        return false;
    }
    let mut host_len = 0;
    for label in host.split('.') {
        let len = if label.is_ascii() {
            label.len()
        } else {
            let Some(encoded) = idna::punycode::encode_str(label) else {
                return false;
            };
            encoded.len() + 4
        };
        if len == 0 || len > 63 {
            return false;
        }
        host_len += len + 1;
    }
    url.encode_utf16().count() - host.encode_utf16().count() + host_len - 1 + scheme_len <= MAX_URL
}
