//! The standard post budget from twitter-text v3 (not message or poll fields).
//!
//! The emoji matcher and TLD data are taken from the saved twitter-text build
//! (vendor.4f2a6192272d3930a.js, modules 161148 and 360886). The emoji
//! matcher uses Unicode scalars instead of the bundle's UTF-16 surrogate pairs.

use std::sync::LazyLock;

use icu_normalizer::ComposingNormalizer;
use regex::Regex;

/// Standard post length, in weighted units.
pub const MAX_POST_CHARS: usize = 280;

const URL_WEIGHT: usize = 23;
const DEFAULT_WEIGHT: usize = 2;

#[expect(
    clippy::expect_used,
    reason = "a pure test compiles the bundled pattern"
)]
static EMOJI: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(include_str!("post-emoji-weight.pattern").trim())
        .expect("twitter-text emoji pattern")
});

/// The post counter: NFC text, transformed URLs, emoji sequences, then v3
/// code-point weights. A joined emoji, flag or tone sequence counts once.
pub fn weighted_length(text: &str) -> usize {
    let text = ComposingNormalizer::new_nfc().normalize(text);
    let mut weight = 0;
    let mut start = 0;
    for url in super::post_urls::ranges(&text) {
        weight += text_weight(&text[start..url.start]) + URL_WEIGHT;
        start = url.end;
    }
    weight + text_weight(&text[start..])
}

fn text_weight(text: &str) -> usize {
    let mut weight = 0;
    let mut start = 0;
    for capture in EMOJI.captures_iter(text) {
        let Some(emoji) = capture.get(0) else {
            continue;
        };
        // The JS matcher uses negative lookahead for text presentation.
        if (capture.name("variation_0").is_some() || capture.name("variation_1").is_some())
            && !emoji.as_str().ends_with('\u{fe0f}')
            && text[emoji.end()..].starts_with('\u{fe0e}')
        {
            continue;
        }
        weight += scalar_weight(&text[start..emoji.start()]) + DEFAULT_WEIGHT;
        start = emoji.end();
    }
    weight + scalar_weight(&text[start..])
}

fn scalar_weight(text: &str) -> usize {
    text.chars()
        .map(|ch| match ch as u32 {
            0..=4351 | 8192..=8205 | 8208..=8223 | 8242..=8247 => 1,
            _ => DEFAULT_WEIGHT,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::{MAX_POST_CHARS, weighted_length};

    #[test]
    fn url_weights_match_the_saved_twitter_text_bundle() {
        let examples = [
            ("https://example.com", 23),
            ("EXAMPLE.COM", 23),
            ("www.example.com", 23),
            ("example.photography", 23),
            ("example.invalid", 15),
            ("https://localhost", 17),
            ("https://127.0.0.1", 17),
            ("notes.md", 8),
            ("https://notes.md", 23),
            ("(example.com), x.org.", 51),
            ("https://example.org/a/very/long/path?x=1", 23),
            ("https://en.wikipedia.org/wiki/Foo_(bar)", 23),
            ("https://example.com/test!!!", 26),
            ("https://example.com/a?key=value!!!", 26),
            ("https://example.com/a#", 23),
            ("https://example.com/#tag", 23),
            ("name@example.com", 16),
            ("@example.com", 12),
            ("#example.com", 12),
            ("$example.com", 12),
            ("/example.com", 12),
            ("-example.com", 12),
            ("abc_https://example.com", 27),
            ("abc/https://example.com", 27),
            ("http://example.com:78900", 23),
            ("example.com:78900", 29),
            ("example.com?a=1", 27),
            ("example.com/?a=1", 23),
            ("https://example.com/中文", 27),
            ("例え.中国", 9),
            ("https://例え.中国", 23),
            ("中文example.com", 27),
            ("中文example.com/path", 27),
            ("example.com.中文", 28),
            ("例.com.foo.com/path", 26),
            ("foo_bar.example.com/a", 27),
            ("https://foo_bar.example.com", 23),
            ("https://example.com+", 20),
            ("https://example.com@u.com", 25),
            ("https://t.co/abc123", 23),
            ("https://t.co/abc123/extra", 29),
            ("https://t.co/abc123?x=1!", 24),
            ("https://t.co/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", 54),
            ("t.co/abc123/extra", 23),
            ("https://t.co/a-b", 25),
            ("https://a.xn--p1ai/x", 23),
            ("example.com?q=1?x=2", 31),
            ("https://a.com、次", 27),
        ];
        for (text, expected) in examples {
            assert_eq!(weighted_length(text), expected, "{text}");
        }
    }

    #[test]
    fn cjk_and_emoji_use_two_units_but_latin_uses_one() {
        assert_eq!(weighted_length("a漢字🙂"), 7);
        assert_eq!(weighted_length("👩🏿‍💻 🇯🇵 1️⃣ 🧑🏻‍🤝‍🧑🏿"), 11);
        assert_eq!(weighted_length("♥ ♥️ é e\u{0301}"), 9);
        assert_eq!(weighted_length(&"漢".repeat(140)), MAX_POST_CHARS);
    }

    #[test]
    fn drafts_use_the_weight_not_the_number_of_input_characters() {
        use crate::data::ComposeDraft;

        let fitting = "漢".repeat(140);
        assert!(ComposeDraft::new(&fitting).can_publish(true));
        assert!(!ComposeDraft::new(&(fitting + "🙂")).can_publish(true));
        let raw_long_url = format!("https://example.com/{}", "a".repeat(300));
        assert!(ComposeDraft::new(&raw_long_url).can_publish(true));
    }
}
