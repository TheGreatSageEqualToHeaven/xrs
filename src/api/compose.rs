//! The composer's X writes and reads that a plain text post does not carry:
//! the poll card, the scheduled-post list, the place search and the edit.
//!
//! Shapes come from x-web's own bundle (a captured x-web reference), 1 Dec 2026):
//!
//! ```text
//! POST https://caps.x.com/v2/cards/create.json   card_data=<json>
//! CreateTweet   {card_uri, geo, edit_options: {previous_tweet_id}, ...}
//! CreateScheduledTweet {post_tweet_request, execute_at}
//! FetchScheduledTweets viewer.scheduled_tweet_list
//! EditScheduledTweet {scheduled_tweet_id, post_tweet_request, execute_at}
//! DeleteScheduledTweet {scheduled_tweet_id}
//! GET  /i/api/1.1/geo/places.json?query_type=tweet_compose_location&...
//! ```

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use crate::data::{Place, Post, ScheduledPost};

use super::XClient;

/// Where x-web posts a poll card: the caps host, not x.com's API path.
pub const POLL_CARD_URL: &str = "https://caps.x.com/v2/cards/create.json";
/// The path the caps request is signed with: x-web's api client carries no
/// `/i/api` prefix on that host, so the card path starts at `/v2/`.
pub const POLL_CARD_SIGN_PATH: &str = "/v2/cards/create.json";
/// The legacy place search behind the composer's location sheet.
pub const PLACE_SEARCH_URL: &str = "https://x.com/i/api/1.1/geo/places.json";

/// One post the composer is about to publish, with every attachment the
/// client supports.
#[derive(Debug, Clone, Default)]
pub struct NewPost<'a> {
    pub text: &'a str,
    pub reply_to: Option<&'a str>,
    pub quote_url: Option<&'a str>,
    /// Uploaded media to attach to the post, in tray order.
    pub media_ids: &'a [String],
    /// The poll's card, from [`XClient::create_poll_card`].
    pub card_uri: Option<&'a str>,
    /// The place to tag, which X takes as `geo`.
    pub place: Option<&'a Place>,
    /// The post an edit rewrites: `edit_options.previous_tweet_id`.
    pub previous_tweet_id: Option<&'a str>,
}

/// The post's `geo` block. X refuses a search id that is not one of its own,
/// so the key is sent only when the place search returned one.
fn geo_block(place: &Place) -> Value {
    let mut geo = json!({"place_id": place.id});
    if !place.geo_search_request_id.is_empty() {
        geo["geo_search_request_id"] = json!(place.geo_search_request_id);
    }
    geo
}

/// The card name for a text-only poll of `choices` choices, from x-web's card
/// name table (main.js: `POLL_2_CHOICE_TEXT` = "`poll2choice_text_only`").
pub fn poll_card_name(choices: usize) -> &'static str {
    match choices {
        3 => "poll3choice_text_only",
        4 => "poll4choice_text_only",
        _ => "poll2choice_text_only",
    }
}

/// The `card_data` a poll card is created with: the card name, the API
/// endpoint marker and the choices, with the window in minutes.
pub fn poll_card_data(choices: &[String], duration_minutes: u32) -> Value {
    let mut data = json!({
        "twitter:card": poll_card_name(choices.len()),
        "twitter:api:api:endpoint": "1",
        "twitter:long:duration_minutes": duration_minutes,
    });
    for (index, choice) in choices.iter().enumerate() {
        data[format!("twitter:string:choice{}_label", index + 1)] = json!(choice);
    }
    data
}

/// The `CreateTweet` variables for a post with attachments.
///
/// Every field a plain post leaves out is absent rather than null: x-web
/// spreads the optional keys only when it has a value (main.js `z()`).
pub fn create_post_variables(req: &NewPost<'_>) -> Value {
    let entities: Vec<_> = req
        .media_ids
        .iter()
        .map(|id| json!({"media_id": id, "tagged_users": []}))
        .collect();
    let mut variables = json!({
        "tweet_text": req.text,
        "media": {"media_entities": entities, "possibly_sensitive": false},
        "semantic_annotation_ids": [],
        "dark_request": false,
        "disallowed_reply_options": null,
    });
    if let Some(card) = req.card_uri {
        variables["card_uri"] = json!(card);
    }
    if let Some(place) = req.place {
        variables["geo"] = geo_block(place);
    }
    if let Some(previous) = req.previous_tweet_id {
        variables["edit_options"] = json!({"previous_tweet_id": previous});
    }
    if let Some(id) = req.reply_to {
        variables["reply"] = json!({"in_reply_to_tweet_id": id, "exclude_reply_user_ids": []});
    }
    if let Some(url) = req.quote_url {
        variables["attachment_url"] = json!(url);
    }
    variables
}

/// The `post_tweet_request` both scheduling mutations take: the post's own
/// fields plus the three arrays x-web always sends (main.js `c()`).
///
/// x-web's scheduled builder has no `geo`, so a place picked in the composer
/// never travels with a scheduled post; only `CreateTweet` tags one.
pub fn scheduled_request(req: &NewPost<'_>) -> Value {
    let mut request = json!({
        "status": req.text,
        "exclude_reply_user_ids": [],
        "media_ids": req.media_ids,
        "thread_tweets": [],
    });
    if let Some(card) = req.card_uri {
        request["card_uri"] = json!(card);
    }
    if let Some(url) = req.quote_url {
        request["attachment_url"] = json!(url);
    }
    if let Some(id) = req.reply_to {
        request["in_reply_to_status_id"] = json!(id);
    }
    request
}

/// The `CreateTweet` envelope keeps the feature switches supplied by the caller.
pub(super) fn create_tweet_body(features: &Value, query_id: &str, req: &NewPost<'_>) -> Value {
    json!({
        "variables": create_post_variables(req),
        "features": features,
        "queryId": query_id,
    })
}

/// The `CreateScheduledTweet` mutation's answer: the scheduled tweet's id.
fn scheduled_tweet_id(v: &Value) -> Option<String> {
    [
        "/data/tweet/rest_id",
        "/data/schedule_tweet/tweet/rest_id",
        "/data/create_scheduled_tweet/tweet/rest_id",
    ]
    .iter()
    .find_map(|path| v.pointer(path).and_then(Value::as_str))
    .filter(|id| !id.is_empty())
    .map(str::to_owned)
}

// The saved bundle's claim module maps a claim's SKU (the part after its
// origin's colon) to a subscription tier, and x-web treats every paid Premium
// and verified-organisation tier as a Premium subscriber ("isAnyPremium
// Subscriber"). Editing is one of those Premium rows; a displayed check mark
// alone is not a claim. One-dollar and legacy Twitter Blue plans are not
// Premium and are left out, as in that table.
const PREMIUM_SKUS: &[&str] = &[
    // premium_basic
    "premium-basic",
    "premium-basic-test",
    "premium-basic-sandbox",
    "premium-basic-gift-test",
    // premium_standard
    "rogue-one-prod-2",
    "rogue-one-test-2-1",
    "rogue-one-sandbox-2",
    // premium_plus
    "premium-plus",
    "premium-plus-test",
    "premium-plus-sandbox",
    "rogue-one-beta-2",
    // verified_org_basic
    "verified-organizations-prod-1-3",
    "verified-organizations-test-1-3",
    // verified_org_full_access
    "verified-organizations-prod-1",
    "verified-organizations-test-1",
    "verified-organizations-beta-1",
    // verified_org_free
    "verified-organizations-prod-1-2",
    // verified_org_affiliate
    "verified-organizations-affiliate-prod-1",
    "verified-organizations-affiliate-prod-1-1",
    // verified_org_gov_paid
    "verified-organizations-gov-prod-1",
    "verified-organizations-gov-test-1",
    // verified_org_gov_free
    "verified-organizations-gov-prod-1-2",
    // verified_org_gov_affiliate
    "verified-organizations-gov-affiliate-prod-1",
    // verified_org_legacy
    "verified-organizations-prod-1-1",
];

fn has_edit_subscription(response: &Value) -> Option<bool> {
    let claims = response.pointer("/data/viewer_v2/claims")?.as_array()?;
    Some(claims.iter().any(|claim| {
        let id = claim["rest_id"].as_str().unwrap_or_default();
        let sku = id.split_once(':').map_or(id, |(_, sku)| sku);
        PREMIUM_SKUS.contains(&sku)
    }))
}

fn published_edit_request<'a>(
    original: &'a Post,
    body: &'a str,
    media_ids: &'a [String],
) -> NewPost<'a> {
    NewPost {
        text: body.trim(),
        reply_to: original.edit_reply_to.as_deref(),
        quote_url: original.edit_attachment_url.as_deref(),
        card_uri: original.edit_card_uri.as_deref(),
        place: original.place.as_ref().filter(|place| !place.id.is_empty()),
        media_ids,
        previous_tweet_id: Some(&original.id),
    }
}

fn parse_created_post(response: &Value) -> Option<Post> {
    super::parse::post(
        response
            .pointer("/data/create_tweet/tweet_results/result")
            .unwrap_or(response),
    )
    .filter(|post| !post.id.is_empty())
}

fn edit_schedule_body(qid: &str, id: &str, request: &Value, execute_at: i64) -> Value {
    super::mutation_body(
        qid,
        json!({
            "scheduled_tweet_id": id,
            "post_tweet_request": request,
            "execute_at": execute_at,
        }),
    )
}

fn send_thread(
    posts: &[String],
    mut send: impl FnMut(&NewPost<'_>) -> Result<String>,
) -> Result<Vec<String>> {
    use crate::data::post_length::{MAX_POST_CHARS, weighted_length};
    if !(2..=5).contains(&posts.len())
        || posts
            .iter()
            .any(|text| text.trim().is_empty() || weighted_length(text) > MAX_POST_CHARS)
    {
        return Err(anyhow!("The thread must have two to five complete posts."));
    }
    let mut ids = Vec::with_capacity(posts.len());
    for (index, text) in posts.iter().enumerate() {
        let request = NewPost {
            text: text.trim(),
            reply_to: ids.last().map(String::as_str),
            ..NewPost::default()
        };
        match send(&request) {
            Ok(id) => ids.push(id),
            Err(error) => {
                let confirmed = if ids.is_empty() {
                    String::from("none")
                } else {
                    ids.join(", ")
                };
                return Err(error.context(format!(
                    "Stopped at post {} of {}. Confirmed post IDs in order: {confirmed}. Check your profile before trying again.",
                    index + 1, posts.len()
                )));
            }
        }
    }
    Ok(ids)
}

impl XClient {
    /// Publishes a text-only thread in order, stopping on the first failure.
    pub(crate) fn create_thread(&self, posts: &[String]) -> Result<Vec<String>> {
        send_thread(posts, |request| {
            let response = self.create_tweet_raw(request)?;
            response
                .pointer("/data/create_tweet/tweet_results/result/rest_id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| anyhow!("thread write returned no post ID"))
        })
    }

    /// Publishes a post with a poll card, a tagged place or an edit.
    ///
    /// The plain `create_post` is this call with nothing attached.
    pub fn create_post_rich(&self, req: &NewPost<'_>) -> Result<Post> {
        let v = self.create_tweet_raw(req)?;
        parse_created_post(&v).ok_or_else(|| anyhow!("response did not contain created post"))
    }

    /// Updates the current version of an existing post through `CreateTweet`.
    pub(crate) fn edit_published(
        &self,
        original: &Post,
        body: &str,
        media_ids: &[String],
    ) -> Result<Post> {
        let request = published_edit_request(original, body, media_ids);
        self.create_post_rich(&request)
    }

    /// Sends one `CreateTweet` and returns its whole answer, for the live
    /// checks that read a field the app's model does not keep (the post's
    /// own `geo`).
    pub(crate) fn create_tweet_raw(&self, req: &NewPost<'_>) -> Result<Value> {
        let qid = self.query_id("CreateTweet")?;
        let url = format!("https://x.com/i/api/graphql/{qid}/CreateTweet");
        let body = create_tweet_body(&self.features("CreateTweet"), &qid, req);
        self.authenticated_post("CreateTweet", &url, &body)
    }

    /// Creates a poll card and returns its `card_uri`, which the post then
    /// carries instead of media.
    pub fn create_poll_card(&self, choices: &[String], duration_minutes: u32) -> Result<String> {
        let data = poll_card_data(choices, duration_minutes);
        let form = [("card_data", serde_json::to_string(&data)?)];
        let answer = self.authenticated_form_post_signed(
            "PollCardCreate",
            POLL_CARD_URL,
            &form,
            POLL_CARD_SIGN_PATH,
        )?;
        let status = answer.get("status").and_then(Value::as_str);
        if status != Some("OK") {
            return Err(anyhow!(
                "poll card was refused (status {})",
                status.unwrap_or("-")
            ));
        }
        answer
            .get("card_uri")
            .and_then(Value::as_str)
            .filter(|uri| !uri.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| anyhow!("poll card answer carried no card_uri"))
    }

    /// Schedules `req` for `execute_at` (epoch seconds) and returns the
    /// schedule's id.
    pub fn schedule_post(&self, req: &NewPost<'_>, execute_at: i64) -> Result<String> {
        let qid = self.query_id("CreateScheduledTweet")?;
        let url = format!("https://x.com/i/api/graphql/{qid}/CreateScheduledTweet");
        let body = json!({
            "variables": {"post_tweet_request": scheduled_request(req), "execute_at": execute_at},
            "queryId": qid,
        });
        let v = self.authenticated_post("CreateScheduledTweet", &url, &body)?;
        scheduled_tweet_id(&v).ok_or_else(|| anyhow!("schedule answer carried no id"))
    }

    /// Reads the account's scheduled posts, soonest first.
    pub fn fetch_scheduled(&self) -> Result<Vec<ScheduledPost>> {
        let qid = self.query_id("FetchScheduledTweets")?;
        let url = format!("https://x.com/i/api/graphql/{qid}/FetchScheduledTweets");
        let v = self.authenticated_get(
            "FetchScheduledTweets",
            &url,
            &[
                ("variables", json!({"ascending": true}).to_string()),
                (
                    "features",
                    self.features("FetchScheduledTweets").to_string(),
                ),
            ],
        )?;
        Ok(super::parse::scheduled_posts(&v))
    }

    /// Changes a scheduled post's time using its existing text and media request.
    pub(crate) fn edit_scheduled(&self, post: &ScheduledPost, execute_at: i64) -> Result<()> {
        let request = post
            .request
            .as_ref()
            .ok_or_else(|| anyhow!("this schedule did not include its post body"))?;
        let qid = self.query_id("EditScheduledTweet")?;
        let url = format!("https://x.com/i/api/graphql/{qid}/EditScheduledTweet");
        let body = edit_schedule_body(&qid, &post.id, request, execute_at);
        self.authenticated_post("EditScheduledTweet", &url, &body)
            .map(|_| ())
    }

    /// Deletes one scheduled post by the id `FetchScheduledTweets` lists.
    pub fn delete_scheduled(&self, id: &str) -> Result<()> {
        let qid = self.query_id("DeleteScheduledTweet")?;
        let url = format!("https://x.com/i/api/graphql/{qid}/DeleteScheduledTweet");
        let body = super::mutation_body(&qid, json!({"scheduled_tweet_id": id}));
        self.authenticated_post("DeleteScheduledTweet", &url, &body)
            .map(|_| ())
    }

    /// Reads x-web's subscription and feature claims for the account itself.
    pub(crate) fn can_edit_published(&self) -> Result<bool> {
        let op = "GetUserClaims";
        let qid = self.query_id(op)?;
        let url = format!("https://x.com/i/api/graphql/{qid}/{op}");
        let response = self.authenticated_get(op, &url, &[("variables", "{}".to_owned())])?;
        has_edit_subscription(&response).ok_or_else(|| anyhow!("account claims were not available"))
    }

    /// Reads the viewer's location-in-posts preference without changing it.
    pub(crate) fn geo_enabled(&self) -> Result<bool> {
        let settings = self.authenticated_get(
            "AccountSettings",
            "https://x.com/i/api/1.1/account/settings.json",
            &[],
        )?;
        settings["geo_enabled"]
            .as_bool()
            .ok_or_else(|| anyhow!("account settings did not include geo_enabled"))
    }

    /// Searches X's places for the composer's location sheet.
    ///
    /// x-web sends the browser's coordinates with the term because X ranks
    /// places near the reader; a desktop app has no geolocation provider, so
    /// the coordinates are optional and the term alone is tried first.
    pub fn search_places(
        &self,
        query: &str,
        coords: Option<(f64, f64, f64)>,
    ) -> Result<Vec<Place>> {
        let mut params: Vec<(&str, String)> = vec![
            ("query_type", String::from("tweet_compose_location")),
            ("count", String::from("50")),
        ];
        let term = query.trim();
        if !term.is_empty() {
            params.push(("search_term", term.to_owned()));
        }
        if let Some((lat, long, hacc)) = coords {
            params.push(("lat", format!("{lat}")));
            params.push(("long", format!("{long}")));
            params.push(("hacc", format!("{hacc}")));
        }
        let v = self.authenticated_get("PlaceSearch", PLACE_SEARCH_URL, &params)?;
        Ok(super::parse::places(&v))
    }
}

#[cfg(test)]
mod reply_body_tests {
    #[test]
    fn a_new_reply_starts_empty_and_create_tweet_sends_only_what_was_typed() {
        let mut draft = crate::data::ComposeDraft::reply("123");
        assert_eq!(draft.text, "");
        for typed in ["test", "@author test", "@someone_else test"] {
            draft.text = typed.to_owned();
            let req = super::NewPost {
                text: &draft.text,
                reply_to: draft.reply_to.as_deref(),
                quote_url: Some("https://x.com/example/status/456"),
                ..super::NewPost::default()
            };
            let body = super::create_tweet_body(&serde_json::json!({}), "test-query", &req);
            assert_eq!(body["variables"]["tweet_text"], typed);
            assert_eq!(body["variables"]["reply"]["in_reply_to_tweet_id"], "123");
            assert_eq!(body["variables"]["attachment_url"], req.quote_url.unwrap());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        NewPost, create_post_variables, poll_card_data, poll_card_name, scheduled_request,
    };
    use crate::data::Place;

    #[test]
    fn thread_uses_returned_ids_and_stops_after_the_first_failure() {
        let posts = ["one", "two", "three", "four"].map(str::to_owned);
        let mut writes = Vec::new();
        let error = super::send_thread(&posts, |request| {
            writes.push((request.text.to_owned(), request.reply_to.map(str::to_owned)));
            match writes.len() {
                1 => Ok("root".to_owned()),
                2 => Ok("reply".to_owned()),
                _ => Err(anyhow::anyhow!("refused")),
            }
        })
        .unwrap_err();
        assert_eq!(
            writes,
            [
                ("one".to_owned(), None),
                ("two".to_owned(), Some("root".to_owned())),
                ("three".to_owned(), Some("reply".to_owned())),
            ]
        );
        assert!(error.to_string().contains("Stopped at post 3 of 4"));
        assert!(error.to_string().contains("root, reply"));
        assert!(super::send_thread(&["one".into(), " ".into()], |_| unreachable!()).is_err());
    }

    #[test]
    fn published_edit_sends_the_current_id_and_preserves_post_metadata() {
        let post = crate::data::Post {
            id: "42".into(),
            latest_version: Some("42".into()),
            edit_reply_to: Some("12".into()),
            edit_attachment_url: Some("https://x.com/i/status/25".into()),
            ..crate::data::Post::default()
        };
        let media = ["77".to_owned()];
        let input = super::published_edit_request(&post, "  New text ", &media);
        let vars = create_post_variables(&input);
        assert_eq!(
            vars["edit_options"],
            serde_json::json!({"previous_tweet_id": "42"})
        );
        assert_eq!(vars["tweet_text"], "New text");
        assert_eq!(vars["media"]["media_entities"][0]["media_id"], "77");
        assert_eq!(vars["reply"]["in_reply_to_tweet_id"], "12");
        assert_eq!(vars["attachment_url"], "https://x.com/i/status/25");
    }

    #[test]
    fn edit_checks_account_claims_not_the_verification_badge() {
        let response = |claims| serde_json::json!({"data": {"viewer_v2": {"claims": claims, "is_blue_verified": true}}});
        // Every paid Premium tier and the verified-organisation plans count.
        for sku in [
            "Commerce:premium-basic",
            "Commerce:premium-plus",
            "rogue-one-prod-2",
            "verified-organizations-prod-1",
            "verified-organizations-affiliate-prod-1",
        ] {
            assert_eq!(
                super::has_edit_subscription(&response(serde_json::json!([{"rest_id": sku}]))),
                Some(true),
                "{sku} is a Premium subscription"
            );
        }
        // One-dollar and legacy Twitter Blue plans are subscriptions too, but
        // x-web's table leaves them out of its Premium tiers.
        for sku in ["one-dollar-1", "rogue-one-prod-1", "twitter_blue_legacy"] {
            assert_eq!(
                super::has_edit_subscription(&response(serde_json::json!([{"rest_id": sku}]))),
                Some(false),
                "{sku} is not Premium"
            );
        }
        assert_eq!(
            super::has_edit_subscription(&response(serde_json::json!([]))),
            Some(false)
        );
        assert_eq!(
            super::has_edit_subscription(&response(
                serde_json::json!([{"rest_id": "expired-or-unrelated"}])
            )),
            Some(false)
        );
        // A check mark without a claim is still no entitlement.
        assert_eq!(
            super::has_edit_subscription(&response(serde_json::json!([{"resources": []}]))),
            Some(false)
        );
        assert_eq!(super::has_edit_subscription(&serde_json::json!({})), None);
    }

    #[test]
    fn schedule_edit_preserves_the_post_request() {
        let qid = "_mHkQ5LHpRRjSXKOcG6eZw";
        assert!(crate::api::QIDS.contains(&("EditScheduledTweet", qid)));
        let post = serde_json::json!({"status": "with photo", "media_ids": ["71"], "media_options": {"inline_media": []}});
        assert_eq!(
            super::edit_schedule_body(qid, "11", &post, 1_900_000_000),
            serde_json::json!({
                "queryId": qid,
                "variables": {"scheduled_tweet_id": "11", "post_tweet_request": post, "execute_at": 1_900_000_000}
            })
        );
    }

    fn place() -> Place {
        Place {
            id: String::from("7"),
            name: String::from("London"),
            geo_search_request_id: String::from("search-1"),
            ..Place::default()
        }
    }

    #[test]
    fn a_poll_card_names_its_choice_count_and_window() {
        assert_eq!(poll_card_name(2), "poll2choice_text_only");
        assert_eq!(poll_card_name(3), "poll3choice_text_only");
        assert_eq!(poll_card_name(4), "poll4choice_text_only");
        let choices = vec![String::from("test1"), String::from("test2")];
        let data = poll_card_data(&choices, 1_440);
        assert_eq!(data["twitter:card"], "poll2choice_text_only");
        assert_eq!(data["twitter:api:api:endpoint"], "1");
        assert_eq!(data["twitter:long:duration_minutes"], 1_440);
        assert_eq!(data["twitter:string:choice1_label"], "test1");
        assert_eq!(data["twitter:string:choice2_label"], "test2");
        assert!(data.get("twitter:string:choice3_label").is_none());
    }

    #[test]
    fn a_plain_post_sends_no_attachment_keys() {
        let req = NewPost {
            text: "test",
            ..NewPost::default()
        };
        let vars = create_post_variables(&req);
        assert_eq!(vars["tweet_text"], "test");
        assert!(vars.get("card_uri").is_none());
        assert!(vars.get("geo").is_none());
        assert!(vars.get("edit_options").is_none());
        assert!(vars.get("attachment_url").is_none());
        assert!(vars.get("reply").is_none());
    }

    #[test]
    fn a_poll_post_carries_the_card_uri() {
        let req = NewPost {
            text: "pick one",
            card_uri: Some("card://123"),
            ..NewPost::default()
        };
        let vars = create_post_variables(&req);
        assert_eq!(vars["card_uri"], "card://123");
    }

    #[test]
    fn a_tagged_post_sends_the_place_and_its_search() {
        let place = place();
        let req = NewPost {
            text: "here",
            place: Some(&place),
            ..NewPost::default()
        };
        let vars = create_post_variables(&req);
        assert_eq!(vars["geo"]["place_id"], "7");
        assert_eq!(vars["geo"]["geo_search_request_id"], "search-1");
    }

    #[test]
    fn a_scheduled_post_drops_the_place_x_web_never_schedules() {
        let place = place();
        let req = NewPost {
            text: "later",
            place: Some(&place),
            ..NewPost::default()
        };
        let scheduled = scheduled_request(&req);
        assert_eq!(scheduled["status"], "later");
        assert!(
            scheduled.get("geo").is_none(),
            "x-web's scheduled builder carries no geo block"
        );
        assert_eq!(
            create_post_variables(&req)["geo"]["place_id"],
            "7",
            "the same place still tags a post sent now"
        );
    }

    #[test]
    fn an_edit_names_the_post_it_rewrites() {
        let req = NewPost {
            text: "test (edited)",
            previous_tweet_id: Some("42"),
            ..NewPost::default()
        };
        let vars = create_post_variables(&req);
        assert_eq!(vars["edit_options"]["previous_tweet_id"], "42");
    }

    #[test]
    fn a_reply_and_a_quote_keep_their_own_keys() {
        let req = NewPost {
            text: "answering",
            reply_to: Some("9"),
            quote_url: Some("https://x.com/a/status/8"),
            ..NewPost::default()
        };
        let vars = create_post_variables(&req);
        assert_eq!(vars["reply"]["in_reply_to_tweet_id"], "9");
        assert_eq!(vars["attachment_url"], "https://x.com/a/status/8");
    }

    #[test]
    fn a_scheduled_post_request_is_the_tweet_shape_with_three_arrays() {
        let req = NewPost {
            text: "later",
            card_uri: Some("card://1"),
            ..NewPost::default()
        };
        let request = scheduled_request(&req);
        assert_eq!(request["status"], "later");
        assert_eq!(request["card_uri"], "card://1");
        assert_eq!(request["exclude_reply_user_ids"], serde_json::json!([]));
        assert_eq!(request["media_ids"], serde_json::json!([]));
        assert_eq!(request["thread_tweets"], serde_json::json!([]));
    }
}

#[cfg(test)]
mod live {
    //! Live writes, each once, each deleted again. Run one at a time:
    //! `cargo test --bin xrs live_compose -- --ignored --nocapture`
    //! (a captured x-web reference), 1 Dec 2026: one post per attachment kind).

    use super::{NewPost, XClient, poll_card_data};
    use serde_json::Value;

    /// The stored session's client, or None with a printed reason.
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

    /// The last response's status and rate-limit window (no secrets).
    fn report_window(api: &XClient, label: &str) {
        let last = api.last_response();
        eprintln!(
            "{label}: http={} remaining={} limit={}",
            last.status,
            last.remaining.as_deref().unwrap_or("-"),
            last.limit.as_deref().unwrap_or("-"),
        );
    }

    /// One post's raw payload from `TweetDetail`.
    fn detail(api: &XClient, id: &str) -> Option<Value> {
        let vars = serde_json::json!({
            "focalTweetId": id,
            "with_rux_injections": false,
            "rankingMode": "Relevance",
            "includePromotedContent": true,
            "withCommunity": true,
            "withQuickPromoteEligibilityTweetFields": true,
            "withBirdwatchNotes": true,
            "withVoice": true
        });
        api.request("TweetDetail", vars).ok()
    }

    /// The viewer's own id, from the session's twid cookie (`u=<id>`).
    fn viewer_id(api: &XClient) -> String {
        api.session()
            .twid
            .as_deref()
            .and_then(|twid| twid.trim_start_matches("u=").split('"').next())
            .unwrap_or_default()
            .to_owned()
    }

    /// Deletes one of the test's posts and says how it read back.
    fn delete(api: &XClient, id: &str) {
        match api.delete_post(id) {
            Ok(()) => eprintln!("deleted the test post"),
            Err(error) => eprintln!("delete failed: {error:#}"),
        }
    }

    /// Posts once with a poll of test1/test2/test3, reads the card back and
    /// deletes the post.
    #[test]
    #[ignore = "live write; run by hand after the maintainer authorises it"]
    fn live_compose_poll_once() {
        let _ = env_logger::try_init();
        let Some(api) = live_client() else { return };
        eprintln!("viewer id present: {}", !viewer_id(&api).is_empty());
        let choices = vec![
            String::from("test1"),
            String::from("test2"),
            String::from("test3"),
        ];
        let data = poll_card_data(&choices, 1_440);
        eprintln!("card data: {data}");
        let card = match api.create_poll_card(&choices, 1_440) {
            Ok(card) => card,
            Err(error) => {
                eprintln!("card create failed: {error:#}");
                report_window(&api, "after card");
                return;
            }
        };
        eprintln!("card created: {}", card.starts_with("card://"));
        report_window(&api, "after card");
        let post = match api.create_post_rich(&NewPost {
            text: "poll test",
            card_uri: Some(&card),
            ..NewPost::default()
        }) {
            Ok(post) => post,
            Err(error) => {
                eprintln!("post failed: {error:#}");
                report_window(&api, "after post");
                return;
            }
        };
        eprintln!("poll post id: {}", post.id);
        eprintln!(
            "poll read back: {:?}",
            post.poll.as_ref().map(|poll| poll
                .choices
                .iter()
                .map(|choice| choice.label.clone())
                .collect::<Vec<_>>())
        );
        delete(&api, &post.id);
        report_window(&api, "after delete");
    }

    /// Posts once with an emoji in the text, reads it back and deletes it.
    #[test]
    #[ignore = "live write; run by hand after the maintainer authorises it"]
    fn live_compose_emoji_once() {
        let _ = env_logger::try_init();
        let Some(api) = live_client() else { return };
        let post = match api.create_post_rich(&NewPost {
            text: "test \u{1f600}",
            ..NewPost::default()
        }) {
            Ok(post) => post,
            Err(error) => {
                eprintln!("post failed: {error:#}");
                return;
            }
        };
        eprintln!("emoji post id: {}", post.id);
        eprintln!(
            "post created; emoji kept: {}",
            post.text.contains('\u{1f600}')
        );
        report_window(&api, "after post");
        delete(&api, &post.id);
        report_window(&api, "after delete");
    }

    /// Posts the authorized location test once, reads it back, then deletes it.
    #[test]
    #[ignore = "live write; run exactly once after the maintainer authorises it"]
    fn live_compose_location_once() {
        let api = live_client().expect("stored session");
        let check = |label: &str| {
            report_window(&api, label);
            assert!(
                !matches!(api.last_response().status, 403 | 429),
                "stop; no more live calls"
            );
        };
        let enabled = api.geo_enabled();
        check("READ location setting");
        eprintln!("geo_enabled={}", enabled.expect("location setting"));
        let places = api.search_places("London", None);
        check("READ place choices");
        let places = places.expect("place choices");
        let place = places
            .iter()
            .find(|place| !place.geo_search_request_id.is_empty())
            .or_else(|| places.first())
            .expect("at least one place");
        eprintln!(
            "request uses returned geo_search_request_id={}",
            !place.geo_search_request_id.is_empty()
        );
        let answer = api.create_tweet_raw(&NewPost {
            text: "test",
            place: Some(place),
            ..NewPost::default()
        });
        check("WRITE CreateTweet");
        let answer = answer.expect("location post was not accepted");
        let post = super::parse_created_post(&answer).expect("created post ID");
        eprintln!(
            "WRITE CreateTweet id={} place_present={}",
            post.id,
            post.place.is_some()
        );
        let page = api.post_detail(&post.id, None);
        check("READ TweetDetail");
        let focal = page
            .as_ref()
            .ok()
            .and_then(|page| page.posts.iter().find(|p| p.id == post.id));
        eprintln!(
            "READ id={} found={} place_matches={}",
            post.id,
            focal.is_some(),
            focal
                .and_then(|p| p.place.as_ref())
                .is_some_and(|tag| tag.id == place.id)
        );
        let deleted = api.delete_post(&post.id);
        check("WRITE DeleteTweet");
        eprintln!(
            "WRITE DeleteTweet id={} accepted={}",
            post.id,
            deleted.is_ok()
        );
        assert!(
            deleted.is_ok() && focal.is_some(),
            "check readback and cleanup"
        );
    }

    /// Schedules one post a little ahead, finds it in the Unsent posts list,
    /// deletes it again and confirms it left.
    #[test]
    #[ignore = "live write; run by hand after the maintainer authorises it"]
    fn live_compose_schedule_once() {
        let _ = env_logger::try_init();
        let Some(api) = live_client() else { return };
        let now = crate::data::composer::now_secs();
        // Half an hour ahead, on a whole minute, so the list shows it.
        let execute_at = (now + 1_800) / 60 * 60;
        let scheduled = match api.schedule_post(
            &NewPost {
                text: "scheduled test",
                ..NewPost::default()
            },
            execute_at,
        ) {
            Ok(id) => id,
            Err(error) => {
                eprintln!("schedule failed: {error:#}");
                report_window(&api, "after schedule");
                return;
            }
        };
        eprintln!("scheduled id: {scheduled}");
        report_window(&api, "after schedule");
        match api.fetch_scheduled() {
            Ok(items) => eprintln!(
                "scheduled list: {} rows, ours present = {}",
                items.len(),
                items.iter().any(|item| item.id == scheduled)
            ),
            Err(error) => eprintln!("scheduled list failed: {error:#}"),
        }
        if let Err(error) = api.delete_scheduled(&scheduled) {
            eprintln!("delete scheduled failed: {error:#}");
            return;
        }
        report_window(&api, "after delete");
        eprintln!(
            "after delete: rows = {:?}",
            api.fetch_scheduled().map(|items| items.len())
        );
    }

    /// Posts "test", reads whether X allows the edit, rewrites it to "test
    /// (edited)" when it does, and deletes the result.
    #[test]
    #[ignore = "live write; run by hand after the maintainer authorises it"]
    fn live_compose_edit_once() {
        let _ = env_logger::try_init();
        let Some(api) = live_client() else { return };
        let post = match api.create_post_rich(&NewPost {
            text: "test",
            ..NewPost::default()
        }) {
            Ok(post) => post,
            Err(error) => {
                eprintln!("post failed: {error:#}");
                return;
            }
        };
        eprintln!("edit post id: {}", post.id);
        // The app's own read: the thread's focal post, as the timeline parses
        // it (the Edit row reads the same fields).
        let read = api.post_detail(&post.id, None);
        let focal = read.as_ref().ok().and_then(|page| {
            page.posts
                .iter()
                .find(|item| item.id == post.id)
                .or_else(|| page.posts.first())
        });
        eprintln!(
            "edit eligibility: eligible = {} until present = {}",
            focal.is_some_and(|item| item.edit_eligible),
            focal.is_some_and(|item| item.editable_until_msecs > 0)
        );
        if let Err(error) = &read {
            eprintln!("thread read failed: {error:#}");
        }
        let eligible = focal.is_some_and(|item| item.edit_eligible);
        if !eligible {
            eprintln!("X does not offer editing on this account; the post stays as it is");
            delete(&api, &post.id);
            report_window(&api, "after delete");
            return;
        }
        match api.create_post_rich(&NewPost {
            text: "test (edited)",
            previous_tweet_id: Some(&post.id),
            ..NewPost::default()
        }) {
            Ok(edited) => {
                eprintln!("edited; new version id differs = {}", edited.id != post.id);
                delete(&api, &edited.id);
            }
            Err(error) => {
                eprintln!("edit failed: {error:#}");
                delete(&api, &post.id);
            }
        }
        report_window(&api, "after edit");
    }

    /// Read-only probe: does a coordinate'd place search carry a
    /// `geo_search_request_id`? (the composer's picker needs one to tag).
    #[test]
    #[ignore = "live network read; run explicitly"]
    fn live_probe_place_search_with_coords() {
        let Some(api) = live_client() else { return };
        match api.search_places("London", Some((51.5074, -0.1278, 50.0))) {
            Ok(places) => {
                eprintln!("coordinate'd search offered {} places", places.len());
                eprintln!(
                    "first place: id present = {} search id present = {}",
                    places.first().is_some_and(|place| !place.id.is_empty()),
                    places
                        .first()
                        .is_some_and(|place| !place.geo_search_request_id.is_empty())
                );
            }
            Err(error) => eprintln!("search failed: {error:#}"),
        }
    }

    /// Read-only probe: where a post's `geo` sits in a `TweetDetail` payload.
    #[test]
    #[ignore = "live network read; run explicitly"]
    fn live_probe_detail_keys() {
        let Some(api) = live_client() else { return };
        let Some(id) = crate::dev_aid::value("XRS_LIVE_POST_ID") else {
            eprintln!("set XRS_LIVE_POST_ID to a post id to probe");
            return;
        };
        let Some(v) = detail(&api, &id) else {
            eprintln!("detail read failed");
            return;
        };
        let text = v.to_string();
        eprintln!("detail bytes: {}", text.len());
        eprintln!(
            "has /data/tweet/result: {}",
            v.pointer("/data/tweet/result").is_some()
        );
        eprintln!(
            "has /data/tweetResult/result: {}",
            v.pointer("/data/tweetResult/result").is_some()
        );
        let count = text.matches("\"geo\"").count();
        eprintln!("literal geo keys: {count}");
    }
}
