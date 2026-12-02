//! x.com destinations xrs hands to the signed-in webview.
//!
//! Grok, Calls, Premium and Messages are x-web surfaces this client draws no
//! page for (X's chat is end-to-end encrypted and travels over a live
//! connection xrs cannot write to), so the routes all land here instead: the
//! x.com URL is opened in the signed-in `WebView2` window (the same helper
//! the report flows and post analytics use) and the page on screen stays
//! where it is.

use gpui::App;

use crate::ui::{nav::Route, theme::ThemeKind};

/// Where the helper leaves the page its window closed on; the app reads it
/// once, when the window goes, to know whether X's chat was what closed.
const LAST_PAGE_FILE: &str = "web-window-last-page";
const WEB_WINDOW_START_FAILURE: &str =
    "The x.com window could not start. Check WebView2 is installed and close any other xrs window.";
pub(crate) fn fixture_startup_page(theme: ThemeKind) -> Option<(&'static str, String)> {
    let aid = crate::dev_aid::value("XRS_WEBVIEW_FIXTURE_PAGE");
    let scheme = match theme {
        ThemeKind::Light => "light",
        ThemeKind::Dim | ThemeKind::Dark => "dark",
    };
    let theme_mode = night_mode(theme);
    let page = format!(
        "data:text/html,<meta charset=utf-8><title>Find Fixture</title><style>body{{font:24px sans-serif;color-scheme:{scheme};background:Canvas;color:CanvasText}}</style><body><script>window.__xrsFixtureTheme='{theme_mode}'</script><h1>WebView find fixture</h1><p>Searchable fixture text: amber river, violet mountain, silver meadow.</p><p>Repeated phrase: amber river. Repeated phrase: amber river.</p></body>"
    );
    fixture_page_allowed(&page, aid.as_deref()).then_some(("Find fixture", page))
}

/// x.com's Grok page, the rail's Grok link (dom/home.html, aria-label "Grok").
pub(crate) const GROK_URL: &str = "https://x.com/i/grok";

/// x.com's Calls page, the rail's Calls link (dom/home.html, its
/// `data-testid` is `AppTabBar_Calls_Link`).
pub(crate) const CALLS_URL: &str = "https://x.com/i/calls";

/// x.com's chat page, the rail's Chat link (dom/home.html, aria-label "Chat").
pub(crate) const CHAT_URL: &str = "https://x.com/i/chat";

/// x.com's Premium sign-up page, which the Premium entry opens in the webview.
pub(crate) const PREMIUM_URL: &str = "https://x.com/i/premium_sign_up";

/// x.com's page for writing a new direct message from a post.
pub(crate) const SEND_VIA_CHAT_URL: &str = "https://x.com/messages/compose";

/// The Grok page a profile is handed to: x.com's own "Profile Summary".
///
/// x-web's hover card opens the summary inside a Grok drawer, and the
/// standalone page that drawer links to takes the message in its `text`
/// query (the `load-grok` case in x.com's `main.js` builds
/// `/i/grok?text=…`). Passing the profile's URL is what the post analysis
/// does with a post's URL. x.com asks before it sends anything.
pub(crate) fn profile_summary_url(handle: &str) -> String {
    let page = format!("https://x.com/{handle}");
    format!("{GROK_URL}?text={}", encode_component(&page))
}

/// Percent-encodes a query value, keeping the unreserved characters as they
/// are.
fn encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                out.push('%');
                out.push(HEX[usize::from(byte >> 4)] as char);
                out.push(HEX[usize::from(byte & 0x0F)] as char);
            }
        }
    }
    out
}

/// x.com's Spaces rooms live under this path; the prefix also names the
/// hand-off in a toast.
pub(crate) const SPACES_URL: &str = "https://x.com/i/spaces";

/// x.com's Creator Studio, the page behind `g c` (checked live 1 Dec 2026:
/// it titles "Creator Studio / X"). Drafts and scheduled posts have no page
/// of their own on the web — the compose box's "Unsent posts" holds both —
/// and there is no top-articles index, so those chords stay inert.
pub(crate) const CREATOR_STUDIO_URL: &str = "https://x.com/i/jf/creators/studio";

/// Where a route xrs does not draw itself goes: the surface's name (for the
/// toast when the webview cannot open) and the x.com page it opens.
///
/// `None` for every route that is drawn here, so the shell can ask this
/// before it switches pages.
pub(crate) fn route_destination(route: &Route) -> Option<(&'static str, String)> {
    match route {
        Route::Grok => Some(("Grok", GROK_URL.to_owned())),
        Route::Calls => Some(("Calls", CALLS_URL.to_owned())),
        // Premium is not drawn either, but it is not a dead end: the entry
        // hands x.com's sign-up page to the signed-in webview, like the
        // Subscribe pill and post analytics do.
        Route::Premium => Some(("Premium", PREMIUM_URL.to_owned())),
        // Any other x.com page xrs does not draw itself (Messages, Spaces, a
        // creator tool page) names its URL and is handed over as it is.
        Route::WebPage(url) => Some((web_page_label(url), url.clone())),
        _ => None,
    }
}

/// Opens a tapped link: an x.com Space goes to the signed-in web window,
/// anything else to the browser as before.
pub(crate) fn open_link(url: &str, cx: &mut App) {
    if let Some(page) = space_page(url) {
        open(&page, "Spaces", cx);
        return;
    }
    crate::shell::open_external_url(cx, url);
}

/// The x.com Space a link names, if it names one: the room itself or the
/// spaces index.
pub(crate) fn space_page(url: &str) -> Option<String> {
    let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let (host, rest) = after_scheme.split_once('/')?;
    let host = host.split_once(':').map_or(host, |(name, _)| name);
    let host = host
        .trim_start_matches("www.")
        .trim_start_matches("mobile.");
    if host != "x.com" && host != "twitter.com" {
        return None;
    }
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    match segments.as_slice() {
        ["i", "spaces", id] if !id.is_empty() => Some(format!("{SPACES_URL}/{id}")),
        ["i", "spaces"] => Some(SPACES_URL.to_owned()),
        _ => None,
    }
}

/// The name a hand-off toast gives a page xrs does not draw.
fn web_page_label(url: &str) -> &'static str {
    if is_chat_page(url) {
        "Chat"
    } else if url.starts_with(SPACES_URL) {
        "Spaces"
    } else {
        "x.com"
    }
}

/// Whether `url` is X's chat: the inbox itself or one conversation on it.
pub(crate) fn is_chat_page(url: &str) -> bool {
    url == CHAT_URL || url.starts_with(&format!("{CHAT_URL}/"))
}

/// The web route for one conversation.
///
/// The GraphQL payload joins the two account ids with a colon, but x.com's
/// route uses a hyphen (`/i/chat/<id1>-<id2>`); the colon form renders "Page
/// not found". A single id passes through, and an id that already carries
/// the URL's hyphen keeps it.
pub(crate) fn conversation_url(conversation_id: &str) -> String {
    let joined = conversation_id.replace(':', "-");
    format!("{CHAT_URL}/{joined}")
}

/// Where the Report row sends a post: the post's own page on x.com.
///
/// x.com's report flow is not reachable by URL any more. x-web starts it from
/// its own menus with the reported item in React Router state
/// (`/i/safety/report_story_start` with `state.input.requested_variant`, read
/// from the served bundle), and the `report_story?reported_tweet_id=…` page the
/// round-1 hand-off used answers an HTTP error status (checked live,
/// 1 Dec 2026: the web window and a headless browser both land on x.com's "This
/// page isn't working right now"; the bare `_start` route bounces to Home).
/// The post's page carries x.com's own ⋯ menu, which opens the real flow in
/// two taps, so that is where the row lands.
pub(crate) fn report_post_url(handle: &str, post_id: &str) -> String {
    format!("https://x.com/{handle}/status/{post_id}")
}

/// x.com's edit history page for the latest version of a post.
pub(crate) fn edit_history_url(handle: &str, latest_version_id: &str) -> String {
    format!("https://x.com/{handle}/status/{latest_version_id}/history")
}

/// The x.com page a Settings row opens, when the row is an x.com account
/// setting this client does not handle itself.
///
/// The slugs are x.com's own row links, read from the live settings pages on
/// 1 Dec 2026 (headless dumps of the account, monetization, security,
/// privacy, notifications, sports, accessibility and about sections). The
/// settings xrs honours locally (theme, display, zoom, the accessibility
/// switches, desktop notifications, link handling) are absent: they stay on
/// the native pane. So are the rows x-web itself opens no link for, and the
/// two surfaces whose rows x.com renders inside one page (monetization,
/// sports) open that page.
pub(crate) fn settings_row_url(id: &str) -> Option<&'static str> {
    Some(match id {
        // Your account
        "settings-account-info" => "https://x.com/settings/your_twitter_data/account",
        "settings-password" => "https://x.com/settings/password",
        "settings-archive" => "https://x.com/settings/download_your_data",
        "settings-deactivate" => "https://x.com/settings/deactivate",
        // Monetization: x.com renders its rows inside the one section page.
        "settings-subscriptions" | "settings-payouts" | "settings-ads-revenue" => {
            "https://x.com/settings/monetization"
        }
        // Premium: x-web's own settings link, with its referring page.
        "settings-premium-plan" | "settings-premium-billing" => {
            "https://x.com/i/premium_sign_up?referring_page=settings"
        }
        // Security and account access
        "settings-security" => "https://x.com/settings/security",
        "settings-apps" => "https://x.com/settings/apps_and_sessions",
        "settings-connected" => "https://x.com/settings/connected_accounts",
        "settings-delegate" => "https://x.com/settings/delegate",
        // Privacy and safety: your X activity
        "settings-audience" => "https://x.com/settings/audience_and_tagging",
        "settings-your-posts" => "https://x.com/settings/your_tweets",
        "settings-content" => "https://x.com/settings/content_you_see",
        "settings-mute" => "https://x.com/settings/mute_and_block",
        "settings-chat" => "https://x.com/settings/direct_messages",
        "settings-spaces" => "https://x.com/settings/spaces",
        "settings-discoverability" => "https://x.com/settings/contacts",
        "settings-about-account" => "https://x.com/settings/about_your_account",
        // Privacy and safety: data sharing and personalization
        "settings-ads-preferences" => "https://x.com/settings/ads_preferences",
        "settings-cookie-preferences" => "https://x.com/settings/cookie_preferences",
        "settings-inferred-identity" => "https://x.com/settings/off_twitter_activity",
        "settings-business-partners" => {
            "https://x.com/settings/data_sharing_with_business_partners"
        }
        "settings-location-info" => "https://x.com/settings/location_information",
        "settings-grok-collaborators" => "https://x.com/settings/grok_settings",
        // Notifications
        "settings-notif-filters" => "https://x.com/settings/notifications/filters",
        "settings-notif-preferences" => "https://x.com/settings/notifications/preferences",
        // Sports: x.com renders its rows inside the one section page.
        "settings-sports-teams" | "settings-sports-leagues" => "https://x.com/settings/sports",
        // Help Center and the "learn more" links, which x-web opens as
        // outbound tabs: off-domain hosts go to the system browser.
        "settings-help-center" => "https://support.x.com/",
        "settings-privacy-center" => "https://privacy.x.com/",
        "settings-privacy-policy" => "https://x.com/en/privacy",
        "settings-contact" => "https://help.x.com/forms/privacy",
        "settings-release-notes" => "https://x.com/i/release_notes",
        "settings-ads-business" => {
            "https://business.x.com/advertising?ref=gl-tw-tw-twitter-advertise"
        }
        "settings-cookies" => "https://support.x.com/articles/20170514",
        "settings-imprint" => "https://legal.x.com/imprint.html",
        "settings-mstv" => "https://help.x.com/de/using-twitter/twitter-timeline",
        "settings-privacy" => "https://x.com/privacy",
        "settings-terms" => "https://x.com/tos",
        "settings-about" => "https://about.x.com",
        "settings-accessibility" | "settings-accessibility-x" => {
            "https://help.x.com/resources/accessibility"
        }
        "settings-careers" => "https://careers.x.com",
        "settings-developers" => "https://developer.x.com",
        "settings-get-app" => "https://help.x.com/using-x/download-the-x-app",
        "settings-grok" => "https://grok.com?referrer=x_footer",
        "settings-help" => "https://help.x.com",
        "settings-imagine" => "https://grok.com/imagine?referrer=x_footer",
        "settings-news" => "https://x.com/i/jf/stories/home",
        _ => return None,
    })
}

/// Opens the x.com page a Settings row names, or explains that the row has
/// nowhere to go.
///
/// Rows whose control xrs honours locally never call this; a row without a
/// destination keeps its explaining toast.
pub(crate) fn open_settings_row(id: &str, title: &str, cx: &mut App) {
    match settings_row_url(id) {
        Some(url) => open(url, title, cx),
        None => {
            crate::shell::toast::show_message(cx, &format!("{title} isn't available in xrs"));
        }
    }
}

/// x.com's theme cookie value for one of the app's themes: `night_mode`
/// 0 paints light, 1 the blue-grey dim, 2 the black dark — the same values
/// the reference captures' theme switch uses (`web-shot-r20.ps1`), set as a
/// session cookie on `.x.com` so the web window boots in the app's palette
/// without ever writing the account's own theme setting.
pub(crate) fn night_mode(theme: ThemeKind) -> u8 {
    match theme {
        ThemeKind::Light => 0,
        ThemeKind::Dim => 1,
        ThemeKind::Dark => 2,
    }
}

/// What a request for an x.com page in the web window should do, given the
/// app's own session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WebHandoff {
    /// Open the page: the app is signed in, and the shared profile carries it.
    Open,
    /// Do not open a window at all: without a session it would land on x.com's
    /// sign-in page, and the app's own prompt is the right answer instead.
    SignIn,
}

/// The handoff decision: only a signed-in session can carry the web window
/// past x.com's sign-in flow.
fn web_handoff(state: &crate::service::AuthState) -> WebHandoff {
    match state {
        crate::service::AuthState::LoggedIn(_) => WebHandoff::Open,
        _ => WebHandoff::SignIn,
    }
}

fn fixture_page_allowed(url: &str, aid: Option<&str>) -> bool {
    aid.is_some_and(|value| matches!(value.trim(), "1" | "true" | "yes"))
        && url
            .trim()
            .to_ascii_lowercase()
            .starts_with("data:text/html,")
}

fn handoff_for_url(url: &str, state: &crate::service::AuthState, aid: Option<&str>) -> WebHandoff {
    if fixture_page_allowed(url, aid) {
        WebHandoff::Open
    } else {
        web_handoff(state)
    }
}

/// Opens a page for a signed-in app: placement, theme, the session a lost
/// sign-in needs, and the file the closed window leaves its last page in.
fn open_signed_in(url: &str, cx: &mut App) -> anyhow::Result<()> {
    let placement = placement(&mut *cx);
    // The app's own session lets the helper put a lost web-window sign-in
    // back once, instead of showing x.com's sign-in flow.
    let session = crate::service::client(cx).map(|client| client.session());
    let status = crate::paths::data_path(LAST_PAGE_FILE);
    let child = crate::auth::open_in_webview(url, &placement, session.as_ref(), Some(&status))?;
    watch_web_window(child, status, cx);
    Ok(())
}

/// Watches a web window's helper until it exits, then refreshes the unread
/// badge once if the window was left on a page that carries one.
///
/// The closed window is the only signal the app gets that chatting may have
/// read something, and one read of X's own badge endpoint is enough: nothing
/// here polls the badge.
fn watch_web_window(mut child: std::process::Child, status: std::path::PathBuf, cx: &mut App) {
    cx.spawn(async move |cx| {
        let exit = loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(500))
                .await;
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                Err(error) => {
                    log::debug!("could not watch the web window: {error}");
                    return;
                }
            }
        };
        if let Some(message) = web_window_start_notice(exit.code()) {
            cx.update(|cx| crate::shell::toast::show_message(cx, message));
        }
        let page = crate::paths::read_small(&status)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .unwrap_or_default();
        if let Some(closed) = closed_page(&page) {
            log::debug!("the {closed:?} window closed; reading the unread badge once");
            cx.update(crate::service::badge::refresh);
        }
    })
    .detach();
}

/// A helper that cannot start its window exits nonzero; normal closure and
/// forwarding to an already-open window both exit successfully.
fn web_window_start_notice(exit_code: Option<i32>) -> Option<&'static str> {
    exit_code
        .is_some_and(|code| code != 0)
        .then_some(WEB_WINDOW_START_FAILURE)
}

/// A closed web window's page, as far as the unread badges are concerned.
///
/// X's chat changes what is unread in Messages and its notifications page
/// changes what is unread in Notifications, so closing a window left on either
/// is the moment to read X's counts once more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClosedPage {
    /// X's chat, which the Messages badge counts.
    Chat,
    /// X's notifications, which the Notifications badge counts.
    Notifications,
}

/// The page path of `url` without its host, query or fragment.
fn page_path(url: &str) -> &str {
    let rest = url.trim().split_once("://").map_or("", |(_, rest)| rest);
    rest.split(['?', '#'])
        .next()
        .unwrap_or("")
        .split_once('/')
        .map_or("", |(_, path)| path)
}

/// The badge-relevant kind of the page a closed web window was left on.
fn closed_page(url: &str) -> Option<ClosedPage> {
    if !crate::auth::is_x_web_url(url) {
        return None;
    }
    let path = page_path(url).trim_end_matches('/');
    if path == "i/chat" || path.starts_with("i/chat/") {
        return Some(ClosedPage::Chat);
    }
    if path == "notifications" || path.starts_with("notifications/") {
        return Some(ClosedPage::Notifications);
    }
    None
}

/// Repaints a web window that is already open in the app's theme.
///
/// Called when the person picks another theme: the helper writes the new
/// `night_mode` cookie and reloads the page it shows, when that page is one of
/// X's own. Nothing happens when no web window is open.
pub(crate) fn follow_theme(theme: ThemeKind) {
    log::debug!("web window theme now {}", night_mode(theme));
    if let Err(error) = crate::auth::retheme_webview(night_mode(theme)) {
        log::debug!("could not repaint the web window: {error:#}");
    }
}

/// Where the web window should open, read from the window in front: the app's
/// theme as x.com's `night_mode` value, that window's rectangle to centre
/// over (in physical pixels, with its scale factor for a size that reads the
/// same at high DPI) and the virtual desktop it sits on.
fn placement(cx: &mut App) -> crate::auth::WebPlacement {
    let mut placement = crate::auth::WebPlacement {
        night_mode: Some(night_mode(crate::ui::theme::kind(cx))),
        // A window with no zoom of its own opens at the app's page zoom.
        zoom: Some(crate::ui::tokens::zoom()),
        ..crate::auth::WebPlacement::default()
    };
    // The first frame has no active window yet (the screenshot aid opens the
    // page before one is keyed), so the app's only window stands in for it.
    let window = cx.active_window().or_else(|| cx.windows().first().copied());
    if let Some(window) = window {
        window
            .update(cx, |_, window, _cx| {
                placement.scale = Some(window.scale_factor());
                let hwnd = crate::win32::window_hwnd(window);
                // The frame Windows reports now, not the toolkit's saved
                // bounds: a move does not always reach the restore rect, and
                // the web window must land over where the app is on screen.
                placement.over = hwnd.and_then(crate::win32::window_rect);
                placement.desktop = hwnd
                    .and_then(crate::desktop::current_index)
                    .map(|index| index + 1);
            })
            .ok();
    }
    placement
}

/// Asks again for a page requested before the stored session was read, once
/// the answer is in; a boot-time deep link is not lost to the wait.
fn open_when_session_arrives(url: &str, label: &str, cx: &mut App) {
    const TRIES: usize = 20;
    const EVERY: std::time::Duration = std::time::Duration::from_millis(250);
    let page = url.to_owned();
    let name = label.to_owned();
    cx.spawn(async move |cx| {
        for _ in 0..TRIES {
            cx.background_executor().timer(EVERY).await;
            let state = cx.update(|cx| crate::service::auth_state(cx));
            let waiting = matches!(
                state,
                crate::service::AuthState::Unknown | crate::service::AuthState::LoggingIn
            );
            if !waiting {
                cx.update(|cx| open(&page, &name, cx));
                return;
            }
        }
    })
    .detach();
}

/// Opens `url` where it belongs: an X page in the signed-in `WebView2`
/// window, anything else in the system browser.
///
/// The signed-in webview is only ever pointed at X's own hosts, so anything
/// off x.com (help.x.com, grok.com, ...) goes to the default browser the way
/// x-web opens it in a new tab. `label` names the surface that could not
/// open when the helper is missing.
pub(crate) fn open(url: &str, label: &str, cx: &mut App) {
    let fixture_aid = crate::dev_aid::value("XRS_WEBVIEW_FIXTURE_PAGE");
    let fixture_page = fixture_page_allowed(url, fixture_aid.as_deref());
    let outcome = if crate::auth::is_x_web_url(url) || fixture_page {
        let state = crate::service::auth_state(cx);
        if handoff_for_url(url, &state, fixture_aid.as_deref()) == WebHandoff::SignIn {
            // At boot the stored session is still being read, so a page asked
            // for then (a deep link, XRS_ROUTE=messages) would be dropped; wait
            // for the answer and try once more, for a few seconds at most.
            if matches!(
                state,
                crate::service::AuthState::Unknown | crate::service::AuthState::LoggingIn
            ) {
                open_when_session_arrives(url, label, cx);
                return;
            }
            // A window opened now would land on x.com's sign-in page, which is
            // not what was asked for; the app's own prompt is the page in this
            // state, so only a run that is not showing it needs a word.
            log::info!("not opening {label}: the app has no session");
            if crate::shell::landing::state(cx).is_none() {
                crate::shell::toast::show_message(cx, "Sign in to xrs to use this window");
            }
            Ok(())
        } else {
            open_signed_in(url, cx)
        }
    } else {
        crate::shell::open_external_url(cx, url);
        Ok(())
    };
    if let Err(error) = outcome {
        log::warn!("could not open {label}: {error:#}");
        crate::shell::toast::show_message(cx, &format!("{label} could not open"));
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CALLS_URL, CHAT_URL, CREATOR_STUDIO_URL, GROK_URL, PREMIUM_URL, SEND_VIA_CHAT_URL,
        conversation_url, edit_history_url, night_mode, profile_summary_url, report_post_url,
        route_destination, settings_row_url, space_page,
    };
    use crate::ui::nav::Route;
    use crate::ui::theme::ThemeKind;

    #[test]
    fn grok_calls_and_premium_answer_with_their_x_com_pages() {
        assert_eq!(
            route_destination(&Route::Grok),
            Some(("Grok", String::from(GROK_URL)))
        );
        assert_eq!(
            route_destination(&Route::Calls),
            Some(("Calls", String::from(CALLS_URL)))
        );
        assert_eq!(
            route_destination(&Route::Premium),
            Some(("Premium", String::from(PREMIUM_URL)))
        );
    }

    #[test]
    fn fixture_page_aid_bypasses_only_the_signed_out_guard_for_data_html() {
        use super::{WebHandoff, fixture_page_allowed, handoff_for_url};
        use crate::service::AuthState;

        let signed_out = AuthState::LoggedOut;
        let page = "data:text/html,<title>Find fixture</title>";
        assert_eq!(handoff_for_url(page, &signed_out, None), WebHandoff::SignIn);
        assert_eq!(
            handoff_for_url(page, &signed_out, Some("1")),
            WebHandoff::Open
        );
        assert!(!fixture_page_allowed("https://x.com/settings", Some("1")));
        assert!(!fixture_page_allowed("data:text/html,test", Some("0")));
        assert_eq!(
            handoff_for_url("https://x.com/i/grok", &signed_out, Some("1")),
            WebHandoff::SignIn
        );
    }

    const SETTINGS_WEB_ENTRY_URLS: &[(&str, &str)] = &[
        (
            "settings-account-info",
            "https://x.com/settings/your_twitter_data/account",
        ),
        ("settings-password", "https://x.com/settings/password"),
        (
            "settings-archive",
            "https://x.com/settings/download_your_data",
        ),
        ("settings-deactivate", "https://x.com/settings/deactivate"),
        (
            "settings-subscriptions",
            "https://x.com/settings/monetization",
        ),
        ("settings-payouts", "https://x.com/settings/monetization"),
        (
            "settings-ads-revenue",
            "https://x.com/settings/monetization",
        ),
        (
            "settings-premium-plan",
            "https://x.com/i/premium_sign_up?referring_page=settings",
        ),
        (
            "settings-premium-billing",
            "https://x.com/i/premium_sign_up?referring_page=settings",
        ),
        ("settings-security", "https://x.com/settings/security"),
        ("settings-apps", "https://x.com/settings/apps_and_sessions"),
        (
            "settings-connected",
            "https://x.com/settings/connected_accounts",
        ),
        ("settings-delegate", "https://x.com/settings/delegate"),
        (
            "settings-audience",
            "https://x.com/settings/audience_and_tagging",
        ),
        ("settings-your-posts", "https://x.com/settings/your_tweets"),
        ("settings-content", "https://x.com/settings/content_you_see"),
        ("settings-mute", "https://x.com/settings/mute_and_block"),
        ("settings-chat", "https://x.com/settings/direct_messages"),
        ("settings-spaces", "https://x.com/settings/spaces"),
        (
            "settings-discoverability",
            "https://x.com/settings/contacts",
        ),
        (
            "settings-about-account",
            "https://x.com/settings/about_your_account",
        ),
        (
            "settings-ads-preferences",
            "https://x.com/settings/ads_preferences",
        ),
        (
            "settings-cookie-preferences",
            "https://x.com/settings/cookie_preferences",
        ),
        (
            "settings-inferred-identity",
            "https://x.com/settings/off_twitter_activity",
        ),
        (
            "settings-business-partners",
            "https://x.com/settings/data_sharing_with_business_partners",
        ),
        (
            "settings-location-info",
            "https://x.com/settings/location_information",
        ),
        (
            "settings-grok-collaborators",
            "https://x.com/settings/grok_settings",
        ),
        (
            "settings-notif-filters",
            "https://x.com/settings/notifications/filters",
        ),
        (
            "settings-notif-preferences",
            "https://x.com/settings/notifications/preferences",
        ),
        ("settings-sports-teams", "https://x.com/settings/sports"),
        ("settings-sports-leagues", "https://x.com/settings/sports"),
        ("settings-privacy-policy", "https://x.com/en/privacy"),
        ("settings-release-notes", "https://x.com/i/release_notes"),
        ("settings-privacy", "https://x.com/privacy"),
        ("settings-terms", "https://x.com/tos"),
        ("settings-news", "https://x.com/i/jf/stories/home"),
    ];

    #[test]
    fn web_window_entry_points_resolve_to_their_x_com_urls() {
        use crate::shell::go_to::{GoTo, plan};

        let route_url =
            |route: &Route| route_destination(route).map_or_else(String::new, |(_, url)| url);
        let creator = plan(GoTo::CreatorStudio, None)
            .and_then(crate::shell::go_to::Plan::into_route)
            .unwrap_or(Route::Home);
        let entries = [
            (
                "Messages",
                route_url(&Route::WebPage(CHAT_URL.into())),
                CHAT_URL,
            ),
            ("Grok", route_url(&Route::Grok), GROK_URL),
            ("Calls", route_url(&Route::Calls), CALLS_URL),
            (
                "Spaces",
                space_page("https://x.com/i/spaces/room-17").unwrap_or_default(),
                "https://x.com/i/spaces/room-17",
            ),
            ("Premium", route_url(&Route::Premium), PREMIUM_URL),
            (
                "Report",
                report_post_url("ada", "42"),
                "https://x.com/ada/status/42",
            ),
            ("Creator Studio", route_url(&creator), CREATOR_STUDIO_URL),
            (
                "Settings",
                settings_row_url("settings-password")
                    .unwrap_or_default()
                    .to_owned(),
                "https://x.com/settings/password",
            ),
            (
                "Edit history",
                edit_history_url("ada", "43"),
                "https://x.com/ada/status/43/history",
            ),
            (
                "Send via Chat",
                SEND_VIA_CHAT_URL.to_owned(),
                SEND_VIA_CHAT_URL,
            ),
            (
                "Profile Summary",
                profile_summary_url("ada"),
                "https://x.com/i/grok?text=https%3A%2F%2Fx.com%2Fada",
            ),
        ];
        for (entry, actual, expected) in entries {
            assert_eq!(actual, expected, "{entry}");
        }
        for (row, expected) in SETTINGS_WEB_ENTRY_URLS {
            assert_eq!(settings_row_url(row), Some(*expected), "{row}");
        }
    }
    #[test]
    fn every_messages_route_opens_x_coms_chat_in_the_web_window() {
        use crate::shell::go_to::{GoTo, plan};
        // Every way in — the legacy path, x-web's own link, a conversation
        // and the screenshot/deep-link forms — parses to a web page, and the
        // shell hands it to the chat window.
        let chat = String::from(CHAT_URL);
        for arg in [
            "https://x.com/messages",
            "https://x.com/i/chat",
            "https://x.com/i/chat/",
            "xrs:https://x.com/messages",
        ] {
            let route = crate::shell::deep_link::route_from_arg(arg).expect(arg);
            assert_eq!(
                route_destination(&route),
                Some(("Chat", chat.clone())),
                "{arg}"
            );
        }
        let conversation = crate::shell::deep_link::route_from_arg(
            "https://x.com/i/chat/1000000000000000001-9000000000000000001",
        )
        .expect("conversation");
        assert_eq!(
            route_destination(&conversation)
                .map(|(label, url)| (label, url.ends_with("-9000000000000000001"))),
            Some(("Chat", true))
        );
        // The rail, the phone bar, the corner button, g m and XRS_ROUTE all
        // name the same page.
        assert_eq!(
            route_destination(&Route::WebPage(chat.clone())),
            Some(("Chat", chat.clone()))
        );
        assert_eq!(
            plan(GoTo::Messages, None).and_then(crate::shell::go_to::Plan::into_route),
            Some(Route::WebPage(chat.clone()))
        );
        // The GraphQL conversation id joins the two account ids with a colon;
        // x.com's route wants the hyphen.
        assert_eq!(
            conversation_url("1000000000000000001:9000000000000000001"),
            String::from("https://x.com/i/chat/1000000000000000001-9000000000000000001")
        );
        assert_eq!(
            conversation_url("42"),
            String::from("https://x.com/i/chat/42")
        );
        // A page that is not chat keeps its own label.
        assert_eq!(
            route_destination(&Route::WebPage(String::from("https://x.com/i/spaces/1abc"))),
            Some(("Spaces", String::from("https://x.com/i/spaces/1abc")))
        );
    }

    #[test]
    fn spaces_open_their_rooms_in_the_web_window() {
        // Every shape of Space link: the xrs scheme, mobile hosts, a query,
        // and the bare index (which x.com does not really have, so it is
        // passed through faithfully rather than guessed at).
        for (arg, expected) in [
            ("https://x.com/i/spaces/1abc", "https://x.com/i/spaces/1abc"),
            (
                "xrs:https://x.com/i/spaces/1abc",
                "https://x.com/i/spaces/1abc",
            ),
            (
                "https://mobile.x.com/i/spaces/9?x=1",
                "https://x.com/i/spaces/9",
            ),
            ("https://x.com/i/spaces", "https://x.com/i/spaces"),
        ] {
            let route = crate::shell::deep_link::route_from_arg(arg).expect(arg);
            assert_eq!(
                route_destination(&route),
                Some(("Spaces", String::from(expected))),
                "{arg}"
            );
        }
        // A Spaces card in a post, a tapped link and a notification row all
        // go through the same helper.
        assert_eq!(
            space_page("https://x.com/i/spaces/7"),
            Some(String::from("https://x.com/i/spaces/7"))
        );
        assert_eq!(
            space_page("https://twitter.com/i/spaces/7"),
            Some(String::from("https://x.com/i/spaces/7"))
        );
        assert_eq!(space_page("https://x.com/ada"), None);
        assert_eq!(space_page("https://evil.example/i/spaces/7"), None);
        assert_eq!(space_page("not a url"), None);
    }

    #[test]
    fn creator_studio_opens_its_x_com_page() {
        use crate::shell::go_to::{GoTo, plan};
        assert_eq!(
            plan(GoTo::CreatorStudio, None).and_then(crate::shell::go_to::Plan::into_route),
            Some(Route::WebPage(String::from(CREATOR_STUDIO_URL)))
        );
        assert_eq!(plan(GoTo::TopArticles, None), None);
    }

    #[test]
    fn drawn_routes_keep_their_page() {
        for route in [
            Route::Home,
            Route::Explore,
            Route::Notifications,
            Route::Search(String::new()),
            Route::Profile(String::new()),
            Route::Settings,
        ] {
            assert_eq!(route_destination(&route), None, "{route:?}");
        }
    }

    #[test]
    fn every_account_setting_row_opens_its_own_x_com_page() {
        for (id, url) in [
            (
                "settings-account-info",
                "https://x.com/settings/your_twitter_data/account",
            ),
            ("settings-password", "https://x.com/settings/password"),
            (
                "settings-archive",
                "https://x.com/settings/download_your_data",
            ),
            ("settings-deactivate", "https://x.com/settings/deactivate"),
            (
                "settings-subscriptions",
                "https://x.com/settings/monetization",
            ),
            (
                "settings-premium-plan",
                "https://x.com/i/premium_sign_up?referring_page=settings",
            ),
            ("settings-security", "https://x.com/settings/security"),
            ("settings-apps", "https://x.com/settings/apps_and_sessions"),
            (
                "settings-audience",
                "https://x.com/settings/audience_and_tagging",
            ),
            ("settings-chat", "https://x.com/settings/direct_messages"),
            (
                "settings-grok-collaborators",
                "https://x.com/settings/grok_settings",
            ),
            (
                "settings-notif-filters",
                "https://x.com/settings/notifications/filters",
            ),
            ("settings-sports-teams", "https://x.com/settings/sports"),
        ] {
            assert_eq!(settings_row_url(id), Some(url), "{id}");
        }
    }

    #[test]
    fn the_local_and_linkless_rows_keep_their_native_pane() {
        // The switches xrs honours itself, the display rows the user asked to
        // keep native, and the one help row x-web opens no link for.
        for id in [
            "show-toasts",
            "notify-desktop",
            "notifications-quality-filter",
            "reduce-motion",
            "autoplay-videos",
            "settings-contrast",
            "settings-alt-text",
            "settings-language",
            "settings-font",
            "settings-open-links",
            "settings-search",
            "settings-help-safety",
        ] {
            assert_eq!(settings_row_url(id), None, "{id}");
        }
    }

    #[test]
    fn the_settings_urls_stay_on_their_hosts() {
        // x.com slugs open in the signed-in webview; the off-domain help and
        // footer links (the browser) must at least be https and name a host.
        for id in [
            "settings-account-info",
            "settings-password",
            "settings-archive",
            "settings-deactivate",
            "settings-subscriptions",
            "settings-payouts",
            "settings-ads-revenue",
            "settings-premium-plan",
            "settings-premium-billing",
            "settings-security",
            "settings-apps",
            "settings-connected",
            "settings-delegate",
            "settings-audience",
            "settings-your-posts",
            "settings-content",
            "settings-mute",
            "settings-chat",
            "settings-spaces",
            "settings-discoverability",
            "settings-about-account",
            "settings-ads-preferences",
            "settings-cookie-preferences",
            "settings-inferred-identity",
            "settings-business-partners",
            "settings-location-info",
            "settings-grok-collaborators",
            "settings-notif-filters",
            "settings-notif-preferences",
            "settings-sports-teams",
            "settings-sports-leagues",
            "settings-help-center",
            "settings-privacy-center",
            "settings-privacy-policy",
            "settings-contact",
            "settings-release-notes",
            "settings-ads-business",
            "settings-cookies",
            "settings-imprint",
            "settings-mstv",
            "settings-privacy",
            "settings-terms",
            "settings-about",
            "settings-accessibility",
            "settings-accessibility-x",
            "settings-careers",
            "settings-developers",
            "settings-get-app",
            "settings-grok",
            "settings-help",
            "settings-imagine",
            "settings-news",
        ] {
            let url = settings_row_url(id).unwrap_or_else(|| panic!("{id}"));
            assert!(url.starts_with("https://"), "{id}: {url}");
        }
    }

    #[test]
    fn only_a_signed_in_app_opens_a_web_window() {
        use super::{WebHandoff, web_handoff};
        use crate::service::AuthState;
        // A live session is the one thing the shared profile can build on.
        assert_eq!(web_handoff(&AuthState::LoggedIn(None)), WebHandoff::Open);
        // Everything else would land on x.com's sign-in page, so the app shows
        // its own prompt instead: no session, a rejected one, a sign-in in
        // flight, a failed one, and the boot state before the session is read.
        for state in [
            AuthState::LoggedOut,
            AuthState::Expired,
            AuthState::LoggingIn,
            AuthState::Unknown,
            AuthState::Error(String::from("cancelled")),
        ] {
            assert_eq!(web_handoff(&state), WebHandoff::SignIn, "{state:?}");
        }
    }

    #[test]
    fn a_failed_web_window_start_has_one_plain_notice() {
        use super::{WEB_WINDOW_START_FAILURE, web_window_start_notice};

        assert_eq!(
            web_window_start_notice(Some(1)),
            Some(WEB_WINDOW_START_FAILURE)
        );
        assert_eq!(web_window_start_notice(Some(0)), None);
        assert_eq!(web_window_start_notice(None), None);
    }

    #[test]
    fn chat_and_notifications_are_the_pages_that_refresh_a_badge() {
        use super::{ClosedPage, closed_page};
        // Both pages of X's own that carry an unread count of their own.
        for (url, want) in [
            ("https://x.com/i/chat", ClosedPage::Chat),
            (
                "https://x.com/i/chat/1000000000000000001-9000000000000000001",
                ClosedPage::Chat,
            ),
            (
                "https://x.com/i/chat/pin/recovery?from=%2Fi%2Fchat",
                ClosedPage::Chat,
            ),
            ("https://x.com/i/chat/", ClosedPage::Chat),
            ("https://mobile.x.com/i/chat/42?foo=1", ClosedPage::Chat),
            // The file the helper leaves is read as it is, so a trailing
            // newline from an editor must not hide the page.
            ("https://x.com/i/chat\n", ClosedPage::Chat),
            ("https://x.com/notifications", ClosedPage::Notifications),
            ("https://x.com/notifications/", ClosedPage::Notifications),
            (
                "https://mobile.x.com/notifications/mentions?x=1",
                ClosedPage::Notifications,
            ),
        ] {
            assert_eq!(closed_page(url), Some(want), "{url}");
        }
        // Anything else refreshes nothing, including near-misses and the same
        // paths on another host.
        for url in [
            "https://x.com/i/grok",
            "https://x.com/home",
            "https://x.com/notifications-ish",
            "https://x.com/i/chatty",
            "https://x.com",
            "https://help.x.com/notifications",
            "https://evil.example/notifications",
            "",
            "data:text/html,hi",
        ] {
            assert_eq!(closed_page(url), None, "{url}");
        }
    }

    #[test]
    fn the_app_themes_map_to_x_coms_night_mode_values() {
        // The reference captures' theme switch (web-shot-r20.ps1) pins the
        // cookie values: 0 paints light, 1 the blue-grey dim, 2 the black
        // dark. The value rides as a session cookie only, so the account's
        // own theme setting is never written.
        assert_eq!(night_mode(ThemeKind::Light), 0);
        assert_eq!(night_mode(ThemeKind::Dim), 1);
        assert_eq!(night_mode(ThemeKind::Dark), 2);
    }

    #[test]
    fn the_report_row_lands_on_the_post_page() {
        // x.com's report flow has no URL (it starts from x-web's menus with
        // the item in router state, and the old report_story page answers an
        // HTTP error), so the row hands over the post's own page, where the
        // real flow sits behind x.com's ⋯ menu.
        assert_eq!(
            report_post_url("XDevelopers", "1234567890123456789"),
            "https://x.com/XDevelopers/status/1234567890123456789"
        );
    }

    #[test]
    fn the_profile_summary_hands_the_profile_to_groks_page() {
        // x-web's pill opens a Grok drawer; the standalone page takes the
        // message in `text`, so the profile's own URL is what travels.
        assert_eq!(
            profile_summary_url("ada_42"),
            "https://x.com/i/grok?text=https%3A%2F%2Fx.com%2Fada_42"
        );
        assert!(
            profile_summary_url("ada").starts_with("https://x.com/i/grok?text="),
            "the hand-off must stay on x.com"
        );
    }

    #[test]
    fn the_handover_urls_are_x_com_pages() {
        // The signed-in webview opens nothing else, so every constant has to
        // stay on the x.com host.
        for url in [GROK_URL, CALLS_URL, CHAT_URL, PREMIUM_URL] {
            assert!(url.starts_with("https://x.com/"), "{url}");
        }
        assert_eq!(GROK_URL, "https://x.com/i/grok");
        assert_eq!(CALLS_URL, "https://x.com/i/calls");
        assert_eq!(CHAT_URL, "https://x.com/i/chat");
        assert_eq!(PREMIUM_URL, "https://x.com/i/premium_sign_up");
    }
}
