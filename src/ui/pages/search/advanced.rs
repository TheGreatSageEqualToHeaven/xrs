//! The advanced search form and the dialog it opens in.

use std::rc::Rc;

use gpui::{AnyElement, App, Context, Entity, Window, deferred, div, prelude::*, relative};

use crate::ui::components::ClickHandler;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::input::TextInput;
use crate::ui::pages::common;
use crate::ui::pages::search_filters::AdvancedSearch;
use crate::ui::theme::Pal;
use crate::ui::tokens::{
    self, WithTextStyle, breakpoint, icon as icon_size, radius, size, space, type_scale, weight,
};

use super::SearchPage;

/// The advanced form's Tab stops, in x-web's reading order: the text fields
/// in the form's own order, the language select, the Search pill and the
/// close button.
///
/// The sheet overlays the search page, so its band sits above the page's own
/// stops (the tab strip on 600, the rows from 1000); opening the sheet never
/// renumbers the page behind it.
pub(super) const STOP_FIRST_FIELD: isize = 700;
/// How many text fields the form has (the language select is not one).
pub(super) const FIELD_COUNT: usize = 13;
pub(super) const STOP_LANGUAGE: isize = STOP_FIRST_FIELD + FIELD_COUNT.cast_signed();
pub(super) const STOP_SEARCH: isize = STOP_LANGUAGE + 1;
pub(super) const STOP_CLOSE: isize = STOP_SEARCH + 1;

/// The stop of the form's `slot`th text field.
pub(super) const fn field_stop(slot: usize) -> isize {
    STOP_FIRST_FIELD + slot.cast_signed()
}

/// The advanced form's stops in walk order (pinned by the tests): the fields, the language select,
/// the Search pill and, last, the button that leaves the form - the dialog's
/// close cross or the 480 page's back arrow, which share the stop.
#[cfg(test)]
pub(super) fn walk() -> [isize; FIELD_COUNT + 3] {
    let mut stops = [0; FIELD_COUNT + 3];
    for (slot, stop) in stops.iter_mut().enumerate() {
        *stop = if slot < FIELD_COUNT {
            field_stop(slot)
        } else {
            STOP_LANGUAGE + (slot - FIELD_COUNT).cast_signed()
        };
    }
    stops
}

/// The advanced search form's text inputs, in x-web's order.
pub(super) struct AdvancedForm {
    pub(super) all: Entity<TextInput>,
    pub(super) exact: Entity<TextInput>,
    pub(super) any: Entity<TextInput>,
    pub(super) none: Entity<TextInput>,
    pub(super) from: Entity<TextInput>,
    pub(super) to: Entity<TextInput>,
    pub(super) mentioning: Entity<TextInput>,
    /// The hashtags field (one or more tags, with or without the `#`).
    pub(super) hashtags: Entity<TextInput>,
    /// x-web's language picker (Any language by default).
    pub(super) language: Entity<LanguagePicker>,
    pub(super) min_replies: Entity<TextInput>,
    pub(super) min_likes: Entity<TextInput>,
    pub(super) min_reposts: Entity<TextInput>,
    pub(super) since: Entity<TextInput>,
    pub(super) until: Entity<TextInput>,
}

impl AdvancedForm {
    /// A blank form.
    pub(super) fn new(cx: &mut Context<'_, SearchPage>) -> Self {
        let language = cx.new(|_| LanguagePicker::new());
        // x-web's advanced fields carry their name inside the outlined box and
        // show no placeholder under it, so the inputs start empty and unpadded.
        // Each takes the sheet's next stop, in the form's own order.
        let mut slot = 0_usize;
        let mut input = |_hint: &str| {
            let index = field_stop(slot);
            slot += 1;
            cx.new(|cx| TextInput::new(cx, "").tab_index(index))
        };
        Self {
            all: input(""),
            exact: input(""),
            any: input(""),
            none: input(""),
            from: input(""),
            to: input(""),
            mentioning: input(""),
            hashtags: input(""),
            language: language.clone(),
            min_replies: input(""),
            min_likes: input(""),
            min_reposts: input(""),
            since: input(""),
            until: input(""),
        }
    }

    /// Every input, for clearing the form in one pass.
    pub(super) fn inputs(&self) -> [&Entity<TextInput>; 13] {
        [
            &self.all,
            &self.exact,
            &self.any,
            &self.none,
            &self.from,
            &self.to,
            &self.mentioning,
            &self.hashtags,
            &self.min_replies,
            &self.min_likes,
            &self.min_reposts,
            &self.since,
            &self.until,
        ]
    }

    /// The form's current text, as the query builder wants it.
    pub(super) fn values(&self, cx: &App) -> AdvancedSearch {
        let text = |input: &Entity<TextInput>| input.read(cx).text().to_owned();
        AdvancedSearch {
            all: text(&self.all),
            exact: text(&self.exact),
            any: text(&self.any),
            none: text(&self.none),
            from: text(&self.from),
            to: text(&self.to),
            mentioning: text(&self.mentioning),
            hashtags: text(&self.hashtags),
            language: self.language.read(cx).code().to_owned(),
            min_replies: text(&self.min_replies),
            min_likes: text(&self.min_likes),
            min_reposts: text(&self.min_reposts),
            since: text(&self.since),
            until: text(&self.until),
        }
    }
}

/// The advanced search dialog: the form over a scrim.
pub(super) fn advanced_modal(
    form: &AdvancedForm,
    p: Pal,
    window: &Window,
    cx: &mut Context<'_, SearchPage>,
) -> AnyElement {
    let weak = cx.weak_entity();
    let scrim: ClickHandler = Rc::new(move |_, cx| {
        if let Some(page) = weak.upgrade() {
            page.update(cx, SearchPage::close_advanced);
        }
    });
    let dismiss = Rc::clone(&scrim);
    let viewport = window.viewport_size();
    // Below X's dialog breakpoint the form is a full page with a back arrow
    // and the Search pill in its header (a 480 desktop-viewport probe shows
    // the page: no dialog, a back button at 8 and 430px fields).
    if viewport.width < breakpoint::SETTINGS_DIALOG {
        return advanced_page(form, p, window, viewport, dismiss, cx);
    }
    // x-web's sheet is 600 wide and centred in the window, so it overflows the
    // search column; an anchored overlay keeps it unclipped and window-centred.
    deferred(
        gpui::anchored()
            .anchor(gpui::Anchor::TopLeft)
            .position(gpui::point(gpui::px(0.0), gpui::px(0.0)))
            .child(
                div()
                    .id("advanced-scrim")
                    .w(viewport.width)
                    .h(viewport.height)
                    .bg(scrim_color(p))
                    .flex()
                    .items_start()
                    .justify_start()
                    .pt(dialog_top())
                    .on_click(move |_, window, app| scrim(window, app))
                    .child(
                        div()
                            .id("advanced-dialog")
                            .ml(gpui::px(dialog_left(f32::from(viewport.width))))
                            // x-web's sheet is 600px even over a 598px column;
                            // the page clamps it slightly on a phone, where the
                            // dialog stays inside the window.
                            .w(size::MODAL())
                            .max_w(relative(0.94))
                            .max_h(gpui::px(
                                f32::from(viewport.height) - f32::from(dialog_top()),
                            ))
                            .flex()
                            .flex_col()
                            .rounded(radius::CARD())
                            .bg(p.bg)
                            .border_1()
                            .border_color(p.border)
                            .overflow_hidden()
                            // The dialog swallows clicks so the scrim does not
                            // close it.
                            .on_click(|_, _, cx| cx.stop_propagation())
                    // Escape anywhere in the sheet closes it, the way x-web's
                    // dialog does; the page's overflow button takes focus back.
                    .on_key_down(cx.listener(|page, event: &gpui::KeyDownEvent, _, cx| {
                        if event.keystroke.key.as_str() == "escape" {
                            page.close_advanced(cx);
                        }
                    }))
                            .child(advanced_title_row(form, p, dismiss, window, cx))
                            .child(advanced_body(form, p, window, cx))
                            .child(advanced_footer(p, cx)),
                    ),
            ),
    )
    .priority(crate::shell::layer::Layer::Sheet.priority())
    .into_any_element()
}

/// The compact form as a full page: x-web's 53px head with the back arrow in
/// the settings slot, the 17/24 title, and the Search pill at the trailing
/// edge over the scrolling fields.
fn advanced_page(
    form: &AdvancedForm,
    p: Pal,
    window: &Window,
    viewport: gpui::Size<gpui::Pixels>,
    on_back: ClickHandler,
    cx: &mut Context<'_, SearchPage>,
) -> AnyElement {
    deferred(
        gpui::anchored()
            .anchor(gpui::Anchor::TopLeft)
            .position(gpui::point(gpui::px(0.0), gpui::px(0.0)))
            .child(
                div()
                    .id("advanced-page")
                    .w(viewport.width)
                    .h(viewport.height)
                    .flex()
                    .flex_col()
                    .bg(p.bg)
                    .text_color(p.fg)
                    .on_key_down(cx.listener(|page, event: &gpui::KeyDownEvent, _, cx| {
                        if event.keystroke.key.as_str() == "escape" {
                            page.close_advanced(cx);
                        }
                    }))
                    .child(advanced_page_head(p, on_back, window, cx))
                    .child(advanced_body(form, p, window, cx))
                    .child(advanced_footer(p, cx)),
            ),
    )
    .priority(crate::shell::layer::Layer::Sheet.priority())
    .into_any_element()
}

/// The page's head: the back glyph in the settings slot, the title, and the
/// Search pill at the right (x-web: back 8..44, title at 72, pill ~80x32 at the
/// 12px inset).
fn advanced_page_head(
    p: Pal,
    on_back: ClickHandler,
    window: &Window,
    cx: &mut Context<'_, SearchPage>,
) -> AnyElement {
    div()
        .id("advanced-page-header")
        .h(size::HEADER())
        .flex_shrink_0()
        .flex()
        .items_center()
        .px(space::LG())
        .child(
            div()
                .w(size::SETTINGS_CLOSE())
                .h_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .child(crate::ui::components::track_focus_ring(
                    {
                        let back = Rc::clone(&on_back);
                        div()
                        .id("advanced-back")
                        .size(size::BUTTON())
                        .ml(-space::SM())
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(radius::PILL())
                        .cursor_pointer()
                        .hover(move |style| style.bg(p.hover))
                        .on_click(move |_, window, cx| on_back(window, cx))
                        // The 480 page ends its walk on the back arrow, the
                        // dialog's close cross: one stop, one meaning.
                        .on_key_down(cx.listener(
                            move |_page, event: &gpui::KeyDownEvent, window, cx| {
                                if matches!(
                                    event.keystroke.key.as_str(),
                                    "enter" | "space" | "escape"
                                ) {
                                    back(window, cx);
                                }
                            },
                        ))
                        .child(icon_el(Icon::ArrowLeft, p.fg, icon_size::SM()))
                    },
                    Some(&crate::ui::focus::handle(
                        cx,
                        "advanced-back-stop",
                        STOP_CLOSE,
                    )),
                    window,
                    p,
                )),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                // The page keeps the dialog's 20/24 title: x-web's 480 head
                // draws "Advanced search" 164 wide, the 20px bold width, not
                // the settings page's 17/24.
                .with_text(type_scale::TITLE())
                .font_weight(weight::BOLD)
                .child("Advanced search"),
        )
        .child(advanced_search_pill(p, window, cx))
        .into_any_element()
}

/// The scrolling fields between the head and the footer, shared by the page
/// and the dialog.
fn advanced_body(
    form: &AdvancedForm,
    p: Pal,
    window: &Window,
    cx: &mut Context<'_, SearchPage>,
) -> AnyElement {
    div()
        .id("advanced-fields")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(space::MD())
        .px(space::LG())
        .py(space::MD())
        .children(advanced_fields(form, p, window, cx))
        .into_any_element()
}

/// The header's "Search" pill, shared by the page and the dialog.
fn advanced_search_pill(p: Pal, window: &Window, cx: &mut Context<'_, SearchPage>) -> AnyElement {
    // The pill is the sheet's stop before the close button: Enter runs the
    // form, Escape closes it.
    let focus = crate::ui::focus::handle(cx, "advanced-search-stop", STOP_SEARCH);
    let pill = div()
        .id("advanced-search")
        .h(size::ADVANCED_ACTION())
        .px(space::LG())
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::PILL())
        .bg(p.fg)
        .hover(move |style| style.opacity(0.9))
        .on_click(cx.listener(|page, _, _, cx| page.submit_advanced(cx)))
        .on_key_down(cx.listener(|page, event: &gpui::KeyDownEvent, _, cx| {
            match event.keystroke.key.as_str() {
                "enter" | "space" => page.submit_advanced(cx),
                "escape" => page.close_advanced(cx),
                _ => {}
            }
        }))
        .child(
            common::text(div(), type_scale::BODY())
                .font_weight(weight::BOLD)
                .text_color(p.bg)
                .child("Search"),
        );
    crate::ui::components::track_focus_ring(pill, Some(&focus), window, p).into_any_element()
}

/// x-web's post-language list, read from the advanced form's own <select>
/// (`any` plus 42 languages, codes and names as served).
pub(super) const LANGUAGES: [(&str, &str); 43] = [
    ("any", "Any language"),
    ("ar", "Arabic"),
    ("ar-x-fm", "Arabic (Feminine)"),
    ("bn", "Bangla"),
    ("bg", "Bulgarian"),
    ("ca", "Catalan"),
    ("hr", "Croatian"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("en", "English"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("de", "German"),
    ("el", "Greek"),
    ("gu", "Gujarati"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hu", "Hungarian"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("kn", "Kannada"),
    ("ko", "Korean"),
    ("mr", "Marathi"),
    ("no", "Norwegian"),
    ("fa", "Persian"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("sr", "Serbian"),
    ("zh-cn", "Simplified Chinese"),
    ("sk", "Slovak"),
    ("es", "Spanish"),
    ("sv", "Swedish"),
    ("ta", "Tamil"),
    ("th", "Thai"),
    ("zh-tw", "Traditional Chinese"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("ur", "Urdu"),
    ("vi", "Vietnamese"),
];

/// The dropdown x-web draws for the Language field.
pub(super) struct LanguagePicker {
    selected: usize,
    open: bool,
}

impl LanguagePicker {
    /// A picker on x-web's default choice (Any language).
    pub(super) fn new() -> Self {
        Self {
            selected: 0,
            open: false,
        }
    }
    /// The chosen language's code (`any` for the default).
    pub(super) fn code(&self) -> &'static str {
        LANGUAGES.get(self.selected).map_or("any", |entry| entry.0)
    }

    /// The chosen language's label.
    pub(super) fn label(&self) -> &'static str {
        LANGUAGES
            .get(self.selected)
            .map_or("Any language", |entry| entry.1)
    }

    /// Picks the option at `index`; out-of-range indexes are ignored.
    pub(super) fn pick(&mut self, index: usize) {
        if index < LANGUAGES.len() {
            self.selected = index;
            self.open = false;
        }
    }

    /// The option index for a language code, for the picker tests.
    #[cfg(test)]
    pub(super) fn index_of(code: &str) -> Option<usize> {
        LANGUAGES.iter().position(|entry| entry.0 == code)
    }
}

/// Where x-web puts the advanced-search sheet: centred in the window, so at
/// 1280 a 600px sheet starts at 340 (x-web measures 328 there because its
/// layout viewport is 12px narrower than the scrollbar-less window) and at
/// 1600 it starts at 500, which matches x-web exactly.
pub(super) fn dialog_x(viewport_width: f32) -> f32 {
    ((viewport_width - f32::from(size::MODAL())) / 2.0).max(0.0)
}

/// Where the sheet's top edge sits: x-web's advanced-search overlay starts
/// 125px below its page top (DOM at 1280: the panel's y is 125), and our
/// window draws x-web's 32px title bar inside the client, so the panel starts
/// 157px down the viewport. x-web's panel is taller than its page and the page
/// scrolls behind it; a GPUI deferred overlay cannot scroll the page, so the
/// sheet keeps its internal scroll and is capped at the window's bottom edge.
pub(super) fn dialog_top() -> gpui::Pixels {
    gpui::px(125.0) + size::TITLEBAR()
}

/// The offset to hand the overlay, given what the anchor adds.
///
/// The deferred overlay's origin sits [`size::OVERLAY_INSET`] inside the
/// window's left edge, so this subtracts it; the dialog then lands exactly at
/// [`dialog_x`] in the client, which is what the captures were measured
/// against.
pub(super) fn dialog_left(viewport_width: f32) -> f32 {
    (dialog_x(viewport_width) - f32::from(size::OVERLAY_INSET())).max(0.0)
}

/// The dialog backdrop: a black scrim on the light theme and x-web's blue-grey
/// one on the dark theme, where black would not read.
fn scrim_color(p: Pal) -> gpui::Rgba {
    if crate::ui::components::is_dark(p) {
        tokens::color::SCRIM_DARK
    } else {
        tokens::color::SCRIM
    }
}

/// The dialog's title row with its close button.
fn advanced_title_row(
    form: &AdvancedForm,
    p: Pal,
    dismiss: ClickHandler,
    window: &Window,
    cx: &mut Context<'_, SearchPage>,
) -> AnyElement {
    let _ = form;
    div()
        .h(size::HEADER())
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(space::MD())
        .px(space::LG())
        // x-web's header: the close cross first, then the title, and the
        // Search pill at the far right. The cross is the sheet's last stop.
        .child(crate::ui::components::track_focus_ring(
            div()
                .id("advanced-close")
                .size(size::ACTION_TARGET())
                .rounded(radius::PILL())
                .flex()
                .items_center()
                .justify_center()
                .hover(move |style| style.bg(p.hover))
                .on_click(move |_, window, app| dismiss(window, app))
                .on_key_down(cx.listener(
                    |page, event: &gpui::KeyDownEvent, _, cx| match event.keystroke.key.as_str() {
                        "enter" | "space" | "escape" => page.close_advanced(cx),
                        _ => {}
                    },
                ))
                .child(icon_el(Icon::Close, p.fg, icon_size::SM())),
            Some(&crate::ui::focus::handle(cx, "advanced-close-stop", STOP_CLOSE)),
            window,
            p,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    common::text(div(), type_scale::TITLE())
                        .font_weight(weight::BOLD)
                        .child("Advanced search"),
                ),
        )
        .child(advanced_search_pill(p, window, cx))
        .into_any_element()
}
/// The dialog's Clear button; Search lives in the header, as on x-web.
fn advanced_footer(p: Pal, cx: &mut Context<'_, SearchPage>) -> AnyElement {
    div()
        .h(size::HEADER())
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_end()
        .px(space::LG())
        .border_t_1()
        .border_color(p.divider)
        .child(
            div()
                .id("advanced-clear")
                .h(size::BUTTON())
                .px(space::LG())
                .flex()
                .items_center()
                .rounded(radius::PILL())
                .border_1()
                .border_color(p.border)
                .with_text(type_scale::SMALL())
                .font_weight(weight::BOLD)
                .hover(move |style| style.bg(p.hover))
                .on_click(cx.listener(|page, _, window, cx| {
                    page.clear_advanced(window, cx);
                }))
                .child("Clear"),
        )
        .into_any_element()
}
#[expect(
    clippy::too_many_lines,
    reason = "one list of every field, in x-web's order"
)]
fn advanced_fields(
    form: &AdvancedForm,
    p: Pal,
    window: &Window,
    cx: &mut Context<'_, SearchPage>,
) -> Vec<AnyElement> {
    vec![
        section(
            "Words",
            vec![
                form_field(
                    "All of these words",
                    "Example: what’s happening · contains both “what’s” and “happening”",
                    form.all.clone(),
                    p,
                    window,
                    cx,
                ),
                form_field(
                    "This exact phrase",
                    "Example: happy hour · contains the exact phrase “happy hour”",
                    form.exact.clone(),
                    p,
                    window,
                    cx,
                ),
                form_field(
                    "Any of these words",
                    "Example: cats dogs · contains either “cats” or “dogs” (or both)",
                    form.any.clone(),
                    p,
                    window,
                    cx,
                ),
                form_field(
                    "None of these words",
                    "Example: cats dogs · does not contain “cats” and does not contain “dogs”",
                    form.none.clone(),
                    p,
                    window,
                    cx,
                ),
                form_field(
                    "These hashtags",
                    "Example: #ThrowbackThursday · contains the hashtag #ThrowbackThursday",
                    form.hashtags.clone(),
                    p,
                    window,
                    cx,
                ),
                language_field(form.language.clone(), p, window, cx),
            ],
            p,
        ),
        section(
            "Accounts",
            vec![
                form_field(
                    "From these accounts",
                    "Example: @X · sent from @X",
                    form.from.clone(),
                    p,
                    window,
                    cx,
                ),
                form_field(
                    "To these accounts",
                    "Example: @X · sent in reply to @X",
                    form.to.clone(),
                    p,
                    window,
                    cx,
                ),
                form_field(
                    "Mentioning these accounts",
                    "Example: @SFBART @Caltrain · mentions @SFBART or mentions @Caltrain",
                    form.mentioning.clone(),
                    p,
                    window,
                    cx,
                ),
            ],
            p,
        ),
        section(
            "Engagement",
            vec![
                form_field(
                    "Minimum replies",
                    "Example: 280 · posts with at least 280 replies",
                    form.min_replies.clone(),
                    p,
                    window,
                    cx,
                ),
                form_field(
                    "Minimum Likes",
                    "Example: 280 · posts with at least 280 Likes",
                    form.min_likes.clone(),
                    p,
                    window,
                    cx,
                ),
                form_field(
                    "Minimum reposts",
                    "Example: 280 · posts with at least 280 reposts",
                    form.min_reposts.clone(),
                    p,
                    window,
                    cx,
                ),
            ],
            p,
        ),
        section(
            "Dates",
            vec![form_row(
                form_field(
                    "Since",
                    "Example: 2026-01-01",
                    form.since.clone(),
                    p,
                    window,
                    cx,
                ),
                form_field(
                    "Until",
                    "Example: 2026-12-31",
                    form.until.clone(),
                    p,
                    window,
                    cx,
                ),
            )],
            p,
        ),
    ]
}

/// One bold section heading over its fields, like x-web's form.
fn section(title: &str, fields: Vec<AnyElement>, _p: Pal) -> AnyElement {
    // x-web spaces a section's fields 24px apart (box tops 102 apart with a
    // 58px box and a 20px example), and puts the heading 24px above the first.
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(space::XXL())
        .child(
            common::text(div(), type_scale::TITLE())
                .font_weight(weight::BOLD)
                .child(title.to_owned()),
        )
        .children(fields)
        .into_any_element()
}

/// The Language field: x-web's picker in the same outlined box as the other
/// fields, with its dropdown hanging under it.
fn language_field(
    picker: Entity<LanguagePicker>,
    p: Pal,
    window: &Window,
    cx: &mut Context<'_, SearchPage>,
) -> AnyElement {
    let open = picker.read(cx).open;
    let label = picker.read(cx).label();
    let focus = crate::ui::focus::handle(cx, "advanced-language-stop", STOP_LANGUAGE);
    // The select is the form's stop after the last field: Tab lands on it,
    // Enter or Space opens its list, and Escape closes the sheet.
    let focused = focus.is_focused(window) && crate::ui::focus_visible::ring_paints();
    div()
        .relative()
        .w_full()
        .flex()
        .flex_col()
        .gap(space::XS())
        .child(
            div()
                .id("advanced-language")
                .h(size::ADVANCED_FIELD())
                .px(space::SM())
                .pt(space::SM())
                .flex()
                .flex_col()
                .rounded(radius::SM())
                .border_1()
                .border_color(p.border)
                .cursor_pointer()
                .track_focus(&focus)
                .hover(move |style| style.bg(p.hover))
                .on_click(cx.listener({
                    let picker = picker.clone();
                    move |page, _, window, cx| {
                        let _ = page;
                        picker.update(cx, |picker, cx| {
                            picker.open = !picker.open;
                            cx.notify();
                        });
                        focus.focus(window, cx);
                    }
                }))
                .on_key_down(cx.listener({
                    let picker = picker.clone();
                    move |page, event: &gpui::KeyDownEvent, _, cx| {
                        match event.keystroke.key.as_str() {
                            "enter" | "space" => picker.update(cx, |picker, cx| {
                                picker.open = !picker.open;
                                cx.notify();
                            }),
                            "escape" => page.close_advanced(cx),
                            _ => {}
                        }
                    }
                }))
                // The same outfit as the text fields: the name at the top and
                // the chosen value on the line under it (x-web's 58px box).
                .child(
                    common::text(div(), type_scale::BODY())
                        .text_color(p.fg_secondary)
                        .child("Language"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            common::text(div(), type_scale::BODY())
                                .text_color(p.fg)
                                .child(label.to_owned()),
                        )
                        .child(icon_el(Icon::ChevronDown, p.fg_secondary, icon_size::SM())),
                ),
        )
        // Chrome's ring in the box's own 4px corner, drawn over the field's
        // edge so focus never shifts the layout.
        .when(focused, |el| {
            el.child(crate::ui::components::focus_outline_shaped(
                p,
                radius::SM(),
            ))
        })
        .when(open, |el| el.child(language_menu(picker, p, cx)))
        .child(
            common::text(div(), type_scale::CAPTION())
                .text_color(p.fg_secondary)
                .child("Example: en · posts written in that language"),
        )
        .into_any_element()
}

/// The picker's option list, drawn under the field.
fn language_menu(
    picker: Entity<LanguagePicker>,
    p: Pal,
    cx: &mut Context<'_, SearchPage>,
) -> AnyElement {
    let rows = LANGUAGES.iter().enumerate().map(|(index, (_, name))| {
        let picker = picker.clone();
        div()
            .id(("advanced-language", index))
            .h(size::MENU_ITEM())
            .w_full()
            .px(space::LG())
            .flex()
            .items_center()
            .with_text(type_scale::BODY())
            .hover(move |style| style.bg(p.hover))
            .on_click(cx.listener(move |_, _, _, cx| {
                picker.update(cx, |picker, cx| {
                    picker.pick(index);
                    cx.notify();
                });
            }))
            .child((*name).to_owned())
            .into_any_element()
    });
    div()
        .id("advanced-language-menu")
        .absolute()
        .top(size::SEARCH() + space::XS())
        .left_0()
        .right_0()
        .max_h(size::MODAL_SMALL())
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .rounded(radius::CARD())
        .border_1()
        .border_color(p.border)
        .bg(p.bg)
        .shadow(vec![
            gpui::BoxShadow::new(
                tokens::shadow::MENU_OFFSET(),
                tokens::shadow::MENU_OFFSET(),
                tokens::shadow::MENU_COLOR.into(),
            )
            .blur_radius(tokens::shadow::MENU_BLUR()),
        ])
        .children(rows)
        .into_any_element()
}

/// One field: the label over an outlined 44px box and the example line under
/// it, which is how x-web labels every input in this form.
fn form_field(
    label: &str,
    example: &str,
    input: Entity<TextInput>,
    p: Pal,
    window: &Window,
    cx: &Context<'_, SearchPage>,
) -> AnyElement {
    // x-web's box is 58 tall with the field's name inside at the top (8px in)
    // and the input line under it; the example line sits below the box.
    //
    // Focused, the box takes x-web's 2px accent border and the field's name
    // turns accent too (live probe at 1100: border rgb(29,155,240) two rows
    // deep, the label the same blue); unfocused it is the 1px hairline and a
    // secondary grey.
    let focused = input.read(cx).is_focused(window);
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(space::XS())
        .child(
            div()
                .h(size::ADVANCED_FIELD())
                .px(space::SM())
                .pt(space::SM())
                .flex()
                .flex_col()
                .rounded(radius::SM())
                .border_color(if focused { p.accent } else { p.border })
                .when(focused, Styled::border_2)
                .when(!focused, Styled::border_1)
                .child(
                    common::text(div(), type_scale::BODY())
                        .text_color(if focused { p.accent } else { p.fg_secondary })
                        .child(label.to_owned()),
                )
                .child(input),
        )
        .child(
            common::text(div(), type_scale::CAPTION())
                .text_color(p.fg_secondary)
                .child(example.to_owned()),
        )
        .into_any_element()
}

/// Two fields sharing a row./// Two fields sharing a row.
fn form_row(left: AnyElement, right: AnyElement) -> AnyElement {
    div()
        .w_full()
        .flex()
        .gap(space::MD())
        .child(div().flex_1().min_w_0().child(left))
        .child(div().flex_1().min_w_0().child(right))
        .into_any_element()
}

#[cfg(test)]
mod language_tests {
    use super::{LANGUAGES, LanguagePicker};

    #[test]
    fn the_narrow_page_walks_the_same_stops_as_the_dialog() {
        use super::{FIELD_COUNT, STOP_CLOSE, STOP_LANGUAGE, STOP_SEARCH, walk};

        // The 480 page draws the form as a page whose back arrow leaves it;
        // the dialog's cross does the same. Both are the last stop, so the
        // same walk holds: fields, language, Search, then the way out.
        let stops = walk();
        assert_eq!(stops.len(), FIELD_COUNT + 3);
        assert_eq!(stops[FIELD_COUNT], STOP_LANGUAGE);
        assert_eq!(stops[FIELD_COUNT + 1], STOP_SEARCH);
        assert_eq!(stops[FIELD_COUNT + 2], STOP_CLOSE);
        for pair in stops.windows(2) {
            assert!(pair[0] < pair[1], "the walk only steps forward");
        }
    }

    #[test]
    fn the_sheet_walks_its_fields_then_the_select_the_pill_and_the_close() {
        use super::{
            FIELD_COUNT, STOP_CLOSE, STOP_FIRST_FIELD, STOP_LANGUAGE, STOP_SEARCH, field_stop,
        };

        // x-web's reading order: the form's fields top to bottom, the
        // language select, the header's Search pill, then the close cross.
        for slot in 0..FIELD_COUNT {
            assert_eq!(field_stop(slot), STOP_FIRST_FIELD + slot.cast_signed());
        }
        assert_eq!(field_stop(FIELD_COUNT - 1) + 1, STOP_LANGUAGE);
        assert_eq!(STOP_LANGUAGE + 1, STOP_SEARCH);
        assert_eq!(STOP_SEARCH + 1, STOP_CLOSE);
        // The band sits above the page's own stops (the tab strip on 600,
        // the rows from 1000), so the sheet never renumbers them.
        let tab_strip_last = super::super::TAB_STOP_BASE + 4;
        let rows_start = crate::ui::focus::ROW_BASE;
        assert!(STOP_FIRST_FIELD > tab_strip_last);
        assert!(STOP_CLOSE < rows_start);
    }

    #[test]
    fn the_picker_offers_x_webs_languages() {
        assert_eq!(LANGUAGES.len(), 43, "any plus 42 languages");
        assert_eq!(LANGUAGES[0], ("any", "Any language"));
        assert!(LANGUAGES.contains(&("en", "English")));
        assert!(LANGUAGES.contains(&("zh-cn", "Simplified Chinese")));
        assert!(LANGUAGES.contains(&("zh-tw", "Traditional Chinese")));
        assert!(LANGUAGES.contains(&("ar-x-fm", "Arabic (Feminine)")));
    }

    #[test]
    fn picking_a_language_sets_its_code_and_label() {
        let mut picker = LanguagePicker::new();
        assert_eq!(picker.code(), "any");
        assert_eq!(picker.label(), "Any language");
        let german = LanguagePicker::index_of("de").expect("German is listed");
        picker.pick(german);
        assert_eq!(picker.code(), "de");
        assert_eq!(picker.label(), "German");
        picker.pick(usize::MAX);
        assert_eq!(picker.code(), "de", "an out-of-range index is ignored");
    }
}

#[cfg(test)]
mod centring_tests {
    use super::{dialog_left, dialog_x};
    use crate::ui::tokens::size;

    #[test]
    fn the_sheet_is_centred_in_the_window() {
        assert_eq!(dialog_x(1280.0), 340.0);
        assert_eq!(dialog_x(1600.0), 500.0, "x-web measures 500 at 1600");
        assert_eq!(dialog_x(480.0), 0.0, "a phone clamps it to the edge");
        assert_eq!(dialog_x(600.0), 0.0);
    }

    #[test]
    fn the_overlay_offset_cancels_the_anchor_inset() {
        for viewport in [1280.0, 1600.0] {
            let landed = dialog_left(viewport) + f32::from(size::OVERLAY_INSET());
            assert_eq!(landed, dialog_x(viewport), "the dialog lands on the rule");
        }
        assert_eq!(dialog_left(600.0), 0.0, "never negative");
    }
}

#[cfg(test)]
mod geometry_tests {
    use crate::ui::tokens::{size, space, type_scale};
    use gpui::px;

    #[test]
    fn the_sheet_starts_157_down_the_viewport() {
        // x-web's panel sits 125 below its page top (DOM at 1280); our client
        // draws the 32px title bar, so the sheet starts 157 below the window's
        // top edge.
        assert_eq!(size::TITLEBAR(), px(32.0));
        assert_eq!(super::dialog_top(), px(157.0));
    }

    #[test]
    fn the_formfields_are_x_webs_58px_boxes_on_a_102px_pitch() {
        // x-web's DOM at 1280: box 237..296 (58), input 267..287, next box 340.
        assert_eq!(size::ADVANCED_FIELD(), px(58.0));
        assert_eq!(size::ADVANCED_ACTION(), px(32.0), "the Search pill");
        // box + the 4px gap + the 16px example line + the 24px section gap.
        let pitch =
            size::ADVANCED_FIELD() + space::XS() + type_scale::CAPTION().line_height + space::XXL();
        assert_eq!(pitch, px(102.0), "x-web's field pitch");
    }
}
