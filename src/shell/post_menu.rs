//! The post overflow (⋯) menu: the viewer's own posts get x-web's delete, pin,
//! reply-audience, engagement and analytics rows, then the shared copy/embed
//! rows; other posts get only the read-only ones.
//!
//! Rows are pure builders with no state of their own, so the menu lives in the
//! shell next to the toast and the media viewer: a row's ⋯ button hands the
//! post and the click position to this entity, which draws a floating layer
//! above everything and closes on a click outside it.
//!
//! The menu is modal while open: it takes keyboard focus, one highlighted row
//! follows both the pointer and the arrow keys, and Up/Down/Home/End/Enter/
//! Escape/Tab are bound in its key context so focus cannot slip to the page
//! underneath.

use crate::data::User;
use crate::shell::list_picker_sheet;
use crate::shell::{confirm, toast};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{
    self, WithTextStyle, icon, radius, shadow, size, space, type_scale, weight,
};
use gpui::{
    Anchor, Animation, AnimationExt as _, AnyElement, App, BoxShadow, ClipboardItem, Context,
    ElementId, Entity, FocusHandle, Global, KeyBinding, Pixels, Point, Render, Window, actions,
    anchored, deferred, div, ease_out_quint, point, prelude::*,
};
use std::time::Duration;

/// Public posts live under the author's handle.
const POST_URL: &str = "https://x.com";

thread_local! {
    /// Set once a screenshot run's aid has opened its menu.
    static AID_SPENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Screenshot aid: which menu `XRS_MENU_POST` asks for on this post, if any
/// and if the run has not opened its menu yet. `XRS_MENU` picks the menu
/// (`overflow` by default, or `repost`/`share`). A capture cannot click, so
/// the row asks this while it builds and the page opens the menu next tick.
pub(crate) fn aid_should_open(post_id: &str) -> Option<MenuKind> {
    // Feed rows suffix the sample id ("<id>-7"), so a prefix match keeps the
    // aid usable on a timeline as well as on a post page.
    let named = crate::dev_aid::value("XRS_MENU_POST").is_some_and(|id| {
        post_id == id
            || post_id
                .strip_prefix(&id)
                .is_some_and(|rest| rest.starts_with('-'))
    });
    if !named || AID_SPENT.with(|spent| spent.replace(true)) {
        return None;
    }
    Some(match crate::dev_aid::value("XRS_MENU").as_deref() {
        Some("repost") => MenuKind::Repost,
        Some("share") => MenuKind::Share,
        _ => MenuKind::Overflow,
    })
}

/// The key context that owns the menu's keys while it has focus.
const KEY_CONTEXT: &str = "post_menu";

actions!(
    post_menu,
    [
        MenuUp,
        MenuDown,
        MenuFirst,
        MenuLast,
        MenuActivate,
        MenuDismiss,
        /// Tab and Shift-Tab are consumed here so focus stays on the menu.
        MenuTrapFocus
    ]
);

/// What the menu acts on: the post, its author, its text and the engagement
/// the row was drawn with.
#[derive(Debug, Clone, Default)]
pub struct MenuTarget {
    pub post_id: String,
    pub screen_name: String,
    pub text: String,
    /// Whether the viewer already reposted the post, for the Repost menu's
    /// label and direction.
    pub reposted: bool,
    /// Whether the viewer already bookmarked it, for the Share menu.
    pub bookmarked: bool,
    /// Whether the post is currently pinned to the viewer's profile.
    pub pinned: bool,
    /// Whether X still lets this post be edited (the payload's `edit_control`
    /// and the 60-minute window).
    edit_post: Option<Box<crate::data::Post>>,
    /// The post's author, for the mute/block/list rows.
    pub author: User,
    /// The post's "Not interested" action, when the timeline named one.
    pub feedback: Option<crate::data::PostFeedback>,
    /// The post's media, for the Embed sheet's preview.
    pub media: Vec<crate::data::Media>,
    /// The post's timestamp, for the Embed sheet's preview.
    pub created_at: String,
    /// The post's like count, for the Embed sheet's preview footer.
    pub likes: i64,
}

impl MenuTarget {
    /// Creates a target for one post.
    pub fn new(post_id: &str, screen_name: &str, text: &str) -> Self {
        Self {
            post_id: post_id.to_owned(),
            screen_name: screen_name.to_owned(),
            text: text.to_owned(),
            reposted: false,
            bookmarked: false,
            pinned: false,
            edit_post: None,
            author: User::default(),
            feedback: None,
            media: Vec::new(),
            created_at: String::new(),
            likes: 0,
        }
    }

    /// Records the engagement the row was drawn with.
    pub fn with_engagement(mut self, reposted: bool, bookmarked: bool) -> Self {
        self.reposted = reposted;
        self.bookmarked = bookmarked;
        self
    }

    /// Records whether the post is pinned, for the Pin/Unpin wording.
    pub fn with_pin(mut self, pinned: bool) -> Self {
        self.pinned = pinned;
        self
    }

    /// Records whether X still offers editing on the post.
    pub fn with_edit(mut self, post: &crate::data::Post) -> Self {
        if crate::data::composer::edit_open(post, crate::data::composer::now_msecs()) {
            self.edit_post = Some(Box::new(post.clone()));
        }
        self
    }

    /// The same, for a row that took its copy once when the frame was built.
    pub fn with_edit_snapshot(mut self, post: Option<Box<crate::data::Post>>) -> Self {
        self.edit_post = post;
        self
    }

    fn may_edit(&self, cx: &App) -> bool {
        self.edit_post.as_ref().is_some_and(|post| {
            crate::service::viewer(cx).is_some_and(|viewer| {
                crate::data::composer::may_edit(
                    post,
                    &viewer.id,
                    crate::service::edit_subscription(cx),
                    crate::data::composer::now_msecs(),
                )
            })
        })
    }

    /// Records the post's author, for the account rows.
    pub fn with_author(mut self, author: User) -> Self {
        self.author = author;
        self
    }

    /// Records what the Embed sheet's preview draws: the media, the timestamp
    /// and the like count.
    pub fn with_preview(
        mut self,
        media: Vec<crate::data::Media>,
        created_at: &str,
        likes: i64,
    ) -> Self {
        self.media = media;
        created_at.clone_into(&mut self.created_at);
        self.likes = likes;
        self
    }

    /// Records the post's timeline feedback, for "Not interested".
    pub fn with_feedback(mut self, feedback: Option<crate::data::PostFeedback>) -> Self {
        self.feedback = feedback;
        self
    }

    /// Whether the viewer wrote the post, which unlocks the owner-only rows.
    fn is_mine(&self, cx: &App) -> bool {
        crate::service::viewer(cx).is_some_and(|viewer| {
            if self.author.id.is_empty() || viewer.id.is_empty() {
                viewer.screen_name.eq_ignore_ascii_case(&self.screen_name)
            } else {
                self.author.id == viewer.id
            }
        })
    }

    /// The post's public URL.
    pub fn url(&self) -> String {
        format!("{POST_URL}/{}/status/{}", self.screen_name, self.post_id)
    }
}

/// What a menu row does with the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Move {
    /// Copy the post's URL.
    Link,
    /// Hand the post to the system browser.
    OpenInBrowser,
    /// Copy the post's text.
    Text,
    /// Repost, or undo the viewer's own repost.
    Repost,
    /// Quote the post: opens the composer with its card under the editor.
    Quote,
    /// Hand the post to the system share sheet.
    ShareVia,
    /// x-web's first share row: send the post into a chat. xrs has no message
    /// composer that accepts an attachment, so it opens x.com's in the webview.
    SendViaChat,
    /// Bookmark the post.
    Bookmark,
    /// Choose a folder for an existing sample bookmark.
    BookmarkFolder,
    /// Delete the viewer's own post, after x-web's confirmation.
    Delete,
    /// Rewrite the viewer's own post inside X's 60-minute edit window.
    Edit,
    /// Pin the post to the viewer's profile, or unpin it.
    Pin,
    /// Change the post's reply audience.
    ReplyAudience,
    /// Open the post's quotes, reposts and likes.
    Engagements,
    /// Show the post's embed markup.
    Embed,
    /// Open the post's analytics page.
    Analytics,
    /// Hide this post and ask X to show fewer like it.
    NotInterested,
    /// Mute or unmute the post's author.
    Mute,
    /// Block or unblock the post's author.
    Block,
    /// Open X's report flow for the post.
    Report,
    /// Add or remove the author from one of the viewer's Lists.
    Lists,
}

/// One menu row: a stable id, its action and its label.
///
/// A row whose label depends on state ("Undo repost", "Remove Bookmark") is
/// answered by `label_for` below.
#[derive(Debug, Clone, Copy)]
struct Row {
    id: &'static str,
    what: Move,
    label: &'static str,
    /// x-web gives every row in this menu a leading glyph.
    icon: Icon,
    /// x-web's emphasized row (Delete) is painted in its destructive red.
    destructive: bool,
}

/// Which menu a button opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuKind {
    /// The row's ⋯ button.
    Overflow,
    /// The row's repost button: Repost (or Undo repost) and Quote.
    Repost,
    /// The row's share button: Copy link, Share via… and Bookmark.
    Share,
}

impl MenuKind {
    /// The rows this menu shows, in x-web's order.
    fn rows(self) -> &'static [Row] {
        match self {
            Self::Overflow => &OVERFLOW_ROWS,
            Self::Repost => &REPOST_ROWS,
            Self::Share => &SHARE_ROWS,
        }
    }

    /// The rows the open menu actually lists: an owner-only row is dropped on
    /// someone else's post, exactly as x-web hides it.
    fn visible_rows(self, mine: bool, editable: bool) -> Vec<Row> {
        self.rows()
            .iter()
            .copied()
            .filter(|row| row.visible(mine, editable))
            .collect()
    }
    fn rows_for_post(self, target: &MenuTarget, mine: bool, cx: &App) -> Vec<Row> {
        let mut rows = self.visible_rows(mine, target.may_edit(cx));
        if matches!(self, Self::Share) && target.bookmarked && crate::service::folders_available(cx)
        {
            rows.push(BOOKMARK_FOLDER_ROW);
        }
        rows
    }
}

impl Row {
    /// Whether this row is listed for the target.
    fn visible(self, mine: bool, editable: bool) -> bool {
        match self.what {
            // x-web offers Edit only while the payload says the post may still
            // be rewritten, which is a Premium feature and a 60-minute window.
            Move::Edit => mine && editable,
            Move::Delete | Move::Pin | Move::ReplyAudience | Move::Analytics => mine,
            Move::NotInterested | Move::Mute | Move::Block | Move::Report | Move::Lists => !mine,
            // x-web offers the engagement page on any post, and the copy/embed
            // rows on both.
            Move::Link
            | Move::OpenInBrowser
            | Move::Text
            | Move::Repost
            | Move::Quote
            | Move::ShareVia
            | Move::Bookmark
            | Move::BookmarkFolder
            | Move::Embed
            | Move::Engagements
            | Move::SendViaChat => true,
        }
    }
}

/// The rows in x-web's order: the owner-only actions first, then the shared
/// copy and embed rows.
const OVERFLOW_ROWS: [Row; 15] = [
    // x-web's order is its action menu's key list (`nJ` in the saved bundle):
    // the feedback row first, then the account rows, then the post's own
    // actions, the engagement/embed pair, Report last. Rows xrs adds beyond
    // x-web's list (Copy link, Open in browser, Copy text) keep that tail.
    Row {
        id: "menu-not-interested",
        what: Move::NotInterested,
        label: "Not interested in this post",
        icon: Icon::TrendFeedback,
        destructive: false,
    },
    Row {
        id: "menu-lists",
        what: Move::Lists,
        label: "Add/remove from Lists",
        icon: Icon::Lists,
        destructive: false,
    },
    Row {
        id: "menu-mute",
        what: Move::Mute,
        label: "Mute",
        icon: Icon::Mute,
        destructive: false,
    },
    Row {
        id: "menu-block",
        what: Move::Block,
        label: "Block",
        icon: Icon::Block,
        destructive: false,
    },
    Row {
        id: "menu-edit",
        what: Move::Edit,
        label: "Edit post",
        icon: Icon::Pencil,
        destructive: false,
    },
    Row {
        id: "menu-delete",
        what: Move::Delete,
        label: "Delete",
        icon: Icon::Trash,
        destructive: true,
    },
    Row {
        id: "menu-pin",
        what: Move::Pin,
        label: "Pin to your profile",
        icon: Icon::Pin,
        destructive: false,
    },
    Row {
        id: "menu-reply-audience",
        what: Move::ReplyAudience,
        label: "Change who can reply",
        icon: Icon::Globe,
        destructive: false,
    },
    Row {
        id: "menu-engagements",
        what: Move::Engagements,
        label: "View post engagements",
        icon: Icon::BarChart,
        destructive: false,
    },
    Row {
        id: "menu-embed",
        what: Move::Embed,
        label: "Embed",
        icon: Icon::Code,
        destructive: false,
    },
    Row {
        id: "menu-report",
        what: Move::Report,
        label: "Report post",
        icon: Icon::Flag,
        destructive: false,
    },
    Row {
        id: "menu-analytics",
        what: Move::Analytics,
        label: "View post analytics",
        icon: Icon::Views,
        destructive: false,
    },
    Row {
        id: "menu-copy-link",
        what: Move::Link,
        label: "Copy link",
        icon: Icon::Link,
        destructive: false,
    },
    Row {
        id: "menu-open-browser",
        what: Move::OpenInBrowser,
        label: "Open in browser",
        icon: Icon::ArrowUpRight,
        destructive: false,
    },
    Row {
        id: "menu-copy-text",
        what: Move::Text,
        label: "Copy text",
        icon: Icon::Book,
        destructive: false,
    },
];

/// The repost button's menu: x-web offers Repost (Undo repost once done) and
/// Quote.
const REPOST_ROWS: [Row; 2] = [
    Row {
        id: "menu-repost",
        what: Move::Repost,
        label: "Repost",
        icon: Icon::Repost,
        destructive: false,
    },
    Row {
        id: "menu-quote",
        what: Move::Quote,
        label: "Quote",
        icon: Icon::Quote,
        destructive: false,
    },
];

/// The share button's menu: Copy link, Share via… and the bookmark toggle.
const SHARE_ROWS: [Row; 4] = [
    // x-web's share menu builds from the key list
    // [DM, COPY_LINK, SHARE_VIA, BOOKMARK, POST_VIDEO, POST_PHOTO,
    // DOWNLOAD_VIDEO] and the first four are the ones xrs can do. Its copy is
    // the menu's own: "Send via Chat", "Copy link", "Share post via …" and then
    // the bookmark toggle.
    Row {
        id: "menu-share-dm",
        what: Move::SendViaChat,
        label: "Send via Chat",
        icon: Icon::Send,
        destructive: false,
    },
    Row {
        id: "menu-share-copy",
        what: Move::Link,
        label: "Copy link",
        icon: Icon::Link,
        destructive: false,
    },
    Row {
        id: "menu-share-via",
        what: Move::ShareVia,
        label: "Share post via …",
        icon: Icon::Share,
        destructive: false,
    },
    Row {
        id: "menu-share-bookmark",
        what: Move::Bookmark,
        label: "Bookmark",
        icon: Icon::BookmarkAdd,
        destructive: false,
    },
];

const BOOKMARK_FOLDER_ROW: Row = Row {
    id: "menu-share-bookmark-folder",
    what: Move::BookmarkFolder,
    label: "Bookmark to Folder",
    icon: Icon::BookmarkAdd,
    destructive: false,
};

/// The open menu: the target plus the window position it was opened at.
struct Open {
    target: MenuTarget,
    position: Point<Pixels>,
    /// Element id for the entrance animation, unique to this post and open.
    id: ElementId,
    /// Which menu this is, which picks its rows.
    kind: MenuKind,
}

/// The floating post menu; installed once by the shell.
pub struct PostMenu {
    open: Option<Open>,
    /// The row drawn as hovered: the pointer and the keyboard share it.
    highlight: usize,
    focus: FocusHandle,
    /// Set on open; the render that follows claims focus, since opening has
    /// no `Window` to focus with.
    focus_pending: bool,
    return_focus: Option<FocusHandle>,
}

impl PostMenu {
    /// A closed menu with a focus handle to claim when it opens.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            open: None,
            highlight: 0,
            focus: cx.focus_handle(),
            focus_pending: false,
            return_focus: None,
        }
    }

    /// Opens the menu for a post at a window position, replacing any open one.
    fn show(&mut self, kind: MenuKind, target: MenuTarget, position: Point<Pixels>) {
        let id = ElementId::Name(format!("{:?}-menu-open-{}", kind, target.post_id).into());
        self.open = Some(Open {
            target,
            position,
            id,
            kind,
        });
        self.highlight = 0;
        self.focus_pending = true;
    }

    /// Closes the menu; focus returns to the page on the next render.
    fn close(&mut self, cx: &mut Context<'_, Self>) {
        self.open = None;
        cx.notify();
    }

    /// Moves the highlight by one row, wrapping at either end.
    fn step(&mut self, by: isize, cx: &mut Context<'_, Self>) {
        let Some(open) = self.open.as_ref() else {
            return;
        };
        let mine = open.target.is_mine(cx);
        let count = open
            .kind
            .rows_for_post(&open.target, mine, cx)
            .len()
            .cast_signed();
        self.highlight = (self.highlight.cast_signed() + by)
            .rem_euclid(count)
            .cast_unsigned();
        cx.notify();
    }

    /// Moves the highlight to the first or last row.
    fn jump(&mut self, last: bool, cx: &mut Context<'_, Self>) {
        let Some(open) = self.open.as_ref() else {
            return;
        };
        let mine = open.target.is_mine(cx);
        self.highlight = if last {
            open.kind
                .rows_for_post(&open.target, mine, cx)
                .len()
                .saturating_sub(1)
        } else {
            0
        };
        cx.notify();
    }

    /// Runs the highlighted row's action and closes the menu.
    fn activate(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        let Some(open) = self.open.take() else {
            return;
        };
        cx.notify();
        let mine = open.target.is_mine(cx);
        let what = open
            .kind
            .rows_for_post(&open.target, mine, cx)
            .get(self.highlight)
            .map_or(Move::Link, |row| row.what);
        self.run(what, &open.target, window, cx);
    }
    fn run(&self, what: Move, target: &MenuTarget, window: &Window, cx: &mut App) {
        if matches!(what, Move::BookmarkFolder) {
            super::bookmark_folder_picker::open(&target.post_id, self.return_focus.clone(), cx);
        } else {
            act(what, target, window, cx);
        }
    }
}

/// The entrance animation; `with_animation` paints the end state without
/// scheduling frames when reduce motion is on.
fn entrance() -> Animation {
    Animation::new(Duration::from_millis(tokens::motion::FAST_MS)).with_easing(ease_out_quint())
}

impl Render for PostMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(open) = self.open.as_ref() else {
            // A closed menu must not keep the keyboard trapped.
            if self.focus.is_focused(window) {
                window.blur(cx);
            }
            return div().into_any_element();
        };
        if self.focus_pending {
            self.return_focus = window.focused(cx).filter(|focus| *focus != self.focus);
            window.focus(&self.focus, cx);
            self.focus_pending = false;
        }
        let target = open.target.clone();
        let position = open.position;
        let menu_id = open.id.clone();
        let highlight = self.highlight;
        let focus = self.focus.clone();
        let pal = theme::pal(cx);
        let mine = target.is_mine(cx);
        deferred(
            anchored()
                // The menu hangs below the ⋯ button's right edge, like x-web's
                // row dropdown, and snaps inside the window when it would not fit.
                .anchor(Anchor::TopRight)
                .position(position)
                .offset(point(space::XS(), space::XS()))
                .snap_to_window_with_margin(space::SM())
                .child(menu_panel(
                    open.kind,
                    &target,
                    menu_id,
                    pal,
                    highlight,
                    mine,
                    &focus,
                    cx,
                )),
        )
        .priority(crate::shell::layer::Layer::Menu.priority())
        .into_any_element()
    }
}

/// The menu card: a bordered, shadowed column of action rows.
#[expect(
    clippy::too_many_arguments,
    reason = "the panel threads the menu kind, its target, animation id, palette, highlight and focus"
)]
fn menu_panel(
    kind: MenuKind,
    target: &MenuTarget,
    id: ElementId,
    pal: Pal,
    highlight: usize,
    mine: bool,
    focus: &FocusHandle,
    cx: &mut Context<'_, PostMenu>,
) -> AnyElement {
    let mut panel = div()
        .id("post-menu")
        .key_context(KEY_CONTEXT)
        .track_focus(focus)
        .on_action(cx.listener(|this: &mut PostMenu, _: &MenuUp, _, cx| this.step(-1, cx)))
        .on_action(cx.listener(|this: &mut PostMenu, _: &MenuDown, _, cx| this.step(1, cx)))
        .on_action(cx.listener(|this: &mut PostMenu, _: &MenuFirst, _, cx| this.jump(false, cx)))
        .on_action(cx.listener(|this: &mut PostMenu, _: &MenuLast, _, cx| this.jump(true, cx)))
        .on_action(
            cx.listener(|this: &mut PostMenu, _: &MenuActivate, window, cx| this.activate(window, cx)),
        )
        .on_action(cx.listener(|this: &mut PostMenu, _: &MenuDismiss, _, cx| this.close(cx)))
        // The binding alone keeps Tab away from the page; consuming the action
        // here also documents why it exists.
        .on_action(|_: &MenuTrapFocus, _, cx| cx.stop_propagation())
        .min_w(size::MENU_MIN())
        .flex()
        .flex_col()
        .rounded(radius::CARD())
        .bg(pal.bg)
        .border_1()
        .border_color(pal.border)
        .shadow(menu_shadow())
        .overflow_hidden()
        .text_color(pal.fg)
        // A floating layer is a sibling of the page, so the menu must claim
        // the pointer: without this a row click would also open the post.
        .occlude()
        .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close(cx)));
    for (index, row) in kind.rows_for_post(target, mine, cx).iter().enumerate() {
        panel = panel.child(menu_item(index, *row, index == highlight, target, pal, cx));
    }
    panel
        .with_animation(id, entrance(), Styled::opacity)
        .into_any_element()
}

/// x-web's two-layer dropdown shadow.
pub(crate) fn menu_shadow() -> Vec<BoxShadow> {
    let color = shadow::MENU_COLOR.into();
    vec![
        BoxShadow::new(shadow::MENU_OFFSET(), shadow::MENU_OFFSET(), color)
            .blur_radius(shadow::MENU_BLUR()),
        BoxShadow::new(shadow::MENU_OFFSET(), shadow::MENU_OFFSET(), color)
            .blur_radius(shadow::MENU_CONTACT_BLUR())
            .spread_radius(shadow::MENU_CONTACT_SPREAD()),
    ]
}

/// One menu row: full-width, hover-washed, 15px label.
///
/// The hover wash is the shared highlight, so the pointer and the arrow keys
/// never disagree about which row Enter would run.
fn menu_item(
    index: usize,
    row: Row,
    highlighted: bool,
    target: &MenuTarget,
    pal: Pal,
    cx: &mut Context<'_, PostMenu>,
) -> AnyElement {
    let label = label_for(row, target);
    let target = target.clone();
    let what = row.what;
    // x-web paints its emphasized row (Delete) in the destructive red, label
    // and glyph alike.
    let color = if row.destructive {
        tokens::color::DANGER
    } else {
        pal.fg
    };
    div()
        .id(row.id)
        .h(size::MENU_ITEM())
        .w_full()
        .flex()
        .items_center()
        .gap(space::MD())
        .px(space::LG())
        .cursor_pointer()
        .with_text(type_scale::BODY())
        // x-web's menu rows are bold with a leading glyph, all in the page
        // colour; the emphasized one is red.
        .font_weight(weight::BOLD)
        .text_color(color)
        .when(highlighted, |el| el.bg(pal.hover))
        .on_hover(
            cx.listener(move |this: &mut PostMenu, hovered: &bool, _, cx| {
                if *hovered && this.highlight != index {
                    this.highlight = index;
                    cx.notify();
                }
            }),
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            this.close(cx);
            this.run(what, &target, window, cx);
        }))
        .child(icon_el(row.icon, color, icon::CONTEXT()))
        .child(label)
        .into_any_element()
}

/// The words a row shows: x-web flips "Repost"/"Bookmark" once the viewer has
/// already engaged, and the menu must agree with the row behind it.
fn label_for(row: Row, target: &MenuTarget) -> String {
    match row.what {
        Move::Repost if target.reposted => String::from("Undo repost"),
        Move::Bookmark if target.bookmarked => String::from("Remove from Bookmarks"),
        Move::Pin if target.pinned => String::from("Unpin from profile"),
        Move::Mute => format!(
            "{} @{}",
            if target.author.muting {
                "Unmute"
            } else {
                "Mute"
            },
            target.screen_name
        ),
        Move::Block => format!(
            "{} @{}",
            if target.author.blocking {
                "Unblock"
            } else {
                "Block"
            },
            target.screen_name
        ),
        _ => String::from(row.label),
    }
}

/// Runs a menu action: clipboard writes confirm with the shared toast.
fn act(what: Move, target: &MenuTarget, window: &Window, cx: &mut App) {
    let url = target.url();
    match what {
        Move::Link => copy(&url, cx),
        Move::OpenInBrowser => crate::shell::open_external_url(cx, &url),
        Move::Text => copy(&target.text, cx),
        // The repost menu drives the same service toggle the action bar's
        // button uses, so the row redraws from the engagement store.
        Move::Repost => {
            crate::service::toggle_repost(&target.post_id, !target.reposted, cx);
        }
        Move::Quote => {
            crate::ui::nav::navigate(
                cx,
                crate::ui::nav::Route::Compose {
                    reply_to: None,
                    quote: Some(target.post_id.clone()),
                },
            );
        }
        // Windows' own share sheet: the post's permalink lands in whatever
        // app the reader picks (the system UI, not an xrs surface).
        Move::ShareVia => {
            if let Err(error) = crate::share::share(window, &url, "Post on X", &target.text) {
                log::warn!("share sheet unavailable: {error}");
                toast::show_message(cx, "The Windows share sheet could not open");
            }
        }
        // x-web pushes its message composer with the post attached; xrs has no
        // composer that takes an attachment, so the signed-in webview opens
        // x.com's (the post itself does not travel in the URL).
        Move::SendViaChat => {
            crate::shell::webview::open(
                crate::shell::webview::SEND_VIA_CHAT_URL,
                "Send via Chat",
                cx,
            );
        }
        Move::BookmarkFolder => {} // handled by PostMenu::run, which has the opener's focus
        Move::Bookmark => {
            crate::service::toggle_bookmark(&target.post_id, !target.bookmarked, cx);
        }
        // x-web asks first, with its own copy; only the confirm pill runs the
        // delete.
        Move::Delete => {
            let id = target.post_id.clone();
            confirm::ask(
                "Delete post?",
                Some(
                    "This can't be undone and it will be removed from your profile, the timeline of any accounts that follow you, and from search results.",
                ),
                "Delete",
                true,
                move |cx| crate::service::delete_post(&id, cx),
                cx,
            );
        }
        Move::Edit => open_editor(target, cx),
        Move::Pin => {
            crate::service::set_pinned(&target.post_id, !target.pinned, cx);
        }
        Move::ReplyAudience => crate::shell::reply_audience::open(&target.post_id, cx),
        Move::Engagements => crate::ui::nav::navigate(
            cx,
            crate::ui::nav::Route::Engagements(target.post_id.clone()),
        ),
        Move::Embed => crate::shell::embed_sheet::open(target.clone(), cx),
        Move::Analytics => {
            let url = format!(
                "https://x.com/{}/status/{}/analytics",
                target.screen_name, target.post_id
            );
            crate::shell::webview::open(&url, "Post analytics", cx);
        }
        Move::NotInterested => {
            crate::service::not_interested(&target.post_id, target.feedback.as_ref(), cx);
        }
        // The account rows reuse the profile menu's moderation: no Mute
        // confirmation, x-web's Unmute/Unblock questions, and its Block body.
        Move::Mute => moderate(target, false, cx),
        Move::Block => moderate(target, true, cx),
        // x.com's report flow has no URL of its own (it starts from x-web's
        // menus with the reported item in router state), so the row hands the
        // post to the web window, where the real flow sits behind its ⋯ menu.
        Move::Report => {
            let url = crate::shell::webview::report_post_url(&target.screen_name, &target.post_id);
            crate::shell::webview::open(&url, "Report", cx);
        }
        Move::Lists => list_picker_sheet::open(&target.author, cx),
    }
}

/// Opens the compose sheet on the post, ready to submit an edit.
/// Reuses the author's overflow actions for the timeline's U/X keys.
pub(crate) fn moderate(target: &MenuTarget, blocking: bool, cx: &mut App) {
    if target.is_mine(cx) || target.author.id.is_empty() {
        return;
    }
    let action = if blocking { Move::Block } else { Move::Mute };
    match action {
        Move::Mute if target.author.muting => {
            let subject = target.author.clone();
            confirm::ask(
                &format!("Unmute @{}?", target.screen_name),
                Some("Posts from this account will now be allowed in your Home timeline."),
                "Unmute",
                false,
                move |cx| crate::service::toggle_mute(&subject, false, cx),
                cx,
            );
        }
        Move::Mute => crate::service::toggle_mute(&target.author, true, cx),
        Move::Block if target.author.blocking => {
            let subject = target.author.clone();
            confirm::ask(
                &format!("Unblock @{}?", target.screen_name),
                Some("They will be able to follow you and engage with your public posts."),
                "Unblock",
                false,
                move |cx| crate::service::toggle_block(&subject, false, cx),
                cx,
            );
        }
        Move::Block => {
            let subject = target.author.clone();
            let body = crate::shell::profile_menu::block_body(&target.screen_name);
            confirm::ask(
                &format!("Block @{}?", target.screen_name),
                Some(&body),
                "Block",
                true,
                move |cx| crate::service::toggle_block(&subject, true, cx),
                cx,
            );
        }
        _ => {}
    }
}

fn open_editor(target: &MenuTarget, cx: &mut App) {
    let Some(shell) = cx
        .try_global::<crate::shell::ShellHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    if let Some(post) = target.edit_post.as_deref() {
        shell.update(cx, |this, cx| this.open_edit(post, cx));
    }
}

/// Copies text to the clipboard and confirms with the shared toast.
fn copy(text: &str, cx: &mut App) {
    if text.is_empty() {
        return;
    }
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
    toast::show(cx);
}

/// Registers the menu's keys; they only fire while the menu has focus.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", MenuUp, Some(KEY_CONTEXT)),
        KeyBinding::new("down", MenuDown, Some(KEY_CONTEXT)),
        KeyBinding::new("home", MenuFirst, Some(KEY_CONTEXT)),
        KeyBinding::new("end", MenuLast, Some(KEY_CONTEXT)),
        KeyBinding::new("enter", MenuActivate, Some(KEY_CONTEXT)),
        KeyBinding::new("escape", MenuDismiss, Some(KEY_CONTEXT)),
        KeyBinding::new("tab", MenuTrapFocus, Some(KEY_CONTEXT)),
        KeyBinding::new("shift-tab", MenuTrapFocus, Some(KEY_CONTEXT)),
    ]);
}

/// Global handle to the menu entity, installed by the shell.
pub struct PostMenuHandle(pub Entity<PostMenu>);

impl Global for PostMenuHandle {}

/// Closes the menu if it is open; returns whether it closed something.
///
/// Escape reaches this first, so dismiss exits the menu before it navigates.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(menu) = cx
        .try_global::<PostMenuHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if menu.read(cx).open.is_none() {
        return false;
    }
    menu.update(cx, PostMenu::close);
    true
}

/// Opens a post menu at a click position; a no-op before the shell installs it.
pub fn open_with(kind: MenuKind, target: MenuTarget, position: Point<Pixels>, cx: &mut App) {
    let Some(menu) = cx
        .try_global::<PostMenuHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    if kind == MenuKind::Overflow && target.is_mine(cx) && target.edit_post.is_some() {
        crate::service::check_edit_subscription(cx);
    }
    menu.update(cx, |menu, cx| {
        menu.show(kind, target, position);
        cx.notify();
    });
}

/// Opens the row's ⋯ menu.
pub fn open(target: MenuTarget, position: Point<Pixels>, cx: &mut App) {
    open_with(MenuKind::Overflow, target, position, cx);
}

#[cfg(test)]
mod tests {
    use super::{MenuKind, MenuTarget, Move, OVERFLOW_ROWS, Row, SHARE_ROWS, label_for};

    #[test]
    fn a_target_builds_the_canonical_post_url() {
        let target = MenuTarget::new("42", "ada", "hello");
        assert_eq!(target.url(), "https://x.com/ada/status/42");
        assert_eq!(target.text, "hello");
        assert!(!target.reposted, "a plain target is not engaged");
    }

    #[test]
    fn the_overflow_rows_keep_x_webs_order_and_distinct_ids() {
        assert_eq!(
            OVERFLOW_ROWS.map(|row| row.what),
            [
                // x-web's action-menu key order (`nJ`): feedback, Lists,
                // Mute, Block, Edit, Delete, Pin, reply audience, engagements,
                // Embed, Report, analytics; our extra copy rows close it.
                Move::NotInterested,
                Move::Lists,
                Move::Mute,
                Move::Block,
                Move::Edit,
                Move::Delete,
                Move::Pin,
                Move::ReplyAudience,
                Move::Engagements,
                Move::Embed,
                Move::Report,
                Move::Analytics,
                Move::Link,
                Move::OpenInBrowser,
                Move::Text,
            ]
        );
        let mut ids: Vec<&str> = OVERFLOW_ROWS.iter().map(|row| row.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), OVERFLOW_ROWS.len(), "element ids must be unique");
    }

    #[test]
    fn the_overflow_menu_hides_owner_and_guest_rows_the_right_way() {
        let guest: Vec<Move> = MenuKind::Overflow
            .visible_rows(false, true)
            .iter()
            .map(|row| row.what)
            .collect();
        for row in [
            Move::NotInterested,
            Move::Mute,
            Move::Block,
            Move::Report,
            Move::Lists,
        ] {
            assert!(
                guest.contains(&row),
                "{row:?} is offered on someone else's post"
            );
        }
        assert!(
            guest.contains(&Move::Engagements),
            "x-web offers the engagement page on anyone's post"
        );
        assert!(!guest.contains(&Move::Delete), "Delete is owner-only");
        assert!(!guest.contains(&Move::Edit), "Edit is owner-only");
        assert!(!guest.contains(&Move::Pin), "Pin is owner-only");
        assert!(!guest.contains(&Move::Analytics), "Analytics is owner-only");

        let mine: Vec<Move> = MenuKind::Overflow
            .visible_rows(true, true)
            .iter()
            .map(|row| row.what)
            .collect();
        assert!(mine.contains(&Move::Delete));
        assert!(mine.contains(&Move::Pin));
        assert!(
            mine.contains(&Move::Edit),
            "an editable own post offers Edit"
        );
        let closed: Vec<Move> = MenuKind::Overflow
            .visible_rows(true, false)
            .iter()
            .map(|row| row.what)
            .collect();
        assert!(
            !closed.contains(&Move::Edit),
            "the edit window closed: no Edit row"
        );
        assert!(
            !mine.contains(&Move::Mute) && !mine.contains(&Move::Block),
            "mute/block never appear on your own post"
        );
    }

    #[test]
    fn mute_and_block_rows_flip_their_wording() {
        let plain = MenuTarget::new("42", "ada", "hi");
        assert_eq!(label_for(mute_row(), &plain), "Mute @ada");
        let mut muted = MenuTarget::new("42", "ada", "hi");
        muted.author.muting = true;
        assert_eq!(label_for(mute_row(), &muted), "Unmute @ada");
        let mut blocked = MenuTarget::new("42", "ada", "hi");
        blocked.author.blocking = true;
        assert_eq!(label_for(block_row(), &blocked), "Unblock @ada");
    }

    fn mute_row() -> Row {
        *OVERFLOW_ROWS
            .iter()
            .find(|row| row.what == Move::Mute)
            .expect("a mute row")
    }

    fn block_row() -> Row {
        *OVERFLOW_ROWS
            .iter()
            .find(|row| row.what == Move::Block)
            .expect("a block row")
    }

    #[test]
    fn the_repost_menu_offers_repost_and_quote() {
        let rows = MenuKind::Repost.rows();
        assert_eq!(rows.len(), 2);
        assert_eq!([rows[0].what, rows[1].what], [Move::Repost, Move::Quote]);
        assert_eq!(rows[0].label, "Repost");
    }

    #[test]
    fn the_share_menu_copies_shares_and_bookmarks() {
        // x-web's share key list is [DM, COPY_LINK, SHARE_VIA, BOOKMARK, ...];
        // the four xrs can do keep that order and its copy.
        let rows = MenuKind::Share.rows();
        assert_eq!(
            SHARE_ROWS.map(|row| row.what),
            [
                Move::SendViaChat,
                Move::Link,
                Move::ShareVia,
                Move::Bookmark
            ]
        );
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].label, "Send via Chat");
        assert_eq!(rows[2].label, "Share post via …");
        assert_eq!(rows[3].label, "Bookmark");
    }

    #[test]
    fn engaged_rows_switch_to_their_undo_wording() {
        let fresh = MenuTarget::new("42", "ada", "hi");
        let engaged = MenuTarget::new("42", "ada", "hi").with_engagement(true, true);
        assert_eq!(label_for(MenuKind::Repost.rows()[0], &fresh), "Repost");
        assert_eq!(
            label_for(MenuKind::Repost.rows()[0], &engaged),
            "Undo repost"
        );
        assert_eq!(
            label_for(MenuKind::Share.rows()[3], &engaged),
            "Remove from Bookmarks"
        );
        assert_eq!(label_for(MenuKind::Share.rows()[3], &fresh), "Bookmark");
    }
}
