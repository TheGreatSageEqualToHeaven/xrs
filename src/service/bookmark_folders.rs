//! Bookmark folders: the sample session's local edits and the live writes.
//!
//! x-web keeps folders as a second index over the saved posts: a post stays in
//! All Bookmarks when it is put in a folder, and leaving a folder never
//! unsaves it. The strip and the "Add to Folder" sheet read the folder list
//! from the last `BookmarkFoldersSlice` answer, which a live session
//! remembers here so the sheet opens without another request.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::App;

use crate::data::{BookmarkFolder, Post, fixtures};

/// One folder edit, as the name dialog and the folder menu describe it.
#[derive(Clone)]
pub(crate) enum BookmarkFolderChange {
    Create(String),
    Rename { id: String, name: String },
    Delete(String),
}

impl BookmarkFolderChange {
    /// The sentence x-web shows once the edit landed, when it shows one.
    pub(crate) fn message(&self) -> Option<&'static str> {
        match self {
            Self::Create(_) => None,
            Self::Rename { .. } => Some("Folder name has been updated successfully"),
            Self::Delete(_) => Some("Folder has been deleted"),
        }
    }

    /// The request label the write log carries for this edit.
    fn label(&self) -> &'static str {
        match self {
            Self::Create(_) => "create bookmark folder",
            Self::Rename { .. } => "rename bookmark folder",
            Self::Delete(_) => "delete bookmark folder",
        }
    }
}

pub(super) struct FixtureFolders {
    pub(super) items: Vec<BookmarkFolder>,
    next_id: usize,
    memberships: HashMap<String, HashMap<String, Option<Post>>>,
}

impl Default for FixtureFolders {
    fn default() -> Self {
        Self {
            items: fixtures::bookmark_folders(),
            next_id: 0,
            memberships: HashMap::new(),
        }
    }
}

impl FixtureFolders {
    fn apply(&mut self, change: BookmarkFolderChange) -> Option<&'static str> {
        match change {
            BookmarkFolderChange::Create(name) => {
                let id = format!("fixture-bookmark-folder-{}", self.next_id);
                self.next_id += 1;
                self.items.insert(0, BookmarkFolder { id, name });
                None
            }
            BookmarkFolderChange::Rename { id, name } => {
                let folder = self.items.iter_mut().find(|folder| folder.id == id)?;
                folder.name = name;
                Some("Folder name has been updated successfully")
            }
            BookmarkFolderChange::Delete(id) => {
                let index = self.items.iter().position(|folder| folder.id == id)?;
                self.items.remove(index);
                self.memberships.remove(&id);
                Some("Folder has been deleted")
            }
        }
    }
    fn contains(&self, folder_id: &str, post_id: &str) -> bool {
        if let Some(choice) = self
            .memberships
            .get(folder_id)
            .and_then(|posts| posts.get(post_id))
        {
            return choice.is_some();
        }
        fixtures::bookmark_folder_index(folder_id)
            .is_some_and(|ix| fixtures::bookmark_folder_of(post_id) == Some(ix))
    }

    fn edit_membership(&mut self, folder_id: &str, post: Post, add: bool) -> Option<String> {
        let name = self
            .items
            .iter()
            .find(|folder| folder.id == folder_id)?
            .name
            .clone();
        let post_id = post.id.clone();
        self.memberships
            .entry(folder_id.to_owned())
            .or_default()
            .insert(post_id, add.then_some(post));
        Some(name)
    }

    fn revise_page(&self, folder_id: &str, first_page: bool, posts: &mut Vec<Post>) {
        let Some(overrides) = self.memberships.get(folder_id) else {
            return;
        };
        posts.retain(|post| !overrides.contains_key(&post.id));
        if first_page {
            let mut added: Vec<_> = overrides
                .values()
                .filter_map(Option::as_ref)
                .cloned()
                .collect();
            added.sort_unstable_by(|left, right| right.id.cmp(&left.id));
            posts.splice(..0, added);
        }
    }
}

/// One destination in the "Add to Folder" sheet.
#[derive(Clone)]
pub(crate) struct FolderChoice {
    pub(crate) folder: BookmarkFolder,
    pub(crate) contains_post: bool,
    pub(crate) thumbnail: Option<String>,
}

/// What a finished folder edit reports: the current folders, or the refusal.
pub(crate) type FoldersDone = Rc<dyn Fn(&mut App, Result<Vec<BookmarkFolder>, String>)>;

/// What a finished put or remove reports: nothing, or the refusal.
pub(crate) type MembershipDone = Rc<dyn Fn(&mut App, Result<(), String>)>;

/// The current sample folder index, without starting a query.
pub(crate) fn fixture_bookmark_folders(cx: &App) -> Option<Vec<BookmarkFolder>> {
    super::use_fixtures(cx).then(|| cx.global::<super::Service>().fixture_folders.items.clone())
}

/// The folder list the live session last read, or an empty list before the
/// first answer.
pub(crate) fn remembered_folders(cx: &App) -> Vec<BookmarkFolder> {
    cx.try_global::<super::Service>()
        .map(|service| service.bookmark_folders.clone())
        .unwrap_or_default()
}

/// Keeps the folder list a read returned, so the sheet opens without asking
/// again. A fixture session keeps its own local index instead.
pub(crate) fn remember_folders(folders: &[BookmarkFolder], cx: &mut App) {
    if cx.try_global::<super::Service>().is_some() {
        cx.global_mut::<super::Service>().bookmark_folders = folders.to_vec();
    }
}

/// Whether this account can be offered folder destinations: the sample
/// session always can, a live one once it has a folder to offer.
pub(crate) fn folders_available(cx: &App) -> bool {
    super::use_fixtures(cx) || !remembered_folders(cx).is_empty()
}

/// One folder's name from the current list, empty when the folder is gone.
pub(crate) fn folder_name(folder_id: &str, cx: &App) -> String {
    let folders = fixture_bookmark_folders(cx).unwrap_or_else(|| remembered_folders(cx));
    folders
        .into_iter()
        .find(|folder| folder.id == folder_id)
        .map(|folder| folder.name)
        .unwrap_or_default()
}

/// The folders the "Add to Folder" sheet lists for a post.
pub(crate) fn folder_choices(post_id: &str, cx: &App) -> Vec<FolderChoice> {
    if super::use_fixtures(cx) {
        return fixture_choices(post_id, cx);
    }
    remembered_folders(cx)
        .into_iter()
        .map(|folder| FolderChoice {
            // The live folder slice names the folders but not the posts they
            // hold, so the sheet offers each one unchecked.
            folder,
            contains_post: false,
            thumbnail: None,
        })
        .collect()
}

fn fixture_choices(post_id: &str, cx: &App) -> Vec<FolderChoice> {
    let state = &cx.global::<super::Service>().fixture_folders;
    let samples = fixtures::sample_posts();
    let mut thumbnails = samples
        .iter()
        .flat_map(|post| &post.media)
        .filter_map(|media| {
            media.preview_url.clone().or_else(|| {
                (media.kind == crate::data::MediaKind::Photo).then(|| media.url.clone())
            })
        });
    state
        .items
        .iter()
        .map(|folder| FolderChoice {
            folder: folder.clone(),
            contains_post: state.contains(&folder.id, post_id),
            thumbnail: thumbnails.next(),
        })
        .collect()
}

/// Applies one folder edit: the sample session edits its local index, a live
/// session posts the mutation and reads the folder list back.
pub(crate) fn change_bookmark_folder(
    change: BookmarkFolderChange,
    done: FoldersDone,
    cx: &mut App,
) {
    if super::use_fixtures(cx) {
        let folders = &mut cx.global_mut::<super::Service>().fixture_folders;
        folders.apply(change);
        let items = folders.items.clone();
        done(cx, Ok(items));
        return;
    }
    let label = change.label();
    let posted = change;
    let after = Rc::clone(&done);
    super::write(
        label,
        move |api| {
            api.change_bookmark_folder(&posted)?;
            Ok(String::new())
        },
        Rc::new(move |cx, outcome| match outcome {
            Ok(_) => read_folders(Rc::clone(&after), cx),
            Err(reason) => done(cx, Err(reason)),
        }),
        cx,
    );
}

/// Reads the folder list off-thread and hands it to the caller.
fn read_folders(done: FoldersDone, cx: &mut App) {
    let read = super::fetch_bookmark_folders(cx);
    cx.spawn(async move |cx| {
        let folders = read.await;
        cx.update(|cx| {
            if let Ok(folders) = folders.as_ref() {
                remember_folders(folders, cx);
            }
            done(cx, folders);
        });
    })
    .detach();
}

/// Saves a post into a folder, or removes it from that folder. All Bookmarks
/// keeps the post either way.
pub(crate) fn set_folder_membership(
    folder_id: &str,
    post_id: &str,
    add: bool,
    done: MembershipDone,
    cx: &mut App,
) {
    if super::use_fixtures(cx) {
        let applied = set_fixture_folder_membership(folder_id, post_id, add, cx);
        done(cx, membership_outcome(applied));
        return;
    }
    let folder = folder_id.to_owned();
    let post = post_id.to_owned();
    super::write(
        "bookmark folder membership",
        move |api| {
            api.set_bookmark_folder_membership(&folder, &post, add)?;
            Ok(String::new())
        },
        Rc::new(move |cx, outcome| done(cx, outcome.map(|_| ()))),
        cx,
    );
}

/// The sample session's answer, in the callback's shape.
fn membership_outcome(applied: Option<String>) -> Result<(), String> {
    match applied {
        Some(_) => Ok(()),
        None => Err(String::from("that folder is no longer there")),
    }
}

/// Changes a fixture post's folder without changing its All Bookmarks state.
pub(crate) fn set_fixture_folder_membership(
    folder_id: &str,
    post_id: &str,
    add: bool,
    cx: &mut App,
) -> Option<String> {
    if !super::use_fixtures(cx) {
        return None;
    }
    let post = super::queries::fixture_bookmarked_post(post_id)?;
    let state = &mut cx.global_mut::<super::Service>().fixture_folders;
    let name = state.edit_membership(folder_id, post, add)?;
    super::events::emit(
        cx,
        super::events::ServiceEvent::BookmarkFolderChanged(folder_id.to_owned()),
    );
    Some(name)
}

/// Applies sample folder edits to a page that is about to be displayed.
pub(super) fn revise_fixture_page(
    folder_id: &str,
    first_page: bool,
    posts: &mut Vec<Post>,
    cx: &App,
) {
    cx.global::<super::Service>()
        .fixture_folders
        .revise_page(folder_id, first_page, posts);
    posts.retain(|post| super::store::bookmarked(&post.id, cx) != Some(false));
}

#[cfg(test)]
mod tests {
    use super::{BookmarkFolderChange, FixtureFolders};

    #[test]
    fn a_created_folder_can_be_renamed_and_deleted_without_touching_other_folders() {
        let mut state = FixtureFolders::default();
        let count = state.items.len();
        state.apply(BookmarkFolderChange::Create(String::from("Test")));
        let id = state.items[0].id.clone();
        state.apply(BookmarkFolderChange::Rename {
            id: id.clone(),
            name: String::from("New name"),
        });
        assert_eq!(state.items[0].name, "New name");
        state.apply(BookmarkFolderChange::Delete(id.clone()));
        assert_eq!(state.items.len(), count);
        state.apply(BookmarkFolderChange::Create(String::from("Test")));
        assert_ne!(state.items[0].id, id);
    }
    #[test]
    fn membership_edits_move_a_post_between_folders_without_touching_all_bookmarks() {
        let mut state = FixtureFolders::default();
        let first = state.items[0].id.clone();
        let last = state.items[2].id.clone();
        let post = crate::data::Post {
            id: String::from("sample-post-0"),
            bookmarked: true,
            ..crate::data::Post::default()
        };
        let all_bookmarks = [post.clone()];
        assert!(state.contains(&first, &post.id));
        assert!(!state.contains(&last, &post.id));
        state.edit_membership(&last, post.clone(), true);
        state.edit_membership(&first, post.clone(), false);
        assert!(!state.contains(&first, &post.id));
        assert!(state.contains(&last, &post.id));

        let mut source = vec![post.clone()];
        state.revise_page(&first, true, &mut source);
        assert!(source.is_empty());
        let mut destination = vec![post.clone()];
        state.revise_page(&last, true, &mut destination);
        assert_eq!(destination.len(), 1, "the injected post is not duplicated");
        assert_eq!(destination[0].id, post.id);
        state.revise_page(&last, false, &mut destination);
        assert!(
            destination.is_empty(),
            "edits are injected only on page one"
        );
        assert_eq!(all_bookmarks[0].id, post.id);
        assert!(all_bookmarks[0].bookmarked);
    }
    #[test]
    fn every_edit_names_the_sentence_x_web_shows() {
        assert_eq!(
            BookmarkFolderChange::Rename {
                id: String::from("1"),
                name: String::from("x")
            }
            .message(),
            Some("Folder name has been updated successfully")
        );
        assert_eq!(
            BookmarkFolderChange::Delete(String::from("1")).message(),
            Some("Folder has been deleted")
        );
        assert_eq!(
            BookmarkFolderChange::Create(String::from("x")).message(),
            None,
            "creating closes the dialog without a toast"
        );
    }
}
