//! Convert irregular X timeline, tweet, user, trend and notification payloads to app models.
use crate::data::models::{
    AccountAbout, BadgeCounts, Birthday, CardKind, Community, CommunityAbout, CommunityNote,
    CommunityRule, Conversation, DirectMessage, ExploreEntry, ExplorePlace, ExploreSettings,
    ExploreTimeline, FocusRect, LinkCard, List, ListChoice, ListsOverview, Media, MediaKind,
    MediaTag, MessageAttachment, NewsStory, NoteContributor, NotificationItem, NotificationKind,
    NotificationView, PagePrompt, Place, Poll, PollChoice, Post, PostFeedback, PostTranslation,
    PromptKind, ScheduledPost, ScoreCard, ScoreTeam, SearchSettings, TimelinePage, Trend,
    TrendFeedback, TrendingBanner, User, VideoVariant,
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, SecondsFormat, Utc};
use log::debug;
use serde_json::{Value, json};

fn at<'a>(v: &'a Value, p: &[&str]) -> Option<&'a Value> {
    p.iter().try_fold(v, |v, k| v.get(*k))
}
fn s<'a>(v: &'a Value, p: &[&str]) -> &'a str {
    at(v, p).and_then(Value::as_str).unwrap_or("")
}
fn n(v: &Value, p: &[&str]) -> i64 {
    at(v, p)
        .and_then(|value| {
            value
                .as_i64()
                .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
        })
        .unwrap_or(0)
}
fn text(v: &Value, p: &[&str]) -> Option<String> {
    at(v, p)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}
fn unescape(x: &str) -> String {
    x.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}
/// Replaces t.co links with their expanded targets and drops media and quote permalinks.
fn expand_links(body: &str, l: &Value) -> String {
    let mut out = body.to_owned();
    let list = |path: &[&str]| {
        at(l, path)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    for u in list(&["entities", "urls"]) {
        let short = s(&u, &["url"]);
        let long = s(&u, &["expanded_url"]);
        let media_link = long.contains("/photo/") || long.contains("/video/");
        if !short.is_empty() && !long.is_empty() {
            out = out.replace(short, if media_link { "" } else { long });
        }
    }
    let quote_link = s(l, &["quoted_status_permalink", "url"]).to_owned();
    let media = list(&["entities", "media"]);
    let drops = media
        .iter()
        .map(|m| s(m, &["url"]).to_owned())
        .chain([quote_link]);
    for short in drops.filter(|x| !x.is_empty()) {
        out = out.replace(&short, "");
    }
    out.trim_end().to_owned()
}
/// The verified badge's card: x-web's own reason sentence (with the help page
/// its "Learn more" opens) and the date it was granted. The affiliate shape
/// ships a negative sentinel for the date, which means "don't show".
fn verification(v: &Value, u: &mut User) {
    u.verification_reason = text(v, &["verification_info", "reason", "description", "text"]);
    u.verified_since = text(v, &["verification_info", "verified_since_msec"])
        .and_then(|raw| raw.trim().parse::<i64>().ok())
        .filter(|msec| *msec > 0);
    u.verification_learn_more = at(
        v,
        &["verification_info", "reason", "description", "entities"],
    )
    .and_then(Value::as_array)
    .and_then(|entities| {
        entities.iter().find_map(|entity| {
            let url = text(entity, &["ref", "url"])?;
            url.contains("help").then_some(url)
        })
    });
}

/// Whether a user payload is X's unavailable result for a suspended account
/// (`__typename` `UserUnavailable`, or a reason/message that says suspended).
fn is_suspended(v: &Value) -> bool {
    if s(v, &["__typename"]) == "UserUnavailable" {
        return true;
    }
    [s(v, &["reason"]), s(v, &["message"])]
        .iter()
        .any(|text| text.to_ascii_lowercase().contains("suspend"))
}

/// Parses the current and legacy user object shapes.
#[expect(
    clippy::field_reassign_with_default,
    reason = "user fields are selected conditionally between schema variants"
)]
pub fn user(v: &Value) -> User {
    // A suspended account answers with X's unavailable result rather than a
    // user: the profile has a page of its own for that.
    if is_suspended(v) {
        let mut user = User::default();
        user.id = text(v, &["rest_id"]).unwrap_or_default();
        user.suspended = true;
        return user;
    }
    let l = v.get("legacy").unwrap_or(v);
    let core = v.get("core").unwrap_or(&Value::Null);
    let pick = |a: &[&str], b: &[&str]| if s(v, a).is_empty() { s(l, b) } else { s(v, a) };
    let mut u = User::default();
    u.id = text(v, &["rest_id"])
        .or_else(|| text(l, &["id_str"]))
        .unwrap_or_default();
    u.name = if s(core, &["name"]).is_empty() {
        s(l, &["name"])
    } else {
        s(core, &["name"])
    }
    .into();
    u.screen_name = if s(core, &["screen_name"]).is_empty() {
        s(l, &["screen_name"])
    } else {
        s(core, &["screen_name"])
    }
    .into();
    u.avatar_url =
        pick(&["avatar", "image_url"], &["profile_image_url_https"]).replace("_normal", "_400x400");
    // Nov-2026 responses carry the profile in named sub-objects (banner,
    // profile_bio, location, website, relationship_counts, tweet_counts) and
    // have dropped the legacy bag the fixtures still use, so read both.
    u.banner_url = text(v, &["banner", "image_url"])
        .or_else(|| text(l, &["profile_banner_url"]))
        .map(|url| banner_url(&url));
    u.bio = text(v, &["profile_bio", "description"])
        .or_else(|| text(l, &["description"]))
        .map(|bio| {
            let entities = at(v, &["profile_bio", "entities", "description"])
                .or_else(|| at(l, &["entities", "description"]));
            match entities {
                Some(entities) => expand_bio_links(&bio, entities),
                None => bio,
            }
        });
    u.location = text(v, &["location", "location"]).or_else(|| text(l, &["location"]));
    // The website travels as the t.co short link; the entity carries the real
    // target, which is what x-web prints and what the edit form starts from.
    let website = at(v, &["profile_bio", "entities", "url", "urls"])
        .and_then(Value::as_array)
        .and_then(|urls| urls.first());
    u.url = website
        .and_then(|entry| text(entry, &["expanded_url"]))
        .or_else(|| text(v, &["website", "url"]))
        .or_else(|| text(l, &["url"]));
    u.url_display = website.and_then(|entry| text(entry, &["display_url"]));
    account_flags(v, l, &mut u);
    let counts = |primary: i64, fallback: i64| if primary > 0 { primary } else { fallback };
    u.posts_count = counts(n(v, &["tweet_counts", "tweets"]), n(l, &["statuses_count"]));
    // The Highlights tab is drawn only when the account highlighted something;
    // X ships the number as a string ("0" or "3") in highlights_info.
    u.highlights_count = n(v, &["highlights_info", "highlighted_tweets"]);
    verification(v, &mut u);
    // The media tab's subtitle names this tally ("11 photos & videos").
    u.media_count = n(v, &["tweet_counts", "media_tweets"]);
    u.pinned_tweet_id = pinned_tweet_id(v, l);
    identity_extras(v, &mut u);
    u.followers_count = counts(
        n(v, &["relationship_counts", "followers"]),
        n(l, &["followers_count"]),
    );
    u.following_count = counts(
        n(v, &["relationship_counts", "following"]),
        n(l, &["friends_count"]),
    );
    u.joined = text(v, &["core", "created_at"]).or_else(|| text(l, &["created_at"]));
    // The follow relationship decides the Follow/Following pill: the current
    // schema puts it in relationship_perspectives, the legacy bag keeps
    // following/followed_by next to the profile fields.
    let perspective = |key: &str| {
        at(v, &["relationship_perspectives", key])
            .and_then(Value::as_bool)
            .or_else(|| l[key].as_bool())
    };
    u.following = perspective("following").unwrap_or(false);
    u.followed_by = perspective("followed_by").unwrap_or(false);
    // The viewer's own moderation edges: x-web names the menu rows from them.
    u.muting = perspective("muting").unwrap_or(false);
    u.blocking = perspective("blocking").unwrap_or(false);
    u.blocked_by = perspective("blocked_by").unwrap_or(false);
    u
}
/// The account's verification and privacy flags, read from either schema:
/// the current one nests them under `verification` and `privacy`.
fn account_flags(current: &Value, legacy: &Value, user: &mut User) {
    user.verified = current
        .pointer("/verification/verified")
        .and_then(Value::as_bool)
        .or_else(|| legacy["verified"].as_bool())
        .unwrap_or(false);
    user.is_blue = current["is_blue_verified"]
        .as_bool()
        .or_else(|| legacy["is_blue_verified"].as_bool())
        .unwrap_or(false);
    user.verified_type = text(current, &["verification", "verified_type"]);
    user.protected = current
        .pointer("/privacy/protected")
        .and_then(Value::as_bool)
        .or_else(|| legacy["protected"].as_bool())
        .unwrap_or(false);
}

/// The extras x-web draws beside an account's name: the affiliate badge image
/// and whether the account sells subscriptions.
///
/// Subscriptions count as enabled when the account lists subscription
/// products or carries the super-follow eligibility flag.
fn identity_extras(current: &Value, user: &mut User) {
    user.affiliate_badge_url = text(
        current,
        &["affiliates_highlighted_label", "label", "badge", "url"],
    );
    // A professional account names its category first in the meta row.
    user.professional_category = at(current, &["professional", "category"])
        .and_then(Value::as_array)
        .and_then(|categories| categories.first())
        .and_then(|category| text(category, &["name"]));
    // x-web offers "Translate bio" when the bio's language differs from the
    // viewer's; the payload marks it with is_profile_translatable.
    user.translatable_bio = current
        .get("is_profile_translatable")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    // The Subscribe pill follows x-web: an account that sells subscriptions and
    // has not hidden them from its profile. @elonmusk carries a subscription
    // count and `super_follow_eligible`, but sets
    // `has_hidden_subscriptions_on_profile`, and x-web draws no pill for him.
    let subscriptions = n(current, &["creator_subscriptions_count"]);
    let hidden = current
        .get("has_hidden_subscriptions_on_profile")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    user.has_subscriptions = subscriptions > 0;
    user.subscriptions_enabled = subscriptions > 0 && !hidden;
    // A business account lists its affiliates; x-web prints the tally in the
    // profile's count row. X only returns it when the request asks for the
    // auxiliary user labels (see XClient::user_by_screen_name).
    user.affiliates_count = n(current, &["business_account", "affiliates_count"]);
    // x-web labels a parody, commentary or fan account under its name; the
    // payload sends "None" when there is no label.
    user.fan_label = text(current, &["parody_commentary_fan_label"])
        .filter(|label| !label.is_empty() && label != "None");
    user.birthday = birthday(current);
    user.birthday_public = at(current, &["legacy_extended_profile", "birthdate"])
        .is_some_and(|birthdate| s(birthdate, &["visibility"]).eq_ignore_ascii_case("Public"));
}

/// The account's birth date as the payload carries it.
///
/// X sends it under `legacy_extended_profile.birthdate` with two visibilities
/// (`visibility` for the month and day, `year_visibility` for the year); the
/// values are kept whatever they are, because the edit sheet shows the account
/// its own date. The profile header gates on `birthday_public` separately.
fn birthday(current: &Value) -> Option<Birthday> {
    let birthdate = at(current, &["legacy_extended_profile", "birthdate"])?;
    let month = u8::try_from(n(birthdate, &["month"])).ok();
    let day = u8::try_from(n(birthdate, &["day"])).ok();
    let month_day = match (month, day) {
        (Some(month), Some(day)) if (1..=12).contains(&month) && (1..=31).contains(&day) => {
            Some((month, day))
        }
        _ => None,
    };
    let year = u16::try_from(n(birthdate, &["year"]))
        .ok()
        .filter(|year| *year > 0);
    let birthday = Birthday {
        month_day,
        year,
        ..Birthday::default()
    };
    (birthday.month_day.is_some() || birthday.year.is_some()).then_some(birthday)
}

/// The account's pinned post, which both user shapes carry as an id list:
/// the current schema under `pinned_items`, the legacy bag as
/// `pinned_tweet_ids_str`.
fn pinned_tweet_id(current: &Value, legacy: &Value) -> Option<String> {
    first_id(current, &["pinned_items"])
        .or_else(|| first_id(legacy, &["pinned_tweet_ids_str"]))
        .or_else(|| first_id(current, &["pinned_tweet_ids_str"]))
}

/// The first id of a pinned-post list, whichever of X's two shapes it uses.
///
/// `pinned_items` wraps them in `tweet_ids_str`, the legacy bag is the bare
/// array of ids.
fn first_id(source: &Value, path: &[&str]) -> Option<String> {
    let ids = at(source, &[*path.last()?])
        .and_then(|items| items.get("tweet_ids_str"))
        .or_else(|| at(source, path))?;
    ids.as_array()
        .and_then(|ids| ids.first())
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

/// Replaces the t.co links in a bio with the targets x-web prints.
///
/// X appends the profile's website link to the description as a trailing
/// t.co URL after a blank line, and prints its target there too; only the
/// scheme collapse differs (x-web hides "https://" visually, which the
/// linkifier here needs to recognise a URL at all).
fn expand_bio_links(bio: &str, entities: &Value) -> String {
    let mut out = bio.to_owned();
    for entry in entities
        .get("urls")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let short = s(entry, &["url"]);
        let expanded = s(entry, &["expanded_url"]);
        if !short.is_empty() && !expanded.is_empty() {
            out = out.replace(short, expanded);
        }
    }
    out
}

/// The banner image at the size x-web requests; API banner URLs carry no
/// variant suffix, so the dimensions are appended to the base path.
fn banner_url(url: &str) -> String {
    if url.contains("/profile_banners/") && !url.ends_with("1500x500") {
        format!("{url}/1500x500")
    } else {
        url.to_owned()
    }
}

/// The label X prints for a post it cannot show, when the payload says so:
/// a tombstone ("This post is unavailable"), a withheld post, or a media
/// withheld notice.
fn unavailable_label(v: &Value) -> Option<String> {
    let mut node = v;
    for _ in 0..4 {
        let typename = s(node, &["__typename"]);
        if typename.contains("Tombstone") || typename.contains("Unavailable") {
            return Some(
                text(node, &["tombstone", "text", "text"])
                    .or_else(|| text(node, &["tombstone", "text"]))
                    .filter(|label| !label.is_empty())
                    .unwrap_or_else(|| String::from("This post is unavailable")),
            );
        }
        let legacy = node.get("legacy").unwrap_or(&Value::Null);
        if legacy
            .get("withheld_in_countries")
            .and_then(Value::as_array)
            .is_some_and(|countries| !countries.is_empty())
        {
            // x-web prints one wording for a withheld post, whether the
            // scope names the status or the account.
            return Some(String::from("This post is unavailable"));
        }
        if legacy
            .get("withheld_copyright")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return Some(String::from("This media is unavailable"));
        }
        node = match node.get("result").or_else(|| node.get("tweet")) {
            Some(next) => next,
            None => break,
        };
    }
    None
}

/// A placeholder post for a result X refuses to serve, carrying the label to
/// print where the post would have been.
fn unavailable_post(v: &Value) -> Option<Post> {
    let label = unavailable_label(v)?;
    let id = text(v, &["rest_id"])
        .or_else(|| text(v, &["result", "rest_id"]))
        .unwrap_or_default();
    Some(Post {
        id,
        unavailable: Some(label),
        ..Post::default()
    })
}

/// Tombstones carry no `rest_id`, but a row still needs a stable element id;
/// the entry id is unique within the page, so it stands in.
fn give_unavailable_id(post: &mut Post, entry: &Value) {
    if post.unavailable.is_some() && post.id.is_empty() {
        let entry_id = s(entry, &["entryId"]);
        post.id = if entry_id.is_empty() {
            String::from("unavailable")
        } else {
            entry_id.to_owned()
        };
    }
}

fn unwrap_tweet(v: &Value) -> Option<&Value> {
    let mut t = v;
    for _ in 0..4 {
        if t.get("__typename").and_then(Value::as_str) == Some("TweetWithVisibilityResults") {
            t = t.get("tweet")?;
            continue;
        }
        if t.get("__typename")
            .and_then(Value::as_str)
            .is_some_and(|s| s.contains("Tombstone"))
        {
            return None;
        }
        if let Some(x) = t.get("result") {
            t = x;
            continue;
        }
        if let Some(x) = t.get("tweet") {
            t = x;
            continue;
        }
        break;
    }
    if t.is_null()
        || t.get("__typename")
            .and_then(Value::as_str)
            .is_some_and(|s| s.contains("Tombstone"))
    {
        None
    } else {
        Some(t)
    }
}
/// Parses a tweet result, skipping missing and tombstoned results.
/// Whether the tweet is flagged possibly-sensitive, on the result or its
/// legacy body.
fn possibly_sensitive(r: &Value, l: &Value) -> bool {
    l.get("possibly_sensitive")
        .and_then(Value::as_bool)
        .or_else(|| r.get("possibly_sensitive").and_then(Value::as_bool))
        .unwrap_or(false)
}

/// X may serialize reply recipients before its declared visible text. Only
/// drop the hidden ASCII mention prefix; do not guess from the author's name.
fn legacy_post_body(legacy: &Value) -> String {
    let body = text(legacy, &["full_text"])
        .or_else(|| text(legacy, &["text"]))
        .unwrap_or_default();
    if (legacy["in_reply_to_status_id_str"].is_string()
        || legacy["in_reply_to_screen_name"].is_string())
        && let Some(start) = legacy["display_text_range"][0]
            .as_u64()
            .and_then(|start| usize::try_from(start).ok())
        && let Some(prefix) = body.get(..start)
        && prefix.trim_start().starts_with('@')
        && prefix
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_whitespace)
        && prefix.split_ascii_whitespace().all(|word| {
            word.strip_prefix('@').is_some_and(|handle| {
                !handle.is_empty()
                    && handle
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            })
        })
    {
        return body.get(start..).unwrap_or_default().to_owned();
    }
    body
}
#[expect(
    clippy::field_reassign_with_default,
    reason = "mapping independent optional tweet fields in one pass keeps parsing atomic"
)]
pub fn post(v: &Value) -> Option<Post> {
    if let Some(placeholder) = unavailable_post(v) {
        return Some(placeholder);
    }
    let r = unwrap_tweet(v)?;
    let l = r.get("legacy").unwrap_or(r);
    let mut p = Post::default();
    p.id = text(r, &["rest_id"])
        .or_else(|| text(l, &["id_str"]))
        .unwrap_or_default();
    let ur = at(r, &["core", "user_results", "result"])
        .or_else(|| at(r, &["user_results", "result"]))
        .or_else(|| at(r, &["author_results", "result"]));
    if let Some(u) = ur {
        p.author = user(u);
    }
    let note = text(l, &["note_tweet", "note_tweet_results", "result", "text"])
        .or_else(|| text(r, &["note_tweet", "note_tweet_results", "result", "text"]));
    let mut body = note.unwrap_or_else(|| legacy_post_body(l));
    body = unescape(&body);
    body = expand_links(&body, l);
    p.text = body;
    s(l, &["created_at"]).clone_into(&mut p.created_at);
    p.lang = text(l, &["lang"]);
    p.translatable = r.get("translatable").and_then(Value::as_bool);
    p.translation = translation(r);
    p.sensitive = possibly_sensitive(r, l);
    p.conversation_id = text(l, &["conversation_id_str"]);
    p.place = post_place(r, l);
    p.metrics.likes = n(l, &["favorite_count"]);
    p.metrics.reposts = n(l, &["retweet_count"]);
    p.metrics.replies = n(l, &["reply_count"]);
    p.metrics.quotes = n(l, &["quote_count"]);
    p.metrics.bookmarks = n(l, &["bookmark_count"]);
    p.metrics.views = n(r, &["views", "count"]);
    // x-web renders an edited post from `edit_control.edit_tweet_ids`: the
    // last id is the newest version, and a post whose id is not the last is
    // shown with "There's a new version of this post".
    parse_edit(
        &mut p,
        r.get("edit_control").or_else(|| l.get("edit_control")),
    );
    p.edit_reply_to = text(l, &["in_reply_to_status_id_str"]);
    p.edit_attachment_url = text(l, &["quoted_status_permalink", "expanded"]);
    p.liked = l["favorited"].as_bool().unwrap_or(false);
    p.reposted = l["retweeted"].as_bool().unwrap_or(false);
    p.bookmarked = l["bookmarked"].as_bool().unwrap_or(false);
    p.is_pinned = l["pinned_tweet_ids_str"]
        .as_array()
        .is_some_and(|x| !x.is_empty());
    p.replying_to = text(l, &["in_reply_to_screen_name"]);
    let author_result =
        at(r, &["core", "user_results", "result"]).or_else(|| at(r, &["user_results", "result"]));
    p.followed_by_author = author_result
        .and_then(|x| x["relationship_perspectives"]["following"].as_bool())
        .unwrap_or(false);
    let retweet = l
        .get("retweeted_status_result")
        .or_else(|| l.get("retweeted_status"));
    if let Some(rt) = retweet
        && let Some(mut inner) = post(rt)
    {
        inner.reposted_by = Some(p.author.clone());
        p = inner;
    }
    if let Some(q) = r
        .get("quoted_status_result")
        .or_else(|| l.get("quoted_status_result"))
        && let Some(qp) = post(q)
        && (!qp.id.is_empty() || qp.unavailable.is_some())
    {
        if p.edit_attachment_url.is_none() && !qp.id.is_empty() {
            p.edit_attachment_url = Some(format!("https://x.com/i/status/{}", qp.id));
        }
        p.quoted = Some(Box::new(qp));
    }
    parse_extras(&mut p, r, l, v);
    Some(p)
}
fn post_place(result: &Value, legacy: &Value) -> Option<Place> {
    [
        result.get("place"),
        legacy.get("place"),
        result.pointer("/geo/place"),
        legacy.pointer("/geo/place"),
    ]
    .into_iter()
    .flatten()
    .find_map(|place| {
        let name = s(place, &["name"]);
        let full_name = s(place, &["full_name"]);
        (!name.is_empty() || !full_name.is_empty()).then(|| Place {
            id: s(place, &["id"]).to_owned(),
            name: name.to_owned(),
            full_name: full_name.to_owned(),
            kind: s(place, &["place_type"]).to_owned(),
            country: s(place, &["country"]).to_owned(),
            ..Place::default()
        })
    })
}

/// A post's edit history and window, from its `edit_control` block.
///
/// The composer's Edit row reads the same block: x-web offers it only while
/// `is_edit_eligible` holds and `editable_until_msecs` is ahead.
fn parse_edit(p: &mut Post, control: Option<&Value>) {
    let control = control.map(|control| {
        control
            .get("initial")
            .or_else(|| control.pointer("/edit/edit_control_initial"))
            .unwrap_or(control)
    });
    let ids = control.and_then(|control| control["edit_tweet_ids"].as_array());
    let latest = ids
        .and_then(|ids| ids.last())
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty());
    p.edited = ids.is_some_and(|ids| ids.len() > 1 || latest.is_some_and(|id| id != p.id));
    p.stale_edit = latest.is_some_and(|latest| !p.id.is_empty() && latest != p.id);
    p.latest_version = latest.filter(|_| p.edited).map(str::to_owned);
    p.edit_eligible = control
        .and_then(|control| control.get("is_edit_eligible"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    p.editable_until_msecs = seconds_number(control, "editable_until_msecs");
    p.edits_remaining =
        u32::try_from(seconds_number(control, "edits_remaining")).unwrap_or(u32::MAX);
}

/// One of `edit_control`'s numbers, which X sends as a string or a number.
fn seconds_number(control: Option<&Value>, field: &str) -> u64 {
    control
        .and_then(|control| control.get(field))
        .and_then(|value| {
            value
                .as_u64()
                .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
        })
        .unwrap_or_default()
}
/// The optional side content a post carries: media, link card, poll, note,
/// reply limit and social context.
fn parse_extras(p: &mut Post, r: &Value, l: &Value, v: &Value) {
    let entities = l.get("extended_entities").or_else(|| l.get("entities"));
    if let Some(items) = entities
        .and_then(|x| x.get("media"))
        .and_then(Value::as_array)
    {
        p.edit_media_ids = items
            .iter()
            .filter_map(|item| text(item, &["id_str"]))
            .collect();
    }
    p.edit_card_uri = text(r, &["card", "rest_id"]).filter(|uri| uri.starts_with("card://"));
    if let Some(media) = entities
        .and_then(|x| x.get("media"))
        .and_then(Value::as_array)
    {
        p.media
            .extend(media.iter().map(|m| media_item(m, MediaKind::Photo)));
    }
    let card = parse_card(r.get("card").unwrap_or(&Value::Null));
    p.card = card.link;
    p.poll = card.poll;
    p.note = parse_community_note(r);
    p.reply_limit = parse_reply_limit(r, l);
    p.social_context =
        text(v, &["socialContext", "text"]).or_else(|| text(v, &["social_context", "text"]));
}

/// Read the post's reply audience ("Who can reply") when it restricted
/// replies.
///
/// X sends `conversation_control.conversation_control_type` on the tweet
/// result; a public post has no control, so the line is absent.
fn parse_reply_limit(r: &Value, l: &Value) -> Option<String> {
    let control = r
        .get("conversation_control")
        .or_else(|| r.get("tweet").and_then(|t| t.get("conversation_control")))
        .or_else(|| l.get("conversation_control"))?;
    let kind = text(control, &["conversation_control_type"])?;
    let label = match kind.as_str() {
        "Followers" => "Only people you follow can reply",
        "MyNetwork" => "Only accounts you follow can reply",
        "Verified" => "Only verified users can reply",
        "Community" => "Only members of this community can reply",
        "ByInvitation" => "Only invited users can reply",
        "Subscribers" => "Only subscribers can reply",
        _ => return None,
    };
    Some(label.to_owned())
}

/// Read X's Community Note pivot ("Readers added context") when a post has
/// one.
///
/// The payload keeps the heading in `birdwatch_pivot.callout.title` (older
/// payloads only carry `subtitle.text`) and the note in
/// `note.summary.text`; a pivot without a note body draws nothing.
fn parse_community_note(r: &Value) -> Option<CommunityNote> {
    let pivot = r.get("birdwatch_pivot")?;
    let body = text(pivot, &["note", "summary", "text"])
        .or_else(|| text(pivot, &["note", "summary", "text", "text"]))
        .filter(|body| !body.trim().is_empty())?;
    let title = text(pivot, &["callout", "title"])
        .or_else(|| text(pivot, &["subtitle", "text"]))
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| String::from("Readers added context"));
    let note = pivot.get("note").unwrap_or(&Value::Null);
    Some(CommunityNote {
        title,
        body: body.trim().to_owned(),
        id: text(note, &["rest_id"]).unwrap_or_default(),
        rating_status: text(note, &["rating_status"]).filter(|status| !status.is_empty()),
        helpful_tags: string_list(note, &["helpful_tags"]),
        not_helpful_tags: string_list(note, &["not_helpful_tags"]),
        helpful_count: n(note, &["helpful_count"]),
        not_helpful_count: n(note, &["not_helpful_count"]),
        misleading: text(note, &["classification"]).as_deref() == Some("Misleading"),
    })
}

/// A JSON array of strings, empty when the payload has none.
fn string_list(v: &Value, path: &[&str]) -> Vec<String> {
    at(v, path)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Reads an already-rated note from `BirdwatchCreateRating`'s answer
/// (`birdwatchnote_rate_v3`): the rating status it stored, or the error code
/// X sends when the reader may not rate.
pub fn note_rating_response(v: &Value) -> Result<String, String> {
    let rated = at(v, &["data", "birdwatchnote_rate_v3"])
        .or_else(|| at(v, &["birdwatchnote_rate_v3"]))
        .unwrap_or(&Value::Null);
    if s(rated, &["type"]) == "BirdwatchError" {
        let code = text(rated, &["error_code"]).unwrap_or_default();
        let reason = text(rated, &["reason"]).unwrap_or_default();
        return Err(if reason.is_empty() { code } else { reason });
    }
    Ok(text(rated, &["rating_status"]).unwrap_or_default())
}

/// Reads the viewer's Community Notes enrollment from
/// `BirdwatchFetchAuthenticatedUserProfile`: only an enrolled contributor is
/// offered the rating buttons.
pub fn note_contributor(v: &Value) -> NoteContributor {
    let profile = at(v, &["data", "viewer", "user_results", "result"])
        .or_else(|| at(v, &["viewer", "user_results", "result"]))
        .or_else(|| at(v, &["data", "viewer"]))
        .unwrap_or(&Value::Null);
    let birdwatch = profile.get("birdwatch_profile").unwrap_or(profile);
    let enrollment = text(birdwatch, &["enrollment_status"])
        .or_else(|| text(birdwatch, &["enrollment", "status"]))
        .unwrap_or_default();
    NoteContributor { enrollment }
}

/// A tweet's card payload, split into the link preview x-web draws and the
/// poll it may carry instead.
#[derive(Debug, Default)]
struct CardData {
    link: Option<LinkCard>,
    poll: Option<Poll>,
}

/// Read the card name: x-web writes it at the top level and repeats it in
/// `legacy.name` and in the `card_name` binding.
fn card_name(v: &Value) -> String {
    let name = s(v, &["name"]);
    if !name.is_empty() {
        return name.to_owned();
    }
    let legacy = s(v, &["legacy", "name"]);
    if !legacy.is_empty() {
        return legacy.to_owned();
    }
    at(v, &["legacy", "binding_values"])
        .and_then(Value::as_array)
        .and_then(|vals| {
            vals.iter()
                .find(|value| s(value, &["key"]) == "card_name")
                .and_then(|value| at(value, &["value", "string_value"]))
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_default()
}

/// Read one binding value as a string, the way every card field arrives.
fn binding<'a>(vals: &'a [Value], key: &str) -> Option<&'a str> {
    vals.iter()
        .find(|value| s(value, &["key"]) == key)
        .and_then(|value| at(value, &["value", "string_value"]))
        .and_then(Value::as_str)
}

/// Parse a tweet's card into a link preview or a poll.
///
/// x-web serves link previews as `summary` (thumbnail beside the text) and
/// `summary_large_image` (full-width cover with a domain badge), and polls as
/// `poll2choice_text_only` through `poll4choice_text_only`. Other card kinds
/// (players, amplified links) have no layout here yet.
fn parse_card(v: &Value) -> CardData {
    let name = card_name(v);
    let Some(vals) = at(v, &["legacy", "binding_values"]).and_then(Value::as_array) else {
        return CardData::default();
    };
    if name.starts_with("poll") {
        return CardData {
            poll: Some(parse_poll(&name, vals, v)),
            link: None,
        };
    }
    if !name.contains("summary") {
        return CardData::default();
    }
    let Some(url) = binding(vals, "card_url").or_else(|| binding(vals, "card_uri")) else {
        return CardData::default();
    };
    let image = image_binding(vals);
    let image_url = image.map(|(url, _, _)| url.to_owned());
    CardData {
        poll: None,
        link: Some(LinkCard {
            kind: if name.contains("large") {
                CardKind::Large
            } else {
                CardKind::Small
            },
            name,
            url: url.to_owned(),
            domain: binding(vals, "domain").unwrap_or_default().to_owned(),
            title: binding(vals, "title")
                .or_else(|| binding(vals, "title_text"))
                .unwrap_or_default()
                .to_owned(),
            description: binding(vals, "description")
                .or_else(|| binding(vals, "description_text"))
                .map(str::to_owned),
            image_url,
            image_aspect: image.and_then(|(_, width, height)| {
                (width > 0 && height > 0).then(|| (width as f32) / (height as f32))
            }),
        }),
    }
}

/// The card image binding: its URL and the pixel size x-web sizes the cover
/// from. The value is an `image_value` for artwork and a string for older
/// bindings, so both are read.
fn image_binding(vals: &[Value]) -> Option<(&str, u32, u32)> {
    for key in [
        "thumbnail_image_original",
        "thumbnail_image",
        "summary_photo_image_original",
        "summary_photo_image_large",
    ] {
        let Some(value) = vals
            .iter()
            .find(|value| s(value, &["key"]) == key)
            .and_then(|value| at(value, &["value"]))
        else {
            continue;
        };
        if let Some(url) = at(value, &["image_value", "url"]).and_then(Value::as_str) {
            let width = at(value, &["image_value", "width"])
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .try_into()
                .unwrap_or(u32::MAX);
            let height = at(value, &["image_value", "height"])
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .try_into()
                .unwrap_or(u32::MAX);
            return Some((url, width, height));
        }
        if let Some(url) = at(value, &["string_value"]).and_then(Value::as_str) {
            return Some((url, 0, 0));
        }
    }
    None
}

/// Parse a poll card's choices and deadline.
///
/// The card name carries the choice count (`poll2choice_text_only`), and each
/// choice arrives as `choiceN_label` beside `choiceN_count`; a ballot with no
/// labels is dropped rather than shown empty.
/// The bindings' `card_uri` binding is gone from live payloads (1 Dec 2026):
/// the card wrapper's `rest_id` is the entity id the vote posts against
/// (`card://<snowflake>`) and `legacy.url` repeats it, so both are read with
/// the binding as the fallback for the vote answer's own card shape.
fn parse_poll(name: &str, vals: &[Value], card: &Value) -> Poll {
    let declared = name
        .strip_prefix("poll")
        .and_then(|rest| rest.chars().next())
        .and_then(|digit| digit.to_digit(10))
        .unwrap_or(4)
        .clamp(2, 4) as usize;
    let mut choices = Vec::with_capacity(declared);
    for index in 1..=declared {
        let Some(label) = binding(vals, &format!("choice{index}_label")) else {
            continue;
        };
        let count = binding(vals, &format!("choice{index}_count"))
            .and_then(|count| count.parse::<i64>().ok())
            .unwrap_or(0);
        choices.push(PollChoice {
            label: label.to_owned(),
            count,
        });
    }
    let card_uri = [s(card, &["rest_id"]), s(card, &["legacy", "url"])]
        .into_iter()
        .find(|uri| uri.starts_with("card://"))
        .or_else(|| binding(vals, "card_uri"))
        .unwrap_or_default()
        .to_owned();
    let selected = binding(vals, "selected_choice")
        .and_then(|choice| choice.parse::<usize>().ok())
        .filter(|choice| *choice > 0)
        .map(|choice| choice - 1);
    let vote_path = binding(vals, "api")
        .map(|api| api.trim_start_matches("capi://").to_owned())
        .filter(|path| !path.is_empty())
        .unwrap_or_else(|| String::from("passthrough/1"));
    let votes = choices.iter().map(|choice| choice.count).sum();
    Poll {
        choices,
        votes,
        ends_at: binding(vals, "end_datetime_utc").map(str::to_owned),
        final_results: binding(vals, "counts_are_final") == Some("true"),
        card_uri,
        card_name: name.to_owned(),
        selected,
        vote_path,
    }
}

/// The updated poll card a vote answers with.
///
/// The card API returns the same card entity the tweet carried, so the
/// choices, counts and `selected_choice` are read exactly like the tweet's
/// own card.
pub fn poll_vote(v: &Value) -> Option<Poll> {
    let card = v.get("card")?;
    let bindings = card.get("binding_values")?;
    if let Some(vals) = bindings.as_array() {
        let name = card
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("poll2choice_text_only");
        let poll = parse_poll(name, vals, card);
        return (!poll.choices.is_empty()).then_some(poll);
    }
    // The live answer keys its bindings by name instead (x-web's own card
    // schema, 1 Dec 2026); a card with neither shape carries no poll.
    let poll = poll_from_object_bindings(card, bindings);
    (!poll.choices.is_empty()).then_some(poll)
}

/// The card API's answer shape: `binding_values` is an object keyed by
/// binding name, each entry carrying `string_value` or `boolean_value`,
/// unlike the timeline card's array of `key`/`value` entries.
fn poll_from_object_bindings(card: &Value, bindings: &Value) -> Poll {
    let string = |key: &str| {
        bindings
            .get(key)
            .and_then(|binding| binding.get("string_value"))
            .and_then(Value::as_str)
    };
    let mut choices = Vec::new();
    for index in 1..=4 {
        let Some(label) = string(&format!("choice{index}_label")) else {
            continue;
        };
        let count = string(&format!("choice{index}_count"))
            .and_then(|count| count.parse::<i64>().ok())
            .unwrap_or(0);
        choices.push(PollChoice {
            label: label.to_owned(),
            count,
        });
    }
    let card_uri = [s(card, &["rest_id"]), s(card, &["legacy", "url"])]
        .into_iter()
        .find(|uri| uri.starts_with("card://"))
        .or_else(|| string("card_uri"))
        .unwrap_or_default()
        .to_owned();
    let vote_path = string("api")
        .map(|api| api.trim_start_matches("capi://").to_owned())
        .filter(|path| !path.is_empty())
        .unwrap_or_else(|| String::from("passthrough/1"));
    Poll {
        votes: choices.iter().map(|choice| choice.count).sum(),
        final_results: bindings
            .get("counts_are_final")
            .and_then(|binding| binding.get("boolean_value"))
            .and_then(Value::as_bool)
            .unwrap_or_default(),
        card_uri,
        selected: string("selected_choice")
            .and_then(|choice| choice.parse::<usize>().ok())
            .filter(|choice| *choice > 0)
            .map(|choice| choice - 1),
        ends_at: string("end_datetime_utc").map(str::to_owned),
        card_name: if s(card, &["name"]).is_empty() {
            String::from("poll2choice_text_only")
        } else {
            s(card, &["name"]).to_owned()
        },
        vote_path,
        choices,
    }
}

/// X's crop hint for a photo: the first `original_info.focus_rects` entry,
/// when it describes a usable region of the image.
fn focus_rect(m: &Value) -> Option<FocusRect> {
    let rect = at(m, &["original_info", "focus_rects"])
        .and_then(Value::as_array)
        .and_then(|rects| rects.first())?;
    let focus = FocusRect {
        x: fraction(rect, "x").unwrap_or(0.0),
        y: fraction(rect, "y").unwrap_or(0.0),
        width: fraction(rect, "w").unwrap_or(0.0),
        height: fraction(rect, "h").unwrap_or(0.0),
    };
    focus.is_usable().then_some(focus)
}

/// One 0..1 coordinate of a focus rect, narrowed without a lossy cast.
fn fraction(rect: &Value, key: &str) -> Option<f32> {
    let value = rect.get(key).and_then(Value::as_f64)?;
    (value.is_finite() && (0.0..=1.0).contains(&value))
        .then(|| (value * 1000.0).round() / 1000.0)
        .map(|value| value.to_string().parse().unwrap_or(0.0))
}

/// The post's Grok translation, when the payload carries an available one.
///
/// The timeline and `TweetDetail` responses inline it as
/// `grok_translated_post_with_availability`: `is_available` gates it and
/// `data` holds the text and both languages, so "Translate post" is a local
/// reveal rather than another request.
fn translation(r: &Value) -> Option<PostTranslation> {
    let block = at(r, &["grok_translated_post_with_availability"])?;
    if block.get("is_available").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let data = at(block, &["data"])?;
    let translated = text(data, &["translation"])?;
    if translated.trim().is_empty() {
        return None;
    }
    Some(PostTranslation {
        text: translated,
        source_language: text(data, &["source_language"]).unwrap_or_default(),
        destination_language: text(data, &["destination_language"]).unwrap_or_default(),
        translator: String::from("Grok"),
    })
}

/// One media entry as the app draws it: the kind from the payload (or from the
/// attachment that carried it), the best playable variant for video, and the
/// poster's dimensions.
fn media_item(m: &Value, fallback: MediaKind) -> Media {
    let kind = match s(m, &["type"]) {
        "video" => MediaKind::Video,
        "animated_gif" => MediaKind::Gif,
        "photo" => MediaKind::Photo,
        _ => fallback,
    };
    let variants: Vec<VideoVariant> = at(m, &["video_info", "variants"])
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let content_type = text(v, &["content_type"])?;
            if content_type != "video/mp4" && content_type != "application/x-mpegURL" {
                return None;
            }
            Some(VideoVariant {
                url: text(v, &["url"])?,
                content_type,
                bitrate: v["bitrate"].as_u64().and_then(|rate| rate.try_into().ok()),
            })
        })
        .collect();
    let best = variants
        .iter()
        .find(|variant| variant.content_type == "application/x-mpegURL")
        .or_else(|| {
            variants
                .iter()
                .filter(|variant| variant.content_type == "video/mp4")
                .max_by_key(|variant| variant.bitrate.unwrap_or_default())
        })
        .map(|variant| variant.url.clone());
    Media {
        kind,
        url: best
            .or_else(|| text(m, &["media_url_https"]))
            .unwrap_or_default(),
        preview_url: text(m, &["media_url_https"]),
        alt_text: text(m, &["ext_alt_text"]),
        width: at(m, &["sizes", "large", "w"])
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .try_into()
            .unwrap_or(u32::MAX),
        height: at(m, &["sizes", "large", "h"])
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .try_into()
            .unwrap_or(u32::MAX),
        duration_ms: at(m, &["video_info", "duration_millis"]).and_then(Value::as_u64),
        variants,
        focus: focus_rect(m),
        tag: media_tag(m),
    }
}

/// The account a media item is attributed to.
///
/// x-web reads it from `source_user_results.result.core.name` next to
/// `source_user_id_str` and prints it under the player; a media item without
/// one has no attribution row.
fn media_tag(m: &Value) -> Option<MediaTag> {
    let core = at(m, &["source_user_results", "result", "core"]);
    let name = core.and_then(|core| text(core, &["name"])).or_else(|| {
        at(m, &["source_user_results", "result", "legacy"])
            .and_then(|legacy| text(legacy, &["name"]))
    })?;
    if name.is_empty() {
        return None;
    }
    Some(MediaTag {
        screen_name: core
            .and_then(|core| text(core, &["screen_name"]))
            .unwrap_or_default(),
        name,
    })
}
/// Whether a timeline entry is a vertical conversation module.
///
/// x-web groups a thread the viewer follows into one `TimelineTimelineModule`
/// entry with `displayType` `VerticalConversation`, whose items are the
/// thread's posts (`home-conversation-*`, `profile-conversation-*`).
fn is_conversation_module(entry: &Value) -> bool {
    let content = at(entry, &["content"]).unwrap_or(&Value::Null);
    if s(content, &["displayType"]) == "VerticalConversation" {
        return true;
    }
    let id = s(entry, &["entryId"]);
    let module = s(content, &["entryType"]).contains("Module")
        || s(content, &["__typename"]).contains("Module");
    module && (id.contains("conversation") || s(content, &["displayType"]).contains("Conversation"))
}

/// Reads a conversation module: its posts in order, each marked with its
/// position, and the trailing prompt ("Show more replies", "Show this
/// thread") carried by the last one.
fn append_conversation(entry: &Value, items: &[Value], out: &mut TimelinePage) {
    let run = conversation_posts(items);
    let len = run.len();
    if len == 0 {
        return;
    }
    let prompt = module_prompt(items);
    for (index, mut x) in run.into_iter().enumerate() {
        x.thread_index = index;
        x.thread_len = len;
        if index + 1 == len {
            x.thread_more = prompt.as_ref().map(|prompt| prompt.label.clone());
            x.thread_cursor = prompt.as_ref().and_then(|prompt| prompt.cursor.clone());
        }
        out.posts.push(x);
    }
    log::trace!(
        "conversation module {}: {} posts",
        s(entry, &["entryId"]),
        len
    );
}

fn conversation_posts(items: &[Value]) -> Vec<Post> {
    let mut run: Vec<Post> = Vec::new();
    for item in items {
        let Some(t) = at(item, &["item", "itemContent", "tweet_results"])
            .or_else(|| at(item, &["itemContent", "tweet_results"]))
            .or_else(|| at(item, &["item", "tweet_results"]))
        else {
            continue;
        };
        if let Some(mut x) = post(t) {
            let content = at(item, &["item"]).unwrap_or(&Value::Null);
            apply_community(&mut x, content);
            // x-web labels a thread's own continuations SelfThread and drops
            // their "Replying to" line, because the rail shows the connection.
            x.self_thread = s(content, &["itemContent", "tweetDisplayType"]) == "SelfThread";
            push_unique(&mut run, x);
        }
    }
    run
}

/// The prompt a module closes with: the words to print and the cursor that
/// pages the rest of the conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModulePrompt {
    /// "Show more replies" or "Show this thread".
    pub label: String,
    /// The module cursor to page, when X sent one.
    pub cursor: Option<String>,
}

/// Reads a module's trailing cursor prompt, when it renders one.
///
/// X signals the prompt with a `ShowMoreThreads` cursorType and (usually) the
/// words to print in `displayTreatment.actionText`; the text is the fallback
/// when only the cursor type is present.
fn module_prompt(items: &[Value]) -> Option<ModulePrompt> {
    for item in items {
        let content = at(item, &["item", "itemContent"])
            .or_else(|| at(item, &["itemContent"]))
            .unwrap_or(&Value::Null);
        let cursor = s(content, &["cursorType"]);
        if !cursor.contains("ShowMoreThreads") {
            continue;
        }
        let treatment = content.get("displayTreatment").unwrap_or(&Value::Null);
        let label = treatment_text(treatment, "labelText")
            .or_else(|| treatment_text(treatment, "actionText"))
            .filter(|label| !label.is_empty())
            .unwrap_or_else(|| {
                if cursor.contains("Prompt") {
                    "Show more replies".to_owned()
                } else {
                    "Show this thread".to_owned()
                }
            });
        return Some(ModulePrompt {
            label,
            cursor: text(content, &["value"]).filter(|value| !value.is_empty()),
        });
    }
    None
}
/// The words inside a display treatment field, whether X sends the plain
/// string or the `{ "text": ... }` wrapper.
fn treatment_text(treatment: &Value, key: &str) -> Option<String> {
    let value = treatment.get(key)?;
    value
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| text(value, &["text"]))
}

/// Which kind of continuation a prompt label names.
///
/// The words are the only discriminator the payload gives: the spam and
/// hidden prompts arrive as the same cursor shapes as an ordinary
/// continuation and differ in their display treatment.
fn prompt_kind(label: &str) -> PromptKind {
    let label = label.to_ascii_lowercase();
    if label.contains("spam") {
        PromptKind::Spam
    } else if label.contains("hidden") {
        PromptKind::Hidden
    } else {
        PromptKind::More
    }
}

/// Reads a continuation cursor's named prompt, when X attaches one.
///
/// x-web builds the cell from `displayTreatment`: a `ShowMoreThreadsPrompt`
/// cursor prints its `labelText` (the tombstone-style cell whose link is
/// `actionText`), while the plain `ShowMore`/`ShowMoreThreads` cursors print
/// `actionText` itself. A plain `Bottom` cursor carries no treatment, which
/// is what keeps it apart from the named prompts.
fn cursor_prompt(content: &Value) -> Option<PagePrompt> {
    let cursor = s(content, &["cursorType"]);
    if !matches!(
        cursor,
        "ShowMore" | "ShowMoreThreads" | "ShowMoreThreadsPrompt" | "Gap" | "Pagination" | "Bottom"
    ) {
        return None;
    }
    let treatment = content.get("displayTreatment").unwrap_or(&Value::Null);
    let label = treatment_text(treatment, "labelText")
        .or_else(|| treatment_text(treatment, "actionText"))?;
    Some(PagePrompt {
        kind: prompt_kind(&label),
        label,
        cursor: text(content, &["value"]).filter(|value| !value.is_empty()),
    })
}

/// The page's feedback action table, keyed as the entries reference it.
fn post_feedback_actions(v: &Value) -> std::collections::HashMap<String, PostFeedback> {
    let mut out = std::collections::HashMap::new();
    // x-web's home page nests the table under
    // `data.home.home_timeline_urt.responseObjects`, the search page under
    // `data.search_by_raw_query…`, and a fixture may put it at the top, so the
    // table is looked up wherever the payload keeps it.
    let Some(actions) = find_key(v, "feedbackActions").and_then(Value::as_array) else {
        return out;
    };
    for action in actions {
        let Some(value) = action.get("value") else {
            continue;
        };
        let Some(key) = text(action, &["key"]) else {
            continue;
        };
        out.insert(
            key.clone(),
            PostFeedback {
                key,
                prompt: text(value, &["prompt"]).unwrap_or_default(),
                feedback_type: text(value, &["feedbackType"]).unwrap_or_default(),
                url: text(value, &["feedbackUrl"]).unwrap_or_default(),
                confirmation: text(value, &["confirmation"]).unwrap_or_default(),
                metadata: None,
                has_undo_action: value
                    .get("hasUndoAction")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            },
        );
    }
    out
}

/// The entry's `feedbackMetadata` blob, when it names one.
///
/// x-web reads it from `entry.itemMetadata.feedbackInfo.feedbackMetadata`; the
/// timeline entries in the saved payloads carry their `feedbackInfo` directly
/// on the entry, or under `content`, so both shapes are accepted.
fn feedback_metadata(entry: &Value) -> Option<String> {
    let blocks = [
        vec!["itemMetadata", "feedbackInfo"],
        vec!["feedbackInfo"],
        vec!["content", "itemMetadata", "feedbackInfo"],
        vec!["content", "feedbackInfo"],
    ];
    blocks
        .iter()
        .find_map(|path| at(entry, path).and_then(|info| info.get("feedbackMetadata")))
        .and_then(Value::as_str)
        .filter(|blob| !blob.is_empty())
        .map(str::to_owned)
}

/// Attaches the entry's "Not interested" action, when the page offered one.
///
/// The entry lists keys; the menu prefers the one whose prompt names "Not
/// interested", then the first `DontLike` row, then its first key.
fn apply_feedback(
    post: &mut Post,
    entry: &Value,
    actions: &std::collections::HashMap<String, PostFeedback>,
) {
    let keys = at(entry, &["content", "feedbackInfo", "feedbackKeys"])
        .or_else(|| at(entry, &["item", "feedbackInfo", "feedbackKeys"]))
        .or_else(|| at(entry, &["feedbackInfo", "feedbackKeys"]))
        .and_then(Value::as_array);
    let Some(keys) = keys else {
        return;
    };
    let named: Vec<&PostFeedback> = keys
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|key| actions.get(key))
        .collect();
    let chosen = named
        .iter()
        .find(|action| {
            action
                .prompt
                .to_ascii_lowercase()
                .contains("not interested")
        })
        .or_else(|| {
            named
                .iter()
                .find(|action| action.feedback_type == "DontLike")
        })
        .or_else(|| named.first())
        .copied();
    // The blob belongs to the entry's own metadata block, not the action, so
    // it is attached here: the bundle reads it as
    // `itemMetadata.feedbackInfo.feedbackMetadata`.
    let metadata = feedback_metadata(entry);
    post.feedback = chosen.map(|action| PostFeedback {
        metadata,
        ..action.clone()
    });
}

/// The viewer's bookmark folders from a `BookmarkFoldersSlice` answer.
///
/// x-web's slice holds `{"items": [{rest_id, name}, ...]}` under
/// `data.viewer.user_results.result.bookmark_collections_slice`; a folder
/// whose entry carries no name is skipped rather than drawn blank.
pub fn bookmark_folders(v: &Value) -> Vec<crate::data::models::BookmarkFolder> {
    let Some(items) = at(
        v,
        &[
            "data",
            "viewer",
            "user_results",
            "result",
            "bookmark_collections_slice",
            "items",
        ],
    )
    .and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let id = s(item, &["rest_id"]);
            let id = if id.is_empty() { s(item, &["id"]) } else { id };
            let name = s(item, &["name"]);
            (!id.is_empty() && !name.is_empty()).then(|| crate::data::models::BookmarkFolder {
                id: id.to_owned(),
                name: name.to_owned(),
            })
        })
        .collect()
}

/// Extracts tweet entries and cursors from timeline instruction trees.
#[expect(
    clippy::too_many_lines,
    reason = "timeline traversal handles multiple recursive instruction formats"
)]
pub fn timeline(v: &Value) -> TimelinePage {
    let mut p = TimelinePage::default();
    let feedback = post_feedback_actions(v);
    // The search page's relevance question is an entry of its own; remember
    // where it sat so the page draws it between the same two results.
    fn relevance_prompt(prompt: &Value) -> Option<crate::data::models::RelevancePrompt> {
        if s(prompt, &["contentType"]) != "TimelineRelevancePrompt" {
            return None;
        }
        Some(crate::data::models::RelevancePrompt {
            title: text(prompt, &["title"]).unwrap_or_default(),
            confirmation: text(prompt, &["confirmation"]).unwrap_or_default(),
            no_text: text(prompt, &["notRelevantText"]).unwrap_or_default(),
            yes_text: text(prompt, &["isRelevantText"]).unwrap_or_default(),
            no_endpoint: text(prompt, &["notRelevantCallback", "endpoint"]).unwrap_or_default(),
            yes_endpoint: text(prompt, &["isRelevantCallback", "endpoint"]).unwrap_or_default(),
        })
    }
    fn process(
        entry: &Value,
        out: &mut TimelinePage,
        feedback: &std::collections::HashMap<String, PostFeedback>,
    ) {
        let id = s(entry, &["entryId"]);
        if id.contains("cursor-top") {
            out.cursor_top = text(entry, &["content", "value"])
                .or_else(|| text(entry, &["content", "itemContent", "value"]));
            return;
        }
        if id.contains("cursor-bottom") {
            out.cursor_bottom = text(entry, &["content", "value"])
                .or_else(|| text(entry, &["content", "itemContent", "value"]));
            return;
        }
        if let Some(prompt) = at(entry, &["content", "itemContent", "content"])
            .or_else(|| at(entry, &["item", "itemContent", "content"]))
            .and_then(relevance_prompt)
        {
            out.relevance_after = out.posts.len();
            out.relevance = Some(prompt);
            return;
        }
        if let Some(items) = at(entry, &["content", "items"]).and_then(Value::as_array) {
            // A conversation module groups a thread's posts into connected
            // rows; it is handled whole so each post learns its position.
            if is_conversation_module(entry) {
                append_conversation(entry, items, out);
                return;
            }
            for item in items {
                process(item, out, feedback);
            }
        }
        if let Some(t) = at(
            entry,
            &["content", "itemContent", "tweet_results", "result"],
        )
        .or_else(|| at(entry, &["content", "tweet_results", "result"]))
        .or_else(|| at(entry, &["content", "itemContent", "tweet_results"]))
            && let Some(mut x) = post(t)
        {
            apply_community(&mut x, at(entry, &["content"]).unwrap_or(&Value::Null));
            apply_entry_context(&mut x, at(entry, &["content"]).unwrap_or(&Value::Null));
            apply_feedback(&mut x, entry, feedback);
            give_unavailable_id(&mut x, entry);
            out.posts.push(x);
        }
        if let Some(t) = at(entry, &["item", "itemContent", "tweet_results", "result"])
            && let Some(mut x) = post(t)
        {
            apply_community(&mut x, at(entry, &["item"]).unwrap_or(&Value::Null));
            apply_entry_context(&mut x, at(entry, &["item"]).unwrap_or(&Value::Null));
            apply_feedback(&mut x, entry, feedback);
            give_unavailable_id(&mut x, entry);
            out.posts.push(x);
        }
        // A People or Lists search page carries accounts and lists in the same
        // entry shape: `itemContent.user_results.result` and `itemContent.list`.
        if let Some(u) = at(entry, &["content", "itemContent", "user_results", "result"])
            .or_else(|| at(entry, &["content", "user_results", "result"]))
            .or_else(|| at(entry, &["item", "itemContent", "user_results", "result"]))
        {
            push_timeline_user(u, out);
        }
        if let Some(l) = at(entry, &["content", "itemContent", "list"])
            .or_else(|| at(entry, &["content", "list"]))
            .or_else(|| at(entry, &["item", "itemContent", "list"]))
        {
            push_timeline_list(l, out);
        }
    }
    #[expect(
        clippy::excessive_nesting,
        reason = "the visitor handles nested X instruction and entry variants"
    )]
    fn walk(
        v: &Value,
        out: &mut TimelinePage,
        feedback: &std::collections::HashMap<String, PostFeedback>,
    ) {
        if let Some(instr) = v.get("instructions").and_then(Value::as_array) {
            // A page that terminates at the bottom is the list's end, even when
            // its trailing cursor entry still carries a value (the account's
            // FollowersYouKnow page does this when it runs out).
            let mut terminated = false;
            for ins in instr {
                let typ = s(ins, &["type"]);
                if typ.contains("TerminateTimeline") && s(ins, &["direction"]) == "Bottom" {
                    terminated = true;
                }
                if typ.contains("AddEntries")
                    || typ.contains("ReplaceEntry")
                    || typ.contains("PinEntry")
                {
                    if let Some(e) = ins.get("entries").and_then(Value::as_array) {
                        for x in e {
                            process(x, out, feedback);
                        }
                    } else if let Some(e) = ins.get("entry") {
                        process(e, out, feedback);
                    }
                }
            }
            if terminated {
                out.cursor_bottom = None;
            }
            return;
        }
        let typ = s(v, &["type"]);
        if typ.contains("AddEntries") || typ.contains("ReplaceEntry") || typ.contains("PinEntry") {
            if let Some(e) = v.get("entries").and_then(Value::as_array) {
                for x in e {
                    process(x, out, feedback);
                }
            } else if let Some(e) = v.get("entry") {
                process(e, out, feedback);
            }
            return;
        }
        if let Some(a) = v.as_array() {
            for x in a {
                walk(x, out, feedback);
            }
            return;
        }
        if let Some(o) = v.as_object() {
            if o.contains_key("entryId") {
                process(v, out, feedback);
                return;
            }
            for (k, x) in o {
                if k == "tweet_results" {
                    if let Some(p) = post(x) {
                        out.posts.push(p);
                    }
                } else if x.is_object() {
                    walk(x, out, feedback);
                }
            }
        }
    }
    walk(v, &mut p, &feedback);
    p
}
/// Parses a `TweetDetail` response into an ordered conversation: ancestors,
/// the focal post, then replies, plus the cursor that continues the replies.
///
/// The live response comes in two shapes, both of which keep entry order:
/// the current `threaded_conversation_with_injections_v2` carries the whole
/// conversation as entries (`tweet-` items for the ancestor chain ending in
/// the focal post, `conversationthread-` `TimelineTimelineModule` entries
/// grouping each reply with its nested replies), while the classic shape
/// keeps the focal post in `data.tweetResult` outside a
/// `threaded_conversation_with_injections` timeline that then carries only
/// ancestors and reply modules. A module's last item can be a "show more"
/// cursor for that one reply chain; the conversation cursor is the
/// entry-level `Bottom`/`ShowMore` cursor.
pub fn thread(v: &Value) -> TimelinePage {
    let mut page = TimelinePage::default();
    let mut chain: Vec<Post> = Vec::new();
    let mut replies: Vec<Post> = Vec::new();
    let focal = v.pointer("/data/tweetResult/result").and_then(post);
    for ins in conversation_instructions(v) {
        let typ = s(ins, &["type"]);
        if !typ.contains("AddEntries") && !typ.contains("ReplaceEntry") && !typ.contains("PinEntry")
        {
            continue;
        }
        let entries = ins
            .get("entries")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .chain(ins.get("entry"));
        for entry in entries {
            thread_entry(entry, &mut chain, &mut replies, &mut page);
        }
    }
    // The focal post sits between the ancestor chain and the replies; when the
    // timeline already carries it as an entry, that position wins.
    let mut posts = chain;
    if let Some(focal) = focal {
        push_unique(&mut posts, focal);
    }
    for reply in replies {
        push_unique(&mut posts, reply);
    }
    page.posts = posts;
    page
}

/// Adds one conversation entry: an ancestor or focal chain post, a
/// conversationthread reply module, or a timeline cursor.
fn thread_entry(
    entry: &Value,
    chain: &mut Vec<Post>,
    replies: &mut Vec<Post>,
    page: &mut TimelinePage,
) {
    let id = s(entry, &["entryId"]);
    let content = entry.get("content").unwrap_or(&Value::Null);
    if let Some(items) = content.get("items").and_then(Value::as_array) {
        let run = conversation_posts(items);
        let len = run.len();
        for (index, mut post) in run.into_iter().enumerate() {
            if id.starts_with("conversationthread-") || is_conversation_module(entry) {
                post.thread_index = index;
                post.thread_len = len;
            }
            push_unique(replies, post);
        }
        return;
    }
    if let Some(value) = text(content, &["value"]) {
        let typ = s(content, &["cursorType"]);
        if id.contains("cursor-top") || typ == "Top" {
            page.cursor_top = Some(value);
        } else if matches!(
            typ,
            "Bottom"
                | "ShowMore"
                | "ShowMoreThreads"
                | "ShowMoreThreadsPrompt"
                | "Gap"
                | "Pagination"
        ) {
            // A named prompt ("Show probable spam", "Show hidden replies")
            // replaces the generic footer words; the plain Bottom cursor has
            // no treatment and leaves the default label to the page.
            if page.prompt.is_none()
                && let Some(mut prompt) = cursor_prompt(content)
            {
                prompt.cursor.get_or_insert_with(|| value.clone());
                page.prompt = Some(prompt);
            }
            // The reply list continues from the first continuation cursor.
            if page.cursor_bottom.is_none() || typ == "Bottom" {
                page.cursor_bottom = Some(value);
            }
        }
        return;
    }
    if let Some(t) = at(content, &["itemContent", "tweet_results"])
        .or_else(|| at(content, &["tweet_results"]))
        .or_else(|| at(entry, &["item", "itemContent", "tweet_results"]))
        && let Some(mut p) = post(t)
    {
        if let Some((name, id)) = community_ref(content) {
            p.community = Some(name);
            p.community_id = id;
        }
        push_unique(chain, p);
    }
}

/// Applies an entry-level social context such as a community pin.
///
/// Community timelines label their pinned post with
/// `socialContext: {contextType: "Pin", text: "Pinned by Community mods"}` on
/// the entry, which x-web prints above the row. The Community context is left
/// alone: the communities pages draw that label themselves, and a post that
/// already carries its own context keeps it.
fn apply_entry_context(post: &mut Post, content: &Value) {
    if post.social_context.is_some() {
        return;
    }
    let context =
        at(content, &["itemContent", "socialContext"]).or_else(|| at(content, &["socialContext"]));
    let Some(context) = context else {
        return;
    };
    if s(context, &["contextType"]) != "Pin" {
        return;
    }
    post.social_context = text(context, &["text"]).filter(|text| !text.is_empty());
}

/// The community a timeline entry belongs to, when x-web labels one: the
/// community timelines put its name and landing URL in
/// `itemContent.socialContext`.
fn community_ref(content: &Value) -> Option<(String, Option<String>)> {
    let context = at(content, &["itemContent", "socialContext"])
        .or_else(|| at(content, &["socialContext"]))?;
    if s(context, &["contextType"]) != "Community" {
        return None;
    }
    let name = text(context, &["text"]).filter(|name| !name.is_empty())?;
    let id = text(context, &["landingUrl", "url"])
        .or_else(|| {
            at(content, &["itemContent", "tweet_results", "result"])
                .and_then(|tweet| at(tweet, &["community_results", "result"]))
                .and_then(|community| text(community, &["id_str"]))
        })
        .and_then(|url_or_id| community_id(&url_or_id));
    Some((name, id))
}

/// Labels a post with the community its timeline entry came from.
fn apply_community(post: &mut Post, content: &Value) {
    if let Some((name, id)) = community_ref(content) {
        post.community = Some(name);
        post.community_id = id;
    }
}

/// The numeric id at the end of a community landing URL, or an id as it came.
fn community_id(value: &str) -> Option<String> {
    let trimmed = value.trim_end_matches('/');
    let id = trimmed.rsplit('/').next().unwrap_or(trimmed);
    (!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())).then(|| id.to_owned())
}

/// The conversation timeline's instruction list: the v2 key first, then the
/// classic one, then the first `instructions` array anywhere (older payloads
/// and fixtures put it at the top level).
fn conversation_instructions(v: &Value) -> Vec<&Value> {
    let conv = v
        .pointer("/data/threaded_conversation_with_injections_v2")
        .or_else(|| v.pointer("/data/threaded_conversation_with_injections"));
    let found = conv
        .and_then(|conv| conv.get("instructions"))
        .and_then(Value::as_array);
    if let Some(instructions) = found {
        return instructions.iter().collect();
    }
    find_instructions(v)
}

/// Depth-first search for the first `instructions` array.
fn find_instructions(v: &Value) -> Vec<&Value> {
    if let Some(instructions) = v.get("instructions").and_then(Value::as_array) {
        return instructions.iter().collect();
    }
    for child in v.as_object().into_iter().flat_map(|object| object.values()) {
        if child.is_object() {
            let found = find_instructions(child);
            if !found.is_empty() {
                return found;
            }
        }
    }
    Vec::new()
}

/// Appends a conversation post unless its id is empty or already collected.
fn push_unique(posts: &mut Vec<Post>, post: Post) {
    if post.id.is_empty() || posts.iter().any(|existing| existing.id == post.id) {
        debug!("skipping a duplicate or id-less conversation post");
        return;
    }
    posts.push(post);
}
/// Appends the account behind a timeline entry unless it has no handle or is
/// already on the page.
fn push_timeline_user(v: &Value, out: &mut TimelinePage) {
    let user = user(v);
    if user.screen_name.is_empty() {
        debug!("skipping a timeline user without a handle");
        return;
    }
    let duplicate = out.users.iter().any(|seen| {
        (!seen.id.is_empty() && seen.id == user.id)
            || seen.screen_name.eq_ignore_ascii_case(&user.screen_name)
    });
    if !duplicate {
        out.users.push(user);
    }
}

/// Appends the list behind a timeline entry unless it is unnamed or already on
/// the page.
fn push_timeline_list(v: &Value, out: &mut TimelinePage) {
    let Some(list) = list(v) else {
        debug!("skipping a list result without a name");
        return;
    };
    if list.id.is_empty() {
        debug!("skipping a list result without an id");
        return;
    }
    if !out.lists.iter().any(|seen| seen.id == list.id) {
        out.lists.push(list);
    }
}

/// Parses the lists management page (`ListsManagementPageTimeline`).
///
/// The viewer's lists, the lists pinned to their profile and X's discovery
/// suggestions arrive as modules in one timeline; each module's header names
/// its section, so a renamed wrapper cannot silently drop a section.
pub fn lists_overview(v: &Value) -> ListsOverview {
    let mut overview = ListsOverview::default();
    let instructions = v
        .pointer("/data/viewer/list_management_timeline/timeline/instructions")
        .and_then(Value::as_array);
    for entry in instructions
        .into_iter()
        .flatten()
        .filter_map(|instruction| instruction.get("entries").and_then(Value::as_array))
        .flatten()
    {
        let Some(content) = entry.get("content") else {
            continue;
        };
        collect_lists(content, &mut overview);
    }
    overview
}

/// Reads one timeline entry's lists into the section its module header names.
fn collect_lists(content: &Value, overview: &mut ListsOverview) {
    let section = s(content, &["header", "text"]).to_ascii_lowercase();
    let items = content.get("items").and_then(Value::as_array);
    let found: Vec<List> = match items {
        Some(items) => items
            .iter()
            .filter_map(|item| item.pointer("/item/itemContent/list"))
            .filter_map(list)
            .collect(),
        None => content
            .pointer("/itemContent/list")
            .and_then(list)
            .into_iter()
            .collect(),
    };
    if found.is_empty() {
        return;
    }
    if section.contains("discover") {
        overview.suggested.extend(found);
    } else if section.contains("pinned") {
        overview.pinned.extend(found);
    } else {
        overview.yours.extend(found);
    }
}

/// The Lists a profile's Lists page draws: the timeline `CombinedLists` (lists
/// the account is on) and `ListOwnerships` (lists it created) both answer.
pub fn profile_lists(v: &Value) -> Vec<List> {
    let mut out: Vec<List> = Vec::new();
    let instructions = v
        .pointer("/data/user/result/timeline/timeline/instructions")
        .and_then(Value::as_array);
    for entry in instructions
        .into_iter()
        .flatten()
        .filter_map(|instruction| instruction.get("entries").and_then(Value::as_array))
        .flatten()
    {
        if let Some(list) = entry.pointer("/content/itemContent/list").and_then(list)
            && !out.iter().any(|seen| seen.id == list.id)
        {
            out.push(list);
        }
    }
    out
}

/// The viewer's Lists for the add/remove picker, each with whether the profile
/// is a member.
///
/// `ListOwnerships` nests the rows somewhere under `data.user.result` (the
/// exact wrapper differs between builds), so this walks the payload and takes
/// every object that carries a `List`, preferring the one next to an
/// `is_member` flag. Rows are deduplicated by list id, in payload order.
pub fn list_choices(v: &Value) -> Vec<ListChoice> {
    let mut found = Vec::new();
    collect_list_choices(v, &mut found);
    let mut seen = std::collections::HashSet::new();
    found.retain(|choice| seen.insert(choice.list.id.clone()));
    found
}

fn collect_list_choices(v: &Value, out: &mut Vec<ListChoice>) {
    match v {
        Value::Array(items) => {
            for item in items {
                collect_list_choices(item, out);
            }
        }
        Value::Object(map) => {
            let nested = map.get("list").and_then(list);
            let direct = list(v);
            if let Some(list) = nested.or(direct) {
                let is_member = map
                    .get("is_member")
                    .and_then(Value::as_bool)
                    .or_else(|| map.get("isMember").and_then(Value::as_bool))
                    .or_else(|| {
                        map.get("list")
                            .and_then(|list| list.get("is_member"))
                            .and_then(Value::as_bool)
                    })
                    .unwrap_or(false);
                out.push(ListChoice { list, is_member });
                return;
            }
            for child in map.values() {
                collect_list_choices(child, out);
            }
        }
        _ => {}
    }
}

/// One list object, in the shape either the lists timeline or a Lists search
/// entry returns it.
///
/// Search also carries the owner (`user_results`) and the list's `mode`, which
/// the row prints as a lock; the management page leaves both empty.
fn list(v: &Value) -> Option<List> {
    let name = text(v, &["name"]).filter(|name| !name.is_empty())?;
    Some(List {
        // The picker's payload names the id rest_id; timelines keep id_str.
        id: text(v, &["id_str"])
            .or_else(|| text(v, &["rest_id"]))
            .unwrap_or_default(),
        name,
        description: text(v, &["description"]).unwrap_or_default(),
        member_count: n(v, &["member_count"]),
        subscriber_count: n(v, &["subscriber_count"]),
        thumbnail_url: list_thumbnail(v),
        faces: v
            .get("facepile_urls")
            .and_then(Value::as_array)
            .map(|urls| {
                urls.iter()
                    .filter_map(Value::as_str)
                    .filter(|url| !url.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        members_context: text(v, &["members_context"]).unwrap_or_default(),
        followers_context: text(v, &["followers_context"]).unwrap_or_default(),
        following: v["following"].as_bool().unwrap_or(false),
        pinned: v["pinning"].as_bool().unwrap_or(false),
        owner: v
            .pointer("/user_results/result")
            .map(user)
            .unwrap_or_default(),
        is_private: s(v, &["mode"]).eq_ignore_ascii_case("private"),
    })
}

/// A list's square thumbnail: the small crop of its custom banner, else the
/// default banner's crop, else either original.
fn list_thumbnail(v: &Value) -> Option<String> {
    ["custom_banner_media", "default_banner_media"]
        .into_iter()
        .find_map(|banner| {
            text(v, &[banner, "media_info", "media_url_https"])
                .or_else(|| text(v, &[banner, "media_info", "original_img_url"]))
        })
}

/// Parses `ListByRestId`: the list object sits under `data.list` (or its `result`).
pub fn list_by_id(v: &Value) -> Option<List> {
    let raw = at(v, &["data", "list", "result"])
        .or_else(|| at(v, &["data", "list"]))
        .or_else(|| at(v, &["data", "list_results", "result"]))
        .unwrap_or(v);
    list(raw)
}

/// Parses `CommunitiesFetchOneQuery`: the community object arrives under `data`,
/// either bare or inside a `result` wrapper.
pub fn community(v: &Value) -> Option<Community> {
    let data = v.get("data").unwrap_or(v);
    let raw = at(data, &["communityResults", "result"])
        .or_else(|| at(data, &["community_results", "result"]))
        .or_else(|| at(data, &["community", "result"]))
        .or_else(|| at(data, &["communityResults"]))
        .or_else(|| at(data, &["community_results"]))
        .or_else(|| at(data, &["community"]))
        .or_else(|| find_community(data))?;
    let name = text(raw, &["name"])
        .or_else(|| text(raw, &["core", "name"]))
        .filter(|name| !name.is_empty())?;
    Some(Community {
        id: text(raw, &["rest_id"])
            .or_else(|| text(raw, &["id_str"]))
            .unwrap_or_default(),
        name,
        description: text(raw, &["description"])
            .or_else(|| text(raw, &["profile_bio", "description"]))
            .unwrap_or_default(),
        member_count: n(raw, &["member_count"]),
        banner_url: text(
            raw,
            &["custom_banner_media", "media_info", "original_img_url"],
        )
        .or_else(|| {
            text(
                raw,
                &["default_banner_media", "media_info", "original_img_url"],
            )
        })
        .or_else(|| text(raw, &["banner", "image_url"])),
        avatar_url: text(raw, &["avatar_url"]).or_else(|| text(raw, &["profile_image_url_https"])),
        faces: community_faces(raw),
        members_context: text(raw, &["members_context"]).unwrap_or_default(),
        role: text(raw, &["role"]),
        is_member: raw
            .get("is_member")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| text(raw, &["role"]).is_some_and(|role| role != "NonMember")),
        // A queued "Ask to join" leaves the viewer a non-member with a pending
        // request; x-web's own payload names it on the role or the action.
        join_requested: raw
            .get("join_requested")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| {
                text(raw, &["role"]).is_some_and(|role| {
                    role.eq_ignore_ascii_case("requested") || role.eq_ignore_ascii_case("pending")
                }) || text(raw, &["actions", "join_action_result", "reason"])
                    .is_some_and(|reason| reason.to_ascii_lowercase().contains("pending"))
            }),
        topic: text(raw, &["primary_community_topic", "topic_name"]),
        moderator_count: n(raw, &["moderator_count"]),
        created_at: created_label(n(raw, &["created_at"])),
        creator: text(raw, &["creator_results", "result", "core", "screen_name"])
            .or_else(|| text(raw, &["creator_results", "result", "legacy", "screen_name"])),
        join_policy: text(raw, &["join_policy"]),
        rules: community_rules(raw),
    })
}

/// The rules a community publishes, skipping entries without a name.
fn community_rules(raw: &Value) -> Vec<CommunityRule> {
    raw.get("rules")
        .and_then(Value::as_array)
        .map(|rules| {
            rules
                .iter()
                .filter_map(|rule| {
                    let name = text(rule, &["name"])?;
                    Some(CommunityRule {
                        name,
                        description: text(rule, &["description"]).unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Parses `CommunityAboutTimeline`: the About tab's community object,
/// wherever the timeline nests it.
pub fn community_about(v: &Value) -> CommunityAbout {
    let mut about = CommunityAbout::default();
    let instructions = v
        .pointer("/data/communityResults/result/about_timeline/timeline/instructions")
        .or_else(|| {
            v.pointer("/data/community_results/result/about_timeline/timeline/instructions")
        })
        .and_then(Value::as_array);
    for entry in instructions
        .into_iter()
        .flatten()
        .filter_map(|instruction| instruction.get("entries").and_then(Value::as_array))
        .flatten()
    {
        collect_community_people(entry.get("content").unwrap_or(&Value::Null), &mut about);
    }
    about
}

/// Parses `membersSliceTimeline_Query`: a community's member slice lists its
/// accounts in `items_results` and pages on `slice_info.next_cursor`.
pub fn community_members(v: &Value) -> TimelinePage {
    let slice = community_result(v)
        .and_then(|result| result.get("members_slice"))
        .unwrap_or(&Value::Null);
    let users = slice
        .get("items_results")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|entry| {
                    let mut person = user(entry.get("result")?);
                    // A member entry names the account's role beside the user
                    // ("Admin", "Moderator", "Member").
                    person.community_role = text(entry, &["role"])
                        .or_else(|| text(entry, &["result", "role"]))
                        .filter(|role| role != "NonMember" && !role.is_empty());
                    Some(person)
                })
                .collect()
        })
        .unwrap_or_default();
    TimelinePage {
        users,
        cursor_bottom: text(slice, &["slice_info", "next_cursor"]),
        ..TimelinePage::default()
    }
}

/// Parses the About timeline's "Moderators" module into its accounts; it is the
/// only moderator list x-web's reads hand to a cookie client (the module footer
/// links a web page rather than an operation).
pub fn community_moderators(v: &Value) -> TimelinePage {
    let mut page = TimelinePage::default();
    let instructions = community_result(v)
        .and_then(|result| at(result, &["about_timeline", "timeline", "instructions"]))
        .and_then(Value::as_array);
    for entry in instructions
        .into_iter()
        .flatten()
        .filter_map(|instruction| instruction.get("entries").and_then(Value::as_array))
        .flatten()
    {
        let content = entry.get("content").unwrap_or(&Value::Null);
        if !s(content, &["header", "text"])
            .to_ascii_lowercase()
            .contains("moderator")
        {
            continue;
        }
        page.users.extend(
            content
                .get("items")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| {
                            at(item, &["item", "itemContent", "user_results", "result"])
                        })
                        .map(user)
                        .collect::<Vec<User>>()
                })
                .unwrap_or_default(),
        );
    }
    page
}

/// The community object inside a community read, under either of the two
/// spellings X uses: `data.communityResults.result` or
/// `data.community_results.result`.
fn community_result(v: &Value) -> Option<&Value> {
    at(v, &["data", "communityResults", "result"])
        .or_else(|| at(v, &["data", "community_results", "result"]))
}

/// Reads one "Moderators" or "Members" module into the About tab.
fn collect_community_people(content: &Value, about: &mut CommunityAbout) {
    let section = s(content, &["header", "text"]).to_ascii_lowercase();
    let people: Vec<User> = content
        .get("items")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| at(item, &["item", "itemContent", "user_results", "result"]))
                .map(user)
                .collect()
        })
        .unwrap_or_default();
    if people.is_empty() {
        return;
    }
    if section.contains("moderator") {
        about.moderators.extend(people);
    } else if section.contains("member") {
        about.members.extend(people);
    }
}

/// "March 2023" from the epoch milliseconds X stamps a community with.
fn created_label(millis: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp_millis(millis)
        .map(|instant| instant.format("%B %Y").to_string())
}

/// The member avatars a community payload lists for its face row.
fn community_faces(raw: &Value) -> Vec<String> {
    raw.get("members_facepile_results")
        .and_then(Value::as_array)
        .map(|faces| {
            faces
                .iter()
                .filter_map(|face| {
                    text(face, &["result", "avatar", "image_url"])
                        .or_else(|| text(face, &["result", "legacy", "profile_image_url_https"]))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The first object inside `data` that looks like a community.
fn find_community(value: &Value) -> Option<&Value> {
    if value.get("member_count").is_some() && value.get("name").is_some() {
        return Some(value);
    }
    let children = match value {
        Value::Object(object) => object.values().collect::<Vec<_>>(),
        Value::Array(items) => items.iter().collect(),
        _ => Vec::new(),
    };
    children.into_iter().find_map(find_community)
}

/// Reads the id of a list X just created: the mutation answers with the new
/// list under `data.list` (or a bare `list`), and an older build used
/// `list_create`. Returns None when no id can be read, so callers reload the
/// lists page instead of inventing one.
///
/// The answer carries both the Relay id (base64 of `List:<rest id>`) and the
/// numeric `rest_id`; every list write parses the numeric form
/// (`ListAddMember`'s `list_id` answers `strconv.ParseInt` with the Relay
/// id, seen live 1 Dec 2026), so `rest_id` wins and the Relay id is only
/// the last resort.
pub fn created_list_id(v: &Value) -> Option<String> {
    let list = v
        .pointer("/data/list")
        .or_else(|| v.get("list"))
        .or_else(|| v.pointer("/data/list_create/new_list"))
        .or_else(|| v.pointer("/data/list_create"));
    let list = list?;
    let raw = list
        .get("rest_id")
        .and_then(Value::as_str)
        .or_else(|| list.get("id").and_then(Value::as_str))
        .map(str::to_owned)
        .or_else(|| {
            list.get("id")
                .and_then(Value::as_i64)
                .map(|id| id.to_string())
        })?;
    Some(numeric_list_id(&raw))
}

/// The numeric id inside a List id X hands out.
///
/// Create answers with the Relay form (base64 of `List:<rest id>`, e.g.
/// `TGlzdDoxMjM=`) and no `rest_id`, while every list write parses the
/// numeric form (`DeleteList` answers `strconv.ParseInt` with the Relay id,
/// seen live 1 Dec 2026). Decoding the wrapper here means a caller can name
/// the new list to any of them.
fn numeric_list_id(raw: &str) -> String {
    if !raw.is_empty() && raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return raw.to_owned();
    }
    let decoded = STANDARD
        .decode(raw.trim_end_matches('='))
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(raw))
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok());
    decoded
        .as_deref()
        .and_then(|text| text.strip_prefix("List:"))
        .map_or_else(|| raw.to_owned(), str::to_owned)
}

/// Reads the id of a Bookmark Folder X just created.
///
/// `createBookmarkFolder` answers with the new folder under
/// `data.bookmark_collection_create` (the web bundle's error selector only
/// checks that the key is there); its id is what every later edit and every
/// put/remove names as `bookmark_collection_id`. Returns None when the answer
/// carries no id, so the caller reloads the strip instead of inventing one.
pub fn created_bookmark_folder_id(v: &Value) -> Option<String> {
    let folder = v
        .pointer("/data/bookmark_collection_create")
        .or_else(|| v.get("bookmark_collection_create"))?;
    text(folder, &["rest_id"])
        .or_else(|| text(folder, &["id"]))
        .or_else(|| {
            folder
                .get("id")
                .and_then(Value::as_i64)
                .map(|id| id.to_string())
        })
}

/// Parses `2/badge_count/badge_count.json`: the unread counts for the
/// notification and message icons.
pub fn badge_counts(v: &Value) -> BadgeCounts {
    // X answers {"ntab_unread_count": 3, "dm_unread_count": 1, ...}; a count
    // that is missing, unreadable or negative draws no bubble at all.
    BadgeCounts {
        notifications: n(v, &["ntab_unread_count"]).max(0),
        dms: n(v, &["dm_unread_count"]).max(0),
    }
}

/// Parses the legacy `2/notifications/all.json` response.
///
/// Timeline entries reference ids only: `content.item.content.notification`
/// points into `globalObjects.notifications` (message, icon, timestamp) and
/// lists `fromUsers` / `targetTweets` resolved from `globalObjects`; mention
/// and reply entries are plain `content.item.content.tweet` references.
pub fn notifications(v: &Value) -> (Vec<NotificationItem>, Option<String>) {
    let objects = v.get("globalObjects").unwrap_or(&Value::Null);
    // X marks the inbox read up to a sort index and leaves everything newer
    // unread; without that instruction nothing is claimed unread.
    let unread_after = unread_marker(v);
    let mut items = Vec::new();
    let mut cursor = None;
    let entries = v
        .pointer("/timeline/instructions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|ins| ins.pointer("/addEntries/entries").and_then(Value::as_array))
        .flatten();
    for entry in entries {
        if let Some(op) = entry.pointer("/content/operation/cursor")
            && text(op, &["cursorType"]).as_deref() == Some("Bottom")
        {
            cursor = text(op, &["value"]);
        } else if let Some(mut item) = notification_entry(entry, objects) {
            item.read = is_read(entry, unread_after);
            items.push(item);
        }
    }
    (items, cursor)
}

/// The sort index above which X marks entries unread
/// (`markEntriesUnreadGreaterThanSortIndex`), when the response carried one.
fn unread_marker(v: &Value) -> Option<i64> {
    v.pointer("/timeline/instructions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|ins| ins.pointer("/markEntriesUnreadGreaterThanSortIndex/sortIndex"))
        .find_map(|index| {
            index
                .as_str()
                .and_then(|index| index.trim().parse::<i64>().ok())
        })
}

/// Whether an entry is read: only entries newer than X's unread marker are
/// unread, and an entry without a sort index is assumed read.
fn is_read(entry: &Value, unread_after: Option<i64>) -> bool {
    let Some(unread_after) = unread_after else {
        return true;
    };
    text(entry, &["sortIndex"])
        .and_then(|index| index.trim().parse::<i64>().ok())
        .is_none_or(|index| index <= unread_after)
}

/// An entry's position in the notification timeline, which the mark-read call
/// sends as its cursor.
fn sort_index(entry: &Value) -> Option<i64> {
    text(entry, &["sortIndex"]).and_then(|value| value.trim().parse().ok())
}

/// One notification timeline entry, or `None` for entries that are not one.
fn notification_entry(entry: &Value, objects: &Value) -> Option<NotificationItem> {
    let content = entry.pointer("/content/item/content")?;
    let element =
        text(entry, &["content", "item", "clientEventInfo", "element"]).unwrap_or_default();
    if let Some(reference) = content.get("tweet") {
        let post = legacy_post(objects, &text(reference, &["id"])?)?;
        return Some(NotificationItem {
            id: text(entry, &["entryId"]).unwrap_or_default(),
            kind: if post.replying_to.is_some() {
                NotificationKind::Reply
            } else {
                NotificationKind::Mention
            },
            actor: post.author.clone(),
            others: Vec::new(),
            message: None,
            view: None,
            created_at: epoch_ms_label(&text(entry, &["sortIndex"]).unwrap_or_default()),
            read: false,
            sort_index: sort_index(entry),
            post: Some(post),
            url: None,
        });
    }
    let reference = content.get("notification")?;
    let id = text(reference, &["id"])?;
    let details = objects
        .pointer(&format!("/notifications/{id}"))
        .unwrap_or(&Value::Null);
    let icon = text(details, &["icon", "id"]).unwrap_or_default();
    // The actors in x-web's own order: the template lists them with the one
    // it names first, and the message's first link points at that same user.
    // `reference.fromUsers` is a set in another order, so it is only the
    // fallback. The count the sentence prints ("and N others") is always the
    // total minus the named one: 5 users read "and 4 others", 3 read "and 2".
    let mut order: Vec<String> = details
        .pointer("/template/aggregateUserActionsV1/fromUsers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| text(entry, &["user", "id"]))
        .collect();
    if order.is_empty() {
        order = reference
            .get("fromUsers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
    }
    if let Some(named) = details
        .pointer("/message/entities/0/ref/user/id")
        .and_then(Value::as_str)
        .filter(|named| order.iter().any(|id| id == named))
        && order.first().is_none_or(|first| first != named)
    {
        order.retain(|id| id != named);
        order.insert(0, named.to_owned());
    }
    let mut actors = order
        .iter()
        .filter_map(|uid| objects.pointer(&format!("/users/{uid}")))
        .map(user);
    let actor = actors.next().unwrap_or_default();
    let (url, view) = notification_link(reference);
    let post = reference
        .get("targetTweets")
        .and_then(Value::as_array)
        .and_then(|ids| ids.first())
        .and_then(Value::as_str)
        .and_then(|tid| legacy_post(objects, tid));
    Some(NotificationItem {
        kind: notification_kind_from(&element, &icon),
        actor,
        others: actors.collect(),
        message: text(details, &["message", "text"]),
        view,
        created_at: epoch_ms_label(&text(details, &["timestampMs"]).unwrap_or_default()),
        read: false,
        sort_index: sort_index(entry),
        post,
        url,
        id,
    })
}

/// The notification's own link, and the "Liked" page a multi-post like's Urt
/// endpoint opens: the endpoint path plus the title and subtitle x-web prints.
fn notification_link(reference: &Value) -> (Option<String>, Option<NotificationView>) {
    let url = text(reference, &["url", "url"]).filter(|url| !url.is_empty());
    let view = reference
        .pointer("/url/urlType")
        .and_then(Value::as_str)
        .filter(|kind| *kind == "UrtEndpoint")
        .and_then(|_| {
            url.as_ref().map(|url| NotificationView {
                url: url.clone(),
                title: text(reference, &["url", "urtEndpointOptions", "title"])
                    .unwrap_or_else(|| String::from("Liked")),
                subtitle: text(reference, &["url", "urtEndpointOptions", "subtitle"]),
            })
        });
    (url, view)
}

/// The legacy inbox stamps entries with epoch milliseconds; the UI formats
/// ISO instants, so convert and keep anything unparsable as it arrived.
fn epoch_ms_label(value: &str) -> String {
    let Ok(millis) = value.trim().parse::<i64>() else {
        return value.to_owned();
    };
    DateTime::<Utc>::from_timestamp_millis(millis).map_or_else(
        || value.to_owned(),
        |instant| instant.to_rfc3339_opts(SecondsFormat::Millis, true),
    )
}

/// Resolves a legacy `globalObjects.tweets` entry and its author.
fn legacy_post(objects: &Value, id: &str) -> Option<Post> {
    let raw = objects.pointer(&format!("/tweets/{id}"))?;
    let mut parsed = post(&json!({ "legacy": raw, "rest_id": id }))?;
    if let Some(author) =
        text(raw, &["user_id_str"]).and_then(|uid| objects.pointer(&format!("/users/{uid}")))
    {
        parsed.author = user(author);
    }
    Some(parsed)
}

/// Maps the client event element (e.g. `users_liked_your_tweet`) or icon id.
fn notification_kind_from(element: &str, icon: &str) -> NotificationKind {
    let has = |needle: &str| element.contains(needle) || icon.contains(needle);
    if has("like") || has("heart") {
        NotificationKind::Like
    } else if has("retweet") {
        NotificationKind::Repost
    } else if has("follow") || has("person") {
        NotificationKind::Follow
    } else if has("quote") {
        NotificationKind::Quote
    } else if has("repl") {
        NotificationKind::Reply
    } else if has("mention") {
        NotificationKind::Mention
    } else if has("login") || has("signin") || has("sign_in") {
        // The legacy inbox stamps a new sign-in with login_icon and names the
        // device in the sentence.
        NotificationKind::Login
    } else if has("security") || has("key") || has("shield") {
        NotificationKind::Security
    } else if has("premium") || has("subscribe") {
        NotificationKind::Premium
    } else if has("bell") || has("new_post") || has("post_notification") {
        NotificationKind::NewPosts
    } else if has("space") {
        NotificationKind::Spaces
    } else if has("milestone") {
        NotificationKind::Milestone
    } else if has("list") {
        NotificationKind::ListAdded
    } else {
        NotificationKind::Other
    }
}

/// Parses the posts of the "Liked" page behind a multi-post like.
///
/// The endpoint answers with the legacy shape the inbox uses: the posts live
/// in `globalObjects.tweets`, and the timeline's entries name them one by one.
pub fn notification_view(v: &Value) -> Vec<Post> {
    let objects = v.get("globalObjects").unwrap_or(&Value::Null);
    v.pointer("/timeline/instructions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|instruction| instruction.get("addEntries"))
        .filter_map(|add| add.get("entries"))
        .flat_map(|entries| entries.as_array().into_iter().flatten())
        .filter_map(|entry| {
            entry
                .pointer("/content/item/content/tweet/id")
                .and_then(Value::as_str)
        })
        .filter_map(|id| legacy_post(objects, id))
        .collect()
}

/// Parses the accounts of a `ConnectTabTimeline` ("Who to follow") page.
///
/// Only user entry types are read: `user-*` timeline items, and the
/// `TimelineUser` items inside a module. Tweet entries on the same timeline
/// are skipped, so a post's author is never mistaken for a suggestion, and a
/// cursor or malformed user adds nothing.
pub fn suggested_users(v: &Value) -> Vec<User> {
    let mut out = Vec::new();
    for instruction in find_instructions(v) {
        if let Some(entries) = instruction.get("entries").and_then(Value::as_array) {
            for entry in entries {
                suggested_entry(entry, &mut out);
            }
        } else if let Some(entry) = instruction.get("entry") {
            suggested_entry(entry, &mut out);
        }
    }
    out
}

/// Adds the user behind one timeline entry, or recurses into a module's items.
fn suggested_entry(entry: &Value, out: &mut Vec<User>) {
    if let Some(items) = at(entry, &["content", "items"]).and_then(Value::as_array) {
        for item in items {
            if let Some(inner) = item.get("item") {
                suggested_entry(inner, out);
            }
        }
        return;
    }
    // A module item carries its payload directly, while a timeline item wraps
    // it in `content.itemContent`; both name a user through `itemType` and
    // `user_results`.
    let content = entry.get("content").unwrap_or(entry);
    let item_content = content.get("itemContent").unwrap_or(content);
    if !s(entry, &["entryId"]).starts_with("user-")
        && !s(item_content, &["itemType"]).contains("User")
    {
        return;
    }
    if let Some(result) = at(item_content, &["user_results", "result"])
        .or_else(|| at(content, &["user_results", "result"]))
    {
        push_suggested(result, out);
    }
}

/// Appends a parsed user unless it has no handle or is already suggested.
fn push_suggested(v: &Value, out: &mut Vec<User>) {
    let user = user(v);
    if user.screen_name.is_empty() || user.name.is_empty() {
        debug!("skipping a suggested user without a handle or name");
        return;
    }
    let duplicate = out.iter().any(|seen| {
        (!seen.id.is_empty() && seen.id == user.id)
            || seen.screen_name.eq_ignore_ascii_case(&user.screen_name)
    });
    if !duplicate {
        out.push(user);
    }
}

/// A trend's context line ("Politics · Trending", "Trending in Germany"), which
/// the trends endpoint nests under metadata.domain.context.
fn trend_context(v: &Value) -> Option<String> {
    v.get("metadata")
        .and_then(|metadata| metadata.get("domain"))
        .and_then(|domain| domain.get("context"))
        .and_then(Value::as_str)
        .filter(|context| !context.is_empty())
        .map(str::to_owned)
}

/// Parses the accounts of a `search/typeahead.json` answer.
///
/// The payload carries `users` in the legacy user shape beside an optional
/// `topics` list; only accounts with a handle are kept, and a repeat of the
/// same account is dropped, so the dropdown never draws an empty row.
pub fn typeahead_users(v: &Value) -> Vec<User> {
    let mut out: Vec<User> = Vec::new();
    for raw in v
        .get("users")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let user = user(raw);
        if user.screen_name.is_empty() {
            debug!("skipping a typeahead account without a handle");
            continue;
        }
        let duplicate = out
            .iter()
            .any(|seen| seen.screen_name.eq_ignore_ascii_case(&user.screen_name));
        if !duplicate {
            out.push(user);
        }
    }
    out
}
/// Parses the topic suggestions of a `search/typeahead.json` answer.
///
/// Each entry carries a `topic` name (sometimes already prefixed with `#`);
/// blanks and repeats are dropped so a chip never renders empty.
pub fn typeahead_topics(v: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in v
        .get("topics")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let topic = text(raw, &["topic"])
            .or_else(|| text(raw, &["name"]))
            .unwrap_or_default();
        let topic = topic.trim().trim_start_matches('#').trim();
        if topic.is_empty()
            || out
                .iter()
                .any(|seen: &String| seen.eq_ignore_ascii_case(topic))
        {
            continue;
        }
        out.push(topic.to_owned());
    }
    out
}

/// Extracts trend names from legacy guide and Explore timeline responses.
pub fn trends(v: &Value) -> Vec<Trend> {
    let mut out = vec![];
    fn collect(v: &Value, out: &mut Vec<Trend>) {
        if let Some(name) = text(v, &["name"])
            && (name.starts_with('#') || v.get("url").is_some())
            && !out.iter().any(|trend| trend.name == name)
        {
            out.push(Trend {
                name,
                category: text(v, &["category"]).or_else(|| trend_context(v)),
                post_count: at(v, &["tweet_volume"]).and_then(count_number),
                rank: out.len() + 1,
                query: text(v, &["query"]),
                ..Trend::default()
            });
        }
        if let Some(values) = v.as_array() {
            for value in values {
                collect(value, out);
            }
        } else if let Some(values) = v.as_object() {
            for value in values.values() {
                collect(value, out);
            }
        }
    }
    collect(v, &mut out);
    out
}

/// Printable strings inside an Explore `TimelineFrame`.
///
/// The Trending tab's hero card and the score carousel arrive as a
/// `TimelineFrame` whose `payload` is X's Jetfuel encoding rather than JSON: a
/// stream of typed values in which a string is a one-byte tag, a one-byte length
/// and the bytes (`0b 42 "https://pbs.twimg.com/..."` is a 66-byte URL). The
/// schema is unpublished, so only the hero card is recovered: its artwork and
/// its labels. Score cards keep their numbers as binary values a string scan
/// cannot attribute to a team, so that frame contributes no rows.
/// Longest string the scanner accepts; every string in a frame is shorter.
const MAX_STRING: usize = 512;

/// How far past the artwork URL the hero's labels must follow it.
const LABEL_WINDOW: usize = 256;

/// Reads the hero card out of a frame payload.
///
/// Returns `None` when the payload is not base64, carries no artwork URL, or
/// does not carry its labels right after it.
fn trending_banner(payload: &str) -> Option<TrendingBanner> {
    let bytes = STANDARD.decode(payload).ok()?;
    let image_at = frame_url(&bytes)?;
    let image = read_frame_string(&bytes, image_at)?;
    let mut labels = labels_after(&bytes, image_at + image.len() + 2, 4)?;
    let title = labels.remove(0);
    let subtitle = labels.remove(0);
    // The action comes as a link followed by its label when the card links
    // somewhere; a card without a link carries the label alone.
    let (link, action) = match labels.as_slice() {
        [link, action, ..] if link.starts_with('/') => (Some(link.clone()), action.clone()),
        [action, ..] => (first_path_string(&bytes, image_at), action.clone()),
        [] => return None,
    };
    Some(TrendingBanner {
        title,
        subtitle,
        action,
        image,
        link,
    })
}

/// The offset of the first `https://` string whose length byte matches.
fn frame_url(bytes: &[u8]) -> Option<usize> {
    let mut from = 0;
    while let Some(found) = find(&bytes[from..], b"https://") {
        let at = from + found;
        if at >= 2
            && bytes[at - 2] == TAG_URL
            && let Some(text) = read_frame_string(bytes, at)
            && bytes[at - 1] as usize == text.len()
        {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

/// The tag byte X writes before a plain string value.
const TAG_TEXT: u8 = 0x00;

/// The tag byte X writes before a URL value.
const TAG_URL: u8 = 0x0b;

/// The length-prefixed printable string starting at `at`, if there is one.
///
/// `at` points at the first byte of the text; the byte before it is the length
/// and the byte before that is the value's tag. Requiring a known tag is what
/// keeps binary payload bytes from reading as text.
fn read_frame_string(bytes: &[u8], at: usize) -> Option<String> {
    let len_at = at.checked_sub(1)?;
    let tag_at = at.checked_sub(2)?;
    let tag = *bytes.get(tag_at)?;
    if tag != TAG_TEXT && tag != TAG_URL {
        return None;
    }
    let len = *bytes.get(len_at)? as usize;
    if len == 0 || len > MAX_STRING {
        return None;
    }
    let text = bytes.get(at..at + len)?;
    if !text.iter().all(|byte| (0x20..0x7f).contains(byte)) {
        return None;
    }
    String::from_utf8(text.to_vec()).ok()
}

/// Up to `count` printable strings right after `from`, in payload order.
fn labels_after(bytes: &[u8], from: usize, count: usize) -> Option<Vec<String>> {
    let end = (from + LABEL_WINDOW).min(bytes.len());
    let mut labels = Vec::with_capacity(count);
    let mut at = from;
    while at < end && labels.len() < count {
        match read_frame_string(bytes, at) {
            Some(text) if text.len() <= 64 => {
                labels.push(text);
                at += labels.last().map_or(1, String::len) + 1;
            }
            _ => at += 1,
        }
    }
    (labels.len() == count).then_some(labels)
}

/// The first `/`-prefixed path string in the payload, X's in-app link.
fn first_path_string(bytes: &[u8], before: usize) -> Option<String> {
    let mut at = 0;
    while at < before {
        if let Some(text) = read_frame_string(bytes, at)
            && text.starts_with('/')
            && text.len() > 1
            && !text.contains('"')
        {
            return Some(text);
        }
        at += 1;
    }
    debug!("a trending banner carried no link");
    None
}

/// `slice::windows` search without pulling in a matcher crate.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Parses an Explore page (`ExplorePage`) or Explore tab (`GenericTimelineById`)
/// response into the rows the Explore page renders.
///
/// The For You page nests its timeline under `data.explore_page.body`, a tab
/// under `data.timeline`; both carry the same instruction list. Module headers
/// become headings, module items become news stories, timeline trend items
/// become trend rows, and the bottom cursor pages the tab. Frame entries (the
/// sports carousel) carry an opaque Jetfuel payload and are skipped, as are the
/// who-to-follow and posts-for-you modules become account and post rows.
pub fn explore_timeline(v: &Value) -> ExploreTimeline {
    let mut page = ExploreTimeline::default();
    // The page names every feedback choice once, and each row points at them
    // by key; resolving here gives the trend menu its prompts and endpoints.
    let actions = feedback_actions(v);
    for instruction in explore_instructions(v) {
        if let Some(entries) = instruction.get("entries").and_then(Value::as_array) {
            for entry in entries {
                explore_entry(entry, &actions, &mut page);
            }
        } else if let Some(entry) = instruction.get("entry") {
            explore_entry(entry, &actions, &mut page);
        }
    }
    trim_dividers(&mut page.items);
    page
}

/// Keeps the dividers where a cell meets another: drops the trailing one and
/// the duplicate a module followed by the hero card would leave.
fn trim_dividers(items: &mut Vec<ExploreEntry>) {
    while matches!(items.last(), Some(ExploreEntry::Divider)) {
        items.pop();
    }
    let mut previous_was_divider = false;
    items.retain(|item| {
        let is_divider = matches!(item, ExploreEntry::Divider);
        let keep = !(is_divider && previous_was_divider);
        previous_was_divider = is_divider;
        keep
    });
}

/// The Explore settings sheet's state (`guide/get_explore_settings`).
///
/// The endpoint answers the settings at the root; a wrapped response is read
/// from its `settings` member.
pub fn explore_settings(v: &Value) -> ExploreSettings {
    let body =
        if v.get("use_current_location").is_some() || v.get("use_personalized_trends").is_some() {
            v
        } else {
            v.get("settings").unwrap_or(v)
        };
    serde_json::from_value(body.clone()).unwrap_or_default()
}

/// The places the Explore location picker lists
/// (`guide/explore_locations_with_auto_complete`).
pub fn explore_places(v: &Value) -> Vec<ExplorePlace> {
    let Some(values) = v.as_array() else {
        return Vec::new();
    };
    values
        .iter()
        .filter_map(|value| {
            let place: ExplorePlace = serde_json::from_value(value.clone()).ok()?;
            (!place.place_id.is_empty() && !place.name.is_empty()).then_some(place)
        })
        .collect()
}

/// The account's search safety switches (`searchSafetyReadonly`).
pub fn search_settings(v: &Value) -> SearchSettings {
    let body = if v.get("optInFiltering").is_some() || v.get("optInBlocking").is_some() {
        v
    } else {
        v.get("settings").unwrap_or(v)
    };
    serde_json::from_value(body.clone()).unwrap_or_default()
}

/// The sidebar's "What's happening" trends (`ExploreSidebar`).
///
/// The operation answers one timeline whose single module carries the trend
/// rows, feedback choices included; the card shows trends alone, so every
/// other kind of row is skipped.
pub fn explore_sidebar(v: &Value) -> ExploreTimeline {
    let mut page = ExploreTimeline::default();
    let actions = feedback_actions(v);
    for instruction in sidebar_instructions(v) {
        let entries = instruction
            .get("entries")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        for entry in entries {
            let content = entry.get("content").unwrap_or(entry);
            let Some(items) = content.get("items").and_then(Value::as_array) else {
                explore_entry(entry, &actions, &mut page);
                continue;
            };
            // A module's rows keep their feedback under the item wrapper, not
            // under the item content the Explore page uses.
            for item in items {
                let inner = item.get("item").unwrap_or(item);
                let item_content = inner.get("itemContent").unwrap_or(inner);
                if s(item_content, &["itemType"]) == "TimelineTrend" {
                    push_trend(item_content, inner.get("feedbackInfo"), &actions, &mut page);
                }
            }
        }
    }
    page.items
        .retain(|item| matches!(item, ExploreEntry::Trend(_)));
    page
}

/// The sidebar timeline's instruction list, which x-web nests under
/// `explore_sidebar.timeline`.
fn sidebar_instructions(v: &Value) -> Vec<&Value> {
    let found =
        at(v, &["data", "explore_sidebar", "timeline", "instructions"]).and_then(Value::as_array);
    match found {
        Some(instructions) => instructions.iter().collect(),
        None => find_instructions(v),
    }
}

/// The Explore response's instruction list.
///
/// The paths are checked before the generic search, which would otherwise find
/// a nested timeline first (the For You page nests several).
fn explore_instructions(v: &Value) -> Vec<&Value> {
    let found = at(
        v,
        &[
            "data",
            "explore_page",
            "body",
            "initialTimeline",
            "timeline",
            "timeline",
            "instructions",
        ],
    )
    .or_else(|| at(v, &["data", "timeline", "timeline", "instructions"]))
    .and_then(Value::as_array);
    match found {
        Some(instructions) => instructions.iter().collect(),
        None => find_instructions(v),
    }
}

/// Adds the rows one timeline entry contributes.
fn explore_entry(entry: &Value, actions: &[TrendFeedback], page: &mut ExploreTimeline) {
    let content = entry.get("content").unwrap_or(entry);
    match s(content, &["entryType"]) {
        "TimelineTimelineCursor" => {
            if s(content, &["cursorType"]) == "Bottom"
                && let Some(cursor) = text(content, &["value"])
            {
                page.cursor_bottom = Some(cursor);
            }
        }
        "TimelineTimelineModule" => explore_module(content, page),
        _ => {
            let item = content.get("itemContent").unwrap_or(content);
            match s(item, &["itemType"]) {
                "TimelineTrend" => push_trend(item, content.get("feedbackInfo"), actions, page),
                "TimelineTweet" => push_post(item, page),
                "TimelineFrame" => explore_frame(content, item, page),
                _ => {}
            }
        }
    }
}

/// Adds the Trending tab's hero card, and the sports carousel's band when the
/// frame reports one. The carousel's own cards travel as binary values inside
/// the payload, so the frame contributes the shell rather than score rows.
fn explore_frame(content: &Value, item: &Value, page: &mut ExploreTimeline) {
    let component = s(content, &["clientEventInfo", "component"]);
    // The scores carousel keeps its cards in the same opaque encoding, so the
    // page draws the module's shell where the frame sits instead of dropping
    // the band x-web reserves.
    if component.contains("SportsCarousel") {
        // The cards travel as the frame's Jetfuel payload: decode the tiles'
        // status, teams, crests and scores rather than drawing empty shells.
        let payload = s(item, &["payload"]);
        let cards: Vec<ScoreCard> = if payload.is_empty() {
            Vec::new()
        } else {
            STANDARD
                .decode(payload)
                .ok()
                .map(|bytes| super::jetfuel::decode_sports(&bytes))
                .unwrap_or_default()
                .into_iter()
                .map(|game| ScoreCard {
                    id: game.id,
                    status: game.status,
                    time: game.time,
                    clock: game.clock,
                    teams: game
                        .teams
                        .into_iter()
                        .map(|team| ScoreTeam {
                            name: team.name,
                            score: team.score,
                            logo: team.logo,
                        })
                        .collect(),
                })
                .collect()
        };
        page.items.push(ExploreEntry::Scores(cards));
        page.items.push(ExploreEntry::Divider);
        return;
    }
    if component != "TrendingJetfuelGlobalTrending" {
        debug!("skipping the Explore frame {component}");
        return;
    }
    match trending_banner(s(item, &["payload"])) {
        Some(banner) => {
            page.items.push(ExploreEntry::Banner(banner));
            page.items.push(ExploreEntry::Divider);
        }
        None => debug!("the global trending banner payload could not be read"),
    }
}

/// Adds a module's heading and its rows, skipping modules that hold no row this
/// page can draw (who to follow, for example).
fn explore_module(content: &Value, page: &mut ExploreTimeline) {
    let mut rows: Vec<ExploreEntry> = Vec::new();
    for item in content
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let inner = item.get("item").unwrap_or(item);
        let item_content = inner.get("itemContent").unwrap_or(inner);
        match s(item_content, &["itemType"]) {
            "TimelineTrend" => {
                if let Some(story) = news_story(item_content) {
                    rows.push(ExploreEntry::Story(story));
                }
            }
            "TimelineTweet" => {
                if let Some(post) = tweet_post(item_content) {
                    rows.push(ExploreEntry::Post(post));
                }
            }
            "TimelineUser" => {
                if let Some(user) = module_user(item_content) {
                    rows.push(ExploreEntry::User(user));
                }
            }
            _ => {}
        }
    }
    if rows.is_empty() {
        return;
    }
    if let Some(heading) = text(content, &["header", "text"]) {
        page.items.push(ExploreEntry::Heading(heading));
    }
    page.items.extend(rows);
    if let Some(label) = text(content, &["footer", "text"]) {
        // The footer's landing link says where the module continues; x-web's
        // only Explore footer (Who to follow) points at the Connect-people page.
        let link = text(content, &["footer", "landingUrl", "url"]);
        page.items.push(ExploreEntry::ShowMore { label, link });
    }
    page.items.push(ExploreEntry::Divider);
}

/// Adds the post a `TimelineTweet` timeline item carries ("Posts for you").
fn push_post(item: &Value, page: &mut ExploreTimeline) {
    if let Some(post) = tweet_post(item) {
        page.items.push(ExploreEntry::Post(post));
    }
}

/// The account of a `TimelineUser` item ("Who to follow"), or `None` when the
/// item carries no user or no handle.
fn module_user(item: &Value) -> Option<User> {
    let result = at(item, &["user_results", "result"])?;
    let user = user(result);
    if user.screen_name.is_empty() {
        debug!("skipping a suggested account without a handle");
        return None;
    }
    Some(user)
}

/// The post of a `TimelineTweet` item, or `None` when it carries no readable
/// tweet results.
fn tweet_post(item: &Value) -> Option<Post> {
    let result = at(item, &["tweet_results", "result"]);
    let post = result.and_then(post);
    if post.is_none() {
        debug!("skipping an Explore post without readable tweet results");
    }
    post
}
/// One "Today's News" story from a trend item, or `None` when it has no title.
fn news_story(item: &Value) -> Option<NewsStory> {
    let title = text(item, &["name"]).filter(|title| !title.is_empty())?;
    let avatars = at(item, &["social_context", "contextImageUrls"])
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let thumbnail = text(item, &["thumbnail_image", "original_img_url"]).or_else(|| {
        at(item, &["images"])
            .and_then(Value::as_array)
            .and_then(|images| images.first())
            .and_then(|image| text(image, &["url"]))
    });
    Some(NewsStory {
        id: trend_deep_link_id(item).unwrap_or_default(),
        title,
        context: text(item, &["social_context", "text"]).unwrap_or_default(),
        avatars,
        thumbnail,
    })
}

/// A trend's post count as a number: the v1 trends endpoint sends an integer
/// and a numeric string decodes the same way. Zero and negatives are "no count".
fn count_number(value: &Value) -> Option<i64> {
    let count = value.as_i64().or_else(|| {
        value
            .as_str()
            .map(|text| text.replace(',', ""))
            .and_then(|text| text.parse().ok())
    })?;
    (count > 0).then_some(count)
}

/// Adds one trend row, keeping X's context line, rank and feedback choices as
/// it sent them.
fn push_trend(
    item: &Value,
    feedback_info: Option<&Value>,
    actions: &[TrendFeedback],
    page: &mut ExploreTimeline,
) {
    let Some(name) = text(item, &["name"]).filter(|name| !name.is_empty()) else {
        debug!("skipping an Explore trend without a name");
        return;
    };
    page.items.push(ExploreEntry::Trend(Trend {
        name,
        category: text(item, &["trend_metadata", "domain_context"]),
        post_count: None,
        rank: text(item, &["rank"])
            .and_then(|rank| rank.parse().ok())
            .unwrap_or(0),
        query: trend_search_query(item),
        feedback: row_feedback(feedback_info, actions),
        feedback_metadata: feedback_info.and_then(|info| text(info, &["feedbackMetadata"])),
    }));
}

/// The feedback choices one row points at, in the order the payload named them.
fn row_feedback(info: Option<&Value>, actions: &[TrendFeedback]) -> Vec<TrendFeedback> {
    let Some(keys) = info
        .and_then(|info| info.get("feedbackKeys"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    keys.iter()
        .filter_map(Value::as_str)
        .filter_map(|key| actions.iter().find(|action| action.key == key).cloned())
        .collect()
}

/// The page's feedback action table: `responseObjects.feedbackActions`.
fn feedback_actions(v: &Value) -> Vec<TrendFeedback> {
    let Some(actions) = find_key(v, "feedbackActions").and_then(Value::as_array) else {
        return Vec::new();
    };
    actions
        .iter()
        .filter_map(|action| {
            let value = action.get("value")?;
            Some(TrendFeedback {
                key: s(action, &["key"]).to_owned(),
                prompt: text(value, &["prompt"]).unwrap_or_default(),
                confirmation: text(value, &["confirmation"]).unwrap_or_default(),
                feedback_type: text(value, &["feedbackType"]).unwrap_or_default(),
                endpoint: text(value, &["feedbackUrl"]).unwrap_or_default(),
            })
        })
        .filter(|action| !action.endpoint.is_empty())
        .collect()
}

/// The first value stored under `key` anywhere in the payload.
fn find_key<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    if let Some(found) = v.get(key) {
        return Some(found);
    }
    match v {
        Value::Array(values) => values.iter().find_map(|value| find_key(value, key)),
        Value::Object(map) => map.values().find_map(|value| find_key(value, key)),
        _ => None,
    }
}

/// The query a trend row's `twitter://search/?query=…` deep link carries.
///
/// x-web routes a trend through its own search URL, which spells hashtags and
/// non-ASCII names percent-encoded; the row keeps the readable name, so the
/// query is decoded here and only used when the row is opened.
fn trend_search_query(item: &Value) -> Option<String> {
    let url = text(item, &["trend_url", "url"])
        .or_else(|| text(item, &["trend_metadata", "url", "url"]))?;
    let (_, params) = url.split_once('?')?;
    let query = params
        .split('&')
        .find_map(|pair| pair.strip_prefix("query="))?;
    let decoded = percent_decode(query);
    (!decoded.is_empty()).then_some(decoded)
}

/// Decodes the percent escapes and `+` signs a query string carries.
///
/// The escapes describe bytes, so a UTF-8 name ("Sch%C3%B6nen+1") decodes to
/// its characters rather than to one char per byte.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut ix = 0;
    while ix < bytes.len() {
        match bytes[ix] {
            b'+' => {
                out.push(b' ');
                ix += 1;
            }
            b'%' if ix + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[ix + 1..ix + 3]).unwrap_or("");
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte);
                    ix += 3;
                } else {
                    out.push(b'%');
                    ix += 1;
                }
            }
            byte => {
                out.push(byte);
                ix += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The trend id from a row's `twitter://trending/<id>` deep link.
fn trend_deep_link_id(item: &Value) -> Option<String> {
    let url = text(item, &["trend_url", "url"])
        .or_else(|| text(item, &["trend_metadata", "url", "url"]))?;
    url.rsplit('/').next().map(str::to_owned)
}

/// Parses the legacy `dm/inbox_initial_state.json` payload into conversation
/// rows, newest activity first: each carries its other participant, its recent
/// messages in thread order and the unread flag.
///
/// The endpoint nests everything under `inbox_initial_state`; an inbox that
/// answers without that key (or without conversations) yields nothing, which
/// the messages page renders as its unavailable state.
/// Parses the encrypted `XChat` inbox page into conversation rows.
///
/// Each item's `conversation_detail` names the participants; the newest
/// message is a `latest_message_events` entry whose envelope carries the
/// preview text in clear (see [`crate::chat::envelope`]).
/// The field ids `XChat`'s event envelopes tag, as the inbox capture shows
/// them: 1 names the conversation, 3 the sender, 6 the millisecond timestamp
/// and 0x0100 the preview text, which arrives in clear.
const EVENT_CONVERSATION: u16 = 1;
const EVENT_SENDER: u16 = 3;
const EVENT_TIMESTAMP: u16 = 6;
const EVENT_PREVIEW: u16 = 0x0100;

/// One decoded event envelope.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Event {
    conversation_id: Option<String>,
    sender_id: String,
    timestamp_ms: Option<u64>,
    text: String,
}

/// Decodes one base64 event envelope: tagged strings (`0x0b`, u16 field id,
/// u32 length) and empties (`0x0c`).
fn decode_event(event: &str) -> Option<Event> {
    use base64::Engine as _;
    let bytes = STANDARD.decode(event.trim()).ok()?;
    let mut at = 0;
    let mut fields: Vec<(u16, String)> = Vec::new();
    while at + 7 <= bytes.len() {
        let tag = bytes[at];
        if tag == 0x0c {
            at += 3;
            continue;
        }
        if tag != 0x0b {
            at += 1;
            continue;
        }
        let id = u16::from_be_bytes([bytes[at + 1], bytes[at + 2]]);
        let len = u32::from_be_bytes([bytes[at + 3], bytes[at + 4], bytes[at + 5], bytes[at + 6]])
            as usize;
        if at + 7 + len > bytes.len() {
            break;
        }
        let value = String::from_utf8_lossy(&bytes[at + 7..at + 7 + len]).into_owned();
        fields.push((id, value));
        at += 7 + len;
    }
    let field = |want: u16| {
        fields
            .iter()
            .find(|(id, _)| *id == want)
            .map(|(_, value)| value.clone())
    };
    let conversation_id = field(EVENT_CONVERSATION)
        .filter(|value| looks_like_conversation_id(value))
        .or_else(|| {
            fields
                .iter()
                .map(|(_, value)| value)
                .find(|value| looks_like_conversation_id(value))
                .cloned()
        });
    let text = field(EVENT_PREVIEW).or_else(|| {
        fields
            .iter()
            .map(|(_, value)| value)
            .filter(|value| value.contains(' ') && !looks_like_conversation_id(value))
            .max_by_key(|value| value.len())
            .cloned()
    })?;
    Some(Event {
        conversation_id,
        sender_id: field(EVENT_SENDER).unwrap_or_default(),
        timestamp_ms: field(EVENT_TIMESTAMP).and_then(|value| value.parse().ok()),
        text,
    })
}

/// Whether a value names a conversation: `XChat` joins the two account ids with
/// a colon (`<id>:<id>`); the web route joins them with a hyphen.
fn looks_like_conversation_id(value: &str) -> bool {
    let Some((left, right)) = value.split_once(':') else {
        return false;
    };
    !left.is_empty()
        && !right.is_empty()
        && left.chars().all(|c| c.is_ascii_digit())
        && right.chars().all(|c| c.is_ascii_digit())
}
pub fn xchat_inbox(v: &Value, viewer_id: &str) -> Vec<Conversation> {
    let page = v
        .pointer("/data/get_initial_chat_page")
        .unwrap_or(&Value::Null);
    // The 2026 build lists events, not conversations: each envelope names its
    // conversation, and the rows are grouped here. The older capture had an
    // `items[]` array instead, kept as the fallback below.
    if let Some(events) = page.get("encoded_message_events").and_then(Value::as_array) {
        return inbox_from_events(page, events, viewer_id);
    }
    inbox_from_items(page, viewer_id)
}

/// The rows of the event-page shape: group the decoded envelopes by the
/// conversation they name, keep the newest event per conversation and use its
/// sender and preview. Only message requests carry a user `core` in this
/// payload, so other senders fall back to their id.
fn inbox_from_events(page: &Value, events: &[Value], _viewer_id: &str) -> Vec<Conversation> {
    let users = event_page_users(page);
    let mut latest: std::collections::BTreeMap<String, (Event, User)> =
        std::collections::BTreeMap::new();
    for raw in events.iter().filter_map(Value::as_str) {
        let Some(event) = decode_event(raw) else {
            continue;
        };
        if event.text.trim().is_empty() {
            continue;
        }
        let Some(id) = event.conversation_id.clone() else {
            continue;
        };
        let participant = users
            .iter()
            .find(|user| user.id == event.sender_id)
            .cloned()
            .unwrap_or_else(|| User {
                id: event.sender_id.clone(),
                ..User::default()
            });
        let newer = latest.get(&id).is_none_or(|(seen, _)| {
            seen.timestamp_ms.unwrap_or(0) <= event.timestamp_ms.unwrap_or(0)
        });
        if newer {
            latest.insert(id, (event, participant));
        }
    }
    let mut rows: Vec<Conversation> = latest
        .into_iter()
        .map(|(id, (event, participant))| Conversation {
            id,
            participant: participant.clone(),
            participants: vec![participant.clone()],
            messages: vec![DirectMessage {
                sender: participant,
                text: event.text,
                created_at: event
                    .timestamp_ms
                    .map(|ms| epoch_ms_label(&ms.to_string()))
                    .unwrap_or_default(),
                ..DirectMessage::default()
            }],
            xchat: true,
            ..Conversation::default()
        })
        .collect();
    rows.sort_by(|left, right| {
        let newest = |row: &Conversation| {
            row.messages
                .last()
                .map(|message| message.created_at.clone())
                .unwrap_or_default()
        };
        newest(right).cmp(&newest(left))
    });
    rows
}

/// The users the event page names: only message requests carry a `core`.
fn event_page_users(page: &Value) -> Vec<User> {
    let Some(list) = page
        .pointer("/message_requests_info/relevant_users_results")
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|entry| {
            let result = entry.get("result").unwrap_or(&Value::Null);
            let id = result.get("rest_id").and_then(Value::as_str)?;
            Some(User {
                id: id.to_owned(),
                name: result
                    .pointer("/core/name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                screen_name: result
                    .pointer("/core/screen_name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                avatar_url: result
                    .pointer("/avatar/image_url")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                ..User::default()
            })
        })
        .collect()
}

/// The accounts from a batched v1.1 `users/lookup` answer.
///
/// `XChat`'s inbox only carries account ids, so the page resolves them through
/// the same lookup the web client uses; the answer is an array of user
/// objects with `id_str`, `name`, `screen_name` and
/// `profile_image_url_https`.
pub fn users_lookup(v: &Value) -> Vec<User> {
    let Some(list) = v.as_array() else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|entry| {
            let id = entry
                .get("id_str")
                .and_then(Value::as_str)
                .or_else(|| entry.get("id").and_then(Value::as_str))?;
            Some(User {
                id: id.to_owned(),
                name: entry
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                screen_name: entry
                    .get("screen_name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                avatar_url: entry
                    .get("profile_image_url_https")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                verified: entry
                    .get("verified")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                ..User::default()
            })
        })
        .collect()
}
/// The member ids `GetUsersByIdsForXChat` answers with.
///
/// The payload says only whether each id exists - no names or handles - so a
/// member is a bare account row here.
pub fn xchat_members(v: &Value) -> Vec<User> {
    let Some(entries) = v
        .pointer("/data/get_member_results/results")
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            let found = entry.get("status").and_then(Value::as_str) == Some("Found");
            let id = entry.get("id").and_then(Value::as_str).or_else(|| {
                entry
                    .pointer("/member_results/rest_id")
                    .and_then(Value::as_str)
            })?;
            found.then(|| User {
                id: id.to_owned(),
                ..User::default()
            })
        })
        .collect()
}
/// The rows of the 2024-2025 capture: `items[].conversation_detail`.
fn inbox_from_items(page: &Value, viewer_id: &str) -> Vec<Conversation> {
    let Some(items) = page.get("items").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for item in items {
        let Some(detail) = item.get("conversation_detail") else {
            continue;
        };
        let Some(id) = detail.get("conversation_id").and_then(Value::as_str) else {
            continue;
        };
        let mut participants = Vec::new();
        if let Some(list) = detail.get("participants_results").and_then(Value::as_array) {
            for entry in list {
                let rest_id = entry
                    .get("rest_id")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if rest_id == viewer_id {
                    continue;
                }
                let result = entry.get("result").unwrap_or(&Value::Null);
                participants.push(User {
                    id: rest_id.to_owned(),
                    name: result
                        .pointer("/core/name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    screen_name: result
                        .pointer("/core/screen_name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    avatar_url: result
                        .pointer("/avatar/image_url")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    ..User::default()
                });
            }
        }
        let Some(participant) = participants.first().cloned() else {
            continue;
        };
        let preview = detail
            .get("latest_message_events")
            .and_then(Value::as_array)
            .and_then(|events| events.first())
            .and_then(Value::as_str)
            .and_then(decode_event)
            .map(|event| (event.text, event.timestamp_ms));
        let messages = preview
            .into_iter()
            .map(|(text, timestamp)| DirectMessage {
                sender: participant.clone(),
                text,
                created_at: timestamp
                    .map(|ms| epoch_ms_label(&ms.to_string()))
                    .unwrap_or_default(),
                ..DirectMessage::default()
            })
            .collect();
        rows.push(Conversation {
            id: id.to_owned(),
            participant,
            participants,
            messages,
            xchat: true,
            ..Conversation::default()
        });
    }
    rows
}
pub fn dm_inbox(v: &Value, viewer_id: &str) -> Vec<Conversation> {
    let state = v.get("inbox_initial_state").unwrap_or(v);
    let users = state.get("users").unwrap_or(&Value::Null);
    // The inbox lists each conversation's recent messages as timeline
    // entries rather than inside the conversation object, so merge them in.
    let entries = dm_entries_messages(state, users, viewer_id);
    let mut conversations: Vec<Conversation> = dm_conversations(state)
        .into_iter()
        .filter_map(|(key, raw)| conversation_row(raw, &key, users, viewer_id, &entries))
        .collect();
    // The entries list is X's own inbox order (newest activity first); the
    // conversations map is unordered, so use the entries when they name any.
    let mut ordered: Vec<Conversation> = Vec::with_capacity(conversations.len());
    for id in dm_entry_order(state) {
        if let Some(ix) = conversations
            .iter()
            .position(|conversation| conversation.id == id)
        {
            ordered.push(conversations.remove(ix));
        }
    }
    if ordered.is_empty() {
        ordered = conversations;
        ordered.sort_by(|a, b| newest_time(b).cmp(newest_time(a)));
    } else {
        ordered.append(&mut conversations);
    }
    ordered
}

/// Parses one dm/conversation/{id}.json payload into a thread with its
/// participant and the oldest entry id that pages further back, if any.
pub fn dm_conversation(v: &Value, viewer_id: &str) -> (Conversation, Option<String>) {
    let state = v
        .get("conversation_timeline")
        .or_else(|| v.get("conversation"))
        .unwrap_or(v);
    let users = state.get("users").unwrap_or(&Value::Null);
    let infos = dm_conversations(state);
    let id = dm_conversation_id(state, &infos);
    let messages = dm_thread_messages(state, users, viewer_id);
    let info = infos
        .iter()
        .find(|(key, _)| *key == id)
        .map(|(_, raw)| *raw);
    let participant = info.map_or_else(
        || dm_message_participant(&messages),
        |raw| dm_participant(raw, users, viewer_id, &messages),
    );
    let unread = info.is_some_and(|raw| dm_unread(raw, &messages));
    let read_cursor = info.and_then(|raw| dm_read_cursor(raw, viewer_id));
    let cursor = if s(state, &["status"]) == "AT_END" {
        None
    } else {
        text(state, &["min_entry_id"]).or_else(|| text(state, &["cursor"]))
    };
    (
        Conversation {
            id,
            participant,
            participants: info.map_or_else(
                || dm_message_participants(&messages),
                |raw| dm_participants(raw, users, viewer_id),
            ),
            messages,
            unread,
            request: dm_request(info),
            xchat: false,
            read_cursor,
        },
        cursor,
    )
}

/// The newest message's timestamp of a conversation, for sorting the inbox.
fn newest_time(conversation: &Conversation) -> &str {
    conversation
        .messages
        .last()
        .map_or("", |message| message.created_at.as_str())
}

/// The conversation objects of an inbox or timeline: a map keyed by id, or an
/// array whose items name their own `conversation_id`.
fn dm_conversations(state: &Value) -> Vec<(String, &Value)> {
    match state.get("conversations") {
        Some(Value::Object(map)) => map
            .iter()
            .map(|(key, raw)| {
                let id = text(raw, &["conversation_id"]).unwrap_or_else(|| key.clone());
                (id, raw)
            })
            .collect(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|raw| {
                text(raw, &["conversation_id"])
                    .or_else(|| text(raw, &["id"]))
                    .map(|id| (id, raw))
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The conversation ids in inbox entry order: each entry names either a
/// conversation or its latest message.
fn dm_entry_order(state: &Value) -> Vec<String> {
    let mut order: Vec<String> = Vec::new();
    for entry in state
        .get("entries")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let id = text(entry, &["conversation", "id"])
            .or_else(|| text(entry, &["conversation_id"]))
            .or_else(|| text(entry, &["message", "conversation_id"]))
            .or_else(|| text(entry, &["message", "message_data", "conversation_id"]));
        if let Some(id) = id
            && !order.contains(&id)
        {
            order.push(id);
        }
    }
    order
}

/// Messages carried by the inbox timeline entries, each with the id of the
/// conversation it belongs to.
fn dm_entries_messages(
    state: &Value,
    users: &Value,
    viewer_id: &str,
) -> Vec<(String, DirectMessage)> {
    state
        .get("entries")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let conversation_id = text(entry, &["message", "conversation_id"])
                .or_else(|| text(entry, &["message", "message_data", "conversation_id"]))
                .or_else(|| text(entry, &["conversation_id"]))?;
            let message = dm_message(entry, users, viewer_id)?;
            Some((conversation_id, message))
        })
        .collect()
}

/// One conversation row from the inbox, skipped when it has no readable
/// messages (an unsupported or XChat-only thread).
fn conversation_row(
    raw: &Value,
    fallback_id: &str,
    users: &Value,
    viewer_id: &str,
    entries: &[(String, DirectMessage)],
) -> Option<Conversation> {
    let id = text(raw, &["conversation_id"])
        .or_else(|| text(raw, &["id"]))
        .unwrap_or_else(|| fallback_id.to_owned());
    if id.is_empty() {
        return None;
    }
    let mut messages = dm_messages(raw.get("messages"), users, viewer_id);
    for (conversation_id, message) in entries {
        if *conversation_id == id && !messages.iter().any(|seen| seen.id == message.id) {
            messages.push(message.clone());
        }
    }
    messages.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    if messages.is_empty() {
        debug!("skipping a direct-message conversation without readable messages");
        return None;
    }
    let participant = dm_participant(raw, users, viewer_id, &messages);
    let participants = dm_participants(raw, users, viewer_id);
    let unread = dm_unread(raw, &messages);
    let read_cursor = dm_read_cursor(raw, viewer_id);
    Some(Conversation {
        id,
        participant,
        participants,
        messages,
        unread,
        request: dm_request(Some(raw)),
        xchat: false,
        read_cursor,
    })
}

/// Whether the conversation's payload files it as a message request: X marks
/// the requested threads untrusted.
fn dm_request(raw: Option<&Value>) -> bool {
    raw.is_some_and(|raw| matches!(raw.get("trusted").and_then(Value::as_bool), Some(false)))
}

/// The id of a conversation payload: its own field, else the timeline's
/// conversation info, else its first entry.
fn dm_conversation_id(state: &Value, infos: &[(String, &Value)]) -> String {
    text(state, &["id"])
        .or_else(|| text(state, &["conversation_id"]))
        .or_else(|| infos.first().map(|(id, _)| id.clone()))
        .or_else(|| {
            state
                .get("entries")
                .and_then(Value::as_array)
                .and_then(|entries| {
                    entries.iter().find_map(|entry| {
                        text(entry, &["message", "conversation_id"])
                            .or_else(|| text(entry, &["conversation_id"]))
                    })
                })
        })
        .unwrap_or_default()
}

/// Messages from a conversation timeline: the "messages" array plus the
/// "message" entry of each timeline entry, merged into thread order.
fn dm_thread_messages(state: &Value, users: &Value, viewer_id: &str) -> Vec<DirectMessage> {
    let mut messages = dm_messages(state.get("messages"), users, viewer_id);
    for message in dm_messages(state.get("entries"), users, viewer_id) {
        if !messages.iter().any(|seen| seen.id == message.id) {
            messages.push(message);
        }
    }
    messages.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    messages
}

/// Parses a list of messages into thread order, dropping duplicates.
fn dm_messages(raw: Option<&Value>, users: &Value, viewer_id: &str) -> Vec<DirectMessage> {
    let mut messages: Vec<DirectMessage> = raw
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|message| dm_message(message, users, viewer_id))
        .collect();
    messages.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    messages.dedup_by(|a, b| a.id == b.id);
    messages
}

/// One direct message: the body expanded from its entities, the sender
/// resolved from the users map, and whether the viewer sent it.
fn dm_message(raw: &Value, users: &Value, viewer_id: &str) -> Option<DirectMessage> {
    // Timeline entries wrap the message as {"message": {...}}, while an
    // inbox conversation keeps its messages directly.
    let raw = raw
        .get("message")
        .filter(|inner| inner.is_object())
        .unwrap_or(raw);
    let id = text(raw, &["id"]).or_else(|| text(raw, &["id_str"]))?;
    let data = raw.get("message_data").unwrap_or(raw);
    let body = text(data, &["text"])
        .map(|text| expand_links(&unescape(&text), data))
        .unwrap_or_default();
    // The sender id sits on the message in the inbox payload and inside
    // message_data in the conversation timeline; both shapes are accepted.
    let sender_id = text(raw, &["sender_id"])
        .or_else(|| text(raw, &["sender", "id_str"]))
        .or_else(|| text(raw, &["sender", "id"]))
        .or_else(|| text(data, &["sender_id"]))
        .or_else(|| text(data, &["sender", "id_str"]))
        .unwrap_or_default();
    let sender = raw
        .get("sender")
        .filter(|sender| sender.is_object())
        .map(user)
        .filter(|sender| !sender.screen_name.is_empty() || !sender.name.is_empty())
        .or_else(|| dm_user(users, &sender_id))
        .unwrap_or_default();
    let created_at = dm_timestamp(raw, data);
    let mine = !viewer_id.is_empty()
        && (sender_id == viewer_id || (!sender.id.is_empty() && sender.id == viewer_id));
    Some(DirectMessage {
        id,
        sender,
        text: body,
        created_at,
        mine,
        attachments: dm_attachments(data),
    })
}

/// The message timestamp as an RFC 3339 instant.
///
/// The inbox sends epoch milliseconds in `message.time` while
/// `message_data.time` carries the instant, and the conversation timeline may
/// use either, so the
/// first parseable candidate wins. Normalising here keeps thread ordering and
/// the relative labels consistent.
fn dm_timestamp(raw: &Value, data: &Value) -> String {
    let candidates: Vec<String> = [text(raw, &["time"]), text(data, &["time"])]
        .into_iter()
        .flatten()
        .collect();
    for candidate in &candidates {
        if DateTime::parse_from_rfc3339(candidate).is_ok() {
            return candidate.clone();
        }
    }
    for candidate in &candidates {
        if let Some(instant) = epoch_millis(candidate) {
            return instant.to_rfc3339_opts(SecondsFormat::Millis, true);
        }
    }
    candidates.into_iter().next().unwrap_or_default()
}

/// The instant an epoch-millisecond string names, if it is one.
fn epoch_millis(value: &str) -> Option<DateTime<Utc>> {
    if value.len() < 12 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value
        .parse::<i64>()
        .ok()
        .and_then(DateTime::<Utc>::from_timestamp_millis)
}

/// Resolves a participant or message sender from the payload's users map (or
/// array), rejecting entries without a name or handle.
fn dm_user(users: &Value, id: &str) -> Option<User> {
    if id.is_empty() {
        return None;
    }
    let raw = users.get(id).or_else(|| {
        users.as_array()?.iter().find(|raw| {
            s(raw, &["id_str"]) == id || s(raw, &["user_id"]) == id || s(raw, &["id"]) == id
        })
    })?;
    let user = user(raw);
    (!user.screen_name.is_empty() || !user.name.is_empty()).then_some(user)
}

/// The attachments a message payload carries.
///
/// The legacy shape nests them under `message_data.attachment` with one key
/// per kind (`photo`, `video`, `card`, `sticker`); a media kind wraps the same
/// media object a post carries, so `media_item` reads it, and a kind the
/// bubble cannot draw keeps its name for the label.
fn dm_attachments(data: &Value) -> Vec<MessageAttachment> {
    let Some(attachment) = data.get("attachment").filter(|value| value.is_object()) else {
        return Vec::new();
    };
    attachment
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, raw)| raw.is_object())
        .map(|(kind, raw)| dm_attachment(kind, raw))
        .collect()
}

/// One attachment: the media it draws, the link card it names, or just the
/// kind the bubble labels.
fn dm_attachment(kind: &str, raw: &Value) -> MessageAttachment {
    let fallback = match kind {
        "photo" => MediaKind::Photo,
        "animated_gif" | "gif" => MediaKind::Gif,
        _ => MediaKind::Video,
    };
    let media = matches!(kind, "photo" | "video" | "animated_gif" | "gif").then(|| {
        let object = raw
            .get("media")
            .filter(|value| value.is_object())
            .unwrap_or(raw);
        media_item(object, fallback)
    });
    // A media object without a poster or playable URL draws nothing, so the
    // bubble falls back to the label instead of an empty frame.
    let media = media.filter(|media| {
        !media.url.is_empty()
            || media
                .preview_url
                .as_deref()
                .is_some_and(|url| !url.is_empty())
    });
    let card = (kind == "card").then(|| LinkCard {
        // A direct-message card carries no card name; the bubble draws it as a
        // plain link preview.
        name: String::from("summary"),
        kind: CardKind::Small,
        url: text(raw, &["url"])
            .or_else(|| text(raw, &["attachment_url"]))
            .unwrap_or_default(),
        domain: text(raw, &["domain"]).unwrap_or_default(),
        title: text(raw, &["title"]).unwrap_or_default(),
        description: text(raw, &["description"]),
        image_url: text(raw, &["image_url"]),
        image_aspect: None,
    });
    MessageAttachment {
        kind: kind.to_owned(),
        media,
        card,
    }
}

/// The participants of a conversation other than the viewer, in payload order.
fn dm_participants(raw: &Value, users: &Value, viewer_id: &str) -> Vec<User> {
    raw.get("participants")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|participant| {
            let id = text(participant, &["user_id"]).or_else(|| text(participant, &["id"]))?;
            if !viewer_id.is_empty() && id == viewer_id {
                return None;
            }
            dm_user(users, &id)
        })
        .collect()
}

/// The other side of a conversation: the first participant that is not the
/// viewer, or a joined group name when there are several.
fn dm_participant(raw: &Value, users: &Value, viewer_id: &str, messages: &[DirectMessage]) -> User {
    let mut others = dm_participants(raw, users, viewer_id).into_iter();
    let Some(first) = others.next() else {
        return dm_message_participant(messages);
    };
    let rest: Vec<User> = others.collect();
    if rest.is_empty() {
        return first;
    }
    let mut group = first;
    group.name = std::iter::once(group.name.clone())
        .chain(rest.iter().map(|user| user.name.clone()))
        .collect::<Vec<_>>()
        .join(", ");
    group.screen_name = String::new();
    group
}

/// The participants inferred from the messages when the payload omits the
/// participant list: every distinct sender that is not the viewer.
fn dm_message_participants(messages: &[DirectMessage]) -> Vec<User> {
    let mut users: Vec<User> = Vec::new();
    for sender in messages
        .iter()
        .filter(|message| !message.mine)
        .map(|message| &message.sender)
    {
        if sender.screen_name.is_empty() && sender.name.is_empty() {
            continue;
        }
        let duplicate = users.iter().any(|seen| {
            (!seen.id.is_empty() && seen.id == sender.id)
                || seen.screen_name.eq_ignore_ascii_case(&sender.screen_name)
        });
        if !duplicate {
            users.push(sender.clone());
        }
    }
    users
}

/// The participant inferred from the messages when the payload omits the
/// participant list.
fn dm_message_participant(messages: &[DirectMessage]) -> User {
    messages
        .iter()
        .find(|message| {
            !message.mine
                && (!message.sender.screen_name.is_empty() || !message.sender.name.is_empty())
        })
        .or_else(|| messages.last())
        .map(|message| message.sender.clone())
        .unwrap_or_default()
}

/// The newest message id the other participants have read.
///
/// `participants[].last_read_event_id` is per participant, so a group counts
/// as having read a message only once every other participant has: the cursor
/// is the oldest of theirs.
fn dm_read_cursor(raw: &Value, viewer_id: &str) -> Option<String> {
    let participants = raw.get("participants").and_then(Value::as_array)?;
    let mut oldest: Option<String> = None;
    for participant in participants {
        let user_id = text(participant, &["user_id"]).unwrap_or_default();
        if user_id == viewer_id {
            continue;
        }
        let read = text(participant, &["last_read_event_id"]).unwrap_or_default();
        if read.is_empty() {
            continue;
        }
        oldest = Some(match oldest {
            Some(current) if newer_than(&current, &read) => read,
            Some(current) => current,
            None => read,
        });
    }
    oldest
}
/// Whether the newest message is unread: newer than `last_read_event_id` and
/// not sent by the viewer.
fn dm_unread(raw: &Value, messages: &[DirectMessage]) -> bool {
    let Some(last_read) = text(raw, &["last_read_event_id"]).filter(|id| !id.is_empty()) else {
        return false;
    };
    messages
        .last()
        .is_some_and(|message| !message.mine && newer_than(&message.id, &last_read))
}

/// Whether id a sorts after id b; both are decimal snowflakes when the
/// payload is well formed.
fn newer_than(a: &str, b: &str) -> bool {
    if let (Ok(newer), Ok(older)) = (a.parse::<u128>(), b.parse::<u128>()) {
        return newer > older;
    }
    a > b
}

/// "March 2011" from an ISO date ("2011-03-08T...").
fn month_year_of_date(date: &str) -> String {
    let mut parts = date.split('-');
    let year = parts.next().unwrap_or_default();
    let month: u8 = parts.next().and_then(|m| m.parse().ok()).unwrap_or(1);
    format!("{} {year}", month_name(month))
}

/// "March 2011" from epoch seconds.
fn month_year(seconds: i64) -> String {
    let date = DateTime::from_timestamp(seconds, 0)
        .map(|date| date.format("%Y-%m").to_string())
        .unwrap_or_default();
    month_year_of_date(&date)
}

/// The English month name, as the About screen prints it.
fn month_name(month: u8) -> &'static str {
    match month {
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "January",
    }
}

pub fn account_about(v: &Value) -> AccountAbout {
    let result = v
        .pointer("/data/user_result_by_screen_name/result")
        .unwrap_or(v);
    let about = at(result, &["about_profile"]);
    // X sends these stamps as numbers or strings, depending on the shape.
    let number = |value: &Value| {
        value
            .as_i64()
            .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
    };
    let verified = at(
        result,
        &["verification_info", "reason", "verified_since_msec"],
    )
    .and_then(number)
    .filter(|msec| *msec > 0)
    .map(|msec| month_year(msec / 1000))
    .or_else(|| {
        at(
            result,
            &["verification_info", "reason", "override_verified_year"],
        )
        .and_then(number)
        .map(|year| year.to_string())
    });
    let text = |path: &[&str]| {
        at(result, path)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    AccountAbout {
        user: user(result),
        joined: text(&["core", "created_at"])
            .or_else(|| text(&["created_at"]))
            .map(|date| month_year_of_date(&date)),
        based_in: text(&["about_profile", "account_based_in"]),
        based_in_accurate: about
            .and_then(|about| at(about, &["location_accurate"]))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        learn_more_url: text(&["about_profile", "learn_more_url"]),
        verified_since: verified,
        id_verified: at(result, &["verification_info", "is_identity_verified"])
            .and_then(Value::as_bool)
            .unwrap_or(false),
        affiliate: text(&["about_profile", "affiliate_username"]),
        source: text(&["about_profile", "source"]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ext_alt_text_is_the_photo_description() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/photo_description.json"))
                .unwrap();
        let media = media_item(&fixture, MediaKind::Photo);
        assert_eq!(media.kind, MediaKind::Photo);
        assert_eq!(
            media.alt_text.as_deref(),
            Some("A paved road leads into a mountain valley. Dark slopes frame the low clouds.")
        );
    }
    /// A home conversation module the way x-web shapes one: two posts plus the
    /// trailing `ShowMoreThreads` cursor prompt.
    fn conversation_module(prompt: Option<&str>) -> Value {
        let mut items = vec![
            json!({"entryId": "home-conversation-1-tweet-11", "item": {"itemContent": {
                "tweet_results": {"result": {"rest_id": "11", "legacy": {"full_text": "root"}}},
                "tweetDisplayType": "Tweet"
            }}}),
            json!({"entryId": "home-conversation-1-tweet-12", "item": {"itemContent": {
                "tweet_results": {"result": {"rest_id": "12", "legacy": {"full_text": "reply"}}},
                "tweetDisplayType": "SelfThread"
            }}}),
        ];
        if let Some(label) = prompt {
            items.push(
                json!({"entryId": "home-conversation-1-cursor-showmore-1", "item": {
                    "itemContent": {
                        "cursorType": "ShowMoreThreads",
                        "value": "CURSOR",
                        "displayTreatment": {"actionText": {"text": label}}
                    }
                }}),
            );
        }
        json!({"instructions": [{"type": "TimelineAddEntries", "entries": [
            {"entryId": "home-conversation-1", "content": {
                "__typename": "TimelineTimelineModule",
                "entryType": "TimelineTimelineModule",
                "displayType": "VerticalConversation",
                "items": items
            }}
        ]}]})
    }

    #[test]
    fn a_favoriters_page_reads_the_accounts_who_liked() {
        // Favoriters and Retweeters are account timelines in the same
        // TimelineAddEntries shape; a user entry is enough to prove the reader.
        let payload = json!({"instructions": [{"type": "TimelineAddEntries", "entries": [
            {"entryId": "user-1", "content": {"itemContent": {"user_results": {"result": {
                "rest_id": "7",
                "core": {"name": "Sample Liker", "screen_name": "sampleliker"}
            }}}}}
        ]}]});
        let page = timeline(&payload);
        assert_eq!(page.users.len(), 1);
        assert_eq!(page.users[0].screen_name, "sampleliker");
        assert_eq!(page.users[0].id, "7");
    }

    #[test]
    fn a_quotes_search_page_reads_the_quoting_posts() {
        let payload = json!({"instructions": [{"type": "TimelineAddEntries", "entries": [
            {"entryId": "tweet-1", "content": {"itemContent": {"tweet_results": {"result": {
                "rest_id": "41",
                "core": {"user_results": {"result": {"core": {
                    "name": "Quoter", "screen_name": "quoter"
                }}}},
                "legacy": {"full_text": "adding a thought"}
            }}}}}
        ]}]});
        let page = timeline(&payload);
        assert_eq!(page.posts.len(), 1);
        assert_eq!(page.posts[0].id, "41");
        assert_eq!(page.posts[0].author.screen_name, "quoter");
    }

    #[test]
    fn a_conversation_module_marks_each_post_with_its_position() {
        let page = timeline(&conversation_module(Some("Show more replies")));
        assert_eq!(page.posts.len(), 2, "both module posts are kept");
        assert_eq!(
            (page.posts[0].thread_index, page.posts[0].thread_len),
            (0, 2)
        );
        assert_eq!(
            (page.posts[1].thread_index, page.posts[1].thread_len),
            (1, 2)
        );
        assert!(
            page.posts[0].thread_continues_below(),
            "the rail runs from the first post"
        );
        assert!(
            page.posts[1].thread_continues_above(),
            "the second post takes the rail from above"
        );
        assert_eq!(page.posts[0].thread_prompt(), None, "only the run closes");
        assert_eq!(page.posts[1].thread_prompt(), Some("Show more replies"));
        assert_eq!(
            page.posts[1].thread_cursor.as_deref(),
            Some("CURSOR"),
            "the module cursor rides with the prompt"
        );
        assert_eq!(
            page.posts[0].thread_cursor, None,
            "only the run's end pages"
        );
    }

    #[test]
    fn a_module_without_a_prompt_leaves_the_run_unlabelled() {
        let page = timeline(&conversation_module(None));
        assert_eq!(page.posts.len(), 2);
        assert_eq!(page.posts[1].thread_prompt(), None);
        assert!(page.posts[1].thread_continues_above());
        assert!(!page.posts[1].thread_continues_below());
    }

    #[test]
    fn a_bare_cursor_type_falls_back_to_the_thread_prompt() {
        let payload = json!({"instructions": [{"type": "TimelineAddEntries", "entries": [
            {"entryId": "profile-conversation-2", "content": {
                "entryType": "TimelineTimelineModule",
                "displayType": "VerticalConversation",
                "items": [
                    {"entryId": "profile-conversation-2-tweet-21", "item": {"itemContent": {
                        "tweet_results": {"result": {"rest_id": "21", "legacy": {"full_text": "a"}}}
                    }}},
                    {"entryId": "profile-conversation-2-showmore-1", "item": {"itemContent": {
                        "cursorType": "ShowMoreThreads",
                        "value": "CURSOR"
                    }}}
                ]
            }}
        ]}]});
        let page = timeline(&payload);
        assert_eq!(page.posts.len(), 1);
        assert_eq!(page.posts[0].thread_len, 1, "a lone post still counts");
        assert_eq!(page.posts[0].thread_prompt(), Some("Show this thread"));
        assert!(!page.posts[0].thread_continues_below());
    }

    #[test]
    fn a_self_thread_continuation_hides_its_reply_line() {
        let payload = json!({"instructions": [{"type": "TimelineAddEntries", "entries": [
            {"entryId": "home-conversation-3", "content": {
                "displayType": "VerticalConversation",
                "items": [
                    {"entryId": "home-conversation-3-tweet-31", "item": {"itemContent": {
                        "tweet_results": {"result": {"rest_id": "31", "legacy": {"full_text": "root"}}},
                        "tweetDisplayType": "Tweet"
                    }}},
                    {"entryId": "home-conversation-3-tweet-32", "item": {"itemContent": {
                        "tweet_results": {"result": {"rest_id": "32", "legacy": {
                            "full_text": "continuation",
                            "in_reply_to_screen_name": "sample"
                        }}},
                        "tweetDisplayType": "SelfThread"
                    }}},
                    {"entryId": "home-conversation-3-cursor-showmore-1", "item": {"itemContent": {
                        "cursorType": "ShowMoreThreadsPrompt",
                        "value": "CURSOR"
                    }}}
                ]
            }}
        ]}]});
        let page = timeline(&payload);
        assert_eq!(page.posts.len(), 2);
        assert_eq!(page.posts[1].replying_to.as_deref(), Some("sample"));
        assert!(page.posts[1].self_thread, "x-web marks it as a self thread");
        assert!(!page.posts[0].self_thread, "the root is a plain tweet");
        assert_eq!(
            page.posts[1].thread_prompt(),
            Some("Show more replies"),
            "the prompt cursor falls back to its own wording"
        );
    }
    #[test]
    fn a_plain_entry_keeps_no_thread_run() {
        let payload = json!({"instructions": [{"type": "TimelineAddEntries", "entries": [
            {"entryId": "tweet-9", "content": {"itemContent": {"tweet_results": {
                "result": {"rest_id": "9", "legacy": {"full_text": "hi"}}
            }}}}
        ]}]});
        let page = timeline(&payload);
        assert_eq!(page.posts.len(), 1);
        assert_eq!(page.posts[0].thread_len, 0);
        assert!(!page.posts[0].thread_continues_above());
        assert!(!page.posts[0].thread_continues_below());
        assert_eq!(page.posts[0].thread_prompt(), None);
    }
    #[test]
    fn list_by_rest_id_reads_the_list_and_its_owner() {
        let payload = json!({"data": {"list": {
            "id_str": "1244378145307967492",
            "name": "Politker",
            "description": "Politics, sorted.",
            "member_count": 55,
            "subscriber_count": 1734,
            "members_context": "55 members",
            "followers_context": "1.7K followers including @sample",
            "default_banner_media": {"media_info": {"original_img_url": "https://example.com/banner.jpg"}},
            "facepile_urls": ["https://example.com/a.jpg"],
            "user_results": {"result": {"core": {"name": "Christian", "screen_name": "sample"}}}
        }}});
        let list = list_by_id(&payload).expect("a list");
        assert_eq!(list.id, "1244378145307967492");
        assert_eq!(list.name, "Politker");
        assert_eq!(list.member_count, 55);
        assert_eq!(list.subscriber_count, 1734);
        assert_eq!(list.owner.name, "Christian");
        assert_eq!(list.owner.screen_name, "sample");
        assert_eq!(
            list.thumbnail_url.as_deref(),
            Some("https://example.com/banner.jpg")
        );
        assert_eq!(list.faces.len(), 1);
    }

    #[test]
    fn a_community_payload_yields_its_header_fields() {
        let payload = json!({"data": {"communityResults": {"result": {
            "id_str": "1618150994692698112",
            "name": "KAI MAFIA",
            "description": "Everything Kai Cenat",
            "member_count": 59932,
            "role": "NonMember",
            "join_policy": "RestrictedJoinRequestsRequireModeratorApproval",
            "created_at": 1674632235585_i64,
            "custom_banner_media": {"media_info": {"original_img_url": "https://example.com/custom.jpg"}},
            "default_banner_media": {"media_info": {"original_img_url": "https://example.com/default.jpg"}},
            "members_facepile_results": [
                {"result": {"avatar": {"image_url": "https://example.com/one.jpg"}}},
                {"result": {"avatar": {"image_url": "https://example.com/two.jpg"}}}
            ],
            "primary_community_topic": {"topic_name": "Celebrities"},
            "moderator_count": 35,
            "rules": [
                {"name": "Be kind", "description": "Disagree with the idea."},
                {"name": ""}
            ]
        }}}});
        let community = community(&payload).expect("a community");
        assert_eq!(community.id, "1618150994692698112");
        assert_eq!(community.name, "KAI MAFIA");
        assert_eq!(community.member_count, 59932);
        assert_eq!(community.topic.as_deref(), Some("Celebrities"));
        assert_eq!(community.role.as_deref(), Some("NonMember"));
        assert_eq!(community.created_at.as_deref(), Some("January 2023"));
        assert_eq!(
            community.join_policy.as_deref(),
            Some("RestrictedJoinRequestsRequireModeratorApproval")
        );
        assert_eq!(community.moderator_count, 35);
        assert_eq!(community.faces.len(), 2);
        assert_eq!(community.rules.len(), 1, "a rule without a name is skipped");
        assert_eq!(
            community.banner_url.as_deref(),
            Some("https://example.com/custom.jpg"),
            "the custom banner wins over the default one"
        );
    }

    #[test]
    fn community_timeline_rows_carry_the_community_name_and_id() {
        let payload = json!({"instructions": [{"type": "TimelineAddEntries", "entries": [
            {"entryId": "tweet-1", "content": {
                "__typename": "TimelineTimelineItem",
                "itemContent": {
                    "socialContext": {
                        "contextType": "Community",
                        "text": "KAI MAFIA",
                        "landingUrl": {"url": "https://twitter.com/i/communities/1618150994692698112", "urlType": "ExternalUrl"}
                    },
                    "tweet_results": {"result": {"rest_id": "1", "legacy": {"full_text": "hello"}}}
                }
            }}
        ]}]});
        let page = timeline(&payload);
        let post = page.posts.first().expect("a post");
        assert_eq!(post.community.as_deref(), Some("KAI MAFIA"));
        assert_eq!(post.community_id.as_deref(), Some("1618150994692698112"));
    }

    /// One card payload with `name` and the binding values X sends.
    fn card_payload(name: &str, bindings: &[(&str, &str)]) -> Value {
        let values: Vec<Value> = bindings
            .iter()
            .map(|(key, value)| json!({"key": key, "value": {"string_value": value}}))
            .collect();
        json!({
            "rest_id": "900",
            "legacy": {"full_text": "look at this", "lang": "en"},
            "card": {"name": name, "legacy": {"name": name, "binding_values": values}}
        })
    }

    #[test]
    fn a_large_summary_card_takes_the_cover_layout() {
        let payload = card_payload(
            "summary_large_image",
            &[
                ("card_url", "https://example.com/piece"),
                ("domain", "example.com"),
                ("title", "A written piece"),
                ("description", "Some words about it"),
                ("thumbnail_image_original", "https://example.com/cover.jpg"),
            ],
        );
        let parsed = post(&payload).expect("post");
        let card = parsed.card.expect("a link card");
        assert_eq!(card.kind, CardKind::Large);
        assert_eq!(card.name, "summary_large_image");
        assert_eq!(card.domain, "example.com");
        assert_eq!(card.title, "A written piece");
        assert_eq!(card.description.as_deref(), Some("Some words about it"));
        assert_eq!(
            card.image_url.as_deref(),
            Some("https://example.com/cover.jpg")
        );
        assert!(parsed.poll.is_none());
    }

    #[test]
    fn a_summary_card_keeps_the_small_layout() {
        let payload = card_payload(
            "summary",
            &[
                ("card_url", "https://example.com/repo"),
                ("domain", "example.com"),
                ("title", "A repository"),
                ("thumbnail_image", "https://example.com/thumb.jpg"),
            ],
        );
        let parsed = post(&payload).expect("post");
        let card = parsed.card.expect("a link card");
        assert_eq!(card.kind, CardKind::Small);
        assert_eq!(
            card.image_url.as_deref(),
            Some("https://example.com/thumb.jpg")
        );
    }

    #[test]
    fn a_poll_card_becomes_a_read_only_ballot() {
        let payload = card_payload(
            "poll3choice_text_only",
            &[
                ("choice1_label", "Yes"),
                ("choice1_count", "60"),
                ("choice2_label", "No"),
                ("choice2_count", "30"),
                ("choice3_label", "Maybe"),
                ("choice3_count", "10"),
                ("end_datetime_utc", "2026-12-02T12:00:00Z"),
                ("counts_are_final", "false"),
            ],
        );
        let parsed = post(&payload).expect("post");
        assert!(parsed.card.is_none(), "a poll is not a link card");
        let poll = parsed.poll.expect("a poll");
        assert_eq!(poll.choices.len(), 3);
        assert_eq!(poll.choices[0].label, "Yes");
        assert_eq!(poll.votes, 100, "the tally sums the choices");
        assert_eq!(poll.percent(60), 60);
        assert_eq!(poll.leader(), Some(0));
        assert!(!poll.final_results);
        assert_eq!(poll.ends_at.as_deref(), Some("2026-12-02T12:00:00Z"));
    }

    #[test]
    fn a_live_poll_card_names_its_entity_from_the_wrapper_rest_id() {
        // Live payloads bind no card_uri (seen 1 Dec 2026): the wrapper's
        // rest_id is the card's entity id and legacy.url repeats it, and the
        // vote posts that value.
        let values: Vec<Value> = [
            ("choice1_label", "Yes"),
            ("choice2_label", "No"),
            ("api", "capi://passthrough/1"),
        ]
        .iter()
        .map(|(key, value)| json!({"key": key, "value": {"string_value": value}}))
        .collect();
        let payload = json!({
            "rest_id": "900",
            "legacy": {"full_text": "a poll", "lang": "en"},
            "card": {
                "rest_id": "card://2127162087323357184",
                "legacy": {
                    "name": "poll2choice_text_only",
                    "url": "card://2127162087323357184",
                    "binding_values": values,
                }
            }
        });
        let poll = post(&payload).and_then(|post| post.poll).expect("a poll");
        assert_eq!(poll.card_uri, "card://2127162087323357184");
        assert_eq!(poll.vote_path, "passthrough/1");
        assert!(
            poll.can_vote(),
            "an open, unvoted card with its entity id can be voted"
        );
    }

    #[test]
    fn a_poll_without_votes_reports_no_leader() {
        let payload = card_payload(
            "poll2choice_text_only",
            &[("choice1_label", "Left"), ("choice2_label", "Right")],
        );
        let poll = post(&payload).and_then(|post| post.poll).expect("a poll");
        assert_eq!(poll.choices.len(), 2);
        assert_eq!(poll.votes, 0);
        assert_eq!(poll.percent(0), 0);
        assert_eq!(poll.leader(), None);
    }

    #[test]
    fn an_unknown_card_name_is_skipped() {
        let payload = card_payload("player", &[("card_url", "https://example.com/clip")]);
        let parsed = post(&payload).expect("post");
        assert!(parsed.card.is_none(), "players have no layout yet");
        assert!(parsed.poll.is_none());
    }

    #[test]
    fn the_card_name_can_come_from_its_binding() {
        let mut payload = card_payload(
            "",
            &[
                ("card_name", "summary_large_image"),
                ("card_url", "https://example.com/x"),
                ("domain", "example.com"),
            ],
        );
        payload["card"]["legacy"]["name"] = json!("");
        let card = post(&payload).and_then(|post| post.card).expect("a card");
        assert_eq!(card.kind, CardKind::Large);
    }

    #[test]
    fn a_tombstoned_quote_keeps_x_webs_label() {
        let payload = json!({
            "rest_id": "930",
            "legacy": {"full_text": "look", "lang": "en"},
            "quoted_status_result": {"result": {
                "__typename": "TweetTombstone",
                "tombstone": {"text": {"text": "This post is unavailable"}}
            }}
        });
        let quoted = post(&payload)
            .and_then(|post| post.quoted)
            .expect("a quoted placeholder");
        assert_eq!(
            quoted.unavailable.as_deref(),
            Some("This post is unavailable")
        );
        assert_eq!(quoted.text, "");
    }

    #[test]
    fn a_tombstone_without_text_falls_back_to_the_standard_label() {
        let payload = json!({
            "rest_id": "931",
            "legacy": {"full_text": "look", "lang": "en"},
            "quoted_status_result": {"result": {"__typename": "TweetUnavailable"}}
        });
        let quoted = post(&payload)
            .and_then(|post| post.quoted)
            .expect("a quoted placeholder");
        assert_eq!(
            quoted.unavailable.as_deref(),
            Some("This post is unavailable")
        );
    }

    #[test]
    fn a_withheld_quote_is_unavailable_and_never_lands_in_a_timeline() {
        let withheld = json!({
            "__typename": "Tweet",
            "rest_id": "932",
            "legacy": {
                "full_text": "hidden",
                "withheld_in_countries": ["DE"],
                "withheld_scope": "status"
            }
        });
        assert_eq!(
            post(&withheld)
                .expect("a placeholder")
                .unavailable
                .as_deref(),
            Some("This post is unavailable")
        );
        let page = timeline(
            &json!({"instructions": [{"type": "TimelineAddEntries", "entries": [
                {"entryId": "tweet-932", "content": {"itemContent": {"tweet_results": {"result": withheld}}}}
            ]}]}),
        );
        assert_eq!(page.posts.len(), 1, "the withheld row keeps its cell");
        assert_eq!(
            page.posts[0].unavailable.as_deref(),
            Some("This post is unavailable")
        );
        assert_eq!(page.posts[0].id, "932", "a withheld post keeps its rest_id");
    }

    #[test]
    fn a_tombstone_row_prints_the_payloads_words() {
        let page = timeline(
            &json!({"instructions": [{"type": "TimelineAddEntries", "entries": [
                {"entryId": "tweet-9", "content": {"itemContent": {"tweet_results": {"result": {
                    "__typename": "TweetTombstone",
                    "tombstone": {"text": {"text": "This post is from an account that no longer exists."}}
                }}}}}
            ]}]}),
        );
        assert_eq!(page.posts.len(), 1);
        assert_eq!(
            page.posts[0].unavailable.as_deref(),
            Some("This post is from an account that no longer exists.")
        );
        assert_eq!(
            page.posts[0].id, "tweet-9",
            "a tombstone without a rest_id borrows the entry id for its row"
        );
    }

    #[test]
    fn an_edited_post_reads_its_latest_version() {
        // x-web takes the newest id from the end of `edit_tweet_ids`.
        let edited = json!({
            "rest_id": "77",
            "legacy": {"full_text": "second draft", "created_at": "Sun Nov 29 12:00:00 +0000 2026"},
            "edit_control": {"edit_tweet_ids": ["76", "77"], "editable_until_msecs": "0"}
        });
        let p = post(&edited).expect("an edited post");
        assert!(p.edited);
        assert!(!p.stale_edit, "the last id is the newest version");
        assert_eq!(p.latest_version.as_deref(), Some("77"));

        let mut older = edited.clone();
        older["rest_id"] = json!("76");
        let p = post(&older).expect("an older version");
        assert!(p.edited);
        assert!(p.stale_edit);
        assert_eq!(p.latest_version.as_deref(), Some("77"));

        // The edit window rides in the same block, as strings on the wire.
        let mut open = edited.clone();
        open["edit_control"] = json!({
            "edit_tweet_ids": ["77"],
            "is_edit_eligible": true,
            "editable_until_msecs": "1800000060000",
            "edits_remaining": "5"
        });
        let p = post(&open).expect("an editable post");
        assert!(p.edit_eligible);
        assert!(!p.edited, "the original alone is not an edit history");
        let mut nested = open;
        nested["edit_control"] = json!({"edit": {"initial_tweet_id": "76", "edit_control_initial": {
            "edit_tweet_ids": ["76", "77"], "is_edit_eligible": true,
            "editable_until_msecs": "1800000060000", "edits_remaining": "5"
        }}});
        let p = post(&nested).expect("a nested edited post");
        assert!(p.edit_eligible && p.edited && !p.stale_edit);
        assert_eq!(p.editable_until_msecs, 1_800_000_060_000);
        assert_eq!(p.edits_remaining, 5);
    }

    #[test]
    fn an_unedited_post_is_not_marked() {
        let p = post(&json!({"rest_id": "78", "legacy": {"full_text": "plain"}}))
            .expect("a plain post");
        assert!(!p.edited);
        assert!(!p.stale_edit);
        assert_eq!(p.latest_version, None);
    }

    #[test]
    fn a_tagged_attachment_carries_its_account() {
        // The shape X serves: the media item names the attributed account in
        // `source_user_results`, next to the source user id. Anonymised here.
        let json = json!({
            "rest_id": "1",
            "core": {"user_results": {"result": {"core": {"name": "Poster", "screen_name": "poster"}}}},
            "legacy": {
                "full_text": "a clip",
                "entities": {"media": [{
                    "type": "video",
                    "media_url_https": "https://pbs.twimg.com/thumb.jpg",
                    "source_user_id_str": "42",
                    "source_user_results": {"result": {
                        "core": {"name": "Sample Tagged", "screen_name": "sampletagged"}
                    }},
                    "video_info": {"duration_millis": 1000, "variants": [
                        {"content_type": "video/mp4", "bitrate": 832000, "url": "https://v/1.mp4"}
                    ]}
                }]}
            }
        });
        let post = post(&json).expect("a post");
        let tag = post.media[0].tag.as_ref().expect("an attribution");
        assert_eq!(tag.name, "Sample Tagged");
        assert_eq!(tag.screen_name, "sampletagged");
    }

    #[test]
    fn media_without_an_attribution_has_no_tag() {
        let json = json!({
            "rest_id": "2",
            "legacy": {"full_text": "a photo", "entities": {"media": [{
                "type": "photo",
                "media_url_https": "https://pbs.twimg.com/p.jpg"
            }]}}
        });
        let post = post(&json).expect("a post");
        assert!(post.media[0].tag.is_none());
    }

    #[test]
    fn a_withheld_media_quote_says_media() {
        let payload = json!({
            "rest_id": "933",
            "legacy": {"full_text": "look", "lang": "en"},
            "quoted_status_result": {"result": {
                "__typename": "Tweet",
                "rest_id": "934",
                "legacy": {"full_text": "clip", "withheld_copyright": true}
            }}
        });
        let quoted = post(&payload)
            .and_then(|post| post.quoted)
            .expect("a quoted placeholder");
        assert_eq!(
            quoted.unavailable.as_deref(),
            Some("This media is unavailable")
        );
    }
    #[test]
    fn a_restricted_post_names_its_reply_audience() {
        let payload = json!({
            "rest_id": "920",
            "legacy": {"full_text": "a claim", "lang": "en"},
            "conversation_control": {"conversation_control_type": "Followers"}
        });
        assert_eq!(
            post(&payload).expect("post").reply_limit.as_deref(),
            Some("Only people you follow can reply")
        );
    }

    #[test]
    fn an_open_post_has_no_reply_line() {
        let payload = json!({"rest_id": "921", "legacy": {"full_text": "hi", "lang": "en"}});
        assert!(post(&payload).expect("post").reply_limit.is_none());
    }

    #[test]
    fn a_sensitive_tweet_is_flagged() {
        let payload = json!({
            "rest_id": "923",
            "legacy": {"full_text": "media", "possibly_sensitive": true}
        });
        assert!(post(&payload).expect("post").sensitive);
        let plain = json!({"rest_id": "924", "legacy": {"full_text": "hi"}});
        assert!(!post(&plain).expect("post").sensitive);
    }

    #[test]
    fn a_focus_rect_is_read_from_the_original_info() {
        let payload = json!({"rest_id": "922", "legacy": {
            "full_text": "photo",
            "entities": {"media": [{"type": "photo", "media_url_https": "https://example.com/p.jpg",
                "original_info": {"focus_rects": [{"x": 0.1, "y": 0.2, "w": 0.5, "h": 0.5}]}}]}
        }});
        let media = post(&payload).expect("post").media;
        let focus = media
            .first()
            .and_then(|media| media.focus)
            .expect("a focus");
        assert!((focus.x - 0.1).abs() < 1e-6);
        assert!((focus.width - 0.5).abs() < 1e-6);
        assert_eq!(focus.centre(), (0.35, 0.45));
    }

    #[test]
    fn a_card_image_reports_its_aspect() {
        let payload = json!({
            "rest_id": "923",
            "legacy": {"full_text": "card", "lang": "en"},
            "card": {"name": "summary_large_image", "legacy": {"binding_values": [
                {"key": "card_url", "value": {"string_value": "https://example.com/x"}},
                {"key": "thumbnail_image_original", "value": {"image_value": {
                    "url": "https://example.com/cover.jpg", "width": 1200, "height": 628
                }}}
            ]}}
        });
        let card = post(&payload).and_then(|post| post.card).expect("a card");
        assert_eq!(
            card.image_url.as_deref(),
            Some("https://example.com/cover.jpg")
        );
        let aspect = card.image_aspect.expect("an aspect");
        assert!((aspect - 1200.0 / 628.0).abs() < 1e-3);
    }
    #[test]
    fn a_birdwatch_pivot_becomes_a_community_note() {
        let payload = json!({
            "rest_id": "910",
            "legacy": {"full_text": "a claim", "lang": "en"},
            "birdwatch_pivot": {
                "callout": {"title": "Readers added context they thought people might want to know"},
                "note": {
                    "rest_id": "1845123456789",
                    "summary": {"text": "The claim is missing a caveat."},
                    "rating_status": "CurrentlyRatedHelpful",
                    "helpful_tags": ["GoodSource", "Clear"],
                    "not_helpful_tags": [],
                    "helpful_count": 42,
                    "not_helpful_count": 3
                }
            }
        });
        let note = post(&payload).and_then(|post| post.note).expect("a note");
        assert_eq!(
            note.title,
            "Readers added context they thought people might want to know"
        );
        assert_eq!(note.body, "The claim is missing a caveat.");
        // The rating sheet names the note by this id; without one x-web's
        // "Do you find this helpful?" row has nothing to send.
        assert_eq!(note.id, "1845123456789");
        assert_eq!(note.rating_status.as_deref(), Some("CurrentlyRatedHelpful"));
        assert_eq!(note.helpful_tags, ["GoodSource", "Clear"]);
        assert_eq!(note.not_helpful_tags, Vec::<String>::new());
        assert_eq!(note.helpful_count, 42);
        assert_eq!(note.not_helpful_count, 3);
    }

    #[test]
    fn an_older_pivot_takes_its_heading_from_the_subtitle() {
        let payload = json!({
            "rest_id": "911",
            "legacy": {"full_text": "a claim", "lang": "en"},
            "birdwatch_pivot": {
                "subtitle": {"text": "Readers added context"},
                "note": {"summary": {"text": "Context follows."}}
            }
        });
        let note = post(&payload).and_then(|post| post.note).expect("a note");
        assert_eq!(note.title, "Readers added context");
    }

    #[test]
    fn a_pivot_without_a_note_body_draws_nothing() {
        let payload = json!({
            "rest_id": "912",
            "legacy": {"full_text": "a claim", "lang": "en"},
            "birdwatch_pivot": {"callout": {"title": "Readers added context"}}
        });
        assert!(post(&payload).expect("post").note.is_none());
    }

    #[test]
    fn the_reply_limit_labels_cover_x_webs_audiences() {
        for (kind, label) in [
            ("Followers", "Only people you follow can reply"),
            ("MyNetwork", "Only accounts you follow can reply"),
            ("Verified", "Only verified users can reply"),
            ("ByInvitation", "Only invited users can reply"),
            ("Subscribers", "Only subscribers can reply"),
            ("Community", "Only members of this community can reply"),
        ] {
            let payload = json!({
                "rest_id": "907",
                "conversation_control": {"conversation_control_type": kind},
                "legacy": {"full_text": "hi", "lang": "en"}
            });
            let parsed = post(&payload).expect("post");
            assert_eq!(parsed.reply_limit.as_deref(), Some(label), "{kind}");
        }
    }

    #[test]
    fn a_my_network_reply_limit_reads_as_accounts_you_follow() {
        let payload = json!({
            "rest_id": "906",
            "conversation_control": {"conversation_control_type": "MyNetwork"},
            "legacy": {"full_text": "hi", "lang": "en"}
        });
        let parsed = post(&payload).expect("post");
        assert_eq!(
            parsed.reply_limit.as_deref(),
            Some("Only accounts you follow can reply"),
            "x-web's MyNetwork audience"
        );
    }

    #[test]
    fn a_post_in_another_language_offers_translation() {
        let payload = json!({
            "rest_id": "901",
            "legacy": {"full_text": "hallo welt", "lang": "de"}
        });
        let parsed = post(&payload).expect("post");
        assert!(parsed.offers_translation());
        let english = post(&json!({
            "rest_id": "902",
            "legacy": {"full_text": "hello world", "lang": "en"}
        }))
        .expect("post");
        assert!(
            !english.offers_translation(),
            "English needs no translation"
        );
        let refused = post(&json!({
            "rest_id": "903",
            "translatable": false,
            "legacy": {"full_text": "bonjour", "lang": "fr"}
        }))
        .expect("post");
        assert!(!refused.offers_translation(), "the payload refused it");
    }

    #[test]
    fn a_translated_post_carries_the_grok_translation() {
        // The shape X serves in timeline and TweetDetail responses
        // (\`grok_translated_post_with_availability\`), anonymised here.
        let payload = json!({
            "rest_id": "904",
            "is_translatable": true,
            "grok_translated_post_with_availability": {
                "is_available": true,
                "data": {
                    "source_language": "ja",
                    "destination_language": "en",
                    "translation": "hello world"
                }
            },
            "legacy": {"full_text": "こんにちは世界", "lang": "ja"}
        });
        let parsed = post(&payload).expect("post");
        let translation = parsed.translation.as_ref().expect("a translation");
        assert_eq!(translation.text, "hello world");
        assert_eq!(translation.language_name(), "Japanese");
        assert_eq!(translation.translator, "Grok");
        assert!(parsed.offers_translation());
    }

    #[test]
    fn an_unavailable_translation_is_dropped() {
        let payload = json!({
            "rest_id": "905",
            "grok_translated_post_with_availability": {"is_available": false},
            "legacy": {"full_text": "hola", "lang": "es"}
        });
        let parsed = post(&payload).expect("post");
        assert!(parsed.translation.is_none());
        assert!(parsed.offers_translation(), "the language still offers it");
    }

    #[test]
    fn community_members_read_the_slice_and_its_cursor() {
        let payload = json!({"data": {"communityResults": {"result": {
            "members_slice": {
                "items_results": [
                    {"result": {"rest_id": "1", "core": {"name": "One", "screen_name": "one"}}},
                    {"result": {"rest_id": "2", "core": {"name": "Two", "screen_name": "two"}}}
                ],
                "slice_info": {"next_cursor": "CURSOR"}
            }
        }}}});
        let page = community_members(&payload);
        assert_eq!(page.users.len(), 2);
        assert_eq!(page.users[1].screen_name, "two");
        assert_eq!(page.cursor_bottom.as_deref(), Some("CURSOR"));
        assert!(community_members(&json!({"data": {}})).users.is_empty());
    }

    #[test]
    fn community_moderators_come_from_the_about_module() {
        let payload = json!({"data": {"communityResults": {"result": {
            "about_timeline": {"timeline": {"instructions": [
                {"type": "TimelineAddEntries", "entries": [
                    {"entryId": "mods", "content": {
                        "header": {"text": "Moderators"},
                        "items": [
                            {"item": {"itemContent": {"user_results": {"result": {
                                "rest_id": "9", "core": {"name": "Mod", "screen_name": "mod"}
                            }}}}}
                        ]
                    }},
                    {"entryId": "members", "content": {
                        "header": {"text": "Members"},
                        "items": [
                            {"item": {"itemContent": {"user_results": {"result": {
                                "rest_id": "10", "core": {"name": "Fan", "screen_name": "fan"}
                            }}}}}
                        ]
                    }}
                ]}
            ]}}
        }}}});
        let page = community_moderators(&payload);
        assert_eq!(page.users.len(), 1, "only the moderator module is read");
        assert_eq!(page.users[0].screen_name, "mod");
        assert_eq!(page.cursor_bottom, None);
    }

    #[test]
    fn community_about_reads_the_moderator_and_member_modules() {
        let payload = json!({"data": {"communityResults": {"result": {
            "__typename": "Community",
            "about_timeline": {"timeline": {"instructions": [
                {"type": "TimelineClearCache"},
                {"type": "TimelineAddEntries", "entries": [
                    {"entryId": "communityModerators", "content": {
                        "__typename": "TimelineTimelineModule",
                        "header": {"text": "Moderators"},
                        "footer": {"text": "Show more"},
                        "items": [{"item": {"itemContent": {"user_results": {"result": {
                            "rest_id": "1", "core": {"name": "Mod", "screen_name": "mod"}
                        }}}}}]
                    }},
                    {"entryId": "communityMembers", "content": {
                        "__typename": "TimelineTimelineModule",
                        "header": {"text": "Members"},
                        "items": [
                            {"item": {"itemContent": {"user_results": {"result": {
                                "rest_id": "2", "core": {"name": "One", "screen_name": "one"}
                            }}}}},
                            {"item": {"itemContent": {"user_results": {"result": {
                                "rest_id": "3", "core": {"name": "Two", "screen_name": "two"}
                            }}}}}
                        ]
                    }}
                ]}
            ]}}
        }}}});
        let about = community_about(&payload);
        assert_eq!(about.moderators.len(), 1);
        assert_eq!(about.moderators[0].screen_name, "mod");
        assert_eq!(about.members.len(), 2);
        assert_eq!(about.members[1].name, "Two");
        assert!(!about.is_empty());
        assert!(community_about(&json!({"data": {}})).is_empty());
    }

    /// One legacy inbox page with a single notification entry: the icon id and
    /// the sentence are what the kind mapping reads, and there are no actors or
    /// target posts, like x-web's system rows.
    fn legacy_system_notification(icon: &str, message: &str) -> Value {
        json!({
            "globalObjects": {"notifications": {"n1": {
                "id": "n1",
                "icon": {"id": icon},
                "message": {"text": message},
                "timestampMs": "1795884403172"
            }}},
            "timeline": {"instructions": [{"addEntries": {"entries": [
                {"entryId": "notification-n1", "sortIndex": "1795884403172", "content": {"item": {
                    "content": {"notification": {"id": "n1"}},
                    "clientEventInfo": {"element": "system_notification"}
                }}}
            ]}}]}
        })
    }

    /// One legacy inbox page holding a single aggregated notification. `users`
    /// are the actor ids in X's template order (the named one first), while
    /// `reference_order` is the same set as `reference.fromUsers` carries it —
    /// a different order, as the live payloads list them. `message` is X's own
    /// rendered sentence.
    fn legacy_aggregate_notification(
        element: &str,
        icon: &str,
        message: &str,
        users: &[&str],
        reference_order: &[&str],
    ) -> Value {
        let objects: Vec<(String, Value)> = users
            .iter()
            .enumerate()
            .map(|(ix, id)| {
                (
                    (*id).to_owned(),
                    json!({
                        "id_str": id,
                        "name": format!("User {ix}"),
                        "screen_name": format!("user{ix}")
                    }),
                )
            })
            .collect();
        let named = users.first().copied().unwrap_or_default();
        let template: Vec<Value> = users.iter().map(|id| json!({"user": {"id": id}})).collect();
        json!({
            "globalObjects": {
                "users": objects.into_iter().collect::<serde_json::Map<_, _>>(),
                "notifications": {"n1": {
                    "id": "n1",
                    "icon": {"id": icon},
                    "message": {
                        "text": message,
                        "entities": [{"fromIndex": 0, "toIndex": 4, "ref": {"user": {"id": named}}}]
                    },
                    "timestampMs": "1795884403172",
                    "template": {"aggregateUserActionsV1": {
                        "targetObjects": [{"tweet": {"id": "p1"}}],
                        "fromUsers": template
                    }}
                }}
            },
            "timeline": {"instructions": [{"addEntries": {"entries": [
                {"entryId": "notification-n1", "sortIndex": "1795884403172", "content": {"item": {
                    "content": {"notification": {
                        "id": "n1",
                        "fromUsers": reference_order,
                        "targetTweets": ["p1"]
                    }},
                    "clientEventInfo": {"element": element}
                }}}
            ]}}]}
        })
    }

    /// A legacy inbox whose entries carry the given sort indexes, with X's
    /// "everything above this index is unread" instruction when one is given.
    fn legacy_inbox(indexes: &[&str], marker: Option<&str>) -> Value {
        let entries: Vec<Value> = indexes
            .iter()
            .enumerate()
            .map(|(ix, index)| {
                json!({
                    "entryId": format!("notification-n{ix}"),
                    "sortIndex": index,
                    "content": {"item": {
                        "content": {"notification": {"id": format!("n{ix}")}},
                        "clientEventInfo": {"element": "favorite"}
                    }}
                })
            })
            .collect();
        let mut instructions = vec![json!({"addEntries": {"entries": entries}})];
        if let Some(marker) = marker {
            instructions.push(json!({
                "markEntriesUnreadGreaterThanSortIndex": {"sortIndex": marker}
            }));
        }
        json!({
            "globalObjects": {"notifications": {
                "n0": {"id": "n0", "icon": {"id": "heart_icon"}, "timestampMs": "30"},
                "n1": {"id": "n1", "icon": {"id": "heart_icon"}, "timestampMs": "20"},
                "n2": {"id": "n2", "icon": {"id": "heart_icon"}, "timestampMs": "10"}
            }},
            "timeline": {"instructions": instructions}
        })
    }

    #[test]
    fn entries_above_xs_marker_arrive_unread() {
        let payload = legacy_inbox(&["300", "200", "100"], Some("200"));
        let (items, _) = notifications(&payload);
        let read: Vec<bool> = items.iter().map(|item| item.read).collect();
        assert_eq!(read, vec![false, true, true], "only the newest is unread");

        // Without the instruction nothing is claimed unread.
        let quiet = legacy_inbox(&["300", "200"], None);
        let (items, _) = notifications(&quiet);
        assert!(items.iter().all(|item| item.read));

        // An unparsable sort index is assumed read rather than unread.
        let odd = legacy_inbox(&["nope"], Some("200"));
        let (items, _) = notifications(&odd);
        assert!(items[0].read);
    }

    #[test]
    fn badge_counts_read_the_unread_counts() {
        let counts = badge_counts(&json!({
            "ntab_unread_count": 3,
            "dm_unread_count": 1,
            "total_unread_count": 4,
            "is_from_urt": true
        }));
        assert_eq!(counts.notifications, 3);
        assert_eq!(counts.dms, 1);
        assert_eq!(badge_counts(&json!({})), BadgeCounts::default());
        // Each count stands on its own: one key missing leaves the other, and
        // a string count (the endpoint sometimes sends one) is read.
        assert_eq!(
            badge_counts(&json!({"ntab_unread_count": 2})),
            BadgeCounts {
                notifications: 2,
                dms: 0
            }
        );
        assert_eq!(
            badge_counts(&json!({"dm_unread_count": "5"})),
            BadgeCounts {
                notifications: 0,
                dms: 5
            }
        );
        // Nothing unread is zero, and a negative or junk count draws no bubble.
        for payload in [
            json!({"ntab_unread_count": 0, "dm_unread_count": 0}),
            json!({"ntab_unread_count": -3, "dm_unread_count": -1}),
            json!({"ntab_unread_count": "many"}),
        ] {
            assert_eq!(badge_counts(&payload), BadgeCounts::default(), "{payload}");
        }
    }

    #[test]
    fn system_notification_icons_map_to_their_kinds() {
        for (icon, expected) in [
            ("login_icon", NotificationKind::Login),
            ("security_icon", NotificationKind::Security),
            ("premium_icon", NotificationKind::Premium),
            ("bell_icon", NotificationKind::NewPosts),
        ] {
            let payload = legacy_system_notification(icon, "A sentence from X");
            let (items, _) = notifications(&payload);
            let item = items.first().expect("one notification");
            assert_eq!(item.kind, expected, "{icon} names its kind");
            assert!(
                item.actor.screen_name.is_empty(),
                "a system row has no actor"
            );
            assert!(item.others.is_empty(), "and no other actors");
            assert!(item.post.is_none(), "and no target post");
            assert_eq!(item.message.as_deref(), Some("A sentence from X"));
        }
    }

    /// A timeline entry carrying one post, optionally labelled with a
    /// social context (the community pin).
    fn context_entry(id: &str, context: Option<&str>) -> Value {
        let mut item = json!({
            "tweet_results": {"result": {"rest_id": id, "legacy": {"full_text": "text"}}}
        });
        if let Some(text) = context {
            item["socialContext"] = json!({"contextType": "Pin", "text": text});
        }
        json!({"entryId": format!("e-{id}"), "content": {"itemContent": item}})
    }

    #[test]
    fn a_community_pin_labels_the_entry_above_it() {
        let payload = json!({"timeline": {"instructions": [{"type": "TimelineAddEntries", "entries": [
            context_entry("pinned", Some("Pinned by Community mods")),
            context_entry("plain", None),
        ]}]}});
        let page = timeline(&payload);
        let pinned = page
            .posts
            .iter()
            .find(|post| post.id == "pinned")
            .expect("pinned");
        assert_eq!(
            pinned.social_context.as_deref(),
            Some("Pinned by Community mods")
        );
        let plain = page
            .posts
            .iter()
            .find(|post| post.id == "plain")
            .expect("plain");
        assert!(
            plain.social_context.is_none(),
            "only the pinned entry is labelled"
        );
    }
    #[test]
    fn lists_page_sections_come_from_the_module_headers() {
        let payload = json!({
            "data": {"viewer": {"list_management_timeline": {"timeline": {"instructions": [
                {"type": "TimelineClearCache"},
                {"type": "TimelineAddEntries", "entries": [
                    {"entryId": "discover", "content": {
                        "__typename": "TimelineTimelineModule",
                        "header": {"text": "Discover new Lists"},
                        "footer": {"text": "Show more"},
                        "items": [{"item": {"itemContent": {"list": {
                            "id_str": "100",
                            "name": "Sample list",
                            "description": "A list to discover",
                            "member_count": 55,
                            "subscriber_count": 1734,
                            "members_context": "55 members",
                            "followers_context": "1.7K followers including @sample",
                            "facepile_urls": ["https://example.com/a.jpg", "", "https://example.com/b.jpg"],
                            "default_banner_media": {"media_info": {"original_img_url": "https://example.com/banner.jpg"}},
                            "pinning": false,
                            "following": false
                        }}}}]
                    }},
                    {"entryId": "pinned", "content": {
                        "__typename": "TimelineTimelineModule",
                        "header": {"text": "Pinned Lists"},
                        "items": [{"item": {"itemContent": {"list": {
                            "id_str": "200",
                            "name": "Pinned list",
                            "pinning": true
                        }}}}]
                    }},
                    {"entryId": "yours", "content": {
                        "__typename": "TimelineTimelineModule",
                        "header": {"text": "Your Lists"},
                        "items": [{"item": {"itemContent": {
                            "__typename": "TimelineMessagePrompt",
                            "content": {"bodyText": "You haven't created or followed any Lists."}
                        }}}]
                    }}
                ]}
            ]}}}}
        });
        let overview = lists_overview(&payload);
        assert_eq!(overview.suggested.len(), 1);
        let list = &overview.suggested[0];
        assert_eq!(list.name, "Sample list");
        assert_eq!(list.id, "100");
        assert_eq!(
            list.thumbnail_url.as_deref(),
            Some("https://example.com/banner.jpg")
        );
        assert_eq!(list.faces.len(), 2, "blank facepile urls are skipped");
        assert_eq!(list.members_context, "55 members");
        assert_eq!(list.followers_context, "1.7K followers including @sample");
        assert_eq!(overview.pinned.len(), 1);
        assert!(overview.pinned[0].pinned);
        assert!(
            overview.yours.is_empty(),
            "an inline prompt adds no lists to the section"
        );
    }

    #[test]
    fn lists_page_without_a_timeline_is_empty() {
        assert!(lists_overview(&json!({"data": {}})).is_empty());
    }

    #[test]
    fn legacy_notification_stamps_become_instants() {
        assert_eq!(epoch_ms_label("1795884403172"), "2026-11-28T16:46:43.172Z");
        assert_eq!(epoch_ms_label("garbage"), "garbage");
        assert_eq!(epoch_ms_label(""), "");
    }

    #[test]
    fn user_core_and_legacy() {
        let u = user(
            &json!({"rest_id":"7","core":{"name":"Ada","screen_name":"ada"},"avatar":{"image_url":"https://a/x_normal.jpg"},"is_blue_verified":true,"legacy":{"followers_count":3}}),
        );
        assert_eq!(u.name, "Ada");
        assert!(u.is_blue);
        assert!(u.avatar_url.contains("400x400"));
    }
    #[test]
    fn tweet_legacy() {
        let p=post(&json!({"rest_id":"1","legacy":{"full_text":"hello &amp; bye","favorite_count":5,"created_at":"today"}})).unwrap();
        assert_eq!(p.text, "hello & bye");
        assert_eq!(p.metrics.likes, 5);
    }
    #[test]
    fn note_text_wins() {
        let p=post(&json!({"legacy":{"full_text":"short","note_tweet":{"note_tweet_results":{"result":{"text":"long body"}}}}})).unwrap();
        assert_eq!(p.text, "long body");
    }
    #[test]
    fn visibility_wrapper() {
        let p=post(&json!({"__typename":"TweetWithVisibilityResults","tweet":{"rest_id":"8","legacy":{"full_text":"ok"}}})).unwrap();
        assert_eq!(p.id, "8");
    }
    #[test]
    fn a_tombstone_comes_back_as_an_unavailable_placeholder() {
        let placeholder = post(&json!({"__typename": "TweetTombstone"})).expect("a placeholder");
        assert_eq!(
            placeholder.unavailable.as_deref(),
            Some("This post is unavailable")
        );
        assert!(placeholder.id.is_empty(), "a tombstone carries no id");
    }
    #[test]
    fn video_best_bitrate() {
        let p=post(&json!({"legacy":{"extended_entities":{"media":[{"type":"video","media_url_https":"preview","video_info":{"variants":[{"content_type":"video/mp4","bitrate":10,"url":"https://video.twimg.com/low.mp4"},{"content_type":"video/mp4","bitrate":99,"url":"https://video.twimg.com/high.mp4"}]}}]}}})).unwrap();
        assert_eq!(p.media[0].url, "https://video.twimg.com/high.mp4");
        assert_eq!(
            p.media[0].playable_url(),
            Some("https://video.twimg.com/high.mp4")
        );
    }

    #[test]
    fn video_prefers_hls_variant() {
        let p = post(&json!({"legacy":{"extended_entities":{"media":[{"type":"animated_gif","media_url_https":"poster","video_info":{"variants":[{"content_type":"video/mp4","bitrate":90,"url":"https://video.twimg.com/mp4.mp4"},{"content_type":"application/x-mpegURL","url":"https://video.twimg.com/hls.m3u8"}]}}]}}})).unwrap();
        assert_eq!(p.media[0].url, "https://video.twimg.com/hls.m3u8");
        assert_eq!(p.media[0].variants.len(), 2);
        assert_eq!(
            p.media[0].playable_url(),
            Some("https://video.twimg.com/hls.m3u8")
        );
    }
    #[test]
    fn quote_is_parsed() {
        let p=post(&json!({"legacy":{"full_text":"q","quoted_status_result":{"result":{"rest_id":"2","legacy":{"full_text":"quoted"}}}}})).unwrap();
        assert_eq!(p.quoted.unwrap().text, "quoted");
    }
    #[test]
    fn retweet_extracts_original() {
        let p=post(&json!({"rest_id":"3","legacy":{"retweeted_status_result":{"result":{"rest_id":"4","legacy":{"full_text":"original"}}}}})).unwrap();
        assert_eq!(p.id, "4");
    }
    #[test]
    fn home_timeline_urt_and_author() {
        let p = timeline(
            &json!({"data":{"home":{"home_timeline_urt":{"instructions":[{"type":"TimelineAddEntries","entries":[{"entryId":"tweet-9","content":{"itemContent":{"tweet_results":{"result":{"rest_id":"9","core":{"user_results":{"result":{"rest_id":"7","core":{"screen_name":"jack","name":"Jack"},"legacy":{}}}},"legacy":{"full_text":"hi"}}}}}}]}]}}}}),
        );
        assert_eq!(p.posts.len(), 1);
        assert_eq!(p.posts[0].author.screen_name, "jack");
    }
    #[test]
    fn expands_and_strips_links() {
        let p = post(&json!({"rest_id":"1","quoted_status_result":{"result":{"rest_id":"2","legacy":{"full_text":"q"}}},"legacy":{"full_text":"see https://t.co/a https://t.co/m https://t.co/q","quoted_status_permalink":{"url":"https://t.co/q"},"entities":{"urls":[{"url":"https://t.co/a","expanded_url":"https://example.com/x"}],"media":[{"url":"https://t.co/m"}]}}})).unwrap();
        assert_eq!(p.text, "see https://example.com/x");
        assert_eq!(p.quoted.unwrap().id, "2");
    }
    #[test]
    fn timeline_entries_and_cursors() {
        let p = timeline(
            &json!({"instructions":[{"type":"TimelineAddEntries","entries":[{"entryId":"tweet-1","content":{"itemContent":{"tweet_results":{"result":{"rest_id":"1","legacy":{"full_text":"a"}}}}}},{"entryId":"cursor-bottom-2","content":{"value":"NEXT"}}]}]}),
        );
        assert_eq!(p.posts.len(), 1);
        assert_eq!(p.cursor_bottom.as_deref(), Some("NEXT"));
    }
    #[test]
    fn pinned_entry() {
        let p = timeline(
            &json!({"instructions":[{"type":"TimelinePinEntry","entry":{"entryId":"tweet-2","content":{"itemContent":{"tweet_results":{"result":{"rest_id":"2","legacy":{"full_text":"pin"}}}}}}}]}),
        );
        assert_eq!(p.posts.len(), 1);
    }
    #[test]
    fn parse_card_binding_values() {
        let p=post(&json!({"card":{"name":"summary_large_image","legacy":{"binding_values":[{"key":"card_url","value":{"string_value":"https://x.test"}},{"key":"title","value":{"string_value":"Title"}}]}},"legacy":{}})).unwrap();
        assert_eq!(p.card.unwrap().title, "Title");
    }
    #[test]
    fn thread_dedupes_a_focal_repeated_by_the_timeline() {
        let p = thread(&json!({
            "data": {
                "tweetResult": {"result": {"rest_id": "9", "legacy": {"full_text": "focal"}}},
                "threaded_conversation_with_injections": {"instructions": [
                    {"type": "TimelineAddEntries", "entries": [
                        {"entryId": "tweet-8", "content": {"itemContent":
                            {"tweet_results": {"result": {"rest_id": "8",
                                "legacy": {"full_text": "parent"}}}}}},
                        {"entryId": "tweet-9", "content": {"itemContent":
                            {"tweet_results": {"result": {"rest_id": "9",
                                "legacy": {"full_text": "focal again"}}}}}}
                    ]}
                ]}
            }
        }));
        let ids: Vec<&str> = p.posts.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, ["8", "9"]);
        // The timeline entry stands at its position; the tweetResult copy is
        // the duplicate and is dropped.
        assert_eq!(p.posts[1].text, "focal again");
    }
    #[test]
    fn thread_module_items_and_cursors() {
        let p = thread(&json!({"instructions": [
            {"type": "TimelineAddEntries", "entries": [
                {"entryId": "conversationthread-1", "content": {"items": [
                    {"entryId": "conversationthread-1-tweet-2", "item": {"itemContent":
                        {"tweet_results": {"result": {"rest_id": "2",
                            "legacy": {"full_text": "reply"}}}}}},
                    {"entryId": "conversationthread-1-tweet-3", "item": {"itemContent":
                        {"tweet_results": {"result": {"rest_id": "3",
                            "legacy": {"full_text": "nested"}}}}}},
                    {"entryId": "conversationthread-1-cursor", "item": {"itemContent":
                        {"__typename": "TimelineTimelineCursor", "cursorType": "ShowMore",
                         "value": "chain"}}}
                ]}},
                {"entryId": "cursor-bottom-4", "content":
                    {"cursorType": "Bottom", "value": "bottom"}}
            ]}
        ]}));
        let ids: Vec<&str> = p.posts.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, ["2", "3"]);
        assert!(p.posts[0].thread_continues_below());
        assert!(p.posts[1].thread_continues_above());
        assert!(!p.posts[1].thread_continues_below());
        assert_eq!(p.cursor_bottom.as_deref(), Some("bottom"));
    }
    #[test]
    fn thread_falls_back_to_a_showmore_cursor() {
        let p = thread(&json!({"instructions": [
            {"type": "TimelineAddEntries", "entries": [
                {"entryId": "tweet-5", "content": {"itemContent":
                    {"tweet_results": {"result": {"rest_id": "5",
                        "legacy": {"full_text": "solo"}}}}}},
                {"entryId": "cursor-showmorethread-6", "content":
                    {"cursorType": "ShowMore", "value": "showmore"}}
            ]}
        ]}));
        assert_eq!(p.posts.len(), 1);
        assert_eq!(p.cursor_bottom.as_deref(), Some("showmore"));
    }

    #[test]
    fn legacy_reply_body_drops_only_the_server_hidden_recipients() {
        let mut value = json!({
            "rest_id": "7",
            "legacy": {
                "in_reply_to_status_id_str": "6",
                "display_text_range": [8, 28],
                "full_text": "@author @author 😊 thanks"
            }
        });
        assert_eq!(post(&value).unwrap().text, "@author 😊 thanks");
        value["legacy"]["display_text_range"][0] = json!(0);
        assert_eq!(post(&value).unwrap().text, "@author @author 😊 thanks");
        value["legacy"]["display_text_range"][0] = json!(3);
        assert_eq!(post(&value).unwrap().text, "@author @author 😊 thanks");
    }
    /// A conversation page whose only continuation is one cursor entry.
    fn thread_with_cursor(cursor: Value) -> TimelinePage {
        thread(
            &json!({"instructions": [{"type": "TimelineAddEntries", "entries": [
                {"entryId": "tweet-5", "content": {"itemContent":
                    {"tweet_results": {"result": {"rest_id": "5",
                        "legacy": {"full_text": "solo"}}}}}},
                cursor
            ]}]}),
        )
    }

    #[test]
    fn a_spam_prompt_cursor_names_its_kind_and_words() {
        // x-web's prompt cursor prints displayTreatment.labelText (the
        // bundle's cursor cell), with the action text as its link.
        let page = thread_with_cursor(json!({"entryId": "cursor-showmorethreadsprompt-6",
        "content": {
            "__typename": "TimelineTimelineCursor",
            "cursorType": "ShowMoreThreadsPrompt",
            "value": "spam",
            "displayTreatment": {
                "labelText": {"text": "Show probable spam"},
                "actionText": {"text": "Show replies"}
            }
        }}));
        let prompt = page.prompt.expect("the named prompt is kept");
        assert_eq!(prompt.kind, PromptKind::Spam);
        assert_eq!(prompt.label, "Show probable spam");
        assert_eq!(prompt.cursor.as_deref(), Some("spam"));
        assert_eq!(
            page.cursor_bottom.as_deref(),
            Some("spam"),
            "the prompt cursor still pages the reply list"
        );
    }

    #[test]
    fn a_hidden_prompt_cursor_names_its_kind_and_words() {
        let page = thread_with_cursor(json!({"entryId": "cursor-showmore-7",
        "content": {
            "cursorType": "ShowMore",
            "value": "hidden",
            "displayTreatment": {"actionText": {"text": "Show hidden replies"}}
        }}));
        let prompt = page.prompt.expect("the named prompt is kept");
        assert_eq!(prompt.kind, PromptKind::Hidden);
        assert_eq!(prompt.label, "Show hidden replies");
    }

    #[test]
    fn a_plain_bottom_cursor_carries_no_prompt_of_its_own() {
        let page = thread_with_cursor(json!({"entryId": "cursor-bottom-8",
            "content": {"cursorType": "Bottom", "value": "bottom"}}));
        assert_eq!(page.cursor_bottom.as_deref(), Some("bottom"));
        assert_eq!(
            page.prompt, None,
            "a Bottom cursor leaves the footer its generic wording"
        );
    }

    #[test]
    fn thread_without_instructions_is_empty() {
        let p = thread(&json!({"data": {"tweetResult": {"result":
            {"__typename": "TweetTombstone"}}}}));
        assert!(p.posts.is_empty());
        assert_eq!(p.cursor_bottom, None);
    }

    /// A minimal legacy inbox: the users map, one conversation and the
    /// entries that set its order. Ids are fictional.
    fn dm_inbox_payload() -> Value {
        json!({
            "inbox_initial_state": {
                "users": {
                    "101": {"id_str": "101", "name": "Ada", "screen_name": "ada"},
                    "102": {"id_str": "102", "name": "Bob", "screen_name": "bob"},
                    "900": {"id_str": "900", "name": "Me", "screen_name": "me"}
                },
                "conversations": {
                    "c1": {
                        "conversation_id": "c1",
                        "type": "ONE_TO_ONE",
                        "participants": [{"user_id": "101"}, {"user_id": "900"}],
                        "last_read_event_id": "1000",
                        "messages": [
                            {"id": "1002", "sender_id": "101", "time": "2026-11-29T10:02:00.000Z",
                             "message_data": {"text": "second"}},
                            {"id": "1001", "sender_id": "900", "time": "2026-11-29T10:01:00.000Z",
                             "message_data": {"text": "first"}}
                        ]
                    },
                    "g1": {
                        "conversation_id": "g1",
                        "type": "GROUP_DM",
                        "participants": [{"user_id": "101"}, {"user_id": "102"}, {"user_id": "900"}],
                        "messages": [
                            {"id": "1003", "sender_id": "102", "time": "2026-11-29T10:03:00.000Z",
                             "message_data": {"text": "group"}}
                        ]
                    }
                },
                "entries": [
                    {"message": {"id": "1003", "conversation_id": "g1"}},
                    {"message": {"id": "1002", "conversation_id": "c1"}}
                ]
            }
        })
    }

    #[test]
    fn dm_inbox_parses_participants_messages_and_unread_state() {
        let inbox = dm_inbox(&dm_inbox_payload(), "900");
        assert_eq!(inbox.len(), 2);
        // The entries list puts the newest activity first.
        assert_eq!(inbox[0].id, "g1");
        let one_to_one = inbox.iter().find(|c| c.id == "c1").expect("c1");
        assert_eq!(one_to_one.participant.screen_name, "ada");
        assert_eq!(one_to_one.messages.len(), 2);
        // Thread order is oldest first regardless of payload order.
        assert_eq!(one_to_one.messages[0].text, "first");
        assert_eq!(one_to_one.messages[1].text, "second");
        assert!(one_to_one.messages[0].mine);
        assert!(!one_to_one.messages[1].mine);
        assert!(
            one_to_one.unread,
            "the newest message is newer than last_read"
        );
        let group = inbox.iter().find(|c| c.id == "g1").expect("g1");
        assert_eq!(group.participant.name, "Ada, Bob");
        assert_eq!(group.participant.screen_name, "");
        assert!(!group.unread, "a conversation without read state is read");
    }

    #[test]
    fn dm_inbox_flags_untrusted_conversations_as_requests() {
        let mut payload = dm_inbox_payload();
        payload["inbox_initial_state"]["conversations"]["c1"]["trusted"] = json!(false);
        let inbox = dm_inbox(&payload, "900");
        let requested = inbox.iter().find(|c| c.id == "c1").expect("c1");
        assert!(requested.request, "X marks a request untrusted");
        let normal = inbox.iter().find(|c| c.id == "g1").expect("g1");
        assert!(!normal.request, "a conversation without the flag is normal");
    }
    #[test]
    fn dm_inbox_merges_messages_from_the_timeline_entries() {
        let payload = json!({
            "inbox_initial_state": {
                "users": {
                    "101": {"id_str": "101", "name": "Ada", "screen_name": "ada"},
                    "900": {"id_str": "900", "name": "Me", "screen_name": "me"}
                },
                "conversations": {
                    "c1": {
                        "conversation_id": "c1",
                        "participants": [{"user_id": "101"}, {"user_id": "900"}],
                        "last_read_event_id": "1000"
                    }
                },
                "entries": [{"message": {
                    "id": "1002",
                    "time": "2026-11-29T10:02:00.000Z",
                    "conversation_id": "c1",
                    "message_data": {"sender_id": "101", "recipient_id": "900", "text": "live shape"}
                }}]
            }
        });
        let inbox = dm_inbox(&payload, "900");
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].messages.len(), 1);
        assert_eq!(inbox[0].messages[0].text, "live shape");
        assert!(!inbox[0].messages[0].mine);
        assert_eq!(inbox[0].participant.screen_name, "ada");
        assert!(inbox[0].unread);
    }

    #[test]
    fn dm_inbox_skips_conversations_without_readable_messages() {
        let mut payload = dm_inbox_payload();
        payload["inbox_initial_state"]["conversations"]["empty"] = json!({
            "conversation_id": "empty",
            "participants": [{"user_id": "101"}, {"user_id": "900"}],
            "messages": []
        });
        let inbox = dm_inbox(&payload, "900");
        assert_eq!(inbox.len(), 2);
        assert!(inbox.iter().all(|conversation| conversation.id != "empty"));
    }

    #[test]
    fn dm_inbox_without_the_state_key_is_empty() {
        assert!(dm_inbox(&json!({"errors": [{"message": "unsupported"}]}), "900").is_empty());
        assert!(dm_inbox(&json!({}), "900").is_empty());
    }

    #[test]
    fn dm_conversation_reads_entries_in_thread_order_and_its_cursor() {
        let payload = json!({
            "conversation_timeline": {
                "id": "c1",
                "status": "HAS_MORE",
                "min_entry_id": "1001",
                "users": {
                    "101": {"id_str": "101", "name": "Ada", "screen_name": "ada"},
                    "900": {"id_str": "900", "name": "Me", "screen_name": "me"}
                },
                "conversations": {
                    "c1": {
                        "conversation_id": "c1",
                        "participants": [{"user_id": "101"}, {"user_id": "900"}],
                        "last_read_event_id": "1002"
                    }
                },
                "entries": [
                    {"message": {"id": "1003", "conversation_id": "c1", "sender_id": "101",
                        "time": "2026-11-29T10:03:00.000Z",
                        "message_data": {"text": "third"}}},
                    {"message": {"id": "1002", "conversation_id": "c1", "sender_id": "900",
                        "time": "2026-11-29T10:02:00.000Z",
                        "message_data": {"text": "second"}}},
                    {"message": {"id": "1001", "conversation_id": "c1", "sender_id": "101",
                        "time": "2026-11-29T10:01:00.000Z",
                        "message_data": {"text": "first"}}}
                ]
            }
        });
        let (conversation, cursor) = dm_conversation(&payload, "900");
        assert_eq!(conversation.id, "c1");
        assert_eq!(conversation.participant.screen_name, "ada");
        let texts: Vec<&str> = conversation
            .messages
            .iter()
            .map(|message| message.text.as_str())
            .collect();
        assert_eq!(texts, ["first", "second", "third"]);
        assert!(conversation.messages[1].mine);
        assert!(conversation.unread);
        assert_eq!(cursor.as_deref(), Some("1001"));
        assert_eq!(
            conversation.messages[0].sender.screen_name, "ada",
            "the sender comes from the users map when the message omits it"
        );
    }

    #[test]
    fn dm_conversation_at_the_end_of_the_timeline_has_no_cursor() {
        let payload = json!({
            "conversation_timeline": {
                "id": "c1",
                "status": "AT_END",
                "min_entry_id": "1001",
                "users": {"101": {"id_str": "101", "name": "Ada", "screen_name": "ada"}},
                "entries": [{"message": {"id": "1001", "conversation_id": "c1",
                    "sender_id": "101", "time": "2026-11-29T10:01:00.000Z",
                    "message_data": {"text": "hello"}}}]
            }
        });
        let (conversation, cursor) = dm_conversation(&payload, "900");
        assert_eq!(conversation.messages.len(), 1);
        assert_eq!(conversation.participant.screen_name, "ada");
        assert_eq!(cursor, None);
    }

    #[test]
    fn dm_messages_normalise_epoch_millisecond_timestamps() {
        // The inbox sends message.time as epoch milliseconds and the instant
        // in message_data.time; the parser keeps the instant either way.
        let payload = json!({
            "id": "1", "conversation_id": "c1", "sender_id": "101",
            "time": "1724309716150",
            "message_data": {"text": "hi", "time": "2024-08-22T06:55:16.150Z"}
        });
        let message = dm_message(&payload, &json!({}), "900").expect("a message");
        assert_eq!(message.created_at, "2024-08-22T06:55:16.150Z");

        let milliseconds_only = json!({
            "id": "2", "conversation_id": "c1", "sender_id": "101",
            "time": "1724309716150",
            "message_data": {"text": "hi again"}
        });
        let message = dm_message(&milliseconds_only, &json!({}), "900").expect("a message");
        assert_eq!(message.created_at, "2024-08-22T06:55:16.150Z");
    }

    #[test]
    fn dm_messages_unwind_tco_links_and_entities() {
        let payload = json!({
            "id": "1", "sender_id": "101", "time": "2026-11-29T10:00:00.000Z",
            "message_data": {
                "text": "look &amp; see https://t.co/x",
                "entities": {"urls": [{"url": "https://t.co/x", "expanded_url": "https://example.com/a"}]}
            }
        });
        let message = dm_message(&payload, &json!({}), "900").expect("a message");
        assert_eq!(message.text, "look & see https://example.com/a");
    }

    /// A frame payload shaped like X's: a length-prefixed link, the artwork
    /// URL and the four labels that follow it.
    fn banner_payload() -> String {
        let mut bytes = vec![0x01, 0x05, b'h', b'e', b'l', b'l', b'o'];
        push_frame_value(&mut bytes, 0x00, "/global-trending/home");
        push_frame_value(&mut bytes, 0x0b, "https://example.test/art.png");
        for label in [
            "Global Trending",
            "The most popular posts",
            "/global-trending/home",
            "Explore",
        ] {
            push_frame_value(&mut bytes, 0x00, label);
        }
        STANDARD.encode(bytes)
    }

    /// Appends one `<tag><len><bytes>` value, X's encoding for a string.
    fn push_frame_value(bytes: &mut Vec<u8>, tag: u8, value: &str) {
        bytes.push(tag);
        bytes.push(u8::try_from(value.len()).unwrap_or_default());
        bytes.extend_from_slice(value.as_bytes());
    }

    #[test]
    fn a_trend_carries_the_query_of_its_search_deep_link() {
        let page = explore_timeline(&json!({
            "data": {"timeline": {"timeline": {"instructions": [{
                "type": "TimelineAddEntries",
                "entries": [{
                    "entryId": "trend-#Miosga",
                    "content": {
                        "entryType": "TimelineTimelineItem",
                        "itemContent": {
                            "itemType": "TimelineTrend",
                            "name": "#Miosga",
                            "rank": "3",
                            "trend_metadata": {"domain_context": "Politics · Trending"},
                            "trend_url": {"url": "twitter://search/?query=%23Miosga&src=trend_click"}
                        }
                    }
                }]
            }]}}}
        }));
        let ExploreEntry::Trend(trend) = &page.items[0] else {
            panic!("the entry is a trend");
        };
        assert_eq!(trend.search_query(), "#Miosga");
        assert_eq!(trend.rank, 3);
    }

    #[test]
    fn a_trend_without_a_search_link_searches_its_name() {
        let page = explore_timeline(&json!({
            "data": {"timeline": {"timeline": {"instructions": [{
                "type": "TimelineAddEntries",
                "entries": [{
                    "entryId": "trend-Spain",
                    "content": {"entryType": "TimelineTimelineItem", "itemContent": {
                        "itemType": "TimelineTrend", "name": "Spain"
                    }}
                }]
            }]}}}
        }));
        let ExploreEntry::Trend(trend) = &page.items[0] else {
            panic!("the entry is a trend");
        };
        assert_eq!(trend.query, None);
        assert_eq!(trend.search_query(), "Spain");
    }

    #[test]
    fn percent_escapes_decode_in_search_queries() {
        assert_eq!(percent_decode("%23Miosga"), "#Miosga");
        assert_eq!(percent_decode("Sch%C3%B6nen+1"), "Schönen 1");
        assert_eq!(percent_decode("100%"), "100%");
    }

    #[test]
    fn a_sports_carousel_frame_reserves_its_band() {
        let page = explore_timeline(&json!({
            "data": {"timeline": {"timeline": {"instructions": [{
                "type": "TimelineAddEntries",
                "entries": [
                    {
                        "entryId": "frame-JetfuelAllSportsCarousel",
                        "content": {
                            "entryType": "TimelineTimelineItem",
                            "clientEventInfo": {"component": "TrendingJetfuelAllSportsCarousel"},
                            "itemContent": {
                                "__typename": "TimelineFrame",
                                "itemType": "TimelineFrame",
                                "height": 156,
                                "payload": ""
                            }
                        }
                    },
                    {
                        "entryId": "trend-Spain",
                        "content": {
                            "entryType": "TimelineTimelineItem",
                            "itemContent": {"itemType": "TimelineTrend", "name": "Spain"}
                        }
                    }
                ]
            }]}}}
        }));
        assert!(matches!(page.items[0], ExploreEntry::Scores(ref cards) if cards.is_empty()));
        assert!(matches!(page.items[1], ExploreEntry::Divider));
    }

    #[test]
    fn a_frame_payload_yields_the_hero_card() {
        let banner = trending_banner(&banner_payload()).expect("a banner");
        assert_eq!(banner.title, "Global Trending");
        assert_eq!(banner.subtitle, "The most popular posts");
        assert_eq!(banner.action, "Explore");
        assert!(banner.image.ends_with("/art.png"));
        assert_eq!(banner.link.as_deref(), Some("/global-trending/home"));
    }

    #[test]
    fn a_payload_without_artwork_yields_no_banner() {
        assert!(trending_banner("").is_none());
        assert!(trending_banner(&STANDARD.encode(b"no urls here")).is_none());
    }

    #[test]
    fn xchat_inbox_groups_the_event_page_by_conversation() {
        let payload: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/xchat_inbox_events.json"))
                .expect("the synthetic event page is JSON");
        let rows = xchat_inbox(&payload, "9000000000000000001");
        assert_eq!(
            rows.len(),
            2,
            "two conversations, grouped from three events"
        );
        assert_eq!(rows[0].id, "1000000000000000001:9000000000000000001");
        assert_eq!(
            rows[0].messages[0].text, "Second synthetic preview",
            "the newest event is the row's preview"
        );
        assert_eq!(rows[0].messages[0].sender.id, "1000000000000000003");
        assert_eq!(
            rows[0].messages[0].created_at,
            epoch_ms_label("1700000600000")
        );
        assert!(rows[0].xchat);
        let named = rows
            .iter()
            .find(|row| row.id == "1000000000000000002:9000000000000000001")
            .expect("the second conversation");
        assert_eq!(
            named.participant.name, "Ada Example",
            "a message-request user names its sender"
        );
    }

    #[test]
    fn a_vote_answer_reads_the_updated_poll_card() {
        let payload: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/poll_vote.json"))
                .expect("the synthetic vote answer is JSON");
        let poll = poll_vote(&payload).expect("the card parses");
        assert_eq!(poll.choices.len(), 2);
        assert_eq!(poll.choices[0].label, "Synthetic yes");
        assert_eq!(poll.choices[0].count, 11);
        assert_eq!(poll.choices[1].count, 4);
        assert_eq!(
            poll.votes, 15,
            "the counts add up when the card omits a total"
        );
        assert_eq!(
            poll.selected,
            Some(0),
            "selected_choice is one-based on the wire"
        );
        assert_eq!(poll.card_uri, "card://synthetic-poll");
        assert_eq!(poll.vote_path, "passthrough/1");
        assert!(!poll.can_vote(), "a voted poll offers no second vote");
        assert!(!poll.final_results);
    }

    #[test]
    fn a_vote_answer_reads_the_caps_object_bindings() {
        // The live caps answer (1 Dec 2026) keys its binding_values by name,
        // with counts_are_final as a boolean value rather than the string
        // the timeline card binds.
        let payload = json!({
            "card": {
                "binding_values": {
                    "choice1_label": {"string_value": "Synthetic yes", "type": "STRING"},
                    "choice1_count": {"string_value": "11", "type": "STRING"},
                    "choice2_label": {"string_value": "Synthetic no", "type": "STRING"},
                    "choice2_count": {"string_value": "4", "type": "STRING"},
                    "counts_are_final": {"boolean_value": false, "type": "BOOLEAN"},
                    "selected_choice": {"string_value": "1", "type": "STRING"},
                    "api": {"string_value": "capi://passthrough/1", "type": "STRING"},
                }
            }
        });
        let poll = poll_vote(&payload).expect("the caps answer parses");
        assert_eq!(poll.choices.len(), 2);
        assert_eq!(poll.votes, 15);
        assert_eq!(poll.selected, Some(0));
        assert_eq!(poll.vote_path, "passthrough/1");
        assert!(!poll.final_results);
        assert!(!poll.can_vote(), "the answer says the vote landed");
    }

    #[test]
    fn an_open_poll_without_a_vote_can_be_voted() {
        let mut poll = Poll {
            choices: vec![
                PollChoice {
                    label: String::from("A"),
                    count: 3,
                },
                PollChoice {
                    label: String::from("B"),
                    count: 1,
                },
            ],
            card_uri: String::from("card://synthetic"),
            vote_path: String::from("passthrough/1"),
            ..Poll::default()
        };
        assert!(poll.can_vote());
        poll.selected = Some(1);
        assert!(!poll.can_vote(), "already voted");
        poll.selected = None;
        poll.final_results = true;
        assert!(!poll.can_vote(), "the counts are final");
        poll.final_results = false;
        poll.card_uri.clear();
        assert!(!poll.can_vote(), "no card to post against");
    }

    #[test]
    fn users_lookup_reads_names_handles_and_avatars() {
        let payload: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/users_lookup.json"))
                .expect("the synthetic lookup answer is JSON");
        let users = users_lookup(&payload);
        assert_eq!(users.len(), 2);
        assert_eq!(users[0].id, "1000000000000000002");
        assert_eq!(users[0].name, "Ada Example");
        assert_eq!(users[0].screen_name, "adaexample");
        assert_eq!(users[0].avatar_url, "https://example.invalid/ada.png");
        assert!(users[1].verified);
    }

    #[test]
    fn xchat_members_keep_only_the_found_ids() {
        let payload: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/xchat_members.json"))
                .expect("the synthetic member answer is JSON");
        let members = xchat_members(&payload);
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].id, "1000000000000000002");
    }

    #[test]
    fn xchat_inbox_reads_participants_and_the_plaintext_preview() {
        let event = {
            use base64::Engine as _;
            let mut bytes = Vec::new();
            for (id, value) in [
                (3u16, "42"),
                (6, "1700000000000"),
                (0x0100, "hello from the capture layout"),
            ] {
                bytes.push(0x0b);
                bytes.extend_from_slice(&id.to_be_bytes());
                bytes.extend_from_slice(
                    &u32::try_from(value.len()).unwrap_or_default().to_be_bytes(),
                );
                bytes.extend_from_slice(value.as_bytes());
            }
            STANDARD.encode(&bytes)
        };
        let payload = serde_json::json!({"data": {"get_initial_chat_page": {"items": [{
            "conversation_detail": {
                "conversation_id": "42:7",
                "participants_results": [
                    {"rest_id": "7", "result": {"core": {"name": "Viewer", "screen_name": "viewer"}}},
                    {"rest_id": "42", "result": {"core": {"name": "Fake Person", "screen_name": "fake"}, "avatar": {"image_url": "https://example.invalid/a.png"}}}
                ],
                "latest_message_events": [event]
            }
        }]}}});
        let rows = xchat_inbox(&payload, "7");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "42:7");
        assert_eq!(rows[0].participant.screen_name, "fake");
        assert_eq!(rows[0].messages[0].text, "hello from the capture layout");
        assert_eq!(
            rows[0].messages[0].created_at,
            epoch_ms_label("1700000000000"),
            "the envelope timestamp fills the row's relative time"
        );
    }

    #[test]
    fn a_length_prefixed_string_is_read_only_when_it_fits() {
        let bytes = [0x00, 0x03, b'a', b'b', b'c', 0x00];
        assert_eq!(read_frame_string(&bytes, 2).as_deref(), Some("abc"));
        assert!(
            read_frame_string(&bytes, 1).is_none(),
            "no tag before the length"
        );
        let short = [0x00, 0x09, b'a', b'b'];
        assert!(
            read_frame_string(&short, 2).is_none(),
            "length past the payload"
        );
    }

    #[test]
    fn the_url_search_skips_text_that_is_not_length_prefixed() {
        let bytes = b"xhttps://nope.example/".to_vec();
        assert!(frame_url(&bytes).is_none());
    }

    #[test]
    fn the_others_count_is_the_total_less_the_named_user() {
        // X's own sentence for five likers reads "User 0 and 4 others", and
        // for three "User 0 and 2 others": the count is always the payload's
        // fromUsers total less the one it names.
        let five = legacy_aggregate_notification(
            "users_liked_your_tweet",
            "heart_icon",
            "User 0 and 4 others liked your post",
            &["501", "502", "503", "504", "505"],
            &["504", "501", "505", "502", "503"],
        );
        let (items, _) = notifications(&five);
        let item = &items[0];
        assert_eq!(item.kind, NotificationKind::Like);
        assert_eq!(item.actor.screen_name, "user0", "the named user leads");
        assert_eq!(item.others.len(), 4, "and 4 others on a 5-user row");
        assert_eq!(
            item.message.as_deref(),
            Some("User 0 and 4 others liked your post")
        );

        let three = legacy_aggregate_notification(
            "users_liked_your_tweet",
            "heart_icon",
            "User 0 and 2 others liked your post",
            &["601", "602", "603"],
            &["603", "601", "602"],
        );
        let (items, _) = notifications(&three);
        assert_eq!(items[0].actor.screen_name, "user0");
        assert_eq!(items[0].others.len(), 2);
    }

    #[test]
    fn retweets_and_follows_count_their_others_the_same_way() {
        let repost = legacy_aggregate_notification(
            "users_retweeted_your_tweet",
            "retweet_icon",
            "User 0 and 3 others reposted your post",
            &["701", "702", "703", "704"],
            &["703", "701", "704", "702"],
        );
        let (items, _) = notifications(&repost);
        assert_eq!(items[0].kind, NotificationKind::Repost);
        assert_eq!(items[0].actor.screen_name, "user0");
        assert_eq!(items[0].others.len(), 3, "a 4-user repost row");

        let follows = legacy_aggregate_notification(
            "users_followed_you",
            "person_icon",
            "User 0 and 2 others followed you",
            &["801", "802", "803"],
            &["802", "801", "803"],
        );
        let (items, _) = notifications(&follows);
        assert_eq!(items[0].kind, NotificationKind::Follow);
        assert_eq!(items[0].actor.screen_name, "user0");
        assert_eq!(items[0].others.len(), 2, "a 3-user follow row");

        // A lone follower names itself and counts nobody.
        let one = legacy_aggregate_notification(
            "users_followed_you",
            "person_icon",
            "User 0 followed you",
            &["901"],
            &["901"],
        );
        let (items, _) = notifications(&one);
        assert!(items[0].others.is_empty());
        assert_eq!(items[0].actor.screen_name, "user0");
    }

    /// One legacy inbox page with a single notification whose icon id and
    /// element name the kind, and whose reference carries the notification's
    /// own link: the shape every payload row above uses, anonymised.
    fn legacy_kinded_notification(icon: &str, element: &str, message: &str, url: &str) -> Value {
        json!({
            "globalObjects": {
                "users": {"42": {"id_str": "42", "name": "Ada", "screen_name": "ada"}},
                "notifications": {"n1": {
                    "id": "n1",
                    "icon": {"id": icon},
                    "message": {"text": message},
                    "timestampMs": "1795884403172"
                }}
            },
            "timeline": {"instructions": [{"addEntries": {"entries": [
                {"entryId": "notification-n1", "sortIndex": "1795884403172", "content": {"item": {
                    "content": {"notification": {
                        "id": "n1",
                        "fromUsers": ["42"],
                        "targetTweets": [],
                        "url": {"urlType": "ExternalUrl", "url": url}
                    }},
                    "clientEventInfo": {"element": element}
                }}}
            ]}}]}
        })
    }

    #[test]
    fn every_notification_icon_maps_to_its_own_kind() {
        // One row per icon id / element the inbox can send. The first three
        // are the ones the saved payloads carry (heart_icon, person_icon);
        // the rest are the kinds the same shape serves.
        for (icon, element, expected) in [
            (
                "heart_icon",
                "users_liked_your_tweet",
                NotificationKind::Like,
            ),
            (
                "heart_icon",
                "user_liked_multiple_tweets",
                NotificationKind::Like,
            ),
            (
                "person_icon",
                "users_followed_you",
                NotificationKind::Follow,
            ),
            (
                "retweet_icon",
                "users_retweeted_your_tweet",
                NotificationKind::Repost,
            ),
            ("reply_icon", "reply_to_tweet", NotificationKind::Reply),
            ("mention_icon", "user_mention", NotificationKind::Mention),
            ("quote_icon", "quote_of_tweet", NotificationKind::Quote),
            (
                "bell_icon",
                "new_post_from_user",
                NotificationKind::NewPosts,
            ),
            ("login_icon", "login_notification", NotificationKind::Login),
            (
                "security_icon",
                "security_notification",
                NotificationKind::Security,
            ),
            (
                "premium_icon",
                "premium_notification",
                NotificationKind::Premium,
            ),
            ("space_icon", "space_started", NotificationKind::Spaces),
            (
                "milestone_icon",
                "milestone_reached",
                NotificationKind::Milestone,
            ),
            ("list_icon", "added_to_list", NotificationKind::ListAdded),
        ] {
            let payload =
                legacy_kinded_notification(icon, element, "A sentence", "https://x.com/i/lists/42");
            let (items, _) = notifications(&payload);
            assert_eq!(items[0].kind, expected, "{icon} / {element}");
        }
    }

    #[test]
    fn a_notification_keeps_its_own_link() {
        let payload = legacy_kinded_notification(
            "list_icon",
            "added_to_list",
            "Ada added you to a List",
            "https://twitter.com/i/lists/42",
        );
        let (items, _) = notifications(&payload);
        assert_eq!(
            items[0].url.as_deref(),
            Some("https://twitter.com/i/lists/42")
        );
        // A row without a link keeps none rather than an empty string.
        let bare = legacy_kinded_notification("heart_icon", "users_liked_your_tweet", "Honk", "");
        let (items, _) = notifications(&bare);
        assert_eq!(items[0].url, None);
    }

    #[test]
    fn the_liked_page_lists_the_posts_its_endpoint_returns() {
        // The endpoint answers in the inbox's legacy shape: posts in
        // globalObjects.tweets, named by the timeline's tweet entries.
        let payload = json!({
            "globalObjects": {
                "users": {
                    "7": {"id_str": "7", "name": "Ada", "screen_name": "ada"},
                    "8": {"id_str": "8", "name": "Bob", "screen_name": "bob"}
                },
                "tweets": {
                    "11": {
                        "id_str": "11",
                        "full_text": "first liked post",
                        "user_id_str": "7",
                        "created_at": "Mon Nov 17 10:00:00 +0000 2025",
                        "favorite_count": 3,
                        "entities": {}
                    },
                    "12": {
                        "id_str": "12",
                        "full_text": "second liked post",
                        "user_id_str": "8",
                        "created_at": "Mon Nov 17 11:00:00 +0000 2025",
                        "favorite_count": 5,
                        "entities": {}
                    }
                }
            },
            "timeline": {"instructions": [{"addEntries": {"entries": [
                {"entryId": "tweet-11", "content": {"item": {"content": {"tweet": {"id": "11"}}}}},
                {"entryId": "tweet-12", "content": {"item": {"content": {"tweet": {"id": "12"}}}}},
                {"entryId": "main-user-7", "content": {"item": {"content": {"timelineModule": {}}}}}
            ]}}]}
        });
        let posts = notification_view(&payload);
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[0].id, "11");
        assert_eq!(posts[0].text, "first liked post");
        assert_eq!(posts[0].author.screen_name, "ada");
        assert_eq!(posts[0].metrics.likes, 3);
        assert_eq!(posts[1].id, "12");
        assert_eq!(posts[1].author.screen_name, "bob");
        assert_eq!(posts[1].metrics.likes, 5);
        // A payload with no tweets parses to no posts, not an error.
        assert!(notification_view(&json!({"data": {}})).is_empty());
    }

    #[test]
    fn a_multi_post_like_keeps_its_liked_page() {
        let mut payload = legacy_kinded_notification(
            "heart_icon",
            "user_liked_multiple_tweets",
            "Ada liked 2 of your posts",
            "https://x.com/ada",
        );
        let reference = &mut payload["timeline"]["instructions"][0]["addEntries"]["entries"][0]["content"]
            ["item"]["content"]["notification"];
        reference["url"] = json!({
            "urlType": "UrtEndpoint",
            "url": "/2/notifications/view/F55.json",
            "urtEndpointOptions": {"title": "Liked", "subtitle": "by Ada"}
        });
        let (items, _) = notifications(&payload);
        let view = items[0].view.as_ref().expect("a Liked page");
        assert_eq!(view.url, "/2/notifications/view/F55.json");
        assert_eq!(view.title, "Liked");
        assert_eq!(view.subtitle.as_deref(), Some("by Ada"));
        // The row still keeps the same link for anything that reads it.
        assert_eq!(
            items[0].url.as_deref(),
            Some("/2/notifications/view/F55.json")
        );
        // A status link is not a Liked page.
        let plain = legacy_kinded_notification(
            "heart_icon",
            "users_liked_your_tweet",
            "Ada liked your post",
            "https://x.com/ada/status/9",
        );
        let (items, _) = notifications(&plain);
        assert!(items[0].view.is_none());
    }
}

/// The places a `geo/places` answer carries, for the composer's location
/// sheet. Each entry nests the place under `place`; `geo_search_request_id`
/// rides at the top of the answer and every place echoes it.
pub fn places(v: &Value) -> Vec<Place> {
    let search = s(v, &["geo_search_request_id"]);
    let some = v.get("places").and_then(Value::as_array);
    let mut out = Vec::new();
    for entry in some.into_iter().flatten() {
        let place = entry.get("place").unwrap_or(entry);
        let id = s(place, &["id"]);
        if id.is_empty() {
            debug!("skipping a place without an id");
            continue;
        }
        out.push(Place {
            id: id.to_owned(),
            name: s(place, &["name"]).to_owned(),
            full_name: s(place, &["full_name"]).to_owned(),
            kind: s(place, &["place_type"]).to_owned(),
            country: s(place, &["country"]).to_owned(),
            geo_search_request_id: text(entry, &["geo_search_request_id"])
                .unwrap_or_else(|| search.to_owned()),
        });
    }
    out
}

/// Reconstructs the fields x-web passes when editing a legacy unsent row.
pub(super) fn unsent_post_request(row: &Value) -> Option<Value> {
    let legacy = row.get("legacy").unwrap_or(row);
    if let Some(request) = row.get("post_tweet_request")
        && request["status"].is_string()
    {
        return Some(request.clone());
    }
    let status = text(legacy, &["full_text"])
        .or_else(|| text(legacy, &["text"]))
        .or_else(|| text(legacy, &["status"]))?;
    let media = legacy
        .pointer("/extended_entities/media")
        .or_else(|| row.pointer("/extended_entities/media"))
        .or_else(|| legacy.pointer("/entities/media"))
        .and_then(Value::as_array);
    let ids = if let Some(media) = media {
        media
            .iter()
            .map(|item| {
                item["id_str"]
                    .as_str()
                    .or_else(|| item["media_id"].as_str())
            })
            .collect::<Option<Vec<_>>>()?
    } else {
        Vec::new()
    };
    let mut body = serde_json::json!({
        "status": unescape(&status),
        "exclude_reply_user_ids": [],
        "media_ids": ids,
        "thread_tweets": [],
    });
    for field in [
        "media_ids",
        "media_options",
        "richtext_options",
        "thread_tweets",
        "attachment_url",
        "cashtag_attachment_options",
        "content_disclosure_options",
        "exclude_reply_user_ids",
        "auto_populate_reply_metadata",
        "card_uri",
        "geo",
    ] {
        if let Some(value) = row
            .get(field)
            .or_else(|| legacy.get(field))
            .filter(|v| !v.is_null())
        {
            body[field] = value.clone();
        }
    }
    if let Some(reply) = text(legacy, &["in_reply_to_status_id_str"])
        .or_else(|| text(legacy, &["in_reply_to_status_id"]))
        .filter(|id| !id.is_empty())
    {
        body["in_reply_to_status_id"] = serde_json::json!(reply);
        body["auto_populate_reply_metadata"] = serde_json::json!(true);
    }
    Some(body)
}

/// The account's scheduled posts from `FetchScheduledTweets`.
///
/// Each list entry is a tweet-shaped node with `rest_id`, a legacy text and a
/// `scheduling_info.execute_at` (epoch seconds); the client keeps the id, the
/// text and the time the Unsent posts list draws.
pub fn scheduled_posts(v: &Value) -> Vec<ScheduledPost> {
    let list = v
        .pointer("/viewer/scheduled_tweet_list")
        .or_else(|| v.pointer("/data/viewer/scheduled_tweet_list"))
        .and_then(Value::as_array);
    let mut out = Vec::new();
    for entry in list.into_iter().flatten() {
        let id = s(entry, &["rest_id"]);
        if id.is_empty() {
            debug!("skipping a scheduled post without an id");
            continue;
        }
        let legacy = entry.get("legacy").unwrap_or(entry);
        let body = text(legacy, &["full_text"])
            .or_else(|| text(legacy, &["text"]))
            .or_else(|| text(entry, &["post_tweet_request", "status"]))
            .unwrap_or_default();
        let execute_at = entry
            .get("scheduling_info")
            .and_then(|info| {
                info.get("execute_at").and_then(|value| {
                    value
                        .as_i64()
                        .or_else(|| value.as_str().and_then(|t| t.parse().ok()))
                })
            })
            .unwrap_or_default();
        out.push(ScheduledPost {
            id: id.to_owned(),
            text: unescape(&body),
            execute_at,
            request: unsent_post_request(entry),
        });
    }
    out
}

#[cfg(test)]
mod composer_parse_tests {
    use super::{created_bookmark_folder_id, places, scheduled_posts};
    use serde_json::json;

    #[test]
    fn published_places_do_not_expose_coordinates_or_bare_geo_ids() {
        let input =
            serde_json::from_str(include_str!("../../tests/fixtures/located_post.json")).unwrap();
        let post = super::post(&input).unwrap();
        let place = post.place.unwrap();
        assert_eq!(place.full_name, "Port Sample, Testland");
        assert_eq!(place.id, "fixture-port");
        let mut no_place = input;
        no_place["legacy"]["place"] = serde_json::Value::Null;
        assert!(super::post(&no_place).unwrap().place.is_none());
    }

    #[test]
    fn places_read_the_id_name_and_search() {
        let answer = json!({
            "geo_search_request_id": "search-9",
            "places": [
                {"place": {"id": "1", "name": "London", "full_name": "London, England",
                           "place_type": "City", "country": "United Kingdom"}},
                {"place": {"id": "2", "name": "Paris"}, "geo_search_request_id": "own"},
                {"place": {"name": "no id"}}
            ]
        });
        let places = places(&answer);
        assert_eq!(places.len(), 2, "an entry without an id is skipped");
        assert_eq!(places[0].id, "1");
        assert_eq!(places[0].name, "London");
        assert_eq!(places[0].full_name, "London, England");
        assert_eq!(places[0].kind, "City");
        assert_eq!(places[0].geo_search_request_id, "search-9");
        assert_eq!(places[1].geo_search_request_id, "own");
    }

    #[test]
    fn scheduled_posts_read_the_id_text_and_time() {
        let answer = json!({"viewer": {"scheduled_tweet_list": [
            {"rest_id": "77", "legacy": {"full_text": "later &amp; co"},
             "extended_entities": {"media": [{"id_str": "700"}]},
             "scheduling_info": {"execute_at": "1800000000"}},
            {"rest_id": "78", "post_tweet_request": {"status": "from the request"},
             "scheduling_info": {"execute_at": 1800000600}},
            {"legacy": {"text": "no id"}}
        ]}});
        let posts = scheduled_posts(&answer);
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[0].id, "77");
        assert_eq!(posts[0].text, "later & co");
        assert_eq!(posts[0].execute_at, 1_800_000_000);
        assert_eq!(posts[0].request.as_ref().unwrap()["media_ids"][0], "700");
        assert_eq!(posts[0].request.as_ref().unwrap()["status"], "later & co");
        assert_eq!(posts[1].text, "from the request");
        assert_eq!(posts[1].execute_at, 1_800_000_600);
    }

    #[test]
    fn an_empty_scheduled_answer_is_an_empty_list() {
        assert_eq!(scheduled_posts(&json!({})).len(), 0);
        assert_eq!(places(&json!({})).len(), 0);
    }

    #[test]
    fn a_created_folder_names_the_id_its_later_writes_use() {
        // The bundle reads the new folder from `bookmark_collection_create`
        // and stores it under its id, so either of X's id spellings works.
        let answer = json!({"data": {"bookmark_collection_create": {
            "rest_id": "1234567890123456789", "name": "Ideas"
        }}});
        assert_eq!(
            created_bookmark_folder_id(&answer).as_deref(),
            Some("1234567890123456789")
        );
        let bare = json!({"bookmark_collection_create": {"id": "42"}});
        assert_eq!(created_bookmark_folder_id(&bare).as_deref(), Some("42"));
        let numeric = json!({"data": {"bookmark_collection_create": {"id": 43}}});
        assert_eq!(created_bookmark_folder_id(&numeric).as_deref(), Some("43"));
        // A create whose answer carries no folder leaves the caller to reload.
        assert!(created_bookmark_folder_id(&json!({"data": {}})).is_none());
    }
}
