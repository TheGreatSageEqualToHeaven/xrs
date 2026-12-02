//! A text-only thread composer with an offline request preview.

use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable as _, Keystroke, ScrollHandle, Window,
    div, prelude::*,
};
use serde_json::Value;

use super::{Shell, compose_modal::ComposeKind};
use crate::{
    api::compose::{NewPost, create_post_variables},
    data::post_length::{MAX_POST_CHARS, weighted_length},
    service,
    ui::{
        components::track_focus_ring,
        input::TextInput,
        theme::Pal,
        tokens::{WithTextStyle, space, type_scale},
    },
};

const MAX_EXTRAS: usize = 4;
pub(super) struct Thread {
    pub rows: Vec<(Entity<TextInput>, FocusHandle)>,
    add: FocusHandle,
    pending_focus: Option<FocusHandle>,
    pub scroll: ScrollHandle,
}

impl Thread {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            rows: Vec::new(),
            add: cx.focus_handle().tab_stop(true),
            pending_focus: None,
            scroll: ScrollHandle::new(),
        }
    }

    pub(super) fn clear(&mut self) {
        self.rows.clear();
        self.pending_focus = None;
        self.scroll.set_offset(gpui::Point::default());
    }
}

fn valid(text: &str) -> bool {
    !text.trim().is_empty() && weighted_length(text) <= MAX_POST_CHARS
}

/// The wire variables for successive `CreateTweet` calls, using known fixture result
/// IDs for predecessors. The first request deliberately has no reply target.
fn requests(posts: &[&str], previous_ids: &[String]) -> Option<Vec<Value>> {
    if posts.len() < 2
        || previous_ids.len() + 1 != posts.len()
        || !posts.iter().all(|text| valid(text))
        || previous_ids.iter().any(String::is_empty)
    {
        return None;
    }
    let parents = std::iter::once(None).chain(previous_ids.iter().map(|id| Some(id.as_str())));
    Some(
        posts
            .iter()
            .zip(parents)
            .map(|(text, reply_to)| {
                create_post_variables(&NewPost {
                    text: text.trim(),
                    reply_to,
                    ..NewPost::default()
                })
            })
            .collect(),
    )
}

impl Shell {
    fn thread_eligible(&self, cx: &App) -> bool {
        self.compose_kind() == ComposeKind::Post
            && self.compose_draft_id.is_none()
            && self.compose_saving_draft.is_none()
            && self.poll.read(cx).visible_choices() == 0
            && self.compose_place.is_none()
            && super::compose_media::handle(cx).is_none_or(|tray| tray.read(cx).is_empty())
    }

    fn can_add_thread(&self, cx: &App) -> bool {
        let tail = self.thread.rows.last().map_or(&self.input, |row| &row.0);
        self.thread_eligible(cx)
            && self.thread.rows.len() < MAX_EXTRAS
            && !tail.read(cx).text().trim().is_empty()
    }

    fn add_thread(&mut self, cx: &mut Context<'_, Self>) {
        if !self.can_add_thread(cx) {
            return;
        }
        let input = cx.new(|cx| {
            TextInput::new(cx, "Add another post")
                .multiline(true)
                .composer_entities()
                .text_style(type_scale::TITLE())
        });
        cx.observe(&input, |_, _, cx| cx.notify()).detach();
        self.thread.pending_focus = Some(input.read(cx).focus_handle(cx));
        self.thread
            .rows
            .push((input, cx.focus_handle().tab_stop(true)));
        self.thread.scroll.scroll_to_bottom();
        self.focus_compose = false;
        cx.notify();
    }

    /// Focus only after the new input has a node in the window's dispatch tree.
    pub(super) fn focus_new_thread_row(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(focus) = self.thread.pending_focus.take() else {
            return;
        };
        if !self.show_compose || !self.thread_eligible(cx) {
            return;
        }
        if focus.is_rendered(window) {
            window.focus(&focus, cx);
        } else {
            self.thread.pending_focus = Some(focus);
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
    }

    pub(super) fn seed_thread_fixture(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !service::fixtures_forced(cx) {
            return;
        }
        for text in [
            "The second post follows the first.",
            "The third post keeps its own draft.",
            "The fourth post wraps at a narrow width.",
            "This last post keeps the caret visible.",
        ] {
            self.add_thread(cx);
            if let Some((input, _)) = self.thread.rows.last() {
                input.update(cx, |input, cx| input.set_text(text, window, cx));
            }
        }
    }

    pub(super) fn thread_ready(&self, cx: &App) -> bool {
        let rows = &self.thread.rows;
        rows.is_empty()
            || self.thread_eligible(cx) && rows.iter().all(|row| valid(row.0.read(cx).text()))
    }

    pub(super) fn submit_thread(&mut self, cx: &mut Context<'_, Self>) {
        if !self.thread_ready(cx) || !valid(self.input.read(cx).text()) {
            return;
        }
        let posts: Vec<_> = std::iter::once(&self.input)
            .chain(self.thread.rows.iter().map(|row| &row.0))
            .map(|input| input.read(cx).text())
            .collect();
        if !service::use_fixtures(cx) {
            let send =
                service::publish_thread(posts.iter().map(|text| (*text).to_owned()).collect(), cx);
            self.reset_compose(cx);
            self.show_compose = false;
            cx.notify();
            cx.spawn(async move |_, cx| {
                let result = send.await;
                cx.update(|cx| match result {
                    Ok(ids) => {
                        super::toast::show_message(cx, &format!("Posted all {} posts.", ids.len()));
                    }
                    Err(reason) => super::confirm::ask(
                        "Thread stopped",
                        Some(&reason),
                        "OK",
                        false,
                        |_| {},
                        cx,
                    ),
                });
            })
            .detach();
            return;
        }
        let ids: Vec<_> = (1..posts.len()).map(|index| index.to_string()).collect();
        if requests(&posts, &ids).is_some() {
            super::toast::show_message(cx, "Sample thread checked. Nothing was sent.");
        }
    }

    pub(super) fn thread_panel(
        &self,
        pal: Pal,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> Option<AnyElement> {
        if !self.thread_eligible(cx) {
            return None;
        }
        let can_add = self.can_add_thread(cx);
        let add = cx.listener(|shell, _, _, cx| shell.add_thread(cx));
        let rows = &self.thread.rows;
        let card = div()
            .flex()
            .flex_col()
            .gap(space::XS())
            .when(!rows.is_empty(), |el| {
                el.child(counter(&self.input, pal, cx))
            });
        let rows = rows.iter().enumerate().map(|(index, (input, stop))| {
            let remove = cx.listener(move |shell, _, window, cx| {
                if index < shell.thread.rows.len() {
                    shell.thread.rows.remove(index);
                }
                shell.thread.pending_focus = None;
                shell.thread.scroll.set_offset(gpui::Point::default());
                shell.input.update(cx, |input, cx| input.focus(window, cx));
                cx.notify();
            });
            let remove = control(
                ("remove-thread", index),
                "Remove",
                Some(stop),
                pal,
                window,
                remove,
            );
            let footer = div()
                .flex()
                .items_center()
                .justify_between()
                .child(counter(input, pal, cx))
                .child(remove);
            div()
                .py(space::XS())
                .border_t_1()
                .border_color(pal.border)
                .child(input.clone())
                .child(footer)
        });
        let focus = can_add.then_some(&self.thread.add);
        let plus = control(("add-thread", 0), "+", focus, pal, window, add);
        Some(card.children(rows).child(plus).into_any_element())
    }

    fn thread_handles(&self, cx: &App) -> Vec<(Stop, FocusHandle)> {
        let active = !self.thread.rows.is_empty();
        thread_stops(self.thread.rows.len(), self.can_add_thread(cx))
            .into_iter()
            .filter_map(|stop| {
                Some((
                    stop,
                    match stop {
                        Stop::Root => Some(self.input.read(cx).focus_handle(cx)),
                        Stop::Editor(index) => self
                            .thread
                            .rows
                            .get(index)
                            .map(|row| row.0.read(cx).focus_handle(cx)),
                        Stop::Remove(index) => self.thread.rows.get(index).map(|row| row.1.clone()),
                        Stop::Add => Some(self.thread.add.clone()),
                        Stop::Post if active => Some(self.compose_post_focus.clone()),
                        Stop::Post => self.compose_focus.first().cloned(),
                    }?,
                ))
            })
            .collect()
    }

    pub(super) fn thread_focus(&self, forward: bool, window: &mut Window, cx: &mut App) -> bool {
        let active = !self.thread.rows.is_empty();
        if !active && !self.can_add_thread(cx) {
            return false;
        }
        let stops = self.thread_handles(cx);
        let focused = stops.iter().position(|(_, stop)| stop.is_focused(window));
        next_stop(focused, stops.len(), forward, active)
            .and_then(|i| stops.get(i))
            .is_some_and(|(kind, stop)| {
                if active {
                    self.reveal_thread_editor(*kind, cx);
                }
                window.focus(stop, cx);
                true
            })
    }

    fn reveal_thread_editor(&self, stop: Stop, cx: &App) {
        let input = match stop {
            Stop::Root => &self.input,
            Stop::Editor(index) => {
                let Some((input, _)) = self.thread.rows.get(index) else {
                    return;
                };
                input
            }
            _ => return,
        };
        let Some(caret) = input.read(cx).caret_position() else {
            return;
        };
        let scroll = &self.thread.scroll;
        let viewport = scroll.bounds();
        let mut offset = scroll.offset();
        let top = viewport.top() + space::XS();
        let bottom = viewport.bottom() - type_scale::TITLE().line_height - space::XS();
        offset.y += if caret.y < top {
            top - caret.y
        } else if caret.y > bottom {
            bottom - caret.y
        } else {
            gpui::Pixels::ZERO
        };
        scroll.set_offset(offset);
    }

    pub(super) fn thread_submit_key(
        &mut self,
        key: &Keystroke,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if !self.show_compose
            || self.thread.rows.is_empty()
            || !is_post_all(key)
            || !self
                .thread_handles(cx)
                .iter()
                .any(|(_, stop)| stop.is_focused(window))
        {
            return false;
        }
        self.submit_thread(cx);
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    Root,
    Editor(usize),
    Remove(usize),
    Add,
    Post,
}

fn thread_stops(rows: usize, can_add: bool) -> Vec<Stop> {
    std::iter::once(Stop::Root)
        .chain((0..rows).map(Stop::Editor))
        .chain((0..rows).map(Stop::Remove))
        .chain(can_add.then_some(Stop::Add))
        .chain([Stop::Post])
        .collect()
}

fn next_stop(focused: Option<usize>, len: usize, forward: bool, wrap: bool) -> Option<usize> {
    let index = focused?;
    let next = index.wrapping_add_signed(if forward { 1 } else { -1 });
    if next < len {
        Some(next)
    } else if wrap && len != 0 {
        Some(if forward { 0 } else { len - 1 })
    } else {
        None
    }
}

fn is_post_all(key: &Keystroke) -> bool {
    let mods = key.modifiers;
    key.key == "enter"
        && (mods.control || mods.platform)
        && !(mods.alt || mods.shift || mods.function)
}

/// A thread remains dirty when it has extra editor rows, even if they are
/// empty; Escape must not silently remove them.
pub(super) fn thread_discard_title(rows: usize) -> Option<&'static str> {
    (rows != 0).then_some("Discard thread?")
}

fn counter(input: &Entity<TextInput>, pal: Pal, cx: &App) -> impl IntoElement {
    let used = weighted_length(input.read(cx).text());
    div()
        .with_text(type_scale::CAPTION())
        .text_color(if used > MAX_POST_CHARS {
            pal.destructive
        } else {
            pal.fg_secondary
        })
        .child(format!("{used} / {MAX_POST_CHARS}"))
}

fn control(
    id: (&'static str, usize),
    label: &'static str,
    focus: Option<&FocusHandle>,
    pal: Pal,
    window: &Window,
    click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    track_focus_ring(
        div()
            .id(id)
            .px(space::SM())
            .py(space::XS())
            .with_text(type_scale::BODY())
            .text_color(if focus.is_some() {
                pal.accent
            } else {
                pal.fg_secondary
            })
            .when(focus.is_some(), |el| el.cursor_pointer().on_click(click))
            .child(label),
        focus,
        window,
        pal,
    )
}

#[cfg(test)]
mod tests {
    use super::{Stop, is_post_all, next_stop, requests, thread_discard_title, thread_stops};

    #[test]
    fn each_create_tweet_after_the_first_replies_to_its_predecessor() {
        let ids = ["first".to_owned(), "second".to_owned()];
        let chain = requests(&[" one ", "two", "三"], &ids).expect("valid fixture thread");
        assert_eq!(chain[0]["tweet_text"], "one");
        assert!(chain[0].get("reply").is_none());
        assert_eq!(chain[1]["reply"]["in_reply_to_tweet_id"], "first");
        assert_eq!(chain[2]["reply"]["in_reply_to_tweet_id"], "second");
        assert!(requests(&["a", " ", "b"], &ids).is_none());
        assert!(requests(&["a", "b"], &ids).is_none());
        assert!(requests(&["a", "b", &"漢".repeat(141)], &ids).is_none());
    }
    #[test]
    fn tab_walks_post_editors_before_remove_controls_then_wraps() {
        assert_eq!(
            thread_stops(2, true),
            [
                Stop::Root,
                Stop::Editor(0),
                Stop::Editor(1),
                Stop::Remove(0),
                Stop::Remove(1),
                Stop::Add,
                Stop::Post,
            ]
        );
        assert_eq!(
            thread_stops(1, false),
            [Stop::Root, Stop::Editor(0), Stop::Remove(0), Stop::Post]
        );
        assert_eq!(next_stop(Some(0), 7, true, true), Some(1));
        assert_eq!(next_stop(Some(2), 7, false, true), Some(1));
        assert_eq!(next_stop(Some(6), 7, true, true), Some(0));
        assert_eq!(next_stop(Some(0), 7, false, true), Some(6));
        assert_eq!(next_stop(Some(2), 3, true, false), None);
    }

    #[test]
    fn control_enter_previews_the_chain_and_escape_targets_the_whole_draft() {
        for (key, expected) in [
            ("ctrl-enter", true),
            ("enter", false),
            ("shift-enter", false),
            ("ctrl-shift-enter", false),
            ("escape", false),
        ] {
            let key = gpui::Keystroke::parse(key).expect("known key");
            assert_eq!(is_post_all(&key), expected);
        }
        assert_eq!(thread_discard_title(0), None);
        assert_eq!(thread_discard_title(2), Some("Discard thread?"));
    }
}
