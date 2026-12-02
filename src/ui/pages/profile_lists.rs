//! A profile's Lists page: the lists it created and the lists it is on,
//! x-web's /<handle>/lists behind the profile menu's "View Lists".
//!
//! Both sections are read-only and reuse the Lists page's rows: the lists the
//! account created come from ListOwnerships, the lists it is on from
//! CombinedLists. Rows open the List itself.

use gpui::{AnyElement, Context, Entity, Render, Subscription, Window, div, prelude::*};

use crate::data::{List, User};
use crate::service::{self, ServiceEvent, ServiceEventBus};
use crate::ui::components::status;
use crate::ui::pages::common;
use crate::ui::pages::lists;
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{WithTextStyle, space, type_scale, weight};

/// One section's load state.
#[derive(Default)]
enum Load {
    /// The read is in flight.
    #[default]
    Loading,
    /// The Lists the read returned.
    Ready(Vec<List>),
    /// Why the read failed.
    Failed(String),
}

/// A profile's Lists page.
pub struct ProfileListsPage {
    screen_name: String,
    /// The profile's header, once the session's cached read answers.
    user: Option<User>,
    created: Load,
    member: Load,
    /// Both reads answer into the same generation so a stale page cannot apply.
    generation: u64,
    _subscriptions: Vec<Subscription>,
}

impl ProfileListsPage {
    /// Builds the page for a handle and starts both reads.
    pub fn new(screen_name: String, cx: &mut Context<'_, Self>) -> Self {
        let mut subscriptions = Vec::new();
        if let Some(bus) = service::bus(cx) {
            subscriptions.push(cx.subscribe(
                &bus,
                |this: &mut Self, _: Entity<ServiceEventBus>, event: &ServiceEvent, cx| {
                    if matches!(event, ServiceEvent::Auth(_)) {
                        this.reload(cx);
                    }
                },
            ));
        }
        let mut page = Self {
            screen_name,
            user: None,
            created: Load::Loading,
            member: Load::Loading,
            generation: 0,
            _subscriptions: subscriptions,
        };
        page.reload(cx);
        page
    }

    /// Whether the page shows the signed-in account.
    fn is_me(&self, cx: &Context<'_, Self>) -> bool {
        service::viewer(cx)
            .is_some_and(|viewer| viewer.screen_name.eq_ignore_ascii_case(&self.screen_name))
    }

    /// Reads the profile header and both sections again.
    fn reload(&mut self, cx: &mut Context<'_, Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.created = Load::Loading;
        self.member = Load::Loading;
        if let Some(user) = service::cached_user(&self.screen_name) {
            self.user = Some(user);
        }
        let profile = service::fetch_user(&self.screen_name, cx);
        let created_task = service::fetch_created_lists(&self.screen_name, cx);
        let member_task = service::fetch_member_lists(&self.screen_name, cx);

        cx.spawn(async move |this, cx| {
            let fetched = profile.await;
            this.update(cx, |page, cx| {
                if page.generation == generation
                    && let Ok(user) = fetched
                {
                    page.user = Some(user);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();

        cx.spawn(async move |this, cx| {
            let result = created_task.await;
            this.update(cx, |page, cx| {
                if page.generation == generation {
                    page.created = loaded(result);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();

        cx.spawn(async move |this, cx| {
            let result = member_task.await;
            this.update(cx, |page, cx| {
                if page.generation == generation {
                    page.member = loaded(result);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The header's title: the profile's name, else its handle.
    fn title(&self) -> String {
        self.user
            .as_ref()
            .map(|user| crate::ui::text::sanitize(&user.name).into_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("@{}", self.screen_name))
    }
}

/// Turns a section's result into its load state.
fn loaded(result: Result<Vec<List>, String>) -> Load {
    match result {
        Ok(lists) => Load::Ready(lists),
        Err(error) => Load::Failed(error),
    }
}

impl Render for ProfileListsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        let header = common::back_title_header_plain(
            "profile-lists-header",
            self.title(),
            Some(format!("@{}", self.screen_name).into()),
            None,
            pal,
            cx,
        );
        let me = self.is_me(cx);
        let body = div()
            .id("profile-lists-body")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .child(section(
                "profile-lists-created",
                &created_heading(&self.screen_name),
                &self.created,
                &empty_copy(&self.screen_name, true, me),
                pal,
            ))
            .child(section(
                "profile-lists-member",
                &member_heading(me),
                &self.member,
                &empty_copy(&self.screen_name, false, me),
                pal,
            ));
        common::page(pal, header, body.into_any_element())
    }
}

/// The "created" section's heading.
fn created_heading(handle: &str) -> String {
    format!("Lists created by @{handle}")
}

/// The membership section's heading.
fn member_heading(me: bool) -> String {
    if me {
        String::from("Lists you’re on")
    } else {
        String::from("Lists they’re on")
    }
}

/// The empty copy of one section: a title and a sentence, in x-web's words.
fn empty_copy(handle: &str, created: bool, me: bool) -> (String, &'static str) {
    match (created, me) {
        (true, true) => (
            String::from("You haven’t created any Lists yet"),
            "When you do, they’ll show up here.",
        ),
        (true, false) => (
            format!("@{handle} hasn’t created any Lists"),
            "When they do, they’ll show up here.",
        ),
        (false, true) => (
            String::from("You haven’t been added to any Lists yet"),
            "When someone adds you to a List, it’ll show up here.",
        ),
        (false, false) => (
            format!("@{handle} hasn’t been added to any Lists"),
            "When they’re added to a List, it’ll show up here.",
        ),
    }
}

/// One section: its heading, then its rows, loading ring, empty copy or
/// failure line.
fn section(
    id: &'static str,
    heading: &str,
    load: &Load,
    empty: &(String, &'static str),
    pal: Pal,
) -> AnyElement {
    let mut column = div()
        .id(id)
        .w_full()
        .flex()
        .flex_col()
        .child(common::section_heading(heading));
    match load {
        Load::Loading => {
            column = column.child(status::inline_loading(pal));
        }
        Load::Ready(lists) if lists.is_empty() => {
            column = column.child(empty_block(pal, &empty.0, empty.1));
        }
        Load::Ready(lists) => {
            column = column.children(
                lists
                    .iter()
                    .enumerate()
                    .map(|(ix, list)| lists::plain_list_row(id, ix, list, pal)),
            );
        }
        Load::Failed(error) => {
            log::debug!("profile Lists read failed: {error}");
            column = column.child(small_failure(pal));
        }
    }
    column.into_any_element()
}

/// The centred empty copy under a section heading.
fn empty_block(pal: Pal, title: &str, body: &str) -> AnyElement {
    div()
        .w_full()
        .px(space::XXXL())
        .py(space::XXXL())
        .flex()
        .flex_col()
        .items_center()
        .gap(space::SM())
        .child(
            div()
                .with_text(type_scale::TITLE())
                .font_weight(weight::BOLD)
                .text_center()
                .child(title.to_owned()),
        )
        .child(
            div()
                .with_text(type_scale::BODY())
                .text_color(pal.fg_secondary)
                .text_center()
                .child(body.to_owned()),
        )
        .into_any_element()
}

/// A refused section: x-web's sentence.
fn small_failure(pal: Pal) -> AnyElement {
    div()
        .w_full()
        .px(space::LG())
        .py(space::MD())
        .with_text(type_scale::BODY())
        .text_color(pal.fg_secondary)
        .child(status::ERROR_SENTENCE)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{created_heading, empty_copy, member_heading};

    #[test]
    fn the_sections_use_x_webs_headings_and_words() {
        assert_eq!(created_heading("ada"), "Lists created by @ada");
        assert_eq!(member_heading(false), "Lists they’re on");
        assert_eq!(member_heading(true), "Lists you’re on");
        assert_eq!(
            empty_copy("ada", true, false),
            (
                String::from("@ada hasn’t created any Lists"),
                "When they do, they’ll show up here."
            )
        );
        assert_eq!(
            empty_copy("ada", false, false),
            (
                String::from("@ada hasn’t been added to any Lists"),
                "When they’re added to a List, it’ll show up here."
            )
        );
        assert_eq!(
            empty_copy("ada", true, true).0,
            "You haven’t created any Lists yet"
        );
    }
}
