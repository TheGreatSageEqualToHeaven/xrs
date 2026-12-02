//! x-web's "Embed post" sheet: the blockquote markup a blog or CMS pastes in.
//!
//! The markup is a pure function of the post's handle, id and text, so the
//! sheet and its copy button share one builder; the card is the shell's usual
//! scrim plus a 600px panel, and the Copy pill writes to the clipboard.

use crate::data::Media;
use crate::shell::post_menu::MenuTarget;
use crate::shell::toast;
use crate::ui::components::avatar::{avatar, verified_badge};
use crate::ui::components::format::{absolute_time, compact_count};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle, radius, size, space, type_scale, weight};
use gpui::{
    AnyElement, App, Context, Entity, Global, IntoElement, ObjectFit, Render, Styled, Window, div,
    img, prelude::*,
};

/// The embed markup x-web copies for one post.
///
/// x-web's blockquote keeps the post text, the author's handle and a dated
/// link back to the post, then loads Twitter's widget script; the date is left
/// to the widget when the caller has none.
pub fn embed_markup(handle: &str, id: &str, text: &str) -> String {
    let url = format!("https://x.com/{handle}/status/{id}?ref_src=twsrc%5Etfw");
    format!(
        "<blockquote class=\"twitter-tweet\"><p lang=\"en\" dir=\"ltr\">{text}</p>&mdash; @{handle} <a href=\"{url}\">Post</a></blockquote> <script async src=\"https://platform.twitter.com/widgets.js\" charset=\"utf-8\"></script>"
    )
}

/// One open embed sheet.
struct Open {
    target: MenuTarget,
    markup: String,
}

/// The floating embed sheet; installed once by the shell.
pub struct EmbedSheet {
    open: Option<Open>,
}

impl EmbedSheet {
    /// A closed sheet.
    pub fn new() -> Self {
        Self { open: None }
    }
}

impl Default for EmbedSheet {
    fn default() -> Self {
        Self::new()
    }
}

/// Global handle to the sheet, installed by the shell.
pub struct EmbedSheetHandle(pub Entity<EmbedSheet>);

impl Global for EmbedSheetHandle {}

/// Opens the sheet for one post.
pub fn open(target: MenuTarget, cx: &mut App) {
    let Some(sheet) = cx
        .try_global::<EmbedSheetHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    let markup = embed_markup(&target.screen_name, &target.post_id, &target.text);
    sheet.update(cx, |sheet, cx| {
        sheet.open = Some(Open { target, markup });
        cx.notify();
    });
}

impl Render for EmbedSheet {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(open) = self.open.as_ref() else {
            return div().into_any_element();
        };
        let pal = theme::pal(cx);
        let close = cx.listener(|this: &mut EmbedSheet, _, _, cx| {
            this.open = None;
            cx.notify();
        });
        let target = open.target.clone();
        let copy_markup = open.markup.clone();
        div()
            .id("embed-scrim")
            .absolute()
            .inset_0()
            .bg(pal.modal_scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id("embed-sheet")
                    .w(size::MODAL())
                    .rounded(radius::MODAL())
                    .bg(pal.bg)
                    .border_1()
                    .border_color(pal.border)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(sheet_header(pal, close))
                    .child(
                        div()
                            .px(space::LG())
                            .pt(space::LG())
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .with_text(type_scale::BODY())
                                    .text_color(pal.fg_secondary)
                                    .child(
                                        "Preview how this post looks when embedded on another website.",
                                    ),
                            )
                            .child(div().mt(space::LG()).child(embed_preview(&target, pal))),
                    )
                    .child(
                        div()
                            .px(space::LG())
                            .py(space::LG())
                            .flex()
                            .flex_col()
                            .gap(space::MD())
                            .child(copy_code_button(copy_markup, pal))
                            .child(legal_line(pal, cx)),
                    ),
            )
            .into_any_element()
    }
}

/// The sheet's title bar: x-web's close control, the heading and the settings
/// gear (inert here; x-web's changes the embedded widget's theme).
fn sheet_header(
    pal: Pal,
    close: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .h(size::HEADER())
        .px(space::LG())
        .flex()
        .items_center()
        .child(
            div()
                .id("embed-close")
                .size(size::ACTION_TARGET())
                .mr(space::XL())
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .hover(move |style| style.bg(pal.hover))
                .child(icon_el(Icon::Close, pal.fg, size::COMPOSE_TOOL_GLYPH()))
                .on_click(close),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .with_text(type_scale::TITLE())
                .font_weight(weight::BOLD)
                .text_color(pal.fg)
                .child("Embed this post"),
        )
        .child(
            div()
                .id("embed-settings")
                .size(size::ACTION_TARGET())
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .hover(move |style| style.bg(pal.hover))
                .child(icon_el(Icon::Settings, pal.fg, size::ACTION_ICON())),
        )
        .into_any_element()
}

/// The preview card: our rendering of the embedded post, which x-web serves
/// from platform.twitter.com inside an iframe (so its geometry is approximate;
/// the copy and the pieces shown are x-web's).
#[expect(
    clippy::too_many_lines,
    reason = "the preview is one card: header, text, stamp, media and footer"
)]
fn embed_preview(target: &MenuTarget, pal: Pal) -> AnyElement {
    let author = &target.author;
    let handle = if author.screen_name.is_empty() {
        target.screen_name.clone()
    } else {
        author.screen_name.clone()
    };
    let mut card = div()
        .id("embed-preview")
        .w_full()
        .rounded(radius::MODAL())
        .border_1()
        .border_color(pal.border)
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .px(space::LG())
                .pt(space::MD())
                .flex()
                .items_start()
                .gap(space::SM())
                .child(avatar(author, tokens::avatar::MD(), pal))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(space::XXS())
                                .min_w_0()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .with_text(type_scale::BODY())
                                        .font_weight(weight::BOLD)
                                        .text_color(pal.fg)
                                        .child(crate::ui::text::display(&author.name)),
                                )
                                .when_some(verified_badge(author, pal), ParentElement::child),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(space::XXS())
                                .min_w_0()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .with_text(type_scale::BODY())
                                        .text_color(pal.fg_secondary)
                                        .child(format!("@{handle}")),
                                )
                                .child(
                                    div()
                                        .with_text(type_scale::BODY())
                                        .text_color(pal.fg_secondary)
                                        .child("\u{00b7}"),
                                )
                                .child(
                                    div()
                                        .with_text(type_scale::BODY())
                                        .font_weight(weight::BOLD)
                                        .text_color(pal.accent)
                                        .child("Follow"),
                                ),
                        ),
                ),
        )
        .child(
            div()
                .px(space::LG())
                .pt(space::XS())
                .with_text(type_scale::FOCAL())
                .text_color(pal.fg)
                .child(target.text.clone()),
        )
        .child(
            div()
                .px(space::LG())
                .pt(space::MD())
                .py(space::MD())
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .with_text(type_scale::BODY())
                        .text_color(pal.fg_secondary)
                        .child(absolute_time(&target.created_at)),
                )
                .child(icon_el(Icon::Info, pal.fg_secondary, tokens::icon::SM())),
        );
    if let Some(media) = target.media.first() {
        card = card.child(embed_media(media, pal));
    }
    card.child(
        div()
            .border_t_1()
            .border_color(pal.divider)
            .px(space::LG())
            .py(space::SM())
            .flex()
            .items_center()
            .gap(space::XL())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::XS())
                    .child(icon_el(Icon::LikeFilled, pal.accent, tokens::icon::SM()))
                    .child(
                        div()
                            .with_text(type_scale::CAPTION())
                            .text_color(pal.fg)
                            .font_weight(weight::BOLD)
                            .child(compact_count(target.likes)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::XS())
                    .child(icon_el(Icon::Reply, pal.accent, tokens::icon::SM()))
                    .child(
                        div()
                            .with_text(type_scale::CAPTION())
                            .text_color(pal.accent)
                            .child("Reply"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::XS())
                    .child(icon_el(Icon::Link, pal.fg_secondary, tokens::icon::SM()))
                    .child(
                        div()
                            .with_text(type_scale::CAPTION())
                            .text_color(pal.fg_secondary)
                            .child("Copy link to post"),
                    ),
            ),
    )
    .into_any_element()
}

/// The preview's picture: the post's first photo at its own aspect, capped to
/// the quote-media height.
fn embed_media(media: &Media, pal: Pal) -> AnyElement {
    let url = media
        .preview_url
        .as_deref()
        .unwrap_or(&media.url)
        .to_owned();
    let Some(url) = crate::data::models::image_url_allowed(&url) else {
        return div().into_any_element();
    };
    let ratio = if media.width > 0 && media.height > 0 {
        media.width as f32 / media.height as f32
    } else {
        16.0 / 9.0
    };
    div()
        .px(space::LG())
        .pb(space::MD())
        .child(
            div()
                .w_full()
                .max_h(size::QUOTE_MEDIA_MAX())
                .aspect_ratio(ratio)
                .rounded(radius::SM())
                .overflow_hidden()
                .bg(pal.bg_tertiary)
                .child(
                    img(String::from(url))
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                ),
        )
        .into_any_element()
}

/// x-web's black, full-width "Copy code" pill (44px tall).
fn copy_code_button(markup: String, pal: Pal) -> AnyElement {
    div()
        .id("embed-copy")
        .h(size::EMBED_COPY())
        .w_full()
        .rounded(radius::PILL())
        .bg(pal.fg)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |style| style.opacity(0.9))
        .child(
            div()
                .with_text(type_scale::BODY())
                .font_weight(weight::BOLD)
                .text_color(pal.bg)
                .child("Copy code"),
        )
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(markup.clone()));
            toast::show(cx);
        })
        .into_any_element()
}

/// The developer-terms sentence under the button, with x-web's two links.
fn legal_line(pal: Pal, cx: &mut App) -> AnyElement {
    let _ = cx;
    let link = |id: &'static str, label: &'static str, url: &'static str, pal: Pal| {
        div()
            .id(id)
            .cursor_pointer()
            .hover(Styled::underline)
            .with_text(type_scale::CAPTION())
            .text_color(pal.accent)
            .child(label)
            .on_click(move |_, _, cx| crate::shell::open_external_url(cx, url))
    };
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(space::XS())
        .child(
            div()
                .with_text(type_scale::CAPTION())
                .text_color(pal.fg_secondary)
                .child("By embedding X content in your website or app, you are agreeing to the"),
        )
        .child(link(
            "embed-terms",
            "Developer Agreement",
            "https://developer.x.com/en/developer-terms/agreement",
            pal,
        ))
        .child(
            div()
                .with_text(type_scale::CAPTION())
                .text_color(pal.fg_secondary)
                .child("and"),
        )
        .child(link(
            "embed-policy",
            "Developer Policy",
            "https://developer.x.com/en/developer-terms/policy",
            pal,
        ))
        .child(
            div()
                .with_text(type_scale::CAPTION())
                .text_color(pal.fg_secondary)
                .child("."),
        )
        .into_any_element()
}
