//! Unicode labels, keywords and tone variants from the offline x-web catalog.

use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

/// One base emoji and its optional five single-tone variants.
pub(crate) struct Emoji {
    pub category: usize,
    pub glyph: &'static str,
    pub label: &'static str,
    search: String,
    tones: [&'static str; 5],
}

impl Emoji {
    /// Displays the chosen variant only if this emoji supports that tone.
    pub fn variant(&self, tone: usize) -> &'static str {
        tone.checked_sub(1)
            .and_then(|index| self.tones.get(index).copied())
            .filter(|glyph| !glyph.is_empty())
            .unwrap_or(self.glyph)
    }

    /// Matches all the search words, or the base glyph itself.
    pub fn matches(&self, query: &str) -> bool {
        self.glyph == query
            || query
                .split_whitespace()
                .all(|word| self.search.contains(word))
    }
}

struct Catalog {
    entries: Vec<Emoji>,
    by_glyph: HashMap<&'static str, usize>,
}

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    let entries: Vec<_> = include_str!("emoji_catalog.tsv")
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let category = parts.next()?.parse().ok()?;
            let glyph = parts.next()?;
            let label = parts.next()?;
            let words = parts.next()?;
            let mut tones = parts.next()?.split(',');
            Some(Emoji {
                category,
                glyph,
                label,
                search: format!("{label} {words}").to_lowercase(),
                tones: std::array::from_fn(|_| tones.next().unwrap_or_default()),
            })
        })
        .collect();
    let mut by_glyph = HashMap::new();
    for (index, entry) in entries.iter().enumerate() {
        by_glyph.insert(entry.glyph, index);
        for &tone in &entry.tones {
            if !tone.is_empty() {
                by_glyph.insert(tone, index);
            }
        }
    }
    Catalog { entries, by_glyph }
});

/// All emoji in the saved category order.
pub(crate) fn entries() -> &'static [Emoji] {
    &CATALOG.entries
}

/// Resolves an emoji (including a tone) back to its base label.
pub(crate) fn get(glyph: &str) -> Option<&'static Emoji> {
    CATALOG
        .by_glyph
        .get(glyph)
        .and_then(|index| CATALOG.entries.get(*index))
}

// Probe the installed font rather than freezing the coverage of one Windows
// build. Only the picker consults this cache; pasted emoji are not changed.
static MISSING_SEGOE: LazyLock<HashSet<char>> = LazyLock::new(|| {
    let Some(root) = std::env::var_os("WINDIR") else {
        return HashSet::new();
    };
    let Ok(bytes) = std::fs::read(std::path::Path::new(&root).join("Fonts/seguiemj.ttf")) else {
        return HashSet::new();
    };
    let Ok(face) = ttf_parser::Face::parse(&bytes, 0) else {
        return HashSet::new();
    };
    CATALOG
        .by_glyph
        .keys()
        .flat_map(|glyph| glyph.chars())
        .filter(|&ch| !is_sequence_format(ch))
        .collect::<HashSet<_>>()
        .into_iter()
        .filter(|&ch| face.glyph_index(ch).is_none_or(|id| id.0 == 0))
        .collect()
});

fn is_sequence_format(ch: char) -> bool {
    matches!(
        ch,
        '\u{200d}' | '\u{fe0e}' | '\u{fe0f}' | '\u{e0020}'..='\u{e007f}'
    )
}

fn has_visible_glyphs(glyph: &str, mut has_char: impl FnMut(char) -> bool) -> bool {
    glyph
        .chars()
        .filter(|&ch| !is_sequence_format(ch))
        .all(&mut has_char)
}

/// Whether the local Windows emoji font has all the visible components.
/// A supported sequence might still render as multiple glyphs, not a ligature.
pub(crate) fn supported_on_device(glyph: &str) -> bool {
    has_visible_glyphs(glyph, |ch| !MISSING_SEGOE.contains(&ch))
}

#[cfg(test)]
mod tests {
    use super::{entries, get, has_visible_glyphs};

    #[test]
    fn the_catalog_orders_all_categories_and_keeps_keyword_and_tone_data() {
        assert_eq!(entries().len(), 1862);
        assert_eq!(entries().first().map(|emoji| emoji.glyph), Some("😀"));
        assert_eq!(entries().last().map(|emoji| emoji.category), Some(7));
        let thumb = get("👍🏿").expect("known variant");
        assert_eq!(thumb.glyph, "👍");
        assert_eq!(thumb.variant(5), "👍🏿");
        assert!(thumb.matches("+1"));
        let laptop = get("👩‍💻").expect("woman technologist");
        assert_eq!(laptop.variant(2), "👩🏼‍💻");
        assert!(laptop.matches("coder laptop"));
    }

    #[test]
    fn the_grid_filter_ignores_sequence_controls_but_not_missing_components() {
        let supports = |ch| "😀👩💻👍🏽🏴❤".contains(ch);
        assert!(has_visible_glyphs("😀", supports));
        assert!(has_visible_glyphs("👩‍💻", supports));
        assert!(has_visible_glyphs("👍🏽", supports));
        assert!(has_visible_glyphs("❤️", supports));
        assert!(has_visible_glyphs(
            "🏴\u{e0067}\u{e0062}\u{e007f}",
            supports
        ));
        assert!(!has_visible_glyphs("🫠", supports));
        assert!(!has_visible_glyphs("👍🏿", supports));
        assert!(!has_visible_glyphs("👩‍🦰", supports));
    }
}
