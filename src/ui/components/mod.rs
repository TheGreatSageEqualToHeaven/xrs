//! Reusable X-style widgets shared by every page. OWNED BY: components agent.
//!
//! Builders here are pure functions of (data, palette, handler); they never
//! hold state. Pages compose them instead of drawing rows, avatars or tabs
//! themselves (STYLE.md 5.2).

#![expect(dead_code, reason = "component kit; pages adopt these incrementally")]

pub mod avatar;
pub mod badge;
pub mod button;
pub mod fab;
pub mod format;
pub mod header;
pub mod media;
pub mod media_grid;
pub mod new_posts;
pub mod post;
pub mod rich_text;
pub mod row_state;
pub mod row_text;
pub mod search_box;
pub mod search_suggest;
pub mod section;
pub mod sensitive;
pub mod settings_dialog;
pub mod settings_row;
pub mod status;
pub mod switch;
pub mod tabs;
pub mod trend_row;
pub mod user_cell;

// Re-exports so pages can reach every widget from crate::ui::components.
// They warn as unused until the pages agent adopts them.
pub(crate) use avatar::avatar_button;
#[expect(unused_imports, reason = "re-exports for pages; adopted incrementally")]
pub use avatar::{avatar, verified_badge};
#[expect(unused_imports, reason = "re-exports for pages; adopted incrementally")]
pub use button::{ButtonSize, ButtonVariant, button, follow_button};
pub use fab::compose_fab;
#[expect(unused_imports, reason = "re-exports for pages; adopted incrementally")]
pub use header::{header, header_plain};
#[expect(unused_imports, reason = "re-exports for pages; adopted incrementally")]
pub use media::media_grid;
#[expect(unused_imports, reason = "re-exports for pages; adopted incrementally")]
pub use post::{PostAction, PostActionHandler, focal_post, post_row, post_row_at, thread_post};
#[expect(unused_imports, reason = "re-exports for pages; adopted incrementally")]
pub use rich_text::{RichLink, rich_text, scan};
#[expect(unused_imports, reason = "re-exports for pages; adopted incrementally")]
pub use search_box::search_box;
pub use search_suggest::SearchSuggestions;
#[expect(unused_imports, reason = "re-exports for pages; adopted incrementally")]
pub use section::section;
#[expect(unused_imports, reason = "re-exports for pages; adopted incrementally")]
pub use tabs::{TabLabel, tabs, tabs_with_icons};
#[expect(unused_imports, reason = "re-exports for pages; adopted incrementally")]
pub use trend_row::trend_row;
#[expect(unused_imports, reason = "re-exports for pages; adopted incrementally")]
pub use user_cell::user_cell;

use crate::data::Post;
use crate::shell::post_menu::MenuTarget as PostMenuTarget;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::Pal;
use crate::ui::tokens;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, ElementId, FocusHandle, Pixels, Point, Rgba, SharedString,
    Window, div, point, prelude::*,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// Callback for a simple click (no payload).
pub type ClickHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Callback for selecting an item by index (tab bars).
pub type SelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// One-shot claim that keeps inner click targets from also opening the row.
///
/// GPUI dispatches a click to every hovered interactive element on the path,
/// innermost first, so a row that opens on click must know whether an inner
/// button already handled the click. Inner buttons call [`Claim::set`];
/// intermediate wrappers check `is_set` and the outermost row listener calls
/// `take`, which also resets the claim for the next click.
#[derive(Clone, Default)]
pub struct Claim(Rc<Cell<bool>>);

impl Claim {
    /// Create an unclaimed token.
    pub fn new() -> Self {
        Self::default()
    }

    /// Mark the current click as handled by an inner target.
    pub fn set(&self) {
        self.0.set(true);
    }

    /// Whether an inner target already handled the current click (peek).
    pub fn is_set(&self) -> bool {
        self.0.get()
    }

    /// Like `is_set`, but also resets the claim. Only the outermost row
    /// listener should call this.
    pub fn take(&self) -> bool {
        self.0.replace(false)
    }
}

/// Everything a nested interactive piece of a post needs to fire actions.
///
/// Cloned into click closures, so it stays cheap: `Pal` is `Copy`, and the
/// handler and claim are reference-counted.
#[derive(Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent engagement, pressed and sensitive-media flags"
)]
pub(crate) struct PostCtx {
    /// Id of the post being rendered; used to build post actions. Shared
    /// (refcounted) from `PostStatics`, so a frame clones no string.
    pub(crate) post_id: SharedString,
    /// The author's handle, for the menus that need the post's permalink.
    pub(crate) screen_name: SharedString,
    /// The post's text, which the ⋯ menu can copy.
    pub(crate) text: SharedString,
    /// The row root's element id ("post-<id>"), formatted once per post.
    pub(crate) element_id: SharedString,
    /// The six Tab-order keys ("post-<id>-reply", ...), formatted once per
    /// post instead of every frame.
    pub(crate) focus_keys: [SharedString; ACTION_SLOTS],
    /// The viewer's own engagement with the post, as the row drew it: the
    /// repost and share menus read it to label their rows.
    pub(crate) reposted: bool,
    pub(crate) bookmarked: bool,
    /// Whether the post is pinned to the viewer's profile, for the menu.
    pub(crate) pinned: bool,
    /// The signed-in account's handle, when known: the focal header hides the
    /// Follow pill on the viewer's own post.
    pub(crate) viewer: Option<String>,
    /// The post's author, for the account rows in its menu.
    pub(crate) author: crate::data::User,
    /// The post's "Not interested" action, when the page offered one.
    pub(crate) feedback: Option<crate::data::PostFeedback>,
    /// Draw a video's poster without the play affordance. The profile's Media
    /// tab asks for it: x-web's poster there carries no play circle at rest,
    /// while an inline video in a post does.
    pub(crate) poster_only: bool,
    /// The action pill the pointer is holding on this post, when it is one.
    pub(crate) pressed_action: Option<String>,
    /// Whether the pointer is holding the post itself down.
    pub(crate) pressed: bool,
    /// The post's cached row strings, shared with the frame that follows.
    pub(crate) row: Rc<row_text::RowText>,
    /// Palette for the current theme.
    pub(crate) pal: Pal,
    /// The row's position in the page, for the Tab order of its actions.
    pub(crate) ordinal: usize,
    /// Whether sensitive media should be covered (the local search setting).
    pub(crate) hide_sensitive: bool,
    /// One stable focus handle per action, indexed by `ActionKind::slot`;
    /// none when the row is built outside a live frame (tests, benchmarks).
    pub(crate) action_focus: Option<[FocusHandle; ACTION_SLOTS]>,
    /// The row's own stop, after its six action stops: Tab reaches the row
    /// itself and Enter or Space opens the post. None outside a live frame.
    pub(crate) row_focus: Option<FocusHandle>,
    /// Post action handler supplied by the page.
    pub(crate) handler: PostActionHandler,
    /// Inner-click claim shared by everything in the row.
    pub(crate) claim: Claim,
}

impl PostCtx {
    /// Create a context for one post, with a fresh claim and no focus handles.
    pub(crate) fn for_post(post: &Post, pal: Pal, handler: PostActionHandler) -> Self {
        Self::for_post_at(post, pal, handler, 0, None)
    }

    /// The same context, asking video cells for their poster only.
    pub(crate) fn poster_only(mut self) -> Self {
        self.poster_only = true;
        self
    }

    /// Create a context for a row at `ordinal`, whose action buttons own stable
    /// focus handles when the caller can supply the app.
    pub(crate) fn for_post_at(
        post: &Post,
        pal: Pal,
        handler: PostActionHandler,
        ordinal: usize,
        cx: Option<&mut App>,
    ) -> Self {
        let hide_sensitive = cx
            .as_ref()
            .is_none_or(|cx| crate::prefs::hide_sensitive(cx));
        let viewer = cx
            .as_deref()
            .and_then(crate::service::viewer)
            .map(|user| user.screen_name);
        let statics = statics(post);
        let (action_focus, row_focus) = match cx {
            Some(cx) => {
                let actions = core::array::from_fn(|slot| {
                    crate::ui::focus::handle(
                        cx,
                        &statics.focus_keys[slot],
                        crate::ui::focus::row_index(ordinal, action_slot(slot)),
                    )
                });
                // The row's own stop follows its action stops (slots 0..5); the
                // key is per post so two copies of a post stay two stops.
                let row = crate::ui::focus::handle(
                    cx,
                    &format!("post-{}-row", post.id),
                    crate::ui::focus::row_index(ordinal, ROW_SLOT),
                );
                (Some(actions), Some(row))
            }
            None => (None, None),
        };
        Self {
            post_id: statics.id.clone(),
            screen_name: statics.screen_name.clone(),
            text: statics.text.clone(),
            element_id: statics.element_id.clone(),
            focus_keys: statics.focus_keys.clone(),
            reposted: post.reposted,
            bookmarked: post.bookmarked,
            pinned: post.is_pinned,
            viewer,
            author: post.author.clone(),
            feedback: post.feedback.clone(),
            poster_only: false,
            pressed_action: post.pressed_action.clone(),
            pressed: post.pressed,
            row: row_text::row_text(post),
            pal,
            ordinal,
            hide_sensitive,
            action_focus,
            row_focus,
            handler,
            claim: Claim::new(),
        }
    }

    /// Fire a post action on behalf of an inner click target, claiming the
    /// click so the enclosing row does not also open.
    pub(crate) fn fire(&self, action: PostAction, window: &mut Window, app: &mut App) {
        self.claim.set();
        self.dispatch(action, window, app);
    }

    /// Fire a post action from a target that already stopped the click from
    /// continuing to the row (the media grid stops propagation itself), so the
    /// shared claim stays untouched for the next click.
    pub(crate) fn dispatch(&self, action: PostAction, window: &mut Window, app: &mut App) {
        (self.handler)(action, window, app);
    }
}

/// The strings one post row reuses on every frame: its identity, the text the
/// menus copy and its preformatted element/Tab-order ids.
///
/// A visible row is rebuilt on every scroll frame, and the row used to clone
/// three String values and format six keys each time. The cache below keys the
/// statics by post id and is looked up by &str, so a warm row performs no
/// allocation at all.
pub(crate) struct PostStatics {
    pub(crate) id: SharedString,
    pub(crate) screen_name: SharedString,
    pub(crate) text: SharedString,
    pub(crate) element_id: SharedString,
    pub(crate) focus_keys: [SharedString; ACTION_SLOTS],
}

/// How many posts the statics cache keeps before it starts over.
const STATICS_CAPACITY: usize = 1024;

thread_local! {
    static STATICS: RefCell<HashMap<String, Rc<PostStatics>>> = RefCell::new(HashMap::new());
}

#[cfg(test)]
thread_local! {
    // How many times this thread has built a statics entry (tests only).
    static STATIC_BUILDS: Cell<usize> = const { Cell::new(0) };
}

/// The static strings for a post, from the cache when the id is warm.
pub(crate) fn statics(post: &Post) -> Rc<PostStatics> {
    if let Some(hit) = STATICS.with(|cache| cache.borrow().get(post.id.as_str()).cloned()) {
        return hit;
    }
    #[cfg(test)]
    STATIC_BUILDS.with(|count| count.set(count.get() + 1));
    let built = Rc::new(PostStatics {
        id: SharedString::from(post.id.as_str()),
        screen_name: SharedString::from(post.author.screen_name.as_str()),
        text: SharedString::from(post.text.as_str()),
        element_id: SharedString::from(format!("post-{}", post.id)),
        focus_keys: core::array::from_fn(|slot| {
            SharedString::from(format!("post-{}-{}", post.id, SLOT_NAMES[slot]))
        }),
    });
    STATICS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= STATICS_CAPACITY {
            cache.clear();
        }
        cache.insert(post.id.clone(), Rc::clone(&built));
    });
    built
}

/// How many action buttons one post row puts in the Tab order.
pub(crate) const ACTION_SLOTS: usize = 6;

/// Names for the six action slots, in bar order: reply, repost, like, views,
/// bookmark and share.
pub(crate) const SLOT_NAMES: [&str; ACTION_SLOTS] =
    ["reply", "repost", "like", "views", "bookmark", "share"];

/// The row's own stop in its Tab band: the first slot, ahead of its actions.
///
/// x-web's article is one stop and its six action buttons follow it, so Tab
/// lands on the row (Enter opens the post) and then walks reply, repost,
/// like, views, bookmark and share. The actions take the slots after it.
pub(crate) const ROW_SLOT: isize = 0;

/// The slot of the `slot`th action button, one after the row's own stop.
pub(crate) const fn action_slot(slot: usize) -> isize {
    ROW_SLOT + 1 + slot.cast_signed()
}

/// Stable element id scoped to one post.
///
/// Post ids are unique within a timeline, so scoping the row root's id by the
/// post id makes every child id inside it unique without per-frame index
/// plumbing; children then use plain static names or `("name", ix)` tuples
/// (STYLE.md 5.3).
pub(crate) fn scoped_id(prefix: &str, key: &str) -> ElementId {
    ElementId::Name(format!("{prefix}-{key}").into())
}

/// Whether the palette is the dark theme (x-web ships exactly two themes).
pub(crate) fn is_dark(pal: Pal) -> bool {
    (pal.bg.r + pal.bg.g + pal.bg.b) / 3.0 < 0.5
}

/// The 34px circular overflow (three-dot) button used by rows.
///
/// The click is claimed so the enclosing row does not open. Post rows use
/// `post_overflow_button`, which also opens the post menu; this bare version
/// is for cells that have no post (trend rows, profile headers).
pub(crate) fn overflow_button(id: impl Into<ElementId>, pal: Pal, claim: Claim) -> AnyElement {
    overflow_button_with(id, pal, claim, |_, _, _| {})
}

/// The same ⋯ button for a row that opens its own menu: the click is claimed
/// and `on_click` receives the event, which carries the position a menu needs
/// to anchor at.
pub(crate) fn overflow_button_with(
    id: impl Into<ElementId>,
    pal: Pal,
    claim: Claim,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .size(tokens::size::ACTION_TARGET())
        .rounded_full()
        .cursor_pointer()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        // x-web tints this ⋯ circle with the accent, not the foreground: 10%
        // hovered and 20% held, the pair the engagement pills use.
        .hover(move |style| style.bg(more_hover_fill(pal)))
        .active(move |style| style.bg(more_pressed_fill(pal)))
        .on_click(move |event, window, cx| {
            claim.set();
            on_click(event, window, cx);
        })
        .child(icon_el(Icon::More, pal.fg_secondary, tokens::icon::SM()))
        .into_any_element()
}

/// Whether a key activates a focused row: x-web's links and buttons open on
/// Enter and Space, so one rule serves the trend rows, the story rows and the
/// caret between them.
pub(crate) fn activates(key: &str) -> bool {
    matches!(key, "enter" | "space")
}

/// Ink for a label drawn on an accent fill: the Retry pill, the filter radio's
/// check.
///
/// x-web prints white on its blue accent, and every theme's accent is dark
/// enough for that. A high-contrast scheme can paint its highlight light
/// (yellow, cyan) though, and white would vanish there; a light accent takes
/// the palette's foreground instead, the ink the scheme uses on its own
/// surfaces.
pub(crate) fn on_accent(pal: Pal) -> Rgba {
    ink_on_accent(pal.accent, pal.fg)
}

/// [`on_accent`]'s rule, pure so a test needs no palette.
fn ink_on_accent(accent: Rgba, fg: Rgba) -> Rgba {
    let luma = accent.r * 0.299 + accent.g * 0.587 + accent.b * 0.114;
    if luma > 0.6 {
        fg
    } else {
        tokens::color::ON_ACCENT
    }
}

/// Whether the palette in force is a Windows high-contrast scheme.
///
/// The scheme's mapping gives every surface one colour and every ink another,
/// so the palette itself says so: no theme repeats its page colour on a
/// secondary surface or its text on a secondary ink.
pub(crate) fn high_contrast(pal: Pal) -> bool {
    pal.fg == pal.fg_secondary && pal.bg == pal.bg_secondary
}

/// The ⋯ circle's hover fill: x-web tints its icon buttons with the accent
/// at 10% (`--x-blue-500` at 0.10, the same wash as the engagement pills),
/// not the 10% foreground wash tabs and the search gear take.
pub(crate) fn more_hover_fill(pal: Pal) -> Rgba {
    tokens::with_alpha(pal.accent, tokens::alpha::WASH)
}

/// The `XRS_TREND_MORE_STATE=hover|pressed` screenshot aid: a run has no
/// pointer, so the circle's states are otherwise unreachable.
fn forced_more_state() -> Option<row_state::RowState> {
    match crate::dev_aid::value("XRS_TREND_MORE_STATE")?.trim() {
        "hover" => Some(row_state::RowState::Hover),
        "pressed" => Some(row_state::RowState::Pressed),
        _ => None,
    }
}

/// The ⋯ circle while held: the accent at 20%, one step above its 10% hover —
/// the pair x-web's engagement pills paint (`alpha::PRESSED_WASH`).
fn more_pressed_fill(pal: Pal) -> Rgba {
    tokens::with_alpha(pal.accent, tokens::alpha::PRESSED_WASH)
}

/// The ⋯ button of an Explore trend row: x-web draws it as the glyph itself,
/// 18.8x20, flush with the row's 16px right padding and aligned to the row's
/// first line (live DOM at 1280: 846.8..865.6 at y 297..317).
pub(crate) fn trend_more_button(
    id: impl Into<ElementId>,
    pal: Pal,
    claim: Claim,
    focus: &FocusHandle,
    window: &Window,
    on_click: impl Fn(Option<Bounds<Pixels>>, Point<Pixels>, &mut Window, &mut App) + 'static,
) -> AnyElement {
    // The menu hangs from the button's own box, not from the point clicked, so
    // the box is recorded when the button is prepainted and handed to the
    // click. The wrapper adds no layout: it shrink-wraps the button.
    let recorded: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::new(Cell::new(None));
    let recorder = Rc::clone(&recorded);
    let click_recorded = Rc::clone(&recorded);
    let key_recorded = Rc::clone(&recorded);
    let wash = more_hover_fill(pal);
    let held = more_pressed_fill(pal);
    let click = Rc::new(on_click);
    let click_event = Rc::clone(&click);
    let click_key = Rc::clone(&click);
    let claim_event = claim.clone();
    let claim_key = claim;
    let on_click = track_focus_ring(
        div()
            .id(id)
            .w(tokens::size::TREND_MORE_WIDTH())
            .h(tokens::size::TREND_MORE_HEIGHT())
            .flex_shrink_0()
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .hover(move |style| style.bg(wash))
            .active(move |style| style.bg(held))
            .when_some(forced_more_state(), move |el, state| {
                el.bg(match state {
                    row_state::RowState::Hover => wash,
                    row_state::RowState::Pressed => held,
                })
            })
            .on_click(move |event, window, cx| {
                claim_event.set();
                click_event(click_recorded.get(), event.position(), window, cx);
            })
            // The button is its own tab stop and opens the menu on Enter or
            // Space, claiming the key so the row beneath does not also open.
            .on_key_down(move |event, window, cx| {
                if activates(&event.keystroke.key) {
                    claim_key.set();
                    let bounds = key_recorded.get();
                    click_key(
                        bounds,
                        bounds.map_or(point(Pixels::ZERO, Pixels::ZERO), |bounds| {
                            bounds.origin
                        }),
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                }
            })
            .child(icon_el(Icon::More, pal.fg_secondary, tokens::icon::SM())),
        Some(focus),
        window,
        pal,
    );
    div()
        .on_children_prepainted(move |children, _, _| {
            if let Some(bounds) = children.first() {
                recorder.set(Some(*bounds));
            }
        })
        .child(on_click)
        .into_any_element()
}

/// The `XRS_POST_MORE_STATE=hover|pressed` screenshot aid: a run has no
/// pointer, so the post ⋯ circle's two washes are otherwise unreachable.
fn forced_post_more_state() -> Option<row_state::RowState> {
    match crate::dev_aid::value("XRS_POST_MORE_STATE")?.trim() {
        "hover" => Some(row_state::RowState::Hover),
        "pressed" => Some(row_state::RowState::Pressed),
        _ => None,
    }
}

/// The ⋯ button of a post row: opens the post menu at the click point.
///
/// The click is claimed so the enclosing row does not open the post, and the
/// menu itself lives in the shell's floating layer (see `shell::post_menu`).
pub(crate) fn post_overflow_button(ctx: &PostCtx, post: &Post) -> AnyElement {
    let claim = ctx.claim.clone();
    let target = PostMenuTarget::new(&post.id, &post.author.screen_name, &post.text)
        .with_author(post.author.clone())
        .with_feedback(post.feedback.clone())
        .with_edit(post)
        .with_engagement(post.reposted, post.bookmarked);
    div()
        .id("more")
        .size(tokens::size::ACTION_TARGET())
        .rounded_full()
        .cursor_pointer()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        // x-web tints an icon button with the accent at 10% (the trend ⋯
        // probe, and the same rule its composer's carets follow), not the
        // 10% foreground wash.
        .hover(move |style| style.bg(more_hover_fill(ctx.pal)))
        // Held, the same accent deepens to 20% (`alpha::PRESSED_WASH`).
        .active(move |style| style.bg(more_pressed_fill(ctx.pal)))
        // Screenshot aid: `XRS_POST_MORE_STATE=hover|pressed` pins a wash for
        // a capture (the trend ⋯ keeps its own aid).
        .when_some(forced_post_more_state(), move |el, state| {
            el.bg(match state {
                row_state::RowState::Hover => more_hover_fill(ctx.pal),
                row_state::RowState::Pressed => more_pressed_fill(ctx.pal),
            })
        })
        .on_click(move |event, _, cx| {
            claim.set();
            crate::shell::post_menu::open(target.clone(), event.position(), cx);
        })
        .child(icon_el(
            Icon::More,
            ctx.pal.fg_secondary,
            tokens::icon::SM(),
        ))
        .into_any_element()
}

/// x-web's search-pill leading row: the magnifier, then the text slot, placed
/// by the ink offsets its two search fields render (explore.png: 8px to the
/// glyph and 28px to the placeholder; home.png's discovery column: 16 and 41).
/// The pill's border and our magnifier asset's one-pixel leading bearing move
/// the icon box left, and the placeholder's three-pixel bearing moves the text
/// left, so both inks land where x-web's do.
pub fn search_pill_leading(
    icon_color: Rgba,
    inset: Pixels,
    text_inset: Pixels,
    text: AnyElement,
) -> AnyElement {
    let padding = inset - tokens::search_pill::BOX_BEARING();
    let gap = (text_inset
        - padding
        - tokens::search_pill::ICON()
        - tokens::search_pill::TEXT_BEARING()
        - tokens::search_pill::BORDER())
    .max(Pixels::ZERO);
    div()
        .flex()
        .items_center()
        .w_full()
        .pl(padding)
        .child(icon_el(
            Icon::Search,
            icon_color,
            tokens::search_pill::ICON(),
        ))
        .child(div().ml(gap).flex_1().min_w_0().child(text))
        .into_any_element()
}

/// x-web's clear-search button: a 22px square holding the 20px filled circle
/// cross, the circle in the pill's foreground with the page colour knocked
/// out, its right edge 14px from the pill's. x-web shows it in a focused
/// field that has text (live 1280 probe of both the Explore header and the
/// discovery column).
pub fn search_clear_button(
    id: impl Into<ElementId>,
    pal: Pal,
    on_click: ClickHandler,
) -> AnyElement {
    div()
        .id(id)
        .size(tokens::search_pill::CLEAR_BOX())
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_click(move |_, window, app| on_click(window, app))
        .child(
            div()
                .size(tokens::size::SEARCH_CLEAR())
                .rounded(tokens::radius::PILL())
                .bg(pal.fg)
                .flex()
                .items_center()
                .justify_center()
                .child(icon_el(Icon::Close, pal.bg, tokens::icon::CLEAR_GLYPH())),
        )
        .into_any_element()
}

/// x-web's focus-visible ring: a 2px accent outline drawn just outside the
/// control, so focusing never shifts the layout. Callers put the element in a
/// relative container (see `track_focus_ring`).
pub fn focus_outline(pal: Pal) -> AnyElement {
    focus_outline_shaped(pal, tokens::radius::PILL())
}

/// The focus ring with the element's own corner: pills for buttons, a square
/// box for full-width rows (the Explore list's j/k selection).
pub fn focus_outline_shaped(pal: Pal, radius: Pixels) -> AnyElement {
    div()
        .absolute()
        .top(-tokens::shadow::RING_SPREAD())
        .left(-tokens::shadow::RING_SPREAD())
        .right(-tokens::shadow::RING_SPREAD())
        .bottom(-tokens::shadow::RING_SPREAD())
        .rounded(radius)
        .border_2()
        .border_color(tokens::ring_color(pal.fg))
        .into_any_element()
}

/// Makes the element a focus target for the handle and paints the focus
/// outline while it holds focus and the last focus change came from the
/// keyboard (x-web's `:focus-visible`; see `ui::focus_visible`).
pub fn track_focus_ring<T>(element: T, handle: Option<&FocusHandle>, window: &Window, pal: Pal) -> T
where
    T: Styled + ParentElement + InteractiveElement,
{
    let focused = handle.is_some_and(|handle| handle.is_focused(window))
        && crate::ui::focus_visible::ring_paints();
    let mut element = element.relative();
    if let Some(handle) = handle {
        element = element.track_focus(handle);
    }
    if focused {
        element = element.child(focus_outline(pal));
    }
    element
}
/// The tab strip's ring: 2px inside the tab, square corners, so the label
/// and the underline keep their place (measured on x.com's Home tabs). The
/// ring is the element's own inset shadow, so the underline paints over it.
/// The rail and the buttons keep the outside pill ring.
pub fn track_focus_ring_inset<T>(
    element: T,
    handle: Option<&FocusHandle>,
    window: &Window,
    pal: Pal,
) -> T
where
    T: Styled + ParentElement + InteractiveElement,
{
    let focused = handle.is_some_and(|handle| handle.is_focused(window))
        && crate::ui::focus_visible::ring_paints();
    let mut element = element.relative();
    if let Some(handle) = handle {
        element = element.track_focus(handle);
    }
    if focused {
        element = element.shadow(tokens::shadow::inset_focus_ring(tokens::ring_color(pal.fg)));
    }
    element
}

/// A tab stop in the window's keyboard order.
pub fn tab_stop(cx: &App, index: isize) -> FocusHandle {
    cx.focus_handle().tab_stop(true).tab_index(index)
}

/// Whether the key is Tab (Shift+Tab reports the same key).
///
/// Whatever holds focus may consume it: x-web mounts its popovers, menus and
/// dialogs with a focus trap (`withFocusTrapView`), and this client's post
/// menu traps it too, so Tab never walks the page behind them.
pub fn traps_tab(key: &str) -> bool {
    key == "tab"
}

/// Whether a key stays inside an open menu (see `traps_tab`).
pub fn menu_traps(key: &str) -> bool {
    traps_tab(key)
}

/// The row an open menu's arrows land on.
///
/// Up and Down step one row without wrapping, Home and End jump to the ends,
/// and any other key leaves the highlight where it was. From nothing, Down
/// starts at the top and Up at the bottom, the way a menu opens either way.
/// One rule for every dropdown (the profile's tab filters and the ⋯ menu).
pub fn menu_step(current: Option<usize>, len: usize, key: &str) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let last = len - 1;
    let here = current.map(|row| row.min(last));
    match key {
        "down" => Some(here.map_or(0, |row| (row + 1).min(last))),
        "up" => Some(here.map_or(last, |row| row.saturating_sub(1))),
        "home" => Some(0),
        "end" => Some(last),
        _ => current,
    }
}

/// Full-width hairline divider (timeline style).
pub fn divider(pal: Pal) -> AnyElement {
    div()
        .h(tokens::size::HAIRLINE())
        .w_full()
        .bg(pal.divider)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_and_space_activate_a_focused_row() {
        assert!(activates("enter"));
        assert!(activates("space"));
        assert!(!activates("tab"));
        assert!(!activates("j"));
    }

    #[test]
    fn a_light_accent_takes_the_foreground_ink() {
        let fg = Rgba {
            r: 0.06,
            g: 0.08,
            b: 0.10,
            a: 1.0,
        };
        // X's blue accent keeps its white label in every theme.
        for pal in [Pal::light(), Pal::dark(), Pal::dim()] {
            assert_eq!(ink_on_accent(pal.accent, fg), tokens::color::ON_ACCENT);
        }
        // A high-contrast scheme's light highlight takes the scheme's text.
        let yellow = Rgba {
            r: 1.0,
            g: 1.0,
            b: 0.0,
            a: 1.0,
        };
        let cyan = Rgba {
            r: 0.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        assert_eq!(ink_on_accent(yellow, fg), fg);
        assert_eq!(ink_on_accent(cyan, fg), fg);
    }

    #[test]
    fn only_a_high_contrast_palette_repeats_its_inks() {
        for pal in [Pal::light(), Pal::dark(), Pal::dim()] {
            assert!(!high_contrast(pal));
        }
        // The scheme's four colours: white window, black text, #0078D4
        // highlight and white highlight text.
        assert!(high_contrast(crate::ui::theme::high_contrast_pal(
            crate::ui::theme::scheme_colours(u32::MAX, 0, 13_924_352, u32::MAX)
        )));
    }

    #[test]
    fn a_menu_traps_tab_but_not_the_other_keys() {
        // Tab and Shift+Tab are the menu's; arrows, Enter and Escape are read
        // by the menu's own handler, and everything else is not the menu's.
        assert!(traps_tab("tab"));
        assert!(menu_traps("tab"));
        for other in ["escape", "enter", "space", "up", "down", "home", "end", "a"] {
            assert!(!traps_tab(other), "{other} is not a Tab");
            assert!(!menu_traps(other), "{other} is not a Tab");
        }
    }

    #[test]
    fn the_trend_carets_circle_is_the_accent_wash() {
        // The ⋯ circle is the accent at 10%, not the 10% foreground wash the
        // gear and tabs paint; all three themes share the one accent.
        for pal in [Pal::light(), Pal::dark(), Pal::dim()] {
            assert_eq!(
                more_hover_fill(pal),
                tokens::with_alpha(pal.accent, tokens::alpha::WASH)
            );
            assert_ne!(more_hover_fill(pal), pal.hover);
            assert_eq!(more_hover_fill(pal).a, tokens::alpha::WASH);
            assert_eq!(
                more_pressed_fill(pal),
                tokens::with_alpha(pal.accent, tokens::alpha::PRESSED_WASH)
            );
            assert_eq!(more_pressed_fill(pal).a, tokens::alpha::PRESSED_WASH);
        }
    }

    #[test]
    fn the_overflow_circles_paint_the_accent_pair() {
        // x-web's 34px ⋯ circle (profile headers, notifications, post rows)
        // hovers with the accent at 10% and holds it at 20%. Composited over
        // the page that is 232,245,253 / 210,235,252 in Light, 3,15,24 /
        // 6,31,48 on Lights-out and 22,44,63 / 23,57,82 on Dim; a channel
        // rounding to .5 is one off in the browser's byte blend.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the blend rounds a 0-255 channel back to a byte"
        )]
        fn over(fill: Rgba, page: Rgba) -> [u8; 3] {
            let mix = |t: f32, b: f32| ((t * fill.a + b * (1.0 - fill.a)) * 255.0).round() as u8;
            [
                mix(fill.r, page.r),
                mix(fill.g, page.g),
                mix(fill.b, page.b),
            ]
        }
        for (pal, hovered, held) in [
            (Pal::light(), [232u8, 245, 253], [210u8, 235, 252]),
            (Pal::dark(), [3u8, 15, 24], [6u8, 31, 48]),
            (Pal::dim(), [22u8, 44, 63], [23u8, 57, 82]),
        ] {
            for (fill, expected) in [
                (more_hover_fill(pal), hovered),
                (more_pressed_fill(pal), held),
            ] {
                let got = over(fill, pal.bg);
                for (channel, want) in got.iter().zip(expected) {
                    assert!(
                        (i16::from(*channel) - i16::from(want)).abs() <= 1,
                        "{got:?} vs x-web {expected:?}"
                    );
                }
            }
        }
        // The shared button and the post row both take that pair.
        let light = Pal::light();
        assert_eq!(more_hover_fill(light).a, tokens::alpha::WASH);
        assert_eq!(more_pressed_fill(light).a, tokens::alpha::PRESSED_WASH);
    }

    #[test]
    fn a_fresh_click_opens_the_row() {
        assert!(!Claim::new().take(), "nothing claimed the click");
    }

    #[test]
    fn an_inner_target_suppresses_the_row_once() {
        let claim = Claim::new();
        claim.set();
        assert!(claim.is_set());
        assert!(claim.take(), "the row sees an already handled click");
        assert!(!claim.take(), "the claim must reset for the next click");
    }

    #[test]
    fn cloned_claims_share_one_token() {
        let row = Claim::new();
        let inner = row.clone();
        inner.set();
        assert!(row.take(), "a clone claims the same click");
    }
    fn post(id: &str, text: &str) -> Post {
        Post {
            id: String::from(id),
            text: String::from(text),
            ..Post::default()
        }
    }

    #[test]
    fn a_warm_post_reuses_its_static_strings() {
        let post = post("1800000000000000009", "hello");
        let first = statics(&post);
        // A warm lookup moves the same Rc: nothing is cloned or formatted.
        assert!(Rc::ptr_eq(&first, &statics(&post)));
        assert_eq!(first.element_id.as_ref(), "post-1800000000000000009");
        assert_eq!(
            first.focus_keys[0].as_ref(),
            "post-1800000000000000009-reply"
        );
        assert_eq!(
            first.focus_keys[ACTION_SLOTS - 1].as_ref(),
            "post-1800000000000000009-share"
        );
        assert_eq!(first.text.as_ref(), "hello");
    }

    #[test]
    fn only_a_miss_builds_the_static_strings() {
        let post = post("1800000000000000010", "warm");
        std::hint::black_box(statics(&post));
        STATIC_BUILDS.with(|count| count.set(0));
        std::hint::black_box(statics(&post));
        assert_eq!(
            STATIC_BUILDS.with(Cell::get),
            0,
            "a warm row formats nothing"
        );
    }
}
