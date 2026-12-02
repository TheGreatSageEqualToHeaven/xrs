//! Events the service emits so views can react to auth changes and mutation outcomes.

use gpui::{App, Entity, EventEmitter, Global};

use crate::data::Post;

use super::AuthState;

/// Which optimistic mutation finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MutationAction {
    Like,
    Repost,
    Bookmark,
    CreatePost,
    /// The viewer deleted one of their posts.
    Delete,
}

impl MutationAction {
    /// Lowercase name for log lines and diagnostics.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Like => "like",
            Self::Repost => "repost",
            Self::Bookmark => "bookmark",
            Self::CreatePost => "create post",
            Self::Delete => "delete",
        }
    }
}

impl MutationAction {
    /// Whether the action is a toggle an engagement record can answer.
    pub(crate) fn is_engagement(self) -> bool {
        matches!(self, Self::Like | Self::Repost | Self::Bookmark)
    }
}

/// What happened to an optimistic mutation.
#[derive(Debug, Clone)]
pub enum MutationOutcome {
    /// X accepted the change; keep the optimistic UI state.
    Applied,
    /// A post was published; the composer can clear and insert it at the top.
    Created(Box<Post>),
    /// X refused the change; roll the optimistic UI state back.
    Failed(String),
}

/// What happened to a follow toggle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FollowOutcome {
    /// X accepted the change; keep the optimistic pill.
    Applied,
    /// X refused (or the account could not be named); the pill rolled back.
    Failed(String),
}

/// Which moderation row finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModerationAction {
    Mute,
    Unmute,
    Block,
    Unblock,
}

impl ModerationAction {
    /// The x-web sentence shown when the action lands.
    pub fn applied_message(self) -> &'static str {
        match self {
            Self::Mute => "You have muted posts from this account.",
            Self::Unmute => "Successfully unmuted.",
            Self::Block => "Successfully blocked.",
            Self::Unblock => "Successfully unblocked.",
        }
    }

    /// The x-web sentence shown when X refuses the action.
    pub fn failed_message(self) -> &'static str {
        match self {
            Self::Mute | Self::Unmute => "Something went wrong. Try reloading.",
            Self::Block => "Something went wrong. Try blocking that user again in a minute.",
            Self::Unblock => "Something went wrong. Try unblocking that user again in a minute.",
        }
    }
}

/// How far the Edit profile save has got while it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveStage {
    /// Uploading the new avatar picture (INIT/APPEND/FINALIZE/STATUS).
    Avatar,
    /// Uploading the new banner picture.
    Banner,
    /// Removing the banner.
    BannerRemoval,
    /// Posting the four text fields.
    Text,
}

impl SaveStage {
    /// The line the sheet shows under its title while this step runs.
    pub fn label(self) -> &'static str {
        match self {
            Self::Avatar => "Uploading photo…",
            Self::Banner => "Uploading banner…",
            Self::BannerRemoval => "Removing banner…",
            Self::Text => "Saving…",
        }
    }
}

/// What happened to an Edit profile save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileOutcome {
    /// X accepted the edit; the auth state carries the updated account.
    Saved,
    /// X refused the edit (or there is no live session) for this reason.
    Failed(String),
}

/// How one composer media upload is going, for its tray tile.
#[derive(Debug, Clone, PartialEq)]
pub enum MediaUploadUpdate {
    /// INIT/APPEND/FINALIZE finished; X is processing the media.
    Started,
    /// The upload is still being processed; the fraction is our estimate from
    /// the poll count (X does not report bytes for a media upload).
    Progress(f32),
    /// X processed the media; the id goes into the post.
    Ready(String),
    /// X refused the upload, or the processing failed; the message is shown.
    Failed(String),
}

/// Anything the service broadcasts to subscribed views.
#[derive(Debug, Clone)]
pub enum ServiceEvent {
    /// The session moved to a new phase (including "logs out on auth failure").
    Auth(Box<AuthState>),
    /// The signed-in account changed. Feeds drop what the previous account
    /// loaded and read again; the caches behind them are already cleared.
    SessionSwitched,
    /// An optimistic mutation reached X, or failed.
    ///
    /// Views act on the outcome alone now that the store owns engagement
    /// state; the action and post id stay for diagnostics and for consumers
    /// that want to know which toggle finished.
    Mutation {
        action: MutationAction,
        post_id: Option<String>,
        outcome: MutationOutcome,
    },
    /// The Edit profile modal's save reached X, or failed.
    Profile {
        /// Whether X stored the edit.
        outcome: ProfileOutcome,
    },
    /// The Edit profile save moved to a new step; the sheet shows the stage.
    ProfileProgress {
        /// The step that is about to run.
        stage: SaveStage,
    },
    /// A search safety switch was written, so the search page drops the
    /// results it fetched under the old settings (x-web's
    /// `clearAllSearchResults`).
    SearchSettingsChanged,
    /// A post was added to or removed from one folder, so that folder's
    /// timeline reads again. The sample session emits it for its local edits.
    BookmarkFolderChanged(String),
    /// A trend's feedback choice reached X (or failed), so every list that
    /// draws that trend drops it.
    TrendFeedback {
        /// The trend's name, which is what the lists match on.
        name: String,
        /// Whether X recorded the choice; a failure leaves the row in place.
        applied: bool,
    },
    /// A mute, unmute, block or unblock reached X, or failed.
    ///
    /// Views redraw from the moderation store, so only the toast uses this.
    Moderation {
        /// The row that ran.
        action: ModerationAction,
        /// Whether X accepted it.
        applied: bool,
    },
    /// A list, community or settings write finished.
    ///
    /// Pages that own the surface reload from a fresh read and close their
    /// sheets; the shell's toast explains a failure.
    Write {
        /// The operation name, e.g. `CreateList` or `JoinCommunity`.
        label: String,
        /// The message X answered with, or the failure to explain.
        outcome: Result<String, String>,
    },
    /// The reader chose "Not interested" on a post; feeds drop the row.
    PostHidden(String),
    /// The reader pressed Undo on that toast; the feed reloads the row.
    PostUnhidden(String),
    /// One composer media upload moved on (the tray redraws that tile).
    PostMedia {
        /// The tray tile the update belongs to.
        key: u64,
        /// What changed.
        update: MediaUploadUpdate,
    },
    /// A follow or unfollow reached X, or failed.
    ///
    /// Views redraw from the follow store, so only consumers that want to
    /// confirm or explain the outcome (the shell's toast) need this event.
    Follow {
        /// The handle, for the message shown to the user.
        handle: String,
        /// The follow state that was requested: true for follow, false for
        /// unfollow.
        following: bool,
        outcome: FollowOutcome,
    },
}

/// The entity that re-broadcasts service events; subscribe with
/// `cx.subscribe(&bus, ..)` on `ServiceEvent`.
pub struct ServiceEventBus;

impl EventEmitter<ServiceEvent> for ServiceEventBus {}

/// Global handle to the event bus entity, installed by `service::init`.
pub struct ServiceEvents {
    pub bus: Entity<ServiceEventBus>,
}

impl Global for ServiceEvents {}

/// The event bus, if the service is initialised.
pub fn bus(cx: &App) -> Option<Entity<ServiceEventBus>> {
    cx.try_global::<ServiceEvents>()
        .map(|events| events.bus.clone())
}

/// Sends an event to every subscriber; a no-op before `service::init`.
pub(crate) fn emit(cx: &mut App, event: ServiceEvent) {
    let Some(handle) = bus(cx) else {
        return;
    };
    handle.update(cx, |_bus, cx| cx.emit(event));
}
