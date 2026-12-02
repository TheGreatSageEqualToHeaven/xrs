//! Per-post strings a row needs, computed once and reused across frames.
//!
//! A row used to rebuild its meta line (`@handle · 2h`), its four count labels
//! and its clamp on every frame: the relative time alone parses an ISO
//! timestamp with chrono and formats a fresh `String`, and a scrolling
//! timeline runs that for every visible row on every frame. The cache below
//! keeps one entry per post and only recomputes it when the counts change or
//! the minute rolls over (so "2h" still ages).
//!
//! The cache is thread-local: rows are built on the UI thread, and the entries
//! are shared by reference (`Rc`), so a frame reads them without allocating.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::SharedString;

use super::format;
use super::post::PostAction;
use super::rich_text::{self, RichLink};
use crate::data::Post;

/// A post body prepared for drawing: the text as displayed and the link
/// ranges within it, both shared across frames.
#[derive(Debug)]
pub(crate) struct PreparedBody {
    pub(crate) display: SharedString,
    pub(crate) links: Rc<[RichLink]>,
}

impl PreparedBody {
    /// Whether the body ends in a "Show more"/"Show less" link.
    fn with_link(text: &str, label: &str, action: PostAction) -> Self {
        let (mut body, mut links) = rich_text::shorten(text);
        let start = body.len() + rich_text::MORE_SEPARATOR.len();
        body.push_str(rich_text::MORE_SEPARATOR);
        body.push_str(label);
        links.push(RichLink {
            range: start..body.len(),
            action,
        });
        Self {
            display: SharedString::from(body),
            links: Rc::from(links),
        }
    }

    /// A body with no trailing link.
    fn plain(text: &str) -> Self {
        let (display, links) = rich_text::shorten(text);
        Self {
            display: SharedString::from(display),
            links: Rc::from(links),
        }
    }
}

/// The strings one row draws for a post.
#[derive(Debug)]
pub(crate) struct RowText {
    /// "@handle · 2h" in the header's secondary colour.
    pub(crate) meta: SharedString,
    /// The reply, repost, like and view labels under the post.
    pub(crate) replies: SharedString,
    pub(crate) reposts: SharedString,
    pub(crate) likes: SharedString,
    pub(crate) views: SharedString,
    /// "@handle" alone, so the header can truncate it before the time.
    pub(crate) handle: SharedString,
    /// The relative time alone ("2h", "Nov 29"), which never truncates.
    pub(crate) time: SharedString,
    /// The focal action bar's bookmark count (rows leave the cell uncounted).
    pub(crate) bookmarks: SharedString,
    /// The body a collapsed row draws (clamped, with "Show more" when it cuts).
    pub(crate) short: PreparedBody,
    /// The body an expanded row draws (whole, with "Show less" when the row
    /// clamps it otherwise).
    pub(crate) full: PreparedBody,
}

/// One post's cached strings and the inputs they were built from. The map is
/// keyed by post id alone and looked up by `&str`, so the warm path clones no
/// strings: the old key held three owned copies and was rebuilt on every row
/// of every frame.
#[derive(Debug)]
struct Entry {
    created_at: String,
    handle: String,
    replies: i64,
    reposts: i64,
    likes: i64,
    views: i64,
    bookmarks: i64,
    minute: u64,
    text: Rc<RowText>,
}

impl Entry {
    /// Whether the cached strings still describe `post` at `minute`.
    fn matches(&self, post: &Post, minute: u64) -> bool {
        self.created_at == post.created_at
            && self.handle == post.author.screen_name
            && self.replies == post.metrics.replies
            && self.reposts == post.metrics.reposts
            && self.likes == post.metrics.likes
            && self.views == post.metrics.views
            && self.bookmarks == post.metrics.bookmarks
            && self.minute == minute
    }

    /// The entry for `post`, with its strings already built.
    fn new(post: &Post, minute: u64, text: Rc<RowText>) -> Self {
        Self {
            created_at: post.created_at.clone(),
            handle: post.author.screen_name.clone(),
            replies: post.metrics.replies,
            reposts: post.metrics.reposts,
            likes: post.metrics.likes,
            views: post.metrics.views,
            bookmarks: post.metrics.bookmarks,
            minute,
            text,
        }
    }
}

/// How many posts the cache keeps before it starts over.
const CAPACITY: usize = 512;

thread_local! {
    /// One entry per post this minute has served, so a warm frame hits memory
    /// without allocating.
    static CACHE: RefCell<HashMap<String, Entry>> = RefCell::new(HashMap::new());
}

/// Characters of a post body a detail page draws before its "Show more".
///
/// A payload can carry tens of thousands of characters, and the detail page
/// lays its body out on every frame. The opening 4,000 are drawn; the rest
/// stays behind the same in-place "Show more" a timeline row uses, which the
/// reader can open to see the whole post.
pub(crate) const BODY_TEXT_LIMIT: usize = 4_000;

#[cfg(test)]
thread_local! {
    // How many times this thread has built a row's strings (tests only).
    static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Minutes since the epoch; the clock the cached labels are aged by.
fn minute_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() / 60)
        .unwrap_or_default()
}

/// The row strings for `post`, from the cache when the minute and the counts
/// still match.
pub(crate) fn row_text(post: &Post) -> Rc<RowText> {
    let minute = minute_now();
    let cached = CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let entry = cache.get_mut(post.id.as_str())?;
        if entry.matches(post, minute) {
            return Some(Rc::clone(&entry.text));
        }
        // Same post, changed counts or a new minute: rebuild in place.
        #[cfg(test)]
        BUILDS.with(|count| count.set(count.get() + 1));
        let built = Rc::new(build(post));
        *entry = Entry::new(post, minute, Rc::clone(&built));
        Some(built)
    });
    if let Some(hit) = cached {
        return hit;
    }
    #[cfg(test)]
    BUILDS.with(|count| count.set(count.get() + 1));
    let built = Rc::new(build(post));
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        // One minute of rows fits comfortably; anything else is a fresh
        // timeline, so dropping the map keeps it from growing without bound.
        if cache.len() >= CAPACITY {
            cache.clear();
        }
        cache.insert(post.id.clone(), Entry::new(post, minute, Rc::clone(&built)));
    });
    built
}

/// The body a detail page draws for `text`.
///
/// Sanitised for display, then cut at [`BODY_TEXT_LIMIT`] with x-web's "Show
/// more" when it runs longer; `expanded` draws the whole post, which is what
/// the link asks for.
pub(crate) fn focal_body(post_id: &str, text: &str, expanded: bool) -> PreparedBody {
    let text = crate::ui::text::sanitize(text);
    if expanded {
        return PreparedBody::plain(&text);
    }
    let (body, cut) = super::post::collapse(&text, BODY_TEXT_LIMIT);
    if cut {
        PreparedBody::with_link(
            &body,
            rich_text::MORE_LABEL,
            PostAction::ExpandText(post_id.to_owned()),
        )
    } else {
        PreparedBody::plain(&body)
    }
}

/// Builds one post's row strings.
fn build(post: &Post) -> RowText {
    let open = PostAction::ExpandText(post.id.clone());
    // A live post can end with a newline; the row must not draw the empty line
    // it would add between the text and the attachment (x-web measures 19px
    // from the last line to the media, not one line more). The body is drawn,
    // not copied, so its format characters go here: `PostCtx` keeps the raw
    // text for the ⋯ menu's copy.
    let text = crate::ui::text::sanitize(post.text.trim_end());
    let (short, cut) = super::post::collapse_for_row(&text);
    let short = if cut {
        PreparedBody::with_link(&short, rich_text::MORE_LABEL, open.clone())
    } else {
        PreparedBody::plain(&short)
    };
    let full = if cut {
        PreparedBody::with_link(&text, rich_text::MORE_LESS_LABEL, open)
    } else {
        PreparedBody::plain(&text)
    };
    RowText {
        short,
        full,
        meta: SharedString::from(format!(
            "@{} \u{00b7} {}",
            crate::ui::text::sanitize(&post.author.screen_name),
            format::relative_now(&post.created_at),
        )),
        replies: SharedString::from(format::compact_count(post.metrics.replies)),
        reposts: SharedString::from(format::compact_count(post.metrics.reposts)),
        likes: SharedString::from(format::compact_count(post.metrics.likes)),
        views: SharedString::from(format::compact_count(post.metrics.views)),
        handle: SharedString::from(format!(
            "@{}",
            crate::ui::text::sanitize(&post.author.screen_name)
        )),
        time: SharedString::from(format::relative_now(&post.created_at)),
        bookmarks: SharedString::from(format::compact_count(post.metrics.bookmarks)),
    }
}

#[cfg(test)]
mod tests {
    use super::{BUILDS, row_text};
    use crate::data::{Post, PostMetrics};

    fn post(likes: i64) -> Post {
        Post {
            id: String::from("1"),
            created_at: String::from("Sun Nov 29 10:00:00 +0000 2026"),
            metrics: PostMetrics {
                likes,
                ..PostMetrics::default()
            },
            author: crate::data::User {
                screen_name: String::from("ada"),
                ..crate::data::User::default()
            },
            ..Post::default()
        }
    }

    #[test]
    fn the_same_post_reuses_its_strings() {
        let first = row_text(&post(5));
        let second = row_text(&post(5));
        assert!(
            std::rc::Rc::ptr_eq(&first, &second),
            "a warm frame allocates nothing"
        );
        // The warm lookup builds nothing: the old key cloned three strings
        // on every row of every frame before the cache was keyed by id.
        BUILDS.with(|count| count.set(0));
        std::hint::black_box(row_text(&post(5)));
        assert_eq!(BUILDS.with(std::cell::Cell::get), 0);
    }

    #[test]
    fn a_trailing_newline_does_not_add_a_line() {
        let mut post = Post {
            id: String::from("1"),
            text: String::from("hello world\n\n"),
            ..Post::default()
        };
        let text = row_text(&post);
        assert_eq!(text.short.display.as_ref(), "hello world");
        post.text = String::from("hello world\n");
        assert_eq!(row_text(&post).short.display.as_ref(), "hello world");
    }

    #[test]
    fn the_drawn_body_drops_format_characters_but_the_model_keeps_them() {
        let mut spoof = post(1);
        spoof.id = String::from("bidi");
        spoof.text = String::from("invoice\u{202e}fdp.exe");
        let text = row_text(&spoof);
        assert_eq!(text.full.display.as_ref(), "invoicefdp.exe");
        // The ⋯ menu copies `post.text` itself, which this leaves alone.
        assert_eq!(spoof.text, "invoice\u{202e}fdp.exe");
    }

    #[test]
    fn a_handle_is_drawn_without_format_characters() {
        let mut spoofed = post(1);
        spoofed.id = String::from("handle");
        spoofed.author.screen_name = String::from("ada\u{202e}x");
        let text = row_text(&spoofed);
        assert_eq!(text.handle.as_ref(), "@adax");
        assert_eq!(text.meta.as_ref().split(' ').next(), Some("@adax"));
    }

    #[test]
    fn a_huge_focal_body_is_cut_behind_show_more() {
        let long = "word ".repeat(999) + "end";
        let folded = super::focal_body("long", &long, false);
        let drawn = folded.display.chars().count();
        assert!(
            drawn <= super::BODY_TEXT_LIMIT + 40,
            "4,000 characters plus the link, not {drawn}"
        );
        assert!(folded.display.ends_with("Show more"));
        assert!(matches!(
            folded.links.last().map(|link| &link.action),
            Some(crate::ui::components::post::PostAction::ExpandText(id)) if id == "long"
        ));
        // "Show more" opens the whole post in place.
        let opened = super::focal_body("long", &long, true);
        assert_eq!(opened.display.as_ref(), long);
        // A body inside the cap is drawn whole, with no link.
        let short = super::focal_body("short", "a short post", false);
        assert_eq!(short.display.as_ref(), "a short post");
        assert!(short.links.is_empty());
    }

    #[test]
    fn changed_counts_rebuild_the_labels() {
        let quiet = row_text(&post(5));
        let busy = row_text(&post(9_000));
        assert_eq!(busy.likes.as_ref(), "9K");
        assert_ne!(quiet.likes, busy.likes);
    }

    #[test]
    fn a_post_body_shows_x_webs_short_link_labels() {
        let mut with_url = post(1);
        with_url.id = String::from("2");
        with_url.text = String::from("see https://example.com/x now");
        let text = row_text(&with_url);
        assert_eq!(text.short.display.as_ref(), "see example.com/x now");
        assert_eq!(text.full.display.as_ref(), "see example.com/x now");
        assert_eq!(text.short.links.len(), 1);
        assert!(matches!(
            &text.short.links[0].action,
            crate::ui::components::post::PostAction::OpenUrl(url)
                if url == "https://example.com/x"
        ));
    }
    #[test]
    fn a_long_post_offers_an_in_place_expansion() {
        let mut long = post(1);
        long.id = String::from("3");
        long.text = "word ".repeat(120);
        let text = row_text(&long);
        assert!(
            text.short.display.ends_with(super::rich_text::MORE_LABEL),
            "the shortened body ends in x-web's Show more"
        );
        let more = text.short.links.last().expect("the Show more link");
        assert!(
            matches!(&more.action, crate::ui::components::post::PostAction::ExpandText(id) if id == "3"),
            "the link expands the row in place rather than navigating"
        );
        assert!(
            text.full
                .display
                .ends_with(super::rich_text::MORE_LESS_LABEL)
        );
    }

    #[test]
    fn the_meta_line_carries_the_handle_and_time() {
        let text = row_text(&post(1));
        assert!(text.meta.starts_with("@ada"));
        assert!(
            text.meta.contains('\u{00b7}'),
            "the separator is x-web's dot"
        );
    }
}
