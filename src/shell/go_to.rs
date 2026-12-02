//! x-web's `g` navigation chords, as a pure state machine.
//!
//! The bundle's keyboard map (`shots-dmsearch/r16-js-51.js`) pairs `g` with a
//! second letter: `g h` home, `g e` explore, `g n` notifications, `g r`
//! mentions, `g p` profile, `g l` likes, `g i` lists, `g m` messages, `g g`
//! Grok, `g c` creator studio, `g f` drafts, `g t` scheduled, `g s` settings,
//! `g u` a user, `g b` bookmarks, `g a` top articles and `g d` display. The
//! chord only counts inside a short window, so a bare `g` types as usual.
//!
//! Nothing here touches gpui: the shell feeds key presses in and navigates when
//! a chord completes.

use std::time::{Duration, Instant};

/// How long a pressed `g` waits for its second letter.
pub const CHORD_WINDOW: Duration = Duration::from_millis(1000);

/// One destination the `g` chords reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoTo {
    Home,
    Explore,
    Notifications,
    Mentions,
    Profile,
    Likes,
    Lists,
    Messages,
    Grok,
    CreatorStudio,
    Drafts,
    Scheduled,
    Settings,
    User,
    Bookmarks,
    TopArticles,
    Display,
}

impl GoTo {
    /// The destination x-web binds to `letter` after `g`.
    pub fn from_letter(letter: char) -> Option<Self> {
        let letter = letter.to_ascii_lowercase();
        Some(match letter {
            'h' => Self::Home,
            'e' => Self::Explore,
            'n' => Self::Notifications,
            'r' => Self::Mentions,
            'p' => Self::Profile,
            'l' => Self::Likes,
            'i' => Self::Lists,
            'm' => Self::Messages,
            'g' => Self::Grok,
            'c' => Self::CreatorStudio,
            'f' => Self::Drafts,
            't' => Self::Scheduled,
            's' => Self::Settings,
            'u' => Self::User,
            'b' => Self::Bookmarks,
            'a' => Self::TopArticles,
            'd' => Self::Display,
            _ => return None,
        })
    }

    /// The destination's name, for the shortcut sheet and the route table.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the sheet prints its own labels for now")
    )]
    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Explore => "Explore",
            Self::Notifications => "Notifications",
            Self::Mentions => "Mentions",
            Self::Profile => "Profile",
            Self::Likes => "Likes",
            Self::Lists => "Lists",
            Self::Messages => "Messages",
            Self::Grok => "Grok",
            Self::CreatorStudio => "Creator Studio",
            Self::Drafts => "Drafts",
            Self::Scheduled => "Scheduled posts",
            Self::Settings => "Settings",
            Self::User => "Go to user",
            Self::Bookmarks => "Bookmarks",
            Self::TopArticles => "Top articles",
            Self::Display => "Display settings",
        }
    }
}

/// Where a destination goes: a page/tab or a native sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Navigate {
        route: crate::ui::nav::Route,
        tab: Option<usize>,
    },
    User,
    Unsent {
        scheduled: bool,
    },
}

#[cfg(test)]
impl Plan {
    pub(super) fn into_route(self) -> Option<crate::ui::nav::Route> {
        match self {
            Self::Navigate { route, .. } => Some(route),
            Self::User | Self::Unsent { .. } => None,
        }
    }
}

/// Resolves a destination. Top articles has no destination in xrs or x-web.
pub fn plan(destination: GoTo, viewer: Option<&str>) -> Option<Plan> {
    use crate::ui::nav::Route;
    let plan = |route, tab| Some(Plan::Navigate { route, tab });
    match destination {
        GoTo::Home => plan(Route::Home, None),
        GoTo::Explore => plan(Route::Explore, None),
        GoTo::Messages => plan(
            Route::WebPage(crate::shell::webview::CHAT_URL.to_owned()),
            None,
        ),
        GoTo::Bookmarks => plan(Route::Bookmarks, None),
        GoTo::Lists => plan(Route::Lists, None),
        GoTo::Settings => plan(Route::Settings, None),
        GoTo::Grok => plan(Route::Grok, None),
        // The profile page's tabs carry posts, replies, reposts, highlights,
        // subscriptions and media; x-web dropped its Likes tab, so `g l`
        // opens History's Likes timeline instead.
        GoTo::Profile => plan(Route::Profile(viewer?.to_owned()), None),
        GoTo::Likes => plan(Route::History, Some(1)),
        GoTo::Mentions => plan(Route::Notifications, Some(1)),
        // "Accessibility, display, and languages" is the eighth section.
        GoTo::Display => plan(Route::SettingsSection(7), None),
        GoTo::Notifications => plan(Route::Notifications, None),
        GoTo::CreatorStudio => plan(
            Route::WebPage(crate::shell::webview::CREATOR_STUDIO_URL.to_owned()),
            None,
        ),
        GoTo::Drafts => Some(Plan::Unsent { scheduled: false }),
        GoTo::Scheduled => Some(Plan::Unsent { scheduled: true }),
        GoTo::User => Some(Plan::User),
        GoTo::TopArticles => None,
    }
}
/// The pending `g` of a chord.
#[derive(Debug, Default, Clone, Copy)]
pub struct GoChord {
    armed_at: Option<Instant>,
}

impl GoChord {
    /// A chord waiting for its first key.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a `g` is waiting at `now` (within the window).
    pub fn is_armed(&self, now: Instant) -> bool {
        self.armed_at
            .is_some_and(|at| now.saturating_duration_since(at) < CHORD_WINDOW)
    }

    /// Arms the chord on `g`; a stale arming simply restarts the window.
    pub fn arm(&mut self, now: Instant) {
        self.armed_at = Some(now);
    }

    /// Feeds the key after a `g`: returns the destination it completes, and
    /// clears the chord either way (a wrong letter cancels it, as in x-web).
    pub fn press(&mut self, letter: char, now: Instant) -> Option<GoTo> {
        if !self.is_armed(now) {
            self.armed_at = None;
            return None;
        }
        self.armed_at = None;
        GoTo::from_letter(letter)
    }

    /// Forgets a pending chord (a click, a route change or a text field taking
    /// focus).
    pub fn cancel(&mut self) {
        self.armed_at = None;
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{CHORD_WINDOW, GoChord, GoTo};

    fn chord() -> (GoChord, Instant) {
        (GoChord::new(), Instant::now())
    }

    #[test]
    fn every_letter_in_x_webs_map_has_a_destination() {
        let expected = [
            ('h', GoTo::Home),
            ('e', GoTo::Explore),
            ('n', GoTo::Notifications),
            ('r', GoTo::Mentions),
            ('p', GoTo::Profile),
            ('l', GoTo::Likes),
            ('i', GoTo::Lists),
            ('m', GoTo::Messages),
            ('g', GoTo::Grok),
            ('c', GoTo::CreatorStudio),
            ('f', GoTo::Drafts),
            ('t', GoTo::Scheduled),
            ('s', GoTo::Settings),
            ('u', GoTo::User),
            ('b', GoTo::Bookmarks),
            ('a', GoTo::TopArticles),
            ('d', GoTo::Display),
        ];
        for (letter, destination) in expected {
            assert_eq!(GoTo::from_letter(letter), Some(destination));
            assert_eq!(
                GoTo::from_letter(letter.to_ascii_uppercase()),
                Some(destination),
                "the chord is case-insensitive"
            );
        }
        assert_eq!(GoTo::from_letter('q'), None);
    }

    #[test]
    fn every_destination_has_its_own_label() {
        let letters = "henrplimgcftsubad".chars();
        let labels: Vec<&str> = letters
            .filter_map(GoTo::from_letter)
            .map(GoTo::label)
            .collect();
        assert_eq!(labels.len(), 17);
        assert!(labels.iter().all(|label| !label.is_empty()));
        let mut unique = labels.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), labels.len(), "labels are distinct");
    }

    #[test]
    fn the_chords_route_to_pages_tabs_and_the_unsent_sheet() {
        use super::{Plan, plan};
        use crate::ui::nav::Route;

        for (destination, route, tab) in [
            (GoTo::Home, Route::Home, None),
            (GoTo::Grok, Route::Grok, None),
            (GoTo::Profile, Route::Profile("ada".to_owned()), None),
            (GoTo::Likes, Route::History, Some(1)),
            (GoTo::Mentions, Route::Notifications, Some(1)),
            (GoTo::Display, Route::SettingsSection(7), None),
            (
                GoTo::CreatorStudio,
                Route::WebPage(crate::shell::webview::CREATOR_STUDIO_URL.to_owned()),
                None,
            ),
        ] {
            assert_eq!(
                plan(destination, Some("ada")),
                Some(Plan::Navigate { route, tab })
            );
        }
        assert_eq!(
            plan(GoTo::Drafts, None),
            Some(Plan::Unsent { scheduled: false })
        );
        assert_eq!(
            plan(GoTo::Scheduled, None),
            Some(Plan::Unsent { scheduled: true })
        );
        assert_eq!(plan(GoTo::User, None), Some(Plan::User));
        assert_eq!(plan(GoTo::Profile, None), None);
        assert_eq!(plan(GoTo::TopArticles, None), None);
    }

    #[test]
    fn a_chord_completes_inside_the_window() {
        let (mut chord, start) = chord();
        chord.arm(start);
        assert_eq!(
            chord.press('h', start + Duration::from_millis(400)),
            Some(GoTo::Home)
        );
        assert!(
            !chord.is_armed(start + Duration::from_millis(400)),
            "the chord is spent"
        );
        assert_eq!(chord.press('e', start + Duration::from_millis(500)), None);
    }

    #[test]
    fn a_late_second_key_is_not_a_chord() {
        let (mut chord, start) = chord();
        chord.arm(start);
        assert!(!chord.is_armed(start + CHORD_WINDOW));
        assert_eq!(chord.press('h', start + CHORD_WINDOW), None);
    }

    #[test]
    fn a_wrong_letter_cancels_the_chord() {
        let (mut chord, start) = chord();
        chord.arm(start);
        assert_eq!(chord.press('q', start + Duration::from_millis(100)), None);
        assert_eq!(chord.press('h', start + Duration::from_millis(200)), None);
    }

    #[test]
    fn arming_again_restarts_the_window_and_cancel_forgets_it() {
        let (mut chord, start) = chord();
        chord.arm(start);
        chord.arm(start + Duration::from_millis(900));
        assert_eq!(
            chord.press('n', start + Duration::from_millis(1200)),
            Some(GoTo::Notifications)
        );
        chord.arm(start + Duration::from_millis(1500));
        chord.cancel();
        assert_eq!(chord.press('m', start + Duration::from_millis(1600)), None);
    }
}
