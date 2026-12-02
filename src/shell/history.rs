//! Back/forward route history for navigation initiated inside the shell.

use crate::ui::nav::Route;

/// Maintains routes and a cursor for back/forward navigation.
#[derive(Debug, Default)]
pub struct History {
    routes: Vec<Route>,
    cursor: usize,
}

impl History {
    /// Creates a history whose first entry is `route`, so `back` can return to
    /// the screen the shell opened on.
    pub fn new(route: Route) -> Self {
        let mut history = Self::default();
        history.push(route);
        history
    }

    /// Records a new destination, discarding any forward history.
    pub fn push(&mut self, route: Route) {
        self.routes.truncate(self.cursor);
        self.routes.push(route);
        self.cursor = self.routes.len();
    }

    /// Whether there is a screen before this one: x-web shows a page header's
    /// back arrow only when the page was reached from another page.
    pub fn can_go_back(&self) -> bool {
        self.cursor > 1
    }

    /// Moves to the previous route, if one exists.
    pub fn back(&mut self) -> Option<Route> {
        if self.cursor > 1 {
            self.cursor -= 1;
            self.routes.get(self.cursor - 1).cloned()
        } else {
            None
        }
    }

    /// Moves to the next route, if one exists.
    pub fn forward(&mut self) -> Option<Route> {
        if self.cursor < self.routes.len() {
            let route = self.routes.get(self.cursor).cloned();
            self.cursor += 1;
            route
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_returns_to_the_route_the_shell_opened_on() {
        let mut history = History::new(Route::Home);
        history.push(Route::Post(String::from("42")));
        assert_eq!(history.back(), Some(Route::Home));
        assert_eq!(history.back(), None, "nothing before the first screen");
    }

    #[test]
    fn a_back_arrow_only_shows_after_arriving_from_another_page() {
        // A fresh start or a deep link has nothing behind it.
        let fresh = History::new(Route::Explore);
        assert!(!fresh.can_go_back());
        // Reaching Explore from Home leaves a screen behind it.
        let mut visited = History::new(Route::Home);
        visited.push(Route::Explore);
        assert!(visited.can_go_back());
        // Going back to the first screen leaves nothing behind again.
        assert_eq!(visited.back(), Some(Route::Home));
        assert!(!visited.can_go_back());
    }

    #[test]
    fn back_and_forward_follow_pushed_routes() {
        let mut history = History::default();
        history.push(Route::Home);
        history.push(Route::Explore);
        assert_eq!(history.back(), Some(Route::Home));
        assert_eq!(history.forward(), Some(Route::Explore));
        assert_eq!(history.forward(), None);
    }
}
