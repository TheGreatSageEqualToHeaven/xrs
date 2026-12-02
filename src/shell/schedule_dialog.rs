//! x-web's "Schedule post" dialog: a date, a time, the account's time zone
//! and Confirm.
//!
//! The dialog sends `CreateScheduledTweet` for the composer's draft (with its
//! poll card when one is attached) and closes the composer. x-web refuses a
//! time in the past and one more than 18 months out; both sentences are its
//! own, from the served i18n bundle.

use chrono::TimeZone as _;
use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable, Global, Render, Window, div,
    prelude::*,
};

use crate::ui::components::{ButtonSize, ButtonVariant, button, track_focus_ring};
use crate::ui::input::TextInput;
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{WithTextStyle, radius, size, space, type_scale, weight};

/// The date and time x-web's dialog cannot read, in our words.
pub const UNREADABLE: &str = "That date and time can't be read.";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stop {
    Close,
    Date,
    Time,
    Am,
    Pm,
    Confirm,
}

const TAB_ORDER: [Stop; 6] = [
    Stop::Close,
    Stop::Date,
    Stop::Time,
    Stop::Am,
    Stop::Pm,
    Stop::Confirm,
];

fn next_stop(current: Option<Stop>, forward: bool) -> Stop {
    let count = TAB_ORDER.len();
    let next = match current.and_then(|stop| TAB_ORDER.iter().position(|here| *here == stop)) {
        Some(index) if forward => (index + 1) % count,
        Some(index) => (index + count - 1) % count,
        None if forward => 0,
        None => count - 1,
    };
    TAB_ORDER.get(next).copied().unwrap_or(Stop::Close)
}

/// The dialog; installed once by the shell.
pub struct ScheduleDialog {
    open: bool,
    date: Entity<TextInput>,
    time: Entity<TextInput>,
    /// Whether the time is PM.
    pm: bool,
    controls: [FocusHandle; 4],
    return_focus: Option<FocusHandle>,
    error: Option<&'static str>,
    editing: Option<crate::data::ScheduledPost>,
}

/// Global handle to the dialog; installed by the shell.
pub struct ScheduleDialogHandle(pub Entity<ScheduleDialog>);
impl Global for ScheduleDialogHandle {}

impl ScheduleDialog {
    /// A closed dialog with the fields at x-web's default (an hour ahead).
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let date = cx.new(|cx| TextInput::new(cx, "MM/DD/YYYY").max_len(Some(10)));
        let time = cx.new(|cx| TextInput::new(cx, "HH:MM").max_len(Some(5)));
        Self {
            open: false,
            date,
            time,
            pm: false,
            controls: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            return_focus: None,
            error: None,
            editing: None,
        }
    }

    /// Whether the dialog is showing.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Closes the dialog.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.open = false;
        self.editing = None;
        if let Some(focus) = self.return_focus.take() {
            focus.focus(window, cx);
        }
        self.error = None;
        cx.notify();
    }
}

impl ScheduleDialog {
    fn handle_for(&self, stop: Stop, cx: &App) -> FocusHandle {
        match stop {
            Stop::Close => self.controls[0].clone(),
            Stop::Date => self.date.read(cx).focus_handle(cx),
            Stop::Time => self.time.read(cx).focus_handle(cx),
            Stop::Am => self.controls[1].clone(),
            Stop::Pm => self.controls[2].clone(),
            Stop::Confirm => self.controls[3].clone(),
        }
    }

    fn step(&self, forward: bool, window: &mut Window, cx: &mut App) {
        let current = TAB_ORDER
            .into_iter()
            .find(|stop| self.handle_for(*stop, cx).is_focused(window));
        window.focus(&self.handle_for(next_stop(current, forward), cx), cx);
    }

    fn confirm_pill(&self, pal: Pal, window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        let press: crate::ui::components::ClickHandler = std::rc::Rc::new(move |window, cx| {
            if let Some(dialog) = weak.upgrade() {
                dialog.update(cx, |dialog, cx| dialog.confirm(window, cx));
            }
        });
        let keyed = std::rc::Rc::clone(&press);
        track_focus_ring(
            div()
                .rounded_full()
                .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
                    if crate::ui::components::activates(&event.keystroke.key) {
                        keyed(window, cx);
                        cx.stop_propagation();
                    }
                })
                .child(button(
                    "schedule-confirm",
                    if self.editing.is_some() {
                        "Save"
                    } else {
                        "Confirm"
                    },
                    ButtonVariant::Primary,
                    ButtonSize::Sm,
                    pal,
                    Some(press),
                )),
            Some(&self.controls[3]),
            window,
            pal,
        )
        .into_any_element()
    }
}

impl Render for ScheduleDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let pal = theme::pal(cx);
        let pm = self.pm;
        let close = cx.listener(|this: &mut ScheduleDialog, _, window, cx| this.close(window, cx));
        div()
            .id("schedule-scrim")
            .absolute()
            .inset_0()
            .bg(pal.modal_scrim)
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("schedule-card")
                    .w(size::SCHEDULE_CARD().min(window.viewport_size().width - space::LG() * 2.0))
                    .max_h(window.viewport_size().height - size::TITLEBAR() - space::LG() * 2.0)
                    .rounded(radius::MODAL())
                    .bg(pal.bg)
                    .border_1()
                    .border_color(pal.border)
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(header(
                        if self.editing.is_some() {
                            "Edit scheduled time"
                        } else {
                            "Schedule post"
                        },
                        pal,
                        &self.controls[0],
                        window,
                        close,
                    ))
                    .child(self.form(pm, pal, window, cx)),
            )
            .into_any_element()
    }
}

impl ScheduleDialog {
    fn form(
        &self,
        pm: bool,
        pal: Pal,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> impl IntoElement {
        div()
            .id("schedule-form")
            .min_h_0()
            .overflow_y_scroll()
            .px(space::LG())
            .pb(space::LG())
            .flex()
            .flex_col()
            .gap(space::MD())
            .child(field("Date", self.date.clone(), pal))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(space::MD())
                    .child(field("Time", self.time.clone(), pal))
                    .child(meridiem(pm, pal, &self.controls[1..3], window, cx)),
            )
            .child(
                div()
                    .with_text(type_scale::CAPTION())
                    .text_color(pal.fg_secondary)
                    .child(format!("Time zone: {}", local_zone())),
            )
            .when_some(self.error, |el, error| {
                el.child(
                    div()
                        .with_text(type_scale::CAPTION())
                        .text_color(pal.destructive)
                        .child(error),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .child(self.confirm_pill(pal, window, cx)),
            )
    }
}

/// The dialog's title bar: "Schedule post" and a close button.
fn header(
    title: &'static str,
    pal: Pal,
    focus: &FocusHandle,
    window: &Window,
    close: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .h(size::HEADER())
        .flex_shrink_0()
        .px(space::LG())
        .flex()
        .items_center()
        .gap(space::MD())
        .child(track_focus_ring(
            div()
                .id("schedule-close")
                .size(size::ACTION_TARGET())
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |style| style.bg(pal.hover))
                .on_click(close)
                .child(crate::ui::icons::icon_el(
                    crate::ui::icons::Icon::Close,
                    pal.fg,
                    size::COMPOSE_TOOL_GLYPH(),
                )),
            Some(focus),
            window,
            pal,
        ))
        .child(
            div()
                .with_text(type_scale::BODY())
                .font_weight(weight::BOLD)
                .text_color(pal.fg)
                .child(title),
        )
        .into_any_element()
}

/// One labelled field: x-web's caption above an input.
fn field(label: &'static str, input: Entity<TextInput>, pal: Pal) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(space::XXS())
        .child(
            div()
                .with_text(type_scale::CAPTION())
                .text_color(pal.fg_secondary)
                .child(label),
        )
        .child(input)
        .into_any_element()
}

/// The AM/PM pair: two pills, the chosen one filled.
fn meridiem(
    pm: bool,
    pal: Pal,
    stops: &[FocusHandle],
    window: &Window,
    cx: &mut Context<'_, ScheduleDialog>,
) -> AnyElement {
    let mut row = div().flex().gap(space::XXS());
    for (index, label) in ["AM", "PM"].into_iter().enumerate() {
        let selected = (index == 1) == pm;
        row = row.child(track_focus_ring(
            div()
                .id(("schedule-meridiem", index))
                .h(size::BUTTON())
                .px(space::MD())
                .rounded(radius::PILL())
                .border_1()
                .border_color(if selected { pal.fg } else { pal.border })
                .flex()
                .items_center()
                .cursor_pointer()
                .with_text(type_scale::BODY())
                .text_color(if selected { pal.fg } else { pal.fg_secondary })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.pm = index == 1;
                    cx.notify();
                }))
                .child(label),
            stops.get(index),
            window,
            pal,
        ));
    }
    row.into_any_element()
}

impl ScheduleDialog {
    /// Opens the dialog on x-web's default: the next whole hour.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.editing = None;
        self.open_fields(
            default_fields(crate::data::composer::now_secs()),
            window,
            cx,
        );
    }

    fn open_fields(&mut self, fields: Fields, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.date
            .update(cx, |date, cx| date.set_text(fields.date, window, cx));
        self.time
            .update(cx, |time, cx| time.set_text(fields.time, window, cx));
        self.pm = fields.pm;
        self.error = None;
        self.open = true;
        self.return_focus = window.focused(cx);
        self.date.update(cx, |date, cx| date.focus(window, cx));
        cx.notify();
    }

    /// Reads the fields and schedules the composer's draft.
    fn confirm(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let date = self.date.read(cx).text().to_owned();
        let time = self.time.read(cx).text().to_owned();
        let now = crate::data::composer::now_secs();
        let execute_at = match parse_when(&date, &time, self.pm) {
            Ok(seconds) => seconds,
            Err(reason) => {
                self.error = Some(reason);
                cx.notify();
                return;
            }
        };
        if let Some(problem) = crate::data::composer::schedule_problem(execute_at, now) {
            self.error = Some(problem);
            cx.notify();
            return;
        }
        self.error = None;
        if let Some(row) = self.editing.clone() {
            if super::scheduled_posts::move_time(row, execute_at, cx) {
                self.close(window, cx);
            } else {
                self.error = Some("This post is no longer available to reschedule.");
                cx.notify();
            }
            return;
        }
        let Some(shell) = cx
            .try_global::<crate::shell::ShellHandle>()
            .map(|handle| handle.0.clone())
        else {
            return;
        };
        shell.update(cx, |this, cx| this.schedule_compose(execute_at, cx));
        self.close(window, cx);
    }
}

/// The dialog's opening values: the next whole hour, local time.
struct Fields {
    date: String,
    time: String,
    pm: bool,
}

/// x-web's opening date and time, as its two fields show them.
fn default_fields(now: i64) -> Fields {
    let next_hour = now.saturating_add(3600) / 3600 * 3600;
    fields_at(next_hour)
}

fn fields_at(execute_at: i64) -> Fields {
    let at = chrono::DateTime::from_timestamp(execute_at, 0)
        .map_or_else(chrono::Local::now, |utc| utc.with_timezone(&chrono::Local));
    Fields {
        date: at.format("%m/%d/%Y").to_string(),
        time: at.format("%-I:%M").to_string(),
        pm: at.format("%p").to_string() == "PM",
    }
}
/// The account's offset from UTC right now, in seconds.
fn local_offset_secs() -> i64 {
    use chrono::Offset as _;
    i64::from(chrono::Local::now().offset().fix().local_minus_utc())
}

/// The "Time zone" line: the local offset as `GMT+HH:MM`, where x-web names
/// the browser's zone (this app has no IANA zone name to show).
fn local_zone() -> String {
    let offset = local_offset_secs();
    let sign = if offset < 0 { '-' } else { '+' };
    let minutes = offset.abs() / 60;
    format!("GMT{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

/// Reads x-web's two fields into epoch seconds: `MM/DD/YYYY`, a 12-hour
/// `H:MM`/`HH:MM` and the AM/PM choice, in the local zone.
fn parse_when(date: &str, time: &str, pm: bool) -> Result<i64, &'static str> {
    let date = date.trim();
    let parts: Vec<&str> = date.split('/').collect();
    let [month, day, year] = parts.as_slice() else {
        return Err(UNREADABLE);
    };
    let month = month.parse::<u32>().map_err(|_| UNREADABLE)?;
    let day = day.parse::<u32>().map_err(|_| UNREADABLE)?;
    let year = year.parse::<i32>().map_err(|_| UNREADABLE)?;
    let time = time.trim();
    let (hour, minute) = time.split_once(':').ok_or(UNREADABLE)?;
    let hour = hour.parse::<u32>().map_err(|_| UNREADABLE)?;
    let minute = minute.parse::<u32>().map_err(|_| UNREADABLE)?;
    if !(1..=12).contains(&hour) || minute > 59 {
        return Err(UNREADABLE);
    }
    let hour = match (hour, pm) {
        (12, false) => 0,
        (12, true) => 12,
        (hour, true) => hour + 12,
        (hour, false) => hour,
    };
    let naive = chrono::NaiveDate::from_ymd_opt(year, month, day)
        .ok_or(UNREADABLE)?
        .and_hms_opt(hour, minute, 0)
        .ok_or(UNREADABLE)?;
    let local = chrono::Local
        .from_local_datetime(&naive)
        .single()
        .ok_or(UNREADABLE)?;
    Ok(local.timestamp())
}

/// Opens the dialog; a no-op before the shell installs it.
pub fn open(window: &mut Window, cx: &mut App) {
    let Some(dialog) = cx
        .try_global::<ScheduleDialogHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    dialog.update(cx, |dialog, cx| dialog.open(window, cx));
}

/// Opens the schedule editor on the post's saved local time.
pub(super) fn edit_time(row: &crate::data::ScheduledPost, window: &mut Window, cx: &mut App) {
    if let Some(dialog) = cx
        .try_global::<ScheduleDialogHandle>()
        .map(|handle| handle.0.clone())
    {
        dialog.update(cx, |dialog, cx| {
            dialog.editing = Some(row.clone());
            dialog.open_fields(fields_at(row.execute_at), window, cx);
        });
    }
}

/// Closes the dialog if it is up; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(dialog) = cx
        .try_global::<ScheduleDialogHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if !dialog.read(cx).is_open() {
        return false;
    }
    super::with_compose_window(cx, move |window, cx| {
        dialog.update(cx, |dialog, cx| dialog.close(window, cx));
    });
    true
}

/// Traps Tab in the schedule dialog before the composer can handle it.
pub fn focus_step(forward: bool, cx: &mut App) -> bool {
    let Some(dialog) = cx
        .try_global::<ScheduleDialogHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if !dialog.read(cx).is_open() {
        return false;
    }
    super::with_compose_window(cx, move |window, cx| {
        dialog.update(cx, |dialog, cx| dialog.step(forward, window, cx));
    });
    true
}

#[cfg(test)]
mod tests {
    use super::{Stop, UNREADABLE, default_fields, fields_at, local_zone, next_stop, parse_when};

    #[test]
    fn an_existing_time_is_shown_and_parsed_in_the_same_local_zone() {
        let saved = 1_800_000_000;
        let fields = fields_at(saved);
        assert_eq!(parse_when(&fields.date, &fields.time, fields.pm), Ok(saved));
    }

    #[test]
    fn tab_visits_time_and_meridiem_then_wraps_from_confirm_to_close() {
        let stops = [
            Stop::Close,
            Stop::Date,
            Stop::Time,
            Stop::Am,
            Stop::Pm,
            Stop::Confirm,
            Stop::Close,
        ];
        for pair in stops.windows(2) {
            assert_eq!(next_stop(Some(pair[0]), true), pair[1]);
            assert_eq!(next_stop(Some(pair[1]), false), pair[0]);
        }
    }

    #[test]
    fn the_opening_fields_are_an_hour_ahead_and_whole() {
        // 12:34:56 UTC on 1 Dec 2026.
        let fields = default_fields(1_796_003_696);
        assert!(fields.date.ends_with("/2026"), "{}", fields.date);
        assert!(fields.time.ends_with(":00"), "{}", fields.time);
        assert!(
            !fields.time.starts_with('0'),
            "x-web prints 1:00, not 01:00"
        );
    }

    #[test]
    fn a_twelve_hour_time_maps_onto_the_clock() {
        let date = "12/01/2026";
        let am = parse_when(date, "12:00", false).expect("midnight");
        let pm = parse_when(date, "12:00", true).expect("noon");
        assert_eq!(pm - am, 12 * 60 * 60, "noon is twelve hours after midnight");
        let one = parse_when(date, "1:00", false).expect("one");
        let thirteen = parse_when(date, "1:00", true).expect("thirteen");
        assert_eq!(thirteen - one, 12 * 60 * 60);
    }

    #[test]
    fn a_field_that_cannot_be_read_is_refused() {
        assert_eq!(parse_when("", "1:00", false), Err(UNREADABLE));
        assert_eq!(parse_when("12/01/2026", "", false), Err(UNREADABLE));
        assert_eq!(parse_when("12-01-2026", "1:00", false), Err(UNREADABLE));
        assert_eq!(parse_when("13/01/2026", "1:00", false), Err(UNREADABLE));
        assert_eq!(parse_when("12/01/2026", "13:00", false), Err(UNREADABLE));
        assert_eq!(parse_when("12/01/2026", "1:75", false), Err(UNREADABLE));
    }

    #[test]
    fn the_zone_line_is_the_local_offset() {
        let zone = local_zone();
        assert!(
            zone.starts_with("GMT+") || zone.starts_with("GMT-"),
            "{zone}"
        );
        assert_eq!(zone.len(), 9, "GMT+HH:MM, got {zone}");
    }
}
