//! Focal post detail page: ancestors, the focal post and its replies.
//!
//! The conversation comes from the post-thread query; the focal tweet is
//! located by its id, rendered with the focal component, with ancestors
//! above (joined by the thread rail) and replies below as timeline rows.
//! The conversation cursor exposes further replies through a
//! "Show more replies" row.

use std::rc::Rc;

use gpui::{AnyElement, App, Context, Entity, Render, Window, div, prelude::*};
use log::{debug, warn};

use crate::data::{
    Post, TimelinePage, User,
    post_length::{MAX_POST_CHARS, weighted_length},
};
use crate::service::{self, MutationAction};
use crate::shell::compose_media::{ComposeMedia, input as media_input};
use crate::ui::components::ClickHandler;
use crate::ui::components::avatar::avatar;
use crate::ui::components::header::header_plain;
use crate::ui::components::post::{
    PostAction, PostActionHandler, detail_reply_row_at, focal_post, thread_post,
};
use crate::ui::components::status;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::input::{InputEvent, TextInput};
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::feeds::{self, FeedList, PostKey, PostSelection, RowFn, ScrollKey};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{
    self, WithTextStyle, avatar as avatar_size, icon, radius, space, type_scale,
};

/// Detail view for one post id, including its conversation.
pub struct PostDetailPage {
    post_id: String,
    thread: Option<TimelinePage>,
    loading: bool,
    loading_more: bool,
    error: Option<String>,
    generation: u64,
    list: FeedList,
    /// Whether the thread came from the live API (fixtures when false).
    source_live: Option<bool>,
    /// The inline "Post your reply" composer under the focal post.
    reply: Entity<TextInput>,
    reply_media: Entity<ComposeMedia>,
    /// The pixel offset `XRS_POST_SCROLL` asks the conversation to hold, and
    /// how many frames it has been re-applied for (a late thread page resets
    /// the list, so the jump is repeated like the profile's aid).
    startup_scroll: Option<gpui::Pixels>,
    startup_frames: u16,
    /// Tab stops for the reply composer's seven media actions.
    tool_focus: Vec<gpui::FocusHandle>,
    /// The reply the keyboard selected (index into the thread's replies).
    selection: PostSelection,
    /// Screenshot aid: `XRS_FOCUS_REPLY=1` focuses the inline composer once the
    /// conversation is on screen, so a capture can show its expanded state.
    focus_reply: bool,
}

/// One row of the conversation, pulled out of the page before rendering so
/// the post rows can take the app mutably for their focus handles.
#[derive(Debug)]
enum DetailRow {
    /// An ancestor row, with whether the connector continues up.
    Thread(Post, bool),
    /// The focal post, with whether the thread rail continues up.
    Focal(Post, bool),
    /// The inline reply composer and the state it draws from.
    Composer(Box<ComposerRow>),
    /// One reply row.
    Reply(Post),
    /// The footer row while more replies page in.
    LoadingMore,
    /// The reply list's footer cell: its words, from the payload's named
    /// prompt ("Show probable spam", "Show hidden replies") or the generic
    /// "Show more replies".
    MoreReplies(String),
    /// A row that draws nothing (the thread does not have that many items).
    Blank,
    /// The thread failed to load.
    Retry(String),
    /// The thread is still loading.
    Loading,
    /// The post is gone.
    Empty,
}

/// The inline reply composer's row: the focal post, the editor and its state.
#[derive(Debug)]
struct ComposerRow {
    focal: Post,
    input: Entity<TextInput>,
    media: Entity<ComposeMedia>,
    has_media: bool,
    user: User,
    can_submit: bool,
    expanded: bool,
}

impl PostDetailPage {
    /// Starts loading the conversation for a post id from the navigator.
    #[expect(
        clippy::too_many_lines,
        reason = "the page builds its reply editor, focus handles and subscriptions in one place"
    )]
    pub fn new(post_id: String, cx: &mut Context<'_, Self>) -> Self {
        let draft = crate::data::ComposeDraft::reply(&post_id);
        let reply_media = ComposeMedia::empty(cx);
        let target = reply_media.clone();
        cx.observe(&reply_media, |_, _, cx| cx.notify()).detach();
        let reply = cx.new(|cx| {
            TextInput::new(cx, "Post your reply")
                .with_text(draft.text)
                .multiline(true)
                .composer_entities()
                .on_media_paste(move |item, cx| media_input::paste_into(item, Some(&target), cx))
                .text_style(type_scale::TITLE())
        });
        // The Reply pill lights up as soon as the composer holds text.
        // Text edits light up the Reply pill; focus and blur expand and
        // collapse the composer's chrome.
        cx.subscribe(&reply, |_page, _input, event: &InputEvent, cx| {
            if matches!(
                event,
                InputEvent::Changed(_)
                    | InputEvent::Submit(_)
                    | InputEvent::Focus
                    | InputEvent::Blur
            ) {
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&reply, Self::reply_shortcut).detach();
        // A published reply belongs at the head of the conversation, so the
        // page refetches once X accepts it.
        if let Some(bus) = service::bus(cx) {
            cx.subscribe(&bus, |page, _bus, event: &service::ServiceEvent, cx| {
                if let service::ServiceEvent::Auth(state) = event {
                    if matches!(
                        **state,
                        service::AuthState::Unknown | service::AuthState::LoggingIn
                    ) {
                        return;
                    }
                    if page.source_live != Some(!service::use_fixtures(cx)) {
                        page.start_fetch(cx);
                    }
                    return;
                }
                if let service::ServiceEvent::PostHidden(id) = event {
                    if let Some(thread) = page.thread.as_mut() {
                        thread.posts.retain(|post| post.id != *id);
                    }
                    let focal_hidden = page.post_id == *id;
                    cx.notify();
                    if focal_hidden {
                        nav::navigate(cx, Route::Back);
                    }
                    return;
                }
                if let service::ServiceEvent::Mutation {
                    action: MutationAction::CreatePost,
                    outcome: service::MutationOutcome::Created(_),
                    ..
                } = event
                {
                    page.start_fetch(cx);
                }
            })
            .detach();
        }
        let tool_focus = (0..7_usize)
            .map(|index| {
                cx.focus_handle()
                    .tab_stop(true)
                    .tab_index(400 + index.cast_signed())
            })
            .collect();
        let mut page = Self {
            post_id,
            thread: None,
            source_live: None,
            startup_scroll: crate::dev_aid::value("XRS_POST_SCROLL")
                .and_then(|value| value.trim().parse::<f32>().ok())
                .map(gpui::px),
            startup_frames: 0,
            loading: true,
            loading_more: false,
            error: None,
            generation: 0,
            list: FeedList::new(),
            reply,
            reply_media,
            tool_focus,
            selection: PostSelection::default(),
            focus_reply: crate::dev_aid::aid("XRS_FOCUS_REPLY").is_some(),
        };
        page.start_fetch(cx);
        page
    }

    fn reply_shortcut(
        &mut self,
        input: Entity<TextInput>,
        event: &InputEvent,
        cx: &mut Context<'_, Self>,
    ) {
        use crate::shell::compose_keys::{Intent, Surface, ask_inline_discard, intent};
        let dirty = matches!(event, InputEvent::Escape)
            && (!input.read(cx).text().trim().is_empty() || !self.reply_media.read(cx).is_empty());
        match intent(event, dirty, Surface::Reply) {
            Some(Intent::Submit) => {
                let text = input.read(cx).text().to_owned();
                let page = cx.weak_entity();
                crate::shell::with_compose_window(cx, move |window, cx| {
                    if let Err(error) =
                        page.update(cx, |page, cx| page.submit_reply(&text, window, cx))
                    {
                        debug!("reply composer closed before submit: {error}");
                    }
                });
            }
            Some(Intent::AskDiscard) => ask_inline_discard(
                input.downgrade(),
                Some(self.reply_media.downgrade()),
                Surface::Reply,
                cx,
            ),
            Some(Intent::Blur) => {
                crate::shell::with_compose_window(cx, Window::blur);
            }
            _ => {}
        }
    }

    /// Posts the composer's text as a reply to the focal post.
    fn submit_reply(&mut self, text: &str, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.reply_ready(text, cx) {
            return;
        }
        let media = self.reply_media.read(cx).prepared();
        let parent = service::store::current_version(&self.post_id, cx);
        service::create_post(text.trim(), Some(&parent), None, &media, cx);
        self.reply_media.update(cx, ComposeMedia::clear);
        self.reply.update(cx, |input, cx| input.clear(window, cx));
    }

    fn reply_ready(&self, text: &str, cx: &App) -> bool {
        let media = self.reply_media.read(cx);
        media.all_ready()
            && (!media.is_empty() || !text.trim().is_empty())
            && weighted_length(text) <= MAX_POST_CHARS
    }

    /// Runs the thread query, dropping stale answers via the generation guard.
    fn start_fetch(&mut self, cx: &mut Context<'_, Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let post_id = self.post_id.clone();
        self.source_live = Some(!service::use_fixtures(cx));
        self.loading = true;
        self.loading_more = false;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let task = cx.update(|cx| service::fetch_post_thread(&post_id, None, cx));
            let fetched = task.await;
            if let Err(err) = this.update(cx, |page, cx| {
                page.apply_fetch(generation, fetched, true, cx);
            }) {
                debug!("post detail closed before its thread arrived: {err}");
            }
        })
        .detach();
    }

    /// Appends the next replies page from the conversation cursor.
    fn load_more_replies(&mut self, cx: &mut Context<'_, Self>) {
        if self.loading || self.loading_more {
            return;
        }
        let Some(cursor) = self.more_replies().map(str::to_owned) else {
            return;
        };
        self.loading_more = true;
        let generation = self.generation;
        let post_id = self.post_id.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let task = cx.update(|cx| service::fetch_post_thread(&post_id, Some(&cursor), cx));
            let fetched = task.await;
            if let Err(err) = this.update(cx, |page, cx| {
                page.apply_fetch(generation, fetched, false, cx);
            }) {
                debug!("post detail closed before more replies arrived: {err}");
            }
        })
        .detach();
    }

    /// Applies a finished page when it still belongs to the current
    /// generation; a replace installs a fresh conversation, otherwise the
    /// replies are appended.
    fn apply_fetch(
        &mut self,
        generation: u64,
        fetched: Result<TimelinePage, String>,
        replace: bool,
        cx: &mut Context<'_, Self>,
    ) {
        if generation != self.generation {
            debug!("dropping a stale thread from generation {generation}");
            return;
        }
        self.loading = false;
        self.loading_more = false;
        match fetched {
            Ok(page) if replace => self.thread = Some(page),
            Ok(page) => self.append_replies(page),
            Err(message) if replace => self.error = Some(message),
            // A failed replies page keeps the conversation and its cursor, so
            // the "Show more replies" row can be clicked again.
            Err(message) => warn!("failed to load more replies: {message}"),
        }
        if let Some(posts) = self.thread.as_ref().map(|thread| thread.posts.as_slice()) {
            // Fresh server state replaces any override it already reports.
            service::store::reconcile(cx, posts);
            // The shell titles the window from the post this page loaded.
            if let Some(focal) = posts.iter().find(|post| post.id == self.post_id) {
                crate::shell::focal::report(&focal.id, &focal.author.name, &focal.text, cx);
                // Screenshot aid: `XRS_EMBED=1` opens the Embed sheet for this
                // post, which a headless run cannot reach through the ⋯ menu.
                if crate::dev_aid::aid("XRS_EMBED").is_some() {
                    thread_local! {
                        static OPENED: std::cell::Cell<bool> =
                            const { std::cell::Cell::new(false) };
                    }
                    if !OPENED.with(|opened| opened.replace(true)) {
                        let target = crate::shell::post_menu::MenuTarget::new(
                            &focal.id,
                            &focal.author.screen_name,
                            &focal.text,
                        )
                        .with_author(focal.author.clone())
                        .with_preview(
                            focal.media.clone(),
                            &focal.created_at,
                            focal.metrics.likes,
                        );
                        crate::shell::embed_sheet::open(target, cx);
                    }
                }
            }
        }
        cx.notify();
    }

    /// Merges a further replies page into the conversation, skipping ids
    /// already shown and adopting the page's cursor.
    fn append_replies(&mut self, page: TimelinePage) {
        let Some(thread) = self.thread.as_mut() else {
            return;
        };
        for post in page.posts {
            if !thread.posts.iter().any(|existing| existing.id == post.id) {
                thread.posts.push(post);
            }
        }
        thread.cursor_bottom = page.cursor_bottom;
        if page.prompt.is_some() {
            thread.prompt = page.prompt;
        }
    }

    /// The cursor that continues the reply list, when the conversation has one.
    fn more_replies(&self) -> Option<&str> {
        self.thread.as_ref()?.cursor_bottom.as_deref()
    }

    /// The footer cell's words: the payload's named prompt when it sent one,
    /// else x-web's generic continuation.
    fn footer_label(&self) -> String {
        self.thread
            .as_ref()
            .and_then(|thread| thread.prompt.as_ref())
            .map_or_else(
                || String::from("Show more replies"),
                |prompt| prompt.label.clone(),
            )
    }

    /// The number of list items: the ancestors, the focal post, the sort strip
    /// with its inline reply composer, the replies and the "Show more replies"
    /// row, or one footer row while loading, retrying or unavailable.
    fn item_count(&self) -> usize {
        let Some((ancestors, focal, replies)) = split_thread(&self.post_id, self.thread.as_ref())
        else {
            return 1;
        };
        let conversation = ancestors.len() + usize::from(focal.is_some()) + replies.len();
        // An empty conversation still renders its unavailable row.
        conversation.max(1)
            + usize::from(focal.is_some())
            + usize::from(self.loading_more || self.more_replies().is_some())
    }

    /// The rows: ancestor rows joined by the thread rail, the focal post,
    /// reply rows, then the "Show more replies" row while a cursor remains.
    fn rows(pal: Pal, tool_focus: Vec<gpui::FocusHandle>, cx: &Context<'_, Self>) -> RowFn {
        let weak = cx.weak_entity();
        let handler = page_action_handler(weak.clone());
        let retry = feeds::page_retry(&cx.entity(), PostDetailPage::start_fetch);
        let more = feeds::page_retry(&cx.entity(), PostDetailPage::load_more_replies);
        let focus_handles = tool_focus;
        Rc::new(move |ix, window, cx| {
            let Some(page) = weak.upgrade() else {
                return div().into_any_element();
            };
            // The row is pulled out of the page before anything renders: the
            // post rows need the app mutably for their focus handles, which a
            // live page borrow would not allow.
            let row = {
                let page = page.read(cx);
                detail_row(page, ix, window, cx)
            };
            match row {
                DetailRow::Thread(post, connects_up) => {
                    let shown = service::store::render(&post, cx);
                    thread_post(
                        &shown,
                        pal,
                        Rc::clone(&handler),
                        connects_up,
                        ix,
                        window,
                        cx,
                    )
                }
                DetailRow::Focal(post, connects_up) => {
                    let shown = service::store::render(&post, cx);
                    focal_post(
                        &shown,
                        pal,
                        Rc::clone(&handler),
                        connects_up,
                        ix,
                        window,
                        cx,
                    )
                }
                DetailRow::Composer(row) => reply_controls(
                    &row,
                    pal,
                    &focus_handles,
                    window,
                    reply_submit(weak.clone()),
                ),
                DetailRow::Reply(post) => {
                    let shown = service::store::render(&post, cx);
                    detail_reply_row_at(&shown, pal, Rc::clone(&handler), ix, window, cx)
                }
                DetailRow::LoadingMore | DetailRow::Loading => status::loading_state(pal),
                DetailRow::MoreReplies(label) => replies_footer(&label, pal, Rc::clone(&more)),
                DetailRow::Retry(message) => status::failed_state(&message, Rc::clone(&retry), pal),
                DetailRow::Empty => {
                    feeds::empty_message(pal, "This post was deleted or is unavailable")()
                }
                DetailRow::Blank => div().into_any_element(),
            }
        })
    }

    /// Dispatches a toggle for a post in the conversation.
    ///
    /// The store applies it to every view, so the page keeps no copy: the next
    /// state is the flip of what the row shows, including a toggle made
    /// elsewhere.
    fn toggle(&mut self, action: MutationAction, id: &str, cx: &mut Context<'_, Self>) {
        let on = self
            .thread
            .as_ref()
            .and_then(|thread| thread.posts.iter().find(|post| post.id == id))
            .is_none_or(|post| !service::store::engaged(post, action, cx));
        match action {
            MutationAction::Like => service::toggle_like(id, on, cx),
            MutationAction::Repost => service::toggle_repost(id, on, cx),
            MutationAction::Bookmark => service::toggle_bookmark(id, on, cx),
            MutationAction::CreatePost | MutationAction::Delete => {}
        }
    }
}

/// Picks the row at `ix` out of the loaded thread. It runs while the page is
/// borrowed, so the caller can render it afterwards with the app mutably.
fn detail_row(page: &PostDetailPage, ix: usize, window: &Window, cx: &App) -> DetailRow {
    if let Some(message) = page.error.clone() {
        return DetailRow::Retry(message);
    }
    if page.loading {
        return DetailRow::Loading;
    }
    let Some((ancestors, focal, replies)) = split_thread(&page.post_id, page.thread.as_ref())
    else {
        return DetailRow::Empty;
    };
    if let Some(ancestor) = ancestors.get(ix) {
        return DetailRow::Thread(ancestor.clone(), ix > 0);
    }
    if ix == ancestors.len() {
        return focal.map_or(DetailRow::Blank, |post| {
            DetailRow::Focal(post.clone(), !ancestors.is_empty())
        });
    }
    let controls = ix - ancestors.len() - 1;
    if controls == 0 {
        let Some(focal) = focal else {
            return DetailRow::Blank;
        };
        let user = service::viewer(cx).unwrap_or_else(crate::data::fixtures::me);
        let reply = page.reply.read(cx);
        let text = reply.text();
        let can_submit = page.reply_ready(text, cx);
        let has_media = !page.reply_media.read(cx).is_empty();
        // x-web expands the composer on focus and keeps it open while the
        // draft has text.
        let expanded = !reply.is_empty() || has_media || reply.is_focused(window);
        return DetailRow::Composer(Box::new(ComposerRow {
            focal: focal.clone(),
            input: page.reply.clone(),
            media: page.reply_media.clone(),
            has_media,
            user,
            can_submit,
            expanded,
        }));
    }
    match replies.get(controls - 1) {
        Some(reply) => DetailRow::Reply(reply.clone()),
        None if page.loading_more => DetailRow::LoadingMore,
        None if page.more_replies().is_some() => DetailRow::MoreReplies(page.footer_label()),
        None => DetailRow::Blank,
    }
}

impl PostDetailPage {
    /// Applies a per-post key to the post the keyboard selected.
    ///
    /// The selection walks the whole conversation in reading order — the
    /// ancestors above the focal post, the focal post, then its replies — the
    /// way x-web's j/k run down the page.
    pub(crate) fn scroll_keys(&mut self, key: ScrollKey, cx: &mut Context<'_, Self>) {
        self.list.scroll_key(key);
        cx.notify();
    }

    pub(crate) fn handle_post_key(&mut self, key: PostKey, cx: &mut Context<'_, Self>) -> bool {
        let conversation = self.conversation();
        if matches!(key, PostKey::Next | PostKey::Previous) {
            let delta = if key == PostKey::Next { 1 } else { -1 };
            let next = feeds::step_selection(self.selection.selected(), conversation.len(), delta);
            self.selection.select(next);
            if let Some(ix) = next {
                self.list.scroll_to(self.row_of(ix));
            }
            cx.notify();
            return next.is_some();
        }
        let Some(post) = self
            .selection
            .selected()
            .and_then(|ix| conversation.get(ix).cloned())
        else {
            return false;
        };
        let anchor = self
            .selection
            .selected()
            .map(|ix| self.row_of(ix))
            .and_then(|row| self.list.bounds_for_item(row));
        let applied = feeds::act_on_post(&post, key, anchor, cx);
        if applied {
            cx.notify();
        }
        applied
    }

    /// The conversation in reading order: ancestors, the focal post, replies.
    fn conversation(&self) -> Vec<Post> {
        let Some((ancestors, focal, replies)) = split_thread(&self.post_id, self.thread.as_ref())
        else {
            return Vec::new();
        };
        let mut posts: Vec<Post> = ancestors.to_vec();
        if let Some(focal) = focal {
            posts.push(focal.clone());
        }
        posts.extend(replies.iter().cloned());
        posts
    }

    /// The list row that draws conversation entry `ix`.
    ///
    /// The composer row sits between the focal post and the first reply, so
    /// everything after the focal post is one row lower than its index.
    fn row_of(&self, ix: usize) -> usize {
        let ancestors = split_thread(&self.post_id, self.thread.as_ref())
            .map_or(0, |(ancestors, _, _)| ancestors.len());
        if ix <= ancestors { ix } else { ix + 1 }
    }
}

impl Render for PostDetailPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        let back: ClickHandler = Rc::new(|_, cx| nav::navigate(cx, Route::Back));
        // post.png's detail header carries no hairline: the bar blends into
        // the post below it.
        let header = header_plain(
            "post-detail-header",
            "Post",
            None,
            Some(back),
            None,
            None,
            None,
            pal,
        );
        self.list.sync(self.item_count());
        // Screenshot aid: the composer expands on focus, which a headless run
        // cannot reach without input, so focus it once the thread is drawn.
        if self.focus_reply && self.thread.is_some() {
            self.focus_reply = false;
            if media_input::seed_pasted_fixture(&self.reply_media, cx)
                && let Some((ancestors, _, _)) = split_thread(&self.post_id, self.thread.as_ref())
            {
                self.list.scroll_to_position(gpui::ListOffset {
                    item_ix: ancestors.len() + 1,
                    offset_in_item: gpui::Pixels::ZERO,
                });
            }
            let reply = self.reply.clone();
            reply.update(cx, |input, cx| input.focus(window, cx));
        }
        // Screenshot aid: `XRS_POST_SCROLL=<px>` holds the conversation at
        // that offset so a long thread's lower rows can be captured.
        if let Some(offset) = self.startup_scroll {
            if self.startup_frames < 900 {
                self.startup_frames += 1;
                cx.on_next_frame(window, move |page, _, cx| {
                    page.list.scroll_to_first_item_offset(offset);
                    cx.notify();
                });
            } else {
                self.startup_scroll = None;
            }
            self.list.scroll_to_first_item_offset(offset);
        }
        // Screenshot aid: `XRS_MEDIA_VIEWER=<index>` opens the focal post's
        // media in the lightbox on the first frame that has the thread.
        if let Some(index) = crate::shell::media_viewer::aid_index()
            && let Some((_, Some(focal), _)) = split_thread(&self.post_id, self.thread.as_ref())
            && !focal.media.is_empty()
        {
            crate::shell::media_viewer::spend_aid();
            let media = focal.media.clone();
            let id = focal.id.clone();
            cx.defer(move |cx| {
                crate::shell::media_viewer::remember_post(&id);
                crate::shell::media_viewer::open(cx, media, index);
            });
        }
        let rows = Self::rows(pal, self.tool_focus.clone(), cx);
        // The selection counts conversation entries; the composer row pushes
        // replies one row down, so the ring index comes from `row_of`.
        let selected = self.selection.selected().map(|ix| self.row_of(ix));
        let body = div()
            .flex_1()
            .overflow_hidden()
            .child(self.list.render_selected(rows, selected, pal, cx));
        let drafting = self.reply.read(cx).is_focused(window);
        common::page(pal, header.into_any_element(), body.into_any_element())
            // The conversation claims the post keys unless the reply box is
            // being typed in.
            .when(!drafting, |el| el.key_context("posts"))
            .when_some(self.list.scrollbar_overlay(window, cx), ParentElement::child)
    }
}

/// The reply list's footer prompt ("Show more replies").
///
/// x-web's conversation footer (its reply-list "Show probable spam" cell, 1280
/// probe) is a full-width button: a centered 15/20 accent label in a 48px cell,
/// then the strip's 1px hairline. The older full-width left-aligned row was
/// 36px with no divider.
fn replies_footer(label: &str, pal: Pal, on_more: ClickHandler) -> AnyElement {
    div()
        .id("replies-footer")
        .w_full()
        .h(tokens::size::CONVERSATION_FOOTER())
        .flex()
        .items_center()
        .justify_center()
        .border_b_1()
        .border_color(pal.divider)
        .text_color(pal.accent)
        .with_text(type_scale::BODY())
        .hover(move |style| style.bg(pal.hover))
        .on_click(move |_, window, app| on_more(window, app))
        .child(label.to_owned())
        .into_any_element()
}

/// Splits a conversation into ancestors, the focal post and replies; None
/// while the thread is not loaded. When the thread omits the focal id, the
/// first entry stands in for it.
fn split_thread<'a>(
    post_id: &str,
    thread: Option<&'a TimelinePage>,
) -> Option<(&'a [Post], Option<&'a Post>, &'a [Post])> {
    let posts = thread?.posts.as_slice();
    let ix = posts.iter().position(|post| post.id == post_id);
    let ix = ix.unwrap_or(0);
    let (ancestors, tail) = posts.split_at(ix);
    Some((ancestors, tail.first(), tail.get(1..).unwrap_or(&[])))
}

/// The page's post-action handler: navigation through the navigator, toggles
/// applied optimistically to the conversation.
fn page_action_handler(weak: gpui::WeakEntity<PostDetailPage>) -> PostActionHandler {
    Rc::new(move |action, _window, cx| {
        let Some(page) = weak.upgrade() else {
            return;
        };
        match action {
            // The conversation is already open here, so a module prompt lands
            // on the post it belongs to, exactly like the row itself.
            PostAction::Open(id) | PostAction::ThreadMore(id) => {
                nav::navigate(cx, Route::Post(id));
            }
            PostAction::Translate(id) => {
                service::store::toggle_translation(&id, cx);
                page.update(cx, |_, cx| cx.notify());
            }
            PostAction::Views(id) => {
                let post = page
                    .read(cx)
                    .conversation()
                    .into_iter()
                    .find(|post| post.id == id);
                if let Some(post) = post {
                    feeds::open_analytics(&post, cx);
                }
            }
            PostAction::ExpandText(id) => {
                service::store::toggle_expansion(&id, cx);
                page.update(cx, |_, cx| cx.notify());
            }
            PostAction::OpenEditHistory(url) => {
                crate::shell::webview::open(&url, "Edit history", cx);
            }
            PostAction::OpenProfile(handle) => nav::navigate(cx, Route::Profile(handle)),
            PostAction::Reply(id) => nav::navigate(
                cx,
                Route::Compose {
                    reply_to: Some(id),
                    quote: None,
                },
            ),
            PostAction::OpenHashtag(tag) => nav::navigate(cx, Route::Search(nav::tag_query(&tag))),
            PostAction::Like(id) => {
                page.update(cx, |page, cx| page.toggle(MutationAction::Like, &id, cx));
            }
            PostAction::Repost(id) => {
                page.update(cx, |page, cx| page.toggle(MutationAction::Repost, &id, cx));
            }
            PostAction::Bookmark(id) => {
                page.update(cx, |page, cx| {
                    page.toggle(MutationAction::Bookmark, &id, cx);
                });
            }
            PostAction::OpenMedia(media, index) => {
                crate::shell::media_viewer::open(cx, media, index);
            }
            PostAction::OpenUrl(url) => {
                crate::shell::webview::open_link(&url, cx);
            }
            PostAction::Share(id) => {
                if let Some(post) = page
                    .read(cx)
                    .thread
                    .as_ref()
                    .and_then(|thread| thread.posts.iter().find(|post| post.id == id))
                {
                    let url = format!(
                        "https://x.com/{}/status/{}",
                        post.author.screen_name, post.id
                    );
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(url));
                    crate::shell::toast::show(cx);
                }
            }
        }
    })
}

/// The strip under the focal post's action bar: the reply sort control, the
/// "View quotes" link and, below them, the inline "Post your reply" composer.
///
/// x-web keeps both inside the column's 16px padding and closes the strip
/// with an inset divider, unlike the full-width divider under a reply row.
fn reply_controls(
    row: &ComposerRow,
    pal: Pal,
    focus: &[gpui::FocusHandle],
    window: &Window,
    submit: ClickHandler,
) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        // The sort strip's divider stops at the column's 16px padding, while
        // the composer closes the block edge to edge, exactly like x-web.
        // The list divider between the action bar and the reply-sort strip,
        // edge to edge like x-web's.
        .child(
            div()
                .h(tokens::size::HAIRLINE())
                .w_full()
                .bg(pal.divider),
        )
        .child(
            div()
                .px(space::LG())
                .child(
                    div()
                        .w_full()
                        .border_b_1()
                        .border_color(pal.border)
                        .child(sort_strip(&row.focal, pal)),
                ),
        )
        .child(
            div()
                .w_full()
                .border_b_1()
                .border_color(pal.border)
                .child(reply_composer(row, pal, focus, window, submit)),
        )
        .into_any_element()
}

/// The reply-sort menu button ("Relevant" with its chevron) on the left and
/// "View quotes" on the right.
///
/// post.html renders both at 13px, weight 500, in the secondary colour, each
/// with a 16px chevron in the same colour; neither is accent-tinted.
fn sort_strip(focal: &Post, pal: Pal) -> AnyElement {
    div()
        .h(tokens::size::SORT_ROW())
        .flex()
        // post-tall.png keeps the strip's text at the top of its 28px row
        // (ink 5px in), not centred in it.
        .items_start()
        .pt(space::XXS())
        .justify_between()
        .child(
            div()
                .flex()
                .items_center()
                .gap(space::XXS())
                .with_text(type_scale::CAPTION())
                .font_weight(tokens::weight::MEDIUM)
                .text_color(pal.fg_secondary)
                .child("Relevant")
                .child(icon_el(
                    Icon::ChevronDown,
                    pal.fg_secondary,
                    icon::CONTEXT(),
                )),
        )
        .when(focal.metrics.quotes > 0, |el| {
            // A click opens the post's engagement lists on the Quotes tab,
            // the surface the count already promises.
            let id = focal.id.clone();
            el.child(
                div()
                    .id("view-quotes")
                    .flex()
                    .items_center()
                    .gap(space::XXS())
                    .with_text(type_scale::CAPTION())
                    .font_weight(tokens::weight::MEDIUM)
                    .text_color(pal.fg_secondary)
                    .cursor_pointer()
                    .hover(Styled::underline)
                    .on_click(move |_, _, cx| {
                        nav::navigate(cx, Route::Engagements(id.clone()));
                    })
                    .child("View quotes")
                    .child(icon_el(
                        Icon::ChevronRight,
                        pal.fg_secondary,
                        icon::CONTEXT(),
                    )),
            )
        })
        .into_any_element()
}

/// The inline composer: the viewer's avatar, its editing area and the Reply
/// pill x-web disables until the composer holds text.
///
/// Once the composer takes focus (or holds text) it expands the way x-web's
/// does: the audience chip, a hairline and the media toolbar appear, and the
/// Reply pill moves down into that toolbar.
fn reply_composer(
    row: &ComposerRow,
    pal: Pal,
    focus: &[gpui::FocusHandle],
    window: &Window,
    submit: ClickHandler,
) -> AnyElement {
    let (expanded, can_submit) = (row.expanded, row.can_submit);
    let drop_target = row.media.clone();
    let draft_row = div()
        .flex()
        .items_start()
        .gap(space::MD())
        .child(div().flex_1().min_w_0().child(row.input.clone()))
        .when(!expanded, |el| {
            el.child(
                div()
                    .pt(space::XXS())
                    .child(reply_pill(pal, can_submit, Rc::clone(&submit))),
            )
        });
    div()
        .id("inline-reply-drop-target")
        .on_drop(move |paths, _, cx| media_input::drop_into(&drop_target, paths, cx))
        .pt(space::LG())
        .pb(space::LG())
        // x-web keeps the resting row 83px tall between its two dividers, and
        // keeps its avatar and pill inside the column's 16px padding.
        .px(space::LG())
        .min_h(tokens::size::REPLY_COMPOSER())
        .flex()
        .items_start()
        .gap(space::MD())
        .child(avatar(&row.user, avatar_size::MD(), pal))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(draft_row)
                .when(row.has_media, |el| el.child(row.media.clone()))
                .when(expanded, |el| el.child(audience_row(pal)))
                .when(expanded, |el| {
                    el.child(
                        div()
                            .mt(space::SM())
                            .w_full()
                            .h(tokens::size::HAIRLINE())
                            .bg(pal.divider),
                    )
                })
                .when(expanded, |el| {
                    el.child(reply_toolbar(
                        pal,
                        can_submit,
                        focus,
                        window,
                        Rc::clone(&submit),
                    ))
                }),
        )
        .into_any_element()
}

/// "Everyone can reply" under an expanded composer: x-web prints it at body
/// size in the accent colour, aligned with the editor rather than the avatar.
fn audience_row(pal: Pal) -> AnyElement {
    div()
        .id("reply-audience")
        .mt(space::SM())
        .flex()
        .items_center()
        .gap(space::XS())
        .child(
            div()
                .size(icon::CONTEXT())
                .flex()
                .items_center()
                .justify_center()
                // The globe's circle fills 20 of its 24 viewBox units, so it
                // needs a 19px render to land a 16px circle like x-web.
                .child(icon_el(Icon::Globe, pal.accent, icon::GLOBE_OPTICAL())),
        )
        .child(
            div()
                .with_text(type_scale::BODY())
                .font_weight(tokens::weight::BOLD)
                .text_color(pal.accent)
                .child("Everyone can reply"),
        )
        .into_any_element()
}

/// The composer's media row: the seven actions x-web offers plus the Reply
/// pill, which moves here once the composer is expanded.
fn reply_toolbar(
    pal: Pal,
    can_submit: bool,
    focus: &[gpui::FocusHandle],
    window: &Window,
    submit: ClickHandler,
) -> AnyElement {
    let tools = [
        Icon::Photo,
        Icon::Gif,
        Icon::Grok,
        Icon::Poll,
        Icon::Emoji,
        Icon::Schedule,
        Icon::Location,
    ];
    let mut row = div()
        .id("reply-tools")
        .h(tokens::size::COMPOSE_TOOLBAR())
        .flex()
        .items_center()
        .gap(space::XXS());
    for (ix, icon) in tools.into_iter().enumerate() {
        row = row.child(crate::ui::components::track_focus_ring(
            div()
                .id(("reply-tool", ix))
                .size(tokens::size::ACTION_TARGET())
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                // x-web paints the composer's media row in the secondary
                // colour, not the accent (dom/post.html: six rgb(83,100,113)
                // glyphs in the toolbar; the accent belongs to the chip).
                .child(icon_el(icon, pal.fg_secondary, icon::SM())),
            focus.get(ix),
            window,
            pal,
        ));
    }
    row.child(div().flex_1())
        .child(reply_pill(pal, can_submit, submit))
        .into_any_element()
}

/// The Reply pill: the accent fill at full strength once the composer holds
/// text, half-strength (x-web's disabled treatment) while it is empty.
fn reply_pill(pal: Pal, enabled: bool, submit: ClickHandler) -> AnyElement {
    let state = crate::ui::components::button::composer_pill_state(
        enabled,
        crate::ui::components::button::forced_pill_state(),
    );
    div()
        .id("reply-submit")
        .h(tokens::size::BUTTON())
        // x-web's pill measures 74 wide for "Reply" at 15/20 bold.
        .px(space::LG())
        .min_w(tokens::size::REPLY_PILL())
        .rounded(radius::PILL())
        // The same foreground pill x-web's sheets wear (see the shared helper),
        // dimmed to 25% while the composer is empty.
        .bg(state.fill(pal))
        .flex()
        .items_center()
        .justify_center()
        .when(enabled, |el| {
            el.hover(move |style| {
                style.bg(crate::ui::components::button::ComposerPill::Hover.fill(pal))
            })
        })
        .with_text(type_scale::BODY())
        .font_weight(tokens::weight::BOLD)
        .text_color(state.label(pal))
        .when(enabled, Styled::cursor_pointer)
        .on_click(move |event, window, cx| {
            if enabled {
                submit(window, cx);
                let _ = event;
            }
        })
        .child("Reply")
        .into_any_element()
}

/// Posts whatever the inline composer holds as a reply to the focal post.
fn reply_submit(weak: gpui::WeakEntity<PostDetailPage>) -> ClickHandler {
    Rc::new(move |window, cx| {
        let Some(page) = weak.upgrade() else {
            return;
        };
        let text = page.read(cx).reply.read(cx).text().to_owned();
        page.update(cx, |page, cx| page.submit_reply(&text, window, cx));
        window.refresh();
    })
}
