//! Composer-only mention and hashtag suggestions and accent runs.

use std::{ops::Range, sync::LazyLock, time::Duration};

use gpui::{
    Anchor, AnyElement, App, Context, Global, Keystroke, WeakEntity, Window, anchored, deferred,
    div, point, prelude::*,
};

use super::{EditKind, TextInput};
use crate::{
    data::Typeahead,
    service,
    ui::{
        components::avatar::avatar,
        theme::{self, Pal},
        tokens::{WithTextStyle, avatar as avatar_size, radius, size, space, type_scale, weight},
    },
};

const DEBOUNCE: Duration = Duration::from_millis(250);
const MAX_ROWS: usize = 5;
const HANDLE_QUERY_LIMIT: usize = 20;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Mention,
    Hashtag,
}

impl Kind {
    fn request_query(self, word: &str) -> String {
        match self {
            // The bundle's user scoper sends the captured handle, not @.
            Self::Mention => word
                .get(..word.len().min(HANDLE_QUERY_LIMIT))
                .unwrap_or(word)
                .to_owned(),
            Self::Hashtag => format!("#{word}"),
        }
    }

    fn matching(sigil: char) -> Option<Self> {
        match sigil {
            '@' | '＠' => Some(Self::Mention),
            '#' | '＃' => Some(Self::Hashtag),
            _ => None,
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
struct Token<'a> {
    range: Range<usize>,
    kind: Kind,
    query: &'a str,
}

#[expect(
    clippy::expect_used,
    reason = "the token tests compile this fixed regex"
)]
static HASHTAG_WORD: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^[\p{L}\p{M}\p{N}_]+").expect("Unicode hashtag word"));

// The delimiter set in x-web's composer scoper (module 284018).
fn boundary(ch: char) -> bool {
    ch.is_whitespace() || "!'%&()*+,\\-./:;<=>?[]^{|}~".contains(ch)
}

fn read_token(text: &str, start: usize) -> Option<Token<'_>> {
    let sigil = text.get(start..)?.chars().next()?;
    let kind = Kind::matching(sigil)?;
    let body = start + sigil.len_utf8();
    let tail = text.get(body..)?;
    let length = match kind {
        Kind::Mention => tail
            .bytes()
            .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == b'_')
            .count(),
        Kind::Hashtag => HASHTAG_WORD.find(tail)?.end(),
    };
    let query = tail.get(..length)?;
    if query.is_empty() || matches!(kind, Kind::Hashtag) && !query.chars().any(char::is_alphabetic)
    {
        return None;
    }
    Some(Token {
        range: start..body + length,
        kind,
        query,
    })
}

fn token_at(text: &str, cursor: usize) -> Option<Token<'_>> {
    let before = text.get(..cursor)?;
    let start = before
        .char_indices()
        .rfind(|(_, ch)| boundary(*ch))
        .map_or(0, |(index, ch)| index + ch.len_utf8());
    let token = read_token(text, start)?;
    // A caret inside the word still queries/replaces the full word. A caret
    // in a following delimiter or before the sigil is no longer in it.
    (cursor > start && cursor <= token.range.end).then_some(token)
}

pub(super) fn accent_ranges(text: &str) -> Vec<Range<usize>> {
    let mut ranges = crate::data::post_urls::ranges(text);
    let mut at_boundary = true;
    for (offset, ch) in text.char_indices() {
        if at_boundary
            && let Some(token) = read_token(text, offset)
            && !ranges.iter().any(|url| url.contains(&offset))
        {
            ranges.push(token.range);
        }
        at_boundary = boundary(ch);
    }
    ranges.sort_unstable_by_key(|range| range.start);
    ranges
}

struct Focused(WeakEntity<TextInput>);
impl Global for Focused {}

/// Claims suggestion keys before the sheet's Escape or Tab handlers.
pub(crate) fn key(keystroke: &Keystroke, window: &mut Window, cx: &mut App) -> bool {
    if keystroke.modifiers.modified()
        || !matches!(
            keystroke.key.as_str(),
            "up" | "down" | "enter" | "tab" | "escape"
        )
    {
        return false;
    }
    let Some(input) = cx
        .try_global::<Focused>()
        .and_then(|focus| focus.0.upgrade())
    else {
        return false;
    };
    if !input.read(cx).is_focused(window) {
        return false;
    }
    input.update(cx, |input, cx| {
        input.suggestion_key(keystroke.key.as_str(), window, cx)
    })
}

enum Row {
    User(Box<crate::data::User>),
    Topic(String),
}

impl Row {
    fn replacement(&self) -> String {
        match self {
            Self::User(user) => format!("@{}", user.screen_name),
            Self::Topic(topic) => format!("#{}", topic.trim_start_matches(['#', '＃'])),
        }
    }
}

fn rows(payload: Typeahead, kind: Kind) -> Vec<Row> {
    match kind {
        Kind::Mention => payload
            .users
            .into_iter()
            .take(MAX_ROWS)
            .map(|user| Row::User(Box::new(user)))
            .collect(),
        Kind::Hashtag => payload
            .topics
            .into_iter()
            .take(MAX_ROWS)
            .map(Row::Topic)
            .collect(),
    }
}

#[derive(Default)]
pub(super) struct State {
    current: Option<(usize, Kind, String)>,
    rows: Vec<Row>,
    selected: usize,
    generation: u64,
    dismissed: bool,
}

impl TextInput {
    fn eligible_token(&self) -> Option<Token<'_>> {
        if !self.selected_range.is_empty() || self.marked_range.is_some() {
            return None;
        }
        let token = token_at(&self.content, self.cursor_offset())?;
        let in_url = crate::data::post_urls::ranges(&self.content)
            .iter()
            .any(|url| url.contains(&token.range.start));
        (!in_url).then_some(token)
    }

    pub(super) fn sync_suggestions(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        if self.suggestions.is_none() {
            return;
        }
        let focused = self.is_focused(window);
        if focused {
            cx.set_global(Focused(cx.entity().downgrade()));
        }
        let current = focused
            .then(|| self.eligible_token())
            .flatten()
            .map(|token| (token.range.start, token.kind, token.query.to_owned()));
        let Some(state) = &mut self.suggestions else {
            return;
        };
        if state.current == current {
            return;
        }
        state.current = current;
        state.generation = state.generation.wrapping_add(1);
        state.dismissed = false;
        state.rows.clear();
        state.selected = 0;
        let Some((_, kind, word)) = &state.current else {
            return;
        };
        let kind = *kind;
        let query = kind.request_query(word);
        if service::use_fixtures(cx) {
            state.rows = rows(service::fixture_typeahead(&query), kind);
            return;
        }

        let generation = state.generation;
        cx.spawn(async move |input, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            if !input
                .update(cx, |input, _| {
                    input
                        .suggestions
                        .as_ref()
                        .is_some_and(|state| state.generation == generation && !state.dismissed)
                })
                .unwrap_or(false)
            {
                return;
            }
            let task = cx.update(|cx| service::fetch_typeahead(query.clone(), cx));
            let payload = task
                .await
                .unwrap_or_else(|_| service::fixture_typeahead(&query));
            let result = input.update(cx, |input, cx| {
                if let Some(state) = &mut input.suggestions
                    && state.generation == generation
                    && !state.dismissed
                {
                    state.rows = rows(payload, kind);
                    cx.notify();
                }
            });
            if let Err(error) = result {
                log::debug!("composer closed before suggestions arrived: {error}");
            }
        })
        .detach();
    }

    fn suggestion_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        self.sync_suggestions(window, cx);
        let Some(state) = &mut self.suggestions else {
            return false;
        };
        if state.current.is_none() || state.dismissed {
            return false;
        }
        let len = state.rows.len();
        if len == 0 {
            return false;
        }
        if key == "escape" {
            state.dismissed = true;
            cx.notify();
            return true;
        }
        match key {
            "up" => state.selected = (state.selected + len - 1) % len,
            "down" => state.selected = (state.selected + 1) % len,
            "enter" | "tab" => {
                let index = state.selected;
                return self.accept_suggestion(index, window, cx);
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn accept_suggestion(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(token) = self.eligible_token() else {
            return false;
        };
        let mut range = token.range;
        let Some(state) = &self.suggestions else {
            return false;
        };
        let Some(row) = state.rows.get(index).filter(|_| !state.dismissed) else {
            return false;
        };
        let replacement = format!("{} ", row.replacement());
        if self
            .content
            .get(range.end..)
            .is_some_and(|tail| tail.starts_with(' '))
        {
            range.end += 1;
        }
        self.apply_edit(range, &replacement, Some(EditKind::Other), window, cx);
        true
    }

    pub(super) fn suggestion_panel(
        &self,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> Option<AnyElement> {
        let state = self
            .suggestions
            .as_ref()
            .filter(|state| !state.dismissed && !state.rows.is_empty())?;
        if !self.is_focused(window) {
            return None;
        }
        let layout = self.layout.as_ref()?;
        let at = layout.point_for_index(self.cursor_offset());
        let pal = theme::pal(cx);
        let viewport = window.viewport_size();
        let gutter = space::LG();
        let inner_radius = radius::MODAL() - size::HAIRLINE();
        let panel = div()
            .id("compose-typeahead")
            .w(size::COMPOSE_SUGGESTIONS().min(viewport.width - gutter * 2.0))
            .max_h(viewport.height - size::TITLEBAR() - gutter * 2.0)
            .overflow_y_scroll()
            .rounded(radius::MODAL())
            .border_1()
            .border_color(pal.border)
            .bg(pal.bg)
            .shadow(crate::shell::post_menu::menu_shadow())
            .occlude()
            .children(state.rows.iter().enumerate().map(|(index, row)| {
                div()
                    .id(("compose-suggestion", index))
                    .w_full()
                    .px(space::LG())
                    .py(space::SM())
                    .when(index == 0, |el| el.rounded_t(inner_radius))
                    .when(index + 1 == state.rows.len(), |el| {
                        el.rounded_b(inner_radius)
                    })
                    .when(index == state.selected, |el| el.bg(pal.hover))
                    .hover(move |el| el.bg(pal.hover))
                    .cursor_pointer()
                    .on_click(cx.listener(move |input, _, window, cx| {
                        input.accept_suggestion(index, window, cx);
                    }))
                    .child(row_view(row, pal))
            }));
        Some(
            deferred(
                anchored()
                    .anchor(Anchor::TopLeft)
                    .position(point(at.x, at.y + type_scale::TITLE().line_height))
                    .snap_to_window_with_margin(gpui::Edges {
                        top: size::TITLEBAR() + gutter,
                        bottom: gutter,
                        left: gutter,
                        right: gutter,
                    })
                    .child(panel),
            )
            .with_priority(crate::shell::layer::Layer::Menu.priority())
            .into_any_element(),
        )
    }
}

fn row_view(row: &Row, pal: Pal) -> AnyElement {
    let label = row.replacement();
    let text = div().with_text(type_scale::BODY()).truncate().child(label);
    match row {
        Row::User(user) => div()
            .flex()
            .items_center()
            .gap(space::SM())
            .child(avatar(user, avatar_size::MD(), pal))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .with_text(type_scale::BODY())
                            .font_weight(weight::BOLD)
                            .truncate()
                            .child(crate::ui::text::display(&user.name)),
                    )
                    .child(text.text_color(pal.fg_secondary)),
            )
            .into_any_element(),
        Row::Topic(_) => text.font_weight(weight::BOLD).into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, accent_ranges, token_at};

    #[test]
    fn cursor_inside_a_token_returns_the_whole_word_not_a_prefix() {
        for (text, at, expected) in [
            ("@Alice!", 3, Some((Kind::Mention, "Alice", 0..6))),
            ("Hi @Alice!", 9, Some((Kind::Mention, "Alice", 3..9))),
            ("Hi @Alice!", 10, None),
            ("foo@example.net", 9, None),
            ("a (@x_y) b", 7, Some((Kind::Mention, "x_y", 3..7))),
            ("＠NASA", "＠".len(), Some((Kind::Mention, "NASA", 0..7))),
            ("#gpui", 0, None),
            ("#42", 3, None),
            ("@ alone", 1, None),
            (
                "🎉 #東京!",
                "🎉 #東".len(),
                Some((Kind::Hashtag, "東京", 5..12)),
            ),
            ("🎉 #東京!", 7, None), // inside a UTF-8 scalar
            (
                "#Cafe\u{301}",
                "#Caf".len(),
                Some((Kind::Hashtag, "Cafe\u{301}", 0..7)),
            ),
        ] {
            let actual = token_at(text, at).map(|token| (token.kind, token.query, token.range));
            assert_eq!(actual, expected, "{text:?} at {at}");
        }
    }

    #[test]
    fn lookup_sends_a_handle_without_at_but_keeps_the_hashtag_sigil() {
        assert_eq!(Kind::Mention.request_query("NASA"), "NASA");
        assert_eq!(Kind::Hashtag.request_query("東京"), "#東京");
    }

    #[test]
    fn accent_skips_mail_addresses_and_does_not_split_a_url() {
        let text = "mail a@example.com, @NASA #東京 https://x.com/@alice";
        let marked = accent_ranges(text)
            .into_iter()
            .map(|range| &text[range])
            .collect::<Vec<_>>();
        assert_eq!(marked, ["@NASA", "#東京", "https://x.com/@alice"]);
    }
}
