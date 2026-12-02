//! The composer's rules: polls, scheduled sends and edits.
//!
//! x-web keeps these as pure checks inside its composer state (the bundle's
//! `pollValid`, the schedule dialog's two refusals and `edit_control`), so the
//! editors in `shell` and the writes in `service` call the same functions
//! rather than repeating the limits.

use crate::data::models::Place;

/// The fewest choices a poll may carry (x-web's createPoll asserts 2..=4).
pub const POLL_MIN_CHOICES: usize = 2;
/// The most choices a poll may carry.
pub const POLL_MAX_CHOICES: usize = 4;
/// x-web's per-choice budget (`maxLength` 25 on each poll field).
pub const POLL_CHOICE_MAX_CHARS: usize = 25;
/// X's shortest poll window: 5 minutes.
pub const POLL_MIN_MINUTES: u32 = 5;
/// X's longest poll window: 7 days.
pub const POLL_MAX_MINUTES: u32 = 7 * 24 * 60;

/// x-web's refusal for a scheduled time in the past.
pub const SCHEDULE_PAST: &str = "You can't schedule a post to send in the past.";
/// x-web's refusal for a scheduled time beyond its 18-month window.
pub const SCHEDULE_TOO_FAR: &str = "You can't schedule a post more than 18 months in the future.";
/// x-web's refusal when a poll and media are attached together.
pub const ATTACHMENT_CONFLICT: &str = "You can only have 1 type of attachment";

/// How far ahead a scheduled post may sit, in seconds: 548 days, which is
/// x-web's "18 months" rounded to whole days.
pub const SCHEDULE_MAX_AHEAD_SECS: i64 = 548 * 24 * 60 * 60;

/// The poll editor's state: the choices as typed and the three length fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollDraft {
    /// The choice fields in order (x-web always shows four, the last two
    /// optional).
    pub choices: Vec<String>,
    pub days: u32,
    pub hours: u32,
    pub minutes: u32,
}

impl PollDraft {
    /// x-web's opening state: two empty choices and a one-day window.
    pub fn new() -> Self {
        Self {
            choices: vec![String::new(), String::new()],
            days: 1,
            hours: 0,
            minutes: 0,
        }
    }

    /// The choices that hold text, trimmed, in the order they were typed.
    pub fn filled(&self) -> Vec<String> {
        self.choices
            .iter()
            .map(|choice| choice.trim().to_owned())
            .filter(|choice| !choice.is_empty())
            .collect()
    }

    /// The window in minutes; a choice of zero days/hours/minutes is 5, the
    /// shortest poll x-web will send.
    pub fn duration_minutes(&self) -> u32 {
        let total = self
            .days
            .saturating_mul(24 * 60)
            .saturating_add(self.hours.saturating_mul(60))
            .saturating_add(self.minutes);
        total.clamp(POLL_MIN_MINUTES, POLL_MAX_MINUTES)
    }

    /// Whether x-web would enable Post with this poll: 2-4 filled choices,
    /// each at most 25 characters, and a window inside 5 minutes-7 days.
    pub fn is_valid(&self) -> bool {
        let choices = self.filled();
        let count = choices.len();
        (POLL_MIN_CHOICES..=POLL_MAX_CHOICES).contains(&count)
            && choices
                .iter()
                .all(|choice| choice.chars().count() <= POLL_CHOICE_MAX_CHARS)
    }

    /// Whether the editor may add another choice.
    pub fn can_add_choice(&self) -> bool {
        self.choices.len() < POLL_MAX_CHOICES
    }
}

impl Default for PollDraft {
    fn default() -> Self {
        Self::new()
    }
}

/// Everything the open composer sends that plain text does not carry.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ComposeDraft {
    pub text: String,
    pub reply_to: Option<String>,
    pub quote_url: Option<String>,
    pub poll: Option<PollDraft>,
    /// Uploaded media to attach to the post.
    pub media_ids: Vec<String>,
    pub place: Option<Place>,
    /// The post an edit rewrites; `None` for a new post.
    pub edit_of: Option<String>,
}

impl ComposeDraft {
    /// A fresh reply carries its target as metadata, not as text in the editor.
    pub fn reply(post_id: &str) -> Self {
        Self {
            reply_to: Some(post_id.to_owned()),
            ..Self::default()
        }
    }

    /// A new post holding `text`.
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            ..Self::default()
        }
    }

    /// Whether the composer has nothing X would take: a quote may stand alone,
    /// and so may a poll or media, but a plain post needs text.
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
            && self.quote_url.is_none()
            && self.poll.is_none()
            && self.media_ids.is_empty()
    }

    /// Whether this draft can be sent now, including attachment readiness.
    pub fn can_publish(&self, media_ready: bool) -> bool {
        self.can_publish_with_length(media_ready, super::post_length::weighted_length(&self.text))
    }

    /// Reuses the count when the caller also paints the post counter.
    pub(crate) fn can_publish_with_length(&self, media_ready: bool, length: usize) -> bool {
        media_ready
            && !self.is_empty()
            && length <= super::post_length::MAX_POST_CHARS
            && self.poll.as_ref().is_none_or(|poll| {
                self.quote_url.is_none() && self.edit_of.is_none() && poll.is_valid()
            })
            && !poll_media_conflict(self.poll.is_some(), !self.media_ids.is_empty())
    }

    /// The poll's window in minutes, when a valid poll is attached.
    pub fn poll_minutes(&self) -> Option<u32> {
        self.poll
            .as_ref()
            .filter(|poll| poll.is_valid())
            .map(PollDraft::duration_minutes)
    }

    /// The poll's choices, when a valid poll is attached.
    pub fn poll_choices(&self) -> Option<Vec<String>> {
        self.poll
            .as_ref()
            .filter(|poll| poll.is_valid())
            .map(PollDraft::filled)
    }
}

/// Polls and media exclude one another, even before media finishes uploading
/// or the poll choices are filled.
pub fn poll_media_conflict(has_poll: bool, has_media: bool) -> bool {
    has_poll && has_media
}

/// The refusal a scheduled instant earns, if any.
///
/// `execute_at` and `now` are epoch seconds: a time at or before `now` is in
/// the past, and anything past `SCHEDULE_MAX_AHEAD_SECS` is between 18 months
/// and the year X would otherwise accept.
pub fn schedule_problem(execute_at: i64, now: i64) -> Option<&'static str> {
    if execute_at <= now {
        return Some(SCHEDULE_PAST);
    }
    if execute_at - now > SCHEDULE_MAX_AHEAD_SECS {
        return Some(SCHEDULE_TOO_FAR);
    }
    None
}

/// Whether this version could still be edited, before account checks.
pub fn edit_open(post: &super::Post, now_msecs: u64) -> bool {
    !post.stale_edit
        && post.edit_eligible
        && post.edits_remaining > 0
        && now_msecs < post.editable_until_msecs
}

/// Whether this Premium viewer may edit this version now.
pub fn may_edit(post: &super::Post, viewer_id: &str, premium: bool, now_msecs: u64) -> bool {
    premium && !viewer_id.is_empty() && post.author.id == viewer_id && edit_open(post, now_msecs)
}

/// Milliseconds since the Unix epoch, the unit `edit_control` uses.
pub fn now_msecs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Seconds since the Unix epoch.
pub fn now_secs() -> i64 {
    (now_msecs() / 1000).cast_signed()
}

#[cfg(test)]
mod tests {
    use super::{
        ComposeDraft, POLL_MAX_MINUTES, PollDraft, SCHEDULE_MAX_AHEAD_SECS, SCHEDULE_PAST,
        SCHEDULE_TOO_FAR, edit_open, poll_media_conflict, schedule_problem,
    };

    fn poll(choices: &[&str]) -> PollDraft {
        PollDraft {
            choices: choices.iter().map(|choice| (*choice).to_owned()).collect(),
            days: 1,
            hours: 0,
            minutes: 0,
        }
    }

    #[test]
    fn a_poll_needs_two_to_four_choices_of_twenty_five_characters() {
        assert!(!poll(&["one"]).is_valid(), "one choice is not a poll");
        assert!(poll(&["one", "two"]).is_valid());
        assert!(poll(&["one", "two", "three", "four"]).is_valid());
        assert!(!poll(&["", ""]).is_valid(), "blank choices do not count");
        let long = "x".repeat(26);
        assert!(
            !poll(&["ok", &long]).is_valid(),
            "26 characters is too long"
        );
        let exact = "x".repeat(25);
        assert!(poll(&["ok", &exact]).is_valid(), "25 characters fits");
    }

    #[test]
    fn the_fifth_choice_is_not_offered() {
        let full = poll(&["a", "b", "c", "d"]);
        assert!(!full.can_add_choice());
        assert!(PollDraft::new().can_add_choice());
    }

    #[test]
    fn the_poll_window_runs_from_five_minutes_to_seven_days() {
        let mut draft = poll(&["one", "two"]);
        assert_eq!(draft.duration_minutes(), 24 * 60, "x-web opens on one day");
        draft.days = 0;
        draft.hours = 0;
        draft.minutes = 0;
        assert_eq!(draft.duration_minutes(), 5, "zero length is the minimum");
        draft.days = 7;
        draft.hours = 23;
        draft.minutes = 59;
        assert_eq!(
            draft.duration_minutes(),
            POLL_MAX_MINUTES,
            "long inputs clamp to seven days"
        );
        draft.hours = 0;
        draft.minutes = 0;
        assert_eq!(draft.duration_minutes(), POLL_MAX_MINUTES);
        assert!(draft.is_valid());
    }

    #[test]
    fn a_quote_or_a_poll_makes_a_post_without_text_whole() {
        assert!(ComposeDraft::new("   ").is_empty());
        let mut quote = ComposeDraft::new("");
        quote.quote_url = Some(String::from("https://x.com/a/status/1"));
        assert!(!quote.is_empty());
        let mut with_poll = ComposeDraft::new("");
        with_poll.poll = Some(poll(&["one", "two"]));
        assert!(!with_poll.is_empty());
        assert_eq!(with_poll.poll_choices().map(|c| c.len()), Some(2));
    }

    #[test]
    fn a_poll_and_media_cannot_share_the_composer() {
        assert!(poll_media_conflict(true, true));
        assert!(!poll_media_conflict(true, false));
        assert!(!poll_media_conflict(false, true));
        assert!(!poll_media_conflict(false, false));

        let mut draft = ComposeDraft::new("");
        draft.media_ids.push(String::from("fixture-media"));
        assert!(draft.can_publish(true), "media can stand alone");
        assert!(!draft.can_publish(false), "pending media can't be sent");
        draft.poll = Some(poll(&["one", "two"]));
        assert!(!draft.can_publish(true), "a mixed draft can't be sent");
        draft.media_ids.clear();
        assert!(draft.can_publish(true), "a valid poll can stand alone");
        draft.poll = Some(poll(&["one"]));
        assert!(!draft.can_publish(true), "an unfinished poll can't be sent");
    }

    #[test]
    fn a_scheduled_time_has_to_be_ahead_and_within_eighteen_months() {
        let now = 1_800_000_000;
        assert_eq!(schedule_problem(now, now), Some(SCHEDULE_PAST));
        assert_eq!(schedule_problem(now - 60, now), Some(SCHEDULE_PAST));
        assert_eq!(schedule_problem(now + 600, now), None);
        assert_eq!(schedule_problem(now + SCHEDULE_MAX_AHEAD_SECS, now), None);
        assert_eq!(
            schedule_problem(now + SCHEDULE_MAX_AHEAD_SECS + 1, now),
            Some(SCHEDULE_TOO_FAR)
        );
    }

    #[test]
    fn the_edit_row_needs_the_flag_and_an_open_window() {
        use crate::data::{Post, User};
        let mut post = Post {
            author: User {
                id: "owner".into(),
                ..User::default()
            },
            edit_eligible: true,
            edits_remaining: 5,
            editable_until_msecs: 2000,
            ..Post::default()
        };
        let may_edit = super::may_edit;
        assert!(may_edit(&post, "owner", true, 1999));
        assert!(
            !may_edit(&post, "owner", true, 2000),
            "the exact deadline closes the window"
        );
        assert!(!may_edit(&post, "owner", false, 1000));
        assert!(!may_edit(&post, "someone-else", true, 1000));
        post.stale_edit = true;
        assert!(!edit_open(&post, 1000));
        post.stale_edit = false;
        post.edits_remaining = 0;
        assert!(!edit_open(&post, 1000));
        post.edits_remaining = 1;
        post.edit_eligible = false;
        assert!(!edit_open(&post, 1000));
    }
}
