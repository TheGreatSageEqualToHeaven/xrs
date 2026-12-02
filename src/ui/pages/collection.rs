//! One List's or community's timeline: the banner header x-web draws above the
//! collection's posts, then the paged feed itself.
//!
//! Lists open straight into their timeline (settings.png-style banner, the
//! centred name, the owner and the member/follower counts); communities open on
//! their Top tab with the topic chip, the face row and the Top / Latest / Media
//! / About tabs x-web draws. Both are read-only.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Entity, ObjectFit, Pixels, Render, Subscription, Task, Window, div,
    img, prelude::*,
};

use crate::data::{Community, CommunityAbout, CommunityPeopleTab, List, User};
use crate::service::{self, CommunityRanking, Feed, FeedKind, ServiceEvent, ServiceEventBus};
use crate::shell::collection_menu::Kind as MenuKind;
use crate::ui::components::button::{ButtonSize, ButtonVariant, button_state, following_pill};
use crate::ui::components::format;
use crate::ui::components::media_grid::{self, GridCell};

use crate::ui::components::{Claim, ClickHandler, SelectHandler};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::feeds::{
    self, EmptyFn, FeedList, PostKey, PostSelection, RowFn, ScrollKey, TrackedFeed,
};
use crate::ui::pages::list_sheet;
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{
    WithTextStyle, avatar as avatar_size, icon as icon_size, radius, ratio, size, space,
    type_scale, weight,
};

/// Faces in a community's header: x-web shows five 32px faces, each 12px over
/// the one before it.
const COMMUNITY_FACES: usize = 5;

/// The list header's Tab stops.
///
/// The band sits above the shell's chrome (its highest stop is the composer
/// modal's 300..307), above the post page's composer tools (400..406) and
/// above profile's header band (500..515), and below `focus::ROW_BASE`
/// (1000), where timeline rows start. x-web's reading order runs the bar's
/// ⋯ menu before the primary pill.
const STOP_MORE: isize = 600;
const STOP_ACTION: isize = 601;

/// The community strip's Tab stops start here (four tabs) and Left/Right walk
/// them, wrapping at both ends.
const STOP_TAB_BASE: isize = 640;

/// The tab Left/Right lands on, wrapping at both ends.
fn next_tab(current: usize, step: isize) -> usize {
    (current.cast_signed() + step).rem_euclid(TABS.len().cast_signed()) as usize
}

/// People listed per About-tab section; the module pages behind its footer.
const PEOPLE_PER_SECTION: usize = 5;

/// Which collection a page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    List,
    Community,
}

impl Kind {
    /// The word the empty state and the loading title use.
    fn noun(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Community => "community",
        }
    }

    /// The capitalized name shown while the metadata loads.
    fn fallback_title(self) -> &'static str {
        match self {
            Self::List => "List",
            Self::Community => "Community",
        }
    }
}

/// The tabs a community page draws, in x-web's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Top,
    Latest,
    Media,
    About,
}

/// The tab labels, in display order.
const TABS: [&str; 4] = ["Top", "Latest", "Media", "About"];

impl Tab {
    /// The tab at `index`, for the shared tab bar's callback.
    fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Latest,
            2 => Self::Media,
            3 => Self::About,
            _ => Self::Top,
        }
    }

    /// The tab's position in the bar.
    fn index(self) -> usize {
        match self {
            Self::Top => 0,
            Self::Latest => 1,
            Self::Media => 2,
            Self::About => 3,
        }
    }

    /// The ranking this tab's timeline asks for; About has none.
    fn ranking(self) -> Option<CommunityRanking> {
        match self {
            Self::Top => Some(CommunityRanking::Top),
            Self::Latest => Some(CommunityRanking::Latest),
            Self::Media => Some(CommunityRanking::Media),
            Self::About => None,
        }
    }
}

/// The header block both collection pages draw, normalized from their own
/// metadata payloads.
#[expect(
    clippy::struct_excessive_bools,
    reason = "a collection header carries the independent owned/member/private/approval flags"
)]
struct Header {
    /// The list's or community's rest id, for the write rows.
    id: String,
    /// Whether the viewer owns the list, which offers Edit and Delete.
    owned: bool,
    /// Whether the viewer belongs to the community.
    is_member: bool,
    /// Whether the viewer has asked to join and is waiting for a moderator.
    requested: bool,
    /// Whether the list is private, for the edit sheet's switch.
    is_private: bool,
    /// Whether the list is pinned to the profile.
    pinned: bool,
    /// Whether the viewer follows the list; the pill reads "Following".
    following: bool,
    banner_url: Option<String>,
    title: String,
    owner: Option<User>,
    counts: Vec<String>,
    description: String,
    faces: Vec<String>,
    topic: Option<String>,
    rules: Vec<(String, String)>,
    /// Whether joining the community needs a moderator's approval.
    join_requires_approval: bool,
    /// When the community or list was created ("March 2023").
    created: Option<String>,
    /// The community creator's handle, for the About tab's created row.
    creator: Option<String>,
}

impl Header {
    /// The centred header a List timeline draws.
    fn for_list(list: List, viewer_id: &str) -> Self {
        let mut counts: Vec<String> = Vec::new();
        if list.member_count > 0 {
            counts.push(format!(
                "{} {}",
                format::compact_count(list.member_count),
                format::noun(list.member_count, "Member")
            ));
        }
        if list.subscriber_count > 0 {
            counts.push(format!(
                "{} {}",
                format::compact_count(list.subscriber_count),
                format::noun(list.subscriber_count, "Follower")
            ));
        }
        // A list the viewer owns offers Edit and Delete; x-web only shows
        // them on your own lists.
        let owned = !viewer_id.is_empty() && list.owner.id == viewer_id;
        Self {
            id: list.id,
            owned,
            is_member: false,
            requested: false,
            is_private: list.is_private,
            pinned: list.pinned,
            following: list.following,
            banner_url: list.thumbnail_url,
            title: list.name,
            owner: Some(list.owner),
            counts,
            description: list.description,
            faces: list.faces,
            topic: None,

            rules: Vec::new(),
            join_requires_approval: false,
            created: None,
            creator: None,
        }
    }

    /// The left-aligned header a community timeline draws.
    fn for_community(community: Community) -> Self {
        let counts = if community.members_context.is_empty() {
            format!(
                "{} {}",
                format::compact_count(community.member_count),
                format::noun(community.member_count, "Member")
            )
        } else {
            community.members_context
        };
        Self {
            id: community.id,
            owned: false,
            is_member: community.is_member,
            requested: community.join_requested,
            is_private: false,
            pinned: false,
            following: false,
            banner_url: community.banner_url,
            title: community.name,
            owner: None,
            counts: vec![counts],
            description: community.description,
            faces: community.faces,
            topic: community.topic,

            join_requires_approval: community
                .join_policy
                .as_deref()
                .is_some_and(|policy| policy.contains("Request")),
            created: community.created_at,
            creator: community.creator,
            rules: community
                .rules
                .into_iter()
                .map(|rule| (rule.name, rule.description))
                .collect(),
        }
    }
}

/// The Tab index of one community tab.
fn community_tab_stop(ix: usize) -> isize {
    STOP_TAB_BASE + ix.cast_signed()
}

/// The community strip's four focus handles, created once per page.
fn tab_stops(cx: &mut App) -> Vec<gpui::FocusHandle> {
    (0..TABS.len())
        .map(|ix| {
            crate::ui::focus::handle(cx, &format!("community-tab-{ix}"), community_tab_stop(ix))
        })
        .collect()
}

/// A List or community timeline: header block over the collection's posts.
#[expect(
    clippy::struct_excessive_bools,
    reason = "loading, the startup aids and the sheet flags are independent"
)]
pub struct CollectionPage {
    kind: Kind,
    id: String,
    header: Option<Header>,
    error: Option<String>,
    loading: bool,
    load: Option<Task<()>>,
    tab: Tab,
    feeds: Vec<(Tab, TrackedFeed)>,
    /// The About tab's own read; the community's header data is the base pane.
    about: Option<CommunityAbout>,
    about_error: Option<String>,
    about_loading: bool,
    about_load: Option<Task<()>>,
    list: FeedList,
    subscriptions: Vec<Subscription>,
    /// The row the keyboard selected on the timeline tab.
    selection: PostSelection,
    /// The list header's Tab stops, created once when the page opens so a
    /// re-render keeps the same handles (see `STOP_MORE` / `STOP_ACTION`).
    more_focus: gpui::FocusHandle,
    action_focus: gpui::FocusHandle,
    /// The community strip's four stops (see `STOP_TAB_BASE`).
    tab_focus: Vec<gpui::FocusHandle>,
    /// Whether the `XRS_LIST_FOCUS` aid has placed focus on one of them.
    startup_focus_done: bool,
    /// The follow state the pill shows after a tap: a fixture read answers the
    /// reload with the snapshot it was seeded from, so the tap keeps its own
    /// answer for the life of the page.
    following_override: Option<bool>,

    /// Screenshot aid: `XRS_LIST_SHEET=create|edit` opens the sheet at startup.
    startup_sheet: Option<String>,
    /// Whether the startup sheet has been opened.
    startup_sheet_done: bool,
}

impl CollectionPage {
    /// Opens one List's timeline.
    pub fn for_list(id: String, cx: &mut Context<'_, Self>) -> Self {
        Self::open(Kind::List, id, cx)
    }

    /// Opens one community's timeline.
    pub fn for_community(id: String, cx: &mut Context<'_, Self>) -> Self {
        Self::open(Kind::Community, id, cx)
    }

    /// Builds the page and starts the metadata read.
    #[expect(
        clippy::too_many_lines,
        reason = "the page's fields, subscriptions and capture aids are one constructor"
    )]
    fn open(kind: Kind, id: String, cx: &mut Context<'_, Self>) -> Self {
        let mut subscriptions = Vec::new();
        if let Some(bus) = service::bus(cx) {
            subscriptions.push(cx.subscribe(
                &bus,
                |this: &mut Self, _: Entity<ServiceEventBus>, event: &ServiceEvent, cx| {
                    // A write this page started (an edit or delete, or a
                    // join/leave) is read back from X.
                    if matches!(event, ServiceEvent::Write { .. }) {
                        this.load_header(cx);
                        this.feeds.clear();
                        let tab = this.tab;
                        this.select_tab(tab, cx);
                        return;
                    }
                    if matches!(event, ServiceEvent::Auth(_)) {
                        this.load_header(cx);
                        // A first frame can run before the session is installed,
                        // when reads answer from fixtures: drop that About pane
                        // and read it again from the live account.
                        this.about = None;
                        this.about_error = None;
                        if this.tab == Tab::About {
                            this.load_about(cx);
                        }
                    }
                },
            ));
        }
        let mut page = Self {
            kind,
            id,
            header: None,
            error: None,
            loading: true,
            load: None,
            tab: Tab::Top,
            feeds: Vec::new(),
            about: None,
            about_error: None,
            about_loading: false,
            about_load: None,
            list: FeedList::new(),
            selection: PostSelection::default(),
            more_focus: crate::ui::components::tab_stop(cx, STOP_MORE),
            action_focus: crate::ui::components::tab_stop(cx, STOP_ACTION),
            tab_focus: tab_stops(cx),
            startup_focus_done: false,
            following_override: None,
            subscriptions,

            startup_sheet: crate::dev_aid::value("XRS_LIST_SHEET"),
            startup_sheet_done: false,
        };
        page.load_header(cx);
        // Screenshot aid: `XRS_COLLECTION_MENU=<x>,<y>` opens the overflow
        // menu at that window point, so its rows can be captured with no
        // pointer; it opens as the viewer's own list so Edit / Pin / Delete
        // are drawn.
        if let Some(position) = startup_point("XRS_COLLECTION_MENU") {
            // A List opens as the viewer's own (Edit / Pin / Delete) and a
            // Community as joined (Leave), so every row can be captured.
            let (menu, owned, member) = match kind {
                Kind::List => (MenuKind::List, true, false),
                Kind::Community => (MenuKind::Community, false, true),
            };
            let handlers = menu_handlers(menu, owned, member, cx);
            crate::shell::collection_menu::open(
                menu,
                &page.id,
                position,
                handlers,
                false,
                Some(page.more_focus.clone()),
                cx,
            );
        }
        // The rules card's Show more asks the next tabbed page for About, the
        // same chord route History and Notifications use.
        if kind == Kind::Community
            && let Some(index) = nav::take_tab(cx)
        {
            page.select_tab(Tab::from_index(index), cx);
        }
        // Screenshot aid: `XRS_COLLECTION_TAB=latest|media|about` starts a
        // community on that tab, which a headless capture cannot click.
        if kind == Kind::Community {
            let tab = match crate::dev_aid::value("XRS_COLLECTION_TAB")
                .as_deref()
                .map(str::trim)
            {
                Some("latest") => Some(Tab::Latest),
                Some("media") => Some(Tab::Media),
                Some("about") => Some(Tab::About),
                _ => None,
            };
            if let Some(tab) = tab {
                page.select_tab(tab, cx);
            }
        }
        page
    }

    /// Reads the collection's metadata for the header.
    fn load_header(&mut self, cx: &mut Context<'_, Self>) {
        self.loading = true;
        self.error = None;
        let kind = self.kind;
        let id = self.id.clone();
        let task = match kind {
            Kind::List => {
                let viewer_id = service::viewer(cx)
                    .map(|viewer| viewer.id)
                    .unwrap_or_default();
                let list = service::fetch_list(&id, cx);
                cx.spawn(async move |_, _| {
                    list.await.map(|list| Header::for_list(list, &viewer_id))
                })
            }
            Kind::Community => {
                let community = service::fetch_community(&id, cx);
                cx.spawn(async move |_, _| community.await.map(Header::for_community))
            }
        };
        self.load = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(error) = this.update(cx, |page: &mut Self, cx| {
                page.loading = false;
                match result {
                    Ok(header) => {
                        page.error = None;
                        if page.kind == Kind::Community {
                            // The discovery column draws this card; it reads
                            // the note instead of asking X a second time.
                            nav::note_community(
                                cx,
                                &page.id,
                                &header.title,
                                &header.rules,
                                page.tab.index(),
                            );
                        }
                        page.header = Some(header);
                        page.open_startup_sheet(cx);
                    }
                    Err(message) => page.error = Some(message),
                }
                cx.notify();
            }) {
                log::debug!("collection page closed before its header arrived: {error}");
            }
        }));
    }

    /// The feed behind `tab`, opening it on first use.
    fn feed(&mut self, tab: Tab, cx: &mut Context<'_, Self>) -> Entity<Feed> {
        if let Some((_, tracked)) = self.feeds.iter().find(|(open, _)| *open == tab) {
            return tracked.feed.clone();
        }
        let kind = match self.kind {
            Kind::List => FeedKind::List(self.id.clone()),
            Kind::Community => FeedKind::Community {
                id: self.id.clone(),
                ranking: tab.ranking().unwrap_or(CommunityRanking::Top),
            },
        };
        let tracked = TrackedFeed::open(kind, cx, &mut self.subscriptions);
        let feed = tracked.feed.clone();
        self.feeds.push((tab, tracked));
        feed
    }

    /// The sticky bar: back, the collection's name, and its actions.
    fn top_bar(&self, pal: Pal, window: &Window, cx: &mut Context<'_, Self>) -> AnyElement {
        let title = self.header.as_ref().map_or_else(
            || self.kind.fallback_title(),
            |header| header.title.as_str(),
        );
        let subtitle = match self.kind {
            Kind::List => self
                .header
                .as_ref()
                .and_then(|header| header.owner.as_ref())
                .map(|owner| format!("@{}", owner.screen_name)),
            Kind::Community => None,
        };
        let owned = self.header.as_ref().is_some_and(|header| header.owned);
        let is_member = self.header.as_ref().is_some_and(|header| header.is_member);
        let pinned = self.header.as_ref().is_some_and(|header| header.pinned);
        let actions = match self.kind {
            Kind::List => div()
                .flex()
                .items_center()
                // x-web's list bar draws a bare share glyph; the bordered
                // circle belongs to the community header's action row.
                .child(share_top_button(&self.id, Kind::List, pal, cx))
                .child(stop_ring(
                    more_button(
                        "list-more",
                        MenuKind::List,
                        &self.id,
                        owned,
                        is_member,
                        pinned,
                        &self.more_focus,
                        pal,
                        cx,
                    ),
                    Some(&self.more_focus),
                    window,
                    pal,
                ))
                .into_any_element(),
            Kind::Community => div()
                .flex()
                .items_center()
                .child(common::icon_button(
                    "community-search",
                    Icon::Search,
                    pal,
                    icon_size::SM(),
                    cx,
                    Route::Search(String::new()),
                ))
                .child(stop_ring(
                    more_button(
                        "community-more",
                        MenuKind::Community,
                        &self.id,
                        owned,
                        is_member,
                        pinned,
                        &self.more_focus,
                        pal,
                        cx,
                    ),
                    Some(&self.more_focus),
                    window,
                    pal,
                ))
                .into_any_element(),
        };
        common::back_title_header(
            "collection-header",
            title,
            subtitle.map(Into::into),
            Some(actions),
            pal,
            cx,
        )
    }

    /// The banner and the title block above the posts.
    fn header_block(&self, pal: Pal, window: &Window, cx: &mut Context<'_, Self>) -> AnyElement {
        let mut column = div().flex().flex_col().w_full().flex_shrink_0();
        if let Some(header) = self.header.as_ref() {
            let ratio = match self.kind {
                Kind::List => ratio::BANNER,
                Kind::Community => ratio::COMMUNITY_BANNER,
            };
            column = column.child(banner(pal, header.banner_url.as_deref(), ratio));
            column = match self.kind {
                // A list's identity block closes on a hairline; x-web's
                // community header instead runs straight into its tab strip
                // (the tinted header block ends where the tabs begin).
                Kind::List => column
                    .child(list_identity(
                        &self.id,
                        header,
                        self.following_override.unwrap_or(header.following),
                        pal,
                        Some(&self.action_focus),
                        window,
                        cx,
                    ))
                    .child(div().h(space::MD()))
                    .child(common::divider(pal)),
                Kind::Community => column.child(community_identity(
                    header,
                    pal,
                    Some(&self.action_focus),
                    window,
                    cx,
                )),
            };
        } else if let Some(message) = self.error.as_deref() {
            column = column.child(notice(message, pal));
        } else if self.loading {
            column = column.child(notice("Loading…", pal));
        }
        column.into_any_element()
    }

    /// Switches the community to one of its tabs, loading the About pane on
    /// first use.
    fn select_tab(&mut self, tab: Tab, cx: &mut Context<'_, Self>) {
        if tab == self.tab && !(tab == Tab::About && self.about.is_none()) {
            return;
        }
        self.tab = tab;
        if self.kind == Kind::Community {
            nav::note_community_tab(cx, tab.index());
        }
        if tab == Tab::About && self.about.is_none() {
            self.load_about(cx);
        }
        cx.notify();
    }

    /// Follows or unfollows the list through the write x-web's pill sends.
    ///
    /// The pill flips before the request leaves (`following_override`), and a
    /// refusal puts the header's state back and says why; the page also
    /// reloads its header from the write event, which a fixture read answers
    /// with the snapshot it was seeded from.
    fn set_follow(&mut self, on: bool, cx: &mut Context<'_, Self>) {
        let Some(id) = self.header.as_ref().map(|header| header.id.clone()) else {
            return;
        };
        if id.is_empty() {
            return;
        }
        self.following_override = Some(on);
        cx.notify();
        let weak = cx.weak_entity();
        service::write(
            "list follow",
            move |api| {
                api.set_list_subscribed(&id, on)?;
                Ok(String::new())
            },
            Rc::new(move |cx, outcome| {
                if let Err(reason) = outcome {
                    if let Some(page) = weak.upgrade() {
                        page.update(cx, |page, cx| {
                            page.following_override = None;
                            cx.notify();
                        });
                    }
                    crate::shell::toast::show_message(cx, &reason);
                }
            }),
            cx,
        );
    }

    /// Opens the Edit List sheet, filled with the header's fields.
    fn open_edit_sheet(&mut self, cx: &mut Context<'_, Self>) {
        let Some(header) = self.header.as_ref() else {
            return;
        };
        list_sheet::open_edit(
            &header.id,
            &header.title,
            &header.description,
            header.is_private,
            header.banner_url.clone(),
            cx,
        );
    }

    /// Opens the sheet `XRS_LIST_SHEET` names once the header is known.
    fn open_startup_sheet(&mut self, cx: &mut Context<'_, Self>) {
        if self.startup_sheet_done || self.kind != Kind::List {
            return;
        }
        let Some(which) = self.startup_sheet.clone() else {
            return;
        };
        self.startup_sheet_done = true;
        // "create-private" also flips the switch, so the on state can be
        // captured without a pointer.
        let private = which.contains("private");
        if which.trim().starts_with("create") {
            list_sheet::open_create(private, cx);
        } else {
            self.open_edit_sheet(cx);
        }
    }

    /// Pins the list to the profile, or unpins it.
    fn toggle_pin(&mut self, cx: &mut Context<'_, Self>) {
        let Some(header) = self.header.as_ref() else {
            return;
        };
        let id = header.id.clone();
        let pin = !header.pinned;
        service::write(
            if pin { "PinTimeline" } else { "UnpinTimeline" },
            move |api| {
                api.set_timeline_pinned(&id, "List", pin)?;
                Ok(String::new())
            },
            Rc::new(move |cx, outcome| match outcome {
                Ok(_) => crate::shell::toast::show_message(
                    cx,
                    if pin {
                        "Pinned to your profile."
                    } else {
                        "Unpinned from your profile."
                    },
                ),
                Err(reason) => crate::shell::toast::show_message(cx, &reason),
            }),
            cx,
        );
    }

    /// Asks before deleting the list; X keeps the confirmation on the page.
    fn confirm_delete(&mut self, cx: &mut Context<'_, Self>) {
        let id = self.id.clone();
        let name = self
            .header
            .as_ref()
            .map(|header| header.title.clone())
            .unwrap_or_default();
        crate::shell::confirm::ask(
            &format!("Delete List {name}?"),
            Some("This can't be undone."),
            "Delete",
            true,
            move |cx| {
                let id = id.clone();
                service::write(
                    "DeleteList",
                    move |api| {
                        api.delete_list(&id)?;
                        Ok(String::new())
                    },
                    Rc::new(|cx, outcome| {
                        if let Err(reason) = outcome {
                            crate::shell::toast::show_message(cx, &reason);
                        }
                    }),
                    cx,
                );
                // The page has nothing left to show once the list is gone.
                nav::navigate(cx, Route::Back);
            },
            cx,
        );
    }

    /// Asks before leaving the community, then leaves it.
    fn confirm_leave(&mut self, cx: &mut Context<'_, Self>) {
        let id = self.id.clone();
        // x-web's own question names the Community and explains the loss
        // (the served i18n: "Leave <name>?" and the sentence below).
        let name = self.header.as_ref().map_or_else(
            || String::from("this Community"),
            |header| header.title.clone(),
        );
        crate::shell::confirm::ask(
            &format!("Leave {name}?"),
            Some(
                "You’ll lose access to the Community and will no longer be able to participate, but your previous posts will still be visible.",
            ),
            "Leave",
            true,
            move |cx| {
                let id = id.clone();
                service::write(
                    "LeaveCommunity",
                    move |api| {
                        api.set_community_member(&id, false)?;
                        Ok(String::new())
                    },
                    Rc::new(|cx, outcome| {
                        if let Err(reason) = outcome {
                            crate::shell::toast::show_message(cx, &reason);
                        }
                    }),
                    cx,
                );
            },
            cx,
        );
    }

    /// Marks a queued join request, which flips the pill to "Pending".
    fn mark_requested(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(header) = self.header.as_mut() {
            header.requested = true;
        }
        cx.notify();
    }

    /// Joins the community, or leaves it when the viewer already belongs.
    fn toggle_membership(&mut self, cx: &mut Context<'_, Self>) {
        let Some(header) = self.header.as_ref() else {
            return;
        };
        let id = header.id.clone();
        let join = !header.is_member;
        let approval = header.join_requires_approval;
        if join && approval {
            // x-web's "Ask to join" queues a request; the page's pill then
            // reads "Pending" until moderators answer it.
            let weak = cx.weak_entity();
            service::write(
                "RequestToJoinCommunity",
                move |api| {
                    api.request_join_community(&id)?;
                    Ok(String::new())
                },
                Rc::new(move |cx, outcome| match outcome {
                    Ok(_) => {
                        if let Some(page) = weak.upgrade() {
                            page.update(cx, CollectionPage::mark_requested);
                        }
                        crate::shell::toast::show_message(cx, "Your request to join was sent.");
                    }
                    Err(reason) => crate::shell::toast::show_message(cx, &reason),
                }),
                cx,
            );
            return;
        }
        if join {
            join_community(&id, approval, cx);
            return;
        }
        service::write(
            membership_operation(approval, false),
            move |api| {
                api.set_community_member(&id, false)?;
                Ok(String::new())
            },
            Rc::new(move |cx, outcome| {
                if let Err(reason) = outcome {
                    crate::shell::toast::show_message(cx, &reason);
                }
            }),
            cx,
        );
    }

    /// The overflow menu's "About Community" row: it opens the community's own
    /// About tab instead of leaving the page.
    fn show_about(&mut self, cx: &mut Context<'_, Self>) {
        self.select_tab(Tab::About, cx);
    }

    /// The community Tracker tabs (Top, Latest, Media, About), each a Tab stop
    /// with chrome's ring; Left/Right walk them.
    fn tabs(&self, pal: Pal, window: &Window, cx: &mut Context<'_, Self>) -> AnyElement {
        let weak = cx.weak_entity();
        let select: SelectHandler = Rc::new(move |index, _window, cx| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, |page, cx| page.select_tab(Tab::from_index(index), cx));
            }
        });
        // x-web's community bar grows each tab from its label with a
        // label-sized underline (56px on "Top"), like the inbox's; the strip
        // is flush at every width (layout::tab_strip_inset is zero here).
        crate::ui::components::tabs::tabs_growing_labels_focused(
            "community-tabs",
            &TABS,
            self.tab.index(),
            crate::ui::components::tabs::TabInsets::standard(gpui::px(0.0)),
            &self.tab_focus,
            window,
            select,
            pal,
        )
    }

    /// The collection's paged posts, or the About pane of a community.
    fn body(&mut self, pal: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        if self.kind == Kind::Community && self.tab == Tab::About {
            return self.about(pal);
        }
        let tab = self.tab;
        let feed = self.feed(tab, cx);
        let handler = feeds::feed_action_handler(&feed);
        let noun = self.kind.noun();
        let message = format!("No posts in this {noun} yet.");
        let empty: EmptyFn = Rc::new(move || {
            div()
                .w_full()
                .p(space::XXXL())
                .with_text(type_scale::BODY())
                .text_color(pal.fg_secondary)
                .child(message.clone())
                .into_any_element()
        });
        // A community's Media tab is x-web's square grid, not a post list.
        let (rows, count) = if self.kind == Kind::Community && tab == Tab::Media {
            let state = feed.read(cx);
            let cells = media_grid::cells_from_posts(state.posts());
            let count = media_grid::row_count(cells.len(), feeds::is_pending(state));
            (media_rows(&feed, cells, pal, empty), count)
        } else {
            // The shared post row owns its article stop and action stops.
            let rows = feeds::post_rows(&feed, None, handler, pal, empty);
            let count = feeds::post_row_count(feed.read(cx), None);
            (rows, count)
        };
        self.list.sync(count);
        self.list.set_load_more(&feed);
        div()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(
                self.list
                    .render_selected(rows, self.selection.selected(), pal, cx),
            )
            .into_any_element()
    }

    /// Reads the community's About timeline: its moderator and member lists.
    fn load_about(&mut self, cx: &mut Context<'_, Self>) {
        if self.kind != Kind::Community || self.about_loading {
            return;
        }
        self.about_loading = true;
        self.about_error = None;
        let task = service::fetch_community_about(&self.id, cx);
        self.about_load = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(error) = this.update(cx, |page: &mut Self, cx| {
                page.about_loading = false;
                match result {
                    Ok(about) => {
                        page.about_error = None;
                        page.about = Some(about);
                    }
                    Err(message) => page.about_error = Some(message),
                }
                cx.notify();
            }) {
                log::debug!("collection page closed before its About tab arrived: {error}");
            }
        }));
    }

    /// The handler behind a people module's "Show more": it opens that list's
    /// full page for this community.
    fn people_more(&self, tab: CommunityPeopleTab) -> ClickHandler {
        let community = self.id.clone();
        let name = self
            .header
            .as_ref()
            .map(|header| header.title.clone())
            .unwrap_or_default();
        Rc::new(move |_, cx| {
            nav::navigate(
                cx,
                Route::CommunityPeople {
                    community: community.clone(),
                    name: name.clone(),
                    tab,
                },
            );
        })
    }

    /// The About tab, as x-web draws it (r34 live capture): the Community Info
    /// block (its posting and visibility policies and the creation date), the
    /// Rules list with its intro sentence, then the moderator and member lists
    /// the About timeline carries.
    fn about(&self, pal: Pal) -> AnyElement {
        let mut column = about_column(pal);
        if let Some(header) = self.header.as_ref() {
            column = column.child(community_info(header, pal));
            if !header.rules.is_empty() {
                column = column.child(rules_section(header.rules.clone(), pal));
            }
        }
        if let Some(people) = self.about.as_ref().filter(|about| !about.is_empty()) {
            column = column.child(people_block(
                "Moderators",
                &people.moderators,
                Some(self.people_more(CommunityPeopleTab::Moderators)),
                pal,
            ));
            column = column.child(people_block(
                "Members",
                &people.members,
                Some(self.people_more(CommunityPeopleTab::Members)),
                pal,
            ));
        } else if self.about_loading {
            column = column.child(notice("Loading members…", pal));
        } else if self.about_error.is_some() {
            column = column.child(notice("The member lists could not be loaded.", pal));
        }
        column.into_any_element()
    }
}

/// Joins a community (or asks to join one that needs approval) through the
/// write the community page's own Join pill sends.
///
/// Fixtures answer with success without a session, so the path can be exercised
/// offline; the Discover Communities rows call this same helper.
pub(crate) fn join_community(id: &str, requires_approval: bool, cx: &mut App) {
    let community_id = id.to_owned();
    service::write(
        membership_operation(requires_approval, true),
        move |api| {
            if requires_approval {
                api.request_join_community(&community_id)?;
            } else {
                api.set_community_member(&community_id, true)?;
            }
            Ok(String::new())
        },
        Rc::new(move |cx, outcome| match outcome {
            Ok(_) if requires_approval => {
                crate::shell::toast::show_message(cx, "Your request to join was sent.");
            }
            Ok(_) => crate::shell::toast::show_message(cx, "You joined the community."),
            Err(reason) => crate::shell::toast::show_message(cx, &reason),
        }),
        cx,
    );
}

/// The scrolling column the About tab is built in.
fn about_column(pal: Pal) -> gpui::Stateful<gpui::Div> {
    div()
        .id("community-about")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(space::MD())
        .px(space::LG())
        // x-web puts the "Community Info" heading's ink 17px under the tab
        // strip (508 under a strip ending on 491).
        .pt(space::SM() + space::XXS())
        .pb(space::LG())
        .text_color(pal.fg)
}

/// The About tab's Community Info block: its heading, the posting and
/// visibility policies with the join sentence, and the creation date with its
/// creator, as the live page draws them (r34 capture: the heading on 505, the
/// rows' text on 560 / 610 / 684).
fn community_info(header: &Header, pal: Pal) -> AnyElement {
    let join = if header.join_requires_approval {
        "To join this Community, you must ask and be approved."
    } else {
        "Anyone can join this Community."
    };
    // x-web puts the heading on 505, the first row's text on 560 and each
    // later row 30 under the one before it (r34 capture).
    let mut rows = div()
        .flex()
        .flex_col()
        .w_full()
        .mt(space::XXXL())
        .gap(space::XXL() + space::XS() + space::XXS());
    rows = rows.child(info_row(
        Icon::Communities,
        "Only members can post.",
        None,
        false,
        pal,
    ));
    rows = rows.child(info_row(
        Icon::Lock,
        "All Communities are publicly visible.",
        Some(join),
        true,
        pal,
    ));
    if let Some(created) = header.created.as_deref().filter(|label| !label.is_empty()) {
        let mut line = div()
            .flex()
            .flex_wrap()
            .items_baseline()
            .with_text(type_scale::BODY())
            .text_color(pal.fg_secondary)
            .child(format!("Created {created}"));
        if let Some(creator) = header
            .creator
            .as_deref()
            .filter(|handle| !handle.is_empty())
        {
            line = line.child(" by ").child(
                div()
                    .text_color(pal.fg)
                    .font_weight(weight::BOLD)
                    .child(format!("@{creator}")),
            );
        }
        rows = rows.child(info_icon_row(Icon::Calendar, line.into_any_element(), pal));
    }
    div()
        .flex()
        .flex_col()
        .w_full()
        .child(section_heading("Community Info"))
        .child(rows)
        .into_any_element()
}

/// One section heading: x-web's 20px extrabold title ("Community Info", "Rules").
fn section_heading(title: &str) -> AnyElement {
    div()
        .with_text(type_scale::TITLE())
        .font_weight(weight::HEAVY)
        .child(title.to_owned())
        .into_any_element()
}

/// One policy row: the leading 24px glyph and its sentence, with an optional
/// muted line under a bold title.
fn info_row(
    icon: Icon,
    text: &str,
    subtitle: Option<&'static str>,
    bold: bool,
    pal: Pal,
) -> AnyElement {
    let mut column = div().flex().flex_col().flex_1().min_w_0().gap(space::XXS());
    let mut title = div().with_text(type_scale::BODY()).child(text.to_owned());
    if bold {
        title = title.font_weight(weight::BOLD);
    }
    column = column.child(title);
    if let Some(subtitle) = subtitle {
        column = column.child(
            div()
                .with_text(type_scale::BODY())
                .text_color(pal.fg_secondary)
                .child(subtitle.to_owned()),
        );
    }
    info_icon_row(icon, column.into_any_element(), pal)
}

/// The row shell: the 24px secondary glyph and its text, 16px apart.
fn info_icon_row(icon: Icon, body: AnyElement, pal: Pal) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(space::LG() + space::XXS())
        .pl(space::LG())
        .child(
            div()
                .flex_shrink_0()
                .child(icon_el(icon, pal.fg_secondary, icon_size::SM())),
        )
        .child(body)
        .into_any_element()
}

/// The Rules section: its heading, x-web's intro sentence with the "X's rules"
/// link, then the numbered rules.
fn rules_section(rules: Vec<(String, String)>, pal: Pal) -> AnyElement {
    let mut column = div()
        .flex()
        .flex_col()
        .gap(space::MD())
        .mt(space::SM())
        .pt(space::LG() + space::XXS())
        .border_t_1()
        .border_color(pal.divider)
        .child(section_heading("Rules"))
        .child(div().mt(space::MD()).child(intro_line(pal)));
    for (index, (name, description)) in rules.into_iter().enumerate() {
        let mut text = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(space::XXS())
            .child(
                div()
                    .with_text(type_scale::BODY())
                    .font_weight(weight::BOLD)
                    .child(name),
            );
        if !description.is_empty() {
            text = text.child(
                div()
                    .with_text(type_scale::BODY())
                    .text_color(pal.fg_secondary)
                    .child(description),
            );
        }
        column = column.child(
            div()
                .flex()
                .items_start()
                .gap(space::XL())
                .py(space::MD())
                .child(
                    div()
                        .w(space::XXXL() + space::XS())
                        .h(space::XXXL() + space::XS())
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(pal.bg_tertiary)
                        .flex()
                        .items_center()
                        .justify_center()
                        .with_text(type_scale::BODY())
                        .child((index + 1).to_string()),
                )
                .child(text),
        );
    }
    column.into_any_element()
}

/// "These are set and enforced by Community admins and are in addition to
/// X’s rules." with the rules link in the accent colour.
fn intro_line(pal: Pal) -> AnyElement {
    let link: ClickHandler = Rc::new(|window, cx| {
        let _ = window;
        crate::shell::open_external_url(
            cx,
            "https://help.x.com/en/rules-and-policies/community-rules",
        );
    });
    div()
        .flex()
        .flex_wrap()
        .items_baseline()
        .with_text(type_scale::BODY())
        .child("These are set and enforced by Community admins and are in addition to ")
        .child(
            div()
                .id("community-x-rules")
                .text_color(pal.accent)
                .cursor_pointer()
                .hover(move |style| style.text_color(pal.accent_hover))
                .on_click(move |_, window, cx| link(window, cx))
                .child("X’s rules"),
        )
        .child(".")
        .into_any_element()
}

/// One "Moderators" / "Members" list of the About tab: a heading over rows of
/// the person's avatar, name and handle, each opening their profile, then the
/// "Show more" row x-web puts in the module footer to open the full list.
fn people_block(
    title: &'static str,
    people: &[User],
    on_more: Option<ClickHandler>,
    pal: Pal,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(space::SM())
        .child(common::divider(pal))
        .child(
            div()
                .with_text(type_scale::TITLE())
                .font_weight(weight::BOLD)
                .child(title),
        )
        .children(
            people
                .iter()
                .take(PEOPLE_PER_SECTION)
                .enumerate()
                .map(|(ix, person)| {
                    let handle = person.screen_name.clone();
                    div()
                        .id(("about-person", ix))
                        .flex()
                        .items_center()
                        .gap(space::MD())
                        .cursor_pointer()
                        .hover(move |style| style.bg(pal.hover))
                        .on_click(move |_, _, cx| {
                            nav::navigate(cx, Route::Profile(handle.clone()));
                        })
                        .child(crate::ui::components::avatar::avatar(
                            person,
                            avatar_size::SM(),
                            pal,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .child(
                                    div()
                                        .with_text(type_scale::BODY())
                                        .font_weight(weight::BOLD)
                                        .truncate()
                                        .child(crate::ui::text::display(&person.name)),
                                )
                                .child(
                                    div()
                                        .with_text(type_scale::CAPTION())
                                        .text_color(pal.fg_secondary)
                                        .truncate()
                                        .child(format!(
                                            "@{}",
                                            crate::ui::text::sanitize(&person.screen_name)
                                        )),
                                ),
                        )
                        .into_any_element()
                }),
        )
        .when_some(on_more, |el, on_more| el.child(show_more_row(on_more, pal)))
        .into_any_element()
}

/// The accent "Show more" footer of a people module: it opens the full list.
fn show_more_row(on_more: ClickHandler, pal: Pal) -> AnyElement {
    div()
        .id("about-people-more")
        .px(space::LG())
        .py(space::LG())
        .with_text(type_scale::BODY())
        .text_color(pal.accent)
        .cursor_pointer()
        .hover(move |style| style.bg(pal.hover))
        .on_click(move |_, window, cx| on_more(window, cx))
        .child("Show more")
        .into_any_element()
}

impl CollectionPage {
    /// Applies a per-post key to the row the keyboard selected.
    /// Applies one of x-web's timeline scroll keys to the page's list.
    pub(crate) fn scroll_keys(&mut self, key: ScrollKey, cx: &mut Context<'_, Self>) {
        self.list.scroll_key(key);
        cx.notify();
    }

    pub(crate) fn handle_post_key(&mut self, key: PostKey, cx: &mut Context<'_, Self>) -> bool {
        // Only the post tabs have rows to select; Media and About do not.
        let tab = self.tab;
        let feed = self.feed(tab, cx);
        let pal = theme::pal(cx);
        let applied = feeds::handle_post_key(&feed, &self.list, &mut self.selection, key, pal, cx);
        if applied {
            cx.notify();
        }
        applied
    }
}

impl Render for CollectionPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        // Screenshot aid: `XRS_LIST_FOCUS=more|action|join|tab:<ix>` puts the
        // keyboard ring on one of the header's stops once, so a capture can
        // show it without a synthetic Tab.
        if !self.startup_focus_done
            && let Some(which) = crate::dev_aid::value("XRS_LIST_FOCUS")
        {
            self.startup_focus_done = true;
            let handle = match which.trim() {
                "more" => Some(self.more_focus.clone()),
                "action" | "join" => Some(self.action_focus.clone()),
                other => other
                    .strip_prefix("tab:")
                    .and_then(|ix| ix.parse::<usize>().ok())
                    .and_then(|ix| self.tab_focus.get(ix).cloned()),
            };
            if let Some(handle) = handle {
                crate::ui::focus_visible::note_keyboard();
                window.focus(&handle, cx);
            }
        }
        let top_bar = self.top_bar(pal, window, cx);
        let header = self.header_block(pal, window, cx);
        // The community strip runs the whole column, like the inbox's; only
        // History stops 12px short (layout::tab_strip_inset).
        let tabs = (self.kind == Kind::Community).then(|| self.tabs(pal, window, cx));
        let body = self.body(pal, cx);
        if let Some(feed) = self
            .feeds
            .iter()
            .find(|(tab, _)| *tab == self.tab)
            .map(|(_, tracked)| tracked.feed.clone())
        {
            feeds::autoplay_visible_video(&feed, &self.list, window, cx);
        }

        common::page(
            pal,
            top_bar,
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(header)
                .when_some(tabs, ParentElement::child)
                .child(body)
                .into_any_element(),
        )
        .key_context("posts")
        // Left/Right walk the community strip when one of its tabs holds the
        // focus, wrapping at both ends like the other strips.
        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
            let key = event.keystroke.key.as_str();
            if !matches!(key, "left" | "right") {
                return;
            }
            let Some(current) = this
                .tab_focus
                .iter()
                .position(|handle| handle.is_focused(window))
            else {
                return;
            };
            let next = next_tab(current, if key == "left" { -1 } else { 1 });
            this.select_tab(Tab::from_index(next), cx);
            crate::ui::focus_visible::note_keyboard();
            if let Some(handle) = this.tab_focus.get(next) {
                window.focus(handle, cx);
            }
            cx.stop_propagation();
        }))
        .when_some(
            self.list.scrollbar_overlay(window, cx),
            ParentElement::child,
        )
    }
}

/// The banner band, or a tertiary wash when the collection has none.
///
/// Lists carry 1125x375 banners (3:1) and communities 1500x600 ones (5:2), and
/// x-web draws each at its own image ratio, so the band keeps the ratio at
/// every column width (ref-community.png).
fn banner(pal: Pal, url: Option<&str>, ratio: f32) -> AnyElement {
    let base = div()
        .w_full()
        .aspect_ratio(ratio)
        .overflow_hidden()
        .bg(pal.bg_tertiary);
    match url.and_then(crate::data::models::image_url_allowed) {
        Some(url) => base
            .child(img(url.to_owned()).size_full().object_fit(ObjectFit::Cover))
            .into_any_element(),
        None => base.into_any_element(),
    }
}

/// The list pill's label: your own list offers Edit, someone else's Follow or
/// Following as the follow state says.
fn list_pill_label(owns: bool, following: bool) -> &'static str {
    if owns {
        "Edit List"
    } else if following {
        "Following"
    } else {
        "Follow"
    }
}

/// The centred List header, in x-web's order: the name, the description, the
/// owner, the two counts and the Follow pill (ref-list-desc.png).
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "the header is its id, data, follow state, palette, focus, window and context"
)]
fn list_identity(
    id: &str,
    header: &Header,
    following: bool,
    pal: Pal,
    focus: Option<&gpui::FocusHandle>,
    window: &Window,
    cx: &mut Context<'_, CollectionPage>,
) -> AnyElement {
    let mut column = div()
        .flex()
        .flex_col()
        .items_center()
        .px(space::LG())
        // The live list header sets its name 21px under a 199px banner; with
        // Segoe's ascent 8px of padding lands the name ink on the same line.
        .pt(space::SM())
        .pb(space::LG());
    column = column.child(
        div()
            .with_text(type_scale::TITLE())
            .font_weight(weight::BOLD)
            .child(header.title.clone()),
    );
    if !header.description.is_empty() {
        column = column.child(
            div()
                .mt(space::MD())
                .w_full()
                .text_center()
                .with_text(type_scale::BODY())
                .child(header.description.clone()),
        );
    }
    if let Some(owner) = header.owner.as_ref().filter(|owner| !owner.name.is_empty()) {
        column = column.child(div().mt(space::MD()).child(owner_row(owner, pal, cx)));
    }
    if !header.counts.is_empty() {
        column = column.child(
            div()
                // 38px from the owner line to the counts on the live page.
                .mt(space::MD())
                .flex()
                .items_center()
                .gap(space::XL())
                .children(header.counts.iter().map(|count| {
                    // x-web bolds the number and prints the noun in the muted
                    // colour (ref-list-480.png: "99" heavy, "Members" grey).
                    let (number, noun) = count_parts(count);
                    let label = div()
                        .flex()
                        .items_baseline()
                        .with_text(type_scale::BODY())
                        .child(div().font_weight(weight::BOLD).child(number.to_owned()))
                        .child(div().text_color(pal.fg_secondary).child(format!(" {noun}")))
                        .into_any_element();
                    // x-web opens the members dialog from the member count, so
                    // the count is the page's way in (the route stays for
                    // screenshot runs and direct links); the follower count
                    // opens the List followers page its Android client draws.
                    if count.contains("Member") {
                        let target = id.to_owned();
                        return div()
                            .id("list-members-link")
                            .cursor_pointer()
                            .hover(move |style| style.text_color(pal.accent_hover))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                crate::shell::list_members_sheet::open(&target, cx);
                            }))
                            .child(label)
                            .into_any_element();
                    }
                    if count.contains("Follower") {
                        let target = id.to_owned();
                        return div()
                            .id("list-followers-link")
                            .cursor_pointer()
                            .hover(move |style| style.text_color(pal.accent_hover))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                nav::navigate(cx, Route::ListSubscribers(target.clone()));
                            }))
                            .child(label)
                            .into_any_element();
                    }
                    label
                })),
        );
    }
    // The viewer's own list offers Edit, which opens the sheet; someone
    // else's offers Follow or Following, sent through the list subscription
    // write x-web's pill sends.
    let owns = header.owner.as_ref().is_some_and(|owner| {
        !owner.id.is_empty() && service::viewer(cx).is_some_and(|viewer| viewer.id == owner.id)
    });
    let label = list_pill_label(owns, following);
    let action: ClickHandler = if owns {
        let target = header.id.clone();
        let name = header.title.clone();
        let description = header.description.clone();
        let private = header.is_private;
        let banner = header.banner_url.clone();
        Rc::new(move |_, cx| {
            list_sheet::open_edit(&target, &name, &description, private, banner.clone(), cx);
        })
    } else {
        // A tap flips the pill at once and sends the subscription write;
        // a refusal puts the old state back and says why.
        let on = !following;
        let weak = cx.weak_entity();
        Rc::new(move |_, cx| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, |page, cx| page.set_follow(on, cx));
            }
        })
    };
    let pill: AnyElement = if !owns && following {
        following_pill(
            "list-follow",
            format!("list-following-{}", header.id).into(),
            ButtonSize::Sm,
            action,
            pal,
            crate::ui::components::button::forced_pill_state(),
            None,
        )
    } else {
        follow_pill(label, action, pal)
    };
    // x-web's list pill is its 32px one, 22px under the counts row (the
    // reference box runs 550..627 x 408..439 at 1280).
    column
        .child(
            div()
                .mt(space::XXL() - space::XXS())
                .child(stop_ring(pill, focus, window, pal)),
        )
        .into_any_element()
}

/// The 24px owner avatar, name and handle, which opens the owner's profile.
fn owner_row(owner: &User, pal: Pal, cx: &mut Context<'_, CollectionPage>) -> AnyElement {
    let handle = owner.screen_name.clone();
    div()
        .id("collection-owner")
        .flex()
        .items_center()
        .gap(space::SM())
        .cursor_pointer()
        .on_click(cx.listener(move |_, _, _, cx| {
            nav::navigate(cx, Route::Profile(handle.clone()));
        }))
        .child(crate::ui::components::avatar::avatar(
            owner,
            avatar_size::XS(),
            pal,
        ))
        .child(
            div()
                .with_text(type_scale::BODY())
                .font_weight(weight::BOLD)
                .child(crate::ui::text::display(&owner.name)),
        )
        .child(
            div()
                .with_text(type_scale::BODY())
                .text_color(pal.fg_secondary)
                .child(format!(
                    "@{}",
                    crate::ui::text::sanitize(&owner.screen_name)
                )),
        )
        .into_any_element()
}

/// The list page's Follow / Edit List pill, drawing the capture-pinned pointer
/// state when `XRS_PILL_STATE` is set.
fn follow_pill(label: &str, action: ClickHandler, pal: Pal) -> AnyElement {
    button_state(
        "list-follow",
        label,
        ButtonVariant::Primary,
        ButtonSize::Sm,
        pal,
        crate::ui::components::button::forced_pill_state(),
        Some(action),
    )
}

/// The left-aligned community header: the 31px name, the topic chip, the
/// description, the member faces with their count and the share / join
/// actions, in x-web's order and gaps (ref-community.png).
fn community_identity(
    header: &Header,
    pal: Pal,
    focus: Option<&gpui::FocusHandle>,
    window: &Window,
    cx: &mut Context<'_, CollectionPage>,
) -> AnyElement {
    // x-web tints the identity block under the banner: the light sheet's
    // .r-x572qd fill (247,249,249), the lights-out raised gray and dim's card.
    let mut column = div()
        .flex()
        .flex_col()
        .w_full()
        .bg(pal.identity_tint)
        .px(space::LG())
        // x-web sets the name 19px under the banner's edge (Rebelwood: the
        // banner ends on 291, the name ink begins on 310); Segoe's taller
        // ascent needs 8px of padding to land on the same ink.
        .pt(space::SM())
        // x-web sets the tab labels 459px down at 1280; the identity's own
        // content ends 38px above them, so the block gives back 16px.
        .pb(space::LG());
    column = column.child(
        div()
            .with_text(type_scale::COMMUNITY_TITLE())
            .font_weight(weight::BOLD)
            .child(header.title.clone()),
    );
    if let Some(topic) = header.topic.as_deref().filter(|topic| !topic.is_empty()) {
        column = column.child(
            // x-web draws the topic as a 24px bordered pill 4px under the
            // name (Rebelwood: "Movies" on 344..367, the name box ending 340).
            div().mt(space::XS()).flex().child(
                div()
                    .h(space::XXL())
                    .px(space::MD())
                    .flex()
                    .items_center()
                    .rounded(radius::PILL())
                    .border_1()
                    .border_color(pal.border)
                    .with_text(type_scale::SMALL())
                    .font_weight(weight::BOLD)
                    .child(topic.to_owned()),
            ),
        );
    }
    if !header.description.is_empty() {
        column = column.child(
            div()
                .mt(space::MD())
                .with_text(type_scale::BODY())
                .child(header.description.clone()),
        );
    }
    column = column.child(
        div()
            .mt(space::LG())
            .child(community_stats(header, pal, focus, window, cx)),
    );
    column.into_any_element()
}

/// The operation a join or leave posts: an approval-gated community takes the
/// request operation, everything else the membership one.
fn membership_operation(requires_approval: bool, join: bool) -> &'static str {
    match (join, requires_approval) {
        (true, true) => "RequestToJoinCommunity",
        (true, false) => "JoinCommunity",
        (false, _) => "LeaveCommunity",
    }
}

/// The face row with the member count, and the community's actions.
fn community_stats(
    header: &Header,
    pal: Pal,
    focus: Option<&gpui::FocusHandle>,
    window: &Window,
    cx: &mut Context<'_, CollectionPage>,
) -> AnyElement {
    let approval = header.join_requires_approval;
    let member = header.is_member;
    // A queued "Ask to join" reads "Pending", as x-web's pill does; nothing is
    // sent from it while the moderators decide.
    let requested = header.requested && !member;
    let weak = cx.weak_entity();
    let join: ClickHandler = Rc::new(move |_, cx| {
        if let Some(page) = weak.upgrade() {
            page.update(cx, CollectionPage::toggle_membership);
        }
    });
    let pill = button_state(
        "community-join",
        if member {
            "Joined"
        } else if requested {
            "Pending"
        } else if approval {
            "Ask to join"
        } else {
            "Join"
        },
        // An open community joins with the inverted pill; one that needs a
        // moderator's approval uses x-web's outlined pill instead.
        if approval {
            ButtonVariant::Outline
        } else {
            ButtonVariant::Primary
        },
        ButtonSize::Md,
        pal,
        // A capture can pin the pill's pointer state (`XRS_PILL_STATE`).
        crate::ui::components::button::forced_pill_state(),
        (!requested).then_some(join),
    );
    div()
        .flex()
        .items_center()
        .gap(space::MD())
        .child(community_faces(&header.faces, pal))
        .when_some(header.counts.first(), |el, count| {
            // x-web bolds the count and prints the noun in the muted colour.
            let (number, noun) = count_parts(count);
            el.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_baseline()
                    .with_text(type_scale::BODY())
                    .truncate()
                    .child(div().font_weight(weight::BOLD).child(number.to_owned()))
                    .child(div().text_color(pal.fg_secondary).child(format!(" {noun}"))),
            )
        })
        .child(ask_grok_button(pal, cx))
        .child(share_button(pal, cx))
        // The Join / Joined pill is the header's action stop, with the same
        // ring as the list page's pill.
        .child(stop_ring(pill, focus, window, pal))
        .into_any_element()
}
/// The community's member faces: 32px avatars, each drawn 12px over the one
/// before it with a 2px page-coloured ring (ref-community.png).
fn community_faces(faces: &[String], pal: Pal) -> AnyElement {
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .children(
            faces
                .iter()
                .filter(|url| crate::data::models::image_url_allowed(url).is_some())
                .take(COMMUNITY_FACES)
                .enumerate()
                .map(|(ix, url)| {
                    div()
                        .w(avatar_size::SM())
                        .h(avatar_size::SM())
                        .flex_shrink_0()
                        .rounded(radius::PILL())
                        .overflow_hidden()
                        .border_2()
                        .border_color(pal.bg)
                        .when(ix > 0, |el| el.ml(-space::MD()))
                        .bg(pal.bg_tertiary)
                        .child(img(url.clone()).size_full().object_fit(ObjectFit::Cover))
                }),
        )
        .into_any_element()
}

/// x-web's "Ask Grok" spark beside a community's counts: it opens Grok, which
/// has no chat in xrs yet.
fn ask_grok_button(pal: Pal, cx: &mut Context<'_, CollectionPage>) -> AnyElement {
    div()
        .id("community-ask-grok")
        .w(size::BUTTON())
        .h(size::BUTTON())
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::PILL())
        .border_1()
        .border_color(pal.border)
        .hover(move |style| style.bg(pal.hover))
        .child(icon_el(Icon::Sparkle, pal.fg, icon_size::SM()))
        .on_click(cx.listener(|_, _, _, cx| nav::navigate(cx, Route::Grok)))
        .into_any_element()
}

/// The list bar's share action: a bare icon (no circle) that copies the
/// collection's public link, as x-web's list header draws it.
fn share_top_button(
    collection: &str,
    kind: Kind,
    pal: Pal,
    cx: &mut Context<'_, CollectionPage>,
) -> AnyElement {
    let path = match kind {
        Kind::List => format!("https://x.com/i/lists/{collection}"),
        Kind::Community => format!("https://x.com/i/communities/{collection}"),
    };
    div()
        .id("collection-share")
        .w(size::BUTTON())
        .h(size::BUTTON())
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::PILL())
        .hover(move |style| style.bg(pal.hover))
        .child(icon_el(Icon::Share, pal.fg, icon_size::SM()))
        .on_click(cx.listener(move |_, _, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(path.clone()));
            crate::shell::toast::show(cx);
        }))
        .into_any_element()
}

/// A "<x>,<y>" window point from the named environment variable.
fn startup_point(name: &str) -> Option<gpui::Point<Pixels>> {
    let value = crate::dev_aid::value(name)?;
    // A colon keeps the point out of the capture wrapper's comma-separated
    // environment list.
    let (x, y) = value
        .trim()
        .split_once(':')
        .or_else(|| value.trim().split_once(','))?;
    Some(gpui::point(
        gpui::px(x.trim().parse().ok()?),
        gpui::px(y.trim().parse().ok()?),
    ))
}

/// A count sentence split into its number and noun: "99 Members" becomes
/// ("99", "Members"). x-web bolds the number and prints the noun in the muted
/// colour on both the list and community headers.
fn count_parts(count: &str) -> (&str, &str) {
    count.split_once(' ').unwrap_or((count, ""))
}

/// Wraps one of the list header's controls as a Tab stop with chrome's
/// outside focus ring. The wrapper adds no layout: it shrink-wraps the pill or
/// the ⋯ circle, so the ring paints just outside its own shape.
fn stop_ring(
    control: AnyElement,
    focus: Option<&gpui::FocusHandle>,
    window: &Window,
    pal: Pal,
) -> AnyElement {
    crate::ui::components::track_focus_ring(
        div().flex().flex_shrink_0().child(control),
        focus,
        window,
        pal,
    )
    .into_any_element()
}

/// The collection's overflow button: it opens the List or Community menu at
/// the click position, the way the trend and post menus open.
#[expect(
    clippy::too_many_arguments,
    reason = "the button needs its id, kind, target, ownership, membership, pin state and palette"
)]
fn more_button(
    id: &'static str,
    kind: MenuKind,
    collection: &str,
    owned: bool,
    is_member: bool,
    pinned: bool,
    focus: &gpui::FocusHandle,
    pal: Pal,
    cx: &mut Context<'_, CollectionPage>,
) -> AnyElement {
    let target = collection.to_owned();
    let return_focus = Some(focus.clone());
    let claim = Claim::new();
    let handlers = menu_handlers(kind, owned, is_member, cx);
    crate::ui::components::overflow_button_with(
        id,
        pal,
        claim,
        move |event: &gpui::ClickEvent, _, cx| {
            crate::shell::collection_menu::open(
                kind,
                &target,
                event.position(),
                handlers.clone(),
                pinned,
                return_focus.clone(),
                cx,
            );
        },
    )
}

/// What the overflow menu's rows can do on this page: the About row switches
/// tabs, Edit and Delete apply to your own lists, and Leave asks first.
fn menu_handlers(
    kind: MenuKind,
    owned: bool,
    is_member: bool,
    cx: &mut Context<'_, CollectionPage>,
) -> crate::shell::collection_menu::Handlers {
    use crate::shell::collection_menu::{Handlers, RowHandler};
    let weak = cx.weak_entity();
    let about = (kind == MenuKind::Community).then(|| {
        let weak = weak.clone();
        Rc::new(move |cx: &mut App| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, CollectionPage::show_about);
            }
        }) as crate::shell::collection_menu::AboutHandler
    });
    let edit: Option<RowHandler> = owned.then(|| {
        let weak = weak.clone();
        Rc::new(move |cx: &mut App| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, CollectionPage::open_edit_sheet);
            }
        }) as RowHandler
    });
    let delete: Option<RowHandler> = owned.then(|| {
        let weak = weak.clone();
        Rc::new(move |cx: &mut App| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, CollectionPage::confirm_delete);
            }
        }) as RowHandler
    });
    let pin: Option<RowHandler> = owned.then(|| {
        let weak = weak.clone();
        Rc::new(move |cx: &mut App| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, CollectionPage::toggle_pin);
            }
        }) as RowHandler
    });
    let leave: Option<RowHandler> = (kind == MenuKind::Community && is_member).then(|| {
        let weak = weak.clone();
        Rc::new(move |cx: &mut App| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, CollectionPage::confirm_leave);
            }
        }) as RowHandler
    });
    Handlers {
        about,
        edit,
        delete,
        leave,
        pin,
    }
}

/// The share action: copies the collection's x.com link.
fn share_button(pal: Pal, cx: &mut Context<'_, CollectionPage>) -> AnyElement {
    div()
        .id("collection-share")
        .w(size::BUTTON())
        .h(size::BUTTON())
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::PILL())
        .border_1()
        .border_color(pal.border)
        .hover(move |style| style.bg(pal.hover))
        .child(icon_el(Icon::Share, pal.fg, icon_size::SM()))
        .on_click(cx.listener(|this: &mut CollectionPage, _, _, cx| {
            let path = match this.kind {
                Kind::List => format!("https://x.com/i/lists/{}", this.id),
                Kind::Community => format!("https://x.com/i/communities/{}", this.id),
            };
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(path));
            crate::shell::toast::show(cx);
        }))
        .into_any_element()
}

/// Rows of a community's Media tab: the shared three-column grid, each cell
/// opening the post's media in the viewer.
fn media_rows(feed: &Entity<Feed>, cells: Vec<GridCell>, pal: Pal, empty: EmptyFn) -> RowFn {
    let feed = feed.clone();
    let retry = feeds::feed_retry(feed.clone());
    let handler = feeds::feed_action_handler(&feed);
    Rc::new(move |ix, window, cx| {
        let start = ix.saturating_mul(media_grid::MEDIA_COLUMNS);
        if start >= cells.len() {
            let state = feed.read(cx);
            return feeds::footer(state, pal, &retry, &empty);
        }
        // A community's grid has no keyboard stops of its own.
        media_grid::grid_row(
            "community-media",
            &cells[start..],
            start,
            &handler,
            pal,
            crate::prefs::hide_sensitive(cx),
            &[],
            window,
        )
    })
}

/// One muted notice row in the header area.
fn notice(message: &str, pal: Pal) -> AnyElement {
    div()
        .px(space::LG())
        .py(space::MD())
        .with_text(type_scale::CAPTION())
        .text_color(pal.fg_secondary)
        .child(message.to_owned())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{STOP_ACTION, STOP_MORE, count_parts, list_pill_label, membership_operation};
    use crate::ui::focus::ROW_BASE;
    use crate::ui::pages::profile::{MAX_TAB_STOPS, STOP_TAB_BASE};
    use std::hint::black_box;

    #[test]
    fn the_list_pill_offers_edit_on_your_own_list_and_follow_on_another() {
        // x-web draws Edit List on your own list whatever the follow state,
        // and Follow / Following on someone else's.
        assert_eq!(list_pill_label(true, false), "Edit List");
        assert_eq!(list_pill_label(true, true), "Edit List");
        assert_eq!(list_pill_label(false, false), "Follow");
        assert_eq!(list_pill_label(false, true), "Following");
        // The tap walks the label back and forth, which is the subscription
        // write's pair (ListSubscribe / ListUnsubscribe, pinned in api).
        let mut following = false;
        following = !following;
        assert_eq!(list_pill_label(false, following), "Following");
        following = !following;
        assert_eq!(list_pill_label(false, following), "Follow");
    }

    #[test]
    fn the_list_header_stops_run_menu_then_action_in_their_own_band() {
        // x-web's reading order for the bar: the ⋯ menu, then the pill.
        assert!(black_box(STOP_MORE) < black_box(STOP_ACTION));
        // Above the shell chrome and the post page's composer tools.
        assert!(black_box(STOP_MORE) > black_box(crate::shell::compose_modal::LAST_STOP));
        assert!(black_box(STOP_MORE) > black_box(406));
        // Above profile's header band (500..515), so neither page steals the
        // other's walk...
        assert!(black_box(STOP_MORE) > black_box(STOP_TAB_BASE + MAX_TAB_STOPS.cast_signed()));
        // ...and below the rows' band (1000), so Tab reaches the timeline
        // after the header.
        assert!(black_box(STOP_ACTION) < black_box(ROW_BASE));
    }

    #[test]
    fn tab_walks_list_and_community_timelines_end_to_end() {
        use super::{Kind, TABS, community_tab_stop, next_tab};
        use crate::ui::components::{ROW_SLOT, SLOT_NAMES, action_slot};
        use crate::ui::focus::row_index;

        assert_eq!(next_tab(0, -1), TABS.len() - 1);
        assert_eq!(next_tab(TABS.len() - 1, 1), 0);

        for (kind, header) in [
            (Kind::List, vec!["more", "follow"]),
            (
                Kind::Community,
                vec!["more", "join", "Top", "Latest", "Media", "About"],
            ),
        ] {
            let action = if kind == Kind::List { "follow" } else { "join" };
            let mut stops = vec![(STOP_MORE, "more", None), (STOP_ACTION, action, None)];
            if kind == Kind::Community {
                stops.extend(
                    TABS.iter()
                        .enumerate()
                        .map(|(ix, &label)| (community_tab_stop(ix), label, None)),
                );
            }
            for row in 0..2 {
                stops.push((row_index(row, ROW_SLOT), "post", Some(row)));
                stops.extend(
                    SLOT_NAMES
                        .iter()
                        .enumerate()
                        .map(|(ix, &label)| (row_index(row, action_slot(ix)), label, Some(row))),
                );
            }

            // GPUI's Tab order is the ascending index order. Reject collisions
            // first so a same-index item cannot be hidden by the sort.
            assert!(
                stops.windows(2).all(|pair| pair[0].0 < pair[1].0),
                "{kind:?}: {stops:?}"
            );
            let walk: Vec<_> = stops
                .into_iter()
                .map(|(_, label, row)| (label, row))
                .collect();
            let mut expected: Vec<_> = header.into_iter().map(|label| (label, None)).collect();
            for row in 0..2 {
                expected.extend(
                    [
                        "post", "reply", "repost", "like", "views", "bookmark", "share",
                    ]
                    .map(|label| (label, Some(row))),
                );
            }
            assert_eq!(walk, expected, "{kind:?}");
        }
    }

    #[test]
    fn counts_split_into_a_number_and_its_noun() {
        assert_eq!(count_parts("99 Members"), ("99", "Members"));
        assert_eq!(count_parts("1.7K Followers"), ("1.7K", "Followers"));
        // A count without a noun keeps the whole sentence.
        assert_eq!(count_parts("Members"), ("Members", ""));

        // An approval-gated community asks; an open one joins; leaving is the
        // same call either way.
        assert_eq!(membership_operation(true, true), "RequestToJoinCommunity");
        assert_eq!(membership_operation(false, true), "JoinCommunity");
        assert_eq!(membership_operation(true, false), "LeaveCommunity");
        assert_eq!(membership_operation(false, false), "LeaveCommunity");
    }
}
