//! The Community Notes rating sheet: x-web's "Is this note helpful?" card with
//! its three answers and the reason tags each one carries.
//!
//! The wording, the answers ("Yes", "Somewhat", "No") and the tag lists are
//! x-web's own, read from its birdwatch bundle (eE) and its English strings.
//! x-web draws the same controls inside the note card; the sheet is xrs's
//! stand-in for that (see docs/LIMITATIONS.md), opened from the note card's answer row.
//!
//! Only an enrolled contributor may rate; anyone else sees an invitation to
//! become one, and the sheet stays inert.

use std::rc::Rc;

use gpui::{AnyElement, App, Context, ElementId, Entity, Global, Render, Window, div, prelude::*};

use crate::data::models::{NoteRating, NoteRatingLevel};
use crate::service::{self, WriteDone};
use crate::ui::components::button::{ButtonSize, ButtonVariant, button};
use crate::ui::theme;
use crate::ui::tokens::{self, WithTextStyle, radius, size, space, type_scale, weight};

/// x-web's helpful reason tags, in its order (eE.Lm and eE.Wi).
const HELPFUL_TAGS: [(&str, &str); 6] = [
    ("GoodSources", "Cites high-quality sources"),
    ("Clear", "Easy to understand"),
    ("AddressesClaim", "Directly addresses the post's claim"),
    ("ImportantContext", "Provides important context"),
    ("UnbiasedLanguage", "Neutral or unbiased language"),
    ("Other", "Other"),
];

/// x-web's unhelpful reason tags, in its order (eE.Ec and eE.vd).
const NOT_HELPFUL_TAGS: [(&str, &str); 10] = [
    ("NoSources", "Sources not included or unreliable"),
    ("IrrelevantSources", "Sources do not support note"),
    ("Incorrect", "Incorrect information"),
    ("OpinionSpeculation", "Opinion or speculation"),
    ("Unclear", "Typos or unclear language"),
    ("MissingKeyPoints", "Misses key points or irrelevant"),
    ("Rude", "Argumentative or biased language"),
    ("NoteNotNeeded", "Note not needed on this post"),
    ("TwitterViolationAny", "Harassment or abuse"),
    ("Other", "Other"),
];

/// Whether one tag is offered for a rating, following x-web's two filters: the
/// "Note not needed" tag only appears on a note classified misleading, and the
/// harassment tag is hidden when the answer is "Somewhat".
fn tag_allowed(value: &str, level: NoteRatingLevel, misleading: bool) -> bool {
    (misleading || value != "NoteNotNeeded")
        && !(level == NoteRatingLevel::SomewhatHelpful && value == "TwitterViolationAny")
}

/// The reason tags for one answer: x-web's helpful list for "Yes"/"Somewhat"
/// and its unhelpful list for "No", filtered as [`tag_allowed`] describes.
fn tag_options(level: NoteRatingLevel, misleading: bool) -> Vec<(&'static str, &'static str)> {
    let table: &[(&str, &str)] = match level {
        NoteRatingLevel::NotHelpful => &NOT_HELPFUL_TAGS,
        NoteRatingLevel::Helpful | NoteRatingLevel::SomewhatHelpful => &HELPFUL_TAGS,
    };
    table
        .iter()
        .filter(|(value, _)| tag_allowed(value, level, misleading))
        .copied()
        .collect()
}

/// What the sheet rates.
struct Target {
    note_id: String,
    tweet_id: String,
    /// Whether the note is classified misleading, which is what decides the
    /// "Note not needed" tag.
    misleading: bool,
}

/// The open rating sheet.
pub struct NoteRatingSheet {
    target: Target,
    level: Option<NoteRatingLevel>,
    tags: Vec<String>,
    busy: bool,
    /// None until the contributor read lands; Some(false) swaps the controls
    /// for x-web's invitation.
    contributor: Option<bool>,
}

impl Global for NoteRatingSheetHandle {}

/// Global handle to the sheet, installed by the shell.
pub struct NoteRatingSheetHandle(pub Entity<NoteRatingSheet>);

impl NoteRatingSheet {
    /// A closed sheet.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let _ = cx;
        Self {
            target: Target {
                note_id: String::new(),
                tweet_id: String::new(),
                misleading: false,
            },
            level: None,
            tags: Vec::new(),
            busy: false,
            contributor: None,
        }
    }

    /// Whether the sheet is showing (it draws nothing when the note is empty).
    fn is_open(&self) -> bool {
        !self.target.note_id.is_empty()
    }

    fn close(&mut self, cx: &mut Context<'_, Self>) {
        self.target.note_id.clear();
        self.level = None;
        self.tags.clear();
        self.contributor = None;
        cx.notify();
    }

    /// Opens the sheet on one note, keeping the answer the note card sent.
    fn show(&mut self, target: Target, level: Option<NoteRatingLevel>, cx: &mut Context<'_, Self>) {
        self.target = target;
        self.level = level;
        self.tags.clear();
        self.contributor = None;
        cx.notify();
    }

    /// Sends the rating; the sheet closes when X answers.
    fn submit(&mut self, cx: &mut Context<'_, Self>) {
        let Some(level) = self.level else {
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let rating = NoteRating {
            level: Some(level),
            tags: self.tags.clone(),
        };
        let note_id = self.target.note_id.clone();
        let tweet_id = self.target.tweet_id.clone();
        let weak = cx.entity().downgrade();
        let done: WriteDone = Rc::new(move |cx, outcome| {
            let message = match &outcome {
                Ok(_) => "Thanks for rating this note.".to_owned(),
                Err(reason) => reason.clone(),
            };
            crate::shell::toast::show_message(cx, &message);
            if let Some(sheet) = weak.upgrade() {
                sheet.update(cx, |sheet, cx| {
                    sheet.busy = false;
                    if outcome.is_ok() {
                        sheet.close(cx);
                    } else {
                        cx.notify();
                    }
                });
            }
        });
        service::write(
            "BirdwatchCreateRating",
            move |api| {
                api.rate_note(&note_id, &tweet_id, &rating)?;
                Ok(String::new())
            },
            done,
            cx,
        );
    }
}

impl Render for NoteRatingSheet {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !self.is_open() {
            return div().into_any_element();
        }
        let p = theme::pal(cx);
        div()
            .id("note-rating-sheet")
            .absolute()
            .inset_0()
            .bg(tokens::color::SCRIM)
            .flex()
            .items_start()
            .justify_center()
            .pt(space::XXL())
            .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
            .child(self.card(p, cx))
            .into_any_element()
    }
}

impl NoteRatingSheet {
    /// The sheet's card: x-web's question, the answers or the invitation, and
    /// the actions.
    fn card(&mut self, p: theme::Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        div()
            .id("note-rating-card")
            .w_full()
            .max_w(size::MODAL_SMALL())
            .mx(space::LG())
            .rounded(radius::MODAL())
            .bg(p.bg)
            .p(space::LG())
            .flex()
            .flex_col()
            .gap(space::MD())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .with_text(type_scale::TITLE())
                    .font_weight(weight::BOLD)
                    .child("Is this note helpful?"),
            )
            .child(self.body(p, cx))
            .into_any_element()
    }

    /// The invitation a non-contributor sees, or the rating controls.
    fn body(&mut self, p: theme::Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        if self.contributor == Some(false) {
            return invitation(p);
        }
        div()
            .flex()
            .flex_col()
            .gap(space::MD())
            .child(self.levels(p, cx))
            .child(self.tag_rows(p, cx))
            .child(Self::actions(p, cx))
            .into_any_element()
    }

    /// Picks an answer: one of the three, as a checkbox list like x-web's.
    fn apply_level(&mut self, level: NoteRatingLevel, cx: &mut Context<'_, Self>) {
        self.level = Some(level);
        // A tag only belongs to one answer's list; picking another starts clean.
        self.tags.clear();
        cx.notify();
    }

    /// The three answers, the chosen one ticked, as x-web draws them.
    fn levels(&mut self, p: theme::Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        let mut column = div().flex().flex_col();
        for level in NoteRatingLevel::ALL {
            let active = self.level == Some(level);
            column = column.child(
                div()
                    .id(ElementId::Name(
                        format!("note-level-{}", level.wire()).into(),
                    ))
                    .h(size::SETTINGS_ROW())
                    .px(space::SM())
                    .flex()
                    .items_center()
                    .gap(space::SM())
                    .rounded(radius::SM())
                    .hover(move |style| style.bg(p.hover))
                    .on_click(cx.listener(move |this, _, _, cx| this.apply_level(level, cx)))
                    .child(crate::ui::components::settings_row::check_box(active, p))
                    .child(div().with_text(type_scale::BODY()).child(level.label())),
            );
        }
        column.into_any_element()
    }

    /// The reason tags for the chosen answer, under x-web's own heading.
    fn tag_rows(&mut self, p: theme::Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        let Some(level) = self.level else {
            return div().into_any_element();
        };
        let tags = tag_options(level, self.target.misleading);
        if tags.is_empty() {
            return div().into_any_element();
        }
        let heading = match level {
            NoteRatingLevel::NotHelpful => "What was unhelpful about it?",
            NoteRatingLevel::Helpful | NoteRatingLevel::SomewhatHelpful => {
                "What was helpful about it?"
            }
        };
        let mut column = div().flex().flex_col().child(
            div()
                .with_text(type_scale::BODY())
                .font_weight(weight::BOLD)
                .child(heading),
        );
        for (value, label) in tags {
            let chosen = self.tags.iter().any(|tag| tag == value);
            column = column.child(
                div()
                    .id(ElementId::Name(format!("note-tag-{value}").into()))
                    .h(size::SETTINGS_ROW())
                    .px(space::SM())
                    .flex()
                    .items_center()
                    .gap(space::SM())
                    .rounded(radius::SM())
                    .hover(move |style| style.bg(p.hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(ix) = this.tags.iter().position(|tag| *tag == value) {
                            this.tags.remove(ix);
                        } else {
                            this.tags.push(value.to_owned());
                        }
                        cx.notify();
                    }))
                    .child(crate::ui::components::settings_row::check_box(chosen, p))
                    .child(div().with_text(type_scale::BODY()).child(label)),
            );
        }
        column.into_any_element()
    }

    /// Cancel and Submit.
    fn actions(p: theme::Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        let cancel: crate::ui::components::ClickHandler = {
            let weak = cx.entity().downgrade();
            Rc::new(move |_: &mut Window, cx: &mut App| {
                if let Some(sheet) = weak.upgrade() {
                    sheet.update(cx, NoteRatingSheet::close);
                }
            })
        };
        let submit: crate::ui::components::ClickHandler = {
            let weak = cx.entity().downgrade();
            Rc::new(move |_: &mut Window, cx: &mut App| {
                if let Some(sheet) = weak.upgrade() {
                    sheet.update(cx, NoteRatingSheet::submit);
                }
            })
        };
        div()
            .flex()
            .justify_end()
            .gap(space::SM())
            .child(button(
                "note-rating-cancel",
                "Cancel",
                ButtonVariant::Outline,
                ButtonSize::Sm,
                p,
                Some(cancel),
            ))
            .child(button(
                "note-rating-submit",
                "Submit",
                ButtonVariant::Primary,
                ButtonSize::Sm,
                p,
                Some(submit),
            ))
            .into_any_element()
    }
}

/// x-web's invitation to readers who are not contributors, with the guide
/// link its own prompt opens.
fn invitation(p: theme::Pal) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(space::SM())
        .child(div().with_text(type_scale::BODY()).child(
            "Only Community Notes contributors can rate notes. Join to help readers with context.",
        ))
        .child(
            div()
                .id("note-rating-join")
                .h(size::SETTINGS_ROW())
                .flex()
                .items_center()
                .gap(space::SM())
                .cursor_pointer()
                .hover(move |style| style.bg(p.hover))
                .on_click(move |_, _, cx| {
                    crate::shell::open_external_url(
                        cx,
                        "https://communitynotes.x.com/guide/en/contributing/writing-ability",
                    );
                })
                .child(
                    div()
                        .with_text(type_scale::BODY())
                        .font_weight(weight::BOLD)
                        .text_color(p.accent)
                        .child("Become a contributor"),
                ),
        )
        .into_any_element()
}

/// Installs the sheet; called once by the shell.
pub fn install(cx: &mut App) {
    let sheet = cx.new(NoteRatingSheet::new);
    cx.set_global(NoteRatingSheetHandle(sheet));
}

/// Opens the sheet for one note, asking X first whether the reader may rate.
pub fn open(
    note_id: &str,
    tweet_id: &str,
    misleading: bool,
    level: Option<NoteRatingLevel>,
    cx: &mut App,
) {
    let Some(sheet) = cx
        .try_global::<NoteRatingSheetHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    let target = Target {
        note_id: note_id.to_owned(),
        tweet_id: tweet_id.to_owned(),
        misleading,
    };
    sheet.update(cx, |sheet, cx| sheet.show(target, level, cx));
    let contributor = service::fetch_note_contributor(cx);
    cx.spawn(async move |cx| {
        let answer = contributor.await;
        cx.update(|cx| {
            sheet.update(cx, |sheet, cx| {
                sheet.contributor = Some(answer.is_ok_and(|state| state.can_rate()));
                cx.notify();
            });
        });
    })
    .detach();
}

/// Opens the sheet on a sample note for a screenshot run
/// (XRS_ROUTE=note-rating); the flag pins the contributor-only controls that
/// the enrollment read would otherwise turn on live.
pub fn open_aid(cx: &mut App, enrolled: bool) {
    let Some(sheet) = cx
        .try_global::<NoteRatingSheetHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    let target = Target {
        note_id: String::from("sample-note"),
        tweet_id: String::from("sample-post"),
        misleading: true,
    };
    sheet.update(cx, |sheet, cx| {
        sheet.show(target, Some(NoteRatingLevel::NotHelpful), cx);
        sheet.contributor = Some(enrolled);
        cx.notify();
    });
}

#[cfg(test)]
mod tests {
    use super::{HELPFUL_TAGS, NOT_HELPFUL_TAGS, tag_allowed, tag_options};
    use crate::data::models::NoteRatingLevel;

    #[test]
    fn the_tag_lists_are_x_webs_own() {
        assert_eq!(
            HELPFUL_TAGS[0],
            ("GoodSources", "Cites high-quality sources")
        );
        assert_eq!(HELPFUL_TAGS.len(), 6);
        assert_eq!(NOT_HELPFUL_TAGS.len(), 10);
        assert_eq!(
            NOT_HELPFUL_TAGS[7],
            ("NoteNotNeeded", "Note not needed on this post")
        );
        assert_eq!(
            NOT_HELPFUL_TAGS[8],
            ("TwitterViolationAny", "Harassment or abuse")
        );
    }

    #[test]
    fn the_not_needed_tag_needs_a_misleading_note() {
        let plain = tag_options(NoteRatingLevel::NotHelpful, false);
        assert_eq!(plain.len(), 9);
        assert!(
            plain.iter().all(|(value, _)| *value != "NoteNotNeeded"),
            "x-web hides the tag unless the note is classified misleading"
        );
        let misleading = tag_options(NoteRatingLevel::NotHelpful, true);
        assert_eq!(misleading.len(), 10);
        assert_eq!(misleading[7].0, "NoteNotNeeded");
    }

    #[test]
    fn an_answer_offers_its_own_tag_list() {
        let helpful: Vec<&str> = tag_options(NoteRatingLevel::Helpful, false)
            .iter()
            .map(|(value, _)| *value)
            .collect();
        assert_eq!(
            helpful,
            [
                "GoodSources",
                "Clear",
                "AddressesClaim",
                "ImportantContext",
                "UnbiasedLanguage",
                "Other"
            ]
        );
        assert_eq!(
            tag_options(NoteRatingLevel::SomewhatHelpful, true),
            tag_options(NoteRatingLevel::Helpful, true)
        );
        assert!(tag_allowed(
            "TwitterViolationAny",
            NoteRatingLevel::NotHelpful,
            false
        ));
        assert!(!tag_allowed(
            "TwitterViolationAny",
            NoteRatingLevel::SomewhatHelpful,
            false
        ));
    }
}
