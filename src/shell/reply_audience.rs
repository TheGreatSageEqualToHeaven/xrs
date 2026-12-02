//! x-web's "Who can reply?" sheet, opened from a post's ⋯ menu.
//!
//! The four audience rows are the ones X's composer offers. Choosing one
//! sends x-web's `ConversationControlChange` (or `ConversationControlDelete`
//! for Everyone) through the service and closes the sheet.

use crate::data::ReplyAudience;
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle, radius, type_scale, weight};
use gpui::{
    AnyElement, App, Context, Entity, Global, IntoElement, Render, Window, div, prelude::*,
};

/// The open sheet, remembering which audience the row was drawn with.
struct Open {
    post_id: String,
    selected: usize,
}

/// The floating audience sheet; installed once by the shell.
pub struct ReplyAudienceSheet {
    open: Option<Open>,
}

impl ReplyAudienceSheet {
    /// A closed sheet.
    pub fn new() -> Self {
        Self { open: None }
    }
}

impl Default for ReplyAudienceSheet {
    fn default() -> Self {
        Self::new()
    }
}

/// Global handle to the sheet, installed by the shell.
pub struct ReplyAudienceSheetHandle(pub Entity<ReplyAudienceSheet>);

impl Global for ReplyAudienceSheetHandle {}

/// Opens the audience sheet for one post.
pub fn open(post_id: &str, cx: &mut App) {
    let Some(sheet) = cx
        .try_global::<ReplyAudienceSheetHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    sheet.update(cx, |sheet, cx| {
        sheet.open = Some(Open {
            post_id: post_id.to_owned(),
            selected: 0,
        });
        cx.notify();
    });
}

impl Render for ReplyAudienceSheet {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(open) = self.open.as_ref() else {
            return div().into_any_element();
        };
        let pal = theme::pal(cx);
        let selected = open.selected;
        let post_id = open.post_id.clone();
        let close = cx.listener(|this: &mut ReplyAudienceSheet, _, _, cx| {
            this.open = None;
            cx.notify();
        });
        let mut card = div()
            .id("reply-audience")
            .w(tokens::size::MODAL_SMALL())
            .rounded(radius::MODAL())
            .bg(pal.bg)
            .border_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(header(pal, close))
            .child(
                div()
                    .px(tokens::space::LG())
                    .pb(tokens::space::SM())
                    .with_text(type_scale::CAPTION())
                    .text_color(pal.fg_secondary)
                    .child("Who can reply?"),
            );
        for (index, audience) in ReplyAudience::ALL.iter().copied().enumerate() {
            card = card.child(audience_row(
                index,
                audience,
                index == selected,
                &post_id,
                pal,
                cx,
            ));
        }
        div()
            .id("reply-audience-scrim")
            .absolute()
            .inset_0()
            .bg(pal.modal_scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(card)
            .into_any_element()
    }
}

/// The sheet's title bar.
fn header(
    pal: Pal,
    close: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .h(tokens::size::HEADER())
        .px(tokens::space::LG())
        .flex()
        .items_center()
        .gap(tokens::space::MD())
        .child(
            div()
                .id("reply-audience-close")
                .size(tokens::size::ACTION_TARGET())
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .hover(move |style| style.bg(pal.hover))
                .child(crate::ui::icons::icon_el(
                    crate::ui::icons::Icon::Close,
                    pal.fg,
                    tokens::size::COMPOSE_TOOL_GLYPH(),
                ))
                .on_click(close),
        )
        .child(
            div()
                .with_text(type_scale::BODY())
                .font_weight(weight::BOLD)
                .text_color(pal.fg)
                .child("Change who can reply"),
        )
        .into_any_element()
}

/// One audience choice: label, the sentence under it, and a radio dot.
fn audience_row(
    index: usize,
    audience: ReplyAudience,
    selected: bool,
    post_id: &str,
    pal: Pal,
    cx: &mut Context<'_, ReplyAudienceSheet>,
) -> AnyElement {
    let post_id = post_id.to_owned();
    div()
        .id(("reply-audience-option", index))
        .w_full()
        .px(tokens::space::LG())
        .py(tokens::space::MD())
        .flex()
        .items_center()
        .gap(tokens::space::MD())
        .cursor_pointer()
        .hover(move |style| style.bg(pal.hover))
        .on_click(cx.listener(move |this: &mut ReplyAudienceSheet, _, _, cx| {
            this.open = None;
            crate::service::set_reply_audience(&post_id, audience, cx);
            cx.notify();
        }))
        .child(div().w(tokens::space::MD()).flex().justify_center().child(
            crate::ui::icons::icon_el(
                if selected {
                    crate::ui::icons::Icon::Check
                } else {
                    crate::ui::icons::Icon::Close
                },
                if selected {
                    pal.accent
                } else {
                    pal.fg_secondary
                },
                tokens::icon::CONTEXT(),
            ),
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .with_text(type_scale::BODY())
                        .font_weight(weight::BOLD)
                        .text_color(pal.fg)
                        .child(audience.label()),
                )
                .child(
                    div()
                        .with_text(type_scale::CAPTION())
                        .text_color(pal.fg_secondary)
                        .child(audience.description()),
                ),
        )
        .into_any_element()
}
