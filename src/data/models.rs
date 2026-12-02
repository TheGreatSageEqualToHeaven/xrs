//! Domain models mirroring what the UI needs from X's GraphQL responses.

use serde::{Deserialize, Serialize};

/// Who may see one half of a birth date, in x-web's option order.
///
/// The labels are x-web's own (its i18n table): "Public", "Your followers",
/// "People you follow", "You follow each other", "Only you"; the wire values
/// are the lower-case names the payload carries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BirthdayVisibility {
    #[default]
    Public,
    Followers,
    Following,
    MutualFollow,
    OnlyYou,
}

impl BirthdayVisibility {
    /// Every option, in the order x-web lists them.
    pub const ALL: [Self; 5] = [
        Self::Public,
        Self::Followers,
        Self::Following,
        Self::MutualFollow,
        Self::OnlyYou,
    ];

    /// x-web's label for the option.
    pub fn label(self) -> &'static str {
        match self {
            Self::Public => "Public",
            Self::Followers => "Your followers",
            Self::Following => "People you follow",
            Self::MutualFollow => "You follow each other",
            Self::OnlyYou => "Only you",
        }
    }

    /// The value X's payload carries for the option.
    pub fn as_wire(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Followers => "followers",
            Self::Following => "following",
            Self::MutualFollow => "mutual_follow",
            Self::OnlyYou => "self",
        }
    }

    /// Reads one of the payload's values; anything unknown is Public, the
    /// payload's own default for a shared date.
    pub fn from_wire(value: &str) -> Self {
        match value.to_ascii_lowercase().as_str() {
            "followers" => Self::Followers,
            "following" => Self::Following,
            "mutual_follow" => Self::MutualFollow,
            "self" => Self::OnlyYou,
            _ => Self::Public,
        }
    }
}

/// x-web's "About this account" read: the account's public context.
#[derive(Debug, Clone, Default)]
pub struct AccountAbout {
    /// The account the screen names: its header row.
    pub user: User,
    /// The month and year the account was created ("March 2011").
    pub joined: Option<String>,
    /// The country X reports the account is based in.
    pub based_in: Option<String>,
    /// Whether X trusts that country; when false the page adds the note.
    pub based_in_accurate: bool,
    /// X's explainer article for the row.
    pub learn_more_url: Option<String>,
    /// When X verified the account ("March 2016"), blue or business.
    pub verified_since: Option<String>,
    /// Whether X checked the account's identity document.
    pub id_verified: bool,
    /// The organization the account is affiliated with, when it names one.
    pub affiliate: Option<String>,
    /// How the account connected to X ("Connected via ...").
    pub source: Option<String>,
}

/// An account's birth date, as X's payload splits it: the month and day carry
/// their own visibility, and so does the year.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Birthday {
    /// The month and day ("April 2"), when the account shares them.
    pub month_day: Option<(u8, u8)>,
    /// The year ("1990"), when the account shares it.
    pub year: Option<u16>,
    /// Who may see the month and day.
    pub visibility: BirthdayVisibility,
    /// Who may see the year.
    pub year_visibility: BirthdayVisibility,
}

/// A user account as needed by the UI. Extra GraphQL fields are ignored on deserialize.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors independent X account flags"
)]
pub struct User {
    pub id: String,
    pub name: String,
    pub screen_name: String,
    pub avatar_url: String,
    pub banner_url: Option<String>,
    pub bio: Option<String>,
    pub verified: bool,
    pub is_blue: bool,
    /// "Business" (gold), "Government" (grey) or None.
    pub verified_type: Option<String>,
    /// When the badge was granted, in milliseconds since the Unix epoch
    /// (`verification_info.verified_since_msec`). The affiliate shape ships a
    /// negative sentinel instead of a date, which reads as None.
    pub verified_since: Option<i64>,
    /// x-web's own sentence for the badge card
    /// (`verification_info.reason.description.text`, ending in "Learn more").
    pub verification_reason: Option<String>,
    /// The help page that sentence's "Learn more" opens.
    pub verification_learn_more: Option<String>,
    pub protected: bool,
    /// The account's role in the community whose people list it came from
    /// ("Admin", "Moderator" or "Member"); None elsewhere.
    pub community_role: Option<String>,
    /// The account was suspended: the payload answers with X's unavailable
    /// result, and the profile draws "Account suspended" instead of a 404.
    pub suspended: bool,
    pub location: Option<String>,
    pub url: Option<String>,
    /// The shortened form x-web prints for `url` (for example
    /// `github.com/SomeRepo`); the full URL stays in `url`.
    pub url_display: Option<String>,
    pub joined: Option<String>,
    pub posts_count: i64,
    /// How many posts the account highlighted, which is what makes x-web draw
    /// the profile's Highlights tab (0 hides it).
    pub highlights_count: i64,
    /// The post the account pinned to its profile, which the timeline shows
    /// first under a "Pinned" line.
    pub pinned_tweet_id: Option<String>,
    /// The badge image of the account's highlighted affiliation (a brand or
    /// business label), drawn after the verified check.
    pub affiliate_badge_url: Option<String>,
    /// Whether the account sells subscriptions, which makes x-web show a
    /// "Subscribe" pill beside Follow (an offering that is not hidden).
    pub subscriptions_enabled: bool,
    /// Whether the account has any subscriptions at all, which is what makes
    /// x-web draw its "Subs" tab (it stays even when the profile hides the
    /// Subscribe pill, as @elonmusk's does).
    pub has_subscriptions: bool,
    /// How many photos and videos the account posted, which the media tab's
    /// subtitle names.
    pub media_count: i64,
    /// The category a professional account lists first in its meta row
    /// ("Software Application"), from `professional.category`.
    pub professional_category: Option<String>,
    /// Whether x-web offers a "Translate bio" link for this account.
    pub translatable_bio: bool,
    /// How many affiliates a business account lists, which x-web prints as an
    /// "N Affiliates" count next to Following/Followers (0 when absent).
    pub affiliates_count: i64,
    /// The account's birth date as the payload carries it, whatever its
    /// visibility: the profile header prints it only when it is public (see
    /// `birthday_public`), while the edit sheet always shows the account its
    /// own date.
    pub birthday: Option<Birthday>,
    /// Whether the birth date's month and day are visible on the profile
    /// ("Public"); a date shared only with followers is not printed there.
    pub birthday_public: bool,
    /// The parody/commentary/fan label X prints under the account's name
    /// ("Fan", "Parody", "Commentary"), when the payload carries one.
    pub fan_label: Option<String>,
    pub following: bool,
    pub followed_by: bool,
    /// Whether the viewer has muted this account (the menu offers Unmute).
    pub muting: bool,
    /// Whether the viewer has blocked this account; the profile then draws
    /// x-web's "@handle is blocked" state instead of the timeline.
    pub blocking: bool,
    /// Whether this account has blocked the viewer, which X marks on the
    /// payload separately from the viewer's own block.
    pub blocked_by: bool,
    pub followers_count: i64,
    pub following_count: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaKind {
    #[default]
    Photo,
    Video,
    Gif,
}

/// X's crop hint for a photo: the part of the image it wants kept in frame,
/// in 0..1 coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FocusRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl FocusRect {
    /// Whether the rect describes a usable region of the image.
    pub fn is_usable(&self) -> bool {
        self.width > 0.0 && self.height > 0.0 && self.width <= 1.0 && self.height <= 1.0
    }

    /// The rect's centre, in 0..1 coordinates.
    pub fn centre(&self) -> (f32, f32) {
        (
            (self.x + self.width / 2.0).clamp(0.0, 1.0),
            (self.y + self.height / 2.0).clamp(0.0, 1.0),
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Media {
    pub kind: MediaKind,
    pub url: String,
    pub preview_url: Option<String>,
    pub alt_text: Option<String>,
    pub width: u32,
    pub height: u32,
    pub duration_ms: Option<u64>,
    pub variants: Vec<VideoVariant>,
    /// X's preferred crop, from `original_info.focus_rects`.
    pub focus: Option<FocusRect>,
    /// The account the media is attributed to, from the payload's
    /// `source_user_results` (x-web prints its name under the player).
    pub tag: Option<MediaTag>,
}

/// The account a media item is tagged with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaTag {
    pub name: String,
    pub screen_name: String,
}

/// A playable representation published for video or animated GIF media.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoVariant {
    pub url: String,
    pub content_type: String,
    pub bitrate: Option<u32>,
}

impl Media {
    /// Selects HLS for capable players, otherwise the highest-bitrate MP4.
    ///
    /// A variant is only offered when it is an https address on one of X's
    /// media hosts: the player is handed the URL as it is, so `file:`,
    /// `edl://` or a link to another site is dropped here.
    pub fn playable_url(&self) -> Option<&str> {
        self.variants
            .iter()
            .filter(|variant| media_url_allowed(&variant.url))
            .find(|variant| variant.content_type == "application/x-mpegURL")
            .or_else(|| {
                self.variants
                    .iter()
                    .filter(|variant| {
                        variant.content_type == "video/mp4" && media_url_allowed(&variant.url)
                    })
                    .max_by_key(|variant| variant.bitrate.unwrap_or_default())
            })
            .map(|variant| variant.url.as_str())
            .or_else(|| {
                (!self.url.is_empty()
                    && self.kind != MediaKind::Photo
                    && media_url_allowed(&self.url))
                .then_some(self.url.as_str())
            })
    }
}

/// Whether `url` is an address X serves media from: https on `*.twimg.com` or
/// `*.pscp.tv`.
///
/// Images, GIFs and video variants all arrive as URLs from a payload, and a
/// player or image loader opens whatever it is given, so every one of them is
/// checked against this before it is used.
pub fn media_url_allowed(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty()
        || url
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || ch == '\\')
    {
        return false;
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return false;
    }
    let host = authority.split(':').next().unwrap_or_default();
    is_x_media_host(host)
}

/// The URL to hand an image loader for a picture a payload supplied, or
/// `None` when it is not one X serves.
///
/// Avatars, banners, card images, list banners, logos and community pictures
/// all arrive as URLs from a payload, and GPUI's image loader reads whatever it
/// is given, so every one is checked with this and dropped when it is not
/// https on an X media host.
pub fn image_url_allowed(url: &str) -> Option<&str> {
    media_url_allowed(url).then_some(url)
}

/// Whether `host` is one of X's media hosts, in any spelling of its case.
fn is_x_media_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    matches!(host.as_str(), "twimg.com" | "pscp.tv")
        || host.ends_with(".twimg.com")
        || host.ends_with(".pscp.tv")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PostMetrics {
    pub replies: i64,
    pub reposts: i64,
    pub likes: i64,
    pub views: i64,
    pub bookmarks: i64,
    pub quotes: i64,
}

/// Who can reply to a post, in x-web's terms.
///
/// The sheet's labels are x-web's composer options; `wire_mode` is the
/// `mode` value its `ConversationControlChange` mutation sends (Everyone has
/// none: x-web reverts with `ConversationControlDelete`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplyAudience {
    /// Anyone on X.
    #[default]
    Everyone,
    /// Only accounts the author follows (x-web's "Accounts you follow").
    AccountsYouFollow,
    /// Only verified accounts.
    Verified,
    /// Only accounts the author mentions.
    Mentioned,
}

impl ReplyAudience {
    /// Every choice, in the sheet's order.
    pub const ALL: [Self; 4] = [
        Self::Everyone,
        Self::AccountsYouFollow,
        Self::Verified,
        Self::Mentioned,
    ];

    /// The mode string `ConversationControlChange` takes, or `None` for
    /// Everyone (which uses `ConversationControlDelete`).
    pub fn wire_mode(self) -> Option<&'static str> {
        match self {
            Self::Everyone => None,
            Self::AccountsYouFollow => Some("MyNetwork"),
            Self::Verified => Some("Verified"),
            Self::Mentioned => Some("ByInvitation"),
        }
    }

    /// The sheet's bold label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Everyone => "Everyone",
            Self::AccountsYouFollow => "Accounts you follow",
            Self::Verified => "Verified accounts",
            Self::Mentioned => "Only accounts you mention",
        }
    }

    /// The sentence under the label.
    pub fn description(self) -> &'static str {
        match self {
            Self::Everyone => "Anyone on X can reply",
            Self::AccountsYouFollow => "Only accounts you follow can reply",
            Self::Verified => "Only verified accounts can reply",
            Self::Mentioned => "Only accounts you mention can reply",
        }
    }
}

/// The timeline feedback a post can be given ("Not interested in this post").
///
/// X attaches a per-entry `feedbackInfo.feedbackKeys` list that points at the
/// page's `responseObjects.feedbackActions`; the matching action carries the
/// prompt, confirmation and the `/2/timeline/feedback.json` write.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PostFeedback {
    /// The action's key, as the entry listed it.
    pub key: String,
    /// The menu label x-web prints ("Not interested in this post").
    pub prompt: String,
    /// `feedback_type` the write sends (`DontLike`).
    pub feedback_type: String,
    /// The endpoint the action named, query string included.
    pub url: String,
    /// The sentence x-web shows after the write.
    pub confirmation: String,
    /// The entry's `feedbackMetadata` blob, when it carried one; x-web sends it
    /// as `feedback_metadata` between the type and `undo`.
    pub metadata: Option<String>,
    /// Whether x-web's toast offers Undo for this action (`hasUndoAction`);
    /// the undo repeats the same write with `undo=true`.
    pub has_undo_action: bool,
}

/// One post's translation, as x-web's Grok translation block carries it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PostTranslation {
    /// The translated body.
    pub text: String,
    /// ISO code of the language the post was written in (`ja`).
    pub source_language: String,
    /// ISO code the translation is in (`en`).
    pub destination_language: String,
    /// Who produced it; x-web credits Grok.
    pub translator: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors independent X viewer-state flags"
)]
pub struct Post {
    pub id: String,
    pub author: User,
    pub text: String,
    pub created_at: String,
    pub metrics: PostMetrics,
    pub media: Vec<Media>,
    pub quoted: Option<Box<Post>>,
    pub reposted_by: Option<User>,
    pub replying_to: Option<String>,
    pub liked: bool,
    pub reposted: bool,
    pub bookmarked: bool,
    pub followed_by_author: bool,
    pub conversation_id: Option<String>,
    /// The public place X returned for this post, not the viewer’s position.
    pub place: Option<Place>,
    pub lang: Option<String>,
    /// x-web's "this post can be translated" flag; `None` when the payload
    /// omits it, in which case the language alone decides.
    pub translatable: Option<bool>,
    /// The post's "Not interested" feedback action, when the page named one.
    pub feedback: Option<PostFeedback>,
    /// The post's translation, when the payload carried one
    /// (`grok_translated_post_with_availability`). x-web shows it inline
    /// behind "Translate post".
    pub translation: Option<PostTranslation>,
    /// Set by the row store while the reader is looking at the translation
    /// instead of the original.
    #[serde(skip)]
    pub translated: bool,
    /// The tweet is flagged as possibly sensitive; its media is hidden behind
    /// a placeholder while the search setting "Hide sensitive content" is on.
    pub sensitive: bool,
    /// Social-context line shown above the post ("Pinned", "X liked", ...).
    pub social_context: Option<String>,
    /// The community the post was written in, when the timeline is a
    /// community timeline ("KAI MAFIA" above the row).
    pub community: Option<String>,
    /// That community's numeric id, so the context line can open it.
    pub community_id: Option<String>,
    pub is_pinned: bool,
    pub card: Option<LinkCard>,
    /// A poll card's ballot, when the post carries one.
    pub poll: Option<Poll>,
    /// The Community Note X attached to this post, when it has one.
    pub note: Option<CommunityNote>,
    /// x-web's "Who can reply" line, when the post restricted replies
    /// (`conversation_control` in the payload).
    pub reply_limit: Option<String>,
    /// Set when the payload answers with a tombstone, a withheld post or a
    /// deleted account: the label x-web prints instead of the post. A row
    /// draws it as x-web's unavailable cell, and a quoted post shows it in its
    /// card.
    pub unavailable: Option<String>,
    /// Set when the payload marks the post as edited (`edit_control`): x-web
    /// links its timestamp to the edit history and prints "Last edited".
    pub edited: bool,
    /// Set when this copy is not the newest version of an edited post: a row
    /// prints "There's a new version of this post" instead of the time link.
    pub stale_edit: bool,
    /// The newest version's id, for the edit-history link; None unless edited.
    pub latest_version: Option<String>,
    /// `edit_control.is_edit_eligible`: X says this post may still be edited.
    pub edit_eligible: bool,
    /// `edit_control.editable_until_msecs`: the end of the 60-minute edit
    /// window, in milliseconds since the epoch (0 when X sent none).
    pub editable_until_msecs: u64,
    /// `edit_control.edits_remaining`: edits left in the window.
    pub edits_remaining: u32,
    /// The original reply parent to keep when editing published text.
    pub edit_reply_to: Option<String>,
    /// Original attachment IDs to keep on an edit.
    pub edit_media_ids: Vec<String>,
    /// Original quote link, retained when editing.
    pub edit_attachment_url: Option<String>,
    /// Original card URI when X supplies it for reuse.
    pub edit_card_uri: Option<String>,
    /// Set by the row store when the reader asked for a long post's full text:
    /// a row draws its whole body instead of collapsing it.
    pub expanded: bool,
    /// Set while the pointer holds this post down: the row and its action
    /// pills paint x-web's pressed wash.
    pub pressed: bool,
    /// The action pill the pointer is holding down, when it is one of them.
    pub pressed_action: Option<String>,
    /// Position of this post inside an x-web conversation module (a
    /// `TimelineTimelineModule` entry whose `displayType` is `VerticalConversation`,
    /// the shape home and profile timelines group a thread into).
    ///
    /// A post outside a module is index 0 of a run of length 0, which is what
    /// rows use to decide whether to draw a thread rail.
    pub thread_index: usize,
    /// How many posts the module shows; 0 when the post stands alone.
    pub thread_len: usize,
    /// The module's trailing prompt ("Show more replies", "Show this
    /// thread"), carried by the run's last post.
    pub thread_more: Option<String>,
    /// The module cursor behind that prompt: paging it with the same timeline
    /// query answers with the conversation's remaining posts.
    pub thread_cursor: Option<String>,
    /// Whether x-web marked this post as a self-thread continuation
    /// (`tweetDisplayType` `SelfThread` inside a conversation module), which
    /// hides the "Replying to" line: the rail already says it continues a
    /// thread.
    pub self_thread: bool,
}

impl Post {
    /// Whether the conversation rail continues from the row above.
    pub fn thread_continues_above(&self) -> bool {
        self.thread_index > 0 && self.thread_len > 1
    }

    /// Whether the conversation rail continues into the row below.
    pub fn thread_continues_below(&self) -> bool {
        self.thread_len > self.thread_index.saturating_add(1)
    }

    /// Whether x-web would offer "Translate post" here: the post is in another
    /// language and the payload did not refuse translation.
    pub fn offers_translation(&self) -> bool {
        let foreign = self
            .lang
            .as_deref()
            .is_some_and(|lang| !lang.is_empty() && !lang.eq_ignore_ascii_case("en"));
        foreign && self.translatable != Some(false)
    }

    /// The prompt the module shows under its last post, when it has one.
    pub fn thread_prompt(&self) -> Option<&str> {
        if self.thread_continues_below() {
            return None;
        }
        self.thread_more.as_deref()
    }
}

impl PostTranslation {
    /// The source language's English name, for the credit line ("Japanese").
    pub fn language_name(&self) -> &str {
        language_name(&self.source_language)
    }
}

/// The English name of a language from its ISO code; unknown codes come back
/// as the code itself, uppercased.
fn language_name(code: &str) -> &str {
    match code.to_ascii_lowercase().as_str() {
        "ar" => "Arabic",
        "de" => "German",
        "en" => "English",
        "es" => "Spanish",
        "fr" => "French",
        "hi" => "Hindi",
        "id" => "Indonesian",
        "it" => "Italian",
        "ja" => "Japanese",
        "ko" => "Korean",
        "nl" => "Dutch",
        "pl" => "Polish",
        "pt" => "Portuguese",
        "ru" => "Russian",
        "th" => "Thai",
        "tr" => "Turkish",
        "uk" => "Ukrainian",
        "vi" => "Vietnamese",
        "zh" => "Chinese",
        _ => code,
    }
}

/// A Community Note that X attached to a post ("Readers added context").
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CommunityNote {
    /// The callout's heading, as x-web prints it above the note.
    pub title: String,
    /// The note itself.
    pub body: String,
    /// The note's rest id, which a rating names.
    pub id: String,
    /// The note's current rating state (`CurrentlyRatedHelpful`, ...).
    pub rating_status: Option<String>,
    /// The tags current raters picked, when the payload carries them.
    pub helpful_tags: Vec<String>,
    pub not_helpful_tags: Vec<String>,
    /// How many raters found it helpful, and how many did not.
    pub helpful_count: i64,
    pub not_helpful_count: i64,
    /// Whether X classifies the note as misleading, which is what adds the
    /// "Note not needed on this post" rating tag.
    pub misleading: bool,
}

/// How a reader rated one note, in x-web's three levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoteRatingLevel {
    Helpful,
    SomewhatHelpful,
    NotHelpful,
}

impl NoteRatingLevel {
    /// The wire value the mutation's `data_v2.helpfulness_level` carries.
    pub fn wire(self) -> &'static str {
        match self {
            Self::Helpful => "Helpful",
            Self::SomewhatHelpful => "SomewhatHelpful",
            Self::NotHelpful => "NotHelpful",
        }
    }

    /// The answer label x-web prints for the level (its string bundle).
    pub fn label(self) -> &'static str {
        match self {
            Self::Helpful => "Yes",
            Self::SomewhatHelpful => "Somewhat",
            Self::NotHelpful => "No",
        }
    }

    /// Every level, in x-web's button order.
    pub const ALL: [Self; 3] = [Self::Helpful, Self::SomewhatHelpful, Self::NotHelpful];
}

/// What a reader sent when they rated a note.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NoteRating {
    pub level: Option<NoteRatingLevel>,
    /// Reason tags for a "Not helpful" rating, from [`NoteTag`].
    pub tags: Vec<String>,
}

/// Where a reader stands with Community Notes: a contributor may rate, anyone
/// else sees x-web's invitation to join instead.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NoteContributor {
    /// X's enrollment status, e.g. `Approved`, `NeedsMoreRatings`, `None`.
    pub enrollment: String,
}

impl NoteContributor {
    /// Whether the reader may rate notes.
    pub fn can_rate(&self) -> bool {
        // x-web only offers the buttons to an enrolled contributor; the status
        // it sends for one is "Approved" (or a rating-tier status).
        matches!(self.enrollment.as_str(), "Approved" | "NeedsMoreRatings")
    }
}

/// Which of x-web's link-preview layouts a card uses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CardKind {
    /// `summary_large_image`: the cover image runs full width with the domain
    /// badged over its bottom-left corner.
    #[default]
    Large,
    /// `summary`: a 130px thumbnail beside the title and domain.
    Small,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LinkCard {
    /// The payload's card name (`summary_large_image`, `summary`, ...).
    pub name: String,
    /// The layout the name selects.
    pub kind: CardKind,
    pub url: String,
    pub domain: String,
    pub title: String,
    pub description: Option<String>,
    pub image_url: Option<String>,
    /// The card image's width / height, when the payload reports it; x-web
    /// sizes a large card's cover from it (post.html sends 52.33% padding).
    pub image_aspect: Option<f32>,
}

/// One ballot in a post's poll.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PollChoice {
    pub label: String,
    pub count: i64,
}

/// A poll card (`poll2choice_text_only` and its three- and four-choice forms).
///
/// xrs shows polls read-only: the counts and the deadline come from the
/// payload, and casting a vote is out of scope.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Poll {
    pub choices: Vec<PollChoice>,
    /// Total votes, summed from the choices when the payload omits a count.
    pub votes: i64,
    /// ISO-8601 instant the poll closes.
    pub ends_at: Option<String>,
    /// Whether X reported the counts as final.
    pub final_results: bool,
    /// The card entity the vote posts against (`card_uri`), empty when the
    /// payload does not name one.
    pub card_uri: String,
    /// The choice this account already voted for, when the payload says so.
    pub selected: Option<usize>,
    /// The card's `name` (`poll2choice_text_only`), which the vote echoes as
    /// `response_card_name`.
    pub card_name: String,
    /// The card's `api` binding with its `capi://` scheme removed; the vote
    /// posts to `/v2/capi/<api>` (usually `passthrough/1`).
    pub vote_path: String,
}

impl Poll {
    /// Whether this account may cast a vote now: the poll has a card to post
    /// against, the counts are not final and no choice is selected yet.
    pub fn can_vote(&self) -> bool {
        !self.final_results
            && self.selected.is_none()
            && !self.card_uri.is_empty()
            && !self.choices.is_empty()
    }

    /// The winning choice's index, used to tint that bar like x-web.
    pub fn leader(&self) -> Option<usize> {
        let top = self
            .choices
            .iter()
            .enumerate()
            .max_by_key(|(_, c)| c.count)?;
        (top.1.count > 0).then_some(top.0)
    }

    /// A choice's share of the votes, rounded to whole percent.
    pub fn percent(&self, count: i64) -> i64 {
        if self.votes <= 0 || count <= 0 {
            return 0;
        }
        // Round half up in integer arithmetic, so no float ever reaches a cast.
        (count.saturating_mul(200).saturating_add(self.votes)) / self.votes.saturating_mul(2)
    }
}

/// What a conversation footer's prompt offers, as far as the payload says.
///
/// x-web draws one footer cell under the reply list. Its usual words are
/// "Show more replies"; the same cell also carries "Show probable spam" and
/// "Show hidden replies" when X names those treatments, and the words are
/// what tell the kinds apart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptKind {
    /// The ordinary continuation of the reply list.
    #[default]
    More,
    /// The prompt X words "Show probable spam".
    Spam,
    /// The prompt X words "Show hidden replies".
    Hidden,
}

/// The conversation footer's prompt: the words to print and the cursor the
/// row pages.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PagePrompt {
    /// Which continuation the label names.
    pub kind: PromptKind,
    /// The words x-web prints in the footer cell.
    pub label: String,
    /// The cursor the click pages, when X sent one.
    pub cursor: Option<String>,
}

/// One page of a cursor-based timeline.
///
/// A page carries the one kind of item its timeline returns: posts for every
/// post feed, notifications for the inbox, and accounts or lists for the
/// People and Lists tabs of search. The unused vectors stay empty.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TimelinePage {
    pub posts: Vec<Post>,
    /// Notification items for the notifications feed; empty for other timelines.
    pub notifications: Vec<NotificationItem>,
    /// Accounts of a People search page; empty for other timelines.
    pub users: Vec<User>,
    /// Lists of a Lists search page; empty for other timelines.
    pub lists: Vec<List>,
    pub cursor_top: Option<String>,
    pub cursor_bottom: Option<String>,
    /// The conversation footer's prompt, when the payload names one; without
    /// it the post page draws its generic "Show more replies" row.
    pub prompt: Option<PagePrompt>,
    /// The search relevance question, when the Top timeline carries one.
    /// x-web serves it as its own entry (`relevanceprompt-0`), so a page
    /// without one draws no question at all.
    pub relevance: Option<RelevancePrompt>,
    /// How many posts the page lists before that question.
    pub relevance_after: usize,
}

/// The "Is this post relevant to your search?" prompt of a Top search page.
///
/// x-web's entry is a `TimelinePrompt` whose content names the question, the
/// two chip labels, the sentence the toast shows and one `/2/timeline/
/// feedback.json` endpoint per answer (the feedback type rides in its query).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RelevancePrompt {
    /// The question the row prints.
    pub title: String,
    /// The sentence the toast shows after an answer.
    pub confirmation: String,
    /// The "No" chip's label.
    pub no_text: String,
    /// The "Yes" chip's label.
    pub yes_text: String,
    /// The feedback write the "No" chip runs.
    pub no_endpoint: String,
    /// The feedback write the "Yes" chip runs.
    pub yes_endpoint: String,
}

/// The unread counts X reports for the app's notification icons.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BadgeCounts {
    /// Unread notifications.
    pub notifications: i64,
    /// Unread direct messages.
    pub dms: i64,
}

/// One bookmark folder, as the saved-posts strip and its timeline name it.
///
/// x-web turns the saved-posts page into a folder strip when the account
/// has folders ("All Bookmarks" first, then the folders); the Android client
/// pages each folder through `ListSubscribersTimelineQuery`'s sibling
/// `BookmarkFolderTimeline`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BookmarkFolder {
    pub id: String,
    pub name: String,
}

/// One X List, as the lists page and the Lists tab of search draw it.
///
/// The management page fills the banner, the face row, the two ready-to-print
/// contexts and the viewer flags; a Lists search entry fills the owner and the
/// mode instead, so either page leaves the other page's fields empty.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct List {
    pub id: String,
    pub name: String,
    pub description: String,
    pub member_count: i64,
    pub subscriber_count: i64,
    /// The list's banner image, used as its 48px thumbnail.
    pub thumbnail_url: Option<String>,
    /// The account that owns the list.
    pub owner: User,
    /// Member avatar URLs for the face row, as X sends them.
    pub faces: Vec<String>,
    /// X's ready-to-print member sentence ("55 members").
    pub members_context: String,
    /// X's ready-to-print follower sentence ("1.7K followers including @x").
    pub followers_context: String,
    /// Whether the viewer follows the list.
    pub following: bool,
    /// Whether the viewer pinned the list to their profile.
    pub pinned: bool,
    /// Whether the list is private (its `mode`), which a search row marks with
    /// a lock.
    pub is_private: bool,
}

/// One X Community as its timeline header draws it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Community {
    pub id: String,
    pub name: String,
    pub description: String,
    pub member_count: i64,
    /// The wide banner drawn above the title, when the community has one.
    pub banner_url: Option<String>,
    /// The community's avatar image.
    pub avatar_url: Option<String>,
    /// Member avatars X lists for the face row.
    pub faces: Vec<String>,
    /// X's ready-to-print member sentence ("2.1K members").
    pub members_context: String,
    /// The viewer's role in the community, when the payload names one.
    pub role: Option<String>,
    /// Whether the viewer belongs to the community. The payload names the
    /// viewer's role (`Member`, `NonMember`, `Admin`), so membership is
    /// anything but the non-member role; an explicit field wins when sent.
    pub is_member: bool,
    /// Whether the viewer has asked to join and is waiting for moderators;
    /// x-web's pill reads "Pending" until the request is answered.
    pub join_requested: bool,
    /// The community's topic chip ("Celebrities").
    pub topic: Option<String>,
    /// How many accounts moderate the community.
    pub moderator_count: i64,
    /// When the community was created, as "March 2023"; the About tab's line.
    pub created_at: Option<String>,
    /// The creator's handle, printed after "Created … by" on the About tab.
    pub creator: Option<String>,
    /// X's join policy (`Open`, `RestrictedJoinRequestsRequireModeratorApproval`,
    /// ...), which decides whether the header says "Join" or "Ask to join".
    pub join_policy: Option<String>,
    /// The community's posted rules, in payload order.
    pub rules: Vec<CommunityRule>,
}

/// One rule a community posts for its members.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CommunityRule {
    pub name: String,
    pub description: String,
}

/// One community's About tab (the `CommunityAboutTimeline` read): the
/// moderator and member lists x-web shows under the community's own details.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CommunityAbout {
    pub moderators: Vec<User>,
    pub members: Vec<User>,
}

impl CommunityAbout {
    /// Whether the timeline carried neither list.
    pub fn is_empty(&self) -> bool {
        self.moderators.is_empty() && self.members.is_empty()
    }
}

/// The lists management page: what the viewer has, what they pinned and what
/// X suggests discovering.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ListsOverview {
    pub pinned: Vec<List>,
    pub suggested: Vec<List>,
    pub yours: Vec<List>,
}

/// One of the viewer's Lists in the add/remove picker, with whether the
/// profile the sheet was opened for is already a member.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ListChoice {
    pub list: List,
    pub is_member: bool,
}

impl ListsOverview {
    /// Whether any section has a list to draw.
    pub fn is_empty(&self) -> bool {
        self.pinned.is_empty() && self.suggested.is_empty() && self.yours.is_empty()
    }
}

/// The two people lists a community's About tab links to ("Show more" under
/// Moderators and Members).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CommunityPeopleTab {
    /// The accounts that moderate the community.
    Moderators,
    /// Everyone who has joined the community.
    #[default]
    Members,
}

impl CommunityPeopleTab {
    /// Both tabs, in x-web's page order (All first, then Moderators).
    pub const ALL: [Self; 2] = [Self::Members, Self::Moderators];

    /// The tab label x-web prints.
    pub fn label(self) -> &'static str {
        match self {
            Self::Moderators => "Moderators",
            // x-web labels the members tab "All" on its people page.
            Self::Members => "All",
        }
    }

    /// The page's URL segment under the community (`/moderators`, `/members`).
    pub fn path(self) -> &'static str {
        match self {
            Self::Moderators => "moderators",
            Self::Members => "members",
        }
    }
}

/// The connection lists a profile links to, in x-web's tab order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ConnectionsTab {
    /// The profile's verified followers (blue and business accounts).
    VerifiedFollowers,
    /// The viewer's mutual connections: accounts they follow that also follow
    /// this profile (x-web's "Followers you know").
    FollowersYouKnow,
    /// Everyone who follows the profile.
    #[default]
    Followers,
    /// Everyone the profile follows.
    Following,
}

impl ConnectionsTab {
    /// Every tab this client can route to, in x-web's order (its Affiliates
    /// tab has no list operation this client can read).
    pub const ALL: [Self; 4] = [
        Self::VerifiedFollowers,
        Self::FollowersYouKnow,
        Self::Followers,
        Self::Following,
    ];

    /// The tabs the strip actually draws.
    ///
    /// x-web serves the `/<handle>/followers_you_follow` route but its live
    /// pages with no mutual follows (the viewer's own followers and `@NASA`'s,
    /// captured 2026-11-30 in `ref/dom/r24-followers.html` and
    /// `r24-verified.html`). x-web puts the fourth tab in front of "Followers"
    /// when the viewer follows someone who follows the account (a fresh capture
    /// of `x.com/godotengine/followers`), so the connections page builds its
    /// strip from the `FollowersYouKnow` answer; this constant is the base.
    pub const STRIP: [Self; 3] = [Self::VerifiedFollowers, Self::Followers, Self::Following];

    /// Where this tab sits in the drawn strip, if it is drawn there.
    pub fn strip_index(self) -> Option<usize> {
        Self::STRIP.iter().position(|entry| *entry == self)
    }

    /// The tab label x-web prints.
    pub fn label(self) -> &'static str {
        match self {
            Self::VerifiedFollowers => "Verified Followers",
            Self::FollowersYouKnow => "Followers you know",
            Self::Followers => "Followers",
            Self::Following => "Following",
        }
    }

    /// The tab's URL segment (`/<handle>/<path>`).
    pub fn path(self) -> &'static str {
        match self {
            Self::VerifiedFollowers => "verified_followers",
            // x-web's own URL segment (/NASA/followers_you_follow); the tab
            // label is still "Followers you know".
            Self::FollowersYouKnow => "followers_you_follow",
            Self::Followers => "followers",
            Self::Following => "following",
        }
    }

    /// The tab a URL segment names, if any.
    ///
    /// `followers_you_know` is accepted as an alias: it was this client's own
    /// spelling before it followed x-web's `/followers_you_follow`, and the
    /// screenshot scripts still pass it.
    pub fn from_path(path: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|tab| tab.path() == path)
            .or_else(|| (path == "followers_you_know").then_some(Self::FollowersYouKnow))
    }
}
/// One trend row: the name, the line above it and its position in the list
/// when X ranks the list (the Explore tabs do, the "For You" tab does not).
/// One feedback choice X attaches to a trend row, which is what the row's ⋯
/// menu offers. The page's payload names the prompt, the confirmation and the
/// endpoint the choice posts to; the trend carries the keys that point here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrendFeedback {
    /// X's id for the choice; a trend row's `feedbackKeys` point at these.
    pub key: String,
    /// The menu label x-web prints, e.g. "Not interested in this".
    pub prompt: String,
    /// The sentence x-web shows once the choice is recorded.
    pub confirmation: String,
    /// The write's `feedback_type` (`SeeFewer` for both trend choices).
    pub feedback_type: String,
    /// The endpoint the write goes to, e.g.
    /// `/2/guide/insert_feedback/trend_not_interested_in_this_feedback_key.json`.
    pub endpoint: String,
}

/// The Explore settings sheet's state, as x-web's `guide/get_explore_settings`
/// answers it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the payload is five independent switches, one per row x-web draws"
)]
pub struct ExploreSettings {
    /// "Show content in this location": trends follow the device's place.
    pub use_current_location: bool,
    /// "Trends for you": themes are personalized from activity.
    pub use_personalized_trends: bool,
    pub use_fun_mode_stories: bool,
    pub is_stories_available: bool,
    /// X draws the personalization section only when the trends are unified.
    pub is_unified_trends: bool,
    /// The places picked last, empty while the location switch is on.
    pub places: Vec<ExplorePlace>,
}

impl Default for ExploreSettings {
    fn default() -> Self {
        Self {
            use_current_location: true,
            use_personalized_trends: true,
            use_fun_mode_stories: false,
            is_stories_available: false,
            is_unified_trends: false,
            places: Vec::new(),
        }
    }
}

/// One place the Explore location picker offers.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ExplorePlace {
    /// X's numeric id for the place, carried as a string; the write echoes it.
    pub place_id: String,
    pub name: String,
    /// The place's kind ("Country", "City", ...) when X sends one.
    pub location_type: Option<String>,
}

/// The account's two search safety switches, as the strato endpoint answers
/// them: x-web's "Hide sensitive content" and "Remove blocked and muted
/// accounts".
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchSettings {
    #[serde(rename = "optInFiltering")]
    pub opt_in_filtering: bool,
    #[serde(rename = "optInBlocking")]
    pub opt_in_blocking: bool,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            opt_in_filtering: true,
            opt_in_blocking: true,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Trend {
    pub name: String,
    /// X's own context line, e.g. "Politics · Trending" or "Trending in Germany".
    pub category: Option<String>,
    /// The number of posts X reports for the trend, when it sends one; the row
    /// prints it the way x-web does, "1,234 posts".
    pub post_count: Option<i64>,
    pub rank: usize,
    /// The query the row's deep link searches for, when it carried one. It
    /// differs from the name for trends X opens with an operator or a
    /// translated label.
    pub query: Option<String>,
    /// The feedback choices X attaches to this row (the ⋯ menu), resolved
    /// through the page's action table.
    pub feedback: Vec<TrendFeedback>,
    /// The opaque per-row blob the feedback write echoes back.
    pub feedback_metadata: Option<String>,
}

impl Trend {
    /// What opening this trend searches for: the link's own query, else its name.
    pub fn search_query(&self) -> &str {
        self.query.as_deref().unwrap_or(&self.name)
    }
}

/// The `product` variable a search timeline asks X for; one per search tab.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchProduct {
    #[default]
    Top,
    Latest,
    People,
    Media,
    Lists,
}

impl SearchProduct {
    /// The value X's `SearchTimeline` variables take for this product.
    pub fn wire(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Latest => "Latest",
            Self::People => "People",
            Self::Media => "Media",
            Self::Lists => "Lists",
        }
    }
}

/// A "Today's News" story: a trend with a facepile, a meta line and a
/// thumbnail, which the Explore page prints instead of a plain trend row.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NewsStory {
    /// The trend id from the row's deep link.
    pub id: String,
    pub title: String,
    /// X's meta line under the title, e.g. "5 hours ago · News · 15K posts".
    pub context: String,
    /// Facepile avatar URLs, in the order X stacks them.
    pub avatars: Vec<String>,
    pub thumbnail: Option<String>,
}

/// The tabs of the Explore page, in display order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExploreTab {
    /// The first tab, labelled "Explore"; a page of score cards, news and trends.
    #[default]
    ForYou,
    Trending,
    News,
    Sports,
    Entertainment,
}

impl ExploreTab {
    /// Every tab, in the order the tab bar shows them.
    pub const ALL: [Self; 5] = [
        Self::ForYou,
        Self::Trending,
        Self::News,
        Self::Sports,
        Self::Entertainment,
    ];

    /// The tab label x-web prints.
    pub fn label(self) -> &'static str {
        match self {
            Self::ForYou => "Explore",
            Self::Trending => "Trending",
            Self::News => "News",
            Self::Sports => "Sports",
            Self::Entertainment => "Entertainment",
        }
    }

    /// The tab id X uses in its payload and in `explore/tabs/<id>` URLs.
    pub fn id(self) -> &'static str {
        match self {
            Self::ForYou => "for_you",
            Self::Trending => "trending",
            Self::News => "news",
            Self::Sports => "sports",
            Self::Entertainment => "entertainment",
        }
    }
}

/// The hero card X prints at the top of the Trending tab.
///
/// X renders it from an opaque `TimelineFrame` payload; the Explore parser
/// recovers only its artwork and its labels.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TrendingBanner {
    pub title: String,
    pub subtitle: String,
    /// The button label ("Explore").
    pub action: String,
    pub image: String,
    /// X's in-app link for the card, e.g. "/global-trending/home".
    pub link: Option<String>,
}

/// One row of an Explore tab: a section heading, a news story, a trend, a
/// post or the Trending tab's hero card.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[expect(
    clippy::large_enum_variant,
    reason = "a page holds a few dozen rows, so the post variant's size is not worth a box"
)]
pub enum ExploreEntry {
    /// A section heading X prints above a module ("Today's News").
    Heading(String),
    Story(NewsStory),
    Trend(Trend),
    /// A "Posts for you" row: X continues the For You tab with posts once the
    /// trends run out, and both the module and the pages after it carry them.
    Post(Post),
    /// A "Who to follow" account row from the For You page's suggest module.
    User(User),
    /// The accent "Show more" row a module can end with (the account module
    /// links to X's people-discovery page).
    ShowMore {
        /// The label the footer prints ("Show more").
        label: String,
        /// The footer's deep link, when X named one (the Who-to-follow module
        /// points at <twitter://connect_people>; the stories and posts modules
        /// carry no footer at all).
        link: Option<String>,
    },
    Banner(TrendingBanner),
    /// The sports score carousel's cards. X sends them in an opaque Jetfuel
    /// payload, so a live page carries none and draws the module's shell; the
    /// fixture Sports tab fills them in to exercise the card layout.
    Scores(Vec<ScoreCard>),
    /// The hairline X draws between two cells of different kinds (after a
    /// module or the hero card, never between plain trend rows).
    Divider,
}

/// One card in Explore's Sports carousel: x-web's 168x120 score card.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ScoreCard {
    /// The event id used by x-web's `/i/events/<id>` destination.
    pub id: String,
    /// The header's left label: "Final", "Today", "Tomorrow" or a date.
    pub status: String,
    /// The kick-off time at the header's right, absent once a game has a score.
    pub time: Option<String>,
    /// The in-game clock shown opposite a live status.
    pub clock: Option<String>,
    /// The two team rows, in x-web's order.
    pub teams: Vec<ScoreTeam>,
}

/// One team row of a score card.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ScoreTeam {
    /// The three-letter abbreviation x-web prints ("MAN").
    pub name: String,
    /// The goals, present once the game has started.
    pub score: Option<i64>,
    /// The team's flag or crest.
    pub logo: Option<String>,
}

/// One page of an Explore tab.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ExploreTimeline {
    pub items: Vec<ExploreEntry>,
    /// The cursor that continues the tab, if X offered one.
    pub cursor_bottom: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotificationKind {
    #[default]
    Like,
    Repost,
    Reply,
    Follow,
    Mention,
    Quote,
    Other,
    /// A system row about a new sign-in ("New login to X from a new device").
    Login,
    /// A system row about account security.
    Security,
    /// A system row about an X Premium subscription.
    Premium,
    /// The bell row that announces new posts.
    NewPosts,
    /// Someone started a Space; the row links to the Space.
    Spaces,
    /// A post of yours reached a milestone X chose to announce.
    Milestone,
    /// Someone added you to one of their Lists; the row links to the List.
    ListAdded,
}

impl NotificationKind {
    /// Whether the row draws its actors' avatars. x-web's system rows carry no
    /// actors at all: only the kind glyph and the sentence.
    pub fn shows_actors(self) -> bool {
        !matches!(
            self,
            Self::Login | Self::Security | Self::Premium | Self::NewPosts
        )
    }

    /// Whether the row announces posts rather than actions on them.
    pub fn is_system(self) -> bool {
        !self.shows_actors()
    }
}

/// The "Liked" page behind a multi-post like notification: x-web keeps the
/// Urt endpoint (`/2/notifications/view/…json`) in the notification's link
/// and prints the endpoint options' title and subtitle above the posts.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationView {
    /// The endpoint path, fetched read-only when the page opens.
    pub url: String,
    /// x-web's page title (its `urtEndpointOptions.title`, "Liked").
    pub title: String,
    /// The line under the title ("by S'morereRune02"), when X sends one.
    pub subtitle: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationItem {
    pub id: String,
    pub kind: NotificationKind,
    pub actor: User,
    /// Further actors of an aggregated notification ("X and 2 others").
    pub others: Vec<User>,
    /// X's own sentence, e.g. "Ada and 2 others liked your post".
    pub message: Option<String>,
    /// The "Liked" page this notification opens, for a multi-post like.
    pub view: Option<NotificationView>,
    pub post: Option<Post>,
    /// The notification's own link (x-web's `notification_url`): what a row
    /// without a target post opens, e.g. the List it added you to or a Space.
    pub url: Option<String>,
    pub created_at: String,
    pub read: bool,
    /// X's entry position in the notification timeline. Marking the timeline
    /// read sends the newest one as `cursor`.
    pub sort_index: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DirectMessage {
    pub id: String,
    pub sender: User,
    pub text: String,
    /// X's message timestamp: an ISO-8601 instant for live messages, while
    /// fixture rows may carry a ready-to-print label.
    pub created_at: String,
    /// Whether the signed-in account sent it. The parser compares the sender
    /// id with the session's user id, so the UI never guesses from handles.
    pub mine: bool,
    /// Attachments in payload order: media the bubble draws, shared links, and
    /// kinds it only labels (a sticker).
    pub attachments: Vec<MessageAttachment>,
}

/// One attachment carried by a direct message.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageAttachment {
    /// The payload's own name for the attachment (a photo, video, card or
    /// sticker); it also labels kinds the bubble cannot draw.
    pub kind: String,
    /// The drawable photo, GIF or video, when the attachment carries one.
    pub media: Option<Media>,
    /// The shared link of a card attachment.
    pub card: Option<LinkCard>,
}

/// The search dropdown's payload: the accounts X suggests beside the topic
/// chips some answers carry (`search/typeahead.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Typeahead {
    pub users: Vec<User>,
    pub topics: Vec<String>,
}

impl MessageAttachment {
    /// The label a bubble or inbox row prints for the attachment, used when
    /// there is nothing to draw or no text beside it.
    pub fn label(&self) -> &'static str {
        match self.kind.as_str() {
            "photo" => "Photo",
            "video" | "animated_gif" => "Video",
            "card" => "Link",
            "sticker" => "Sticker",
            "audio" => "Audio",
            _ => "Attachment",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Conversation {
    pub id: String,
    /// The other participant of a one-to-one thread; for a group the name
    /// lists everyone else and the handle is empty.
    pub participant: User,
    /// Every participant except the signed-in account, in payload order; a
    /// group thread carries more than one, which the header lists by handle.
    pub participants: Vec<User>,
    /// Messages oldest first, the order the thread renders them in.
    pub messages: Vec<DirectMessage>,
    pub unread: bool,
    /// Whether X filed the conversation as a message request (the payload marks
    /// it untrusted), which x-web keeps behind the Requests tab instead of the
    /// inbox.
    pub request: bool,
    /// The conversation came from the encrypted `XChat` page; this client can
    /// list it but cannot decrypt its thread yet.
    pub xchat: bool,
    /// The newest message id the other participants have read, so the viewer's
    /// last message can print "Seen" under it.
    pub read_cursor: Option<String>,
}

/// One place the composer's location picker offers: a `geo/places` entry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    /// X's numeric id for the place, which the post's `geo` names.
    pub id: String,
    /// The short name ("London").
    pub name: String,
    /// The full name ("London, England"), which x-web prints under the name.
    pub full_name: String,
    /// The place's kind ("City", "Country", ...).
    pub kind: String,
    pub country: String,
    /// The search this place came from; the post's `geo` echoes it so X can
    /// check the attach belongs to a real search.
    pub geo_search_request_id: String,
}

/// One scheduled post, from `FetchScheduledTweets` (`viewer.scheduled_tweet_list`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ScheduledPost {
    /// The schedule's own id, which `DeleteScheduledTweet` names.
    pub id: String,
    /// The post's text, for the Unsent posts list.
    pub text: String,
    /// When X will publish it, as epoch seconds.
    pub execute_at: i64,
    /// X's reusable post body, when the list supplied enough data to edit it safely.
    pub(crate) request: Option<serde_json::Value>,
}

#[cfg(test)]
mod media_url_tests {
    use super::{Media, MediaKind, VideoVariant, image_url_allowed, media_url_allowed};

    #[test]
    fn only_x_media_hosts_are_opened_by_a_player() {
        for good in [
            "https://video.twimg.com/ext_tw_video/1/pu/vid/1280x720/a.mp4",
            "https://pbs.twimg.com/media/a.jpg",
            "https://video.pscp.tv/x.m3u8",
            "https://twimg.com/a.png",
        ] {
            assert!(media_url_allowed(good), "{good}");
        }
        for bad in [
            "file:///C:/Windows/System32/calc.exe",
            "edl://x",
            "ytdl://x",
            "http://video.twimg.com/a.mp4",
            "https://eviltwimg.com/a.mp4",
            "https://twimg.com.evil.example/a.mp4",
            "https://user@video.twimg.com/a.mp4",
            "https://video.twimg.com/a b.mp4",
            r"https://video.twimg.com\@evil.example/a.mp4",
            "",
        ] {
            assert!(!media_url_allowed(bad), "{bad}");
        }
    }

    #[test]
    fn a_payload_image_url_is_kept_only_on_xs_media_hosts() {
        for good in [
            "https://pbs.twimg.com/profile_images/1/a_400x400.jpg",
            "https://pbs.twimg.com/profile_banners/1/2/1500x500",
            "https://pbs.twimg.com/card_img/1/a.jpg",
            "https://pbs.twimg.com/media/ABC?format=jpg&name=small",
        ] {
            assert_eq!(image_url_allowed(good), Some(good));
        }
        for bad in [
            "http://pbs.twimg.com/media/a.jpg",
            "https://example.com/banner.jpg",
            "file:///C:/Users/x/banner.jpg",
            r"\\server\share\banner.jpg",
            "https://pbs.twimg.com.evil.example/a.jpg",
            "",
        ] {
            assert_eq!(image_url_allowed(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_playable_url_ignores_a_variant_off_x_media_hosts() {
        let media = Media {
            kind: MediaKind::Video,
            url: String::from("https://evil.example/video.mp4"),
            variants: vec![
                VideoVariant {
                    url: String::from("file:///C:/x.mp4"),
                    content_type: String::from("video/mp4"),
                    bitrate: Some(9_000_000),
                },
                VideoVariant {
                    url: String::from("https://video.twimg.com/a.mp4"),
                    content_type: String::from("video/mp4"),
                    bitrate: Some(1),
                },
            ],
            ..Media::default()
        };
        assert_eq!(media.playable_url(), Some("https://video.twimg.com/a.mp4"));
        let untrusted = Media {
            url: String::from("https://evil.example/video.mp4"),
            variants: Vec::new(),
            ..media
        };
        assert_eq!(untrusted.playable_url(), None);
    }
}

#[cfg(test)]
mod language_tests {
    use super::language_name;

    #[test]
    fn iso_codes_map_to_english_language_names() {
        assert_eq!(language_name("ja"), "Japanese");
        assert_eq!(language_name("ES"), "Spanish");
        assert_eq!(language_name("zh"), "Chinese");
        assert_eq!(language_name("qq"), "qq", "unknown codes stay as they are");
    }
}
