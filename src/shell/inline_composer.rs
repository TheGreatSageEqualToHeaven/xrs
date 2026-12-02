//! Home's inline composer row: the viewer's avatar, the "What's happening?"
//! box, x-web's tool row and the Post pill (home.png).
//!
//! Publishing goes through the same service call the compose sheet uses; the
//! sheet owns its own input, so the two composers share only the draft budget
//! and the `create_post` path.

use crate::ui::a11y::Named;
use crate::{
    data::{
        fixtures,
        post_length::{MAX_POST_CHARS, weighted_length},
    },
    service,
    ui::{
        components::avatar::avatar,
        icons::{Icon, icon_el},
        input::{InputEvent, TextInput},
        theme::{self, Pal},
        tokens::{self, WithTextStyle},
    },
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, MouseButton, ParentElement,
    Render, Styled, Window, div,
    prelude::{FluentBuilder, InteractiveElement, StatefulInteractiveElement},
};

/// Characters left at which x-web reveals the counter ring (260 used).
const COUNTER_REVEAL: usize = 20;

/// What the composer's counter shows as the draft approaches the limit: x-web
/// draws the ring from 260 characters used, adds the number at the limit and
/// paints it red once the draft is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CounterState {
    /// Nothing: fewer than 260 characters used.
    Hidden,
    /// The ring alone, 260 through 279 used.
    Ring,
    /// The ring with the number: "0" at the limit, negative past it, red once
    /// the draft is over.
    Number { left: isize, over: bool },
}

/// The counter's state for a draft of `used` characters. It is the one place
/// the ring/number/red thresholds live, so the sheet and the tests read them
/// from here.
fn counter_state(used: usize) -> CounterState {
    let left = MAX_POST_CHARS.cast_signed() - used.cast_signed();
    if left > COUNTER_REVEAL.cast_signed() {
        CounterState::Hidden
    } else if left > 0 {
        CounterState::Ring
    } else {
        CounterState::Number {
            left,
            over: left < 0,
        }
    }
}

/// The tool row, in x-web's order (home.png): photo, GIF, Grok, poll, emoji,
/// schedule, location, flag.
const TOOLS: [Icon; 8] = [
    Icon::Photo,
    Icon::GifPill,
    Icon::Grok,
    Icon::Poll,
    Icon::Emoji,
    Icon::Schedule,
    Icon::Location,
    Icon::Flag,
];

const TOOL_LABELS: [&str; TOOLS.len()] = [
    "Add photos or video",
    "Add a GIF",
    "Grok",
    "Add a poll",
    "Add emoji",
    "Schedule post",
    "Tag a location",
    "Tag a topic",
];

/// What each tool says when it is pressed: x-web opens a picker for each, and
/// this client has none of them, so the button answers with the shared toast
/// the way the app's other unavailable actions do.
const TOOL_TOASTS: [&str; 8] = [
    "Attaching media isn't available in xrs yet",
    "GIF search isn't available in xrs yet",
    "Grok isn't available from the composer yet",
    "Polls aren't available in xrs yet",
    "The emoji picker isn't available in xrs yet",
    "Scheduling isn't available in xrs yet",
    "Tagging a location isn't available in xrs yet",
    "Tagging topics isn't available in xrs yet",
];

/// The timeline composer: its own draft, cleared after a successful post.
pub struct InlineComposer {
    input: Entity<TextInput>,
    /// A draft `XRS_COMPOSER_DRAFT` seeds on the first frame, so a screenshot
    /// can show the counter ring without synthetic input.
    seed_draft: Option<String>,
}

impl InlineComposer {
    /// Focuses the draft box: the `XRS_FOCUS=composer` aid and the First-post
    /// button both land here.
    pub fn focus_input(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Creates the composer with an empty multiline draft box.
    pub fn new(cx: &mut App) -> Entity<Self> {
        let input = cx.new(|cx| {
            TextInput::new(cx, "What’s happening?")
                .multiline(true)
                .composer_entities()
                .composer_media()
                // After the Home header's tab stops, so Tab leaves the rail
                // for the tabs and only then reaches the composer, as x-web
                // does (see home::COMPOSER_STOP).
                .tab_index(crate::shell::home::COMPOSER_STOP)
                // x-web's composer edits at 20/24, one step above body text.
                .text_style(tokens::type_scale::TITLE())
        });
        // `XRS_COMPOSER_DRAFT=<n>` fills the box with n characters, for the
        // counter's screenshots.
        let seed_draft = crate::dev_aid::value("XRS_COMPOSER_DRAFT")
            .and_then(|value| value.trim().parse::<usize>().ok())
            .map(|count| "x".repeat(count));
        cx.new(|cx: &mut Context<'_, Self>| {
            cx.subscribe(&input, |_, input, event, cx| {
                Self::input_shortcut(input, event, cx);
            })
            .detach();
            Self { input, seed_draft }
        })
    }

    fn input_shortcut(input: Entity<TextInput>, event: &InputEvent, cx: &mut Context<'_, Self>) {
        use super::compose_keys::{Intent, Surface, ask_inline_discard, intent};
        let dirty = matches!(event, InputEvent::Escape)
            && (!input.read(cx).text().trim().is_empty()
                || super::compose_media::handle(cx).is_some_and(|tray| !tray.read(cx).is_empty()));
        match intent(event, dirty, Surface::Home) {
            Some(Intent::Submit) => {
                let composer = cx.weak_entity();
                super::with_compose_window(cx, move |window, cx| {
                    composer.update(cx, |this, cx| this.submit(window, cx)).ok();
                });
            }
            Some(Intent::AskDiscard) => {
                let tray = super::compose_media::handle(cx).map(|tray| tray.downgrade());
                ask_inline_discard(input.downgrade(), tray, Surface::Home, cx);
            }
            Some(Intent::Blur) => super::with_compose_window(cx, Window::blur),
            _ => {}
        }
    }

    /// Whether the draft box holds keyboard focus, in which case the timeline
    /// must not claim j/k or the per-post letters.
    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).is_focused(window)
    }

    /// Publishes the draft through the shared `create_post` path and clears it.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let text = self.input.read(cx).text().to_owned();
        let tray = crate::shell::compose_media::handle(cx);
        let (has_media, ready) = tray.as_ref().map_or((false, true), |tray| {
            let tray = tray.read(cx);
            (!tray.is_empty(), tray.all_ready())
        });
        // A picture can be posted without words, as on x-web; the pill stays
        // off while any attachment is still uploading.
        if weighted_length(&text) > MAX_POST_CHARS || !ready {
            return;
        }
        if text.trim().is_empty() && !has_media {
            return;
        }
        let media = tray
            .as_ref()
            .map(|tray| tray.read(cx).prepared())
            .unwrap_or_default();
        log::info!("home composer submitted a post with {} media", media.len());
        service::create_post(&text, None, None, &media, cx);
        if let Some(tray) = tray {
            tray.update(cx, crate::shell::compose_media::ComposeMedia::clear);
        }
        self.input.update(cx, |input, cx| input.clear(window, cx));
        cx.notify();
    }
}

impl Render for InlineComposer {
    #[expect(
        clippy::too_many_lines,
        reason = "the composer is one flat column: row, tools, tray"
    )]
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        let viewer = service::viewer(cx).unwrap_or_else(fixtures::me);
        if let Some(draft) = self.seed_draft.take() {
            self.input
                .update(cx, |input, cx| input.set_text(draft, window, cx));
        }
        let focused = self.input.read(cx).is_focused(window);
        let used = weighted_length(self.input.read(cx).text());
        // The shared media tray: Home's composer shows the same tiles as the
        // sheets, and its Post pill waits for their uploads.
        let tray = crate::shell::compose_media::handle(cx);
        let (has_media, media_ready) = tray.as_ref().map_or((false, true), |tray| {
            let tray = tray.read(cx);
            (!tray.is_empty(), tray.all_ready())
        });
        // x-web drops the composer's last tool once the window is narrow.
        let tools = if window.viewport_size().width < tokens::breakpoint::NARROW_CHROME
            && window.viewport_size().width >= tokens::breakpoint::COMPACT
        {
            &TOOLS[..TOOLS.len() - 1]
        } else {
            TOOLS.as_slice()
        };
        // x-web's composer controls are buttons, so Tab reaches the eight
        // tools, the counter and Post in that order; each has its own stop so
        // the ring can follow.
        let tool_focus: [gpui::FocusHandle; TOOLS.len()] = core::array::from_fn(|ix| {
            crate::ui::focus::handle(
                cx,
                &format!("composer-tool-{ix}"),
                crate::shell::home::COMPOSER_TOOL_STOP + ix.cast_signed(),
            )
        });
        let counter_focus = crate::ui::focus::handle(
            cx,
            "composer-counter",
            crate::shell::home::COMPOSER_COUNTER_STOP,
        );
        let post_focus =
            crate::ui::focus::handle(cx, "composer-post", crate::shell::home::COMPOSER_POST_STOP);
        let input = self.input.clone();
        div()
            .id("inline-composer")
            .named(gpui::Role::Group, "Post composer")
            .on_drop(super::compose_media::input::drop_paths)
            // Clicking into the draft box is a pointer focus: the ring clears
            // before the input takes focus.
            .on_mouse_down(MouseButton::Left, |_, _, _| {
                crate::ui::focus_visible::note_pointer();
            })
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .px(tokens::space::LG())
            .pt(tokens::space::LG())
            .pb(tokens::space::MD())
            .border_b_1()
            .border_color(pal.divider)
            .child(
                div()
                    .flex()
                    .gap(tokens::space::MD())
                    .child(avatar(&viewer, tokens::avatar::MD(), pal))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            // The draft box keeps the avatar's height while it
                            // is a single line, then grows with the text.
                            .child(
                                div()
                                    .min_h(tokens::size::COMPOSER_ROW())
                                    .flex()
                                    .items_center()
                                    .child(input),
                            )
                            .when(focused, |el| el.child(reply_scope(pal)))
                            .when_some(
                                tray.clone().filter(|_| has_media),
                                ParentElement::child,
                            ),
                    ),
            )
            // x-web starts the tool row at the avatar's right edge, a little
            // left of the draft text.
            .child(tools_row(
                tools,
                pal,
                used,
                has_media && media_ready,
                &tool_focus,
                &counter_focus,
                &post_focus,
                window,
                Some(std::rc::Rc::new(crate::shell::pick_compose_media)),
                cx.listener(|this: &mut Self, _, window, cx| this.submit(window, cx)),
            ))
    }
}

/// x-web's audience hint, shown once the composer has focus.
fn reply_scope(pal: Pal) -> AnyElement {
    div()
        .h(tokens::size::BUTTON_SMALL())
        .flex()
        .items_center()
        .gap(tokens::space::XS())
        .with_text(tokens::type_scale::CAPTION())
        .font_weight(tokens::weight::BOLD)
        .text_color(pal.accent)
        .child(icon_el(Icon::Globe, pal.accent, tokens::icon::CONTEXT()))
        .child("Everyone can reply")
        .into_any_element()
}

/// The tool row: blue glyphs on the left, then the counter and the Post pill.
#[expect(
    clippy::too_many_arguments,
    reason = "a tool row needs its glyphs, palette, draft, the stop handles, the window and the post handler"
)]
fn tools_row(
    tools: &[Icon],
    pal: Pal,
    used: usize,
    media_ready: bool,
    tool_focus: &[gpui::FocusHandle],
    counter_focus: &gpui::FocusHandle,
    post_focus: &gpui::FocusHandle,
    window: &Window,
    pick: Option<crate::shell::compose_modal::MediaPicker>,
    post: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Div {
    let mut row = div()
        .h(tokens::size::COMPOSER_TOOLS())
        // x-web leaves 16 rows between the avatar row and the tool row (live
        // ref: the avatar 70..109, the tools' glyphs 137..154, the composer's
        // bottom hairline at 174).
        .mt(tokens::space::LG())
        .pl(tokens::space::XL() + tokens::space::XL())
        .flex()
        .items_center()
        .gap(tokens::space::XS());
    for (ix, icon) in tools.iter().enumerate() {
        // The media and GIF buttons open the shared picker; the rest still
        // answer with their toast until their flows land.
        let picker = pick.as_ref().and_then(|pick| match ix {
            0 => Some((
                crate::shell::compose_modal::MediaPick::Media,
                std::rc::Rc::clone(pick),
            )),
            1 => Some((
                crate::shell::compose_modal::MediaPick::Gif,
                std::rc::Rc::clone(pick),
            )),
            _ => None,
        });
        row = row.child(tool_button(
            ("composer-tool", ix),
            *icon,
            TOOL_LABELS[ix],
            TOOL_TOASTS.get(ix).copied().unwrap_or_default(),
            tool_focus.get(ix),
            window,
            pal,
            picker,
        ));
    }
    let state = counter_state(used);
    row.child(div().flex_1())
        .when(state != CounterState::Hidden, |el| {
            el.child(counter(pal, state, counter_focus, window))
        })
        .child(post_button(
            pal,
            (used > 0 || media_ready) && used <= MAX_POST_CHARS,
            post_focus,
            window,
            post,
        ))
}

/// One tool: a 34px ghost circle around a 20px accent glyph.
#[expect(
    clippy::too_many_arguments,
    reason = "a tool needs its id, glyph, toast, stop, window, palette and optional picker"
)]
fn tool_button(
    id: impl Into<gpui::ElementId>,
    icon: Icon,
    label: &'static str,
    toast: &'static str,
    focus: Option<&gpui::FocusHandle>,
    window: &Window,
    pal: Pal,
    picker: Option<(
        crate::shell::compose_modal::MediaPick,
        crate::shell::compose_modal::MediaPicker,
    )>,
) -> AnyElement {
    let picks = picker.is_some();
    let mut button = div()
        .id(id)
        .named(gpui::Role::Button, label)
        .size(tokens::size::ACTION_TARGET())
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .hover(move |style| style.bg(tokens::with_alpha(pal.accent, tokens::alpha::WASH)));
    if let Some((kind, handler)) = picker {
        button = button.on_click(move |_, window, cx| handler(kind, window, cx));
    }
    // A tool this client cannot open answers with the shared toast, so Enter
    // or Space on its stop says why nothing opened.
    if !picks {
        button = button.on_click(move |_, _, cx| crate::shell::toast::show_message(cx, toast));
    }
    let button = button.child(icon_el(icon, pal.accent, tokens::icon::SM()));
    crate::ui::components::track_focus_ring(button, focus, window, pal).into_any_element()
}

/// The counter's colour: x-web's yellow500 while the draft approaches the
/// limit and the semantic red past it. A high-contrast scheme paints every ink
/// its text colour and every surface its window colour, and its yellow ring
/// would be a hairline of almost no contrast on a white window, so there the
/// near-limit ring takes the palette's foreground.
fn counter_color(pal: Pal, over: bool) -> gpui::Rgba {
    if over {
        pal.destructive
    } else if crate::ui::components::high_contrast(pal) {
        pal.fg
    } else {
        tokens::color::WARN
    }
}

/// The counter ring: the accent circle from 260 characters, with x-web's
/// remaining count once the draft reaches the limit and red past it.
fn counter(
    pal: Pal,
    state: CounterState,
    focus: &gpui::FocusHandle,
    window: &Window,
) -> AnyElement {
    // x-web draws the counter as a track with a progress arc: the arc is the
    // accent until the draft is within 20 characters, where it turns the
    // bundle's yellow500 (#FFD400), and red past the limit. gpui cannot draw a
    // partial arc, so the ring is one stroke in the state's colour.
    let over = matches!(state, CounterState::Number { over: true, .. });
    let color = counter_color(pal, over);
    let mut circle = div()
        .id("composer-counter")
        .size(tokens::size::BUTTON_SMALL())
        .rounded_full()
        .border_2()
        .border_color(color)
        .flex()
        .items_center()
        .justify_center()
        .with_text(tokens::type_scale::MICRO())
        .text_color(color);
    if let CounterState::Number { left, .. } = state {
        circle = circle.child(left.to_string());
    }
    // x-web's counter is a control of its own: it takes a stop so Tab walks the
    // row left to right, and the 2px ring needs room outside its yellow border
    // (the padding keeps the row's 32px footprint: 28 + 4 instead of 24 + 8).
    let target = div()
        .relative()
        .p(tokens::shadow::RING_SPREAD())
        .mr(tokens::space::XS() + tokens::space::XXS())
        .child(circle);
    crate::ui::components::track_focus_ring(target, Some(focus), window, pal).into_any_element()
}

/// The Post pill: inverted colours when armed, x-web's disabled wash otherwise.
fn post_button(
    pal: Pal,
    enabled: bool,
    focus: &gpui::FocusHandle,
    window: &Window,
    post: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    // The disabled control is the foreground at 25% in both themes: the live
    // 1280 refs read rgb(195,196,197) on white and rgb(59,60,61) on black
    // (r32 captures), and #e7e9ea at a quarter over black is that 59.
    let wash = 0.25;
    let pill = div()
        .id("inline-composer-post")
        .named(gpui::Role::Button, "Post")
        // x-web's composer Post pill is the 36px timeline button (live ref:
        // the disabled fill spans 36 rows, 128..163).
        .h(tokens::size::BUTTON())
        .px(tokens::space::LG())
        .rounded(tokens::radius::PILL())
        .flex()
        .items_center()
        .justify_center()
        .with_text(tokens::type_scale::BODY())
        .font_weight(tokens::weight::BOLD)
        .text_color(pal.bg)
        .when(enabled, |el| {
            el.bg(pal.fg)
                .hover(move |style| style.opacity(0.9))
                .on_click(post)
        })
        .when(!enabled, |el| el.bg(tokens::with_alpha(pal.fg, wash)))
        .child("Post");
    // The pill is a stop either way, like x-web's aria-disabled button; only
    // the enabled one carries a click, so Enter sends only when it can.
    crate::ui::components::track_focus_ring(pill, Some(focus), window, pal).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{COUNTER_REVEAL, CounterState, MAX_POST_CHARS, counter_color, counter_state};

    #[test]
    fn the_counter_ring_is_the_scheme_text_in_high_contrast() {
        use crate::ui::theme::{Pal, high_contrast_pal, scheme_colours};
        use crate::ui::tokens::color::WARN;
        // x-web's yellow near the limit in every theme, red past it.
        for pal in [Pal::light(), Pal::dark(), Pal::dim()] {
            assert_eq!(counter_color(pal, false), WARN);
            assert_eq!(counter_color(pal, true), pal.destructive);
        }
        // The scheme paints every ink one colour, so the ring follows it.
        // White window, black text, #0078D4 highlight, white highlight text.
        let hc = high_contrast_pal(scheme_colours(u32::MAX, 0, 13_924_352, u32::MAX));
        assert_eq!(counter_color(hc, false), hc.fg);
        assert_eq!(counter_color(hc, true), hc.destructive);
    }

    #[test]
    fn the_counter_rings_at_260_numbers_at_280_and_reds_past_it() {
        assert_eq!(MAX_POST_CHARS, 280);
        assert_eq!(COUNTER_REVEAL, 20);
        // Below 260 used the counter is not drawn at all.
        assert_eq!(counter_state(0), CounterState::Hidden);
        assert_eq!(counter_state(259), CounterState::Hidden);
        // From 260 the ring stands alone.
        assert_eq!(counter_state(260), CounterState::Ring);
        assert_eq!(counter_state(279), CounterState::Ring);
        // At the limit the number joins it, at zero and not red.
        assert_eq!(
            counter_state(280),
            CounterState::Number {
                left: 0,
                over: false
            }
        );
        // Past the limit it counts backwards in red.
        assert_eq!(
            counter_state(281),
            CounterState::Number {
                left: -1,
                over: true
            }
        );
        assert_eq!(
            counter_state(300),
            CounterState::Number {
                left: -20,
                over: true
            }
        );
    }
}
