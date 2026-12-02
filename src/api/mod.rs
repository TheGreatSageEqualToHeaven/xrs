//! Blocking X private web API client.
#![expect(
    dead_code,
    reason = "the desktop UI has not wired the client actions yet"
)]
//!
//! Contract:
//! ```text
//! XClient::new, session, home_timeline, user_by_screen_name, user_posts,
//! post_detail, search, bookmarks, trends, notifications, set_like,
//! set_repost, set_bookmark, set_follow, create_post
//! ```
pub mod compose;
pub use compose::NewPost;
pub(crate) mod drafts;
pub mod feedback;
pub(crate) mod gifs;
mod jetfuel;
pub mod parse;
pub(crate) mod qids;
pub(crate) mod txid;
pub mod upload;
use crate::data::models::BirthdayVisibility;
use crate::data::{
    models::{
        BadgeCounts, Community, CommunityAbout, CommunityPeopleTab, ConnectionsTab, Conversation,
        ExploreTab, ExploreTimeline, List, ListChoice, ListsOverview, NoteContributor, NoteRating,
        NoteRatingLevel, NotificationItem, Post, ReplyAudience, SearchProduct, TimelinePage, Trend,
        Typeahead, User,
    },
    session::Session,
};
use anyhow::{Result, anyhow};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use log::{debug, warn};
use parking_lot::Mutex;
use reqwest::{
    Url,
    blocking::Client,
    header::{COOKIE, HeaderMap, HeaderValue, USER_AGENT},
    redirect::Policy,
};
use serde_json::{Value, json};
use std::{fs, path::Path};

use self::qids::QueryIdCache;

#[derive(Debug, thiserror::Error)]
/// Typed failures returned for X authentication, rate-limit, WAF and GraphQL responses.
pub enum ApiError {
    #[error("X request was rejected by the WAF (404); transaction signature may be stale")]
    Waf404,
    #[error("X rate limit exceeded; reset at {reset}")]
    RateLimit { reset: String },
    #[error("X authentication expired or was rejected ({status})")]
    Auth { status: u16 },
    #[error("X API returned HTTP {status}: {body}")]
    Http { status: u16, body: String },
    #[error("X GraphQL errors: {0}")]
    Graphql(String),
}

/// Which of a community's timelines to read: its ranked Top view, its Latest
/// view or its media grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommunityRanking {
    Top,
    Latest,
    Media,
}

impl CommunityRanking {
    /// The `rankingMode` value X's community timeline takes, when the tab
    /// reads that operation at all.
    ///
    /// X's community sorts are Relevance, Recency and Likes (its web client's
    /// sort record); the tabs are Top (Relevance) and Latest (Recency), and the
    /// Media grid has its own operation with no ranking. Sending "Latest" was
    /// rejected by X until this mapping existed.
    pub fn ranking_mode(self) -> Option<&'static str> {
        match self {
            Self::Top => Some("Relevance"),
            Self::Latest => Some("Recency"),
            Self::Media => None,
        }
    }
}

const QIDS: &[(&str, &str)] = &[
    ("HomeTimeline", "KmJCeZ__ef1fNos7tKN_fg"),
    ("HomeLatestTimeline", "IVA5BUbeYPTrpYekQH7jiA"),
    ("UserTweets", "7_KBXBpG0zBPRN6UCIV0-w"),
    ("UserTweetsAndReplies", "bnsYxFljT6y98rFwiGr3fw"),
    ("UserRepostsTimeline", "bWzOK-jDN4SYVcF6AQ22Qw"),
    ("UserMedia", "QWOimofaocjeRda7Tm5pNA"),
    ("UserHighlightsTweets", "vukXwNm6argozncYmHqZDQ"),
    ("UserSuperFollowTweets", "ytLS5NE_Bm3wQBztZWFtAQ"),
    ("Likes", "ZjyvI1V9gajq5eclHCObzA"),
    ("UserByScreenName", "AMIBMjtxEEATh4z8V9GtRg"),
    // The About screen's read, from the bundle's own relay params.
    ("AboutAccountQuery", "TzOG2twZEfhr9KmClvVVqA"),
    // Source: fa0311/twitter-openapi placeholder.json, fetched 2026-11-29.
    ("UserByRestId", "mxaYWwt52eAb6OAzYHMVzg"),
    ("TweetDetail", "dQDdKtt882nl-Km98FJGSQ"),
    ("SearchTimeline", "vLHjqbDv7TPFMBkIIO1nOA"),
    // X web's Reposts timeline from the cached operation table (1 Dec 2026).
    ("Retweeters", "VzgCyBwfqzAvPjK2E4U2vA"),
    ("Bookmarks", "fjf5b5Lu82lYMSBRhppK2g"),
    // Bookmark folders, from the x-web bundle captured 1 Dec 2026: the
    // viewer's folder slice, one folder's timeline and "Clear all".
    ("BookmarkFoldersSlice", "i78YDd0Tza-dV4SYs58kRg"),
    ("BookmarkFolderTimeline", "nz7Djl5BU-GrZck9H4HnUA"),
    ("BookmarksAllDelete", "skiACZKC1GDYli-M8RzEPQ"),
    // Bookmark folder edits and the "Add to Folder" put/remove, from the same
    // captured bundle (they are Relay mutations with no feature switches).
    ("createBookmarkFolder", "6Xxqpq8TM_CREYiuof_h5w"),
    ("EditBookmarkFolder", "a6kPp1cS1Dgbsjhapz1PNw"),
    ("DeleteBookmarkFolder", "2UTTsO-6zs93XqlEUZPsSg"),
    ("bookmarkTweetToFolder", "4KHZvvNbHNf07bsgnL9gWA"),
    ("RemoveTweetFromBookmarkFolder", "2Qbj9XZvtUvyJB4gFwWfaA"),
    ("ListsManagementPageTimeline", "HeY9oqJxWKHSTCoBXaWnHg"),
    ("ListLatestTweetsTimeline", "UMc_lPEeKz_WiKSY8ZT7yw"),
    ("ListByRestId", "T-YE5ZY0cd0UVtWu8AP04Q"),
    // The list's members dialog and its followers page; read-only
    // (fa0311/twitter-openapi, 2026-11-30 and 1 Dec 2026).
    ("ListMembers", "vgA6FHTOKJQ1rJ7iiHc0xw"),
    ("ListSubscribers", "QSCka9VX6mjOARoPtihe0Q"),
    ("CommunitiesExploreTimeline", "avFDyRH_Xk0blLaKBb6gkA"),
    ("CommunityTweetsTimeline", "bKYFeT4aNUQDMHx4gyXIoQ"),
    ("CommunityMediaTimeline", "m_IF9tFIf_iDPaRbree99g"),
    ("CommunitiesFetchOneQuery", "WP5rIK_ORn3JzCDlDzC1Cg"),
    ("CommunityAboutTimeline", "K05dSl4ojiEs2GConYTQeA"),
    ("membersSliceTimeline_Query", "woAp_YdzAdqnWDrqLTNpAw"),
    ("GetUserClaims", "AqTNiqohgRK_0DarLzqUvg"),
    ("CreateTweet", "wR5Z_lEibLvkew3tF9w-Sg"),
    // Saved x-web GIF picker chunk 45963.
    ("GifSearch", "bKYBmwqIxMGZv04iU_lLWg"),
    ("GifEnumerateCategory", "LtO2mAjgSf_RwA51ACMbkA"),
    // The composer's poll cards, scheduled posts and place search (x-web bundle,
    // 1 Dec 2026: the Drafts/Scheduled chunk carries these three ids).
    ("CreateScheduledTweet", "LCVzRQGxOaGnOnYH01NQXg"),
    ("FetchScheduledTweets", "H2elmT2R9DLhWoo0DZFNkA"),
    ("EditScheduledTweet", "_mHkQ5LHpRRjSXKOcG6eZw"),
    ("DeleteScheduledTweet", "CTOVqej0JBXAZSwkp1US0g"),
    ("CreateDraftTweet", "cH9HZWz_EW9gnswvA4ZRiQ"),
    ("FetchDraftTweets", "L9RqKWmAWxK6vGtR3Qdsxw"),
    ("EditDraftTweet", "JIeXE-I6BZXHfxsgOkyHYQ"),
    ("DeleteDraftTweets", "h0rzaIYc9-v3zTQvx1J8OA"),
    ("FavoriteTweet", "lI07N6Otwv1PhnEgXILM7A"),
    ("UnfavoriteTweet", "ZYKSe-w7KEslx3JhSIk5LA"),
    ("CreateRetweet", "mbRO74GrOvSfRcJnlMapnQ"),
    ("DeleteRetweet", "ZyZigVsNiFO6v1dEks1eWg"),
    ("CreateBookmark", "aoDbu3RHznuiSkQ9aNM67Q"),
    ("DeleteBookmark", "Wlmlj2-xzyS1GN3a6cj-mQ"),
    ("DeleteTweet", "nxpZCY2K-I6QoFHAHeojFQ"),
    // Reply-audience writes, from the x-web bundle captured 2026-11-30.
    ("ConversationControlChange", "JWeo7tCAhI_HwcuPcL4JrQ"),
    ("ConversationControlDelete", "OoMO_aSZ1ZXjegeamF9QmA"),
    // Pin/unpin ids from public clients (twikit/tweety); the fetched table wins
    // when it carries them.
    ("PinTweet", "VIHsNu89pK-kW35JpHq7Xw"),
    ("UnpinTweet", "BhKei844ypCyLYCg0nwigw"),
    // The current bundle's Relay persisted unpin, found offline in the profile
    // caches: operation `unpinTweetMutation` takes {tweetId}.
    ("unpinTweetMutation", "L5kEIFZ9TlPrs0S17s5vXA"),
    ("FollowersYouKnow", "N-5YQGqcnNO164XwsevHCA"),
    ("ConnectTabTimeline", "A_0eI5aoTb8yUzDUzwm5y"),
    // Explore page and its tabs (fa0311/twitter-openapi, fetched 2026-11-30).
    ("ExplorePage", "CVExg1KY6Ec9BioRBbI8Jg"),
    // The sidebar's trends card, from x-web's own operation table
    // (abs.twimg.com x-web bundle, 2026-11-30).
    ("ExploreSidebar", "cM7LCaFTQnUWRA1jMWH6Pg"),
    ("GenericTimelineById", "UToImY30uYcerTaw8gu21w"),
    // Profile connection lists (fa0311/twitter-openapi, fetched 2026-11-30).
    ("Following", "eDqlbOS46zda8jDT8dEQ_Q"),
    ("Followers", "Xe3y9_ndZ9-RtWz8zd_wpg"),
    ("BlueVerifiedFollowers", "HP_mH6gi0qyrYpnRxVovew"),
    // List writes and community membership. The ids come from the query-id
    // registry x-web's own bundle carries (queryId/operationName pairs in the
    // Code Cache chunks), because the account's list pages now run on GraphQL
    // rather than the legacy 1.1 endpoints.
    ("CreateList", "zdGzorOEOslDL4XEbe2INw"),
    ("UpdateList", "oe5s3-_kb6-t8iFv4hLH3A"),
    ("DeleteList", "UnN9Th1BDbeLjpgjGSpL3Q"),
    ("ListOwnerships", "f1u5dCI80zd4-YFYSkVCVQ"),
    ("ListAddMember", "-Kf1YVC1rNKkPvPFk7YXZw"),
    ("ListRemoveMember", "_2o1-wSMWGFSi5HUscn1Hw"),
    ("ListSubscribe", "k5mwUiaPTQ_Hhr8DNXQ5YA"),
    ("ListUnsubscribe", "HwX1NRCSksXzmpolnY0Xhw"),
    ("JoinCommunity", "3jItWhb1PKC9lute3hWWXA"),
    ("LeaveCommunity", "0qehtlwzUschfhKTAv0lKQ"),
    // A profile's Lists page: the lists it created (ListOwnerships) and the
    // lists it is on (CombinedLists) (fa0311/twitter-openapi, 2026-11-30).
    ("CombinedLists", "r4OjZGZWNqdV6smWr30C3w"),
    // Pinning a List to the profile's pinned timelines (x-web's Pin List /
    // Unpin List button; the operation takes the timeline id and its type).
    ("PinTimeline", "qaz5JhPxqI3UqAgkTpsGyQ"),
    ("UnpinTimeline", "u_Nxpj-y-PoTFHEM9saz2Q"),
    // Joining a community that needs approval (the "Ask to join" pill).
    ("RequestToJoinCommunity", "QclqoN95uHtO18c5AFihUw"),
    // Community Notes rating (x-web's birdwatch bundle: the sheet's submit and
    // its "edit" row, plus the viewer profile that says who may rate).
    ("BirdwatchCreateRating", "gbshFt1Vmddrlio4vHWhhQ"),
    ("BirdwatchDeleteRating", "OpvCOyOoQClUND66zDzrnA"),
    (
        "BirdwatchFetchAuthenticatedUserProfile",
        "kD74-qBfrdRT5rO9YOl57g",
    ),
];
/// The legacy friends endpoints, the only follow writes X still serves
/// (the GraphQL `FollowUser` operation is retired for cookie clients).
const FRIENDSHIPS_CREATE_URL: &str = "https://x.com/i/api/1.1/friendships/create.json";
const FRIENDSHIPS_DESTROY_URL: &str = "https://x.com/i/api/1.1/friendships/destroy.json";

/// The legacy endpoint behind the Edit profile modal's Save button.
const UPDATE_PROFILE_URL: &str = "https://x.com/i/api/1.1/account/update_profile.json";

/// The strato path behind x-web's bio translation: the account's id, the
/// destination left to the account and Google as the source.
fn translate_profile_url(user_id: &str) -> String {
    format!(
        "https://x.com/i/api/1.1/strato/column/None/profileUserId={user_id},destinationLanguage=None,translationSource=Some(Google)/translation/service/translateProfile"
    )
}

/// The translated bio out of either answer shape: x.com nests it under
/// `profileTranslation`, while the post translator's answer is flat.
fn profile_translation(answer: &Value) -> Option<String> {
    let answer = answer.get("profileTranslation").unwrap_or(answer);
    answer
        .get("translation")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// The legacy mute endpoints behind the profile menu's Mute/Unmute rows.
const MUTES_CREATE_URL: &str = "https://x.com/i/api/1.1/mutes/users/create.json";
const MUTES_DESTROY_URL: &str = "https://x.com/i/api/1.1/mutes/users/destroy.json";

/// The legacy block endpoints behind the profile menu's Block/Unblock rows.
const BLOCKS_CREATE_URL: &str = "https://x.com/i/api/1.1/blocks/create.json";
const BLOCKS_DESTROY_URL: &str = "https://x.com/i/api/1.1/blocks/destroy.json";

/// The `ConnectTabTimeline` context that asks for the creators list
/// (`/i/connect_people?is_creator_only=true`'s own parameter).
pub(crate) const CREATOR_CONTEXT: &str = "{\"is_creator_only\":true}";

/// The account-timeline operations, which all send the `withVoice` switch.
const USER_TIMELINE_OPS: [&str; 7] = [
    "UserTweets",
    "UserTweetsAndReplies",
    "UserRepostsTimeline",
    "UserMedia",
    "UserHighlightsTweets",
    "UserSuperFollowTweets",
    "Likes",
];

/// Where the current query ids are published.
const ID_TABLE_URL: &str = "https://raw.githubusercontent.com/fa0311/twitter-openapi/refs/heads/main/src/config/placeholder.json";

/// The hosts a session request may be redirected to: X's own service hosts.
///
/// The session client attaches the account's cookies, bearer token and
/// `x-csrf-token` to every request, so a redirect that leaves these hosts
/// would hand the account to another site. Nothing was found that relies on
/// a redirect off them.
const SESSION_REDIRECT_HOSTS: [&str; 4] = ["x.com", "api.x.com", "upload.x.com", "caps.x.com"];

/// Whether the session client may follow a redirect to `url`.
///
/// Only https on a host X serves from, on its default port: a same-host
/// http downgrade or another site is refused.
fn redirect_target_allowed(url: &Url) -> bool {
    let host = url
        .host_str()
        .map(|host| host.trim_end_matches('.').to_ascii_lowercase());
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && host.is_some_and(|host| SESSION_REDIRECT_HOSTS.contains(&host.as_str()))
}

/// The redirect policy the session client is built with.
///
/// Each hop is checked before it is followed, and one that leaves X's hosts
/// fails the request instead of continuing without the headers: X's endpoints
/// do not redirect across hosts, so a refusal is a bug worth seeing.
fn session_redirect_policy() -> Policy {
    Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            attempt.stop()
        } else if redirect_target_allowed(attempt.url()) {
            attempt.follow()
        } else {
            attempt.error("a redirect left x.com")
        }
    })
}

/// User agent used when the login flow did not record the `WebView`'s own.
const FALLBACK_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36";
/// How a response that carries a GraphQL `errors` array is treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GraphqlErrors {
    /// Any GraphQL error fails the call: writes, and reads whose page must be
    /// whole.
    Fatal,
    /// The body is kept and the errors are logged: some page operations answer
    /// the whole page beside an error for one field.
    Tolerant,
    /// Only X's banner-media decode failure is tolerated: `CreateList` applies
    /// the write and then fails to serialise `default_banner_media_results`,
    /// so the mutation stands while any other refusal still fails.
    BannerDecode,
}

/// A thread-safe blocking client for the logged-in X web API.
pub struct XClient {
    http: Client,
    /// A plain client for public assets: the session client's bearer token
    /// makes GitHub answer 404, so the id table must be fetched without it.
    assets: Client,
    session: Mutex<Session>,
    qids: QueryIdCache,
    txids: txid::TransactionIds,
    /// The status and rate-limit headers of the last response, for the
    /// read-only probe (the `XRS_PROBE=home` branch in main).
    last_response: Mutex<LastResponse>,
}

/// What the last HTTP response carried, for the read-only probe.
#[derive(Debug, Clone, Default)]
pub struct LastResponse {
    /// The HTTP status, or 0 before any response.
    pub status: u16,
    /// The x-rate-limit-reset header, when the response carried it.
    pub reset: Option<String>,
    /// The x-rate-limit-remaining header, when the response carried it.
    pub remaining: Option<String>,
    /// The x-rate-limit-limit header, when the response carried it.
    pub limit: Option<String>,
}

impl XClient {
    /// The last response's status and rate-limit headers.
    pub fn last_response(&self) -> LastResponse {
        self.last_response.lock().clone()
    }
}
impl XClient {
    /// Creates a client from a session captured by the application login flow.
    pub fn new(session: Session) -> Result<Self> {
        let mut h = HeaderMap::new();
        h.insert("authorization",HeaderValue::from_static(concat!("Bearer ","AAAAAAAAAAAAAAAAAAAAANRILgAAAAAAnNwIzUejRCOuH5E6I8xnZz4puTs%3D1Zv7ttfk8LF81IUq16cHjhLTvJu4FA33AGWWjCpTnA")));
        h.insert("x-csrf-token", HeaderValue::from_str(&session.ct0)?);
        h.insert(
            "x-twitter-auth-type",
            HeaderValue::from_static("OAuth2Session"),
        );
        h.insert("x-twitter-active-user", HeaderValue::from_static("yes"));
        h.insert("x-twitter-client-language", HeaderValue::from_static("en"));
        h.insert("referer", HeaderValue::from_static("https://x.com/"));
        h.insert("origin", HeaderValue::from_static("https://x.com"));
        let user_agent = session
            .user_agent
            .clone()
            .unwrap_or_else(|| FALLBACK_USER_AGENT.to_owned());
        h.insert(USER_AGENT, HeaderValue::from_str(&user_agent)?);
        let mut cookies = vec![
            format!("auth_token={}", session.auth_token),
            format!("ct0={}", session.ct0),
        ];
        if let Some(t) = &session.twid {
            cookies.push(format!("twid={t}"));
        }
        for (k, v) in &session.extra_cookies {
            cookies.push(format!("{k}={v}"));
        }
        h.insert(COOKIE, HeaderValue::from_str(&cookies.join("; "))?);
        Ok(Self {
            http: Client::builder()
                .redirect(session_redirect_policy())
                .default_headers(h)
                .build()?,
            assets: Client::builder()
                .default_headers({
                    let mut headers = HeaderMap::new();
                    headers.insert(USER_AGENT, HeaderValue::from_str(&user_agent)?);
                    headers
                })
                .build()?,
            session: Mutex::new(session),
            last_response: Mutex::new(LastResponse::default()),
            qids: QueryIdCache::new(qids::MEMORY_TTL_SECS, Some(qids::cache_path())),
            txids: txid::TransactionIds::new(&user_agent)?,
        })
    }
    /// Returns the session with the latest rotated CSRF token.
    pub fn session(&self) -> Session {
        self.session.lock().clone()
    }
    fn request(&self, op: &str, vars: Value) -> Result<Value> {
        let q = self.query_id(op)?;
        let url = format!("https://x.com/i/api/graphql/{q}/{op}");
        let mut vars = vars;
        // Every account timeline the web client requests sets this switch.
        if USER_TIMELINE_OPS.contains(&op) {
            vars["withVoice"] = json!(false);
        }
        if op == "TweetDetail" {
            vars["withBirdwatchNotes"] = json!(false);
            vars["withCommunity"] = json!(false);
            vars["withVoice"] = json!(false);
        }
        self.authenticated_get(
            op,
            &url,
            &[
                ("variables", vars.to_string()),
                ("features", self.features(op).to_string()),
            ],
        )
    }

    /// Sends one GraphQL read whose payload survives GraphQL warnings: some
    /// page operations answer with the whole page and a non-fatal error.
    fn request_tolerant(&self, op: &str, vars: Value) -> Result<Value> {
        let q = self.query_id(op)?;
        let url = format!("https://x.com/i/api/graphql/{q}/{op}");
        let query = [
            ("variables", vars.to_string()),
            ("features", self.features(op).to_string()),
        ];
        self.read_get(op, &url, &query, GraphqlErrors::Tolerant)
    }

    fn authenticated_get(&self, op: &str, url: &str, query: &[(&str, String)]) -> Result<Value> {
        self.read_get(op, url, query, GraphqlErrors::Fatal)
    }

    /// Sends an authenticated GET; `errors` decides what a GraphQL error does.
    fn read_get(
        &self,
        op: &str,
        url: &str,
        query: &[(&str, String)],
        errors: GraphqlErrors,
    ) -> Result<Value> {
        let path = Url::parse(url)?.path().to_owned();
        let tid = self.txids.generate("GET", &path)?;
        let session = self.session();
        let resp = self
            .http
            .get(url)
            .query(query)
            .header("cookie", session_cookies(&session))
            .header("x-csrf-token", session.ct0.clone())
            .header("x-client-transaction-id", tid)
            .send()
            .map_err(reqwest::Error::without_url)?;
        self.read_response_with(op, &path, resp, errors)
    }

    /// Sends one GraphQL mutation.
    ///
    /// X accepts a mutation only as a POST whose JSON body carries the
    /// variables and the query id, signed with a transaction id computed for
    /// POST. The same operation sent with GET is rejected with HTTP 406
    /// ("GET requests only allow query operations"), which used to make every
    /// toggle fail and roll back.
    fn authenticated_post(&self, op: &str, url: &str, body: &Value) -> Result<Value> {
        self.authenticated_post_with(op, url, body, GraphqlErrors::Fatal)
    }

    /// Sends one GraphQL mutation, choosing what a GraphQL `errors` array does
    /// to its answer (see [`GraphqlErrors`]).
    fn authenticated_post_with(
        &self,
        op: &str,
        url: &str,
        body: &Value,
        errors: GraphqlErrors,
    ) -> Result<Value> {
        let path = Url::parse(url)?.path().to_owned();
        let tid = self.txids.generate("POST", &path)?;
        let session = self.session();
        let resp = self
            .http
            .post(url)
            .header("cookie", session_cookies(&session))
            .header("x-csrf-token", session.ct0.clone())
            .header("x-client-transaction-id", tid)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .map_err(reqwest::Error::without_url)?;
        self.read_response_with(op, &path, resp, errors)
    }

    /// Posts a JSON body whose transaction id is signed with a path of the
    /// caller's choosing (the legacy and strato families are signed after the
    /// `/i/api` prefix, which x-web carries in its client's host).
    fn authenticated_post_signed(
        &self,
        op: &str,
        url: &str,
        body: &Value,
        sign_path: &str,
    ) -> Result<Value> {
        let tid = self.txids.generate("POST", sign_path)?;
        let session = self.session();
        let resp = self
            .http
            .post(url)
            .header("cookie", session_cookies(&session))
            .header("x-csrf-token", session.ct0.clone())
            .header("x-client-transaction-id", tid)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .map_err(reqwest::Error::without_url)?;
        self.read_response(op, url, resp)
    }

    /// Posts a form body whose transaction id is signed with a path of the
    /// caller's choosing.
    ///
    /// x-web's api client carries `/i/api` in its *host*, so the path it signs
    /// for the legacy and `/2` families starts at `/1.1/…` or `/2/…` even
    /// though the request URL includes the prefix. The guide endpoints below
    /// are signed that way, which the server enforces with HTTP 400 (code 214)
    /// when the prefix is included.
    fn authenticated_form_post_signed(
        &self,
        op: &str,
        url: &str,
        form: &[(&str, String)],
        sign_path: &str,
    ) -> Result<Value> {
        let tid = self.txids.generate("POST", sign_path)?;
        let session = self.session();
        let resp = self
            .http
            .post(url)
            .header("cookie", session_cookies(&session))
            .header("x-csrf-token", session.ct0.clone())
            .header("x-client-transaction-id", tid)
            .form(form)
            .send()
            .map_err(reqwest::Error::without_url)?;
        self.read_response(op, url, resp)
    }

    /// Sends one legacy REST request whose body is form-encoded.
    ///
    /// The 1.1 endpoints (`friendships`, ...) reject a JSON body: the web
    /// client posts the same `user_id=...&include_profile_interstitial_type=1`
    /// pairs a browser form would, signed like every other write.
    fn authenticated_form_post(
        &self,
        op: &str,
        url: &str,
        form: &[(&str, String)],
    ) -> Result<Value> {
        let path = Url::parse(url)?.path().to_owned();
        let tid = self.txids.generate("POST", &path)?;
        let session = self.session();
        let resp = self
            .http
            .post(url)
            .header("cookie", session_cookies(&session))
            .header("x-csrf-token", session.ct0.clone())
            .header("x-client-transaction-id", tid)
            .form(form)
            .send()
            .map_err(reqwest::Error::without_url)?;
        self.read_response(op, &path, resp)
    }

    /// Notes a rotated CSRF cookie and turns X statuses and GraphQL errors
    /// into typed failures.
    fn read_response(
        &self,
        op: &str,
        path: &str,
        resp: reqwest::blocking::Response,
    ) -> Result<Value> {
        self.read_response_with(op, path, resp, GraphqlErrors::Fatal)
    }

    /// The shared response reader; `errors` decides what a GraphQL error means.
    ///
    /// A page operation can answer its whole page beside a non-fatal error for
    /// one field (the lists overview and the Lists search tab both do, because
    /// strato fails to decode one banner). Such reads keep the body and log the
    /// messages; writes and strict reads still fail, so a refused mutation is
    /// never mistaken for a successful one.
    fn read_response_with(
        &self,
        op: &str,
        path: &str,
        resp: reqwest::blocking::Response,
        errors: GraphqlErrors,
    ) -> Result<Value> {
        for c in &resp.headers().get_all(reqwest::header::SET_COOKIE) {
            if let Ok(v) = c.to_str()
                && let Some(val) = v.strip_prefix("ct0=").and_then(|x| x.split(';').next())
            {
                val.clone_into(&mut self.session.lock().ct0);
            }
        }
        let status = resp.status();
        let header = |name: &str| {
            resp.headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
        };
        let reset = header("x-rate-limit-reset");
        {
            let mut last = self.last_response.lock();
            last.status = status.as_u16();
            last.reset.clone_from(&reset);
            last.remaining = header("x-rate-limit-remaining");
            last.limit = header("x-rate-limit-limit");
        }
        let body = resp.text().unwrap_or_default();
        dump_response(path, &body);
        let size = body.len();
        debug!("{op} answered HTTP {} with {size} bytes", status.as_u16());
        if status == reqwest::StatusCode::NOT_FOUND && body.is_empty() {
            // A stale transaction id or query id looks exactly like this to
            // the WAF, so both caches drop their state and the next request
            // signs a new one.
            self.txids.invalidate();
            self.qids.invalidate();
            return Err(ApiError::Waf404.into());
        }
        if status.as_u16() == 429 {
            return Err(ApiError::RateLimit {
                reset: reset.unwrap_or_else(|| String::from("unknown")),
            }
            .into());
        }
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(ApiError::Auth {
                status: status.as_u16(),
            }
            .into());
        }
        if !status.is_success() {
            return Err(ApiError::Http {
                status: status.as_u16(),
                body: truncated_body(body),
            }
            .into());
        }
        // A write that answers with no body is a success (the settings and
        // feedback endpoints answer HTTP 200 and nothing else).
        let v: Value = if body.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&body)?
        };
        if let Some(e) = v
            .get("errors")
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty())
        {
            let reported = serde_json::to_string(e)?;
            if is_invalid_query(&reported) {
                self.qids.invalidate();
            }
            match errors {
                GraphqlErrors::Fatal => return Err(ApiError::Graphql(reported).into()),
                GraphqlErrors::Tolerant => warn!(
                    "{op} answered non-fatal GraphQL errors beside its page: {}",
                    error_messages(&v)
                ),
                GraphqlErrors::BannerDecode => {
                    if !banner_decode_only(e) {
                        return Err(ApiError::Graphql(reported).into());
                    }
                    warn!("{op} applied its write beside the banner-media decode error");
                }
            }
        }
        Ok(v)
    }
    /// The query id for an operation.
    ///
    /// The on-disk copy answers first (no network), then one fetch of the
    /// remote table per process fills in anything missing, and the ids
    /// compiled into the client are the last resort.
    fn query_id(&self, op: &str) -> Result<String> {
        let now = qids::now_secs();
        self.qids.load_disk(now);
        if !self.qids.is_fresh(now) && self.qids.may_fetch(now) {
            self.refresh_query_ids(now);
        }
        if let Some(id) = self.qids.get(op) {
            return Ok(id);
        }
        if let Some((_, id)) = QIDS.iter().find(|(name, _)| *name == op) {
            return Ok((*id).to_owned());
        }
        // An operation neither table knows: the signed-in web bundle is the
        // same source a rotated id comes from, and the id it answers is kept
        // for the rest of the process.
        if let Some(id) = self.refresh_web_qid(op) {
            self.qids.set_id(op, &id);
            return Ok(id);
        }
        Err(anyhow!("no query id for {op}"))
    }

    /// Fetches the id table from `fa0311/twitter-openapi` and installs it.
    fn refresh_query_ids(&self, now: u64) {
        let fetched = self
            .assets
            .get(ID_TABLE_URL)
            .send()
            .map_err(reqwest::Error::without_url)
            .and_then(reqwest::blocking::Response::error_for_status)
            .and_then(reqwest::blocking::Response::json::<Value>);
        match fetched {
            Ok(table) => {
                debug!("query id table fetched");
                self.qids.install(&table, now);
            }
            Err(error) => {
                debug!("failed to fetch the query id table: {error}");
                self.qids.note_failure(now);
            }
        }
    }
    fn timeline(&self, op: &str, vars: Value) -> Result<TimelinePage> {
        self.parse_page(op, vars, false, parse::timeline)
    }

    /// Fetches a search page, which X may answer beside a non-fatal error.
    fn search_timeline(&self, vars: Value) -> Result<TimelinePage> {
        self.parse_page("SearchTimeline", vars, true, parse::timeline)
    }

    /// Fetches `op` and parses its response with `parse_page`.
    ///
    /// `tolerant` reads the page through the tolerant reader (see
    /// [`GraphqlErrors::Tolerant`]).
    fn parse_page(
        &self,
        op: &str,
        vars: Value,
        tolerant: bool,
        parse_page: fn(&Value) -> TimelinePage,
    ) -> Result<TimelinePage> {
        let value = if tolerant {
            self.request_tolerant(op, vars)?
        } else {
            self.request(op, vars)?
        };
        let page = parse_page(&value);
        if page.posts.is_empty() && page.users.is_empty() && page.lists.is_empty() {
            warn!(
                "{op} parsed no results (top-level keys: {}; errors: {})",
                top_level_keys(&value),
                error_messages(&value)
            );
        }
        Ok(page)
    }
    /// Fetches the For You or Following home timeline page.
    pub fn home_timeline(&self, latest: bool, cursor: Option<&str>) -> Result<TimelinePage> {
        self.timeline(
            if latest {
                "HomeLatestTimeline"
            } else {
                "HomeTimeline"
            },
            json!({"count":20,"cursor":cursor,"includePromotedContent":false}),
        )
    }
    /// Polls the top of the For You timeline for posts newer than `seen`.
    ///
    /// x-web's poll is a normal `HomeTimeline` request with the ids it already
    /// shows in `seenTweetIds` and `forcePost: true`; X then answers with the
    /// posts above that set (30s interval in the bundle).
    pub fn home_new_posts(&self, seen: &[String]) -> Result<TimelinePage> {
        self.timeline("HomeTimeline", home_new_vars(seen))
    }

    /// Sends the "Not interested" feedback x-web's timeline action names.
    ///
    /// The URL (query string included) comes from the page's
    /// `responseObjects.feedbackActions`, and the write is the bundle's form
    /// body for it: a `/2` endpoint posted as `feedback_type`, the entry's
    /// `feedback_metadata` when it names one, and `undo=false`, signed over the
    /// path without its query (see `feedback`). x-web's own branch sends the
    /// same three fields through `postCustomEndpoint`.
    ///
    /// `undo` repeats the same endpoint with `undo=true`, which is what the
    /// toast's Undo button does when the action sets `hasUndoAction`.
    pub fn post_feedback(
        &self,
        url: &str,
        feedback_type: &str,
        metadata: Option<&str>,
        undo: bool,
    ) -> Result<()> {
        let Some(endpoint) = feedback::endpoint(url) else {
            warn!("dropped a feedback action whose URL is not on x.com");
            return Ok(());
        };
        let sign = feedback::sign_path(&endpoint);
        let form = feedback::fields(feedback_type, metadata, undo);
        self.authenticated_form_post_signed("TimelineFeedback", &endpoint, &form, &sign)
            .map(|_| ())
    }

    /// Resolves a public user profile by screen name.
    pub fn user_by_screen_name(&self, screen_name: &str) -> Result<User> {
        // The auxiliary labels carry the affiliate tally and the
        // parody/commentary/fan label x-web draws in the profile header.
        let v = self.request(
            "UserByScreenName",
            json!({"screen_name":screen_name,"withSafetyModeUserFields":true,
                "fieldToggles":{"withAuxiliaryUserLabels":true}}),
        )?;
        let u = v
            .pointer("/data/user/result")
            .or_else(|| v.pointer("/data/user_by_screen_name/result"))
            .unwrap_or(&v);
        Ok(parse::user(u))
    }
    /// Reads one account's "About this account" screen: the bundle's
    /// `AboutAccountQuery` (the header, date joined, based in, verified since,
    /// ID verified, affiliate and connected via).
    pub fn about_account(&self, screen_name: &str) -> Result<crate::data::AccountAbout> {
        let v = self.request("AboutAccountQuery", json!({"screenName": screen_name}))?;
        Ok(parse::account_about(&v))
    }

    /// Resolves a user by numeric id, which is how the viewer's own profile is
    /// loaded (the id comes from the session's `twid` cookie).
    pub fn user_by_id(&self, user_id: &str) -> Result<User> {
        let v = self.request(
            "UserByRestId",
            json!({"userId":user_id,"withSafetyModeUserFields":true}),
        )?;
        let u = v
            .pointer("/data/user/result")
            .or_else(|| v.pointer("/data/user_results/result"))
            .unwrap_or(&v);
        let user = parse::user(u);
        if user.id.is_empty() && user.screen_name.is_empty() {
            return Err(anyhow!("UserByRestId response did not contain a user"));
        }
        Ok(user)
    }
    /// Loads the signed-in account's profile.
    ///
    /// `UserByRestId` is blocked by Cloudflare for this client, so the handle is
    /// read from the legacy `account/settings.json` endpoint and resolved with
    /// `UserByScreenName`.
    pub fn viewer(&self) -> Result<User> {
        let v = self.authenticated_get(
            "AccountSettings",
            "https://x.com/i/api/1.1/account/settings.json",
            &[],
        )?;
        let screen_name = v
            .pointer("/screen_name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("account settings did not contain a screen name"))?;
        self.user_by_screen_name(screen_name)
    }
    /// Translates one account's bio for this viewer, the read x-web makes when
    /// its profile's Translate bio link is pressed (the bundle's
    /// `fetchProfileTranslation`).
    ///
    /// The strato path names the account, leaves the destination language to
    /// the account and pins Google as the source. The answer nests the text
    /// under `profileTranslation` (read live 1 Dec 2026:
    /// `{"profileUserId":"…","profileTranslation":{"translation":"…",
    /// "language":"en","sourceLanguage":"ja",…}}`); the flat `translation`
    /// the post translator's answer carries is read as well.
    pub fn translate_profile(&self, user_id: &str) -> Result<String> {
        let answer =
            self.authenticated_get("TranslateProfile", &translate_profile_url(user_id), &[])?;
        profile_translation(&answer)
            .ok_or_else(|| anyhow!("translateProfile answer carried no translation"))
    }

    /// Fetches a user's posts.
    pub fn user_posts(&self, user_id: &str, cursor: Option<&str>) -> Result<TimelinePage> {
        self.timeline("UserTweets", user_timeline_vars(user_id, cursor, false))
    }
    /// Fetches a user's posts by likes, the profile's "Most liked" filter.
    ///
    /// x-web asks its own `UserTweets` query with `sortByMostLiked` set on the
    /// same fetch the normal Posts tab uses (main.js: `fetchUserTweets` sends
    /// the flag every time, false for "Most recent"), so the filter is a plain
    /// read of the same operation.
    pub fn user_posts_most_liked(
        &self,
        user_id: &str,
        cursor: Option<&str>,
    ) -> Result<TimelinePage> {
        self.timeline("UserTweets", most_liked_vars(user_id, cursor))
    }
    /// Fetches a user's posts and replies, the profile's Replies tab source.
    pub fn user_replies(&self, user_id: &str, cursor: Option<&str>) -> Result<TimelinePage> {
        self.timeline(
            "UserTweetsAndReplies",
            user_timeline_vars(user_id, cursor, true),
        )
    }
    /// Fetches the posts a user reposted, the profile's Reposts tab source.
    pub fn user_reposts(&self, user_id: &str, cursor: Option<&str>) -> Result<TimelinePage> {
        self.timeline(
            "UserRepostsTimeline",
            user_timeline_vars(user_id, cursor, false),
        )
    }
    /// Fetches a user's photos and videos, the profile's Media tab source.
    ///
    /// The web client's Media tab asks for the same account page with the
    /// media switches on; the grid is built from the returned posts' media.
    pub fn user_media(&self, user_id: &str, cursor: Option<&str>) -> Result<TimelinePage> {
        let mut vars = user_timeline_vars(user_id, cursor, false);
        vars["withClientEventToken"] = json!(false);
        vars["withBirdwatchNotes"] = json!(false);
        self.timeline("UserMedia", vars)
    }
    /// Fetches a focal post's conversation: ancestors above it, its replies
    /// below it and the cursor that continues the reply list. A `cursor`
    /// loads the next page of replies.
    pub fn post_detail(&self, post_id: &str, cursor: Option<&str>) -> Result<TimelinePage> {
        self.parse_page(
            "TweetDetail",
            json!({"focalTweetId":post_id,"cursor":cursor,"with_rux_injections":false,"includePromotedContent":false}),
            false,
            parse::thread,
        )
    }
    /// Searches `query` with the product behind one search tab.
    ///
    /// `Top`, `Latest` and `Media` page posts, `People` accounts and `Lists`
    /// lists; the parser keeps whichever items the page carries and ignores
    /// the rest.
    pub fn search(
        &self,
        query: &str,
        product: SearchProduct,
        cursor: Option<&str>,
    ) -> Result<TimelinePage> {
        self.search_timeline(search_variables(query, product, cursor))
    }
    /// Fetches the suggestions behind the search dropdown.
    ///
    /// `search/typeahead.json` is the legacy endpoint x-web calls while a
    /// query is being typed; it answers accounts and, when asked for them,
    /// topic chips. An empty or unavailable answer leaves the dropdown with
    /// the "Search for" row and the recent searches.
    pub fn search_typeahead(&self, query: &str) -> Result<Typeahead> {
        let v = self.authenticated_get(
            "SearchTypeahead",
            "https://x.com/i/api/1.1/search/typeahead.json",
            &[
                ("q", query.to_owned()),
                ("src", "typed_query".to_owned()),
                ("result_type", "users,topics".to_owned()),
                ("include_ext_is_blue_verified", "1".to_owned()),
            ],
        )?;
        Ok(Typeahead {
            users: parse::typeahead_users(&v),
            topics: parse::typeahead_topics(&v),
        })
    }
    /// Fetches the current account's saved posts.
    pub fn bookmarks(&self, cursor: Option<&str>) -> Result<TimelinePage> {
        self.timeline("Bookmarks", json!({"count":20,"cursor":cursor}))
    }
    /// Fetches the viewer's bookmark folders, in x-web's order.
    pub fn bookmark_folders(&self) -> Result<Vec<crate::data::BookmarkFolder>> {
        let v = self.request("BookmarkFoldersSlice", json!({ "count": 20 }))?;
        Ok(parse::bookmark_folders(&v))
    }

    /// Fetches one bookmark folder's saved posts.
    pub fn bookmark_folder(&self, id: &str, cursor: Option<&str>) -> Result<TimelinePage> {
        self.timeline(
            "BookmarkFolderTimeline",
            json!({
                "bookmark_collection_id": id,
                "count": 20,
                "cursor": cursor,
                "includePromotedContent": false
            }),
        )
    }

    /// Removes every saved post from the account's Bookmarks.
    pub fn delete_all_bookmarks(&self) -> Result<()> {
        self.mutate(("BookmarksAllDelete", json!({})))
    }

    /// Applies one Bookmark Folder edit and returns the id X gave a new
    /// folder, when the answer carries one.
    ///
    /// Renaming and deleting take the folder's id; creating takes its name,
    /// which x-web limits to 25 characters (the sheet checks first).
    pub fn change_bookmark_folder(
        &self,
        change: &crate::service::BookmarkFolderChange,
    ) -> Result<Option<String>> {
        let (op, vars) = bookmark_folder_request(change);
        let answer = self.request_mutation(op, vars)?;
        Ok(parse::created_bookmark_folder_id(&answer))
    }

    /// Saves a post into a Bookmark Folder, or removes it from one.
    ///
    /// Both directions keep the post in All Bookmarks; the folder is a second
    /// index over the same saved posts, as x-web draws it.
    pub fn set_bookmark_folder_membership(
        &self,
        folder_id: &str,
        post_id: &str,
        add: bool,
    ) -> Result<()> {
        self.mutate(bookmark_folder_membership(folder_id, post_id, add))
    }

    /// Fetches the posts the signed-in account liked, newest first.
    ///
    /// x-web pages this with the `Likes` GraphQL operation, which needs the
    /// account's numeric id; it is read from the session's `twid` cookie.
    pub fn likes(&self, cursor: Option<&str>) -> Result<TimelinePage> {
        let user_id = self.session().user_id().unwrap_or_default();
        if user_id.is_empty() {
            return Err(anyhow!("the session carries no account id"));
        }
        self.timeline(
            "Likes",
            json!({
                "userId": user_id,
                "count": 20,
                "cursor": cursor,
                "includePromotedContent": false,
                "withClientEventToken": false,
                "withBirdwatchNotes": false,
                "withVoice": true
            }),
        )
    }
    /// Fetches an account's subscriber-only posts (x-web's "Subs" tab).
    ///
    /// The web client reads them from `UserSuperFollowTweets`, the same account
    /// timeline shape as the other tabs; the tab only appears when the account
    /// sells subscriptions.
    pub fn user_subs(&self, user_id: &str, cursor: Option<&str>) -> Result<TimelinePage> {
        self.timeline(
            "UserSuperFollowTweets",
            user_timeline_vars(user_id, cursor, false),
        )
    }

    /// Fetches a user's highlighted posts, the profile's Highlights tab.
    ///
    /// x-web only offers that tab when `highlights_info.highlighted_tweets`
    /// is non-zero; the timeline itself is the same account page as the
    /// others.
    pub fn user_highlights(&self, user_id: &str, cursor: Option<&str>) -> Result<TimelinePage> {
        self.timeline(
            "UserHighlightsTweets",
            user_timeline_vars(user_id, cursor, false),
        )
    }

    /// Reads the accounts the viewer follows that also follow `user_id`, the
    /// faces x-web lists under "Followed by ..." on a profile.
    ///
    /// The web client pages this with `FollowersYouKnow`; the answer is a user
    /// timeline whose entries are accounts, and an empty list means X found no
    /// mutual connection (or the page is not available to this client).
    pub fn followers_you_know(&self, user_id: &str, count: usize) -> Result<Vec<User>> {
        let mut vars = json!({
            "userId": user_id,
            "count": count,
            "includePromotedContent": false,
            "withGrokTranslatedBio": true,
        });
        if count == 0 {
            vars["count"] = json!(20);
        }
        let value = self.request("FollowersYouKnow", vars)?;
        Ok(parse::suggested_users(&value))
    }

    /// Fetches the communities explore timeline: the ranked feed of recent
    /// posts from the communities X suggests.
    pub fn communities_explore(&self, cursor: Option<&str>) -> Result<TimelinePage> {
        self.timeline(
            "CommunitiesExploreTimeline",
            json!({"count": 20, "cursor": cursor, "withCommunity": true}),
        )
    }
    /// Fetches the lists management page: the viewer's lists, the lists
    /// pinned to their profile and X's discovery suggestions.
    ///
    /// X answers this operation with the full page plus a non-fatal GraphQL
    /// error for one banner field, so the payload is used even when the
    /// response also carries errors.
    pub fn lists_overview(&self) -> Result<ListsOverview> {
        let v = self.request_tolerant("ListsManagementPageTimeline", json!({"count": 100}))?;
        Ok(parse::lists_overview(&v))
    }
    /// Fetches one page of a List's timeline, newest first.
    ///
    /// `ListLatestTweetsTimeline` is x-web's list read; the page header's
    /// metadata comes from `list_by_id`.
    pub fn list_tweets(&self, list_id: &str, cursor: Option<&str>) -> Result<TimelinePage> {
        self.timeline(
            "ListLatestTweetsTimeline",
            json!({"listId": list_id, "count": 20, "cursor": cursor}),
        )
    }

    /// Fetches one page of a List's members, newest first, for the list's
    /// members dialog. Read-only: nothing here adds or removes a member.
    pub fn list_members(&self, list_id: &str, cursor: Option<&str>) -> Result<TimelinePage> {
        self.timeline(
            "ListMembers",
            json!({"listId": list_id, "count": 20, "cursor": cursor}),
        )
    }

    /// Fetches one page of a List's followers, the page behind "Followers" on
    /// a List.
    ///
    /// `ListSubscribers` is web's own operation and takes the same variables
    /// as `ListMembers` beside it; the Android client's
    /// `ListSubscribersTimelineQuery` id is not published in the table the
    /// client fetches, so it cannot be called.
    pub fn list_subscribers(&self, list_id: &str, cursor: Option<&str>) -> Result<TimelinePage> {
        self.timeline(
            "ListSubscribers",
            json!({"listId": list_id, "count": 20, "cursor": cursor}),
        )
    }

    /// Resolves one List's name, banner, owner and member counts.
    ///
    /// Like the lists page, X answers with the list plus a non-fatal GraphQL
    /// error for one banner field, so the payload is used either way.
    pub fn list_by_id(&self, list_id: &str) -> Result<List> {
        let v = self.request_tolerant("ListByRestId", json!({"listId": list_id}))?;
        parse::list_by_id(&v).ok_or_else(|| anyhow!("ListByRestId did not return a list"))
    }

    /// Fetches one page of a community's timeline for the selected tab.
    ///
    /// x-web opens a community on its "Relevance" ranking; the Latest tab asks
    /// for "Recency" (its community sort values are Relevance, Recency and
    /// Likes) and the Media tab reads `CommunityMediaTimeline`.
    pub fn community_tweets(
        &self,
        community_id: &str,
        ranking: CommunityRanking,
        cursor: Option<&str>,
    ) -> Result<TimelinePage> {
        let (op, variables) = match ranking {
            CommunityRanking::Media => (
                "CommunityMediaTimeline",
                json!({
                    "communityId": community_id,
                    "count": 20,
                    "cursor": cursor,
                    "withCommunity": true
                }),
            ),
            CommunityRanking::Top | CommunityRanking::Latest => (
                "CommunityTweetsTimeline",
                json!({
                    "communityId": community_id,
                    "count": 20,
                    "cursor": cursor,
                    "displayLocation": "Community",
                    "rankingMode": ranking.ranking_mode().unwrap_or("Relevance"),
                    "withCommunity": true
                }),
            ),
        };
        self.timeline(op, variables)
    }

    /// Fetches a community's About tab: the rules, welcome message and
    /// member info x-web lists there.
    pub fn community_about(&self, community_id: &str) -> Result<CommunityAbout> {
        let v = self.request(
            "CommunityAboutTimeline",
            json!({"communityId": community_id, "withCommunity": true}),
        )?;
        Ok(parse::community_about(&v))
    }

    /// Fetches one page of a community's moderator or member list, the lists
    /// the About tab links to with its "Show more" footer.
    ///
    /// x-web reads both from the members slice timeline: the community id and
    /// the cursor it returns are the whole request.
    pub fn community_people(
        &self,
        community_id: &str,
        tab: CommunityPeopleTab,
        cursor: Option<&str>,
    ) -> Result<TimelinePage> {
        match tab {
            CommunityPeopleTab::Members => {
                let mut vars = json!({"communityId": community_id});
                if let Some(cursor) = cursor {
                    vars["cursor"] = json!(cursor);
                }
                self.parse_page(
                    "membersSliceTimeline_Query",
                    vars,
                    false,
                    parse::community_members,
                )
            }
            // The moderators x-web shows on the About tab are the only moderator
            // list its reads expose to a cookie client (the module's footer links
            // a web page, not a GraphQL operation), so that module is the page.
            CommunityPeopleTab::Moderators => self.parse_page(
                "CommunityAboutTimeline",
                json!({"communityId": community_id, "withCommunity": true}),
                false,
                parse::community_moderators,
            ),
        }
    }

    /// Resolves one community's name, banner and member counts.
    pub fn community_by_id(&self, community_id: &str) -> Result<Community> {
        let v = self.request(
            "CommunitiesFetchOneQuery",
            json!({
                "communityId": community_id,
                "withDmMuting": false,
                "withGrokTranslatedBio": false,
                "includeProfessionalCategory": true
            }),
        )?;
        parse::community(&v)
            .ok_or_else(|| anyhow!("CommunitiesFetchOneQuery did not return a community"))
    }

    /// Fetches the accounts X recommends following ("Who to follow").
    ///
    /// `ConnectTabTimeline` is the read-only page the web client fills its
    /// connect tab with; only public account cards are used, and nothing is
    /// followed.
    pub fn suggested_users(&self, count: usize) -> Result<Vec<User>> {
        self.connect_tab(count, "{}")
    }

    /// Fetches the accounts the Follow page's "Creators for you" tab lists.
    ///
    /// x-web's tab links to <https://x.com/i/connect_people?is_creator_only=true>,
    /// which is the same `ConnectTabTimeline` read with the context
    /// `{"is_creator_only":true}`; a live probe of both contexts answers
    /// different pools, and the creators one matches the handles the served
    /// `/i/connect_people?is_creator_only=true` page carries (2026-11-30).
    pub fn creators_for_you(&self, count: usize) -> Result<Vec<User>> {
        self.connect_tab(count, CREATOR_CONTEXT)
    }

    /// One `ConnectTabTimeline` page for a context string.
    fn connect_tab(&self, count: usize, context: &str) -> Result<Vec<User>> {
        let v = self.request(
            "ConnectTabTimeline",
            json!({"count": count, "context": context}),
        )?;
        Ok(parse::suggested_users(&v))
    }
    /// Fetches one page of the Explore page's "For You" tab.
    ///
    /// The tab is one `Page` timeline mixing score cards, news stories and
    /// trend rows; `cursor` pages further down. The first page is requested
    /// with an empty cursor, exactly like x-web.
    pub fn explore_page(&self, cursor: Option<&str>) -> Result<ExploreTimeline> {
        let value = self.request("ExplorePage", json!({"cursor": cursor.unwrap_or("")}))?;
        Ok(parse::explore_timeline(&value))
    }

    /// Fetches the sidebar's "What's happening" trends.
    ///
    /// x-web reads the discovery column from its own `ExploreSidebar`
    /// operation, which carries the rows' feedback choices, so the sidebar's
    /// menu can send the same feedback the Explore rows do.
    pub fn explore_sidebar(&self) -> Result<ExploreTimeline> {
        let value = self.request("ExploreSidebar", json!({}))?;
        Ok(parse::explore_sidebar(&value))
    }

    /// Fetches one page of an Explore tab (`trending`, `news`, `sports`,
    /// `entertainment`). The first page is requested without a cursor, exactly
    /// like x-web.
    pub fn explore_tab(&self, tab: ExploreTab, cursor: Option<&str>) -> Result<ExploreTimeline> {
        let mut vars = json!({
            "timelineId": explore_timeline_id(tab.id()),
            "count": 20,
            "withQuickPromoteEligibilityTweetFields": true,
        });
        if let Some(cursor) = cursor {
            vars["cursor"] = json!(cursor);
        }
        let value = self.request("GenericTimelineById", vars)?;
        Ok(parse::explore_timeline(&value))
    }

    /// Fetches one page of a profile's connection list.
    ///
    /// x-web reads the three lists with one GraphQL operation each; all three
    /// answer with a `TimelineUser` timeline of accounts and a bottom cursor, so
    /// `parse::timeline` reads them the same way it reads a People search.
    pub fn connections(
        &self,
        tab: ConnectionsTab,
        user_id: &str,
        cursor: Option<&str>,
    ) -> Result<TimelinePage> {
        let op = match tab {
            ConnectionsTab::VerifiedFollowers => "BlueVerifiedFollowers",
            ConnectionsTab::FollowersYouKnow => "FollowersYouKnow",
            ConnectionsTab::Followers => "Followers",
            ConnectionsTab::Following => "Following",
        };
        let mut vars = json!({
            "userId": user_id,
            "count": 20,
            "includePromotedContent": false,
            "withGrokTranslatedBio": true,
        });
        if let Some(cursor) = cursor {
            vars["cursor"] = json!(cursor);
        }
        self.timeline(op, vars)
    }
    /// The posts that quote one post, read through the search timeline with
    /// x-web's `quoted_tweet_id:` operator.
    pub fn quotes(&self, id: &str, cursor: Option<&str>) -> Result<TimelinePage> {
        self.search(
            &format!("quoted_tweet_id:{id}"),
            SearchProduct::Latest,
            cursor,
        )
    }

    /// The accounts that reposted one post (x-web's Reposts engagement list).
    pub fn reposters(&self, id: &str, cursor: Option<&str>) -> Result<TimelinePage> {
        self.timeline("Retweeters", engagement_timeline_vars(id, cursor))
    }

    /// The accounts that liked one post (x-web's Likes engagement list; the
    /// page only offers it on your own post). The variables are x-web's own
    /// Favoriters request: tweetId, count 20, enableRanking and promoted
    /// content included.
    pub fn favoriters(&self, id: &str, cursor: Option<&str>) -> Result<TimelinePage> {
        self.timeline("Favoriters", engagement_timeline_vars(id, cursor))
    }

    /// Reads the Explore settings sheet: whether trends follow the device's
    /// location, whether they are personalized, and the places the picker
    /// offers (x-web's `guide/get_explore_settings`, the `/2` API).
    pub fn explore_settings(&self) -> Result<Value> {
        self.authenticated_get(
            "ExploreSettings",
            "https://x.com/i/api/2/guide/get_explore_settings.json",
            &[],
        )
    }

    /// Reads the place list behind the Explore settings' location picker;
    /// `prefix` narrows it to the names that start with the picker's text.
    pub fn explore_locations(&self, prefix: &str) -> Result<Value> {
        let query: Vec<(&str, String)> = if prefix.is_empty() {
            Vec::new()
        } else {
            vec![("prefix", prefix.to_owned())]
        };
        self.authenticated_get(
            "ExploreLocations",
            "https://x.com/i/api/2/guide/explore_locations_with_auto_complete.json",
            &query,
        )
    }

    /// Writes one Explore setting: x-web posts only the fields it changed
    /// (`use_current_location`, `use_personalized_trends`, `places`), as the
    /// form-encoded body the legacy `/2` guide endpoints take.
    pub fn set_explore_settings(&self, form: &[(&str, String)]) -> Result<Value> {
        self.authenticated_form_post_signed(
            "SetExploreSettings",
            "https://x.com/i/api/2/guide/set_explore_settings.json",
            form,
            "/2/guide/set_explore_settings.json",
        )
    }

    /// Reads the account's search safety switches: x-web's
    /// "Hide sensitive content" (`optInFiltering`) and "Remove blocked and
    /// muted accounts" (`optInBlocking`).
    pub fn search_settings(&self) -> Result<Value> {
        let user_id = self.session().user_id().unwrap_or_default();
        self.authenticated_get(
            "SearchSafety",
            &format!(
                "https://x.com/i/api/1.1/strato/column/User/{user_id}/search/searchSafetyReadonly"
            ),
            &[],
        )
    }

    /// Writes one search safety switch; the body carries that field alone.
    pub fn set_search_setting(&self, field: &str, value: bool) -> Result<Value> {
        let user_id = self.session().user_id().unwrap_or_default();
        let path = format!("/1.1/strato/column/User/{user_id}/search/searchSafety");
        self.authenticated_post_signed(
            "SearchSafety",
            &format!("https://x.com/i/api{path}"),
            &json!({ field: value }),
            &path,
        )
    }

    /// Sends one trend's feedback choice, at the endpoint the Explore payload
    /// named for it (`/2/guide/insert_feedback/…json`), with the row's own
    /// `feedback_metadata` blob and x-web's body fields.
    pub fn trend_feedback(
        &self,
        endpoint: &str,
        feedback_type: &str,
        metadata: &str,
    ) -> Result<Value> {
        self.authenticated_form_post_signed(
            "TrendFeedback",
            &format!("https://x.com/i/api{endpoint}"),
            &[
                ("feedback_type", feedback_type.to_owned()),
                ("feedback_metadata", metadata.to_owned()),
                ("undo", String::from("false")),
            ],
            endpoint,
        )
    }
    /// Fetches current trends.
    pub fn trends(&self) -> Result<Vec<Trend>> {
        let v = self.authenticated_get(
            "Trends",
            "https://x.com/i/api/1.1/trends/place.json",
            &[("id", "1".to_owned())],
        )?;
        Ok(parse::trends(&v))
    }
    /// Fetches the unread counts X shows on its notification icons.
    ///
    /// The read-only badge endpoint answers with the counts the signed-in
    /// account still has unread; nothing here marks anything read.
    pub fn badge_counts(&self) -> Result<BadgeCounts> {
        let v = self.authenticated_get(
            "BadgeCount",
            "https://x.com/i/api/2/badge_count/badge_count.json",
            &[("supports_ntab_urt", "1".to_owned())],
        )?;
        Ok(parse::badge_counts(&v))
    }
    /// Fetches notifications and the next paging cursor.
    pub fn notifications(
        &self,
        cursor: Option<&str>,
    ) -> Result<(Vec<NotificationItem>, Option<String>)> {
        let v = self.authenticated_get(
            "Notifications",
            "https://x.com/i/api/2/notifications/all.json",
            &[("cursor", cursor.unwrap_or("").to_owned())],
        )?;
        Ok(parse::notifications(&v))
    }
    /// Fetches the "Liked" page behind a multi-post like notification: the
    /// notification's Urt endpoint, read-only.
    pub fn notification_view(&self, url: &str) -> Result<Vec<Post>> {
        let Some(path) = notification_view_path(url) else {
            warn!("dropped a notification view whose path is not one of X's");
            return Ok(Vec::new());
        };
        let v = self.authenticated_get(
            "NotificationView",
            &format!("https://x.com/i/api{path}"),
            &[("count", String::from("20"))],
        )?;
        Ok(parse::notification_view(&v))
    }

    /// Fetches the direct-message inbox: recent conversations with their
    /// latest messages, newest activity first.
    ///
    /// X web reads the inbox through the legacy REST endpoint rather than
    /// GraphQL. An account whose messages have moved to encrypted `XChat` can
    /// answer with an empty or unsupported inbox; callers treat an empty list
    /// as messages being unavailable rather than as a failure.
    pub fn dm_inbox(&self) -> Result<Vec<Conversation>> {
        let v = self.authenticated_get(
            "DmInbox",
            "https://x.com/i/api/1.1/dm/inbox_initial_state.json",
            &dm_query(),
        )?;
        let viewer_id = self.session().user_id().unwrap_or_default();
        let conversations = parse::dm_inbox(&v, &viewer_id);
        if conversations.is_empty() {
            warn!(
                "DmInbox parsed no conversations (top-level keys: {}; errors: {})",
                top_level_keys(&v),
                error_messages(&v)
            );
        }
        Ok(conversations)
    }

    /// Fetches the encrypted `XChat` inbox page: read-only GraphQL.
    ///
    /// The legacy REST inbox comes back empty for an account moved to
    /// `XChat`; this persisted query lists the conversations and carries each
    /// one's newest message as a plaintext event envelope (see
    /// [`crate::chat::envelope`]).
    pub fn xchat_inbox(&self) -> Result<Vec<Conversation>> {
        const QID: &str = "CXJ0arxEfWa5ey3fpUd0zQ";
        let variables = r#"{"max_local_sequence_id":null,"query_settings":{"conversation_event_limit":200,"inbox_conversation_event_limit":5,"inbox_conversation_limit":20,"user_event_limit":500},"message_pull_version":null}"#;
        let url = format!(
            "https://api.x.com/graphql/{QID}/GetInitialXChatPageQuery?variables={}",
            encode_variables(variables)
        );
        let v = self.authenticated_get("XChatInbox", &url, &[])?;
        let viewer_id = self.session().user_id().unwrap_or_default();
        Ok(parse::xchat_inbox(&v, &viewer_id))
    }
    /// Casts a poll vote (read back as the updated card).
    ///
    /// x-web posts the card API's five `twitter:*` fields to
    /// `https://caps.x.com/v2/capi/<the card's api binding>`; the answer is
    /// read through the shared response reader, so a rate limit or a refusal
    /// surfaces as the typed error instead of a parse failure.
    pub fn vote_poll(
        &self,
        card_uri: &str,
        tweet_id: &str,
        response_card_name: &str,
        choice: usize,
        vote_path: &str,
    ) -> Result<crate::data::models::Poll> {
        let Some(path) = poll_vote_path(vote_path) else {
            warn!("dropped a poll vote whose card path is not a plain path");
            return Err(anyhow!("the poll names no usable vote path"));
        };
        let url = format!("https://caps.x.com/v2/capi/{path}");
        let session = self.session();
        let fields = [
            ("twitter:string:card_uri", card_uri.to_owned()),
            ("twitter:long:original_tweet_id", tweet_id.to_owned()),
            (
                "twitter:string:response_card_name",
                response_card_name.to_owned(),
            ),
            ("twitter:string:cards_platform", String::from("Web-12")),
            ("twitter:string:selected_choice", (choice + 1).to_string()),
        ];
        let resp = self
            .http
            .post(&url)
            .form(&fields)
            .header("cookie", session_cookies(&session))
            .header("x-csrf-token", session.ct0.clone())
            .send()
            .map_err(reqwest::Error::without_url)?;
        // The card host answers the same statuses the API host does, so the
        // answer goes through the shared reader: a "too many requests" answer
        // must surface as the typed rate-limit error rather than a JSON parse
        // failure, and a rotated ct0 cookie is kept.
        let answer_path = format!("/v2/capi/{path}");
        let value =
            self.read_response_with("CardVote", &answer_path, resp, GraphqlErrors::Fatal)?;
        parse::poll_vote(&value).ok_or_else(|| anyhow!("the vote answer carried no poll card"))
    }

    /// Resolves account ids into profiles with the batched v1.1 lookup
    /// (read-only).
    ///
    /// `XChat`'s inbox carries ids only, so the page resolves names, handles
    /// and avatars here, the way the web client does.
    pub fn users_lookup(&self, ids: &[&str]) -> Result<Vec<User>> {
        let ids = ids.join(",");
        let url =
            format!("https://api.x.com/1.1/users/lookup.json?user_id={ids}&include_entities=false");
        let v = self.authenticated_get("UsersLookup", &url, &[])?;
        Ok(parse::users_lookup(&v))
    }
    /// Resolves `XChat` member ids into account rows (read-only).
    ///
    /// The chat embed asks this before it can name the people in a
    /// conversation; the payload carries the ids and a found/not-found status,
    /// no names.
    pub fn xchat_members(&self, ids: &[&str]) -> Result<Vec<User>> {
        const QID: &str = "Z5JAtnND9clU-zWgoUTvLg";
        let ids = ids
            .iter()
            .map(|id| format!("\"{id}\""))
            .collect::<Vec<_>>()
            .join(",");
        let variables = format!("{{\"ids\":[{ids}],\"with_social_proof\":false}}");
        let url = format!(
            "https://api.x.com/graphql/{QID}/GetUsersByIdsForXChat?variables={}",
            encode_variables(&variables)
        );
        let v = self.authenticated_get("XChatMembers", &url, &[])?;
        Ok(parse::xchat_members(&v))
    }

    /// Fetches one direct-message conversation; `max_id` pages messages older
    /// than the given entry id. Returns the thread and the cursor for the page
    /// before it, if the timeline has more.
    pub fn dm_conversation(
        &self,
        id: &str,
        max_id: Option<&str>,
    ) -> Result<(Conversation, Option<String>)> {
        let url = format!("https://x.com/i/api/1.1/dm/conversation/{id}.json");
        let mut query = dm_query();
        if let Some(max_id) = max_id {
            query.push(("max_id", max_id.to_owned()));
        }
        let v = self.authenticated_get("DmConversation", &url, &query)?;
        let viewer_id = self.session().user_id().unwrap_or_default();
        Ok(parse::dm_conversation(&v, &viewer_id))
    }

    /// Applies or removes a like from a post.
    pub fn set_like(&self, id: &str, on: bool) -> Result<()> {
        self.mutate(like_mutation(id, on))
    }
    /// Applies or removes a repost.
    pub fn set_repost(&self, id: &str, on: bool) -> Result<()> {
        self.mutate(repost_mutation(id, on))
    }
    /// Adds or removes a bookmark.
    pub fn set_bookmark(&self, id: &str, on: bool) -> Result<()> {
        self.mutate(bookmark_mutation(id, on))
    }

    /// Creates a list and returns the id X assigned it, when the answer
    /// carries one (the caller can also reload its lists instead).
    pub fn create_list(
        &self,
        name: &str,
        description: &str,
        private: bool,
    ) -> Result<Option<String>> {
        let qid = self.query_id("CreateList")?;
        let url = format!("https://x.com/i/api/graphql/{qid}/CreateList");
        let body = mutation_body(&qid, list_create_variables(name, description, private));
        let v =
            self.authenticated_post_with("CreateList", &url, &body, GraphqlErrors::BannerDecode)?;
        // A decoded error answer carries no list, which is "created, id
        // unknown": the page reloads its Lists and finds it.
        Ok(parse::created_list_id(&v))
    }

    /// Renames or re-describes a list, or changes who may see it.
    pub fn update_list(
        &self,
        id: &str,
        name: &str,
        description: &str,
        private: bool,
    ) -> Result<()> {
        let vars = list_update_variables(id, name, description, private);
        self.mutate_list(("UpdateList", vars))
    }

    /// Deletes a list the viewer owns.
    pub fn delete_list(&self, id: &str) -> Result<()> {
        self.mutate_list(("DeleteList", json!({ "listId": id })))
    }

    /// Follows or unfollows someone else's list.
    ///
    /// The answer carries the list, whose banner media X sometimes fails to
    /// serialise after the write applied (code 214, seen live 1 Dec 2026), so
    /// it is read the tolerant way the other list writes are.
    pub fn set_list_subscribed(&self, id: &str, follow: bool) -> Result<()> {
        let (op, vars) = list_subscription(id, follow);
        self.mutate_list((op, vars))
    }

    /// Adds an account to a list.
    ///
    /// The answer carries the list itself, whose banner media X sometimes
    /// fails to serialise after the write applied, so it is read tolerantly.
    pub fn add_list_member(&self, list_id: &str, user_id: &str) -> Result<()> {
        self.mutate_list((
            "ListAddMember",
            json!({ "listId": list_id, "userId": user_id }),
        ))
    }

    /// Removes an account from a list.
    pub fn remove_list_member(&self, list_id: &str, user_id: &str) -> Result<()> {
        self.mutate_list((
            "ListRemoveMember",
            json!({ "listId": list_id, "userId": user_id }),
        ))
    }

    /// Pins a List to the profile, or unpins it; `kind` is x-web's timeline
    /// type ("List" or "Community").
    pub fn set_timeline_pinned(&self, id: &str, kind: &str, on: bool) -> Result<()> {
        let (op, vars) = timeline_pin_mutation(id, kind, on);
        self.mutate((op, vars))
    }

    /// Rates one Community Note, which x-web's note card offers an enrolled
    /// contributor ("Helpful", "Somewhat helpful", "Not helpful" plus reason
    /// tags).
    ///
    /// x-web sends the level and tags inside `data_v2`, names the note and the
    /// post it annotates, and says where the rating came from; the answer is
    /// read from `birdwatchnote_rate_v3`.
    pub fn rate_note(&self, note_id: &str, tweet_id: &str, rating: &NoteRating) -> Result<String> {
        let Some(vars) = note_rating_variables(note_id, tweet_id, rating) else {
            return Err(anyhow!("a rating needs a level"));
        };
        let v = self.request_mutation("BirdwatchCreateRating", vars)?;
        parse::note_rating_response(&v).map_err(|reason| anyhow!("{reason}"))
    }

    /// Removes the viewer's rating of one note.
    pub fn delete_note_rating(&self, note_id: &str) -> Result<()> {
        self.mutate(("BirdwatchDeleteRating", json!({ "note_id": note_id })))
    }

    /// Reads the viewer's Community Notes enrollment: only an enrolled
    /// contributor is offered the rating buttons.
    pub fn note_contributor(&self) -> Result<NoteContributor> {
        let v = self.authenticated_get(
            "BirdwatchFetchAuthenticatedUserProfile",
            "https://x.com/i/api/graphql/kD74-qBfrdRT5rO9YOl57g/BirdwatchFetchAuthenticatedUserProfile",
            &[("variables", json!({}).to_string())],
        )?;
        Ok(parse::note_contributor(&v))
    }

    /// Joins a community that needs a moderator's approval, which queues the
    /// request x-web's "Ask to join" pill sends.
    pub fn request_join_community(&self, community_id: &str) -> Result<()> {
        self.mutate((
            "RequestToJoinCommunity",
            json!({ "communityId": community_id }),
        ))
    }

    /// Joins a community, or leaves one the viewer belongs to.
    pub fn set_community_member(&self, community_id: &str, join: bool) -> Result<()> {
        let (op, vars) = community_membership(community_id, join);
        self.mutate((op, vars))
    }

    /// The cursors X names for the inbox page: the newest boundary (`Top`) and
    /// the paging one (`Bottom`). The mark-read call sends the top cursor, the
    /// same opaque token X pages with.
    pub fn notification_cursors(&self) -> Result<NotificationCursors> {
        let v = self.authenticated_get(
            "Notifications",
            "https://x.com/i/api/2/notifications/all.json",
            &[("cursor", String::new())],
        )?;
        let mut top = None;
        let mut bottom = None;
        for entry in v
            .pointer("/timeline/instructions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|ins| ins.pointer("/addEntries/entries").and_then(Value::as_array))
            .flatten()
        {
            let Some(op) = entry.pointer("/content/operation/cursor") else {
                continue;
            };
            let value = op.get("value").and_then(Value::as_str).map(str::to_owned);
            match op.get("cursorType").and_then(Value::as_str) {
                Some("Top") => top = value,
                Some("Bottom") => bottom = value,
                _ => {}
            }
        }
        Ok((top, bottom))
    }

    /// Marks the notifications timeline read up to one entry position, which
    /// is what x-web does when the page opens.
    pub fn mark_notifications_seen(&self, cursor: &str, kind: &str) -> Result<()> {
        let (url, body) = last_seen_request(cursor, kind);
        self.authenticated_post("NotificationsLastSeen", &url, &body)
            .map(|_| ())
    }

    /// Reads the account-wide quality filter: the Notifications settings
    /// pane's switch, which the legacy settings payload reports as
    /// `universal_quality_filtering_enabled` ("enabled"/"disabled").
    pub fn quality_filter(&self) -> Result<bool> {
        let v = self.authenticated_get(
            "AccountSettings",
            "https://x.com/i/api/1.1/account/settings.json",
            &[],
        )?;
        Ok(v.get("universal_quality_filtering_enabled")
            .and_then(Value::as_str)
            == Some("enabled"))
    }

    /// Turns the account-wide quality filter on or off (the Notifications
    /// settings pane's switch); the legacy settings endpoint takes the pair as
    /// a form field and leaves every other setting alone.
    pub fn set_quality_filter(&self, on: bool) -> Result<()> {
        let value = if on { "enabled" } else { "disabled" };
        self.authenticated_form_post(
            "AccountSettings",
            "https://x.com/i/api/1.1/account/settings.json",
            &[("universal_quality_filtering_enabled", value.to_owned())],
        )
        .map(|_| ())
    }

    /// Deletes one of the viewer's own posts.
    pub fn delete_post(&self, id: &str) -> Result<()> {
        self.mutate(delete_mutation(id))
    }
    /// Pins a post to the viewer's profile, or unpins it.
    ///
    /// The legacy `UnpinTweet` id answers 404 on the live API; when it does,
    /// the current bundle's Relay `unpinTweetMutation` is tried (offline
    /// evidence only so far).
    pub fn set_pinned(&self, id: &str, on: bool) -> Result<()> {
        if on {
            return self.mutate(pin_mutation(id, true));
        }
        match self.mutate(pin_mutation(id, false)) {
            Err(error) if query_not_found(&error) => self.mutate(unpin_relay_mutation(id)),
            result => result,
        }
    }
    /// Changes who can reply to one of the viewer's posts.
    pub fn set_reply_audience(&self, id: &str, audience: ReplyAudience) -> Result<()> {
        self.mutate(conversation_control_mutation(id, audience))
    }
    /// Runs one mutation operation with its variables.
    fn mutate(&self, (op, vars): (&str, Value)) -> Result<()> {
        self.request_mutation(op, vars).map(|_| ())
    }

    /// Runs one mutation whose answer also carries the List, tolerating X's
    /// `default_banner_media_results` decode failure (the write stands).
    fn mutate_list(&self, (op, vars): (&str, Value)) -> Result<()> {
        let qid = self.query_id(op)?;
        let url = format!("https://x.com/i/api/graphql/{qid}/{op}");
        let body = mutation_body(&qid, vars);
        self.authenticated_post_with(op, &url, &body, GraphqlErrors::BannerDecode)
            .map(|_| ())
    }
    /// Resolves the operation's query id and posts its variables to it.
    ///
    /// A 404 `Query not found` means X rotated the id; the live web bundle
    /// is read once for the operation's current descriptor and the request is
    /// retried with it. Nothing was applied by the 404, so the retry is safe.
    fn request_mutation(&self, op: &str, vars: Value) -> Result<Value> {
        let qid = self.query_id(op)?;
        let url = format!("https://x.com/i/api/graphql/{qid}/{op}");
        match self.authenticated_post(op, &url, &mutation_body(&qid, vars.clone())) {
            Err(error) if query_not_found(&error) => {
                let Some(fresh) = self.refresh_web_qid(op) else {
                    return Err(error);
                };
                if fresh == qid {
                    return Err(error);
                }
                log::info!("{op}: query id {qid} was stale; the web bundle has {fresh}");
                self.qids.set_id(op, &fresh);
                let url = format!("https://x.com/i/api/graphql/{fresh}/{op}");
                self.authenticated_post(op, &url, &mutation_body(&fresh, vars))
            }
            result => result,
        }
    }

    /// Reads the signed-in web shell and its script chunks for `op`'s current
    /// query id.
    ///
    /// The published table lags a rotation, but the app's own session sees the
    /// live bundle; a failure here only means the compiled id is used.
    fn refresh_web_qid(&self, op: &str) -> Option<String> {
        let session = self.session();
        let user_agent = session
            .user_agent
            .clone()
            .unwrap_or_else(|| FALLBACK_USER_AGENT.to_owned());
        log::debug!("web bundle: fetching x.com/home");
        let html = self
            .http
            .get("https://x.com/home")
            .header(COOKIE, session_cookies(&session))
            .header(USER_AGENT, user_agent.clone())
            .header("x-csrf-token", session.ct0.clone())
            .header("x-twitter-auth-type", "OAuth2Session")
            .header("x-twitter-active-user", "yes")
            .header("referer", "https://x.com/")
            .send()
            .map_err(reqwest::Error::without_url)
            .and_then(reqwest::blocking::Response::error_for_status)
            .and_then(reqwest::blocking::Response::text);
        let html = match html {
            Ok(html) => html,
            Err(error) => {
                log::debug!("web bundle: home fetch failed: {error}");
                return None;
            }
        };
        let scripts = bundle_scripts(&html);
        log::debug!("web bundle: {} script chunks", scripts.len());
        for url in scripts {
            let body = self
                .http
                .get(&url)
                .header(USER_AGENT, user_agent.clone())
                .send()
                .map_err(reqwest::Error::without_url)
                .ok()
                .and_then(|response| response.text().ok());
            if let Some(id) = body.as_deref().and_then(|body| qid_from_bundle(body, op)) {
                log::debug!("web bundle: {op} -> {id}");
                return Some(id);
            }
        }
        None
    }
    /// Publishes a post, optionally as a reply to another post.
    ///
    /// The composer sends the same feature switches as the web client; X
    /// rejects `CreateTweet` with the reduced set the read operations use.
    pub fn create_post(
        &self,
        text: &str,
        reply_to: Option<&str>,
        quote_url: Option<&str>,
        media_ids: &[String],
    ) -> Result<Post> {
        self.create_post_rich(&NewPost {
            text,
            reply_to,
            quote_url,
            media_ids,
            ..NewPost::default()
        })
    }

    /// Registers the supplied photo descriptions before publishing or scheduling.
    pub(crate) fn register_photo_descriptions(&self, media: &[upload::PostMedia]) -> Result<()> {
        for item in media {
            if let Some(description) = item.alt_text.as_deref() {
                self.set_photo_description(&item.id, description)?;
            }
        }
        Ok(())
    }

    /// Follows (`on`) or unfollows an account through the legacy friends
    /// endpoint.
    ///
    /// X accepts the change as a form POST naming the account by numeric id;
    /// the answer is the account itself with its new `following` flag, which is
    /// only logged as a diagnostic.
    pub fn set_follow(&self, user_id: &str, on: bool) -> Result<()> {
        let (op, url) = friendships_endpoint(on);
        let answer = self.authenticated_form_post(op, url, &friendship_form(user_id))?;
        debug!("{op} answered following={:?}", follow_state(&answer));
        Ok(())
    }

    /// Mutes (on) or unmutes an account through the legacy mutes endpoints.
    ///
    /// X takes the same form as a follow: the account's numeric id plus the
    /// user-card switches. The answer is the account with its new muting flag,
    /// which is only logged as a diagnostic; the menu redraws from the
    /// moderation store.
    pub fn set_mute(&self, user_id: &str, on: bool) -> Result<()> {
        let (op, url) = if on {
            ("MutesCreate", MUTES_CREATE_URL)
        } else {
            ("MutesDestroy", MUTES_DESTROY_URL)
        };
        let answer = self.authenticated_form_post(op, url, &friendship_form(user_id))?;
        debug!("{op} answered muting={:?}", answer.get("muting"));
        Ok(())
    }

    /// Blocks (on) or unblocks an account through the legacy blocks endpoints.
    pub fn set_block(&self, user_id: &str, on: bool) -> Result<()> {
        let (op, url) = if on {
            ("BlocksCreate", BLOCKS_CREATE_URL)
        } else {
            ("BlocksDestroy", BLOCKS_DESTROY_URL)
        };
        let answer = self.authenticated_form_post(op, url, &friendship_form(user_id))?;
        debug!("{op} answered blocking={:?}", answer.get("blocking"));
        Ok(())
    }

    /// The viewer's Lists in the add/remove picker, with the profile's
    /// membership of each.
    ///
    /// `ListOwnerships` takes the viewer's id and the target account's, so each
    /// List answers its own `is_member` for that account.
    pub fn list_choices(&self, user_id: &str) -> Result<Vec<ListChoice>> {
        let viewer = self.session().user_id().unwrap_or_default();
        let v = self.request(
            "ListOwnerships",
            json!({
                "userId": viewer,
                "isListMemberTargetUserId": user_id,
                "count": 20,
            }),
        )?;
        Ok(parse::list_choices(&v))
    }

    /// The Lists a profile created, for its Lists page.
    pub fn list_ownerships(&self, user_id: &str) -> Result<Vec<List>> {
        let v = self.request_tolerant(
            "ListOwnerships",
            json!({
                "userId": user_id,
                "isListMemberTargetUserId": user_id,
                "count": 20,
            }),
        )?;
        Ok(parse::profile_lists(&v))
    }

    /// The Lists a profile is on, for its Lists page.
    pub fn combined_lists(&self, user_id: &str) -> Result<Vec<List>> {
        let v = self.request_tolerant("CombinedLists", json!({"userId": user_id}))?;
        Ok(parse::profile_lists(&v))
    }

    /// Adds an account to a List the viewer owns (the profile picker's write).
    ///
    /// The answer carries the list itself, whose banner media X fails to
    /// serialise after the write applied (the same `DecodeException` the page's
    /// list writes see, seen live 1 Dec 2026), so it is sent tolerantly:
    /// the write stands and only another refusal fails the call.
    pub fn list_add_member(&self, list_id: &str, user_id: &str) -> Result<()> {
        self.mutate_list((
            "ListAddMember",
            json!({"listId": list_id, "userId": user_id}),
        ))
    }

    /// Removes an account from a List the viewer owns (the picker's write),
    /// with the same banner-decode tolerance as the add.
    pub fn list_remove_member(&self, list_id: &str, user_id: &str) -> Result<()> {
        self.mutate_list((
            "ListRemoveMember",
            json!({"listId": list_id, "userId": user_id}),
        ))
    }

    /// Saves the Edit profile modal's fields and returns the updated account.
    ///
    /// X takes the four text fields through the legacy `update_profile` form
    /// endpoint; empty strings clear a field, so an empty bio is a real edit
    /// rather than a missing value. The answer is the account itself, which
    /// carries the new name, bio, location and website.
    pub fn update_profile(&self, update: &ProfileUpdate) -> Result<User> {
        let answer =
            self.authenticated_form_post("UpdateProfile", UPDATE_PROFILE_URL, &update.form())?;
        let user = parse::user(&answer);
        if user.screen_name.is_empty() && user.name.is_empty() {
            return Err(anyhow!("UpdateProfile response did not contain a user"));
        }
        Ok(user)
    }

    /// Starts one profile picture upload (INIT, its APPENDs and FINALIZE)
    /// and reports the media id and X's processing state.
    ///
    /// The caller polls [`Self::poll_profile_photo`] on its own executor, then
    /// publishes with [`Self::publish_profile_photo`].
    pub fn start_profile_photo_upload(&self, bytes: &[u8]) -> Result<upload::UploadProgress> {
        let plan = upload::plan_image_upload(bytes.len(), upload::PROFILE_IMAGE_MEDIA_TYPE);
        let mut transport = MediaUploader::new(self);
        upload::start_upload(&mut transport, &plan, bytes)
    }

    /// Asks X whether the uploaded picture has finished processing.
    pub fn poll_profile_photo(&self, media_id: &str) -> Result<upload::MediaStatus> {
        let mut transport = MediaUploader::new(self);
        upload::poll_upload(&mut transport, media_id)
    }

    /// Starts one post media upload (INIT, its APPENDs and FINALIZE) with the
    /// post's own category, and reports the media id and X's processing state.
    ///
    /// The caller polls `poll_media` on its own executor; a photo is usually
    /// ready straight after FINALIZE, while a video or GIF is processed
    /// asynchronously.
    pub fn start_media_upload(
        &self,
        bytes: &[u8],
        media_type: &str,
        category: &'static str,
    ) -> Result<upload::UploadProgress> {
        let plan = upload::plan_upload(bytes.len(), media_type, category);
        let mut transport = MediaUploader::with_type(self, media_type);
        upload::start_upload(&mut transport, &plan, bytes)
    }

    /// Asks X whether an uploaded post media has finished processing.
    pub fn poll_media(&self, media_id: &str) -> Result<upload::MediaStatus> {
        let mut transport = MediaUploader::new(self);
        upload::poll_upload(&mut transport, media_id)
    }

    /// Registers one uploaded photo's description before it is posted.
    pub(crate) fn set_photo_description(&self, media_id: &str, description: &str) -> Result<()> {
        self.authenticated_post_signed(
            "MediaMetadataCreate",
            upload::MEDIA_METADATA_URL,
            &upload::photo_metadata_body(media_id, description),
            upload::MEDIA_METADATA_PATH,
        )?;
        Ok(())
    }

    /// Publishes an uploaded picture as the avatar or the banner and returns
    /// the updated account.
    pub fn publish_profile_photo(&self, media_id: &str, banner: bool) -> Result<User> {
        let (op, url, form) = if banner {
            (
                "UpdateProfileBanner",
                upload::UPDATE_PROFILE_BANNER_URL,
                upload::update_profile_banner_form(media_id),
            )
        } else {
            (
                "UpdateProfileImage",
                upload::UPDATE_PROFILE_IMAGE_URL,
                upload::update_profile_image_form(media_id),
            )
        };
        let answer = self.authenticated_form_post(op, url, &form)?;
        let user = parse::user(&answer);
        if user.screen_name.is_empty() && user.name.is_empty() {
            return Err(anyhow!("{op} response did not contain a user"));
        }
        Ok(user)
    }

    /// Removes the viewer's banner and returns the updated account.
    pub fn remove_profile_banner(&self) -> Result<User> {
        let form = upload::remove_profile_banner_form();
        let answer = self.authenticated_form_post(
            "RemoveProfileBanner",
            upload::REMOVE_PROFILE_BANNER_URL,
            &form,
        )?;
        let user = parse::user(&answer);
        if user.screen_name.is_empty() && user.name.is_empty() {
            return Err(anyhow!(
                "RemoveProfileBanner response did not contain a user"
            ));
        }
        Ok(user)
    }

    /// Sends one multipart POST with the session's headers.
    ///
    /// The 1.1 media endpoints take multipart/form-data, not the urlencoded
    /// body the account writes use.
    fn authenticated_multipart(
        &self,
        op: &str,
        url: &str,
        form: reqwest::blocking::multipart::Form,
    ) -> Result<Value> {
        let path = Url::parse(url)?.path().to_owned();
        let tid = self.txids.generate("POST", &path)?;
        let session = self.session();
        let resp = self
            .http
            .post(url)
            .header("cookie", session_cookies(&session))
            .header("x-csrf-token", session.ct0.clone())
            .header("x-client-transaction-id", tid)
            .multipart(form)
            .send()
            .map_err(reqwest::Error::without_url)?;
        self.read_response(op, &path, resp)
    }

    /// The feature switches the web client sends for an operation.
    ///
    /// The query-id table carries per-operation feature sets; those are used
    /// when the cache has them, and the snapshot compiled into the client is
    /// the fallback for an operation the table does not describe.
    fn features(&self, op: &str) -> Value {
        self.qids
            .features(op)
            .unwrap_or_else(|| snapshot_features(op))
    }
}

/// The feature switches the account timelines (`UserTweets`,
/// `UserTweetsAndReplies`, `UserMedia`) need, copied from
/// fa0311/twitter-openapi's `placeholder.json` (fetched 2026-11-30).
///
/// All three ship exactly this set; the reduced read set the home timeline
/// uses leaves out switches X checks when it builds a profile feed.
fn profile_timeline_features() -> Value {
    json!({
        "rweb_video_screen_enabled": false,
        "rweb_cashtags_enabled": true,
        "profile_label_improvements_pcf_label_in_post_enabled": true,
        "responsive_web_profile_redirect_enabled": true,
        "rweb_tipjar_consumption_enabled": false,
        "verified_phone_label_enabled": false,
        "creator_subscriptions_tweet_preview_api_enabled": true,
        "responsive_web_graphql_timeline_navigation_enabled": true,
        "premium_content_api_read_enabled": false,
        "communities_web_enable_tweet_community_results_fetch": true,
        "c9s_tweet_anatomy_moderator_badge_enabled": true,
        "responsive_web_grok_analyze_button_fetch_trends_enabled": false,
        "responsive_web_grok_analyze_post_followups_enabled": true,
        "rweb_cashtags_composer_attachment_enabled": true,
        "responsive_web_jetfuel_frame": true,
        "rweb_sports_post_context_enabled": true,
        "responsive_web_grok_share_attachment_enabled": true,
        "responsive_web_grok_annotations_enabled": true,
        "articles_preview_enabled": true,
        "responsive_web_edit_tweet_api_enabled": true,
        "rweb_conversational_replies_downvote_enabled": false,
        "graphql_is_translatable_rweb_tweet_is_translatable_enabled": true,
        "view_counts_everywhere_api_enabled": true,
        "longform_notetweets_consumption_enabled": true,
        "responsive_web_twitter_article_tweet_consumption_enabled": true,
        "content_disclosure_indicator_enabled": true,
        "content_disclosure_ai_generated_indicator_enabled": true,
        "responsive_web_grok_show_grok_translated_post": true,
        "responsive_web_grok_analysis_button_from_backend": true,
        "post_ctas_fetch_enabled": false,
        "freedom_of_speech_not_reach_fetch_enabled": true,
        "standardized_nudges_misinfo": true,
        "tweet_with_visibility_results_prefer_gql_limited_actions_policy_enabled": true,
        "longform_notetweets_rich_text_read_enabled": true,
        "longform_notetweets_inline_media_enabled": false,
        "responsive_web_nested_quote_preview_enabled": true,
        "responsive_web_grok_image_annotation_enabled": true,
        "responsive_web_grok_imagine_annotation_enabled": true,
        "responsive_web_grok_community_note_auto_translation_is_enabled": true,
        "responsive_web_enhance_cards_enabled": false
    })
}

/// The variables every account timeline sends: the account, a page size, the
/// cursor (`None` asks for the newest page) and the reply switches.
fn user_timeline_vars(user_id: &str, cursor: Option<&str>, with_community: bool) -> Value {
    let mut vars = json!({
        "userId": user_id,
        "count": 20,
        "cursor": cursor,
        "includePromotedContent": false,
    });
    if with_community {
        vars["withCommunity"] = json!(true);
    }
    vars
}

/// Reposts and Likes use the same ranked account timeline variables.
fn engagement_timeline_vars(post_id: &str, cursor: Option<&str>) -> Value {
    let mut vars = json!({
        "tweetId": post_id,
        "count": 20,
        "enableRanking": true,
        "includePromotedContent": true,
    });
    if let Some(cursor) = cursor {
        vars["cursor"] = json!(cursor);
    }
    vars
}

/// The variables of x-web's "Most liked" profile filter: the account timeline
/// with `sortByMostLiked` set.
fn most_liked_vars(user_id: &str, cursor: Option<&str>) -> Value {
    let mut vars = user_timeline_vars(user_id, cursor, false);
    vars["sortByMostLiked"] = json!(true);
    vars
}

/// The fixed prefix of every Explore tab timeline id.
///
/// `GenericTimelineById` names a timeline as a base64 `Timeline:` message:
/// `"Timeline:"` then `0c 00 b6 0b 00 01 00 00 00`, the tab name and `00 00`.
/// A page names its own four ids in `body.timelines[].timeline.id`, and these
/// are the same bytes for `trending`, `news`, `sports` and `entertainment`.
const EXPLORE_TIMELINE_PREFIX: [u8; 18] = [
    0x54, 0x69, 0x6d, 0x65, 0x6c, 0x69, 0x6e, 0x65, 0x3a, 0x0c, 0x00, 0xb6, 0x0b, 0x00, 0x01, 0x00,
    0x00, 0x00,
];

/// The GraphQL variables one search page sends: the query exactly as the
/// user wrote it (a hashtag keeps its #, a cashtag its $), the tab's product
/// and the cursor. The variables are JSON, so the sigils need no escaping.
pub(crate) fn search_variables(query: &str, product: SearchProduct, cursor: Option<&str>) -> Value {
    json!({
        "rawQuery": query,
        "count": 20,
        "querySource": "typed_query",
        "product": product.wire(),
        "cursor": cursor,
    })
}

/// The timeline id of an Explore tab.
fn explore_timeline_id(tab: &str) -> String {
    let mut bytes = EXPLORE_TIMELINE_PREFIX.to_vec();
    bytes.push(u8::try_from(tab.len()).unwrap_or(0));
    bytes.extend_from_slice(tab.as_bytes());
    bytes.extend_from_slice(&[0x00, 0x00]);
    BASE64_STANDARD.encode(bytes)
}

/// The parameters x-web sends with both direct-message reads.
///
/// The inbox and conversation endpoints share this query: it asks for user
/// cards, group and conversation metadata, reactions support and the media
/// extensions the thread renders, while asking X not to filter or
/// quality-sort the messages.
/// Percent-encodes the punctuation the GraphQL variables use.
fn encode_variables(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '{' => out.push_str("%7B"),
            '}' => out.push_str("%7D"),
            '"' => out.push_str("%22"),
            ':' => out.push_str("%3A"),
            ',' => out.push_str("%2C"),
            ' ' => out.push_str("%20"),
            other => out.push(other),
        }
    }
    out
}
fn dm_query() -> Vec<(&'static str, String)> {
    const PARAMS: [(&str, &str); 20] = [
        ("nsfw_filtering_enabled", "false"),
        ("filter_low_quality", "true"),
        ("include_quality", "all"),
        ("include_profile_interstitial_type", "1"),
        ("include_blocking", "1"),
        ("include_blocked_by", "1"),
        ("include_followed_by", "1"),
        ("include_want_retweets", "1"),
        ("include_mute_edge", "1"),
        ("include_can_dm", "1"),
        ("include_can_media_tag", "1"),
        ("include_ext_is_blue_verified", "1"),
        ("include_ext_verified_type", "1"),
        ("include_ext_profile_image_shape", "1"),
        ("skip_status", "1"),
        ("dm_users", "true"),
        ("include_groups", "true"),
        ("include_conversation_info", "true"),
        ("supports_reactions", "true"),
        (
            "ext",
            "mediaColor,altText,mediaStats,highlightedLabel,cameraMoment",
        ),
    ];
    PARAMS
        .iter()
        .map(|(name, value)| (*name, (*value).to_owned()))
        .collect()
}

/// The feature switches `x.com` sends with `CreateTweet`, as compiled into
/// the client.
///
/// Copied from fa0311/twitter-openapi's `placeholder.json` (fetched
/// 2026-11-30); the read operations use a much smaller set, which
/// `CreateTweet` rejects. Used until the cached table provides its own set.
fn snapshot_create_tweet_features() -> Value {
    json!({
        "premium_content_api_read_enabled": false,
        "communities_web_enable_tweet_community_results_fetch": true,
        "c9s_tweet_anatomy_moderator_badge_enabled": true,
        "responsive_web_grok_analyze_button_fetch_trends_enabled": false,
        "responsive_web_grok_analyze_post_followups_enabled": true,
        "rweb_cashtags_composer_attachment_enabled": true,
        "responsive_web_jetfuel_frame": true,
        "rweb_sports_post_context_enabled": true,
        "responsive_web_grok_share_attachment_enabled": true,
        "responsive_web_grok_annotations_enabled": true,
        "responsive_web_edit_tweet_api_enabled": true,
        "rweb_conversational_replies_downvote_enabled": false,
        "graphql_is_translatable_rweb_tweet_is_translatable_enabled": true,
        "view_counts_everywhere_api_enabled": true,
        "longform_notetweets_consumption_enabled": true,
        "responsive_web_twitter_article_tweet_consumption_enabled": true,
        "content_disclosure_indicator_enabled": true,
        "content_disclosure_ai_generated_indicator_enabled": true,
        "responsive_web_grok_show_grok_translated_post": true,
        "responsive_web_grok_analysis_button_from_backend": true,
        "post_ctas_fetch_enabled": false,
        "longform_notetweets_rich_text_read_enabled": true,
        "longform_notetweets_inline_media_enabled": false,
        "profile_label_improvements_pcf_label_in_post_enabled": true,
        "responsive_web_profile_redirect_enabled": true,
        "rweb_tipjar_consumption_enabled": false,
        "verified_phone_label_enabled": false,
        "responsive_web_nested_quote_preview_enabled": true,
        "articles_preview_enabled": true,
        "rweb_cashtags_enabled": true,
        "responsive_web_grok_community_note_auto_translation_is_enabled": true,
        "freedom_of_speech_not_reach_fetch_enabled": true,
        "standardized_nudges_misinfo": true,
        "tweet_with_visibility_results_prefer_gql_limited_actions_policy_enabled": true,
        "responsive_web_grok_image_annotation_enabled": true,
        "responsive_web_grok_imagine_annotation_enabled": true,
        "responsive_web_graphql_timeline_navigation_enabled": true
    })
}

/// The wide 42-switch feature set x-web sends for its page operations
/// (`ConnectTabTimeline`, `UserRepostsTimeline`, `Likes`,
/// `ListsManagementPageTimeline`, `CommunitiesExploreTimeline`), copied from
/// fa0311/twitter-openapi's `placeholder.json` (fetched 2026-11-30). The
/// reduced read set the home timeline uses is rejected by these pages.
fn wide_timeline_features() -> Value {
    const SWITCHES: [(&str, bool); 42] = [
        ("rweb_video_screen_enabled", false),
        ("rweb_cashtags_enabled", true),
        ("profile_label_improvements_pcf_label_in_post_enabled", true),
        ("responsive_web_profile_redirect_enabled", true),
        ("rweb_tipjar_consumption_enabled", false),
        ("verified_phone_label_enabled", false),
        ("creator_subscriptions_tweet_preview_api_enabled", true),
        ("responsive_web_graphql_timeline_navigation_enabled", true),
        ("premium_content_api_read_enabled", false),
        ("communities_web_enable_tweet_community_results_fetch", true),
        ("c9s_tweet_anatomy_moderator_badge_enabled", true),
        (
            "responsive_web_grok_analyze_button_fetch_trends_enabled",
            false,
        ),
        ("responsive_web_grok_analyze_post_followups_enabled", true),
        ("rweb_cashtags_composer_attachment_enabled", true),
        ("responsive_web_jetfuel_frame", true),
        ("rweb_sports_post_context_enabled", true),
        ("x_elections_post_context_enabled", true),
        ("responsive_web_grok_share_attachment_enabled", true),
        ("responsive_web_grok_annotations_enabled", true),
        ("articles_preview_enabled", true),
        ("responsive_web_edit_tweet_api_enabled", true),
        ("rweb_conversational_replies_downvote_enabled", false),
        (
            "graphql_is_translatable_rweb_tweet_is_translatable_enabled",
            true,
        ),
        ("view_counts_everywhere_api_enabled", true),
        ("longform_notetweets_consumption_enabled", true),
        (
            "responsive_web_twitter_article_tweet_consumption_enabled",
            true,
        ),
        ("content_disclosure_indicator_enabled", true),
        ("content_disclosure_ai_generated_indicator_enabled", true),
        ("responsive_web_grok_show_grok_translated_post", true),
        ("responsive_web_grok_analysis_button_from_backend", true),
        ("post_ctas_fetch_enabled", true),
        ("freedom_of_speech_not_reach_fetch_enabled", true),
        ("standardized_nudges_misinfo", true),
        (
            "tweet_with_visibility_results_prefer_gql_limited_actions_policy_enabled",
            true,
        ),
        ("longform_notetweets_rich_text_read_enabled", true),
        ("longform_notetweets_inline_media_enabled", false),
        ("responsive_web_nested_quote_preview_enabled", true),
        ("responsive_web_grok_image_annotation_enabled", true),
        ("responsive_web_grok_imagine_annotation_enabled", true),
        ("responsive_web_made_on_x_label_enabled", false),
        (
            "responsive_web_grok_community_note_auto_translation_is_enabled",
            true,
        ),
        ("responsive_web_enhance_cards_enabled", false),
    ];
    let mut map = serde_json::Map::with_capacity(SWITCHES.len());
    for (name, on) in SWITCHES {
        map.insert(name.to_owned(), Value::Bool(on));
    }
    Value::Object(map)
}

/// The operation name and URL behind a follow toggle.
fn friendships_endpoint(on: bool) -> (&'static str, &'static str) {
    if on {
        ("FriendshipsCreate", FRIENDSHIPS_CREATE_URL)
    } else {
        ("FriendshipsDestroy", FRIENDSHIPS_DESTROY_URL)
    }
}

/// The form the web client posts to the friends endpoints: the account, plus
/// the user-card switches that make the answer carry the account it changed.
/// Runs the chunked media upload over the real HTTP client, one call at a
/// time, so `upload::run_upload` can drive it like the tests' mock.
struct MediaUploader<'a> {
    client: &'a XClient,
    /// The MIME type the APPEND parts declare; a video's parts must not claim
    /// to be a profile JPEG.
    media_type: &'a str,
}

impl<'a> MediaUploader<'a> {
    /// An uploader bound to the signed-in client for a profile picture.
    fn new(client: &'a XClient) -> Self {
        Self {
            client,
            media_type: upload::PROFILE_IMAGE_MEDIA_TYPE,
        }
    }

    /// An uploader whose APPEND parts carry a post media type.
    fn with_type(client: &'a XClient, media_type: &'a str) -> Self {
        Self { client, media_type }
    }
}

impl upload::MediaTransport for MediaUploader<'_> {
    fn send(&mut self, call: upload::UploadCall<'_>) -> Result<Value> {
        use reqwest::blocking::multipart::{Form, Part};
        // STATUS is a query-string GET: sent as a multipart (or as a form)
        // POST the upload host answers 400 "media parameter is missing", while
        // X's legacy media STATUS takes command and media_id in the query
        // string (1 Dec live run: the GIF and video polls). INIT and FINALIZE
        // accept the multipart body, as the white photo showed.
        if let upload::UploadCall::Status(fields) = call {
            return self
                .client
                .authenticated_get("MediaUpload", upload::MEDIA_UPLOAD_URL, fields);
        }
        let mut form = Form::new();
        match call {
            upload::UploadCall::Init(fields) | upload::UploadCall::Finalize(fields) => {
                for (name, value) in fields {
                    form = form.text(*name, value.clone());
                }
            }
            upload::UploadCall::Status(_) => unreachable!("handled above"),
            upload::UploadCall::Append {
                form: fields,
                bytes,
            } => {
                for (name, value) in fields {
                    form = form.text(*name, value.clone());
                }
                form = form.part(
                    "media",
                    Part::bytes(bytes.to_vec())
                        .file_name("blob")
                        .mime_str(self.media_type)?,
                );
            }
        }
        self.client
            .authenticated_multipart("MediaUpload", upload::MEDIA_UPLOAD_URL, form)
    }
}

fn friendship_form(user_id: &str) -> Vec<(&'static str, String)> {
    const SWITCHES: [(&str, &str); 11] = [
        ("include_profile_interstitial_type", "1"),
        ("include_blocking", "1"),
        ("include_blocked_by", "1"),
        ("include_followed_by", "1"),
        ("include_want_retweets", "1"),
        ("include_mute_edge", "1"),
        ("include_can_dm", "1"),
        ("include_can_media_tag", "1"),
        ("include_ext_is_blue_verified", "1"),
        ("include_ext_verified_type", "1"),
        ("include_ext_profile_image_shape", "1"),
    ];
    let mut form: Vec<(&'static str, String)> = SWITCHES
        .iter()
        .map(|(name, value)| (*name, (*value).to_owned()))
        .collect();
    form.push(("user_id", user_id.to_owned()));
    form
}

/// Whether a friends answer reports the account as followed, when it says.
fn follow_state(v: &Value) -> Option<bool> {
    v.get("following")
        .and_then(Value::as_bool)
        .or_else(|| v.pointer("/legacy/following").and_then(Value::as_bool))
}

/// User-card switches the web client adds to every profile write.
const PROFILE_FORM_SWITCHES: [(&str, &str); 12] = [
    ("include_profile_interstitial_type", "1"),
    ("include_blocking", "1"),
    ("include_blocked_by", "1"),
    ("include_followed_by", "1"),
    ("include_want_retweets", "1"),
    ("include_mute_edge", "1"),
    ("include_can_dm", "1"),
    ("include_can_media_tag", "1"),
    ("include_ext_is_blue_verified", "1"),
    ("include_ext_verified_type", "1"),
    ("include_ext_profile_image_shape", "1"),
    ("skip_status", "1"),
];

/// The birthdate half of a profile save, the way x-web's settings page sends
/// it: a complete date rides the same `update_profile` call with its two
/// audiences, and a removal is three zeros with no audience fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BirthdateUpdate {
    /// A complete date, with who may see the month and day and who may see
    /// the year.
    Set {
        day: u8,
        month: u8,
        year: u16,
        visibility: BirthdayVisibility,
        year_visibility: BirthdayVisibility,
    },
    /// x-web's `updateProfile({birthdate_day: 0, …})`.
    Remove,
}

/// The fields the Edit profile modal saves.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileUpdate {
    /// Display name (X allows 50 characters).
    pub name: String,
    /// Bio text (160 characters).
    pub description: String,
    /// Location (30 characters).
    pub location: String,
    /// Website (100 characters).
    pub url: String,
    /// The birthdate, when the sheet's draft named one or removed it.
    pub birthdate: Option<BirthdateUpdate>,
}

impl ProfileUpdate {
    /// The form the web client posts to `account/update_profile.json`.
    ///
    /// Every field is sent even when empty, because that is how X clears a
    /// value; the switches ask for the user card the answer carries.
    fn form(&self) -> Vec<(&'static str, String)> {
        let mut form: Vec<(&'static str, String)> = PROFILE_FORM_SWITCHES
            .iter()
            .map(|(name, value)| (*name, (*value).to_owned()))
            .collect();
        form.push(("name", self.name.clone()));
        form.push(("description", self.description.clone()));
        form.push(("location", self.location.clone()));
        form.push(("url", self.url.clone()));
        match self.birthdate {
            Some(BirthdateUpdate::Set {
                day,
                month,
                year,
                visibility,
                year_visibility,
            }) => {
                form.push(("birthdate_day", day.to_string()));
                form.push(("birthdate_month", month.to_string()));
                form.push(("birthdate_year", year.to_string()));
                form.push(("birthdate_visibility", visibility.as_wire().to_owned()));
                form.push((
                    "birthdate_year_visibility",
                    year_visibility.as_wire().to_owned(),
                ));
            }
            Some(BirthdateUpdate::Remove) => {
                form.push(("birthdate_day", String::from("0")));
                form.push(("birthdate_month", String::from("0")));
                form.push(("birthdate_year", String::from("0")));
            }
            None => {}
        }
        form
    }
}

/// The body X expects for a GraphQL mutation.
fn mutation_body(qid: &str, variables: Value) -> Value {
    json!({"variables": variables, "queryId": qid})
}

/// The operation and variables behind one Bookmark Folder edit: creating
/// takes the name, renaming takes the folder's id and its new name, deleting
/// takes the id.
///
/// Source: shared~bundle.Birdwatch~…~bundle.Ocf~bu.217f19822f370054a.js.
fn bookmark_folder_request(change: &crate::service::BookmarkFolderChange) -> (&'static str, Value) {
    use crate::service::BookmarkFolderChange::{Create, Delete, Rename};

    match change {
        Create(name) => ("createBookmarkFolder", json!({"name": name})),
        Rename { id, name } => (
            "EditBookmarkFolder",
            json!({"bookmark_collection_id": id, "name": name}),
        ),
        Delete(id) => (
            "DeleteBookmarkFolder",
            json!({"bookmark_collection_id": id}),
        ),
    }
}

/// The operation and variables behind adding a post to one Bookmark Folder,
/// or removing it from that folder.
fn bookmark_folder_membership(folder_id: &str, post_id: &str, add: bool) -> (&'static str, Value) {
    let op = if add {
        "bookmarkTweetToFolder"
    } else {
        "RemoveTweetFromBookmarkFolder"
    };
    (
        op,
        json!({"bookmark_collection_id": folder_id, "tweet_id": post_id}),
    )
}

/// The `cookie` header for a session, including the current CSRF token.
fn session_cookies(session: &Session) -> String {
    let mut cookies = vec![
        format!("auth_token={}", session.auth_token),
        format!("ct0={}", session.ct0),
    ];
    if let Some(twid) = session.twid.as_deref() {
        cookies.push(format!("twid={twid}"));
    }
    cookies.extend(
        session
            .extra_cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}")),
    );
    cookies.join("; ")
}

/// The operation and variables behind a like toggle: `FavoriteTweet` adds the
/// like, `UnfavoriteTweet` removes it.
fn like_mutation(id: &str, on: bool) -> (&'static str, Value) {
    if on {
        ("FavoriteTweet", json!({"tweet_id": id}))
    } else {
        (
            "UnfavoriteTweet",
            json!({"tweet_id": id, "dark_request": false}),
        )
    }
}

/// The operation and variables behind a repost toggle. Undoing a repost names
/// the reposted post `source_tweet_id` rather than `tweet_id`.
fn repost_mutation(id: &str, on: bool) -> (&'static str, Value) {
    if on {
        (
            "CreateRetweet",
            json!({"tweet_id": id, "dark_request": false}),
        )
    } else {
        (
            "DeleteRetweet",
            json!({"source_tweet_id": id, "dark_request": false}),
        )
    }
}

/// The operation and variables behind a bookmark toggle.
fn bookmark_mutation(id: &str, on: bool) -> (&'static str, Value) {
    if on {
        ("CreateBookmark", json!({"tweet_id": id}))
    } else {
        ("DeleteBookmark", json!({"tweet_id": id}))
    }
}
/// Waits a couple of seconds between List reads in the scripted live tests:
/// X's list pages can trail a write by a moment. Blocking the test thread is
/// what these one-shot scripts want, and `std::thread::sleep` is otherwise
/// disallowed in the app.
#[cfg(test)]
fn pause_between_list_reads() {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        std::hint::spin_loop();
    }
}

/// The inbox's newest boundary token and its paging one, both opaque.
pub type NotificationCursors = (Option<String>, Option<String>);

/// The variables `BirdwatchCreateRating` takes, or None when the rating has no
/// level.
///
/// x-web's sheet sends `data_v2` with the level (and the tag lists when the
/// reader picked any), names the note and its post, and says the rating came
/// from the web client. `suggestion` is the "Suggest an edit" note text, which
/// xrs does not collect yet.
fn note_rating_variables(note_id: &str, tweet_id: &str, rating: &NoteRating) -> Option<Value> {
    let level = rating.level?;
    let mut data = serde_json::Map::new();
    data.insert("helpfulness_level".to_owned(), json!(level.wire()));
    if !rating.tags.is_empty() {
        let key = match level {
            NoteRatingLevel::NotHelpful => "not_helpful_tags",
            NoteRatingLevel::Helpful | NoteRatingLevel::SomewhatHelpful => "helpful_tags",
        };
        data.insert(key.to_owned(), json!(rating.tags));
    }
    Some(json!({
        "note_id": note_id,
        "tweet_id": tweet_id,
        "data_v2": Value::Object(data),
        // x-web names where a rating came from; the web client is "Twitter"
        // on the web platform.
        "rating_source": "Twitter",
        "source_platform": "Web",
        "for_live_note": false,
        "suggestion": "",
    }))
}

/// The operation and variables behind pinning or unpinning a List.
///
/// X takes one input object: the timeline's rest id and its type ("List" or
/// "Community"), which is what x-web's toggle action builds from its `{id,
/// type}` call.
fn timeline_pin_mutation(id: &str, kind: &str, on: bool) -> (&'static str, Value) {
    let op = if on { "PinTimeline" } else { "UnpinTimeline" };
    (
        op,
        json!({
            "pinnedTimelineItem": {
                "id": id,
                "pinned_timeline_type": kind,
            }
        }),
    )
}

/// The request that marks the notification timeline read up to one entry
/// position.
///
/// x-web's `updateNotificationsLastSeenCursor` posts the newest entry's
/// `sortIndex` as `cursor` to `2/notifications/<kind>/last_seen_cursor`;
/// the kind is the timeline the reader is on (`all` or `mentions`), lowercased
/// from x-web's `All`/`Mentions` labels.
fn last_seen_request(cursor: &str, kind: &str) -> (String, Value) {
    let kind = kind.to_ascii_lowercase();
    // x-web's postURT prefixes `/2/` (its `getURT` reads the same timeline
    // from `/2/notifications/...`), so this is not a 1.1 endpoint. The cursor
    // travels as the `cursor` query parameter: the endpoint answers
    // "cursor: queryParam is required" for a JSON body.
    (
        format!(
            "https://x.com/i/api/2/notifications/{kind}/last_seen_cursor.json?cursor={}",
            encoded_query_value(cursor)
        ),
        json!({}),
    )
}

/// `value` with everything outside the URL-unreserved set percent-encoded, so
/// a value taken from a payload cannot add a query parameter of its own.
fn encoded_query_value(value: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(*byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// The card API path a poll vote posts to: the payload's `api` binding, which
/// must be a plain path below the card host.
///
/// The value comes from a payload, so a traversal, an absolute path or an
/// address of another host is refused rather than posted to.
fn poll_vote_path(vote_path: &str) -> Option<String> {
    let vote_path = vote_path.trim();
    if vote_path.starts_with("//") {
        return None;
    }
    let path = vote_path.trim_start_matches('/');
    let path = path.strip_prefix("v2/capi/").unwrap_or(path);
    if path.is_empty()
        || path.starts_with('/')
        || path.contains("..")
        || !path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'/' | b'.' | b'-'))
    {
        return None;
    }
    Some(path.to_owned())
}

/// Whether every GraphQL error is X's own `default_banner_media_results`
/// decode failure: the answer reports a `DecodeException` on that path while
/// the list write already applied, so the write stands.
///
/// The path's first element is the operation's answer object, which differs
/// per operation (`list` for the create and edit, `list_subscribe_v3` for
/// the follow, seen live 1 Dec 2026), so only the banner field is matched.
fn banner_decode_only(errors: &[Value]) -> bool {
    !errors.is_empty()
        && errors.iter().all(|error| {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_ascii_lowercase();
            let on_banner = error
                .get("path")
                .and_then(Value::as_array)
                .is_some_and(|path| {
                    path.len() >= 2
                        && path[0]
                            .as_str()
                            .is_some_and(|name| name.starts_with("list"))
                        && path[1].as_str() == Some("default_banner_media_results")
                });
            message.contains("decodeexception") && on_banner
        })
}

/// The path a notification's `Urt` endpoint may name: a version, then
/// `notifications/view/`, then one token and `.json`.
///
/// The value comes from a payload, so anything else (another host, a path
/// traversal, a second segment) is dropped rather than fetched.
fn notification_view_path(url: &str) -> Option<String> {
    let path = url.trim().trim_start_matches('/');
    let (version, rest) = path.split_once('/')?;
    if !version_path_version(version) {
        return None;
    }
    let mut parts = rest.split('/');
    if parts.next()? != "notifications" || parts.next()? != "view" {
        return None;
    }
    let token = parts.next()?.strip_suffix(".json")?;
    if parts.next().is_some()
        || token.is_empty()
        || !token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        return None;
    }
    Some(format!("/{version}/notifications/view/{token}.json"))
}

/// Whether `version` is a bare number or `major.minor`, both all digits.
fn version_path_version(version: &str) -> bool {
    let numeric = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    match version.split_once('.') {
        Some((major, minor)) => numeric(major) && numeric(minor),
        None => numeric(version),
    }
}

/// The variables `CreateList` takes: the name X validates (1-25 characters), an
/// optional description and whether the list is private.
fn list_create_variables(name: &str, description: &str, private: bool) -> Value {
    json!({
        "name": name,
        "description": description,
        "isPrivate": private,
    })
}

/// The variables `UpdateList` takes; the id names the list and the rest are the
/// fields the edit sheet can change.
fn list_update_variables(id: &str, name: &str, description: &str, private: bool) -> Value {
    json!({
        "listId": id,
        "name": name,
        "description": description,
        "isPrivate": private,
    })
}

/// The operation and variables behind a follow/unfollow of someone else's
/// list.
fn list_subscription(id: &str, follow: bool) -> (&'static str, Value) {
    let op = if follow {
        "ListSubscribe"
    } else {
        "ListUnsubscribe"
    };
    (op, json!({ "listId": id }))
}

/// The operation and variables behind joining or leaving a community.
fn community_membership(community_id: &str, join: bool) -> (&'static str, Value) {
    let op = if join {
        "JoinCommunity"
    } else {
        "LeaveCommunity"
    };
    (op, json!({ "communityId": community_id }))
}

/// The operation and variables behind deleting one of the viewer's posts.
fn delete_mutation(id: &str) -> (&'static str, Value) {
    (
        "DeleteTweet",
        json!({"tweet_id": id, "dark_request": false}),
    )
}

/// The operation and variables behind pinning or unpinning a post. Pinning has
/// no feature switches and names the post `tweet_id`.
fn pin_mutation(id: &str, on: bool) -> (&'static str, Value) {
    if on {
        ("PinTweet", json!({"tweet_id": id}))
    } else {
        ("UnpinTweet", json!({"tweet_id": id}))
    }
}

/// The current bundle's Relay unpin, whose compiled argument is `tweetId`.
fn unpin_relay_mutation(id: &str) -> (&'static str, Value) {
    ("unpinTweetMutation", json!({"tweetId": id}))
}

/// The operation and variables behind a reply-audience change.
///
/// x-web sends `ConversationControlChange` with the post and a mode; going
/// back to Everyone has no mode, so it sends `ConversationControlDelete`.
fn conversation_control_mutation(id: &str, audience: ReplyAudience) -> (&'static str, Value) {
    match audience.wire_mode() {
        Some(mode) => (
            "ConversationControlChange",
            json!({"tweet_id": id, "mode": mode}),
        ),
        None => ("ConversationControlDelete", json!({"tweet_id": id})),
    }
}

/// Whether a failure is X's "Query not found" for a stale id.
fn query_not_found(error: &anyhow::Error) -> bool {
    format!("{error:#}")
        .to_ascii_lowercase()
        .contains("query not found")
}

/// The script URLs in the web shell's HTML, in document order.
fn bundle_scripts(html: &str) -> Vec<String> {
    let bytes = html.as_bytes();
    let mut out = Vec::new();
    for (at, _) in html.match_indices(".js") {
        let mut start = at;
        while start > 0 && !matches!(bytes[start - 1], b'"' | b'\'' | b' ' | b'>' | b'(') {
            start -= 1;
        }
        let mut end = at + 3;
        while end < html.len() && !matches!(bytes[end], b'"' | b'\'' | b' ' | b'>' | b')') {
            end += 1;
        }
        let url = &html[start..end];
        if url.starts_with("https://abs.twimg.com/") && !out.iter().any(|seen| seen == url) {
            out.push(url.to_owned());
            if out.len() >= 40 {
                break;
            }
        }
    }
    out
}

/// The query id a bundle chunk carries for `op`.
///
/// A descriptor reads `{queryId:"<id>",operationName:"<op>",...}`; the id
/// nearest before the operation name is the one for it.
fn qid_from_bundle(body: &str, op: &str) -> Option<String> {
    let needle = format!("operationName:\"{op}\"");
    let at = body.find(&needle)?;
    let before = &body[..at];
    let start = before.rfind("queryId:\"")? + "queryId:\"".len();
    let rest = &body[start..];
    let end = rest.find('"')?;
    let id = &rest[..end];
    (!id.is_empty() && id.len() <= 64).then(|| id.to_owned())
}

/// The variables behind the home new-posts poll.
fn home_new_vars(seen: &[String]) -> Value {
    let mut vars = json!({"count":20,"cursor":null,"includePromotedContent":false});
    if !seen.is_empty() {
        vars["seenTweetIds"] = json!(seen);
        vars["forcePost"] = json!(true);
    }
    vars
}

/// Top-level JSON key names, for diagnosis without logging any values.
fn top_level_keys(v: &Value) -> String {
    v.as_object()
        .map(|object| object.keys().cloned().collect::<Vec<_>>().join(", "))
        .unwrap_or_default()
}

/// Whether GraphQL errors say the query id is stale. X rotates ids with
/// every web build, and the only signal is a message like "Query not found".
fn is_invalid_query(errors: &str) -> bool {
    /// Wording X uses for a query id it no longer serves.
    const MARKERS: [&str; 4] = ["not found", "invalid", "unknown query", "stale"];
    let lowered = errors.to_ascii_lowercase();
    lowered.contains("query") && MARKERS.iter().any(|marker| lowered.contains(marker))
}

/// The first 300 characters of every GraphQL `errors[].message`, joined.
fn error_messages(v: &Value) -> String {
    /// Diagnostic bound: enough of a message to identify the failure, no body.
    const LIMIT: usize = 300;
    let messages: Vec<String> = v
        .get("errors")
        .and_then(Value::as_array)
        .map(|errors| {
            errors
                .iter()
                .filter_map(|error| error.get("message").and_then(Value::as_str))
                .map(|message| message.chars().take(LIMIT).collect())
                .collect()
        })
        .unwrap_or_default();
    if messages.is_empty() {
        String::from("none")
    } else {
        messages.join(" | ")
    }
}
/// The feature switches compiled into the client, for operations the cached
/// table does not describe.
fn snapshot_features(op: &str) -> Value {
    // These pages all need the wide timeline switch set, not the reduced
    // read set the home timeline takes.
    if matches!(
        op,
        "ConnectTabTimeline"
            | "UserRepostsTimeline"
            | "Retweeters"
            | "Likes"
            | "ListsManagementPageTimeline"
            | "ListLatestTweetsTimeline"
            | "CommunitiesExploreTimeline"
            | "CommunityTweetsTimeline"
            | "CommunityMediaTimeline"
            | "UserHighlightsTweets"
            | "CommunityAboutTimeline"
    ) {
        return wide_timeline_features();
    }
    if matches!(op, "UserTweets" | "UserTweetsAndReplies" | "UserMedia") {
        return profile_timeline_features();
    }
    if op == "CreateTweet" {
        return snapshot_create_tweet_features();
    }
    if op == "UserByRestId" {
        // The viewer's profile needs the profile feature set, taken from
        // fa0311/twitter-openapi placeholder.json (fetched 2026-11-29).
        return json!({
            "hidden_profile_subscriptions_enabled": true,
            "profile_label_improvements_pcf_label_in_post_enabled": true,
            "responsive_web_profile_redirect_enabled": true,
            "rweb_tipjar_consumption_enabled": false,
            "verified_phone_label_enabled": false,
            "highlights_tweets_tab_ui_enabled": true,
            "responsive_web_twitter_article_notes_tab_enabled": true,
            "subscriptions_feature_can_gift_premium": false,
            "creator_subscriptions_tweet_preview_api_enabled": true,
            "responsive_web_graphql_timeline_navigation_enabled": true
        });
    }
    json!({"withCommunity":false,"withUserResults":true,"withBirdwatchNotes":false,"withVoice":false,"withV2Timeline":true})
}

/// Longest response body kept in an HTTP error: enough to name the failure,
/// not a whole page of text (which may repeat a token the server echoed).
const MAX_ERROR_BODY: usize = 512;

/// `body` cut to [`MAX_ERROR_BODY`] bytes at a character boundary.
fn truncated_body(body: String) -> String {
    if body.len() <= MAX_ERROR_BODY {
        return body;
    }
    let mut end = MAX_ERROR_BODY;
    while !body.is_char_boundary(end) {
        end -= 1;
    }
    match body.get(..end) {
        Some(head) => format!("{head}…"),
        None => String::new(),
    }
}

/// Writes a raw response body to `XRS_DUMP_DIR` when set (development aid; never logs secrets).
/// Inert in release builds, where `dev_aid` reads no aids.
fn dump_response(path: &str, body: &str) {
    let Some(dir) = crate::dev_aid::aid("XRS_DUMP_DIR") else {
        return;
    };
    let name = path.rsplit('/').next().unwrap_or("response");
    let file = Path::new(&dir).join(format!("{name}.json"));
    if let Some(parent) = file.parent()
        && let Err(error) = fs::create_dir_all(parent)
    {
        debug!("failed to create response dump directory: {error}");
        return;
    }
    if let Err(error) = fs::write(&file, body) {
        debug!("failed to dump response to {}: {error}", file.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_redirect_stays_on_xs_own_hosts() {
        for allowed in [
            "https://x.com/i/api/graphql/x",
            "https://api.x.com/2/users/1",
            "https://upload.x.com/i/media/upload.json",
            "https://caps.x.com/x",
            "https://X.COM./i/api/x",
        ] {
            assert!(
                redirect_target_allowed(&Url::parse(allowed).unwrap()),
                "{allowed}"
            );
        }
        for denied in [
            "http://x.com/i/api/x",
            "https://example.com/x",
            "https://x.com.evil.example/x",
            "https://evil.example/x?next=https://x.com/",
            "https://api.x.com.example/x",
            "https://api.x.com:8443/x",
            "ftp://x.com/x",
        ] {
            assert!(
                !redirect_target_allowed(&Url::parse(denied).unwrap()),
                "{denied}"
            );
        }
    }

    #[test]
    fn a_live_test_download_only_reads_xs_media_hosts() {
        for allowed in [
            "https://pbs.twimg.com/media/ABC.jpg",
            "https://video.twimg.com/ext_tw_video/x.mp4",
            "https://abs.twimg.com/icons/x.png",
            "https://ton.twitter.com/i/ton/data/x.jpg",
            "https://media.tenor.com/x/y.gif",
            "https://media1.tenor.com/x/y.gif",
            "https://media0.giphy.com/media/x/giphy.gif",
        ] {
            assert!(
                image_fetch_host_allowed(&Url::parse(allowed).unwrap()),
                "{allowed}"
            );
        }
        for denied in [
            "http://pbs.twimg.com/media/ABC.jpg",
            "https://example.com/avatar.jpg",
            "https://pbs.twimg.com.evil.example/x.jpg",
            "https://giphy.com/x.gif",
            "https://evil.giphy.com/x.gif",
            "https://media.tenor.com:8443/x.gif",
            "file:///C:/Users/x/a.png",
        ] {
            assert!(
                !image_fetch_host_allowed(&Url::parse(denied).unwrap()),
                "{denied}"
            );
        }
    }

    #[test]
    fn a_poll_vote_path_stays_a_plain_path_on_the_card_host() {
        assert_eq!(
            poll_vote_path("passthrough/1").as_deref(),
            Some("passthrough/1")
        );
        assert_eq!(
            poll_vote_path("/v2/capi/passthrough/1").as_deref(),
            Some("passthrough/1")
        );
        for bad in [
            "",
            "/",
            "../../1.1/dm/inbox.json",
            "a/../../b",
            "//evil.example/x",
            "a b",
            "a?b=1",
            "a#b",
            "https://evil.example/x",
            "a\\b",
        ] {
            assert_eq!(poll_vote_path(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_cursor_cannot_add_a_query_parameter() {
        let (url, _) = last_seen_request("a&b=c#d", "All");
        assert!(url.ends_with("?cursor=a%26b%3Dc%23d"), "{url}");
        assert_eq!(url.matches('?').count(), 1, "{url}");
        let (url, _) = last_seen_request("1700000000000", "Mentions");
        assert!(url.contains("/notifications/mentions/"), "{url}");
        assert!(url.ends_with("?cursor=1700000000000"), "{url}");
    }

    #[test]
    fn a_notification_view_path_is_checked_against_the_urt_shape() {
        assert_eq!(
            notification_view_path("/2/notifications/view/abc_DEF-1.json").as_deref(),
            Some("/2/notifications/view/abc_DEF-1.json")
        );
        assert_eq!(
            notification_view_path("2.1/notifications/view/xy.json").as_deref(),
            Some("/2.1/notifications/view/xy.json")
        );
        for bad in [
            "/2/notifications/view/../../1.1/dm/inbox.json",
            "/2/notifications/view/x.json?y=1",
            "https://evil.example/2/notifications/view/x.json",
            "/2/likes/view/x.json",
            "/2/notifications/view/.json",
            "/2/notifications/view/x.json/more",
            "/2/notifications/view/x",
            "/notifications/view/x.json",
        ] {
            assert_eq!(notification_view_path(bad), None, "{bad}");
        }
    }

    #[test]
    fn an_error_body_is_cut_to_the_log_budget_at_a_char_boundary() {
        assert_eq!(truncated_body(String::from("short")), "short");
        let exact = "a".repeat(MAX_ERROR_BODY);
        assert_eq!(truncated_body(exact.clone()), exact);
        let long = format!("{}é{}", "a".repeat(MAX_ERROR_BODY - 1), "b".repeat(64));
        let cut = truncated_body(long);
        assert!(cut.ends_with('…'), "{cut}");
        assert!(
            cut.len() <= MAX_ERROR_BODY + '…'.len_utf8(),
            "{}",
            cut.len()
        );
        assert!(cut.starts_with(&"a".repeat(MAX_ERROR_BODY - 1)));
    }

    #[test]
    fn retweeters_uses_the_web_engagement_query_shape() {
        assert_eq!(
            engagement_timeline_vars("123", None),
            serde_json::json!({
                "tweetId": "123", "count": 20,
                "enableRanking": true, "includePromotedContent": true
            })
        );
        assert_eq!(
            engagement_timeline_vars("123", Some("next")),
            serde_json::json!({
                "tweetId": "123", "count": 20, "cursor": "next",
                "enableRanking": true, "includePromotedContent": true
            })
        );
        assert!(QIDS.contains(&("Retweeters", "VzgCyBwfqzAvPjK2E4U2vA")));
        let features = snapshot_features("Retweeters");
        assert_eq!(features.as_object().unwrap().len(), 42);
        assert_eq!(features["x_elections_post_context_enabled"], true);
        assert_eq!(features["post_ctas_fetch_enabled"], true);
        assert_eq!(features["responsive_web_made_on_x_label_enabled"], false);
    }

    #[test]
    fn a_search_sends_the_query_exactly_as_written() {
        // A hashtag keeps its # and a cashtag its $: the GraphQL variables are
        // JSON, so neither is percent-encoded on the way to SearchTimeline.
        let hashtag = search_variables("#rust", SearchProduct::Top, None);
        assert_eq!(hashtag["rawQuery"], "#rust");
        assert_eq!(hashtag["querySource"], "typed_query");
        assert_eq!(hashtag["product"], "Top");
        assert_eq!(hashtag["count"], 20);
        assert!(hashtag["cursor"].is_null(), "page one has no cursor");
        let cashtag = search_variables("$TSLA", SearchProduct::Latest, Some("abc"));
        assert_eq!(cashtag["rawQuery"], "$TSLA");
        assert_eq!(cashtag["product"], "Latest");
        assert_eq!(cashtag["cursor"], "abc");
        // The other tabs' wire values.
        assert_eq!(
            search_variables("rust", SearchProduct::People, None)["product"],
            "People"
        );
        assert_eq!(
            search_variables("rust", SearchProduct::Media, None)["product"],
            "Media"
        );
        assert_eq!(
            search_variables("rust", SearchProduct::Lists, None)["product"],
            "Lists"
        );
    }

    #[test]
    fn list_writes_name_the_fields_x_web_sends() {
        let create = list_create_variables("test", "a description", true);
        assert_eq!(create["name"], "test");
        assert_eq!(create["description"], "a description");
        assert_eq!(create["isPrivate"], true, "x-web's private flag");
        let update = list_update_variables("123", "renamed", "", false);
        assert_eq!(update["listId"], "123");
        assert_eq!(update["name"], "renamed");
        assert_eq!(update["isPrivate"], false);
    }

    #[test]
    fn a_note_rating_names_the_note_the_level_and_the_tags() {
        let helpful = NoteRating {
            level: Some(NoteRatingLevel::Helpful),
            tags: Vec::new(),
        };
        let vars = note_rating_variables("note-1", "post-1", &helpful).expect("a level is set");
        assert_eq!(vars["note_id"], "note-1");
        assert_eq!(vars["tweet_id"], "post-1");
        assert_eq!(vars["data_v2"]["helpfulness_level"], "Helpful");
        assert!(
            vars["data_v2"].get("helpful_tags").is_none(),
            "an untagged rating sends no tag list"
        );
        assert_eq!(vars["source_platform"], "Web");
        assert_eq!(vars["for_live_note"], false);

        let not_helpful = NoteRating {
            level: Some(NoteRatingLevel::NotHelpful),
            tags: vec![String::from("NoteNotNeeded")],
        };
        let vars = note_rating_variables("note-1", "post-1", &not_helpful).expect("a level is set");
        assert_eq!(vars["data_v2"]["helpfulness_level"], "NotHelpful");
        assert_eq!(vars["data_v2"]["not_helpful_tags"][0], "NoteNotNeeded");

        let somewhat = NoteRating {
            level: Some(NoteRatingLevel::SomewhatHelpful),
            tags: vec![String::from("GoodSource")],
        };
        let vars = note_rating_variables("note-1", "post-1", &somewhat).expect("a level is set");
        assert_eq!(vars["data_v2"]["helpfulness_level"], "SomewhatHelpful");
        assert_eq!(vars["data_v2"]["helpful_tags"][0], "GoodSource");

        // A rating without a level is refused before it is sent.
        assert!(note_rating_variables("n", "p", &NoteRating::default()).is_none());
    }

    #[test]
    fn a_rated_note_reads_its_status_from_the_answer() {
        let body = fs::read_to_string("tests/fixtures/birdwatch_rating_create.json")
            .expect("the fixture exists");
        let answer: Value = serde_json::from_str(&body).expect("valid fixture");
        assert_eq!(
            parse::note_rating_response(&answer),
            Ok(String::from("CurrentlyRatedHelpful"))
        );
        let refused = fs::read_to_string("tests/fixtures/birdwatch_rating_refused.json")
            .expect("the refusal fixture exists");
        let answer: Value = serde_json::from_str(&refused).expect("valid fixture");
        assert_eq!(
            parse::note_rating_response(&answer),
            Err(String::from("You are not enrolled as a contributor")),
            "a non-contributor's refusal keeps X's sentence"
        );
    }

    #[test]
    fn a_contributor_only_rates_when_enrolled() {
        let enrolled = json!({"data": {"viewer": {"user_results": {"result": {
            "rest_id": "1",
            "birdwatch_profile": {"enrollment_status": "Approved"}
        }}}}});
        assert!(parse::note_contributor(&enrolled).can_rate());
        let stranger = json!({"data": {"viewer": {"user_results": {"result": {
            "rest_id": "1",
            "birdwatch_profile": {"enrollment_status": "None"}
        }}}}});
        assert!(!parse::note_contributor(&stranger).can_rate());
        let absent = json!({"data": {}});
        assert!(!parse::note_contributor(&absent).can_rate());
    }

    #[test]
    fn the_pin_operations_name_the_timeline_and_its_type() {
        assert_eq!(timeline_pin_mutation("7", "List", true).0, "PinTimeline");
        assert_eq!(timeline_pin_mutation("7", "List", false).0, "UnpinTimeline");
        let vars = timeline_pin_mutation("7", "List", true).1;
        assert_eq!(vars["pinnedTimelineItem"]["id"], "7");
        assert_eq!(vars["pinnedTimelineItem"]["pinned_timeline_type"], "List");
        assert_eq!(
            timeline_pin_mutation("9", "Community", true).1["pinnedTimelineItem"]["pinned_timeline_type"],
            "Community"
        );
    }

    #[test]
    fn the_mark_read_request_names_the_timeline_and_the_cursor() {
        let (url, body) = last_seen_request("1795884403172", "All");
        assert_eq!(
            url,
            "https://x.com/i/api/2/notifications/all/last_seen_cursor.json?cursor=1795884403172"
        );
        assert_eq!(
            body,
            json!({}),
            "the cursor is a query parameter, not a body"
        );
        let (url, _) = last_seen_request("42", "Mentions");
        assert!(
            url.ends_with("/notifications/mentions/last_seen_cursor.json?cursor=42"),
            "{url}"
        );
    }

    #[test]
    fn only_the_banner_media_decode_error_counts_as_created() {
        // The live answer: the list exists, but its banner media failed to
        // serialise, so the mutation reports a GraphQL error on that path.
        let live = json!([{
            "code": 214,
            "message": "BadRequest: com.twitter.strato.serialization.DecodeException",
            "name": "BadRequestError",
            "path": ["list", "default_banner_media_results", "result"]
        }]);
        let live_errors = live.as_array().cloned().unwrap_or_default();
        assert!(
            banner_decode_only(&live_errors),
            "the banner-media decode failure means the list was created"
        );
        // The follow answers with the same failure under its own object name.
        let follow = json!([{
            "code": 214,
            "message": "BadRequest: com.twitter.strato.serialization.DecodeException",
            "name": "BadRequestError",
            "path": ["list_subscribe_v3", "default_banner_media_results", "result"]
        }]);
        let follow_errors = follow.as_array().cloned().unwrap_or_default();
        assert!(
            banner_decode_only(&follow_errors),
            "a followed list whose banner failed to decode was still followed"
        );
        // Any other refusal is a real failure and must not be swallowed.
        let refused = json!([{ "message": "BadRequest: The list name is too long" }]);
        let refused_errors = refused.as_array().cloned().unwrap_or_default();
        assert!(!banner_decode_only(&refused_errors));
        let decode_elsewhere = json!([{
            "message": "DecodeException",
            "path": ["list", "foo"]
        }]);
        let elsewhere_errors = decode_elsewhere.as_array().cloned().unwrap_or_default();
        assert!(!banner_decode_only(&elsewhere_errors));
        // One real error beside the banner one still fails the write.
        let mixed = json!([
            { "message": "DecodeException", "path": ["list", "default_banner_media_results"] },
            { "message": "BadRequest: nope" }
        ]);
        let mixed_errors = mixed.as_array().cloned().unwrap_or_default();
        assert!(!banner_decode_only(&mixed_errors));
    }

    #[test]
    fn list_and_community_toggles_pick_their_operation() {
        assert_eq!(list_subscription("1", true).0, "ListSubscribe");
        assert_eq!(list_subscription("1", false).0, "ListUnsubscribe");
        assert_eq!(list_subscription("1", true).1["listId"], "1");
        assert_eq!(community_membership("2", true).0, "JoinCommunity");
        assert_eq!(community_membership("2", false).0, "LeaveCommunity");
        assert_eq!(community_membership("2", true).1["communityId"], "2");
    }

    use super::{
        CREATOR_CONTEXT, CommunityRanking, NewPost, ProfileUpdate, QIDS, UPDATE_PROFILE_URL,
        bookmark_mutation, bundle_scripts, compose::create_tweet_body,
        conversation_control_mutation, delete_mutation, dm_query, error_messages, follow_state,
        friendship_form, friendships_endpoint, home_new_vars, is_invalid_query, like_mutation,
        most_liked_vars, mutation_body, pin_mutation, qid_from_bundle, repost_mutation,
        top_level_keys, user_timeline_vars,
    };
    use crate::data::models::SearchProduct;
    use serde_json::{Value, json};

    #[test]
    fn community_rankings_send_xs_sort_values() {
        // Audited against X's community sort record (Relevance, Recency,
        // Likes) and its qid table's example variables (rankingMode
        // "Relevance"): a wrong value is rejected outright, which is how
        // the Latest tab used to fail.
        assert_eq!(CommunityRanking::Top.ranking_mode(), Some("Relevance"));
        assert_eq!(CommunityRanking::Latest.ranking_mode(), Some("Recency"));
        // The media grid reads its own operation and sends no ranking.
        assert_eq!(CommunityRanking::Media.ranking_mode(), None);
    }

    #[test]
    fn search_products_send_the_web_clients_product_values() {
        // The qid table's SearchTimeline example sends product "Top"; the
        // other four are the web client's tab products, each of which our
        // runs return the matching item shape for (accounts for People,
        // lists for Lists, media for Media).
        assert_eq!(SearchProduct::Top.wire(), "Top");
        assert_eq!(SearchProduct::Latest.wire(), "Latest");
        assert_eq!(SearchProduct::People.wire(), "People");
        assert_eq!(SearchProduct::Media.wire(), "Media");
        assert_eq!(SearchProduct::Lists.wire(), "Lists");
    }

    #[test]
    fn the_creators_context_is_the_served_parameter() {
        // The creators tab's own parameter, sent in the ConnectTabTimeline
        // context string: the list is that read, not a filter of the
        // suggestions.
        assert_eq!(CREATOR_CONTEXT, "{\"is_creator_only\":true}");
    }

    #[test]
    fn top_level_keys_lists_names_without_values() {
        let value = json!({"data":{"secret":"inline"},"errors":[{"message":"boom"}]});
        assert_eq!(top_level_keys(&value), "data, errors");
    }

    #[test]
    fn error_messages_caps_each_message_at_the_diagnostic_limit() {
        let long = "a".repeat(400);
        let value = json!({"errors":[{"message": long},{"message":"second"}]});
        let printed = error_messages(&value);
        assert!(printed.starts_with(&"a".repeat(300)));
        assert!(printed.ends_with(" | second"));
        assert!(!printed.contains(&"a".repeat(301)));
    }

    #[test]
    fn error_messages_reports_none_without_errors() {
        assert_eq!(error_messages(&json!({"data":{}})), "none");
    }

    #[test]
    fn a_like_toggle_favorites_then_unfavorites() {
        let (op, vars) = like_mutation("42", true);
        assert_eq!(op, "FavoriteTweet");
        assert_eq!(vars, json!({"tweet_id":"42"}));

        let (op, vars) = like_mutation("42", false);
        assert_eq!(op, "UnfavoriteTweet");
        assert_eq!(vars, json!({"tweet_id":"42","dark_request":false}));
    }

    #[test]
    fn undoing_a_repost_names_the_source_tweet() {
        let (op, vars) = repost_mutation("7", false);
        assert_eq!(op, "DeleteRetweet");
        assert_eq!(vars["source_tweet_id"], json!("7"));
        assert!(vars.get("tweet_id").is_none());
    }

    #[test]
    fn bookmark_folder_membership_matches_x_webs_put_and_remove_contracts() {
        for (add, op) in [
            (true, "bookmarkTweetToFolder"),
            (false, "RemoveTweetFromBookmarkFolder"),
        ] {
            assert_eq!(
                bookmark_folder_membership("folder-1", "post-1", add),
                (
                    op,
                    json!({"bookmark_collection_id": "folder-1", "tweet_id": "post-1"}),
                )
            );
        }
    }

    #[test]
    fn bookmark_folder_requests_match_the_saved_web_bundle() {
        use crate::service::BookmarkFolderChange;

        for (change, operation, vars) in [
            (
                BookmarkFolderChange::Create("Design".into()),
                "createBookmarkFolder",
                json!({"name": "Design"}),
            ),
            (
                BookmarkFolderChange::Rename {
                    id: "folder-1".into(),
                    name: "Ideas".into(),
                },
                "EditBookmarkFolder",
                json!({"bookmark_collection_id": "folder-1", "name": "Ideas"}),
            ),
            (
                BookmarkFolderChange::Delete("folder-1".into()),
                "DeleteBookmarkFolder",
                json!({"bookmark_collection_id": "folder-1"}),
            ),
        ] {
            assert_eq!(bookmark_folder_request(&change), (operation, vars));
        }
    }

    #[test]
    fn every_bookmark_folder_operation_has_the_bundles_id() {
        // The four pairs the captured bundle carries for these mutations; a
        // rotated id is refetched, but the compiled fallback must be these.
        for (op, id) in [
            ("createBookmarkFolder", "6Xxqpq8TM_CREYiuof_h5w"),
            ("EditBookmarkFolder", "a6kPp1cS1Dgbsjhapz1PNw"),
            ("DeleteBookmarkFolder", "2UTTsO-6zs93XqlEUZPsSg"),
            ("bookmarkTweetToFolder", "4KHZvvNbHNf07bsgnL9gWA"),
            ("RemoveTweetFromBookmarkFolder", "2Qbj9XZvtUvyJB4gFwWfaA"),
        ] {
            assert_eq!(
                QIDS.iter().find(|(name, _)| *name == op).map(|(_, id)| *id),
                Some(id),
                "{op} must carry the bundle's id"
            );
        }
    }

    #[test]
    fn a_bookmark_toggle_creates_then_deletes() {
        assert_eq!(bookmark_mutation("9", true).0, "CreateBookmark");
        assert_eq!(bookmark_mutation("9", false).0, "DeleteBookmark");
        assert_eq!(bookmark_mutation("9", true).1, json!({"tweet_id":"9"}));
    }

    #[test]
    fn every_captured_bundle_agrees_on_the_unpin_id() {
        // Offline search of captured x-web bundles and their caches:
        // one unique queryId sits beside operationName:"UnpinTweet", and it is
        // the compiled fallback. No live call is made here.
        let ids: Vec<&str> = QIDS
            .iter()
            .filter(|(op, _)| *op == "UnpinTweet")
            .map(|(_, id)| *id)
            .collect();
        assert_eq!(ids, ["BhKei844ypCyLYCg0nwigw"]);
    }

    #[test]
    fn the_home_poll_marks_seen_posts_and_forces_the_new_ones() {
        let vars = home_new_vars(&["1".to_owned(), "2".to_owned()]);
        assert_eq!(vars["seenTweetIds"], json!(["1", "2"]));
        assert_eq!(vars["forcePost"], json!(true));
        assert!(vars.get("cursor").is_some(), "the poll starts at the top");
        let empty = home_new_vars(&[]);
        assert!(empty.get("seenTweetIds").is_none());
        assert!(empty.get("forcePost").is_none());
    }

    #[test]
    fn the_bundle_reader_finds_an_operation_and_its_scripts() {
        let chunk = r#"e.exports={queryId:"VIHsNu89pK-kW35JpHq7Xw",operationName:"PinTweet"},x={queryId:"BhKei844ypCyLYCg0nwigw",operationName:"UnpinTweet"}"#;
        assert_eq!(
            qid_from_bundle(chunk, "UnpinTweet").as_deref(),
            Some("BhKei844ypCyLYCg0nwigw")
        );
        assert_eq!(
            qid_from_bundle(chunk, "PinTweet").as_deref(),
            Some("VIHsNu89pK-kW35JpHq7Xw")
        );
        assert_eq!(qid_from_bundle(chunk, "Missing"), None);
        let html = r#"<script src="https://abs.twimg.com/responsive-web/client-web/main.abc.js"></script><script src="/responsive-web/client-web/vendor.js"></script><script src="https://abs.twimg.com/responsive-web/client-web/other.js"></script>"#;
        assert_eq!(
            bundle_scripts(html),
            vec![
                "https://abs.twimg.com/responsive-web/client-web/main.abc.js",
                "https://abs.twimg.com/responsive-web/client-web/other.js",
            ]
        );
    }

    #[test]
    fn deleting_and_pinning_use_x_webs_mutations() {
        let (op, vars) = delete_mutation("42");
        assert_eq!(op, "DeleteTweet");
        assert_eq!(vars, json!({"tweet_id":"42","dark_request":false}));
        let (op, vars) = pin_mutation("42", true);
        assert_eq!(op, "PinTweet");
        assert_eq!(vars, json!({"tweet_id":"42"}));
        let (op, vars) = pin_mutation("42", false);
        assert_eq!(op, "UnpinTweet");
        assert_eq!(vars, json!({"tweet_id":"42"}));
        // The offline bundle fallback for the 404ing legacy id.
        let (op, vars) = unpin_relay_mutation("42");
        assert_eq!(op, "unpinTweetMutation");
        assert_eq!(vars, json!({"tweetId":"42"}));
        assert!(
            QIDS.iter()
                .any(|(name, id)| *name == "unpinTweetMutation" && *id == "L5kEIFZ9TlPrs0S17s5vXA")
        );
    }

    #[test]
    fn the_reply_audience_mutation_uses_x_webs_modes() {
        use crate::data::ReplyAudience;
        let (op, vars) = conversation_control_mutation("42", ReplyAudience::AccountsYouFollow);
        assert_eq!(op, "ConversationControlChange");
        assert_eq!(vars, json!({"tweet_id":"42","mode":"MyNetwork"}));
        assert_eq!(
            conversation_control_mutation("42", ReplyAudience::Verified).1,
            json!({"tweet_id":"42","mode":"Verified"})
        );
        assert_eq!(
            conversation_control_mutation("42", ReplyAudience::Mentioned).1,
            json!({"tweet_id":"42","mode":"ByInvitation"})
        );
        let (op, vars) = conversation_control_mutation("42", ReplyAudience::Everyone);
        assert_eq!(op, "ConversationControlDelete");
        assert_eq!(vars, json!({"tweet_id":"42"}));
    }

    #[test]
    fn mutations_carry_their_query_id_with_the_variables() {
        let body = mutation_body("abc", json!({"tweet_id":"1"}));
        assert_eq!(body, json!({"variables":{"tweet_id":"1"},"queryId":"abc"}));
    }

    #[test]
    fn a_create_tweet_needs_the_whole_composer_feature_set() {
        // X rejects CreateTweet with the reduced read set, so the compiled
        // fallback for it is the web client's own 37-switch composer set.
        let features = snapshot_features("CreateTweet");
        let body = create_tweet_body(
            &features,
            "qid",
            &NewPost {
                text: "hello world",
                ..NewPost::default()
            },
        );
        assert_eq!(body["queryId"], json!("qid"));
        assert_eq!(body["variables"]["tweet_text"], json!("hello world"));
        assert_eq!(body["variables"]["dark_request"], json!(false));
        assert_eq!(body["variables"]["disallowed_reply_options"], json!(null));
        assert_eq!(body["features"], features);
        let switches = features.as_object().map_or(0, serde_json::Map::len);
        assert_eq!(switches, 37, "the web client's whole feature set");
        assert_eq!(
            features["responsive_web_edit_tweet_api_enabled"],
            json!(true)
        );
        assert_eq!(
            features["longform_notetweets_inline_media_enabled"],
            json!(false)
        );
        assert_eq!(
            features["graphql_is_translatable_rweb_tweet_is_translatable_enabled"],
            json!(true)
        );
    }

    #[test]
    fn an_invalid_query_error_names_the_stale_id() {
        assert!(is_invalid_query(
            r#"[{"message":"Query not found","code":404}]"#
        ));
        assert!(is_invalid_query(r#"[{"message":"Invalid query id"}]"#));
        assert!(is_invalid_query(r#"[{"message":"Unknown query"}]"#));
        assert!(!is_invalid_query(r#"[{"message":"Rate limit exceeded"}]"#));
        assert!(
            !is_invalid_query(r#"[{"message":"not found"}]"#),
            "not a query"
        );
    }

    #[test]
    fn create_tweet_sends_supplied_features_and_ordered_media() {
        let features = json!({"rweb_cashtags_enabled": true});
        let ids = [String::from("111"), String::from("222")];
        let body = create_tweet_body(
            &features,
            "qid",
            &NewPost {
                text: "photos",
                media_ids: &ids,
                ..NewPost::default()
            },
        );
        assert_eq!(body["features"], features);
        assert_eq!(
            body["variables"]["media"],
            json!({"media_entities": [
                {"media_id": "111", "tagged_users": []},
                {"media_id": "222", "tagged_users": []}
            ], "possibly_sensitive": false})
        );
    }

    #[test]
    fn dm_query_carries_the_web_clients_switches() {
        let query = dm_query();
        let get = |name: &str| {
            query
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(get("nsfw_filtering_enabled"), Some("false"));
        assert_eq!(get("include_conversation_info"), Some("true"));
        assert_eq!(get("supports_reactions"), Some("true"));
        assert_eq!(get("dm_users"), Some("true"));
        assert!(get("ext").is_some_and(|ext| ext.contains("altText")));
        assert_eq!(query.len(), 20);
    }

    #[test]
    fn a_follow_toggle_uses_the_legacy_friends_endpoints() {
        assert_eq!(
            friendships_endpoint(true),
            (
                "FriendshipsCreate",
                "https://x.com/i/api/1.1/friendships/create.json"
            )
        );
        let (op, url) = friendships_endpoint(false);
        assert_eq!(op, "FriendshipsDestroy");
        assert!(url.ends_with("/friendships/destroy.json"));
    }

    #[test]
    fn the_friendship_form_names_the_account_and_the_card_switches() {
        let form = friendship_form("42");
        let value = |name: &str| {
            form.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(value("user_id"), Some("42"));
        assert_eq!(value("include_profile_interstitial_type"), Some("1"));
        assert_eq!(value("include_can_dm"), Some("1"));
        assert_eq!(value("include_ext_profile_image_shape"), Some("1"));
        assert_eq!(form.len(), 12, "eleven switches and the account");
        assert!(
            form.iter()
                .all(|(key, value)| !key.is_empty() && !value.is_empty()),
            "no empty pair reaches the body"
        );
    }

    #[test]
    fn an_update_profile_form_carries_the_four_fields_and_the_card_switches() {
        let update = ProfileUpdate {
            name: String::from("Ada"),
            description: String::from("Builder."),
            location: String::from("London"),
            url: String::from("https://example.com"),
            ..ProfileUpdate::default()
        };
        let form = update.form();
        let value = |name: &str| {
            form.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(value("name"), Some("Ada"));
        assert_eq!(value("description"), Some("Builder."));
        assert_eq!(value("location"), Some("London"));
        assert_eq!(value("url"), Some("https://example.com"));
        assert_eq!(value("include_profile_interstitial_type"), Some("1"));
        assert_eq!(value("include_ext_profile_image_shape"), Some("1"));
        assert_eq!(value("skip_status"), Some("1"));
        assert_eq!(form.len(), 16, "twelve switches and the four fields");
    }

    #[test]
    fn an_update_profile_form_sends_empty_fields_so_x_clears_them() {
        let form = ProfileUpdate::default().form();
        for field in ["name", "description", "location", "url"] {
            assert!(
                form.iter()
                    .any(|(key, value)| *key == field && value.is_empty()),
                "{field} must reach X even when empty"
            );
        }
    }

    #[test]
    fn a_complete_birthdate_rides_the_update_profile_form() {
        // x-web's settings page sends the five birthdate fields on the same
        // update_profile call when day, month and year are all set.
        let update = ProfileUpdate {
            birthdate: Some(BirthdateUpdate::Set {
                day: 2,
                month: 4,
                year: 1990,
                visibility: BirthdayVisibility::OnlyYou,
                year_visibility: BirthdayVisibility::OnlyYou,
            }),
            ..ProfileUpdate::default()
        };
        let form = update.form();
        let value = |name: &str| {
            form.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(value("birthdate_day"), Some("2"));
        assert_eq!(value("birthdate_month"), Some("4"));
        assert_eq!(value("birthdate_year"), Some("1990"));
        assert_eq!(value("birthdate_visibility"), Some("self"));
        assert_eq!(value("birthdate_year_visibility"), Some("self"));
        // The public option is the payload's own lower-case name.
        let public = BirthdateUpdate::Set {
            day: 1,
            month: 2,
            year: 2000,
            visibility: BirthdayVisibility::Public,
            year_visibility: BirthdayVisibility::Followers,
        };
        let form = ProfileUpdate {
            birthdate: Some(public),
            ..ProfileUpdate::default()
        }
        .form();
        let value = |name: &str| {
            form.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(value("birthdate_visibility"), Some("public"));
        assert_eq!(value("birthdate_year_visibility"), Some("followers"));
    }

    #[test]
    fn the_birthdate_audiences_round_trip_x_webs_names() {
        for option in BirthdayVisibility::ALL {
            assert_eq!(BirthdayVisibility::from_wire(option.as_wire()), option);
        }
        assert_eq!(
            BirthdayVisibility::ALL.map(BirthdayVisibility::label),
            [
                "Public",
                "Your followers",
                "People you follow",
                "You follow each other",
                "Only you"
            ]
        );
        // An unknown payload value reads as Public, the payload's own default.
        assert_eq!(
            BirthdayVisibility::from_wire("friends"),
            BirthdayVisibility::Public
        );
    }

    #[test]
    fn removing_the_birthdate_sends_three_zeros_and_no_audience() {
        // x-web's remove is updateProfile({birthdate_day: 0, …}); no audience
        // fields ride it.
        let form = ProfileUpdate {
            birthdate: Some(BirthdateUpdate::Remove),
            ..ProfileUpdate::default()
        }
        .form();
        let value = |name: &str| {
            form.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(value("birthdate_day"), Some("0"));
        assert_eq!(value("birthdate_month"), Some("0"));
        assert_eq!(value("birthdate_year"), Some("0"));
        assert_eq!(value("birthdate_visibility"), None);
        assert_eq!(value("birthdate_year_visibility"), None);
    }

    #[test]
    fn an_untouched_birthdate_sends_no_fields() {
        let form = ProfileUpdate::default().form();
        assert!(!form.iter().any(|(key, _)| key.starts_with("birthdate_")));
    }

    #[test]
    fn a_profile_translation_is_read_from_x_coms_nested_answer() {
        use serde_json::json;
        // Read live on 1 Dec 2026: the translation sits under
        // profileTranslation, with the languages beside it.
        let nested = json!({
            "profileUserId": "42",
            "profileTranslation": {
                "translation": "Game Designer: 70% of my body is made up of movies.",
                "language": "en",
                "sourceLanguage": "ja",
                "translationSource": "Google"
            }
        });
        use super::profile_translation;
        assert_eq!(
            profile_translation(&nested).as_deref(),
            Some("Game Designer: 70% of my body is made up of movies.")
        );
        // An empty translation is no answer at all.
        let empty = json!({"profileTranslation": {"translation": ""}});
        assert_eq!(profile_translation(&empty), None);
        // A flat answer still reads, for the older shape.
        let flat = json!({"translation": "Hallo"});
        assert_eq!(profile_translation(&flat).as_deref(), Some("Hallo"));
    }

    #[test]
    fn the_bio_translation_read_names_the_account_and_google() {
        let url = translate_profile_url("42");
        assert!(url.starts_with("https://x.com/i/api/1.1/strato/column/None/"));
        assert!(url.contains("profileUserId=42"));
        assert!(url.contains("translationSource=Some(Google)"));
        assert!(url.ends_with("/translation/service/translateProfile"));
        assert!(!url.contains("tweetId"));
    }

    #[test]
    fn an_update_profile_targets_the_legacy_endpoint() {
        assert!(UPDATE_PROFILE_URL.ends_with("/i/api/1.1/account/update_profile.json"));
        assert!(UPDATE_PROFILE_URL.starts_with("https://x.com/"));
    }

    #[test]
    fn every_account_timeline_has_a_fallback_query_id() {
        for op in [
            "UserTweets",
            "UserTweetsAndReplies",
            "UserRepostsTimeline",
            "UserMedia",
            "Likes",
        ] {
            assert!(
                QIDS.iter().any(|(name, _)| *name == op),
                "{op} needs a fallback query id"
            );
        }
    }

    #[test]
    fn account_timeline_variables_name_the_account_and_page_size() {
        let vars = user_timeline_vars("42", None, false);
        assert_eq!(vars["userId"], json!("42"));
        assert_eq!(vars["count"], json!(20));
        assert_eq!(vars["cursor"], json!(null));
        assert_eq!(vars["includePromotedContent"], json!(false));
        assert!(vars.get("withCommunity").is_none());
        assert_eq!(
            user_timeline_vars("42", Some("c1"), true)["cursor"],
            json!("c1")
        );
        assert_eq!(
            user_timeline_vars("42", None, true)["withCommunity"],
            json!(true)
        );
    }

    #[test]
    fn the_most_liked_filter_asks_user_tweets_for_likes_first() {
        // x-web's "Most liked" is the same UserTweets read with
        // sortByMostLiked set; everything else stays the account timeline's.
        let vars = most_liked_vars("42", Some("c2"));
        assert_eq!(vars["userId"], json!("42"));
        assert_eq!(vars["count"], json!(20));
        assert_eq!(vars["cursor"], json!("c2"));
        assert_eq!(vars["sortByMostLiked"], json!(true));
        assert!(
            user_timeline_vars("42", None, false)
                .get("sortByMostLiked")
                .is_none()
        );
    }

    #[test]
    fn a_friends_answer_reports_the_follow_state_it_carries() {
        let body = fs::read_to_string("tests/fixtures/friendships_create.json")
            .expect("the fixture exists");
        let answer: Value = serde_json::from_str(&body).expect("valid fixture");
        assert_eq!(follow_state(&answer), Some(true));
        assert_eq!(
            follow_state(&json!({"legacy":{"following":false}})),
            Some(false)
        );
        assert_eq!(follow_state(&json!({"id_str":"42"})), None);
    }

    #[test]
    fn every_mutation_has_a_fallback_query_id() {
        for (op, _) in [
            like_mutation("1", true),
            like_mutation("1", false),
            repost_mutation("1", true),
            repost_mutation("1", false),
            bookmark_mutation("1", true),
            bookmark_mutation("1", false),
        ] {
            assert!(
                QIDS.iter().any(|(name, _)| *name == op),
                "{op} needs a fallback query id"
            );
        }
        assert!(QIDS.iter().any(|(name, _)| *name == "CreateTweet"));
    }

    /// A read-only probe that prints the communities the explore timeline
    /// serves, with their join policy, so a live membership test can pick an
    /// open one (a restricted community would leave a pending request behind):
    ///
    /// `cargo test --bin xrs live_community_join_policies -- --ignored --nocapture`
    #[test]
    #[ignore = "live network read; run explicitly"]
    fn live_community_join_policies() {
        let Some(session) = crate::auth::load_session().expect("load the stored session") else {
            eprintln!("no stored session; nothing to test");
            return;
        };
        let api = XClient::new(session).expect("build the client");
        let page = match api.communities_explore(None) {
            Ok(page) => page,
            Err(err) => {
                eprintln!("explore timeline failed: {err:#}");
                return;
            }
        };
        eprintln!("posts: {}", page.posts.len());
        let mut seen = std::collections::BTreeSet::new();
        for post in page.posts.iter().take(40) {
            let Some(id) = post.community_id.as_deref() else {
                continue;
            };
            if !seen.insert(id.to_owned()) {
                continue;
            }
            match api.community_by_id(id) {
                Ok(community) => eprintln!(
                    "{:<26} id={:<22} policy={:?} member={}",
                    community.name, community.id, community.join_policy, community.is_member
                ),
                Err(err) => eprintln!("{id}: {err:#}"),
            }
        }
    }

    /// Pins and unpins a fresh private List, then deletes it:
    ///
    /// `cargo test --bin xrs live_list_pin_roundtrip -- --ignored --nocapture`
    #[test]
    #[ignore = "live network writes; run explicitly after the maintainer authorises them"]
    fn live_list_pin_roundtrip() {
        let Some(session) = crate::auth::load_session().expect("load the stored session") else {
            eprintln!("no stored session; nothing to test");
            return;
        };
        let api = XClient::new(session).expect("build the client");
        macro_rules! step {
            ($name:expr, $call:expr) => {
                match $call {
                    Ok(value) => {
                        eprintln!("{:<24} ok", $name);
                        value
                    }
                    Err(err) => {
                        eprintln!("{:<24} failed: {err:#}", $name);
                        return;
                    }
                }
            };
        }
        let created = step!("create private test3", api.create_list("test3", "", true));
        eprintln!("create answered id={created:?}");
        let overview = step!("read your lists", api.lists_overview());
        let Some(list) = overview.yours.into_iter().find(|list| list.name == "test3") else {
            eprintln!("test3 is not in Your Lists; nothing to pin");
            return;
        };
        let id = list.id.clone();
        eprintln!("test3 id={id} pinned={}", list.pinned);
        step!("pin", api.set_timeline_pinned(&id, "List", true));
        let after = step!("read pin state", api.list_by_id(&id));
        eprintln!("after pin: pinned={}", after.pinned);
        assert!(after.pinned, "the pin must show on the list");
        step!("unpin", api.set_timeline_pinned(&id, "List", false));
        let after = step!("read pin state again", api.list_by_id(&id));
        eprintln!("after unpin: pinned={}", after.pinned);
        assert!(!after.pinned, "the unpin must clear it");
        step!("delete list", api.delete_list(&id));
        for attempt in 1..=5 {
            pause_between_list_reads();
            let overview = step!("read your lists again", api.lists_overview());
            let left = overview.yours.iter().any(|list| list.id == id);
            eprintln!("after delete ({attempt}): present={left}");
            if !left {
                return;
            }
        }
        panic!("test3 is still in Your Lists");
    }

    /// Marks the notification timeline read once, the way the inbox does when
    /// it opens, and prints the badge counts before and after:
    ///
    /// `cargo test --bin xrs live_mark_notifications_read -- --ignored --nocapture`
    #[test]
    #[ignore = "live network write; run explicitly after the maintainer authorises it"]
    fn live_mark_notifications_read() {
        let Some(session) = crate::auth::load_session().expect("load the stored session") else {
            eprintln!("no stored session; nothing to test");
            return;
        };
        let api = XClient::new(session).expect("build the client");
        let before = api.badge_counts().unwrap_or_default();
        eprintln!("badge before: {before:?}");
        let (items, _) = match api.notifications(None) {
            Ok(page) => page,
            Err(err) => {
                eprintln!("notifications failed: {err:#}");
                return;
            }
        };
        let (top, bottom) = match api.notification_cursors() {
            Ok(cursors) => cursors,
            Err(err) => {
                eprintln!("cursor read failed: {err:#}");
                return;
            }
        };
        eprintln!(
            "entries={} top={:?} bottom={:?}",
            items.len(),
            top.as_deref().map(|value| &value[..value.len().min(24)]),
            bottom.as_deref().map(|value| &value[..value.len().min(12)])
        );
        let Some(cursor) = top else {
            eprintln!("no top cursor; nothing to mark");
            return;
        };
        match api.mark_notifications_seen(&cursor, "all") {
            Ok(()) => eprintln!("last_seen_cursor accepted the cursor"),
            Err(err) => {
                eprintln!("last_seen_cursor failed: {err:#}");
                return;
            }
        }
        match api.badge_counts() {
            Ok(after) => eprintln!("badge after: {after:?}"),
            Err(err) => eprintln!("badge read failed: {err:#}"),
        }
    }

    /// Removes every List this round's live runs created ("test", "test2"),
    /// clearing a member first when one is still in the list:
    ///
    /// `cargo test --bin xrs live_lists_cleanup -- --ignored --nocapture`
    #[test]
    #[ignore = "live network writes; run explicitly after the maintainer authorises them"]
    fn live_lists_cleanup() {
        let Some(session) = crate::auth::load_session().expect("load the stored session") else {
            eprintln!("no stored session; nothing to test");
            return;
        };
        let api = XClient::new(session).expect("build the client");
        let overview = match api.lists_overview() {
            Ok(overview) => overview,
            Err(err) => {
                eprintln!("read your lists failed: {err:#}");
                return;
            }
        };
        eprintln!("your lists: {}", overview.yours.len());
        for list in &overview.yours {
            eprintln!(
                "  {:<24} id={} private={}",
                list.name, list.id, list.is_private
            );
        }
        let user = match api.user_by_screen_name("XDevelopers") {
            Ok(user) => user,
            Err(err) => {
                eprintln!("could not resolve XDevelopers: {err:#}");
                return;
            }
        };
        // "Your Lists" also lists the ones the account follows, so only the
        // viewer's own lists are cleaned.
        let viewer = api.viewer().map(|viewer| viewer.id).unwrap_or_default();
        for list in overview
            .yours
            .iter()
            .filter(|list| matches!(list.name.as_str(), "test" | "test2" | "test3"))
            .filter(|list| {
                api.list_by_id(&list.id)
                    .is_ok_and(|detail| detail.owner.id == viewer)
            })
        {
            eprintln!("cleaning {:<8} id={}", list.name, list.id);
            if let Ok(members) = api.list_members(&list.id, None)
                && members.users.iter().any(|member| member.id == user.id)
            {
                eprintln!("  removing XDevelopers first");
                if let Err(err) = api.remove_list_member(&list.id, &user.id) {
                    eprintln!("  remove failed: {err:#}");
                }
            }
            match api.delete_list(&list.id) {
                Ok(()) => eprintln!("  deleted"),
                Err(err) => eprintln!("  delete failed: {err:#}"),
            }
        }
        // X's reads can trail the write; give them a moment and re-read.
        for attempt in 1..=5 {
            pause_between_list_reads();
            match api.lists_overview() {
                Ok(overview) => {
                    let left: Vec<&str> = overview
                        .yours
                        .iter()
                        .map(|list| list.name.as_str())
                        .collect();
                    eprintln!("attempt {attempt}: your lists = {left:?}");
                    if !left.iter().any(|name| *name == "test" || *name == "test2") {
                        eprintln!("clean: no test lists left");
                        return;
                    }
                }
                Err(err) => eprintln!("attempt {attempt}: read failed: {err:#}"),
            }
        }
        eprintln!("test lists still present after five attempts");
    }

    /// The scripted List round trip the maintainer runs by hand:
    ///
    /// `cargo test --bin xrs live_list_member_roundtrip -- --ignored --nocapture`
    ///
    /// It creates one private List named "test2", adds `@XDevelopers` through
    /// `ListAddMember`, checks the member list, removes them again, deletes the
    /// List and checks that it is gone. Every id is printed; a rate limit or a
    /// refusal stops the run at once, and the List is deleted whenever the run
    /// gets as far as creating it.
    #[test]
    #[ignore = "live network writes; run explicitly after the maintainer authorises them"]
    fn live_list_member_roundtrip() {
        let Some(session) = crate::auth::load_session().expect("load the stored session") else {
            eprintln!("no stored session; nothing to test");
            return;
        };
        let api = XClient::new(session).expect("build the client");

        macro_rules! step {
            ($name:expr, $call:expr) => {
                match $call {
                    Ok(value) => {
                        eprintln!("{:<26} ok", $name);
                        value
                    }
                    Err(err) => {
                        eprintln!("{:<26} failed: {err:#}", $name);
                        if format!("{err:#}").contains("rate limit exceeded") {
                            eprintln!("rate limited; stopping without a retry");
                        }
                        return;
                    }
                }
            };
        }

        let created = step!(("create private test2"), api.create_list("test2", "", true));
        eprintln!("create answered id={created:?}");
        // The list exists even when X's own answer failed to decode, so the id
        // comes from the viewer's Lists when the mutation did not name it.
        let overview = step!("read your lists", api.lists_overview());
        let Some(list) = overview.yours.into_iter().find(|list| list.name == "test2") else {
            eprintln!("test2 is not in Your Lists; nothing to clean up");
            return;
        };
        let list_id = list.id.clone();
        eprintln!("test2 id={list_id} private={}", list.is_private);

        let user = step!(
            "resolve XDevelopers",
            api.user_by_screen_name("XDevelopers")
        );
        eprintln!("XDevelopers id={}", user.id);

        step!("add member", api.add_list_member(&list_id, &user.id));
        let members = step!("read members", api.list_members(&list_id, None));
        let present = members.users.iter().any(|member| member.id == user.id);
        eprintln!("after add: member={present}");
        assert!(present, "the added account must be in the member list");

        step!("remove member", api.remove_list_member(&list_id, &user.id));
        let members = step!("read members again", api.list_members(&list_id, None));
        let present = members.users.iter().any(|member| member.id == user.id);
        eprintln!("after remove: member={present}");
        assert!(!present, "the removed account must be gone");

        step!("delete list", api.delete_list(&list_id));
        // X's list reads can trail the delete by a moment; wait it out.
        for attempt in 1..=5 {
            pause_between_list_reads();
            let overview = step!("read your lists again", api.lists_overview());
            let still_there = overview.yours.iter().any(|list| list.id == list_id);
            eprintln!("after delete ({attempt}): list present={still_there}");
            if !still_there {
                return;
            }
        }
        panic!("the deleted list is still in Your Lists");
    }

    /// A live round trip over the profile moderation writes, run only on    /// request:
    ///
    /// `cargo test --bin xrs live_profile_moderation_roundtrip -- --ignored --nocapture`
    ///
    /// It mutes/unmutes and blocks/unblocks `@XDevelopers` and adds/removes the
    /// account from one of the viewer's own Lists, restoring every edge, and
    /// stops at the first rate-limit answer instead of retrying.
    #[test]
    #[ignore = "live network writes; run explicitly after the maintainer authorises them"]
    #[expect(
        clippy::too_many_lines,
        reason = "one scripted live round trip with its assertions"
    )]
    fn live_profile_moderation_roundtrip() {
        let Some(session) = crate::auth::load_session().expect("load the stored session") else {
            eprintln!("no stored session; nothing to test");
            return;
        };
        let api = XClient::new(session).expect("build the client");

        macro_rules! live {
            ($name:expr, $call:expr) => {
                match $call {
                    Ok(()) => eprintln!("{:<28} ok", $name),
                    Err(err) => {
                        eprintln!("{:<28} failed: {err:#}", $name);
                        if err.to_string().contains("rate limit exceeded") {
                            eprintln!("rate limited; stopping without a retry");
                        }
                        return;
                    }
                }
            };
        }

        let user = match api.user_by_screen_name("XDevelopers") {
            Ok(user) => user,
            Err(err) => {
                eprintln!("could not resolve @XDevelopers: {err:#}");
                return;
            }
        };
        eprintln!(
            "XDevelopers id={} muting={} blocking={}",
            user.id, user.muting, user.blocking
        );
        assert!(!user.id.is_empty(), "the profile must carry its numeric id");

        live!("mute", api.set_mute(&user.id, true));
        let after = api
            .user_by_screen_name("XDevelopers")
            .expect("refetch after mute");
        eprintln!("after mute: muting={}", after.muting);
        assert!(after.muting, "the mute must show on the payload");

        live!("unmute", api.set_mute(&user.id, false));
        let after = api
            .user_by_screen_name("XDevelopers")
            .expect("refetch after unmute");
        eprintln!("after unmute: muting={}", after.muting);
        assert!(!after.muting, "the mute must be gone");

        live!("block", api.set_block(&user.id, true));
        let after = api
            .user_by_screen_name("XDevelopers")
            .expect("refetch after block");
        eprintln!("after block: blocking={}", after.blocking);
        assert!(after.blocking, "the block must show on the payload");

        live!("unblock", api.set_block(&user.id, false));
        let after = api
            .user_by_screen_name("XDevelopers")
            .expect("refetch after unblock");
        eprintln!("after unblock: blocking={}", after.blocking);
        assert!(!after.blocking, "the block must be gone");

        let choices = match api.list_choices(&user.id) {
            Ok(choices) => choices,
            Err(err) => {
                eprintln!("list choices failed: {err:#}");
                return;
            }
        };
        let Some(choice) = choices.first() else {
            eprintln!("the viewer owns no Lists; the List round trip was skipped");
            return;
        };
        let list_id = choice.list.id.clone();
        let was_member = choice.is_member;
        eprintln!(
            "list {:<24} id={} member={was_member}",
            choice.list.name, list_id
        );
        if list_id.is_empty() {
            eprintln!("the List has no id; skipped");
            return;
        }

        // Restore the original membership either way: a member is removed and
        // added back, a non-member is added and removed.
        let (first, second) = if was_member {
            (false, true)
        } else {
            (true, false)
        };
        live!(
            if first { "list add" } else { "list remove" },
            if first {
                api.list_add_member(&list_id, &user.id)
            } else {
                api.list_remove_member(&list_id, &user.id)
            }
        );
        let states = api
            .list_choices(&user.id)
            .expect("refetch after the List write");
        let now = states
            .iter()
            .find(|choice| choice.list.id == list_id)
            .is_some_and(|choice| choice.is_member);
        eprintln!(
            "after {}: member={now}",
            if first { "add" } else { "remove" }
        );
        assert_eq!(now, first, "the List write must show in the picker");

        live!(
            if second { "list add" } else { "list remove" },
            if second {
                api.list_add_member(&list_id, &user.id)
            } else {
                api.list_remove_member(&list_id, &user.id)
            }
        );
        let states = api
            .list_choices(&user.id)
            .expect("refetch after the restore");
        let restored = states
            .iter()
            .find(|choice| choice.list.id == list_id)
            .is_some_and(|choice| choice.is_member);
        eprintln!("after restore: member={restored} (was {was_member})");
        assert_eq!(restored, was_member, "the List membership must be restored");
    }

    use crate::data::models::Poll;

    // ------------------------------------------------------------------
    // One-shot live scripts for the writes the maintainer authorised on 1 Dec
    // 2026. Each is its own #[ignore] test, so every
    // request fires only when its test is run by hand, and each stops at the
    // first refusal instead of retrying. The printed report carries
    // statuses, rate-limit windows and public handles only - never the
    // viewer's own ids, post text or payloads.
    // ------------------------------------------------------------------

    /// Where the pre-run state is kept, outside the source tree.
    const LIVE_BACKUP_DIR: &str = "target/live-backup";
    /// The bio phrase the live test replaces.
    const BIO_OLD_PHRASE: &str = "Example phrase; ";
    /// Its replacement; this edit stays.
    const BIO_NEW_PHRASE: &str = "Example phrase (edited); ";
    /// The original bio's copy, written before the edit.
    const BIO_BACKUP_FILE: &str = "target/live-backup/bio-before.txt";

    #[test]
    fn a_rate_limited_answer_is_the_typed_error() {
        let client = XClient::new(Session::default()).expect("offline client");
        let raw = http::Response::builder()
            .status(429)
            .header("x-rate-limit-reset", "1800000000")
            .body(Vec::new())
            .expect("raw answer");
        let response = reqwest::blocking::Response::from(raw);
        let error = client
            .read_response_with(
                "CardVote",
                "/v2/capi/passthrough/1",
                response,
                GraphqlErrors::Fatal,
            )
            .expect_err("a 429 answer must fail the vote");
        assert!(
            format!("{error:#}").contains("rate limit exceeded"),
            "the error must name the refusal: {error:#}"
        );
    }

    /// The live scripts' client, or None with a printed reason.
    fn live_client() -> Option<XClient> {
        let Some(session) = crate::auth::load_session().expect("load the stored session") else {
            eprintln!("no stored session; nothing to test");
            return None;
        };
        match XClient::new(session) {
            Ok(api) => Some(api),
            Err(error) => {
                eprintln!("could not build the client: {error:#}");
                None
            }
        }
    }

    /// Prints the last response's status and its rate-limit window: the
    /// evidence the live report keeps (statuses and windows only).
    fn report_window(api: &XClient, label: &str) {
        let last = api.last_response();
        eprintln!(
            "{label}: http={} remaining={} limit={} reset={}",
            last.status,
            last.remaining.as_deref().unwrap_or("-"),
            last.limit.as_deref().unwrap_or("-"),
            last.reset.as_deref().unwrap_or("-"),
        );
    }

    /// Waits the given seconds with a busy wait: the app's sleep is
    /// disallowed, and a one-shot script means to block its thread.
    fn wait_secs(secs: u64) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(secs.clamp(1, 5));
        while std::time::Instant::now() < deadline {
            std::hint::spin_loop();
        }
    }

    /// Reads the viewer's state the 1 Dec writes depend on (read-only):
    /// `cargo test --bin xrs live_write_scout -- --ignored --nocapture`
    #[test]
    #[ignore = "live network read; run explicitly"]
    fn live_write_scout() {
        let Some(api) = live_client() else { return };
        let viewer = match api.viewer() {
            Ok(viewer) => viewer,
            Err(error) => {
                eprintln!("viewer read failed: {error:#}");
                return;
            }
        };
        let bio = viewer.bio.as_deref().unwrap_or_default();
        eprintln!(
            "viewer: bio chars={} old-phrase={} new-phrase={}",
            bio.chars().count(),
            bio.contains(BIO_OLD_PHRASE),
            bio.contains(BIO_NEW_PHRASE),
        );
        eprintln!(
            "viewer: avatar-400={} pinned={}",
            viewer.avatar_url.contains("_400x400"),
            viewer.pinned_tweet_id.is_some(),
        );
        let live_target = match api.user_by_screen_name("XDevelopers") {
            Ok(user) => user,
            Err(error) => {
                eprintln!("live_target resolve failed: {error:#}");
                return;
            }
        };
        eprintln!("live_target: following={}", live_target.following);
        match api.lists_overview() {
            Ok(overview) => eprintln!(
                "lists: yours={} test-named={}",
                overview.yours.len(),
                overview.yours.iter().any(|list| list.name == "test"),
            ),
            Err(error) => eprintln!("lists read failed: {error:#}"),
        }
        report_window(&api, "scout window");
    }

    /// Reads what the search/community feedback checks depend on, without
    /// writing anything: one home page (posts that carry "Not interested" and
    /// whether the action offers Undo), one Top search page (whether X serves
    /// the relevance prompt), the viewer's Community Notes enrollment and the
    /// communities the explore page lists with their join policy.
    ///
    /// `cargo test --bin xrs live_feedback_scout -- --ignored --nocapture`
    #[test]
    #[ignore = "live network read; run explicitly"]
    fn live_feedback_scout() {
        let Some(api) = live_client() else { return };
        match api.home_timeline(false, None) {
            Ok(page) => {
                let with_action = page
                    .posts
                    .iter()
                    .filter(|post| post.feedback.is_some())
                    .count();
                eprintln!(
                    "home: {} posts, {with_action} with feedback",
                    page.posts.len()
                );
                for post in page
                    .posts
                    .iter()
                    .filter(|post| post.feedback.is_some())
                    .take(2)
                {
                    let Some(action) = post.feedback.as_ref() else {
                        continue;
                    };
                    eprintln!(
                        "  home post {}: type={} undo={} prompt={:?}",
                        post.id, action.feedback_type, action.has_undo_action, action.prompt
                    );
                }
            }
            Err(error) => eprintln!("home failed: {error:#}"),
        }
        match api.search("rust", SearchProduct::Top, None) {
            Ok(page) => match page.relevance.as_ref() {
                Some(prompt) => eprintln!(
                    "search: question after {} posts: {:?} no={:?} yes={:?}",
                    page.relevance_after, prompt.title, prompt.no_endpoint, prompt.yes_endpoint
                ),
                None => eprintln!("search: no relevance question ({} posts)", page.posts.len()),
            },
            Err(error) => eprintln!("search failed: {error:#}"),
        }
        match api.note_contributor() {
            Ok(contributor) => eprintln!("notes: can_rate={}", contributor.can_rate()),
            Err(error) => eprintln!("notes failed: {error:#}"),
        }
        match api.communities_explore(None) {
            Ok(page) => {
                let mut seen = std::collections::BTreeSet::new();
                let ids: Vec<String> = page
                    .posts
                    .iter()
                    .filter_map(|post| post.community_id.clone())
                    .filter(|id| seen.insert(id.clone()))
                    .take(4)
                    .collect();
                eprintln!("communities: {} candidate ids", ids.len());
                for id in ids {
                    match api.community_by_id(&id) {
                        Ok(community) => eprintln!(
                            "  {:?} id={} policy={:?} member={} role={:?}",
                            community.name,
                            community.id,
                            community.join_policy,
                            community.is_member,
                            community.role
                        ),
                        Err(error) => eprintln!("  {id}: {error:#}"),
                    }
                }
            }
            Err(error) => eprintln!("communities failed: {error:#}"),
        }
        report_window(&api, "scout window");
    }

    /// Sends "Not interested" on one home post through the same request the
    /// post menu's row sends, then the undo the toast offers (x-web sets
    /// `hasUndoAction` on this action):
    ///
    /// `cargo test --bin xrs live_not_interested_once -- --ignored --nocapture`
    #[test]
    #[ignore = "live network write; run explicitly after the maintainer authorises it"]
    fn live_not_interested_once() {
        let Some(api) = live_client() else { return };
        let page = match api.home_timeline(false, None) {
            Ok(page) => page,
            Err(error) => {
                eprintln!("home failed: {error:#}");
                return;
            }
        };
        let Some(post) = page.posts.iter().find(|post| {
            post.feedback
                .as_ref()
                .is_some_and(|action| action.feedback_type == "DontLike" && action.has_undo_action)
        }) else {
            eprintln!("no home post carries an undoable Not interested action");
            return;
        };
        let Some(action) = post.feedback.as_ref() else {
            return;
        };
        eprintln!(
            "post {}: action {} undo={} prompt={:?}",
            post.id, action.feedback_type, action.has_undo_action, action.prompt
        );
        match api.post_feedback(
            &action.url,
            &action.feedback_type,
            action.metadata.as_deref(),
            false,
        ) {
            Ok(()) => {
                eprintln!("not interested sent");
                report_window(&api, "after hide");
            }
            Err(error) => {
                eprintln!("not interested failed: {error:#}");
                return;
            }
        }
        match api.post_feedback(
            &action.url,
            &action.feedback_type,
            action.metadata.as_deref(),
            true,
        ) {
            Ok(()) => {
                eprintln!("undo sent");
                report_window(&api, "after undo");
            }
            Err(error) => eprintln!("undo failed: {error:#}"),
        }
    }

    /// Answers one Top search page's relevance question through the endpoint
    /// the question names (x-web posts the same request and removes the row):
    ///
    /// `cargo test --bin xrs live_search_relevance_once -- --ignored --nocapture`
    #[test]
    #[ignore = "live network writes; run explicitly after the maintainer authorises them"]
    fn live_search_relevance_once() {
        let Some(api) = live_client() else { return };
        let page = match api.search("rust", SearchProduct::Top, None) {
            Ok(page) => page,
            Err(error) => {
                eprintln!("search failed: {error:#}");
                return;
            }
        };
        let Some(question) = page.relevance.as_ref() else {
            eprintln!("X served no relevance question; nothing sent");
            return;
        };
        eprintln!(
            "question after {} posts: {:?} (no={:?})",
            page.relevance_after, question.title, question.no_endpoint
        );
        match api.post_feedback(&question.no_endpoint, "SearchNotRelevant", None, false) {
            Ok(()) => {
                eprintln!("relevance answer sent");
                report_window(&api, "after answer");
            }
            Err(error) => eprintln!("relevance answer failed: {error:#}"),
        }
    }

    /// Reads one approval-required community's relationship payload, asks to
    /// join it, reads the payload again and withdraws the request through the
    /// only membership write the bundle offers:
    ///
    /// `cargo test --bin xrs live_community_request_once -- --ignored --nocapture`
    #[test]
    #[ignore = "live network writes; run explicitly after the maintainer authorises them"]
    fn live_community_request_once() {
        let Some(api) = live_client() else { return };
        // A community whose join requests need moderator approval
        // (RestrictedJoinRequestsRequireModeratorApproval), from XRS_LIVE_COMMUNITY.
        let Some(id) = crate::dev_aid::value("XRS_LIVE_COMMUNITY") else {
            eprintln!("set XRS_LIVE_COMMUNITY to a community id");
            return;
        };
        let id = id.as_str();
        let state = |label: &str| match api.request(
            "CommunitiesFetchOneQuery",
            json!({
                "communityId": id,
                "withDmMuting": false,
                "withGrokTranslatedBio": false,
                "includeProfessionalCategory": true
            }),
        ) {
            Ok(v) => {
                let result = v
                    .pointer("/data/communityResults/result")
                    .unwrap_or(&Value::Null);
                eprintln!(
                    "{label}: role={} join_action={} requests={}",
                    result.get("role").and_then(Value::as_str).unwrap_or("-"),
                    result
                        .pointer("/actions/join_action_result/reason")
                        .and_then(Value::as_str)
                        .unwrap_or("-"),
                    result
                        .pointer("/join_requests_result/__typename")
                        .and_then(Value::as_str)
                        .unwrap_or("-"),
                );
                result.clone()
            }
            Err(error) => {
                eprintln!("{label}: read failed: {error:#}");
                Value::Null
            }
        };
        let before = state("before");
        eprintln!(
            "before: requested-reason={}",
            before
                .pointer("/actions/join_action_result/reason")
                .and_then(Value::as_str)
                .unwrap_or("-")
        );
        match api.request_join_community(id) {
            Ok(()) => eprintln!("request to join sent"),
            Err(error) => {
                eprintln!("request to join failed: {error:#}");
                return;
            }
        }
        state("after request");
        match api.set_community_member(id, false) {
            Ok(()) => eprintln!("withdraw via LeaveCommunity sent"),
            Err(error) => eprintln!("withdraw failed: {error:#}"),
        }
        state("after withdraw");
        report_window(&api, "after withdraw");
    }

    /// Posts one media post per kind (photo, GIF, video) through the app's own
    /// upload and `CreateTweet` path, reads each back and deletes it.
    #[expect(
        clippy::too_many_lines,
        reason = "one flat walk over the three media kinds"
    )]
    ///
    /// Authorised once per kind in ref/LIVE.md; run explicitly:
    /// `cargo test --bin xrs live_media_post -- --ignored --nocapture`
    #[test]
    #[ignore = "posts and deletes real media posts; run explicitly"]
    fn live_media_post() {
        let Some(api) = live_client() else { return };
        let cases: [(&str, &str, &'static str); 3] = [
            ("white.png", "image/png", upload::TWEET_IMAGE_CATEGORY),
            ("testsrc.gif", "image/gif", upload::TWEET_GIF_CATEGORY),
            ("testsrc.mp4", "video/mp4", upload::TWEET_VIDEO_CATEGORY),
        ];
        for (file, media_type, category) in cases {
            let path = Path::new("target/live-media").join(file);
            let bytes = match fs::read(&path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    eprintln!("{file}: read failed: {error}");
                    continue;
                }
            };
            eprintln!("{file}: {} bytes, INIT", bytes.len());
            let started = match api.start_media_upload(&bytes, media_type, category) {
                Ok(started) => started,
                Err(error) => {
                    eprintln!("{file}: INIT failed: {error:#}");
                    if rate_limited(&error) {
                        return;
                    }
                    continue;
                }
            };
            eprintln!("{file}: media {} {:?}", started.media_id, started.status);
            let mut status = started.status;
            let mut polls = 0;
            while let upload::MediaStatus::Pending { after_secs } = status {
                if polls >= upload::MAX_STATUS_POLLS {
                    eprintln!("{file}: still processing after {polls} polls");
                    break;
                }
                wait_secs(after_secs.max(1));
                match api.poll_media(&started.media_id) {
                    Ok(next) => {
                        status = next;
                        polls += 1;
                        eprintln!("{file}: poll {polls} -> {status:?}");
                    }
                    Err(error) => {
                        eprintln!("{file}: STATUS failed: {error:#}");
                        if rate_limited(&error) {
                            return;
                        }
                        break;
                    }
                }
            }
            if let upload::MediaStatus::Failed(message) = &status {
                eprintln!("{file}: processing failed: {message}");
                continue;
            }
            let post = match api.create_post(
                "test",
                None,
                None,
                std::slice::from_ref(&started.media_id),
            ) {
                Ok(post) => post,
                Err(error) => {
                    eprintln!("{file}: CreateTweet failed: {error:#}");
                    if rate_limited(&error) {
                        return;
                    }
                    continue;
                }
            };
            eprintln!("{file}: posted {}", post.id);
            match api.post_detail(&post.id, None) {
                Ok(page) => eprintln!(
                    "{file}: read back {} entries, media present={}",
                    page.posts.len(),
                    page.posts
                        .first()
                        .is_some_and(|post| !post.media.is_empty())
                ),
                Err(error) => eprintln!("{file}: read back failed: {error:#}"),
            }
            match api.delete_post(&post.id) {
                Ok(()) => eprintln!("{file}: deleted {}", post.id),
                Err(error) => eprintln!("{file}: delete failed: {error:#}"),
            }
            report_window(&api, file);
        }
    }

    /// Uploads one GIF and polls it to completion, posting nothing: the
    /// STATUS form fix's check. Authorised as part of the attachment run.
    #[test]
    #[ignore = "uploads one GIF to X (no post); run explicitly"]
    fn live_media_poll() {
        let Some(api) = live_client() else { return };
        let path = Path::new("target/live-media/testsrc.gif");
        let Ok(bytes) = fs::read(path) else {
            eprintln!("gif read failed");
            return;
        };
        let started = match api.start_media_upload(&bytes, "image/gif", upload::TWEET_GIF_CATEGORY)
        {
            Ok(started) => started,
            Err(error) => {
                eprintln!("INIT failed: {error:#}");
                return;
            }
        };
        eprintln!("gif media {} {:?}", started.media_id, started.status);
        let mut status = started.status;
        let mut polls = 0;
        while let upload::MediaStatus::Pending { after_secs } = status {
            if polls >= upload::MAX_STATUS_POLLS {
                eprintln!("still processing");
                return;
            }
            wait_secs(after_secs.max(1));
            match api.poll_media(&started.media_id) {
                Ok(next) => {
                    status = next;
                    polls += 1;
                    eprintln!("poll {polls} -> {status:?}");
                }
                Err(error) => {
                    eprintln!("STATUS failed: {error:#}");
                    return;
                }
            }
        }
        report_window(&api, "gif poll");
    }

    /// Whether an error is X's 429, in which case the whole live run stops.
    fn rate_limited(error: &anyhow::Error) -> bool {
        let text = format!("{error:#}").to_ascii_lowercase();
        text.contains("rate limit") || text.contains("429")
    }

    /// Follows `@XDevelopers` once and unfollows again, leaving the account as it
    /// was; when the viewer already follows them nothing is sent:
    /// `cargo test --bin xrs live_follow_roundtrip -- --ignored --nocapture`
    #[test]
    #[ignore = "live network writes; run explicitly after the maintainer authorises them"]
    fn live_follow_roundtrip() {
        let Some(api) = live_client() else { return };
        let live_target = match api.user_by_screen_name("XDevelopers") {
            Ok(user) => user,
            Err(error) => {
                eprintln!("live_target resolve failed: {error:#}");
                return;
            }
        };
        eprintln!("live_target: following={}", live_target.following);
        if live_target.following {
            eprintln!("already followed; leaving the original state");
            return;
        }
        if let Err(error) = api.set_follow(&live_target.id, true) {
            eprintln!("follow failed: {error:#}");
            return;
        }
        eprintln!("follow ok");
        report_window(&api, "after follow");
        // The undo runs before any assert, so a failed check cannot leave
        // the follow standing.
        let shown = api
            .user_by_screen_name("XDevelopers")
            .is_ok_and(|user| user.following);
        if let Err(error) = api.set_follow(&live_target.id, false) {
            eprintln!("unfollow failed: {error:#}");
            return;
        }
        eprintln!("unfollow ok");
        let after = match api.user_by_screen_name("XDevelopers") {
            Ok(user) => user,
            Err(error) => {
                eprintln!("refetch after unfollow failed: {error:#}");
                return;
            }
        };
        eprintln!("after: following={}", after.following);
        assert!(shown, "the follow must have shown on the payload");
        assert!(!after.following, "the unfollow must clear it");
    }

    /// Replaces the bio phrase the maintainer asked for and leaves it changed;
    /// the original is saved first (LIVE.md, 1 Dec 2026):
    /// `cargo test --bin xrs live_bio_edit_once -- --ignored --nocapture`
    #[test]
    #[ignore = "live network write; run explicitly after the maintainer authorises it"]
    fn live_bio_edit_once() {
        let Some(api) = live_client() else { return };
        let viewer = match api.viewer() {
            Ok(viewer) => viewer,
            Err(error) => {
                eprintln!("viewer read failed: {error:#}");
                return;
            }
        };
        let bio = viewer.bio.clone().unwrap_or_default();
        if !bio.contains(BIO_OLD_PHRASE) {
            eprintln!(
                "the bio carries no old phrase (new phrase already: {})",
                bio.contains(BIO_NEW_PHRASE),
            );
            return;
        }
        fs::create_dir_all(LIVE_BACKUP_DIR).expect("create the backup dir");
        fs::write(BIO_BACKUP_FILE, &bio).expect("save the original bio");
        eprintln!("original bio saved ({} chars)", bio.chars().count());
        let edited = bio.replacen(BIO_OLD_PHRASE, BIO_NEW_PHRASE, 1);
        let update = ProfileUpdate {
            name: viewer.name.trim().to_owned(),
            description: edited.trim().to_owned(),
            location: viewer
                .location
                .as_deref()
                .unwrap_or_default()
                .trim()
                .to_owned(),
            url: viewer.url.as_deref().unwrap_or_default().trim().to_owned(),
            ..ProfileUpdate::default()
        };
        let saved = match api.update_profile(&update) {
            Ok(user) => user,
            Err(error) => {
                eprintln!("bio edit failed: {error:#}");
                return;
            }
        };
        eprintln!(
            "update ok; the answer carries the new phrase: {}",
            saved
                .bio
                .as_deref()
                .unwrap_or_default()
                .contains(BIO_NEW_PHRASE),
        );
        report_window(&api, "after update");
        let reread = match api.viewer() {
            Ok(viewer) => viewer,
            Err(error) => {
                eprintln!("reread failed (the write stood): {error:#}");
                return;
            }
        };
        let after = reread.bio.as_deref().unwrap_or_default();
        eprintln!(
            "reread: new-phrase={} old-phrase={}",
            after.contains(BIO_NEW_PHRASE),
            after.contains(BIO_OLD_PHRASE),
        );
        assert!(after.contains(BIO_NEW_PHRASE), "the new bio must read back");
        assert!(
            !after.contains(BIO_OLD_PHRASE),
            "the old phrase must be gone"
        );
    }

    /// The saved original avatar in the backup dir, when one is there.
    fn saved_avatar_file() -> Option<std::path::PathBuf> {
        fs::read_dir(LIVE_BACKUP_DIR).ok()?.find_map(|entry| {
            let path = entry.ok()?.path();
            let wanted = path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("avatar-original."));
            wanted.then_some(path)
        })
    }

    /// How much of one live-test image is read: 8 MiB, far above any avatar or
    /// banner X serves.
    const FETCH_IMAGE_LIMIT: u64 = 8 * 1024 * 1024;

    /// Whether a live-test download may read the URL: https on one of X's
    /// media hosts, or on a GIF provider the picker already trusts.
    fn image_fetch_host_allowed(url: &Url) -> bool {
        if url.scheme() != "https" || url.port_or_known_default() != Some(443) {
            return false;
        }
        let Some(host) = url.host_str() else {
            return false;
        };
        matches!(
            host,
            "pbs.twimg.com"
                | "video.twimg.com"
                | "abs.twimg.com"
                | "ton.twitter.com"
                | "media.tenor.com"
                | "media1.tenor.com"
        ) || host
            .strip_suffix(".giphy.com")
            .and_then(|label| label.strip_prefix("media"))
            .is_some_and(|digits| digits.bytes().all(|byte| byte.is_ascii_digit()))
    }

    /// Fetches one public image off the plain client (the profile CDN needs
    /// no session headers).
    ///
    /// The URL comes from a payload, so only https on an X media host is
    /// read, and the body stops at [`FETCH_IMAGE_LIMIT`].
    fn fetch_image(api: &XClient, url: &str) -> Option<Vec<u8>> {
        use std::io::Read as _;
        let parsed = match Url::parse(url) {
            Ok(parsed) if image_fetch_host_allowed(&parsed) => parsed,
            Ok(_) => {
                eprintln!("refusing an image url outside X's media hosts");
                return None;
            }
            Err(error) => {
                eprintln!("refusing an image url that does not parse: {error}");
                return None;
            }
        };
        let response = match api
            .assets
            .get(parsed)
            .send()
            .map_err(reqwest::Error::without_url)
            .and_then(reqwest::blocking::Response::error_for_status)
        {
            Ok(response) => response,
            Err(error) => {
                eprintln!("download failed: {error:#}");
                return None;
            }
        };
        if response
            .content_length()
            .is_some_and(|size| size > FETCH_IMAGE_LIMIT)
        {
            eprintln!("refusing an image over the size limit");
            return None;
        }
        let mut bytes = Vec::new();
        if let Err(error) = response.take(FETCH_IMAGE_LIMIT + 1).read_to_end(&mut bytes) {
            eprintln!("download failed: {error}");
            return None;
        }
        if u64::try_from(bytes.len()).is_ok_and(|len| len > FETCH_IMAGE_LIMIT) {
            eprintln!("refusing an image over the size limit");
            return None;
        }
        Some(bytes)
    }

    /// Downloads the viewer's full-size avatar: the payload's URL is the
    /// 400x400 crop, and the same CDN path answers the original bytes.
    fn fetch_original_avatar(api: &XClient, served: &str) -> Option<(Vec<u8>, &'static str)> {
        let candidates = [
            served.replace("_400x400", "_original"),
            served.replace("_400x400", ""),
        ];
        for url in &candidates {
            if let Some(bytes) = fetch_image(api, url) {
                let tail = url.rsplit('.').next().unwrap_or_default();
                let extension = match tail {
                    "png" => "png",
                    "webp" => "webp",
                    "gif" => "gif",
                    _ => "jpg",
                };
                return Some((bytes, extension));
            }
        }
        None
    }

    /// A plain white JPEG, the blank avatar picture.
    fn white_jpeg() -> Vec<u8> {
        let picture = image::RgbImage::from_pixel(512, 512, image::Rgb([255, 255, 255]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(picture)
            .write_to(&mut bytes, image::ImageFormat::Jpeg)
            .expect("encode the white picture");
        bytes.into_inner()
    }

    /// The mean colour of a decoded picture, for the avatar checks.
    fn mean_colour(bytes: &[u8]) -> Option<(f64, f64, f64)> {
        let picture = crate::images::decode(bytes)?.into_rgb8();
        let pixels = picture.pixels().count();
        if pixels == 0 {
            return None;
        }
        let count = f64::from(u32::try_from(pixels).ok()?);
        let mut sums = [0f64; 3];
        for pixel in picture.pixels() {
            for (sum, channel) in sums.iter_mut().zip(pixel.0.iter()) {
                *sum += f64::from(*channel);
            }
        }
        Some((sums[0] / count, sums[1] / count, sums[2] / count))
    }

    /// Uploads one picture and publishes it as the avatar - the sheet's
    /// Avatar save stage, run synchronously.
    fn publish_avatar(api: &XClient, bytes: &[u8]) -> Result<User> {
        let plan = upload::plan_image_upload(bytes.len(), upload::PROFILE_IMAGE_MEDIA_TYPE);
        let mut transport = MediaUploader::new(api);
        let media_id = upload::run_upload(&mut transport, &plan, bytes, &mut wait_secs)?;
        api.publish_profile_photo(&media_id, false)
    }

    /// The mean colour of what X now serves for a published avatar.
    fn served_colour(api: &XClient, user: &User) -> Option<(f64, f64, f64)> {
        mean_colour(&fetch_image(api, &user.avatar_url)?)
    }

    /// Whether a colour is the blank picture's white, within X's
    /// re-encode noise.
    fn is_white(colour: (f64, f64, f64)) -> bool {
        colour.0 >= 250.0 && colour.1 >= 250.0 && colour.2 >= 250.0
    }

    /// Whether two colours agree within `tolerance` per channel.
    fn colours_match(first: (f64, f64, f64), second: (f64, f64, f64), tolerance: f64) -> bool {
        let pairs = [
            (first.0, second.0),
            (first.1, second.1),
            (first.2, second.2),
        ];
        pairs
            .iter()
            .all(|&(one, two)| (one - two).abs() <= tolerance)
    }

    /// Saves the viewer's avatar, publishes a plain white picture, verifies
    /// X serves it, then publishes the saved original back. When the served
    /// avatar is already the white picture (an interrupted run left it),
    /// only the saved original is published back:
    /// `cargo test --bin xrs live_avatar_roundtrip -- --ignored --nocapture`
    #[test]
    #[ignore = "live network writes; run explicitly after the maintainer authorises them"]
    fn live_avatar_roundtrip() {
        let Some(api) = live_client() else { return };
        let viewer = match api.viewer() {
            Ok(viewer) => viewer,
            Err(error) => {
                eprintln!("viewer read failed: {error:#}");
                return;
            }
        };
        if viewer.avatar_url.is_empty() {
            eprintln!("the viewer carries no avatar url");
            return;
        }
        if let Some(colour) = served_colour(&api, &viewer)
            && is_white(colour)
        {
            let Some(path) = saved_avatar_file() else {
                eprintln!("the avatar is white and no original is saved");
                return;
            };
            eprintln!("the avatar is the white picture; restoring the saved original");
            let original = fs::read(&path).expect("read the saved avatar");
            restore_avatar(&api, &original);
            return;
        }
        let Some((original, extension)) = fetch_original_avatar(&api, &viewer.avatar_url) else {
            eprintln!("could not download the original avatar");
            return;
        };
        // A saved original is kept as it is, so an interrupted run's undo
        // file is never overwritten by whatever serves now.
        if saved_avatar_file().is_none() {
            fs::create_dir_all(LIVE_BACKUP_DIR).expect("create the backup dir");
            let path = Path::new(LIVE_BACKUP_DIR).join(format!("avatar-original.{extension}"));
            fs::write(&path, &original).expect("save the original avatar");
        }
        eprintln!(
            "original saved: {} bytes ({}x{} px)",
            original.len(),
            crate::images::decode(&original)
                .map(|img| img.width())
                .unwrap_or_default(),
            crate::images::decode(&original)
                .map(|img| img.height())
                .unwrap_or_default(),
        );
        let white = publish_avatar(&api, &white_jpeg());
        let white_user = match white {
            Ok(user) => user,
            Err(error) => {
                eprintln!("white upload failed: {error:#}");
                return;
            }
        };
        eprintln!("white published");
        report_window(&api, "after white publish");
        // The restore runs before any assert, so a failed check cannot leave
        // the blank picture standing.
        let served_white = served_colour(&api, &white_user);
        eprintln!("white served: {served_white:?}");
        restore_avatar(&api, &original);
        assert!(
            served_white.is_some_and(is_white),
            "the served avatar must be the white picture"
        );
    }

    /// Publishes the saved original back and verifies what X serves for it.
    fn restore_avatar(api: &XClient, original: &[u8]) {
        let restored = match publish_avatar(api, original) {
            Ok(user) => user,
            Err(error) => {
                eprintln!("restore failed: {error:#}");
                return;
            }
        };
        eprintln!("original published");
        report_window(api, "after restore");
        let served = served_colour(api, &restored);
        let before = mean_colour(original);
        eprintln!("restore served: {served:?} (saved: {before:?})");
        let close = served
            .zip(before)
            .is_some_and(|(served, before)| colours_match(served, before, 12.0));
        assert!(close, "the restored avatar must match the saved original");
    }

    /// The id of the viewer's private List "test", creating it when the
    /// viewer owns none.
    fn live_test_list_id(api: &XClient) -> Option<String> {
        let overview = match api.lists_overview() {
            Ok(overview) => overview,
            Err(error) => {
                eprintln!("lists read failed: {error:#}");
                return None;
            }
        };
        if let Some(list) = overview.yours.iter().find(|list| list.name == "test") {
            eprintln!("resuming the existing test list");
            return Some(list.id.clone());
        }
        let created = match api.create_list("test", "", true) {
            Ok(created) => created,
            Err(error) => {
                eprintln!("create failed: {error:#}");
                return None;
            }
        };
        match created {
            Some(id) => {
                eprintln!("create ok");
                Some(id)
            }
            None => match api.lists_overview() {
                Ok(overview) => overview
                    .yours
                    .into_iter()
                    .find(|list| list.name == "test")
                    .map(|list| {
                        eprintln!("create ok (id read back)");
                        list.id
                    }),
                Err(error) => {
                    eprintln!("reading the created list failed: {error:#}");
                    None
                }
            },
        }
    }

    /// Whether the account is a member of the List right now.
    fn member_present(api: &XClient, list_id: &str, user_id: &str) -> bool {
        match api.list_members(list_id, None) {
            Ok(members) => members.users.iter().any(|member| member.id == user_id),
            Err(error) => {
                eprintln!("members read failed: {error:#}");
                false
            }
        }
    }

    /// Creates one private List named "test", adds `@XDevelopers` through the
    /// profile picker's write, removes them and deletes the List. A leftover
    /// List from an interrupted run is finished, not re-created:
    /// `cargo test --bin xrs live_list_target_roundtrip -- --ignored --nocapture`
    #[test]
    #[ignore = "live network writes; run explicitly after the maintainer authorises them"]
    fn live_list_target_roundtrip() {
        let Some(api) = live_client() else { return };
        let Some(list_id) = live_test_list_id(&api) else {
            return;
        };
        let live_target = match api.user_by_screen_name("XDevelopers") {
            Ok(user) => user,
            Err(error) => {
                eprintln!("live_target resolve failed: {error:#}");
                return;
            }
        };
        if let Err(error) = api.list_add_member(&list_id, &live_target.id) {
            eprintln!("add failed: {error:#}");
            return;
        }
        eprintln!("add ok");
        let added = member_present(&api, &list_id, &live_target.id);
        eprintln!("after add: member={added}");
        // The undo runs before any assert, so a failed check cannot leave a
        // member or the List behind.
        if let Err(error) = api.list_remove_member(&list_id, &live_target.id) {
            eprintln!("remove failed: {error:#}");
            return;
        }
        eprintln!("remove ok");
        let removed = !member_present(&api, &list_id, &live_target.id);
        eprintln!("after remove: member={}", !removed);
        if let Err(error) = api.delete_list(&list_id) {
            eprintln!("delete failed: {error:#}");
            return;
        }
        eprintln!("delete ok");
        pause_between_list_reads();
        let gone = match api.lists_overview() {
            Ok(overview) => !overview.yours.iter().any(|list| list.id == list_id),
            Err(error) => {
                eprintln!("lists read after delete failed: {error:#}");
                false
            }
        };
        eprintln!("after delete: present={}", !gone);
        assert!(added, "the added account must have been a member");
        assert!(removed, "the removed account must have left the List");
        assert!(gone, "the deleted List must be gone");
    }

    /// Scans a page for open, votable polls, counting every poll card it
    /// passes for the script's diagnostics.
    fn scan_open_polls(
        posts: &[Post],
        out: &mut Vec<(String, Poll, String)>,
        poll_cards: &mut usize,
    ) {
        for post in posts {
            if let Some(poll) = post.poll.as_ref() {
                *poll_cards = poll_cards.saturating_add(1);
                if poll.can_vote() {
                    out.push((
                        post.id.clone(),
                        poll.clone(),
                        post.author.screen_name.clone(),
                    ));
                } else {
                    eprintln!(
                        "poll not votable: final={} selected={} card-uri={} choices={}",
                        poll.final_results,
                        poll.selected.is_some(),
                        poll.card_uri.is_empty(),
                        poll.choices.len(),
                    );
                }
            }
        }
    }

    /// The home feed's open polls first (three pages along its cursor), then
    /// one page each of the searches the authorisation names, with the
    /// number of poll cards passed on the way.
    fn find_open_polls(api: &XClient) -> (Vec<(String, Poll, String)>, usize) {
        let mut candidates: Vec<(String, Poll, String)> = Vec::new();
        let mut poll_cards = 0usize;
        let mut cursor = None;
        for _ in 0..3 {
            let Ok(page) = api.home_timeline(false, cursor.as_deref()) else {
                break;
            };
            scan_open_polls(&page.posts, &mut candidates, &mut poll_cards);
            if !candidates.is_empty() {
                return (candidates, poll_cards);
            }
            let Some(next) = page.cursor_bottom else {
                break;
            };
            cursor = Some(next);
        }
        if candidates.is_empty()
            && let Ok(page) = api.search("#poll", SearchProduct::Latest, None)
        {
            scan_open_polls(&page.posts, &mut candidates, &mut poll_cards);
        }
        if candidates.is_empty()
            && let Ok(page) = api.search("poll", SearchProduct::Top, None)
        {
            scan_open_polls(&page.posts, &mut candidates, &mut poll_cards);
        }
        (candidates, poll_cards)
    }

    /// Lists the open polls on the home timeline (the poll searches as the
    /// fallback), and votes for the first choice of the candidate named by
    /// `XRS_LIVE_POLL_VOTE_INDEX`; without it the run is read-only:
    /// `cargo test --bin xrs live_poll_vote_once -- --ignored --nocapture`
    #[test]
    #[ignore = "live network read; the vote is a write, run explicitly"]
    fn live_poll_vote_once() {
        let Some(api) = live_client() else { return };
        let (candidates, poll_cards) = find_open_polls(&api);
        eprintln!("poll cards passed while scanning: {poll_cards}");
        for (index, (_, poll, handle)) in candidates.iter().enumerate() {
            eprintln!(
                "candidate {index}: @{handle} choices={} votes={} ends={}",
                poll.choices.len(),
                poll.votes,
                poll.ends_at.as_deref().unwrap_or("-"),
            );
        }
        if candidates.is_empty() {
            eprintln!("no open poll found");
            return;
        }
        let Some(index) = crate::dev_aid::value("XRS_LIVE_POLL_VOTE_INDEX")
            .and_then(|value| value.trim().parse::<usize>().ok())
        else {
            eprintln!("read-only: set XRS_LIVE_POLL_VOTE_INDEX to vote");
            return;
        };
        let Some((post_id, poll, _)) = candidates.get(index) else {
            eprintln!("no candidate {index}");
            return;
        };
        match api.vote_poll(&poll.card_uri, post_id, &poll.card_name, 0, &poll.vote_path) {
            Ok(answer) => {
                eprintln!(
                    "vote ok: votes={} selected={:?}",
                    answer.votes, answer.selected
                );
                report_window(&api, "after vote");
            }
            Err(error) => eprintln!("vote failed: {error:#}"),
        }
    }

    /// Deletes one of the viewer's own posts and reports how it reads back.
    fn delete_and_report(api: &XClient, post_id: &str) {
        match api.delete_post(post_id) {
            Ok(()) => eprintln!("delete ok"),
            Err(error) => {
                eprintln!("delete failed: {error:#}");
                return;
            }
        }
        match api.post_detail(post_id, None) {
            Ok(page) => eprintln!(
                "after delete: the thread still reads {} posts",
                page.posts.len()
            ),
            Err(error) => eprintln!("after delete: {error:#}"),
        }
    }

    /// Posts "test", pins it, unpins it and deletes it. The unpin tries the
    /// legacy id and then the bundle's Relay operation (`RUST_LOG=xrs=debug`
    /// prints each op's status, which is the record of which one X took). A
    /// previously pinned post is re-pinned, so the profile keeps its state:
    /// `cargo test --bin xrs live_post_pin_roundtrip -- --ignored --nocapture`
    #[test]
    #[ignore = "live network writes; run explicitly after the maintainer authorises them"]
    fn live_post_pin_roundtrip() {
        let _ = env_logger::try_init();
        let Some(api) = live_client() else { return };
        let viewer = match api.viewer() {
            Ok(viewer) => viewer,
            Err(error) => {
                eprintln!("viewer read failed: {error:#}");
                return;
            }
        };
        let previous_pin = viewer.pinned_tweet_id.clone();
        eprintln!("pin before: present={}", previous_pin.is_some());
        let post = match api.create_post("test", None, None, &[]) {
            Ok(post) => post,
            Err(error) => {
                eprintln!("post failed: {error:#}");
                return;
            }
        };
        eprintln!("post ok (id length {})", post.id.len());
        let pinned = match api.set_pinned(&post.id, true) {
            Ok(()) => {
                eprintln!("pin ok");
                true
            }
            Err(error) => {
                eprintln!("pin failed: {error:#}");
                delete_and_report(&api, &post.id);
                return;
            }
        };
        report_window(&api, "after pin");
        let shown_pin = api
            .viewer()
            .is_ok_and(|viewer| viewer.pinned_tweet_id.as_deref() == Some(post.id.as_str()));
        eprintln!("after pin: shown={shown_pin}");
        // The undo runs before any assert, so the profile cannot keep the
        // test post pinned.
        let unpinned = match api.set_pinned(&post.id, false) {
            Ok(()) => {
                eprintln!("unpin ok");
                true
            }
            Err(error) => {
                eprintln!("unpin failed: {error:#}");
                false
            }
        };
        report_window(&api, "after unpin");
        let cleared = api
            .viewer()
            .is_ok_and(|viewer| viewer.pinned_tweet_id.is_none());
        eprintln!("after unpin: pin cleared={cleared}");
        delete_and_report(&api, &post.id);
        // A pin the profile already had goes back, so the profile keeps its
        // own state rather than ending with none.
        if let Some(previous) = previous_pin {
            match api.set_pinned(&previous, true) {
                Ok(()) => eprintln!("previous pin restored"),
                Err(error) => eprintln!("restoring the previous pin failed: {error:#}"),
            }
        }
        assert!(pinned, "the pin write must have succeeded");
        assert!(shown_pin, "the pin must have shown on the profile");
        assert!(unpinned, "the unpin must have succeeded");
        assert!(cleared, "the unpin must clear the profile's pin");
    }

    /// Whether an error is X refusing the call outright: the rule is to stop
    /// the whole script on a rate limit or a 403 rather than retry it.
    fn refusal(error: &anyhow::Error) -> bool {
        let text = format!("{error:#}");
        text.contains("rate limit") || text.contains("HTTP 403") || text.contains("HTTP 429")
    }

    /// The newest post id on a public account's profile: the post the
    /// bookmark scripts save. Read-only.
    fn public_post_id(api: &XClient, handle: &str) -> Option<String> {
        let user = match api.user_by_screen_name(handle) {
            Ok(user) => user,
            Err(error) => {
                eprintln!("{handle} resolve failed: {error:#}");
                return None;
            }
        };
        match api.user_posts(&user.id, None) {
            Ok(page) => page
                .posts
                .iter()
                .map(|post| post.id.clone())
                .find(|id| !id.is_empty()),
            Err(error) => {
                eprintln!("{handle} posts failed: {error:#}");
                None
            }
        }
    }

    /// Saves one public post, checks it on the saved page, unsaves it, and
    /// reports whether "Clear all" would have been safe. "Clear all" only runs
    /// when the account held nothing but that post.
    /// `cargo test --bin xrs live_bookmark_roundtrip -- --ignored --nocapture`
    #[test]
    #[ignore = "live network writes; run explicitly after the maintainer authorises them"]
    fn live_bookmark_roundtrip() {
        let Some(api) = live_client() else { return };
        let before = match api.bookmarks(None) {
            Ok(page) => page,
            Err(error) => {
                eprintln!("bookmarks read failed: {error:#}");
                return;
            }
        };
        eprintln!(
            "bookmarks before: items={} more={}",
            before.posts.len(),
            before.cursor_bottom.is_some()
        );
        let Some(post) = public_post_id(&api, "XDevelopers") else {
            return;
        };
        eprintln!("target post: {post}");
        if let Err(error) = api.set_bookmark(&post, true) {
            eprintln!("bookmark failed: {error:#}");
            return;
        }
        eprintln!("bookmark ok: {post}");
        report_window(&api, "after bookmark");
        let saved = api
            .bookmarks(None)
            .is_ok_and(|page| page.posts.iter().any(|row| row.id == post));
        eprintln!("after bookmark: listed={saved}");
        if let Err(error) = api.set_bookmark(&post, false) {
            eprintln!("unbookmark failed: {error:#} (the bookmark is still on)");
            return;
        }
        eprintln!("unbookmark ok: {post}");
        report_window(&api, "after unbookmark");
        let gone = api
            .bookmarks(None)
            .is_ok_and(|page| !page.posts.iter().any(|row| row.id == post));
        eprintln!("after unbookmark: gone={gone}");
        // "Clear all" is authorised only when nothing else is saved.
        let after = match api.bookmarks(None) {
            Ok(page) => page,
            Err(error) => {
                eprintln!("bookmarks read failed: {error:#}");
                return;
            }
        };
        let alone = after.posts.is_empty() && after.cursor_bottom.is_none();
        eprintln!(
            "bookmarks after: items={} alone={alone} -> clear all {}",
            after.posts.len(),
            if alone { "would run" } else { "skipped" }
        );
        assert!(saved, "the bookmark must show on the saved page");
        assert!(gone, "the unbookmark must remove the test post");
    }

    /// Runs x-web's folder walk once: save a public post, create "test", put
    /// the post in it, rename it to "test2", take the post out, unsave it and
    /// delete the folder.
    /// `cargo test --bin xrs live_bookmark_folder_roundtrip -- --ignored --nocapture`
    #[test]
    #[ignore = "live network writes; run explicitly after the maintainer authorises them"]
    #[expect(
        clippy::too_many_lines,
        reason = "one flat walk over the six folder writes, each reported as it lands"
    )]
    fn live_bookmark_folder_roundtrip() {
        use crate::service::BookmarkFolderChange;

        let Some(api) = live_client() else { return };
        match api.bookmark_folders() {
            Ok(folders) => eprintln!("folders before: {}", folders.len()),
            Err(error) => {
                eprintln!("folders read refused: {error:#}");
                eprintln!("stopping: folders need an account X allows bookmark collections");
                return;
            }
        }
        let Some(post) = public_post_id(&api, "XDevelopers") else {
            return;
        };
        let saved = api.set_bookmark(&post, true).is_ok();
        eprintln!("bookmark {post}: saved={saved}");
        if !saved {
            return;
        }
        let created =
            api.change_bookmark_folder(&BookmarkFolderChange::Create(String::from("test")));
        let folder = match created {
            Ok(id) => id,
            Err(error) => {
                eprintln!("create folder failed: {error:#}");
                match api.set_bookmark(&post, false) {
                    Ok(()) => eprintln!("bookmark undone"),
                    Err(error) => eprintln!("undoing the bookmark failed: {error:#}"),
                }
                return;
            }
        };
        let folder = folder.or_else(|| {
            api.bookmark_folders().ok().and_then(|folders| {
                folders
                    .into_iter()
                    .find(|folder| folder.name == "test")
                    .map(|folder| folder.id)
            })
        });
        let Some(folder) = folder else {
            eprintln!("create folder left no id; stopping");
            match api.set_bookmark(&post, false) {
                Ok(()) => eprintln!("bookmark undone"),
                Err(error) => eprintln!("undoing the bookmark failed: {error:#}"),
            }
            return;
        };
        eprintln!("folder created: {folder}");
        report_window(&api, "after create folder");
        let mut removed_membership = false;
        let mut renamed = false;
        let mut deleted = false;
        if let Err(error) = api.set_bookmark_folder_membership(&folder, &post, true) {
            eprintln!("put in folder failed: {error:#}");
        } else {
            let inside = api
                .bookmark_folder(&folder, None)
                .is_ok_and(|page| page.posts.iter().any(|row| row.id == post));
            eprintln!("put in folder ok: listed={inside}");
            report_window(&api, "after put in folder");
            match api.change_bookmark_folder(&BookmarkFolderChange::Rename {
                id: folder.clone(),
                name: String::from("test2"),
            }) {
                Ok(_) => {
                    renamed = api.bookmark_folders().is_ok_and(|folders| {
                        folders.iter().any(|f| f.id == folder && f.name == "test2")
                    });
                    eprintln!("rename ok: read back={renamed}");
                }
                Err(error) => eprintln!("rename failed: {error:#}"),
            }
            match api.set_bookmark_folder_membership(&folder, &post, false) {
                Ok(()) => {
                    removed_membership = api
                        .bookmark_folder(&folder, None)
                        .is_ok_and(|page| !page.posts.iter().any(|row| row.id == post));
                    eprintln!("remove from folder ok: gone={removed_membership}");
                }
                Err(error) => eprintln!("remove from folder failed: {error:#}"),
            }
            let all_still_has_it = api
                .bookmarks(None)
                .is_ok_and(|page| page.posts.iter().any(|row| row.id == post));
            eprintln!("all bookmarks keeps it: {all_still_has_it}");
        }
        match api.change_bookmark_folder(&BookmarkFolderChange::Delete(folder.clone())) {
            Ok(_) => {
                deleted = api
                    .bookmark_folders()
                    .is_ok_and(|folders| !folders.iter().any(|f| f.id == folder));
                eprintln!("delete folder ok: gone={deleted}");
            }
            Err(error) => eprintln!("delete folder failed: {error:#}"),
        }
        let unsaved = api.set_bookmark(&post, false).is_ok();
        eprintln!("unbookmark {post}: {unsaved}");
        report_window(&api, "after folder roundtrip");
        assert!(renamed, "the rename must show in the folder list");
        assert!(removed_membership, "the post must leave the folder");
        assert!(deleted, "the folder must be gone from the list");
    }

    /// Follows or unfollows another account's List and reports whether the
    /// List's own state agrees afterwards.
    fn follows(api: &XClient, id: &str, follow: bool, label: &str) -> bool {
        match api.set_list_subscribed(id, follow) {
            Ok(()) => {
                let shown = api
                    .list_by_id(id)
                    .is_ok_and(|list| list.following == follow);
                eprintln!("{label} {id}: ok, shown={shown}");
                shown
            }
            Err(error) => {
                eprintln!("{label} {id} failed: {error:#}");
                false
            }
        }
    }

    /// Deletes the viewer's own lists that carry one of `names`: a leftover
    /// from an interrupted run is finished rather than reused. "Your Lists"
    /// also lists the ones the account follows, so the owner is read first and
    /// nobody else's list is touched.
    fn delete_own_lists_named(api: &XClient, overview: &ListsOverview, names: &[&str]) {
        let viewer = api.viewer().map(|viewer| viewer.id).unwrap_or_default();
        let mine: Vec<String> = overview
            .yours
            .iter()
            .filter(|list| names.contains(&list.name.as_str()))
            .filter(|list| {
                api.list_by_id(&list.id)
                    .is_ok_and(|detail| detail.owner.id == viewer)
            })
            .map(|list| list.id.clone())
            .collect();
        for id in mine {
            match api.delete_list(&id) {
                Ok(()) => eprintln!("leftover list {id} deleted"),
                Err(error) => eprintln!("leftover list {id} not deleted: {error:#}"),
            }
        }
    }

    /// Unfollows every List this account follows but does not own: the state
    /// an interrupted follow leaves behind. Each list is read first, so a list
    /// the account owns is never touched.
    /// `cargo test --bin xrs live_lists_unfollow_restore -- --ignored --nocapture`
    #[test]
    #[ignore = "live network writes; run explicitly after the maintainer authorises them"]
    fn live_lists_unfollow_restore() {
        let Some(api) = live_client() else { return };
        let viewer = match api.viewer() {
            Ok(viewer) => viewer,
            Err(error) => {
                eprintln!("viewer read failed: {error:#}");
                return;
            }
        };
        let overview = match api.lists_overview() {
            Ok(overview) => overview,
            Err(error) => {
                eprintln!("lists read failed: {error:#}");
                return;
            }
        };
        for list in &overview.yours {
            let Ok(detail) = api.list_by_id(&list.id) else {
                eprintln!("{}: detail read failed", list.id);
                continue;
            };
            let owned = detail.owner.id == viewer.id;
            eprintln!(
                "{} {}: owner={} following={} owned={owned}",
                detail.id, detail.name, detail.owner.screen_name, detail.following
            );
            if !owned && detail.following {
                match api.set_list_subscribed(&detail.id, false) {
                    Ok(()) => eprintln!("  unfollowed {}", detail.id),
                    Err(error) => eprintln!("  unfollow failed: {error:#}"),
                }
            }
        }
        report_window(&api, "after restore");
    }

    /// Creates a private List "test", edits it once, reads its Followers page,
    /// follows and unfollows another account's public List, then deletes the
    /// temporary List.
    /// `cargo test --bin xrs live_list_roundtrip_once -- --ignored --nocapture`
    #[test]
    #[ignore = "live network writes; run explicitly after the maintainer authorises them"]
    fn live_list_roundtrip_once() {
        let Some(api) = live_client() else { return };
        let overview = match api.lists_overview() {
            Ok(overview) => overview,
            Err(error) => {
                eprintln!("lists read failed: {error:#}");
                return;
            }
        };
        eprintln!("lists before: yours={}", overview.yours.len());
        delete_own_lists_named(&api, &overview, &["test"]);
        let other = overview
            .suggested
            .iter()
            .find(|list| !list.is_private && !list.following)
            .map(|list| list.id.clone());
        let Some(list) = create_test_list(&api) else {
            return;
        };
        let edited = match api.update_list(&list, "test", "edited once by the xrs test", true) {
            Ok(()) => true,
            Err(error) => {
                eprintln!("edit failed: {error:#}");
                false
            }
        };
        let description = api
            .list_by_id(&list)
            .map(|list| list.description)
            .unwrap_or_default();
        eprintln!(
            "edit read back: {}",
            description == "edited once by the xrs test"
        );
        match api.list_subscribers(&list, None) {
            Ok(page) => eprintln!("followers page: accounts={}", page.users.len()),
            Err(error) => eprintln!("followers read failed: {error:#}"),
        }
        let (followed, unfollowed) = if let Some(other) = other {
            follow_once(&api, &other)
        } else {
            eprintln!("no public list to follow was listed");
            (false, false)
        };
        let deleted = match api.delete_list(&list) {
            Ok(()) => api
                .lists_overview()
                .is_ok_and(|overview| !overview.yours.iter().any(|row| row.id == list)),
            Err(error) => {
                eprintln!("delete list failed: {error:#}");
                false
            }
        };
        eprintln!("delete list ok: {deleted}");
        report_window(&api, "after list roundtrip");
        assert!(edited, "the list edit must land");
        assert!(deleted, "the temporary list must be gone");
        assert!(
            !followed || unfollowed,
            "a followed list must be unfollowed again"
        );
    }

    /// Creates the temporary List "test" and returns its numeric id, reading
    /// the list back when the create answer names no id.
    fn create_test_list(api: &XClient) -> Option<String> {
        let created = match api.create_list("test", "", true) {
            Ok(created) => created,
            Err(error) => {
                eprintln!("create list failed: {error:#}");
                return None;
            }
        };
        let list = created.or_else(|| {
            api.lists_overview().ok().and_then(|overview| {
                overview
                    .yours
                    .into_iter()
                    .find(|list| list.name == "test")
                    .map(|list| list.id)
            })
        });
        if let Some(list) = list.as_ref() {
            eprintln!("list created: {list}");
            report_window(api, "after create list");
        } else {
            eprintln!("create list left no id; stopping");
        }
        list
    }

    /// Follows another account's List once and unfollows it again, restoring
    /// the state the list had before either call.
    fn follow_once(api: &XClient, other: &str) -> (bool, bool) {
        let before = api.list_by_id(other).is_ok_and(|list| list.following);
        eprintln!("other list {other}: following before={before}");
        if before && !follows(api, other, false, "restore before") {
            return (false, false);
        }
        let followed = follows(api, other, true, "follow");
        let unfollowed = followed && follows(api, other, false, "unfollow");
        (followed, unfollowed)
    }
}
