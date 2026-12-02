//! The shell's floating layers, bottom to top.
//!
//! Every floating surface is a gpui `deferred` element, and its deferred
//! priority is its rank here: the higher the priority, the closer to the
//! viewer. x-web's stack is the page, the media viewer, the sheets, the menus,
//! the hover card, the question a sheet can ask, the toast, and the startup
//! splash over all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    /// The page's overlay scrollbar: above the page, below every surface.
    Scroll,
    MediaViewer,
    Sheet,
    Menu,
    HoverCard,
    Confirm,
    Toast,
    Splash,
}

impl Layer {
    /// The deferred draw priority for this layer; the only place the order is
    /// written down.
    pub const fn priority(self) -> usize {
        match self {
            Self::Scroll => 0,
            Self::MediaViewer => 1,
            Self::Sheet => 2,
            Self::Menu => 3,
            Self::HoverCard => 4,
            Self::Confirm => 5,
            Self::Toast => 6,
            Self::Splash => 7,
        }
    }
}
