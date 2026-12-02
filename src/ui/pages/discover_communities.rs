//! Discover Communities: the community rows behind the index page's search
//! action, shaped like ref-comm-suggested.png — a 96px thumbnail, the name,
//! member sentence and topic, the member face row, and a Join pill.
//!
//! x-web serves this list from its communities discovery read; the app has no
//! grounded query for it yet, so fixtures carry the full row shape and the
//! live branch groups the communities the explore timeline names.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, FocusHandle, ObjectFit, Render, Window, div, img, prelude::*,
};

use crate::data::Community;
use crate::service;
use crate::ui::components::header::header;
use crate::ui::components::status;
use crate::ui::components::{
    ButtonSize, ButtonVariant, ClickHandler, activates, button, track_focus_ring,
};
use crate::ui::icons::Icon;
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::communities;
use crate::ui::pages::feeds;
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{
    WithTextStyle, avatar as avatar_size, icon as icon_size, radius, size, space, type_scale,
    weight,
};

/// Faces drawn on a discovery row (the reference row carries five).
const MAX_FACES: usize = 5;

/// The Discover Communities page.
pub struct DiscoverCommunitiesPage {
    rows: Option<Vec<Community>>,
    error: Option<String>,
    generation: u64,
    /// Whether the `XRS_DISCOVER_FOCUS` aid has put the ring on its stop.
    aid_focus_done: bool,
}

impl DiscoverCommunitiesPage {
    /// Opens the page and starts its read.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let mut page = Self {
            rows: None,
            error: None,
            generation: 0,
            aid_focus_done: false,
        };
        page.load(cx);
        page
    }

    /// Reads the rows again.
    fn load(&mut self, cx: &mut Context<'_, Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.rows = None;
        self.error = None;
        let task = service::fetch_discover_communities(cx);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |page, cx| {
                if page.generation != generation {
                    return;
                }
                match result {
                    Ok(rows) => page.rows = Some(rows),
                    Err(message) => page.error = Some(message),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The header: back, the title and the search action.
    fn header(pal: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        let back: ClickHandler = Rc::new(|_, cx| nav::navigate(cx, Route::Back));
        let search = common::icon_button(
            "discover-communities-search",
            Icon::Search,
            pal,
            icon_size::SM(),
            cx,
            Route::Search(String::new()),
        );
        header(
            "discover-communities-header",
            "Discover Communities",
            None,
            Some(back),
            Some(search),
            pal,
        )
    }
}

impl Render for DiscoverCommunitiesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        // Screenshot aid: `XRS_DISCOVER_FOCUS=<row>:<row|join>` puts the
        // keyboard ring on that stop once its row has loaded.
        if !self.aid_focus_done
            && let Some(spec) = crate::dev_aid::value("XRS_DISCOVER_FOCUS")
            && let Some((ix, slot)) = spec.trim().split_once(':')
            && let Ok(ix) = ix.trim().parse::<usize>()
            && self.rows.as_ref().is_some_and(|rows| ix < rows.len())
        {
            self.aid_focus_done = true;
            let slot = match slot.trim() {
                "join" => 1,
                _ => 0,
            };
            let which = if slot == 1 { "join" } else { "row" };
            let focus = crate::ui::focus::handle(
                cx,
                &format!("discover-{which}-{ix}"),
                crate::ui::focus::row_index(ix, slot),
            );
            crate::ui::focus_visible::note_keyboard();
            window.focus(&focus, cx);
        }
        let header = Self::header(pal, cx);
        let mut body = div()
            .id("discover-communities-body")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .child(communities::topics(pal));
        match (&self.rows, self.error.as_deref()) {
            (_, Some(message)) => {
                log::debug!("discover communities failed: {message}");
                let retry = feeds::page_retry(&cx.entity(), DiscoverCommunitiesPage::load);
                body = body.child(status::failed_state(message, retry, pal));
            }
            (None, None) => body = body.child(status::loading_state(pal)),
            (Some(rows), None) if rows.is_empty() => {
                body = body.child(common::empty_state(
                    pal,
                    "No communities could be found at this time.",
                    "Please try again later.",
                ));
            }
            (Some(rows), None) => {
                body = body.child(
                    div().flex().flex_col().w_full().children(
                        rows.iter()
                            .enumerate()
                            .map(|(ix, row)| community_row(ix, row, pal, window, cx)),
                    ),
                );
            }
        }
        common::page(pal, header, body.into_any_element())
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "the row draws the cell and both of its keyboard stops in one builder"
)]
/// One discovery row: the row itself is the first Tab stop (Enter opens the
/// community) and its Join pill the second (Enter joins), each with chrome's
/// ring, so a keyboard walk can reach both without a pointer.
fn community_row(
    ix: usize,
    community: &Community,
    pal: Pal,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let id = community.id.clone();
    // The Join pill runs the community page's own join write, and "Ask to
    // join" its request write; a row already waiting on approval reads
    // "Pending" and sends nothing.
    let action = join_action(community);
    let row_id = community.id.clone();
    let join: ClickHandler = Rc::new(move |_: &mut Window, cx: &mut App| match action {
        JoinAction::Join => crate::ui::pages::collection::join_community(&row_id, false, cx),
        JoinAction::Ask => crate::ui::pages::collection::join_community(&row_id, true, cx),
        JoinAction::Pending | JoinAction::Joined => {}
    });
    let open: ClickHandler = Rc::new(move |_, cx| nav::navigate(cx, Route::Community(id.clone())));
    let focus = crate::ui::focus::handle(
        cx,
        &format!("discover-row-{ix}"),
        crate::ui::focus::row_index(ix, 0),
    );
    let join_focus = crate::ui::focus::handle(
        cx,
        &format!("discover-join-{ix}"),
        crate::ui::focus::row_index(ix, 1),
    );
    let key_open = Rc::clone(&open);
    track_focus_ring(
        div()
            .id(("discover-community", ix))
            .w_full()
            .flex()
            .items_start()
            .gap(space::LG())
            .px(space::LG())
            .py(space::MD())
            .cursor_pointer()
            .hover(move |style| style.bg(pal.row_hover))
            .on_click(move |_, window, cx| open(window, cx))
            // A focused row opens the community on Enter or Space; the key
            // stops here so the page's own Enter cannot act twice.
            .on_key_down(move |event, window, cx| {
                if activates(&event.keystroke.key) {
                    key_open(window, cx);
                }
                cx.stop_propagation();
            })
            .child(thumbnail(community, pal))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(space::XXS())
                    .child(
                        div()
                            .with_text(type_scale::BODY())
                            .font_weight(weight::BOLD)
                            .truncate()
                            .child(crate::ui::text::display(&community.name)),
                    )
                    .child(
                        div()
                            .with_text(type_scale::BODY())
                            .text_color(pal.fg_secondary)
                            .child(members_label(community)),
                    )
                    .when_some(community.topic.clone(), |el, topic| {
                        el.child(
                            div()
                                .with_text(type_scale::BODY())
                                .text_color(pal.fg_secondary)
                                .child(topic),
                        )
                    })
                    .child(
                        div().flex().items_center().gap(space::XXS()).children(
                            community
                                .faces
                                .iter()
                                .filter(|url| {
                                    crate::data::models::image_url_allowed(url).is_some()
                                })
                                .take(MAX_FACES)
                                .map(|url| face(url.clone(), pal)),
                        ),
                    ),
            )
            .child(pill_stop(
                button(
                    ("discover-join", ix),
                    action.label(),
                    ButtonVariant::Primary,
                    ButtonSize::Sm,
                    pal,
                    Some(Rc::clone(&join)),
                ),
                &join_focus,
                window,
                pal,
                join,
            )),
        Some(&focus),
        window,
        pal,
    )
    .into_any_element()
}

/// The Join pill as the row's second stop: chrome's ring around it and
/// Enter or Space running the pill's own action.
fn pill_stop(
    pill: AnyElement,
    focus: &FocusHandle,
    window: &Window,
    pal: Pal,
    action: ClickHandler,
) -> AnyElement {
    track_focus_ring(
        div().flex().flex_shrink_0().child(pill),
        Some(focus),
        window,
        pal,
    )
    .on_key_down(move |event, window, cx| {
        if activates(&event.keystroke.key) {
            action(window, cx);
        }
        cx.stop_propagation();
    })
    .into_any_element()
}
/// The 96px rounded thumbnail.
fn thumbnail(community: &Community, pal: Pal) -> AnyElement {
    let base = div()
        .w(size::COMMUNITY_THUMB())
        .h(size::COMMUNITY_THUMB())
        .flex_shrink_0()
        .rounded(radius::MEDIA())
        .overflow_hidden()
        .bg(pal.bg_tertiary);
    match community
        .avatar_url
        .as_deref()
        .and_then(crate::data::models::image_url_allowed)
    {
        Some(url) => base
            .child(img(url.to_owned()).size_full().object_fit(ObjectFit::Cover))
            .into_any_element(),
        None => base
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(crate::ui::icons::icon_el(
                        Icon::Communities,
                        pal.fg_secondary,
                        icon_size::SM(),
                    )),
            )
            .into_any_element(),
    }
}

/// One 20px member face; the reference separates them by 2px rather than
/// overlapping them.
fn face(url: String, pal: Pal) -> AnyElement {
    div()
        .w(avatar_size::CARD_MUTUAL())
        .h(avatar_size::CARD_MUTUAL())
        .flex_shrink_0()
        .rounded(radius::PILL())
        .overflow_hidden()
        .bg(pal.bg_tertiary)
        .child(img(url).size_full().object_fit(ObjectFit::Cover))
        .into_any_element()
}

/// X's member sentence, or the plain count when it sent none.
fn members_label(community: &Community) -> String {
    if !community.members_context.is_empty() {
        return community.members_context.clone();
    }
    format!(
        "{} Members",
        crate::ui::components::format::compact_count(community.member_count)
    )
}

/// What a discovery row's pill does: already joined, waiting on a moderator,
/// asking to join, or joining straight away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JoinAction {
    Joined,
    Pending,
    Ask,
    Join,
}

impl JoinAction {
    /// The pill's label.
    fn label(self) -> &'static str {
        match self {
            Self::Joined => "Joined",
            Self::Pending => "Pending",
            Self::Ask => "Ask to join",
            Self::Join => "Join",
        }
    }
}

/// The action a row's pill takes, from the community's membership and join
/// policy.
fn join_action(community: &Community) -> JoinAction {
    if community.is_member {
        JoinAction::Joined
    } else if community.join_requested {
        JoinAction::Pending
    } else if community
        .join_policy
        .as_deref()
        .is_some_and(|policy| policy.contains("Request") || policy.contains("Restricted"))
    {
        JoinAction::Ask
    } else {
        JoinAction::Join
    }
}

#[cfg(test)]
mod tests {
    use super::{JoinAction, join_action};
    use crate::ui::components::activates;
    use crate::ui::focus::{ROW_BASE, ROW_STRIDE, row_index};

    #[test]
    fn a_discovery_row_walks_its_link_then_its_pill() {
        // The row is the first stop and the Join pill the second; the next
        // row opens a stride later, so the walk runs row, pill, next row.
        assert_eq!(row_index(0, 0), ROW_BASE);
        assert_eq!(row_index(0, 1), ROW_BASE + 1);
        assert_eq!(row_index(1, 0), ROW_BASE + ROW_STRIDE);
        assert!(row_index(0, 0) < row_index(0, 1));
        assert!(row_index(0, 1) < row_index(1, 0));
        // Enter or Space activates either stop; j does not.
        assert!(activates("enter") && activates("space") && !activates("j"));
    }
    use crate::data::Community;

    /// A row's pill follows the community's policy, and an open community's
    /// pill is the one that runs the shared join write.
    #[test]
    fn the_discovery_pill_follows_the_join_policy() {
        let open = Community::default();
        assert_eq!(join_action(&open), JoinAction::Join);
        assert_eq!(join_action(&open).label(), "Join");

        let gated = Community {
            join_policy: Some(String::from(
                "RestrictedJoinRequestsRequireModeratorApproval",
            )),
            ..Community::default()
        };
        assert_eq!(join_action(&gated), JoinAction::Ask);
        assert_eq!(join_action(&gated).label(), "Ask to join");

        let joined = Community {
            is_member: true,
            ..Community::default()
        };
        assert_eq!(join_action(&joined), JoinAction::Joined);
        assert_eq!(join_action(&joined).label(), "Joined");

        // A queued "Ask to join" reads "Pending" instead of asking again.
        let pending = Community {
            join_requested: true,
            join_policy: Some(String::from(
                "RestrictedJoinRequestsRequireModeratorApproval",
            )),
            ..Community::default()
        };
        assert_eq!(join_action(&pending), JoinAction::Pending);
        assert_eq!(join_action(&pending).label(), "Pending");
    }
}
