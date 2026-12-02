//! Timeline rows and the focal (detail-page) post.
//!
//! Anatomy follows the x-web client measured at 1:1: a row is 16px padded,
//! the 40px avatar sits 8px left of the text column, the name line is 20px
//! tall and carries the Grok and overflow buttons at its right, and the action
//! bar spreads four counted actions over 472px with the bookmark/share pair in
//! the remaining space. The focal post drops the avatar column entirely: its
//! text, media and cards run the full width, so a standalone post reads like
//! x-web's detail page.
//!
//! FROZEN CONTRACT: `PostAction`, `PostActionHandler` and the signature of
//! `post_row` must not change; pages depend on them. (`ThreadMore` was added
//! for conversation modules: every page needs one arm for it.) Pages that want
//! the action buttons in the Tab order call `post_row_at`, which takes the
//! row's ordinal plus the window and app; `post_row` stays the window-free
//! builder for tests and benchmarks.

use super::button::{ButtonSize, follow_button, follow_handler};
use super::{PostCtx, avatar_button, post_overflow_button, scoped_id};
use crate::data::models::{CardKind, CommunityNote, Poll, PollChoice};
use crate::data::{LinkCard, Media, Post, PostMetrics};
use crate::ui::a11y::Named;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::Pal;
use crate::ui::tokens::{
    self, TextStyle, WithTextStyle, alpha, avatar, icon, radius, ratio, size, space, type_scale,
    weight,
};
use gpui::{AnyElement, App, ElementId, ObjectFit, Pixels, Rgba, Window, div, img, prelude::*, px};
use std::rc::Rc;

#[derive(Debug, Clone, PartialEq)]
pub enum PostAction {
    Open(String),
    Reply(String),
    Repost(String),
    Like(String),
    Bookmark(String),
    Share(String),
    OpenProfile(String),
    OpenMedia(Vec<Media>, usize),
    OpenUrl(String),
    OpenHashtag(String),
    /// "Show more replies" on a conversation module: page the module cursor of
    /// this post and splice the rest of the thread in place. Pages without a
    /// feed fall back to opening the post.
    ThreadMore(String),
    /// "Translate post": reveal the payload's Grok translation (or flip back to
    /// the original).
    Translate(String),
    /// The view count on the viewer's own post: open X's analytics page.
    Views(String),
    /// "Show more" / "Show less" on a long post: the row keeps the reader's
    /// place, so expanding happens inside it.
    ExpandText(String),
    /// "Last edited" on an edited post: x-web opens the edit-history page,
    /// which xrs hands to the signed-in webview.
    OpenEditHistory(String),
}

pub type PostActionHandler = Rc<dyn Fn(PostAction, &mut Window, &mut App)>;

/// The action-bar buttons (web-ui.md S4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActionKind {
    Reply,
    Repost,
    Like,
    Views,
    Bookmark,
    Share,
}

/// Which surface an action bar belongs to.
///
/// x-web grows the glyphs to 22.5px on a standalone post, where the bar also
/// carries a bookmark count instead of a view count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BarKind {
    /// A timeline row: 20px glyphs in 34px pills, counts on the first four.
    Row,
    /// A post-detail post: 22.5px glyphs in 36px pills, bookmark counts.
    Focal,
}

/// Timeline/search rows show the recipient; post-page conversation rows don't.
#[derive(Clone, Copy)]
enum RowSurface {
    Feed,
    Conversation,
}

impl RowSurface {
    fn reply_recipient(self, post: &Post) -> Option<&str> {
        match self {
            Self::Feed => post
                .replying_to
                .as_deref()
                .filter(|handle| !handle.is_empty()),
            Self::Conversation => None,
        }
    }
}

impl BarKind {
    /// Glyph size inside an action pill.
    fn glyph(self) -> Pixels {
        match self {
            Self::Row => icon::ACTION(),
            Self::Focal => icon::ACTION_LARGE(),
        }
    }

    /// Hover-pill diameter.
    fn target(self) -> Pixels {
        match self {
            Self::Row => size::ACTION_TARGET(),
            Self::Focal => size::ACTION_TARGET_LARGE(),
        }
    }

    /// Whether the action shows its count on this surface.
    fn counts(self, kind: ActionKind) -> bool {
        match self {
            Self::Row => matches!(
                kind,
                ActionKind::Reply | ActionKind::Repost | ActionKind::Like | ActionKind::Views
            ),
            Self::Focal => !matches!(kind, ActionKind::Views | ActionKind::Share),
        }
    }
}

impl ActionKind {
    /// Icon for the current engaged state.
    fn icon(self, engaged: bool) -> Icon {
        match (self, engaged) {
            (Self::Reply, _) => Icon::Reply,
            (Self::Repost, false) => Icon::Repost,
            (Self::Repost, true) => Icon::RepostFilled,
            (Self::Like, false) => Icon::Like,
            (Self::Like, true) => Icon::LikeFilled,
            (Self::Views, _) => Icon::Views,
            // x-web draws the plain bookmark outline beside a share arrow,
            // not the add-bookmark glyph the older client used.
            (Self::Bookmark, false) => Icon::Bookmarks,
            (Self::Bookmark, true) => Icon::BookmarksFilled,
            (Self::Share, _) => Icon::Share,
        }
    }

    /// Stable element id, unique among siblings inside one row.
    fn id(self) -> &'static str {
        match self {
            Self::Reply => "reply",
            Self::Repost => "repost",
            Self::Like => "like",
            Self::Views => "views",
            Self::Bookmark => "bookmark",
            Self::Share => "share",
        }
    }

    /// Whether the pill fires an action. Views is the only icon-only cell,
    /// so a row asks this instead of allocating an action just to test it.
    fn acts(self) -> bool {
        !matches!(self, Self::Views)
    }

    /// The action's slot in the row's Tab order, matching `SLOT_NAMES`.
    fn slot(self) -> isize {
        match self {
            Self::Reply => 0,
            Self::Repost => 1,
            Self::Like => 2,
            Self::Views => 3,
            Self::Bookmark => 4,
            Self::Share => 5,
        }
    }

    /// Group-hover name shared by the pill wash and the count.
    fn group(self) -> &'static str {
        match self {
            Self::Reply => "reply-group",
            Self::Repost => "repost-group",
            Self::Like => "like-group",
            Self::Views => "views-group",
            Self::Bookmark => "bookmark-group",
            Self::Share => "share-group",
        }
    }

    /// Hover colour: the semantic action colour.
    fn hover_color(self, pal: Pal) -> Rgba {
        match self {
            Self::Reply | Self::Views | Self::Bookmark | Self::Share => pal.accent,
            Self::Repost => pal.repost,
            Self::Like => pal.like,
        }
    }

    /// Rest colour: the semantic colour once engaged, secondary otherwise.
    fn base_color(self, pal: Pal, engaged: bool) -> Rgba {
        match (self, engaged) {
            (Self::Repost | Self::Like | Self::Bookmark, true) => self.hover_color(pal),
            _ => pal.fg_secondary,
        }
    }

    /// The action fired on click.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the click path shares one shape; a future icon-only kind returns None"
    )]
    fn action(self, post_id: &str) -> Option<PostAction> {
        let owned = post_id.to_owned();
        match self {
            Self::Reply => Some(PostAction::Reply(owned)),
            Self::Repost => Some(PostAction::Repost(owned)),
            Self::Like => Some(PostAction::Like(owned)),
            Self::Bookmark => Some(PostAction::Bookmark(owned)),
            Self::Share => Some(PostAction::Share(owned)),
            Self::Views => Some(PostAction::Views(owned)),
        }
    }
}

/// Render one timeline row: social context, avatar, header, rich text,
/// media, quoted card, link card and the action bar, over a hover wash and
/// bottom divider.
pub fn post_row(post: &Post, pal: Pal, handler: PostActionHandler) -> AnyElement {
    let ctx = PostCtx::for_post(post, pal, handler);
    row_root(&ctx, post, None, RowSurface::Feed)
}

/// Render one timeline row at `row` in its list, with the action buttons in
/// the Tab order. The ordinal orders them so walking the keyboard goes down
/// the page rather than by paint quirks.
#[expect(
    clippy::too_many_arguments,
    reason = "a row needs its post, palette, handlers, ordinal, poster flag and the window"
)]
pub fn post_row_at(
    post: &Post,
    pal: Pal,
    handler: PostActionHandler,
    row: usize,
    poster_only: bool,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let mut ctx = PostCtx::for_post_at(post, pal, handler, row, Some(cx));
    if poster_only {
        ctx = ctx.poster_only();
    }
    // Screenshot aid: `XRS_MENU_POST=<id>` opens this row's ⋯ menu on the next
    // tick, so a menu can be captured without pointer input.
    if let Some(kind) = crate::shell::post_menu::aid_should_open(&post.id) {
        let target = crate::shell::post_menu::MenuTarget::new(
            &post.id,
            &post.author.screen_name,
            &post.text,
        )
        // `XRS_REPOSTED=1` shows the menu the viewer sees after reposting.
        .with_engagement(
            post.reposted || crate::dev_aid::aid("XRS_REPOSTED").is_some(),
            post.bookmarked,
        )
        .with_pin(post.is_pinned)
        .with_edit(post)
        .with_author(post.author.clone())
        .with_feedback(post.feedback.clone())
        .with_preview(post.media.clone(), &post.created_at, post.metrics.likes);
        // Anchored like a caret click near the row's top-right corner; the
        // offsets use tokens so the style checker sees no raw sizes.
        let anchor = gpui::point(
            window.viewport_size().width - size::MENU_MIN(),
            space::XXXL() * 4.0,
        );
        cx.defer(move |cx| crate::shell::post_menu::open_with(kind, target, anchor, cx));
    }
    row_root(&ctx, post, Some(window), RowSurface::Feed)
}

/// Render a reply on the post page with its normal row actions, but no
/// redundant recipient line.
pub(crate) fn detail_reply_row_at(
    post: &Post,
    pal: Pal,
    handler: PostActionHandler,
    row: usize,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let ctx = PostCtx::for_post_at(post, pal, handler, row, Some(cx));
    row_root(&ctx, post, Some(window), RowSurface::Conversation)
}

/// x-web's unavailable cell: the payload's words at the row's padding, bold
/// body size, with the strip's hairline under it. There is no avatar, header
/// or action bar.
fn tombstone_cell(label: &str, pal: Pal) -> AnyElement {
    div()
        .id("tombstone")
        .w_full()
        .px(space::LG())
        .py(space::MD())
        .border_b_1()
        .border_color(pal.divider)
        .with_text(type_scale::BODY())
        .font_weight(weight::BOLD)
        .text_color(pal.fg)
        .child(crate::ui::text::display(label))
        .into_any_element()
}

/// The same cell on the standalone post page, inside the page's own padding.
fn tombstone_focal(label: &str, post: &Post, pal: Pal) -> AnyElement {
    div()
        .id(scoped_id("focal", &post.id))
        .w_full()
        .px(space::LG())
        .py(space::MD())
        .flex()
        .flex_col()
        .text_color(pal.fg)
        .child(
            div()
                .id("tombstone")
                .with_text(type_scale::BODY())
                .font_weight(weight::BOLD)
                .child(crate::ui::text::display(label)),
        )
        .into_any_element()
}

/// Screenshot aid: whether `XRS_ROW_STATE` asks for this row's `state`
/// (`hover` or `pressed`), optionally only for the post `XRS_ROW_POST` names.
fn row_state_aid(post_id: &str, state: &str) -> bool {
    let wanted = crate::dev_aid::value("XRS_ROW_STATE").is_some_and(|value| value.trim() == state);
    if !wanted {
        return false;
    }
    crate::dev_aid::value("XRS_ROW_POST").is_none_or(|id| {
        post_id == id
            || post_id
                .strip_prefix(&id)
                .is_some_and(|rest| rest.starts_with('-'))
    })
}

#[expect(
    clippy::too_many_lines,
    reason = "one row's anatomy plus its keyboard stop in one place"
)]
fn row_root(
    ctx: &PostCtx,
    post: &Post,
    window: Option<&Window>,
    surface: RowSurface,
) -> AnyElement {
    let pal = ctx.pal;
    // x-web draws a tombstone as its own cell: the words at the row's padding,
    // no avatar, header or action bar.
    if let Some(label) = post.unavailable.as_deref() {
        return tombstone_cell(label, pal);
    }
    // The Embed sheet wants these on its menu target; cloned here because the
    // target is built inside a 'static click closure.
    let embed_media = post.media.clone();
    let embed_created_at = post.created_at.clone();
    let embed_likes = post.metrics.likes;
    // The right click opens the same ⋯ menu as the caret, so it offers Edit
    // too. Only a post x-web still lets the viewer rewrite pays for the copy.
    let edit_post = crate::data::composer::edit_open(post, crate::data::composer::now_msecs())
        .then(|| Box::new(post.clone()));
    // x-web drops the row's right gutter at narrow widths: a 480px window's
    // post media runs to ~5px off the edge (home-narrow.png, and the
    // communities capture at the same width), while the left keeps 16px.
    let narrow =
        window.is_some_and(|window| window.viewport_size().width <= tokens::breakpoint::COMPACT);
    let row = div()
        .id(ElementId::Name(ctx.element_id.clone()))
        .named(
            gpui::Role::Article,
            format!(
                "Post by {} (@{})",
                crate::ui::text::sanitize(&post.author.name),
                crate::ui::text::sanitize(&post.author.screen_name)
            ),
        )
        // Rows navigate, so X shows the pointing hand over the whole card and
        // opens the post from anywhere an inner target did not claim.
        .cursor_pointer()
        .on_click(open_on_row_click(ctx))
        // x-web's row context menu is the ⋯ menu: a right click opens it where
        // the pointer is, without the pointer having to find the caret.
        .on_mouse_down(gpui::MouseButton::Right, {
            let ctx = ctx.clone();
            move |event: &gpui::MouseDownEvent, _, app| {
                ctx.claim.set();
                // Built on the click, not per frame: the row is rebuilt on
                // every scroll frame, so the target's three strings used to be
                // cloned for a menu nobody opened.
                let target = crate::shell::post_menu::MenuTarget::new(
                    &ctx.post_id,
                    &ctx.screen_name,
                    &ctx.text,
                )
                .with_engagement(ctx.reposted, ctx.bookmarked)
                .with_pin(ctx.pinned)
                .with_edit_snapshot(edit_post.clone())
                .with_author(ctx.author.clone())
                .with_feedback(ctx.feedback.clone())
                .with_preview(embed_media.clone(), &embed_created_at, embed_likes);
                crate::shell::post_menu::open(target, event.position, app);
            }
        })
        // x-web's pressed wash sits a step above the hover tint (7% against
        // the hover's 3%, both foreground-agnostic greys). The screenshot aid
        // can pin either state without a pointer.
        .when(
            post.pressed || row_state_aid(&post.id, "pressed"),
            |el| el.bg(pal.row_pressed),
        )
        .on_mouse_down(gpui::MouseButton::Left, {
            let id = post.id.clone();
            move |_, window, app| {
                crate::service::store::press(&id, None, app);
                window.refresh();
            }
        })
        .on_mouse_up(gpui::MouseButton::Left, |_, window, app| {
            crate::service::store::release(app);
            window.refresh();
        })
        .on_mouse_up_out(gpui::MouseButton::Left, |_, window, app| {
            crate::service::store::release(app);
            window.refresh();
        })
        // x-web tints a timeline row at 3%, lighter than its 10% buttons.
        .hover(move |style| style.bg(pal.row_hover))
        // Screenshot aid: `XRS_ROW_STATE=hover` paints the hover wash without
        // a pointer (the state People rows already accept).
        .when(
            row_state_aid(&post.id, "hover") && !row_state_aid(&post.id, "pressed"),
            move |el| el.bg(pal.row_hover),
        )
        // GPUI lays list items out shrink-to-fit, so without a definite width
        // a short-text post collapses and its media cell loses the column
        // width that its aspect ratio is measured against.
        .w_full()
        .pl(space::LG())
        .pr(if narrow { space::XS() } else { space::LG() })
        // A row with x-web's context line ("Pinned", "X reposted") starts 8px
        // under the divider, because the line itself carries the rest of the
        // cell's usual 12px; a plain row keeps the 12.
        .pt(if post.is_pinned || post.reposted_by.is_some() || post.social_context.is_some() {
            space::SM()
        } else {
            space::MD()
        })
        .pb(space::MD())
        .flex()
        .flex_col()
        .text_color(pal.fg)
        .when(row_has_divider(post), |el| el.border_b_1().border_color(pal.divider))
        .when_some(social_context(post, pal), ParentElement::child)
        .child(
            div()
                .flex()
                .items_start()
                // x-web keeps only 8px between the avatar and the text.
                .gap(space::SM())
                .child(row_rail(ctx, post))
                .child(post_body(ctx, post, window, surface)),
        )
        .when_some(thread_prompt(ctx, post), ParentElement::child);
    // The row's own stop: chrome's keyboard focus lands on the article, and
    // Enter or Space opens it. x-web rings the focused article with a 2px
    // light-blue inset shadow, the same ring the j/k selection draws.
    let Some(focus) = ctx.row_focus.as_ref() else {
        return row.into_any_element();
    };
    let focused = window
        .is_some_and(|window| focus.is_focused(window) && crate::ui::focus_visible::ring_paints());
    let claim = ctx.claim.clone();
    let handler = Rc::clone(&ctx.handler);
    let id = ctx.post_id.to_string();
    row.track_focus(focus)
        .on_key_down(move |event, window, app| {
            if crate::ui::components::activates(&event.keystroke.key) {
                // Claim the key's own click so the row opens once, not twice.
                claim.set();
                handler(PostAction::Open(id.clone()), window, app);
            }
        })
        .when(focused, |el| {
            el.shadow(tokens::shadow::inset_focus_ring(
                tokens::color::SELECTION_RING,
            ))
        })
        .into_any_element()
}

/// A separator belongs at the end of a conversation, not inside its rail.
fn row_has_divider(post: &Post) -> bool {
    !post.thread_continues_below()
}

/// The avatar column of a timeline row, with the conversation rail a
/// `VerticalConversation` module draws between the thread's posts.
///
/// The rail is a 2px line centred on the 40px avatar: it runs down from the
/// row above into the avatar and out of it to the row below, and the negative
/// margins let each segment reach the row's edge so consecutive rows join
/// without a seam.
fn row_rail(ctx: &PostCtx, post: &Post) -> AnyElement {
    let pal = ctx.pal;
    let rail = div()
        .id("rail")
        .w(avatar::MD())
        .flex_shrink_0()
        .flex()
        .flex_col()
        .items_center()
        // The rail spans the row's full height, so its inner line can grow.
        .self_stretch()
        .when(post.thread_continues_above(), |el| {
            el.child(
                div()
                    .id("lead")
                    .w(size::THREAD_LINE())
                    // Reaches over the top padding with a two-pixel overlap
                    // so fractional row offsets can't leave a seam.
                    .mt(-(space::MD() + size::HAIRLINE() * 2.0))
                    .h(space::MD() + size::HAIRLINE() * 2.0)
                    .bg(pal.border),
            )
        })
        .child(avatar_button("avatar", &post.author, avatar::MD(), ctx))
        .when(post.thread_continues_below(), |el| {
            el.child(
                div()
                    .id("connector")
                    .w(size::THREAD_LINE())
                    .flex_1()
                    // Reaches over this row's 12px bottom padding, plus two
                    // pixels into the next row: a 1px overlap left a lighter
                    // anti-aliased pixel where the two separately drawn edges
                    // met (the rows land on fractional offsets).
                    .mb(-(space::MD() + size::HAIRLINE() * 2.0))
                    .bg(pal.border),
            )
        });
    rail.into_any_element()
}

/// The module's closing prompt ("Show more replies", "Show this thread").
///
/// x-web prints it under the run's last post, aligned with the text column, in
/// the accent colour. With the module cursor in hand the row asks the feed to
/// page it; a post without one opens, which is where the rest of the thread
/// lives.
fn thread_prompt(ctx: &PostCtx, post: &Post) -> Option<AnyElement> {
    let label = post.thread_prompt()?;
    let ctx_for_click = ctx.clone();
    let action = if post.thread_cursor.is_some() {
        PostAction::ThreadMore(post.id.clone())
    } else {
        PostAction::Open(post.id.clone())
    };
    // x-web's module cell is 8px above the 15/20 regular label and 10px below
    // it, then a 1px divider. This row already pads 12 below, so the prompt
    // gives 2px back to land on the same 38.
    Some(
        div()
            .id("thread-prompt")
            .flex()
            .items_center()
            .mt(space::SM())
            .mb(space::PROMPT_PULL())
            // The gutter keeps the three rail dots that mark a continued
            // thread, centred under the avatars above.
            .child(
                div()
                    .w(avatar::MD())
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    // The reference capture (post-tall.png) spaces the 2px dots
                    // 7px apart, 9px between centres.
                    .gap(size::THREAD_DOT_GAP())
                    .children((0..3).map(|_| {
                        div()
                            .size(size::THREAD_DOT())
                            .rounded_full()
                            .bg(ctx.pal.border)
                    })),
            )
            .child(
                div()
                    .id("thread-prompt-label")
                    // Line the label up with the text column: 40px of avatar
                    // plus the 8px gap the rows use.
                    .pl(space::SM())
                    .with_text(type_scale::BODY())
                    // post.html's cell sets the label at weight 400, in the
                    // accent colour, and underlines it on hover.
                    .text_color(ctx.pal.accent)
                    .cursor_pointer()
                    .hover(Styled::underline)
                    .on_click(move |_, window, app| {
                        ctx_for_click.fire(action.clone(), window, app);
                    })
                    .child(crate::ui::text::display(label)),
            )
            .into_any_element(),
    )
}

/// Render the detail-page variant of a post.
///
/// x-web's standalone post is a single column: the avatar sits in the header
/// row beside the stacked name and handle, and everything below it (text,
/// media, quote card, timestamp, action bar) uses the full column width.
/// A set `connects_up` draws the thread rail from the ancestor rows above down
/// to the focal avatar.
#[expect(
    clippy::too_many_arguments,
    reason = "the focal post needs its data, palette, handler, thread state, ordinal and context"
)]
pub fn focal_post(
    post: &Post,
    pal: Pal,
    handler: PostActionHandler,
    connects_up: bool,
    row: usize,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let ctx = PostCtx::for_post_at(post, pal, handler, row, Some(cx));
    let claim = ctx.claim.clone();
    if let Some(label) = post.unavailable.as_deref() {
        return tombstone_focal(label, post, pal);
    }
    div()
        .id(scoped_id("focal", &post.id))
        // Same shrink-to-fit rationale as post_row: the detail page renders
        // this inside a list too.
        .w_full()
        .px(space::LG())
        .flex()
        .flex_col()
        .text_color(pal.fg)
        // The focal row never opens itself; consuming the claim here keeps
        // the shared token fresh for the quoted card's inner targets.
        .on_click(move |_, _, _| {
            claim.take();
        })
        .child(focal_head(
            &ctx,
            post,
            connects_up,
            window.viewport_size().width < size::TIMELINE(),
        ))
        .when_some(
            post.translation.as_ref().filter(|_| post.translated),
            |el, translation| {
                el.child(focal_text(&ctx, &translation.text, post.expanded))
                    .child(translation_note(&ctx, translation))
            },
        )
        .when(!post.translated && !post.text.is_empty(), |el| {
            el.child(focal_text(&ctx, &post.text, post.expanded))
        })
        .when(!post.translated && post.offers_translation(), |el| {
            el.child(translate_link(&ctx, post))
        })
        .children(focal_attachments(&ctx, post))
        .child(stamp_row(&ctx, post))
        .when_some(reply_limit_row(post, pal), ParentElement::child)
        // x-web's actionsBar carries a 12px top margin; the divider belongs
        // after the bar (the reply controls draw it), not before it.
        .child(
            div().mt(space::MD()).child(focal_action_bar(
                &ctx,
                &post.metrics,
                post.liked,
                post.reposted,
                post.bookmarked,
                Some(window),
            )),
        )
        .into_any_element()
}

/// Render one ancestor row of a conversation thread: the standard row body
/// with the connector line running from the avatar down to the next row.
/// A set `connects_up` adds the maintainer that continues the line from the row above,
/// so consecutive ancestors draw one continuous rail.
#[expect(
    clippy::too_many_arguments,
    reason = "an ancestor row needs its data, palette, handler, connector state, ordinal and context"
)]
pub fn thread_post(
    post: &Post,
    pal: Pal,
    handler: PostActionHandler,
    connects_up: bool,
    row: usize,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let ctx = PostCtx::for_post_at(post, pal, handler, row, Some(cx));
    div()
        .id(scoped_id("thread", &post.id))
        // GPUI lays list items out shrink-to-fit, so without a definite width
        // a wide child (a Community Note card, a long line) grows the ancestor
        // row past the column and the row clips at narrow windows.
        .w_full()
        .cursor_pointer()
        .on_click(open_on_row_click(&ctx))
        .hover(move |style| style.bg(pal.row_hover))
        .px(space::LG())
        .flex()
        .text_color(pal.fg)
        .child(
            div()
                // The row's children sit in a horizontal flex, so without an
                // explicit width this line is measured from its content and a
                // wide card (a Community Note) grows past the column.
                .w_full()
                .flex()
                .gap(space::SM())
                .child(thread_rail(&ctx, post, connects_up))
                .child(
                    div()
                        .id("body-pad")
                        .flex_1()
                        .min_w_0()
                        .pt(space::MD())
                        .pb(space::MD())
                        .child(post_body(&ctx, post, Some(window), RowSurface::Conversation)),
                ),
        )
        .into_any_element()
}

/// The avatar column of a thread row: the maintainer above the avatar and the
/// connector line below it, both centred on the 40px avatar like x-web's
/// thread rail.
fn thread_rail(ctx: &PostCtx, post: &Post, connects_up: bool) -> AnyElement {
    div()
        .id("rail")
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .id("lead")
                .w(size::THREAD_LINE())
                // Two pixels of overlap above the row hide the row divider
                // that otherwise cuts the rail between two ancestor rows; the
                // negative margin keeps the avatar's place.
                .mt(-(size::HAIRLINE() * 2.0))
                .h(space::MD() + size::HAIRLINE() * 2.0)
                .when(connects_up, |el| el.bg(ctx.pal.border)),
        )
        .child(avatar_button("avatar", &post.author, avatar::MD(), ctx))
        .child(
            div()
                .id("connector")
                .w(size::THREAD_LINE())
                .flex_1()
                // x-web leaves 4px between the avatar and the line (its rail
                // probe: the avatar ends on -287, the 2px line starts on
                // -283), so the line starts just under the circle.
                .mt(space::XS())
                .bg(ctx.pal.border),
        )
        .into_any_element()
}

/// Row-level click: opens the post unless an inner target claimed the click.
///
/// x-web opens the post from anywhere on the row (padding included), while
/// the avatar, name, links, cards, media and action buttons claim the click
/// for their own target.
fn open_on_row_click(ctx: &PostCtx) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
    let ctx = ctx.clone();
    move |_, window, app| {
        let claimed = ctx.claim.take();
        log::debug!(
            "row click on post {}: claimed by an inner target = {claimed}",
            ctx.post_id
        );
        if !claimed {
            // Only the click pays for the owned id; a frame just moves the
            // shared string into the closure.
            let id = ctx.post_id.to_string();
            (ctx.handler)(PostAction::Open(id), window, app);
        }
    }
}

/// The column right of the avatar.
fn post_body(
    ctx: &PostCtx,
    post: &Post,
    window: Option<&Window>,
    surface: RowSurface,
) -> AnyElement {
    div()
        .id("body")
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(post_header(ctx, post))
        .when_some(post.author.fan_label.as_deref(), |el, label| {
            el.child(fan_label_row(ctx, label))
        })
        .when_some(surface.reply_recipient(post), |el, handle| {
            el.child(reply_recipient_line(ctx, handle))
        })
        .when_some(
            post.translation.as_ref().filter(|_| post.translated),
            |el, translation| {
                el.child(div().mt(space::XXS()).with_text(type_scale::BODY()).child(
                    super::rich_text::rich_text(
                        ElementId::from("post-text"),
                        &translation.text,
                        ctx.pal,
                        Rc::clone(&ctx.handler),
                        ctx.claim.clone(),
                    ),
                ))
                .child(translation_note(ctx, translation))
            },
        )
        .when(!post.translated && !post.text.is_empty(), |el| {
            el.child(text_block(
                ctx,
                &post.text,
                type_scale::BODY(),
                post.expanded,
            ))
        })
        .when(!post.translated && post.offers_translation(), |el| {
            el.child(translate_link(ctx, post))
        })
        .when(!post.media.is_empty(), |el| {
            el.child(div().mt(space::MD()).child(attachment(
                ctx,
                &post.id,
                &post.media,
                size::MEDIA_MAX_HEIGHT(),
                AttachmentKind::Grid,
                post.sensitive,
            )))
        })
        .when_some(
            post.media.iter().find_map(|media| media.tag.as_ref()),
            |el, tag| el.child(media_tag_row(tag, ctx.pal)),
        )
        .when_some(post.quoted.as_deref(), |el, quoted| {
            el.child(quoted_card(ctx, quoted))
        })
        .when_some(post.card.as_ref(), |el, card| {
            el.child(link_card(ctx, card))
        })
        .when_some(post.poll.as_ref(), |el, poll| {
            el.child(poll_card(ctx, poll))
        })
        .when_some(post.note.as_ref(), |el, note| {
            el.child(note_card(note, &post.id, ctx.pal))
        })
        .when_some(row_edit_callout(ctx, post), ParentElement::child)
        .child(action_bar(
            ctx,
            &post.metrics,
            post.liked,
            post.reposted,
            post.bookmarked,
            window,
        ))
        .into_any_element()
}

/// The secondary line between the author and the reply, with a profile link.
fn reply_recipient_line(ctx: &PostCtx, handle: &str) -> impl IntoElement {
    let ctx = ctx.clone();
    let action = PostAction::OpenProfile(handle.to_owned());
    div()
        .flex()
        .flex_wrap()
        .gap_x(space::XS())
        .mt(space::XXS())
        .with_text(type_scale::BODY())
        .text_color(ctx.pal.fg_secondary)
        .child("Replying to")
        .child(
            div()
                .id("reply-recipient")
                .text_color(ctx.pal.accent)
                .cursor_pointer()
                .hover(Styled::underline)
                .child(format!("@{}", crate::ui::text::sanitize(handle)))
                .on_click(move |_, window, cx| ctx.fire(action.clone(), window, cx)),
        )
}

/// The row-level edit callout under a post's content: "There's a new version
/// of this post" on an older version, "Last edited" on the newest.
fn row_edit_callout(ctx: &PostCtx, post: &Post) -> Option<AnyElement> {
    if post.stale_edit {
        return Some(stale_edit_note(ctx.pal));
    }
    post.edited.then(|| {
        div()
            .mt(space::SM())
            .with_text(type_scale::CAPTION())
            .text_color(ctx.pal.fg_secondary)
            .child(last_edited(ctx, post))
            .into_any_element()
    })
}

/// "There's a new version of this post", x-web's row-level edit callout: a
/// 13px gray line 8px under the row's content.
fn stale_edit_note(pal: Pal) -> AnyElement {
    div()
        .id("stale-edit")
        .mt(space::SM())
        .with_text(type_scale::CAPTION())
        .text_color(pal.fg_secondary)
        .child("There\u{2019}s a new version of this post")
        .into_any_element()
}

/// The pinned/reposted/social line above the post.
///
/// x-web indents it 24px into the row's padding and keeps it at caption size,
/// with the author's name in bold.
fn social_context(post: &Post, pal: Pal) -> Option<AnyElement> {
    let (icon, author, label) = context_parts(post)?;
    let mut line = div()
        .flex()
        .items_center()
        .gap(space::SM())
        .pl(size::CONTEXT_INDENT())
        .pb(space::XS())
        .with_text(type_scale::CAPTION())
        // x-web draws the whole line at 13px bold ("Pinned", and the
        // reposter's name followed by "reposted"); ours was regular weight.
        .font_weight(weight::BOLD)
        .text_color(pal.fg_secondary)
        .child(icon_el(icon, pal.fg_secondary, icon::CONTEXT()));
    if let Some(author) = author {
        line = line.child(div().child(author)).child(label);
    } else {
        line = line.child(label);
    }
    Some(line.into_any_element())
}

/// The glyph, optional author and label of the social-context line.
fn context_parts(post: &Post) -> Option<(Icon, Option<String>, String)> {
    if post.is_pinned {
        return Some((Icon::Pin, None, String::from("Pinned")));
    }
    if let Some(reposted_by) = post.reposted_by.as_ref() {
        return Some((
            Icon::Repost,
            Some(crate::ui::text::sanitize(&reposted_by.name).into_owned()),
            String::from("reposted"),
        ));
    }
    let context = post.social_context.as_ref()?;
    let lowered = context.to_lowercase();
    for (suffix, icon, label) in [
        (" reposted", Icon::Repost, "reposted"),
        (" liked", Icon::LikeFilled, "liked"),
    ] {
        if let Some(cut) = lowered.strip_suffix(suffix).map(str::len) {
            let author = context
                .get(..cut)
                .map(str::trim)
                .map(|name| crate::ui::text::sanitize(name).into_owned());
            return Some((icon, author, String::from(label)));
        }
    }
    Some((
        context_icon(context),
        None,
        crate::ui::text::sanitize(context).into_owned(),
    ))
}

/// Glyph for a free-form social-context string.
fn context_icon(context: &str) -> Icon {
    let lowered = context.to_lowercase();
    if lowered.contains("repost") {
        Icon::Repost
    } else if lowered.contains("pin") {
        Icon::Pin
    } else if lowered.contains("like") {
        Icon::LikeFilled
    } else if lowered.contains("follow") {
        Icon::Person
    } else {
        Icon::Reply
    }
}

/// Name, verified badge, handle and relative time, plus the Grok and overflow
/// buttons at the right.
///
/// The header is exactly one text line tall and the 34px buttons overflow it,
/// the way x-web centres them on the name line: a header that grew to their
/// height would push the post text 14px down.
fn post_header(ctx: &PostCtx, post: &Post) -> AnyElement {
    div()
        .h(type_scale::BODY().line_height)
        .flex()
        .items_center()
        .gap(space::XS())
        .child(meta_line(ctx, post))
        .child(row_tools(ctx, post))
        .into_any_element()
}

/// The Grok and overflow buttons of a post header.
///
/// x-web tucks both into the row's padding: their 34px hover circles hang off
/// the body's right edge by 8px and the glyphs sit 26px apart. The Grok glyph
/// is decorative here: this client has no per-post Grok actions.
fn row_tools(ctx: &PostCtx, post: &Post) -> AnyElement {
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        // Pull the pair into the row padding the way x-web does.
        .mr(-size::OPTICAL_PULL_MEDIUM())
        .child(
            div()
                .id("grok")
                .h(size::ACTION_TARGET())
                .w(size::ACTION_TARGET())
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                // Tighten the two circles to the 26px glyph pitch x-web uses.
                .mr(-size::OPTICAL_PULL())
                .rounded_full()
                .cursor_pointer()
                // x-web's header carets take the accent at 10%.
                .hover(move |style| {
                    style.bg(crate::ui::components::more_hover_fill(ctx.pal))
                })
                // post.html labels this "Grok actions" (explain, ask about
                // the post): it opens x.com's Grok in the signed-in webview,
                // where the post can be handed to it.
                .on_click(|_, _, cx| {
                    crate::shell::webview::open(crate::shell::webview::GROK_URL, "Grok", cx);
                })
                .child(icon_el(Icon::Grok, ctx.pal.fg_secondary, icon::TOOL())),
        )
        .child(post_overflow_button(ctx, post))
        .into_any_element()
}

/// The meta line, truncated when the name is too long.
fn meta_line(ctx: &PostCtx, post: &Post) -> AnyElement {
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(space::XS())
        .overflow_hidden()
        .child(name_button(ctx, post))
        // The check and, for affiliated accounts, the affiliate's badge.
        .child(super::avatar::name_badges(&post.author, ctx.pal))
        .child(handle_time(ctx, ctx.pal))
        .into_any_element()
}

/// Leave room for the badges and date, but shrink the secondary metadata
/// before the display name.
const ROW_NAME_MAX_FRACTION: f32 = 0.62;

/// Bold display name; opens the author's profile.
fn name_button(ctx: &PostCtx, post: &Post) -> AnyElement {
    let ctx = ctx.clone();
    let action = PostAction::OpenProfile(post.author.screen_name.clone());
    div()
        .id("name")
        .min_w_0()
        .max_w(gpui::relative(ROW_NAME_MAX_FRACTION))
        .flex_shrink_0()
        .truncate()
        .with_text(type_scale::BODY())
        .font_weight(weight::BOLD)
        // X underlines the display name under the pointer (web-ui.md S2.3).
        .hover(Styled::underline)
        .on_click(move |_, window, app| ctx.fire(action.clone(), window, app))
        // The name opens the same profile card the avatar does.
        .on_hover(crate::shell::hover_card::hover_target(&post.author.screen_name))
        .child(crate::ui::text::display(&post.author.name))
        .into_any_element()
}

/// "@handle · 2h" in the secondary colour.
///
/// Keep the date separate from the handle so a long handle does not eat it.
/// The date can ellipsize too when there isn't room for the secondary line.
fn handle_time(ctx: &PostCtx, pal: Pal) -> AnyElement {
    div()
        .id("meta")
        .min_w_0()
        .overflow_hidden()
        .flex()
        .items_center()
        .gap(space::XS())
        .with_text(type_scale::BODY())
        .text_color(pal.fg_secondary)
        .child(
            div()
                .id("handle")
                .min_w_0()
                .flex_shrink(3.0)
                .truncate()
                .child(ctx.row.handle.clone()),
        )
        .child(div().id("dot").flex_shrink_0().child("\u{00b7}"))
        .child(
            div()
                .id("time")
                .min_w_0()
                .truncate()
                .child(ctx.row.time.clone()),
        )
        .into_any_element()
}

/// The rich post text of a timeline row, collapsed when it runs long.
///
/// x-web shows a note post's opening lines with an accent "Show more" that
/// expands the row in place (and "Show less" to fold it back); the focal post
/// always renders the full body.
fn text_block(ctx: &PostCtx, text: &str, style: TextStyle, expanded: bool) -> AnyElement {
    // The body and its link ranges are prepared once per post (row_text), so a
    // scrolling frame only re-wraps them in the element that draws them.
    let prepared = if expanded {
        &ctx.row.full
    } else {
        &ctx.row.short
    };
    let content = super::rich_text::rich_text_prepared(
        ElementId::from("post-text"),
        prepared.display.clone(),
        Rc::clone(&prepared.links),
        ctx.pal,
        Rc::clone(&ctx.handler),
        ctx.claim.clone(),
    );
    let _ = text;
    div()
        // x-web leaves 2px between the author line and the text (live DOM at
        // 1240); the line boxes already carry the rest of the optical gap.
        .mt(space::XXS())
        .with_text(style)
        .child(content)
        .into_any_element()
}
/// Characters of a post a timeline row shows before x-web's "Show more".
///
/// The live DOM clamps a timeline post's text at `-webkit-line-clamp: 5`
/// (`dom/home.html`, eight tweetText nodes: two long rows carry clamp 5). A row
/// is 15/20 over the ~520px text column (about 65 characters a line), so the
/// cut lands near 325.
const ROW_TEXT_LIMIT: usize = 325;

/// Characters of a quoted post the card shows before its "Show more".
///
/// The card's text column is narrower than a timeline row's, and x-web clamps
/// a quote to three lines, which lands near 180 characters.
const QUOTE_TEXT_LIMIT: usize = 180;

/// Cut a post down to a row's line budget at a word boundary.
///
/// Borrows the whole text when it fits, so a short post costs no copy.
pub(crate) fn collapse_for_row(text: &str) -> (std::borrow::Cow<'_, str>, bool) {
    collapse(text, ROW_TEXT_LIMIT)
}

/// Cut `text` to at most `limit` characters, backing up to the last space.
pub(crate) fn collapse(text: &str, limit: usize) -> (std::borrow::Cow<'_, str>, bool) {
    if text.chars().count() <= limit {
        return (std::borrow::Cow::Borrowed(text), false);
    }
    let mut cut = 0;
    for (count, (offset, ch)) in text.char_indices().enumerate() {
        if count >= limit {
            break;
        }
        if ch.is_whitespace() {
            cut = offset;
        }
    }
    let body = if cut > 0 {
        text.get(..cut).unwrap_or(text)
    } else {
        text
    };
    (std::borrow::Cow::Borrowed(body.trim_end()), true)
}

/// The focal post's rich text.
///
/// x-web leaves 12px between the head and the standalone post's body. The body
/// is capped at `row_text::BODY_TEXT_LIMIT` behind a "Show more" that expands
/// the post in place, so an enormous payload does not lay out on every frame.
fn focal_text(ctx: &PostCtx, text: &str, expanded: bool) -> AnyElement {
    let body = super::row_text::focal_body(&ctx.post_id, text, expanded);
    div()
        .mt(space::MD())
        .with_text(type_scale::FOCAL())
        .child(super::rich_text::rich_text_prepared(
            ElementId::from("post-text"),
            body.display.clone(),
            Rc::clone(&body.links),
            ctx.pal,
            Rc::clone(&ctx.handler),
            ctx.claim.clone(),
        ))
        .into_any_element()
}

/// Which media layout an attachment uses: the timeline grid or a quote's
/// inset grid.
#[derive(Clone, Copy)]
enum AttachmentKind {
    Grid,
    Quote,
}

/// A post's media, covered by the sensitive-content warning while the local
/// setting hides it. The warning shares the container's corners, so it reads
/// as the same attachment.
fn attachment(
    ctx: &PostCtx,
    post_id: &str,
    media: &[Media],
    max_height: Pixels,
    kind: AttachmentKind,
    sensitive: bool,
) -> AnyElement {
    if !super::sensitive::hidden(sensitive, ctx.hide_sensitive) {
        return match kind {
            AttachmentKind::Grid => super::media::media_grid(post_id, media, max_height, ctx),
            AttachmentKind::Quote => super::media::quote_media(post_id, media, max_height, ctx),
        };
    }
    let mut frame = div().relative().overflow_hidden();
    if matches!(kind, AttachmentKind::Grid) {
        frame = frame.rounded(radius::MEDIA());
    }
    frame
        .child(match kind {
            AttachmentKind::Grid => super::media::media_grid(post_id, media, max_height, ctx),
            AttachmentKind::Quote => super::media::quote_media(post_id, media, max_height, ctx),
        })
        .child(super::sensitive::content_warning(ctx.pal, false))
        .into_any_element()
}

/// Everything below the focal text on the detail page, in x-web's order:
/// the media grid, then the quoted post, then the link card.
fn focal_attachments(ctx: &PostCtx, post: &Post) -> Vec<AnyElement> {
    let mut children = Vec::new();
    if !post.media.is_empty() {
        children.push(
            div()
                .mt(space::MD())
                // A post page's multi-item media scrolls as a carousel (x-web's
                // 1280 layout); a hidden sensitive post keeps the grid frame
                // with its warning overlay.
                .child(
                    match super::media::media_layout(&post.media, true) {
                        super::media::MediaLayout::Carousel
                            if !super::sensitive::hidden(post.sensitive, ctx.hide_sensitive) =>
                        {
                            super::media::media_carousel(&post.id, &post.media, ctx)
                        }
                        _ => attachment(
                            ctx,
                            &post.id,
                            &post.media,
                            size::MEDIA_MAX_HEIGHT(),
                            AttachmentKind::Grid,
                            post.sensitive,
                        ),
                    },
                )
                .into_any_element(),
        );
    }
    if let Some(tag) = post.media.iter().find_map(|media| media.tag.as_ref()) {
        children.push(media_tag_row(tag, ctx.pal));
    }
    if let Some(quoted) = post.quoted.as_deref() {
        children.push(quoted_card(ctx, quoted));
    }
    if let Some(card) = post.card.as_ref() {
        children.push(link_card(ctx, card));
    }
    if let Some(poll) = post.poll.as_ref() {
        children.push(poll_card(ctx, poll));
    }
    if let Some(note) = post.note.as_ref() {
        children.push(note_card(note, &post.id, ctx.pal));
    }
    children
}

/// The attribution row x-web prints under a tagged attachment: a person glyph
/// and the tagged account's name, at 13px in the secondary colour.
fn media_tag_row(tag: &crate::data::MediaTag, pal: Pal) -> AnyElement {
    div()
        .id("media-tag")
        .mt(space::MD())
        .flex()
        .items_center()
        .gap(space::XS())
        .with_text(type_scale::CAPTION())
        .text_color(pal.fg_secondary)
        .child(icon_el(Icon::Person, pal.fg_secondary, icon::CONTEXT()))
        .child(crate::ui::text::display(&tag.name))
        .into_any_element()
}

/// The quoted-post card: rounded 12, bordered, mini header, text, media.
fn quoted_card(ctx: &PostCtx, quoted: &Post) -> AnyElement {
    if let Some(label) = quoted.unavailable.as_deref() {
        return unavailable_quote(label, ctx.pal);
    }
    let ctx_for_click = ctx.clone();
    let is_claimed = ctx.claim.clone();
    let open = PostAction::Open(quoted.id.clone());
    let pal = ctx.pal;
    div()
        .id("quoted")
        .mt(space::MD())
        .w_full()
        .rounded(radius::QUOTE_CARD())
        .border_1()
        .border_color(pal.border)
        .overflow_hidden()
        .cursor_pointer()
        // X washes the card under the pointer, the same subtle row tint.
        .hover(move |style| style.bg(pal.row_hover))
        .on_click(move |_, window, app| {
            if is_claimed.is_set() {
                return; // an inner media cell or link already handled the click
            }
            is_claimed.set();
            ctx_for_click.fire(open.clone(), window, app);
        })
        .child(
            div()
                .id("quoted-body")
                .px(space::MD())
                .pt(space::MD())
                // Media fills the card's bottom edge and a link card carries
                // its own padding, so the body closes only when neither is
                // there.
                .pb(if quoted.media.is_empty() && quoted.card.is_none() {
                    space::MD()
                } else {
                    px(0.0)
                })
                .flex()
                .flex_col()
                .child(quoted_header(ctx, quoted))
                .when(!quoted.text.is_empty(), |el| {
                    el.child(
                        div()
                            .mt(space::XS())
                            .with_text(type_scale::BODY())
                            .child(quote_text(ctx, quoted)),
                    )
                })
                .when_some(quoted.quoted.as_deref(), |el, inner| {
                    el.child(nested_quote(ctx, inner))
                }),
        )
        .when(!quoted.media.is_empty(), |el| {
            // The grid is square-cornered and full-bleed here: the card clips
            // it, so the attachment reads as part of the card like x-web.
            el.child(div().mt(space::MD()).child(attachment(
                ctx,
                &quoted.id,
                &quoted.media,
                size::QUOTE_MEDIA_MAX(),
                AttachmentKind::Quote,
                quoted.sensitive,
            )))
        })
        // A quoted post's own link card sits inside the card, after its media
        // in x-web's order (text, media, rich content).
        .when_some(quoted.card.as_ref(), |el, card| {
            el.child(div().px(space::MD()).pb(space::MD()).child(link_card(ctx, card)))
        })
        .into_any_element()
}

/// The quote a quoted post carries: x-web draws it as a smaller card inside
/// the quote card, and puts the same bordered slot in place when X cannot
/// serve the inner post (the nested "This post is unavailable" box).
fn nested_quote(ctx: &PostCtx, inner: &Post) -> AnyElement {
    let pal = ctx.pal;
    let mut frame = div()
        .id("nested-quote")
        .mt(space::SM())
        .w_full()
        .rounded(radius::CARD())
        .border_1()
        .border_color(pal.border)
        .overflow_hidden();
    if let Some(label) = inner.unavailable.as_deref() {
        return frame
            .px(space::MD())
            .py(space::MD())
            .flex()
            .items_center()
            .justify_center()
            .with_text(type_scale::SMALL())
            .text_color(pal.fg_secondary)
            .child(label.to_owned())
            .into_any_element();
    }
    frame = frame
        .px(space::MD())
        .py(space::SM())
        .flex()
        .flex_col()
        .child(quoted_header(ctx, inner));
    if !inner.text.is_empty() {
        let text = crate::ui::text::sanitize(&inner.text);
        let (body, _) = collapse(&text, QUOTE_TEXT_LIMIT);
        frame = frame.child(
            div()
                .mt(space::XXS())
                .with_text(type_scale::BODY())
                .text_color(pal.fg)
                .child(body.into_owned()),
        );
    }
    frame.into_any_element()
}

/// The placeholder a quoted post shows when X cannot serve it: a bordered
/// box with the label the payload carried ("This post is unavailable").
fn unavailable_quote(label: &str, pal: Pal) -> AnyElement {
    div()
        .id("quoted-unavailable")
        .mt(space::MD())
        .w_full()
        .rounded(radius::QUOTE_CARD())
        .border_1()
        .border_color(pal.border)
        .px(space::MD())
        .py(space::XL())
        .flex()
        .items_center()
        .justify_center()
        .with_text(type_scale::BODY())
        .text_color(pal.fg_secondary)
        .child(crate::ui::text::display(label))
        .into_any_element()
}

/// Mini header of the quoted card: 20px avatar, bold name, handle and time.
fn quoted_header(ctx: &PostCtx, quoted: &Post) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(space::XS())
        .min_w_0()
        .overflow_hidden()
        .child(super::avatar::avatar(
            &quoted.author,
            avatar::QUOTE(),
            ctx.pal,
        ))
        .child(
            div()
                .flex()
                .items_center()
                .gap(space::XS())
                .min_w_0()
                .overflow_hidden()
                .child(
                    div()
                        .id("quoted-name")
                        .min_w_0()
                        .truncate()
                        .with_text(type_scale::BODY())
                        .font_weight(weight::BOLD)
                        .child(crate::ui::text::display(&quoted.author.name)),
                )
                .when_some(
                    super::avatar::verified_badge(&quoted.author, ctx.pal),
                    ParentElement::child,
                )
                .child(
                    div()
                        .id("quoted-meta")
                        .min_w_0()
                        .truncate()
                        .with_text(type_scale::BODY())
                        .text_color(ctx.pal.fg_secondary)
                        .child(format!(
                            "@{} \u{00b7} {}",
                            crate::ui::text::sanitize(&quoted.author.screen_name),
                            super::format::relative_now(&quoted.created_at),
                        )),
                ),
        )
        .into_any_element()
}

/// The quoted card's rich text, clamped the way x-web clamps a quote.
///
/// A long quoted post ends in the same accent "Show more" a truncated timeline
/// row does; the link opens the quoted post, where the whole text lives.
fn quote_text(ctx: &PostCtx, quoted: &Post) -> AnyElement {
    let (body, truncated) = collapse(&quoted.text, QUOTE_TEXT_LIMIT);
    let content = if truncated {
        let open = PostAction::Open(quoted.id.clone());
        super::rich_text::rich_text_with_more(
            ElementId::from("quoted-text"),
            &body,
            super::rich_text::MoreLink {
                label: super::rich_text::MORE_LABEL,
                action: &open,
            },
            ctx.pal,
            Rc::clone(&ctx.handler),
            ctx.claim.clone(),
        )
    } else {
        super::rich_text::rich_text(
            ElementId::from("quoted-text"),
            &body,
            ctx.pal,
            Rc::clone(&ctx.handler),
            ctx.claim.clone(),
        )
    };
    content.into_any_element()
}

/// X's Community Note box: "Readers added context …" in a bordered card.
///
/// The heading is the payload's callout title and the note follows it; the
/// detail page's "Helpful?" rating row is not drawn because xrs cannot rate.
fn note_card(note: &CommunityNote, post_id: &str, pal: Pal) -> AnyElement {
    div()
        .id("community-note")
        .mt(space::MD())
        .w_full()
        .rounded(radius::QUOTE_CARD())
        .border_1()
        .border_color(pal.border)
        .px(space::MD())
        .py(space::SM())
        .flex()
        .flex_col()
        .gap(space::XS())
        .child(
            div()
                .id("note-title")
                .with_text(type_scale::BODY())
                .font_weight(weight::BOLD)
                .child(crate::ui::text::display(&note.title)),
        )
        .child(
            div()
                .id("note-body")
                .with_text(type_scale::BODY())
                .child(crate::ui::text::display(&note.body)),
        )
        // x-web asks "Is this note helpful?" under the note and takes one of
        // three answers; each opens the rating sheet with that answer picked.
        // A note X gave no id to has nothing to rate.
        .when(!note.id.is_empty(), |el| {
            let mut row = div()
                .id("note-rate")
                .mt(space::XS())
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(space::MD())
                .gap_y(space::XS())
                .child(
                    div()
                        .with_text(type_scale::CAPTION())
                        .text_color(pal.fg_secondary)
                        .child("Is this note helpful?"),
                );
            for level in crate::data::models::NoteRatingLevel::ALL {
                let note_id = note.id.clone();
                let tweet_id = post_id.to_owned();
                let misleading = note.misleading;
                row = row.child(
                    div()
                        .id(ElementId::Name(
                            format!("note-rate-{}", level.wire()).into(),
                        ))
                        .flex_shrink_0()
                        .cursor_pointer()
                        .hover(move |style| style.text_color(pal.accent_hover))
                        .on_click(move |_, _, cx| {
                            crate::shell::note_rating::open(
                                &note_id,
                                &tweet_id,
                                misleading,
                                Some(level),
                                cx,
                            );
                        })
                        .child(
                            div()
                                .with_text(type_scale::CAPTION())
                                .font_weight(weight::BOLD)
                                .text_color(pal.accent)
                                .child(level.label()),
                        ),
                );
            }
            el.child(row)
        })
        .into_any_element()
}

/// A link preview: x-web's large cover card or its small thumbnail card.
///
/// The payload's card name picks the layout, so the same builder draws both:
/// `summary_large_image` puts the cover image across the card with the domain
/// badged over its bottom-left corner, while `summary` sets the 130px
/// thumbnail beside the title and domain.
fn link_card(ctx: &PostCtx, card: &LinkCard) -> AnyElement {
    let ctx_for_click = ctx.clone();
    let is_claimed = ctx.claim.clone();
    let open = PostAction::OpenUrl(card.url.clone());
    let pal = ctx.pal;
    let body = match card.kind {
        CardKind::Large => large_card_body(card, pal),
        CardKind::Small => small_card_body(card, pal),
    };
    div()
        .id("card")
        .mt(space::MD())
        .w_full()
        .rounded(radius::CARD())
        .border_1()
        .border_color(pal.border)
        .overflow_hidden()
        .cursor_pointer()
        .hover(move |style| style.bg(pal.row_hover))
        .on_click(move |_, window, app| {
            if is_claimed.is_set() {
                return;
            }
            is_claimed.set();
            ctx_for_click.fire(open.clone(), window, app);
        })
        .child(body)
        .into_any_element()
}

/// The large card, as x-web serves `card.layoutLarge.media` today: the cover
/// image with the card's title over a scrim pill at its bottom-left, closed by
/// the "Learn more" call-to-action bar.
///
/// post.html shows no domain text outside the link's aria-label, so the old
/// "From domain" badge is gone; the title moved out of the body and onto the
/// image.
fn large_card_body(card: &LinkCard, pal: Pal) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .when_some(
            card.image_url
                .as_deref()
                .and_then(crate::data::models::image_url_allowed),
            |el, url| el.child(cover_image(url, &card.title, card.image_aspect, pal)),
        )
        .child(learn_more_bar(pal))
        .into_any_element()
}

/// The CTA strip under a large card's image: "Learn more" on the left, the
/// chevron on the right, separated from the image by a hairline.
fn learn_more_bar(pal: Pal) -> AnyElement {
    div()
        .id("card-cta")
        .w_full()
        .px(space::MD())
        .py(space::SM())
        .border_t_1()
        .border_color(pal.border)
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .with_text(type_scale::BODY())
                .font_weight(weight::MEDIUM)
                .child("Learn more"),
        )
        .child(icon_el(Icon::ChevronRight, pal.fg, icon::CONTEXT()))
        .into_any_element()
}

/// The small card: the 130px thumbnail beside the title, description and
/// domain, laid out the way x-web's compact preview does.
fn small_card_body(card: &LinkCard, pal: Pal) -> AnyElement {
    let thumb = card
        .image_url
        .as_deref()
        .and_then(crate::data::models::image_url_allowed)
        .map(|url| {
            div()
                .id("card-thumb")
                .w(size::CARD_THUMB())
                .h(size::CARD_THUMB())
                .flex_shrink_0()
                .overflow_hidden()
                // The thumbnail is flush with the card's left edge and carries
                // only the card's outer corners (x-web's 1280 summary card).
                .rounded_tl(radius::CARD())
                .rounded_bl(radius::CARD())
                .child({
                    crate::ui::image_cache::want(url, crate::ui::image_cache::THUMB_EDGE);
                    img(String::from(url)).size_full().object_fit(ObjectFit::Cover)
                })
                .into_any_element()
        });
    div()
        .flex()
        .items_start()
        .when_some(thumb, ParentElement::child)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .p(space::MD())
                .gap(space::XXS())
                // x-web stacks the domain, then the title, then the description.
                .when_some(card_domain(card), |el, domain| {
                    el.child(card_domain_row(&domain, pal))
                })
                .child(
                    div()
                        .id("card-title")
                        .with_text(type_scale::BODY())
                        .font_weight(weight::BOLD)
                        .truncate()
                        .child(crate::ui::text::display(&card.title)),
                )
                .when_some(card.description.as_deref(), |el, text| {
                    el.child(
                        div()
                            .id("card-description")
                            .with_text(type_scale::BODY())
                            .text_color(pal.fg_secondary)
                            .truncate()
                            .child(crate::ui::text::display(text)),
                    )
                }),
        )
        .into_any_element()
}

/// The cover image of a large card, with the card's title over x-web's scrim
/// pill at the bottom-left corner.
fn cover_image(url: &str, title: &str, aspect: Option<f32>, pal: Pal) -> AnyElement {
    let aspect = aspect
        .filter(|ratio| *ratio > 0.0)
        .unwrap_or(ratio::CARD_IMAGE);
    let mut image = div()
        .w_full()
        .overflow_hidden()
        .relative()
        // Cap the height without letting the aspect ratio narrow the cover.
        .child(
            div()
                .w_full()
                .aspect_ratio(aspect)
                .max_h(size::CARD_IMAGE_MAX()),
        )
        .child(
            img(String::from(url))
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .object_fit(ObjectFit::Cover)
                // The card's overflow mask is rectangular, so the image
                // carries the radius itself; only its top edge is outer.
                .rounded_t(radius::CARD()),
        );
    if !title.is_empty() {
        image = image.child(
            super::media::media_chip_surface(pal)
                .id("card-title")
                .absolute()
                .left(space::SM())
                .bottom(space::SM())
                .max_w(gpui::relative(0.9))
                .px(space::XS())
                .py(space::XXS())
                .rounded(radius::SM())
                .with_text(type_scale::CAPTION())
                .font_weight(weight::MEDIUM)
                .truncate()
                .child(crate::ui::text::display(title)),
        );
    }
    image.into_any_element()
}

/// The domain badge's text: the host a click on the card opens.
///
/// The payload's `domain` caption travels beside `url` as a separate string,
/// so it can name a site the link does not go to. The badge is built from the
/// address the click hands the browser instead; a card whose URL names no
/// plain host (a `card://` URI, a link carrying user info) draws no badge.
fn card_domain(card: &LinkCard) -> Option<String> {
    crate::ui::text::url_host(&card.url)
}

/// The domain row shared by both card layouts: the domain and the arrow.
fn card_domain_row(domain: &str, pal: Pal) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(space::XS())
        .child(
            div()
                .id("card-domain")
                .flex_1()
                .min_w_0()
                .with_text(type_scale::CAPTION())
                .text_color(pal.fg_secondary)
                .truncate()
                .child(domain.to_owned()),
        )
        .child(icon_el(
            Icon::ArrowUpRight,
            pal.fg_secondary,
            icon::CONTEXT(),
        ))
        .into_any_element()
}

/// A poll card: one bar per choice with its share, then the vote tally and
/// the time left.
///
/// xrs draws polls read-only. A ballot with countable votes shows percentage
/// bars (the leader's tinted with the accent, like x-web's winning option);
/// one without votes shows the bare choices, because a 0% bar says nothing.
fn poll_card(ctx: &PostCtx, poll: &Poll) -> AnyElement {
    let pal = ctx.pal;
    let mut card = div()
        .id("poll")
        .mt(space::MD())
        .w_full()
        .rounded(radius::CARD())
        .border_1()
        .border_color(pal.border)
        .px(space::MD())
        .py(space::SM());
    if poll.votes > 0 {
        let leader = poll.leader();
        for (index, choice) in poll.choices.iter().enumerate() {
            let bar = poll_bar(
                choice,
                poll.percent(choice.count),
                Some(index) == leader,
                Some(index) == poll.selected,
                pal,
            );
            card = card.child(poll_click(ctx, poll, index, bar.into_any_element()));
        }
    } else {
        for (index, choice) in poll.choices.iter().enumerate() {
            let label = div()
                .id(("poll-choice", index))
                .h(size::POLL_ROW())
                .flex()
                .items_center()
                .px(space::SM())
                .rounded(radius::SM())
                .with_text(type_scale::BODY())
                .child(crate::ui::text::display(&choice.label));
            card = card.child(poll_click(ctx, poll, index, label.into_any_element()));
        }
    }
    card.child(poll_footer(poll, pal)).into_any_element()
}

/// Wraps one poll choice so an open poll votes on a click.
///
/// The choice is inert when the poll cannot be voted on (it already has this
/// account's vote, its counts are final or the payload names no card), which
/// keeps every published poll read-only.
fn poll_click(ctx: &PostCtx, poll: &Poll, index: usize, choice: AnyElement) -> AnyElement {
    if !poll.can_vote() {
        return choice;
    }
    let post_id = ctx.post_id.to_string();
    let poll = poll.clone();
    div()
        .id(("poll-vote", index))
        .cursor_pointer()
        .hover(|style| style.bg(ctx.pal.hover))
        .on_click(move |_, _, cx| {
            crate::service::vote_poll(cx, &post_id, &poll, index);
        })
        .child(choice)
        .into_any_element()
}

/// One choice's bar: the filled track behind the label and its percentage.
fn poll_bar(
    choice: &PollChoice,
    percent: i64,
    is_leader: bool,
    selected: bool,
    pal: Pal,
) -> AnyElement {
    let fill = tokens::with_alpha(
        if is_leader { pal.accent } else { pal.fg },
        if is_leader {
            alpha::POLL_LEADER
        } else {
            alpha::POLL_OTHER
        },
    );
    div()
        .id("poll-choice")
        .relative()
        .h(size::POLL_ROW())
        .mb(space::XS())
        .rounded(radius::SM())
        .overflow_hidden()
        .flex()
        .items_center()
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .w(gpui::relative(percent as f32 / 100.0))
                .bg(fill),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_between()
                .px(space::SM())
                .with_text(type_scale::BODY())
                .child(
                    div()
                        .id("poll-label")
                        .min_w_0()
                        .truncate()
                        .when(selected, |el| el.font_weight(weight::BOLD))
                        .child(crate::ui::text::display(&choice.label)),
                )
                .child(
                    div()
                        .id("poll-percent")
                        .flex_shrink_0()
                        .pl(space::SM())
                        .flex()
                        .items_center()
                        .gap(space::XS())
                        .when(selected, |el| {
                            el.child(icon_el(Icon::Check, pal.fg, icon::BADGE()))
                        })
                        .child(div().font_weight(weight::BOLD).child(format!("{percent}%"))),
                ),
        )
        .into_any_element()
}

/// "1,234 votes · 2 hours left", or x-web's final-results line once closed.
fn poll_footer(poll: &Poll, pal: Pal) -> AnyElement {
    let votes = format!("{} votes", super::format::full_count(poll.votes));
    let detail = poll_detail(poll);
    div()
        .pt(space::XS())
        .flex()
        .items_center()
        .gap(space::XS())
        .with_text(type_scale::CAPTION())
        .text_color(pal.fg_secondary)
        .child(votes)
        .when_some(detail, |el, detail| el.child("\u{00b7}").child(detail))
        .into_any_element()
}

/// The line after the tally: the time left, or that the counts are final.
fn poll_detail(poll: &Poll) -> Option<String> {
    if poll.final_results {
        return Some(String::from("Final results"));
    }
    let ends = poll.ends_at.as_deref()?;
    if super::format::is_past(ends) {
        return Some(String::from("Final results"));
    }
    Some(super::format::time_left(ends))
}

/// x-web's "Translate post" affordance under a post in another language.
///
/// The row fires `Translate`, which flips the post back to its original.
fn translation_note(ctx: &PostCtx, translation: &crate::data::PostTranslation) -> AnyElement {
    let ctx_for_click = ctx.clone();
    let action = PostAction::Translate(ctx.post_id.to_string());
    let credit = if translation.source_language.is_empty() {
        format!("Translated by {}", translation.translator)
    } else {
        format!(
            "Translated from {} by {}",
            translation.language_name(),
            translation.translator
        )
    };
    div()
        .id("translation-note")
        .mt(space::XS())
        .flex()
        .items_center()
        .gap(space::XS())
        .with_text(type_scale::CAPTION())
        .text_color(ctx.pal.fg_secondary)
        .child(credit)
        .child(
            div()
                .id("show-original")
                .font_weight(weight::MEDIUM)
                .text_color(ctx.pal.accent)
                .cursor_pointer()
                .hover(Styled::underline)
                .on_click(move |_, window, app| ctx_for_click.fire(action.clone(), window, app))
                .child("Show original"),
        )
        .into_any_element()
}

fn translate_link(ctx: &PostCtx, post: &Post) -> AnyElement {
    let ctx_for_click = ctx.clone();
    let action = PostAction::Translate(post.id.clone());
    div()
        .id("translate")
        .mt(space::XS())
        .with_text(type_scale::CAPTION())
        .font_weight(weight::MEDIUM)
        .text_color(ctx.pal.accent)
        .cursor_pointer()
        .hover(Styled::underline)
        .on_click(move |_, window, app| ctx_for_click.fire(action.clone(), window, app))
        .child("Translate post")
        .into_any_element()
}

/// The timeline row's trailing pair: x-web gives each of the two icon-only
/// actions a 25px cell flush with the row's right edge.
fn trail_cell(item: AnyElement, share: bool) -> AnyElement {
    div()
        .w(size::ACTION_PAIR_CELL())
        .flex_shrink_0()
        .flex()
        .when(share, |el| el.pl(row_share_inset()))
        .when(!share, Styled::justify_center)
        .child(item)
        .into_any_element()
}

/// Keep the entire share glyph inside its fixed cell, with room for the
/// right-hand stroke when the scrollbar or a fractional scale snaps the edge.
fn row_share_inset() -> Pixels {
    let spare = size::ACTION_PAIR_CELL() - size::ACTION_ICON();
    let desired = spare / 2.0 + size::SHARE_GLYPH_NUDGE() - size::ACTION_ICON_PULL();
    desired.clamp(px(0.0), (spare - space::XS()).max(px(0.0)))
}

/// Where a timeline row's action bar puts its icons for a given bar width.
///
/// x-web gives the four counted actions equal cells over everything left of
/// the trailing pair, and the pair is two 25px boxes flush with the row's
/// right edge. The renderer expresses that with `flex_1` cells and two fixed
/// boxes; this is the arithmetic the tests pin, so a restyle cannot drift the
/// icons away from home.png (255/370/485/605 for the actions and 722/747 for
/// the pair, in a 517px bar).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RowActionLayout {
    /// Width of each of the four counted cells.
    pub(crate) cell: Pixels,
    /// Width of the trailing pair.
    pub(crate) pair: Pixels,
}

/// The layout of a row action bar that is `bar` wide.
pub(crate) fn row_action_layout(bar: Pixels) -> RowActionLayout {
    let pair = size::ACTION_PAIR_CELL() * 2.0;
    RowActionLayout {
        cell: ((bar - pair) / 4.0).max(px(0.0)),
        pair,
    }
}

/// The left edge of `item` in a bar `bar` wide: 0-3 are the counted actions
/// (at their cell's start), 4-5 the trailing pair (icons centred in a box).
pub(crate) fn row_action_icon_x(bar: Pixels, item: usize) -> Pixels {
    let layout = row_action_layout(bar);
    if item < 4 {
        layout.cell * item as f32
    } else {
        let pair_left = bar - layout.pair;
        let inset = if item == 5 {
            row_share_inset()
        } else {
            (size::ACTION_PAIR_CELL() - size::ACTION_ICON()) / 2.0
        };
        pair_left + size::ACTION_PAIR_CELL() * (item - 4) as f32 + inset
    }
}

/// The timeline action bar: reply, repost, like and views spread across
/// the bar, with the bookmark and share pair filling the tail of the row.
///
/// home.html lays the bar out the way the detail page's is: the four counted
/// actions (reply, repost, like, views) are `flex: 1` cells that fill the width
/// and the icon-only pair is pinned at the right. The bar lives in the row's
/// text column, which is where home.png puts the reply glyph (255, the same
/// edge as the post's text).
fn action_bar(
    ctx: &PostCtx,
    metrics: &PostMetrics,
    liked: bool,
    reposted: bool,
    bookmarked: bool,
    window: Option<&Window>,
) -> AnyElement {
    let kind = BarKind::Row;
    div()
        .flex()
        .items_center()
        .justify_between()
        .w_full()
        .h(size::ACTION_ROW())
        // x-web's action group carries margin-top: 12px (live DOM at 1240).
        .mt(space::MD())
        .child(
            div()
                .flex()
                .items_center()
                .flex_1()
                .min_w_0()
                .child(action_cell(action_item(
                    ctx,
                    ActionKind::Reply,
                    metrics.replies,
                    false,
                    kind,
                    window,
                )))
                .child(action_cell(action_item(
                    ctx,
                    ActionKind::Repost,
                    metrics.reposts,
                    reposted,
                    kind,
                    window,
                )))
                .child(action_cell(action_item(
                    ctx,
                    ActionKind::Like,
                    metrics.likes,
                    liked,
                    kind,
                    window,
                )))
                .child(action_cell(action_item(
                    ctx,
                    ActionKind::Views,
                    metrics.views,
                    false,
                    kind,
                    window,
                ))),
        )
        // x-web's trailing pair of 25px cells ends on the row's right edge;
        // its icons centre inside those cells (home.png: share ink 755..769 in
        // a bar ending at 771, bookmark ink 726..738).
        .child(div().flex().flex_shrink_0().items_center().children([
                trail_cell(
                    action_item(ctx, ActionKind::Bookmark, metrics.bookmarks, bookmarked, kind, window),
                    false,
                ),
                trail_cell(action_item(ctx, ActionKind::Share, 0, false, kind, window), true),
        ]))
        .into_any_element()
}

/// The detail-page action bar: reply, repost, like, bookmark and share spread
/// across the full column width, each with its count.
fn focal_action_bar(
    ctx: &PostCtx,
    metrics: &PostMetrics,
    liked: bool,
    reposted: bool,
    bookmarked: bool,
    window: Option<&Window>,
) -> AnyElement {
    let kind = BarKind::Focal;
    // post.html gives the four counted actions `flex: 1` cells and pins Share
    // outside them, so a wide count never shifts the next action (the earlier
    // space-between row moved Bookmark 16px with our sample counts).
    div()
        .flex()
        .items_center()
        .w_full()
        .min_h(size::ACTION_BAR_FOCAL())
        .child(focal_cell(action_item(
            ctx,
            ActionKind::Reply,
            metrics.replies,
            false,
            kind,
            window,
        )))
        .child(focal_cell(action_item(
            ctx,
            ActionKind::Repost,
            metrics.reposts,
            reposted,
            kind,
            window,
        )))
        .child(focal_cell(action_item(
            ctx,
            ActionKind::Like,
            metrics.likes,
            liked,
            kind,
            window,
        )))
        .child(focal_cell(action_item(
            ctx,
            ActionKind::Bookmark,
            metrics.bookmarks,
            bookmarked,
            kind,
            window,
        )))
        .child(action_item(ctx, ActionKind::Share, 0, false, kind, window))
        .into_any_element()
}

/// One equal-width cell of the focal action bar.
///
/// x-web's action button starts 6px into its cell (post-tall.png: the reply
/// glyph lands at 212 with the cell at 206); the item itself draws its icon 2px
/// in, so the cell adds the remaining 4.
fn focal_cell(item: AnyElement) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .pl(space::XS())
        .child(item)
        .into_any_element()
}

/// One equal-width cell of the timeline's counted actions.
///
/// x-web lays the four actions on a 118px pitch inside the 472px grid, so each
/// holds a fixed share of the row no matter how wide its count gets; the count
/// then never runs into the bookmark/share pair at the row's right edge.
fn action_cell(item: AnyElement) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .child(item)
        .into_any_element()
}

/// Screenshot aid: `XRS_PILL_STATE` forces the action bar's engagement,
/// hover and pressed states so a capture needs no pointer input. The value is
/// a comma-separated list: `liked`, `reposted`, `bookmarked`,
/// `hover:like|repost|bookmark|reply|views|share` and the same with
/// `press:`.
#[derive(Clone, Copy, Default)]
struct PillAid {
    liked: bool,
    reposted: bool,
    bookmarked: bool,
    /// Bit per action slot (`ActionKind::slot`): the hover wash is forced.
    hover: u8,
    /// Bit per action slot: the pressed wash is forced.
    press: u8,
}

impl PillAid {
    /// Reads the aid; an unset variable costs one environment lookup per row.
    fn read() -> Self {
        let Some(raw) = crate::dev_aid::aid("XRS_PILL_STATE") else {
            return Self::default();
        };
        let Ok(raw) = raw.into_string() else {
            return Self::default();
        };
        let mut aid = Self::default();
        for token in raw.split(',').map(str::trim) {
            match token {
                "liked" => aid.liked = true,
                "reposted" => aid.reposted = true,
                "bookmarked" => aid.bookmarked = true,
                _ => {
                    if let Some(kind) = token.strip_prefix("hover:")
                        && let Some(slot) = aid_slot(kind)
                    {
                        aid.hover |= 1 << slot;
                    } else if let Some(kind) = token.strip_prefix("press:")
                        && let Some(slot) = aid_slot(kind)
                    {
                        aid.press |= 1 << slot;
                    }
                }
            }
        }
        aid
    }

    /// Whether this action is forced engaged.
    fn engaged(self, kind: ActionKind) -> bool {
        match kind {
            ActionKind::Like => self.liked,
            ActionKind::Repost => self.reposted,
            ActionKind::Bookmark => self.bookmarked,
            _ => false,
        }
    }

    fn is_hover(self, kind: ActionKind) -> bool {
        self.hover & (1 << kind.slot()) != 0
    }

    fn is_press(self, kind: ActionKind) -> bool {
        self.press & (1 << kind.slot()) != 0
    }
}

/// The slot an aid token names (`hover:like`).
fn aid_slot(name: &str) -> Option<u8> {
    Some(match name {
        "reply" => 0,
        "repost" => 1,
        "like" => 2,
        "views" => 3,
        "bookmark" => 4,
        "share" => 5,
        _ => return None,
    })
}

/// One action: the glyph over a circular hover pill, and a count that
/// recolours with it.
///
/// The pill is painted absolutely so it never widens the layout box: x-web
/// spaces the glyphs by their 20px content, not by their 34px targets.
#[expect(
    clippy::too_many_lines,
    reason = "one action wires its click, menu, pill, count and the screenshot aid in one place"
)]
fn action_item(
    ctx: &PostCtx,
    kind: ActionKind,
    count: i64,
    engaged: bool,
    bar: BarKind,
    window: Option<&Window>,
) -> AnyElement {
    let group = kind.group();
    let aid = PillAid::read();
    let engaged = engaged || aid.engaged(kind);
    let base = kind.base_color(ctx.pal, engaged);
    let hover = kind.hover_color(ctx.pal);
    let wash = tokens::with_alpha(hover, alpha::WASH);
    let mut item = div()
        .id(kind.id())
        .group(group)
        .cursor_pointer()
        .flex()
        .items_center()
        .min_h(size::ACTION_TARGET())
        .min_w_0();
    if kind.acts() {
        let ctx_for_click = ctx.clone();
        // Repost and Share open x-web's popovers instead of acting at once;
        // their rows then drive the same service calls the action bar uses.
        let menu = match kind {
            ActionKind::Repost => Some(crate::shell::post_menu::MenuKind::Repost),
            ActionKind::Share => Some(crate::shell::post_menu::MenuKind::Share),
            _ => None,
        };
        item = item
            .on_mouse_down(gpui::MouseButton::Left, {
                let id = ctx.post_id.clone();
                let action = kind.id();
                move |_, window, app| {
                    crate::service::store::press(&id, Some(action), app);
                    window.refresh();
                }
            })
            .on_mouse_up(gpui::MouseButton::Left, |_, window, app| {
                crate::service::store::release(app);
                window.refresh();
            })
            .on_click(move |event, window, app| {
                // Built on the click: a frame only decides whether the pill
                // acts, and the owned action exists for the click alone.
                let Some(action) = kind.action(&ctx_for_click.post_id) else {
                    return;
                };
                log::debug!("action click {action:?} on post {}", ctx_for_click.post_id);
                let Some(menu) = menu else {
                    ctx_for_click.fire(action, window, app);
                    return;
                };
                let target = crate::shell::post_menu::MenuTarget::new(
                    &ctx_for_click.post_id,
                    &ctx_for_click.screen_name,
                    &ctx_for_click.text,
                )
                .with_engagement(ctx_for_click.reposted, ctx_for_click.bookmarked)
                .with_pin(ctx_for_click.pinned)
                .with_author(ctx_for_click.author.clone())
                .with_feedback(ctx_for_click.feedback.clone());
                ctx_for_click.claim.set();
                crate::shell::post_menu::open_with(menu, target, event.position(), app);
            });
    }
    let pressed = ctx.pressed_action.as_deref() == Some(kind.id()) || aid.is_press(kind);
    // The row share cell sets its own bounded inset. Cancel the common SVG
    // bearing correction here so it doesn't move that glyph a second time.
    let nudge = if kind == ActionKind::Share && bar == BarKind::Row {
        size::ACTION_ICON_PULL()
    } else {
        px(0.0)
    };
    let painted = item
        .child(pill(
            group,
            kind.icon(engaged),
            base,
            wash,
            hover,
            bar,
            pressed,
            aid.is_hover(kind),
            nudge,
        ))
        .when(bar.counts(kind) && count > 0, |el| {
            el.child(count_label(
                group,
                ctx.label(kind),
                base,
                hover,
                aid.is_hover(kind),
            ))
        });
    match (&ctx.action_focus, window) {
        (Some(focuses), Some(window)) => super::track_focus_ring(
            painted,
            Some(&focuses[kind.slot().cast_unsigned()]),
            window,
            ctx.pal,
        )
        .into_any_element(),
        _ => painted.into_any_element(),
    }
}

/// The cached count label for an action.
impl PostCtx {
    /// The label an action prints, from the post's row-text cache.
    fn label(&self, kind: ActionKind) -> gpui::SharedString {
        match kind {
            ActionKind::Reply => self.row.replies.clone(),
            ActionKind::Repost => self.row.reposts.clone(),
            ActionKind::Like => self.row.likes.clone(),
            ActionKind::Views => self.row.views.clone(),
            // The standalone post's bar counts bookmarks in the cell the row
            // gives to views; Share never carries a count.
            ActionKind::Bookmark => self.row.bookmarks.clone(),
            ActionKind::Share => gpui::SharedString::default(),
        }
    }
}

/// The circular hover wash holding an action glyph.
#[expect(
    clippy::too_many_arguments,
    reason = "the wash threads its hover group, glyph, both colours, the bar kind and the press"
)]
fn pill(
    group: &'static str,
    action_icon: Icon,
    base: Rgba,
    wash: Rgba,
    deep: Rgba,
    bar: BarKind,
    pressed: bool,
    hovered: bool,
    nudge: Pixels,
) -> AnyElement {
    let glyph = bar.glyph();
    let target = bar.target();
    let inset = px((f32::from(target) - f32::from(glyph)) / 2.0);
    div()
        .id("wash")
        .relative()
        .flex()
        .size(glyph)
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .child(
            div()
                .id("pill")
                .absolute()
                .top(-inset)
                .left(-inset)
                .size(target)
                .rounded_full()
                .when(pressed, move |el| {
                    el.bg(tokens::with_alpha(deep, alpha::PRESSED_WASH))
                })
                // The screenshot aid paints the hover wash without a pointer.
                .when(hovered && !pressed, move |el| el.bg(wash))
                .group_hover(group, move |style| style.bg(wash)),
        )
        // The action SVGs carry a 2px left bearing; pulling the glyph keeps the
        // ink on the cell's left edge the way home.png draws it. `nudge` is the
        // row share glyph's own correction (see `SHARE_GLYPH_NUDGE`).
        .child(
            div()
                .ml(-size::ACTION_ICON_PULL() + nudge)
                .child(icon_el(action_icon, base, glyph)),
        )
        .into_any_element()
}

/// The 13px action count, recoloured on group hover.
fn count_label(
    group: &'static str,
    label: gpui::SharedString,
    base: Rgba,
    hover: Rgba,
    hovered: bool,
) -> AnyElement {
    div()
        .id("count")
        .ml(space::XS())
        .min_w_0()
        .truncate()
        .with_text(type_scale::CAPTION())
        .text_color(if hovered { hover } else { base })
        .group_hover(group, move |style| style.text_color(hover))
        .child(label)
        .into_any_element()
}

/// The focal head: the avatar rail, the stacked name and handle, and the
/// Grok/overflow pair at the right.
/// The parody/commentary/fan label x-web prints under an account's name.
///
/// The chip pairs the mask glyph with "Fan account" ("Parody account",
/// "Commentary account") in the secondary colour, and links to X's
/// authenticity policy, which is where the label explains itself.
fn fan_label_row(ctx: &PostCtx, label: &str) -> AnyElement {
    let text = fan_label_text(label);
    div()
        .id(scoped_id("fan-label", &ctx.post_id))
        .mt(space::XXS())
        .flex()
        .items_center()
        .gap(space::XS())
        .text_color(ctx.pal.fg_secondary)
        .with_text(type_scale::CAPTION())
        .cursor_pointer()
        .hover(Styled::underline)
        .on_click(|_, _, cx| {
            crate::shell::open_external_url(
                cx,
                "https://help.x.com/rules-and-policies/authenticity",
            );
        })
        .child(icon_el(
            Icon::FanLabel,
            ctx.pal.fg_secondary,
            size::FAN_LABEL(),
        ))
        .child(crate::ui::text::display(text))
        .into_any_element()
}

/// The words x-web prints for a `parody_commentary_fan_label` value.
///
/// The payload names the category ("Fan", "Parody", "Commentary"); the chip
/// reads "Fan account" and so on. An unrecognised value is printed as sent.
fn fan_label_text(label: &str) -> &str {
    match label {
        "Fan" => "Fan account",
        "Parody" => "Parody account",
        "Commentary" => "Commentary account",
        other => other,
    }
}

fn focal_head(ctx: &PostCtx, post: &Post, connects_up: bool, compact: bool) -> AnyElement {
    let show_follow = ctx
        .viewer
        .as_deref()
        .is_none_or(|viewer| !viewer.eq_ignore_ascii_case(&post.author.screen_name));
    let follow = |top| {
        div().pt(top).flex_shrink_0().child(follow_button(
            "focal-follow",
            &post.author,
            ButtonSize::Sm,
            follow_handler(&post.author),
            ctx.pal,
            ctx.claim.clone(),
        ))
    };
    div()
        .flex()
        .items_start()
        .gap(space::SM())
        .child(focal_rail(ctx, post, connects_up))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                // x-web starts the name 8px under the header, a few pixels
                // above the avatar it sits beside.
                .pt(space::SM())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space::XS())
                        .min_w_0()
                        .child(
                            div()
                                .id("name")
                                .min_w_0()
                                .truncate()
                                .with_text(type_scale::BODY())
                                .font_weight(weight::BOLD)
                                .child(crate::ui::text::display(&post.author.name)),
                        )
                        .when_some(
                            super::avatar::verified_badge(&post.author, ctx.pal),
                            ParentElement::child,
                        ),
                )
                .child(
                    div()
                        .id("handle")
                        .truncate()
                        .with_text(type_scale::BODY())
                        .text_color(ctx.pal.fg_secondary)
                        .child(format!(
                            "@{}",
                            crate::ui::text::sanitize(&post.author.screen_name)
                        )),
                )
                .when_some(post.author.fan_label.as_deref(), |el, label| {
                    el.child(fan_label_row(ctx, label))
                })
                .when(compact && show_follow, |el| el.child(follow(space::XS()).self_start())),
        )
        // x-web puts the author's Follow pill between the name block and the
        // repost/overflow tools, at the focal header's own height.
        .when(!compact && show_follow, |el| el.child(follow(space::MD())))
        .child(div().pt(space::MD()).child(row_tools(ctx, post)))
        .into_any_element()
}

/// The focal avatar column: the thread lead above the avatar, then the 40px
/// avatar itself.
fn focal_rail(ctx: &PostCtx, post: &Post, connects_up: bool) -> AnyElement {
    div()
        .id("rail")
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .id("lead")
                .w(size::THREAD_LINE())
                .h(space::MD())
                .when(connects_up, |el| el.bg(ctx.pal.border)),
        )
        .child(avatar_button("avatar", &post.author, avatar::MD(), ctx))
        .into_any_element()
}

/// The tagged place a post's date row prints after the timestamp.
///
/// x-web's post footer renders "{timestamp} from {place}" (i18n `ge9aefd5`)
/// with the place's full name, linked to its /places/<id> page; xrs has no
/// place page, so only the name is drawn. A post without a place prints no
/// suffix, and the name falls back to the short form when X sends no full one.
fn place_stamp(post: &Post) -> Option<String> {
    let place = post.place.as_ref()?;
    let name = if place.full_name.is_empty() {
        &place.name
    } else {
        &place.full_name
    };
    (!name.is_empty()).then(|| name.clone())
}

/// "Only people you follow can reply" under a restricted post's date row.
///
/// x-web prints the audience as a small secondary line with a lock, so readers
/// know before they write that the composer may not post.
fn reply_limit_row(post: &Post, pal: Pal) -> Option<AnyElement> {
    let limit = post.reply_limit.as_deref()?;
    Some(
        div()
            .id("reply-limit")
            .mt(space::XS())
            .flex()
            .items_center()
            .gap(space::XS())
            .with_text(type_scale::CAPTION())
            .text_color(pal.fg_secondary)
            .child(icon_el(Icon::Lock, pal.fg_secondary, icon::CONTEXT()))
            .child(crate::ui::text::display(limit))
            .into_any_element(),
    )
}

/// The date, view count and noun of the focal timestamp row, split so each
/// part can take its own colour.
///
/// x-web prints the date and time in the secondary colour, the compact view
/// count in the primary one and the noun in secondary again.
/// The edit-history page of an edited post, the route x-web's timestamp links
/// to (`/handle/status/<latest version>/history`).
fn edit_history_url(post: &Post) -> String {
    let id = post.latest_version.as_deref().unwrap_or(&post.id);
    crate::shell::webview::edit_history_url(&post.author.screen_name, id)
}

fn last_edited(ctx: &PostCtx, post: &Post) -> impl IntoElement {
    let ctx = ctx.clone();
    let action = PostAction::OpenEditHistory(edit_history_url(post));
    div()
        .id("edit-marker")
        .mr(space::XXS())
        .cursor_pointer()
        .hover(Styled::underline)
        .on_click(move |_, window, app| ctx.fire(action.clone(), window, app))
        .child("Last edited")
}

fn stamp_row(ctx: &PostCtx, post: &Post) -> AnyElement {
    let pal = ctx.pal;
    let stamp = super::format::detail_stamp(&post.created_at, post.metrics.views);
    let mut row = div()
        .id("stamp")
        // post.png leaves 21px between the card's bottom border and the date's
        // ink, which is a 16px margin plus the line box's own leading.
        .mt(space::LG())
        .flex()
        .items_center()
        .with_text(type_scale::BODY())
        .text_color(pal.fg_secondary);
    if post.edited {
        // x-web's standalone footer prints "Last edited" before the timestamp
        // and links both to the edit-history page (the footer passes
        // textMode "standalone" to its edit callout).
        row = row.child(last_edited(ctx, post));
    }
    row = row.child(stamp.date);
    if let Some(place) = place_stamp(post) {
        row = row.child(format!(" from {}", crate::ui::text::sanitize(&place)));
    }
    if let Some((count, noun)) = stamp.views {
        // post.html links the count to the post's analytics page; xrs has no
        // analytics view, so the link explains itself.
        row = row.child(div().child(" \u{00b7} ")).child(
            div()
                .id("stamp-views")
                .flex()
                .items_center()
                // x-web sets the count and its noun at 14px (700/400) while the
                // date keeps the 15px body size (1280 DOM probe).
                .with_text(type_scale::SMALL())
                .cursor_pointer()
                .hover(Styled::underline)
                .on_click(|_, _, cx| {
                    crate::shell::toast::show_message(
                        cx,
                        "Post analytics isn't available in xrs yet",
                    );
                })
                // post.html sets the count at weight 700 and the noun at 400.
                .child(
                    div()
                        .text_color(pal.fg)
                        .font_weight(weight::BOLD)
                        .child(count),
                )
                .child(div().child(format!(" {noun}"))),
        );
    }
    row.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        ActionKind, BarKind, Icon, PostAction, card_domain, context_icon, context_parts,
        fan_label_text, place_stamp,
    };
    use crate::data::{LinkCard, Post};
    use crate::ui::theme::Pal;

    #[test]
    fn only_a_feed_reply_shows_its_recipient() {
        use super::RowSurface;

        let mut post = Post::default();
        assert_eq!(RowSurface::Feed.reply_recipient(&post), None);
        post.replying_to = Some(String::new());
        assert_eq!(RowSurface::Feed.reply_recipient(&post), None);
        post.replying_to = Some(String::from("sample"));
        assert_eq!(RowSurface::Feed.reply_recipient(&post), Some("sample"));
        assert_eq!(RowSurface::Conversation.reply_recipient(&post), None);
    }

    #[test]
    fn a_card_badge_names_the_host_the_click_opens() {
        // The payload's caption disagrees with the address: the badge must
        // follow the address, so the reader sees where the click goes.
        let spoofed = LinkCard {
            url: String::from("https://news.example.com/story"),
            domain: String::from("login.example.org"),
            ..LinkCard::default()
        };
        assert_eq!(card_domain(&spoofed).as_deref(), Some("news.example.com"));
        // A card URI is not a web page, so the badge has no host to print and
        // is left out.
        let opaque = LinkCard {
            url: String::from("card://1234567890"),
            domain: String::from("example.com"),
            ..LinkCard::default()
        };
        assert_eq!(card_domain(&opaque), None);
    }

    #[test]
    fn a_post_prints_its_place_only_when_x_tagged_one() {
        use crate::data::Place;

        let mut post = Post::default();
        assert_eq!(place_stamp(&post), None, "no place, no suffix");
        post.place = Some(Place {
            id: String::from("fixture-port"),
            name: String::from("Port Sample"),
            full_name: String::from("Port Sample, Testland"),
            ..Place::default()
        });
        assert_eq!(
            place_stamp(&post).as_deref(),
            Some("Port Sample, Testland"),
            "x-web prints the place's full name"
        );
        post.place = Some(Place {
            name: String::from("Port Sample"),
            ..Place::default()
        });
        assert_eq!(
            place_stamp(&post).as_deref(),
            Some("Port Sample"),
            "the short name stands in for a missing full name"
        );
        post.place = Some(Place::default());
        assert_eq!(place_stamp(&post), None, "an empty place prints nothing");
    }

    #[test]
    fn the_divider_marks_only_the_end_of_a_conversation() {
        for self_thread in [false, true] {
            let mut post = Post {
                self_thread,
                thread_len: 3,
                ..Post::default()
            };
            assert!(!super::row_has_divider(&post));
            post.thread_index = 1;
            assert!(!super::row_has_divider(&post));
            post.thread_index = 2;
            assert!(super::row_has_divider(&post));
        }
        assert!(super::row_has_divider(&Post::default()));
    }

    #[test]
    fn the_row_action_bar_lands_where_home_png_puts_it() {
        use gpui::px;
        // home.png: the bar spans 254..771 (517px), the counted glyphs sit at
        // 255/370/485/605 and the trailing pair at 722/747.
        let bar = px(517.0);
        let layout = super::row_action_layout(bar);
        assert_eq!(layout.pair, px(50.0), "two 25px cells");
        assert_eq!(layout.cell, px(116.75), "four equal cells");
        let at = |ix: usize| f32::from(super::row_action_icon_x(bar, ix)) + 254.0;
        let want = [255.0, 370.0, 485.0, 605.0, 722.0, 747.0];
        for (ix, expected) in want.iter().enumerate() {
            assert!(
                (at(ix) - expected).abs() <= 3.0,
                "icon {ix} at {}, expected {expected}",
                at(ix)
            );
        }
    }

    #[test]
    fn narrow_row_labels_truncate_without_taking_the_share_cell() {
        use super::{ROW_NAME_MAX_FRACTION, row_action_icon_x, row_action_layout, size, space};
        use gpui::px;

        // At 150%, a 360px text column has 240px of unscaled layout room.
        let narrow = px(240.0);
        let wide = px(517.0);
        let count_budget = |bar| row_action_layout(bar).cell - size::ACTION_ICON() - space::XS();
        let long_count = px(31.0);
        assert!(count_budget(narrow) > px(0.0) && count_budget(narrow) < long_count);
        assert!(count_budget(wide) >= long_count);
        let share = row_action_icon_x(narrow, 5);
        assert!(share >= narrow - row_action_layout(narrow).pair);
        assert!(share + size::ACTION_ICON() <= narrow);

        let meta = px(190.0);
        let name_budget = meta * ROW_NAME_MAX_FRACTION;
        assert!(name_budget > px(100.0) && name_budget < px(160.0));
        assert!(meta - name_budget >= px(72.0));
    }

    #[test]
    fn the_share_ink_box_has_room_inside_narrow_desktop_rows() {
        use super::{row_action_icon_x, size, space};
        use gpui::px;

        for bar in [px(220.0), px(315.0), px(517.0)] {
            let left = row_action_icon_x(bar, 5);
            assert!(left >= bar - size::ACTION_PAIR_CELL());
            assert_eq!(bar - left - size::ACTION_ICON(), space::XS());
        }
    }

    #[test]
    fn the_fan_label_reads_as_x_web_prints_it() {
        assert_eq!(fan_label_text("Fan"), "Fan account");
        assert_eq!(fan_label_text("Parody"), "Parody account");
        assert_eq!(fan_label_text("Commentary"), "Commentary account");
        assert_eq!(fan_label_text("Other"), "Other");
    }

    #[test]
    fn timeline_counts_skip_the_icon_only_pair() {
        for kind in [
            ActionKind::Reply,
            ActionKind::Repost,
            ActionKind::Like,
            ActionKind::Views,
        ] {
            assert!(BarKind::Row.counts(kind), "{kind:?} counts on a row");
        }
        for kind in [ActionKind::Bookmark, ActionKind::Share] {
            assert!(!BarKind::Row.counts(kind), "{kind:?} is icon-only on a row");
        }
    }

    #[test]
    fn detail_counts_cover_bookmarks_instead_of_views() {
        for kind in [
            ActionKind::Reply,
            ActionKind::Repost,
            ActionKind::Like,
            ActionKind::Bookmark,
        ] {
            assert!(
                BarKind::Focal.counts(kind),
                "{kind:?} counts on a detail post"
            );
        }
        for kind in [ActionKind::Views, ActionKind::Share] {
            assert!(!BarKind::Focal.counts(kind), "{kind:?} is icon-only there");
        }
    }

    #[test]
    fn every_action_bar_element_fires_its_action() {
        assert_eq!(
            ActionKind::Views.action("42"),
            Some(PostAction::Views(String::from("42")))
        );
        assert_eq!(
            ActionKind::Reply.action("42"),
            Some(PostAction::Reply(String::from("42")))
        );
        assert_eq!(
            ActionKind::Bookmark.action("42"),
            Some(PostAction::Bookmark(String::from("42")))
        );
    }

    /// Perf probe: builds rows the way a scrolling timeline does, so the
    /// allocation cost of one frame can be measured. Run with
    /// `cargo test --bin xrs row_construction_budget -- --ignored --nocapture`.
    #[test]
    #[ignore = "perf probe, not a correctness test"]
    fn row_construction_budget() {
        use crate::data::{Post, PostMetrics};
        use std::hint::black_box;
        use std::rc::Rc as StdRc;
        use std::time::Instant;
        let pal = Pal::dark();
        let handler: super::PostActionHandler = StdRc::new(|_, _, _| {});
        let posts: Vec<Post> = (0..200)
            .map(|ix| Post {
                id: format!("1{ix:018}"),
                text: String::from(
                    "We shipped a new native desktop shell. Less memory, faster startup, and the same timeline you know. #gpui @XEng",
                ),
                created_at: String::from("Sun Nov 29 10:00:00 +0000 2026"),
                lang: Some(String::from("en")),
                metrics: PostMetrics {
                    replies: 142,
                    reposts: 891,
                    likes: 7_200 + ix,
                    views: 412_000,
                    bookmarks: 10,
                    quotes: 2,
                },
                ..Post::default()
            })
            .collect();
        for row in &posts {
            black_box(super::post_row(row, pal, StdRc::clone(&handler)));
        }
        let rounds: u32 = 10;
        let rows = u32::try_from(posts.len()).unwrap_or(u32::MAX);
        let start = Instant::now();
        for _ in 0..rounds {
            for row in &posts {
                black_box(super::post_row(row, pal, StdRc::clone(&handler)));
            }
        }
        let each = start.elapsed() / (rounds * rows);
        println!(
            "post_row: {each:?} per row ({} rows measured)",
            rounds * rows
        );
    }
    #[test]
    fn action_hover_colours_follow_x_web() {
        let pal = Pal::dark();
        for kind in [
            ActionKind::Reply,
            ActionKind::Views,
            ActionKind::Bookmark,
            ActionKind::Share,
        ] {
            assert_eq!(
                kind.hover_color(pal),
                pal.accent,
                "{kind:?} hovers blue on x-web"
            );
        }
        assert_eq!(ActionKind::Repost.hover_color(pal), pal.repost);
        assert_eq!(ActionKind::Like.hover_color(pal), pal.like);
    }

    #[test]
    fn engaged_actions_rest_in_their_action_colour() {
        let pal = Pal::dark();
        assert_eq!(ActionKind::Like.base_color(pal, true), pal.like);
        assert_eq!(ActionKind::Repost.base_color(pal, true), pal.repost);
        assert_eq!(ActionKind::Bookmark.base_color(pal, true), pal.accent);
        assert_eq!(ActionKind::Like.base_color(pal, false), pal.fg_secondary);
    }
    #[test]
    fn engaged_repost_and_like_switch_to_filled_glyphs() {
        assert_eq!(ActionKind::Like.icon(false), Icon::Like);
        assert_eq!(ActionKind::Like.icon(true), Icon::LikeFilled);
        assert_eq!(ActionKind::Repost.icon(false), Icon::Repost);
        assert_eq!(ActionKind::Repost.icon(true), Icon::RepostFilled);
        assert_eq!(ActionKind::Bookmark.icon(true), Icon::BookmarksFilled);
    }

    #[test]
    fn social_context_picks_its_glyph_from_the_label() {
        assert_eq!(context_icon("Ada reposted"), Icon::Repost);
        assert_eq!(context_icon("Pinned"), Icon::Pin);
        assert_eq!(context_icon("Ada liked"), Icon::LikeFilled);
        assert_eq!(context_icon("Ada followed you"), Icon::Person);
        assert_eq!(context_icon("something else"), Icon::Reply);
    }

    #[test]
    fn a_long_quote_is_clamped_shorter_than_a_row() {
        let long = "quoted words ".repeat(40);
        let (body, truncated) = super::collapse(&long, super::QUOTE_TEXT_LIMIT);
        assert!(truncated);
        assert!(body.chars().count() <= super::QUOTE_TEXT_LIMIT);
        assert!(body.chars().count() < super::ROW_TEXT_LIMIT);
    }

    #[test]
    fn a_short_quote_is_left_whole() {
        let (body, truncated) = super::collapse("one line", super::QUOTE_TEXT_LIMIT);
        assert_eq!(body, "one line");
        assert!(!truncated);
    }

    #[test]
    fn a_short_post_is_left_whole() {
        let (body, truncated) = super::collapse_for_row("hello world");
        assert_eq!(body, "hello world");
        assert!(!truncated);
        assert!(
            matches!(body, std::borrow::Cow::Borrowed(_)),
            "a short post borrows its text"
        );
    }

    #[test]
    fn a_long_post_is_cut_at_a_word_boundary() {
        let long = "lorem ipsum ".repeat(40);
        let (body, truncated) = super::collapse_for_row(&long);
        assert!(truncated);
        assert!(body.chars().count() <= super::ROW_TEXT_LIMIT);
        assert!(!body.ends_with(' '), "the cut is trimmed");
        assert!(long.starts_with(&*body), "the cut keeps the opening text");
    }

    #[test]
    fn a_repost_context_is_split_into_author_and_label() {
        let post = Post {
            social_context: Some(String::from("Ada Lovelace reposted")),
            ..Post::default()
        };
        let (icon, author, label) = context_parts(&post).expect("context line");
        assert_eq!(icon, Icon::Repost);
        assert_eq!(author.as_deref(), Some("Ada Lovelace"));
        assert_eq!(label, "reposted");
    }

    #[test]
    fn an_unrecognised_context_keeps_its_whole_label() {
        let post = Post {
            social_context: Some(String::from("Pinned by the team")),
            ..Post::default()
        };
        let (_, author, label) = context_parts(&post).expect("context line");
        assert!(author.is_none());
        assert_eq!(label, "Pinned by the team");
    }
}
