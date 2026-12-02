//! The Create List / Edit List sheet x-web opens over its lists pages: a name,
//! an optional description and the private switch, written through the
//! service so the page can reload from a fresh read.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Global, Render, Rgba, Subscription, Window, div,
    prelude::*,
};

use crate::service::{self, WriteDone};
use crate::ui::components::button::button_state;
use crate::ui::components::switch::switch;
use crate::ui::components::{ButtonSize, ButtonVariant, activates, track_focus_ring};
use crate::ui::input::{InputEvent, TextInput};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle, radius, size, space, type_scale, weight};

/// What the sheet edits.
#[derive(Clone, Debug)]
pub enum ListForm {
    /// A list that does not exist yet.
    Create,
    /// An existing list the viewer owns, by rest id.
    Edit(String),
}

/// The sheet's Tab stops: the close button, the Name and Description fields,
/// the private switch and Save. The band is above the page stops (profile
/// 500..515, the list and community header 600..643, History 620..621) and
/// below the timeline rows.
const STOP_CLOSE: isize = 700;
const STOP_NAME: isize = 701;
const STOP_DESCRIPTION: isize = 702;
const STOP_PRIVATE: isize = 703;
const STOP_SAVE: isize = 704;

/// The sheet's Tab order, in x-web's reading order.
fn sheet_stops() -> [isize; 5] {
    [
        STOP_CLOSE,
        STOP_NAME,
        STOP_DESCRIPTION,
        STOP_PRIVATE,
        STOP_SAVE,
    ]
}

/// The next stop from `current`, wrapping at both ends. A focus outside the
/// sheet enters at the first stop going forward and the last going back.
fn next_stop(current: isize, forward: bool) -> isize {
    let stops = sheet_stops();
    let here = stops.iter().position(|stop| *stop == current);
    match (here, forward) {
        (Some(ix), true) => stops[(ix + 1) % stops.len()],
        (Some(ix), false) => stops[(ix + stops.len() - 1) % stops.len()],
        (None, true) => stops[0],
        (None, false) => stops[stops.len() - 1],
    }
}

/// The sheet's fields and its outcome flags.
#[expect(
    clippy::struct_excessive_bools,
    reason = "the sheet's private, busy, open, focus and dirty-seed flags are independent"
)]
pub struct ListSheet {
    form: ListForm,
    name: Entity<TextInput>,
    description: Entity<TextInput>,
    private: bool,
    /// The name and description an Edit sheet starts with; the inputs take
    /// them on the first frame, when a window exists to set text into.
    prefill_name: String,
    prefill_description: String,
    /// Whether the name field has taken focus on the first frame.
    focused_once: bool,
    /// The list's banner, shown as the sheet's top image while editing.
    banner: Option<String>,
    busy: bool,
    open: bool,
    error: Option<String>,
    /// The private switch the sheet opened on, for the discard question.
    original_private: bool,
    /// Whether the `XRS_LIST_SHEET` aid should seed a change, so the discard
    /// question can be captured.
    dirty_seed: bool,
    /// The keyboard stops that are not text inputs (see `sheet_stops`).
    close_focus: FocusHandle,
    private_focus: FocusHandle,
    save_focus: FocusHandle,
    /// Kept so the fields' Escape events keep arriving while the sheet is open.
    _subscriptions: Vec<Subscription>,
}

impl ListSheet {
    /// The resident sheet the shell owns; it draws nothing until opened.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self::build(ListForm::Create, "", "", false, cx)
    }

    /// Opens the sheet on a new list; `private` flips the switch on, for the
    /// capture aid.
    pub fn open_create(&mut self, private: bool, cx: &mut Context<'_, Self>) {
        self.show(ListForm::Create, "", "", private, None, cx);
    }

    /// Opens the sheet on an existing list whose fields it prefills.
    #[expect(
        clippy::too_many_arguments,
        reason = "the sheet takes the list's id, name, description, privacy, banner and context"
    )]
    pub fn open_edit(
        &mut self,
        id: &str,
        name: &str,
        description: &str,
        private: bool,
        banner: Option<String>,
        cx: &mut Context<'_, Self>,
    ) {
        self.show(
            ListForm::Edit(id.to_owned()),
            name,
            description,
            private,
            banner,
            cx,
        );
    }

    /// Resets the sheet to the given form and shows it.
    #[expect(
        clippy::too_many_arguments,
        reason = "the form is its kind, fields, privacy, banner and context"
    )]
    fn show(
        &mut self,
        form: ListForm,
        name: &str,
        description: &str,
        private: bool,
        banner: Option<String>,
        cx: &mut Context<'_, Self>,
    ) {
        self.form = form;
        self.private = private;
        name.clone_into(&mut self.prefill_name);
        description.clone_into(&mut self.prefill_description);
        self.banner = banner;
        self.original_private = private;
        self.dirty_seed =
            crate::dev_aid::value("XRS_LIST_SHEET").is_some_and(|value| value.contains("dirty"));
        self.focused_once = false;
        self.busy = false;
        self.error = None;
        self.open = true;
        // The sheet takes the keyboard; remember the control that opened it so
        // closing can hand it back (the shared slot every overlay uses).
        crate::shell::focus_return::remember(cx);
        cx.notify();
    }

    fn build(
        form: ListForm,
        name: &str,
        description: &str,
        private: bool,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        // The inputs carry their own stop indices, so Tab walks them in order.
        let name_input = cx.new(|cx| {
            TextInput::new(cx, "Name")
                .max_len(Some(25))
                .tab_index(STOP_NAME)
        });
        let description_input = cx.new(|cx| {
            TextInput::new(cx, "Description")
                .max_len(Some(100))
                .tab_index(STOP_DESCRIPTION)
        });
        // The inputs take the existing text on the first frame: set_text
        // needs a window, and the sheet is built before its first render.
        let subscriptions = [&name_input, &description_input]
            .into_iter()
            .map(|input| {
                cx.subscribe(input, |this: &mut Self, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Escape) {
                        this.request_close(cx);
                    }
                })
            })
            .collect();
        Self {
            form,
            name: name_input,
            description: description_input,
            private,
            prefill_name: name.to_owned(),
            prefill_description: description.to_owned(),
            focused_once: false,
            banner: None,
            busy: false,
            open: false,
            error: None,
            original_private: private,
            dirty_seed: false,
            close_focus: crate::ui::focus::handle(cx, "list-sheet-close", STOP_CLOSE),
            private_focus: crate::ui::focus::handle(cx, "list-sheet-private", STOP_PRIVATE),
            save_focus: crate::ui::focus::handle(cx, "list-sheet-save", STOP_SAVE),
            _subscriptions: subscriptions,
        }
    }

    /// The operation this sheet writes, for the page's reload filter.
    pub fn label(&self) -> &'static str {
        match self.form {
            ListForm::Create => "CreateList",
            ListForm::Edit(_) => "UpdateList",
        }
    }

    /// Drops the sheet, saving nothing.
    fn close_now(&mut self, cx: &mut Context<'_, Self>) {
        self.open = false;
        // Back to the button that opened the sheet (Create list, or the list's
        // own menu row), not to the top of the page.
        crate::shell::focus_return::restore(cx);
        cx.notify();
    }

    /// Whether the fields no longer match the list the sheet opened on.
    fn dirty(&self, cx: &App) -> bool {
        self.name.read(cx).text() != self.prefill_name
            || self.description.read(cx).text() != self.prefill_description
            || self.private != self.original_private
    }

    /// Closes the sheet, asking x-web's "Discard changes?" first when the
    /// fields no longer match the list.
    fn request_close(&mut self, cx: &mut Context<'_, Self>) {
        // A save in flight owns the sheet until X answers.
        if self.busy {
            return;
        }
        if self.dirty(cx) {
            let weak = cx.entity().downgrade();
            crate::shell::confirm::ask_custom(
                "Discard changes?",
                None,
                "Keep",
                "Discard",
                true,
                move |cx| {
                    if let Some(sheet) = weak.upgrade() {
                        sheet.update(cx, ListSheet::close_now);
                    }
                },
                cx,
            );
            return;
        }
        self.close_now(cx);
    }

    /// Moves the keyboard focus through the sheet's stops on Tab (see
    /// `sheet_stops`), wrapping at both ends.
    fn step_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        let current = window
            .focused(cx)
            .map_or(STOP_SAVE, |focus| focus.tab_index);
        match next_stop(current, forward) {
            STOP_CLOSE => window.focus(&self.close_focus, cx),
            STOP_NAME => self.name.update(cx, |input, cx| input.focus(window, cx)),
            STOP_DESCRIPTION => self
                .description
                .update(cx, |input, cx| input.focus(window, cx)),
            STOP_PRIVATE => window.focus(&self.private_focus, cx),
            _ => window.focus(&self.save_focus, cx),
        }
    }

    fn submit(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.busy {
            return;
        }
        let name = self.name.read(cx).text().trim().to_owned();
        let description = self.description.read(cx).text().trim().to_owned();
        if name.is_empty() {
            self.error = Some("Give the list a name first.".to_owned());
            cx.notify();
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let form = self.form.clone();
        let private = self.private;
        let label = self.label();
        let weak = cx.entity().downgrade();
        let done: WriteDone = Rc::new(move |cx, outcome| {
            let Some(sheet) = weak.upgrade() else {
                return;
            };
            match outcome {
                Ok(_) => sheet.update(cx, ListSheet::close_now),
                Err(reason) => {
                    crate::shell::toast::show_message(cx, &reason);
                    sheet.update(cx, |sheet, cx| {
                        sheet.busy = false;
                        cx.notify();
                    });
                }
            }
        });
        service::write(
            label,
            move |api| match form {
                ListForm::Create => {
                    api.create_list(&name, &description, private)?;
                    Ok(String::new())
                }
                ListForm::Edit(id) => {
                    api.update_list(&id, &name, &description, private)?;
                    Ok(String::new())
                }
            },
            done,
            cx,
        );
    }
}

/// The veil the sheet sits on. It is the palette's modal scrim, so a Windows
/// high-contrast scheme maps it with the rest of the page; the fixed
/// `color::SCRIM` token would stay black over a white window.
fn veil(pal: Pal) -> Rgba {
    pal.modal_scrim
}

/// The sheet's handle, installed once by the shell so pages can open it.
pub struct ListSheetHandle(pub Entity<ListSheet>);

impl Global for ListSheetHandle {}

/// Opens the resident sheet on a new list, if the shell installed it.
pub fn open_create(private: bool, cx: &mut App) {
    if let Some(handle) = cx.try_global::<ListSheetHandle>() {
        let sheet = handle.0.clone();
        sheet.update(cx, |sheet, cx| sheet.open_create(private, cx));
    }
}

/// Opens the resident sheet on the list the caller names.
pub fn open_edit(
    id: &str,
    name: &str,
    description: &str,
    private: bool,
    banner: Option<String>,
    cx: &mut App,
) {
    if let Some(handle) = cx.try_global::<ListSheetHandle>() {
        let sheet = handle.0.clone();
        sheet.update(cx, |sheet, cx| {
            sheet.open_edit(id, name, description, private, banner, cx);
        });
    }
}

/// The shell's Tab hook: while the sheet is open, Tab and Shift+Tab walk its
/// stops and the page behind the scrim never takes them. Returns whether the
/// sheet took the key; an open discard question keeps it without moving.
pub fn focus_step(forward: bool, cx: &mut App) -> bool {
    let Some(handle) = cx
        .try_global::<ListSheetHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if !handle.read(cx).open {
        return false;
    }
    if crate::shell::confirm::is_open(cx) {
        return true;
    }
    if let Some(window) = cx.active_window() {
        window
            .update(cx, |_, window, cx| {
                handle.update(cx, |sheet, cx| sheet.step_focus(forward, window, cx));
            })
            .ok();
    }
    true
}

/// The Escape hook: closes the sheet, asking Discard first when it changed.
/// Returns whether the sheet was open.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(handle) = cx
        .try_global::<ListSheetHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if !handle.read(cx).open {
        return false;
    }
    handle.update(cx, ListSheet::request_close);
    true
}

impl Render for ListSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        // The shell renders this entity every frame; while no form is open it
        // draws nothing at all.
        if !self.open {
            return div().into_any_element();
        }
        let p = theme::pal(cx);
        // `XRS_SHEET_FOCUS=name|description|private|save|close` holds one of
        // the sheet's stops, so its ring can be captured without a Tab press.
        if let Some(which) = crate::dev_aid::value("XRS_SHEET_FOCUS") {
            let which = which.trim();
            let handle = match which {
                "private" => Some(&self.private_focus),
                "save" => Some(&self.save_focus),
                "close" => Some(&self.close_focus),
                _ => None,
            };
            if which == "name" && !self.name.read(cx).is_focused(window) {
                crate::ui::focus_visible::note_keyboard();
                self.name.update(cx, |input, cx| input.focus(window, cx));
            } else if which == "description" && !self.description.read(cx).is_focused(window) {
                crate::ui::focus_visible::note_keyboard();
                self.description
                    .update(cx, |input, cx| input.focus(window, cx));
            } else if let Some(handle) = handle
                && !handle.is_focused(window)
            {
                crate::ui::focus_visible::note_keyboard();
                window.focus(handle, cx);
            }
        }
        // x-web opens the sheet with the List's name and description filled
        // in and the Name field focused.
        if !self.focused_once {
            self.focused_once = true;
            let name = self.prefill_name.clone();
            let description = self.prefill_description.clone();
            if !name.is_empty() {
                self.name
                    .update(cx, |input, cx| input.set_text(name, window, cx));
            }
            if !description.is_empty() {
                self.description
                    .update(cx, |input, cx| input.set_text(description, window, cx));
            }
            self.name.update(cx, |input, cx| input.focus(window, cx));
            // The dirty aid appends to the name so the discard question has
            // something to ask about, then asks it on this first frame.
            if self.dirty_seed {
                let named = format!(
                    "{} (edited)",
                    if self.prefill_name.is_empty() {
                        "New list"
                    } else {
                        self.prefill_name.as_str()
                    }
                );
                self.name
                    .update(cx, |input, cx| input.set_text(named, window, cx));
                if crate::dev_aid::aid("XRS_SHEET_DISCARD").is_some() {
                    self.request_close(cx);
                }
            }
        }
        // The served i18n's titles: "Create a new List" / "Edit List".
        let heading = match self.form {
            ListForm::Create => "Create a new List",
            ListForm::Edit(_) => "Edit List",
        };
        div()
            .id("list-sheet-scrim")
            .absolute()
            .inset_0()
            .bg(veil(p))
            .flex()
            .items_start()
            .justify_center()
            .px(space::LG())
            .pt(space::XXL())
            .on_click(cx.listener(|this, _, _, cx| this.request_close(cx)))
            .child(self.card(heading, window, p, cx))
            .into_any_element()
    }
}

impl ListSheet {
    /// The sheet's card: heading, the two fields, the private switch and the
    /// save button.
    #[expect(
        clippy::too_many_lines,
        reason = "the card draws the title, fields, switch and Save with their stops"
    )]
    fn card(
        &mut self,
        heading: &'static str,
        window: &mut Window,
        p: Pal,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        // x-web steps forward with "Next" and finishes an edit with "Done".
        let save = match self.form {
            ListForm::Create => "Next",
            ListForm::Edit(_) => "Done",
        };
        let name = self.name.clone();
        let description = self.description.clone();
        let name_focused = self.name.read(cx).is_focused(window);
        let description_focused = self.description.read(cx).is_focused(window);
        div()
            .id("list-sheet")
            .w_full()
            .max_w(size::MODAL_SMALL())
            .rounded(radius::MODAL())
            .bg(p.bg)
            .p(space::LG())
            .flex()
            .flex_col()
            .gap(space::MD())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .with_text(type_scale::TITLE())
                            .font_weight(weight::BOLD)
                            .child(heading),
                    )
                    .child(close_button(p, &self.close_focus, window, cx)),
            )
            .when_some(self.banner.clone(), |el, url| el.child(banner(url, p)))
            .child(field("list-name", "Name", name, name_focused, 25, p, cx))
            .child(field(
                "list-description",
                "Description",
                description,
                description_focused,
                100,
                p,
                cx,
            ))
            .child(private_row(
                self.private,
                &self.private_focus,
                window,
                p,
                cx,
            ))
            .when_some(self.error.clone(), |el, message| {
                el.child(
                    div()
                        .with_text(type_scale::CAPTION())
                        .text_color(p.destructive)
                        .child(message),
                )
            })
            .child(
                track_focus_ring(
                    div().w_full().child(button_state(
                        "list-sheet-save",
                        save,
                        ButtonVariant::Primary,
                        ButtonSize::Md,
                        p,
                        crate::ui::components::button::forced_pill_state(),
                        Some({
                            let weak = cx.entity().downgrade();
                            Rc::new(move |window: &mut Window, cx: &mut App| {
                                if let Some(sheet) = weak.upgrade() {
                                    sheet.update(cx, |sheet, cx| sheet.submit(window, cx));
                                }
                            })
                        }),
                    )),
                    Some(&self.save_focus),
                    window,
                    p,
                )
                .on_key_down(cx.listener(
                    |this, event: &gpui::KeyDownEvent, window, cx| {
                        if activates(&event.keystroke.key) {
                            this.submit(window, cx);
                        }
                        cx.stop_propagation();
                    },
                )),
            )
            .into_any_element()
    }
}

/// The list's banner, as the Edit sheet shows it above the fields.
fn banner(url: String, p: Pal) -> AnyElement {
    div()
        .w_full()
        .h(size::LIST_BANNER_SHEET())
        .rounded(radius::MEDIA())
        .overflow_hidden()
        .bg(p.bg_tertiary)
        .when_some(crate::data::models::image_url_allowed(&url), |el, url| {
            el.child(
                gpui::img(String::from(url))
                    .size_full()
                    .object_fit(gpui::ObjectFit::Cover),
            )
        })
        .into_any_element()
}

/// The sheet's close button: the first of its Tab stops, ringed like the
/// other stops, with Enter or Space closing (and asking to discard when the
/// fields changed).
fn close_button(
    p: Pal,
    focus: &FocusHandle,
    window: &Window,
    cx: &mut Context<'_, ListSheet>,
) -> AnyElement {
    let button = div()
        .id("list-sheet-close")
        .size(size::ACTION_TARGET())
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::PILL())
        .hover(move |style| style.bg(p.hover))
        .on_click(cx.listener(|this, _, _, cx| this.request_close(cx)))
        .child(crate::ui::icons::icon_el(
            crate::ui::icons::Icon::Close,
            p.fg,
            tokens::icon::SM(),
        ));
    track_focus_ring(button, Some(focus), window, p)
        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
            if activates(&event.keystroke.key) {
                this.request_close(cx);
            }
            cx.stop_propagation();
        }))
        .into_any_element()
}

/// One labelled text field.
#[expect(
    clippy::too_many_arguments,
    reason = "a field is its id, label, input, focus, limit, palette and context"
)]
fn field(
    id: &'static str,
    label: &'static str,
    input: Entity<TextInput>,
    focused: bool,
    limit: usize,
    p: Pal,
    cx: &mut Context<'_, ListSheet>,
) -> AnyElement {
    let focus_target = input.clone();
    // x-web counts the field against its limit ("3/25") beside the label.
    let count = format!("{}/{}", input.read(cx).char_count(), limit);
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(space::XXS())
        .child(
            div()
                .id(id)
                .h(size::BUTTON() + space::SM())
                .w_full()
                .rounded(radius::SM())
                .border_1()
                .border_color(if focused { p.accent } else { p.border })
                .flex()
                .flex_col()
                .justify_center()
                .px(space::SM())
                .py(space::XS())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .with_text(type_scale::CAPTION())
                                .text_color(p.fg_secondary)
                                .child(label),
                        )
                        .child(
                            div()
                                .with_text(type_scale::CAPTION())
                                .text_color(p.fg_secondary)
                                .child(count),
                        ),
                )
                .child(input)
                .on_click(move |_, window, cx| {
                    focus_target.update(cx, |input, cx| input.focus(window, cx));
                }),
        )
        .into_any_element()
}

/// The private switch row, x-web's "Make private" line.
fn private_row(
    on: bool,
    focus: &FocusHandle,
    window: &Window,
    p: Pal,
    cx: &mut Context<'_, ListSheet>,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(space::MD())
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().with_text(type_scale::BODY()).child("Make private"))
                .child(
                    div()
                        .with_text(type_scale::CAPTION())
                        .text_color(p.fg_secondary)
                        .child("When you make a List private, only you can see it."),
                ),
        )
        // The switch is the row's Tab stop: Enter or Space flips it, and the
        // ring sits around the switch rather than the whole row.
        .child(
            track_focus_ring(
                div().flex().flex_shrink_0().child(
                    switch("list-sheet-private", on, p).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.private = !this.private;
                            cx.notify();
                        },
                    )),
                ),
                Some(focus),
                window,
                p,
            )
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if activates(&event.keystroke.key) {
                    this.private = !this.private;
                    cx.notify();
                }
                cx.stop_propagation();
            })),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::veil;
    use crate::ui::theme::{self, Pal};
    use crate::ui::tokens;

    #[test]
    fn the_sheet_walks_close_name_description_private_save() {
        use super::{next_stop, sheet_stops};
        use crate::ui::components::activates;
        use std::hint::black_box;
        let stops = sheet_stops();
        // The close button, the two fields, the switch, Save - strictly
        // increasing, so Tab walks them in that order.
        assert_eq!(stops, [700, 701, 702, 703, 704]);
        assert!(stops.windows(2).all(|pair| pair[0] < pair[1]));
        // Above every page band (the community strip ends at 643) and below
        // the timeline rows.
        assert!(black_box(stops[0]) > black_box(643));
        assert!(black_box(stops[4]) < black_box(crate::ui::focus::ROW_BASE));
        // Tab wraps forward past Save and back before Close; a focus outside
        // the sheet enters at the near end.
        assert_eq!(next_stop(704, true), 700);
        assert_eq!(next_stop(700, false), 704);
        assert_eq!(next_stop(0, true), 700);
        assert_eq!(next_stop(0, false), 704);
        // Enter and Space activate a focused stop.
        assert!(activates("enter") && activates("space") && !activates("j"));
    }

    #[test]
    fn the_sheet_veil_is_the_palette_scrim_in_every_scheme() {
        for pal in [Pal::light(), Pal::dim(), Pal::dark()] {
            assert_eq!(veil(pal), pal.modal_scrim);
        }
        // High contrast paints the veil in the scheme's window colour, so it
        // cannot stay the fixed black token on a white page.
        // COLORREFs: white window, black text, green highlight.
        let hc = theme::high_contrast_pal([16_777_215, 0, 65_280, 0, 16_777_215]);
        assert_eq!(veil(hc), hc.modal_scrim);
        assert_ne!(veil(hc), tokens::color::SCRIM);
    }
}
