//! x-web's Edit profile modal: the profile fields, image overlays and Save.
//!
//! The shell installs one modal next to the compose sheet. Opening it seeds the
//! four text fields from the signed-in account; the sheet draws a 600px card
//! over a scrim, and Save hands the fields and any picked pictures to the
//! service's `save_profile`: each picture goes through x-web's chunked media
//! upload and its avatar/banner write first, then the text fields are posted,
//! and the sheet shows the step under its title while that runs.

use chrono::Datelike as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Global, KeyBinding, ObjectFit,
    Pixels, Render, Subscription, Window, actions, div, img, prelude::*,
};

use super::{confirm, edit_photos, toast};
use std::rc::Rc;

use crate::api::{BirthdateUpdate, ProfileUpdate};
use crate::data::models::BirthdayVisibility;
use crate::data::{User, fixtures};
use crate::service::{self, ProfileOutcome, SaveStage, ServiceEvent, ServiceEventBus};
use crate::ui::components::ClickHandler;
use crate::ui::components::avatar::avatar;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::input::{InputEvent, TextInput};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle};

/// How far a banner or avatar control dims under the pointer.
const IMAGE_CONTROL_HOVER: f32 = 0.88;

/// The sheet's Tab stops, in x-web's reading order: the banner's camera, the
/// avatar's camera, the four text fields, Birth date, Save and the close
/// button. They sit above the profile page's band (500..515) and below the
/// timeline rows (1000).
pub(crate) const STOP_BANNER_CAMERA: isize = 600;
pub(crate) const STOP_AVATAR_CAMERA: isize = 601;
pub(crate) const STOP_NAME: isize = 602;
pub(crate) const STOP_BIO: isize = 603;
pub(crate) const STOP_LOCATION: isize = 604;
pub(crate) const STOP_WEBSITE: isize = 605;
pub(crate) const STOP_BIRTH: isize = 606;
pub(crate) const STOP_SAVE: isize = 607;
pub(crate) const STOP_CLOSE: isize = 608;

/// The date-of-birth page's controls, in x-web's order: the three date parts,
/// then the two audience rows.
pub(crate) const STOP_BIRTH_MONTH: isize = 620;
pub(crate) const STOP_BIRTH_DAY: isize = 621;
pub(crate) const STOP_BIRTH_YEAR: isize = 622;
pub(crate) const STOP_BIRTH_VISIBILITY: isize = 623;
pub(crate) const STOP_BIRTH_YEAR_VISIBILITY: isize = 624;

/// The oldest year the page offers (X's own rows stop at the century's edge;
/// 1900 covers every account this client can meet).
const FIRST_BIRTH_YEAR: u16 = 1900;
/// Below this age x-web keeps the birth year to the account alone: the year's
/// audience is forced to Only you.
const ADULT_AGE: i32 = 18;

/// The only audience a minor's birth year may carry.
const MINOR_YEAR_AUDIENCES: [BirthdayVisibility; 1] = [BirthdayVisibility::OnlyYou];

/// The key context the date page owns while one of its controls has focus.
const BIRTH_CONTEXT: &str = "edit_birth";

actions!(
    edit_profile,
    [
        /// Down/Up move the open picker's highlight.
        BirthNext,
        BirthPrevious,
        /// Enter or Space opens the focused picker, or takes its highlight.
        BirthPick,
        /// Escape closes the open picker, or leaves the page.
        BirthClose
    ]
);

/// The date page's controls, each owning a picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BirthField {
    Month,
    Day,
    Year,
    Visibility,
    YearVisibility,
}

impl BirthField {
    /// The page's stops, in the order Tab walks them.
    fn stops() -> [isize; 6] {
        [
            STOP_CLOSE,
            STOP_BIRTH_MONTH,
            STOP_BIRTH_DAY,
            STOP_BIRTH_YEAR,
            STOP_BIRTH_VISIBILITY,
            STOP_BIRTH_YEAR_VISIBILITY,
        ]
    }

    /// The control a page stop focuses.
    fn from_stop(stop: isize) -> Option<Self> {
        match stop {
            STOP_BIRTH_MONTH => Some(Self::Month),
            STOP_BIRTH_DAY => Some(Self::Day),
            STOP_BIRTH_YEAR => Some(Self::Year),
            STOP_BIRTH_VISIBILITY => Some(Self::Visibility),
            STOP_BIRTH_YEAR_VISIBILITY => Some(Self::YearVisibility),
            _ => None,
        }
    }
}

/// The date-of-birth page's draft, seeded from the account and saved with the
/// sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BirthDraft {
    month: Option<u8>,
    day: Option<u8>,
    year: Option<u16>,
    visibility: BirthdayVisibility,
    year_visibility: BirthdayVisibility,
    /// Set by the page's Remove row; the save then sends x-web's three zeros.
    removed: bool,
}

impl Default for BirthDraft {
    fn default() -> Self {
        Self {
            month: None,
            day: None,
            year: None,
            // x-web's empty draft: the month and day are visible to mutual
            // follows, the year to the account alone.
            visibility: BirthdayVisibility::MutualFollow,
            year_visibility: BirthdayVisibility::OnlyYou,
            removed: false,
        }
    }
}

impl BirthDraft {
    /// The account's own date, or x-web's empty draft.
    fn from_account(account: &User) -> Self {
        match account.birthday {
            Some(birthday) => Self {
                month: birthday.month_day.map(|(month, _)| month),
                day: birthday.month_day.map(|(_, day)| day),
                year: birthday.year,
                visibility: birthday.visibility,
                year_visibility: birthday.year_visibility,
                removed: false,
            },
            None => Self::default(),
        }
    }

    /// The date, when all three parts are chosen.
    fn date(&self) -> Option<(u8, u8, u16)> {
        Some((self.month?, self.day?, self.year?))
    }

    /// Whether only some of the three parts are chosen; x-web blocks the save
    /// then (its Please enter a valid date line).
    fn partial(&self) -> bool {
        let set = u8::from(self.month.is_some())
            + u8::from(self.day.is_some())
            + u8::from(self.year.is_some());
        set != 0 && set != 3
    }

    /// The birthdate the save posts, when the draft names one or removed it.
    fn update(&self) -> Option<BirthdateUpdate> {
        if self.removed {
            return Some(BirthdateUpdate::Remove);
        }
        self.date().map(|(month, day, year)| BirthdateUpdate::Set {
            day,
            month,
            year,
            visibility: self.visibility,
            year_visibility: self.year_visibility,
        })
    }

    /// Whether the draft asks X to change the account's date.
    fn changed(&self, account: &User) -> bool {
        match (self.removed, account.birthday) {
            (true, Some(_)) => true,
            (true, None) => false,
            (false, None) => self.date().is_some(),
            (false, Some(birthday)) => match self.date() {
                Some((month, day, year)) => {
                    Some((month, day)) != birthday.month_day
                        || Some(year) != birthday.year
                        || self.visibility != birthday.visibility
                        || self.year_visibility != birthday.year_visibility
                }
                None => false,
            },
        }
    }
}

/// Whether a birth-date draft can be saved as a calendar date on the given day.
fn valid_birth_date(draft: &BirthDraft, today: chrono::NaiveDate) -> bool {
    if draft.removed || draft.date().is_none() {
        return !draft.partial();
    }
    let Some((month, day, year)) = draft.date() else {
        return !draft.partial();
    };
    if year < 1900 {
        return false;
    }
    chrono::NaiveDate::from_ymd_opt(i32::from(year), u32::from(month), u32::from(day))
        .is_some_and(|date| date <= today)
}

/// The grow weight for a date selector at a text scale.
fn birth_picker_grow_for(field: BirthField, scale: f32) -> f32 {
    if field == BirthField::Month && scale >= 1.25 {
        1.5
    } else {
        1.0
    }
}

/// The days in a month, with February following the chosen year.
fn days_in_month(month: u8, year: Option<u16>) -> u8 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 => match year {
            Some(year) if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
            _ => 28,
        },
        _ => 31,
    }
}

/// Whether a date is younger than x-web's adult age on `today`; a minor's
/// birth year can only be Only you.
fn under_age(birth: (u16, u8, u8), today: chrono::NaiveDate) -> bool {
    let (year, month, day) = birth;
    let Some(birthday) =
        chrono::NaiveDate::from_ymd_opt(i32::from(year), u32::from(month), u32::from(day))
    else {
        return false;
    };
    let mut age = today.year() - birthday.year();
    if (today.month(), today.day()) < (birthday.month(), birthday.day()) {
        age -= 1;
    }
    age < ADULT_AGE
}

/// The sheet-level Escape outcome, separated so its discard path is table-testable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EscapeDisposition {
    DismissConfirmation,
    BackToSheet,
    AskDiscard,
    Close,
}

fn escape_disposition(
    confirmation_open: bool,
    birth_page: bool,
    changed: bool,
) -> EscapeDisposition {
    if confirmation_open {
        EscapeDisposition::DismissConfirmation
    } else if birth_page {
        EscapeDisposition::BackToSheet
    } else if changed {
        EscapeDisposition::AskDiscard
    } else {
        EscapeDisposition::Close
    }
}

/// What a key does on the date-of-birth page: Escape (and the header's back
/// arrow) returns to the sheet, and Tab stays on the page's only stop instead
/// of walking the sheet behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PageKey {
    /// Back to the sheet, onto the Birth date row that opened the page.
    Back,
    /// Tab and Shift-Tab stay where they are.
    Trap,
}

/// The date-of-birth page's own keys; the rest belong to the sheet or the app.
fn page_key(key: &str) -> Option<PageKey> {
    match key {
        "escape" => Some(PageKey::Back),
        _ if crate::ui::components::traps_tab(key) => Some(PageKey::Trap),
        _ => None,
    }
}

/// The sheet's Tab order as tab indices, in x-web's reading order.
fn sheet_stops() -> [isize; 9] {
    [
        STOP_BANNER_CAMERA,
        STOP_AVATAR_CAMERA,
        STOP_NAME,
        STOP_BIO,
        STOP_LOCATION,
        STOP_WEBSITE,
        STOP_BIRTH,
        STOP_SAVE,
        STOP_CLOSE,
    ]
}

/// The next stop from `current`, wrapping at both ends. A focus that is not one
/// of the sheet's stops (the sheet just opened, or the page behind it) enters
/// at the first stop going forward and the last going back.
fn next_stop(current: isize, forward: bool) -> isize {
    next_stop_in(&sheet_stops(), current, forward)
}

/// The same walk over any stop list; a focus outside it enters at the near
/// end, and both ends wrap.
fn next_stop_in(stops: &[isize], current: isize, forward: bool) -> isize {
    let here = stops.iter().position(|stop| *stop == current);
    match (here, forward) {
        (Some(ix), true) => stops[(ix + 1) % stops.len()],
        (Some(ix), false) => stops[(ix + stops.len() - 1) % stops.len()],
        (None, true) => stops[0],
        (None, false) => stops[stops.len() - 1],
    }
}

/// A handler that opens the sheet's picker for the avatar or the banner.
fn pick_handler(weak: gpui::WeakEntity<EditProfileModal>, banner: bool) -> ClickHandler {
    Rc::new(move |window, cx| {
        if let Some(modal) = weak.upgrade() {
            modal.update(cx, |this, cx| this.pick_photo(banner, window, cx));
        }
    })
}

/// A handler that clears the sheet's banner.
fn remove_handler(weak: gpui::WeakEntity<EditProfileModal>) -> ClickHandler {
    Rc::new(move |_, cx| {
        if let Some(modal) = weak.upgrade() {
            modal.update(cx, EditProfileModal::remove_banner);
        }
    })
}

/// The three picture actions the sheet's controls run.
struct PhotoActions {
    /// The avatar camera.
    pick_avatar: ClickHandler,
    /// The banner camera and edit controls.
    pick_banner: ClickHandler,
    /// The banner's remove control.
    remove_banner: ClickHandler,
}

/// Character budgets, from x-web's edit profile form.
const NAME_MAX: usize = 50;
/// Bio budget.
const BIO_MAX: usize = 160;
/// Location budget.
const LOCATION_MAX: usize = 30;
/// Website budget.
const WEBSITE_MAX: usize = 100;

/// How many characters may be left before a field shows its counter, matching
/// the way the composer only counts down near the limit.
const COUNTER_THRESHOLD: usize = 20;

/// x-web halves the opacity of a pill that cannot be pressed.
const DISABLED_OPACITY: f32 = 0.5;

/// The four text fields of the open sheet.
struct Fields {
    name: Entity<TextInput>,
    bio: Entity<TextInput>,
    location: Entity<TextInput>,
    website: Entity<TextInput>,
}

impl Fields {
    /// Builds the inputs for an account, each with its web budget.
    fn new(account: &User, cx: &mut Context<'_, EditProfileModal>) -> Self {
        let bio = account.bio.clone().unwrap_or_default();
        // The sheet draws its own labels, so the inputs carry no placeholder,
        // and its fields use x-web's 17px value size instead of the composer's.
        let style = tokens::type_scale::BODY_LARGE();
        Self {
            name: cx.new(|cx| {
                TextInput::new(cx, "")
                    .text_style(style)
                    .max_len(Some(NAME_MAX))
                    .tab_index(STOP_NAME)
                    .with_text(account.name.clone())
            }),
            bio: cx.new(|cx| {
                TextInput::new(cx, "")
                    .text_style(style)
                    .multiline(true)
                    .max_len(Some(BIO_MAX))
                    .tab_index(STOP_BIO)
                    .with_text(bio)
            }),
            location: cx.new(|cx| {
                TextInput::new(cx, "")
                    .text_style(style)
                    .max_len(Some(LOCATION_MAX))
                    .tab_index(STOP_LOCATION)
                    .with_text(account.location.clone().unwrap_or_default())
            }),
            website: cx.new(|cx| {
                TextInput::new(cx, "")
                    .text_style(style)
                    .max_len(Some(WEBSITE_MAX))
                    .tab_index(STOP_WEBSITE)
                    .with_text(account.url.clone().unwrap_or_default())
            }),
        }
    }

    /// The inputs in form order, for subscribing to all of them at once.
    fn all(&self) -> [&Entity<TextInput>; 4] {
        [&self.name, &self.bio, &self.location, &self.website]
    }
}

/// The edit profile sheet; the shell owns one instance.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is independent: open, saving, banner cleared, which page"
)]
pub struct EditProfileModal {
    open: bool,
    account: Option<User>,
    fields: Option<Fields>,
    subscriptions: Vec<Subscription>,
    saving: bool,
    /// The avatar picture the viewer picked, decoded for the sheet.
    picked_avatar: Option<edit_photos::PickedPhoto>,
    /// The banner picture the viewer picked.
    picked_banner: Option<edit_photos::PickedPhoto>,
    /// Whether the banner was cleared in this sheet.
    banner_removed: bool,
    /// The step the running save is on, for the header's progress line.
    stage: Option<SaveStage>,
    /// Whether the sheet shows the date-of-birth page the Birth date row opens.
    birth_page: bool,
    /// The next frame's focus request, for a page change whose target only
    /// paints on that frame (the date-of-birth page's back arrow and the
    /// Birth date row it returns to).
    pending_focus: Option<FocusHandle>,
    /// The sheet's keyboard stops for the controls that have no entity of
    /// their own (see `sheet_stops`); the text fields carry their own.
    banner_focus: FocusHandle,
    avatar_focus: FocusHandle,
    birth_focus: FocusHandle,
    save_focus: FocusHandle,
    close_focus: FocusHandle,
    /// The date-of-birth page's draft, its open picker and the highlight the
    /// picker keys move.
    birth: BirthDraft,
    birth_open: Option<BirthField>,
    birth_scroll: gpui::ScrollHandle,
    birth_highlight: usize,
    /// Whether the last save found a half-filled date (x-web's invalid line).
    birth_error: bool,
    birth_month_focus: FocusHandle,
    birth_day_focus: FocusHandle,
    birth_year_focus: FocusHandle,
    birth_visibility_focus: FocusHandle,
    birth_year_visibility_focus: FocusHandle,
}

impl EditProfileModal {
    /// A modal with nothing open.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            open: false,
            account: None,
            fields: None,
            subscriptions: Vec::new(),
            saving: false,
            picked_avatar: None,
            picked_banner: None,
            banner_removed: false,
            stage: None,
            birth_page: false,
            pending_focus: None,
            banner_focus: crate::ui::focus::handle(cx, "edit-banner-camera", STOP_BANNER_CAMERA),
            avatar_focus: crate::ui::focus::handle(cx, "edit-avatar-camera", STOP_AVATAR_CAMERA),
            birth_focus: crate::ui::focus::handle(cx, "edit-birth-date", STOP_BIRTH),
            birth: BirthDraft::default(),
            birth_open: None,
            birth_scroll: gpui::ScrollHandle::new(),
            birth_highlight: 0,
            birth_error: false,
            birth_month_focus: crate::ui::focus::handle(cx, "edit-birth-month", STOP_BIRTH_MONTH),
            birth_day_focus: crate::ui::focus::handle(cx, "edit-birth-day", STOP_BIRTH_DAY),
            birth_year_focus: crate::ui::focus::handle(cx, "edit-birth-year", STOP_BIRTH_YEAR),
            birth_visibility_focus: crate::ui::focus::handle(
                cx,
                "edit-birth-visibility",
                STOP_BIRTH_VISIBILITY,
            ),
            birth_year_visibility_focus: crate::ui::focus::handle(
                cx,
                "edit-birth-year-visibility",
                STOP_BIRTH_YEAR_VISIBILITY,
            ),
            save_focus: crate::ui::focus::handle(cx, "edit-profile-save", STOP_SAVE),
            close_focus: crate::ui::focus::handle(cx, "edit-profile-close", STOP_CLOSE),
        }
    }

    /// Opens the sheet, seeding the fields from the signed-in account.
    #[expect(
        clippy::too_many_lines,
        reason = "the sheet's opening seeds every page and capture aid in one place"
    )]
    fn open_sheet(&mut self, cx: &mut Context<'_, Self>) {
        let account = service::viewer(cx).unwrap_or_else(fixtures::me);
        let fields = Fields::new(&account, cx);
        let mut subscriptions = Vec::new();
        if let Some(bus) = service::bus(cx) {
            subscriptions.push(cx.subscribe(&bus, Self::on_service_event));
        }
        for input in fields.all() {
            subscriptions.push(cx.subscribe(
                input,
                |this, _, event: &InputEvent, cx| match event {
                    // Escape in a field closes the sheet, like x-web's dialog;
                    // an open discard question takes the key first.
                    InputEvent::Escape => {
                        if confirm::is_open(cx) {
                            confirm::dismiss(cx);
                        } else {
                            this.close(cx);
                        }
                    }
                    // Every other event changes the counters and whether Save
                    // is live.
                    _ => cx.notify(),
                },
            ));
        }
        self.fields = Some(fields);
        self.birth = BirthDraft::from_account(&account);
        self.birth_open = None;
        self.birth_highlight = 0;
        self.birth_error = false;
        // A capture cannot click a picker open: `XRS_BIRTH_PICKER=month|day|
        // year|visibility|year_visibility` opens that one for the shot.
        self.birth_open = match crate::dev_aid::value("XRS_BIRTH_PICKER").as_deref() {
            Some("month") => Some(BirthField::Month),
            Some("day") => Some(BirthField::Day),
            Some("year") => Some(BirthField::Year),
            Some("visibility") => Some(BirthField::Visibility),
            Some("year_visibility") => Some(BirthField::YearVisibility),
            _ => None,
        };
        if let Some(field) = self.birth_open {
            self.birth_highlight = self.birth_selected(field).unwrap_or(0);
        }
        self.account = Some(account);
        self.subscriptions = subscriptions;
        self.open = true;
        self.saving = false;
        self.picked_avatar = None;
        self.picked_banner = None;
        self.banner_removed = false;
        self.stage = None;
        // A screenshot run can open the date-of-birth page directly
        // (XRS_OPEN_BIRTH=1), since a capture cannot click the row.
        self.birth_page = crate::dev_aid::aid("XRS_OPEN_BIRTH").is_some();
        if self.birth_page {
            self.pending_focus = Some(self.close_focus.clone());
        }
        // Screenshot aids: seed a picked picture straight from a path
        // (XRS_PHOTO_AVATAR / XRS_PHOTO_BANNER) and, when asked, open the
        // native picker once (XRS_PHOTO_DIALOG=avatar|banner).
        let backdrop = edit_photos::color_bytes(theme::pal(cx).bg);
        if let Some(path) = crate::dev_aid::aid("XRS_PHOTO_AVATAR")
            && let Ok(photo) = edit_photos::load_photo(std::path::Path::new(&path), false, backdrop)
        {
            self.picked_avatar = Some(photo);
        }
        if let Some(path) = crate::dev_aid::aid("XRS_PHOTO_BANNER")
            && let Ok(photo) = edit_photos::load_photo(std::path::Path::new(&path), true, backdrop)
        {
            self.picked_banner = Some(photo);
        }
        Self::apply_capture_aids(cx);
        // A screenshot run may press Save once, from a task, so the save path
        // can be exercised without synthetic input (fixtures mode only in
        // practice: a live run would send the edit).
        if crate::dev_aid::value("XRS_EDIT_SAVE").is_some_and(|value| value.trim() == "1") {
            log::info!("edit profile save aid armed");
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(400))
                    .await;
                this.update(cx, |modal, cx| {
                    log::info!(
                        "edit profile save aid: firing (saving={}, fields={})",
                        modal.saving,
                        modal.fields.is_some()
                    );
                    if !modal.saving {
                        modal.save(cx);
                    }
                })
                .ok();
            })
            .detach();
        }
        // A screenshot run may ask for the native picker once; it is opened
        // from a task, never from draw, because the dialog runs its own modal
        // message loop and a nested paint would re-enter the render.
        if let Some(which) = crate::dev_aid::value("XRS_PHOTO_DIALOG") {
            log::info!("photo picker aid armed for {which}");
            let banner = which == "banner";
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(400))
                    .await;
                this.update(cx, |modal, cx| modal.open_picker_aid(banner, cx))
                    .ok();
            })
            .detach();
        }
        cx.notify();
    }

    /// The sheet's state aids for captures: focus a field
    /// (`XRS_EDIT_FOCUS=name|bio|location|website`), seed every field a few
    /// characters short of its limit so the counters show
    /// (`XRS_EDIT_COUNT=1`), and raise the discard question over the sheet
    /// (`XRS_EDIT_DISCARD=1`). A capture cannot type or click.
    fn apply_capture_aids(cx: &mut Context<'_, Self>) {
        let focus = crate::dev_aid::value("XRS_EDIT_FOCUS");
        let count = crate::dev_aid::aid("XRS_EDIT_COUNT").is_some();
        let discard = crate::dev_aid::aid("XRS_EDIT_DISCARD").is_some();
        if !count && focus.is_none() && !discard {
            return;
        }
        // The sheet is opened from the shell's render, which has no active
        // window to focus through, so the aids run from a task once the window
        // is up (the same way the save and picker aids do).
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(400))
                .await;
            this.update(cx, |modal, cx| {
                modal.apply_capture_aids_now(focus, count, discard, cx);
            })
            .ok();
        })
        .detach();
    }

    /// The window-side half of `apply_capture_aids`.
    fn apply_capture_aids_now(
        &mut self,
        focus: Option<String>,
        count: bool,
        discard: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(window) = cx.active_window() else {
            return;
        };
        let Some(fields) = self.fields.as_ref() else {
            return;
        };
        // The discard capture only needs one field to differ from the account.
        let bio_text = if discard && !count {
            String::from("Offline edit")
        } else {
            "B".repeat(155)
        };
        let inputs = [
            ("name", fields.name.clone(), "N".repeat(45)),
            ("bio", fields.bio.clone(), bio_text),
            ("location", fields.location.clone(), "L".repeat(26)),
            ("website", fields.website.clone(), "w".repeat(95)),
        ];
        let focus = focus.unwrap_or_default();
        drop(window.update(cx, |_, window, cx| {
            for (which, input, text) in inputs {
                let seeding = count || (discard && which == "bio");
                if !seeding {
                    if focus == which {
                        input.update(cx, |input, cx| input.focus(window, cx));
                    }
                    continue;
                }
                input.update(cx, |input, cx| {
                    input.set_text(text, window, cx);
                    if focus == which {
                        input.focus(window, cx);
                    }
                });
            }
        }));
        if discard {
            // One field differs from the account, so closing asks first.
            self.close(cx);
        }
    }

    /// Closes the sheet once X stored the edit; a failure keeps it open.
    fn on_service_event(
        &mut self,
        _bus: Entity<ServiceEventBus>,
        event: &ServiceEvent,
        cx: &mut Context<'_, Self>,
    ) {
        match event {
            ServiceEvent::ProfileProgress { stage } => {
                self.stage = Some(*stage);
            }
            ServiceEvent::Profile { outcome } => {
                self.saving = false;
                self.stage = None;
                match outcome {
                    ProfileOutcome::Saved => self.open = false,
                    ProfileOutcome::Failed(reason) => {
                        log::warn!("profile save failed: {reason}");
                        toast::show_message(cx, "Couldn't save your profile. Try again.");
                    }
                }
            }
            _ => return,
        }
        cx.notify();
    }

    /// Saves the sheet: a half-filled date blocks it (x-web's invalid line),
    /// a new date asks x-web's Confirm date of birth? first, and everything
    /// else goes straight to the service.
    fn save(&mut self, cx: &mut Context<'_, Self>) {
        if !valid_birth_date(&self.birth, chrono::Utc::now().date_naive()) {
            self.birth_error = true;
            cx.notify();
            return;
        }
        self.birth_error = false;
        let changed = self
            .account
            .as_ref()
            .is_some_and(|account| self.birth.changed(account));
        if changed && self.birth.date().is_some() {
            let weak = cx.entity().downgrade();
            confirm::ask_custom(
                "Confirm date of birth?",
                None,
                "Cancel",
                "Confirm",
                false,
                move |cx| {
                    if let Some(modal) = weak.upgrade() {
                        modal.update(cx, EditProfileModal::save_now);
                    }
                },
                cx,
            );
            return;
        }
        self.save_now(cx);
    }

    /// Posts the fields and pictures the sheet holds.
    fn save_now(&mut self, cx: &mut Context<'_, Self>) {
        let Some(fields) = self.fields.as_ref() else {
            return;
        };
        let text = |input: &Entity<TextInput>| input.read(cx).text();
        let update = update_from_texts(
            text(&fields.name),
            text(&fields.bio),
            text(&fields.location),
            text(&fields.website),
            self.birth.update(),
        );
        if update.name.is_empty() || self.saving {
            log::info!(
                "edit profile save skipped: name empty={} saving={}",
                update.name.is_empty(),
                self.saving
            );
            return;
        }
        // Re-encode the picked pictures as the JPEGs the uploads carry; a
        // picture that cannot be re-read keeps the sheet open instead of
        // half-saving the profile. The plan is logged before it runs so a
        // failed save leaves a record of what it would have sent.
        let avatar = self
            .picked_avatar
            .as_ref()
            .and_then(|photo| edit_photos::encode_upload(photo, false));
        let banner = self
            .picked_banner
            .as_ref()
            .and_then(|photo| edit_photos::encode_upload(photo, true));
        if (self.picked_avatar.is_some() && avatar.is_none())
            || (self.picked_banner.is_some() && banner.is_none())
        {
            toast::show_message(cx, "That picture couldn't be prepared");
            return;
        }
        for (upload, is_banner) in [(avatar.as_ref(), false), (banner.as_ref(), true)] {
            if let Some(upload) = upload {
                let sequence = edit_photos::upload_sequence(upload, "(pending)", is_banner);
                log::info!(
                    "profile photo save: {} bytes of {}, INIT + {} APPEND + FINALIZE + publish",
                    upload.bytes.len(),
                    upload.media_type,
                    sequence.appends.len(),
                );
            }
        }
        self.saving = true;
        let remove_banner = self.banner_removed;
        let bytes = |upload: Option<edit_photos::PhotoUpload>| upload.map(|upload| upload.bytes);
        service::save_profile(update, bytes(avatar), bytes(banner), remove_banner, cx);
        cx.notify();
    }

    /// The page's Remove row: x-web's Remove birth date? question, then the
    /// draft is emptied and the save posts its three zeros.
    fn remove_birth(cx: &mut Context<'_, Self>) {
        let weak = cx.entity().downgrade();
        confirm::ask(
            "Remove birth date?",
            Some("This will remove it from your profile."),
            "Remove",
            true,
            move |cx| {
                if let Some(modal) = weak.upgrade() {
                    modal.update(cx, |this, cx| {
                        this.birth = BirthDraft {
                            removed: true,
                            ..BirthDraft::default()
                        };
                        this.birth_open = None;
                        this.birth_error = false;
                        cx.notify();
                    });
                }
            },
            cx,
        );
    }

    /// Gives the month enough room to stay on one line at larger text sizes.
    fn birth_picker_grow(field: BirthField) -> f32 {
        birth_picker_grow_for(field, tokens::text_scale())
    }

    /// The date-of-birth page: x-web's two sentences, the three date
    /// selectors, the who-sees rows and the remove row.
    #[expect(
        clippy::too_many_lines,
        reason = "the page is one column of copy, selectors, audiences and a remove row"
    )]
    fn birth_body(&mut self, window: &Window, cx: &mut Context<'_, Self>, pal: Pal) -> AnyElement {
        let month = self.birth.month.map(month_name).map(str::to_owned);
        let day = self.birth.day.map(|day| day.to_string());
        let year = self.birth.year.map(|year| year.to_string());
        let date_row = div()
            .flex()
            .items_start()
            .gap(tokens::space::MD())
            .child(self.birth_picker(BirthField::Month, "Month", month, false, window, cx, pal))
            .child(self.birth_picker(BirthField::Day, "Day", day, false, window, cx, pal))
            .child(self.birth_picker(BirthField::Year, "Year", year, false, window, cx, pal));
        let mut body = div()
            .id("edit-birth-body")
            .key_context(BIRTH_CONTEXT)
            .on_action(cx.listener(|this, _: &BirthNext, _, cx| this.birth_step(1, cx)))
            .on_action(cx.listener(|this, _: &BirthPrevious, _, cx| this.birth_step(-1, cx)))
            .on_action(cx.listener(|this, _: &BirthPick, _, cx| this.birth_pick(cx)))
            .on_action(cx.listener(|this, _: &BirthClose, _, cx| this.birth_close(cx)))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(tokens::space::LG())
            .px(tokens::space::LG())
            .py(tokens::space::LG())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(tokens::space::MD())
                    .with_text(tokens::type_scale::BODY())
                    .text_color(pal.fg_secondary)
                    .child(
                        "This can only be changed a few times. Make sure you enter the age of \
                         the person using the account.",
                    )
                    .child(
                        "This should be the date of birth of the person using the account. Even \
                         if you are making an account for your business, event, or cat.",
                    ),
            )
            .child(date_row)
            .child(
                div()
                    .with_text(tokens::type_scale::TITLE())
                    .font_weight(tokens::weight::BOLD)
                    .child("Who sees this?"),
            )
            .child(self.birth_visibility_row(
                BirthField::Visibility,
                "Month and day",
                window,
                cx,
                pal,
            ))
            .child(self.birth_visibility_row(BirthField::YearVisibility, "Year", window, cx, pal));
        if self.birth_error {
            body = body.child(
                div()
                    .with_text(tokens::type_scale::CAPTION())
                    .text_color(pal.destructive)
                    .child("Please enter a valid date"),
            );
        }
        let removing = self
            .account
            .as_ref()
            .is_some_and(|account| account.birthday.is_some() && !self.birth.removed);
        if removing {
            body = body.child(
                div()
                    .id("edit-birth-remove")
                    .w_full()
                    .py(tokens::space::MD())
                    .with_text(tokens::type_scale::BODY())
                    .text_color(pal.destructive)
                    .cursor_pointer()
                    .hover(move |style| style.bg(pal.hover))
                    .on_click(cx.listener(|_, _, _, cx| Self::remove_birth(cx)))
                    .child("Remove birth date"),
            );
        }
        body.into_any_element()
    }

    /// One of the date page's three selectors: the value (or the field's own
    /// name while empty), its chevron and, while open, the option list.
    #[expect(
        clippy::too_many_arguments,
        reason = "a picker is its field, label, value, width, window, context and palette"
    )]
    fn birth_picker(
        &self,
        field: BirthField,
        label: &str,
        value: Option<String>,
        wide: bool,
        window: &Window,
        cx: &mut Context<'_, Self>,
        pal: Pal,
    ) -> AnyElement {
        let open = self.birth_open == Some(field);
        let empty = value.is_none();
        let shown = value.unwrap_or_else(|| label.to_owned());
        let control = crate::ui::components::track_focus_ring(
            div()
                .id(("birth-picker", field as usize))
                .when(wide, Styled::w_full)
                .when(!wide, Styled::flex_1)
                .when(!wide, |element| {
                    element.flex_grow(Self::birth_picker_grow(field))
                })
                .h(tokens::size::FIELD())
                .rounded(tokens::radius::SM())
                .border_1()
                .border_color(if open { pal.accent } else { pal.border })
                .px(tokens::space::SM())
                .flex()
                .items_center()
                .justify_between()
                .gap(tokens::space::SM())
                .min_w_0()
                .with_text(tokens::type_scale::BODY())
                .cursor_pointer()
                .hover(move |style| style.bg(pal.hover))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_birth(field, cx)))
                .child(
                    div()
                        .min_w_0()
                        .when(empty, |el| el.text_color(pal.fg_secondary))
                        .child(shown),
                )
                .child(icon_el(
                    Icon::ChevronDown,
                    pal.fg_secondary,
                    tokens::icon::CONTEXT(),
                )),
            Some(self.birth_focus(field)),
            window,
            pal,
        );
        let mut column = div()
            .min_w_0()
            .flex()
            .flex_col()
            .when(wide, Styled::w_full)
            .when(!wide, Styled::flex_1)
            .when(!wide, |element| {
                element.flex_grow(Self::birth_picker_grow(field))
            })
            .child(control);
        if open {
            column = column.child(self.birth_options_list(field, cx, pal));
        }
        column.into_any_element()
    }

    /// One who-sees row: the part of the date, its audience and the chevron,
    /// with the audience list under it while it is open.
    fn birth_visibility_row(
        &self,
        field: BirthField,
        label: &str,
        window: &Window,
        cx: &mut Context<'_, Self>,
        pal: Pal,
    ) -> AnyElement {
        let open = self.birth_open == Some(field);
        let value = match field {
            BirthField::YearVisibility => self.birth.year_visibility.label(),
            _ => self.birth.visibility.label(),
        };
        let control = crate::ui::components::track_focus_ring(
            div()
                .id(("birth-visibility", field as usize))
                .w_full()
                .h(tokens::size::FIELD())
                .rounded(tokens::radius::SM())
                .border_1()
                .border_color(if open { pal.accent } else { pal.border })
                .px(tokens::space::SM())
                .flex()
                .items_center()
                .justify_between()
                .with_text(tokens::type_scale::BODY())
                .cursor_pointer()
                .hover(move |style| style.bg(pal.hover))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_birth(field, cx)))
                .child(div().child(label.to_owned()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(tokens::space::SM())
                        .child(div().text_color(pal.fg).child(value.to_owned()))
                        .child(icon_el(
                            Icon::ChevronDown,
                            pal.fg_secondary,
                            tokens::icon::CONTEXT(),
                        )),
                ),
            Some(self.birth_focus(field)),
            window,
            pal,
        );
        let mut column = div().w_full().flex().flex_col().child(control);
        if open {
            column = column.child(self.birth_options_list(field, cx, pal));
        }
        column.into_any_element()
    }

    /// The open picker's rows, capped so a year list stays a list.
    fn birth_options_list(
        &self,
        field: BirthField,
        cx: &mut Context<'_, Self>,
        pal: Pal,
    ) -> AnyElement {
        let options = self.birth_options(field);
        let selected = self.birth_selected(field);
        let mut list = div()
            .id(("birth-options", field as usize))
            .mt(tokens::space::XXS())
            // Six rows of the list: a year list scrolls inside this.
            .h(tokens::size::FIELD() * 6.0)
            .overflow_y_scroll()
            .track_scroll(&self.birth_scroll)
            .rounded(tokens::radius::SM())
            .border_1()
            .border_color(pal.divider)
            .bg(pal.bg)
            .flex()
            .flex_col();
        for (index, option) in options.iter().enumerate() {
            let picked = selected == Some(index);
            list = list.child(
                div()
                    .id(("birth-option", index))
                    .h(tokens::size::FIELD())
                    .flex_shrink_0()
                    .px(tokens::space::SM())
                    .flex()
                    .items_center()
                    .justify_between()
                    .with_text(tokens::type_scale::BODY())
                    .when(picked, |el| el.text_color(pal.accent))
                    .when(index == self.birth_highlight, |el| el.bg(pal.hover))
                    .hover(move |style| style.bg(pal.hover))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_birth(field, index, cx)))
                    .child(option.clone())
                    .when(picked, |el| {
                        el.child(icon_el(Icon::Check, pal.accent, tokens::icon::SM()))
                    }),
            );
        }
        list.into_any_element()
    }

    /// The options a picker lists, in x-web's order.
    fn birth_options(&self, field: BirthField) -> Vec<String> {
        match field {
            BirthField::Month => (1..=12).map(|month| month_name(month).to_owned()).collect(),
            BirthField::Day => {
                let days = days_in_month(self.birth.month.unwrap_or(1), self.birth.year);
                (1..=days).map(|day| day.to_string()).collect()
            }
            BirthField::Year => {
                let this_year = u16::try_from(chrono::Utc::now().date_naive().year())
                    .unwrap_or(FIRST_BIRTH_YEAR)
                    .max(FIRST_BIRTH_YEAR);
                (FIRST_BIRTH_YEAR..=this_year)
                    .rev()
                    .map(|year| year.to_string())
                    .collect()
            }
            BirthField::Visibility => BirthdayVisibility::ALL
                .iter()
                .map(|option| option.label().to_owned())
                .collect(),
            BirthField::YearVisibility => self
                .year_visibility_options()
                .iter()
                .map(|option| option.label().to_owned())
                .collect(),
        }
    }

    /// Where the draft's current value sits in the picker's list.
    fn birth_selected(&self, field: BirthField) -> Option<usize> {
        let value = match field {
            BirthField::Month => self.birth.month.map(|month| month_name(month).to_owned()),
            BirthField::Day => self.birth.day.map(|day| day.to_string()),
            BirthField::Year => self.birth.year.map(|year| year.to_string()),
            BirthField::Visibility => Some(self.birth.visibility.label().to_owned()),
            BirthField::YearVisibility => Some(self.birth.year_visibility.label().to_owned()),
        }?;
        self.birth_options(field)
            .iter()
            .position(|option| *option == value)
    }

    /// Who may see the year: a minor's year is theirs alone (x-web forces
    /// the audience to Only you).
    fn year_visibility_options(&self) -> &'static [BirthdayVisibility] {
        if self.birth_is_minor() {
            &MINOR_YEAR_AUDIENCES
        } else {
            &BirthdayVisibility::ALL
        }
    }

    /// Whether the chosen date makes the account a minor today.
    fn birth_is_minor(&self) -> bool {
        self.birth.date().is_some_and(|(month, day, year)| {
            under_age((year, month, day), chrono::Utc::now().date_naive())
        })
    }

    /// Opens or closes one control's list, landing the highlight on its
    /// current value.
    fn toggle_birth(&mut self, field: BirthField, cx: &mut Context<'_, Self>) {
        if self.birth_open == Some(field) {
            self.birth_open = None;
        } else {
            self.birth_open = Some(field);
            self.birth_highlight = self.birth_selected(field).unwrap_or(0);
            self.birth_scroll.scroll_to_item(self.birth_highlight);
        }
        cx.notify();
    }

    /// Takes the list's highlighted row: the day clears when the month or
    /// year makes it impossible, and a minor's year goes back to Only you.
    fn pick_birth(&mut self, field: BirthField, index: usize, cx: &mut Context<'_, Self>) {
        match field {
            BirthField::Month => self.birth.month = u8::try_from(index + 1).ok(),
            BirthField::Day => self.birth.day = u8::try_from(index + 1).ok(),
            BirthField::Year => {
                let options = self.birth_options(BirthField::Year);
                self.birth.year = options.get(index).and_then(|year| year.parse().ok());
            }
            BirthField::Visibility => {
                self.birth.visibility = BirthdayVisibility::ALL
                    .get(index)
                    .copied()
                    .unwrap_or_default();
            }
            BirthField::YearVisibility => {
                let options = self.year_visibility_options();
                self.birth.year_visibility = options
                    .get(index)
                    .copied()
                    .unwrap_or(BirthdayVisibility::OnlyYou);
            }
        }
        if let (Some(month), Some(day)) = (self.birth.month, self.birth.day)
            && day > days_in_month(month, self.birth.year)
        {
            self.birth.day = None;
        }
        if self.birth_is_minor() {
            self.birth.year_visibility = BirthdayVisibility::OnlyYou;
        }
        self.birth_open = None;
        self.birth_error = false;
        cx.notify();
    }

    /// Down or Up in an open picker.
    fn birth_step(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        let Some(field) = self.birth_open else {
            return;
        };
        let count = self.birth_options(field).len();
        if count == 0 {
            return;
        }
        let next = (self.birth_highlight.cast_signed() + delta).clamp(0, count.cast_signed() - 1);
        self.birth_highlight = next.cast_unsigned();
        cx.notify();
    }

    /// Enter or Space on a focused control: open its list, or take the
    /// highlight when the list is already open.
    fn birth_pick(&mut self, cx: &mut Context<'_, Self>) {
        let Some(field) = Self::birth_focused_field(cx) else {
            return;
        };
        if self.birth_open == Some(field) {
            let index = self.birth_highlight;
            self.pick_birth(field, index, cx);
        } else {
            self.toggle_birth(field, cx);
        }
    }

    /// Escape inside the page: close the list, or go back to the sheet.
    fn birth_close(&mut self, cx: &mut Context<'_, Self>) {
        if self.birth_open.is_some() {
            self.birth_open = None;
            cx.notify();
        } else {
            self.back(cx);
        }
    }

    /// The control the window has focused, if any.
    fn birth_focused_field(cx: &mut App) -> Option<BirthField> {
        let window = cx.active_window()?;
        let focused = window
            .update(cx, |_, window, cx| window.focused(cx))
            .ok()
            .flatten()?;
        BirthField::from_stop(focused.tab_index)
    }

    /// The handle one of the page's controls carries.
    fn birth_focus(&self, field: BirthField) -> &FocusHandle {
        match field {
            BirthField::Month => &self.birth_month_focus,
            BirthField::Day => &self.birth_day_focus,
            BirthField::Year => &self.birth_year_focus,
            BirthField::Visibility => &self.birth_visibility_focus,
            BirthField::YearVisibility => &self.birth_year_visibility_focus,
        }
    }

    /// Focuses one of the page's stops (see `BirthField::stops`).
    fn focus_birth_stop(&mut self, stop: isize, window: &mut Window, cx: &mut Context<'_, Self>) {
        let handle = match stop {
            STOP_CLOSE => &self.close_focus,
            STOP_BIRTH_MONTH => &self.birth_month_focus,
            STOP_BIRTH_DAY => &self.birth_day_focus,
            STOP_BIRTH_YEAR => &self.birth_year_focus,
            STOP_BIRTH_VISIBILITY => &self.birth_visibility_focus,
            STOP_BIRTH_YEAR_VISIBILITY => &self.birth_year_visibility_focus,
            _ => return,
        };
        window.focus(handle, cx);
    }

    /// Opens the picker for a screenshot run, between frames.
    fn open_picker_aid(&mut self, banner: bool, cx: &mut Context<'_, Self>) {
        let Some(window) = cx.active_window() else {
            log::info!("photo picker aid: no active window");
            return;
        };
        let hwnd = window
            .update(cx, |_, window, _| crate::win32::window_hwnd(window))
            .ok()
            .flatten();
        match hwnd {
            Some(hwnd) => {
                log::info!("photo picker aid: opening over hwnd {hwnd}");
                self.pick_photo_hwnd(banner, hwnd, cx);
            }
            None => log::info!("photo picker aid: no window handle"),
        }
    }

    /// Opens the native picker and previews the chosen picture.
    ///
    /// The dialog is Windows' own file-open dialog, so it blocks this thread
    /// while it is up; a cancelled dialog leaves the sheet as it was.
    fn pick_photo(&mut self, banner: bool, window: &Window, cx: &mut Context<'_, Self>) {
        let Some(hwnd) = crate::win32::window_hwnd(window) else {
            toast::show_message(cx, "Couldn't open the photo picker");
            return;
        };
        self.pick_photo_hwnd(banner, hwnd, cx);
    }

    /// The picker itself, given the window handle it should hang over.
    fn pick_photo_hwnd(&mut self, banner: bool, hwnd: isize, cx: &mut Context<'_, Self>) {
        log::debug!("photo picker: showing the dialog");
        let title = if banner {
            "Choose a banner"
        } else {
            "Choose a profile photo"
        };
        let Some(path) = crate::win32::open_image_dialog(
            hwnd,
            title,
            edit_photos::IMAGE_FILTER_NAME,
            edit_photos::IMAGE_FILTER_SPEC,
        ) else {
            return;
        };
        match edit_photos::load_photo(&path, banner, edit_photos::color_bytes(theme::pal(cx).bg)) {
            Ok(photo) => {
                log::debug!(
                    "picked {} for the {}",
                    photo.path.display(),
                    if banner { "banner" } else { "avatar" }
                );
                if banner {
                    self.picked_banner = Some(photo);
                } else {
                    self.picked_avatar = Some(photo);
                }
                cx.notify();
            }
            Err(error) => toast::show_message(cx, error.message()),
        }
    }

    /// Clears the picked banner (and marks the account's banner for removal).
    fn remove_banner(&mut self, cx: &mut Context<'_, Self>) {
        self.picked_banner = None;
        self.banner_removed = true;
        cx.notify();
    }

    /// Closes the sheet, asking first when the fields no longer match the
    /// account: x-web's "Discard changes?" question, answered with Keep or
    /// Discard.
    fn close(&mut self, cx: &mut Context<'_, Self>) {
        // A save in flight owns the sheet until X answers.
        if self.saving {
            return;
        }
        if self.open && self.has_unsaved_changes(cx) {
            let weak = cx.entity().downgrade();
            confirm::ask_custom(
                "Discard changes?",
                None,
                "Keep",
                "Discard",
                true,
                move |cx| {
                    if let Some(modal) = weak.upgrade() {
                        modal.update(cx, EditProfileModal::close_now);
                    }
                },
                cx,
            );
            return;
        }
        self.close_now(cx);
    }

    /// Drops the sheet without saving and forgets the edits.
    fn close_now(&mut self, cx: &mut Context<'_, Self>) {
        self.open = false;
        self.saving = false;
        self.picked_avatar = None;
        self.picked_banner = None;
        self.banner_removed = false;
        self.birth_page = false;
        self.birth_error = false;
        cx.notify();
    }

    /// The header's back arrow: the date-of-birth page returns to the sheet,
    /// and the sheet itself closes.
    fn back(&mut self, cx: &mut Context<'_, Self>) {
        if self.birth_page {
            self.birth_page = false;
            // The Birth date row opened the page, so the keyboard goes back
            // to it once the sheet paints again.
            self.pending_focus = Some(self.birth_focus.clone());
            cx.notify();
        } else {
            self.close(cx);
        }
    }

    /// Whether closing now would throw away an edit: a changed field or a
    /// picked (still unsent) picture.
    fn has_unsaved_changes(&self, cx: &App) -> bool {
        if self.picked_avatar.is_some() || self.picked_banner.is_some() || self.banner_removed {
            return true;
        }
        let (Some(fields), Some(account)) = (self.fields.as_ref(), self.account.as_ref()) else {
            return false;
        };
        let text = |input: &Entity<TextInput>| input.read(cx).text();
        let update = update_from_texts(
            text(&fields.name),
            text(&fields.bio),
            text(&fields.location),
            text(&fields.website),
            self.birth.update(),
        );
        self.birth.changed(account)
            || update.name != account.name.trim()
            || update.description != account.bio.as_deref().unwrap_or_default().trim()
            || update.location != account.location.as_deref().unwrap_or_default().trim()
            || update.url != account.url.as_deref().unwrap_or_default().trim()
    }

    /// Moves focus through the sheet's stops on Tab (see `sheet_stops`),
    /// wrapping at the ends so the page behind the scrim never takes it.
    fn step_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        // The date-of-birth page walks its own stops: the back arrow and its
        // five controls.
        if self.birth_page {
            let current = window
                .focused(cx)
                .map_or(STOP_CLOSE, |focus| focus.tab_index);
            let next = next_stop_in(&BirthField::stops(), current, forward);
            self.focus_birth_stop(next, window, cx);
            return;
        }
        let current = window
            .focused(cx)
            .map_or(STOP_CLOSE, |focus| focus.tab_index);
        let next = next_stop(current, forward);
        let Some(fields) = self.fields.as_ref() else {
            return;
        };
        match next {
            STOP_BANNER_CAMERA => window.focus(&self.banner_focus, cx),
            STOP_AVATAR_CAMERA => window.focus(&self.avatar_focus, cx),
            STOP_NAME => fields.name.update(cx, |input, cx| input.focus(window, cx)),
            STOP_BIO => fields.bio.update(cx, |input, cx| input.focus(window, cx)),
            STOP_LOCATION => fields
                .location
                .update(cx, |input, cx| input.focus(window, cx)),
            STOP_WEBSITE => fields
                .website
                .update(cx, |input, cx| input.focus(window, cx)),
            STOP_BIRTH => window.focus(&self.birth_focus, cx),
            STOP_SAVE => window.focus(&self.save_focus, cx),
            STOP_CLOSE => window.focus(&self.close_focus, cx),
            _ => {}
        }
    }

    /// Escape on any sheet stop: an open discard question takes it first; on
    /// the date-of-birth page it goes back to the sheet, like the header's
    /// back arrow; anywhere else it closes the sheet (asking Discard when the
    /// fields changed).
    fn escape(&mut self, cx: &mut Context<'_, Self>) {
        match escape_disposition(
            confirm::is_open(cx),
            self.birth_page,
            self.has_unsaved_changes(cx),
        ) {
            EscapeDisposition::DismissConfirmation => {
                confirm::dismiss(cx);
            }
            EscapeDisposition::BackToSheet => self.back(cx),
            EscapeDisposition::AskDiscard => self.close(cx),
            EscapeDisposition::Close => self.close_now(cx),
        }
    }

    /// Whether Save must stay inert: a nameless profile or a save in flight.
    fn cannot_save(&self, cx: &App) -> bool {
        self.saving
            || self
                .fields
                .as_ref()
                .is_none_or(|fields| fields.name.read(cx).is_empty())
    }
}

impl Render for EditProfileModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let pal = theme::pal(cx);
        // A page change asks for focus on the next frame's target: the
        // date-of-birth page's back arrow when it opens, or the Birth date
        // row that opened it when the page goes back.
        if let Some(focus) = self.pending_focus.take() {
            window.focus(&focus, cx);
        }
        let Some(fields) = self.fields.as_ref() else {
            return div().into_any_element();
        };
        // `XRS_SHEET_FOCUS=banner|avatar|birth|save|close` holds one of the
        // sheet's control stops, so its ring can be captured without a Tab press.
        if let Some(which) = crate::dev_aid::value("XRS_SHEET_FOCUS") {
            let handle = match which.trim() {
                "banner" => Some(&self.banner_focus),
                "avatar" => Some(&self.avatar_focus),
                "birth" => Some(&self.birth_focus),
                "save" => Some(&self.save_focus),
                "close" => Some(&self.close_focus),
                _ => None,
            };
            if let Some(handle) = handle
                && !handle.is_focused(window)
            {
                crate::ui::focus_visible::note_keyboard();
                window.focus(handle, cx);
            }
        }
        let account = self.account.clone().unwrap_or_default();
        let weak = cx.weak_entity();
        let actions = PhotoActions {
            pick_avatar: pick_handler(weak.clone(), false),
            pick_banner: pick_handler(weak.clone(), true),
            remove_banner: remove_handler(weak),
        };
        let cannot_save = self.cannot_save(cx);
        // x-web centers a 650px sheet, with a margin on short windows.
        let height_cap = window.viewport_size().height - tokens::space::XXXL() * 2.0;
        let sheet_height = tokens::size::EDIT_SHEET().min(height_cap);
        // On a narrow window the sheet narrows with it instead of overflowing;
        // the Imagine card only fits at the full desktop width.
        let width = tokens::size::MODAL().min(window.viewport_size().width - tokens::space::XXL());
        let imagine = width >= tokens::size::MODAL();
        let compact = window.viewport_size().width < tokens::breakpoint::COMPACT;
        let body = if self.birth_page {
            self.birth_body(window, cx, pal)
        } else {
            sheet_body(
                &account,
                fields,
                self.picked_avatar.as_ref(),
                self.picked_banner.as_ref(),
                &actions,
                imagine,
                compact,
                &self.banner_focus,
                &self.avatar_focus,
                &self.birth_focus,
                window,
                cx,
                pal,
            )
        };
        let frame = Frame {
            pal,
            cannot_save,
            stage: self.stage,
            birth: self.birth_page,
            body,
            save: self.save_focus.clone(),
            close: self.close_focus.clone(),
        };
        if compact {
            return page(frame, window, cx);
        }
        sheet(frame, width, sheet_height, window, cx)
    }
}

/// What both presentations of the sheet share: the header's state, the
/// palette and the body.
struct Frame {
    pal: Pal,
    cannot_save: bool,
    stage: Option<SaveStage>,
    /// Whether the body is the date-of-birth page.
    birth: bool,
    body: AnyElement,
    /// The header's two edge stops.
    save: FocusHandle,
    close: FocusHandle,
}

/// x.com's phone site opens Edit profile as a full-screen page, not a card: the
/// back arrow, title and Save sit in a 53px bar over the page, and the banner
/// runs edge to edge (412px phone capture).
fn page(frame: Frame, window: &Window, cx: &Context<'_, EditProfileModal>) -> AnyElement {
    let Frame {
        pal,
        cannot_save,
        stage,
        birth,
        body,
        save,
        close,
    } = frame;
    div()
        .id("edit-profile-page")
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .bg(pal.bg)
        .overflow_hidden()
        .child(sheet_header(
            pal,
            cannot_save,
            stage,
            true,
            birth,
            &save,
            &close,
            window,
            cx,
        ))
        .child(body)
        .into_any_element()
}

/// The floating sheet: x-web's 650px card over the scrim.
fn sheet(
    frame: Frame,
    width: Pixels,
    height: Pixels,
    window: &Window,
    cx: &Context<'_, EditProfileModal>,
) -> AnyElement {
    let Frame {
        pal,
        cannot_save,
        stage,
        birth,
        body,
        save,
        close,
    } = frame;
    div()
        .id("edit-profile-scrim")
        .absolute()
        .inset_0()
        // x-web's modal mask: the served light rule is rgba(180, 180, 182,
        // 0.50), which reads as rgb(217, 217, 218) over the light page in
        // edit-profile.png; the dark and dim themes mix the same gray700.
        .bg(pal.modal_scrim)
        .flex()
        .items_center()
        .justify_center()
        .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
        .child(
            div()
                .id("edit-profile-sheet")
                .w(width)
                .h(height)
                .flex()
                .flex_col()
                .rounded(tokens::radius::MODAL())
                .bg(pal.bg)
                .overflow_hidden()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(sheet_header(
                    pal,
                    cannot_save,
                    stage,
                    false,
                    birth,
                    &save,
                    &close,
                    window,
                    cx,
                ))
                .child(body),
        )
        .into_any_element()
}

/// The title over the running save's step, shared by both headers.
fn header_title(pal: Pal, stage: Option<SaveStage>, title: &str) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .with_text(tokens::type_scale::TITLE())
                .font_weight(tokens::weight::BOLD)
                .child(title.to_owned()),
        )
        .when_some(stage, |el, stage| {
            el.child(
                div()
                    .with_text(tokens::type_scale::CAPTION())
                    .text_color(pal.fg_secondary)
                    .child(stage.label()),
            )
        })
        .into_any_element()
}

/// x.com's phone page header: the back arrow and the title on the left (the
/// arrow pulled 8px into the padding, as its page bar draws it), Save at the
/// right.
#[expect(
    clippy::too_many_arguments,
    reason = "a compact header is its title, the page, the sheet's edge stops and the window"
)]
fn compact_header(
    pal: Pal,
    cannot_save: bool,
    title: AnyElement,
    birth: bool,
    save: &FocusHandle,
    close: &FocusHandle,
    window: &Window,
    cx: &Context<'_, EditProfileModal>,
) -> AnyElement {
    div()
        .h(tokens::size::HEADER())
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_between()
        .gap(tokens::space::MD())
        .px(tokens::space::LG())
        .child(
            div()
                .flex()
                .items_center()
                .gap(tokens::space::XXL())
                .ml(-(tokens::space::SM()))
                .child(crate::ui::components::track_focus_ring(
                    div()
                        .id("edit-profile-close")
                        .size(tokens::size::ACTION_TARGET())
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(move |style| style.bg(pal.hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if birth {
                                this.back(cx);
                            } else {
                                this.close(cx);
                            }
                        }))
                        .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
                            let key = event.keystroke.key.as_str();
                            if birth {
                                match page_key(key) {
                                    Some(PageKey::Back) => this.back(cx),
                                    Some(PageKey::Trap) => cx.stop_propagation(),
                                    None => {}
                                }
                                return;
                            }
                            match key {
                                "enter" | "space" => this.close(cx),
                                "escape" => this.escape(cx),
                                _ => {}
                            }
                        }))
                        .child(icon_el(Icon::ArrowLeft, pal.fg, tokens::icon::SM())),
                    Some(close),
                    window,
                    pal,
                ))
                .child(title),
        )
        .child(save_pill(pal, cannot_save, save, window, cx))
        .into_any_element()
}

/// The sheet's fixed header: close, centered title (with the running save's
/// step under it) and Save pill.
#[expect(
    clippy::too_many_arguments,
    reason = "a header is its state, the page, the sheet's two edge stops and the window"
)]
fn sheet_header(
    pal: Pal,
    cannot_save: bool,
    stage: Option<SaveStage>,
    compact: bool,
    birth: bool,
    save: &FocusHandle,
    close: &FocusHandle,
    window: &Window,
    cx: &Context<'_, EditProfileModal>,
) -> AnyElement {
    // x-web's date-of-birth page carries the question in the header bar.
    let title = header_title(
        pal,
        stage,
        if birth {
            "Edit date of birth?"
        } else {
            "Edit profile"
        },
    );
    if compact {
        return compact_header(pal, cannot_save, title, birth, save, close, window, cx);
    }
    div()
        .h(tokens::size::HEADER())
        .flex_shrink_0()
        .flex()
        .items_center()
        // x-web starts the title right after the close button (edit-profile.png:
        // the sheet's edge at 340, the X's target 356..388, the title's ink at
        // 414), so the row is close, 24px, title, then the Save pill at the far
        // right.
        .gap(tokens::space::XXL())
        .px(tokens::space::LG())
        .child(crate::ui::components::track_focus_ring(
            div()
                .id("edit-profile-close")
                .size(tokens::size::ACTION_TARGET())
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .hover(move |style| style.bg(pal.hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if birth {
                        this.back(cx);
                    } else {
                        this.close(cx);
                    }
                }))
                .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
                    let key = event.keystroke.key.as_str();
                    if birth {
                        match page_key(key) {
                            Some(PageKey::Back) => this.back(cx),
                            Some(PageKey::Trap) => cx.stop_propagation(),
                            None => {}
                        }
                        return;
                    }
                    match key {
                        "enter" | "space" => this.close(cx),
                        "escape" => this.escape(cx),
                        _ => {}
                    }
                }))
                // x.com's phone page header leads with a back arrow, and its
                // date-of-birth page does too; the desktop sheet otherwise
                // keeps the close glyph.
                .child(icon_el(
                    if compact || birth {
                        Icon::ArrowLeft
                    } else {
                        Icon::Close
                    },
                    pal.fg,
                    tokens::icon::SM(),
                )),
            Some(close),
            window,
            pal,
        ))
        // While the save runs, the step it is on (uploading the photo,
        // removing the banner, posting the fields) sits under the title.
        .child(title)
        .child(div().flex_1())
        .child(save_pill(pal, cannot_save, save, window, cx))
        .into_any_element()
}

/// The Save pill: x-web's primary (inverted) pill at 32px, halved when inert.
fn save_pill(
    pal: Pal,
    cannot_save: bool,
    focus: &FocusHandle,
    window: &Window,
    cx: &Context<'_, EditProfileModal>,
) -> AnyElement {
    let mut pill = div()
        .id("edit-profile-save")
        .h(tokens::size::BUTTON_SMALL())
        .px(tokens::space::LG())
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(pal.fg)
        .text_color(pal.bg)
        .with_text(tokens::type_scale::BODY())
        .font_weight(tokens::weight::BOLD)
        .child("Save");
    pill = if cannot_save {
        pill.opacity(DISABLED_OPACITY)
    } else {
        pill.hover(move |style| {
            style.bg(tokens::with_alpha(
                pal.fg,
                tokens::alpha::PRIMARY_HOVER_DARK,
            ))
        })
        .on_click(cx.listener(|this, _, _, cx| this.save(cx)))
        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
            match event.keystroke.key.as_str() {
                "enter" | "space" => this.save(cx),
                "escape" => this.escape(cx),
                _ => {}
            }
        }))
    };
    crate::ui::components::track_focus_ring(pill, Some(focus), window, pal).into_any_element()
}

/// The scrolling sheet body: banner, avatar with the Imagine card, the four
/// text fields and the service rows.
/// The four text fields, inset like x.com's page (16px on the phone, 12 in
/// the desktop card).
fn fields_block(
    fields: &Fields,
    window: &Window,
    cx: &Context<'_, EditProfileModal>,
    pal: Pal,
) -> AnyElement {
    div()
        // x-web insets the fields 16px from the sheet's edge: its Name box
        // starts at x=356 in a modal that starts at 340, and ends 16 short of
        // the right edge.
        .px(tokens::space::LG())
        .flex()
        .flex_col()
        // x-web leaves 28px of air between two fields (measured on
        // edit-profile.png: a box's bottom border and the next top border sit
        // 28 rows apart); the 20px token alone came out 4 short.
        .gap(tokens::space::XXL() + tokens::space::XS())
        .child(field_row(
            "edit-name",
            "Name",
            &fields.name,
            tokens::size::FIELD(),
            window,
            cx,
            pal,
        ))
        .child(field_row(
            "edit-bio",
            "Bio",
            &fields.bio,
            tokens::size::FIELD_BIO(),
            window,
            cx,
            pal,
        ))
        .child(field_row(
            "edit-location",
            "Location",
            &fields.location,
            tokens::size::FIELD(),
            window,
            cx,
            pal,
        ))
        .child(field_row(
            "edit-website",
            "Website",
            &fields.website,
            tokens::size::FIELD(),
            window,
            cx,
            pal,
        ))
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "the sheet body is one layout statement over the modal's state"
)]
fn sheet_body(
    account: &User,
    fields: &Fields,
    picked_avatar: Option<&edit_photos::PickedPhoto>,
    picked_banner: Option<&edit_photos::PickedPhoto>,
    actions: &PhotoActions,
    imagine: bool,
    compact: bool,
    banner_focus: &FocusHandle,
    avatar_focus: &FocusHandle,
    birth_focus: &FocusHandle,
    window: &Window,
    cx: &Context<'_, EditProfileModal>,
    pal: Pal,
) -> AnyElement {
    let mut column = div()
        .id("edit-profile-body")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .pb(tokens::space::XXL())
        .child(sheet_banner(
            account,
            picked_banner,
            actions,
            compact,
            banner_focus,
            window,
            cx,
            pal,
        ))
        .child(avatar_section(
            account,
            picked_avatar,
            imagine,
            actions,
            compact,
            avatar_focus,
            window,
            cx,
            pal,
        ));
    column = column.child(fields_block(fields, window, cx, pal));
    column
        .child(service_row(
            "edit-birth-date",
            "Birth date",
            &birth_date_value(account),
            false,
            pal,
            Some(Rc::new({
                let weak = cx.weak_entity();
                move |_, app: &mut App| {
                    if let Some(modal) = weak.upgrade() {
                        modal.update(app, |this, cx| {
                            this.birth_page = true;
                            // The page's only control is the header's back
                            // arrow, so the keyboard lands there.
                            this.pending_focus = Some(this.close_focus.clone());
                            cx.notify();
                        });
                    }
                }
            })),
            Some(birth_focus),
            window,
            cx,
        ))
        .child(service_row(
            "edit-professional",
            "Switch to professional",
            "",
            true,
            pal,
            None,
            None,
            window,
            cx,
        ))
        .into_any_element()
}

/// The banner with its camera, Imagine and remove controls centered on it.
#[expect(
    clippy::too_many_arguments,
    reason = "the banner band is its account, picture, actions, density, focus and window"
)]
fn sheet_banner(
    account: &User,
    picked: Option<&edit_photos::PickedPhoto>,
    actions: &PhotoActions,
    compact: bool,
    focus: &FocusHandle,
    window: &Window,
    cx: &Context<'_, EditProfileModal>,
    pal: Pal,
) -> AnyElement {
    let image = match picked {
        Some(photo) => img(edit_photos::preview_source(photo))
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => match account
            .banner_url
            .as_deref()
            .and_then(crate::data::models::image_url_allowed)
        {
            Some(url) => img(String::from(url))
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div().size_full().into_any_element(),
        },
    };
    // The sheet's card draws a fixed 200px band; x.com's phone page sizes the
    // banner to the page's 3:1 like the profile header (412px page -> 137).
    let height = if compact {
        window.viewport_size().width / tokens::ratio::BANNER
    } else {
        tokens::size::EDIT_BANNER()
    };
    div()
        .w_full()
        .h(height)
        .bg(pal.bg_tertiary)
        .relative()
        .child(image)
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                // x-web spaces the three 32px controls 32px apart, centred in
                // the banner: camera-plus, image-edit, remove.
                .gap(tokens::space::XXXL())
                .child(sheet_stop(
                    image_control(
                        "edit-banner-add",
                        Icon::CameraPlus,
                        Rc::clone(&actions.pick_banner),
                        pal,
                    ),
                    focus,
                    window,
                    pal,
                    Rc::clone(&actions.pick_banner),
                    cx,
                ))
                .child(image_control(
                    "edit-banner-edit",
                    Icon::ImageEdit,
                    Rc::clone(&actions.pick_banner),
                    pal,
                ))
                .child(image_control(
                    "edit-banner-remove",
                    Icon::Close,
                    Rc::clone(&actions.remove_banner),
                    pal,
                )),
        )
        .into_any_element()
}

/// Wraps a sheet control as a keyboard stop: chrome's outside ring, Enter or
/// Space running its click, Escape closing the sheet (asking Discard when the
/// fields changed).
fn sheet_stop(
    el: AnyElement,
    focus: &FocusHandle,
    window: &Window,
    pal: Pal,
    activate: ClickHandler,
    cx: &Context<'_, EditProfileModal>,
) -> AnyElement {
    crate::ui::components::track_focus_ring(
        div()
            .flex()
            .flex_shrink_0()
            .child(el)
            .on_key_down(cx.listener(
                move |this: &mut EditProfileModal, event: &gpui::KeyDownEvent, window, cx| {
                    match event.keystroke.key.as_str() {
                        "enter" | "space" => activate(window, cx),
                        "escape" => this.escape(cx),
                        _ => {}
                    }
                },
            )),
        Some(focus),
        window,
        pal,
    )
    .into_any_element()
}

/// One round dark control drawn over a banner or avatar image.
fn image_control(id: &'static str, icon: Icon, on_click: ClickHandler, _pal: Pal) -> AnyElement {
    // A capture has no pointer, so `XRS_EDIT_HOVER=1` holds the state.
    let forced = crate::dev_aid::value("XRS_EDIT_HOVER").is_some_and(|value| value.trim() == "1");
    let mut control = div()
        .id(id)
        .size(tokens::size::IMAGE_CONTROL())
        .rounded_full()
        .bg(tokens::color::CHIP_BG)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer();
    control = if forced {
        control.opacity(IMAGE_CONTROL_HOVER)
    } else {
        control.hover(|style| style.opacity(IMAGE_CONTROL_HOVER))
    };
    control
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(icon_el(
            icon,
            tokens::color::ON_ACCENT,
            tokens::icon::CONTEXT(),
        ))
        .into_any_element()
}

/// The 112px avatar overlapping the banner, with its camera control and the
/// Imagine card beside it.
#[expect(
    clippy::too_many_arguments,
    reason = "the avatar block is its account, picture, cards, density, focus and window"
)]
fn avatar_section(
    account: &User,
    picked: Option<&edit_photos::PickedPhoto>,
    imagine: bool,
    actions: &PhotoActions,
    compact: bool,
    focus: &FocusHandle,
    window: &Window,
    cx: &Context<'_, EditProfileModal>,
    pal: Pal,
) -> AnyElement {
    // x.com's phone page draws a 64px avatar with most of it over the banner
    // (its bottom sits 12px below the banner's edge).
    let size = if compact {
        tokens::avatar::EDIT_PHONE()
    } else {
        tokens::avatar::EDIT()
    };
    let avatar = match picked {
        Some(photo) => {
            // Mirror the avatar component: GPUI only rounds the img itself, so
            // the radius sits on the image, inside a clipped box.
            let radius = crate::ui::components::avatar::avatar_radius(account);
            div()
                .size(size)
                .rounded(radius)
                .bg(pal.bg_tertiary)
                .overflow_hidden()
                .child(
                    img(edit_photos::preview_source(photo))
                        .size_full()
                        .rounded(radius)
                        .object_fit(ObjectFit::Cover),
                )
                .into_any_element()
        }
        None => avatar(account, size, pal),
    };
    div()
        .px(tokens::space::MD())
        .flex()
        .items_start()
        .gap(tokens::space::SM())
        .child(
            div()
                .mt(if compact {
                    -(size - tokens::space::MD())
                } else {
                    size * -0.4
                })
                .p(tokens::space::XS())
                .rounded_full()
                .bg(pal.bg)
                .relative()
                .child(avatar)
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .w_full()
                        .flex()
                        .justify_center()
                        // The avatar's control is the same add-photo camera.
                        .child(sheet_stop(
                            image_control(
                                "edit-avatar-add",
                                Icon::CameraPlus,
                                Rc::clone(&actions.pick_avatar),
                                pal,
                            ),
                            focus,
                            window,
                            pal,
                            Rc::clone(&actions.pick_avatar),
                            cx,
                        )),
                ),
        )
        .when(imagine, |element| element.child(imagine_card(pal)))
        .into_any_element()
}

/// The "Edit your photo with Imagine" card x-web draws beside the avatar.
fn imagine_card(pal: Pal) -> AnyElement {
    div()
        .flex_1()
        .my(tokens::space::MD())
        .flex()
        .items_center()
        .justify_between()
        .gap(tokens::space::MD())
        .rounded(tokens::radius::MD())
        .border_1()
        .border_color(pal.border)
        .bg(pal.bg_secondary)
        .px(tokens::space::MD())
        .py(tokens::space::SM())
        .child(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .with_text(tokens::type_scale::BODY())
                        .font_weight(tokens::weight::BOLD)
                        .child("Edit your photo with Imagine"),
                )
                .child(
                    div()
                        .with_text(tokens::type_scale::CAPTION())
                        .text_color(pal.fg_secondary)
                        .child("Customize yourself in seconds"),
                ),
        )
        .child(
            div()
                .h(tokens::size::BUTTON_SMALL())
                .px(tokens::space::LG())
                .rounded_full()
                .bg(pal.bg_tertiary)
                .flex()
                .items_center()
                .gap(tokens::space::XS())
                .child(icon_el(Icon::Sparkle, pal.fg, tokens::icon::CONTEXT()))
                .child(
                    div()
                        .with_text(tokens::type_scale::SMALL())
                        .font_weight(tokens::weight::BOLD)
                        .child("Edit Photo"),
                ),
        )
        .into_any_element()
}

/// One bordered field: the label floats to the top once the field is focused
/// or filled, the input sits under it, and the counter appears once the field
/// nears its budget. An untouched field shows the label where the value goes,
/// and clicking anywhere in the box focuses the input.
#[expect(
    clippy::too_many_arguments,
    reason = "a field row needs its input, its frame and the render context"
)]
fn field_row(
    id: &'static str,
    label: &str,
    input: &Entity<TextInput>,
    height: Pixels,
    window: &Window,
    cx: &Context<'_, EditProfileModal>,
    pal: Pal,
) -> AnyElement {
    let state = input.read(cx);
    let focused = state.is_focused(window);
    let floating = !state.is_empty() || focused;
    let remaining = state.remaining_chars();
    let focus_target = input.clone();
    let mut boxed = div()
        .id(id)
        .h(height)
        .w_full()
        .rounded(tokens::radius::SM())
        .border_1()
        // x-web turns a field's hairline accent while it has the caret.
        .border_color(if focused { pal.accent } else { pal.border })
        .flex()
        .flex_col()
        .justify_center()
        .gap(tokens::space::XXS())
        // The text sits close to the border: x-web's "Name" ink starts 10px
        // past its box's left edge (box 356, ink 366), which the 8px token and
        // the glyph's bearing give.
        .px(tokens::space::SM())
        .py(tokens::space::XS())
        .cursor_text()
        .on_click(move |_, window, cx| {
            focus_target.update(cx, |input, cx| input.focus(window, cx));
        });
    boxed = if floating {
        boxed
            .child(
                div()
                    .with_text(tokens::type_scale::CAPTION())
                    .text_color(pal.fg_secondary)
                    .child(label.to_owned()),
            )
            .child(input.clone())
    } else {
        boxed.child(
            div()
                .with_text(tokens::type_scale::BODY())
                .text_color(pal.fg_secondary)
                .child(label.to_owned()),
        )
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .child(boxed)
        .when_some(
            remaining.filter(|left| *left <= COUNTER_THRESHOLD),
            |element, left| {
                element.child(
                    div()
                        .mt(tokens::space::XXS())
                        .flex()
                        .justify_end()
                        .with_text(tokens::type_scale::CAPTION())
                        .text_color(pal.fg_secondary)
                        .child(format!("{left}")),
                )
            },
        )
        .into_any_element()
}

/// The service update the sheet's four text fields ask for. Trimming here
/// keeps the sheet's own copy of a value (with its trailing space) untouched
/// while the request carries the clean one.
fn update_from_texts(
    name: &str,
    bio: &str,
    location: &str,
    website: &str,
    birthdate: Option<BirthdateUpdate>,
) -> ProfileUpdate {
    let trim = |value: &str| value.trim().to_owned();
    ProfileUpdate {
        name: trim(name),
        description: trim(bio),
        location: trim(location),
        url: trim(website),
        birthdate,
    }
}

/// The date the Birth date row shows: x-web prints the account's own stored
/// date ("April 2, 1990") whatever the profile's visibility, and a
/// prompt when there is none.
fn birth_date_value(account: &User) -> String {
    let Some(birthday) = account.birthday else {
        return String::from("Add your date of birth");
    };
    match (birthday.month_day, birthday.year) {
        (Some((month, day)), Some(year)) => format!("{} {day}, {year}", month_name(month)),
        (Some((month, day)), None) => format!("{} {day}", month_name(month)),
        (None, Some(year)) => format!("{year}"),
        (None, None) => String::from("Add your date of birth"),
    }
}

/// The month names x-web prints ("April 2, 1990").
const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The month's name, or empty text for a month X never sends.
fn month_name(month: u8) -> &'static str {
    MONTH_NAMES
        .get(usize::from(month).saturating_sub(1))
        .copied()
        .unwrap_or("")
}

///
/// x-web draws the birth-date row as a 15px primary label with its value on the
/// next line in the same size and colour (edit-profile.html's pivot button: the
/// "Birth date" span's classes are the body pair, `r-a023e6 r-rjixqe`, in
/// rgb(15, 20, 25), and the date is a plain text node in the same block), while
/// "Switch to professional" is one 20px primary line (the `r-adyw6z r-135wba7`
/// pair the sheet's own title uses).
#[expect(
    clippy::too_many_arguments,
    reason = "a service row is its id, label, value, weight, palette, action and focus"
)]
fn service_row(
    id: &'static str,
    label: &str,
    value: &str,
    big: bool,
    pal: Pal,
    on_click: Option<ClickHandler>,
    focus: Option<&FocusHandle>,
    window: &Window,
    cx: &Context<'_, EditProfileModal>,
) -> AnyElement {
    let label = if big {
        div()
            .with_text(tokens::type_scale::TITLE())
            .child(label.to_owned())
    } else {
        div()
            .with_text(tokens::type_scale::BODY())
            .child(label.to_owned())
    };
    let row = div()
        .id(id)
        .w_full()
        // The pivot rows pad 16px too, so "Birth date" lines up with the field
        // boxes' left borders (x-web's button carries padding-left/right: 16px).
        .px(tokens::space::LG())
        .py(tokens::space::MD())
        .rounded(tokens::radius::MD())
        .flex()
        .items_center()
        .justify_between()
        .hover(move |style| style.bg(pal.hover))
        .when_some(on_click.clone(), |element, handler| {
            element.on_click(move |_, window, app| handler(window, app))
        })
        // A focusable pivot row activates on Enter or Space and closes the
        // sheet on Escape, like every other stop.
        .when_some(on_click, |element, handler| {
            element.on_key_down(cx.listener(
                move |this: &mut EditProfileModal, event: &gpui::KeyDownEvent, window, cx| {
                    match event.keystroke.key.as_str() {
                        "enter" | "space" => handler(window, cx),
                        "escape" => this.escape(cx),
                        _ => {}
                    }
                },
            ))
        })
        .child(
            div()
                .flex()
                .flex_col()
                .child(label)
                .when(!value.is_empty(), |element| {
                    element.child(
                        div()
                            .with_text(tokens::type_scale::BODY())
                            .child(value.to_owned()),
                    )
                }),
        )
        .child(icon_el(
            Icon::ChevronRight,
            pal.fg_secondary,
            tokens::icon::CONTEXT(),
        ));
    crate::ui::components::track_focus_ring(row, focus, window, pal).into_any_element()
}

/// Global handle to the modal entity, installed by the shell.
pub struct EditProfileHandle(pub Entity<EditProfileModal>);

impl Global for EditProfileHandle {}

/// Opens the Edit profile modal on the signed-in account.
///
/// A no-op before the shell installs the modal: a sheet nobody can see must
/// not take the account's profile fields away from the user.
pub fn open(cx: &mut App) {
    let Some(modal) = cx
        .try_global::<EditProfileHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    modal.update(cx, EditProfileModal::open_sheet);
}

/// Registers the date page's keys; they fire while one of its controls has
/// focus, because the page carries the `edit_birth` context.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("down", BirthNext, Some(BIRTH_CONTEXT)),
        KeyBinding::new("up", BirthPrevious, Some(BIRTH_CONTEXT)),
        KeyBinding::new("enter", BirthPick, Some(BIRTH_CONTEXT)),
        KeyBinding::new("space", BirthPick, Some(BIRTH_CONTEXT)),
        KeyBinding::new("escape", BirthClose, Some(BIRTH_CONTEXT)),
    ]);
}
/// Tab inside the open sheet: moves through its four fields and wraps, so
/// focus never slips to the page behind the scrim. Returns whether the sheet
/// took the key; an open discard question keeps it without moving.
pub fn focus_step(forward: bool, cx: &mut App) -> bool {
    let Some(modal) = cx
        .try_global::<EditProfileHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if !modal.read(cx).open {
        return false;
    }
    // The date-of-birth page walks its own controls (see `step_focus`); an
    // open discard question keeps the key without moving.
    if confirm::is_open(cx) {
        return true;
    }
    if let Some(window) = cx.active_window() {
        window
            .update(cx, |_, window, cx| {
                modal.update(cx, |modal, cx| modal.step_focus(forward, window, cx));
            })
            .ok();
    }
    true
}

/// Closes the sheet if it is open; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(modal) = cx
        .try_global::<EditProfileHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if !modal.read(cx).open {
        return false;
    }
    // On the date-of-birth page Escape is its back arrow: back to the sheet,
    // onto the Birth date row that opened the page, not out of the sheet.
    if modal.read(cx).birth_page {
        modal.update(cx, EditProfileModal::back);
        return true;
    }
    modal.update(cx, EditProfileModal::close);
    true
}

#[cfg(test)]
mod tests {
    use super::{
        BIO_MAX, COUNTER_THRESHOLD, LOCATION_MAX, NAME_MAX, WEBSITE_MAX, update_from_texts,
    };

    #[test]
    fn the_budgets_match_the_web_form() {
        assert_eq!(
            (NAME_MAX, BIO_MAX, LOCATION_MAX, WEBSITE_MAX),
            (50, 160, 30, 100)
        );
        assert_eq!(COUNTER_THRESHOLD, 20);
    }

    #[test]
    fn the_sheet_hands_trimmed_texts_to_the_update() {
        let update = update_from_texts("  Ada  ", " Bio ", "", " https://example.com ", None);
        assert_eq!(update.name, "Ada");
        assert_eq!(update.description, "Bio");
        // An empty box stays empty, which is how X clears a field.
        assert_eq!(update.location, "");
        assert_eq!(update.url, "https://example.com");
    }
}

#[cfg(test)]
mod birth_tests {
    use super::{BirthDraft, BirthField, days_in_month, next_stop_in, under_age, valid_birth_date};
    use crate::api::BirthdateUpdate;
    use crate::data::User;
    use crate::data::models::{Birthday, BirthdayVisibility};

    fn account(month_day: Option<(u8, u8)>, year: Option<u16>) -> User {
        User {
            birthday: Some(Birthday {
                month_day,
                year,
                ..Birthday::default()
            }),
            ..User::default()
        }
    }

    #[test]
    fn a_draft_seeds_from_the_account_or_x_webs_empty_date() {
        let seeded = BirthDraft::from_account(&account(Some((4, 2)), Some(1990)));
        assert_eq!(seeded.date(), Some((4, 2, 1990)));
        // No date: x-web's empty draft shares the month and day with mutual
        // follows and keeps the year to the account.
        let empty = BirthDraft::from_account(&User::default());
        assert_eq!(empty.date(), None);
        assert_eq!(empty.visibility, BirthdayVisibility::MutualFollow);
        assert_eq!(empty.year_visibility, BirthdayVisibility::OnlyYou);
        assert!(!empty.partial());
    }

    #[test]
    fn half_a_date_blocks_the_save_and_a_full_one_rides_it() {
        let draft = BirthDraft {
            month: Some(4),
            ..BirthDraft::default()
        };
        assert!(draft.partial());
        assert_eq!(draft.update(), None);
        let draft = BirthDraft {
            day: Some(2),
            year: Some(1990),
            ..draft
        };
        assert!(!draft.partial());
        assert_eq!(
            draft.update(),
            Some(BirthdateUpdate::Set {
                day: 2,
                month: 4,
                year: 1990,
                visibility: BirthdayVisibility::MutualFollow,
                year_visibility: BirthdayVisibility::OnlyYou,
            })
        );
    }

    #[test]
    fn removing_sends_x_webs_zeros_and_counts_as_a_change() {
        let held = account(Some((4, 2)), Some(1990));
        let removed = BirthDraft {
            removed: true,
            ..BirthDraft::default()
        };
        assert_eq!(removed.update(), Some(BirthdateUpdate::Remove));
        assert!(removed.changed(&held));
        // Removing a date the account never had is no change.
        assert!(!removed.changed(&User::default()));
    }

    #[test]
    fn an_unchanged_date_is_no_change() {
        let held = account(Some((4, 2)), Some(1990));
        assert!(!BirthDraft::from_account(&held).changed(&held));
        let mut edited = BirthDraft::from_account(&held);
        edited.day = Some(14);
        assert!(edited.changed(&held));
        let mut hidden = BirthDraft::from_account(&held);
        hidden.visibility = BirthdayVisibility::OnlyYou;
        assert!(hidden.changed(&held));
    }

    #[test]
    fn birth_date_validation_rejects_invalid_calendar_dates_and_future_dates() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 1).expect("today");
        let cases = [
            (Some(13), Some(1), Some(2000), false),
            (Some(4), Some(31), Some(2000), false),
            (Some(2), Some(29), Some(2025), false),
            (Some(2), Some(29), Some(2024), true),
            (Some(12), Some(2), Some(2026), false),
            (Some(12), Some(1), Some(2026), true),
            (Some(12), Some(1), Some(1899), false),
            (None, None, None, true),
            (Some(1), None, None, false),
        ];
        for (month, day, year, expected) in cases {
            let draft = BirthDraft {
                month,
                day,
                year,
                ..BirthDraft::default()
            };
            assert_eq!(
                valid_birth_date(&draft, today),
                expected,
                "{month:?}/{day:?}/{year:?}"
            );
        }
    }

    #[test]
    fn the_lists_follow_the_calendar() {
        assert_eq!(days_in_month(2, Some(1992)), 29);
        assert_eq!(days_in_month(2, Some(1900)), 28);
        assert_eq!(days_in_month(2, Some(2000)), 29);
        assert_eq!(days_in_month(2, None), 28);
        assert_eq!(days_in_month(4, Some(1990)), 30);
        assert_eq!(days_in_month(9, Some(1990)), 30);
        assert_eq!(days_in_month(12, Some(1990)), 31);
    }

    #[test]
    fn a_minor_is_under_eighteen_on_the_day() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 9, 13).expect("a date");
        // The eighteenth birthday is the first adult day.
        assert!(!under_age((2008, 9, 13), today));
        assert!(under_age((2008, 9, 14), today));
        assert!(under_age((2010, 1, 1), today));
        assert!(!under_age((1990, 4, 2), today));
    }

    #[test]
    fn month_selector_gets_more_width_at_125_percent() {
        use super::birth_picker_grow_for;
        assert_eq!(birth_picker_grow_for(BirthField::Month, 1.0), 1.0);
        assert_eq!(birth_picker_grow_for(BirthField::Month, 1.25), 1.5);
        assert_eq!(birth_picker_grow_for(BirthField::Month, 1.5), 1.5);
        assert_eq!(birth_picker_grow_for(BirthField::Day, 1.5), 1.0);
    }

    #[test]
    fn the_birth_page_walks_its_six_stops_and_wraps() {
        let stops = BirthField::stops();
        assert_eq!(stops.len(), 6);
        assert!(stops.windows(2).all(|pair| pair[0] < pair[1]));
        // Down through the page and round to the back arrow.
        assert_eq!(next_stop_in(&stops, stops[0], true), stops[1]);
        assert_eq!(next_stop_in(&stops, stops[stops.len() - 1], true), stops[0]);
        assert_eq!(
            next_stop_in(&stops, stops[0], false),
            stops[stops.len() - 1]
        );
        // A focus outside the page enters at the near end.
        assert_eq!(next_stop_in(&stops, 1_000, true), stops[0]);
        assert_eq!(next_stop_in(&stops, 1_000, false), stops[stops.len() - 1]);
    }
}

#[cfg(test)]
mod escape_disposition_tests {
    use super::{EscapeDisposition, escape_disposition};

    #[test]
    fn escape_on_changed_birth_editor_asks_before_discarding() {
        assert_eq!(
            escape_disposition(false, false, true),
            EscapeDisposition::AskDiscard
        );
        assert_eq!(
            escape_disposition(true, false, true),
            EscapeDisposition::DismissConfirmation
        );
        assert_eq!(
            escape_disposition(false, true, true),
            EscapeDisposition::BackToSheet
        );
        assert_eq!(
            escape_disposition(false, false, false),
            EscapeDisposition::Close
        );
    }
}

#[cfg(test)]
mod focus_tests {
    use super::{
        PageKey, STOP_AVATAR_CAMERA, STOP_BANNER_CAMERA, STOP_BIO, STOP_BIRTH, STOP_CLOSE,
        STOP_LOCATION, STOP_NAME, STOP_SAVE, STOP_WEBSITE, next_stop, page_key, sheet_stops,
    };

    #[test]
    fn the_birth_page_traps_tab_and_escape_goes_back() {
        // Escape returns to the sheet, onto the Birth date row (STOP_BIRTH).
        assert_eq!(page_key("escape"), Some(PageKey::Back));
        // Tab and Shift-Tab stay on the page's only stop.
        assert_eq!(page_key("tab"), Some(PageKey::Trap));
        // The back arrow's own keys and everything else are not the page's.
        for other in ["enter", "space", "left", "right", "a"] {
            assert_eq!(page_key(other), None, "{other} is not the page's");
        }
        assert_ne!(PageKey::Back, PageKey::Trap);
    }

    #[test]
    fn tab_walks_the_sheet_in_x_webs_order() {
        // Banner camera, avatar camera, the four fields, Birth date, Save, close.
        assert_eq!(
            sheet_stops(),
            [
                STOP_BANNER_CAMERA,
                STOP_AVATAR_CAMERA,
                STOP_NAME,
                STOP_BIO,
                STOP_LOCATION,
                STOP_WEBSITE,
                STOP_BIRTH,
                STOP_SAVE,
                STOP_CLOSE
            ]
        );
        // Down the form and round the end back to the banner.
        assert_eq!(next_stop(STOP_BANNER_CAMERA, true), STOP_AVATAR_CAMERA);
        assert_eq!(next_stop(STOP_WEBSITE, true), STOP_BIRTH);
        assert_eq!(next_stop(STOP_SAVE, true), STOP_CLOSE);
        assert_eq!(next_stop(STOP_CLOSE, true), STOP_BANNER_CAMERA);
        // Back up, round the top to the close button.
        assert_eq!(next_stop(STOP_CLOSE, false), STOP_SAVE);
        assert_eq!(next_stop(STOP_NAME, false), STOP_AVATAR_CAMERA);
        assert_eq!(next_stop(STOP_BANNER_CAMERA, false), STOP_CLOSE);
        // A focus outside the sheet enters at the near end.
        assert_eq!(next_stop(1_000, true), STOP_BANNER_CAMERA);
        assert_eq!(next_stop(1_000, false), STOP_CLOSE);
        // The band sits above the profile page's stops and below the rows.
        assert!(
            std::hint::black_box(STOP_BANNER_CAMERA) > std::hint::black_box(500)
                && std::hint::black_box(STOP_CLOSE)
                    < std::hint::black_box(crate::ui::focus::ROW_BASE)
        );
    }
}
