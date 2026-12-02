//! X-style number and timestamp formatting.
//!
//! Counts use X's compact form ("1.2K", "12.4K", "1.2M") and times use X's
//! relative labels ("now", "45s", "12m", "3h", "Nov 29", "Nov 29, 2025").
//! Timestamps parse X's `created_at` format ("Sun Nov 29 10:00:00 +0000 2026").
//!
//! All functions are pure and UTC-based so tests are deterministic; X renders
//! relative times in the viewer's timezone, which the pages layer can switch
//! to by converting before calling.

use chrono::{DateTime, Datelike, SecondsFormat, Timelike, Utc};

/// X's `created_at` wire format.
const CREATED_AT: &str = "%a %b %d %H:%M:%S %z %Y";

/// Parse X's `created_at` string into UTC, or `None` for other formats.
///
/// Direct messages carry an ISO-8601 instant (`2026-11-29T10:02:00.000Z`)
/// where timeline posts use X's named-month format, so both are accepted.
fn parse_created_at(created_at: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_str(created_at, CREATED_AT)
        .or_else(|_| DateTime::parse_from_rfc3339(created_at))
        .ok()
        .map(|date_time| date_time.with_timezone(&Utc))
}

/// Truncate a non-negative value to one decimal place over `div`, without
/// trailing ".0" ("1.2", "12.3", "1").
///
/// x-web's compact formatter asks Globalize to `round: "truncate"`, so a
/// count never rounds up into the next tenth ("1.29K" prints "1.2K", and
/// 9,999 prints "9.9K", not "10K").
fn one_decimal(value: u64, div: u64) -> String {
    // A count near u64::MAX would overflow the multiply; the cap keeps the
    // formatter from wrapping into a smaller number.
    let tenths = value.saturating_mul(10) / div;
    let (whole, frac) = (tenths / 10, tenths % 10);
    if frac == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{frac}")
    }
}

/// X's compact count form: "999", "1K", "1.2K", "12.3K", "999.9K", "1.2M".
///
/// One decimal place below a thousand-division unit, no trailing ".0", and
/// comma-free (X never groups compact counts). The fraction is truncated, not
/// rounded, exactly as x-web's `getTruncatedCount` formats when it is asked
/// for the truncated form (the action bar and the badges both do).
pub fn compact_count(count: i64) -> String {
    let value = count.unsigned_abs();
    let body = if value < 1_000 {
        value.to_string()
    } else if value < 1_000_000 {
        format!("{}K", one_decimal(value, 1_000))
    } else if value < 1_000_000_000 {
        format!("{}M", one_decimal(value, 1_000_000))
    } else {
        format!("{}B", one_decimal(value, 1_000_000_000))
    };
    if count < 0 { format!("-{body}") } else { body }
}

/// Round a non-negative value to one decimal place over `div`, without
/// trailing ".0". The profile header's counts round ("15,661" reads "15.7K"),
/// unlike the action bar's truncated compact form.
fn one_decimal_rounded(value: u64, div: u64) -> String {
    let tenths = value.saturating_mul(10).saturating_add(div / 2) / div;
    let (whole, frac) = (tenths / 10, tenths % 10);
    if frac == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{frac}")
    }
}

/// X's profile count form: comma-grouped below 10,000, compact above.
///
/// The web app's header counts and the sticky subtitle switch at ten
/// thousand ("9,999", "10K", "15.7K", "60.5M"), which is neither
/// `full_count` nor `compact_count` alone.
pub fn abbreviated_count(count: i64) -> String {
    let value = count.unsigned_abs();
    if value < 10_000 {
        return full_count(count);
    }
    let (unit, div) = if value < 1_000_000 {
        ("K", 1_000)
    } else if value < 1_000_000_000 {
        ("M", 1_000_000)
    } else {
        ("B", 1_000_000_000)
    };
    let body = format!("{}{unit}", one_decimal_rounded(value, div));
    if count < 0 { format!("-{body}") } else { body }
}

/// Full count with comma grouping ("1,234"), used in detail-page stat rows.
pub fn full_count(count: i64) -> String {
    let digits = count.unsigned_abs().to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    let first = digits.len() % 3;
    let mut rest = digits.as_str();
    match first {
        0 => {}
        n => {
            let (head, tail) = rest.split_at(n);
            grouped.push_str(head);
            rest = tail;
        }
    }
    while !rest.is_empty() {
        if !grouped.is_empty() {
            grouped.push(',');
        }
        let (head, tail) = rest.split_at(3);
        grouped.push_str(head);
        rest = tail;
    }
    if count < 0 {
        format!("-{grouped}")
    } else {
        grouped
    }
}

/// X's relative time label for `created_at` as of `now`: "now", "45s",
/// "12m", "3h" under 24 hours, "Nov 29" within the same year (UTC), and
/// "Nov 29, 2025" otherwise. Unparseable input is returned unchanged.
pub fn relative_time(created_at: &str, now: DateTime<Utc>) -> String {
    let Some(created) = parse_created_at(created_at) else {
        return created_at.to_owned();
    };
    let seconds = now.signed_duration_since(created).num_seconds();
    if seconds < 60 {
        if seconds < 1 {
            String::from("now")
        } else {
            format!("{seconds}s")
        }
    } else if seconds < 60 * 60 {
        format!("{}m", seconds / 60)
    } else if seconds < 24 * 60 * 60 {
        format!("{}h", seconds / 3_600)
    } else {
        date_label(created, now)
    }
}

/// The current relative label, for timeline rows.
pub fn relative_now(created_at: &str) -> String {
    relative_time(created_at, Utc::now())
}

/// "Nov 29" within the same year as `now`, "Nov 29, 2025" otherwise.
fn date_label(created: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let month = created.format("%b");
    if created.year() == now.year() {
        format!("{month} {}", created.day())
    } else {
        format!("{month} {}, {}", created.day(), created.year())
    }
}

/// The clock label X prints inside a direct-message bubble: the time for
/// today's messages, the date for older ones. Unparseable input is returned
/// unchanged.
pub fn message_time(created_at: &str) -> String {
    message_time_at(created_at, Utc::now())
}

/// `message_time` as of `now`, so tests stay deterministic.
fn message_time_at(created_at: &str, now: DateTime<Utc>) -> String {
    let Some(created) = parse_created_at(created_at) else {
        return created_at.to_owned();
    };
    if created.date_naive() == now.date_naive() {
        clock_time(created)
    } else {
        date_label(created, now)
    }
}

/// The label X prints above a day's first message: "Today", "Yesterday",
/// "Nov 27" within the year, or "Nov 27, 2025".
///
/// Chat rows may carry a ready-to-print time instead of an instant ("9:41"),
/// which has no day to separate; those come back empty and draw no label.
pub fn day_label(created_at: &str) -> String {
    day_label_at(created_at, Utc::now())
}

/// `day_label` as of `now`, so tests stay deterministic.
fn day_label_at(created_at: &str, now: DateTime<Utc>) -> String {
    let Some(created) = parse_created_at(created_at) else {
        return String::new();
    };
    let days = now.date_naive().signed_duration_since(created.date_naive());
    match days.num_days() {
        0 => String::from("Today"),
        1 => String::from("Yesterday"),
        _ => date_label(created, now),
    }
}
/// Whether `later` follows `earlier` by at most `minutes`.
///
/// Chat bubbles grouped into one run need this: two messages from the same
/// sender minutes apart share a timestamp. Timestamps that do not parse (a
/// fixture's ready-to-print label) count as close, so offline threads keep
/// grouping.
pub fn within_minutes(earlier: &str, later: &str, minutes: i64) -> bool {
    match (parse_created_at(earlier), parse_created_at(later)) {
        (Some(earlier), Some(later)) => {
            let gap = later.signed_duration_since(earlier).num_minutes();
            gap >= 0 && gap <= minutes
        }
        _ => true,
    }
}
/// The absolute detail-page timestamp: "10:00 AM · Nov 29, 2026".
///
/// 12-hour clock without a leading zero, month abbreviated, middle-dot
/// separator, comma before the year. Unparseable input is returned unchanged.
pub fn absolute_time(created_at: &str) -> String {
    let Some(created) = parse_created_at(created_at) else {
        return created_at.to_owned();
    };
    let month = created.format("%b");
    format!(
        "{} · {month} {}, {}",
        clock_time(created),
        created.day(),
        created.year()
    )
}

/// 12-hour clock label with no leading zero ("10:00 AM", "9:05 PM").
fn clock_time(created: DateTime<Utc>) -> String {
    let hour = created.hour();
    let am_pm = if hour < 12 { "AM" } else { "PM" };
    let hour12 = if hour.is_multiple_of(12) {
        12
    } else {
        hour % 12
    };
    format!("{hour12}:{:02} {am_pm}", created.minute())
}

/// The noun for a count: singular at one, plural otherwise ("Reply" /
/// "Replies", "Like" / "Likes"). X's detail page labels each stat with it.
pub fn noun(count: i64, singular: &str) -> String {
    if count == 1 {
        return singular.to_owned();
    }
    plural(singular)
}

/// The plural of an English noun used by X's stats row.
///
/// Only the two rules the labels need: a consonant + `y` ending becomes
/// `ies` ("Reply" / "Replies"), and a sibilant ending takes `es`
/// ("Box" / "Boxes"); everything else takes `s`.
fn plural(word: &str) -> String {
    let stem = word.trim_end();
    if let Some(base) = stem.strip_suffix('y') {
        let consonant = !matches!(base.chars().last(), Some('a' | 'e' | 'i' | 'o' | 'u'));
        if consonant {
            return format!("{base}ies");
        }
    }
    if stem.ends_with('s')
        || stem.ends_with('x')
        || stem.ends_with('z')
        || stem.ends_with("ch")
        || stem.ends_with("sh")
    {
        return format!("{stem}es");
    }
    format!("{stem}s")
}

/// A full stat label: "1,234 Reposts", "1 Like" (`full_count` plus its noun).
pub fn labeled_count(count: i64, singular: &str) -> String {
    format!("{} {}", full_count(count), noun(count, singular))
}

/// The focal post's date line, split into the parts x-web colours
/// separately: the date and time, then the compact view count and its noun.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailStamp {
    /// "10:00 AM · Nov 29, 2026", or the raw timestamp when it cannot be read.
    pub date: String,
    /// The compact count and its singular/plural noun ("1.2M", "Views").
    pub views: Option<(String, String)>,
}

/// The focal post's date line as x-web prints it: the absolute time, plus the
/// view count when the post reports views.
pub fn detail_stamp(created_at: &str, views: i64) -> DetailStamp {
    let date = absolute_time(created_at);
    let views = (parse_created_at(created_at).is_some() && views > 0)
        .then(|| (compact_count(views), noun(views, "View")));
    DetailStamp { date, views }
}

/// The focal post's date line as one string: "10:00 AM · Nov 29, 2026" plus,
/// when the post has views, " · 1.2M Views" in X's compact form.
///
/// Unparseable timestamps come back unchanged, without a views suffix.
pub fn detail_timestamp(created_at: &str, views: i64) -> String {
    let stamp = detail_stamp(created_at, views);
    match stamp.views {
        Some((count, noun)) => format!("{} · {count} {noun}", stamp.date),
        None => stamp.date,
    }
}

/// Whether an ISO-8601 instant is already behind us.
pub fn is_past(instant: &str) -> bool {
    parse_created_at(instant).is_some_and(|when| when <= Utc::now())
}

/// x-web's countdown for a poll: "2 hours left", "3 days left", "1 minute
/// left". An instant that cannot be read returns an empty label, which
/// callers drop.
pub fn time_left(ends_at: &str) -> String {
    let Some(ends) = parse_created_at(ends_at) else {
        return String::new();
    };
    let seconds = (ends - Utc::now()).num_seconds().max(0);
    let minutes = seconds / 60;
    let (value, unit) = if minutes < 60 {
        (minutes, "minute")
    } else if minutes < 60 * 24 {
        (minutes / 60, "hour")
    } else {
        (minutes / (60 * 24), "day")
    };
    format!("{value} {} left", plural_unit(unit, value))
}

/// The singular or plural unit of a countdown ("1 hour", "2 hours").
fn plural_unit(unit: &str, value: i64) -> String {
    if value == 1 {
        unit.to_owned()
    } else {
        format!("{unit}s")
    }
}

/// Media duration label ("0:30", "1:01"), floored seconds.
pub fn duration(duration_ms: u64) -> String {
    let total_seconds = duration_ms / 1_000;
    format!("{}:{:02}", total_seconds / 60, total_seconds % 60)
}

/// ISO-8601 label ("2026-11-29T10:00:00Z") for link-card and debug surfaces.
pub fn iso_time(created_at: &str) -> String {
    match parse_created_at(created_at) {
        Some(created) => created.to_rfc3339_opts(SecondsFormat::Secs, true),
        None => created_at.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_at_the_u64_limit_does_not_wrap() {
        // The tenths maths would overflow without saturating, printing a small
        // number for an enormous one.
        let huge = compact_count(i64::MAX);
        assert!(huge.ends_with('B'), "{huge}");
        assert!(huge.len() > 8, "a clamped count stays enormous: {huge}");
        assert!(one_decimal(u64::MAX, 1_000_000_000).len() > 8);
        assert!(one_decimal_rounded(u64::MAX, 1_000_000_000).len() > 8);
        assert_eq!(compact_count(-9_999), "-9.9K");
    }
    use chrono::TimeZone as _;

    fn created() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 29, 10, 0, 0).unwrap()
    }

    fn created_str() -> String {
        String::from("Sun Nov 29 10:00:00 +0000 2026")
    }

    #[test]
    fn compact_counts_match_x_form() {
        assert_eq!(compact_count(0), "0");
        assert_eq!(compact_count(999), "999");
        assert_eq!(compact_count(1_000), "1K");
        assert_eq!(compact_count(1_200), "1.2K");
        assert_eq!(compact_count(1_234), "1.2K");
        // x-web truncates: 1,250 is "1.2K", never "1.3K".
        assert_eq!(compact_count(1_250), "1.2K");
        assert_eq!(compact_count(1_299), "1.2K");
        assert_eq!(compact_count(9_999), "9.9K");
        assert_eq!(compact_count(10_000), "10K");
        assert_eq!(compact_count(12_345), "12.3K");
        assert_eq!(compact_count(999_999), "999.9K");
        assert_eq!(compact_count(1_000_001), "1M");
        assert_eq!(compact_count(1_250_000), "1.2M");
        assert_eq!(compact_count(12_345), "12.3K");
        assert_eq!(compact_count(124_000), "124K");
        assert_eq!(compact_count(1_000_000), "1M");
        assert_eq!(compact_count(12_400_000), "12.4M");
        assert_eq!(compact_count(1_200_000_000), "1.2B");
        assert_eq!(compact_count(-1_234), "-1.2K");
    }

    #[test]
    fn abbreviated_counts_switch_at_ten_thousand() {
        assert_eq!(abbreviated_count(0), "0");
        assert_eq!(abbreviated_count(4_028), "4,028");
        assert_eq!(abbreviated_count(9_999), "9,999");
        assert_eq!(abbreviated_count(10_000), "10K");
        assert_eq!(abbreviated_count(15_661), "15.7K");
        assert_eq!(abbreviated_count(148_837), "148.8K");
        assert_eq!(abbreviated_count(60_500_000), "60.5M");
    }

    #[test]
    fn full_counts_are_comma_grouped() {
        assert_eq!(full_count(0), "0");
        assert_eq!(full_count(999), "999");
        assert_eq!(full_count(1_234), "1,234");
        assert_eq!(full_count(12_345_678), "12,345,678");
        assert_eq!(full_count(-1_234), "-1,234");
    }

    #[test]
    fn relative_times_under_a_minute() {
        let created = created();
        assert_eq!(relative_time(&created_str(), created), "now");
        assert_eq!(
            relative_time(&created_str(), created + chrono::Duration::seconds(30)),
            "30s"
        );
        assert_eq!(
            relative_time(&created_str(), created + chrono::Duration::seconds(59)),
            "59s"
        );
    }

    #[test]
    fn relative_times_minutes_and_hours() {
        let created = created();
        assert_eq!(
            relative_time(&created_str(), created + chrono::Duration::minutes(1)),
            "1m"
        );
        assert_eq!(
            relative_time(&created_str(), created + chrono::Duration::minutes(42)),
            "42m"
        );
        assert_eq!(
            relative_time(&created_str(), created + chrono::Duration::hours(2)),
            "2h"
        );
        assert_eq!(
            relative_time(&created_str(), created + chrono::Duration::hours(23)),
            "23h"
        );
    }

    #[test]
    fn relative_times_switch_to_dates_after_a_day() {
        let created = created();
        assert_eq!(
            relative_time(&created_str(), created + chrono::Duration::hours(25)),
            "Nov 29"
        );
        let old = String::from("Sat Nov 29 10:00:00 +0000 2025");
        assert_eq!(relative_time(&old, created), "Nov 29, 2025");
    }

    /// Labels recorded from the live page's `<time>` elements.
    ///
    /// The pairs (instant, printed label) are the ones the dumps in
    /// `a captured x-web reference` carry, so the thresholds stay x-web's rather than
    /// an approximation of them.
    #[test]
    fn labels_match_the_ones_the_live_page_prints() {
        let now = Utc.with_ymd_and_hms(2026, 11, 30, 2, 49, 0).unwrap();
        let cases = [
            ("2026-11-30T02:03:47.000Z", "45m"),
            ("2026-11-29T23:25:40.000Z", "3h"),
            ("2026-11-29T17:03:35.000Z", "9h"),
            ("2026-11-26T19:18:47.000Z", "Nov 26"),
            ("2026-10-05T17:36:36.000Z", "Oct 5"),
            ("2026-03-17T14:38:32.000Z", "Mar 17"),
            ("2025-03-17T14:38:32.000Z", "Mar 17, 2025"),
        ];
        for (created, label) in cases {
            assert_eq!(relative_time(created, now), label, "{created}");
        }
    }

    /// post.html's focal row reads "8:01 AM · Nov 29, 2026 · 13.1K Views", with
    /// the count in the compact form and its own colour.
    #[test]
    fn the_focal_stamp_matches_the_live_page() {
        let stamp = detail_stamp("2026-11-29T08:01:57.000Z", 13_100);
        assert_eq!(stamp.date, "8:01 AM · Nov 29, 2026");
        assert_eq!(
            stamp.views,
            Some((String::from("13.1K"), String::from("Views")))
        );
    }

    #[test]
    fn relative_time_falls_back_to_the_raw_string() {
        assert_eq!(relative_time("garbage", created()), "garbage");
    }

    #[test]
    fn relative_time_accepts_direct_message_instants() {
        let created = created();
        assert_eq!(relative_time("2026-11-29T09:00:00.000Z", created), "1h");
        assert_eq!(relative_time("2026-11-29T10:00:00.000Z", created), "now");
    }

    #[test]
    fn message_times_show_the_clock_today_and_the_date_after() {
        let now = created();
        assert_eq!(message_time_at("2026-11-29T09:05:00.000Z", now), "9:05 AM");
        assert_eq!(message_time_at("2026-11-28T21:05:00.000Z", now), "Nov 28");
        assert_eq!(
            message_time_at("Fri Nov 28 21:05:00 +0000 2025", now),
            "Nov 28, 2025"
        );
        assert_eq!(message_time_at("9:41", now), "9:41");
    }

    #[test]
    fn messages_minutes_apart_stay_in_one_run() {
        let a = "2026-11-29T09:41:00.000Z";
        assert!(within_minutes(a, "2026-11-29T09:44:00.000Z", 5));
        assert!(!within_minutes(a, "2026-11-29T09:50:00.000Z", 5));
        assert!(!within_minutes("2026-11-29T09:50:00.000Z", a, 5));
        assert!(within_minutes("9:41", "9:42", 5), "labels stay grouped");
    }

    #[test]
    fn day_labels_name_today_yesterday_and_dates() {
        let now = created();
        let at = |stamp: &str| day_label_at(stamp, now);
        assert_eq!(at("2026-11-29T09:05:00.000Z"), "Today");
        assert_eq!(at("2026-11-28T21:05:00.000Z"), "Yesterday");
        assert_eq!(at("Fri Nov 27 10:00:00 +0000 2026"), "Nov 27");
        assert_eq!(at("Thu Nov 27 10:00:00 +0000 2025"), "Nov 27, 2025");
        assert_eq!(at("9:41"), "", "a ready-to-print time has no day");
    }

    #[test]
    fn absolute_times_use_a_12_hour_clock() {
        assert_eq!(absolute_time(&created_str()), "10:00 AM · Nov 29, 2026");
        assert_eq!(
            absolute_time("Sun Nov 29 00:05:00 +0000 2026"),
            "12:05 AM · Nov 29, 2026"
        );
        assert_eq!(
            absolute_time("Sun Nov 29 13:05:00 +0000 2026"),
            "1:05 PM · Nov 29, 2026"
        );
        assert_eq!(
            absolute_time("Mon Nov 09 09:05:00 +0000 2026"),
            "9:05 AM · Nov 9, 2026"
        );
    }

    #[test]
    fn stat_nouns_are_singular_at_one_and_plural_otherwise() {
        assert_eq!(noun(1, "Quote"), "Quote");
        assert_eq!(noun(2, "Quote"), "Quotes");
        assert_eq!(noun(1, "Like"), "Like");
        assert_eq!(noun(0, "Like"), "Likes");
        assert_eq!(noun(1, "Repost"), "Repost");
        assert_eq!(noun(9, "Repost"), "Reposts");
        assert_eq!(noun(1, "Bookmark"), "Bookmark");
        assert_eq!(noun(3, "Bookmark"), "Bookmarks");
        assert_eq!(noun(1, "Reply"), "Reply");
        assert_eq!(noun(2, "Reply"), "Replies");
        assert_eq!(noun(1, "View"), "View");
        assert_eq!(noun(12_300, "View"), "Views");
    }

    #[test]
    fn labeled_counts_pair_the_full_count_with_its_noun() {
        assert_eq!(labeled_count(1, "Quote"), "1 Quote");
        assert_eq!(labeled_count(1_234, "Repost"), "1,234 Reposts");
        assert_eq!(labeled_count(1, "Bookmark"), "1 Bookmark");
        assert_eq!(labeled_count(1, "Reply"), "1 Reply");
    }

    #[test]
    fn the_detail_date_line_appends_compact_views() {
        assert_eq!(
            detail_timestamp("Mon Nov 30 15:04:00 +0000 2026", 12_300),
            "3:04 PM · Nov 30, 2026 · 12.3K Views"
        );
        assert_eq!(
            detail_timestamp("Mon Nov 30 15:04:00 +0000 2026", 1),
            "3:04 PM · Nov 30, 2026 · 1 View"
        );
        assert_eq!(
            detail_timestamp("Mon Nov 30 15:04:00 +0000 2026", 0),
            "3:04 PM · Nov 30, 2026"
        );
        assert_eq!(
            detail_timestamp("garbage", 10),
            "garbage",
            "an unparseable stamp keeps its raw text"
        );
    }

    #[test]
    fn the_detail_stamp_splits_date_and_views() {
        let stamp = detail_stamp("Mon Nov 30 15:04:00 +0000 2026", 12_300);
        assert_eq!(stamp.date, "3:04 PM · Nov 30, 2026");
        assert_eq!(
            stamp.views,
            Some((String::from("12.3K"), String::from("Views")))
        );
        let quiet = detail_stamp("Mon Nov 30 15:04:00 +0000 2026", 0);
        assert_eq!(quiet.views, None, "no view count for a zero-view post");
    }

    #[test]
    fn durations_floor_seconds() {
        assert_eq!(duration(30_000), "0:30");
        assert_eq!(duration(61_000), "1:01");
        assert_eq!(duration(7_500), "0:07");
        assert_eq!(duration(3_600_000), "60:00");
    }
}
