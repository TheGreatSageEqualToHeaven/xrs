//! Common shortcut policy for the post editors, after picker keys have run.

use gpui::{App, WeakEntity};

use crate::ui::input::{InputEvent, TextInput};

#[derive(Clone, Copy)]
pub(crate) enum Surface {
    Sheet,
    Home,
    Reply,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Intent {
    Submit,
    AskDiscard,
    Close,
    Blur,
}

/// The shared text-input bindings emit Submit for Ctrl+Enter, but plain
/// Enter enters a newline. The surface chooses where a clean Escape lands.
pub(crate) fn intent(event: &InputEvent, has_draft: bool, surface: Surface) -> Option<Intent> {
    match event {
        InputEvent::Submit(_) => Some(Intent::Submit),
        InputEvent::Escape if has_draft => Some(Intent::AskDiscard),
        InputEvent::Escape => Some(match surface {
            Surface::Sheet => Intent::Close,
            Surface::Home | Surface::Reply => Intent::Blur,
        }),
        _ => None,
    }
}

/// The inline composers stay in the page. Cancel leaves the text (and Home's
/// tray) alone; only the destructive confirm callback clears the draft.
pub(crate) fn ask_inline_discard(
    input: WeakEntity<TextInput>,
    media: Option<WeakEntity<super::compose_media::ComposeMedia>>,
    surface: Surface,
    cx: &mut App,
) {
    let title = if matches!(surface, Surface::Reply) {
        "Discard reply?"
    } else {
        "Discard post?"
    };
    super::confirm::ask(
        title,
        Some("You have unsaved changes. Do you want to discard them?"),
        "Discard",
        true,
        move |cx| {
            let input = input.clone();
            let media = media.clone();
            super::with_compose_window(cx, move |window, cx| {
                if let Some(input) = input.upgrade() {
                    input.update(cx, |input, cx| input.clear(window, cx));
                    if let Some(tray) = media.and_then(|tray| tray.upgrade()) {
                        tray.update(cx, super::compose_media::ComposeMedia::clear);
                    }
                    window.blur(cx);
                }
            });
        },
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::{Intent, Surface, intent};
    use crate::ui::input::InputEvent;

    #[test]
    fn submit_and_escape_by_composer_surface() {
        for (variant, surface, clean_escape) in [
            ("post sheet", Surface::Sheet, Intent::Close),
            ("reply sheet", Surface::Sheet, Intent::Close),
            ("quote sheet", Surface::Sheet, Intent::Close),
            ("edit sheet", Surface::Sheet, Intent::Close),
            ("Home inline", Surface::Home, Intent::Blur),
            ("post-page reply", Surface::Reply, Intent::Blur),
        ] {
            let submit = InputEvent::Submit("draft".to_owned());
            assert_eq!(
                intent(&submit, true, surface),
                Some(Intent::Submit),
                "{variant}"
            );
            assert_eq!(
                intent(&InputEvent::Escape, true, surface),
                Some(Intent::AskDiscard),
                "{variant}"
            );
            assert_eq!(
                intent(&InputEvent::Escape, false, surface),
                Some(clean_escape),
                "{variant}"
            );
            assert_eq!(
                intent(&InputEvent::Changed("\n".to_owned()), true, surface),
                None,
                "{variant}"
            );
        }
    }
}
