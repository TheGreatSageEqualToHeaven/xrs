//! The composer's Drafts and Scheduled tabs, with local fallback.

use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Global, Render, Window, div, prelude::*,
};

use super::draft_posts::{DraftId, DraftPosts, SavedDraft};
use crate::data::{ComposeDraft, ScheduledPost, fixture_schedule::FixtureSchedule};
use crate::ui::components::track_focus_ring;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle, radius, size, space, type_scale, weight};

/// The sheet; installed once by the shell.
pub struct ScheduledPosts {
    open: bool,
    items: Vec<ScheduledPost>,
    fixtures: FixtureSchedule,
    row_focus: BTreeMap<String, [FocusHandle; 2]>,
    tabs_focus: [FocusHandle; 2],
    tab: Tab,
    drafts: DraftPosts,
    account_drafts: Vec<SavedDraft>,
    drafts_state: DraftsState,
    return_focus: Option<FocusHandle>,
    loading: bool,
    error: Option<String>,
    focus: FocusHandle,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Drafts,
    Scheduled,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DraftsState {
    Ready,
    Loading,
    Failed,
}

/// Global handle to the sheet; installed by the shell.
pub struct ScheduledPostsHandle(pub Entity<ScheduledPosts>);
impl Global for ScheduledPostsHandle {}

impl ScheduledPosts {
    /// A closed sheet.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            open: false,
            items: Vec::new(),
            fixtures: FixtureSchedule::new(crate::data::fixtures::sample_scheduled_posts()),
            row_focus: BTreeMap::new(),
            tabs_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            tab: Tab::Drafts,
            drafts: DraftPosts::new(),
            account_drafts: Vec::new(),
            drafts_state: DraftsState::Ready,
            return_focus: None,
            loading: false,
            error: None,
            focus: cx.focus_handle().tab_stop(true),
        }
    }

    /// Whether the sheet is showing.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Closes the sheet.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.open = false;
        if let Some(focus) = self.return_focus.take() {
            focus.focus(window, cx);
        }
        cx.notify();
    }

    fn select(&mut self, tab: Tab, cx: &mut Context<'_, Self>) {
        self.tab = tab;
        if tab == Tab::Scheduled {
            if crate::service::use_fixtures(cx) {
                self.sync_stops(cx);
            } else {
                self.load(cx);
            }
        } else if !crate::service::use_fixtures(cx) && self.drafts_state != DraftsState::Loading {
            self.load_drafts(cx);
        }
        cx.notify();
    }

    fn rows(&self, cx: &App) -> &[ScheduledPost] {
        if crate::service::use_fixtures(cx) {
            self.fixtures.rows()
        } else {
            &self.items
        }
    }

    fn sync_stops(&mut self, cx: &App) {
        let ids: Vec<_> = self.rows(cx).iter().map(|row| row.id.clone()).collect();
        self.row_focus.retain(|id, _| ids.contains(id));
        for id in ids {
            self.row_focus
                .entry(id)
                .or_insert_with(|| std::array::from_fn(|_| cx.focus_handle().tab_stop(true)));
        }
    }

    fn step(&self, forward: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        let mut stops = vec![&self.focus, &self.tabs_focus[0], &self.tabs_focus[1]];
        if self.tab == Tab::Scheduled {
            let fixture = crate::service::use_fixtures(cx);
            for row in self.rows(cx) {
                if let Some([edit, delete]) = self.row_focus.get(&row.id) {
                    if fixture || row.request.is_some() {
                        stops.push(edit);
                    }
                    stops.push(delete);
                }
            }
        }
        let current = stops.iter().position(|focus| focus.is_focused(window));
        if let Some(focus) = stops.get(next_stop(current, stops.len(), forward)) {
            focus.focus(window, cx);
        }
    }

    /// Reads the scheduled posts, replacing whatever the list held.
    fn load(&mut self, cx: &mut Context<'_, Self>) {
        self.loading = true;
        self.error = None;
        cx.notify();
        let read = crate::service::fetch_scheduled_posts(cx);
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                this.loading = false;
                match read {
                    Ok(items) => {
                        this.items = items;
                        this.sync_stops(cx);
                    }
                    Err(reason) => this.error = Some(reason),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

fn next_stop(current: Option<usize>, count: usize, forward: bool) -> usize {
    match current {
        Some(ix) if forward => (ix + 1) % count,
        Some(ix) => (ix + count - 1) % count,
        None if forward => 0,
        None => count - 1,
    }
}

/// Deletes one scheduled post and reloads the list it came from.
fn delete(id: String, cx: &mut Context<'_, ScheduledPosts>) {
    let write = crate::service::delete_scheduled_post(id, cx);
    cx.spawn(async move |this, cx| {
        let result = write.await;
        this.update(cx, |this, cx| {
            match result {
                Ok(()) => this.load(cx),
                Err(reason) => {
                    log::warn!("deleting a scheduled post failed: {reason}");
                    crate::shell::toast::show_message(cx, "Scheduled post could not be deleted.");
                }
            }
            cx.notify();
        })
        .ok();
    })
    .detach();
}

impl Render for ScheduledPosts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let pal = theme::pal(cx);
        let close = cx.listener(|this: &mut ScheduledPosts, _, window, cx| this.close(window, cx));
        let card = div()
            .id("scheduled-posts")
            .w(size::SCHEDULED_SHEET())
            .max_h(size::SETTINGS_DIALOG_HEIGHT())
            .rounded(radius::MODAL())
            .bg(pal.bg)
            .border_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(header(pal, &self.focus, window, close))
            .child(self.tabs(pal, window, cx))
            .child(
                div()
                    .id("unsent-rows")
                    .overflow_y_scroll()
                    .child(self.body(pal, window, cx)),
            );
        div()
            .id("scheduled-scrim")
            .absolute()
            .inset_0()
            .bg(pal.modal_scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_click(
                cx.listener(|this: &mut ScheduledPosts, _, window, cx| this.close(window, cx)),
            )
            .child(card.on_click(|_, _, cx| cx.stop_propagation()))
            .into_any_element()
    }
}

impl ScheduledPosts {
    fn tabs(&self, pal: Pal, window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        let sheet = cx.entity().downgrade();
        crate::ui::components::tabs::tabs_growing_labels_focused(
            "unsent-tabs",
            &["Drafts", "Scheduled"],
            usize::from(self.tab == Tab::Scheduled),
            crate::ui::components::tabs::TabInsets::standard(gpui::Pixels::ZERO),
            &self.tabs_focus,
            window,
            Rc::new(move |ix, _, cx| {
                if let Some(sheet) = sheet.upgrade() {
                    let tab = if ix == 0 { Tab::Drafts } else { Tab::Scheduled };
                    sheet.update(cx, |sheet, cx| sheet.select(tab, cx));
                }
            }),
            pal,
        )
    }

    fn load_drafts(&mut self, cx: &mut Context<'_, Self>) {
        self.drafts_state = DraftsState::Loading;
        let read = crate::service::fetch_account_drafts(cx);
        cx.spawn(async move |this, cx| {
            let result = read.await;
            this.update(cx, |this, cx| {
                this.drafts_state = DraftsState::Ready;
                if let Ok(rows) = result {
                    this.account_drafts = rows.into_iter().map(SavedDraft::from).collect();
                } else {
                    this.account_drafts.clear();
                    this.drafts_state = DraftsState::Failed;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn draft_rows(&self, pal: Pal, cx: &Context<'_, Self>) -> AnyElement {
        let sample = crate::service::use_fixtures(cx);
        let local = self
            .drafts
            .rows()
            .iter()
            .filter(|row| sample || row.id.local() != Some(1));
        let account = self.account_drafts.iter().filter(|_| !sample);
        let mut rows = account.chain(local).peekable();
        let status = if !sample && self.drafts_state == DraftsState::Loading {
            Some("Loading drafts from X…")
        } else if !sample && self.drafts_state == DraftsState::Failed {
            Some("Couldn’t load drafts from X. Showing drafts on this device.")
        } else if rows.peek().is_none() {
            Some("Not ready to post just yet? Save it to your drafts or schedule it for later.")
        } else {
            None
        };
        div()
            .flex()
            .flex_col()
            .when_some(status, |el, status| el.child(note(pal, status)))
            .children(rows.map(|row| draft_row(row, pal, cx)))
            .into_any_element()
    }

    /// The list: a loading line, a failure, the empty state or the rows.
    fn body(&self, pal: Pal, window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        if self.tab == Tab::Drafts {
            return self.draft_rows(pal, cx);
        }
        let rows = self.rows(cx);
        let fixture = crate::service::use_fixtures(cx);
        if !fixture && self.loading {
            return note(pal, "Loading unsent posts");
        }
        if let Some(error) = self.error.as_ref().filter(|_| !fixture) {
            return note(pal, error);
        }
        if rows.is_empty() {
            return note(
                pal,
                "Not ready to post just yet? Save it to your drafts or schedule it for later.",
            );
        }
        div()
            .flex()
            .flex_col()
            .children(rows.iter().filter_map(|item| {
                self.row_focus
                    .get(&item.id)
                    .map(|focus| row(item, focus, fixture || item.request.is_some(), pal, window))
            }))
            .into_any_element()
    }
}

/// A draft row has separate open and delete targets.
fn draft_row(saved: &SavedDraft, pal: Pal, cx: &Context<'_, ScheduledPosts>) -> AnyElement {
    let id = saved.id.clone();
    let open = id.clone();
    let key = id.row_key();
    let text = if saved.draft.text.trim().is_empty() {
        "Draft with attachments".to_owned()
    } else {
        saved.draft.text.clone()
    };
    div()
        .id(key)
        .min_h(size::SCHEDULED_ROW())
        .px(space::LG())
        .flex()
        .items_center()
        .gap(space::MD())
        .border_b_1()
        .border_color(pal.divider)
        .child(
            div()
                .id("draft-open")
                .flex_1()
                .min_w_0()
                .py(space::MD())
                .cursor_pointer()
                .hover(move |style| style.bg(pal.hover))
                .with_text(type_scale::BODY())
                .line_clamp(2)
                .on_click(
                    cx.listener(move |this, _, window, cx| this.open_draft(&open, window, cx)),
                )
                .child(text),
        )
        .child(delete_button("draft-delete", pal, move |_, _, cx| {
            ask_delete_draft(id.clone(), cx);
        }))
        .into_any_element()
}

fn ask_delete_draft(id: DraftId, cx: &mut App) {
    super::confirm::ask(
        "Delete draft?",
        Some("This can’t be undone."),
        "Delete",
        true,
        move |cx| {
            if let Some(sheet) = handle(cx) {
                sheet.update(cx, |sheet, cx| sheet.delete_draft(id.clone(), cx));
            }
        },
        cx,
    );
}

fn delete_button(
    id: impl Into<gpui::ElementId>,
    pal: Pal,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .size(size::ACTION_TARGET())
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |style| style.bg(pal.hover))
        .on_click(on_click)
        .child(icon_el(
            Icon::Trash,
            pal.destructive,
            tokens::icon::CONTEXT(),
        ))
}

/// One scheduled row: its text, when it will send, and a delete button.
fn row(
    item: &ScheduledPost,
    focus: &[FocusHandle; 2],
    can_edit: bool,
    pal: Pal,
    window: &Window,
) -> AnyElement {
    let id = gpui::SharedString::from(item.id.clone());
    let editable = item.clone();
    div()
        .id(id.clone())
        .min_h(size::SCHEDULED_ROW())
        .px(space::LG())
        .py(space::MD())
        .flex()
        .items_center()
        .gap(space::MD())
        .border_b_1()
        .border_color(pal.divider)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .with_text(type_scale::BODY())
                        .text_color(pal.fg)
                        .line_clamp(2)
                        .child(item.text.clone()),
                )
                .child(
                    div()
                        .with_text(type_scale::CAPTION())
                        .text_color(pal.fg_secondary)
                        .child(format!("Scheduled for: {}", scheduled_for(item.execute_at))),
                ),
        )
        .when(can_edit, |el| {
            el.child(track_focus_ring(
                div()
                    .id("scheduled-edit")
                    .h(size::BUTTON())
                    .px(space::SM())
                    .rounded_full()
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .with_text(type_scale::CAPTION())
                    .text_color(pal.accent)
                    .hover(move |style| style.bg(pal.hover))
                    .on_click(move |_, window, cx| {
                        super::schedule_dialog::edit_time(&editable, window, cx);
                    })
                    .child("Edit time"),
                focus.first(),
                window,
                pal,
            ))
        })
        .child(track_focus_ring(
            delete_button("scheduled-delete", pal, move |_, _, cx| {
                ask_delete_scheduled(id.to_string(), cx);
            }),
            focus.get(1),
            window,
            pal,
        ))
        .into_any_element()
}

fn ask_delete_scheduled(id: String, cx: &mut App) {
    let fixture = crate::service::use_fixtures(cx);
    super::confirm::ask(
        "Delete scheduled post?",
        Some("This post won’t be sent."),
        "Delete",
        true,
        move |cx| {
            if crate::service::use_fixtures(cx) != fixture {
                return;
            }
            let id = id.clone();
            super::with_compose_window(cx, move |window, cx| {
                if let Some(sheet) = handle(cx) {
                    sheet.update(cx, |sheet, cx| {
                        if fixture {
                            sheet.fixtures.delete(&id);
                            sheet.focus.focus(window, cx);
                            sheet.sync_stops(cx);
                            cx.notify();
                        } else {
                            delete(id, cx);
                        }
                    });
                }
            });
        },
        cx,
    );
}

/// The sheet's title bar: "Unsent posts" and a close button.
fn header(
    pal: Pal,
    focus: &FocusHandle,
    window: &Window,
    close: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .h(size::HEADER())
        .px(space::LG())
        .flex()
        .items_center()
        .gap(space::MD())
        .child(track_focus_ring(
            div()
                .id("scheduled-close")
                .size(size::ACTION_TARGET())
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |style| style.bg(pal.hover))
                .on_click(close)
                .child(icon_el(Icon::Close, pal.fg, size::COMPOSE_TOOL_GLYPH())),
            Some(focus),
            window,
            pal,
        ))
        .child(
            div()
                .with_text(type_scale::BODY())
                .font_weight(weight::BOLD)
                .text_color(pal.fg)
                .child("Unsent posts"),
        )
        .into_any_element()
}

/// The sheet's one-line states: loading, a refusal and the empty list.
fn note(pal: Pal, text: &str) -> AnyElement {
    div()
        .px(space::LG())
        .py(space::XXL())
        .flex()
        .justify_center()
        .child(
            div()
                .with_text(type_scale::BODY())
                .text_color(pal.fg_secondary)
                .child(text.to_owned()),
        )
        .into_any_element()
}

/// When a scheduled post will send, in the local zone: "Dec 2, 2026 1:00 PM".
fn scheduled_for(execute_at: i64) -> String {
    chrono::DateTime::from_timestamp(execute_at, 0).map_or_else(
        || String::from("an unknown time"),
        |utc| {
            utc.with_timezone(&chrono::Local)
                .format("%b %-d, %Y %-I:%M %p")
                .to_string()
        },
    )
}

impl ScheduledPosts {
    fn delete_draft(&mut self, id: DraftId, cx: &mut Context<'_, Self>) {
        if let DraftId::Local(id) = id {
            self.drafts.delete(id);
            cx.notify();
            return;
        }
        if self.drafts_state == DraftsState::Loading
            || crate::service::use_fixtures(cx)
            || !self.account_drafts.iter().any(|row| row.id == id)
        {
            return;
        }
        let DraftId::Account(account_id) = &id else {
            return;
        };
        self.drafts_state = DraftsState::Loading;
        let write = crate::service::delete_account_draft(account_id.clone(), cx);
        cx.spawn(async move |this, cx| {
            let result = write.await;
            this.update(cx, |this, cx| {
                this.drafts_state = DraftsState::Ready;
                if result.is_ok() {
                    this.account_drafts.retain(|row| row.id != id);
                } else {
                    super::confirm::ask(
                        "Draft not deleted",
                        Some("X did not confirm the deletion."),
                        "OK",
                        false,
                        |_| {},
                        cx,
                    );
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn open_draft(&mut self, id: &DraftId, window: &mut Window, cx: &mut Context<'_, Self>) {
        let saved = match id {
            DraftId::Local(id) => self.drafts.get(*id),
            DraftId::Account(_)
                if self.drafts_state != DraftsState::Loading
                    && !crate::service::use_fixtures(cx) =>
            {
                self.account_drafts.iter().find(|row| &row.id == id)
            }
            DraftId::Account(_) => None,
        };
        let Some(saved) = saved.cloned() else { return };
        if !saved.editable {
            super::confirm::ask(
                "Open this draft on X",
                Some("xrs can’t edit this draft without losing some of its content."),
                "OK",
                false,
                |_| {},
                cx,
            );
            return;
        }
        let Some(shell) = super::shell_handle(cx) else {
            return;
        };
        if shell.read(cx).compose_has_changes(cx) {
            super::confirm::ask(
                "Replace current post?",
                Some("Opening this draft will discard what’s in the composer."),
                "Open draft",
                false,
                move |cx| replace_current(saved.clone(), cx),
                cx,
            );
        } else {
            self.close(window, cx);
            shell.update(cx, |shell, cx| shell.open_saved_draft(saved, window, cx));
        }
    }
}

fn replace_current(saved: SavedDraft, cx: &mut App) {
    super::with_compose_window(cx, move |window, cx| {
        if let (Some(sheet), Some(shell)) = (handle(cx), super::shell_handle(cx)) {
            sheet.update(cx, |sheet, cx| sheet.close(window, cx));
            shell.update(cx, |shell, cx| shell.open_saved_draft(saved, window, cx));
        }
    });
}

fn handle(cx: &App) -> Option<Entity<ScheduledPosts>> {
    cx.try_global::<ScheduledPostsHandle>()
        .map(|handle| handle.0.clone())
}

/// Saves to the session-only list when the account is offline.
pub(super) fn save_draft(
    id: Option<u64>,
    draft: ComposeDraft,
    media: Vec<super::compose_media::Attachment>,
    cx: &mut App,
) {
    if let Some(sheet) = handle(cx) {
        sheet.update(cx, |sheet, cx| {
            sheet.drafts.save(id, draft, media);
            cx.notify();
        });
    }
}

/// Removes a local copy after its account save has succeeded.
pub(super) fn forget_local_draft(id: u64, cx: &mut App) {
    if let Some(sheet) = handle(cx) {
        sheet.update(cx, |sheet, cx| {
            sheet.drafts.delete(id);
            cx.notify();
        });
    }
}

/// Opens Unsent posts on the chosen tab.
pub fn open(scheduled: bool, window: &mut Window, cx: &mut App) {
    let Some(sheet) = handle(cx) else { return };
    sheet.update(cx, |sheet, cx| {
        sheet.return_focus = window.focused(cx);
        sheet.open = true;
        sheet.select(
            if scheduled {
                Tab::Scheduled
            } else {
                Tab::Drafts
            },
            cx,
        );
        sheet.focus.focus(window, cx);
    });
}

/// Whether Unsent posts is taking keyboard input.
pub(super) fn is_open(cx: &App) -> bool {
    handle(cx).is_some_and(|sheet| sheet.read(cx).is_open())
}

/// Keeps the keyboard on Unsent posts, rather than its underlying composer.
pub(super) fn focus_step(forward: bool, cx: &mut App) -> bool {
    let Some(sheet) = handle(cx).filter(|sheet| sheet.read(cx).is_open()) else {
        return false;
    };
    super::with_compose_window(cx, move |window, cx| {
        sheet.update(cx, |sheet, cx| sheet.step(forward, window, cx));
    });
    true
}

/// Opens the first queued fixture in the edit dialog for captures.
pub(super) fn edit_fixture_aid(window: &mut Window, cx: &mut App) {
    if !crate::service::use_fixtures(cx) {
        return;
    }
    if let Some(row) = handle(cx).and_then(|sheet| sheet.read(cx).fixtures.rows().first().cloned())
    {
        super::schedule_dialog::edit_time(&row, window, cx);
    }
}

/// Changes only the time on X, or moves the local sample row.
pub(super) fn move_time(row: ScheduledPost, execute_at: i64, cx: &mut App) -> bool {
    let Some(sheet) = handle(cx) else {
        return false;
    };
    sheet.update(cx, |sheet, cx| {
        if crate::service::use_fixtures(cx) {
            let moved = sheet.fixtures.move_time(&row.id, execute_at);
            cx.notify();
            return moved;
        }
        if sheet.loading || !sheet.items.iter().any(|item| item.id == row.id) {
            return false;
        }
        sheet.loading = true;
        cx.notify();
        let write = crate::service::edit_scheduled_post(row, execute_at, cx);
        cx.spawn(async move |sheet, cx| {
            let result = write.await;
            sheet.update(cx, |sheet, cx| {
                sheet.loading = false;
                if result.is_ok() {
                    sheet.load(cx);
                    super::toast::show_message(cx, "Scheduled time changed.");
                } else {
                    super::confirm::ask(
                        "Scheduled time not changed",
                        Some("X did not confirm the change. Check Scheduled before trying again."),
                        "OK", false, |_| {}, cx,
                    );
                }
                cx.notify();
            }).ok();
        })
        .detach();
        true
    })
}

/// Adds a newly scheduled fixture to the same local list.
pub(super) fn add_fixture(text: String, execute_at: i64, cx: &mut App) {
    if crate::service::use_fixtures(cx)
        && let Some(sheet) = handle(cx)
    {
        sheet.update(cx, |sheet, cx| {
            sheet.fixtures.add(text, execute_at);
            sheet.sync_stops(cx);
            cx.notify();
        });
    }
}

/// Closes the sheet if it is up; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(sheet) = handle(cx) else {
        return false;
    };
    if !sheet.read(cx).is_open() {
        return false;
    }
    super::with_compose_window(cx, move |window, cx| {
        sheet.update(cx, |sheet, cx| sheet.close(window, cx));
    });
    true
}

#[cfg(test)]
mod tests {
    use super::{next_stop, scheduled_for};

    #[test]
    fn tab_wraps_but_never_leaves_the_scheduled_controls() {
        let count = 7; // Close, two tabs, then edit and delete in each of two rows.
        assert_eq!(next_stop(Some(2), count, true), 3);
        for ix in 3..count - 1 {
            assert_eq!(next_stop(Some(ix), count, true), ix + 1);
            assert_eq!(next_stop(Some(ix + 1), count, false), ix);
        }
        assert_eq!(next_stop(Some(count - 1), count, true), 0);
        assert_eq!(next_stop(Some(0), count, false), count - 1);
    }

    #[test]
    fn a_scheduled_row_names_local_time() {
        let text = scheduled_for(1_800_000_000);
        assert!(text.contains(',') && text.contains(':'), "{text}");
        assert!(text.ends_with("AM") || text.ends_with("PM"), "{text}");
    }
}
