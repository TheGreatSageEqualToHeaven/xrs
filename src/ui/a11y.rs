//! Shared naming for controls whose visuals do not supply a useful UIA name.

use gpui::{Role, SharedString, StatefulInteractiveElement};

pub trait Named: StatefulInteractiveElement {
    fn named(self, role: Role, label: impl Into<SharedString>) -> Self {
        self.role(role).aria_label(label)
    }
}

impl<T: StatefulInteractiveElement> Named for T {}
