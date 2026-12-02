//! Short-lived confirmation toast shown after copying a post link, or when
//! an affordance explains that its action is not available yet.

use std::collections::VecDeque;
use std::rc::Rc;

use crate::ui::tokens::WithTextStyle;
use crate::ui::{theme, tokens};
use gpui::{
    Animation, AnimationExt as _, App, Context, Entity, Global, IntoElement, Render, SharedString,
    Window, deferred, div, ease_out_quint, prelude::*,
};

const TOAST_DURATION: std::time::Duration = std::time::Duration::from_secs(3);

/// Entrance motion: the pill fades and rises into place. `with_animation`
/// renders the end state without scheduling frames when reduce motion is on.
fn entrance() -> Animation {
    Animation::new(std::time::Duration::from_millis(tokens::motion::NORMAL_MS))
        .with_easing(ease_out_quint())
}

#[derive(Clone)]
pub(crate) struct ToastHandle(pub(crate) Entity<Toast>);
impl Global for ToastHandle {}

/// The button a toast can carry, x-web's "Undo" on feedback toasts.
pub(crate) struct ToastAction {
    label: SharedString,
    run: Rc<dyn Fn(&mut App)>,
}

impl ToastAction {
    /// A button carrying `label` that runs `run` when pressed.
    pub(crate) fn new(label: &str, run: impl Fn(&mut App) + 'static) -> Self {
        Self {
            label: SharedString::from(label.to_owned()),
            run: Rc::new(run),
        }
    }
}

/// One queued toast: its sentence and the button it offers, if any.
#[derive(Clone)]
struct ToastItem {
    message: SharedString,
    action: Option<Rc<ToastAction>>,
}

/// The toasts waiting to be shown.
///
/// x-web's toast store is a queue: `ADD_TOAST` appends (`[...e, toast]`), the
/// store's `hj` selector is the head (`e[0]`) and `REMOVE_TOAST` drops the head
/// (`e.slice(1)`). So a toast raised while another is showing waits its turn
/// instead of replacing it. Each remove arms the next head's timer.
#[derive(Default)]
struct ToastState {
    queue: VecDeque<ToastItem>,
    /// Identifies the timer that may expire the current head; a stale timer
    /// (from a head already removed) must not drop a newer one.
    timer: u64,
}

impl ToastState {
    /// Adds a toast. `Some(generation)` when it became the head and a timer
    /// must be armed; `None` when it queued behind another.
    fn push(&mut self, message: SharedString) -> Option<u64> {
        self.push_item(ToastItem {
            message,
            action: None,
        })
    }

    /// Adds a toast that carries a button.
    fn push_action(&mut self, message: SharedString, action: ToastAction) -> Option<u64> {
        self.push_item(ToastItem {
            message,
            action: Some(Rc::new(action)),
        })
    }

    fn push_item(&mut self, item: ToastItem) -> Option<u64> {
        self.queue.push_back(item);
        (self.queue.len() == 1).then(|| self.arm())
    }

    fn arm(&mut self) -> u64 {
        self.timer = self.timer.wrapping_add(1);
        self.timer
    }

    /// Drops the head if `generation` is the current timer. Returns the next
    /// generation to arm when another toast is waiting.
    fn expire(&mut self, generation: u64) -> Option<u64> {
        if generation != self.timer {
            return None;
        }
        self.dismiss()
    }

    /// Drops the head, whether its timer ran out or its button was pressed.
    /// The stale timer's generation no longer matches, so it cannot drop the
    /// toast behind it.
    fn dismiss(&mut self) -> Option<u64> {
        self.queue.pop_front();
        if self.queue.is_empty() {
            None
        } else {
            Some(self.arm())
        }
    }

    fn head(&self) -> Option<&ToastItem> {
        self.queue.front()
    }
}

pub(crate) struct Toast {
    state: ToastState,
}

impl Toast {
    pub(crate) fn new() -> Self {
        Self {
            state: ToastState::default(),
        }
    }
}

/// Shows the clipboard confirmation toast.
pub(crate) fn show(cx: &mut App) {
    show_message(cx, "Copied to clipboard");
}

/// Shows a toast carrying an arbitrary short explanation.
///
/// A silent no-op when the person turned confirmation toasts off.
pub(crate) fn show_message(cx: &mut App, message: &str) {
    if !crate::prefs::show_toasts(cx) {
        return;
    }
    show_notice(cx, message);
}

/// Shows a toast carrying a button (x-web's `hasUndoAction` feedback toast).
pub(crate) fn show_action(
    cx: &mut App,
    message: &str,
    label: &str,
    run: impl Fn(&mut App) + 'static,
) {
    if !crate::prefs::show_toasts(cx) {
        return;
    }
    let Some(toast) = cx
        .try_global::<ToastHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    let message = SharedString::from(message.to_owned());
    let action = ToastAction::new(label, run);
    let armed = toast.update(cx, |toast, cx| {
        let armed = toast.state.push_action(message, action);
        cx.notify();
        armed
    });
    if let Some(generation) = armed {
        run_timer(cx, toast, generation);
    }
}

/// Shows an important result even when clipboard confirmations are off.
pub(crate) fn show_notice(cx: &mut App, message: &str) {
    let Some(toast) = cx
        .try_global::<ToastHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    let message = SharedString::from(message.to_owned());
    let armed = toast.update(cx, |toast, cx| {
        let armed = toast.state.push(message);
        cx.notify();
        armed
    });
    // Screenshot aid: XRS_TOAST=1 leaves the toast up so a capture can show it.
    if crate::dev_aid::value("XRS_TOAST").is_some_and(|value| value.trim() == "1") {
        return;
    }
    if let Some(generation) = armed {
        run_timer(cx, toast, generation);
    }
}

/// Waits out the head toast, removes it, and carries on with the next one.
fn run_timer(cx: &mut App, toast: Entity<Toast>, mut generation: u64) {
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(TOAST_DURATION).await;
            let next = toast.update(cx, |toast, cx| {
                let next = toast.state.expire(generation);
                cx.notify();
                next
            });
            match next {
                Some(next) => generation = next,
                None => break,
            }
        }
    })
    .detach();
}

impl Render for Toast {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(item) = self.state.head().cloned() else {
            return div().into_any_element();
        };
        let weak = cx.entity().downgrade();
        let pal = theme::pal(cx);
        // Below its 500px breakpoint x-web turns the toast into a full-width
        // bar with square corners sitting on the bottom bar: a 480 probe read
        // the pill as the whole 465px client width, 44 tall, with the text
        // starting 24px in and left-aligned.
        let compact = crate::shell::layout::breakpoint(window.viewport_size().width)
            == crate::shell::layout::Breakpoint::Compact;
        // x-web's desktop toast: an accent pill with 12px all round, a 4px
        // corner and 15/20 white text (44px tall for one line), 32px above the
        // bottom edge and centred (measured at 1280 and 480 in three themes).
        let pill = div()
            .when(compact, |el| el.w_full().py(tokens::space::MD()).pl(tokens::space::XXL()))
            .when(!compact, |el| el.p(tokens::space::MD()).rounded(tokens::radius::SM()))
            .bg(pal.accent)
            .text_color(tokens::color::ON_ACCENT)
            .shadow(tokens::shadow::menu())
            .with_text(tokens::type_scale::BODY())
            .when(item.action.is_some(), |el| {
                el.flex().items_center().gap(tokens::space::MD())
            })
            .child(item.message.clone())
            .when_some(item.action.clone(), |pill, action| {
                // x-web's feedback toast puts "Undo" at the end of the pill in
                // the same white, bold, with a 12px gap.
                let weak = weak.clone();
                let label = action.label.clone();
                pill.child(
                    div()
                        .id("toast-action")
                        .flex_shrink_0()
                        .cursor_pointer()
                        .font_weight(tokens::weight::BOLD)
                        .on_click(move |_, _window, cx| {
                            (action.run)(cx);
                            if let Some(toast) = weak.upgrade() {
                                toast.update(cx, |toast, cx| {
                                    toast.state.dismiss();
                                    cx.notify();
                                });
                            }
                        })
                        .child(label),
                )
            })
            // The pill enters from just below its resting place, so the
            // toast visibly arrives instead of popping in.
            .with_animation("toast-pill", entrance(), |pill, delta| {
                pill.opacity(delta).mt(tokens::space::SM() * (1.0 - delta))
            });
        let bottom = if compact {
            tokens::size::BOTTOM_NAV()
        } else {
            tokens::space::XXXL()
        };
        // A floating layer above the page's own chrome: the phone bar runs the
        // full width, over the page scrollbar's window-edge strip (menus, at a
        // higher deferred priority, still cover it).
        deferred(
            div()
                .absolute()
                .bottom(bottom)
                .left_0()
                .right_0()
                .flex()
                .when(!compact, Styled::justify_center)
                .child(pill),
        )
        .with_priority(crate::shell::layer::Layer::Toast.priority())
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{ToastAction, ToastState};
    use gpui::SharedString;

    #[test]
    fn a_raised_toast_waits_behind_the_one_on_screen() {
        let mut state = ToastState::default();
        let first = state
            .push(SharedString::from("Copied to clipboard"))
            .expect("the first toast arms a timer");
        // x-web appends the second; it does not replace the head.
        assert!(
            state
                .push(SharedString::from("Added to your Bookmarks"))
                .is_none()
        );
        assert_eq!(head(&state), Some("Copied to clipboard"));
        // A timer from an older toast cannot drop the current head.
        assert_eq!(state.expire(first + 1), None);
        assert_eq!(head(&state), Some("Copied to clipboard"));
        // The head's own timer drops it and arms the queued one.
        let second = state.expire(first).expect("the next toast arms a timer");
        assert_eq!(head(&state), Some("Added to your Bookmarks"));
        assert_eq!(state.expire(second), None);
        assert!(state.head().is_none());
    }

    /// The head toast's sentence, for the assertions above.
    fn head(state: &ToastState) -> Option<&str> {
        state.head().map(|item| item.message.as_ref())
    }

    #[test]
    fn a_pressed_button_dismisses_its_toast_and_arms_the_next() {
        let mut state = ToastState::default();
        let first = state
            .push_action(
                SharedString::from("Thanks. You'll see fewer posts like this."),
                ToastAction::new("Undo", |_| {}),
            )
            .expect("the first toast arms a timer");
        // Pressing the button drops the head; the old timer can no longer drop
        // whatever comes next.
        state.push(SharedString::from("Copied to clipboard"));
        assert_eq!(state.dismiss(), Some(first + 1));
        assert_eq!(head(&state), Some("Copied to clipboard"));
        assert_eq!(state.expire(first), None);
        assert_eq!(head(&state), Some("Copied to clipboard"));
    }

    #[test]
    fn the_same_message_twice_is_two_toasts() {
        // x-web pushes every add, so a repeated message queues twice.
        let mut state = ToastState::default();
        state.push(SharedString::from("Copied to clipboard"));
        state.push(SharedString::from("Copied to clipboard"));
        assert_eq!(state.queue.len(), 2);
    }
}
