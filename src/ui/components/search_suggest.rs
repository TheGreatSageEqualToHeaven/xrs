//! x-web's search dropdown: recent searches, the "Search for" row, the
//! accounts and topics the typeahead endpoint suggests, and the keyboard model
//! that moves the highlight through them.
//!
//! [`SearchSuggestions`] wraps the caller's [`TextInput`]: it watches the
//! text, debounces one typeahead request per pause, and renders the panel. The
//! caller owns the field and puts the panel in the same relative box, so the
//! list drops under the pill whichever surface draws it (the discovery column
//! or the search page header).
//!
//! Up/Down/Enter/Escape arrive as [`InputEvent`] navigation events from the
//! single-line field, so the dropdown drives its highlight without owning a
//! second focus handle. The row order and the wrap-around step are pure
//! functions with tests.

use std::time::Duration;

use gpui::{
    AnyElement, App, Context, Entity, ParentElement as _, Pixels, Render, SharedString,
    Subscription, Window, div, prelude::*,
};
use log::debug;

use crate::data::{Typeahead, User};
use crate::prefs;
use crate::service;
use crate::ui::components::avatar::avatar;
use crate::ui::components::avatar::verified_badge;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::input::{InputEvent, TextInput};
use crate::ui::nav::{self, Route};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{
    self, WithTextStyle, avatar as avatar_size, icon as icon_size, radius, size, space, type_scale,
    weight,
};

/// The sentence x-web prints in the dropdown under an empty, focused field
/// (the served bundle's "Try searching for people, lists, or keywords").
const EMPTY_HINT: &str = "Try searching for people, lists, or keywords";

/// How long typing must pause before the typeahead request goes out.
const DEBOUNCE: Duration = Duration::from_millis(220);

/// Shortest query the typeahead endpoint is asked about.
const MIN_QUERY: usize = 2;

/// How many account suggestions the panel shows.
const SUGGESTION_LIMIT: usize = 5;

/// How many topic chips the panel shows.
const TOPIC_LIMIT: usize = 3;

/// How many recent searches the empty field lists.
const RECENT_LIMIT: usize = 8;

/// One selectable row of the dropdown, in draw order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Row {
    /// The "Search for ..." row, which runs the typed text.
    Search,
    /// The account at this index of the typeahead answer.
    User(usize),
    /// The topic at this index.
    Topic(usize),
    /// The stored search at this index of the shown list.
    Recent(usize),
}

/// The rows the panel shows, in x-web's order: the fallback "Search for" row
/// when the typeahead answered nothing, then the accounts, the topic chips,
/// and finally the stored searches that match.
///
/// With an empty field x-web lists its recent searches (its i18n carries no
/// typeahead "Saved searches", and the live advanced page has no save action).
pub(crate) fn suggestion_rows(
    query: &str,
    users: usize,
    topics: usize,
    recents: usize,
    with_search_row: bool,
) -> Vec<Row> {
    let mut rows = Vec::with_capacity(users + topics + recents + 1);
    if query.is_empty() {
        rows.extend((0..recents).map(Row::Recent));
        return rows;
    }
    if with_search_row {
        rows.push(Row::Search);
    }
    rows.extend((0..users).map(Row::User));
    rows.extend((0..topics).map(Row::Topic));
    rows.extend((0..recents).map(Row::Recent));
    rows
}

/// Whether the "Search for" row draws.
///
/// A live probe of the typeahead put it first for every query it answered
/// without query suggestions: `@ada` reads `Search for "@ada"` over the
/// account rows, and a pasted status URL reads `Search for "<url>"` over the
/// accounts the URL's words match (x-web has no "go to @handle" or "go to
/// post" row at all). The magnifier suggestion rows take its place when the
/// typeahead has them (`rust` listed `rust`, `rustrav`, `rust けんさ`), and
/// our topic rows are that shape, so a query with a topic keeps them alone.
/// Enter runs the typed text with nothing highlighted, so the action is never
/// lost.
fn search_row_visible(query: &str, topics: usize) -> bool {
    !query.is_empty() && topics == 0
}

/// What activating a highlighted row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowIntent {
    /// Open the account's profile page.
    Profile,
    /// Run a search: the query row, a topic, or a stored phrase.
    Search,
}

/// x-web's combobox: Enter on an account opens its profile, every other row
/// runs its search. Kept pure so the action mapping has a test.
pub(crate) fn row_intent(row: Row) -> RowIntent {
    match row {
        Row::User(_) => RowIntent::Profile,
        Row::Search | Row::Topic(_) | Row::Recent(_) => RowIntent::Search,
    }
}

/// The next highlight after `current` when Up/Down moves `delta` steps.
///
/// The list wraps at both ends, like x-web's combobox, and a list with no rows
/// has no highlight. From nothing, Down starts at the first row and Up at the
/// last.
pub(crate) fn step_selection(current: Option<usize>, len: usize, delta: isize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let len = len.cast_signed();
    let next = match current {
        Some(ix) => (ix.cast_signed() + delta).rem_euclid(len),
        None if delta < 0 => len - 1,
        None => 0,
    };
    Some(next.cast_unsigned())
}

/// One keyboard key the dropdown answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyPress {
    Up,
    Down,
    Enter,
    Escape,
}

/// What a key does to the dropdown. The rules match x-web's combobox: Up and
/// Down move the highlight (wrapping, starting at the far end), Enter runs the
/// highlighted row or submits the typed text when nothing is highlighted, and
/// Escape closes the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyAction {
    Move(isize),
    Close,
    Activate,
    Submit,
}

/// The dropdown key a field event carries, if any.
///
/// The field emits these for the keys bound in its own key context; Changed,
/// Submit, Focus and Blur are not navigation and map to `None` here (Submit is
/// handled separately because it depends on whether a row is highlighted).
fn event_key(event: &InputEvent) -> Option<KeyPress> {
    match event {
        InputEvent::Previous => Some(KeyPress::Up),
        InputEvent::Next => Some(KeyPress::Down),
        InputEvent::Escape => Some(KeyPress::Escape),
        _ => None,
    }
}

/// Maps a typeahead key to its highlight, activation or close action.
pub(crate) fn key_action(key: KeyPress, selected: Option<usize>, rows: usize) -> KeyAction {
    match key {
        KeyPress::Up => KeyAction::Move(-1),
        KeyPress::Down => KeyAction::Move(1),
        KeyPress::Escape => KeyAction::Close,
        // A stale highlight (the rows changed under it) cannot activate.
        KeyPress::Enter if selected.is_some() && rows > 0 => KeyAction::Activate,
        KeyPress::Enter => KeyAction::Submit,
    }
}

/// The stored searches that match a typed query, newest first. The exact
/// query is not repeated: the "Search for" row already offers it.
fn matching_recents<'a>(recents: &'a [String], query: &str) -> Vec<&'a String> {
    if query.is_empty() {
        return Vec::new();
    }
    let needle = query.to_lowercase();
    recents
        .iter()
        .filter(|recent| !recent.eq_ignore_ascii_case(query))
        .filter(|recent| recent.to_lowercase().contains(&needle))
        .collect()
}

/// The dropdown under a search field.
pub struct SearchSuggestions {
    input: Entity<TextInput>,
    /// The trimmed text the open panel is showing rows for.
    query: String,
    users: Vec<User>,
    topics: Vec<String>,
    /// The highlighted row, if the arrow keys have picked one.
    selected: Option<usize>,
    generation: u64,
    open: bool,
    /// Whether the field has been focused since the page opened. Typing only
    /// opens the panel once it has, so a page that prefills its query does not
    /// pop the dropdown; a stray blur (the OS moving focus while our window is
    /// not foreground) must not keep it shut either.
    touched: bool,
    /// Set by `seed` so the first painted frame focuses the field: the
    /// screenshot aid opens the panel, and the panel only draws for a focused
    /// field.
    focus_on_render: bool,
    /// Text the next painted frame writes into the field. `XRS_SUGGEST_FOCUS`
    /// asks for it so the box shows the seeded query and the panel's rows
    /// match; writing a field needs the window, which `seed` does not hold.
    pending_text: Option<String>,
    _subscription: Subscription,
}

impl SearchSuggestions {
    /// Watches `input` and renders the dropdown under it.
    pub fn new(input: Entity<TextInput>, cx: &mut Context<'_, Self>) -> Self {
        let subscription = cx.subscribe(&input, Self::on_input);
        Self {
            input,
            query: String::new(),
            users: Vec::new(),
            topics: Vec::new(),
            selected: None,
            generation: 0,
            open: false,
            touched: false,
            focus_on_render: false,
            pending_text: None,
            _subscription: subscription,
        }
    }

    /// Follows the field: typing opens the panel and clears the highlight,
    /// Up/Down move it, Enter opens the highlighted row (or runs the text),
    /// Escape closes the panel, and losing focus closes it at paint time.
    fn on_input(
        &mut self,
        _input: Entity<TextInput>,
        event: &InputEvent,
        cx: &mut Context<'_, Self>,
    ) {
        // The field's own bindings (input::actions binds up, down and escape
        // in the TextInput context) turn the keys into these events, so this is
        // the live link between the panel and the key model: a single-line
        // field emits Previous on Up, Next on Down, Escape on Escape and
        // Submit on Enter, and Escape leaves the text alone.
        if let Some(key) = event_key(event) {
            self.apply_key(key, cx);
            cx.notify();
            return;
        }
        match event {
            InputEvent::Changed(text) => {
                let query = text.trim().to_owned();
                if self.touched {
                    self.open = true;
                }
                self.selected = None;
                if query == self.query {
                    return;
                }
                self.query = query;
                self.start_typeahead(cx);
            }
            InputEvent::Focus => {
                self.touched = true;
                self.open = true;
                self.selected = None;
            }
            // Blur: the event order around a fresh window is not reliable - a
            // rebuild can deliver a blur while the field keeps (or regains)
            // focus, which used to close the panel the click had just opened.
            // Visibility is settled against the real focus in `render`
            // instead, so this event only asks for a repaint.
            //
            // Previous/Next/Escape are handled by `event_key` above; they are
            // listed so the match stays total.
            InputEvent::Previous | InputEvent::Next | InputEvent::Escape | InputEvent::Blur => {}
            InputEvent::Submit(text) => {
                let rows = self.current_rows(cx).len();
                match key_action(KeyPress::Enter, self.selected, rows) {
                    KeyAction::Activate => {
                        if let Some(row) = self.selected_row(cx) {
                            self.activate(row, cx);
                        }
                    }
                    _ => self.run(text.clone(), cx),
                }
            }
        }
        cx.notify();
    }

    /// Opens the panel with `text` already in the field.
    ///
    /// This is the `XRS_SUGGEST` screenshot aid: a run cannot type, so it seeds
    /// the field the way a person would and lets the panel render its rows.
    pub fn seed(&mut self, text: &str, cx: &mut Context<'_, Self>) {
        text.trim().clone_into(&mut self.query);
        if keep_field_focused() {
            self.pending_text = Some(text.trim().to_owned());
        }
        self.touched = true;
        self.open = true;
        self.selected = None;
        self.focus_on_render = true;
        self.start_typeahead(cx);
        cx.notify();
    }

    /// Whether the dropdown is drawn (its field still has focus and a row or
    /// hint is showing). The header pill follows this: x-web widens a focused
    /// compact field only while its panel is open, and Escape hands the
    /// overflow dots back.
    pub fn is_open(&self) -> bool {
        // The escape aid is read here because the focus aid re-opens the panel
        // every frame; the pill needs a stable closed state to be shot in.
        self.open && crate::dev_aid::aid("XRS_SUGGEST_ESCAPE").is_none()
    }

    /// Applies the two keyboard screenshot aids once the rows exist: the
    /// typeahead lands after the seed, so a selection made there would be
    /// cleared as stale. Returns true when the escape aid closed the panel.
    fn apply_keyboard_aid(&mut self, rows: usize, cx: &mut Context<'_, Self>) -> bool {
        if let Some(ix) = crate::dev_aid::value("XRS_SUGGEST_SELECTED")
            && let Ok(ix) = ix.trim().parse::<usize>()
            && ix < rows
        {
            self.selected = Some(ix);
        }
        if crate::dev_aid::aid("XRS_SUGGEST_ESCAPE").is_some() {
            // The state a person reaches with Escape: the field keeps focus,
            // the panel closes and the compact header takes its dots back.
            self.open = false;
            self.selected = None;
            // The page's pill follows the panel, so the close must repaint it.
            cx.notify();
            return true;
        }
        false
    }

    /// The rows the open panel shows right now, for the arrow keys.
    fn current_rows(&self, cx: &App) -> Vec<Row> {
        let query = self.input.read(cx).text().trim().to_owned();
        // `XRS_SUGGEST_NO_HISTORY` drops the stored lists for a capture, so
        // the empty field's hint can be seen on an account that has them.
        let no_history = crate::dev_aid::aid("XRS_SUGGEST_NO_HISTORY").is_some();
        let recents = if no_history {
            Vec::new()
        } else {
            prefs::recent_searches(cx)
        };
        let (recent_count, with_search) = if query.is_empty() {
            (recents.len().min(RECENT_LIMIT), false)
        } else {
            (matching_recents(&recents, &query).len(), true)
        };
        suggestion_rows(
            &query,
            self.users.len().min(SUGGESTION_LIMIT),
            self.topics.len().min(TOPIC_LIMIT),
            recent_count,
            with_search,
        )
    }

    /// The highlighted row, if it still exists after the answer changed.
    fn selected_row(&self, cx: &App) -> Option<Row> {
        let rows = self.current_rows(cx);
        self.selected.and_then(|ix| rows.get(ix).copied())
    }

    /// Applies one key's pure action to the panel.
    fn apply_key(&mut self, key: KeyPress, cx: &mut Context<'_, Self>) {
        let rows = self.current_rows(cx).len();
        match key_action(key, self.selected, rows) {
            KeyAction::Move(delta) => self.selected = step_selection(self.selected, rows, delta),
            KeyAction::Close => {
                self.close();
                self.selected = None;
            }
            KeyAction::Activate => {
                if let Some(row) = self.selected_row(cx) {
                    self.activate(row, cx);
                }
            }
            KeyAction::Submit => {}
        }
    }

    /// Runs the highlighted row's action through the pure intent mapping: an
    /// account opens its profile, every other row runs its query (a topic,
    /// a stored phrase, or the typed text).
    fn activate(&mut self, row: Row, cx: &mut Context<'_, Self>) {
        match row_intent(row) {
            RowIntent::Profile => {
                if let Row::User(ix) = row
                    && let Some(user) = self.users.get(ix)
                {
                    self.open_profile(user.screen_name.clone(), cx);
                }
            }
            RowIntent::Search => {
                let text = match row {
                    Row::Search => Some(self.input.read(cx).text().to_owned()),
                    Row::Topic(ix) => self.topics.get(ix).cloned(),
                    Row::Recent(ix) => {
                        let query = self.input.read(cx).text().trim().to_owned();
                        let recents = prefs::recent_searches(cx);
                        if query.is_empty() {
                            recents.get(ix).cloned()
                        } else {
                            matching_recents(&recents, &query)
                                .get(ix)
                                .map(|recent| (*recent).clone())
                        }
                    }
                    Row::User(_) => None,
                };
                if let Some(text) = text {
                    self.run(text, cx);
                }
            }
        }
    }

    /// Asks for the accounts and topics matching the current query, dropping
    /// an older answer when the text moved on.
    fn start_typeahead(&mut self, cx: &mut Context<'_, Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.users.clear();
        self.topics.clear();
        let query = self.query.clone();
        if query.chars().count() < MIN_QUERY {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let task = cx.update(|cx| service::fetch_typeahead(query.clone(), cx));
            let fetched = task.await;
            if let Err(err) = this.update(cx, |suggestions, cx| {
                suggestions.apply_typeahead(generation, fetched, cx);
            }) {
                debug!("search suggestions closed before the typeahead arrived: {err}");
            }
        })
        .detach();
    }

    /// Stores a finished typeahead answer when it is still the latest one.
    fn apply_typeahead(
        &mut self,
        generation: u64,
        fetched: Result<Typeahead, String>,
        cx: &mut Context<'_, Self>,
    ) {
        if generation != self.generation {
            return;
        }
        match fetched {
            Ok(found) => {
                self.users = found.users;
                self.topics = found.topics;
            }
            Err(message) => {
                debug!("typeahead unavailable: {message}");
                self.users.clear();
                self.topics.clear();
            }
        }
        cx.notify();
    }

    /// Runs a search from the field, recording it for the next dropdown.
    fn run(&mut self, text: String, cx: &mut Context<'_, Self>) {
        let query = text.trim().to_owned();
        if query.is_empty() {
            return;
        }
        prefs::record_search(cx, &query);
        self.close();
        nav::navigate(cx, Route::Search(query));
    }

    /// Opens an account suggestion instead of searching for it.
    fn open_profile(&mut self, handle: String, cx: &mut Context<'_, Self>) {
        self.close();
        nav::navigate(cx, Route::Profile(handle));
    }

    /// Forgets one recent search and repaints the list.
    fn forget(query: &str, cx: &mut Context<'_, Self>) {
        prefs::forget_search(cx, query);
        cx.notify();
    }

    /// Asks before emptying the recents, with x-web's copy: the question, the
    /// sentence under it, a red Clear and a Cancel.
    pub fn ask_clear(&mut self, cx: &mut Context<'_, Self>) {
        // The dialog covers the dropdown; a cancelled ask leaves the field
        // focused with no row highlighted.
        self.selected = None;
        let weak = cx.entity().downgrade();
        crate::shell::confirm::ask(
            "Clear all recent searches?",
            Some("This can’t be undone and you’ll remove all your recent searches."),
            "Clear",
            true,
            move |cx| {
                prefs::clear_searches(cx);
                if let Some(suggest) = weak.upgrade() {
                    suggest.update(cx, |suggest, cx| {
                        suggest.close();
                        cx.notify();
                    });
                }
            },
            cx,
        );
    }

    /// Hides the panel until the field changes again.
    fn close(&mut self) {
        self.open = false;
        self.users.clear();
        self.topics.clear();
    }
}

impl SearchSuggestions {
    /// Builds the panel's elements from the row model, drawing each section
    /// label the first time its group appears.
    #[expect(clippy::too_many_arguments, reason = "the row model and its sources")]
    fn row_elements(
        &self,
        rows: &[Row],
        query: &str,
        recents: &[String],
        matching: &[&String],
        selected: Option<usize>,
        pal: Pal,
        cx: &mut Context<'_, Self>,
    ) -> Vec<AnyElement> {
        let mut elements: Vec<AnyElement> = Vec::with_capacity(rows.len() + 3);
        let mut recent_labeled = false;
        for (ix, row) in rows.iter().enumerate() {
            let highlighted = selected == Some(ix);
            let before = elements.len();
            match *row {
                Row::Search => {
                    elements.push(Self::search_row(query, highlighted, pal, cx));
                }
                Row::User(user_ix) => {
                    if let Some(user) = self.users.get(user_ix) {
                        elements.push(Self::user_row(user_ix, user, highlighted, pal, cx));
                    }
                }
                Row::Topic(topic_ix) => {
                    if let Some(topic) = self.topics.get(topic_ix) {
                        elements.push(Self::topic_row(topic_ix, topic, highlighted, pal, cx));
                    }
                }
                Row::Recent(recent_ix) => {
                    if !recent_labeled {
                        elements.push(section_label("Recent", pal));
                        recent_labeled = true;
                    }
                    let shown: Option<&String> = if query.is_empty() {
                        recents.get(recent_ix)
                    } else {
                        matching.get(recent_ix).copied()
                    };
                    if let Some(recent) = shown {
                        elements.push(Self::recent_row(recent_ix, recent, highlighted, pal, cx));
                    }
                }
            }
            wrap_pointer_aid(&mut elements, before, ix, pal);
        }
        elements
    }
}

impl Render for SearchSuggestions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        if let Some(text) = self.pending_text.take() {
            self.input
                .update(cx, |input, cx| input.set_text(&text, window, cx));
        }
        if self.focus_on_render {
            self.focus_on_render = false;
            self.input.update(cx, |input, cx| input.focus(window, cx));
        }
        // Focus is settled by the time the frame paints, so ask the window
        // where it actually is: a blur that arrived as part of a rebind must
        // not close a panel the field still owns.
        // The focus aid also keeps a lost focus from closing the panel: the
        // page's own track_focus can take it back a frame later, which is what
        // the fixture captures kept hitting.
        let focused = self.input.read(cx).is_focused(window) || keep_field_focused();
        if !panel_visible(self.open, focused) {
            self.open = false;
            return div().into_any_element();
        }
        // `XRS_SUGGEST_NO_HISTORY` drops the stored lists for a capture, so
        // the empty field's hint can be seen on an account that has them.
        let no_history = crate::dev_aid::aid("XRS_SUGGEST_NO_HISTORY").is_some();
        let recents = if no_history {
            Vec::new()
        } else {
            prefs::recent_searches(cx)
        };
        // The field is the source of truth for what to show: a keystroke that
        // outran our own bookkeeping still lists its suggestions.
        let query = self.input.read(cx).text().trim().to_owned();
        let matching = matching_recents(&recents, &query);
        let rows = if query.is_empty() {
            if recents.is_empty() {
                // x-web keeps the panel up under the empty field and says what
                // the box is for.
                return panel(vec![empty_hint(pal)], pal).into_any_element();
            }
            suggestion_rows("", 0, 0, recents.len().min(RECENT_LIMIT), false)
        } else {
            let users = self.users.len().min(SUGGESTION_LIMIT);
            let topics = self.topics.len().min(TOPIC_LIMIT);
            suggestion_rows(
                &query,
                users,
                topics,
                matching.len(),
                search_row_visible(&query, self.topics.len()),
            )
        };
        if rows.is_empty() {
            return div().into_any_element();
        }
        if self.apply_keyboard_aid(rows.len(), cx) {
            return div().into_any_element();
        }
        if self.selected.is_some_and(|ix| ix >= rows.len()) {
            self.selected = None;
        }
        let selected = self.selected;
        let mut elements = self.row_elements(&rows, &query, &recents, &matching, selected, pal, cx);
        if !recents.is_empty() {
            elements.push(icon_row(
                "suggest-clear",
                None,
                "Clear all",
                false,
                false,
                pal,
                cx.listener(|page, _, _, cx| page.ask_clear(cx)),
            ));
        }
        panel(elements, pal).into_any_element()
    }
}

/// The fallback row's label: x-web's `Search for "<q>"`, with the whole
/// query in it. The row truncates at paint time, so a long or emoji query is
/// not cut in the string itself.
fn search_label(query: &str) -> String {
    format!("Search for \"{query}\"")
}

impl SearchSuggestions {
    /// "Search for <q>": runs the query as typed.
    fn search_row(
        query: &str,
        highlighted: bool,
        pal: Pal,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let hc = theme::high_contrast();
        let text = query.to_owned();
        let click = cx.listener(move |page, _, _, cx| page.run(text.clone(), cx));
        // x-web's fallback row (fresh 1100 probe: 52 tall, no glyph, the text
        // at the row's 16th pixel, 15/400). It is the only row when the
        // typeahead has nothing to suggest.
        div()
            .id("suggest-search")
            .w_full()
            .flex()
            .items_center()
            .px(space::LG())
            // x-web's 52px fallback row: 16px above and below its text, which
            // keeps it 20px under the card's top edge now that the panel has no
            // padding of its own.
            .pt(space::LG())
            .pb(space::LG())
            .when(highlighted, |el| el.bg(selected_row_bg(pal, hc)))
            // The live 1280 capture: a hovered row paints the same surface as the
            // highlight, and both can be lit at once (high contrast keeps them
            // apart; see `selected_row_bg`).
            .hover(move |style| style.bg(hovered_row_bg(pal, hc)))
            .when(force_row_hover(), |el| el.bg(hovered_row_bg(pal, hc)))
            .on_click(click)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .with_text(type_scale::BODY())
                    .truncate()
                    .child(SharedString::from(search_label(query))),
            )
            .into_any_element()
    }

    /// One suggested account.
    fn user_row(
        ix: usize,
        user: &User,
        highlighted: bool,
        pal: Pal,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let hc = theme::high_contrast();
        let handle = user.screen_name.clone();
        div()
            .id(("suggest-user", ix))
            .w_full()
            .flex()
            .items_center()
            // x-web's typeahead account rows: a 40px avatar 16 in and a 12px
            // vertical pad (64px rows, the text 8px after the avatar).
            .gap(space::SM())
            .px(space::LG())
            .py(space::MD())
            .when(highlighted, |el| el.bg(selected_row_bg(pal, hc)))
            .hover(move |style| style.bg(hovered_row_bg(pal, hc)))
            .when(force_row_hover(), |el| el.bg(hovered_row_bg(pal, hc)))
            .on_click(cx.listener(move |page, _, _, cx| page.open_profile(handle.clone(), cx)))
            .child(avatar(user, avatar_size::MD(), pal))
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
                                    .with_text(type_scale::BODY())
                                    .font_weight(weight::BOLD)
                                    .truncate()
                                    .child(crate::ui::text::display(&user.name)),
                            )
                            .when_some(verified_badge(user, pal), ParentElement::child),
                    )
                    .child(
                        div()
                            .with_text(type_scale::CAPTION())
                            .text_color(pal.fg_secondary)
                            .truncate()
                            .child(format!(
                                "@{}",
                                crate::ui::text::sanitize(&user.screen_name)
                            )),
                    ),
            )
            .into_any_element()
    }

    /// One topic chip: x-web draws the hash glyph and the topic name.
    fn topic_row(
        ix: usize,
        topic: &str,
        highlighted: bool,
        pal: Pal,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let text = topic.to_owned();
        icon_row(
            ("suggest-topic", ix),
            Some(Icon::Search),
            &format!("#{topic}"),
            highlighted,
            true,
            pal,
            cx.listener(move |page, _, _, cx| page.run(text.clone(), cx)),
        )
    }

    /// One stored search: the row runs it, the cross forgets it.
    fn recent_row(
        ix: usize,
        query: &str,
        highlighted: bool,
        pal: Pal,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let hc = theme::high_contrast();
        let text = query.to_owned();
        let forget = text.clone();
        div()
            .id(("suggest-recent", ix))
            .w_full()
            .flex()
            .items_center()
            .gap(space::MD())
            .px(space::LG())
            .py(space::XS())
            .min_h(size::SUGGEST_ROW())
            .when(highlighted, |el| el.bg(selected_row_bg(pal, hc)))
            .hover(move |style| style.bg(pal.hover))
            .on_click(cx.listener(move |page, _, _, cx| page.run(text.clone(), cx)))
            .child(icon_el(Icon::Recent, pal.fg_secondary, icon_size::SM()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .with_text(type_scale::BODY())
                    .truncate()
                    .child(query.to_owned()),
            )
            .child(
                div()
                    .id(("suggest-forget", ix))
                    .size(size::ACTION_TARGET())
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::PILL())
                    .hover(move |style| style.bg(pal.border))
                    .on_click(cx.listener(move |_page, _, _, cx| {
                        cx.stop_propagation();
                        Self::forget(&forget.clone(), cx);
                    }))
                    .child(icon_el(Icon::Close, pal.fg_secondary, icon_size::BADGE())),
            )
            .into_any_element()
    }
}

/// The dropdown itself: a rounded card of rows over the page.
fn panel(rows: Vec<AnyElement>, pal: Pal) -> AnyElement {
    div()
        .id("search-suggest")
        .w_full()
        .max_h(size::MODAL_SMALL())
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .rounded(radius::CARD())
        // The column behind is the page colour, so the panel needs its own
        // surface plus x-web's dropdown shadow to read as a floating layer.
        .bg(pal.bg)
        .border_1()
        .border_color(pal.border)
        .shadow(panel_shadow())
        .children(rows)
        .into_any_element()
}

/// The dropdown's one-line hint under an empty field, centred in the card.
fn empty_hint(pal: Pal) -> AnyElement {
    div()
        .w_full()
        .px(space::LG())
        .py(space::XXXL())
        .flex()
        .justify_center()
        .child(
            div()
                .with_text(type_scale::BODY())
                .text_color(pal.fg_secondary)
                .text_center()
                .child(EMPTY_HINT),
        )
        .into_any_element()
}

/// Places the suggestion panel under its pill.
///
/// The caller passes the pill's own horizontal insets from the column edge,
/// so the panel shares the pill's left edge and width instead of hanging off
/// the page column (x-web's dropdown is exactly the pill's box).
pub fn panel_at(
    top: Pixels,
    left: Pixels,
    right: Pixels,
    panel: Entity<SearchSuggestions>,
) -> AnyElement {
    div()
        .absolute()
        .top(top)
        .left(left)
        .right(right)
        .child(panel)
        .into_any_element()
}

/// x-web's two-layer dropdown shadow, the one the post menu uses.
fn panel_shadow() -> Vec<gpui::BoxShadow> {
    let color = tokens::shadow::MENU_COLOR.into();
    vec![
        gpui::BoxShadow::new(
            tokens::shadow::MENU_OFFSET(),
            tokens::shadow::MENU_OFFSET(),
            color,
        )
        .blur_radius(tokens::shadow::MENU_BLUR()),
        gpui::BoxShadow::new(
            tokens::shadow::MENU_OFFSET(),
            tokens::shadow::MENU_OFFSET(),
            color,
        )
        .blur_radius(tokens::shadow::MENU_CONTACT_BLUR())
        .spread_radius(tokens::shadow::MENU_CONTACT_SPREAD()),
    ]
}

/// A small caption above a group of rows.
fn section_label(title: &str, pal: Pal) -> AnyElement {
    div()
        .w_full()
        .px(space::LG())
        .pt(space::SM())
        .pb(space::XXS())
        .with_text(type_scale::CAPTION())
        .font_weight(weight::BOLD)
        .text_color(pal.fg_secondary)
        .child(title.to_owned())
        .into_any_element()
}

/// A row with an optional leading glyph, used by "Search for", topics and
/// "Clear all". The highlighted row carries the same wash a pointer hover
/// would paint, so the keyboard and the mouse agree.
#[expect(
    clippy::too_many_arguments,
    reason = "one row builder covers the query, topic, saved and clear-all rows"
)]
fn icon_row(
    id: impl Into<gpui::ElementId>,
    icon: Option<Icon>,
    label: &str,
    highlighted: bool,
    tall: bool,
    pal: Pal,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let hc = theme::high_contrast();
    div()
        .id(id)
        .w_full()
        .flex()
        .items_center()
        // A suggested query or topic is x-web's 64px row; "Clear all" and the
        // recent searches keep the recents panel's 44px row.
        .h(if tall {
            size::SUGGEST_TALL()
        } else {
            size::SUGGEST_ROW()
        })
        // x-web's query and topic rows share the account rows' 40px leading
        // column: the 20px glyph is centred in it and the text starts at the
        // row's 64th pixel (fresh 1100 probe: glyph ink 28..44, text at 64).
        .gap(space::SM())
        .px(space::LG())
        .when(highlighted, |el| el.bg(selected_row_bg(pal, hc)))
        // The live 1280 probe hovers a suggestion row to the same surface as
        // the highlight (#f7f9f9), not the 10% button wash.
        .hover(move |style| style.bg(hovered_row_bg(pal, hc)))
        .when(force_row_hover(), |el| el.bg(hovered_row_bg(pal, hc)))
        .on_click(on_click)
        .child(
            div()
                .w(avatar_size::MD())
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .when_some(icon, |el, icon| {
                    el.child(icon_el(icon, pal.fg, icon_size::SM()))
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .with_text(type_scale::BODY())
                .truncate()
                .child(SharedString::from(label.to_owned())),
        )
        .into_any_element()
}

/// The wash the keyboard's highlighted row takes.
///
/// x-web lights a highlighted row and a hovered row with the same surface,
/// which reads in every theme. A high-contrast scheme maps that surface - and
/// every other - onto its window colour, so the highlight would disappear;
/// there the selected row takes the scheme's own highlight instead, and the
/// hover keeps a text wash (see [`hovered_row_bg`]), so the row Enter would
/// open stays apart from the one under the pointer.
pub(crate) fn selected_row_bg(pal: Pal, high_contrast: bool) -> gpui::Rgba {
    if high_contrast {
        tokens::with_alpha(pal.accent, tokens::alpha::WASH)
    } else {
        pal.bg_secondary
    }
}

/// The wash a hovered row takes: the same surface as the highlight in a normal
/// theme, the text's own wash under a high-contrast scheme.
pub(crate) fn hovered_row_bg(pal: Pal, high_contrast: bool) -> gpui::Rgba {
    if high_contrast {
        pal.row_hover
    } else {
        pal.bg_secondary
    }
}

/// Whether the `XRS_SUGGEST_HOVER` screenshot aid is on: the rows draw their
/// hover wash statically, so a capture can show it without a pointer.
fn force_row_hover() -> bool {
    crate::dev_aid::aid("XRS_SUGGEST_HOVER").is_some()
}

/// Wraps the row just pushed with the pointer aid's wash when it names that
/// row, so a capture can show the hover without a pointer. The caller's own
/// row element keeps its selection surface over the wash.
fn wrap_pointer_aid(elements: &mut Vec<AnyElement>, before: usize, ix: usize, pal: Pal) {
    if aid_pointer_row() != Some(ix) || elements.len() <= before {
        return;
    }
    if let Some(row) = elements.pop() {
        elements.push(
            div()
                .w_full()
                .bg(hovered_row_bg(pal, theme::high_contrast()))
                .child(row)
                .into_any_element(),
        );
    }
}

/// The row `XRS_SUGGEST_POINTER=<n>` hangs the pointer's wash on, so a capture
/// can show the hover and the selection fighting for the wash.
fn aid_pointer_row() -> Option<usize> {
    crate::dev_aid::value("XRS_SUGGEST_POINTER")?
        .trim()
        .parse()
        .ok()
}

/// Whether the `XRS_SUGGEST_FOCUS` screenshot aid is on: the seeded text goes
/// into the field and the field is re-focused every frame, which is what lets a
/// capture show the empty-field hint or the fallback row.
fn keep_field_focused() -> bool {
    crate::dev_aid::aid("XRS_SUGGEST_FOCUS").is_some()
}

/// Whether the dropdown draws: it must be open and its field must still hold
/// focus. Reading focus at paint time (rather than trusting a blur event) is
/// what keeps the first click in a fresh window from opening and immediately
/// closing the panel.
fn panel_visible(open: bool, focused: bool) -> bool {
    open && focused
}

#[cfg(test)]
mod tests {
    use super::{
        KeyAction, KeyPress, Row, RowIntent, event_key, key_action, matching_recents,
        panel_visible, row_intent, step_selection, suggestion_rows,
    };
    use crate::ui::input::InputEvent;

    #[test]
    fn high_contrast_keeps_the_highlighted_row_apart_from_the_hover() {
        use super::{hovered_row_bg, selected_row_bg};
        use crate::ui::theme::{Pal, high_contrast_pal, scheme_colours};

        // A scheme's window, text and highlight, built without colour
        // literals (the style gate only lets the theme name them). Every
        // surface maps onto the window colour, so without a rule the
        // keyboard's highlighted row and the hovered row would be the same
        // paint and a keyboard user could not see which row Enter opens.
        let hex = |value: &str| u32::from_str_radix(value, 16).unwrap_or_default();
        let scheme = high_contrast_pal(scheme_colours(
            hex("000000"),
            hex("ffffff"),
            hex("ff0000"),
            hex("000000"),
        ));
        let selected = selected_row_bg(scheme, true);
        let hovered = hovered_row_bg(scheme, true);
        assert_ne!(selected, hovered);
        // Both are the scheme's own colours: the highlight and the text.
        assert_eq!(selected.r, scheme.accent.r);
        assert_eq!(selected.g, scheme.accent.g);
        assert_eq!(hovered, scheme.row_hover);
        assert!(hovered.r > selected.r, "the text wash stays grey");
        // Every other theme keeps x-web's single surface for the two.
        let light = Pal::light();
        assert_eq!(selected_row_bg(light, false), light.bg_secondary);
        assert_eq!(hovered_row_bg(light, false), light.bg_secondary);
    }

    #[test]
    fn the_fallback_label_keeps_a_long_or_emoji_query_whole() {
        use super::search_label;
        let long = "thisisaverylongsearchquerystringthatgoesonandonandon1234567890";
        assert_eq!(search_label(long), format!("Search for \"{long}\""));
        assert!(
            search_label(long).contains(long),
            "the text keeps the query"
        );
        // The renderer truncates; the string itself is untouched.
        assert!(search_label(long).len() > 60);
        let emoji = "\u{1F980} rust crab \u{1F980}";
        assert_eq!(
            search_label(emoji),
            "Search for \"\u{1F980} rust crab \u{1F980}\""
        );
        assert!(search_label(emoji).chars().any(|c| c as u32 == 0x1F980));
    }

    #[test]
    fn the_empty_dropdown_repeats_the_bundles_hint() {
        use super::EMPTY_HINT;
        assert_eq!(EMPTY_HINT, "Try searching for people, lists, or keywords");
    }

    #[test]
    fn the_fields_events_are_the_panel_keys() {
        // The live wiring: the field's up, down and escape bindings emit these
        // events, and each one is the dropdown key the model expects.
        assert_eq!(event_key(&InputEvent::Previous), Some(KeyPress::Up));
        assert_eq!(event_key(&InputEvent::Next), Some(KeyPress::Down));
        assert_eq!(event_key(&InputEvent::Escape), Some(KeyPress::Escape));
        // Everything else is not navigation.
        assert_eq!(event_key(&InputEvent::Changed(String::from("ru"))), None);
        assert_eq!(event_key(&InputEvent::Submit(String::from("ru"))), None);
        assert_eq!(event_key(&InputEvent::Focus), None);
        assert_eq!(event_key(&InputEvent::Blur), None);
        // And through the model: Up/Down step, Escape closes without touching
        // the text (close() only drops the rows), Enter activates.
        assert_eq!(
            key_action(event_key(&InputEvent::Next).unwrap(), None, 2),
            KeyAction::Move(1)
        );
        assert_eq!(
            key_action(event_key(&InputEvent::Previous).unwrap(), Some(1), 2),
            KeyAction::Move(-1)
        );
        assert_eq!(
            key_action(event_key(&InputEvent::Escape).unwrap(), Some(1), 2),
            KeyAction::Close
        );
    }

    #[test]
    fn the_search_row_leads_a_query_without_query_suggestions() {
        use super::search_row_visible;
        // A live probe: `@ada` and a pasted status URL both put
        // `Search for "<q>"` first over the accounts they match, while `rust`
        // (whose typeahead carries the magnifier suggestions) has no such row.
        assert!(search_row_visible("@ada", 0));
        assert!(search_row_visible("https://x.com/ada/status/1", 0));
        assert!(search_row_visible("zzqxjvqz", 0));
        assert!(
            !search_row_visible("rust", 2),
            "the topic rows take the suggestion slot"
        );
        assert!(!search_row_visible("", 0), "an empty field is not a query");
        // The list puts it first, ahead of the accounts, and drops it when a
        // topic leads instead.
        let at_handle = suggestion_rows("@ada", 2, 0, 0, search_row_visible("@ada", 0));
        assert_eq!(at_handle, vec![Row::Search, Row::User(0), Row::User(1)]);
        let with_topic = suggestion_rows("rust", 1, 1, 0, search_row_visible("rust", 1));
        assert_eq!(with_topic, vec![Row::User(0), Row::Topic(0)]);
    }

    #[test]
    fn the_account_rows_take_x_webs_64px() {
        use crate::ui::tokens::{avatar as avatar_size, space};
        // Fresh 1100 probe: x-web's typeahead account rows are 64 tall (a 40px
        // avatar with 12 above and below) and the text starts 8px after the
        // avatar, at the row's 64th pixel.
        assert_eq!(avatar_size::MD() + space::MD() * 2.0, space::LG() * 4.0);
        assert_eq!(
            space::LG() + avatar_size::MD() + space::SM(),
            space::LG() * 4.0
        );
    }

    #[test]
    fn enter_opens_accounts_and_runs_searches() {
        // x-web's combobox: an account row activates its profile; the query,
        // topic and stored-search rows activate their search.
        assert_eq!(row_intent(Row::User(0)), RowIntent::Profile);
        assert_eq!(row_intent(Row::User(7)), RowIntent::Profile);
        assert_eq!(row_intent(Row::Topic(0)), RowIntent::Search);
        assert_eq!(row_intent(Row::Topic(3)), RowIntent::Search);
        assert_eq!(row_intent(Row::Search), RowIntent::Search);
        assert_eq!(row_intent(Row::Recent(2)), RowIntent::Search);
        // And through the key model: Enter with a highlighted row activates it.
        assert_eq!(key_action(KeyPress::Enter, Some(0), 3), KeyAction::Activate);
        assert_eq!(key_action(KeyPress::Enter, Some(1), 3), KeyAction::Activate);
    }

    #[test]
    fn the_arrow_keys_land_on_the_row_the_wash_marks() {
        // Two Down presses from nothing land on the second row, which is the
        // row the panel washes (the highlight index) and the row Enter runs.
        let mut selected = step_selection(None, 3, 1);
        selected = step_selection(selected, 3, 1);
        assert_eq!(selected, Some(1), "the wash follows the keyboard");
        assert_eq!(
            key_action(KeyPress::Enter, selected, 3),
            KeyAction::Activate
        );
        // Closing drops the highlight, so a reopened panel starts clean and
        // Enter submits the text again.
        assert_eq!(key_action(KeyPress::Escape, selected, 3), KeyAction::Close);
        assert_eq!(key_action(KeyPress::Enter, None, 3), KeyAction::Submit);
    }

    #[test]
    fn the_dropdown_keys_follow_x_webs_combobox() {
        // Up and Down move the highlight; Down starts at the first row, Up at
        // the last, and both wrap.
        assert_eq!(key_action(KeyPress::Down, None, 3), KeyAction::Move(1));
        assert_eq!(step_selection(None, 3, 1), Some(0));
        assert_eq!(step_selection(Some(2), 3, 1), Some(0));
        assert_eq!(key_action(KeyPress::Up, None, 3), KeyAction::Move(-1));
        assert_eq!(step_selection(None, 3, -1), Some(2));
        assert_eq!(step_selection(Some(0), 3, -1), Some(2));
        // Enter runs the highlighted row; with none (or a stale one) it
        // submits the typed text instead.
        assert_eq!(key_action(KeyPress::Enter, Some(1), 3), KeyAction::Activate);
        assert_eq!(key_action(KeyPress::Enter, None, 3), KeyAction::Submit);
        assert_eq!(key_action(KeyPress::Enter, Some(0), 0), KeyAction::Submit);
        // Escape always closes the panel, highlighted row or not.
        assert_eq!(key_action(KeyPress::Escape, Some(2), 3), KeyAction::Close);
        assert_eq!(key_action(KeyPress::Escape, None, 0), KeyAction::Close);
        // An empty list has no highlight to move.
        assert_eq!(step_selection(None, 0, 1), None);
    }

    #[test]
    fn the_panel_draws_only_while_its_field_holds_focus() {
        assert!(panel_visible(true, true));
        assert!(!panel_visible(true, false), "a real blur hides it");
        assert!(!panel_visible(false, true), "a closed panel stays closed");
    }

    #[test]
    fn the_rows_follow_x_webs_order() {
        let rows = suggestion_rows("rus", 2, 1, 1, true);
        assert_eq!(
            rows,
            [
                Row::Search,
                Row::User(0),
                Row::User(1),
                Row::Topic(0),
                Row::Recent(0),
            ]
        );
        // An empty field lists the stored searches.
        assert_eq!(
            suggestion_rows("", 0, 0, 2, false),
            [Row::Recent(0), Row::Recent(1)]
        );
        assert_eq!(suggestion_rows("", 0, 0, 0, false), Vec::new());
    }

    #[test]
    fn the_highlight_starts_at_the_first_row_and_wraps_both_ways() {
        assert_eq!(
            step_selection(None, 3, 1),
            Some(0),
            "Down starts at the top"
        );
        assert_eq!(step_selection(None, 3, -1), Some(2), "Up starts at the end");
        assert_eq!(step_selection(Some(2), 3, 1), Some(0), "wraps down");
        assert_eq!(step_selection(Some(0), 3, -1), Some(2), "wraps up");
        assert_eq!(step_selection(Some(1), 4, 1), Some(2));
        assert_eq!(step_selection(None, 0, 1), None, "nothing to pick");
    }

    #[test]
    fn matching_recents_skip_the_exact_query() {
        let recents = vec![
            String::from("rust"),
            String::from("#gpui"),
            String::from("rust gui"),
        ];
        let matched: Vec<&str> = matching_recents(&recents, "rust")
            .iter()
            .map(|recent| recent.as_str())
            .collect();
        assert_eq!(matched, ["rust gui"]);
        assert_eq!(matching_recents(&recents, ""), Vec::<&String>::new());
    }
}
