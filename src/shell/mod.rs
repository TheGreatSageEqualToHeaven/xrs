//! Application shell coordinating responsive layout, navigation and page content.

pub(crate) mod account_menu;
pub(crate) mod actions;
pub(crate) mod bookmark_folder_menu;
mod bookmark_folder_picker;
pub(crate) mod bookmark_folder_sheet;
mod bottom_nav;
pub(crate) mod category_sheet;
pub(crate) mod collection_menu;
pub(crate) mod compose_keys;
pub(crate) mod compose_media;
pub(crate) mod compose_modal;
mod compose_thread;
pub(crate) mod confirm;
pub(crate) mod deep_link;
mod draft_posts;
pub(crate) mod edit_photos;
pub(crate) mod edit_profile;
pub(crate) mod embed_sheet;
pub(crate) mod emoji_picker;
pub(crate) mod explore_settings_sheet;
pub(crate) mod focal;
pub(crate) mod focus_return;
pub(crate) mod footer_menu;
mod gif_picker;
mod go_to;
mod go_to_user;
pub mod history;
mod home;
pub(crate) mod hover_card;
mod inline_composer;
pub(crate) mod landing;
pub(crate) mod layer;
pub mod layout;
pub(crate) mod list_members_sheet;
pub(crate) mod list_picker_sheet;
pub(crate) mod media_description;
pub(crate) mod media_viewer;
mod mem_aids;
pub(crate) mod more_menu;
pub(crate) mod nav_drawer;
pub(crate) mod note_rating;
pub(crate) mod place_search;
mod placeholder;
pub(crate) mod poll_editor;
pub(crate) mod post_menu;
pub(crate) mod profile_menu;
mod rail;
pub(crate) mod reply_audience;
pub(crate) mod schedule_dialog;
pub(crate) mod scheduled_posts;
pub(crate) mod search_settings_sheet;
mod shortcuts;
pub(crate) mod sidebar;
pub(crate) mod splash;
mod titlebar;
pub(crate) mod toast;
pub(crate) mod trend_menu;
pub(crate) mod verified_sheet;
pub(crate) mod webview;
pub(crate) mod zoom;

use crate::service;
use crate::ui::input::{InputEvent, TextInput};
use crate::ui::pages::feeds::{PostKey, ScrollKey};
use crate::ui::{
    nav::{self, Route},
    search_focus::SearchFocusTarget,
    theme, tokens,
    tokens::WithTextStyle,
};
use gpui::{
    AnyElement, AnyView, App, AppContext, Context, Div, Entity, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Render, StatefulInteractiveElement, Styled, Window, deferred, div,
    prelude::FluentBuilder,
};

/// The post the composer is rewriting, with the text it opened on.
#[derive(Debug, Clone)]
pub struct EditTarget {
    post: crate::data::Post,
    saving: bool,
}

/// The shell entity, for the free functions that answer a key outside a
/// render (the compose sheet's Tab walk and Escape).
pub struct ShellHandle(pub Entity<Shell>);

impl gpui::Global for ShellHandle {}

/// Stateful application shell entity.
#[expect(
    clippy::struct_excessive_bools,
    reason = "the shell tracks independent transient layers"
)]
pub struct Shell {
    route: Route,
    /// The pending `g` of x-web's navigation chords.
    go: go_to::GoChord,
    /// The "Go to user…" prompt behind `g u`.
    go_to_user: Entity<go_to_user::GoToUser>,
    history: history::History,
    page: Option<AnyView>,
    show_compose: bool,
    input: Entity<TextInput>,
    sidebar: Entity<sidebar::Sidebar>,
    focus_compose: bool,
    clear_compose: bool,
    compose_reply_to: Option<String>,
    /// The post id the open sheet quotes, when it is the quote composer.
    compose_quote: Option<String>,
    /// The quoted post itself, resolved for the sheet's card.
    quote_parent: Option<crate::data::Post>,
    /// The id whose quote lookup is in flight, so it runs once.
    quote_lookup: Option<String>,
    /// The post the open reply sheet answers, for its preview block.
    reply_parent: Option<crate::data::Post>,
    /// The id whose thread lookup is in flight, so the sheet spawns one.
    reply_lookup: Option<String>,
    /// The poll being built for the open sheet.
    poll: Entity<poll_editor::PollEditor>,
    /// The place the open sheet tags, once the picker has chosen one.
    compose_place: Option<crate::data::Place>,
    /// The post the open sheet edits, when it is the edit composer.
    compose_edit: Option<EditTarget>,
    /// Text the next frame puts in the editor (the edit composer's copy).
    compose_prefill: Option<String>,
    /// An existing draft being edited, so Save replaces rather than duplicates it.
    compose_draft_id: Option<draft_posts::DraftId>,
    compose_saving_draft: Option<std::rc::Rc<()>>,
    emoji: Entity<emoji_picker::EmojiPicker>,
    schedule: Entity<schedule_dialog::ScheduleDialog>,
    scheduled: Entity<scheduled_posts::ScheduledPosts>,
    places: Entity<place_search::PlaceSearch>,
    home: Entity<home::Home>,
    media_viewer: Entity<media_viewer::MediaViewer>,
    toast: Entity<toast::Toast>,
    post_menu: Entity<post_menu::PostMenu>,
    trend_menu: Entity<trend_menu::TrendMenu>,
    collection_menu: Entity<collection_menu::CollectionMenu>,
    bookmark_folder_menu: Entity<bookmark_folder_menu::FolderMenu>,
    bookmark_folder_picker: Entity<bookmark_folder_picker::FolderPicker>,
    bookmark_folder_sheet: Entity<bookmark_folder_sheet::FolderSheet>,
    note_rating_sheet: Entity<note_rating::NoteRatingSheet>,
    list_members_sheet: Entity<list_members_sheet::ListMembersSheet>,
    list_picker_sheet: Entity<list_picker_sheet::ListPickerSheet>,
    more_menu: Entity<more_menu::MoreMenu>,
    account_menu: Entity<account_menu::AccountMenu>,
    footer_menu: Entity<footer_menu::FooterMenu>,
    shortcuts: Entity<shortcuts::Shortcuts>,
    explore_settings_sheet: Entity<explore_settings_sheet::ExploreSettingsSheet>,
    /// The last frame's viewport width, so a navigation made outside a render
    /// (the rail, a menu row) can pick x-web's desktop shape.
    viewport_width: gpui::Pixels,
    search_settings_sheet: Entity<search_settings_sheet::SearchSettingsSheet>,
    /// Tab stops for the rail: logo, the eleven destinations and Post.
    rail_focus: Vec<gpui::FocusHandle>,
    /// Tab stops for the floating Chat and Grok buttons, before the logo as on
    /// x-web (its drawer buttons lead the Tab run).
    corner_focus: [gpui::FocusHandle; 2],
    /// Set once the `XRS_FOCUS` aid has placed focus.
    startup_focus_done: bool,
    /// Set once the `XRS_FOCUS_STOP` aid has focused its stop.
    focus_stop_done: bool,
    /// Set when a compose capture aid has taken the keyboard, so the sheet's
    /// keep-the-editor-focused rule does not pull it back.
    compose_focus_pinned: bool,
    /// Tab stops for the compose sheet's media toolbar.
    compose_focus: Vec<gpui::FocusHandle>,
    /// The compose sheet's Post pill: the last stop of its Tab walk.
    compose_post_focus: gpui::FocusHandle,
    thread: compose_thread::Thread,
    confirm: Entity<confirm::ConfirmDialog>,
    verified_sheet: Entity<verified_sheet::VerifiedSheet>,
    category_sheet: Entity<category_sheet::CategorySheet>,
    edit_profile: Entity<edit_profile::EditProfileModal>,
    embed_sheet: Entity<embed_sheet::EmbedSheet>,
    reply_audience: Entity<reply_audience::ReplyAudienceSheet>,
    /// The Create / Edit List sheet; pages open it through its global handle.
    list_sheet: Entity<crate::ui::pages::list_sheet::ListSheet>,
    hover_card: Entity<hover_card::HoverCard>,
    profile_menu: Entity<profile_menu::ProfileMenu>,
    /// The window's decoded-image cache, which bounds what images cost.
    images: Entity<crate::ui::image_cache::Images>,
    /// Whether the `XRS_HOVER_CARD` screenshot aid has opened its card.
    aid_hover_done: bool,
    /// Opens the Edit profile sheet once the session's profile lands; set by
    /// the `XRS_ROUTE=edit-profile` screenshot aid.
    open_editor_on_auth: bool,
    /// Whether the `XRS_OPEN_EDITOR=1` screenshot aid has opened the sheet.
    opened_editor_aid: bool,
    /// The startup splash, until the first page arrives or its budget runs out.
    splash: Option<splash::Splash>,
    /// Window-geometry observer, kept alive for the shell's life.
    bounds_subscription: Option<gpui::Subscription>,
}

impl Shell {
    /// Feeds one key press to the `g` chord.
    ///
    /// A field with focus swallows the chord entirely (x-web's rule), a
    /// second key inside the window navigates and stops the event, and any
    /// other key cancels the pending `g` so the next keystroke is normal.
    fn go_key(
        &mut self,
        keystroke: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let now = std::time::Instant::now();
        if keystroke.modifiers.modified()
            || crate::ui::input::any_focused(cx)
            || self.show_compose
            || scheduled_posts::is_open(cx)
        {
            self.go.cancel();
            return false;
        }
        let key = keystroke.key.as_str();
        // Arrows move focus between the controls x-web keeps in one group, and
        // like Tab they always bring the focus ring back.
        if matches!(key, "up" | "down" | "left" | "right") {
            crate::ui::focus_visible::note_keyboard();
        }
        if self.go.is_armed(now) {
            let mut letters = key.chars();
            let (Some(letter), None) = (letters.next(), letters.next()) else {
                self.go.cancel();
                return false;
            };
            if let Some(destination) = self.go.press(letter, now) {
                let viewer = service::viewer(cx).map(|user| user.screen_name);
                match go_to::plan(destination, viewer.as_deref()) {
                    Some(go_to::Plan::User) => {
                        self.go_to_user
                            .update(cx, |prompt, cx| prompt.open(window, cx));
                    }
                    Some(go_to::Plan::Unsent { scheduled }) => {
                        scheduled_posts::open(scheduled, window, cx);
                    }
                    Some(go_to::Plan::Navigate { route, tab }) => {
                        if let Some(tab) = tab {
                            nav::request_tab(cx, tab);
                        }
                        nav::navigate(cx, route);
                    }
                    None => return false,
                }
                return true;
            }
            return false;
        }
        match key {
            "g" => {
                self.go.arm(now);
                true
            }
            "i" => {
                nav::navigate(cx, Route::WebPage(webview::CHAT_URL.to_owned()));
                true
            }
            "z" => {
                let choice = if theme::kind(cx).is_dark() {
                    theme::ThemeChoice::Light
                } else {
                    theme::ThemeChoice::Dark
                };
                crate::prefs::apply_theme(cx, choice);
                true
            }
            _ => false,
        }
    }

    /// Creates the shell with the home timeline selected.
    #[expect(
        clippy::too_many_lines,
        reason = "the shell wires every long-lived entity and subscription in one constructor"
    )]
    pub fn new(cx: &mut App) -> Entity<Self> {
        service::start(cx);
        crate::ui::focus::install(cx);
        let input = cx.new(|cx| {
            TextInput::new(cx, "What's happening?")
                // The first stop of the sheet's Tab walk (see compose_modal).
                .tab_index(compose_modal::INPUT_STOP)
                .multiline(true)
                .composer_entities()
                .composer_media()
                // The sheet handles the editor's minimum height around attachments.
                .text_style(tokens::type_scale::TITLE())
        });
        let search = cx.new(|cx| TextInput::new(cx, "Search").tab_index(sidebar::SEARCH_STOP));
        let sidebar = cx.new(|cx| sidebar::Sidebar::new(search.clone(), cx));
        cx.set_global(sidebar::SidebarHandle(sidebar.clone()));
        let home = home::Home::new(cx);
        cx.set_global(home::HomeHandle(home.clone()));
        let media_viewer = cx.new(media_viewer::MediaViewer::new);
        cx.set_global(media_viewer::ViewerHandle(media_viewer.clone()));
        let images = crate::ui::image_cache::Images::new(cx);
        let toast = cx.new(|_| toast::Toast::new());
        cx.set_global(toast::ToastHandle(toast.clone()));
        let compose_media = compose_media::ComposeMedia::new(cx);
        cx.set_global(compose_media::ComposeMediaHandle {
            media: compose_media.clone(),
        });
        // Screenshot aid: XRS_TOAST=1 shows the copy confirmation at startup
        // (the toast stays up while the aid is set).
        if crate::dev_aid::value("XRS_TOAST").is_some_and(|value| value.trim() == "1") {
            toast::show_message(cx, "Copied to clipboard");
        }
        // A panic in the previous run left a marker; explain it once.
        if let Some(report) = crate::take_crash_report() {
            log::info!("the previous run crashed: {report}");
            toast::show_message(
                cx,
                "xrs stopped unexpectedly last time; details are in the log",
            );
        }
        let post_menu = cx.new(post_menu::PostMenu::new);
        cx.set_global(post_menu::PostMenuHandle(post_menu.clone()));
        let trend_menu = cx.new(trend_menu::TrendMenu::new);
        cx.set_global(trend_menu::TrendMenuHandle(trend_menu.clone()));
        let collection_menu = cx.new(collection_menu::CollectionMenu::new);
        cx.set_global(collection_menu::CollectionMenuHandle(
            collection_menu.clone(),
        ));
        let bookmark_folder_menu = cx.new(bookmark_folder_menu::FolderMenu::new);
        cx.set_global(bookmark_folder_menu::FolderMenuHandle(
            bookmark_folder_menu.clone(),
        ));
        let bookmark_folder_picker = cx.new(bookmark_folder_picker::FolderPicker::new);
        cx.set_global(bookmark_folder_picker::FolderPickerHandle(
            bookmark_folder_picker.clone(),
        ));
        if service::fixtures_forced(cx)
            && let Some(post_id) = crate::dev_aid::value("XRS_BOOKMARK_FOLDER_PICKER")
        {
            bookmark_folder_picker::open(&post_id, None, cx);
        }
        let bookmark_folder_sheet = cx.new(bookmark_folder_sheet::FolderSheet::new);
        cx.set_global(bookmark_folder_sheet::FolderSheetHandle(
            bookmark_folder_sheet.clone(),
        ));
        // The Community Notes rating sheet, opened from a note card's rate row.
        note_rating::install(cx);
        // A screenshot run can open the sheet on a sample note, and pin the
        // enrolled view whose rating controls a real contributor sees.
        if crate::dev_aid::value("XRS_ROUTE").as_deref() == Some("note-rating") {
            note_rating::open_aid(cx, crate::dev_aid::aid("XRS_NOTE_CONTRIBUTOR").is_some());
        }
        let note_rating_sheet = match cx.try_global::<note_rating::NoteRatingSheetHandle>() {
            Some(handle) => handle.0.clone(),
            None => cx.new(note_rating::NoteRatingSheet::new),
        };
        let list_members_sheet = cx.new(list_members_sheet::ListMembersSheet::new);
        cx.set_global(list_members_sheet::ListMembersSheetHandle(
            list_members_sheet.clone(),
        ));
        let list_picker_sheet = cx.new(list_picker_sheet::ListPickerSheet::new);
        cx.set_global(list_picker_sheet::ListPickerHandle(
            list_picker_sheet.clone(),
        ));
        let more_menu = cx.new(more_menu::MoreMenu::new);
        cx.set_global(more_menu::MoreMenuHandle(more_menu.clone()));
        let account_menu = cx.new(account_menu::AccountMenu::new);
        cx.set_global(account_menu::AccountMenuHandle(account_menu.clone()));
        let footer_menu = cx.new(footer_menu::FooterMenu::new);
        cx.set_global(footer_menu::FooterMenuHandle(footer_menu.clone()));
        let go_to_user = cx.new(go_to_user::GoToUser::new);
        let shortcuts = cx.new(|_| shortcuts::Shortcuts::new());
        cx.set_global(shortcuts::ShortcutsHandle(shortcuts.clone()));
        let rail_focus = (0..rail::FOCUS_COUNT)
            .map(|index| {
                cx.focus_handle()
                    .tab_stop(true)
                    .tab_index(index.cast_signed())
            })
            .collect();
        let compose_focus = (0..compose_modal::TOOL_COUNT)
            .map(|index| {
                crate::ui::components::tab_stop(
                    cx,
                    compose_modal::TOOL_STOP_BASE + index.cast_signed(),
                )
            })
            .collect();
        let thread = compose_thread::Thread::new(cx);
        let compose_post_focus = crate::ui::components::tab_stop(cx, compose_modal::POST_STOP);
        // x-web's Tab run opens with its Grok then Chat drawer buttons; negative
        // indices put them before the rail's logo (0).
        let corner_focus = [
            crate::ui::components::tab_stop(cx, GROK_STOP),
            crate::ui::components::tab_stop(cx, CHAT_STOP),
        ];
        let confirm = cx.new(confirm::ConfirmDialog::new);
        cx.set_global(confirm::ConfirmHandle(confirm.clone()));
        let verified_sheet = cx.new(|_| verified_sheet::VerifiedSheet::new());
        cx.set_global(verified_sheet::VerifiedHandle(verified_sheet.clone()));
        let category_sheet = cx.new(category_sheet::CategorySheet::new);
        cx.set_global(category_sheet::CategoryHandle(category_sheet.clone()));
        let edit_profile = cx.new(edit_profile::EditProfileModal::new);
        cx.set_global(edit_profile::EditProfileHandle(edit_profile.clone()));
        let embed_sheet = cx.new(|_| embed_sheet::EmbedSheet::new());
        cx.set_global(embed_sheet::EmbedSheetHandle(embed_sheet.clone()));
        let reply_audience = cx.new(|_| reply_audience::ReplyAudienceSheet::new());
        cx.set_global(reply_audience::ReplyAudienceSheetHandle(
            reply_audience.clone(),
        ));
        // The List sheet lives at window level so its scrim covers the whole
        // window, the way x-web's modal does.
        let poll = cx.new(poll_editor::PollEditor::new);
        let emoji = cx.new(emoji_picker::EmojiPicker::new);
        cx.set_global(emoji_picker::EmojiPickerHandle(emoji.clone()));
        gif_picker::install(cx);
        let schedule = cx.new(schedule_dialog::ScheduleDialog::new);
        cx.set_global(schedule_dialog::ScheduleDialogHandle(schedule.clone()));
        let scheduled = cx.new(scheduled_posts::ScheduledPosts::new);
        cx.set_global(scheduled_posts::ScheduledPostsHandle(scheduled.clone()));
        let places = cx.new(place_search::PlaceSearch::new);
        cx.set_global(place_search::PlaceSearchHandle(places.clone()));
        let list_sheet = cx.new(crate::ui::pages::list_sheet::ListSheet::new);
        cx.set_global(crate::ui::pages::list_sheet::ListSheetHandle(
            list_sheet.clone(),
        ));
        let hover_card = cx.new(hover_card::HoverCard::new);
        cx.set_global(hover_card::HoverCardHandle(hover_card.clone()));
        let profile_menu = cx.new(profile_menu::ProfileMenu::new);
        cx.set_global(profile_menu::ProfileMenuHandle(profile_menu.clone()));
        let explore_settings_sheet = cx.new(explore_settings_sheet::ExploreSettingsSheet::new);
        cx.set_global(explore_settings_sheet::ExploreSettingsSheetHandle(
            explore_settings_sheet.clone(),
        ));
        let search_settings_sheet = cx.new(search_settings_sheet::SearchSettingsSheet::new);
        cx.set_global(search_settings_sheet::SearchSettingsSheetHandle(
            search_settings_sheet.clone(),
        ));
        let mut startup = startup_view();
        // Exercise the same reply sheet from Home and Post without sending a key.
        if service::use_fixtures(cx)
            && let Some(id) = crate::dev_aid::value("XRS_FIXTURE_REPLY")
        {
            startup.route = Route::Compose {
                reply_to: Some(id),
                quote: None,
            };
        }
        // A startup route that names an x.com page (XRS_ROUTE=messages, or a
        // deep link) has no page here: the window opens it and the app starts
        // on Home behind it, exactly as a tap at runtime would leave things.
        let startup_web = webview::fixture_startup_page(theme::kind(cx))
            .or_else(|| webview::route_destination(&startup.route));
        let opens_compose = matches!(startup.route, Route::Compose { .. });
        let start_route = if let Route::Compose {
            reply_to: Some(id), ..
        } = &startup.route
            && service::use_fixtures(cx)
            && crate::dev_aid::aid("XRS_FIXTURE_REPLY_OVER_POST").is_some()
        {
            Route::Post(id.clone())
        } else if startup_web.is_some() || opens_compose {
            Route::Home
        } else {
            startup.route.clone()
        };
        // `XRS_BACK=1` pretends the startup page was reached from another one,
        // so a capture can show a page header's back arrow (a fresh launch has
        // none, like x-web's).
        let mut history = history::History::new(start_route.clone());
        if crate::dev_aid::value("XRS_BACK").is_some_and(|value| value.trim() == "1") {
            history.push(start_route.clone());
        }
        nav::set_can_go_back(cx, history.can_go_back());
        let shell = cx.new(|_| Self {
            go: go_to::GoChord::new(),
            go_to_user: go_to_user.clone(),
            route: start_route,
            history,
            opened_editor_aid: false,
            open_editor_on_auth: startup.edit_profile,
            splash: Some(splash::Splash::new()),
            bounds_subscription: None,
            page: None,
            show_compose: false,
            input: input.clone(),
            sidebar: sidebar.clone(),
            focus_compose: false,
            clear_compose: false,
            compose_reply_to: None,
            compose_quote: None,
            poll: poll.clone(),
            compose_place: None,
            compose_edit: None,
            compose_prefill: None,
            compose_draft_id: None,
            compose_saving_draft: None,
            emoji,
            schedule,
            scheduled,
            places,
            quote_parent: None,
            quote_lookup: None,
            reply_parent: None,
            reply_lookup: None,
            home,
            media_viewer,
            toast,
            post_menu,
            trend_menu,
            collection_menu,
            bookmark_folder_menu,
            bookmark_folder_picker,
            bookmark_folder_sheet,
            note_rating_sheet,
            list_members_sheet,
            list_picker_sheet,
            more_menu,
            account_menu,
            footer_menu,
            shortcuts,
            explore_settings_sheet,
            search_settings_sheet,
            viewport_width: gpui::px(0.0),
            rail_focus,
            corner_focus,
            startup_focus_done: false,
            focus_stop_done: false,
            compose_focus_pinned: false,
            compose_focus,
            compose_post_focus,
            thread,
            confirm,
            verified_sheet,
            category_sheet,
            edit_profile,
            embed_sheet,
            reply_audience,
            list_sheet,
            hover_card,
            profile_menu,
            images,
            aid_hover_done: false,
        });
        // The shell is reachable from the free functions that answer keys
        // (the compose sheet's Tab walk and Escape), the same way the floating
        // sheets publish their own entities.
        cx.set_global(ShellHandle(shell.clone()));
        // A startup route that named an x.com page opens it now, once the
        // session state is known (the handoff refuses when signed out).
        if let Some((label, url)) = startup_web {
            webview::open(&url, label, cx);
        } else if opens_compose {
            shell.update(cx, |shell, cx| shell.go(startup.route, cx));
        }

        // The slash shortcut: focus the route's search field unless a text
        // input already owns the keyboard, so a typed slash stays a character.
        let slash_shell = shell.downgrade();
        cx.intercept_keystrokes(move |event, window, cx| {
            let keystroke = &event.keystroke;
            if crate::ui::input::composer_suggestion_key(keystroke, window, cx) {
                cx.stop_propagation();
                return;
            }
            if slash_shell.upgrade().is_some_and(|shell| {
                shell.update(cx, |shell, cx| {
                    shell.thread_submit_key(keystroke, window, cx)
                })
            }) {
                cx.stop_propagation();
                return;
            }
            // A composer input has its own Escape binding for dropdowns; let
            // the shell's overlay order take precedence while composing.
            if keystroke.key == "escape"
                && !keystroke.modifiers.modified()
                && (gif_picker::is_open(cx)
                    || scheduled_posts::is_open(cx)
                    || slash_shell
                        .upgrade()
                        .is_some_and(|shell| shell.read(cx).show_compose))
                && actions::dismiss_layers(cx)
            {
                cx.stop_propagation();
                return;
            }
            if !keystroke.modifiers.modified()
                && poll_editor::length_key(keystroke.key.as_str(), window, cx)
            {
                cx.stop_propagation();
                return;
            }
            // Claim completed g chords before a single-letter binding (for
            // example n for New post or t for Repost) can take the second key.
            if let Some(shell) = slash_shell.upgrade() {
                let taken = shell.update(cx, |shell, cx| shell.go_key(keystroke, window, cx));
                if taken {
                    cx.stop_propagation();
                    return;
                }
            }
            if crate::ui::video::handle_shortcut(keystroke, window, cx) {
                cx.stop_propagation();
                return;
            }
            let slash = keystroke.key_char.as_deref() == Some("/") || keystroke.key == "/";
            if !slash || keystroke.modifiers.modified() {
                return;
            }
            if crate::ui::input::any_focused(cx) {
                return;
            }
            cx.stop_propagation();
            if let Some(shell) = slash_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.request_search_focus(cx));
            }
        })
        .detach();
        // A second launch forwards its x.com link through WM_COPYDATA; this
        // poll turns it into a route on the UI thread.
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(150))
                    .await;
                for link in crate::win32::take_pending_links() {
                    cx.update(move |cx| open_forwarded_link(&link, cx));
                }
            }
        })
        .detach();
        // Connectivity is recorded by the background fetches; the shell polls
        // the epoch so the offline banner appears and clears on its own.
        let poll_shell = shell.clone();
        cx.spawn(async move |cx| {
            let mut seen = service::connectivity_epoch();
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(2_000))
                    .await;
                let now = service::connectivity_epoch();
                if now != seen {
                    seen = now;
                    poll_shell.update(cx, |_, cx| cx.notify());
                }
            }
        })
        .detach();
        // A rate-limited page's Retry counts down to the reset X named, and
        // nothing else would repaint while it does; one tick per second is
        // enough for a countdown, and it stops once the reset has passed.
        let tick_shell = shell.clone();
        cx.spawn(async move |cx| {
            let mut shown = None;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let left = service::ratelimit::seconds_left(service::ratelimit::now_secs());
                if left != shown {
                    shown = left;
                    tick_shell.update(cx, |_, cx| cx.notify());
                }
            }
        })
        .detach();
        // Screenshot aid: open a settings dialog on the first frame.
        match crate::dev_aid::value("XRS_SEED_SETTINGS").as_deref() {
            Some("explore") => explore_settings_sheet::open(cx),
            Some("search") => search_settings_sheet::open(cx),
            _ => {}
        }
        // Probe aid: open one webview destination a moment after the first
        // frame, through the same calls the rows and menus use, so a capture
        // can exercise the web window without touching the mouse. The delay
        // lets the window exist, so the page is placed over it and painted in
        // its theme exactly as a menu click would: `row:<id>` a settings row,
        // `report:<handle>:<post id>` the post page the Report row opens.
        if let Some(spec) = crate::dev_aid::value("XRS_OPEN_WEBVIEW") {
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1_500))
                    .await;
                cx.update(|cx| open_webview_spec(&spec, cx));
            })
            .detach();
        }

        // Screenshot aid: switch the palette a few seconds in, so a capture can
        // show an open web window following the app's theme (the same path the
        // theme pills and Ctrl+Shift+L take).
        if let Some(name) = crate::dev_aid::value("XRS_THEME_SWITCH")
            && let Some(choice) = theme::ThemeChoice::from_name(&name)
        {
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(6_000))
                    .await;
                cx.update(|cx| crate::prefs::apply_theme(cx, choice));
            })
            .detach();
        }

        // Memory-run aids: a whole session's navigation, lightbox use and
        // scrolling replayed inside one process, for an outside sampler.
        mem_aids::start(cx);

        // The discovery column trims itself to the route it is showing.
        let initial_route = shell.read(cx).route.clone();
        sidebar.update(cx, |sidebar, cx| sidebar.show_route(&initial_route, cx));
        // The splash never outstays its budget, whatever the network is doing.
        let splash_shell = shell.clone();
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(splash::MAX_MS))
                .await;
            splash_shell.update(cx, Shell::retire_splash);
        })
        .detach();
        // The hover card opens from a timer, so no input event would repaint
        // the shell when it appears; its floating layer belongs to the shell.
        let card_shell = shell.clone();
        let watched_card = shell.read(cx).hover_card.clone();
        cx.observe(&watched_card, move |_, cx| {
            card_shell.update(cx, |_, cx| cx.notify());
        })
        .detach();
        let observer_shell = shell.clone();
        cx.observe_global::<nav::Navigator>(move |cx| {
            if let Some(route) = nav::take_pending(cx) {
                observer_shell.update(cx, |this, cx| this.go(route, cx));
            }
        })
        .detach();
        cx.observe(&poll, |_, cx| cx.refresh_windows()).detach();
        cx.observe(&compose_media, |_, cx| cx.refresh_windows())
            .detach();
        let submit_shell = shell.clone();
        cx.subscribe(&input, move |_, event: &InputEvent, cx| {
            if compose_keys::intent(event, false, compose_keys::Surface::Sheet)
                == Some(compose_keys::Intent::Submit)
                && submit_shell.read(cx).show_compose
            {
                submit_shell.update(cx, Shell::submit_compose);
            }
        })
        .detach();
        cx.subscribe(&search, |_, event: &InputEvent, cx| {
            if let InputEvent::Submit(text) = event {
                let route = nav::search_route(text);
                nav::navigate(cx, route);
            }
        })
        .detach();
        // j/k and Enter reach the Explore page while it is the route on
        // screen; every other page ignores them. The page owns the selection,
        // so the shell only routes the key.
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::NextPost, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.explore_selection(1, cx));
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::PreviousPost, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.explore_selection(-1, cx));
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::OpenSelected, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.explore_selection(0, cx));
            }
        });
        // Left/Right step the Explore strip's tabs, the arrow-key movement
        // x-web gives the strip.
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::NextTab, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.tab_keys(1, cx));
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::PreviousTab, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.tab_keys(-1, cx));
            }
        });
        // The timeline keys route the same way, to whichever page owns the
        // post list on screen.
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::NextPost, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.post_keys(PostKey::Next, cx));
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::PreviousPost, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.post_keys(PostKey::Previous, cx));
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::OpenSelected, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.post_keys(PostKey::Open, cx));
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::LikeSelected, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.post_keys(PostKey::Like, cx));
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::ReplySelected, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.post_keys(PostKey::Reply, cx));
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::RepostSelected, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.post_keys(PostKey::Repost, cx));
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::BookmarkSelected, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.post_keys(PostKey::Bookmark, cx));
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::ShareSelected, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.post_keys(PostKey::Share, cx));
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::ExpandMediaSelected, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| {
                    shell.post_keys(PostKey::ExpandMedia, cx);
                });
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::MuteSelected, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.post_keys(PostKey::Mute, cx));
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::BlockSelected, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.post_keys(PostKey::Block, cx));
            }
        });
        // Home/End and PageUp/PageDown scroll the timeline on whichever page
        // owns it, like the post keys above.
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::StartOfTimeline, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.scroll_keys(ScrollKey::Home, cx));
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::EndOfTimeline, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.scroll_keys(ScrollKey::End, cx));
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::PageUp, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.scroll_keys(ScrollKey::PageUp, cx));
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::PageDown, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.scroll_keys(ScrollKey::PageDown, cx));
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::ScrollUp, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.scroll_keys(ScrollKey::Up, cx));
            }
        });
        let keys_shell = shell.downgrade();
        cx.on_action(move |_: &actions::ScrollDown, cx| {
            if let Some(shell) = keys_shell.upgrade() {
                shell.update(cx, |shell, cx| shell.scroll_keys(ScrollKey::Down, cx));
            }
        });
        if let Some(bus) = service::bus(cx) {
            // The rail account cell reads the auth state on every render.
            let auth_shell = shell.clone();
            cx.subscribe(&bus, move |_, event: &service::ServiceEvent, cx| {
                match event {
                    // The rail account cell reads the auth state on every render.
                    service::ServiceEvent::Auth(state) => {
                        let signed_in = state.is_logged_in();
                        let profile = matches!(&**state, service::AuthState::LoggedIn(Some(_)));
                        auth_shell.update(cx, |this, cx| {
                            this.open_startup_editor(signed_in, profile, cx);
                            cx.notify();
                        });
                    }
                    // The new account starts on its own home timeline; the
                    // feeds refetch themselves from the switch event.
                    service::ServiceEvent::SessionSwitched => {
                        auth_shell.update(cx, Self::start_switched_session);
                    }
                    // X web explains a refused follow in a toast and leaves the
                    // pill where it was; the store already rolled it back.
                    service::ServiceEvent::Follow {
                        handle,
                        following,
                        outcome: service::FollowOutcome::Failed(_),
                    } => toast::show_message(
                        cx,
                        &if *following {
                            format!("Couldn't follow @{handle}")
                        } else {
                            format!("Couldn't unfollow @{handle}")
                        },
                    ),
                    // A refused profile edit keeps the sheet open; the
                    // toast says why X turned it down.
                    service::ServiceEvent::Profile {
                        outcome: service::ProfileOutcome::Failed(_),
                    } => toast::show_message(cx, "Couldn't update your profile"),
                    // A mute, block or unblock explains itself with x-web's
                    // own sentence, applied or refused; the views redraw from
                    // the moderation store.
                    service::ServiceEvent::Moderation { action, applied } => {
                        toast::show_message(
                            cx,
                            if *applied {
                                action.applied_message()
                            } else {
                                action.failed_message()
                            },
                        );
                    }
                    // A media upload X refused: the tray tile shows the red
                    // state, and the toast says why.
                    service::ServiceEvent::PostMedia {
                        update: service::MediaUploadUpdate::Failed(reason),
                        ..
                    } => toast::show_message(cx, &format!("Couldn't upload that media: {reason}")),
                    // A list, community or settings write the shell does not
                    // own: the page that started it reloads, and a failure is
                    // explained here.
                    service::ServiceEvent::Write { outcome, label } => {
                        if let Err(reason) = outcome {
                            toast::show_message(cx, &format!("{label} failed: {reason}"));
                        }
                    }
                    service::ServiceEvent::Follow { .. }
                    | service::ServiceEvent::Mutation { .. }
                    | service::ServiceEvent::PostHidden(_)
                    | service::ServiceEvent::PostUnhidden(_)
                    | service::ServiceEvent::Profile { .. }
                    | service::ServiceEvent::ProfileProgress { .. }
                    | service::ServiceEvent::BookmarkFolderChanged(_)
                    | service::ServiceEvent::SearchSettingsChanged
                    | service::ServiceEvent::TrendFeedback { .. }
                    | service::ServiceEvent::PostMedia { .. } => {}
                }
            })
            .detach();
        }
        shell
    }
}

#[cfg(test)]
mod offline_tests {
    use super::offline_banner_shown;

    #[test]
    fn the_offline_strip_only_shows_while_signed_in() {
        assert!(offline_banner_shown(true, false));
        // An answer clears it.
        assert!(!offline_banner_shown(false, false));
        // The landing has its own explanation, so the strip would only repeat
        // the loss over the sign-in page.
        assert!(!offline_banner_shown(true, true));
    }
}

#[cfg(test)]
mod title_tests {
    use super::{document_title, window_title};
    use crate::data::User;
    use crate::ui::nav::Route;

    #[test]
    fn a_post_title_quotes_the_whole_text() {
        // The live title (a captured x-web reference) is the author, ' on X: "',
        // the post text verbatim and ' / X'; nothing is clipped, so a long
        // post keeps every character.
        let long = "x".repeat(300);
        let focal = crate::shell::focal::FocalPost {
            id: String::from("9"),
            author: String::from("Ada"),
            text: long.clone(),
        };
        assert_eq!(
            window_title(
                &Route::Post(String::from("9")),
                None,
                Some(&focal),
                crate::data::BadgeCounts::default()
            ),
            format!("Ada on X: \"{long}\" / X")
        );
        // Quotes and line breaks inside the text stay as posted.
        let quoted = crate::shell::focal::FocalPost {
            text: String::from("He said \"hi\"\nthen left"),
            ..focal
        };
        assert_eq!(
            window_title(
                &Route::Post(String::from("9")),
                None,
                Some(&quoted),
                crate::data::BadgeCounts::default()
            ),
            "Ada on X: \"He said \"hi\"\nthen left\" / X"
        );
    }

    #[test]
    fn unread_totals_prefix_the_title_across_pages_and_clear_when_all_read() {
        use crate::data::BadgeCounts;

        for (notifications, dms, prefix) in [
            (3, 2, "(5) "),
            (0, 2, "(2) "),
            (3, 0, "(3) "),
            (0, 0, ""),
            (-1, 2, "(2) "),
            (120, 0, "(120) "),
        ] {
            let unread = BadgeCounts { notifications, dms };
            for (route, page) in [
                (Route::Home, "Home / X"),
                (Route::Notifications, "Notifications / X"),
                (Route::Explore, "Explore / X"),
            ] {
                assert_eq!(
                    window_title(&route, None, None, unread),
                    format!("{prefix}{page}")
                );
            }
        }
    }

    #[test]
    fn individual_badges_stay_separate_even_as_the_window_title_adds_them() {
        use crate::data::BadgeCounts;
        use crate::ui::components::badge::{badge_label, route_count};

        let unread = BadgeCounts {
            notifications: 120,
            dms: 2,
        };
        let chat = Route::WebPage(crate::shell::webview::CHAT_URL.to_owned());
        assert_eq!(route_count(&chat, unread), Some(2));
        assert_eq!(route_count(&Route::Home, unread), None);
        assert_eq!(
            route_count(&Route::Notifications, unread)
                .map(badge_label)
                .as_deref(),
            Some("99+")
        );
        assert_eq!(
            window_title(&Route::Notifications, None, None, unread),
            "(122) Notifications / X"
        );
    }

    #[test]
    fn the_window_title_names_the_route_like_x_web() {
        assert_eq!(document_title(&Route::Home, None, None), "Home / X");
        assert_eq!(
            document_title(&Route::Notifications, None, None),
            "Notifications / X"
        );
        assert_eq!(
            document_title(&Route::Search(String::from("rust")), None, None),
            "rust - Search / X"
        );
        assert_eq!(
            document_title(&Route::Profile(String::from("ada")), None, None),
            "@ada / X"
        );
        assert_eq!(
            document_title(&Route::Bookmarks, None, None),
            "Bookmarks / X"
        );
        assert_eq!(document_title(&Route::History, None, None), "History / X");
        let me = User {
            name: String::from("Ada Lovelace"),
            screen_name: String::from("ada"),
            ..Default::default()
        };
        assert_eq!(
            document_title(&Route::Profile(String::new()), Some(&me), None),
            "Ada Lovelace (@ada) / X"
        );
        assert_eq!(
            document_title(&Route::Profile(String::new()), None, None),
            "Profile / X"
        );
        // A handle that arrives with its @ keeps a single one.
        assert_eq!(
            document_title(&Route::Profile(String::from("@ada")), None, None),
            "@ada / X"
        );
        // A post page titles itself from the focal post it reported.
        let focal = crate::shell::focal::FocalPost {
            id: String::from("9"),
            author: String::from("Ada"),
            text: String::from("Hello"),
        };
        assert_eq!(
            document_title(&Route::Post(String::from("9")), None, Some(&focal)),
            "Ada on X: \"Hello\" / X"
        );
        assert_eq!(
            document_title(&Route::Post(String::from("10")), None, Some(&focal)),
            "Post / X"
        );
    }
}

impl Shell {
    /// Points focus at the editor once on opening; later frames keep the stop
    /// the user chose, including stops in the poll or an attachment popup.
    fn focus_compose_if_needed(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.show_compose {
            return;
        }
        // An open Discard question owns the keyboard, and a capture aid may
        // have pinned one of the sheet's other stops: neither may be pulled
        // back to the editor.
        if self.compose_focus_pinned
            || confirm::is_open(cx)
            || compose_media::alt_open(cx)
            || self.compose_post_focus.is_focused(window)
            || self
                .compose_focus
                .iter()
                .any(|stop| stop.is_focused(window))
            || compose_media::tray_stops(cx)
                .iter()
                .any(|stop| stop.is_focused(window))
        {
            return;
        }
        if self.focus_compose {
            self.input.update(cx, |input, cx| input.focus(window, cx));
            self.focus_compose = false;
        }
    }
    /// Opens the `XRS_HOVER_CARD` screenshot card once the handle resolves.
    ///
    /// A card opened from the hover timer alone never reached a paint pass, so
    /// the shell opens it during a render; the handle is retried until the
    /// fixtures or the session can answer it.
    fn open_startup_hover(&mut self, cx: &mut Context<'_, Self>) {
        if self.aid_hover_done {
            return;
        }
        let Some(handle) = hover_card::startup_handle() else {
            return;
        };
        let position = hover_card::startup_position()
            .unwrap_or_else(|| gpui::point(gpui::px(320.0), gpui::px(240.0)));
        if hover_card::aid_open(&handle, position, cx) {
            self.aid_hover_done = true;
        }
    }
    /// The page layout for the current breakpoint: the Android-style bars on
    /// compact windows, the rail and sidebar on desktop.
    fn page_layout(
        &mut self,
        mode: layout::Breakpoint,
        pal: theme::Pal,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Div {
        let body = div().flex_1().min_w_0().min_h_0().flex();
        if mode == layout::Breakpoint::Compact {
            // Android-style: top bar above the page, bottom bar below it, and
            // the compose FAB floating above the bottom bar.
            return body
                .flex_col()
                .relative()
                .when(!bottom_nav::hides_phone_top_bar(&self.route), |el| {
                    el.child(bottom_nav::top_bar(&self.route, pal, window, cx))
                })
                .child(center_view(
                    &self.home,
                    &mut self.page,
                    &self.route,
                    mode,
                    window,
                    cx,
                ))
                .child(bottom_nav::bottom_nav(&self.route, pal, window, cx))
                // Messages, conversations and settings fill the bottom edge,
                // so Android hides the floating compose button there.
                .when(
                    !bottom_nav::hides_compose_fab(&self.route)
                        && !matches!(
                        self.route,
                        Route::Bookmarks | Route::Lists | Route::Post(_)
                    ),
                    |el| el.child(bottom_nav::compose_fab_button(pal)),
                )
                // The avatar's navigation drawer sits over everything, local to
                // this stack so its absolute box fills the page area.
                .when(nav_drawer::is_open(), |el| {
                    el.child(nav_drawer::panel(&self.route, pal))
                });
        }
        // Desktop: x-web's centred group of rail, timeline and discovery column
        // (home.png, home-wide.png). The inset comes from the shared layout fn,
        // so the rail and column sit where the web client puts them at every
        // width instead of relying on the flex row's leftovers.
        let width = window.viewport_size().width;
        let shows_sidebar = layout::shows_sidebar(width) && !layout::hides_sidebar(&self.route);
        let mut row = body.child(
            div()
                .flex_none()
                .ml(layout::group_inset(width, mode, &self.route))
                .when(layout::rail_gap(width, mode, &self.route), |el| {
                    el.mr(tokens::size::RAIL_GAP())
                })
                .child(rail::rail(
                    &self.route,
                    mode == layout::Breakpoint::Wide,
                    pal,
                    &self.rail_focus,
                    window,
                    cx,
                )),
        );
        row = row.child(center_view(
            &self.home,
            &mut self.page,
            &self.route,
            mode,
            window,
            cx,
        ));
        if shows_sidebar {
            // x-web squeezes the discovery column, not the timeline, when the
            // window is just wide enough for both (a 1100px window shows a
            // ~290px column, not a clipped one).
            row = row.child(
                div()
                    .id("discovery-content")
                    .role(gpui::Role::Complementary)
                    .aria_label("Discovery")
                    .accessibility_id("xrs-discovery")
                    .ml(layout::sidebar_gap(width, mode))
                    .h_full()
                    .w(layout::sidebar_width(width, mode))
                    .flex_none()
                    .child(self.sidebar.clone()),
            );
        }
        // The floating Chat and Grok buttons follow the discovery column.
        if layout::shows_sidebar(width) {
            row = row.children(corner_buttons(
                width,
                mode,
                &self.route,
                pal,
                &self.corner_focus,
                window,
            ));
        }
        row
    }
}

/// The floating buttons' Tab indices: before the rail's logo at 0, as x-web's
/// drawer buttons lead its run.
pub(crate) const GROK_STOP: isize = -2;
pub(crate) const CHAT_STOP: isize = -1;

/// Lays out the two floating corner buttons: x-web drops them on narrow
/// windows (home-narrow.png) but keeps them on the split views. Each opens
/// x.com's page for its surface in the signed-in webview, the way every
/// Messages and Grok entry does.
fn corner_buttons(
    width: gpui::Pixels,
    mode: layout::Breakpoint,
    route: &Route,
    pal: theme::Pal,
    focus: &[gpui::FocusHandle; 2],
    window: &Window,
) -> Vec<AnyElement> {
    // The buttons dock against the discovery column's right edge; without a
    // column they sit at the plain 16px inset.
    let right = layout::sidebar_right_edge(width, mode, route)
        .map_or(tokens::space::LG(), |edge| width - edge);
    let (chat, grok) = layout::corner_button_bottoms();
    vec![
        corner_button(
            "drawer-grok",
            crate::ui::icons::Icon::Grok,
            right,
            grok,
            pal,
            CornerButton::Grok,
            &focus[0],
            window,
        ),
        corner_button(
            "drawer-chat",
            crate::ui::icons::Icon::Messages,
            right,
            chat,
            pal,
            CornerButton::Messages,
            &focus[1],
            window,
        ),
    ]
}

/// The soft pop x-web's floating corner buttons carry over the page.
fn drawer_shadow() -> Vec<gpui::BoxShadow> {
    let color = tokens::shadow::MENU_COLOR.into();
    vec![
        gpui::BoxShadow::new(
            tokens::shadow::MENU_OFFSET(),
            tokens::shadow::MENU_OFFSET(),
            color,
        )
        .blur_radius(tokens::shadow::MENU_BLUR()),
    ]
}

/// Which x.com page a corner button opens.
#[derive(Clone, Copy)]
enum CornerButton {
    Messages,
    Grok,
}

/// One round corner button, docked at its slot's bottom offset.
///
/// It is the first stop in the Tab run (x-web's drawer buttons come before the
/// rail), takes the keyboard focus ring, and opens its page in the signed-in
/// webview on Enter or Space as well as on a click.
#[expect(
    clippy::too_many_arguments,
    reason = "a docked button needs its id, glyph, offsets, palette, target and focus"
)]
fn corner_button(
    id: &'static str,
    icon: crate::ui::icons::Icon,
    right: gpui::Pixels,
    bottom: gpui::Pixels,
    pal: theme::Pal,
    opens: CornerButton,
    focus: &gpui::FocusHandle,
    window: &Window,
) -> AnyElement {
    let activate: std::rc::Rc<dyn Fn(&mut App)> =
        std::rc::Rc::new(move |cx: &mut App| match opens {
            CornerButton::Messages => webview::open(webview::CHAT_URL, "Chat", cx),
            CornerButton::Grok => webview::open(webview::GROK_URL, "Grok", cx),
        });
    let clicked = std::rc::Rc::clone(&activate);
    let keyed = std::rc::Rc::clone(&activate);
    // The ring helper makes its element a positioning context, so the ring goes
    // on the circle and the absolute placement on a wrapper around it.
    let circle = div()
        .id(id)
        .size(tokens::size::DRAWER_BUTTON())
        .rounded_full()
        .bg(pal.card_bg())
        .border_1()
        .border_color(pal.border)
        .shadow(drawer_shadow())
        .flex()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(pal.hover))
        // A pointer click must not paint the keyboard ring.
        .on_mouse_down(MouseButton::Left, |_, _, _| {
            crate::ui::focus_visible::note_pointer();
        })
        .on_click(move |_, _, cx| clicked(cx))
        .on_key_down(move |event, _, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                keyed(cx);
                cx.stop_propagation();
            }
        })
        .child(crate::ui::icons::icon_el(icon, pal.fg, tokens::icon::NAV()));
    div()
        .absolute()
        .right(right)
        .bottom(bottom)
        .child(crate::ui::components::track_focus_ring(
            circle,
            Some(focus),
            window,
            pal,
        ))
        .into_any_element()
}
/// The window title x-web puts in the browser tab for a route ("Home / X",
/// "Notifications / X", "@ada / X", ...). The shell owns it so a screenshot or
/// a taskbar entry names the page the way the web client does.
/// Whether the offline strip is drawn: only with a dead connection, and never
/// over the signed-out landing, which explains itself and offers sign-in.
fn offline_banner_shown(is_offline: bool, on_landing: bool) -> bool {
    is_offline && !on_landing
}

/// The offline strip under the titlebar: shown while the last network call
/// could not reach X, and cleared by the next answer (the badge poll retries
/// every two minutes; Retry asks at once).
fn offline_banner(pal: theme::Pal, cx: &mut Context<'_, Shell>) -> Option<AnyElement> {
    if !offline_banner_shown(service::is_offline(), landing::state(cx).is_some()) {
        return None;
    }
    Some(
        div()
            .id("offline-banner")
            .w_full()
            .h(tokens::size::OFFLINE_BANNER())
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .gap(tokens::space::SM())
            .px(tokens::space::LG())
            .bg(pal.hover)
            .border_b_1()
            .border_color(pal.divider)
            .child(crate::ui::icons::icon_el(
                crate::ui::icons::Icon::Globe,
                pal.fg_secondary,
                tokens::icon::SM(),
            ))
            .child(
                div()
                    .with_text(tokens::type_scale::BODY())
                    .text_color(pal.fg_secondary)
                    .child("You're offline. xrs will keep trying; check your connection."),
            )
            .child(
                div()
                    .id("offline-retry")
                    .with_text(tokens::type_scale::BODY())
                    .cursor_pointer()
                    .font_weight(tokens::weight::BOLD)
                    .text_color(pal.accent)
                    .hover(Styled::underline)
                    .on_click(cx.listener(|this, _, _, cx| {
                        // The two things a lost connection left stale: the
                        // timeline the reader is on and the unread badge.
                        log::info!("offline strip: Retry refreshes the timeline and the badge");
                        this.home.update(cx, home::Home::refresh);
                        service::badge::refresh(cx);
                    }))
                    .child("Retry"),
            )
            .into_any_element(),
    )
}

/// The native window title. Like the desktop x-web bundle's page title, it
/// prefixes the sum of unread Notifications and Messages on every page.
pub fn window_title(
    route: &Route,
    viewer: Option<&crate::data::User>,
    focal: Option<&focal::FocalPost>,
    unread: crate::data::BadgeCounts,
) -> String {
    let page = document_title(route, viewer, focal);
    let count = unread_total(unread);
    if count > 0 {
        format!("({count}) {page}")
    } else {
        page
    }
}

fn unread_total(unread: crate::data::BadgeCounts) -> i64 {
    unread
        .notifications
        .max(0)
        .saturating_add(unread.dms.max(0))
}

pub fn document_title(
    route: &Route,
    viewer: Option<&crate::data::User>,
    focal: Option<&focal::FocalPost>,
) -> String {
    match route {
        Route::Home | Route::Back => String::from("Home / X"),
        Route::Explore => String::from("Explore / X"),
        Route::Search(query) => format!("{query} - Search / X"),
        Route::Notifications => String::from("Notifications / X"),
        Route::NotificationView { title, .. } => format!("{title} / X"),
        Route::WebPage(url) if webview::is_chat_page(url) => String::from("X"),
        Route::WebPage(_) => String::from("x.com"),
        Route::Grok => String::from("Grok / X"),
        Route::Bookmarks => String::from("Bookmarks / X"),
        Route::History => String::from("History / X"),
        Route::Communities => String::from("Communities / X"),
        Route::CommunitiesDiscover => String::from("Discover Communities / X"),
        Route::Lists => String::from("Lists / X"),
        Route::Community(_) | Route::CommunityPeople { .. } => String::from("Community / X"),
        Route::List(_) => String::from("List / X"),
        Route::ListMembers(_) => String::from("List members / X"),
        Route::ListSubscribers(_) => String::from("List followers / X"),
        Route::Connections { screen_name, tab } => {
            format!("@{screen_name} - {} / X", tab.label())
        }
        Route::ProfileLists(handle) => format!("@{handle} - Lists / X"),
        Route::AboutAccount(handle) => format!("@{handle} - About / X"),
        Route::Premium => String::from("Premium / X"),
        Route::Follow => String::from("Follow / X"),
        Route::Calls => String::from("Calls / X"),
        Route::Settings | Route::SettingsSection(_) => String::from("Settings / X"),
        Route::ExploreSettings => String::from("Explore settings / X"),
        Route::Engagements(_) => String::from("Post engagements / X"),
        Route::ExploreLocations => String::from("Locations / X"),
        Route::Post(id) => focal
            .filter(|focal| focal.id == *id)
            .map_or_else(|| String::from("Post / X"), focal::title),
        Route::Compose { .. } => String::from("Post / X"),
        Route::Profile(handle) if handle.is_empty() => viewer.map_or_else(
            || String::from("Profile / X"),
            |user| format!("{} (@{}) / X", user.name, user.screen_name),
        ),
        Route::Profile(handle) => format!("@{} / X", handle.trim_start_matches('@')),
    }
}

impl Shell {
    /// Advances the startup splash: it fades out once the home timeline has
    /// posts, and is dropped when its budget or fade runs out.
    fn tick_splash(&mut self, cx: &mut Context<'_, Self>) {
        let Some(splash) = self.splash else {
            return;
        };
        if splash.ended() {
            self.splash = None;
            return;
        }
        if splash.ending() {
            return;
        }
        let ready = self.home.read(cx).has_posts(cx);
        if ready || splash.elapsed() >= std::time::Duration::from_millis(splash::MAX_MS) {
            self.retire_splash(cx);
        }
    }

    /// Ends the splash now under reduced motion, otherwise starts its fade and
    /// removes it when that finishes.
    fn retire_splash(&mut self, cx: &mut Context<'_, Self>) {
        if crate::prefs::reduce_motion(cx) {
            self.splash = None;
            cx.notify();
            return;
        }
        let Some(splash) = self.splash.as_mut() else {
            return;
        };
        if splash.ending() {
            return;
        }
        splash.begin_end();
        cx.spawn(async move |shell, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(splash::FADE_MS))
                .await;
            shell
                .update(cx, |shell, cx| {
                    shell.splash = None;
                    cx.notify();
                })
                .ok();
        })
        .detach();
    }
}

/// Registers shell actions and shortcuts.
pub fn init(cx: &mut App) {
    actions::bind_keys(cx);
    confirm::bind_keys(cx);
    bookmark_folder_menu::bind_keys(cx);
    bookmark_folder_picker::bind_keys(cx);
    bookmark_folder_sheet::bind_keys(cx);
    crate::ui::pages::history::bind_keys(cx);
    category_sheet::bind_keys(cx);
    edit_profile::bind_keys(cx);
    media_viewer::bind_keys(cx);
    post_menu::bind_keys(cx);
    more_menu::bind_keys(cx);
    account_menu::bind_keys(cx);
    crate::ui::pages::settings::bind_keys(cx);
    footer_menu::bind_keys(cx);
}

impl Shell {
    /// Applies pending compose-sheet input requests: clears the field after a
    /// post and keeps it focused while the sheet is open.
    /// Resolves the post a reply sheet is answering, for its preview block.
    ///
    /// The sheet opens from a route that carries only the post id, so the parent
    /// comes from the same thread query the detail page uses; a stale answer is
    /// ignored by matching the id.
    fn sync_reply_parent(&mut self, cx: &mut Context<'_, Self>) {
        // A live post cannot be resolved before the session installs the API
        // client; waiting a frame prevents a fixture thread from answering for
        // an x.com id (the quote's permalink would then name the wrong post).
        let fixtures = crate::dev_aid::value("XRS_FIXTURES").as_deref() == Some("1");
        if !fixtures && service::client(cx).is_none() {
            return;
        }
        // The quote composer resolves the quoted post instead of a parent.
        if let Some(id) = self
            .show_compose
            .then(|| self.compose_quote.clone())
            .flatten()
        {
            self.reply_lookup = None;
            self.reply_parent = None;
            if self.quote_lookup.as_deref() == Some(id.as_str()) {
                return;
            }
            self.quote_lookup = Some(id.clone());
            self.quote_parent = None;
            self.input.update(cx, |input, cx| {
                input.set_placeholder("Add a comment", cx);
            });
            let task = service::fetch_post_thread(&id, None, cx);
            cx.spawn(async move |this, cx| {
                let Ok(page) = task.await else {
                    return;
                };
                let quoted = page
                    .posts
                    .iter()
                    .find(|post| post.id == id)
                    .cloned()
                    .or_else(|| page.posts.first().cloned());
                this.update(cx, |shell, cx| {
                    shell.quote_parent = quoted;
                    cx.notify();
                })
                .ok();
            })
            .detach();
            return;
        }
        self.quote_lookup = None;
        self.quote_parent = None;
        let Some(id) = self
            .show_compose
            .then(|| self.compose_reply_to.clone())
            .flatten()
        else {
            self.reply_lookup = None;
            self.reply_parent = None;
            self.input.update(cx, |input, cx| {
                input.set_placeholder("What's happening?", cx);
            });
            return;
        };
        if self.reply_lookup.as_deref() == Some(id.as_str()) {
            return;
        }
        self.reply_lookup = Some(id.clone());
        self.reply_parent = None;
        self.input.update(cx, |input, cx| {
            input.set_placeholder("Post your reply", cx);
        });
        let task = service::fetch_post_thread(&id, None, cx);
        cx.spawn(async move |this, cx| {
            let Ok(page) = task.await else {
                return;
            };
            let parent = page.posts.iter().find(|post| post.id == id).cloned();
            this.update(cx, |shell, cx| {
                shell.reply_parent = parent;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The permalink `CreateTweet` attaches for a quote.
    ///
    /// X resolves `attachment_url` into the quoted card; the author's handle
    /// makes the canonical `/handle/status/id` form, and `i` is the fallback
    /// while the quoted post is still loading.
    fn quote_permalink(&self) -> Option<String> {
        let id = self.compose_quote.as_deref()?;
        let handle = self
            .quote_parent
            .as_ref()
            .map(|post| post.author.screen_name.as_str())
            .filter(|handle| !handle.is_empty())
            .unwrap_or("i");
        Some(format!("https://x.com/{handle}/status/{id}"))
    }

    fn sync_compose_input(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        // The edit composer opens on the post's own text; it goes in here
        // because replacing an input's text needs the window.
        if let Some(text) = self.compose_prefill.take() {
            self.input
                .update(cx, |input, cx| input.set_text(&text, window, cx));
        }
        if self.clear_compose {
            self.input.update(cx, |input, cx| input.clear(window, cx));
            self.clear_compose = false;
        }
        // Screenshot aid: `XRS_COMPOSE_TEXT` seeds the open sheet once, so the
        // counter and the enabled Post pill can be captured without typing.
        thread_local! {
            static COMPOSE_TEXT_SPENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        }
        if self.show_compose
            && !COMPOSE_TEXT_SPENT.with(|spent| spent.replace(true))
            && let Some(text) = crate::dev_aid::value("XRS_COMPOSE_TEXT")
        {
            self.input
                .update(cx, |input, cx| input.set_text(&text, window, cx));
        }
        self.focus_compose_if_needed(window, cx);
        self.compose_capture_aids(window, cx);
        self.focus_new_thread_row(window, cx);
    }

    /// Screenshot aids for the open sheet.
    ///
    /// `XRS_COMPOSE_FOCUS=editor|tool:<0-7>|post` puts the keyboard on one of
    /// the sheet's stops once, so its focus ring paints without a Tab;
    /// `XRS_COMPOSE_DISCARD=1` raises the Discard question over the seeded
    /// text, so the dialog can be captured (and, with the aid above, in a
    /// scheme or at a text scale).
    fn compose_capture_aids(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.show_compose {
            return;
        }
        thread_local! {
            static AIDS_SPENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        }
        if AIDS_SPENT.with(|spent| spent.replace(true)) {
            return;
        }
        // Whatever the aid focuses, the editor must not take it back.
        self.compose_focus_pinned = crate::dev_aid::aid("XRS_COMPOSE_FOCUS").is_some()
            || crate::dev_aid::aid("XRS_COMPOSE_DISCARD").is_some();
        if let Some(what) = crate::dev_aid::value("XRS_COMPOSE_FOCUS") {
            crate::ui::focus_visible::note_keyboard();
            match what.trim() {
                "editor" => self.input.update(cx, |input, cx| input.focus(window, cx)),
                "post" => window.focus(&self.compose_post_focus, cx),
                // Exercise the first tray Tab stop without sending a key.
                "tray" => self.compose_focus_step(true, window, cx),
                other => {
                    if let Some(ix) = other
                        .trim()
                        .strip_prefix("tool:")
                        .and_then(|index| index.parse::<usize>().ok())
                        && let Some(focus) = self.compose_focus.get(ix)
                    {
                        window.focus(focus, cx);
                    }
                }
            }
        }
        // `XRS_COMPOSE_ATTACH=poll|emoji|schedule|place` opens one attachment
        // surface (and `XRS_SCHEDULED=1` the Unsent posts sheet), so each can
        // be captured without driving the window.
        match crate::dev_aid::value("XRS_COMPOSE_ATTACH").as_deref() {
            Some("poll")
                if self.compose_kind().allows(compose_modal::Tool::Poll)
                    && compose_media::handle(cx).is_none_or(|tray| tray.read(cx).is_empty()) =>
            {
                self.poll.update(cx, |poll, cx| poll.open(window, cx));
            }
            Some("emoji") => {
                let viewport = window.viewport_size();
                let at = gpui::point(
                    viewport.width * 0.5 - tokens::size::EMOJI_PICKER() / 2.0,
                    viewport.height * 0.5 + tokens::size::EMOJI_PICKER_HEIGHT() * 0.5,
                );
                let input = self.input.clone();
                self.emoji
                    .update(cx, |emoji, cx| emoji.open(input, at, window, cx));
            }
            Some("thread") => self.seed_thread_fixture(window, cx),
            Some("schedule") => schedule_dialog::open(window, cx),
            Some("gif") if self.poll.read(cx).visible_choices() == 0 => {
                gif_picker::open(window, cx);
            }
            Some("place") => place_search::open(window, cx),
            _ => {}
        }
        open_unsent_aid(window, cx);
        if crate::dev_aid::value("XRS_COMPOSE_DISCARD").is_some_and(|value| value.trim() == "1")
            && !self.input.read(cx).is_empty()
        {
            let shell = cx.entity();
            confirm::ask(
                "Discard post?",
                Some("You have unsaved changes. Do you want to discard them?"),
                "Discard",
                true,
                move |cx| {
                    if let Some(window) = cx.active_window() {
                        window
                            .update(cx, |_, window, cx| {
                                shell.update(cx, |this, cx| this.discard_compose(window, cx));
                            })
                            .ok();
                    }
                },
                cx,
            );
        }
    }

    /// Remembers the window's place and size for the next launch.
    fn watch_window_bounds(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.bounds_subscription.is_some() {
            return;
        }
        self.bounds_subscription = Some(cx.observe_window_bounds(window, |_, window, cx| {
            let state = crate::prefs::window_state(window, cx);
            crate::prefs::remember_window(cx, state);
        }));
        // The first launch records the default geometry too, so a machine
        // that never moves the window still remembers it.
        let state = crate::prefs::window_state(window, cx);
        crate::prefs::remember_window(cx, state);
    }
}

impl Shell {
    /// The slash shortcut: focus the search field the current route owns.
    ///
    /// Search results own the header pill, Explore its own pill, and every
    /// other route the discovery column's pill. The key interceptor only
    /// calls this while no text input has focus, so a typed slash stays a
    /// character.
    fn request_search_focus(&mut self, cx: &mut App) {
        let target = match &self.route {
            Route::Search(_) => SearchFocusTarget::Page,
            Route::Explore => SearchFocusTarget::Explore,
            _ => SearchFocusTarget::Sidebar,
        };
        crate::ui::search_focus::request(cx, target);
    }
}

impl Shell {
    /// The compose sheet layer, when the sheet is open.
    fn compose_layer(
        &mut self,
        pal: theme::Pal,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<AnyElement> {
        if !self.show_compose {
            return None;
        }
        let input = self.input.clone();
        let draft = self.compose_draft(cx);
        let used = crate::data::post_length::weighted_length(&draft.text);
        let user = service::viewer(cx).unwrap_or_else(crate::data::fixtures::me);
        self.sync_reply_parent(cx);
        let shell = cx.entity();
        let post_shell = shell.clone();
        let draft_shell = shell.clone();
        let kind = self.compose_kind();
        let threading = !self.thread.rows.is_empty();
        let enabled = draft.can_publish_with_length(Self::compose_media_ready(cx), used)
            && self.thread_ready(cx)
            && self.compose_edit.as_ref().is_none_or(|edit| !edit.saving);
        let body = Some(self.attachments(pal, window, cx));
        let tool: compose_modal::ToolHandler = std::rc::Rc::new(move |index, at, window, cx| {
            draft_shell.update(cx, |this, cx| this.compose_tool(index, at, window, cx));
        });
        let drafts: compose_modal::SheetHandler =
            std::rc::Rc::new(|window, cx| scheduled_posts::open(false, window, cx));
        Some(
            compose_modal::overlay(
                input,
                &user,
                self.reply_parent.as_ref(),
                self.quote_parent.as_ref(),
                pal,
                used,
                compose_modal::SheetExtra {
                    body,
                    poll_choices: self.poll.read(cx).visible_choices(),
                    enabled,
                    kind,
                    tool: (!threading).then_some(tool),
                    threading,
                    scroll: threading.then(|| self.thread.scroll.clone()),
                    drafts: (!threading).then_some(drafts),
                },
                &self.compose_focus,
                &self.compose_post_focus,
                window,
                move |_, cx| {
                    compose_modal::dismiss(cx);
                },
                move |_, cx| {
                    post_shell.update(cx, Shell::submit_compose);
                },
            )
            .into_any_element(),
        )
    }
}

impl Shell {
    /// Closes the compose sheet and hands the keyboard back to the stop that
    /// opened it (the rail's Post pill, or the phone's compose button).
    fn close_compose(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) {
        self.show_compose = false;
        self.reset_compose(cx);
        focus_return::restore(cx);
        cx.notify();
    }

    /// Escape with unsaved text: the question's Discard answer clears the
    /// draft and closes the sheet.
    fn discard_compose(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.close_compose(window, cx);
    }

    /// The Post pill's action, shared by the pointer click and the pill's own
    /// Enter/Space so both submit the same way.
    fn submit_compose(&mut self, cx: &mut Context<'_, Self>) {
        if compose_media::alt_open(cx) || self.compose_saving_draft.is_some() {
            return;
        }
        if !self.thread.rows.is_empty() {
            self.submit_thread(cx);
            return;
        }
        let draft = self.compose_draft(cx);
        if !draft.can_publish(Self::compose_media_ready(cx)) {
            return;
        }
        if self.compose_edit.is_some() {
            self.submit_published_edit(draft.text, cx);
            return;
        }
        log::info!("post submitted ({} chars)", draft.text.chars().count());
        service::publish(draft, Self::prepared_media(cx), cx);
        self.reset_compose(cx);
        self.show_compose = false;
        cx.notify();
    }

    /// What the open composer would send, as the compose editors hold it now.
    pub(crate) fn compose_draft(&self, cx: &App) -> crate::data::ComposeDraft {
        let poll = self
            .poll
            .read(cx)
            .is_open()
            .then(|| self.poll.read(cx).draft(cx));
        crate::data::ComposeDraft {
            text: self.input.read(cx).text().to_owned(),
            reply_to: self.compose_reply_to.clone(),
            quote_url: self.quote_permalink(),
            poll,
            media_ids: compose_media::handle(cx)
                .map(|tray| tray.read(cx).ids())
                .unwrap_or_default(),
            place: self.compose_place.clone(),
            edit_of: self.compose_edit.as_ref().map(|edit| edit.post.id.clone()),
        }
    }

    /// Whether closing would lose composer content, including pending media.
    fn compose_has_changes(&self, cx: &App) -> bool {
        let draft = self.compose_draft(cx);
        compose_thread::thread_discard_title(self.thread.rows.len()).is_some()
            || !draft.text.trim().is_empty()
            || draft.poll.is_some()
            || draft.place.is_some()
            || compose_media::handle(cx).is_some_and(|tray| !tray.read(cx).is_empty())
    }

    /// Ordered post attachments, including any saved photo descriptions.
    fn prepared_media(cx: &App) -> Vec<crate::api::upload::PostMedia> {
        compose_media::handle(cx)
            .map(|tray| tray.read(cx).prepared())
            .unwrap_or_default()
    }

    /// Whether all picked media are ready (an empty tray is ready).
    fn compose_media_ready(cx: &App) -> bool {
        compose_media::handle(cx).is_none_or(|tray| tray.read(cx).all_ready())
    }

    /// Empties every attachment the sheet held (the next sheet opens clean).
    fn reset_compose(&mut self, cx: &mut Context<'_, Self>) {
        self.thread.clear();
        if let Some(tray) = compose_media::handle(cx) {
            tray.update(cx, compose_media::ComposeMedia::clear);
        }
        self.poll.update(cx, poll_editor::PollEditor::close);
        self.compose_prefill = None;
        self.compose_draft_id = None;
        self.compose_saving_draft = None;
        self.compose_reply_to = None;
        self.compose_quote = None;
        self.quote_parent = None;
        self.compose_place = None;
        self.compose_edit = None;
        self.clear_compose = true;
    }

    /// Saves to X when connected; retains the local list in offline mode.
    fn save_compose_draft(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.can_save_compose_draft(cx) {
            return;
        }
        let draft = self.compose_draft(cx);
        if service::use_fixtures(cx) || service::is_offline() || !self.can_sync_draft(cx) {
            let media = compose_media::handle(cx)
                .map(|tray| tray.read(cx).snapshot())
                .unwrap_or_default();
            let local_id = self
                .compose_draft_id
                .as_ref()
                .and_then(draft_posts::DraftId::local);
            scheduled_posts::save_draft(local_id, draft, media, cx);
            self.close_compose(window, cx);
            toast::show_message(cx, "Draft saved on this device.");
            return;
        }
        let id = match &self.compose_draft_id {
            Some(draft_posts::DraftId::Account(id)) => Some(id.clone()),
            _ => None,
        };
        let pending = std::rc::Rc::new(());
        self.compose_saving_draft = Some(std::rc::Rc::clone(&pending));
        let write = service::save_account_draft(id, draft.clone(), cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = write.await;
            this.update(cx, |this, cx| {
                if this
                    .compose_saving_draft
                    .take_if(|save| std::rc::Rc::ptr_eq(save, &pending))
                    .is_none()
                {
                    return;
                }
                this.finish_draft_save(result, &draft, cx);
            })
            .ok();
        })
        .detach();
    }

    fn finish_draft_save(
        &mut self,
        result: Result<String, String>,
        sent: &crate::data::ComposeDraft,
        cx: &mut Context<'_, Self>,
    ) {
        if let Ok(id) = result {
            if let Some(local) = self
                .compose_draft_id
                .as_ref()
                .and_then(draft_posts::DraftId::local)
            {
                scheduled_posts::forget_local_draft(local, cx);
            }
            if self.compose_draft(cx) == *sent {
                self.reset_compose(cx);
                self.show_compose = false;
            } else {
                self.compose_draft_id = Some(draft_posts::DraftId::Account(id));
            }
            toast::show_message(cx, "Saved to Drafts on X.");
        } else {
            confirm::ask(
                "Draft not saved",
                Some("X did not confirm the save. Your changes are still in the composer."),
                "OK",
                false,
                |_| {},
                cx,
            );
        }
        cx.notify();
    }

    fn can_save_compose_draft(&self, cx: &App) -> bool {
        self.thread.rows.is_empty()
            && self.compose_edit.is_none()
            && self.compose_saving_draft.is_none()
            && Self::compose_media_ready(cx)
    }

    fn can_sync_draft(&self, cx: &App) -> bool {
        let draft = self.compose_draft(cx);
        !draft.text.trim().is_empty()
            && draft.poll.is_none()
            && draft.place.is_none()
            && draft.media_ids.is_empty()
    }

    fn open_saved_draft(
        &mut self,
        saved: draft_posts::SavedDraft,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.reset_compose(cx);
        self.show_compose = true;
        self.focus_compose = true;
        self.clear_compose = false;
        self.compose_prefill = Some(saved.draft.text);
        self.compose_draft_id = Some(saved.id);
        self.compose_reply_to = saved.draft.reply_to;
        self.compose_quote = saved
            .draft
            .quote_url
            .as_deref()
            .and_then(|url| url.rsplit_once("/status/").map(|(_, id)| id.to_owned()));
        self.compose_place = saved.draft.place;
        if let Some(poll) = saved.draft.poll {
            self.poll
                .update(cx, |editor, cx| editor.restore(poll, window, cx));
        }
        if let Some(tray) = compose_media::handle(cx) {
            tray.update(cx, |tray, cx| tray.restore(saved.media, cx));
        }
        cx.notify();
    }

    fn compose_kind(&self) -> compose_modal::ComposeKind {
        use compose_modal::ComposeKind;
        if self.compose_edit.is_some() {
            ComposeKind::Edit
        } else if self.compose_quote.is_some() {
            ComposeKind::Quote
        } else if self.compose_reply_to.is_some() {
            ComposeKind::Reply
        } else {
            ComposeKind::Post
        }
    }

    /// The panel under the editor: the poll card and the tagged place.
    fn attachments(
        &self,
        pal: theme::Pal,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let mut panel = div().flex().flex_col().child(self.poll.clone());
        if let Some(tray) = compose_media::handle(cx).filter(|tray| !tray.read(cx).is_empty()) {
            panel = panel.child(tray);
        }
        if let Some(place) = self.compose_place.clone() {
            panel = panel.child(
                div()
                    .id("compose-place")
                    .mt(tokens::space::SM())
                    .h(tokens::size::CHIP())
                    .pl(tokens::space::MD())
                    .pr(tokens::space::XS())
                    .rounded(tokens::radius::PILL())
                    .border_1()
                    .border_color(pal.border)
                    .flex()
                    .items_center()
                    .gap(tokens::space::XS())
                    .child(crate::ui::icons::icon_el(
                        crate::ui::icons::Icon::LocationPin,
                        pal.accent,
                        tokens::icon::CONTEXT(),
                    ))
                    .child(
                        div()
                            .with_text(tokens::type_scale::CAPTION())
                            .font_weight(tokens::weight::BOLD)
                            .text_color(pal.accent)
                            .child(crate::ui::text::display(&place.name)),
                    )
                    .child(
                        div()
                            .id("compose-place-remove")
                            .size(tokens::size::ACTION_TARGET())
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |style| style.bg(pal.hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.compose_place = None;
                                cx.notify();
                            }))
                            .child(crate::ui::icons::icon_el(
                                crate::ui::icons::Icon::Close,
                                pal.fg_secondary,
                                tokens::icon::SM(),
                            )),
                    ),
            );
        }
        panel
            .when_some(self.thread_panel(pal, window, cx), ParentElement::child)
            .into_any_element()
    }

    /// One composer toolbar action. The media buttons belong to the media
    /// tray; these four open the poll, the emoji picker, the schedule dialog
    /// and the place picker.
    fn compose_tool(
        &mut self,
        tool: compose_modal::Tool,
        at: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        use crate::data::composer::{ATTACHMENT_CONFLICT, poll_media_conflict};

        use compose_modal::Tool;

        if !self.compose_kind().allows(tool) {
            return;
        }
        let has_poll = self.poll.read(cx).is_open();
        let has_media = compose_media::handle(cx).is_some_and(|tray| !tray.read(cx).is_empty());
        if (matches!(tool, Tool::Media | Tool::Gif) && poll_media_conflict(has_poll, true))
            || (tool == Tool::Poll && !has_poll && poll_media_conflict(true, has_media))
        {
            toast::show_message(cx, ATTACHMENT_CONFLICT);
            return;
        }
        match tool {
            Tool::Media => pick_compose_media(compose_modal::MediaPick::Media, window, cx),
            Tool::Gif => pick_compose_media(compose_modal::MediaPick::Gif, window, cx),
            Tool::Poll => {
                if self.poll.read(cx).is_open() {
                    self.poll.update(cx, |poll, cx| poll.remove(window, cx));
                } else {
                    self.poll.update(cx, |poll, cx| poll.open(window, cx));
                }
            }
            Tool::Emoji => {
                let input = self.input.clone();
                self.emoji
                    .update(cx, |emoji, cx| emoji.open(input, at, window, cx));
            }
            Tool::Schedule => schedule_dialog::open(window, cx),
            Tool::Location => place_search::open(window, cx),
            _ => {}
        }
        cx.notify();
    }

    /// Opens the composer on one of the viewer's own posts, ready to edit.
    pub(crate) fn open_edit(&mut self, post: &crate::data::Post, cx: &mut Context<'_, Self>) {
        if !Self::validate_published_edit(post, cx) {
            return;
        }
        if post.media.len() != post.edit_media_ids.len()
            || post.poll.is_some() && post.edit_card_uri.is_none()
        {
            toast::show_message(
                cx,
                "Open this post on X to keep its attachments while editing.",
            );
            return;
        }
        self.reset_compose(cx);
        if let Some(tray) = compose_media::handle(cx) {
            tray.update(cx, |tray, cx| tray.restore_published(post, cx));
        }
        self.compose_edit = Some(EditTarget {
            post: post.clone(),
            saving: false,
        });
        self.compose_prefill = Some(post.text.clone());
        self.compose_reply_to = None;
        self.compose_quote = None;
        self.quote_parent = None;
        self.compose_place = None;
        self.show_compose = true;
        self.clear_compose = false;
        self.focus_compose = true;
        cx.notify();
    }
    fn validate_published_edit(post: &crate::data::Post, cx: &mut App) -> bool {
        if !service::edit_subscription(cx) {
            toast::show_message(cx, "Editing posts requires X Premium.");
            return false;
        }
        if service::store::current_version(&post.id, cx) != post.id
            || !service::viewer(cx).is_some_and(|viewer| {
                crate::data::composer::may_edit(
                    post,
                    &viewer.id,
                    true,
                    crate::data::composer::now_msecs(),
                )
            })
        {
            toast::show_message(cx, "This post can no longer be edited.");
            return false;
        }
        true
    }

    fn submit_published_edit(&mut self, text: String, cx: &mut Context<'_, Self>) {
        let Some(edit) = self.compose_edit.as_mut().filter(|edit| !edit.saving) else {
            return;
        };
        if !Self::validate_published_edit(&edit.post, cx) {
            return;
        }
        edit.saving = true;
        let previous_id = edit.post.id.clone();
        let write =
            service::update_published(edit.post.clone(), text, Self::prepared_media(cx), cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let answer = write.await;
            this.update(cx, |this, cx| {
                this.finish_published_edit(&previous_id, answer, cx);
            })
            .ok();
        })
        .detach();
    }

    fn finish_published_edit(
        &mut self,
        previous_id: &str,
        answer: Result<crate::data::Post, String>,
        cx: &mut Context<'_, Self>,
    ) {
        let current = self
            .compose_edit
            .as_mut()
            .filter(|edit| edit.post.id == previous_id && edit.saving);
        if let Ok(latest) = answer {
            service::store::replace_published(previous_id, latest, cx);
            if current.is_some() {
                self.reset_compose(cx);
                self.show_compose = false;
            }
            toast::show_message(cx, "Post updated.");
        } else {
            if let Some(edit) = current {
                edit.saving = false;
            }
            toast::show_message(
                cx,
                "X didn't confirm the edit. Check the post before trying again.",
            );
        }
        cx.notify();
    }

    /// Schedules the open composer's draft for `execute_at` (epoch seconds).
    pub(crate) fn schedule_compose(&mut self, execute_at: i64, cx: &mut Context<'_, Self>) {
        if !self.thread.rows.is_empty() {
            return;
        }
        let draft = self.compose_draft(cx);
        if !draft.can_publish(Self::compose_media_ready(cx)) || compose_media::alt_open(cx) {
            return;
        }
        if service::use_fixtures(cx) {
            scheduled_posts::add_fixture(draft.text, execute_at, cx);
            toast::show_message(cx, "Your post was scheduled");
            self.reset_compose(cx);
            self.show_compose = false;
            cx.notify();
            return;
        }
        let media = Self::prepared_media(cx);
        let when = execute_at;
        service::write(
            "Schedule post",
            move |api| {
                api.register_photo_descriptions(&media)?;
                let card = match (draft.poll_choices(), draft.poll_minutes()) {
                    (Some(choices), Some(minutes)) => {
                        Some(api.create_poll_card(&choices, minutes)?)
                    }
                    _ => None,
                };
                api.schedule_post(
                    &crate::api::NewPost {
                        text: draft.text.trim(),
                        reply_to: draft.reply_to.as_deref(),
                        quote_url: draft.quote_url.as_deref(),
                        media_ids: &draft.media_ids,
                        card_uri: card.as_deref(),
                        place: draft.place.as_ref(),
                        previous_tweet_id: None,
                    },
                    when,
                )
            },
            std::rc::Rc::new(move |cx, outcome| {
                if outcome.is_ok() {
                    toast::show_message(cx, "Your post was scheduled");
                }
            }),
            cx,
        );
        self.reset_compose(cx);
        self.show_compose = false;
        cx.notify();
    }

    /// Attaches (or clears) the place the composer tags.
    pub(crate) fn set_compose_place(
        &mut self,
        place: Option<crate::data::Place>,
        cx: &mut Context<'_, Self>,
    ) {
        self.compose_place = place;
        cx.notify();
    }

    /// Tab inside the open sheet: the editor, the eight toolbar actions, then
    /// Post, wrapping at both ends.
    fn compose_focus_step(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.thread_focus(forward, window, cx) {
            return;
        }
        let current = window
            .focused(cx)
            .map_or(compose_modal::INPUT_STOP, |focus| focus.tab_index);
        let tray = compose_media::tray_stops(cx);
        let next = if let Some(ix) = tray.iter().position(|stop| stop.is_focused(window)) {
            let next_tile_control = if forward {
                tray.get(ix + 1)
            } else {
                ix.checked_sub(1).and_then(|previous| tray.get(previous))
            };
            if let Some(stop) = next_tile_control {
                window.focus(stop, cx);
                return;
            }
            if forward {
                compose_modal::TOOL_STOP_BASE
            } else {
                compose_modal::INPUT_STOP
            }
        } else {
            let next_tile_control = match (current, forward) {
                (compose_modal::INPUT_STOP, true) => tray.first(),
                (compose_modal::TOOL_STOP_BASE, false) => tray.last(),
                _ => None,
            };
            if let Some(stop) = next_tile_control {
                window.focus(stop, cx);
                return;
            }
            compose_modal::next_stop(
                self.compose_kind(),
                current,
                forward,
                self.poll.read(cx).visible_choices(),
            )
        };
        if next > compose_modal::POST_STOP {
            let poll = self.poll.clone();
            poll.update(cx, |poll, cx| poll.focus_field(next, window, cx));
            return;
        }
        if next == compose_modal::INPUT_STOP {
            self.input.update(cx, |input, cx| input.focus(window, cx));
            return;
        }
        if next == compose_modal::POST_STOP {
            window.focus(&self.compose_post_focus, cx);
            return;
        }
        let index = (next - compose_modal::TOOL_STOP_BASE).cast_unsigned();
        if let Some(focus) = self.compose_focus.get(index) {
            window.focus(focus, cx);
        }
    }
}

impl Shell {
    fn start_switched_session(&mut self, cx: &mut Context<'_, Self>) {
        // Home holds an inline draft and an unread buffer of already fetched
        // posts. Make a fresh one instead of keeping those from the old viewer.
        self.home = home::Home::new(cx);
        self.history = history::History::new(Route::Home);
        self.show_compose = false;
        self.reset_compose(cx);
        self.reply_parent = None;
        self.reply_lookup = None;
        self.quote_lookup = None;
        // The sheet holds the last account's scheduled posts in memory.
        self.scheduled = cx.new(scheduled_posts::ScheduledPosts::new);
        cx.set_global(scheduled_posts::ScheduledPostsHandle(
            self.scheduled.clone(),
        ));
        emoji_picker::dismiss(cx);
        schedule_dialog::dismiss(cx);
        place_search::dismiss(cx);
        hover_card::dismiss(cx);
        self.go(Route::Home, cx);
    }

    /// The window title for the route (or the logged-out landing's), and the
    /// startup hover card once the page behind it has landed.
    fn paint_title(&mut self, window: &mut Window, cx: &mut Context<'_, Self>, landing: bool) {
        let unread = service::badge::counts(cx);
        let count = if landing { 0 } else { unread_total(unread) };
        crate::win32::update_unread_overlay(window, count, theme::pal(cx).accent.into());
        if landing {
            window.set_window_title("X. It's what's happening / X");
            return;
        }
        window.set_window_title(&window_title(
            &self.route,
            service::viewer(cx).as_ref(),
            focal::current(cx),
            unread,
        ));
        self.open_startup_hover(cx);
        self.open_editor_aid(cx);
    }

    /// Opens the Edit profile sheet on the current page for a screenshot run
    /// (`XRS_OPEN_EDITOR=1`), once, independent of the session's profile.
    fn open_editor_aid(&mut self, cx: &mut Context<'_, Self>) {
        if self.opened_editor_aid {
            return;
        }
        if crate::dev_aid::value("XRS_OPEN_EDITOR").is_none_or(|value| value.trim() != "1") {
            return;
        }
        self.opened_editor_aid = true;
        edit_profile::open(cx);
    }
}

impl Render for Shell {
    #[expect(
        clippy::too_many_lines,
        reason = "the shell's render lays out every breakpoint and the XRS_FOCUS aid in one place"
    )]
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        crate::note_render();
        // Screenshot aid: XRS_FOCUS=rail:N focuses that rail destination once,
        // so a capture can show the keyboard ring without synthetic input.
        if !self.startup_focus_done
            && let Some(target) =
                startup_focus_target(crate::dev_aid::value("XRS_FOCUS").as_deref())
        {
            self.startup_focus_done = true;
            // The aid stands in for a keyboard walk, so the ring must paint.
            crate::ui::focus_visible::note_keyboard();
            match target {
                FocusTarget::Rail(index) => {
                    if let Some(handle) = self.rail_focus.get(index) {
                        window.focus(handle, cx);
                    }
                }
                FocusTarget::Drawer(index) => {
                    if let Some(handle) = self.corner_focus.get(index) {
                        window.focus(handle, cx);
                    }
                }
                // The tab bar lives on the Home entity, so its handle comes
                // from tab_focus(); the composer is still shell-internal.
                FocusTarget::Tab(index) => {
                    let focus = self.home.read(cx).tab_focus(index).cloned();
                    if let Some(focus) = focus {
                        window.focus(&focus, cx);
                    }
                }
                FocusTarget::Composer => {
                    self.home
                        .update(cx, |home, cx| home.focus_composer(window, cx));
                }
            }
        }
        // Screenshot aid: XRS_FOCUS_STOP=<tab index> focuses that stop once it
        // paints, so a capture can show a row's or a pill's keyboard ring.
        if !self.focus_stop_done && crate::dev_aid::aid("XRS_FOCUS_STOP").is_some() {
            self.focus_stop_done = crate::ui::focus::apply_startup_stop(window, cx);
        }
        crate::single_instance::publish_once(window);
        crate::desktop::apply_once(window);
        self.tick_splash(cx);
        self.watch_window_bounds(window, cx);
        let pal = theme::pal(cx);
        // The page's bar is deferred, so it paints over any covering sheet;
        // x-web hides it while the composer is open.
        crate::ui::pages::scrollbar::set_page_bar_hidden(self.show_compose);
        self.viewport_width = window.viewport_size().width;
        let mode = layout::breakpoint(window.viewport_size().width);
        self.sync_compose_input(window, cx);
        // The titlebar sits above everything, then the page layout fills the
        // remaining height. Its drag and caption areas are native window
        // controls (see `titlebar`), so it must span the whole width.
        let landing = landing::state(cx);
        self.paint_title(window, cx, landing.is_some());
        let body: Div = if let Some(kind) = &landing {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .child(landing::view(
                    kind,
                    pal,
                    window.viewport_size().width < tokens::size::NARROW_BREAKPOINT(),
                ))
                .child(self.toast.clone())
        } else {
            let mut page = self.page_layout(mode, pal, window, cx);
            if let Some(layer) = self.compose_layer(pal, window, cx) {
                page = page.child(deferred(layer).with_priority(layer::Layer::Sheet.priority()));
            }
            page
        };
        let root = div()
            .size_full()
            .relative()
            .bg(pal.bg)
            .text_color(pal.fg)
            // x-web's "g" chords: handled here rather than as keybindings so a
            // bare letter keeps its own meaning outside the one-second window.
            // Every decoded image below this point is accounted by the cache.
            .image_cache(self.images.clone())
            // Emoji and symbol glyphs in names and post text are not in the UI
            // face, so the whole tree carries Windows' emoji/symbol fallbacks.
            .font(gpui::Font {
                fallbacks: Some(tokens::font_fallbacks()),
                ..Default::default()
            })
            .flex()
            .flex_col()
            .child(titlebar::titlebar(pal, window))
            .when_some(offline_banner(pal, cx), ParentElement::child)
            .child({
                // Every floating surface is a gpui deferred draw and its
                // rank in `layer::Layer` sets the priority: media viewer,
                // sheets, menus, hover card, the question, the toast (the
                // splash goes above them all from the root). The sheets are
                // deferred here because their own modules draw a plain tree;
                // the rest defer themselves and only read their rank.
                let sheet = |el: AnyElement| {
                    deferred(el)
                        .with_priority(layer::Layer::Sheet.priority())
                        .into_any_element()
                };
                let mut layers: Vec<(layer::Layer, AnyElement)> = vec![
                    (layer::Layer::MediaViewer, self.media_viewer.clone().into_any_element()),
                    (layer::Layer::Toast, self.toast.clone().into_any_element()),
                    (layer::Layer::Menu, self.post_menu.clone().into_any_element()),
                    (layer::Layer::Menu, self.trend_menu.clone().into_any_element()),
                    (layer::Layer::Menu, self.collection_menu.clone().into_any_element()),
                    (layer::Layer::Menu, self.bookmark_folder_menu.clone().into_any_element()),
                    (layer::Layer::Sheet, sheet(self.bookmark_folder_picker.clone().into_any_element())),
                    (layer::Layer::Sheet, self.bookmark_folder_sheet.clone().into_any_element()),
                    (layer::Layer::Sheet, sheet(self.note_rating_sheet.clone().into_any_element())),
                    (layer::Layer::Sheet, sheet(self.list_members_sheet.clone().into_any_element())),
                    (layer::Layer::Sheet, sheet(self.explore_settings_sheet.clone().into_any_element())),
                    (layer::Layer::Sheet, sheet(self.search_settings_sheet.clone().into_any_element())),
                    (layer::Layer::Sheet, sheet(self.list_picker_sheet.clone().into_any_element())),
                    (layer::Layer::Menu, self.more_menu.clone().into_any_element()),
                    (layer::Layer::Menu, self.account_menu.clone().into_any_element()),
                    (layer::Layer::Menu, self.footer_menu.clone().into_any_element()),
                    (layer::Layer::Menu, self.shortcuts.clone().into_any_element()),
                    (layer::Layer::Menu, self.go_to_user.clone().into_any_element()),
                    (layer::Layer::Menu, self.verified_sheet.clone().into_any_element()),
                    (layer::Layer::Sheet, sheet(self.category_sheet.clone().into_any_element())),
                    (layer::Layer::Sheet, sheet(self.edit_profile.clone().into_any_element())),
                    (layer::Layer::Sheet, sheet(self.embed_sheet.clone().into_any_element())),
                    (layer::Layer::Sheet, sheet(self.reply_audience.clone().into_any_element())),
                    (layer::Layer::Sheet, sheet(self.scheduled.clone().into_any_element())),
                    (layer::Layer::Sheet, sheet(self.schedule.clone().into_any_element())),
                    (layer::Layer::Sheet, sheet(self.places.clone().into_any_element())),
                    (layer::Layer::Menu, self.emoji.clone().into_any_element()),
                    (layer::Layer::Sheet, sheet(self.list_sheet.clone().into_any_element())),
                    (layer::Layer::Menu, self.profile_menu.clone().into_any_element()),
                    // The question paints over whatever asked it: the Edit
                    // profile sheet, the profile menu and the other sheets all
                    // ask their confirmations while their own layer is up.
                    (layer::Layer::Confirm, self.confirm.clone().into_any_element()),
                ];
                if let Some(gif) = gif_picker::layer(cx) {
                    layers.push((layer::Layer::Sheet, sheet(gif)));
                }
                if let Some(alt) = compose_media::alt_layer(cx) {
                    let rank = layer::Layer::Menu;
                    layers.push((rank, deferred(alt).with_priority(rank.priority()).into_any_element()));
                }
                layers.sort_by_key(|(rank, _)| rank.priority());
                layers
                    .into_iter()
                    .fold(body, |body, (_, layer)| body.child(layer))
            })
            // The media viewer hangs off the root so its lightbox spans the
            // whole window, reply pane included, whatever the page column is.
            // The hover card hangs off the root, not the page body: the body's
            // slot beside the timeline clips an anchored layer that grows
            // rightwards from a zero-width cell.
            .child(self.hover_card.clone())
            .when_some(media_description::layer(window, cx), ParentElement::child)
            // The startup splash paints over the whole window, titlebar
            // included, until the first page lands.
            .when_some(self.splash, |el, splash| {
                el.child(
                    // Above every other floating layer, the toast included.
                    deferred(splash::overlay(pal, splash.phase(), cx))
                        .with_priority(layer::Layer::Splash.priority()),
                )
            });
        // Tab can ask for a row that only paints after it scrolls the list;
        // focus lands here, once that frame has built the row's handles.
        crate::ui::focus::apply_wanted(window, cx);
        root
    }
}

impl Shell {
    /// Opens the Edit profile sheet at startup for a screenshot run, once the
    /// session's own profile is in the auth state.
    fn open_startup_editor(&mut self, signed_in: bool, profile: bool, cx: &mut Context<'_, Self>) {
        if !self.open_editor_on_auth {
            return;
        }
        if !signed_in {
            self.open_editor_on_auth = false;
            return;
        }
        if profile {
            self.open_editor_on_auth = false;
            edit_profile::open(cx);
        }
    }

    /// Routes a per-post key to the page that owns the timeline on screen.
    ///
    /// Every feed page keeps its own selection, so the shell only picks the
    /// page the route names and lets it step, open or act.
    fn post_keys(&mut self, key: PostKey, cx: &mut Context<'_, Self>) {
        match &self.route {
            Route::Home | Route::Back => {
                self.home
                    .clone()
                    .update(cx, |home, cx| home.handle_post_key(key, cx));
            }
            Route::Post(_) => {
                let Some(page) = self.page.clone() else {
                    return;
                };
                let Ok(page) = page.downcast::<crate::ui::pages::PostDetailPage>() else {
                    return;
                };
                page.update(cx, |page, cx| page.handle_post_key(key, cx));
            }
            Route::Profile(_) => {
                let Some(page) = self.page.clone() else {
                    return;
                };
                let Ok(page) = page.downcast::<crate::ui::pages::ProfilePage>() else {
                    return;
                };
                page.update(cx, |page, cx| page.handle_post_key(key, cx));
            }
            Route::Bookmarks | Route::History => {
                let Some(page) = self.page.clone() else {
                    return;
                };
                let Ok(page) = page.downcast::<crate::ui::pages::HistoryPage>() else {
                    return;
                };
                page.update(cx, |page, cx| page.handle_post_key(key, cx));
            }
            Route::NotificationView { .. } => {
                let Some(page) = self.page.clone() else {
                    return;
                };
                let Ok(page) = page.downcast::<crate::ui::pages::NotificationViewPage>() else {
                    return;
                };
                page.update(cx, |page, cx| page.handle_post_key(key, cx));
            }
            Route::List(_) | Route::Community(_) => {
                let Some(page) = self.page.clone() else {
                    return;
                };
                let Ok(page) = page.downcast::<crate::ui::pages::CollectionPage>() else {
                    return;
                };
                page.update(cx, |page, cx| page.handle_post_key(key, cx));
            }
            _ => {}
        }
    }

    /// Routes a timeline scroll key (Home/End/PageUp/PageDown) to the page
    /// whose list is on screen.
    ///
    /// Every hooked `FeedList` page scrolls its own list; a text field keeps the
    /// four keys for the caret, and a page without a list ignores them.
    fn scroll_keys(&mut self, key: ScrollKey, cx: &mut Context<'_, Self>) {
        if crate::ui::input::any_focused(cx) {
            return;
        }
        macro_rules! page {
            ($kind:ty) => {{
                let Some(page) = self.page.clone() else {
                    return;
                };
                let Ok(page) = page.downcast::<$kind>() else {
                    return;
                };
                page.update(cx, |page, cx| page.scroll_keys(key, cx));
            }};
        }
        match &self.route {
            Route::Home | Route::Back => {
                self.home
                    .clone()
                    .update(cx, |home, cx| home.scroll_keys(key, cx));
            }
            Route::Post(_) => {
                page!(crate::ui::pages::PostDetailPage);
            }
            Route::Profile(_) => {
                page!(crate::ui::pages::ProfilePage);
            }
            Route::Bookmarks | Route::History => {
                page!(crate::ui::pages::HistoryPage);
            }
            Route::List(_) | Route::Community(_) => {
                page!(crate::ui::pages::CollectionPage);
            }
            Route::Notifications => {
                page!(crate::ui::pages::NotificationsPage);
            }
            Route::Search(_) => {
                page!(crate::ui::pages::SearchPage);
            }
            Route::Explore => {
                page!(crate::ui::pages::ExplorePage);
            }
            _ => {}
        }
    }

    /// Routes a j/k/Enter key to the Explore page's selection, when Explore is
    /// the page on screen. `delta` > 0 steps forward, < 0 back, and 0 opens
    /// the selected row.
    fn explore_selection(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        if self.route != Route::Explore {
            return;
        }
        let Some(page) = self.page.clone() else {
            return;
        };
        let Ok(page) = page.downcast::<crate::ui::pages::ExplorePage>() else {
            return;
        };
        page.update(cx, |page, cx| {
            if delta == 0 {
                page.open_selected(cx);
            } else {
                page.move_selection(delta > 0, cx);
            }
        });
    }

    /// Routes Left/Right to the tab strip on screen: Explore's own, or Home's,
    /// where the strip has the keyboard. \`delta\` > 0 steps forward, < 0 back.
    fn tab_keys(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        match &self.route {
            Route::Home | Route::Back => {
                self.home
                    .clone()
                    .update(cx, |home, cx| home.step_tab(delta, cx));
            }
            Route::Explore => self.explore_tab(delta, cx),
            _ => {}
        }
    }

    /// Routes Left/Right to the Explore tab strip, when Explore is the page on
    /// screen: `delta` > 0 steps forward, < 0 back.
    fn explore_tab(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        if self.route != Route::Explore {
            return;
        }
        let Some(page) = self.page.clone() else {
            return;
        };
        let Ok(page) = page.downcast::<crate::ui::pages::ExplorePage>() else {
            return;
        };
        page.update(cx, |page, cx| page.move_tab(delta, cx));
    }

    fn go(&mut self, route: Route, cx: &mut Context<'_, Self>) {
        let returning_from_about =
            matches!(route, Route::Back) && matches!(self.route, Route::AboutAccount(_));
        log::debug!("shell route -> {route:?}");
        // Grok, Calls and Premium are x-web destinations this client has no
        // page for: the tap hands the x.com page to the signed-in webview and
        // the page on screen stays where it is (a cold start is already on
        // Home).
        if let Some((label, url)) = webview::route_destination(&route) {
            webview::open(&url, label, cx);
            return;
        }
        match route {
            Route::Back => {
                if self.show_compose {
                    self.show_compose = false;
                    self.reset_compose(cx);
                } else if let Some(previous) = self.history.back() {
                    self.route = previous;
                } else if let Some(next) = self.history.forward() {
                    self.route = next;
                }
            }
            Route::Compose { reply_to, quote } => {
                // Remember the stop the sheet was opened from, so Escape can
                // hand the keyboard back to it.
                focus_return::remember(cx);
                self.show_compose = true;
                self.focus_compose = true;
                let draft = reply_to
                    .as_deref()
                    .map(crate::data::ComposeDraft::reply)
                    .unwrap_or_default();
                self.compose_prefill = Some(draft.text);
                self.compose_reply_to = draft.reply_to;
                self.compose_quote = quote;
            }
            // Explore settings is the dialog on a desktop window (x-web opens
            // it over the page) and the routed page below the compact width.
            Route::ExploreSettings if self.viewport_width > tokens::breakpoint::COMPACT => {
                explore_settings_sheet::open(cx);
                return;
            }
            next => {
                self.history.push(next.clone());
                self.route = next;
            }
        }
        if returning_from_about {
            focus_return::restore(cx);
        }
        // x-web's page header shows a back arrow only when there is a screen
        // behind it (a fresh start or a deep link has none).
        nav::set_can_go_back(cx, self.history.can_go_back());
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.show_route(&self.route, cx));
        self.page = None;
        cx.notify();
    }
}

/// Captures the Unsent posts list or its fixture time editor at startup.
fn open_unsent_aid(window: &mut Window, cx: &mut App) {
    if crate::dev_aid::value("XRS_SCHEDULED").is_some_and(|value| value.trim() == "1") {
        scheduled_posts::open(true, window, cx);
        if crate::dev_aid::aid("XRS_SCHEDULE_EDIT").is_some() {
            scheduled_posts::edit_fixture_aid(window, cx);
        }
    } else if crate::dev_aid::value("XRS_DRAFTS").is_some_and(|value| value.trim() == "1") {
        scheduled_posts::open(false, window, cx);
    }
}

/// Screenshot aid: opens the edit composer on a sample post
/// (`XRS_ROUTE=edit:<id>`), so the prefilled text and the restored media can
/// be captured without a pointer. The post is made the viewer's own and put
/// inside the edit window; nothing is sent.
pub(crate) fn edit_aid(id: &str, cx: &mut App) {
    if !service::use_fixtures(cx) {
        return;
    }
    let samples = crate::data::fixtures::sample_posts();
    let mut post = samples
        .into_iter()
        .find(|post| post.id == id)
        .unwrap_or_else(crate::data::fixtures::editable_own_post);
    crate::data::fixtures::make_editable_own(&mut post);
    if let Some(shell) = shell_handle(cx) {
        shell.update(cx, |shell, cx| shell.open_edit(&post, cx));
    }
}

/// The composer belongs to the lone xrs window, even while Windows is on
/// another virtual desktop and reports no active window for the process.
fn compose_window(cx: &App) -> Option<gpui::AnyWindowHandle> {
    cx.active_window()
        .or_else(|| match cx.windows().as_slice() {
            [window] => Some(*window),
            _ => None,
        })
}

/// Global key actions run while GPUI has taken the dispatching window out
/// of the app map. Re-enter it only after that dispatch has unwound.
pub(crate) fn with_compose_window(cx: &mut App, run: impl FnOnce(&mut Window, &mut App) + 'static) {
    let Some(window) = compose_window(cx) else {
        return;
    };
    cx.defer(move |cx| {
        window.update(cx, |_, window, cx| run(window, cx)).ok();
    });
}

fn shell_handle(cx: &App) -> Option<Entity<Shell>> {
    cx.try_global::<ShellHandle>()
        .map(|handle| handle.0.clone())
}

/// Routes the GIF button to the search picker, and photos/videos to a file.
fn pick_compose_media(kind: compose_modal::MediaPick, window: &mut Window, cx: &mut App) {
    if kind == compose_modal::MediaPick::Gif {
        gif_picker::open(window, cx);
    } else {
        pick_local_compose_media(kind, window, cx);
    }
}

/// Opens the system picker for a local media file, then
/// hands the files to the shared tray. The dialog blocks this thread while it
/// is up, like the profile photo picker; a cancel adds nothing.
fn pick_local_compose_media(kind: compose_modal::MediaPick, window: &mut Window, cx: &mut App) {
    let Some(hwnd) = crate::win32::window_hwnd(window) else {
        toast::show_message(cx, "Couldn't open the media picker");
        return;
    };
    let (title, name, spec) = match kind {
        compose_modal::MediaPick::Media => (
            "Choose photos or a video",
            "Photos and video",
            "*.png;*.jpg;*.jpeg;*.webp;*.mp4",
        ),
        compose_modal::MediaPick::Gif => ("Choose a GIF", "GIF", "*.gif"),
    };
    let paths = crate::win32::open_media_dialog(hwnd, title, name, spec);
    if paths.is_empty() {
        return;
    }
    let Some(tray) = compose_media::handle(cx) else {
        return;
    };
    tray.update(cx, |tray, cx| {
        for refusal in tray.add_paths(paths, cx) {
            toast::show_message(cx, &refusal);
        }
    });
}

/// Opens the destination named by the web window’s capture aid.
fn open_webview_spec(spec: &str, cx: &mut App) {
    if let Some(id) = spec.strip_prefix("row:") {
        webview::open_settings_row(id, "Settings row", cx);
    } else if let Some((handle, post_id)) = spec
        .strip_prefix("report:")
        .and_then(|rest| rest.split_once(':'))
    {
        webview::open(&webview::report_post_url(handle, post_id), "Report", cx);
    }
}

/// The schemes a link may be handed to the system's own handler for: a web
/// page, or the mail client.
///
/// Everything else (`file:`, `ms-settings:`, `javascript:`, a bare path) could
/// start a program rather than show a page, so it never reaches the shell.
pub(crate) fn external_scheme_allowed(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty()
        || url
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || ch == '\\')
    {
        return false;
    }
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" => rest
            .strip_prefix("//")
            .is_some_and(|host| !host.is_empty() && !host.starts_with('/')),
        "mailto" => !rest.is_empty(),
        _ => false,
    }
}

/// Hands a link to the system browser (or the mail client), refusing every
/// scheme that is not a page.
///
/// Profile websites, media fallbacks and the menus' "open in browser" rows all
/// go through here, so no caller hands Windows a `file:` or `ms-settings:`
/// address of a page's choosing.
pub(crate) fn open_external_url(cx: &mut App, url: &str) {
    if external_scheme_allowed(url) {
        cx.open_url(url.trim());
    } else {
        log::warn!("refused to open a link with an unsupported scheme");
    }
}

/// Opens a second launch's forwarded x.com link: the route, then (for a
/// search link) its `pf`/`lf` filter flags, which the search route consumes so
/// entering search does not reset them.
fn open_forwarded_link(link: &str, cx: &mut App) {
    let Some(route) = deep_link::route_from_arg(link) else {
        return;
    };
    if service::fixtures_forced(cx)
        && crate::toast::route_from_launch(link).is_some()
        && matches!(route, Route::WebPage(_))
    {
        log::info!("fixture toast reached Messages; leaving the web window closed");
        toast::show_message(cx, "Sample toast: Messages");
        return;
    }
    let filters = matches!(route, Route::Search(_))
        .then(|| deep_link::filters_from_arg(link))
        .flatten();
    // /search?…&f=live|user|media|list opens that tab.
    if matches!(route, Route::Search(_))
        && let Some(tab) = deep_link::search_tab_from_arg(link)
    {
        nav::request_tab(cx, tab);
    }
    log::info!("opened a forwarded deep link: {route:?}");
    nav::navigate(cx, route);
    if let Some(filters) = filters {
        crate::ui::pages::search_filters::request_filters(cx, filters);
    }
}

/// Parses the `XRS_FOCUS` aid: only "rail:N" is wired for now, because the rail's
/// handles live on the shell; the tabs and the composer are entity-owned and
/// need their own accessor.
fn startup_focus_target(spec: Option<&str>) -> Option<FocusTarget> {
    let spec = spec?;
    if spec == "composer" {
        return Some(FocusTarget::Composer);
    }
    let (kind, index) = spec.split_once(':')?;
    let index = index.parse::<usize>().ok()?;
    match kind {
        "rail" if index < rail::FOCUS_COUNT => Some(FocusTarget::Rail(index)),
        "drawer" if index < 2 => Some(FocusTarget::Drawer(index)),
        "tab" => Some(FocusTarget::Tab(index)),
        _ => None,
    }
}

/// What `XRS_FOCUS` asks the shell to focus on the first frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusTarget {
    /// A rail destination by index.
    Rail(usize),
    /// One of the floating drawer buttons (0 Grok, 1 Chat).
    Drawer(usize),
    /// A home tab by index.
    Tab(usize),
    /// The composer.
    Composer,
}

fn center_view(
    home: &Entity<home::Home>,
    page: &mut Option<AnyView>,
    route: &Route,
    mode: layout::Breakpoint,
    window: &mut Window,
    cx: &mut Context<'_, Shell>,
) -> impl IntoElement {
    let pal = theme::pal(cx);
    // The column is capped at what the page actually gets, not just at x-web's
    // 600/990: on the flush narrow band the page stops on the document's
    // content width so the 15px scrollbar strip sits beside it, the way a
    // headed x-web window draws it.
    let max_width = layout::column_width(window.viewport_size().width, mode, route);
    let inset = layout::column_is_inset(window.viewport_size().width, mode, route);
    let mut center = div()
        .id("main-content")
        .role(gpui::Role::Main)
        .aria_label("Main content")
        .accessibility_id("xrs-main")
        .flex_1()
        .min_w_0()
        .min_h_0()
        .max_w(max_width)
        // The desktop shell draws the column's side hairlines; the compact
        // shell is a single full-bleed column like the Android app, and the
        // right hairline only exists when a column sits beside it
        // (home-narrow.png).
        .when(mode != layout::Breakpoint::Compact, |el| {
            el.border_l_1().border_color(pal.divider)
        })
        .when(inset, |el| el.border_r_1().border_color(pal.divider))
        .overflow_hidden();
    if *route == Route::Home {
        center = center.child(home.clone());
    } else {
        let page = page.get_or_insert_with(|| {
            crate::ui::pages::page_for(route, window, cx)
                .unwrap_or_else(|| placeholder::route_view(route, window, cx))
        });
        center = center.child(page.clone());
    }
    center
}

/// The page a screenshot run asks for, and whether the Edit profile sheet
/// should open with it.
struct StartupView {
    route: Route,
    edit_profile: bool,
}

/// The connection list a startup name asks for (`following:<handle>`,
/// `followers:<handle>`, `verified_followers:<handle>`).
fn startup_connections(name: &str) -> Option<Route> {
    let (path, handle) = name.split_once(':')?;
    let tab = crate::data::ConnectionsTab::from_path(path)?;
    Some(Route::Connections {
        screen_name: handle.to_owned(),
        tab,
    })
}

/// Reads the `XRS_ROUTE` screenshot aid (`profile`, `profile:@ada`,
/// `edit-profile`, `history`, `follow`, `settings`,
/// `search:query`, `conversation:<id>`, `list:<id>`, `listmembers:<id>`,
/// `listfollowers:<id>`,
/// `post:<id>`, ...); normal
/// launches
/// start on Home.
///
/// Screenshot runs cannot type or click, so the pages that have an interactive
/// state to show read their own aids: `XRS_SEARCH_TAB`, `XRS_NOTIF_TAB`,
/// `XRS_SEARCH_ADVANCED`,
/// `XRS_SUGGEST` (a lone `-` opens the recents), `XRS_SEARCH_FILTERS` (the
/// filter sheet), `XRS_SEARCH_MENU` and
/// `XRS_SEARCH_SETTINGS` (the header's overflow layers). The profile's floating
/// layers have their own: `XRS_PROFILE_MENU=<x>,<y>` opens the ⋯ menu,
/// `XRS_PROFILE_AVATAR=1` the avatar's photo viewer, `XRS_PROFILE_SCROLL=<px>`
/// scrolls the page (the compact bar fades its title in with it) and
/// `XRS_HOVER_CARD=@handle` opens the profile hover card, and
/// `XRS_FOCUS_STOP=<tab index>` focuses one of the page's row stops so its
/// keyboard ring can be shot (the People rows are 1000 and 1001, the row and
/// its Follow pill), and `XRS_FOCUS_STOP_KEY=<key text>` narrows it to one
/// surface when two share a band (the Media cells are `search-media-0-0`).
/// `XRS_DATA_DIR` isolates the run's preferences, session, cache and log in one
/// scratch directory (see `main.rs` and `paths`).
/// The `liked:` screenshot route: the "Liked" page named by a Urt endpoint,
/// with an optional `|by …` subtitle after it.
fn liked_route(name: &str) -> Route {
    let rest = name.trim_start_matches("liked:");
    let (url, subtitle) = rest
        .split_once('|')
        .map_or((rest, None), |(url, subtitle)| {
            (url, Some(subtitle.to_owned()))
        });
    Route::NotificationView {
        url: url.to_owned(),
        title: String::from("Liked"),
        subtitle,
    }
}

fn startup_view() -> StartupView {
    let name = crate::dev_aid::value("XRS_ROUTE").unwrap_or_default();
    if let Some(route) = startup_connections(&name) {
        return StartupView {
            route,
            edit_profile: false,
        };
    }
    let route = match name.as_str() {
        "profile" => Route::Profile(String::new()),
        name if name.starts_with("profile:") => {
            Route::Profile(name.trim_start_matches("profile:").to_owned())
        }
        name if name.starts_with("about:") => {
            Route::AboutAccount(name.trim_start_matches("about:").to_owned())
        }
        "edit-profile" => {
            return StartupView {
                route: Route::Profile(String::new()),
                edit_profile: true,
            };
        }
        name if name.starts_with("search:") => {
            nav::search_route(name.trim_start_matches("search:"))
        }
        "settings" => Route::Settings,
        // A section's deep link (the notification gear's, and the settings
        // screenshot runs), addressed by the section index.
        name if name.starts_with("settings-") => {
            Route::SettingsSection(name.trim_start_matches("settings-").parse().unwrap_or(0))
        }
        "explore-settings" => Route::ExploreSettings,
        "explore-locations" => Route::ExploreLocations,
        "explore" => Route::Explore,
        "notifications" => Route::Notifications,
        "messages" => Route::WebPage(webview::CHAT_URL.to_owned()),
        "bookmarks" => Route::Bookmarks,
        "communities" => Route::Communities,
        "discovercommunities" => Route::CommunitiesDiscover,
        "history" => Route::History,
        "follow" => Route::Follow,
        "lists" => Route::Lists,
        name if name.starts_with("search:") => {
            nav::search_route(name.trim_start_matches("search:"))
        }
        name if name.starts_with("conversation:") => Route::WebPage(webview::conversation_url(
            name.trim_start_matches("conversation:"),
        )),
        name if name.starts_with("list:") => {
            Route::List(name.trim_start_matches("list:").to_owned())
        }
        name if name.starts_with("listmembers:") => {
            Route::ListMembers(name.trim_start_matches("listmembers:").to_owned())
        }
        name if name.starts_with("listfollowers:") => {
            Route::ListSubscribers(name.trim_start_matches("listfollowers:").to_owned())
        }
        name if name.starts_with("profilelists:") => {
            Route::ProfileLists(name.trim_start_matches("profilelists:").to_owned())
        }
        name if name.starts_with("post:") => {
            Route::Post(name.trim_start_matches("post:").to_owned())
        }
        // Screenshot aid: the composer on its own, without a click.
        "compose" => Route::Compose {
            reply_to: None,
            quote: None,
        },
        // Screenshot aid: the quote composer for a post, without a click.
        name if name.starts_with("quote:") => Route::Compose {
            reply_to: None,
            quote: Some(name.trim_start_matches("quote:").to_owned()),
        },
        name if name.starts_with("liked:") => liked_route(name),
        name if name.starts_with("community:") => {
            Route::Community(name.trim_start_matches("community:").to_owned())
        }
        name if name.starts_with("communitypeople:") => startup_community_people(name),
        _ => Route::Home,
    };
    StartupView {
        route,
        edit_profile: false,
    }
}

fn startup_community_people(name: &str) -> Route {
    let mut parts = name.trim_start_matches("communitypeople:").split(':');
    let community = parts.next().unwrap_or_default().to_owned();
    let tab = match parts.next() {
        Some("moderators") => crate::data::CommunityPeopleTab::Moderators,
        _ => crate::data::CommunityPeopleTab::Members,
    };
    // A fourth segment names the community for the page header, which a
    // route opened from the About tab carries; screenshot runs use it
    // too so the header shows the real name.
    let community_name = parts.next().unwrap_or_default().to_owned();
    Route::CommunityPeople {
        community,
        name: community_name,
        tab,
    }
}

#[cfg(test)]
mod focus_aid_tests {
    use super::{FocusTarget, startup_focus_target};

    #[test]
    fn the_focus_aid_parses_rail_tab_and_composer() {
        assert_eq!(
            startup_focus_target(Some("rail:0")),
            Some(FocusTarget::Rail(0))
        );
        assert_eq!(
            startup_focus_target(Some("rail:11")),
            Some(FocusTarget::Rail(11))
        );
        assert_eq!(
            startup_focus_target(Some("tab:1")),
            Some(FocusTarget::Tab(1))
        );
        assert_eq!(
            startup_focus_target(Some("composer")),
            Some(FocusTarget::Composer)
        );
        assert_eq!(
            startup_focus_target(Some("drawer:0")),
            Some(FocusTarget::Drawer(0))
        );
        assert_eq!(
            startup_focus_target(Some("drawer:1")),
            Some(FocusTarget::Drawer(1))
        );
        assert_eq!(startup_focus_target(Some("drawer:2")), None);
        // Out of range, unknown names and nothing at all are all ignored.
        assert_eq!(startup_focus_target(Some("rail:99")), None);
        assert_eq!(startup_focus_target(Some("tabs:1")), None);
        assert_eq!(startup_focus_target(Some("tab:x")), None);
        assert_eq!(startup_focus_target(None), None);
    }
}

#[cfg(test)]
mod tests {
    use crate::shell::layer::Layer;

    #[test]
    fn the_shell_tab_run_reads_shell_then_page_then_profile_then_rows() {
        // One walk: the floating drawers, the rail, the page's tabs and
        // composer, the sidebar, the compose sheet, the page tools, the
        // profile header, then the timeline rows.
        use super::{CHAT_STOP, GROK_STOP};
        use crate::shell::home::{COMPOSER_STOP, TAB_STOP_BASE};
        use crate::shell::rail::{ACCOUNT_FOCUS, FOCUS_COUNT, POST_FOCUS};
        use crate::shell::sidebar::SEARCH_STOP;
        use crate::ui::focus::ROW_BASE;
        use crate::ui::pages::profile::{
            MAX_TAB_STOPS, STOP_ACTION, STOP_BACK, STOP_MORE, STOP_TAB_BASE,
        };
        use std::hint::black_box;
        let grok = black_box(GROK_STOP);
        let chat = black_box(CHAT_STOP);
        let focus_count = black_box(FOCUS_COUNT);
        let post = black_box(POST_FOCUS);
        let account = black_box(ACCOUNT_FOCUS);
        let tabs = black_box(TAB_STOP_BASE);
        let composer = black_box(COMPOSER_STOP);
        let search = black_box(SEARCH_STOP);
        let back = black_box(STOP_BACK);
        let more = black_box(STOP_MORE);
        let action = black_box(STOP_ACTION);
        let tab_base = black_box(STOP_TAB_BASE);
        let tab_count = black_box(MAX_TAB_STOPS);
        let rows = black_box(ROW_BASE);
        // The floating buttons come before the rail's logo (0).
        assert!(grok < chat && chat < 0);
        // The rail ends with Post then the account cell.
        assert_eq!(focus_count, 14);
        assert_eq!(post, 12);
        assert_eq!(account, 13);
        // The page's tabs and composer, then the sidebar's search and cards.
        assert!(tabs > account.cast_signed());
        assert!(tabs + 2 < composer);
        assert!(composer < search && search < 200);
        // The compose sheet's tools (300..) and the page tools (400..) sit
        // between the sidebar and the profile header.
        assert!(search < 300);
        assert!(400 > search);
        // The profile header: back, more, action, then the tabs at 510..
        assert!(back > 406, "past the post page's composer tools");
        assert!(back < more && more < action && action < tab_base);
        let header_end = tab_base + tab_count.cast_signed() - 1;
        assert!(header_end < rows, "the rows start at {rows}");
    }

    #[test]
    fn the_drawer_buttons_lead_the_tab_run() {
        // x-web's first two stops are the Grok and Chat drawer buttons; the
        // TabStopMap sorts on the handle's tab index, so negative ones come
        // before the rail's logo at 0.
        use super::{CHAT_STOP, GROK_STOP};
        assert!(std::hint::black_box(GROK_STOP) < std::hint::black_box(CHAT_STOP));
        assert!(std::hint::black_box(CHAT_STOP) < std::hint::black_box(0));
    }

    #[test]
    fn the_shell_stacks_its_layers_in_x_webs_order() {
        // x-web's stack, bottom to top: the page, the media viewer, the
        // sheets, the menus, the hover card, the question a sheet can ask,
        // the toast, and the splash over everything.
        let order = [
            Layer::Scroll,
            Layer::MediaViewer,
            Layer::Sheet,
            Layer::Menu,
            Layer::HoverCard,
            Layer::Confirm,
            Layer::Toast,
            Layer::Splash,
        ];
        for pair in order.windows(2) {
            assert!(
                pair[0].priority() < pair[1].priority(),
                "{:?} must paint under {:?}",
                pair[0],
                pair[1]
            );
        }
        // The deferred priorities the modules read: menus 3 (as they were),
        // the question 5, the toast 6, the splash 7, and no ties.
        assert_eq!(Layer::Scroll.priority(), 0);
        assert_eq!(Layer::MediaViewer.priority(), 1);
        assert_eq!(Layer::Menu.priority(), 3);
        assert_eq!(Layer::Confirm.priority(), 5);
        assert_eq!(Layer::Toast.priority(), 6);
        assert_eq!(Layer::Splash.priority(), 7);
        let mut ranks: Vec<usize> = order.iter().map(|layer| layer.priority()).collect();
        ranks.sort_unstable();
        ranks.dedup();
        assert_eq!(ranks.len(), order.len(), "every layer has its own rank");
    }
}

#[cfg(test)]
mod external_url_tests {
    use super::external_scheme_allowed;

    #[test]
    fn only_web_and_mail_links_reach_the_system() {
        for good in [
            "https://x.com/ada",
            "http://example.com/a?b=1",
            "mailto:help@x.com",
        ] {
            assert!(external_scheme_allowed(good), "{good}");
        }
        for bad in [
            "file:///C:/Windows/System32/calc.exe",
            "ms-settings:",
            "javascript:alert(1)",
            "shell:startup",
            r"C:\x.exe",
            "/relative",
            "https:",
            "https://",
            "mailto:",
            "https://x.com/a b",
            r"https://x.com\@evil.example/",
        ] {
            assert!(!external_scheme_allowed(bad), "{bad}");
        }
    }
}
