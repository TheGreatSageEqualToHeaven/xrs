//! Blocking X calls with session rotation, plus the mapping from feeds to API calls.

use log::{debug, warn};

use crate::{
    api::{ApiError, XClient},
    auth,
    data::{NotificationItem, NotificationKind, TimelinePage, User},
};

use super::feed::FeedKind;

/// Runs `call` on the caller's thread (a background thread) and persists a rotated
/// `ct0` cookie, so the next launch does not use a stale CSRF token.
pub(crate) fn call_blocking<T>(
    client: &XClient,
    call: impl FnOnce(&XClient) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let before = client.session().ct0;
    let result = call(client);
    // A transport failure means X was unreachable; any answer, including 401
    // and 429, means the network itself is fine.
    let reached = match &result {
        Ok(_) => true,
        Err(err) => classify(err) != Failure::Offline,
    };
    super::connectivity::record(reached);
    // A 429 names the second it may be retried after; recording it lets the
    // error state count down instead of offering a Retry that would fail.
    if let Err(err) = &result
        && let Some(reset) = super::ratelimit::reset_in(&err.to_string())
    {
        super::ratelimit::note(reset);
    }
    let latest = client.session();
    if latest.ct0 != before {
        match auth::accounts::persist_rotation(&latest, &before) {
            Ok(true) => debug!("persisted the rotated session cookie"),
            Ok(false) => debug!("session changed before rotated cookie could be persisted"),
            Err(err) => warn!("failed to persist the rotated session cookie: {err:#}"),
        }
    }
    result
}

/// The failure states the shell and the feeds react to separately.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    /// X answered 401: the stored session is dead.
    Auth,
    /// X answered 429: back off, do not loop.
    RateLimit,
    /// The request never reached X (DNS, connect, timeout).
    Offline,
    /// Anything else (a 4xx/5xx body, a WAF page, GraphQL errors).
    Other,
}

/// Classifies a call failure without retrying it.
pub(crate) fn classify(err: &anyhow::Error) -> Failure {
    match err.downcast_ref::<ApiError>() {
        Some(ApiError::Auth { status: 401 }) => Failure::Auth,
        Some(ApiError::RateLimit { .. }) => Failure::RateLimit,
        Some(_) => Failure::Other,
        None => {
            let transport = err.chain().any(|cause| {
                cause.downcast_ref::<reqwest::Error>().is_some_and(|error| {
                    error.is_connect() || error.is_timeout() || error.is_request()
                })
            });
            if transport {
                Failure::Offline
            } else {
                Failure::Other
            }
        }
    }
}

/// Whether an API failure means the session is gone (X answered 401).
///
/// A 403 usually means a rejected request shape (features, query id), not a dead session.
pub(crate) fn is_auth_failure(err: &anyhow::Error) -> bool {
    matches!(
        err.downcast_ref::<ApiError>(),
        Some(ApiError::Auth { status: 401 })
    )
}

/// Fetches one page for `kind`, starting at `cursor` (`None` is the newest page).
pub(crate) fn request_page(
    kind: &FeedKind,
    client: &XClient,
    cursor: Option<&str>,
) -> anyhow::Result<TimelinePage> {
    match kind {
        FeedKind::Home { latest } => client.home_timeline(*latest, cursor),
        FeedKind::User(id) => client.user_posts(id, cursor),
        FeedKind::UserMostLiked(id) => client.user_posts_most_liked(id, cursor),
        FeedKind::Search { query, product } => client.search(query, *product, cursor),
        FeedKind::UserReplies(id) => client.user_replies(id, cursor),
        FeedKind::UserReposts(id) => client.user_reposts(id, cursor),
        FeedKind::UserMedia(id) => client.user_media(id, cursor),
        FeedKind::UserHighlights(id) => client.user_highlights(id, cursor),
        FeedKind::UserSubs(id) => client.user_subs(id, cursor),
        FeedKind::Bookmarks => client.bookmarks(cursor),
        FeedKind::BookmarkFolder(id) => client.bookmark_folder(id, cursor),
        FeedKind::Likes => client.likes(cursor),
        FeedKind::Communities => client.communities_explore(cursor),
        FeedKind::Community { id, ranking } => client.community_tweets(id, *ranking, cursor),
        FeedKind::List(id) => client.list_tweets(id, cursor),
        FeedKind::ListMembers(id) => client.list_members(id, cursor),
        FeedKind::ListSubscribers(id) => client.list_subscribers(id, cursor),
        FeedKind::CommunityPeople { tab, community_id } => {
            client.community_people(community_id, *tab, cursor)
        }
        FeedKind::Connections { tab, user_id } => client.connections(*tab, user_id, cursor),
        FeedKind::Quotes(id) => client.quotes(id, cursor),
        FeedKind::PostReposters(id) => client.reposters(id, cursor),
        FeedKind::PostLikers(id) => client.favoriters(id, cursor),
        FeedKind::Notifications => {
            let (items, next) = client.notifications(cursor)?;
            Ok(notifications_page(items, next))
        }
        FeedKind::NotificationView(url) => Ok(TimelinePage {
            posts: client.notification_view(url)?,
            ..TimelinePage::default()
        }),
    }
}

/// Builds one notifications page: every item keeps its actors and message,
/// while items with a target post also join the post feed the page actions and
/// pagination read.
fn notifications_page(items: Vec<NotificationItem>, cursor_bottom: Option<String>) -> TimelinePage {
    let mut posts = Vec::with_capacity(items.len());
    let mut notifications = Vec::with_capacity(items.len());
    for mut item in items {
        if let Some(post) = item.post.as_mut() {
            if post.social_context.is_none() {
                post.social_context = Some(notification_context(item.kind, &item.actor));
            }
            posts.push(post.clone());
        }
        notifications.push(item);
    }
    TimelinePage {
        posts,
        notifications,
        users: Vec::new(),
        lists: Vec::new(),
        cursor_top: None,
        cursor_bottom,
        prompt: None,
        relevance: None,
        relevance_after: 0,
    }
}

/// The social-context line X attaches above a notification's target post.
pub(crate) fn notification_context(kind: NotificationKind, actor: &User) -> String {
    let handle = format!("@{}", actor.screen_name);
    match kind {
        NotificationKind::Like => format!("{handle} liked your post"),
        NotificationKind::Repost => format!("{handle} reposted your post"),
        NotificationKind::Reply | NotificationKind::Mention => format!("{handle} replied to you"),
        NotificationKind::Follow => format!("{handle} followed you"),
        NotificationKind::Quote => format!("{handle} quoted your post"),
        NotificationKind::Other => format!("{handle} interacted with your post"),
        // System rows have no actor, so their context line is the notice itself.
        NotificationKind::Login => String::from("New login to your account"),
        NotificationKind::Security => String::from("Security alert"),
        NotificationKind::Premium => String::from("X Premium"),
        NotificationKind::NewPosts => format!("New posts from {handle}"),
        NotificationKind::Spaces => format!("{handle} started a Space"),
        NotificationKind::Milestone => format!("{handle} hit a milestone"),
        NotificationKind::ListAdded => format!("{handle} added you to a List"),
    }
}

#[cfg(test)]
mod tests {
    use super::notifications_page;
    use crate::data::{NotificationItem, NotificationKind, Post, User};

    fn item(id: &str, kind: NotificationKind, with_post: bool) -> NotificationItem {
        NotificationItem {
            id: id.to_owned(),
            kind,
            actor: User {
                screen_name: "xeng".to_owned(),
                ..User::default()
            },
            post: with_post.then(|| Post {
                id: id.to_owned(),
                ..Post::default()
            }),
            ..NotificationItem::default()
        }
    }

    #[test]
    fn notification_feed_keeps_every_item_and_only_postable_posts() {
        let page = notifications_page(
            vec![
                item("1", NotificationKind::Like, true),
                item("2", NotificationKind::Follow, false),
            ],
            Some("next".to_owned()),
        );
        assert_eq!(page.posts.len(), 1);
        assert_eq!(page.posts[0].id, "1");
        assert_eq!(
            page.posts[0].social_context.as_deref(),
            Some("@xeng liked your post")
        );
        assert_eq!(page.notifications.len(), 2);
        assert_eq!(page.notifications[1].kind, NotificationKind::Follow);
        assert_eq!(page.cursor_bottom.as_deref(), Some("next"));
    }
}
