//! The focal post a detail page is showing.
//!
//! x-web titles a post page with the author and the text ("Ada on X: "..."");
//! the shell has no post lookup of its own, so the detail page reports what it
//! loaded here and the shell reads it back when it sets the window title.

use gpui::{App, Global};

/// What the detail page knows about its focal post.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FocalPost {
    /// The post's id, so a stale report cannot title a different post.
    pub id: String,
    /// The author's display name.
    pub author: String,
    /// The post's text.
    pub text: String,
}

impl Global for FocalPost {}

/// Reports the focal post the detail page just loaded.
pub fn report(id: &str, author: &str, text: &str, cx: &mut App) {
    cx.set_global(FocalPost {
        id: id.to_owned(),
        author: author.to_owned(),
        text: text.to_owned(),
    });
}

/// The reported focal post, when a detail page loaded one.
pub fn current(cx: &App) -> Option<&FocalPost> {
    cx.try_global::<FocalPost>()
        .filter(|focal| !focal.id.is_empty())
}

/// Forgets the old session's focal post and its title text.
pub(crate) fn clear(cx: &mut App) {
    cx.set_global(FocalPost::default());
}

/// x-web's document title for a post: the author, "on X: " and the post's
/// text in straight double quotes, kept whole.
///
/// The live client does not clip it: a 313-character post's title carries every
/// character (a captured x-web reference)'s `<title>`), and only the browser's own
/// tab clips what it shows.
pub fn title(focal: &FocalPost) -> String {
    format!("{} on X: \"{}\" / X", focal.author, focal.text)
}

#[cfg(test)]
mod tests {
    use super::{FocalPost, title};

    fn focal(text: &str) -> FocalPost {
        FocalPost {
            id: String::from("1"),
            author: String::from("Ada"),
            text: text.to_owned(),
        }
    }

    #[test]
    fn a_short_title_is_kept_whole() {
        assert_eq!(title(&focal("Hello")), "Ada on X: \"Hello\" / X");
    }

    #[test]
    fn a_long_title_keeps_every_character() {
        // x-web does not clip the title: a 313-character post's title carries
        // the whole text, quotes and line breaks included.
        let long = "x".repeat(300);
        let titled = title(&focal(&long));
        assert_eq!(titled, format!("Ada on X: \"{long}\" / X"));
        assert!(!titled.contains('…'), "no ellipsis is added");
    }
}
