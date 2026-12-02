//! One-shot reads for routed pages: profile, post conversation and trends.
//!
//! Mirrors `Feed`: fixture mode answers from `data::fixtures` after a short
//! simulated delay, everything else runs on the blocking API client off the UI
//! thread through `fetch::call_blocking` (which also persists a rotated `ct0`),
//! and an auth failure expires the session so reads fall back to fixtures.

use std::{sync::Arc, time::Duration};

use gpui::{App, AppContext as _, Task};

use crate::api::{NotificationCursors, XClient};
use crate::data::fixtures;
use crate::data::models::{NoteContributor, PagePrompt, PromptKind};
use crate::data::{
    BookmarkFolder, Community, CommunityAbout, ExplorePlace, ExploreSettings, ExploreTab,
    ExploreTimeline, List, ListChoice, ListsOverview, NotificationItem, Post, SearchSettings,
    TimelinePage, Trend, Typeahead, User,
};

use super::{client, expire_session, fetch, follow_store, moderation, ratelimit, use_fixtures};

/// How long fixture mode pretends to be on the network; matches `feed`.
const FIXTURE_DELAY: Duration = Duration::from_millis(120);

/// How many resolved profiles the hover card keeps before it starts over.
const CACHE_LIMIT: usize = 128;

/// Profiles resolved this session, keyed by lowercased screen name, so the
/// hover card opens without a request once a profile has been seen.
static PROFILE_CACHE: std::sync::OnceLock<
    parking_lot::Mutex<std::collections::HashMap<String, User>>,
> = std::sync::OnceLock::new();

/// The cached profile for a handle, if this session already resolved it.
pub fn cached_user(screen_name: &str) -> Option<User> {
    let key = screen_name.trim_start_matches('@').to_ascii_lowercase();
    PROFILE_CACHE
        .get()
        .and_then(|cache| cache.lock().get(&key).cloned())
}

/// Drops the profiles resolved under the previous signed-in session.
pub(super) fn clear_profiles() {
    if let Some(cache) = PROFILE_CACHE.get() {
        cache.lock().clear();
    }
}

/// Remembers a resolved profile for the hover card.
fn remember(user: &User) {
    if user.screen_name.is_empty() {
        return;
    }
    let cache =
        PROFILE_CACHE.get_or_init(|| parking_lot::Mutex::new(std::collections::HashMap::new()));
    let mut cache = cache.lock();
    if cache.len() >= CACHE_LIMIT {
        cache.clear();
    }
    cache.insert(user.screen_name.to_ascii_lowercase(), user.clone());
}

/// Resolves a profile by screen name for the profile page.
pub fn fetch_user(screen_name: &str, cx: &mut App) -> Task<Result<User, String>> {
    let handle = screen_name.trim_start_matches('@').to_owned();
    let fixture_handle = handle.clone();
    let task = run_query(
        cx,
        move || fixture_user(&fixture_handle),
        move |api| api.user_by_screen_name(&handle),
    );
    cx.spawn(async move |cx| {
        let fetched = task.await;
        if let Ok(user) = &fetched {
            remember(user);
            cx.update(|cx| {
                follow_store::reconcile(cx, std::iter::once(user));
                moderation::reconcile(cx, std::iter::once(user));
            });
        }
        fetched
    })
}

/// Loads a post's conversation: ancestors, the focal post, then replies.
/// A `cursor` loads the next page of replies.
pub fn fetch_post_thread(
    post_id: &str,
    cursor: Option<&str>,
    cx: &mut App,
) -> Task<Result<TimelinePage, String>> {
    let id = post_id.to_owned();
    let cursor = cursor.map(str::to_owned);
    let fixture_id = id.clone();
    run_query(
        cx,
        move || fixture_thread(&fixture_id),
        move |api| api.post_detail(&id, cursor.as_deref()),
    )
}

/// Loads the account suggestions for the search dropdown.
///
/// An empty or offline answer is not an error: the dropdown still shows the
/// recent searches and the "Search for" row, so the failure is only logged.
pub fn fetch_typeahead(query: String, cx: &mut App) -> Task<Result<Typeahead, String>> {
    let fixture_query = query.clone();
    run_query(
        cx,
        move || fixture_typeahead(&fixture_query),
        move |api| api.search_typeahead(&query),
    )
}

/// Fixture payload: the accounts plus a couple of topic chips, so the dropdown
/// draws every row shape offline.
pub(crate) fn fixture_typeahead(query: &str) -> Typeahead {
    Typeahead {
        users: fixture_typeahead_users(query),
        topics: fixture_typeahead_topics(query),
    }
}

/// Fixture topic chips whose name contains the query.
fn fixture_typeahead_topics(query: &str) -> Vec<String> {
    let query = query.trim().trim_start_matches('#').to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    ["Rust", "gpui", "rustlang"]
        .into_iter()
        .filter(|topic| topic.to_lowercase().contains(&query))
        .map(str::to_owned)
        .take(3)
        .collect()
}

/// Fixture suggestions: the sample accounts whose name or handle contains the
/// query, so the dropdown has rows offline too.
fn fixture_typeahead_users(query: &str) -> Vec<User> {
    let query = query.trim().trim_start_matches('@').to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    fixtures::sample_users()
        .into_iter()
        .filter(|user| {
            user.screen_name.to_lowercase().contains(&query)
                || user.name.to_lowercase().contains(&query)
        })
        .take(5)
        .collect()
}
/// Loads the current trends list for the explore page.
pub fn fetch_trends(cx: &mut App) -> Task<Result<Vec<Trend>, String>> {
    run_query(cx, fixtures::sample_trends, XClient::trends)
}

/// Loads one page of an Explore tab for the explore page.
///
/// The "For You" tab is its own GraphQL page (`ExplorePage`); the four topic
/// tabs are `GenericTimelineById` timelines. `cursor` continues a tab whose
/// first page is already on screen.
pub fn fetch_explore(
    tab: ExploreTab,
    cursor: Option<&str>,
    cx: &mut App,
) -> Task<Result<ExploreTimeline, String>> {
    let cursor = cursor.map(str::to_owned);
    let fixture_cursor = cursor.clone();
    run_query(
        cx,
        move || fixture_explore(tab, fixture_cursor.as_deref()),
        move |api| match tab {
            ExploreTab::ForYou => api.explore_page(cursor.as_deref()),
            _ => api.explore_tab(tab, cursor.as_deref()),
        },
    )
}

/// Reads the Explore settings sheet: the location and personalization
/// switches x-web's `guide/get_explore_settings` answers.
pub fn fetch_explore_settings(cx: &mut App) -> Task<Result<ExploreSettings, String>> {
    run_query(cx, ExploreSettings::default, |api| {
        api.explore_settings()
            .map(|v| crate::api::parse::explore_settings(&v))
    })
}

/// Reads the places the Explore location picker offers, filtered by the
/// picker's search text (x-web sends it as `prefix`).
pub fn fetch_explore_locations(
    prefix: &str,
    cx: &mut App,
) -> Task<Result<Vec<ExplorePlace>, String>> {
    let live_prefix = prefix.trim().to_owned();
    run_query(cx, fixtures::sample_explore_places, move |api| {
        api.explore_locations(&live_prefix)
            .map(|v| crate::api::parse::explore_places(&v))
    })
}

/// Writes one Explore switch. x-web posts the changed field alone and the
/// server keeps the rest.
pub fn set_explore_setting(
    field: &'static str,
    value: bool,
    cx: &mut App,
) -> Task<Result<(), String>> {
    run_write(cx, move |api| {
        api.set_explore_settings(&[(field, value.to_string())])
            .map(|_| ())
    })
}

/// Pins the Explore trends to one place (`places` with that place's id).
pub fn set_explore_place(place_id: String, cx: &mut App) -> Task<Result<(), String>> {
    run_write(cx, move |api| {
        api.set_explore_settings(&[("places", place_id)])
            .map(|_| ())
    })
}

/// Reads the account's search safety switches.
pub fn fetch_search_settings(cx: &mut App) -> Task<Result<SearchSettings, String>> {
    run_query(cx, SearchSettings::default, |api| {
        api.search_settings()
            .map(|v| crate::api::parse::search_settings(&v))
    })
}

/// Writes one search safety switch; the body carries that field alone.
pub fn set_search_setting(
    field: &'static str,
    value: bool,
    cx: &mut App,
) -> Task<Result<(), String>> {
    run_write(cx, move |api| {
        api.set_search_setting(field, value).map(|_| ())
    })
}

/// Sends one trend's feedback choice at the endpoint the Explore payload named,
/// with the row's own metadata blob.
pub fn send_trend_feedback(
    endpoint: String,
    feedback_type: String,
    metadata: Option<String>,
    cx: &mut App,
) -> Task<Result<(), String>> {
    let metadata = metadata.unwrap_or_default();
    run_write(cx, move |api| {
        api.trend_feedback(&endpoint, &feedback_type, &metadata)
            .map(|_| ())
    })
}

/// Runs one write with the service's conventions: fixture mode resolves at
/// once, a live call runs on the blocking client, and an auth failure expires
/// the session.
fn run_write<T, Call>(cx: &mut App, call: Call) -> Task<Result<T, String>>
where
    T: Default + Send + 'static,
    Call: FnOnce(&XClient) -> anyhow::Result<T> + Send + 'static,
{
    if use_fixtures(cx) {
        return cx.spawn(async move |cx| {
            cx.background_executor().timer(FIXTURE_DELAY).await;
            Ok(T::default())
        });
    }
    let Some(api) = client(cx) else {
        return cx.spawn(async move |_| Err(String::from("not signed in")));
    };
    let request_client = Arc::clone(&api);
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move { fetch::call_blocking(&api, call) })
            .await;
        cx.update(|cx| finish_request(cx, &request_client, result))
    })
}

/// Reads the sidebar's "What's happening" trends through the `ExploreSidebar`
/// operation, which carries the rows' feedback choices so the card's menu can
/// send the same feedback the Explore page does.
pub fn fetch_explore_sidebar(cx: &mut App) -> Task<Result<Vec<Trend>, String>> {
    run_query(
        cx,
        || {
            fixtures::sample_explore(ExploreTab::ForYou)
                .items
                .into_iter()
                .filter_map(|entry| match entry {
                    crate::data::ExploreEntry::Trend(trend) => Some(trend),
                    _ => None,
                })
                .collect()
        },
        |api| {
            api.explore_sidebar().map(|page| {
                page.items
                    .into_iter()
                    .filter_map(|entry| match entry {
                        crate::data::ExploreEntry::Trend(trend) => Some(trend),
                        _ => None,
                    })
                    .collect()
            })
        },
    )
}

/// Fixture Explore page: the sample tab contents, with no page after the first.
fn fixture_explore(tab: ExploreTab, cursor: Option<&str>) -> ExploreTimeline {
    if cursor.is_some() {
        return ExploreTimeline::default();
    }
    fixtures::sample_explore(tab)
}

/// Loads the lists management page: the viewer's lists, their pinned lists
/// and X's discovery suggestions.
/// The Lists a profile created, for its Lists page.
pub fn fetch_created_lists(user_id: &str, cx: &mut App) -> Task<Result<Vec<List>, String>> {
    let target = user_id.to_owned();
    run_query(cx, fixtures::sample_created_lists, move |api| {
        api.list_ownerships(&target)
    })
}

/// The Lists a profile is on, for its Lists page.
pub fn fetch_member_lists(user_id: &str, cx: &mut App) -> Task<Result<Vec<List>, String>> {
    let target = user_id.to_owned();
    run_query(cx, fixtures::sample_member_lists, move |api| {
        api.combined_lists(&target)
    })
}

/// The viewer's Lists for the Add/remove from Lists sheet, with the profile's
/// membership of each.
pub fn fetch_list_choices(user_id: &str, cx: &mut App) -> Task<Result<Vec<ListChoice>, String>> {
    let target = user_id.to_owned();
    run_query(cx, fixtures::sample_list_choices, move |api| {
        api.list_choices(&target)
    })
}

pub fn fetch_lists(cx: &mut App) -> Task<Result<ListsOverview, String>> {
    run_query(cx, fixture_lists, XClient::lists_overview)
}

/// The offline lists page, minus any section `XRS_EMPTY_LISTS` names (a
/// screenshot aid: `discover`, `yours`, `pinned`), so a section's own empty
/// state can be captured.
fn fixture_lists() -> ListsOverview {
    let mut overview = fixtures::sample_lists();
    let Some(names) = crate::dev_aid::value("XRS_EMPTY_LISTS") else {
        return overview;
    };
    for name in names.split(',') {
        match name.trim() {
            "discover" => overview.suggested.clear(),
            "yours" => overview.yours.clear(),
            "pinned" => overview.pinned.clear(),
            _ => {}
        }
    }
    overview
}

/// The viewer's bookmark folders for the saved-posts strip.
pub fn fetch_bookmark_folders(cx: &mut App) -> Task<Result<Vec<BookmarkFolder>, String>> {
    if let Some(folders) = super::fixture_bookmark_folders(cx) {
        return Task::ready(Ok(folders));
    }
    run_query(cx, fixtures::bookmark_folders, XClient::bookmark_folders)
}

/// Loads one List's metadata for its timeline header.
pub fn fetch_list(id: &str, cx: &mut App) -> Task<Result<List, String>> {
    let list_id = id.to_owned();
    let fixture_id = id.to_owned();
    run_query(
        cx,
        move || fixtures::sample_list_detail(&fixture_id),
        move |api| api.list_by_id(&list_id),
    )
}

/// Reads the newest page of the inbox without touching any feed, for the
/// notifications page's new-posts pill. Fixture mode has no inbox, so the
/// read reports nothing new offline unless the screenshot aid asks for
/// arrivals.
pub fn fetch_notification_head(cx: &mut App) -> Task<Result<Vec<NotificationItem>, String>> {
    run_query(
        cx,
        || {
            // `XRS_NOTIF_ARRIVALS=<n>` reports n rows the open page has not
            // shown, so the arrival pill can be captured offline.
            let count = crate::dev_aid::value("XRS_NOTIF_ARRIVALS")
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            let mut items = crate::service::feed::fixture_notifications(0, count.min(20));
            for (index, item) in items.iter_mut().enumerate() {
                item.id = format!("arrival-{index}");
            }
            items
        },
        |api| api.notifications(None).map(|(items, _)| items),
    )
}

/// Loads one community's About tab: its rules, welcome message and counts.
pub fn fetch_community_about(id: &str, cx: &mut App) -> Task<Result<CommunityAbout, String>> {
    let community_id = id.to_owned();
    let fixture_id = id.to_owned();
    run_query(
        cx,
        move || fixtures::sample_community_about(&fixture_id),
        move |api| api.community_about(&community_id),
    )
}

/// Loads the Discover Communities rows: the communities X suggests.
///
/// x-web serves this list from its own discovery read; the app has no
/// grounded query for it yet, so the live branch groups the communities the
/// explore timeline names (with their faces) and the fixture branch carries
/// the full row shape.
pub fn fetch_discover_communities(cx: &mut App) -> Task<Result<Vec<Community>, String>> {
    run_query(cx, fixtures::sample_discover_communities, |api| {
        let page = api.communities_explore(None)?;
        let mut rows: Vec<Community> = Vec::new();
        for post in page.posts {
            let (Some(name), Some(id)) = (post.community.clone(), post.community_id.clone()) else {
                continue;
            };
            if rows.iter().any(|row| row.id == id) {
                continue;
            }
            rows.push(Community {
                id,
                name,
                faces: vec![post.author.avatar_url],
                ..Community::default()
            });
        }
        Ok(rows)
    })
}

/// Loads one community's metadata for its timeline header.
pub fn fetch_community(id: &str, cx: &mut App) -> Task<Result<Community, String>> {
    let community_id = id.to_owned();
    let fixture_id = id.to_owned();
    run_query(
        cx,
        move || {
            let mut community = fixtures::sample_community_detail(&fixture_id);
            // `XRS_COMMUNITY_JOINED=1` shows the Joined pill in a capture; the
            // header and the discovery rows both read it.
            if crate::dev_aid::value("XRS_COMMUNITY_JOINED")
                .is_some_and(|value| value.trim() == "1")
            {
                community.is_member = true;
            }
            community
        },
        move |api| api.community_by_id(&community_id),
    )
}

/// Loads the accounts the sidebar suggests following.
pub fn fetch_suggested_users(cx: &mut App, count: usize) -> Task<Result<Vec<User>, String>> {
    let task = run_query(
        cx,
        move || fixture_suggestions(count),
        move |api| api.suggested_users(count),
    );
    cx.spawn(async move |cx| {
        let fetched = task.await;
        if let Ok(users) = &fetched {
            cx.update(|cx| {
                follow_store::reconcile(cx, users.iter());
                moderation::reconcile(cx, users.iter());
            });
        }
        fetched
    })
}

/// Loads the accounts the Follow page's \"Creators for you\" tab lists: the
/// same `ConnectTabTimeline` read with x-web's `is_creator_only` context.
pub fn fetch_creators_for_you(cx: &mut App, count: usize) -> Task<Result<Vec<User>, String>> {
    let task = run_query(
        cx,
        move || fixture_suggestions(count),
        move |api| api.creators_for_you(count),
    );
    cx.spawn(async move |cx| {
        let fetched = task.await;
        if let Ok(users) = &fetched {
            cx.update(|cx| follow_store::reconcile(cx, users.iter()));
        }
        fetched
    })
}

/// How many mutual follows the profile header asks for; x-web names the
/// first two and counts the rest.
const FOLLOWED_BY_COUNT: usize = 5;

/// How many accounts' mutuals the session keeps before it starts over.
///
/// The answer is a few accounts per profile seen; a bound keeps a session that
/// walks thousands of profiles from holding them all.
const MUTUALS_LIMIT: usize = 128;

thread_local! {
    /// The answers to the FollowersYouKnow read, keyed by account id.
    ///
    /// The profile header's "Followed by ...", the hover card and the
    /// connections page's tab strip all ask for the same mutuals, so one
    /// answer serves them for the session: a visit makes at most one read per
    /// account. An empty answer is cached too, so a page with no mutuals does
    /// not ask again.
    static MUTUALS: std::cell::RefCell<std::collections::HashMap<String, Vec<User>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// How many accounts' mutuals the cache holds right now.
#[cfg(test)]
fn cached_mutual_count() -> usize {
    MUTUALS.with(|cache| cache.borrow().len())
}

/// The mutuals already read for an account, if that read has landed.
fn cached_mutuals(user_id: &str) -> Option<Vec<User>> {
    MUTUALS.with(|cache| cache.borrow().get(user_id).cloned())
}

/// Remembers an account's mutuals, empty answer included.
fn remember_mutuals(user_id: &str, users: &[User]) {
    MUTUALS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= MUTUALS_LIMIT && !cache.contains_key(user_id) {
            cache.clear();
        }
        cache.insert(user_id.to_owned(), users.to_vec());
    });
}

/// Drops every cached answer, for a new session.
pub(crate) fn clear_mutuals() {
    MUTUALS.with(|cache| cache.borrow_mut().clear());
}

#[cfg(test)]
pub(super) fn seed_caches(user: &User) -> impl Fn() -> [bool; 2] {
    remember(user);
    remember_mutuals(&user.id, std::slice::from_ref(user));
    let user = user.clone();
    move || {
        [
            cached_user(&user.screen_name).is_some(),
            cached_mutuals(&user.id).is_some(),
        ]
    }
}

thread_local! {
    /// The account the cached mutuals were read for.
    static MUTUALS_VIEWER: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

/// Drops the cached answers when the signed-in account changes.
///
/// The answers are the *viewer's* mutuals with each account, so a different
/// session must not reuse them even though nobody signed out (X can hand a
/// different account to the same client).
pub(crate) fn sync_viewer(viewer: Option<&str>) {
    let changed = MUTUALS_VIEWER.with(|cell| {
        let mut cell = cell.borrow_mut();
        if cell.as_deref() == viewer {
            return false;
        }
        *cell = viewer.map(str::to_owned);
        true
    });
    if changed {
        clear_mutuals();
    }
}

/// Loads the accounts the viewer follows that also follow `user_id`: the
/// people x-web names under "Followed by ..." on a profile.
pub fn fetch_followers_you_know(user_id: &str, cx: &mut App) -> Task<Result<Vec<User>, String>> {
    // One read per account: the header, the hover card and the tab strip share
    // whatever the first caller's answer was.
    if let Some(cached) = cached_mutuals(user_id) {
        return Task::ready(Ok(cached));
    }
    let id = user_id.to_owned();
    let fixture_id = user_id.to_owned();
    let remembered = user_id.to_owned();
    let task = run_query(
        cx,
        move || fixture_follower_facepile(&fixture_id),
        move |api| api.followers_you_know(&id, FOLLOWED_BY_COUNT),
    );
    cx.spawn(async move |cx| {
        let fetched = task.await;
        if let Ok(users) = &fetched {
            cx.update(|cx| follow_store::reconcile(cx, users.iter()));
            remember_mutuals(&remembered, users);
        }
        fetched
    })
}

/// Reads one account's About screen (x-web's `AboutAccountQuery`).
pub fn fetch_about_account(
    screen_name: &str,
    cx: &mut App,
) -> Task<Result<crate::data::AccountAbout, String>> {
    let name = screen_name.to_owned();
    let fixture = screen_name.to_owned();
    run_query(
        cx,
        move || fixtures::about_account(&fixture),
        move |api| api.about_account(&name),
    )
}

/// Translates one account's bio, the read behind the profile's Translate bio
/// link (x-web's `fetchProfileTranslation`).
pub fn fetch_bio_translation(user_id: &str, cx: &mut App) -> Task<Result<String, String>> {
    let id = user_id.to_owned();
    run_query(cx, fixtures::translated_bio, move |api| {
        api.translate_profile(&id)
    })
}

/// Fixture suggestions: distinct authors of the sample timeline, in order.
fn fixture_suggestions(count: usize) -> Vec<User> {
    let mut users: Vec<User> = Vec::new();
    for author in fixtures::sample_posts().into_iter().map(|post| post.author) {
        if users.len() >= count {
            break;
        }
        if users
            .iter()
            .any(|seen| seen.screen_name.eq_ignore_ascii_case(&author.screen_name))
        {
            continue;
        }
        users.push(author);
    }
    users
}

/// Fixture mutual follows: the sample authors other than the profile's own,
/// so the "Followed by ..." row has faces offline.
fn fixture_follower_facepile(user_id: &str) -> Vec<User> {
    // One sample has no mutual follows, so the connections strip can be seen
    // with and without its "Followers you know" tab offline.
    if user_id.eq_ignore_ascii_case("localbuild") {
        return Vec::new();
    }
    fixtures::sample_posts()
        .into_iter()
        .map(|post| post.author)
        .filter(|author| author.id != user_id)
        .take(3)
        .collect()
}

/// The fixture read state a screenshot run can pin (`XRS_FIXTURE_STATE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FixtureState {
    Error,
    Loading,
    /// X's 429: the shared error state counts down to the reset it names.
    RateLimit,
}

fn fixture_state() -> Option<FixtureState> {
    match crate::dev_aid::value("XRS_FIXTURE_STATE")?.trim() {
        "error" => Some(FixtureState::Error),
        "loading" => Some(FixtureState::Loading),
        "ratelimit" => Some(FixtureState::RateLimit),
        _ => None,
    }
}

/// Runs one read with the service's conventions: fixtures answer after a short
/// delay, live calls go through `call_blocking` off the UI thread, and an
/// auth failure expires the session.
fn run_query<T, Fixture, Call>(
    cx: &mut App,
    fixture: Fixture,
    call: Call,
) -> Task<Result<T, String>>
where
    T: Send + 'static,
    Fixture: FnOnce() -> T + 'static,
    Call: FnOnce(&XClient) -> anyhow::Result<T> + Send + 'static,
{
    if use_fixtures(cx) {
        // `XRS_FIXTURE_STATE=error` answers every fixture read with its failure
        // branch and `loading` leaves it pending, so a screenshot run can show
        // the shared error and loading states on any page.
        match fixture_state() {
            Some(FixtureState::Error) => {
                return cx.spawn(async move |cx| {
                    cx.background_executor().timer(FIXTURE_DELAY).await;
                    Err(String::from("fixture error"))
                });
            }
            Some(FixtureState::Loading) => {
                return cx.spawn(async move |_| std::future::pending::<Result<T, String>>().await);
            }
            // The 429's message carries the reset second, exactly as a live
            // answer would, so the countdown renders offline.
            Some(FixtureState::RateLimit) => {
                return cx.spawn(async move |cx| {
                    cx.background_executor().timer(FIXTURE_DELAY).await;
                    let reset = ratelimit::aid_reset(ratelimit::now_secs());
                    ratelimit::note(reset);
                    Err(ratelimit::message(reset))
                });
            }
            None => {}
        }
        return cx.spawn(async move |cx| {
            cx.background_executor().timer(FIXTURE_DELAY).await;
            Ok(fixture())
        });
    }
    let Some(api) = client(cx) else {
        return cx.spawn(async move |_| Err(String::from("not signed in")));
    };
    let request_client = Arc::clone(&api);
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move { fetch::call_blocking(&api, call) })
            .await;
        cx.update(|cx| finish_request(cx, &request_client, result))
    })
}

fn finish_request<T>(
    cx: &mut App,
    request_client: &Arc<XClient>,
    result: anyhow::Result<T>,
) -> Result<T, String> {
    if !super::is_current_client(cx, request_client) {
        return Err(String::from("the session changed"));
    }
    if result.as_ref().err().is_some_and(fetch::is_auth_failure) {
        expire_session(cx);
    }
    result.map_err(|err| err.to_string())
}

/// Fixture profile: the signed-in sample account, a known sample author, or a
/// plausible offline account for any other handle.
fn fixture_user(screen_name: &str) -> User {
    let handle = screen_name.trim_start_matches('@');
    // The sample account answers to its own handle and to the "you" alias the
    // rail's profile route starts with.
    let me = fixtures::me();
    if handle.eq_ignore_ascii_case("you") || handle.eq_ignore_ascii_case(&me.screen_name) {
        return me;
    }
    // Two handles stand for x-web's account pages offline: one that does not
    // exist, and one X has suspended.
    if handle.eq_ignore_ascii_case("doesnotexist") {
        return User::default();
    }
    // Two more stand for the block states: the account the viewer blocked,
    // and the account that blocked the viewer.
    if handle.eq_ignore_ascii_case("blockedaccount") {
        return User {
            id: String::from("blockedaccount"),
            screen_name: String::from("blockedaccount"),
            name: String::from("Blocked Account"),
            blocking: true,
            ..User::default()
        };
    }
    if handle.eq_ignore_ascii_case("blockedbyaccount") {
        return User {
            id: String::from("blockedbyaccount"),
            screen_name: String::from("blockedbyaccount"),
            name: String::from("Blocked By Account"),
            blocked_by: true,
            ..User::default()
        };
    }
    if handle.eq_ignore_ascii_case("suspendedaccount") {
        return User {
            id: String::from("suspendedaccount"),
            screen_name: String::from("suspendedaccount"),
            suspended: true,
            ..User::default()
        };
    }
    // A sample with a long bio, so the hover card's growth to fit its content
    // can be captured and checked (the card has no height of its own).
    if handle.eq_ignore_ascii_case("longbio") {
        let mut user = offline_user(handle);
        user.name = String::from("Long Bio");
        user.bio = Some(String::from(
            "This account exists so the profile hover card has a bio it cannot \
             fit in one screen: a paragraph about offline UI development, a second \
             about the rich text renderer, and a third that keeps going. The card \
             grows with its content instead of clipping, and the placement rule \
             flips it above the pointer when the bottom of the window is close. \
             Nothing here is live data; it is the same sample text every fixture \
             page uses, repeated until the card is taller than a normal one. The \
             last line only exists to make the card cross the pointer's row.",
        ));
        return user;
    }
    let mut user = fixtures::sample_posts()
        .iter()
        .map(|post| post.author.clone())
        .chain(fixtures::sample_users())
        .find(|author| author.screen_name.eq_ignore_ascii_case(handle))
        .unwrap_or_else(|| offline_user(handle));
    // One sample account carries a banner, so x.com's /header_photo view has
    // offline data like the avatar view already had.
    if user.screen_name.eq_ignore_ascii_case("XEng") {
        user.banner_url = Some(String::from(
            "https://picsum.photos/seed/xrs-profile-banner/1500/500",
        ));
    }
    user
}

/// A plausible offline account for a handle the fixtures do not carry, so
/// fixture mode renders a full profile for any routed screen name.
fn offline_user(handle: &str) -> User {
    User {
        id: handle.to_owned(),
        name: handle.to_owned(),
        screen_name: handle.to_owned(),
        avatar_url: format!("https://unavatar.io/x/{handle}"),
        bio: Some(String::from("This profile is offline sample data.")),
        joined: Some(String::from("Joined March 2011")),
        followers_count: 12_400,
        following_count: 312,
        posts_count: 4_210,
        ..User::default()
    }
}

/// Fixture conversation: the focal sample post (matched by id, else the
/// first one) followed by two replies to it, with no further-replies cursor.
/// The same sample identity used by a fixture thread, kept as a bookmark.
pub(super) fn fixture_bookmarked_post(post_id: &str) -> Option<Post> {
    let samples = fixtures::sample_posts();
    let mut post = samples.get(sample_index(&samples, post_id))?.clone();
    post_id.clone_into(&mut post.id);
    post.bookmarked = true;
    Some(post)
}

/// Supplies one joined reply chain and a separate reply for fixture captures.
fn fixture_divider_replies(thread: &mut Vec<Post>, post_id: &str) {
    thread.truncate(2);
    for (index, (name, text)) in [
        ("sampleone", "First reply in one conversation."),
        ("sampletwo", "Second reply, connected to the first."),
        ("samplethree", "A separate reply to the original post."),
    ]
    .into_iter()
    .enumerate()
    {
        thread.push(Post {
            id: format!("{post_id}-divider-{index}"),
            author: offline_user(name),
            text: text.to_owned(),
            thread_index: index.min(1),
            thread_len: if index < 2 { 2 } else { 0 },
            ..Post::default()
        });
    }
}

fn fixture_thread(post_id: &str) -> TimelinePage {
    let samples = fixtures::sample_posts();
    let focal_ix = sample_index(&samples, post_id);
    let Some(source) = samples.get(focal_ix) else {
        return TimelinePage::default();
    };
    let mut focal = source.clone();
    // Feeds suffix fixture ids so every page row stays distinct; the
    // conversation keeps the id it was opened with, so engagement recorded
    // against the row applies here too.
    post_id.clone_into(&mut focal.id);
    let focal_handle = focal.author.screen_name.clone();
    // One anonymised ancestor above the focal post, so the conversation's
    // j/k selection has something to walk above it (ancestors, focal, replies).
    let mut parent = focal.clone();
    parent.id = format!("{post_id}-parent");
    parent.author = offline_user("sampleparent");
    parent.text = String::from("A sample parent post: the conversation opens with it.");
    parent.lang = None;
    parent.translation = None;
    parent.media.clear();
    parent.quoted = None;
    parent.metrics.replies = 2;
    let mut thread = vec![parent, focal];
    for (ix, source) in samples.iter().enumerate() {
        if thread.len() >= 3 {
            break;
        }
        if ix == focal_ix {
            continue;
        }
        let mut reply = source.clone();
        reply.id = format!("{post_id}-reply-{ix}");
        // The row draws "Replying to @handle", so fixtures carry the handle.
        reply.replying_to = Some(focal_handle.clone());
        thread.push(reply);
    }
    if crate::dev_aid::aid("XRS_THREAD_DIVIDER").is_some() {
        fixture_divider_replies(&mut thread, post_id);
    }
    // Screenshot aid: `XRS_THREAD_LONG=1` gives the first reply a body past
    // the row's line budget, so the post page's inline "Show more" has a row
    // to draw for a capture.
    if crate::dev_aid::aid("XRS_THREAD_LONG").is_some()
        && let Some(reply) = thread.get_mut(2)
    {
        reply.text = "A long reply that has to be folded by the row: ".to_owned()
            + &"the paragraphs keep going so the text passes the row's line budget and earns x-web's inline Show more link. ".repeat(4);
    }

    // Screenshot aid: `XRS_THREAD_MORE=1` leaves a reply cursor on the fixture
    // conversation, so the post page draws its "Show more replies" row for a
    // capture (a headless run cannot page the real one).
    let cursor = crate::dev_aid::aid("XRS_THREAD_MORE")
        .is_some()
        .then(|| String::from("fixture-more"));
    // Screenshot aid: `XRS_THREAD_PROMPT=spam` (or `hidden`) names the
    // conversation footer's prompt, so the post page draws x-web's spam/hidden
    // cell for a capture (a headless run cannot reach that cell live).
    let prompt = crate::dev_aid::value("XRS_THREAD_PROMPT").and_then(|kind| {
        let (kind, label) = match kind.trim().to_ascii_lowercase().as_str() {
            "spam" => (PromptKind::Spam, "Show probable spam"),
            "hidden" => (PromptKind::Hidden, "Show hidden replies"),
            _ => return None,
        };
        Some(PagePrompt {
            kind,
            label: String::from(label),
            cursor: Some(String::from("fixture-more")),
        })
    });
    let cursor = cursor.or_else(|| prompt.as_ref().and_then(|p| p.cursor.clone()));
    TimelinePage {
        posts: thread,
        cursor_bottom: cursor,
        prompt,
        ..TimelinePage::default()
    }
}

/// The sample a request id names: the exact post or the `-n` suffixed copy a
/// feed page rendered, falling back to the first sample.
fn sample_index(samples: &[Post], post_id: &str) -> usize {
    if let Some(ix) = samples.iter().position(|post| post.id == post_id) {
        return ix;
    }
    samples
        .iter()
        .position(|post| {
            post_id
                .strip_prefix(post.id.as_str())
                .is_some_and(|rest| rest.starts_with('-'))
        })
        .unwrap_or(0)
}

/// Reads the viewer's Community Notes enrollment, which decides whether the
/// note rating sheet offers its buttons.
pub fn fetch_note_contributor(cx: &mut App) -> Task<Result<NoteContributor, String>> {
    run_query(cx, NoteContributor::default, XClient::note_contributor)
}

/// Reads the inbox's paging cursors: the top boundary the mark-read call sends
/// and the bottom one a later page reads from.
pub fn fetch_notification_cursors(cx: &mut App) -> Task<Result<NotificationCursors, String>> {
    run_query(cx, || (None, None), XClient::notification_cursors)
}

/// Reads the account-wide quality filter for the Notifications settings pane.
pub fn fetch_quality_filter(cx: &mut App) -> Task<Result<bool, String>> {
    run_query(cx, || false, XClient::quality_filter)
}

/// Reads the account's current Drafts tab.
pub(crate) fn fetch_account_drafts(
    cx: &mut App,
) -> Task<Result<Vec<crate::api::drafts::AccountDraft>, String>> {
    run_query(cx, Vec::new, XClient::fetch_drafts)
}

/// Saves a new account draft or updates the original ID.
pub(crate) fn save_account_draft(
    id: Option<String>,
    draft: crate::data::ComposeDraft,
    cx: &mut App,
) -> Task<Result<String, String>> {
    run_write(cx, move |api| api.save_draft(id.as_deref(), &draft))
}

/// Removes exactly one draft from the account.
pub(crate) fn delete_account_draft(id: String, cx: &mut App) -> Task<Result<(), String>> {
    run_write(cx, move |api| api.delete_draft(id))
}

/// Reads the account's scheduled posts for the composer's Unsent posts list.
pub fn fetch_scheduled_posts(
    cx: &mut App,
) -> Task<Result<Vec<crate::data::ScheduledPost>, String>> {
    run_query(
        cx,
        fixtures::sample_scheduled_posts,
        XClient::fetch_scheduled,
    )
}

/// Saves one published edit, without sending it through the new-post flow.
pub(crate) fn update_published(
    original: Post,
    text: String,
    media: Vec<crate::api::upload::PostMedia>,
    cx: &mut App,
) -> Task<Result<Post, String>> {
    if use_fixtures(cx) {
        return cx.spawn(async move |_| {
            let mut post = original;
            post.text = text;
            post.edits_remaining = post.edits_remaining.saturating_sub(1);
            Ok(post)
        });
    }
    run_write(cx, move |api| {
        api.register_photo_descriptions(&media)?;
        let ids: Vec<_> = media.into_iter().map(|item| item.id).collect();
        let mut latest = api.edit_published(&original, &text, &ids)?;
        if latest.author.id.is_empty() {
            latest.author = original.author;
        }
        Ok(latest)
    })
}

/// Sends a text thread in one job so no child can run before its parent.
pub(crate) fn publish_thread(
    posts: Vec<String>,
    cx: &mut App,
) -> Task<Result<Vec<String>, String>> {
    run_write(cx, move |api| api.create_thread(&posts))
}

/// Edits one queued time without deleting or recreating the post.
pub(crate) fn edit_scheduled_post(
    post: crate::data::ScheduledPost,
    execute_at: i64,
    cx: &mut App,
) -> Task<Result<(), String>> {
    run_write(cx, move |api| api.edit_scheduled(&post, execute_at))
}

/// Deletes one scheduled post by the id the list named.
pub fn delete_scheduled_post(id: String, cx: &mut App) -> Task<Result<(), String>> {
    run_write(cx, move |api| api.delete_scheduled(&id))
}

/// Reads X's edit entitlement for the current viewer.
pub(super) fn fetch_edit_subscription(cx: &mut App) -> Task<Result<bool, String>> {
    run_query(cx, || true, XClient::can_edit_published)
}

/// Reads the viewer's location-in-posts preference before opening the picker.
pub(crate) fn fetch_geo_enabled(cx: &mut App) -> Task<Result<bool, String>> {
    run_query(cx, || true, XClient::geo_enabled)
}

/// Searches X's places for the composer's location sheet.
///
/// The reader has no geolocation provider, so the search term alone is sent;
/// x-web adds the browser's coordinates to rank places nearby.
pub fn search_places(query: &str, cx: &mut App) -> Task<Result<Vec<crate::data::Place>, String>> {
    let term = query.trim().to_owned();
    run_query(cx, Vec::new, move |api| api.search_places(&term, None))
}

#[cfg(test)]
mod tests {
    use super::{fixture_suggestions, fixture_thread, fixture_user};

    #[test]
    fn one_read_serves_every_asker_of_an_accounts_mutuals() {
        // Nothing read yet: a caller would have to make the read.
        assert!(super::cached_mutuals("cache-test-user").is_none());
        super::remember_mutuals("cache-test-user", &[crate::data::fixtures::me()]);
        // The next asker (the header, the hover card, the tab strip) gets the
        // same answer without another read.
        let first = super::cached_mutuals("cache-test-user").expect("cached");
        let second = super::cached_mutuals("cache-test-user").expect("cached");
        assert_eq!(first.len(), 1);
        assert_eq!(second.len(), 1);
        // An empty answer is remembered too, so a page with no mutuals does
        // not ask again.
        super::remember_mutuals("cache-test-empty", &[]);
        assert_eq!(
            super::cached_mutuals("cache-test-empty").map(|users| users.len()),
            Some(0)
        );
        // Another account is a different answer.
        assert!(super::cached_mutuals("cache-test-other").is_none());
        super::clear_mutuals();
        assert!(super::cached_mutuals("cache-test-user").is_none());
    }

    #[test]
    fn the_mutuals_cache_starts_over_instead_of_growing() {
        super::clear_mutuals();
        let me = crate::data::fixtures::me();
        for ix in 0..super::MUTUALS_LIMIT + 3 {
            super::remember_mutuals(&format!("account-{ix}"), std::slice::from_ref(&me));
        }
        let kept = super::cached_mutual_count();
        assert!(kept <= super::MUTUALS_LIMIT, "kept {kept}");
        // The last answer asked for is the one still there.
        let last = super::MUTUALS_LIMIT + 2;
        assert!(super::cached_mutuals(&format!("account-{last}")).is_some());
        super::clear_mutuals();
    }

    #[test]
    fn a_different_viewer_drops_the_mutuals_cache() {
        super::sync_viewer(Some("viewer-a"));
        super::remember_mutuals("some-account", &[crate::data::fixtures::me()]);
        // The same account again keeps the answer.
        super::sync_viewer(Some("viewer-a"));
        assert!(super::cached_mutuals("some-account").is_some());
        // A different signed-in id drops it, even without a sign-out.
        super::sync_viewer(Some("viewer-b"));
        assert!(super::cached_mutuals("some-account").is_none());
        // Signing out drops it too.
        super::remember_mutuals("some-account", &[]);
        super::sync_viewer(None);
        assert!(super::cached_mutuals("some-account").is_none());
    }

    #[test]
    fn fixture_user_resolves_you_sample_authors_and_unknown_handles() {
        // The sample account keeps the "you" alias and answers to its own
        // handle too.
        assert_eq!(fixture_user("you").screen_name, "sampleperson");
        assert_eq!(fixture_user("sampleperson").screen_name, "sampleperson");
        assert_eq!(fixture_user("@XEng").screen_name, "XEng");
        let unknown = fixture_user("someoneelse");
        assert_eq!(unknown.screen_name, "someoneelse");
        assert_eq!(unknown.id, "someoneelse");
    }

    #[test]
    fn the_long_bio_fixture_grows_the_hover_card() {
        // The hover card has no height of its own: this sample's bio is long
        // enough that the card grows past a normal one (it laid out 567px in
        // the capture), which is what the placement test uses.
        let user = fixture_user("longbio");
        assert_eq!(user.screen_name, "longbio");
        assert_eq!(user.name, "Long Bio");
        let bio = user.bio.as_deref().expect("the sample has a bio");
        assert!(
            bio.chars().count() > 400,
            "bio is {} chars",
            bio.chars().count()
        );
    }

    #[test]
    fn a_suffixed_feed_id_keeps_the_sample_and_its_own_id() {
        let samples = crate::data::fixtures::sample_posts();
        let sample = samples.first().expect("a sample post").clone();
        // Feeds render the sample repeated with a "-n" suffix per page row.
        let thread = fixture_thread(&format!("{}-7", sample.id));
        // The conversation opens with its anonymised ancestor, then the focal
        // post the route named, then the replies.
        assert_eq!(thread.posts[0].author.screen_name, "sampleparent");
        let focal = thread.posts.get(1).expect("a focal post");
        assert_eq!(focal.id, format!("{}-7", sample.id));
        assert_eq!(focal.author.screen_name, sample.author.screen_name);
        assert_eq!(
            thread.posts.len(),
            3,
            "an ancestor, the focal and one reply"
        );
    }

    #[test]
    fn fixture_suggestions_are_distinct_and_bounded() {
        let three = fixture_suggestions(3);
        assert_eq!(three.len(), 3);
        assert!(
            three
                .windows(2)
                .all(|pair| pair[0].screen_name != pair[1].screen_name),
            "suggestions must be distinct people"
        );
        assert!(fixture_suggestions(0).is_empty());
        assert_eq!(
            fixture_suggestions(999).len(),
            crate::data::fixtures::sample_posts().len(),
            "there are only as many authors as sample posts"
        );
    }

    #[test]
    fn fixture_thread_opens_with_an_ancestor_then_the_focal_post_and_its_replies() {
        let samples = crate::data::fixtures::sample_posts();
        let focal_id = samples.first().expect("a sample post").id.clone();
        let thread = fixture_thread(&focal_id);
        assert_eq!(thread.posts[0].author.screen_name, "sampleparent");
        assert_eq!(thread.posts[1].id, focal_id, "the focal post follows it");
        let focal_handle = thread.posts[1].author.screen_name.clone();
        assert!(
            thread.posts[2..]
                .iter()
                .all(|post| post.replying_to.as_deref() == Some(focal_handle.as_str()))
        );
        assert_eq!(thread.cursor_bottom, None);
        // The thread keeps every field of the sample it clones, including a
        // restricted post's reply audience.
        let third = samples.get(3).expect("a fourth sample");
        let focused = fixture_thread(&third.id);
        assert_eq!(
            focused.posts[0].reply_limit.as_deref(),
            third.reply_limit.as_deref(),
            "the focal post keeps its reply audience"
        );
    }
}
