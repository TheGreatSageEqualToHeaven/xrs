//! FROZEN CONTRACT: routing shared by shell (consumer) and pages (producers).
//! Pages call `nav::navigate(cx, Route::...)`; the shell observes the
//! `Navigator` global (`cx.observe_global::<Navigator>`) and swaps the view.
use gpui::{App, Global};

use crate::data::{CommunityPeopleTab, ConnectionsTab};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Home,
    Explore,
    Search(String),
    Notifications,
    /// The "Liked" page behind a multi-post like notification, fed by the
    /// notification's Urt endpoint with the title and subtitle x-web prints.
    NotificationView {
        url: String,
        title: String,
        subtitle: Option<String>,
    },
    /// A page xrs does not draw itself: the shell hands this x.com URL to the
    /// signed-in web window (Messages, Spaces, a creator tool page, ...).
    WebPage(String),
    /// The Follow destination in the rail: x-web's people-discovery page.
    Follow,
    /// The Calls destination in the rail.
    Calls,
    /// The Premium destination in the rail.
    Premium,
    /// The History destination in the rail: saved posts and likes.
    History,
    Grok,
    Bookmarks,
    Communities,
    /// The Discover Communities page behind the index's search action.
    CommunitiesDiscover,
    /// One Community's timeline, by numeric community id.
    Community(String),
    /// One community's people list: its moderators or its members, by numeric
    /// community id, with the community's name for the page header.
    CommunityPeople {
        community: String,
        name: String,
        tab: CommunityPeopleTab,
    },
    Lists,
    /// One List's timeline, by numeric list id.
    List(String),
    /// One List's members, by numeric list id.
    ListMembers(String),
    /// One List's followers (x-web's "List followers" page), by list id.
    ListSubscribers(String),
    /// A profile's Lists page (the lists it created and the lists it is on),
    /// behind the profile menu's "View Lists".
    ProfileLists(String),
    /// x-web's /<handle>/about: the About this account screen.
    AboutAccount(String),
    Profile(String),
    /// One of a profile's connection lists: its followers, verified followers
    /// or the accounts it follows (x-web's `/<handle>/following` and friends).
    Connections {
        screen_name: String,
        tab: ConnectionsTab,
    },
    Post(String),
    /// A post's quotes, reposts and likes (x-web's "View post engagements").
    Engagements(String),
    Compose {
        reply_to: Option<String>,
        /// The post being quoted, when the sheet is the quote composer.
        quote: Option<String>,
    },
    Settings,
    /// Settings opened on one of its sections, as x-web's notification gear
    /// does with its `/settings/notifications` link.
    SettingsSection(usize),
    /// Explore's own settings pane, behind the Explore header's gear: the
    /// location and personalization switches.
    ExploreSettings,
    /// The place picker behind Explore settings' "Explore locations" row
    /// (x-web's `/settings/explore/location`).
    ExploreLocations,
    Back,
}

#[derive(Default)]
pub struct Navigator {
    /// Latest requested route; the shell takes it and resets to None.
    pub pending: Option<Route>,
}

impl Global for Navigator {}

/// A tab index a keyboard chord asked the next page to open on (History's
/// Likes, Notifications' Mentions), consumed once by that page.
#[derive(Default)]
pub struct TabIntent(pub Option<usize>);

impl Global for TabIntent {}

/// The community metadata the discovery column's rules card draws: the page
/// publishes what it read, so the sidebar never makes a second read of the
/// same community and hides the card on the About tab.
#[derive(Default, Clone)]
pub struct CommunityRulesNote {
    pub id: Option<String>,
    pub title: Option<String>,
    pub rules: Vec<(String, String)>,
    /// The community page's tab index; About (3) draws no rules card.
    pub tab: usize,
}

impl Global for CommunityRulesNote {}

pub fn init(cx: &mut App) {
    cx.set_global(Navigator::default());
    cx.set_global(TabIntent::default());
    cx.set_global(CommunityRulesNote::default());
}

/// Publishes the community the page is showing, for the sidebar's rules card.
pub fn note_community(cx: &mut App, id: &str, title: &str, rules: &[(String, String)], tab: usize) {
    cx.set_global(CommunityRulesNote {
        id: Some(id.to_owned()),
        title: Some(title.to_owned()),
        rules: rules.to_vec(),
        tab,
    });
}

/// Publishes the community page's current tab.
pub fn note_community_tab(cx: &mut App, tab: usize) {
    if let Some(note) = cx.try_global::<CommunityRulesNote>() {
        let mut note = note.clone();
        note.tab = tab;
        cx.set_global(note);
    }
}

/// Asks the next page that has tabs to open on `index`.
pub fn request_tab(cx: &mut App, index: usize) {
    cx.set_global(TabIntent(Some(index)));
}

/// Takes the requested tab, if one is waiting.
pub fn take_tab(cx: &mut App) -> Option<usize> {
    let index = cx.try_global::<TabIntent>()?.0?;
    cx.set_global(TabIntent(None));
    Some(index)
}

/// The `f=` value x-web's search URL carries for a tab: Latest `live`,
/// People `user`, Media `media`, Lists `list`, and Top `top` (which its
/// parser also treats as the default, like any unknown value).
pub fn search_tab_param(tab: usize) -> &'static str {
    match tab {
        1 => "live",
        2 => "user",
        3 => "media",
        4 => "list",
        _ => "top",
    }
}

pub fn navigate(cx: &mut App, route: Route) {
    log::debug!("navigate requested: {route:?}");
    cx.set_global(Navigator {
        pending: Some(route),
    });
}

/// Whether the shell has a screen behind the one on show: x-web draws the
/// Explore header's back arrow only when the page was reached from another
/// page, so a fresh start or a deep link has none.
#[derive(Clone, Copy, Default)]
pub struct CanGoBack(pub bool);

impl Global for CanGoBack {}

/// Publishes whether the shell can go back (called as each route lands).
pub fn set_can_go_back(cx: &mut App, can: bool) {
    cx.set_global(CanGoBack(can));
}

/// Whether the shell can go back to another page.
pub fn can_go_back(cx: &App) -> bool {
    cx.try_global::<CanGoBack>().is_some_and(|state| state.0)
}

/// The route a search request lands on.
///
/// A typed query opens the results page; an empty one is x-web's Explore
/// page: `/search` with no `q` draws Explore (its r61 capture shows the
/// Explore tabs and the search box). The shell, a deep link and the header's
/// box all go through here, so none of them lands on an empty results page.
pub fn search_route(query: &str) -> Route {
    if query.trim().is_empty() {
        Route::Explore
    } else {
        Route::Search(query.to_owned())
    }
}

/// The exact search query a linkified tag opens.
///
/// A hashtag keeps its # (#rust), a cashtag keeps its $ ($TSLA), and a bare
/// tag is treated as a hashtag. The search page opens its Top tab with this
/// string as the query, so the header pill shows the tap as it was written.
pub fn tag_query(tag: &str) -> String {
    let tag = tag.trim();
    if tag.starts_with('#') || tag.starts_with('$') {
        tag.to_owned()
    } else {
        format!("#{tag}")
    }
}

pub fn take_pending(cx: &mut App) -> Option<Route> {
    // Peek before taking. `global_mut` queues another `NotifyGlobalObservers`
    // for this global, and the caller runs *inside* that very notification, so
    // an unconditional take re-arms the observer and spins the app forever.
    cx.try_global::<Navigator>()?.pending.as_ref()?;
    cx.global_mut::<Navigator>().pending.take()
}

#[cfg(test)]
mod tests {
    use super::tag_query;

    #[test]
    fn an_empty_search_lands_on_explore() {
        use super::{Route, search_route};
        assert_eq!(search_route(""), Route::Explore);
        assert_eq!(search_route("   "), Route::Explore);
        assert_eq!(search_route("rust"), Route::Search(String::from("rust")));
        assert_eq!(
            search_route(" #rust "),
            Route::Search(String::from(" #rust "))
        );
    }

    #[test]
    fn a_submitted_query_keeps_its_tab_in_the_url() {
        use super::search_tab_param;
        use crate::shell::deep_link::search_tab_from_query;
        // The URL a submission writes keeps the tab's own f= value, and
        // x-web's parser reads it back: Top has `top` (also the default for
        // anything unknown), and 1..4 round-trip exactly.
        for tab in 0..=4 {
            let query = format!("q=rust&f={}", search_tab_param(tab));
            assert_eq!(
                search_tab_from_query(&query),
                (tab != 0).then_some(tab),
                "tab {tab} must survive the URL"
            );
        }
        assert_eq!(search_tab_param(9), "top", "a stray index falls to Top");
        assert_eq!(search_tab_from_query("q=rust&f=chronological"), None);
        assert_eq!(search_tab_from_query("q=rust"), None, "no f= is Top");
    }

    #[test]
    fn tag_queries_keep_the_sigil_x_uses() {
        assert_eq!(tag_query("rust"), "#rust");
        assert_eq!(tag_query("#rust"), "#rust");
        assert_eq!(tag_query("$TSLA"), "$TSLA");
        assert_eq!(tag_query("  #gpui  "), "#gpui");
    }
}
