//! Keyboard actions and bindings for common shell navigation.

use gpui::{App, KeyBinding, actions};

actions!(
    shell,
    [
        GoHome,
        GoExplore,
        GoNotifications,
        GoMessages,
        GoProfile,
        NewPost,
        ToggleTheme,
        Quit,
        NextPost,
        PreviousPost,
        /// Opens the row the keyboard has selected (notifications inbox or Explore).
        OpenSelected,
        /// Left/Right on the Explore strip: the previous or next tab.
        PreviousTab,
        NextTab,
        /// Per-post keys on a timeline's selected row: like, reply, repost
        /// menu, bookmark, share menu and the media viewer.
        LikeSelected,
        ReplySelected,
        RepostSelected,
        BookmarkSelected,
        ShareSelected,
        ExpandMediaSelected,
        MuteSelected,
        BlockSelected,
        Back,
        Forward,
        /// Tab / Shift-Tab move the focus ring through the rail and the page.
        FocusNext,
        FocusPrev,
        /// Opens the keyboard-shortcut sheet ("?").
        ShowShortcuts,
        /// Space or PgDn pages the timeline down, as x-web does; PgUp pages
        /// it up.
        PageDown,
        PageUp,
        /// Home and End jump to the top or the loaded bottom of the timeline.
        StartOfTimeline,
        EndOfTimeline,
        /// Up/Down scroll the timeline by about 40px, x-web's document step.
        ScrollUp,
        ScrollDown,
        /// "." jumps to the posts waiting above the timeline.
        LoadNewPosts,
        /// Ctrl+= / Ctrl+- step the page zoom; Ctrl+0 returns to 100%.
        ZoomIn,
        ZoomOut,
        ZoomReset,
        Dismiss
    ]
);

/// Escape closes one layer, topmost first.
///
/// The table is ordered by the layer ladder the paint order uses
/// (`shell::layer`): the question, the hover card, the menus, the sheets. So
/// Escape can never close a sheet under an open menu, and it never touches a
/// toast. The media viewer follows the table because closing it needs the
/// window; with nothing open Escape goes back a page.
type EscapeDismiss = fn(&mut App) -> bool;

const ESCAPE_CHAIN: &[(crate::shell::layer::Layer, EscapeDismiss)] = &[
    (
        crate::shell::layer::Layer::Confirm,
        crate::shell::confirm::dismiss,
    ),
    (
        crate::shell::layer::Layer::HoverCard,
        crate::shell::hover_card::dismiss,
    ),
    (
        crate::shell::media_description::LAYER,
        crate::shell::media_description::dismiss,
    ),
    (
        crate::shell::layer::Layer::Menu,
        crate::shell::post_menu::dismiss,
    ),
    (
        crate::shell::layer::Layer::Menu,
        crate::shell::trend_menu::dismiss,
    ),
    (
        crate::shell::layer::Layer::Menu,
        crate::shell::verified_sheet::dismiss,
    ),
    (
        crate::shell::layer::Layer::Menu,
        crate::shell::more_menu::dismiss,
    ),
    (
        crate::shell::layer::Layer::Menu,
        crate::shell::collection_menu::dismiss,
    ),
    (
        crate::shell::layer::Layer::Menu,
        crate::shell::account_menu::dismiss,
    ),
    (
        crate::shell::layer::Layer::Menu,
        crate::shell::footer_menu::dismiss,
    ),
    (
        crate::shell::layer::Layer::Menu,
        crate::shell::profile_menu::dismiss,
    ),
    (
        crate::shell::layer::Layer::Menu,
        crate::shell::compose_media::dismiss_alt,
    ),
    (
        crate::shell::layer::Layer::Menu,
        crate::shell::bookmark_folder_menu::dismiss,
    ),
    (
        crate::shell::layer::Layer::Menu,
        crate::shell::emoji_picker::dismiss,
    ),
    (
        crate::shell::layer::Layer::Menu,
        crate::shell::poll_editor::dismiss_length,
    ),
    (
        crate::shell::layer::Layer::Sheet,
        crate::shell::gif_picker::dismiss,
    ),
    (
        crate::shell::layer::Layer::Sheet,
        crate::shell::place_search::dismiss,
    ),
    (
        crate::shell::layer::Layer::Sheet,
        crate::shell::schedule_dialog::dismiss,
    ),
    (
        crate::shell::layer::Layer::Sheet,
        crate::shell::scheduled_posts::dismiss,
    ),
    (
        crate::shell::layer::Layer::Sheet,
        crate::shell::bookmark_folder_sheet::dismiss,
    ),
    (
        crate::shell::layer::Layer::Sheet,
        crate::shell::bookmark_folder_picker::dismiss,
    ),
    (
        crate::shell::layer::Layer::Sheet,
        crate::shell::compose_modal::dismiss,
    ),
    (
        crate::shell::layer::Layer::Sheet,
        crate::shell::shortcuts::dismiss,
    ),
    (
        crate::shell::layer::Layer::Sheet,
        crate::shell::category_sheet::dismiss,
    ),
    (
        crate::shell::layer::Layer::Sheet,
        crate::shell::edit_profile::dismiss,
    ),
    (
        crate::shell::layer::Layer::Sheet,
        crate::ui::pages::list_sheet::dismiss,
    ),
    (
        crate::shell::layer::Layer::Sheet,
        crate::shell::list_members_sheet::dismiss,
    ),
    (
        crate::shell::layer::Layer::Sheet,
        crate::shell::list_picker_sheet::dismiss,
    ),
    (
        crate::shell::layer::Layer::Sheet,
        crate::shell::explore_settings_sheet::dismiss,
    ),
    (
        crate::shell::layer::Layer::Sheet,
        crate::shell::search_settings_sheet::dismiss,
    ),
];

/// One row of the "?" help sheet: the keys it prints, what they do, and the
/// group it sits under.
pub(crate) struct SheetRow {
    pub(crate) keys: &'static str,
    pub(crate) label: &'static str,
    pub(crate) group: SheetGroup,
}

/// The sheet's groups, in the order it prints them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SheetGroup {
    Navigation,
    Timelines,
    Actions,
    Dialogs,
}

impl SheetGroup {
    /// The group's heading.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Navigation => "Navigation",
            Self::Timelines => "Timelines",
            Self::Actions => "Actions",
            Self::Dialogs => "Dialogs",
        }
    }

    /// Every group, in print order.
    pub(crate) const ALL: [Self; 4] = [
        Self::Navigation,
        Self::Timelines,
        Self::Actions,
        Self::Dialogs,
    ];
}

/// Every shortcut the app actually listens for, in the sheet's order.
///
/// This is the single source of truth for the "?" sheet: a new binding adds a
/// row here (the test below fails if a `KeyBinding` has no row), and the
/// slash interceptor that focuses the route's search field is listed too.
pub(crate) const SHEET: &[SheetRow] = &[
    SheetRow {
        keys: "Alt + 1",
        label: "Home",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "Alt + 2",
        label: "Explore",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "Alt + 3",
        label: "Notifications",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "Alt + 4",
        label: "Messages",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "Alt + 5",
        label: "Profile",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "Alt + ← / →",
        label: "Back / forward",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "/",
        label: "Search",
        group: SheetGroup::Navigation,
    },
    // x-web lists these before its "g" chords, under Navigation.
    SheetRow {
        keys: "Space",
        label: "Page down",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "Home / End",
        label: "Jump to the top or the loaded bottom",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "PgUp / PgDn",
        label: "Page the timeline up or down",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "↑ / ↓",
        label: "Scroll the timeline a little",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: ".",
        label: "Load new posts",
        group: SheetGroup::Navigation,
    },
    // x-web's "g" chords that reach a page or sheet.
    SheetRow {
        keys: "G then H",
        label: "Go to Home",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "G then E",
        label: "Go to Explore",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "G then N",
        label: "Go to Notifications",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "G then M",
        label: "Go to Messages",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "G then B",
        label: "Go to Bookmarks",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "G then I",
        label: "Go to Lists",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "G then S",
        label: "Go to Settings",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "G then G",
        label: "Go to Grok",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "G then C",
        label: "Go to Creator Studio",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "G then F",
        label: "Go to Drafts",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "G then T",
        label: "Go to Scheduled posts",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "G then P",
        label: "Go to your profile",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "G then L",
        label: "Go to your likes",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "G then R",
        label: "Go to mentions",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "G then U",
        label: "Go to user…",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "G then D",
        label: "Display settings",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "Tab / Shift + Tab",
        label: "Move focus",
        group: SheetGroup::Navigation,
    },
    SheetRow {
        keys: "J / K",
        label: "Next / previous post",
        group: SheetGroup::Timelines,
    },
    SheetRow {
        keys: "← / →",
        label: "Previous / next Explore tab",
        group: SheetGroup::Timelines,
    },
    SheetRow {
        keys: "Enter",
        label: "Open the selected post",
        group: SheetGroup::Timelines,
    },
    SheetRow {
        keys: "L",
        label: "Like the selected post",
        group: SheetGroup::Timelines,
    },
    SheetRow {
        keys: "R",
        label: "Reply to the selected post",
        group: SheetGroup::Timelines,
    },
    SheetRow {
        keys: "T",
        label: "Repost menu",
        group: SheetGroup::Timelines,
    },
    SheetRow {
        keys: "B",
        label: "Bookmark the selected post",
        group: SheetGroup::Timelines,
    },
    SheetRow {
        keys: "S",
        label: "Share menu",
        group: SheetGroup::Timelines,
    },
    SheetRow {
        keys: "O",
        label: "Open the post's media",
        group: SheetGroup::Timelines,
    },
    SheetRow {
        keys: "U",
        label: "Mute or unmute the selected post's author",
        group: SheetGroup::Timelines,
    },
    SheetRow {
        keys: "X",
        label: "Block or unblock the selected post's author",
        group: SheetGroup::Timelines,
    },
    SheetRow {
        keys: "N",
        label: "New post",
        group: SheetGroup::Actions,
    },
    SheetRow {
        keys: "Ctrl + Enter",
        label: "Publish from the composer",
        group: SheetGroup::Actions,
    },
    SheetRow {
        keys: "I",
        label: "Open Chat",
        group: SheetGroup::Actions,
    },
    SheetRow {
        keys: "Z",
        label: "Toggle dark mode",
        group: SheetGroup::Actions,
    },
    SheetRow {
        keys: "Ctrl + Shift + L",
        label: "Switch theme (dark, dim, light)",
        group: SheetGroup::Actions,
    },
    SheetRow {
        keys: "Ctrl + = / - / 0",
        label: "Zoom in / out / reset",
        group: SheetGroup::Actions,
    },
    SheetRow {
        keys: "Ctrl + Q",
        label: "Quit xrs",
        group: SheetGroup::Actions,
    },
    SheetRow {
        keys: "?",
        label: "Keyboard shortcuts",
        group: SheetGroup::Dialogs,
    },
    SheetRow {
        keys: "Esc",
        label: "Close the topmost dialog or menu",
        group: SheetGroup::Dialogs,
    },
    SheetRow {
        keys: "← / →",
        label: "Previous / next photo or video",
        group: SheetGroup::Dialogs,
    },
    SheetRow {
        keys: "K / Space",
        label: "Play / pause the focused video",
        group: SheetGroup::Dialogs,
    },
    SheetRow {
        keys: "M",
        label: "Mute / unmute the focused video",
        group: SheetGroup::Dialogs,
    },
    SheetRow {
        keys: "← / →",
        label: "Seek backward / forward in the focused video",
        group: SheetGroup::Dialogs,
    },
    SheetRow {
        keys: "F",
        label: "Toggle fullscreen for the focused video",
        group: SheetGroup::Dialogs,
    },
];

/// The chord a sheet row stands for, for the coverage test: the keys the sheet
/// prints can cover several bindings (J / K is two), so the test maps each
/// registered chord to the row it must appear in.
#[cfg(test)]
const COVERED_CHORDS: &[(&str, &str)] = &[
    ("alt-1", "Alt + 1"),
    ("alt-2", "Alt + 2"),
    ("alt-3", "Alt + 3"),
    ("alt-4", "Alt + 4"),
    ("alt-5", "Alt + 5"),
    ("alt-left", "Alt + ← / →"),
    ("alt-right", "Alt + ← / →"),
    ("/", "/"),
    ("space", "Space"),
    ("home", "Home / End"),
    ("end", "Home / End"),
    ("pageup", "PgUp / PgDn"),
    ("pagedown", "PgUp / PgDn"),
    ("up", "↑ / ↓"),
    ("down", "↑ / ↓"),
    (".", "."),
    ("tab", "Tab / Shift + Tab"),
    ("shift-tab", "Tab / Shift + Tab"),
    ("j", "J / K"),
    ("k", "J / K"),
    ("left", "← / →"),
    ("right", "← / →"),
    ("enter", "Enter"),
    ("l", "L"),
    ("r", "R"),
    ("t", "T"),
    ("b", "B"),
    ("s", "S"),
    ("o", "O"),
    ("u", "U"),
    ("x", "X"),
    ("i", "I"),
    ("z", "Z"),
    ("n", "N"),
    ("ctrl-shift-l", "Ctrl + Shift + L"),
    ("ctrl-=", "Ctrl + = / - / 0"),
    ("ctrl-+", "Ctrl + = / - / 0"),
    ("ctrl--", "Ctrl + = / - / 0"),
    ("ctrl-0", "Ctrl + = / - / 0"),
    ("ctrl-q", "Ctrl + Q"),
    ("?", "?"),
    ("shift-/", "?"),
    ("escape", "Esc"),
];

/// The key context for shortcuts that must not fire while a text field
/// has focus: the text input's own context is absent from the stack.
const TYPING_FREE: &str = "!TextInput";

/// Registers shell keyboard shortcuts.
#[expect(
    clippy::too_many_lines,
    reason = "one table of every shell binding, in one place"
)]
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        // j/k and Enter move through and open the inbox's rows; they are scoped
        // to the notifications page so a text field still receives the letters.
        KeyBinding::new("j", NextPost, Some("notifications")),
        KeyBinding::new("k", PreviousPost, Some("notifications")),
        KeyBinding::new("enter", OpenSelected, Some("notifications")),
        // The same keys drive Explore's selection, scoped to its page for the
        // same reason.
        KeyBinding::new("j", NextPost, Some("explore")),
        KeyBinding::new("k", PreviousPost, Some("explore")),
        KeyBinding::new("enter", OpenSelected, Some("explore")),
        // x-web's Explore strip steps its tabs with the arrow keys.
        KeyBinding::new("left", PreviousTab, Some("explore")),
        KeyBinding::new("right", NextTab, Some("explore")),
        // The Home strip does the same, and only while a tab holds the
        // keyboard: its colour contexts are the strip's, so a text field or a
        // post row never sees the keys.
        KeyBinding::new("left", PreviousTab, Some("home-tabs")),
        KeyBinding::new("right", NextTab, Some("home-tabs")),
        // And the search results page, which has the same kind of list.
        // Its tab strip steps with Left/Right too, like x-web's tablist.
        KeyBinding::new("left", PreviousTab, Some("search && !TextInput")),
        KeyBinding::new("right", NextTab, Some("search && !TextInput")),
        KeyBinding::new("j", NextPost, Some("search && !TextInput")),
        KeyBinding::new("k", PreviousPost, Some("search && !TextInput")),
        KeyBinding::new("enter", OpenSelected, Some("search && !TextInput")),
        // Timelines: Home, profile tabs, the focal post's replies, bookmarks,
        // history, lists and communities all carry the same "posts" context,
        // so j/k walk the rows and the per-post keys act on the selected one.
        // A page drops the context while a text field holds focus, so typing
        // never trips these.
        KeyBinding::new("j", NextPost, Some("posts")),
        KeyBinding::new("k", PreviousPost, Some("posts")),
        KeyBinding::new("enter", OpenSelected, Some("posts")),
        KeyBinding::new("l", LikeSelected, Some("posts")),
        KeyBinding::new("r", ReplySelected, Some("posts")),
        KeyBinding::new("t", RepostSelected, Some("posts")),
        KeyBinding::new("b", BookmarkSelected, Some("posts")),
        KeyBinding::new("s", ShareSelected, Some("posts")),
        KeyBinding::new("o", ExpandMediaSelected, Some("posts")),
        KeyBinding::new("u", MuteSelected, Some("posts")),
        KeyBinding::new("x", BlockSelected, Some("posts")),
        // Single-key shortcuts stand down while a text field has focus, so
        // the letter is typed instead (x-web ignores them in inputs too).
        KeyBinding::new("n", NewPost, Some(TYPING_FREE)),
        KeyBinding::new("alt-1", GoHome, None),
        KeyBinding::new("alt-2", GoExplore, None),
        KeyBinding::new("alt-3", GoNotifications, None),
        KeyBinding::new("alt-4", GoMessages, None),
        KeyBinding::new("alt-5", GoProfile, None),
        KeyBinding::new("alt-left", Back, None),
        KeyBinding::new("alt-right", Forward, None),
        KeyBinding::new("ctrl-shift-l", ToggleTheme, None),
        KeyBinding::new("tab", FocusNext, None),
        KeyBinding::new("shift-tab", FocusPrev, None),
        KeyBinding::new("ctrl-=", ZoomIn, None),
        KeyBinding::new("ctrl-+", ZoomIn, None),
        KeyBinding::new("ctrl--", ZoomOut, None),
        KeyBinding::new("ctrl-0", ZoomReset, None),
        KeyBinding::new("space", PageDown, None),
        KeyBinding::new("pagedown", PageDown, None),
        KeyBinding::new("pageup", PageUp, None),
        KeyBinding::new("home", StartOfTimeline, None),
        KeyBinding::new("end", EndOfTimeline, None),
        KeyBinding::new("up", ScrollUp, None),
        KeyBinding::new("down", ScrollDown, None),
        KeyBinding::new(".", LoadNewPosts, Some(TYPING_FREE)),
        KeyBinding::new("?", ShowShortcuts, Some(TYPING_FREE)),
        KeyBinding::new("shift-/", ShowShortcuts, Some(TYPING_FREE)),
        KeyBinding::new("ctrl-q", Quit, None),
        KeyBinding::new("escape", Dismiss, None),
    ]);
    crate::shell::emoji_picker::bind_keys(cx);
    cx.on_action(|_: &Quit, cx| cx.quit())
        .on_action(|_: &ToggleTheme, cx| {
            // Cycles Use device setting -> Dark -> Dim -> Light, so one
            // shortcut reaches every choice.
            let next = crate::prefs::theme_choice(cx).next();
            crate::prefs::apply_theme(cx, next);
        })
        .on_action(|_: &NewPost, cx| {
            crate::ui::nav::navigate(
                cx,
                crate::ui::nav::Route::Compose {
                    reply_to: None,
                    quote: None,
                },
            );
        })
        .on_action(|_: &GoHome, cx| crate::ui::nav::navigate(cx, crate::ui::nav::Route::Home))
        .on_action(|_: &GoExplore, cx| crate::ui::nav::navigate(cx, crate::ui::nav::Route::Explore))
        .on_action(|_: &GoNotifications, cx| {
            crate::ui::nav::navigate(cx, crate::ui::nav::Route::Notifications);
        })
        .on_action(|_: &GoMessages, cx| {
            crate::ui::nav::navigate(
                cx,
                crate::ui::nav::Route::WebPage(crate::shell::webview::CHAT_URL.to_owned()),
            );
        })
        .on_action(|_: &GoProfile, cx| {
            crate::ui::nav::navigate(cx, crate::ui::nav::Route::Profile(String::new()));
        })
        .on_action(|_: &Back, cx| crate::ui::nav::navigate(cx, crate::ui::nav::Route::Back))
        .on_action(|_: &ShowShortcuts, cx| crate::shell::shortcuts::open(cx))
        .on_action(|_: &LoadNewPosts, cx| {
            if crate::ui::input::any_focused(cx) {
                return;
            }
            if let Some(home) = cx.try_global::<crate::shell::home::HomeHandle>() {
                let home = home.0.clone();
                home.update(cx, super::home::Home::show_new_posts);
            }
        })
        .on_action(|_: &ZoomIn, cx| crate::shell::zoom::step(cx, 1))
        .on_action(|_: &ZoomOut, cx| crate::shell::zoom::step(cx, -1))
        .on_action(|_: &ZoomReset, cx| crate::shell::zoom::reset(cx))
        .on_action(|_: &FocusNext, cx| {
            // Tab is a keyboard focus move, so the ring paints even after a
            // press cleared it.
            crate::ui::focus_visible::note_keyboard();
            if crate::shell::compose_media::alt_focus_step(true, cx)
                || crate::shell::gif_picker::focus_step(true, cx)
            {
                return;
            }
            // An open sheet traps Tab in its own stops: the compose sheet's
            // editor, toolbar and Post, then the edit-profile sheet's fields.
            if crate::shell::emoji_picker::focus_step(true, cx)
                || crate::shell::schedule_dialog::focus_step(true, cx)
                || crate::shell::scheduled_posts::focus_step(true, cx)
            {
                return;
            }
            if crate::shell::compose_modal::focus_step(true, cx) {
                return;
            }
            if crate::shell::edit_profile::focus_step(true, cx) {
                return;
            }
            // A Create / Edit List sheet traps Tab in its fields, the switch
            // and Save the same way.
            if crate::ui::pages::list_sheet::focus_step(true, cx) {
                return;
            }
            if let Some(window) = cx.active_window() {
                window
                    .update(cx, |_, window, cx| {
                        // At the painted end of a timeline the list scrolls to
                        // the next row instead of the run wrapping to the rail.
                        if !crate::ui::focus::advance(window, cx, true) {
                            window.focus_next(cx);
                        }
                    })
                    .ok();
            }
        })
        .on_action(|_: &FocusPrev, cx| {
            crate::ui::focus_visible::note_keyboard();
            if crate::shell::compose_media::alt_focus_step(false, cx)
                || crate::shell::gif_picker::focus_step(false, cx)
                || crate::shell::emoji_picker::focus_step(false, cx)
                || crate::shell::schedule_dialog::focus_step(false, cx)
                || crate::shell::scheduled_posts::focus_step(false, cx)
            {
                return;
            }
            if crate::shell::compose_modal::focus_step(false, cx) {
                return;
            }
            if crate::shell::edit_profile::focus_step(false, cx) {
                return;
            }
            if crate::ui::pages::list_sheet::focus_step(false, cx) {
                return;
            }
            if let Some(window) = cx.active_window() {
                window
                    .update(cx, |_, window, cx| {
                        if !crate::ui::focus::advance(window, cx, false) {
                            window.focus_prev(cx);
                        }
                    })
                    .ok();
            }
        })
        .on_action(|_: &Dismiss, cx| {
            // Escape closes one layer, the topmost first, by the same ladder
            // the paint order uses (see `ESCAPE_CHAIN`); a toast never takes
            // it, and with nothing open it goes back a page.
            if dismiss_layers(cx) {
                return;
            }
            // The viewer's close needs the window, so it follows the table.
            let closed_viewer = cx.active_window().is_some_and(|window| {
                window
                    .update(cx, |_, window, cx| {
                        crate::shell::media_viewer::dismiss(window, cx)
                    })
                    .unwrap_or(false)
            });
            if closed_viewer {
                return;
            }
            crate::ui::nav::navigate(cx, crate::ui::nav::Route::Back);
        });
}

/// Dismisses the topmost overlay through the shared chain, without navigating.
pub(super) fn dismiss_layers(cx: &mut App) -> bool {
    ESCAPE_CHAIN.iter().any(|(_, dismiss)| dismiss(cx))
}

#[cfg(test)]
mod tests {
    #[test]
    fn single_key_shortcuts_stand_down_inside_a_text_field() {
        use gpui::{KeyBindingContextPredicate, KeyContext};
        let free = KeyBindingContextPredicate::parse(super::TYPING_FREE).expect("predicate");
        let page = KeyContext::parse("search").expect("context");
        let field = KeyContext::parse(crate::ui::input::KEY_CONTEXT).expect("context");
        assert!(free.eval(std::slice::from_ref(&page)));
        assert!(!free.eval(&[page.clone(), field.clone()]));
        let search = KeyBindingContextPredicate::parse("search && !TextInput").expect("predicate");
        assert!(search.eval(std::slice::from_ref(&page)));
        assert!(!search.eval(&[page, field]));
    }

    use super::{COVERED_CHORDS, ESCAPE_CHAIN, EscapeDismiss, SHEET, SheetGroup};
    use crate::shell::layer::Layer;
    use std::collections::BTreeSet;

    #[test]
    fn escape_reaches_compose_children_before_the_composer() {
        let rank_of = |target: EscapeDismiss| {
            ESCAPE_CHAIN
                .iter()
                .position(|(_, dismiss)| std::ptr::fn_addr_eq(*dismiss, target))
                .expect("overlay in Escape chain")
        };
        let compose = rank_of(crate::shell::compose_modal::dismiss);
        assert!(rank_of(crate::shell::compose_media::dismiss_alt) < compose);
        assert!(rank_of(crate::shell::gif_picker::dismiss) < compose);
        assert!(
            rank_of(crate::shell::schedule_dialog::dismiss)
                < rank_of(crate::shell::scheduled_posts::dismiss)
        );
        assert!(rank_of(crate::shell::scheduled_posts::dismiss) < compose);
        assert!(rank_of(crate::shell::emoji_picker::dismiss) < compose);
    }

    #[test]
    fn the_compose_sheet_answers_escape_at_the_sheet_rank() {
        // One overlay serves a new post, a reply and a quote (they differ only
        // in the preview above the editor and the pill's label), so a single
        // entry must cover all three, at the sheet rank and below the menus the
        // sheet can open over itself.
        let compose: EscapeDismiss = crate::shell::compose_modal::dismiss;
        let entry = ESCAPE_CHAIN
            .iter()
            .position(|(layer, dismiss)| {
                *layer == Layer::Sheet && std::ptr::fn_addr_eq(*dismiss, compose)
            })
            .expect("the compose sheet must answer Escape");
        // Nothing that paints above a sheet may sit after it.
        assert!(
            ESCAPE_CHAIN[..entry]
                .iter()
                .all(|(layer, _)| layer.priority() >= Layer::Sheet.priority()),
            "a layer under the sheet is dismissed before it"
        );
    }

    #[test]
    fn escape_closes_the_topmost_layer_first() {
        // The chain is ordered by the layer ladder the paint order uses, so
        // Escape can never close a sheet under an open menu, the hover card
        // comes before the menus it sits over, and a toast never takes it.
        let ranks: Vec<usize> = ESCAPE_CHAIN
            .iter()
            .map(|(layer, _)| layer.priority())
            .collect();
        assert!(
            ranks.windows(2).all(|pair| pair[0] >= pair[1]),
            "escape chain out of order: {ranks:?}"
        );
        assert_eq!(ranks[0], Layer::Confirm.priority(), "the question is first");
        assert_eq!(
            *ranks.last().unwrap(),
            Layer::Sheet.priority(),
            "the viewer follows the sheets"
        );
        assert!(
            !ESCAPE_CHAIN.iter().any(|(layer, _)| matches!(
                layer,
                Layer::Toast | Layer::MediaViewer | Layer::Scroll
            )),
            "a toast, the viewer or the scrollbar must not sit in the table"
        );
        // Every rank a sheet can be opened under is represented, so nothing
        // above a sheet can be skipped while it is open.
        for layer in [Layer::Confirm, Layer::HoverCard, Layer::Menu, Layer::Sheet] {
            assert!(
                ESCAPE_CHAIN.iter().any(|(rank, _)| *rank == layer),
                "{layer:?} missing from the chain"
            );
        }
    }

    #[test]
    fn the_timeline_keys_are_all_in_the_sheet() {
        // The nine keys x-web binds on a timeline, each with its help row; the
        // shell already dispatches them to the j/k-selected post.
        for (keys, label) in [
            ("J / K", "Next / previous post"),
            ("L", "Like the selected post"),
            ("R", "Reply to the selected post"),
            ("T", "Repost menu"),
            ("B", "Bookmark the selected post"),
            ("Enter", "Open the selected post"),
            ("/", "Search"),
            ("N", "New post"),
        ] {
            let row = SHEET
                .iter()
                .find(|row| row.keys == keys)
                .unwrap_or_else(|| panic!("no sheet row for {keys}"));
            assert_eq!(row.label, label, "{keys}");
        }
    }

    #[test]
    fn the_public_x_web_shortcut_groups_are_covered() {
        // Object.freeze and the three published description lists in the
        // saved r16-js-51.js web bundle. Deck/column and non-production
        // commands do not belong to the regular sheet.
        use crate::shell::go_to::{GoTo, plan};
        for (key, text) in [
            ('h', "Go to Home"),
            ('e', "Go to Explore"),
            ('n', "Go to Notifications"),
            ('r', "Go to mentions"),
            ('p', "Go to your profile"),
            ('l', "Go to your likes"),
            ('i', "Go to Lists"),
            ('m', "Go to Messages"),
            ('g', "Go to Grok"),
            ('c', "Go to Creator Studio"),
            ('f', "Go to Drafts"),
            ('t', "Go to Scheduled posts"),
            ('s', "Go to Settings"),
            ('u', "Go to user…"),
            ('b', "Go to Bookmarks"),
            ('d', "Display settings"),
        ] {
            assert!(plan(GoTo::from_letter(key).unwrap(), Some("sample")).is_some());
            let chord = format!("G then {}", key.to_ascii_uppercase());
            assert!(
                SHEET
                    .iter()
                    .any(|row| row.keys == chord && row.label == text),
                "{chord}"
            );
        }
        for (key, group) in [
            ("?", SheetGroup::Dialogs),
            ("J / K", SheetGroup::Timelines),
            ("Space", SheetGroup::Navigation),
            (".", SheetGroup::Navigation),
            ("/", SheetGroup::Navigation),
            ("N", SheetGroup::Actions),
            ("Ctrl + Enter", SheetGroup::Actions),
            ("Z", SheetGroup::Actions),
            ("I", SheetGroup::Actions),
            ("L", SheetGroup::Timelines),
            ("R", SheetGroup::Timelines),
            ("T", SheetGroup::Timelines),
            ("S", SheetGroup::Timelines),
            ("B", SheetGroup::Timelines),
            ("U", SheetGroup::Timelines),
            ("X", SheetGroup::Timelines),
            ("Enter", SheetGroup::Timelines),
            ("O", SheetGroup::Timelines),
            ("← / →", SheetGroup::Dialogs),
            ("K / Space", SheetGroup::Dialogs),
            ("M", SheetGroup::Dialogs),
        ] {
            assert!(
                SHEET
                    .iter()
                    .any(|row| row.keys == key && row.group == group),
                "{key}"
            );
        }
        assert_eq!(plan(GoTo::TopArticles, Some("sample")), None);
        for unsupported in [
            "G then A",
            "A then D",
            "A then Space",
            "A then M",
            "Ctrl + K",
            ">",
        ] {
            assert!(
                !SHEET.iter().any(|row| row.keys == unsupported),
                "{unsupported}"
            );
        }
    }

    #[test]
    fn space_and_period_carry_x_webs_page_keys() {
        // x-web's Navigation group: Space pages down, "." loads the posts
        // waiting above the timeline. Both actions exist in the shell.
        for (keys, label) in [("Space", "Page down"), (".", "Load new posts")] {
            let row = SHEET
                .iter()
                .find(|row| row.keys == keys)
                .unwrap_or_else(|| panic!("no sheet row for {keys}"));
            assert_eq!(row.label, label);
            assert_eq!(row.group, SheetGroup::Navigation);
        }
        let chords: Vec<&str> = COVERED_CHORDS.iter().map(|(chord, _)| *chord).collect();
        assert!(chords.contains(&"space"));
        assert!(chords.contains(&"."));
    }

    /// Every chord the shell registers with a key binding must have a row in
    /// the help sheet, so a new binding cannot stay invisible.
    #[test]
    fn every_registered_chord_has_a_help_row() {
        let source = include_str!("actions.rs");
        let chords: BTreeSet<&str> = source
            .match_indices("KeyBinding::new(\"")
            .filter_map(|(ix, _)| {
                let rest = source.get(ix + "KeyBinding::new(\"".len()..)?;
                rest.split('"').next()
            })
            .collect();
        assert!(!chords.is_empty(), "the binding table parsed");
        let covered: BTreeSet<&str> = COVERED_CHORDS.iter().map(|(chord, _)| *chord).collect();
        let missing: Vec<&str> = chords.difference(&covered).copied().collect();
        assert!(missing.is_empty(), "bindings with no help row: {missing:?}");
        for (_, row) in COVERED_CHORDS {
            assert!(
                SHEET.iter().any(|entry| entry.keys == *row),
                "the sheet lost the row {row:?}"
            );
        }
    }

    /// The slash key is an interceptor in the shell, not an action, and it is
    /// advertised like every other shortcut.
    #[test]
    fn the_slash_shortcut_is_listed() {
        let source = include_str!("mod.rs");
        assert!(
            source.contains("intercept_keystrokes") && source.contains("\"/\""),
            "the shell still focuses search on slash"
        );
        assert!(
            SHEET
                .iter()
                .any(|row| row.keys == "/" && row.label == "Search"),
            "the sheet lists / Search"
        );
    }

    /// The sheet prints the table, in table order, with nothing else.
    #[test]
    fn the_sheet_is_the_binding_table() {
        let rows = crate::shell::shortcuts::sheet_rows();
        let expected: Vec<(&str, &str)> = SHEET.iter().map(|row| (row.keys, row.label)).collect();
        assert_eq!(rows, expected);
    }
}
