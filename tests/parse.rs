//! Fixture-based validation of GraphQL and legacy response parsing.
#![expect(
    dead_code,
    reason = "the test module imports all frozen models to exercise parser mappings"
)]
#[path = "../src/data/models.rs"]
mod model_types;
mod data {
    pub mod models {
        pub use crate::model_types::*;
    }
}
#[path = "../src/api/feedback.rs"]
mod feedback;
#[path = "../src/api/jetfuel.rs"]
mod jetfuel;
#[path = "../src/api/parse.rs"]
mod parse;

use serde_json::{Value, json};

fn fixture(path: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).expect("fixture exists"))
        .expect("valid fixture")
}

#[test]
fn parses_fixture_home_page_and_views() {
    let page = parse::timeline(&fixture("tests/fixtures/home_timeline.json"));
    assert_eq!(page.posts.first().expect("post").id, "100");
    assert_eq!(page.posts[0].metrics.views, 102);
}

#[test]
fn parses_fixture_home_top_and_bottom_cursors() {
    let page = parse::timeline(&fixture("tests/fixtures/home_timeline.json"));
    assert_eq!(page.cursor_top.as_deref(), Some("TOP"));
    assert_eq!(page.cursor_bottom.as_deref(), Some("BOTTOM"));
}

#[test]
fn parses_fixture_user_core_schema() {
    let v = fixture("tests/fixtures/user.json");
    let user = parse::user(&v["data"]["user"]["result"]);
    assert_eq!(user.screen_name, "grace");
    assert_eq!(user.followers_count, 1200);
}

#[test]
fn parses_fixture_user_badge_and_avatar() {
    let v = fixture("tests/fixtures/user.json");
    let user = parse::user(&v["data"]["user"]["result"]);
    assert!(user.is_blue);
    assert_eq!(user.verified_type.as_deref(), Some("Government"));
    assert!(user.avatar_url.contains("400x400"));
}

#[test]
fn parses_the_pinned_post_of_both_user_shapes() {
    let current: Value =
        serde_json::from_str(r#"{"rest_id":"1","pinned_items":{"tweet_ids_str":["42","43"]}}"#)
            .expect("valid json");
    assert_eq!(parse::user(&current).pinned_tweet_id.as_deref(), Some("42"));

    let legacy: Value =
        serde_json::from_str(r#"{"id_str":"1","screen_name":"ada","pinned_tweet_ids_str":["7"]}"#)
            .expect("valid json");
    assert_eq!(parse::user(&legacy).pinned_tweet_id.as_deref(), Some("7"));

    let none: Value =
        serde_json::from_str(r#"{"rest_id":"1","pinned_items":{}}"#).expect("valid json");
    assert_eq!(parse::user(&none).pinned_tweet_id, None);
}

#[test]
fn parses_the_affiliate_badge_and_the_subscription_flag() {
    let current: Value = serde_json::from_str(
        r#"{"rest_id":"1","screen_name":"ada",
            "affiliates_highlighted_label":{"label":{
                "badge":{"url":"https://example.invalid/badge.png"},
                "description":"Example Co","userLabelType":"BusinessLabel"}},
            "creator_subscriptions_count":2}"#,
    )
    .expect("valid json");
    let user = parse::user(&current);
    assert_eq!(
        user.affiliate_badge_url.as_deref(),
        Some("https://example.invalid/badge.png")
    );
    assert!(user.subscriptions_enabled, "two subscription products");

    // Eligibility alone is not an offering, and an account that hides its
    // subscriptions from the profile gets no pill (x.com/elonmusk).
    let eligible: Value = serde_json::from_str(
        r#"{"rest_id":"2","screen_name":"grace","super_follow_eligible":true}"#,
    )
    .expect("valid json");
    let user = parse::user(&eligible);
    assert!(!user.subscriptions_enabled);
    assert!(
        !user.has_subscriptions,
        "eligibility alone is not a subscription"
    );

    let hidden: Value = serde_json::from_str(
        r#"{"rest_id":"2","screen_name":"grace",
            "creator_subscriptions_count":257,
            "super_follow_eligible":true,
            "has_hidden_subscriptions_on_profile":true}"#,
    )
    .expect("valid json");
    let user = parse::user(&hidden);
    assert!(!user.subscriptions_enabled, "a hidden offer shows no pill");
    assert!(user.has_subscriptions, "the Subs tab still appears");

    let plain: Value = serde_json::from_str(
        r#"{"rest_id":"3","screen_name":"linus","affiliates_highlighted_label":{}}"#,
    )
    .expect("valid json");
    let user = parse::user(&plain);
    assert_eq!(user.affiliate_badge_url, None);
    assert!(!user.subscriptions_enabled);
}

#[test]
fn a_public_birthday_is_parsed_and_a_private_one_is_not() {
    // X ships the birthdate with two visibilities: the month and day, and the
    // year. nasa-profile.html shows "Born October 1, 1958" when both are public.
    let shared: Value = serde_json::from_str(
        r#"{"rest_id":"1","screen_name":"ada",
            "legacy_extended_profile":{"birthdate":{
            "day":2,"month":4,"year":1990,"visibility":"Public",
            "year_visibility":"Public"}}}"#,
    )
    .expect("valid json");
    let user = parse::user(&shared);
    assert!(user.birthday_public, "a public month and day");
    let birthday = user.birthday.expect("a birthday");
    assert_eq!(birthday.month_day, Some((4, 2)));
    assert_eq!(birthday.year, Some(1990));

    // A year-only birthday still gets an entry ("Born in 1990").
    let year_only: Value = serde_json::from_str(
        r#"{"rest_id":"2","screen_name":"grace",
            "legacy_extended_profile":{"birthdate":{
            "day":2,"month":4,"year":1990,"visibility":"Self",
            "year_visibility":"Public"}}}"#,
    )
    .expect("valid json");
    let user = parse::user(&year_only);
    assert!(!user.birthday_public, "the month and day stayed private");
    let birthday = user.birthday.expect("a birth date");
    // The values are kept whatever their visibility (the edit sheet needs
    // them); the header gates on birthday_public.
    assert_eq!(birthday.month_day, Some((4, 2)));
    assert_eq!(birthday.year, Some(1990));

    let private: Value = serde_json::from_str(
        r#"{"rest_id":"3","screen_name":"ada2",
            "legacy_extended_profile":{"birthdate":{
            "day":2,"month":4,"year":1990,"visibility":"Self",
            "year_visibility":"Self"}}}"#,
    )
    .expect("valid json");
    let user = parse::user(&private);
    assert!(!user.birthday_public);
    assert_eq!(
        user.birthday.expect("the account's own date").month_day,
        Some((4, 2))
    );

    // A payload with no birthdate at all stays empty.
    let none: Value =
        serde_json::from_str(r#"{"rest_id":"4","screen_name":"x"}"#).expect("valid json");
    assert_eq!(parse::user(&none).birthday, None);
}
#[test]
fn parses_the_affiliate_tally_and_the_fan_label() {
    // The business profile shape X returns with the auxiliary-label field
    // toggle: the tally sits under business_account, the label beside it.
    let business: Value = serde_json::from_str(
        r#"{"rest_id":"1","screen_name":"X",
            "business_account":{"affiliates_count":723},
            "parody_commentary_fan_label":"Fan"}"#,
    )
    .expect("valid json");
    let user = parse::user(&business);
    assert_eq!(user.affiliates_count, 723);
    assert_eq!(user.fan_label.as_deref(), Some("Fan"));

    // X sends "None" for the many accounts without a label, and no tally.
    let plain: Value = serde_json::from_str(
        r#"{"rest_id":"2","screen_name":"ada",
            "parody_commentary_fan_label":"None"}"#,
    )
    .expect("valid json");
    let user = parse::user(&plain);
    assert_eq!(user.affiliates_count, 0);
    assert_eq!(user.fan_label, None);
}
#[test]
fn parses_the_professional_category_translate_flag_and_media_tally() {
    let business: Value = serde_json::from_str(
        r#"{"rest_id":"1","screen_name":"godot",
            "professional":{"category":[{"name":"Software Application","id":986}],
                            "professional_type":"Business"},
            "is_profile_translatable":true,
            "tweet_counts":{"media_tweets":11,"tweets":40}}"#,
    )
    .expect("valid json");
    let user = parse::user(&business);
    assert_eq!(
        user.professional_category.as_deref(),
        Some("Software Application")
    );
    assert!(user.translatable_bio);
    assert_eq!(user.media_count, 11);

    let plain: Value =
        serde_json::from_str(r#"{"rest_id":"2","screen_name":"ada"}"#).expect("valid json");
    let user = parse::user(&plain);
    assert_eq!(user.professional_category, None);
    assert!(!user.translatable_bio);
    assert_eq!(user.media_count, 0);
}

#[test]
fn parses_a_profile_self_thread_as_a_conversation_module() {
    let payload: Value = serde_json::from_str(
        r#"{"data":{"user":{"result":{"__typename":"User","timeline":{"timeline":{
            "instructions":[{"type":"TimelineAddEntries","entries":[
              {"entryId":"tweet-1","content":{"entryType":"TimelineTimelineItem",
                "itemContent":{"itemType":"TimelineTweet","tweet_results":{"result":{
                  "rest_id":"1","legacy":{"full_text":"solo","id_str":"1","screen_name":"ada"}}}}}},
              {"entryId":"profile-conversation-9","content":{
                "entryType":"TimelineTimelineModule","displayType":"VerticalConversation",
                "items":[
                  {"item":{"itemContent":{"itemType":"TimelineTweet","tweet_results":{"result":{
                     "rest_id":"2","legacy":{"full_text":"thread one","id_str":"2","screen_name":"ada"}}}}}},
                  {"item":{"itemContent":{"itemType":"TimelineTweet","tweetDisplayType":"SelfThread",
                     "tweet_results":{"result":{
                     "rest_id":"3","legacy":{"full_text":"thread two","id_str":"3","screen_name":"ada"}}}}}},
                  {"item":{"itemContent":{"cursorType":"ShowMoreThreads","value":"CUR"}}}
                ]}}
            ]}]}}}}}}"#,
    )
    .expect("valid json");
    let page = parse::timeline(&payload["data"]["user"]["result"]);
    let ids: Vec<&str> = page.posts.iter().map(|post| post.id.as_str()).collect();
    assert_eq!(ids, ["1", "2", "3"], "the module keeps its order");
    let thread = &page.posts[1..];
    assert_eq!((thread[0].thread_index, thread[0].thread_len), (0, 2));
    assert!(thread[0].thread_continues_below(), "the rail starts on top");
    assert!(thread[1].thread_continues_above(), "and lands on the reply");
    assert!(thread[1].self_thread, "x-web labels self-thread rows");
    // A module cursor without a custom label closes as "Show this thread".
    assert_eq!(thread[1].thread_more.as_deref(), Some("Show this thread"));
    assert_eq!(thread[1].thread_cursor.as_deref(), Some("CUR"));
    assert!(
        !page.posts[0].thread_continues_below(),
        "a lone post stays unconnected"
    );
}

#[test]
fn parses_fixture_search_entry() {
    let page = parse::timeline(&fixture("tests/fixtures/search.json"));
    assert_eq!(page.posts.first().expect("search post").text, "Search hit");
}

#[test]
fn parses_fixture_search_people_page_as_accounts() {
    let page = parse::timeline(&fixture("tests/fixtures/search_people.json"));
    let handles: Vec<&str> = page
        .users
        .iter()
        .map(|user| user.screen_name.as_str())
        .collect();
    assert_eq!(
        handles,
        ["ada", "grace"],
        "cursors are skipped and a repeated account is dropped"
    );
    assert!(page.posts.is_empty(), "a People page carries no posts");
    assert_eq!(page.cursor_bottom.as_deref(), Some("PEOPLE-NEXT"));
    assert!(page.users[0].avatar_url.contains("400x400"));
    assert!(page.users[0].is_blue);
    assert_eq!(page.users[1].followers_count, 3400);
}

#[test]
fn parses_fixture_search_lists_page_as_lists() {
    let page = parse::timeline(&fixture("tests/fixtures/search_lists.json"));
    assert!(page.posts.is_empty(), "a Lists page carries no posts");
    assert_eq!(page.cursor_bottom.as_deref(), Some("LISTS-NEXT"));
    assert_eq!(page.lists.len(), 2);
    let list = page.lists.first().expect("the public list");
    assert_eq!(list.id, "5001");
    assert_eq!(list.name, "Rust & GPUI");
    assert_eq!(list.member_count, 4210);
    assert_eq!(list.subscriber_count, 318);
    assert!(!list.is_private);
    assert_eq!(list.owner.screen_name, "ada");
    assert!(
        list.thumbnail_url
            .as_deref()
            .is_some_and(|url| url.ends_with("_400x400.jpg")),
        "the square banner is what the thumbnail crops"
    );
    assert!(page.lists[1].is_private, "mode Private marks the lock");
    assert!(page.lists[1].thumbnail_url.is_none());
}

#[test]
fn parses_fixture_typeahead_accounts() {
    let users = parse::typeahead_users(&fixture("tests/fixtures/typeahead.json"));
    let handles: Vec<&str> = users.iter().map(|user| user.screen_name.as_str()).collect();
    assert_eq!(
        handles,
        ["ada", "grace"],
        "a handle-less account and a repeat are skipped"
    );
    assert!(users[0].avatar_url.contains("400x400"));
    assert!(users[0].is_blue);
}
#[test]
fn parses_fixture_typeahead_topics() {
    let topics = parse::typeahead_topics(&fixture("tests/fixtures/typeahead.json"));
    assert_eq!(topics, ["Rust"]);
}

#[test]
fn search_products_match_the_wire_values() {
    let products = [
        data::models::SearchProduct::Top,
        data::models::SearchProduct::Latest,
        data::models::SearchProduct::People,
        data::models::SearchProduct::Media,
        data::models::SearchProduct::Lists,
    ];
    let wire: Vec<&str> = products.iter().map(|product| product.wire()).collect();
    assert_eq!(wire, ["Top", "Latest", "People", "Media", "Lists"]);
}
#[test]
fn selects_fixture_best_video_variant() {
    let page = parse::timeline(&fixture("tests/fixtures/search.json"));
    assert_eq!(page.posts[0].media[0].url, "https://video.test/high.mp4");
}

#[test]
fn strips_trailing_tco_media_link() {
    let page = parse::timeline(&fixture("tests/fixtures/search.json"));
    assert_eq!(page.posts[0].text, "Search hit");
}

#[test]
fn parses_detail_quote() {
    let page = parse::thread(&fixture("tests/fixtures/tweet_detail.json"));
    assert_eq!(
        page.posts
            .first()
            .expect("focal")
            .quoted
            .as_ref()
            .expect("quote")
            .text,
        "Quoted"
    );
}

#[test]
fn skips_detail_tombstone() {
    let page = parse::thread(&fixture("tests/fixtures/tweet_detail.json"));
    assert_eq!(page.posts.len(), 1);
}

#[test]
fn parses_fixture_thread_ancestors_focal_and_replies_in_order() {
    let page = parse::thread(&fixture("tests/fixtures/tweet_detail_thread.json"));
    let ids: Vec<&str> = page.posts.iter().map(|post| post.id.as_str()).collect();
    assert_eq!(ids, ["301", "302", "303", "304", "305", "306"]);
    assert_eq!(page.posts[0].text, "Thread root");
    assert_eq!(page.posts[3].replying_to.as_deref(), Some("adaroot"));
}

#[test]
fn parses_fixture_thread_more_replies_cursor() {
    let page = parse::thread(&fixture("tests/fixtures/tweet_detail_thread.json"));
    // The chain cursor inside a reply module must not win over the
    // conversation cursor.
    assert_eq!(page.cursor_bottom.as_deref(), Some("replies-page-2"));
    assert_eq!(page.cursor_top, None);
}

#[test]
fn parses_fixture_classic_thread_inserting_the_tweetresult_focal() {
    let page = parse::thread(&fixture("tests/fixtures/tweet_detail_classic.json"));
    let ids: Vec<&str> = page.posts.iter().map(|post| post.id.as_str()).collect();
    assert_eq!(ids, ["401", "402", "403", "404"]);
    assert_eq!(page.posts[2].text, "Focal post from tweetResult");
    assert_eq!(page.cursor_bottom.as_deref(), Some("more-replies"));
}

#[test]
fn parses_aggregated_like_notification() {
    let v = fixture("tests/fixtures/notifications.json");
    let (items, cursor) = parse::notifications(&v);
    let like = items.get(1).expect("like");
    assert_eq!(like.kind, data::models::NotificationKind::Like);
    assert_eq!(
        like.message.as_deref(),
        Some("Ada and 1 other liked your post")
    );
    assert_eq!(like.others.len(), 1);
    assert_eq!(like.post.as_ref().expect("post").author.screen_name, "me");
    assert_eq!(cursor.as_deref(), Some("bottom-cursor"));
}

#[test]
fn a_tombstone_parses_as_an_unavailable_placeholder() {
    // A tombstone is a row of its own on x-web: the parser hands back a
    // placeholder carrying X's label, which a row draws in its place and a
    // quote card shows in its own box.
    let placeholder =
        parse::post(&serde_json::json!({"__typename": "TweetTombstone"})).expect("a placeholder");
    assert_eq!(
        placeholder.unavailable.as_deref(),
        Some("This post is unavailable")
    );
}

#[test]
fn skips_a_row_it_cannot_read() {
    let page = parse::timeline(&serde_json::json!({"instructions": [
        {"type": "TimelineAddEntries", "entries": [
            {"entryId": "tweet-1", "content": {"itemContent": {}}},
            {"entryId": "tweet-2", "content": {"itemContent": {"tweet_results": {
                "result": {"__typename": "TweetTombstone"}
            }}}}
        ]}
    ]}));
    assert_eq!(
        page.posts.len(),
        1,
        "the unreadable row is skipped; the tombstone keeps its cell"
    );
    assert_eq!(
        page.posts[0].unavailable.as_deref(),
        Some("This post is unavailable")
    );
}

#[test]
fn maps_notifications_global_objects() {
    let v = fixture("tests/fixtures/notifications.json");
    let (items, _) = parse::notifications(&v);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].actor.screen_name, "ada");
    assert_eq!(items[0].post.as_ref().expect("post").text, "Mentioned post");
}

#[test]
fn parses_fixture_connect_tab_suggestions_only_users() {
    let users = parse::suggested_users(&fixture("tests/fixtures/connect_tab.json"));
    let handles: Vec<&str> = users.iter().map(|user| user.screen_name.as_str()).collect();
    assert_eq!(
        handles,
        ["ada", "grace"],
        "cursors and tweet authors are skipped, duplicates dropped"
    );
    assert_eq!(users[0].name, "Ada Lovelace");
    assert!(users[0].avatar_url.contains("400x400"));
    assert!(users[0].is_blue);
    assert_eq!(users[1].followers_count, 3400);
    assert_eq!(users[1].bio.as_deref(), Some("Compilers"));
}

#[test]
fn parses_fixture_user_follow_state() {
    let v = fixture("tests/fixtures/user.json");
    let user = parse::user(&v["data"]["user"]["result"]);
    assert!(user.following, "relationship_perspectives decides the pill");
    assert!(user.followed_by);
}

#[test]
fn parses_fixture_friendship_response_follow_state() {
    let user = parse::user(&fixture("tests/fixtures/friendships_create.json"));
    assert_eq!(user.id, "42");
    assert_eq!(user.screen_name, "grace");
    assert!(
        user.following,
        "the legacy friends answer carries the new state"
    );
    assert!(!user.followed_by);
}

#[test]
fn parses_fixture_group_dm_attachments_and_participants() {
    let (conversation, cursor) = parse::dm_conversation(
        &fixture("tests/fixtures/dm_conversation_attachments.json"),
        "900",
    );
    assert_eq!(conversation.participant.name, "Ada, Bob");
    let handles: Vec<&str> = conversation
        .participants
        .iter()
        .map(|user| user.screen_name.as_str())
        .collect();
    assert_eq!(handles, ["ada", "bob"], "the viewer is not a participant");
    assert_eq!(cursor, None, "the payload is at the end of the timeline");
    assert_eq!(conversation.messages.len(), 3);

    let photo = &conversation.messages[0];
    assert!(photo.text.is_empty(), "an attachment-only message");
    assert_eq!(photo.attachments[0].kind, "photo");
    assert_eq!(photo.attachments[0].label(), "Photo");
    let media = photo.attachments[0]
        .media
        .as_ref()
        .expect("the photo media");
    assert_eq!(media.url, "https://pbs.twimg.com/media/photo.jpg");
    assert_eq!((media.width, media.height), (1200, 800));

    let card = &conversation.messages[1];
    assert_eq!(card.text, "Read this");
    let card = card.attachments[0].card.as_ref().expect("the card");
    assert_eq!(card.title, "A link");
    assert_eq!(card.domain, "example.test");

    let sticker = &conversation.messages[2];
    assert_eq!(sticker.attachments[0].label(), "Sticker");
    assert!(
        sticker.attachments[0].media.is_none(),
        "a sticker draws no media"
    );
}

#[test]
fn parses_legacy_trends() {
    let trends =
        parse::trends(&serde_json::json!([{"trends":[{"name":"#Rust","tweet_volume":100}]}]));
    assert_eq!(trends.first().expect("trend").name, "#Rust");
    assert_eq!(trends[0].rank, 1);
    assert_eq!(trends[0].post_count, Some(100));
}

#[test]
fn a_trend_count_is_a_number_the_row_can_label() {
    let trends = parse::trends(&serde_json::json!([{"trends":[
        {"name":"#Rust","tweet_volume":1_234},
        {"name":"#GPUI","tweet_volume":"2,000"},
        {"name":"#Silent"}
    ]}]));
    assert_eq!(trends[0].post_count, Some(1_234));
    assert_eq!(trends[1].post_count, Some(2_000));
    assert_eq!(trends[2].post_count, None);
    assert_eq!(
        trends[0].post_count.map(parse_labeled),
        Some(String::from("1,234 posts"))
    );
}

/// The label the row draws, spelled out here so the test does not depend on
/// the ui layer.
fn parse_labeled(count: i64) -> String {
    let text = count.to_string();
    let mut grouped = String::new();
    for (ix, ch) in text.chars().rev().enumerate() {
        if ix > 0 && ix % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    format!("{} posts", grouped.chars().rev().collect::<String>())
}

#[test]
fn parses_fixture_dm_inbox_conversations_and_unread() {
    let inbox = parse::dm_inbox(&fixture("tests/fixtures/dm_inbox.json"), "900");
    assert_eq!(inbox.len(), 3);
    // The entries list names the newest conversation activity first.
    assert_eq!(inbox[0].id, "7001-101-900");
    let one_to_one = &inbox[0];
    assert_eq!(one_to_one.participant.screen_name, "ada");
    assert!(one_to_one.participant.avatar_url.contains("400x400"));
    assert_eq!(one_to_one.messages.len(), 2);
    assert_eq!(one_to_one.messages[0].text, "The build is green again.");
    assert!(one_to_one.messages[0].mine);
    assert!(!one_to_one.messages[1].mine);
    assert!(one_to_one.unread);
    assert_eq!(
        one_to_one.messages[1].created_at,
        "2026-11-29T10:02:00.000Z"
    );
}

#[test]
fn parses_fixture_dm_read_cursor() {
    let (conversation, _) =
        parse::dm_conversation(&fixture("tests/fixtures/dm_conversation.json"), "900");
    // The other participant has read up to the middle message, so the
    // viewer's last message is not "Seen" yet.
    assert_eq!(conversation.read_cursor.as_deref(), Some("1700000000002"));
    assert_eq!(
        conversation.messages.last().map(|m| m.id.as_str()),
        Some("1700000000003")
    );
}
#[test]
fn parses_fixture_dm_group_name_and_read_state() {
    let inbox = parse::dm_inbox(&fixture("tests/fixtures/dm_inbox.json"), "900");
    let group = inbox
        .iter()
        .find(|conversation| conversation.id == "7001-102-101-900")
        .expect("the group conversation");
    assert_eq!(group.participant.name, "Ada, Bob");
    assert_eq!(group.participant.screen_name, "");
    assert!(!group.unread);
    // The third thread arrived untrusted, so the inbox keeps it behind the
    // Requests tab.
    let requested = inbox
        .iter()
        .find(|conversation| conversation.id == "7001-103-900")
        .expect("the request");
    assert!(requested.request);
    assert!(!group.request);
}

#[test]
fn parses_fixture_dm_conversation_thread_and_cursor() {
    let (conversation, cursor) =
        parse::dm_conversation(&fixture("tests/fixtures/dm_conversation.json"), "900");
    assert_eq!(conversation.id, "7001-101-900");
    assert_eq!(conversation.participant.screen_name, "ada");
    let texts: Vec<&str> = conversation
        .messages
        .iter()
        .map(|message| message.text.as_str())
        .collect();
    assert_eq!(
        texts,
        [
            "Morning!",
            "The build is green again.",
            "Thanks, that helps."
        ],
        "newest-first entries come back in thread order"
    );
    assert_eq!(conversation.messages.len(), 3);
    assert!(!conversation.messages[1].mine);
    assert!(conversation.messages[2].mine);
    assert_eq!(cursor.as_deref(), Some("1700000000001"));
}

#[test]
fn parses_fixture_explore_for_you_heading_stories_and_trends() {
    let page = parse::explore_timeline(&fixture("tests/fixtures/explore_foryou.json"));
    let kinds: Vec<&str> = page
        .items
        .iter()
        .map(|item| match item {
            data::models::ExploreEntry::Heading(_) => "heading",
            data::models::ExploreEntry::Story(_) => "story",
            data::models::ExploreEntry::Trend(_) => "trend",
            data::models::ExploreEntry::Banner(_) => "banner",
            data::models::ExploreEntry::Scores(_) => "scores",
            data::models::ExploreEntry::Post(_) => "post",
            data::models::ExploreEntry::User(_) => "user",
            data::models::ExploreEntry::ShowMore { .. } => "show-more",
            data::models::ExploreEntry::Divider => "divider",
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "heading",
            "story",
            "story",
            "divider",
            "trend",
            "heading",
            "user",
            "show-more",
            "divider",
            "heading",
            "post",
            "divider",
            "scores",
        ]
    );
    assert_eq!(page.cursor_bottom.as_deref(), Some("CURSOR-BOTTOM"));
}

#[test]
fn parses_fixture_explore_story_fields() {
    let page = parse::explore_timeline(&fixture("tests/fixtures/explore_foryou.json"));
    let data::models::ExploreEntry::Heading(heading) = &page.items[0] else {
        panic!("the module header comes first");
    };
    assert_eq!(heading, "Today's News");
    let data::models::ExploreEntry::Story(story) = &page.items[1] else {
        panic!("the first module item is a story");
    };
    assert_eq!(story.title, "Sample story with artwork");
    assert_eq!(story.context, "2 hours ago · Other · 1.2K posts");
    assert_eq!(story.avatars.len(), 2);
    assert_eq!(story.id, "11");
    assert_eq!(
        story.thumbnail.as_deref(),
        Some("https://example.test/thumbs/one.jpg")
    );
}

#[test]
fn parses_fixture_explore_story_without_a_thumbnail() {
    let page = parse::explore_timeline(&fixture("tests/fixtures/explore_foryou.json"));
    let data::models::ExploreEntry::Story(story) = &page.items[2] else {
        panic!("the second module item is a story");
    };
    assert_eq!(story.thumbnail, None);
    assert_eq!(story.context, "Trending now · Other · 240 posts");
}

#[test]
fn parses_fixture_explore_trend_context_line() {
    let page = parse::explore_timeline(&fixture("tests/fixtures/explore_foryou.json"));
    let data::models::ExploreEntry::Trend(trend) = &page.items[4] else {
        panic!("the trends follow the section divider");
    };
    assert_eq!(trend.name, "#Sample");
    assert_eq!(trend.category.as_deref(), Some("Politics · Trending"));
    assert_eq!(trend.rank, 0, "the For You trends are not ranked");
}

#[test]
fn keeps_every_explore_module_and_reserves_the_score_carousel() {
    let page = parse::explore_timeline(&fixture("tests/fixtures/explore_foryou.json"));
    assert_eq!(
        page.items.len(),
        13,
        "news heading, two stories, divider, trend, account heading, account, its \
         show-more row, divider, posts heading, post, the module divider and the \
         carousel's band"
    );
    assert!(
        !page
            .items
            .iter()
            .any(|item| matches!(item, data::models::ExploreEntry::Banner(_))),
        "the carousel frame draws no hero card"
    );
    assert!(
        matches!(page.items[12], data::models::ExploreEntry::Scores(_)),
        "the carousel frame reserves the band it sits in"
    );
}

#[test]
fn parses_fixture_explore_who_to_follow_module() {
    let page = parse::explore_timeline(&fixture("tests/fixtures/explore_foryou.json"));
    let data::models::ExploreEntry::Heading(heading) = &page.items[5] else {
        panic!("\"Who to follow\" opens the module");
    };
    assert_eq!(heading, "Who to follow");
    let data::models::ExploreEntry::User(user) = &page.items[6] else {
        panic!("the module item is an account");
    };
    assert_eq!(user.screen_name, "sample");
    assert_eq!(user.name, "Sample account");
    assert!(user.is_blue);
    let data::models::ExploreEntry::ShowMore { label, link } = &page.items[7] else {
        panic!("the module footer follows its rows");
    };
    assert_eq!(label, "Show more");
    assert_eq!(link.as_deref(), Some("twitter://connect_people"));
}

#[test]
fn parses_fixture_explore_posts_module() {
    let page = parse::explore_timeline(&fixture("tests/fixtures/explore_foryou.json"));
    let data::models::ExploreEntry::Heading(heading) = &page.items[9] else {
        panic!("\"Posts For You\" opens the module");
    };
    assert_eq!(heading, "Posts For You");
    let data::models::ExploreEntry::Post(post) = &page.items[10] else {
        panic!("the module item is a post");
    };
    assert_eq!(post.id, "21");
    assert_eq!(post.author.screen_name, "sampleauthor");
    assert_eq!(post.text, "A post on the Explore page");
    assert_eq!(post.metrics.likes, 9);
}

#[test]
fn parses_fixture_explore_tab_banner_and_ranked_trends() {
    let page = parse::explore_timeline(&fixture("tests/fixtures/explore_tab.json"));
    let data::models::ExploreEntry::Banner(banner) = &page.items[0] else {
        panic!("the tab opens with its hero card");
    };
    assert_eq!(banner.title, "Global Trending");
    assert_eq!(banner.subtitle, "The most popular posts");
    assert_eq!(banner.action, "Explore");
    assert!(banner.image.ends_with("/banner.png"));
    assert_eq!(banner.link.as_deref(), Some("/global-trending/home"));
    assert!(
        matches!(page.items[1], data::models::ExploreEntry::Divider),
        "the hero card is followed by a hairline"
    );
    assert_eq!(page.cursor_bottom.as_deref(), Some("TAB-BOTTOM"));
    let data::models::ExploreEntry::Trend(trend) = &page.items[2] else {
        panic!("the trends follow the banner and its divider");
    };
    assert_eq!(trend.name, "First trend");
    assert_eq!(trend.rank, 1);
    assert_eq!(trend.category.as_deref(), Some("Trending in Germany"));
}

#[test]
fn parses_fixture_connections_following_page() {
    let page = parse::timeline(&fixture("tests/fixtures/connections_following.json"));
    let handles: Vec<&str> = page
        .users
        .iter()
        .map(|user| user.screen_name.as_str())
        .collect();
    assert_eq!(handles, ["ada", "grace"], "a repeated account stays once");
    assert_eq!(page.cursor_bottom.as_deref(), Some("FOLLOWING-BOTTOM"));
    assert!(page.posts.is_empty(), "a connection list carries no posts");
}

#[test]
fn parses_fixture_connection_account_fields() {
    let page = parse::timeline(&fixture("tests/fixtures/connections_following.json"));
    let ada = page.users.first().expect("the first account");
    assert_eq!(ada.name, "Ada Lovelace");
    assert_eq!(ada.id, "101");
    assert_eq!(ada.bio.as_deref(), Some("Compilers and notes"));
    assert!(ada.is_blue);
    assert!(ada.following, "the list says the viewer follows them back");
    let grace = page.users.get(1).expect("the second account");
    assert_eq!(grace.followers_count, 3400);
    assert!(!grace.following);
    assert!(!grace.is_blue);
}

#[test]
fn a_bottom_terminated_page_reports_no_more_cursor() {
    // FollowersYouKnow ends with a TerminateTimeline (Bottom) beside a cursor
    // entry; paging stops there instead of asking for an empty page again.
    let ended: Value = serde_json::from_str(
        r#"{"data":{"user":{"result":{"timeline":{"timeline":{"instructions":[
            {"direction":"Bottom","type":"TimelineTerminateTimeline"},
            {"type":"TimelineAddEntries","entries":[
              {"entryId":"cursor-bottom-1","content":{"__typename":"TimelineTimelineCursor",
               "cursorType":"Bottom","value":"0|1"}}]}]}}}}}}"#,
    )
    .expect("valid json");
    let page = parse::timeline(&ended["data"]["user"]["result"]);
    assert_eq!(page.cursor_bottom, None);

    // A top-terminated page (the first page of a list) keeps its bottom cursor.
    let started: Value = serde_json::from_str(
        r#"{"data":{"user":{"result":{"timeline":{"timeline":{"instructions":[
            {"direction":"Top","type":"TimelineTerminateTimeline"},
            {"type":"TimelineAddEntries","entries":[
              {"entryId":"cursor-bottom-2","content":{"__typename":"TimelineTimelineCursor",
               "cursorType":"Bottom","value":"1|2"}}]}]}}}}}}"#,
    )
    .expect("valid json");
    let page = parse::timeline(&started["data"]["user"]["result"]);
    assert_eq!(page.cursor_bottom.as_deref(), Some("1|2"));
}
#[test]
fn parses_fixture_mutual_followers_page() {
    // The FollowersYouKnow answer has the same user-timeline shape, so the
    // shared parser reads its accounts and its paging cursor.
    let page = parse::timeline(&fixture("tests/fixtures/connections_mutual.json"));
    let handles: Vec<&str> = page
        .users
        .iter()
        .map(|user| user.screen_name.as_str())
        .collect();
    assert_eq!(handles, ["anonyma", "gracenote"]);
    assert_eq!(page.cursor_bottom.as_deref(), Some("MUTUAL-BOTTOM"));
    assert!(page.posts.is_empty(), "a connection list carries no posts");
}
#[test]
fn parses_fixture_verified_followers_page() {
    let page = parse::timeline(&fixture("tests/fixtures/connections_verified.json"));
    assert_eq!(page.users.len(), 1);
    assert_eq!(page.users[0].screen_name, "verifiedorg");
    assert!(page.users[0].is_blue);
    assert_eq!(page.cursor_bottom.as_deref(), Some("VERIFIED-BOTTOM"));
    assert_eq!(page.cursor_top.as_deref(), Some("TOP"));
}

#[test]
fn parses_a_profiles_lists_page() {
    // Both ListOwnerships and CombinedLists answer as a user timeline whose
    // items carry the List object.
    let entry = |id: &str, name: &str, members: i64| {
        serde_json::json!({
            "content": { "itemContent": { "list": {
                "id_str": id, "name": name, "member_count": members
            } } }
        })
    };
    let payload = serde_json::json!({
        "data": { "user": { "result": { "timeline": { "timeline": {
            "instructions": [ { "type": "TimelineAddEntries", "entries": [
                entry("1", "Rust & GPUI", 55),
                entry("2", "Design inspiration", 128),
                { "content": { "__typename": "TimelineTimelineCursor" } }
            ] } ]
        } } } } }
    });
    let lists = parse::profile_lists(&payload);
    assert_eq!(lists.len(), 2);
    assert_eq!(lists[0].name, "Rust & GPUI");
    assert_eq!(lists[0].member_count, 55);
    assert_eq!(lists[1].id, "2");
    // An empty timeline is an empty page, not an error.
    assert!(parse::profile_lists(&serde_json::json!({"data": {}})).is_empty());
}

#[test]
fn parses_the_list_picker_membership_rows() {
    // The current shape: data.user.result.list_ownerships.list_ownerships,
    // each row carrying its list and the target's is_member.
    let current = serde_json::json!({
        "data": { "user": { "result": {
            "list_ownerships": { "list_ownerships": [
                { "list": { "rest_id": "1", "name": "Rust & GPUI", "member_count": 55 }, "is_member": true },
                { "list": { "rest_id": "2", "name": "Design inspiration" }, "is_member": false }
            ] }
        } } }
    });
    let choices = parse::list_choices(&current);
    assert_eq!(choices.len(), 2);
    assert_eq!(choices[0].list.id, "1");
    assert_eq!(choices[0].list.name, "Rust & GPUI");
    assert!(choices[0].is_member);
    assert_eq!(choices[1].list.id, "2");
    assert!(!choices[1].is_member);

    // A wrapper that differs between builds is walked too, and a duplicated
    // list id keeps only its first row.
    let nested = serde_json::json!({
        "data": { "bundles": [
            { "items": [
                { "list": { "id_str": "9", "name": "One" }, "is_member": false },
                { "list": { "id_str": "9", "name": "One again" }, "is_member": true }
            ] }
        ] }
    });
    let choices = parse::list_choices(&nested);
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].list.name, "One");
}

#[test]
fn connection_tabs_map_to_x_web_paths() {
    use data::models::ConnectionsTab;
    let paths: Vec<&str> = ConnectionsTab::ALL.iter().map(|tab| tab.path()).collect();
    assert_eq!(
        paths,
        [
            "verified_followers",
            "followers_you_follow",
            "followers",
            "following"
        ]
    );
    assert_eq!(
        ConnectionsTab::from_path("followers_you_follow"),
        Some(ConnectionsTab::FollowersYouKnow)
    );
    // The old spelling stays a valid route for the screenshot scripts.
    assert_eq!(
        ConnectionsTab::from_path("followers_you_know"),
        Some(ConnectionsTab::FollowersYouKnow)
    );
    assert_eq!(
        ConnectionsTab::from_path("following"),
        Some(ConnectionsTab::Following)
    );
    assert_eq!(ConnectionsTab::from_path("likes"), None);
    assert_eq!(ConnectionsTab::default(), ConnectionsTab::Followers);
}

#[test]
fn parses_the_create_tweet_response_for_a_quote() {
    // Anonymised shape of a live CreateTweet answer that created a quote: the
    // created tweet names the quoted post in its legacy bag and carries the
    // quoted tweet under quoted_status_result, which is what the card draws.
    let v = fixture("tests/fixtures/create_tweet_quote.json");
    let result = &v["data"]["create_tweet"]["tweet_results"]["result"];
    let created = parse::post(result).expect("a created post");
    assert_eq!(created.id, "9000000000000000002");
    assert_eq!(created.text, "test");
    assert_eq!(created.author.screen_name, "sampleauthor");
    let quoted = created.quoted.as_deref().expect("the quote card");
    assert_eq!(quoted.id, "9000000000000000001");
    assert_eq!(quoted.text, "the quoted post");
    assert_eq!(quoted.author.screen_name, "sampleposter");
}

#[test]
fn parses_the_explore_feedback_actions_and_their_row_keys() {
    let page = parse::explore_timeline(&fixture("tests/fixtures/explore_feedback.json"));
    let Some(data::models::ExploreEntry::Trend(trend)) = page.items.first() else {
        panic!("the fixture carries one trend row");
    };
    assert_eq!(trend.name, "#SampleTag");
    assert_eq!(trend.feedback.len(), 6, "every key resolves to its choice");
    assert_eq!(
        trend.feedback_metadata.as_deref(),
        Some("DwABCwAAAAEAAAAHI05pb3NnYQoAA/3NIhrET6MmBgAEAAEIAAYAAAACAA==")
    );
    let prompts: Vec<&str> = trend
        .feedback
        .iter()
        .map(|choice| choice.prompt.as_str())
        .collect();
    assert!(prompts.contains(&"Not interested in this"));
    assert!(prompts.contains(&"This trend is harmful or spammy"));
    let not_interested = trend
        .feedback
        .iter()
        .find(|choice| choice.prompt == "Not interested in this")
        .expect("the choice is in the fixture");
    assert_eq!(not_interested.feedback_type, "SeeFewer");
    assert_eq!(
        not_interested.endpoint,
        "/2/guide/insert_feedback/trend_not_interested_in_this_feedback_key.json"
    );
    assert_eq!(
        not_interested.confirmation,
        "Thanks. Refresh this page to update these trends."
    );
}

#[test]
fn parses_the_explore_settings_and_their_places() {
    let settings = parse::explore_settings(&fixture("tests/fixtures/explore_settings.json"));
    assert!(settings.use_personalized_trends);
    assert!(!settings.use_current_location);
    assert_eq!(settings.places.first().expect("one place").name, "Germany");
    assert_eq!(settings.places[0].place_id, "23424829");
    let places = parse::explore_places(&fixture("tests/fixtures/explore_locations.json"));
    assert_eq!(places.len(), 4);
    assert_eq!(places[1].name, "Germany");
    assert_eq!(places[3].location_type.as_deref(), Some("Country"));
}

#[test]
fn parses_the_search_safety_switches() {
    let settings = parse::search_settings(&fixture("tests/fixtures/search_settings.json"));
    assert!(settings.opt_in_filtering);
    assert!(!settings.opt_in_blocking);
    // A payload without the fields falls back to both switches on, x-web's
    // defaults for an account that never touched them.
    let empty = parse::search_settings(&serde_json::json!({}));
    assert!(empty.opt_in_filtering && empty.opt_in_blocking);
}

#[test]
fn parses_the_sidebar_trends_with_their_feedback_choices() {
    let page = parse::explore_sidebar(&fixture("tests/fixtures/explore_sidebar.json"));
    let names: Vec<&str> = page
        .items
        .iter()
        .map(|item| match item {
            data::models::ExploreEntry::Trend(trend) => trend.name.as_str(),
            _ => "not-a-trend",
        })
        .collect();
    assert_eq!(names, ["AlphaTrend", "#BetaTag", "Gamma City"]);
    let Some(data::models::ExploreEntry::Trend(first)) = page.items.first() else {
        panic!("the fixture's first row is a trend");
    };
    assert_eq!(
        first.category.as_deref(),
        Some("Music · Trending"),
        "the module row keeps X's context line"
    );
    assert_eq!(first.feedback.len(), 6, "every key resolves to its choice");
    assert_eq!(
        first.feedback_metadata.as_deref(),
        Some("SAMPLE-METADATA-0")
    );
    let prompts: Vec<&str> = first
        .feedback
        .iter()
        .map(|choice| choice.prompt.as_str())
        .collect();
    assert!(prompts.contains(&"Not interested in this"));
    assert!(prompts.contains(&"This trend is harmful or spammy"));
    let not_interested = first
        .feedback
        .iter()
        .find(|choice| choice.prompt == "Not interested in this")
        .expect("the choice is in the fixture");
    assert_eq!(
        not_interested.endpoint,
        "/2/guide/insert_feedback/trend_not_interested_in_this_feedback_key.json"
    );
}

#[test]
fn a_timeline_post_carries_its_not_interested_action() {
    // Shape copied from a captured HomeTimeline page: the entry names keys and
    // responseObjects.feedbackActions holds the prompt and write URL.
    let page = parse::timeline(&fixture("tests/fixtures/post_feedback.json"));
    let post = page.posts.first().expect("the post");
    let feedback = post.feedback.as_ref().expect("a feedback action");
    assert_eq!(feedback.prompt, "Not interested in this post");
    assert_eq!(feedback.feedback_type, "DontLike");
    assert_eq!(
        feedback.url,
        "/2/timeline/feedback.json?feedback_type=DontLike"
    );
    assert!(feedback.confirmation.contains("timeline better"));
}

#[test]
fn created_list_id_prefers_the_numeric_rest_id() {
    // The live answer carries both forms: the Relay id (base64 of
    // `List:<rest id>`) and the numeric rest_id. The list writes parse the
    // numeric one, so rest_id must win (seen live 1 Dec 2026: ListAddMember
    // answers strconv.ParseInt with the Relay id).
    let both = json!({
        "data": {"list": {
            "id": "TGlzdDoxMjM0NTY3ODkw",
            "rest_id": "1234567890",
            "name": "test",
        }}
    });
    assert_eq!(parse::created_list_id(&both).as_deref(), Some("1234567890"));

    let numeric = json!({"data": {"list": {"id": 123, "name": "test"}}});
    assert_eq!(parse::created_list_id(&numeric).as_deref(), Some("123"));

    // A create that answers with only the Relay id still names a usable list:
    // the wrapper is decoded, because every list write takes the number
    // (DeleteList answers strconv.ParseInt with the Relay id, seen live
    // 1 Dec 2026).
    let relay_only = json!({"data": {"list": {"id": "TGlzdDoxMjM0NTY3ODkw"}}});
    assert_eq!(
        parse::created_list_id(&relay_only).as_deref(),
        Some("1234567890")
    );
    // Anything that is not a List Relay id is left as it came.
    let odd = json!({"data": {"list": {"id": "not-a-relay-id"}}});
    assert_eq!(
        parse::created_list_id(&odd).as_deref(),
        Some("not-a-relay-id")
    );

    assert_eq!(parse::created_list_id(&json!({"data": {}})), None);
}

#[test]
fn the_not_interested_write_matches_the_bundles_request() {
    // The fixture's action block is the signed-in client's own
    // `responseObjects.feedbackActions` entry (a captured x-web reference)
    // for "Not interested in this post". x-web's branch for it is
    // `postCustomEndpoint({feedback_type, feedback_metadata, undo, endpoint})`
    // over a client that form-encodes a /2 endpoint and signs the path without
    // the query, so the shape here is checkable without sending anything.
    let page = parse::timeline(&fixture("tests/fixtures/post_feedback_action.json"));
    let post = page.posts.first().expect("the fixture carries one post");
    let action = post.feedback.as_ref().expect("the entry names an action");
    // The menu prefers the "Not interested" action, not the first key listed.
    assert_eq!(action.feedback_type, "DontLike");
    assert_eq!(action.prompt, "Not interested in this post");
    assert_eq!(
        action.confirmation,
        "Thanks. X will use this to make your timeline better."
    );
    // The query's action_metadata survives, `\u0026` and all.
    assert_eq!(
        action.url,
        "/2/timeline/feedback.json?feedback_type=DontLike&action_metadata=SSwWosLd1YPvtYU7ACaAgN7Vm%2Biwvi8AFoCg9qcTAA%3D%3D"
    );
    // No captured action carries a metadata blob, so the body is the two
    // fields x-web writes when `feedback_metadata` is undefined.
    assert_eq!(action.metadata, None);
    let endpoint = feedback::endpoint(&action.url).expect("an x.com feedback path");
    // The bundle's client carries `/i/api` in its base URL, so the `/2` route
    // is reached with that prefix (without it X answers 401).
    assert_eq!(
        endpoint,
        "https://x.com/i/api/2/timeline/feedback.json?feedback_type=DontLike&action_metadata=SSwWosLd1YPvtYU7ACaAgN7Vm%2Biwvi8AFoCg9qcTAA%3D%3D"
    );
    assert_eq!(feedback::sign_path(&endpoint), "/2/timeline/feedback.json");
    assert_eq!(
        feedback::fields(&action.feedback_type, action.metadata.as_deref(), false),
        vec![
            ("feedback_type", String::from("DontLike")),
            ("undo", String::from("false")),
        ]
    );
}

#[test]
fn a_queued_join_request_reads_as_pending() {
    // The live relationship payload names a queued "Ask to join" on the join
    // action's reason (ViewerRequestPending); an unasked community answers
    // ViewerRequestRequired.
    let community = |reason: &str| {
        json!({
            "data": {
                "communityResults": {
                    "result": {
                        "rest_id": "1",
                        "name": "Sample Community",
                        "role": "NonMember",
                        "join_policy": "RestrictedJoinRequestsRequireModeratorApproval",
                        "actions": {"join_action_result": {"reason": reason}}
                    }
                }
            }
        })
    };
    let queued = parse::community(&community("ViewerRequestPending")).expect("the community");
    assert!(queued.join_requested, "a queued request reads Pending");
    assert!(!queued.is_member, "a queued request is not membership");
    let unasked = parse::community(&community("ViewerRequestRequired")).expect("the community");
    assert!(!unasked.join_requested, "an unasked community offers join");
}

#[test]
fn finds_the_feedback_table_where_x_web_nests_it() {
    // The live home page keeps `responseObjects.feedbackActions` under
    // `data.home.home_timeline_urt`, not at the top of the payload; the
    // entry's key must still resolve to its action.
    let fixture = fixture("tests/fixtures/post_feedback_action.json");
    let nested = json!({
        "data": {
            "home": {
                "home_timeline_urt": {
                    "instructions": fixture["instructions"].clone(),
                    "responseObjects": fixture["responseObjects"].clone()
                }
            }
        }
    });
    let page = parse::timeline(&nested);
    let action = page.posts[0]
        .feedback
        .as_ref()
        .expect("the nested action resolves");
    assert_eq!(action.feedback_type, "DontLike");
    assert!(action.has_undo_action, "x-web's post feedback offers Undo");
}

#[test]
fn parses_the_relevance_prompt_and_where_it_sits() {
    // The entry is a verbatim shape from the signed-in client's Top search
    // page (relevanceprompt-0); the question, both chip labels and one
    // feedback endpoint per answer ride on its itemContent.
    let mut page_json = fixture("tests/fixtures/post_feedback_action.json");
    assert!(
        parse::timeline(&page_json).relevance.is_none(),
        "a page without the prompt draws no question"
    );
    page_json["instructions"][0]["entries"]
        .as_array_mut()
        .expect("entries")
        .push(json!({
            "entryId": "relevanceprompt-0",
            "content": {
                "__typename": "TimelineTimelineItem",
                "entryType": "TimelineTimelineItem",
                "itemContent": {
                    "__typename": "TimelinePrompt",
                    "itemType": "TimelinePrompt",
                    "content": {
                        "confirmation": "Thanks for your help. This feedback will make X better for everyone.",
                        "contentType": "TimelineRelevancePrompt",
                        "displayType": "Compact",
                        "isRelevantCallback": {
                            "endpoint": "/2/timeline/feedback.json?feedback_type=SearchRelevant&action_metadata=TEST"
                        },
                        "isRelevantText": "Yes",
                        "notRelevantCallback": {
                            "endpoint": "/2/timeline/feedback.json?feedback_type=SearchNotRelevant&action_metadata=TEST"
                        },
                        "notRelevantText": "No",
                        "title": "Is this post relevant to your search?"
                    }
                }
            }
        }));
    let page = parse::timeline(&page_json);
    let prompt = page.relevance.as_ref().expect("the question");
    assert_eq!(page.posts.len(), 1, "the prompt is not a post");
    assert_eq!(page.relevance_after, 1, "it sits after the post before it");
    assert_eq!(prompt.title, "Is this post relevant to your search?");
    assert_eq!(prompt.no_text, "No");
    assert_eq!(prompt.yes_text, "Yes");
    assert!(
        prompt
            .no_endpoint
            .ends_with("feedback_type=SearchNotRelevant&action_metadata=TEST")
    );
    assert!(
        prompt
            .yes_endpoint
            .ends_with("feedback_type=SearchRelevant&action_metadata=TEST")
    );
    assert!(prompt.confirmation.starts_with("Thanks for your help."));
}

#[test]
fn an_entry_that_names_feedback_metadata_sends_it() {
    // The bundle reads the blob from `itemMetadata.feedbackInfo`, so an entry
    // that carries one adds it to the form between the type and undo.
    let mut page_json = fixture("tests/fixtures/post_feedback_action.json");
    page_json["instructions"][0]["entries"][0]["itemMetadata"] = json!({
        "feedbackInfo": {"feedbackMetadata": "DwABCwAAAAEAAAAHI05pb3NnYQoAA/3NIhrET6MmBgAEAAEIAAYAAAACAA=="}
    });
    let page = parse::timeline(&page_json);
    let action = page.posts[0].feedback.as_ref().expect("the action");
    assert_eq!(
        action.metadata.as_deref(),
        Some("DwABCwAAAAEAAAAHI05pb3NnYQoAA/3NIhrET6MmBgAEAAEIAAYAAAACAA==")
    );
    let fields = feedback::fields(&action.feedback_type, action.metadata.as_deref(), false);
    assert_eq!(fields[1].0, "feedback_metadata");
    assert_eq!(fields[2].0, "undo");
}
