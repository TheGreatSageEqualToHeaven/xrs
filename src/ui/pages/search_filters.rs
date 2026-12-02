//! The two narrowings x-web puts above the discovery column, and the advanced
//! search form behind the search box overflow menu.
//!
//! The filters live in a global so the search page and the discovery column
//! agree on them: the column draws the radios and sets the state, and the page
//! refetches `SearchTimeline` with the operators they add. The advanced form is
//! a pure query builder, so its operator syntax is tested without a window.

use gpui::{App, Global};

/// The quote around an exact phrase, kept out of the format strings.
const QUOTE: char = '"';

/// Which accounts a search covers (x-web People group).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PeopleFilter {
    #[default]
    Anyone,
    Following,
}

/// Which places a search covers (x-web Location group).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LocationFilter {
    #[default]
    Anywhere,
    Near,
}

/// The search filters in force: x-web People and Location groups.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SearchFilters {
    pub people: PeopleFilter,
    pub location: LocationFilter,
}

impl SearchFilters {
    /// Whether either group narrows the query.
    pub fn is_active(self) -> bool {
        self != Self::default()
    }

    /// The operators X appends to the raw query for these filters.
    pub fn suffix(self) -> &'static str {
        match (self.people, self.location) {
            (PeopleFilter::Anyone, LocationFilter::Anywhere) => "",
            (PeopleFilter::Following, LocationFilter::Anywhere) => " filter:follows",
            (PeopleFilter::Anyone, LocationFilter::Near) => " near:me",
            (PeopleFilter::Following, LocationFilter::Near) => " filter:follows near:me",
        }
    }

    /// `query` with the filter operators applied.
    ///
    /// An unfiltered search, or an empty query, comes back unchanged, so the
    /// page can always send the result as the timeline raw query.
    pub fn apply(self, query: &str) -> String {
        let query = query.trim();
        if !self.is_active() || query.is_empty() {
            return query.to_owned();
        }
        format!("{query}{}", self.suffix())
    }
}

/// The query flags x-web copies its filter state into on a search URL
/// (`/search?q=...&pf=on&lf=on`): its URL builder in the served bundle maps
/// the People switch to `pf` and the Location switch to `lf`, and drops the
/// flag while the group sits at its default (r17js-06.js).
pub const PEOPLE_PARAM: &str = "pf";
pub const LOCATION_PARAM: &str = "lf";

/// The value x-web writes for a filter that is switched on.
const ON: &str = "on";

impl SearchFilters {
    /// The `pf`/`lf` flags these filters put on a search URL, in x-web's
    /// order, leaving out a group at its default.
    pub fn url_params(self) -> Vec<(&'static str, &'static str)> {
        let mut params = Vec::new();
        if self.people == PeopleFilter::Following {
            params.push((PEOPLE_PARAM, ON));
        }
        if self.location == LocationFilter::Near {
            params.push((LOCATION_PARAM, ON));
        }
        params
    }

    /// The same flags as a query string (`pf=on&lf=on`), empty when neither
    /// group narrows the search.
    ///
    /// The app has no address bar yet, so only the deep-link tests read this
    /// string; it is the encoding x-web puts on the page's URL.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the URL form waits for an address bar; the deep-link tests pin it"
        )
    )]
    pub fn url_query(self) -> String {
        self.url_params()
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("&")
    }

    /// Reads the `pf`/`lf` flags out of a URL's query string, the shape a
    /// deep link or a pasted x.com search URL carries. A missing or non-`on`
    /// value leaves that group at its default, as x-web does.
    pub fn from_url_query(query: &str) -> Self {
        let mut filters = Self::default();
        for pair in query.split('&') {
            let Some((name, value)) = pair.split_once('=') else {
                continue;
            };
            if value != ON {
                continue;
            }
            match name {
                PEOPLE_PARAM => filters.people = PeopleFilter::Following,
                LOCATION_PARAM => filters.location = LocationFilter::Near,
                _ => {}
            }
        }
        filters
    }
}

/// The filters the search page and the discovery column share.
pub struct SearchFiltersHandle(SearchFilters);

impl Global for SearchFiltersHandle {}

/// The search filters currently in force.
pub fn filters(cx: &App) -> SearchFilters {
    cx.try_global::<SearchFiltersHandle>()
        .map_or(SearchFilters::default(), |handle| handle.0)
}

/// Replaces the search filters; the search page refetches when they change.
pub fn set_filters(cx: &mut App, filters: SearchFilters) {
    cx.set_global(SearchFiltersHandle(filters));
}

/// Filters a navigation is about to apply: a deep link's `pf`/`lf` flags,
/// held until the discovery column sees the search route, because entering
/// search otherwise resets the filters to x-web's fresh-URL defaults.
pub struct RequestedSearchFilters(Option<SearchFilters>);

impl Global for RequestedSearchFilters {}

/// Asks the next search navigation to start with `filters` (a deep link's
/// flags). The column consumes it when the search route arrives.
pub fn request_filters(cx: &mut App, filters: SearchFilters) {
    cx.set_global(RequestedSearchFilters(Some(filters)));
}

/// The filters a deep link asked for, if one is waiting.
pub fn take_requested(cx: &mut App) -> Option<SearchFilters> {
    let requested = cx.try_global::<RequestedSearchFilters>()?.0;
    if requested.is_some() {
        cx.set_global(RequestedSearchFilters(None));
    }
    requested
}

/// Bumped whenever something asks for the advanced search form.
pub struct AdvancedSearchRequest(u64);

impl Global for AdvancedSearchRequest {}

/// Asks the search page to open its advanced search form.
pub fn request_advanced_search(cx: &mut App) {
    let next = advanced_search_requests(cx).wrapping_add(1);
    cx.set_global(AdvancedSearchRequest(next));
}

/// How many advanced search requests have been made; the page opens the form
/// when this grows, so a request is never lost while the page is not mounted.
pub fn advanced_search_requests(cx: &App) -> u64 {
    cx.try_global::<AdvancedSearchRequest>()
        .map_or(0, |request| request.0)
}

/// Every field of x-web advanced search form.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdvancedSearch {
    pub all: String,
    pub exact: String,
    pub any: String,
    pub none: String,
    /// The hashtags field: one or more tags, with or without the `#`.
    pub hashtags: String,
    /// A language code (`en`, `de`, ...); empty means any language.
    pub language: String,
    pub from: String,
    pub to: String,
    pub mentioning: String,
    pub min_replies: String,
    pub min_likes: String,
    pub min_reposts: String,
    pub since: String,
    pub until: String,
}

impl AdvancedSearch {
    /// The query these fields describe, in X operator syntax.
    ///
    /// Text fields are trimmed, the phrase is quoted, the two lists become an
    /// OR group and negations, and empty or malformed fields contribute
    /// nothing, so an untouched form yields an empty query.
    pub fn query(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        let all = self.all.trim();
        if !all.is_empty() {
            parts.push(all.to_owned());
        }
        let exact = self.exact.trim().trim_matches(QUOTE).trim();
        if !exact.is_empty() {
            parts.push(format!("{QUOTE}{exact}{QUOTE}"));
        }
        let any = words(&self.any);
        if !any.is_empty() {
            parts.push(format!("({})", any.join(" OR ")));
        }
        let none = words(&self.none);
        if !none.is_empty() {
            let negated: Vec<String> = none.iter().map(|word| format!("-{word}")).collect();
            parts.push(negated.join(" "));
        }
        let hashtags = words(&self.hashtags);
        if !hashtags.is_empty() {
            let tagged: Vec<String> = hashtags
                .iter()
                .map(|tag| format!("#{}", tag.trim_start_matches('#')))
                .collect();
            parts.push(tagged.join(" "));
        }
        let from = account(&self.from);
        if !from.is_empty() {
            parts.push(format!("from:{from}"));
        }
        let to = account(&self.to);
        if !to.is_empty() {
            parts.push(format!("to:{to}"));
        }
        let mentioning = account(&self.mentioning);
        if !mentioning.is_empty() {
            parts.push(format!("@{mentioning}"));
        }
        for (value, operator) in [
            (&self.min_replies, "min_replies:"),
            (&self.min_likes, "min_faves:"),
            (&self.min_reposts, "min_retweets:"),
        ] {
            let count = digits(value);
            if !count.is_empty() {
                parts.push(format!("{operator}{count}"));
            }
        }
        let since = date(&self.since);
        if !since.is_empty() {
            parts.push(format!("since:{since}"));
        }
        let until = date(&self.until);
        if !until.is_empty() {
            parts.push(format!("until:{until}"));
        }
        let language = self.language.trim();
        if !language.is_empty() && language != "Any language" && language != "any" {
            parts.push(format!("lang:{language}"));
        }
        parts.join(" ")
    }
}

/// The words of a comma- or space-separated list, in the order typed.
fn words(value: &str) -> Vec<&str> {
    value
        .split([',', ' '])
        .map(str::trim)
        .filter(|word| !word.is_empty())
        .collect()
}

/// One account handle: the first entry of the field without a leading at-sign.
fn account(value: &str) -> &str {
    value
        .split([',', ' '])
        .find(|token| !token.trim().is_empty())
        .map_or("", |token| token.trim().trim_start_matches('@'))
}

/// The digits of a minimum-count field, so a stray word cannot break the query.
fn digits(value: &str) -> String {
    value.chars().filter(char::is_ascii_digit).collect()
}

/// A `YYYY-MM-DD` date, or empty when the field is not one.
fn date(value: &str) -> &str {
    let value = value.trim();
    let shaped = value.len() == 10
        && value.chars().enumerate().all(|(ix, ch)| {
            if ix == 4 || ix == 7 {
                ch == '-'
            } else {
                ch.is_ascii_digit()
            }
        });
    if shaped { value } else { "" }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Percent-encodes a query value the way x-web's `q=` does (every byte
    /// outside the unreserved set becomes %XX; a space is %20, not +).
    fn url_encode(value: &str) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        for byte in value.bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
                out.push(char::from(byte));
            } else {
                let _ = write!(out, "%{byte:02X}");
            }
        }
        out
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one table row per form field, then the whole form"
    )]
    fn every_advanced_field_round_trips_through_the_url() {
        // One row per field: the form value, and the operator fragment it must
        // contribute to the query.
        let cases: [(&str, AdvancedSearch, &str); 14] = [
            (
                "all",
                AdvancedSearch {
                    all: String::from("rust"),
                    ..AdvancedSearch::default()
                },
                "rust",
            ),
            (
                "exact",
                AdvancedSearch {
                    exact: String::from("memory safety"),
                    ..AdvancedSearch::default()
                },
                "\"memory safety\"",
            ),
            (
                "any",
                AdvancedSearch {
                    any: String::from("gpui, tokio"),
                    ..AdvancedSearch::default()
                },
                "(gpui OR tokio)",
            ),
            (
                "none",
                AdvancedSearch {
                    none: String::from("game"),
                    ..AdvancedSearch::default()
                },
                "-game",
            ),
            (
                "hashtags",
                AdvancedSearch {
                    hashtags: String::from("rustlang"),
                    ..AdvancedSearch::default()
                },
                "#rustlang",
            ),
            (
                "from",
                AdvancedSearch {
                    from: String::from("@ada"),
                    ..AdvancedSearch::default()
                },
                "from:ada",
            ),
            (
                "to",
                AdvancedSearch {
                    to: String::from("grace"),
                    ..AdvancedSearch::default()
                },
                "to:grace",
            ),
            (
                "mentioning",
                AdvancedSearch {
                    mentioning: String::from("@rustlang"),
                    ..AdvancedSearch::default()
                },
                "@rustlang",
            ),
            (
                "min_replies",
                AdvancedSearch {
                    min_replies: String::from("5"),
                    ..AdvancedSearch::default()
                },
                "min_replies:5",
            ),
            (
                "min_likes",
                AdvancedSearch {
                    min_likes: String::from("10"),
                    ..AdvancedSearch::default()
                },
                "min_faves:10",
            ),
            (
                "min_reposts",
                AdvancedSearch {
                    min_reposts: String::from("2"),
                    ..AdvancedSearch::default()
                },
                "min_retweets:2",
            ),
            (
                "since",
                AdvancedSearch {
                    since: String::from("2026-01-01"),
                    ..AdvancedSearch::default()
                },
                "since:2026-01-01",
            ),
            (
                "until",
                AdvancedSearch {
                    until: String::from("2026-12-01"),
                    ..AdvancedSearch::default()
                },
                "until:2026-12-01",
            ),
            (
                "language",
                AdvancedSearch {
                    language: String::from("de"),
                    ..AdvancedSearch::default()
                },
                "lang:de",
            ),
        ];
        for (field, form, fragment) in cases {
            let query = form.query();
            assert!(
                query.contains(fragment),
                "{field}: {fragment:?} missing from {query:?}"
            );
            // The URL x-web carries the results on, decoded back by the deep
            // link parser: the query survives byte for byte.
            let url = format!(
                "https://x.com/search?q={}&src=advanced_search",
                url_encode(&query)
            );
            assert_eq!(
                crate::shell::deep_link::route_from_arg(&url),
                Some(crate::ui::nav::Route::Search(query.clone())),
                "{field}"
            );
        }
        // Every field at once still round-trips as one query.
        let full = AdvancedSearch {
            all: String::from("rust"),
            exact: String::from("memory safety"),
            any: String::from("gpui tokio"),
            none: String::from("game"),
            hashtags: String::from("#rustlang"),
            language: String::from("en"),
            from: String::from("ada"),
            to: String::from("grace"),
            mentioning: String::from("rustlang"),
            min_replies: String::from("5"),
            min_likes: String::from("10"),
            min_reposts: String::from("2"),
            since: String::from("2026-01-01"),
            until: String::from("2026-12-01"),
        };
        let query = full.query();
        let url = format!("https://x.com/search?q={}", url_encode(&query));
        assert_eq!(
            crate::shell::deep_link::route_from_arg(&url),
            Some(crate::ui::nav::Route::Search(query))
        );
    }

    #[test]
    fn the_hashtags_field_adds_every_tag_with_its_hash() {
        let form = AdvancedSearch {
            hashtags: String::from("ThrowbackThursday #rust, gpui"),
            ..AdvancedSearch::default()
        };
        assert_eq!(form.query(), "#ThrowbackThursday #rust #gpui");
    }

    #[test]
    fn the_language_field_adds_a_lang_operator() {
        let form = AdvancedSearch {
            language: String::from(" de "),
            ..AdvancedSearch::default()
        };
        assert_eq!(form.query(), "lang:de");
        let any = AdvancedSearch {
            language: String::from("Any language"),
            ..AdvancedSearch::default()
        };
        assert_eq!(any.query(), "", "the default choice adds nothing");
        let code_any = AdvancedSearch {
            language: String::from("any"),
            ..AdvancedSearch::default()
        };
        assert_eq!(code_any.query(), "", "the picker's any code adds nothing");
    }

    #[test]
    fn every_advanced_field_composes_x_operator_syntax() {
        let form = AdvancedSearch {
            all: String::from("what's happening"),
            exact: String::from("happy hour"),
            any: String::from("cats dogs"),
            none: String::from("spam ads"),
            hashtags: String::from("#rust"),
            from: String::from("@X"),
            to: String::from("@Y"),
            mentioning: String::from("@SFBART"),
            min_replies: String::from("280"),
            min_likes: String::from("10"),
            min_reposts: String::from("5"),
            since: String::from("2026-01-01"),
            until: String::from("2026-12-31"),
            language: String::from("en"),
        };
        assert_eq!(
            form.query(),
            "what's happening \"happy hour\" (cats OR dogs) -spam -ads #rust from:X to:Y @SFBART min_replies:280 min_faves:10 min_retweets:5 since:2026-01-01 until:2026-12-31 lang:en"
        );
    }

    #[test]
    fn an_unfiltered_search_keeps_the_query() {
        let filters = SearchFilters::default();
        assert!(!filters.is_active());
        assert_eq!(filters.apply("  #rust  "), "#rust");
    }

    #[test]
    fn the_url_flags_carry_the_two_groups() {
        let following = SearchFilters {
            people: PeopleFilter::Following,
            location: LocationFilter::Anywhere,
        };
        let near = SearchFilters {
            people: PeopleFilter::Anyone,
            location: LocationFilter::Near,
        };
        let both = SearchFilters {
            people: PeopleFilter::Following,
            location: LocationFilter::Near,
        };
        assert_eq!(
            SearchFilters::default().url_params(),
            Vec::<(&'static str, &'static str)>::new()
        );
        assert_eq!(SearchFilters::default().url_query(), "");
        assert_eq!(following.url_params(), vec![("pf", "on")]);
        assert_eq!(following.url_query(), "pf=on");
        assert_eq!(near.url_params(), vec![("lf", "on")]);
        assert_eq!(near.url_query(), "lf=on");
        assert_eq!(both.url_query(), "pf=on&lf=on");
    }

    #[test]
    fn the_url_flags_round_trip_through_a_query_string() {
        let both = SearchFilters {
            people: PeopleFilter::Following,
            location: LocationFilter::Near,
        };
        assert_eq!(SearchFilters::from_url_query(&both.url_query()), both);
        assert_eq!(SearchFilters::from_url_query(""), SearchFilters::default());
        // x-web drops a flag while its group sits at the default, so an
        // absent flag means the default even when the other is on.
        assert_eq!(
            SearchFilters::from_url_query("lf=on"),
            SearchFilters {
                people: PeopleFilter::Anyone,
                location: LocationFilter::Near,
            }
        );
        // A pasted URL's other parameters are ignored, and the flag needs
        // x-web's own value.
        assert_eq!(
            SearchFilters::from_url_query("q=cats&src=typed_query&f=top&pf=on"),
            SearchFilters {
                people: PeopleFilter::Following,
                location: LocationFilter::Anywhere,
            }
        );
        assert_eq!(
            SearchFilters::from_url_query("pf=1"),
            SearchFilters::default()
        );
    }

    #[test]
    fn a_selection_round_trips_through_the_search_url() {
        // Every People/Location choice: the query the results run on carries
        // its operators, and the URL's pf/lf flags decode back to the same
        // selection through the deep link parser the shell uses.
        let cases = [
            (PeopleFilter::Anyone, LocationFilter::Anywhere, "", ""),
            (
                PeopleFilter::Following,
                LocationFilter::Anywhere,
                " filter:follows",
                "pf=on",
            ),
            (
                PeopleFilter::Anyone,
                LocationFilter::Near,
                " near:me",
                "lf=on",
            ),
            (
                PeopleFilter::Following,
                LocationFilter::Near,
                " filter:follows near:me",
                "pf=on&lf=on",
            ),
        ];
        for (people, location, suffix, flags) in cases {
            let filters = SearchFilters { people, location };
            assert_eq!(filters.apply("rust"), format!("rust{suffix}"), "{flags:?}");
            let url = if flags.is_empty() {
                String::from("https://x.com/search?q=rust")
            } else {
                format!("https://x.com/search?q=rust&{flags}")
            };
            assert_eq!(
                crate::shell::deep_link::filters_from_arg(&url),
                Some(filters),
                "{url}"
            );
            // And one step further out: the query string alone, the shape a
            // pasted search URL carries.
            assert_eq!(SearchFilters::from_url_query(flags), filters, "{flags}");
        }
    }

    #[test]
    fn the_filters_add_x_operators() {
        let following = SearchFilters {
            people: PeopleFilter::Following,
            location: LocationFilter::Anywhere,
        };
        assert_eq!(following.apply("#rust"), "#rust filter:follows");
        let near = SearchFilters {
            people: PeopleFilter::Anyone,
            location: LocationFilter::Near,
        };
        assert_eq!(near.apply("#rust"), "#rust near:me");
        let both = SearchFilters {
            people: PeopleFilter::Following,
            location: LocationFilter::Near,
        };
        assert_eq!(both.apply("#rust"), "#rust filter:follows near:me");
        assert!(both.is_active());
    }

    #[test]
    fn an_empty_query_takes_no_operators() {
        let both = SearchFilters {
            people: PeopleFilter::Following,
            location: LocationFilter::Near,
        };
        assert_eq!(both.apply("   "), "");
    }

    #[test]
    fn an_empty_advanced_form_is_an_empty_query() {
        assert_eq!(AdvancedSearch::default().query(), "");
        let blank = AdvancedSearch {
            all: "  ".into(),
            ..Default::default()
        };
        assert_eq!(blank.query(), "");
    }

    #[test]
    fn the_word_fields_become_operators() {
        let form = AdvancedSearch {
            all: "rust gui".into(),
            exact: "native ui".into(),
            any: "gpui, zed".into(),
            none: "spam, ads".into(),
            ..Default::default()
        };
        assert_eq!(
            form.query(),
            "rust gui \"native ui\" (gpui OR zed) -spam -ads"
        );
    }

    #[test]
    fn the_account_fields_drop_at_signs_and_extra_entries() {
        let form = AdvancedSearch {
            from: "@ada".into(),
            to: " bob ".into(),
            mentioning: "@grace, @ada".into(),
            ..Default::default()
        };
        assert_eq!(form.query(), "from:ada to:bob @grace");
    }

    #[test]
    fn the_minimums_keep_their_digits() {
        let form = AdvancedSearch {
            min_replies: "10".into(),
            min_likes: " 5 likes".into(),
            min_reposts: "abc".into(),
            ..Default::default()
        };
        assert_eq!(form.query(), "min_replies:10 min_faves:5");
    }

    #[test]
    fn dates_must_look_like_dates() {
        let form = AdvancedSearch {
            since: "2026-11-01".into(),
            until: "someday".into(),
            ..Default::default()
        };
        assert_eq!(form.query(), "since:2026-11-01");
    }

    #[test]
    fn the_whole_form_composes_in_x_operator_order() {
        let form = AdvancedSearch {
            all: "client".into(),
            exact: "x11".into(),
            any: "gpui, zed".into(),
            none: "beta".into(),
            from: "xdev".into(),
            to: String::new(),
            mentioning: "ada".into(),
            min_replies: "3".into(),
            min_likes: "20".into(),
            min_reposts: "1".into(),
            since: "2026-01-01".into(),
            until: "2026-06-30".into(),
            ..AdvancedSearch::default()
        };
        let expected = [
            r#"client "x11" (gpui OR zed) -beta from:xdev @ada"#,
            "min_replies:3 min_faves:20 min_retweets:1 since:2026-01-01 until:2026-06-30",
        ]
        .join(" ");
        assert_eq!(form.query(), expected);
    }
}
