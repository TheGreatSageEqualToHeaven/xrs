//! Draft rows and the in-memory fallback for Unsent posts › Drafts.

use super::compose_media::Attachment;
use crate::data::ComposeDraft;

/// The two draft stores never share IDs or write paths.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum DraftId {
    Local(u64),
    Account(String),
}

impl DraftId {
    pub(super) fn row_key(&self) -> gpui::SharedString {
        match self {
            Self::Local(id) => format!("local-{id}").into(),
            Self::Account(id) => format!("account-{id}").into(),
        }
    }

    pub(super) fn local(&self) -> Option<u64> {
        match self {
            Self::Local(id) => Some(*id),
            Self::Account(_) => None,
        }
    }
}

/// A saved draft and any local attachments the native tray can restore.
#[derive(Clone)]
pub(super) struct SavedDraft {
    pub id: DraftId,
    pub editable: bool,
    pub draft: ComposeDraft,
    pub media: Vec<Attachment>,
}

impl From<crate::api::drafts::AccountDraft> for SavedDraft {
    fn from(row: crate::api::drafts::AccountDraft) -> Self {
        Self {
            id: DraftId::Account(row.id),
            draft: row.draft,
            editable: row.editable,
            media: Vec::new(),
        }
    }
}

/// Session-only local drafts in newest-first order.
pub(super) struct DraftPosts {
    rows: Vec<SavedDraft>,
    next_id: u64,
}

impl DraftPosts {
    pub fn new() -> Self {
        Self {
            rows: vec![SavedDraft {
                id: DraftId::Local(1),
                editable: true,
                draft: ComposeDraft::new("This is an example of a saved post."),
                media: Vec::new(),
            }],
            next_id: 2,
        }
    }

    pub fn rows(&self) -> &[SavedDraft] {
        &self.rows
    }

    pub fn get(&self, id: u64) -> Option<&SavedDraft> {
        self.rows.iter().find(|row| row.id == DraftId::Local(id))
    }

    /// Re-saving an opened draft updates that row rather than making a copy.
    pub fn save(&mut self, id: Option<u64>, draft: ComposeDraft, media: Vec<Attachment>) {
        let id = id.filter(|id| self.get(*id).is_some()).unwrap_or_else(|| {
            let id = self.next_id;
            self.next_id = self.next_id.saturating_add(1);
            id
        });
        self.delete(id);
        self.rows.insert(
            0,
            SavedDraft {
                id: DraftId::Local(id),
                editable: true,
                draft,
                media,
            },
        );
    }

    pub fn delete(&mut self, id: u64) {
        self.rows.retain(|row| row.id != DraftId::Local(id));
    }
}

#[cfg(test)]
mod tests {
    use super::{ComposeDraft, DraftPosts};

    #[test]
    fn saving_reopening_updating_and_deleting_a_draft_uses_one_row() {
        let mut posts = DraftPosts::new();
        let original = ComposeDraft::new("First pass");
        posts.save(None, original.clone(), Vec::new());
        let id = posts.rows()[0].id.local().unwrap();
        assert_eq!(posts.get(id).unwrap().draft, original);

        let edited = ComposeDraft::new("Second pass");
        posts.save(Some(id), edited.clone(), Vec::new());
        assert_eq!(
            posts.rows().len(),
            2,
            "one saved row and the original sample"
        );
        assert_eq!(posts.get(id).unwrap().draft, edited);

        posts.delete(id);
        assert!(posts.get(id).is_none());
        assert_eq!(posts.rows().len(), 1);
    }
}
