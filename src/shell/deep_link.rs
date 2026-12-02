//! x-web deep links: xrs.exe <url> opens the page the link names.
//!
//! Pure parsing: nothing here touches the network. Accepted hosts are x.com
//! and twitter.com (with or without www or mobile), and a bare path such as
//! /status/123 is accepted too, so a shell integration can pass either shape.
//! Unknown paths, other hosts and the login flow return None: the app then
//! opens its normal start page.

use crate::ui::nav::Route;

/// First segments that name a page rather than an account.
const RESERVED: [&str; 24] = [
    "home",
    "explore",
    "notifications",
    "messages",
    "bookmarks",
    "settings",
    "compose",
    "search",
    "i",
    "login",
    "signup",
    "tos",
    "privacy",
    "about",
    "download",
    "jobs",
    "help",
    "premium",
    "grok",
    "calls",
    "follow",
    "lists",
    "communities",
    "history",
];

/// The route a command-line argument names, if it is an x.com link or path.
///
/// A registered xrs: link arrives as `xrs:https://x.com/...` (or `xrs://x.com/...`);
/// the scheme prefix is stripped before the URL is parsed.
pub fn route_from_arg(arg: &str) -> Option<Route> {
    if let Some(route) = crate::toast::route_from_launch(arg) {
        return Some(route);
    }
    let trimmed = arg.trim();
    let trimmed = trimmed.strip_prefix("xrs:").unwrap_or(trimmed);
    let trimmed = trimmed.strip_prefix("//").unwrap_or(trimmed);
    let path = if trimmed.starts_with('/') {
        trimmed.to_owned()
    } else {
        split_host(trimmed)?
    };
    route_from_path(&path)
}

/// The tab a search link's `f=` parameter opens: x-web's own values are
/// `live` (Latest), `user` (People), `media` (Media) and `list` (Lists);
/// `top` and anything unknown leave the page on Top. The indices match the
/// search page's TABS (Top 0 … Lists 4).
pub fn search_tab_from_query(query: &str) -> Option<usize> {
    match query_param(query, "f")?.trim() {
        "live" => Some(1),
        "user" => Some(2),
        "media" => Some(3),
        "list" => Some(4),
        _ => None,
    }
}

/// The same mapping for a whole link, so the callers can hand a raw argument.
pub fn search_tab_from_arg(arg: &str) -> Option<usize> {
    let trimmed = arg.trim();
    let trimmed = trimmed.strip_prefix("xrs:").unwrap_or(trimmed);
    let trimmed = trimmed.strip_prefix("//").unwrap_or(trimmed);
    let path = if trimmed.starts_with('/') {
        trimmed.to_owned()
    } else {
        split_host(trimmed)?
    };
    let (path, query) = path.split_once('?').unwrap_or((&path, ""));
    (path.split('/').filter(|seg| !seg.is_empty()).eq(["search"]))
        .then(|| search_tab_from_query(query))
        .flatten()
}

/// The first argument that parses as a deep link, as written. A second launch
/// forwards this raw string to the running window.
pub fn raw_from_args<I: IntoIterator<Item = String>>(args: I) -> Option<String> {
    args.into_iter()
        .find(|arg| crate::protocol::argument_allowed(arg) && route_from_arg(arg).is_some())
}

/// The path and query after an x.com or twitter.com host.
fn split_host(arg: &str) -> Option<String> {
    let without_scheme = arg
        .strip_prefix("https://")
        .or_else(|| arg.strip_prefix("http://"))
        .unwrap_or(arg);
    let (host, rest) = match without_scheme.find('/') {
        Some(slash) => without_scheme.split_at(slash),
        None => (without_scheme, ""),
    };
    let host = host.split_once(':').map_or(host, |(name, _)| name);
    let host = host.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let host = host.strip_prefix("mobile.").unwrap_or(host);
    matches!(host, "x.com" | "twitter.com").then(|| rest.to_owned())
}

/// Maps a path (and its query) to a route.
fn route_from_path(path: &str) -> Option<Route> {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let path = path.split('#').next().unwrap_or(path);
    let segments: Vec<&str> = path.split('/').filter(|seg| !seg.is_empty()).collect();
    match segments.as_slice() {
        ["status", id] => numeric_id(id).map(Route::Post),
        [handle, "status", id] if is_handle(handle) => numeric_id(id).map(Route::Post),
        ["search"] => Some(crate::ui::nav::search_route(
            &query_param(query, "q")
                .map(|text| decode(&text))
                .unwrap_or_default(),
        )),
        ["i", "lists", id] => numeric_id(id).map(Route::List),
        // A Space has no page here: its room is handed to the web window.
        ["i", "spaces", id] => Some(Route::WebPage(format!(
            "{}/{id}",
            crate::shell::webview::SPACES_URL
        ))),
        ["i", "spaces"] => Some(Route::WebPage(crate::shell::webview::SPACES_URL.to_owned())),
        ["i", "communities", id] => numeric_id(id).map(Route::Community),
        ["i", "history"] => Some(Route::History),
        // x-web's people-discovery page: the bundle's route table maps
        // connect_people (and related_users) to /i/connect_people, which the
        // welcome module's "Let's go!" and the follow cards open.
        ["i", "connect_people"] => Some(Route::Follow),
        ["home"] => Some(Route::Home),
        ["explore"] => Some(Route::Explore),
        ["notifications"] => Some(Route::Notifications),
        // The legacy /messages path and x-web's own /i/chat link: X's chat
        // is handed to the web window, never drawn here.
        ["messages"] | ["i", "chat"] => {
            Some(Route::WebPage(crate::shell::webview::CHAT_URL.to_owned()))
        }
        ["bookmarks"] => Some(Route::Bookmarks),
        ["settings"] | ["settings", _] => Some(Route::Settings),
        ["compose"] | ["compose", "post"] => Some(Route::Compose {
            reply_to: None,
            quote: None,
        }),
        ["lists"] => Some(Route::Lists),
        ["communities"] => Some(Route::Communities),
        // Grok and Calls have no page here: the shell hands their x.com
        // URL to the signed-in webview. The rail's own links live under /i.
        ["grok"] | ["i", "grok"] => Some(Route::Grok),
        ["calls"] | ["i", "calls"] => Some(Route::Calls),
        // One conversation by its URL id: the two account ids joined by
        // a dash.
        ["i", "chat", conversation] if is_conversation_id(conversation) => Some(Route::WebPage(
            crate::shell::webview::conversation_url(conversation),
        )),
        ["premium"] => Some(Route::Premium),
        // x.com's profile photo views keep the profile path and open the
        // picture over it; the route is the profile, and the photo request
        // rides beside it (`photo_from_arg`).
        [handle, "photo" | "header_photo"] | [handle]
            if is_handle(handle) && !RESERVED.contains(handle) =>
        {
            Some(Route::Profile((*handle).to_owned()))
        }
        _ => None,
    }
}

/// The profile picture an x.com link opens: its account and whether the link
/// names the banner (`/<handle>/header_photo`) rather than the avatar
/// (`/<handle>/photo`).
pub fn photo_from_arg(arg: &str) -> Option<(String, bool)> {
    let trimmed = arg.trim();
    let trimmed = trimmed.strip_prefix("xrs:").unwrap_or(trimmed);
    let trimmed = trimmed.strip_prefix("//").unwrap_or(trimmed);
    let path = if trimmed.starts_with('/') {
        trimmed.to_owned()
    } else {
        split_host(trimmed)?
    };
    let (path, _) = path.split_once('?').unwrap_or((path.as_str(), ""));
    let path = path.split('#').next().unwrap_or(path);
    let segments: Vec<&str> = path.split('/').filter(|seg| !seg.is_empty()).collect();
    match segments.as_slice() {
        [handle, "photo"] if is_handle(handle) && !RESERVED.contains(handle) => {
            Some(((*handle).to_owned(), false))
        }
        [handle, "header_photo"] if is_handle(handle) && !RESERVED.contains(handle) => {
            Some(((*handle).to_owned(), true))
        }
        _ => None,
    }
}

#[cfg(test)]
mod photo_tests {
    use super::{photo_from_arg, route_from_arg};
    use crate::ui::nav::Route;

    #[test]
    fn a_profile_photo_link_opens_the_profile_and_names_the_picture() {
        assert_eq!(
            route_from_arg("https://x.com/ada/photo"),
            Some(Route::Profile(String::from("ada")))
        );
        assert_eq!(
            route_from_arg("https://x.com/ada/header_photo"),
            Some(Route::Profile(String::from("ada")))
        );
        assert_eq!(
            photo_from_arg("https://x.com/ada/photo"),
            Some((String::from("ada"), false))
        );
        assert_eq!(
            photo_from_arg("https://x.com/ada/header_photo"),
            Some((String::from("ada"), true))
        );
        assert_eq!(photo_from_arg("https://x.com/ada"), None);
        assert_eq!(photo_from_arg("https://x.com/home/photo"), None);
    }
}

/// A conversation id in x.com's chat URL: the two account ids joined by
/// a dash (a single id is also valid).
fn is_conversation_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A numeric post, list or community id.
fn numeric_id(id: &str) -> Option<String> {
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_digit())).then(|| id.to_owned())
}

/// X's handle shape: 1-15 letters, digits or underscores, with at least one
/// letter or underscore (a numeric path is an id, not an account).
fn is_handle(handle: &str) -> bool {
    let mut chars = handle.chars();
    let len = handle.chars().count();
    (1..=15).contains(&len)
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !handle.chars().all(|c| c.is_ascii_digit())
}

/// The search filters an x.com link asks for: the `pf`/`lf` flags x-web
/// puts on a filtered search URL (`/search?q=rust&pf=on&lf=on`).
///
/// `None` when the argument is not a search link at all, so a caller can tell
/// "a search without flags" from "not a search"; a search without the flags
/// answers the default filters.
pub fn filters_from_arg(arg: &str) -> Option<crate::ui::pages::search_filters::SearchFilters> {
    let rest = split_host(arg).or_else(|| {
        let trimmed = arg.trim();
        let trimmed = trimmed.strip_prefix("xrs:").unwrap_or(trimmed);
        let trimmed = trimmed.strip_prefix("//").unwrap_or(trimmed);
        trimmed.starts_with('/').then(|| trimmed.to_owned())
    })?;
    let (path, query) = rest.split_once('?').unwrap_or((rest.as_str(), ""));
    let path = path.split('#').next().unwrap_or(path);
    let segments: Vec<&str> = path.split('/').filter(|seg| !seg.is_empty()).collect();
    (segments.as_slice() == ["search"])
        .then(|| crate::ui::pages::search_filters::SearchFilters::from_url_query(query))
}

/// The raw value of a query parameter.
fn query_param(query: &str, name: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == name).then(|| value.to_owned())
    })
}

/// Percent-decodes a query value; + is a space in a query.
fn decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = |byte: u8| (byte as char).to_digit(16);
                let decoded = hex(bytes[index + 1])
                    .zip(hex(bytes[index + 2]))
                    .and_then(|(high, low)| u8::try_from(high * 16 + low).ok());
                if let Some(byte) = decoded {
                    out.push(byte);
                    index += 3;
                } else {
                    out.push(b'%');
                    index += 1;
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::{filters_from_arg, route_from_arg, search_tab_from_arg, search_tab_from_query};
    use crate::ui::nav::Route;
    use crate::ui::pages::search_filters::{LocationFilter, PeopleFilter, SearchFilters};

    #[test]
    fn search_links_decode_the_sigils_they_carry() {
        // x.com percent-encodes a hashtag's # and a cashtag's $ in q=.
        assert_eq!(
            route_from_arg("https://x.com/search?q=%23rust"),
            Some(Route::Search(String::from("#rust")))
        );
        assert_eq!(
            route_from_arg("https://x.com/search?q=%24TSLA"),
            Some(Route::Search(String::from("$TSLA")))
        );
        // The tab parameter still applies beside a sigil, and + is a space.
        assert_eq!(
            route_from_arg("https://x.com/search?q=%23rust+lang&f=live"),
            Some(Route::Search(String::from("#rust lang")))
        );
        assert_eq!(
            search_tab_from_arg("https://x.com/search?q=%24TSLA&f=live"),
            Some(1)
        );
        // A bare tag is not rewritten by the parser: the page keeps what the
        // link says.
        assert_eq!(
            route_from_arg("https://x.com/search?q=rust"),
            Some(Route::Search(String::from("rust")))
        );
    }

    #[test]
    fn a_search_links_f_parameter_picks_the_tab() {
        // x-web's own values: live, user, media, list (top is the default).
        assert_eq!(search_tab_from_query("q=rust&f=live"), Some(1));
        assert_eq!(search_tab_from_query("q=rust&f=user"), Some(2));
        assert_eq!(search_tab_from_query("q=rust&f=media"), Some(3));
        assert_eq!(search_tab_from_query("q=rust&f=list"), Some(4));
        // The order of the parameters does not matter.
        assert_eq!(
            search_tab_from_query("f=media&q=rust&src=typed_query"),
            Some(3)
        );
        // Top and unknown values leave the page where it opens.
        assert_eq!(search_tab_from_query("q=rust&f=top"), None);
        assert_eq!(search_tab_from_query("q=rust&f=people"), None);
        assert_eq!(search_tab_from_query("q=rust"), None);
        // Whole links, with and without the scheme.
        assert_eq!(
            search_tab_from_arg("https://x.com/search?q=rust&f=live"),
            Some(1)
        );
        assert_eq!(search_tab_from_arg("x.com/search?q=rust&f=list"), Some(4));
        assert_eq!(search_tab_from_arg("https://x.com/search?q=rust"), None);
        // A non-search path never carries a search tab.
        assert_eq!(search_tab_from_arg("https://x.com/home?f=live"), None);
    }

    #[test]
    fn a_handle_link_opens_the_profile() {
        assert_eq!(
            route_from_arg("https://x.com/ada"),
            Some(Route::Profile(String::from("ada")))
        );
        assert_eq!(
            route_from_arg("https://www.twitter.com/ada"),
            Some(Route::Profile(String::from("ada")))
        );
        assert_eq!(
            route_from_arg("/ada"),
            Some(Route::Profile(String::from("ada")))
        );
    }

    #[test]
    fn a_status_link_opens_the_post() {
        assert_eq!(
            route_from_arg("https://x.com/ada/status/1800000000000000000"),
            Some(Route::Post(String::from("1800000000000000000")))
        );
        assert_eq!(
            route_from_arg("https://x.com/status/42"),
            Some(Route::Post(String::from("42")))
        );
        assert_eq!(route_from_arg("https://x.com/ada/status/not-an-id"), None);
    }

    #[test]
    fn lists_and_communities_need_their_numeric_id() {
        assert_eq!(
            route_from_arg("https://x.com/i/lists/42"),
            Some(Route::List(String::from("42")))
        );
        assert_eq!(
            route_from_arg("https://x.com/i/communities/7"),
            Some(Route::Community(String::from("7")))
        );
        assert_eq!(route_from_arg("https://x.com/i/lists/rust"), None);
    }

    #[test]
    fn a_connect_people_link_opens_the_follow_page() {
        // The bundle's connect_people route: /i/connect_people, with or without
        // the creators filter x-web passes.
        assert_eq!(
            route_from_arg("https://x.com/i/connect_people"),
            Some(Route::Follow)
        );
        assert_eq!(
            route_from_arg("https://x.com/i/connect_people?is_creator_only=true&user_id=1"),
            Some(Route::Follow)
        );
        assert_eq!(route_from_arg("/i/connect_people"), Some(Route::Follow));
    }

    #[test]
    fn a_trend_link_searches_for_its_text() {
        // x-web's trend rows navigate to
        // /search?q=<trend>&src=trend_click&vertical=trends, percent-encoding
        // the '#' a hashtag trend starts with (live click at 1280: a hashtag
        // row went to q=%23hartzundherzlich and the pill read #hartzundherzlich).
        assert_eq!(
            route_from_arg(
                "https://x.com/search?q=%23hartzundherzlich&src=trend_click&vertical=trends"
            ),
            Some(Route::Search(String::from("#hartzundherzlich")))
        );
        assert_eq!(
            route_from_arg("https://x.com/search?q=gegenstands&src=trend_click&vertical=trends"),
            Some(Route::Search(String::from("gegenstands")))
        );
    }

    #[test]
    fn a_quoted_trend_query_keeps_its_quotes_and_spaces() {
        // A trend X opens as a quoted phrase encodes the quotes as %22 and the
        // spaces as %20; a hand-written link may use + for the space instead.
        assert_eq!(
            route_from_arg("https://x.com/search?q=%22deepseek%22%20V4.1&src=trend_click"),
            Some(Route::Search(String::from("\"deepseek\" V4.1")))
        );
        assert_eq!(
            route_from_arg("https://x.com/search?q=%22a+b%22"),
            Some(Route::Search(String::from("\"a b\"")))
        );
        // An escaped ampersand stays inside the query, and a typed plus sign
        // (%2B) is a plus, not a space.
        assert_eq!(
            route_from_arg("https://x.com/search?q=%22a%26b%22&f=top"),
            Some(Route::Search(String::from("\"a&b\"")))
        );
        assert_eq!(
            route_from_arg("https://x.com/search?q=C%2B%2B"),
            Some(Route::Search(String::from("C++")))
        );
    }

    #[test]
    fn a_trend_opens_the_query_it_carries_not_its_label() {
        // The Explore payload's query wins over the printed name: it is what
        // x-web's link searches for, quotes and operators intact.
        use crate::data::Trend;
        let quoted = Trend {
            name: String::from("DeepSeek"),
            query: Some(String::from("\"deepseek\" V4.1")),
            ..Trend::default()
        };
        assert_eq!(quoted.search_query(), "\"deepseek\" V4.1");
        let hashtag = Trend {
            name: String::from("#SampleTag"),
            ..Trend::default()
        };
        assert_eq!(hashtag.search_query(), "#SampleTag");
    }

    #[test]
    fn a_search_link_carries_x_web_filter_flags() {
        let both = SearchFilters {
            people: PeopleFilter::Following,
            location: LocationFilter::Near,
        };
        assert_eq!(
            filters_from_arg("https://x.com/search?q=rust&src=typed_query&f=top&pf=on&lf=on"),
            Some(both)
        );
        assert_eq!(
            filters_from_arg("https://x.com/search?q=rust&pf=on"),
            Some(SearchFilters {
                people: PeopleFilter::Following,
                location: LocationFilter::Anywhere,
            })
        );
        assert_eq!(
            filters_from_arg("/search?lf=on"),
            Some(SearchFilters {
                people: PeopleFilter::Anyone,
                location: LocationFilter::Near,
            })
        );
        // A plain search link is a search with no flags.
        assert_eq!(
            filters_from_arg("https://x.com/search?q=rust"),
            Some(SearchFilters::default())
        );
        // Anything else is not a search link.
        assert_eq!(filters_from_arg("https://x.com/ada"), None);
        assert_eq!(filters_from_arg("https://x.com/search/ada"), None);
    }

    #[test]
    fn search_decodes_its_query() {
        assert_eq!(
            route_from_arg("https://x.com/search?q=rust%20lang"),
            Some(Route::Search(String::from("rust lang")))
        );
        assert_eq!(
            route_from_arg("https://x.com/search?f=live&q=gpui+apps"),
            Some(Route::Search(String::from("gpui apps")))
        );
        // No q: x-web draws Explore there, so the link lands on that page
        // rather than an empty results page (nav::search_route).
        assert_eq!(route_from_arg("https://x.com/search"), Some(Route::Explore));
    }

    #[test]
    fn the_destination_links_map_to_their_pages() {
        for (url, route) in [
            ("https://x.com/home", Route::Home),
            ("https://x.com/explore", Route::Explore),
            ("https://x.com/notifications", Route::Notifications),
            (
                "https://x.com/messages",
                Route::WebPage(crate::shell::webview::CHAT_URL.to_owned()),
            ),
            ("https://x.com/bookmarks", Route::Bookmarks),
            ("https://x.com/settings", Route::Settings),
            ("https://x.com/lists", Route::Lists),
            ("https://x.com/communities", Route::Communities),
            ("https://x.com/i/history", Route::History),
            (
                "https://x.com/compose/post",
                Route::Compose {
                    reply_to: None,
                    quote: None,
                },
            ),
        ] {
            assert_eq!(route_from_arg(url), Some(route), "{url}");
        }
    }

    #[test]
    fn grok_calls_and_premium_links_reach_the_shell() {
        // These three routes are handled by the shell rather than a page
        // (the signed-in webview), so the link has to parse like any other
        // destination. The rail's own links live under /i.
        assert_eq!(route_from_arg("https://x.com/grok"), Some(Route::Grok));
        assert_eq!(route_from_arg("https://x.com/i/grok"), Some(Route::Grok));
        assert_eq!(route_from_arg("https://x.com/calls"), Some(Route::Calls));
        assert_eq!(route_from_arg("https://x.com/i/calls"), Some(Route::Calls));
        assert_eq!(
            route_from_arg("https://x.com/premium"),
            Some(Route::Premium)
        );
    }

    #[test]
    fn chat_links_open_the_inbox_and_one_conversation_in_the_web_window() {
        let chat = || Route::WebPage(crate::shell::webview::CHAT_URL.to_owned());
        // x-web's own chat link is /i/chat; the legacy /messages path still
        // works, and both name X's chat page for the web window.
        assert_eq!(route_from_arg("https://x.com/i/chat"), Some(chat()));
        assert_eq!(route_from_arg("https://x.com/messages"), Some(chat()));
        // A conversation names its URL id: the two account ids joined by a
        // dash, which is the page x.com's own route uses.
        assert_eq!(
            route_from_arg("https://x.com/i/chat/1000000000000000001-9000000000000000001"),
            Some(Route::WebPage(String::from(
                "https://x.com/i/chat/1000000000000000001-9000000000000000001"
            )))
        );
        assert_eq!(
            route_from_arg("https://x.com/i/chat/42"),
            Some(Route::WebPage(String::from("https://x.com/i/chat/42")))
        );
        // An id with a slash in it is not a conversation id.
        assert_eq!(route_from_arg("https://x.com/i/chat/42/extra"), None);
        assert_eq!(route_from_arg("https://x.com/i/chat/"), Some(chat()));
    }

    #[test]
    fn an_xrs_scheme_link_opens_the_same_page() {
        assert_eq!(
            route_from_arg("xrs:https://x.com/ada"),
            Some(Route::Profile(String::from("ada")))
        );
        assert_eq!(
            route_from_arg("xrs://x.com/ada/status/42"),
            Some(Route::Post(String::from("42")))
        );
        assert_eq!(route_from_arg("xrs:https://example.com/ada"), None);
    }

    #[test]
    fn other_hosts_and_paths_are_left_to_the_default_start() {
        assert_eq!(route_from_arg("https://example.com/ada"), None);
        assert_eq!(route_from_arg("https://x.com/i/flow/login"), None);
        assert_eq!(route_from_arg("https://x.com/"), None);
        assert_eq!(route_from_arg("https://x.com/123"), None);
        assert_eq!(route_from_arg("ada"), None);
    }
}
