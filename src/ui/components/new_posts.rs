//! x-web's floating new-posts pill, shared by the Home and search timelines.
//!
//! The live button is a 28px accent pill with a two-layer shadow, centred
//! under the sticky header: an up arrow, the "Show N posts" label at 15px
//! regular and, on the timeline variant, up to three 16px author avatars. The
//! search and Home pages both draw it, so the metrics live here.

use gpui::{AnyElement, div, img, prelude::*};

use crate::ui::components::ClickHandler;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::Pal;
use crate::ui::tokens::{
    self, WithTextStyle, avatar as avatar_size, icon as icon_size, radius, size, space, type_scale,
};

/// How many author faces the pill shows.
const AVATAR_LIMIT: usize = 3;

/// The pill's label, in x-web's ICU wording ("Show 1 post" / "Show N posts").
pub fn new_posts_label(count: usize) -> String {
    if count == 1 {
        String::from("Show 1 post")
    } else {
        format!("Show {count} posts")
    }
}

/// The floating pill. The caller positions it (`.top(...)`) and names its
/// label (`new_posts_label(count)` on the timelines, "See new posts" on the
/// inbox); the avatars are the new posts' authors, newest first, capped at
/// three, and the inbox passes none.
pub fn new_posts_pill(
    id: &'static str,
    label: impl Into<gpui::SharedString>,
    avatars: &[String],
    pal: Pal,
    // The page's stop for the pill, when it offers one: x-web draws the pill
    // as a <button>, so it takes the Tab order and Enter or Space loads it.
    focus: Option<(&gpui::FocusHandle, &gpui::Window)>,
    on_click: ClickHandler,
) -> AnyElement {
    // The URLs come from a payload: drop any that is not on X's media hosts
    // before the image loader sees it.
    let avatars: Vec<&str> = avatars
        .iter()
        .filter_map(|url| crate::data::models::image_url_allowed(url))
        .collect();
    let labelled = avatars.is_empty();
    let mut pill = div()
        .id(id)
        .h(size::NEW_POSTS_PILL())
        // The avatar-free variant keeps x-web's 16px side padding; with faces
        // the row starts 4px in, so the stack reads as part of the pill.
        .pl(if labelled { space::LG() } else { space::XS() })
        .pr(space::LG())
        .rounded(radius::PILL())
        .bg(pal.accent)
        .shadow(tokens::shadow::new_posts())
        .flex()
        .items_center()
        .justify_center()
        .with_text(type_scale::BODY())
        .text_color(super::on_accent(pal))
        .hover(move |style| style.bg(pal.accent_hover))
        .on_click(move |_, window, cx| on_click(window, cx));
    for (ix, url) in avatars.into_iter().take(AVATAR_LIMIT).enumerate() {
        let mut face = img(url.to_owned())
            .size(avatar_size::XXS())
            .flex_shrink_0()
            .rounded_full();
        if ix > 0 {
            // Overlap the faces a little, like x-web's facepiles.
            face = face.ml(-space::XS());
        }
        pill = pill.child(face);
    }
    // x-web's button carries the up arrow before the label; the gap is 4px
    // on both sides.
    pill = pill
        .child(div().ml(space::XS()).child(icon_el(
            Icon::ArrowUp,
            super::on_accent(pal),
            icon_size::SM(),
        )))
        .child(div().ml(space::XS()).child(label.into()));
    match focus {
        Some((handle, window)) => super::track_focus_ring(pill, Some(handle), window, pal),
        None => pill,
    }
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::new_posts_label;

    #[test]
    fn the_label_uses_x_webs_singular_and_plural() {
        assert_eq!(new_posts_label(1), "Show 1 post");
        assert_eq!(new_posts_label(2), "Show 2 posts");
        assert_eq!(new_posts_label(12), "Show 12 posts");
    }
}
