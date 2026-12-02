//! X-style compose sheet and its reusable input slot.
//!
//! Geometry follows the x-web modal measured at 1:1: a 600px sheet with a
//! 16px radius, a 56px header carrying the close button and the Drafts link,
//! the viewer's avatar beside x-web's 20px editor type, the "Everyone can
//! reply" audience chip, then a divider and the 40px-pitch media toolbar with
//! the Post pill at its right.

use crate::{
    data::{Post, User, post_length::MAX_POST_CHARS},
    ui::{
        components::avatar::avatar,
        icons::{Icon, icon_el},
        input::TextInput,
        theme::Pal,
        tokens::{self, WithTextStyle, radius, space, type_scale, weight},
    },
};
use gpui::{
    AnyElement, App, Entity, IntoElement, MouseButton, ParentElement, Path, PathBuilder, Pixels,
    Point, Styled, Window, canvas, div, point,
    prelude::{FluentBuilder, InteractiveElement, StatefulInteractiveElement, StyledImage},
    px,
};
use std::rc::Rc;

/// Lines of the parent post the reply sheet's preview shows before clamping.
const PARENT_LINES: usize = 5;
/// How many toolbar actions the sheet carries, in Tab order after the input.
pub const TOOL_COUNT: usize = TOOLS.len();

/// The route determines capabilities before a reply or quote parent loads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ComposeKind {
    #[default]
    Post,
    Reply,
    Quote,
    Edit,
}

/// The shared modal toolbar's stable, semantic actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tool {
    Media,
    Gif,
    Grok,
    Poll,
    Emoji,
    Schedule,
    Location,
    Disclosure,
}

const TOOLS: [Tool; 8] = [
    Tool::Media,
    Tool::Gif,
    Tool::Grok,
    Tool::Poll,
    Tool::Emoji,
    Tool::Schedule,
    Tool::Location,
    Tool::Disclosure,
];

impl Tool {
    fn icon(self) -> Icon {
        match self {
            Self::Media => Icon::Photo,
            Self::Gif => Icon::Gif,
            Self::Grok => Icon::Grok,
            Self::Poll => Icon::Poll,
            Self::Emoji => Icon::Emoji,
            Self::Schedule => Icon::Schedule,
            Self::Location => Icon::Location,
            Self::Disclosure => Icon::Flag,
        }
    }
}

impl ComposeKind {
    /// The disabled poll glyph stays visible in quotes and edits, as in x-web.
    pub(crate) fn allows(self, tool: Tool) -> bool {
        !matches!(
            (self, tool),
            (Self::Quote | Self::Edit, Tool::Poll)
                | (
                    Self::Edit,
                    Tool::Location | Tool::Schedule | Tool::Disclosure
                )
        )
    }

    /// The primary pill does not change while the parent loads.
    pub(crate) const fn submit_label(self) -> &'static str {
        match self {
            Self::Reply => "Reply",
            Self::Post | Self::Quote => "Post",
            Self::Edit => "Update",
        }
    }
}

/// The sheet's Tab stops: the editor, the eight toolbar actions, then Post.
///
/// They sit above the page's other bands (the timeline rows start at 1000) and
/// below the shell chrome, and the walk wraps at both ends so Tab never slips
/// to the page behind the sheet.
pub const INPUT_STOP: isize = 300;
pub const TOOL_STOP_BASE: isize = INPUT_STOP + 1;
pub const POST_STOP: isize = TOOL_STOP_BASE + TOOL_COUNT.cast_signed();
/// The highest stop the sheet owns, for the bands that must start above it.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the profile and collection bands read it from their own tests"
    )
)]
pub const LAST_STOP: isize = POST_STOP;

/// The sheet's enabled Tab stops in toolbar order (disabled glyphs stay visible).
fn sheet_stops(kind: ComposeKind) -> Vec<isize> {
    std::iter::once(INPUT_STOP)
        .chain(TOOLS.into_iter().enumerate().filter_map(|(ix, tool)| {
            kind.allows(tool)
                .then_some(TOOL_STOP_BASE + ix.cast_signed())
        }))
        .chain(std::iter::once(POST_STOP))
        .collect()
}

/// The next stop from `current`, wrapping at both ends. A focus that is not one
/// of the sheet's stops (the sheet just opened, or the page behind it) enters
/// at the first stop going forward and the last going back.
pub fn next_stop(kind: ComposeKind, current: isize, forward: bool, poll_choices: usize) -> isize {
    let mut stops = sheet_stops(kind);
    if poll_choices > 0 {
        stops.splice(1..1, super::poll_editor::field_stops(poll_choices));
    }
    next_in(&stops, current, forward)
}

fn next_in(stops: &[isize], current: isize, forward: bool) -> isize {
    let here = stops.iter().position(|stop| *stop == current);
    match (here, forward) {
        (Some(ix), true) => stops[(ix + 1) % stops.len()],
        (Some(ix), false) => stops[(ix + stops.len() - 1) % stops.len()],
        (None, true) => stops[0],
        (None, false) => stops[stops.len() - 1],
    }
}
/// Placeholder slot retained for embedding a future compose editor.
#[expect(
    dead_code,
    reason = "preserves the documented compose input insertion point"
)]
pub fn compose_input_slot() -> AnyElement {
    div()
        .flex_1()
        .child("What is happening?!")
        .into_any_element()
}

/// A sheet control's handler: the header's close button, the submit pill and
/// the Reply sheet's `X` all run the same code, whether the pointer clicked
/// them or Enter picked the focused pill.
pub type SheetHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// A composer toolbar action: its index in the row, and where it was clicked,
/// so a picker can open against its own button.
pub type ToolHandler = Rc<dyn Fn(Tool, Point<Pixels>, &mut Window, &mut App)>;

/// What the sheet's surroundings add to the shared composer.
///
/// The four sheets (new post, reply, quote, edit) share this overlay, and the
/// attachments each of them can carry differ: `body` is the panel under the
/// editor, `enabled` describes whether the draft can be sent, `submit` is the pill's word ("Post", "Reply",
/// "Update") and `tool` receives the toolbar's clicks.
#[derive(Default)]
pub struct SheetExtra {
    pub body: Option<AnyElement>,
    pub poll_choices: usize,
    pub enabled: bool,
    pub threading: bool,
    pub scroll: Option<gpui::ScrollHandle>,
    pub kind: ComposeKind,
    pub tool: Option<ToolHandler>,
    /// The header's Drafts link: x-web opens its Unsent posts page.
    pub drafts: Option<SheetHandler>,
}

/// What the composer's two media buttons open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaPick {
    /// The photo button: photos, or one mp4.
    Media,
    /// The GIF button: one animated GIF.
    Gif,
}

/// The shell's picker for a media button.
pub type MediaPicker = Rc<dyn Fn(MediaPick, &mut Window, &mut App)>;

/// Builds the centered compose modal around its persistent input entity.
#[expect(
    clippy::too_many_arguments,
    reason = "the sheet needs its input, viewer, palette, budget, two handlers and its tab stops"
)]
pub fn overlay(
    input: Entity<TextInput>,
    user: &User,
    reply_parent: Option<&Post>,
    quote_parent: Option<&Post>,
    pal: Pal,
    used: usize,
    extra: SheetExtra,
    focus: &[gpui::FocusHandle],
    post_focus: &gpui::FocusHandle,
    window: &Window,
    close: impl Fn(&mut Window, &mut App) + 'static,
    post: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let close: SheetHandler = Rc::new(close);
    let post: SheetHandler = Rc::new(post);
    // x-web's composer is a 600px card on desktop and the whole screen on a
    // phone, where the Post pill moves into the header and the close button
    // becomes a back arrow.
    let narrow = window.viewport_size().width < tokens::size::MODAL();
    let available = window.viewport_size().height - tokens::size::TITLEBAR();
    let max_height = if narrow {
        available
    } else {
        available - space::XL() * 2.0
    };
    let editor = modal_body(
        input,
        user,
        quote_parent,
        pal,
        EditorLayout {
            min_height: composer_editor_height(max_height, extra.poll_choices, extra.threading),
            show_audience: extra.kind != ComposeKind::Reply && reply_parent.is_none(),
            threading: extra.threading,
        },
        extra.body,
    );
    let submit = if extra.threading {
        "Post all"
    } else {
        extra.kind.submit_label()
    };
    let header_post = narrow.then(|| {
        let post = Rc::clone(&post);
        post_button(pal, extra.enabled, submit, post_focus, window, post).into_any_element()
    });
    let toolbar_post = (!narrow).then(|| Rc::clone(&post));
    let mut layer = div()
        .absolute()
        .inset_0()
        // x-web veils the page with the palette's own modal scrim (light:
        // 0xb4b4b680 over white = the rgb(217,217,218) measured in
        // compose.png), not a generic black scrim. The narrow sheet covers the
        // page completely, so its own background is the veil.
        .bg(if narrow { pal.bg } else { pal.modal_scrim })
        .flex()
        // x-web anchors the sheet near the top of the window (44px down) rather
        // than centring it; the app's 32px titlebar sits above this layer.
        .items_start()
        .justify_center();
    if !narrow {
        // The app's titlebar sits above this layer, so the sheet's own 12px
        // offset becomes 20 to land 44px below the window's top like x-web.
        layer = layer.pt(space::XL());
    }
    let mut sheet = div()
        .id("compose-sheet")
        .on_drop(super::compose_media::input::drop_paths)
        .bg(pal.bg)
        .max_h(max_height)
        .overflow_hidden()
        .flex()
        .flex_col();
    sheet = if narrow {
        sheet.w_full().h_full()
    } else {
        sheet.w(tokens::size::MODAL()).rounded(radius::MODAL())
    };
    layer.child(
        sheet
            .child(modal_header(pal, close, narrow, header_post, extra.drafts))
            .child(scroll_body(editor, reply_parent, pal, extra.scroll))
            .child(
                div()
                    .h(tokens::size::HAIRLINE())
                    .flex_shrink_0()
                    .w_full()
                    .bg(pal.divider),
            )
            .when(!narrow || !extra.threading, |sheet| {
                sheet.child(toolbar(
                    pal,
                    used,
                    extra.enabled,
                    focus,
                    post_focus,
                    window,
                    submit,
                    toolbar_post,
                    extra.tool,
                    extra.kind,
                ))
            }),
    )
}

fn scroll_body(
    editor: impl IntoElement,
    reply_parent: Option<&Post>,
    pal: Pal,
    scroll: Option<gpui::ScrollHandle>,
) -> impl IntoElement {
    div()
        .id("compose-body-scroll")
        .when_some(scroll, |el, scroll| el.track_scroll(&scroll))
        .min_h_0()
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .flex_col()
                .when_some(reply_parent, |el, parent| {
                    el.child(reply_context(parent, pal))
                })
                .child(editor),
        )
}

fn composer_editor_height(sheet_height: Pixels, poll_choices: usize, threading: bool) -> Pixels {
    if threading {
        return type_scale::TITLE().line_height;
    }
    let default = tokens::size::COMPOSE_BODY();
    if poll_choices == 0 {
        return default;
    }
    let fixed = tokens::size::HEADER()
        + tokens::size::COMPOSE_TOOLBAR()
        + tokens::size::HAIRLINE()
        + space::LG()
        + space::XL()
        - space::XXS()
        + space::SM()
        + space::XXS()
        + tokens::icon::CONTEXT()
        + super::poll_editor::card_height(poll_choices);
    // Give up empty editor space before making the poll body scroll.
    (sheet_height - fixed).clamp(type_scale::TITLE().line_height, default)
}

fn modal_header(
    pal: Pal,
    close: SheetHandler,
    narrow: bool,
    header_post: Option<AnyElement>,
    drafts: Option<SheetHandler>,
) -> impl IntoElement {
    div()
        .h(tokens::size::HEADER())
        .flex_shrink_0()
        .px(space::LG())
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .id("compose-close")
                .size(tokens::size::ACTION_TARGET())
                .ml(-tokens::size::OPTICAL_PULL())
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |style| style.bg(pal.hover))
                .child(icon_el(
                    if narrow { Icon::ArrowLeft } else { Icon::Close },
                    pal.fg,
                    tokens::size::COMPOSE_TOOL_GLYPH(),
                ))
                .on_click(move |_, window, cx| close(window, cx)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(space::MD())
                .child({
                    let link = div()
                        .id("compose-drafts")
                        .h(tokens::size::BUTTON())
                        .px(space::LG())
                        .rounded_full()
                        .flex()
                        .items_center()
                        .with_text(type_scale::BODY())
                        .font_weight(weight::BOLD)
                        .text_color(pal.accent)
                        .child("Drafts");
                    // x-web's Drafts link opens the Unsent posts page; xrs
                    // opens the sheet that lists them.
                    match drafts {
                        Some(drafts) => link
                            .cursor_pointer()
                            .hover(move |style| style.bg(pal.hover))
                            .on_click(move |_, window, cx| drafts(window, cx)),
                        None => link,
                    }
                })
                .when_some(header_post, ParentElement::child),
        )
}

/// The parent post x-web shows above the reply editor.
///
/// The reference modal (`x.com/compose/post?in_reply_to=…`) puts the parent in
/// the composer's own gutter: its 40px avatar with a 2px rail running down to
/// the viewer's avatar, the mini author line, the text and the parent's quoted
/// card, then "Replying to @handle" in the accent colour. Nothing about the
/// parent is editable, and none of it opens the post: the modal is the target.
fn reply_context(parent: &Post, pal: Pal) -> AnyElement {
    let rail = div()
        .mt(space::XS())
        .w(tokens::size::THREAD_LINE())
        .flex_1()
        .bg(pal.border);
    div()
        .flex()
        .flex_col()
        .px(space::LG())
        .pt(space::LG())
        .child(
            div()
                .flex()
                // x-web puts the parent's text column 8px after its 40px avatar.
                .gap(space::SM())
                .child(
                    div()
                        .w(tokens::avatar::MD())
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(avatar(&parent.author, tokens::avatar::MD(), pal))
                        .child(rail),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(author_line(parent, pal))
                        .when(!parent.text.is_empty(), |el| {
                            el.child(
                                div()
                                    .mt(space::XS())
                                    .with_text(type_scale::BODY())
                                    .text_color(pal.fg)
                                    // The reference modal shows at most five
                                    // lines of the parent (reply-modal-*), then
                                    // an ellipsis.
                                    .line_clamp(PARENT_LINES)
                                    .child(parent.text.clone()),
                            )
                        })
                        .when_some(parent.quoted.as_deref(), |el, quoted| {
                            el.child(quote_preview(quoted, pal))
                        })
                        // The sheet's "Replying to" line belongs to the parent
                        // block: x-web runs the rail past it, down to the
                        // composer's avatar.
                        .child(
                            div()
                                // x-web leaves 16px between the parent text and
                                // the "Replying to" line.
                                .mt(space::LG())
                                .pb(space::MD())
                                .with_text(type_scale::BODY())
                                .text_color(pal.accent)
                                .child(format!("Replying to @{}", parent.author.screen_name)),
                        ),
                ),
        )
        .into_any_element()
}

/// The parent's author line: name, badges, handle and the relative time.
fn author_line(post: &Post, pal: Pal) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(space::XS())
        .min_w_0()
        .overflow_hidden()
        .child(
            div()
                .min_w_0()
                .truncate()
                .with_text(type_scale::BODY())
                .font_weight(weight::BOLD)
                .child(crate::ui::text::display(&post.author.name)),
        )
        .when_some(
            crate::ui::components::avatar::verified_badge(&post.author, pal),
            ParentElement::child,
        )
        .when_some(
            crate::ui::components::avatar::affiliate_badge(&post.author, pal),
            ParentElement::child,
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .with_text(type_scale::BODY())
                .text_color(pal.fg_secondary)
                .child(format!(
                    "@{} \u{00b7} {}",
                    post.author.screen_name,
                    crate::ui::components::format::relative_now(&post.created_at),
                )),
        )
        .into_any_element()
}

/// The quote composer's card under the editor: the quoted post's author, text
/// and poster inside x-web's 12px bordered card. Unlike the timeline's card it
/// is not a link: the sheet is already editing the quote.
fn composer_quote_card(quoted: &Post, pal: Pal) -> AnyElement {
    div()
        .id("compose-quote")
        .mt(space::MD())
        .rounded(radius::QUOTE_CARD())
        .border_1()
        .border_color(pal.border)
        .overflow_hidden()
        .child(
            div()
                .px(space::MD())
                .py(space::SM())
                .flex()
                .flex_col()
                .gap(space::XS())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space::XS())
                        .child(avatar(&quoted.author, tokens::avatar::SM(), pal))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .with_text(type_scale::CAPTION())
                                .font_weight(weight::BOLD)
                                .child(crate::ui::text::display(&quoted.author.name)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .with_text(type_scale::CAPTION())
                                .text_color(pal.fg_secondary)
                                .child(format!(
                                    "@{}",
                                    crate::ui::text::sanitize(&quoted.author.screen_name)
                                )),
                        ),
                )
                .when(!quoted.text.is_empty(), |el| {
                    el.child(
                        div()
                            .with_text(type_scale::BODY())
                            .text_color(pal.fg)
                            .line_clamp(4)
                            .child(quoted.text.clone()),
                    )
                }),
        )
        .when_some(
            quoted.media.first().and_then(|media| {
                media
                    .preview_url
                    .clone()
                    .or_else(|| Some(media.url.clone()))
                    .filter(|url| crate::data::models::image_url_allowed(url).is_some())
            }),
            |el, url| {
                el.child(
                    div()
                        .id("compose-quote-media")
                        .w_full()
                        .h(tokens::size::QUOTE_MEDIA_HEIGHT())
                        .overflow_hidden()
                        .child(
                            gpui::img(url)
                                .w_full()
                                .h_full()
                                .object_fit(gpui::ObjectFit::Cover),
                        ),
                )
            },
        )
        .into_any_element()
}

/// The compact quoted card inside the parent preview.
fn quote_preview(quoted: &Post, pal: Pal) -> AnyElement {
    div()
        .mt(space::SM())
        .w_full()
        .min_w_0()
        .rounded(radius::QUOTE_CARD())
        .border_1()
        .border_color(pal.border)
        .p(space::MD())
        .flex()
        .flex_col()
        .gap(space::XS())
        .child(
            div()
                .flex()
                .items_center()
                .gap(space::XS())
                .child(avatar(&quoted.author, tokens::avatar::QUOTE(), pal))
                .child(author_line(quoted, pal)),
        )
        .when(!quoted.text.is_empty(), |el| {
            el.child(
                div()
                    .with_text(type_scale::BODY())
                    .text_color(pal.fg)
                    .child(quoted.text.clone()),
            )
        })
        .into_any_element()
}

/// Avatar, editor and the audience chip, inside the sheet's 16px padding.
struct EditorLayout {
    min_height: Pixels,
    show_audience: bool,
    threading: bool,
}

fn modal_body(
    input: Entity<TextInput>,
    user: &User,
    quote_parent: Option<&Post>,
    pal: Pal,
    layout: EditorLayout,
    attachment: Option<AnyElement>,
) -> impl IntoElement {
    div()
        .px(space::LG())
        .pt(space::LG())
        // The audience row's extra 2px above is taken out here so the 600px
        // sheet keeps x-web's 180px body and its divider stays put.
        .pb(space::XL() - space::XXS())
        .flex()
        .items_start()
        // The reference puts the editor's text 9px after the avatar (the
        // glyph's own bearing covers the rest).
        .gap(space::SM() + space::XXS())
        .child(avatar(user, tokens::avatar::MD(), pal))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                // x-web's editor glyphs start 6px into the box (compose.png:
                // the placeholder's ink is at 122 where the body starts at
                // 114); the matching negative margin keeps the sheet's height.
                .child(
                    div()
                        .min_h(layout.min_height + tokens::size::COMPOSE_EDITOR_INSET())
                        .pt(tokens::size::COMPOSE_EDITOR_INSET())
                        .when(!layout.threading, |el| el.mb(-tokens::size::COMPOSE_EDITOR_INSET()))
                        .child(input),
                )
                .when_some(attachment, ParentElement::child)
                .when_some(quote_parent, |el, quoted| {
                    el.child(composer_quote_card(quoted, pal))
                })
                .when(layout.show_audience, |el| {
                    el.child(
                        div()
                            .mt(space::SM() + space::XXS())
                            .flex()
                            .items_center()
                            .gap(space::XS())
                            .child(audience_globe(pal))
                            .child(
                                div()
                                    .with_text(type_scale::CAPTION())
                                    .font_weight(weight::BOLD)
                                    .text_color(pal.accent)
                                    .child("Everyone can reply"),
                            ),
                    )
                }),
        )
}

/// The audience chip's globe.
///
/// The asset draws its circle across 20 of the 24 viewBox units, so a 16px
/// render shows a 13px circle; x-web prints a 16px one. Drawing the icon at
/// 19px inside the 16px slot lands the circle on the reference without
/// touching the shared asset or the row's metrics.
fn audience_globe(pal: Pal) -> impl IntoElement {
    div()
        .size(tokens::icon::CONTEXT())
        .flex()
        .items_center()
        .justify_center()
        .child(icon_el(
            Icon::Globe,
            pal.accent,
            tokens::icon::GLOBE_OPTICAL(),
        ))
}

/// The media toolbar: seven composer actions on a 40px pitch, the character
/// ring once the composer is in use, and the Post pill.
///
/// The actions are presentational until the media, poll, emoji, scheduling and
/// location flows land, so they carry no click target.
#[expect(
    clippy::too_many_arguments,
    reason = "the toolbar needs its palette, budget, stops, window, label and handlers"
)]
fn toolbar(
    pal: Pal,
    used_chars: usize,
    enabled: bool,
    focus: &[gpui::FocusHandle],
    post_focus: &gpui::FocusHandle,
    window: &Window,
    submit: &'static str,
    post: Option<SheetHandler>,
    tool: Option<ToolHandler>,
    kind: ComposeKind,
) -> impl IntoElement {
    let mut row = div()
        .h(tokens::size::COMPOSE_TOOLBAR())
        .flex_shrink_0()
        // x-web's first glyph starts 18px from the sheet's edge (compose.png:
        // ink at 358 in a sheet opening at 340), 2px left of a flat 12px inset.
        .pl(space::MD() - space::XXS())
        .pr(space::MD())
        .flex()
        .items_center()
        .w_full();
    for (ix, option) in TOOLS.into_iter().enumerate() {
        let enabled = kind.allows(option) && tool.is_some();
        row = row.child(tool_button(
            ix,
            option,
            pal,
            focus.get(ix).filter(|_| enabled),
            window,
            tool.clone().filter(|_| enabled),
        ));
    }
    row = row.child(div().flex_1());
    if let Some(post) = post {
        row = row.child(
            div()
                .flex()
                .items_center()
                .gap(space::MD())
                .mr(space::XS())
                .when(used_chars > 0, |el| {
                    el.child(progress_ring(
                        used_chars as f32 / MAX_POST_CHARS as f32,
                        pal,
                    ))
                })
                .child(post_button(pal, enabled, submit, post_focus, window, post)),
        );
    }
    row
}

/// One composer toolbar action: a 34px square holding a 20px glyph.
fn tool_button(
    ix: usize,
    option: Tool,
    pal: Pal,
    focus: Option<&gpui::FocusHandle>,
    window: &Window,
    tool: Option<ToolHandler>,
) -> impl IntoElement {
    crate::ui::components::track_focus_ring(
        div()
            .id(("compose-tool", ix))
            .size(tokens::size::COMPOSE_TOOL_TARGET())
            .mr(space::XS() + space::XXS())
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            // A press on a tool clears the ring before focus moves.
            .on_mouse_down(MouseButton::Left, |_, _, _| {
                crate::ui::focus_visible::note_pointer();
            })
            .when_some(tool, |el, tool| {
                el.cursor_pointer().on_click(move |event: &gpui::ClickEvent, window, cx| {
                    tool(option, event.position(), window, cx);
                })
            })
            .child(icon_el(
                option.icon(),
                if focus.is_some() { pal.fg_secondary } else { pal.fg_secondary.opacity(0.5) },
                tokens::size::COMPOSE_TOOL_GLYPH(),
            )),
        focus,
        window,
        pal,
    )
}

/// The composer's primary pill ("Post" or "Reply"), from the shared helper.
///
fn post_button(
    pal: Pal,
    enabled: bool,
    label: &'static str,
    focus: &gpui::FocusHandle,
    window: &Window,
    post: SheetHandler,
) -> impl IntoElement {
    let state = crate::ui::components::button::composer_pill_state(
        enabled,
        crate::ui::components::button::forced_pill_state(),
    );
    let press = Rc::clone(&post);
    let keyed = Rc::clone(&post);
    let pill = div()
        .id("compose-submit")
        .h(tokens::size::BUTTON())
        .px(space::LG())
        .min_w(tokens::size::COMPOSE_POST())
        .rounded(radius::PILL())
        .bg(state.fill(pal))
        .flex()
        .items_center()
        .justify_center()
        .when(enabled, Styled::cursor_pointer)
        .when(enabled, |el| {
            el.hover(move |style| {
                style.bg(crate::ui::components::button::ComposerPill::Hover.fill(pal))
            })
        })
        .with_text(type_scale::BODY())
        .font_weight(weight::BOLD)
        .text_color(state.label(pal))
        .on_click(move |_, window, cx| press(window, cx))
        // The pill is a Tab stop, so Enter and Space submit it like a click.
        .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
            if crate::ui::components::activates(event.keystroke.key.as_str()) {
                keyed(window, cx);
                cx.stop_propagation();
            }
        })
        .child(label);
    crate::ui::components::track_focus_ring(pill, Some(focus), window, pal)
}

/// The character ring beside the Post button: a track plus the used
/// fraction, red once the composer is over budget.
fn progress_ring(fraction: f32, pal: Pal) -> impl IntoElement {
    let color = if fraction > 1.0 {
        pal.destructive
    } else {
        pal.accent
    };
    let track = tokens::with_alpha(pal.fg, tokens::alpha::WASH);
    canvas(
        |bounds, _window, _cx| bounds,
        move |bounds, _, window, _cx| {
            let radius =
                (bounds.size.width.min(bounds.size.height) - tokens::size::PROGRESS_STROKE()) / 2.0;
            if let Ok(path) = arc(bounds.center(), radius, 1.0) {
                window.paint_path(path, track);
            }
            if let Ok(path) = arc(bounds.center(), radius, fraction.clamp(0.0, 1.0)) {
                window.paint_path(path, color);
            }
        },
    )
    .size(tokens::size::PROGRESS_RING())
}

/// Tab inside the open compose sheet: walks the editor, the eight toolbar
/// actions and Post, wrapping at both ends so focus never slips to the page
/// behind the sheet. Returns whether the sheet took the key.
pub fn focus_step(forward: bool, cx: &mut App) -> bool {
    let Some(shell) = cx
        .try_global::<crate::shell::ShellHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if !shell.read(cx).show_compose {
        return false;
    }
    super::with_compose_window(cx, move |window, cx| {
        shell.update(cx, |this, cx| this.compose_focus_step(forward, window, cx));
    });
    true
}

/// Escape on the compose sheet: with text in the editor it asks before
/// discarding, otherwise it closes and hands focus back to the rail Post pill
/// (or the phone's compose button) that opened it.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(shell) = cx
        .try_global::<crate::shell::ShellHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if !shell.read(cx).show_compose {
        return false;
    }
    let escape = super::compose_keys::intent(
        &crate::ui::input::InputEvent::Escape,
        shell.read(cx).compose_has_changes(cx),
        super::compose_keys::Surface::Sheet,
    );
    if escape == Some(super::compose_keys::Intent::AskDiscard) {
        let discard = {
            let shell = shell.clone();
            move |cx: &mut App| {
                let shell = shell.clone();
                super::with_compose_window(cx, move |window, cx| {
                    shell.update(cx, |this, cx| this.discard_compose(window, cx));
                });
            }
        };
        if shell.read(cx).can_save_compose_draft(cx) {
            super::confirm::ask_save_post(
                move |cx| {
                    let shell = shell.clone();
                    super::with_compose_window(cx, move |window, cx| {
                        shell.update(cx, |this, cx| this.save_compose_draft(window, cx));
                    });
                },
                discard,
                cx,
            );
        } else {
            super::confirm::ask(
                super::compose_thread::thread_discard_title(shell.read(cx).thread.rows.len())
                    .unwrap_or("Discard post?"),
                Some("You have unsaved changes. Do you want to discard them?"),
                "Discard",
                true,
                discard,
                cx,
            );
        }
    } else {
        super::with_compose_window(cx, move |window, cx| {
            shell.update(cx, |this, cx| this.close_compose(window, cx));
        });
    }
    true
}

/// One stroked arc of the progress ring, clockwise from twelve o'clock.
fn arc(center: Point<Pixels>, radius: Pixels, fraction: f32) -> anyhow::Result<Path> {
    let mut builder = PathBuilder::stroke(tokens::size::PROGRESS_STROKE());
    let start = point(center.x, center.y - radius);
    builder.move_to(start);
    // A single SVG arc cannot close a full circle, so the sweep is capped just
    // below one turn and a full ring is drawn from two halves.
    let fraction = fraction.clamp(0.0, 1.0);
    if fraction >= 1.0 {
        let bottom = point(center.x, center.y + radius);
        builder.arc_to(point(radius, radius), px(0.0), false, true, bottom);
        builder.arc_to(point(radius, radius), px(0.0), false, true, start);
    } else if fraction > 0.0 {
        let angle = std::f32::consts::TAU * fraction - std::f32::consts::FRAC_PI_2;
        let end = point(
            center.x + radius * angle.cos(),
            center.y + radius * angle.sin(),
        );
        builder.arc_to(point(radius, radius), px(0.0), fraction > 0.5, true, end);
    }
    builder
        .build()
        .map_err(|error| anyhow::anyhow!("progress ring path: {error}"))
}

#[cfg(test)]
mod tests {
    use super::{
        ComposeKind, INPUT_STOP, LAST_STOP, POST_STOP, TOOL_COUNT, TOOL_STOP_BASE, Tool, next_stop,
        sheet_stops,
    };

    #[test]
    fn the_three_sheets_share_the_walk_and_differ_in_the_label() {
        // A reply sheet, a new post and a quote are the same overlay: one stop
        // list, and only the submit pill's word changes.
        assert_eq!(ComposeKind::Reply.submit_label(), "Reply");
        assert_eq!(ComposeKind::Post.submit_label(), "Post");
        assert_eq!(sheet_stops(ComposeKind::Post).len(), TOOL_COUNT + 2);
    }

    #[test]
    fn modal_composers_share_media_and_emoji_but_quotes_disable_the_poll() {
        for kind in [ComposeKind::Post, ComposeKind::Reply, ComposeKind::Quote] {
            for tool in [Tool::Media, Tool::Gif, Tool::Emoji] {
                assert!(kind.allows(tool), "{kind:?} offers {tool:?}");
            }
        }
        assert!(ComposeKind::Post.allows(Tool::Poll));
        assert!(ComposeKind::Reply.allows(Tool::Poll));
        assert!(!ComposeKind::Quote.allows(Tool::Poll));
        assert_eq!(ComposeKind::Quote.submit_label(), "Post");
        assert_eq!(
            next_stop(ComposeKind::Quote, TOOL_STOP_BASE + 2, true, 0),
            TOOL_STOP_BASE + 4
        );
    }

    #[test]
    fn tab_reaches_only_visible_poll_fields_before_the_tools() {
        let stops: Vec<_> = crate::shell::poll_editor::field_stops(2).collect();
        let mut current = INPUT_STOP;
        for stop in &stops {
            assert_eq!(next_stop(ComposeKind::Post, current, true, 2), *stop);
            assert_eq!(next_stop(ComposeKind::Post, *stop, false, 2), current);
            current = *stop;
        }
        assert_eq!(
            next_stop(ComposeKind::Post, current, true, 2),
            TOOL_STOP_BASE
        );
        let all: Vec<_> = crate::shell::poll_editor::field_stops(4).collect();
        assert_eq!(next_stop(ComposeKind::Post, all[1], true, 4), all[2]);
    }

    #[test]
    fn tab_walks_the_editor_the_tools_and_post() {
        let stops = sheet_stops(ComposeKind::Post);
        // The editor, the eight toolbar actions and Post, in that order.
        assert_eq!(stops.len(), TOOL_COUNT + 2);
        assert_eq!(stops[0], INPUT_STOP);
        assert_eq!(stops[TOOL_COUNT + 1], POST_STOP);
        assert_eq!(LAST_STOP, POST_STOP);
        // Forward from the editor enters the first tool, one per press...
        assert_eq!(
            next_stop(ComposeKind::Post, INPUT_STOP, true, 0),
            TOOL_STOP_BASE
        );
        for ix in 0..TOOL_COUNT - 1 {
            assert_eq!(
                next_stop(
                    ComposeKind::Post,
                    TOOL_STOP_BASE + ix.cast_signed(),
                    true,
                    0
                ),
                TOOL_STOP_BASE + ix.cast_signed() + 1
            );
        }
        // ...the last tool lands on Post, and Post wraps back to the editor.
        assert_eq!(
            next_stop(ComposeKind::Post, POST_STOP - 1, true, 0),
            POST_STOP
        );
        assert_eq!(next_stop(ComposeKind::Post, POST_STOP, true, 0), INPUT_STOP);
        // Backwards is the same order reversed, wrapping at the editor.
        assert_eq!(
            next_stop(ComposeKind::Post, INPUT_STOP, false, 0),
            POST_STOP
        );
        assert_eq!(
            next_stop(ComposeKind::Post, TOOL_STOP_BASE, false, 0),
            INPUT_STOP
        );
        assert_eq!(
            next_stop(ComposeKind::Post, POST_STOP, false, 0),
            POST_STOP - 1
        );
        // A stop from outside the sheet (the page behind it) enters at an end.
        assert_eq!(next_stop(ComposeKind::Post, 1000, true, 0), INPUT_STOP);
        assert_eq!(next_stop(ComposeKind::Post, 1000, false, 0), POST_STOP);
    }
}
