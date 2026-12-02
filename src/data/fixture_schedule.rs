//! The sample-mode schedule queue. It never reads or writes an X account.

use super::ScheduledPost;

/// Session-only sample rows, kept soonest first like the scheduled list.
#[derive(Clone)]
pub(crate) struct FixtureSchedule {
    rows: Vec<ScheduledPost>,
    next_id: u64,
}

impl FixtureSchedule {
    /// Loads the sample starting rows.
    pub fn new(rows: Vec<ScheduledPost>) -> Self {
        Self { rows, next_id: 1 }
    }

    /// Ordered display rows.
    pub fn rows(&self) -> &[ScheduledPost] {
        &self.rows
    }

    /// Adds one new fixture post.
    pub fn add(&mut self, text: String, execute_at: i64) {
        let id = format!("fixture-scheduled-{}", self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        self.rows.push(ScheduledPost {
            id,
            text,
            execute_at,
            request: None,
        });
        self.rows.sort_by_key(|row| row.execute_at);
    }

    /// Changes only the send time. The row keeps its id and text.
    pub fn move_time(&mut self, id: &str, execute_at: i64) -> bool {
        let Some(row) = self.rows.iter_mut().find(|row| row.id == id) else {
            return false;
        };
        row.execute_at = execute_at;
        self.rows.sort_by_key(|row| row.execute_at);
        true
    }

    /// Removes one row if it is still queued.
    pub fn delete(&mut self, id: &str) -> bool {
        let old_len = self.rows.len();
        self.rows.retain(|row| row.id != id);
        self.rows.len() != old_len
    }
}

#[cfg(test)]
mod tests {
    use super::FixtureSchedule;

    #[test]
    fn editing_changes_order_without_replacing_the_post_and_delete_sticks() {
        let mut queue = FixtureSchedule::new(Vec::new());
        queue.add("First".into(), 100);
        queue.add("Second".into(), 200);
        let first = queue.rows()[0].id.clone();
        let second = queue.rows()[1].id.clone();
        assert!(queue.move_time(&first, 300));
        assert_eq!(queue.rows()[0].id, second);
        assert_eq!(queue.rows()[1].id, first);
        assert_eq!(queue.rows()[1].text, "First");
        assert!(queue.delete(&first));
        assert!(!queue.delete(&first));
        assert!(!queue.move_time(&first, 400));
        assert_eq!(queue.rows().len(), 1);
        assert_eq!(queue.rows()[0].id, second);
    }
}
