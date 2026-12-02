//! Offline sample data so the UI can be developed without network access.
use super::models::{
    BookmarkFolder, CardKind, Community, CommunityAbout, CommunityNote, CommunityRule,
    ExploreEntry, ExploreTab, ExploreTimeline, LinkCard, List, ListChoice, ListsOverview, Media,
    MediaKind, MediaTag, NewsStory, Poll, PollChoice, Post, PostMetrics, PostTranslation,
    RelevancePrompt, ScoreCard, ScoreTeam, Trend, TrendFeedback, TrendingBanner, User,
};

/// The relevance question a Top search page carries, with x-web's wording and
/// its two `/2/timeline/feedback.json` endpoints (the metadata blob is the
/// one the captured page served; it names no account).
pub fn relevance_prompt() -> RelevancePrompt {
    RelevancePrompt {
        title: String::from("Is this post relevant to your search?"),
        confirmation: String::from(
            "Thanks for your help. This feedback will make X better for everyone.",
        ),
        no_text: String::from("No"),
        yes_text: String::from("Yes"),
        no_endpoint: String::from(
            "/2/timeline/feedback.json?feedback_type=SearchNotRelevant&action_metadata=TEST",
        ),
        yes_endpoint: String::from(
            "/2/timeline/feedback.json?feedback_type=SearchRelevant&action_metadata=TEST",
        ),
    }
}

fn user(name: &str, handle: &str, blue: bool) -> User {
    User {
        id: handle.to_lowercase(),
        name: name.into(),
        screen_name: handle.into(),
        avatar_url: format!("https://unavatar.io/x/{handle}"),
        is_blue: blue,
        verified: blue,
        // The badge card's date and sentence, as x-web's payload carries them
        // (`verification_info.verified_since_msec` and the reason text).
        verified_since: blue.then_some(1_362_700_632_470),
        verification_reason: blue.then(|| {
            String::from("This account is Premium because it's subscribed to Premium. Learn more")
        }),
        verification_learn_more: blue
            .then(|| String::from("https://help.x.com/en/rules-and-policies/profile-labels")),
        followers_count: 12_400,
        following_count: 312,
        // The long-bio sample: XEng's text wraps at the column edge and keeps
        // a blank line between its paragraphs, the way x-web renders the
        // newlines inside UserDescription.
        bio: Some(if handle == "XEng" {
            String::from(
                "Sample account used for offline UI development. This longer sentence exists \
                 so the header has to wrap its text at the column edge before the meta row \
                 begins.\n\nA second paragraph carries a #hashtag and a @designnotes mention \
                 so the rich text renderer has work to do as well.",
            )
        } else {
            String::from("Sample account used for offline UI development.")
        }),
        joined: Some("Joined March 2011".into()),
        posts_count: 4_210,
        // The profile's media tally: x-web's media tab names it in the bar and
        // draws the posts behind the Videos filter.
        media_count: if handle == "XEng" { 11 } else { 0 },
        // One sample account highlighted posts, so the profile's conditional
        // Highlights tab has offline data too, and it pins the first sample
        // post so the profile shows x-web's "Pinned" line offline.
        highlights_count: if handle == "XEng" { 3 } else { 0 },
        pinned_tweet_id: (handle == "XEng").then(|| String::from("1800000000000000000")),
        // One sample account carries an affiliate badge (an anonymised brand
        // mark) and one sells subscriptions, so both header extras have
        // offline data.
        affiliate_badge_url: (handle == "designnotes")
            .then(|| String::from("https://picsum.photos/seed/xrsaffiliate/64/64")),
        subscriptions_enabled: handle == "rustweekly",
        // The same sample sells subscriptions, so the "Subs" tab (which follows
        // the subscription *count*, not the pill) and its empty state have
        // offline data too.
        has_subscriptions: handle == "rustweekly",
        // The sample account that carries a professional category, so the meta
        // row's first entry has offline data.
        professional_category: (handle == "XEng").then(|| String::from("Software Application")),
        // The same sample asks for x-web's "Translate bio" link.
        translatable_bio: handle == "XEng",
        // A business sample lists affiliates, so the profile's "N Affiliates"
        // count row has offline data, and shares a birthday for the "Born ..."
        // entry x-web prints after the join date.
        affiliates_count: if handle == "XEng" { 723 } else { 0 },
        birthday: (handle == "XEng").then_some(crate::data::models::Birthday {
            month_day: Some((4, 2)),
            year: Some(1990),
            ..crate::data::models::Birthday::default()
        }),
        birthday_public: handle == "XEng",
        // One sample is a fan-labelled account, so post rows draw x-web's
        // "Fan account" chip offline.
        fan_label: (handle == "rustweekly").then(|| String::from("Fan")),
        // One sample account is already followed, so the Following pill, the
        // notification bell and the hidden Subscribe path have offline data.
        following: handle == "designnotes",
        // One sample account follows the viewer, so the profile and hover
        // card draw x-web's "Follows you" chip offline.
        followed_by: handle == "rustweekly",
        // One sample is a protected account, so the profile's padlock and its
        // "These posts are protected" notice have offline data.
        protected: handle == "localbuild",
        // The category sample also carries long meta values, so the meta row's
        // wrapping is exercised at narrow widths. The place and the address are
        // invented: fixtures never carry a real account's own details.
        location: (handle == "XEng")
            .then(|| String::from("Springfield, Earth — a location long enough to wrap the row")),
        url: (handle == "XEng")
            .then(|| String::from("https://example.com/abcdefghijklmnop/thread")),
        url_display: (handle == "XEng").then(|| String::from("example.com/abcdefghijklm…")),
        ..Default::default()
    }
}

/// Five representative posts: plain, media, repost, quote and reply.
#[expect(clippy::too_many_lines, reason = "static fixture data")]
pub fn sample_posts() -> Vec<Post> {
    let texts = [
        (
            "X Engineering",
            "XEng",
            true,
            "We shipped a new native desktop shell. Less memory, faster startup, and the same timeline you know.",
            142,
            891,
            7_200,
            412_000,
        ),
        (
            "Rust Weekly 🎹",
            "rustweekly",
            false,
            "GPUI keeps proving you can build a real, GPU-rendered desktop UI without a browser runtime. 🚀 ✨ ★",
            38,
            216,
            1_900,
            88_000,
        ),
        (
            "Design Notes",
            "designnotes",
            true,
            "ピクセルパーフェクトとは、レールが72px、タイムラインが600px、サイドバーが350pxであること。細部が大事。",
            64,
            302,
            3_400,
            156_000,
        ),
        (
            "Local Build",
            "localbuild",
            false,
            "First milestone: native X client, dark mode by default, icons straight from the Android APK.",
            12,
            45,
            508,
            19_000,
        ),
        (
            "Long Poster",
            "longposter",
            true,
            "A much longer post to exercise wrapping. Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat. #rustlang @XEng https://example.com",
            3,
            1,
            27,
            1_204,
        ),
    ];
    let mut out: Vec<Post> = texts
        .iter()
        .enumerate()
        .map(|(i, (n, h, b, t, r, rp, l, v))| Post {
            id: format!("{}", 1_800_000_000_000_000_000u64 + i as u64),
            author: user(n, h, *b),
            text: (*t).into(),
            created_at: "Sun Nov 29 10:00:00 +0000 2026".into(),
            metrics: PostMetrics {
                replies: *r,
                reposts: *rp,
                likes: *l,
                views: *v,
                bookmarks: 10,
                quotes: 2,
            },
            ..Default::default()
        })
        .collect();
    // Four synthetic polls, so the card's open, voted and closed states all
    // have a page to render on: a 2-choice and a 4-choice poll still open, one
    // this account voted in, and one whose counts are final.
    out[1].poll = Some(synthetic_poll(
        "poll2choice_text_only",
        2,
        &[("Ship it", 7_200), ("Not yet", 1_800)],
        None,
        false,
        "2026-12-05T10:00:00+00:00",
    ));
    out[2].poll = Some(synthetic_poll(
        "poll4choice_text_only",
        4,
        &[
            ("Both", 640),
            ("Desktop only", 410),
            ("Mobile only", 180),
            ("Neither", 70),
        ],
        None,
        false,
        "2026-12-05T10:00:00+00:00",
    ));
    out[3].poll = Some(synthetic_poll(
        "poll2choice_text_only",
        2,
        &[("Synthetic yes", 311), ("Synthetic no", 289)],
        Some(0),
        false,
        "2026-12-05T10:00:00+00:00",
    ));
    out[4].poll = Some(synthetic_poll(
        "poll2choice_text_only",
        2,
        &[("Keep it", 1_204), ("Drop it", 96)],
        None,
        true,
        "2026-11-20T10:00:00+00:00",
    ));
    // A video row for the autoplay path: the poster is a still, the media URL
    // is a small public clip libmpv can loop.
    out[0].media.push(Media {
        kind: MediaKind::Video,
        url: "https://interactive-examples.mdn.mozilla.net/media/cc0-videos/flower.mp4".into(),
        preview_url: Some("https://picsum.photos/seed/xrsvideo/1280/720".into()),
        width: 1280,
        height: 720,
        duration_ms: Some(5_000),
        ..Default::default()
    });
    out[1].media.push(Media {
        kind: MediaKind::Photo,
        url: "https://picsum.photos/seed/xrs1/1200/675".into(),
        width: 1200,
        height: 675,
        ..Default::default()
    });
    // Rows 0 and 1 form a self-thread, so the timeline's rail and its
    // "Show this thread" prompt have offline data.
    out[0].thread_index = 0;
    out[0].thread_len = 2;
    out[1].thread_index = 1;
    out[1].thread_len = 2;
    out[1].thread_more = Some(String::from("Show this thread"));
    out[1].thread_cursor = Some(String::from("fixture-thread"));
    // Three photos, so the timeline row's triple grid has offline data.
    out[2].media = vec![
        Media {
            kind: MediaKind::Photo,
            url: String::from("https://picsum.photos/seed/xrs3a/1200/800"),
            alt_text: Some(String::from(
                "A paved road leads into a mountain valley. Dark slopes frame the low clouds.",
            )),
            width: 1200,
            height: 800,
            ..Media::default()
        },
        Media {
            kind: MediaKind::Photo,
            url: String::from("https://picsum.photos/seed/xrs3b/1200/800"),
            width: 1200,
            height: 800,
            ..Media::default()
        },
        Media {
            kind: MediaKind::Photo,
            url: String::from("https://picsum.photos/seed/xrs3c/1200/800"),
            width: 1200,
            height: 800,
            ..Media::default()
        },
    ];
    // One sample per link-card layout, so both card bodies are reachable offline.
    out[2].card = Some(LinkCard {
        name: String::from("summary"),
        kind: CardKind::Small,
        url: String::from("https://example.com/shell-release"),
        domain: String::from("example.com"),
        title: String::from("The 2026 shell release notes"),
        description: Some(String::from("Every change that shipped this week.")),
        image_url: Some(String::from("https://picsum.photos/seed/xrscard1/600/400")),
        image_aspect: Some(1.5),
    });
    // Four photos, so the timeline row's 2x2 grid (and the lightbox's arrows)
    // have offline data.
    out[4].media = vec![
        Media {
            kind: MediaKind::Photo,
            url: String::from("https://picsum.photos/seed/xrs4a/1200/800"),
            width: 1200,
            height: 800,
            ..Media::default()
        },
        Media {
            kind: MediaKind::Photo,
            url: String::from("https://picsum.photos/seed/xrs4b/1200/800"),
            width: 1200,
            height: 800,
            ..Media::default()
        },
        Media {
            kind: MediaKind::Photo,
            url: String::from("https://picsum.photos/seed/xrs4c/1200/800"),
            width: 1200,
            height: 800,
            ..Media::default()
        },
        Media {
            kind: MediaKind::Photo,
            url: String::from("https://picsum.photos/seed/xrs4d/1200/800"),
            width: 1200,
            height: 800,
            ..Media::default()
        },
    ];
    out[4].card = Some(LinkCard {
        name: String::from("summary_large_image"),
        kind: CardKind::Large,
        url: String::from("https://example.com/weekly"),
        domain: String::from("example.com"),
        title: String::from("What shipped in the desktop shell this week"),
        description: Some(String::from("A round-up of the release.")),
        image_url: Some(String::from("https://picsum.photos/seed/xrscard2/1200/630")),
        image_aspect: Some(1.904_761_9),
    });
    // Each sample carries one of x-web's reply audiences, so the detail page's
    // line can be checked for every wording.
    out[0].reply_limit = Some(String::from("Only accounts you follow can reply"));
    out[1].reply_limit = Some(String::from("Only verified users can reply"));
    out[2].reply_limit = Some(String::from("Only invited users can reply"));
    out[3].reply_limit = Some(String::from("Only subscribers can reply"));
    // A tagged attachment: x-web prints the tagged account under the media.
    out[1].media[0].tag = Some(MediaTag {
        name: "Sample Tagged".into(),
        screen_name: "sampletagged".into(),
    });
    // A Community Note on the first post, so the note card and its rating row
    // have offline data. X names a note by its rest id, and only offers the
    // "Note not needed" tag on a note it classifies as misleading.
    out[0].note = Some(CommunityNote {
        title: String::from("Readers added context they thought people might want to know"),
        body: String::from(
            "The app above is a sample post. This note is sample context for trying the note card.",
        ),
        id: String::from("1845123456789"),
        rating_status: None,
        helpful_tags: Vec::new(),
        not_helpful_tags: Vec::new(),
        helpful_count: 0,
        not_helpful_count: 0,
        misleading: true,
    });
    // x-web's edited-post markers: the Long Poster is the newest version of
    // an edited post, and Rust Weekly is an older one, so the focal marker
    // and the row-level "new version" callout both have offline data.
    out[4].edited = true;
    out[4].latest_version = Some(out[4].id.clone());
    out[1].edited = true;
    out[1].stale_edit = true;
    out[1].latest_version = Some(out[4].id.clone());

    // A long quoted post, so the quote card's three-line clamp and its
    // "Show more" have offline data on the row.
    let mut long_quote = out[4].clone();
    long_quote.media.clear();
    out[1].quoted = Some(Box::new(long_quote));

    out[1].place = Some(crate::data::Place {
        id: "fixture-port".to_owned(),
        name: "Port Sample".to_owned(),
        full_name: "Port Sample, Testland".to_owned(),
        ..crate::data::Place::default()
    });
    out[2].reposted_by = Some(user("Rust Weekly", "rustweekly", false));
    // A foreign-language post with the Grok translation the payload inlines,
    // so "Translate post" has something real to reveal.
    out[2].lang = Some(String::from("ja"));
    out[2].translatable = Some(true);
    out[2].translation = Some(PostTranslation {
        text: String::from(
            "Pixel-perfect means the rail is 72px, the timeline is 600px, and the sidebar is 350px. Details matter.",
        ),
        source_language: String::from("ja"),
        destination_language: String::from("en"),
        translator: String::from("Grok"),
    });
    out[3].quoted = Some(Box::new(out[0].clone()));
    if let Some(quoted) = out[3].quoted.as_mut() {
        // Quoted media exercises the quote card's mini thumbnail grid.
        quoted.media = vec![
            // Portrait, like the reference quote (x-web's GTA collage is
            // 900x1275), so the quoted tile's height cap binds and the tile
            // narrows to its aspect.
            Media {
                kind: MediaKind::Photo,
                url: "https://picsum.photos/seed/xrsq1/900/1275".into(),
                width: 900,
                height: 1275,
                ..Default::default()
            },
            Media {
                kind: MediaKind::Photo,
                url: "https://picsum.photos/seed/xrsq2/900/1275".into(),
                width: 900,
                height: 1275,
                ..Default::default()
            },
        ];
    }
    // A quote of a quote: Design Notes quotes a post that itself quotes one
    // X cannot serve, so the nested card draws the unavailable box.
    let mut nested_parent = out[0].clone();
    nested_parent.media.clear();
    nested_parent.quoted = Some(Box::new(Post {
        id: String::from("fixture-nested-unavailable"),
        unavailable: Some(String::from("This post is unavailable.")),
        ..Post::default()
    }));
    out[2].quoted = Some(Box::new(nested_parent));

    out[4].replying_to = Some("XEng".into());
    // A single engagement of each kind exercises the focal page's singular
    // stat labels ("1 Repost", "1 Quote", "1 Like", "1 Bookmark").
    out[4].metrics.reposts = 1;
    out[4].metrics.quotes = 1;
    out[4].metrics.likes = 1;
    out[4].metrics.bookmarks = 1;
    out
}

/// Puts a sample post inside X Premium's edit window as the viewer's own.
///
/// Screenshot runs ask for this (`XRS_EDITABLE_POST=1`, and the edit target
/// in `XRS_ROUTE`), so the opener's Edit row, the prefilled editor and the media
/// the editor restores all have offline data. The media ids are synthetic:
/// nothing is sent, and the original attachments are never re-uploaded.
pub fn make_editable_own(post: &mut Post) {
    post.author = me();
    post.edit_eligible = true;
    post.edits_remaining = 5;
    post.editable_until_msecs = crate::data::composer::now_msecs() + 60 * 60 * 1_000;
    post.edit_media_ids = (0..post.media.len())
        .map(|ix| format!("fixture-edit-media-{ix}"))
        .collect();
}

/// The first sample post, ready to open in the edit composer.
pub fn editable_own_post() -> Post {
    let mut post = sample_posts().remove(0);
    make_editable_own(&mut post);
    post
}

/// The offline lists page: one pinned list, one the account follows and two
/// discovery suggestions, so every section and row shape has sample data.
pub fn sample_lists() -> ListsOverview {
    let avatars: Vec<String> = sample_posts()
        .into_iter()
        .map(|post| post.author.avatar_url)
        .collect();
    let faces =
        |skip: usize| -> Vec<String> { avatars.iter().skip(skip).take(3).cloned().collect() };
    let list = |id: &str, name: &str, description: &str, members: i64, follower: &str| List {
        id: id.to_owned(),
        name: name.to_owned(),
        description: description.to_owned(),
        member_count: members,
        subscriber_count: members * 31,
        thumbnail_url: Some(format!("https://picsum.photos/seed/{id}/240/240")),
        faces: faces(1),
        members_context: format!("{members} members"),
        // X sends these contexts ready-printed with compact counts ("1.7K
        // followers including @handle"), so the fixture does too.
        followers_context: format!(
            "{} followers including @{follower}",
            crate::ui::components::format::compact_count(members * 31)
        ),
        following: false,
        pinned: false,
        owner: user("Sample owner", follower, false),
        ..List::default()
    };
    let mut pinned = list(
        "list-rust",
        "Rust & GPUI",
        "Native UI links.",
        55,
        "rustweekly",
    );
    pinned.pinned = true;
    pinned.following = true;
    let mut yours = list(
        "list-design",
        "Design inspiration",
        "Interfaces worth studying.",
        128,
        "designnotes",
    );
    // This list lives in "Your Lists": the viewer owns it, so the list page
    // offers Edit / Pin / Delete as x-web does on your own list.
    yours.owner = me();
    yours.following = false;
    ListsOverview {
        pinned: vec![pinned],
        suggested: vec![
            list(
                "list-gpui",
                "GPUI builders",
                "Shipping native X clients.",
                55,
                "XEng",
            ),
            list(
                "list-x",
                "X engineering",
                "Shipping notes from the desktop team.",
                940,
                "XEng",
            ),
        ],
        yours: vec![yours],
    }
}

/// The Lists a profile created, for its Lists page.
pub fn sample_created_lists() -> Vec<List> {
    vec![
        sample_list_detail("list-design"),
        sample_list_detail("list-x"),
    ]
}

/// The Lists a profile is on, for its Lists page.
pub fn sample_member_lists() -> Vec<List> {
    vec![
        sample_list_detail("list-rust"),
        sample_list_detail("list-gpui"),
        sample_list_detail("list-design"),
    ]
}

/// The Add/remove from Lists sheet's offline rows: three of the sample Lists,
/// one of which the profile is already on.
pub fn sample_list_choices() -> Vec<ListChoice> {
    let row = |id: &str, member: bool| ListChoice {
        list: sample_list_detail(id),
        is_member: member,
    };
    vec![
        row("list-design", true),
        row("list-gpui", false),
        row("list-rust", false),
    ]
}

/// The bookmark folders the offline account keeps, in x-web's order. The
/// strip draws "All Bookmarks" itself, before these.
pub const BOOKMARK_FOLDERS: [(&str, &str); 3] = [
    ("bookmark-folder-design", "Design"),
    ("bookmark-folder-reading", "Long reads"),
    ("bookmark-folder-recipe", "Recipes"),
];

/// The fixture account's bookmark folders.
pub fn bookmark_folders() -> Vec<BookmarkFolder> {
    BOOKMARK_FOLDERS
        .iter()
        .map(|(id, name)| BookmarkFolder {
            id: (*id).to_owned(),
            name: (*name).to_owned(),
        })
        .collect()
}

/// The folder a saved fixture post belongs to: the page number its id ends
/// with ("p3-7" is the eighth row, so folder 7 % 3), which puts every saved
/// post in exactly one folder and keeps the split stable across pages.
pub fn bookmark_folder_of(post_id: &str) -> Option<usize> {
    let n: usize = post_id.rsplit('-').next()?.parse().ok()?;
    Some(n % BOOKMARK_FOLDERS.len())
}

/// The position of a folder id in [`BOOKMARK_FOLDERS`].
pub fn bookmark_folder_index(id: &str) -> Option<usize> {
    BOOKMARK_FOLDERS
        .iter()
        .position(|(folder, _)| *folder == id)
}

/// The offline metadata for one List's timeline page: the sample list with
/// this id, or the first suggestion renamed so any routed id renders.
pub fn sample_list_detail(id: &str) -> List {
    let overview = sample_lists();
    let mut list = overview
        .suggested
        .iter()
        .chain(overview.yours.iter())
        .chain(overview.pinned.iter())
        .find(|list| list.id == id)
        .cloned()
        .unwrap_or_else(|| overview.suggested.first().cloned().unwrap_or_default());
    id.clone_into(&mut list.id);
    list
}

/// X's unavailable cells, in the words x-web prints. The first and the
/// age-restricted sentence are the web bundle's message table; the account
/// and withheld sentences arrive in the payload's tombstone text.
pub fn sample_tombstones() -> Vec<Post> {
    [
        "This post is unavailable.",
        "This post is from an account that no longer exists.",
        "This post is unavailable in your country.",
        "Age-restricted adult content. This content might not be appropriate for everyone. To view this media, you\u{2019}ll need to verify your age to your profile. X also uses your age to show more relevant content, including ads, as explained in our Privacy Policy.",
    ]
    .into_iter()
    .enumerate()
    .map(|(ix, label)| Post {
        id: format!("tombstone-{ix}"),
        unavailable: Some(String::from(label)),
        ..Post::default()
    })
    .collect()
}

/// The offline About-tab content for one community: the same sample counts
/// as its header, plus a welcome message and two rules.
pub fn sample_community_about(_id: &str) -> CommunityAbout {
    let authors: Vec<User> = sample_posts().into_iter().map(|post| post.author).collect();
    CommunityAbout {
        moderators: authors.iter().take(2).cloned().collect(),
        members: authors.iter().skip(1).take(6).cloned().collect(),
    }
}

/// The offline rows of the Discover Communities page: the sample communities
/// the discovery column would list, shaped like the served discovery rows
/// (96px thumbnail, name, member sentence, topic and member faces).
pub fn sample_discover_communities() -> Vec<Community> {
    let faces: Vec<String> = sample_posts()
        .into_iter()
        .map(|post| post.author.avatar_url)
        .collect();
    let row = |(id, name, members, members_context, topic, join_policy): (
        &str,
        &str,
        i64,
        &str,
        &str,
        &str,
    )|
     -> Community {
        Community {
            id: id.to_owned(),
            name: name.to_owned(),
            description: String::new(),
            member_count: members,
            banner_url: None,
            avatar_url: Some(format!("https://picsum.photos/seed/{id}/240/240")),
            faces: faces.iter().take(4).cloned().collect(),
            members_context: members_context.to_owned(),
            role: None,
            is_member: false,
            join_requested: false,
            topic: Some(topic.to_owned()),
            moderator_count: 0,
            created_at: None,
            creator: None,
            join_policy: Some(join_policy.to_owned()),
            rules: Vec::new(),
        }
    };
    vec![
        row((
            "community-design",
            "The Design Sphere",
            669_600,
            "669.6K Members",
            "Design",
            "Open",
        )),
        row((
            "community-feedback",
            "X Communities Feedback",
            549_300,
            "549.3K Members",
            "X Official",
            "Open",
        )),
        row((
            "community-apple",
            "Apple",
            629_100,
            "629.1K Members",
            "Technology",
            "Open",
        )),
        row((
            "community-art",
            "Artists On The Chain",
            230_100,
            "230.1K Members",
            "Art",
            "RestrictedJoinRequestsRequireModeratorApproval",
        )),
        row((
            "community-software",
            "Software Engineering",
            248_800,
            "248.8K Members",
            "Software",
            "Open",
        )),
    ]
}

/// The offline metadata for one community's timeline page.
pub fn sample_community_detail(id: &str) -> Community {
    let author = sample_posts()
        .into_iter()
        .next()
        .map(|post| post.author)
        .unwrap_or_default();
    Community {
        id: id.to_owned(),
        name: String::from("Sample community"),
        description: String::from("Offline sample data for a community timeline."),
        member_count: 12_400,
        banner_url: Some(String::from(
            "https://picsum.photos/seed/xrs-community/1200/400",
        )),
        avatar_url: Some(author.avatar_url.clone()),
        faces: sample_posts()
            .into_iter()
            .take(3)
            .map(|post| post.author.avatar_url)
            .collect(),
        members_context: String::from("12.4K Members"),
        role: None,
        is_member: false,
        // x-web's live communities (The Stable, Clavicular's Clan) carry no
        // topic pill; the header draws one only when a community has it.
        topic: None,
        moderator_count: 4,
        created_at: Some(String::from("March 2023")),
        creator: Some(String::from("designnotes")),
        join_policy: Some(String::from(
            if crate::dev_aid::aid("XRS_COMMUNITY_PENDING").is_some() {
                "RestrictedJoinRequestsRequireModeratorApproval"
            } else {
                "Open"
            },
        )),
        // A capture can pin the queued "Ask to join" state so the "Pending"
        // pill has offline data (`XRS_COMMUNITY_PENDING=1`).
        join_requested: crate::dev_aid::aid("XRS_COMMUNITY_PENDING").is_some(),
        rules: vec![
            CommunityRule {
                name: String::from("Be kind"),
                description: String::from("Disagree with the idea, not the person."),
            },
            CommunityRule {
                name: String::from("Stay on topic"),
                description: String::from("Sample rule for the offline community page."),
            },
        ],
    }
}

pub fn sample_trends() -> Vec<Trend> {
    ["#RustLang", "GPUI", "Zed", "Windows 12", "OpenAI", "SpaceX"]
        .iter()
        .enumerate()
        .map(|(i, n)| Trend {
            name: (*n).into(),
            category: Some("Trending in Technology".into()),
            post_count: Some(i64::try_from(i).unwrap_or(0) * 1_000 + 12_000),
            rank: i + 1,
            ..Trend::default()
        })
        .collect()
}

/// Twelve offline accounts for the People tab of search: the five sample
/// post authors first, then seven more so a page of ten has no repeats.
pub fn sample_users() -> Vec<User> {
    let mut out: Vec<User> = sample_posts().into_iter().map(|post| post.author).collect();
    let extras = [
        (
            "Ada Lovelace",
            "ada",
            true,
            "Compilers, notes and the first algorithm.",
        ),
        (
            "Grace Hopper",
            "grace",
            true,
            "Shipping since COBOL. Bugs beware.",
        ),
        (
            "Alan Turing",
            "aturing",
            false,
            "Machines that think, eventually.",
        ),
        (
            "Margaret Hamilton",
            "mhamilton",
            false,
            "Flight software, all the way down.",
        ),
        (
            "Barbara Liskov",
            "bliskov",
            true,
            "Substitution principles and type theory.",
        ),
        (
            "Ken Thompson",
            "ken",
            false,
            "Unix, Go and the occasional chess game.",
        ),
        (
            "Frances Allen",
            "fallen",
            true,
            "Compilers were the fun part.",
        ),
        // A long name and a handle at X's 15-character limit, so the profile
        // header's truncation has offline data at narrow widths.
        (
            "International Association of Extremely Long Account Names",
            "longnameaccount",
            true,
            "A name long enough that the header has to cut it.",
        ),
    ];
    out.extend(extras.iter().map(|(name, handle, blue, bio)| {
        let mut user = user(name, handle, *blue);
        user.bio = Some((*bio).into());
        user
    }));
    out
}

/// Four offline list results for the Lists tab of search, each with a
/// different owner, size and privacy so every row variant has sample data.
pub fn sample_search_lists() -> Vec<List> {
    let owners: Vec<User> = sample_users();
    let rows = [
        (
            "list-rust",
            "Rust & GPUI",
            "Native UI, GPUI internals and crate news.",
            4_210,
            318,
            false,
        ),
        (
            "list-design",
            "Design inspiration",
            "Interfaces worth studying.",
            1_204,
            96,
            false,
        ),
        (
            "list-eng",
            "X Engineering",
            "Shipping notes from the desktop team.",
            862,
            41,
            true,
        ),
        (
            "list-local",
            "Local builds",
            "Small clients, big timelines.",
            147,
            12,
            false,
        ),
    ];
    rows.iter()
        .enumerate()
        .map(
            |(ix, (id, name, description, members, subscribers, is_private))| {
                let owner = owners.get(ix).cloned().unwrap_or_default();
                // x-web's search list row prints a facepile over "N followers
                // including @owner", so the offline rows carry both.
                let faces: Vec<String> = owners
                    .iter()
                    .cycle()
                    .skip(ix + 1)
                    .take(3)
                    .map(|user| user.avatar_url.clone())
                    .collect();
                let followers_context = if owner.screen_name.is_empty() {
                    String::new()
                } else {
                    format!("{subscribers} followers including @{}", owner.screen_name)
                };
                List {
                    id: (*id).into(),
                    name: (*name).into(),
                    description: (*description).into(),
                    member_count: *members,
                    subscriber_count: *subscribers,
                    thumbnail_url: Some(format!("https://picsum.photos/seed/{id}/400/400")),
                    owner,
                    faces,
                    followers_context,
                    is_private: *is_private,
                    ..List::default()
                }
            },
        )
        .collect()
}

/// Offline places for the Explore location picker: a handful of countries
/// with the ids X's own payload carries for them.
pub fn sample_explore_places() -> Vec<crate::data::ExplorePlace> {
    [
        ("-7293673535050703919", "Afghanistan"),
        ("-9045592582561573978", "Albania"),
        ("-2938771511404889033", "Algeria"),
        ("4545484598816818534", "Australia"),
        ("3477066258611901349", "Austria"),
        ("8700865690535483778", "Belgium"),
        ("1950197124717128353", "Brazil"),
        ("1406616460489369600", "Canada"),
        ("23424829", "Germany"),
        ("23424975", "United Kingdom"),
        ("23424977", "United States"),
    ]
    .iter()
    .map(|(id, name)| crate::data::ExplorePlace {
        place_id: (*id).to_owned(),
        name: (*name).to_owned(),
        location_type: Some(String::from("Country")),
    })
    .collect()
}

/// Offline Explore pages: the For You tab mixes "Today's News" stories and
/// trends, the other tabs show their own stories and ranked trends.
pub fn sample_explore(tab: ExploreTab) -> ExploreTimeline {
    match tab {
        ExploreTab::ForYou => ExploreTimeline {
            items: vec![
                // x-web's For You page opens on the sports band, the same
                // frame the Sports tab carries, then the news module.
                ExploreEntry::Scores(sample_score_cards()),
                ExploreEntry::Divider,
                ExploreEntry::Heading("Today's News".into()),
                // x-web's story headlines run to two lines in its 598px
                // column, so the fixtures do too: that is what exercises the
                // centred title/meta block (r24 refs: title ink +21, meta +65).
                ExploreEntry::Story(story(
                    "1",
                    "Rust release notes land with faster builds and a smaller standard library",
                    "Trending now · Technology · 1.2K posts",
                )),
                ExploreEntry::Story(story(
                    "2",
                    "Native desktop clients get a second look as GPU rendering finally matures",
                    "5 hours ago · Other · 980 posts",
                )),
                ExploreEntry::Story(story_without_art(
                    "3",
                    "A quiet weekend for the orbital launch cadence as the weather holds",
                    "9 hours ago · Science · 214 posts",
                )),
                ExploreEntry::Divider,
                ExploreEntry::Trend(trend("Politics · Trending", "#SampleTag", 0)),
                ExploreEntry::Trend(trend("Trending in Germany", "Hafenstadt", 0)),
                ExploreEntry::Trend(trend("Science · Trending", "#scps-sample", 0)),
                ExploreEntry::Trend(trend("Trending in Germany", "btsv-sample", 0)),
                ExploreEntry::Heading("Who to follow".into()),
                ExploreEntry::User(user("X Engineering", "XEng", true)),
                ExploreEntry::User(user("Rust Weekly", "rustweekly", false)),
                ExploreEntry::ShowMore {
                    label: "Show more".into(),
                    link: Some(String::from("twitter://connect_people")),
                },
                ExploreEntry::Divider,
                ExploreEntry::Heading("Posts For You".into()),
                ExploreEntry::Post(sample_posts().first().cloned().unwrap_or_default()),
                ExploreEntry::Post(sample_posts().get(1).cloned().unwrap_or_default()),
            ],
            cursor_bottom: None,
        },
        ExploreTab::Trending => ExploreTimeline {
            // The tab opens with x-web's hero card; the live payload carries it
            // as a TimelineFrame, so the fixture feeds what the parser recovers
            // from one (explore-trending.html: the artwork URL and the three
            // labels; the frame's link is "/global-trending/home").
            items: [ExploreEntry::Banner(TrendingBanner {
                title: String::from("Global Trending"),
                subtitle: String::from("The most popular posts"),
                action: String::from("Explore"),
                image: String::from(
                    "https://pbs.twimg.com/topics/topic/global_trending_card_newest.png",
                ),
                link: Some(String::from("/global-trending/home")),
            })]
            .into_iter()
            .chain([ExploreEntry::Divider])
            .chain(ranked_trends())
            .collect(),
            cursor_bottom: None,
        },
        // The Sports tab opens on the scores carousel's band: the page draws
        // the module's chrome (heading, 170px cards, divider) where the live
        // frame sits, then the tab's story rows, like the live page
        // (r24 ref-sports-1280-light.png). Entertainment carries stories only.
        ExploreTab::Sports => ExploreTimeline {
            items: [
                ExploreEntry::Scores(sample_score_cards()),
                ExploreEntry::Divider,
            ]
            .into_iter()
            .chain(story_set(tab).into_iter().map(ExploreEntry::Story))
            .collect(),
            cursor_bottom: None,
        },
        tab => ExploreTimeline {
            items: story_set(tab)
                .into_iter()
                .map(ExploreEntry::Story)
                .collect(),
            cursor_bottom: None,
        },
    }
}
/// The Sports tab's carousel, filled with x-web's two card kinds: a finished
/// game (status, then each team's goals) and an upcoming one (kick-off time,
/// no scores). The live payload carries the same boxes in a binary frame.
fn sample_score_cards() -> Vec<ScoreCard> {
    const FLAG_A: &str = "https://ton.twimg.com/twitter-assets/sports-product/logos/sportradar/ad0aa13f-2d2b-40da-8485-7c862fe12824/medium-v1.png";
    const FLAG_B: &str = "https://ton.twimg.com/twitter-assets/sports-product/logos/sportradar/f0ff7fef-9e4b-40ef-bf6f-2ed28e555509/medium-v1.png";
    let team = |name: &str, score: Option<i64>, logo: &str| ScoreTeam {
        name: String::from(name),
        score,
        logo: Some(String::from(logo)),
    };
    vec![
        ScoreCard {
            id: String::from("1830000000000000001"),
            status: String::from("Final"),
            time: None,
            clock: None,
            teams: vec![team("MAN", Some(2), FLAG_A), team("ARS", Some(2), FLAG_B)],
        },
        ScoreCard {
            id: String::from("1830000000000000002"),
            status: String::from("Final"),
            time: None,
            clock: None,
            teams: vec![
                team("NEW", Some(1), FLAG_A),
                ScoreTeam {
                    name: String::from("BRI"),
                    score: None,
                    logo: None,
                },
            ],
        },
        ScoreCard {
            id: String::from("1830000000000000003"),
            status: String::from("Today"),
            time: Some(String::from("9:00 PM")),
            clock: None,
            teams: vec![team("IPS", None, FLAG_A), team("COV", None, FLAG_B)],
        },
        ScoreCard {
            id: String::from("1830000000000000004"),
            status: String::from("Tomorrow"),
            time: Some(String::from("8:30 PM")),
            clock: None,
            teams: vec![team("CRY", None, FLAG_A), team("CHE", None, FLAG_B)],
        },
    ]
}

/// The opaque blob X's trend rows echo back with a feedback choice; the
/// fixture rows carry the same shape so the menu and its write run offline.
const FIXTURE_FEEDBACK_METADATA: &str =
    "DwABCwAAAAEAAAAHI05pb3NnYQoAA/3NIhrET6MmBgAEAAEIAAYAAAACAA==";

/// The feedback choices x-web lists in a trend's menu, in its order (live
/// 1280 capture, r28), with endpoints following the payload's own naming.
fn sample_trend_feedback() -> Vec<TrendFeedback> {
    [
        (
            "-619311535",
            "The associated content is not relevant",
            "/2/guide/insert_feedback/trend_not_relevant_feedback_key.json",
        ),
        (
            "2103484842",
            "This trend is spam",
            "/2/guide/insert_feedback/trend_spam_feedback_key.json",
        ),
        (
            "2103484841",
            "This trend is abusive or harmful",
            "/2/guide/insert_feedback/trend_abusive_or_harmful_feedback_key.json",
        ),
        (
            "-619311538",
            "Not interested in this",
            "/2/guide/insert_feedback/trend_not_interested_in_this_feedback_key.json",
        ),
        (
            "2103484843",
            "This trend is a duplicate",
            "/2/guide/insert_feedback/trend_duplicate_feedback_key.json",
        ),
        (
            "2103484840",
            "This trend is harmful or spammy",
            "/2/guide/insert_feedback/trend_harmful_or_spammy_feedback_key.json",
        ),
    ]
    .iter()
    .map(|(key, prompt, endpoint)| TrendFeedback {
        key: (*key).to_owned(),
        prompt: (*prompt).to_owned(),
        confirmation: String::from("Thanks. Refresh this page to update these trends."),
        feedback_type: String::from("SeeFewer"),
        endpoint: (*endpoint).to_owned(),
    })
    .collect()
}

/// One fixture trend row with X's context line and rank.
fn trend(category: &str, name: &str, rank: usize) -> Trend {
    Trend {
        name: name.into(),
        category: Some(category.into()),
        post_count: None,
        rank,
        query: None,
        feedback: sample_trend_feedback(),
        feedback_metadata: Some(String::from(FIXTURE_FEEDBACK_METADATA)),
    }
}

/// One fixture news story with a three-face facepile and a thumbnail.
fn story(id: &str, title: &str, context: &str) -> NewsStory {
    NewsStory {
        id: id.into(),
        title: title.into(),
        context: context.into(),
        avatars: (1..=3)
            .map(|ix| format!("https://picsum.photos/seed/xrsstory{id}{ix}/48/48"))
            .collect(),
        thumbnail: Some(format!("https://picsum.photos/seed/xrsstory{id}/168/168")),
    }
}

/// A story with no artwork, which x-web renders at its 74px minimum height.
fn story_without_art(id: &str, title: &str, context: &str) -> NewsStory {
    NewsStory {
        thumbnail: None,
        ..story(id, title, context)
    }
}

/// The ranked trends of the Trending tab.
fn ranked_trends() -> Vec<ExploreEntry> {
    [
        ("Trending in Technology", "Rust 1.96"),
        ("Sports · Trending", "#samplematch"),
        ("Politics · Trending", "#SampleTag"),
        ("Only on X · Trending", "#sampleevent"),
        ("Trending in Germany", "Hafenstadt"),
        // A label long enough to overflow both columns: the row must ellipsise
        // it on one line rather than wrap, as x-web does.
        (
            "Trending in a very long place name that keeps going past the row",
            "A very long trend name that must ellipsise instead of wrapping onto a second line",
        ),
    ]
    .iter()
    .enumerate()
    .map(|(ix, (category, name))| ExploreEntry::Trend(trend(category, name, ix + 1)))
    .collect()
}

/// The five stories of a topic tab.
fn story_set(tab: ExploreTab) -> Vec<NewsStory> {
    let topic = tab.label();
    (1..=5)
        .map(|ix| {
            // A headline long enough to wrap onto a second line in the 598px
            // column, like every story x-web serves there.
            story(
                &format!("{}-{ix}", tab.id()),
                &format!(
                    "{topic} sample story number {ix} carries a headline long enough to wrap onto a second line"
                ),
                &format!("{ix} hours ago · {topic} · {} posts", ix * 120),
            )
        })
        .collect()
}
/// The anonymised account behind the offline GIF cell: a synthetic name and
/// handle, so no real account is implied by the sample media.
pub fn sample_gif_author() -> User {
    user("GIF Sample", "gifsample", false)
}

/// The offline answer to the About screen's read, for the fixture account.
pub fn about_account(screen_name: &str) -> crate::data::AccountAbout {
    let user = if screen_name.eq_ignore_ascii_case("sampleperson") {
        me()
    } else {
        user("X Engineering", screen_name, true)
    };
    crate::data::AccountAbout {
        joined: Some(String::from("March 2011")),
        based_in: Some(String::from("United States")),
        based_in_accurate: user.screen_name != "XEng",
        learn_more_url: Some(String::from(
            "https://help.x.com/rules-and-policies/verification-policy",
        )),
        verified_since: user.verified.then(|| String::from("March 2016")),
        id_verified: false,
        affiliate: None,
        source: Some(String::from("Web")),
        user,
    }
}

/// The offline answer to the profile's bio translation read.
pub fn translated_bio() -> String {
    String::from(
        "Example account used for offline UI development. This longer translated sentence          checks that translated profile biographies wrap inside the narrow profile column          instead of extending past its right edge.\n\nA second paragraph keeps the sample          translation substantial without using anyone's real personal details.",
    )
}

pub fn me() -> User {
    // The sample account carries a place and a website so the profile's meta
    // row and the edit sheet's Location and Website fields have values. Both
    // are invented, with lengths close to a real pair, so the layout is still
    // exercised without putting anyone's details in the fixtures.
    // A neutral identity, so the rail and the edit sheet name the same fake
    // account and no real handle appears anywhere in the fixtures.
    let mut me = user("Sample Person", "sampleperson", false);
    me.birthday = Some(super::models::Birthday {
        month_day: Some((4, 2)),
        year: Some(1990),
        ..super::models::Birthday::default()
    });
    me.location = Some(String::from("Earth"));
    me.url = Some(String::from("https://example.com/abcdefghijklmnop"));
    me.url_display = Some(String::from("example.com/abcdefghijklm…"));
    me
}

/// One synthetic poll card for the fixture posts.
///
/// `counts` are the choice labels and their tallies; `selected` is the choice
/// this account voted for, and `final_results` stamps the card as closed.
fn synthetic_poll(
    name: &str,
    choices: usize,
    counts: &[(&str, i64)],
    selected: Option<usize>,
    final_results: bool,
    ends_at: &str,
) -> Poll {
    let mut entries: Vec<PollChoice> = counts
        .iter()
        .map(|(label, count)| PollChoice {
            label: (*label).to_owned(),
            count: *count,
        })
        .collect();
    entries.truncate(choices);
    entries.resize_with(choices, PollChoice::default);
    let votes = entries.iter().map(|choice| choice.count).sum();
    let index = counts.len();
    Poll {
        votes,
        ends_at: Some(ends_at.to_owned()),
        final_results,
        card_uri: format!("card://synthetic-poll-{index}"),
        card_name: name.to_owned(),
        selected,
        vote_path: String::from("passthrough/1"),
        choices: entries,
    }
}

/// The Unsent posts sheet's sample rows: one scheduled post for fixture mode.
pub fn sample_scheduled_posts() -> Vec<crate::data::ScheduledPost> {
    vec![crate::data::ScheduledPost {
        id: String::from("scheduled-1"),
        text: String::from("Scheduled: the sample post the timeline shows."),
        execute_at: 1_800_000_000,
        request: None,
    }]
}

#[cfg(test)]
mod tests {
    use super::{BOOKMARK_FOLDERS, bookmark_folder_index, bookmark_folder_of, bookmark_folders};

    #[test]
    fn saved_fixture_posts_split_across_the_folders() {
        // Three folders, and every fixture row (ids are "<sample>-<page>")
        // lands in exactly one of them, by its page number.
        assert_eq!(bookmark_folders().len(), BOOKMARK_FOLDERS.len());
        for (ix, (id, name)) in BOOKMARK_FOLDERS.iter().enumerate() {
            assert!(!id.is_empty() && !name.is_empty());
            assert_eq!(bookmark_folder_index(id), Some(ix));
        }
        for n in 0..12usize {
            assert_eq!(
                bookmark_folder_of(&format!("p1-{n}")),
                Some(n % BOOKMARK_FOLDERS.len()),
                "row {n} is in exactly one folder"
            );
        }
        assert_eq!(bookmark_folder_of("no-number"), None);
        assert_eq!(bookmark_folder_index("bookmark-folder-missing"), None);
    }
}
