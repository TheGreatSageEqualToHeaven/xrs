//! Optimistic mutations, reported back through `ServiceEvent::Mutation`.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use gpui::{App, AppContext as _};

use crate::{
    api::{NewPost, ProfileUpdate, XClient},
    data::{ComposeDraft, Post, ReplyAudience, User, fixtures},
};

use super::{
    AuthState, client,
    events::{
        self, FollowOutcome, ModerationAction, MutationAction, MutationOutcome, ProfileOutcome,
        SaveStage, ServiceEvent,
    },
    expire_session,
    fetch::{call_blocking, is_auth_failure},
    follow_store, moderation, store, use_fixtures,
};

/// Source of unique ids for posts composed locally in fixture mode.
static DRAFT_IDS: AtomicU64 = AtomicU64::new(1);

/// Applies or removes a like and reports the outcome as `ServiceEvent::Mutation`.
pub fn toggle_like(post_id: &str, on: bool, cx: &mut App) {
    let id = post_id.to_owned();
    let target = id.clone();
    dispatch(
        MutationAction::Like,
        Some(id),
        Some(on),
        cx,
        move |api: &XClient| api.set_like(&target, on),
    );
}

/// Applies or removes a repost and reports the outcome as `ServiceEvent::Mutation`.
pub fn toggle_repost(post_id: &str, on: bool, cx: &mut App) {
    let id = post_id.to_owned();
    let target = id.clone();
    dispatch(
        MutationAction::Repost,
        Some(id),
        Some(on),
        cx,
        move |api: &XClient| api.set_repost(&target, on),
    );
}

/// Adds or removes a bookmark and reports the outcome as `ServiceEvent::Mutation`.
pub fn toggle_bookmark(post_id: &str, on: bool, cx: &mut App) {
    let id = post_id.to_owned();
    let target = id.clone();
    dispatch(
        MutationAction::Bookmark,
        Some(id),
        Some(on),
        cx,
        move |api: &XClient| api.set_bookmark(&target, on),
    );
}

/// Called on the UI thread with a write's outcome: the message X returned on
/// success (often empty) or the failure to explain.
pub type WriteDone = std::rc::Rc<dyn Fn(&mut App, Result<String, String>)>;

/// Runs one list, community or settings write off-thread and reports the
/// outcome on the UI thread.
///
/// Writes take no optimistic UI state: the page redraws from a fresh read
/// after the call, which is also what x-web does for these surfaces. Fixture
/// mode answers with success so a sheet can be exercised without a session.
pub fn write<F>(label: &'static str, call: F, done: WriteDone, cx: &mut App)
where
    F: FnOnce(&XClient) -> anyhow::Result<String> + Send + 'static,
{
    if use_fixtures(cx) {
        log::debug!("{label} applied in fixture mode");
        events::emit(
            cx,
            ServiceEvent::Write {
                label: label.to_owned(),
                outcome: Ok(String::new()),
            },
        );
        done(cx, Ok(String::new()));
        return;
    }
    let Some(api) = client(cx) else {
        events::emit(
            cx,
            ServiceEvent::Write {
                label: label.to_owned(),
                outcome: Err("not signed in".to_owned()),
            },
        );
        done(cx, Err("not signed in".to_owned()));
        return;
    };
    let request_client = Arc::clone(&api);
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move { call_blocking(&api, call) })
            .await;
        let expired = result.as_ref().err().is_some_and(is_auth_failure);
        let outcome = result.map_err(|err| err.to_string());
        cx.update(|cx| {
            if !super::is_current_client(cx, &request_client) {
                return;
            }
            if expired {
                expire_session(cx);
            }
            events::emit(
                cx,
                ServiceEvent::Write {
                    label: label.to_owned(),
                    outcome: outcome.clone(),
                },
            );
            done(cx, outcome);
        });
    })
    .detach();
}

/// Follows or unfollows an account and reports the outcome as
/// `ServiceEvent::Follow`.
///
/// The follow store records the requested state before the request leaves, so
/// every view flips its pill at once; a failure restores the state from before
/// the tap. An account without a numeric id cannot be named to the legacy
/// endpoint, so the request fails without touching the pill.
pub fn toggle_follow(user_id: &str, handle: &str, on: bool, cx: &mut App) {
    if user_id.is_empty() {
        emit_follow(
            cx,
            user_id,
            handle,
            on,
            FollowOutcome::Failed("this account has no id".to_owned()),
        );
        return;
    }
    follow_store::optimistic(cx, user_id, handle, on);
    if use_fixtures(cx) {
        log::debug!("follow {on} applied in fixture mode");
        emit_follow(cx, user_id, handle, on, FollowOutcome::Applied);
        return;
    }
    let Some(api) = client(cx) else {
        emit_follow(
            cx,
            user_id,
            handle,
            on,
            FollowOutcome::Failed("not signed in".to_owned()),
        );
        return;
    };
    let target = user_id.to_owned();
    let subject_id = user_id.to_owned();
    let subject = handle.to_owned();
    let request_client = Arc::clone(&api);
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move { call_blocking(&api, |api| api.set_follow(&target, on)) })
            .await;
        let expired = result.as_ref().err().is_some_and(is_auth_failure);
        let outcome = match result {
            Ok(()) => FollowOutcome::Applied,
            Err(err) => FollowOutcome::Failed(err.to_string()),
        };
        cx.update(|cx| {
            if !super::is_current_client(cx, &request_client) {
                return;
            }
            if expired {
                expire_session(cx);
            }
            emit_follow(cx, &subject_id, &subject, on, outcome);
        });
    })
    .detach();
}

/// Settles the store and broadcasts a finished follow.
fn emit_follow(cx: &mut App, user_id: &str, handle: &str, following: bool, outcome: FollowOutcome) {
    if let FollowOutcome::Failed(reason) = &outcome {
        log::warn!("follow {following} failed: {reason}");
    }
    follow_store::settle(
        cx,
        user_id,
        handle,
        matches!(outcome, FollowOutcome::Applied),
    );
    events::emit(
        cx,
        ServiceEvent::Follow {
            handle: handle.to_owned(),
            following,
            outcome,
        },
    );
}

/// Mutes (on) or unmutes an account and reports it as `ServiceEvent::Moderation`.
///
/// The store records the requested state before the request leaves, so the
/// menu and the blocked-profile state flip at once; a failure restores the
/// state from before the tap. X names accounts by numeric id, so an account
/// without one fails without touching the store.
pub fn toggle_mute(target: &User, on: bool, cx: &mut App) {
    let action = if on {
        ModerationAction::Mute
    } else {
        ModerationAction::Unmute
    };
    toggle_moderation(target, action, cx, move |api, id| api.set_mute(id, on));
}

/// Blocks (on) or unblocks an account and reports it as
/// `ServiceEvent::Moderation`.
pub fn toggle_block(target: &User, on: bool, cx: &mut App) {
    let action = if on {
        ModerationAction::Block
    } else {
        ModerationAction::Unblock
    };
    toggle_moderation(target, action, cx, move |api, id| api.set_block(id, on));
}

/// The shared shape of a moderation toggle: record, call, settle, broadcast.
fn toggle_moderation<Call>(target: &User, action: ModerationAction, cx: &mut App, call: Call)
where
    Call: Fn(&XClient, &str) -> anyhow::Result<()> + Send + 'static,
{
    let user_id = target.id.clone();
    let handle = target.screen_name.clone();
    let fetched = moderation::Flags {
        muting: target.muting,
        blocking: target.blocking,
    };
    let mut next = fetched;
    match action {
        ModerationAction::Mute | ModerationAction::Unmute => next.muting = !next.muting,
        ModerationAction::Block | ModerationAction::Unblock => next.blocking = !next.blocking,
    }
    if user_id.is_empty() {
        emit_moderation(
            cx,
            &user_id,
            &handle,
            action,
            false,
            "this account has no id",
        );
        return;
    }
    if let Some(store) = moderation::store(cx) {
        store.begin(&moderation::account_key(&user_id, &handle), fetched, next);
    }
    if use_fixtures(cx) {
        log::debug!("{action:?} applied in fixture mode");
        emit_moderation(cx, &user_id, &handle, action, true, "");
        return;
    }
    let Some(api) = client(cx) else {
        emit_moderation(cx, &user_id, &handle, action, false, "not signed in");
        return;
    };
    let target_id = user_id.clone();
    let subject_id = user_id.clone();
    let subject = handle.clone();
    let request_client = Arc::clone(&api);
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move { call_blocking(&api, |api| call(api, &target_id)) })
            .await;
        let expired = result.as_ref().err().is_some_and(is_auth_failure);
        let (applied, reason) = match result {
            Ok(()) => (true, String::new()),
            Err(err) => (false, err.to_string()),
        };
        cx.update(|cx| {
            if !super::is_current_client(cx, &request_client) {
                return;
            }
            if expired {
                expire_session(cx);
            }
            emit_moderation(cx, &subject_id, &subject, action, applied, &reason);
        });
    })
    .detach();
}

/// Adds an account to one of the viewer's Lists, or removes it.
///
/// The picker owns its optimistic row, so this returns the task it awaits
/// instead of broadcasting an event.
pub fn set_list_member(
    list_id: &str,
    user_id: &str,
    on: bool,
    cx: &mut App,
) -> gpui::Task<Result<(), String>> {
    if list_id.is_empty() || user_id.is_empty() {
        return cx.spawn(async move |_| Err(String::from("this account or List has no id")));
    }
    if use_fixtures(cx) {
        return cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(120))
                .await;
            Ok(())
        });
    }
    let Some(api) = client(cx) else {
        return cx.spawn(async move |_| Err(String::from("not signed in")));
    };
    let list = list_id.to_owned();
    let user = user_id.to_owned();
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move {
                call_blocking(&api, |api| {
                    if on {
                        api.list_add_member(&list, &user)
                    } else {
                        api.list_remove_member(&list, &user)
                    }
                })
            })
            .await;
        if result.as_ref().err().is_some_and(is_auth_failure) {
            cx.update(expire_session);
        }
        result.map_err(|err| err.to_string())
    })
}

/// Settles the store and broadcasts a finished moderation action.
fn emit_moderation(
    cx: &mut App,
    user_id: &str,
    handle: &str,
    action: ModerationAction,
    applied: bool,
    reason: &str,
) {
    if !applied && !reason.is_empty() {
        log::warn!("moderation action failed: {reason}");
    }
    if let Some(store) = moderation::store(cx) {
        store.settle(&moderation::account_key(user_id, handle), applied);
    }
    events::emit(cx, ServiceEvent::Moderation { action, applied });
}
/// Uploads one piece of composer media and reports each step as
/// `ServiceEvent::PostMedia` under `key`, the tray tile's id.
///
/// The INIT/APPEND/FINALIZE run on a background worker; the STATUS polls wait
/// on the app's timer, so a video X is still processing never parks a thread.
/// Fixtures answer after two ticks with a local id, which keeps the tray's
/// progress visible offline.
#[expect(
    clippy::too_many_lines,
    reason = "the fixture and live paths share one flat upload walk"
)]
pub fn upload_post_media(
    key: u64,
    bytes: Vec<u8>,
    media_type: &'static str,
    category: &'static str,
    cx: &mut App,
) {
    let report = |cx: &mut App, update| {
        events::emit(cx, ServiceEvent::PostMedia { key, update });
    };
    if use_fixtures(cx) {
        cx.spawn(async move |cx| {
            for fraction in [1.0f32 / 3.0, 2.0f32 / 3.0] {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(180))
                    .await;
                cx.update(|cx| {
                    events::emit(
                        cx,
                        ServiceEvent::PostMedia {
                            key,
                            update: super::MediaUploadUpdate::Progress(fraction),
                        },
                    );
                });
            }
            cx.update(|cx| {
                events::emit(
                    cx,
                    ServiceEvent::PostMedia {
                        key,
                        update: super::MediaUploadUpdate::Ready(format!("fixture-media-{key}")),
                    },
                );
            });
        })
        .detach();
        return;
    }
    let Some(api) = client(cx) else {
        report(
            cx,
            super::MediaUploadUpdate::Failed("not signed in".to_owned()),
        );
        return;
    };
    report(cx, super::MediaUploadUpdate::Started);
    cx.spawn(async move |cx| {
        let started = {
            let api = Arc::clone(&api);
            let bytes = bytes.clone();
            cx.background_spawn(async move {
                call_blocking(&api, |api| {
                    api.start_media_upload(&bytes, media_type, category)
                })
            })
            .await
        };
        let started = match started {
            Ok(started) => started,
            Err(err) => {
                let expired = is_auth_failure(&err);
                cx.update(|cx| {
                    if expired {
                        expire_session(cx);
                    }
                    events::emit(
                        cx,
                        ServiceEvent::PostMedia {
                            key,
                            update: super::MediaUploadUpdate::Failed(err.to_string()),
                        },
                    );
                });
                return;
            }
        };
        let mut status = started.status;
        let mut polls = 0;
        while let crate::api::upload::MediaStatus::Pending { after_secs } = status {
            if polls >= crate::api::upload::MAX_STATUS_POLLS {
                cx.update(|cx| {
                    events::emit(
                        cx,
                        ServiceEvent::PostMedia {
                            key,
                            update: super::MediaUploadUpdate::Failed(format!(
                                "media {} was still processing",
                                started.media_id
                            )),
                        },
                    );
                });
                return;
            }
            let wait = std::time::Duration::from_secs(after_secs.clamp(1, 5));
            cx.background_executor().timer(wait).await;
            let api = Arc::clone(&api);
            let media_id = started.media_id.clone();
            let polled = cx
                .background_spawn(
                    async move { call_blocking(&api, |api| api.poll_media(&media_id)) },
                )
                .await;
            match polled {
                Ok(next) => status = next,
                Err(err) => {
                    let expired = is_auth_failure(&err);
                    cx.update(|cx| {
                        if expired {
                            expire_session(cx);
                        }
                        events::emit(
                            cx,
                            ServiceEvent::PostMedia {
                                key,
                                update: super::MediaUploadUpdate::Failed(err.to_string()),
                            },
                        );
                    });
                    return;
                }
            }
            polls = polls.saturating_add(1);
            let fraction = (0.2 + 0.15 * polls as f32).min(0.9);
            cx.update(|cx| {
                events::emit(
                    cx,
                    ServiceEvent::PostMedia {
                        key,
                        update: super::MediaUploadUpdate::Progress(fraction),
                    },
                );
            });
        }
        let update = match status {
            crate::api::upload::MediaStatus::Failed(message) => {
                super::MediaUploadUpdate::Failed(format!("media failed: {message}"))
            }
            crate::api::upload::MediaStatus::Succeeded
            | crate::api::upload::MediaStatus::Pending { .. } => {
                super::MediaUploadUpdate::Ready(started.media_id.clone())
            }
        };
        cx.update(|cx| {
            events::emit(cx, ServiceEvent::PostMedia { key, update });
        });
    })
    .detach();
}

/// Publishes a post, optionally as a reply, and reports it as
/// `MutationOutcome::Created` (or `Failed` with the reason).
pub(crate) fn create_post(
    text: &str,
    reply_to: Option<&str>,
    quote_url: Option<&str>,
    media: &[crate::api::upload::PostMedia],
    cx: &mut App,
) {
    let mut draft = ComposeDraft::new(text);
    draft.reply_to = reply_to.map(str::to_owned);
    draft.quote_url = quote_url.map(str::to_owned);
    publish(draft, media.to_vec(), cx);
}

/// Publishes a composer draft: the poll's card first when one is attached,
/// then the post itself, and reports the result as `MutationOutcome::Created`
/// (or `Failed` with the reason).
///
/// x-web creates the card and the tweet in parallel and only then holds a
/// post; a card that fails fails the whole post, because a card-less poll post
/// would reach the timeline as plain text.
pub(crate) fn publish(
    mut draft: ComposeDraft,
    media: Vec<crate::api::upload::PostMedia>,
    cx: &mut App,
) {
    draft.media_ids = media.iter().map(|item| item.id.clone()).collect();
    // A quote may carry no comment (x-web publishes the bare card) and a poll
    // may stand alone; a plain post still needs text.
    if !draft.can_publish(true) {
        emit_outcome(
            cx,
            MutationAction::CreatePost,
            None,
            MutationOutcome::Failed("a post needs some text".to_owned()),
        );
        return;
    }
    if matches!(&draft.poll, Some(poll) if !poll.is_valid()) {
        emit_outcome(
            cx,
            MutationAction::CreatePost,
            None,
            MutationOutcome::Failed("the poll is incomplete".to_owned()),
        );
        return;
    }
    if use_fixtures(cx) {
        let post = draft_post(draft.text.trim(), draft.reply_to.as_deref());
        emit_outcome(
            cx,
            MutationAction::CreatePost,
            None,
            MutationOutcome::Created(Box::new(post)),
        );
        return;
    }
    let Some(api) = client(cx) else {
        emit_outcome(
            cx,
            MutationAction::CreatePost,
            None,
            MutationOutcome::Failed("not signed in".to_owned()),
        );
        return;
    };
    let editing = draft.edit_of.is_some();
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move {
                call_blocking(&api, move |api| {
                    api.register_photo_descriptions(&media)?;
                    let card = match (draft.poll_choices(), draft.poll_minutes()) {
                        (Some(choices), Some(minutes)) => {
                            Some(api.create_poll_card(&choices, minutes)?)
                        }
                        _ => None,
                    };
                    api.create_post_rich(&NewPost {
                        text: draft.text.trim(),
                        reply_to: draft.reply_to.as_deref(),
                        quote_url: draft.quote_url.as_deref(),
                        media_ids: &draft.media_ids,
                        card_uri: card.as_deref(),
                        place: draft.place.as_ref(),
                        previous_tweet_id: draft.edit_of.as_deref(),
                    })
                })
            })
            .await;
        let expired = result.as_ref().err().is_some_and(is_auth_failure);
        let outcome = match result {
            Ok(post) => MutationOutcome::Created(Box::new(post)),
            Err(err) => MutationOutcome::Failed(err.to_string()),
        };
        cx.update(|cx| {
            if expired {
                expire_session(cx);
            }
            if matches!(outcome, MutationOutcome::Failed(_)) {
                crate::shell::toast::show_message(cx, create_failure(editing));
            }
            emit_outcome(cx, MutationAction::CreatePost, None, outcome);
        });
    })
    .detach();
}

/// Sends one timeline feedback write and logs the outcome.
///
/// The row is hidden (or restored) as soon as the reader asks, so a refusal
/// only costs a log line: x-web's feedback is advisory.
fn send_feedback(
    api: &Arc<XClient>,
    feedback: &crate::data::PostFeedback,
    undo: bool,
    cx: &mut App,
    after: impl Fn(&mut App) + 'static,
) {
    let url = feedback.url.clone();
    let kind = feedback.feedback_type.clone();
    let metadata = feedback.metadata.clone();
    let api = Arc::clone(api);
    cx.spawn(async move |cx| {
        let sent = kind.clone();
        let result = cx
            .background_spawn(async move {
                call_blocking(&api, |api| {
                    api.post_feedback(&url, &kind, metadata.as_deref(), undo)
                })
            })
            .await;
        match result {
            Ok(()) => log::info!("timeline feedback {sent} sent (undo={undo})"),
            Err(error) => log::warn!("timeline feedback {sent} failed: {error:#}"),
        }
        cx.update(after);
    })
    .detach();
}

/// Hides a post after "Not interested" and asks feeds to drop the row.
///
/// When the page's action carries `hasUndoAction` (x-web's post feedback
/// does), the confirmation toast carries an Undo button that repeats the same
/// write with `undo=true` and brings the row back.
pub fn not_interested(post_id: &str, feedback: Option<&crate::data::PostFeedback>, cx: &mut App) {
    // X's own feedback is sent when the page named an action; the row is
    // hidden locally either way so the reader gets the response immediately.
    let live = client(cx).filter(|_| !use_fixtures(cx));
    if let (Some(api), Some(feedback)) = (live.as_ref(), feedback) {
        send_feedback(api, feedback, false, cx, |_| {});
    }
    let message = feedback
        .map(|feedback| feedback.confirmation.clone())
        .filter(|confirmation| !confirmation.is_empty())
        .unwrap_or_else(|| String::from("You'll see fewer posts like this"));
    store::hide(post_id, cx);
    events::emit(cx, ServiceEvent::PostHidden(post_id.to_owned()));
    match feedback.filter(|feedback| feedback.has_undo_action) {
        Some(feedback) => {
            let action = feedback.clone();
            let id = post_id.to_owned();
            crate::shell::toast::show_action(cx, &message, "Undo", move |cx| {
                undo_not_interested(&action, &id, cx);
            });
        }
        None => crate::shell::toast::show_message(cx, &message),
    }
    cx.refresh_windows();
}

/// Undoes "Not interested": brings the row back and repeats the write with
/// `undo=true`, which is what x-web's toast button does.
fn undo_not_interested(feedback: &crate::data::PostFeedback, post_id: &str, cx: &mut App) {
    store::unhide(post_id, cx);
    events::emit(cx, ServiceEvent::PostUnhidden(post_id.to_owned()));
    cx.refresh_windows();
    if use_fixtures(cx) {
        return;
    }
    let Some(api) = client(cx) else {
        return;
    };
    let action = feedback.clone();
    let id = post_id.to_owned();
    send_feedback(&api, &action, true, cx, move |cx| {
        events::emit(cx, ServiceEvent::PostUnhidden(id.clone()));
    });
}

/// Posts the answer to a search page's relevance question.
///
/// The question names the endpoint (`/2/timeline/feedback.json` with
/// `SearchRelevant` or `SearchNotRelevant`), and the body is the feedback
/// pair every timeline action sends. Offline, or without a session, the
/// confirmation is shown and nothing is sent, so the row still goes away.
pub fn search_feedback(url: &str, feedback_type: &str, confirmation: &str, cx: &mut App) {
    if use_fixtures(cx) {
        crate::shell::toast::show_message(cx, confirmation);
        return;
    }
    let Some(api) = client(cx) else {
        crate::shell::toast::show_message(cx, confirmation);
        return;
    };
    let url = url.to_owned();
    let kind = feedback_type.to_owned();
    let message = confirmation.to_owned();
    cx.spawn(async move |cx| {
        let sent = kind.clone();
        let result = cx
            .background_spawn(async move {
                call_blocking(&api, |api| api.post_feedback(&url, &kind, None, false))
            })
            .await;
        let accepted = result.is_ok();
        match result {
            Ok(()) => log::info!("search relevance {sent} sent"),
            Err(error) => log::warn!("search relevance {sent} failed: {error:#}"),
        }
        cx.update(move |cx| {
            let said = if accepted {
                message
            } else {
                String::from("Couldn't send your search feedback")
            };
            crate::shell::toast::show_message(cx, &said);
        });
    })
    .detach();
}

/// Deletes one of the viewer's posts and reports it as a `Delete` mutation.
///
/// The store tombstones the id only once X accepts the delete, and the feed
/// observer drops the row everywhere it was drawn; a refusal leaves every
/// copy of the post in place and says so in a log line.
pub fn delete_post(post_id: &str, cx: &mut App) {
    let id = post_id.to_owned();
    let target = id.clone();
    dispatch(
        MutationAction::Delete,
        Some(id),
        None,
        cx,
        move |api: &XClient| api.delete_post(&target),
    );
}

/// Pins a post to the viewer's profile, or unpins it.
///
/// X answers with an empty body, so the store records the direction on success
/// and every row's menu flips through `render`.
pub fn set_pinned(post_id: &str, on: bool, cx: &mut App) {
    if use_fixtures(cx) {
        store::set_pinned(post_id, on, cx);
        cx.refresh_windows();
        return;
    }
    let Some(api) = client(cx) else {
        crate::shell::toast::show_message(cx, "Pin needs a signed-in account");
        return;
    };
    let id = post_id.to_owned();
    cx.spawn(async move |cx| {
        let target = id.clone();
        let result = cx
            .background_spawn(async move { call_blocking(&api, |api| api.set_pinned(&target, on)) })
            .await;
        cx.update(|cx| match result {
            Ok(()) => {
                store::set_pinned(&id, on, cx);
                cx.refresh_windows();
            }
            Err(error) => {
                log::warn!("pin on {id} failed: {error:#}");
                // X does not serve the unpin call yet; drop the local override
                // and re-read the profile so the Pinned label is whatever X
                // actually has, not the failed attempt.
                store::clear_pinned(&id, cx);
                super::refresh_viewer(cx);
                cx.refresh_windows();
                crate::shell::toast::show_message(
                    cx,
                    if on {
                        "Couldn't pin the post"
                    } else {
                        "X won't unpin posts from this app yet. Your post stays pinned."
                    },
                );
            }
        });
    })
    .detach();
}

/// Changes who can reply to one of the viewer's posts.
///
/// x-web confirms with a toast and leaves the post's sheet closed; a refusal
/// keeps the old audience and says so.
pub fn set_reply_audience(post_id: &str, audience: ReplyAudience, cx: &mut App) {
    if use_fixtures(cx) {
        log::info!("reply audience {audience:?} applied to {post_id} in fixture mode");
        crate::shell::toast::show_message(cx, "Your post was updated");
        return;
    }
    let Some(api) = client(cx) else {
        crate::shell::toast::show_message(cx, "Changing who can reply needs a signed-in account");
        return;
    };
    let id = post_id.to_owned();
    cx.spawn(async move |cx| {
        let target = id.clone();
        let result = cx
            .background_spawn(async move {
                call_blocking(&api, |api| api.set_reply_audience(&target, audience))
            })
            .await;
        cx.update(|cx| match result {
            Ok(()) => {
                log::info!("reply audience {audience:?} applied to {id}");
                crate::shell::toast::show_message(cx, "Your post was updated");
                cx.refresh_windows();
            }
            Err(error) => {
                log::warn!("reply audience on {id} failed: {error:#}");
                crate::shell::toast::show_message(cx, "Couldn't change who can reply");
            }
        });
    })
    .detach();
}

/// How long the fixture save holds each step, so the sheet's progress line is
/// visible in a fixture run (a live step takes as long as its request).
const FIXTURE_STAGE_PAUSE: std::time::Duration = std::time::Duration::from_millis(350);

/// The steps a save runs, in order: each picked picture, then the banner
/// removal, then the text fields.
fn save_steps(avatar: bool, banner: bool, remove_banner: bool) -> Vec<SaveStage> {
    let mut steps = Vec::new();
    if avatar {
        steps.push(SaveStage::Avatar);
    }
    if banner {
        steps.push(SaveStage::Banner);
    }
    if remove_banner {
        steps.push(SaveStage::BannerRemoval);
    }
    steps.push(SaveStage::Text);
    steps
}

/// Saves the Edit profile sheet: the picked avatar and banner pictures first
/// (each through the chunked upload and its publish), then the banner removal,
/// then the four text fields.
///
/// The sheet shows [`SaveStage`] events while this runs; a failure leaves the
/// account and the sheet as they were and reports `ProfileOutcome::Failed`.
pub fn save_profile(
    update: ProfileUpdate,
    avatar: Option<Vec<u8>>,
    banner: Option<Vec<u8>>,
    remove_banner: bool,
    cx: &mut App,
) {
    let steps = save_steps(avatar.is_some(), banner.is_some(), remove_banner);
    if use_fixtures(cx) {
        save_profile_fixtures(steps, avatar, banner, update, cx);
        return;
    }
    let Some(api) = client(cx) else {
        emit_profile(cx, ProfileOutcome::Failed("not signed in".to_owned()));
        return;
    };
    cx.spawn(async move |cx| {
        let (saved, failure) = run_profile_steps(cx, &api, steps, avatar, banner, &update).await;
        let expired = failure.as_ref().is_some_and(is_auth_failure);
        cx.update(|cx| {
            // A late failure still carries whatever step did land (the avatar
            // can be stored before the text fields fail), so the profile
            // redraws with the stored picture and the sheet reports the error.
            if let Some(user) = saved {
                super::apply_auth(cx, AuthState::LoggedIn(Some(user)));
            }
            if expired {
                expire_session(cx);
            }
            match failure {
                Some(err) => emit_profile(cx, ProfileOutcome::Failed(err.to_string())),
                None => emit_profile(cx, ProfileOutcome::Saved),
            }
        });
    })
    .detach();
}

/// The fixture save: pace the same steps so the sheet's progress line runs,
/// and log what each picture would have sent. Nothing leaves the process; the
/// text fields land locally through [`update_profile`], which reports the
/// finished outcome.
fn save_profile_fixtures(
    steps: Vec<SaveStage>,
    avatar: Option<Vec<u8>>,
    banner: Option<Vec<u8>>,
    update: ProfileUpdate,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        for stage in steps {
            cx.update(|cx| emit_progress(cx, stage));
            if let Some(bytes) = match stage {
                SaveStage::Avatar => avatar.as_deref(),
                SaveStage::Banner => banner.as_deref(),
                SaveStage::BannerRemoval | SaveStage::Text => None,
            } {
                let plan = crate::api::upload::plan_image_upload(
                    bytes.len(),
                    crate::api::upload::PROFILE_IMAGE_MEDIA_TYPE,
                );
                log::info!(
                    "profile photo set offline: {} bytes of {}, INIT + {} APPEND + FINALIZE + publish, not sent",
                    bytes.len(),
                    crate::api::upload::PROFILE_IMAGE_MEDIA_TYPE,
                    plan.appends.len(),
                );
            }
            cx.background_executor().timer(FIXTURE_STAGE_PAUSE).await;
        }
        cx.update(|cx| update_profile(update, cx));
    })
    .detach();
}

/// Runs the live steps in order, returning the last account X answered with
/// and the first failure.
async fn run_profile_steps(
    cx: &mut gpui::AsyncApp,
    api: &Arc<XClient>,
    steps: Vec<SaveStage>,
    avatar: Option<Vec<u8>>,
    banner: Option<Vec<u8>>,
    update: &ProfileUpdate,
) -> (Option<User>, Option<anyhow::Error>) {
    let mut saved = None;
    for stage in steps {
        cx.update(|cx| emit_progress(cx, stage));
        let result = match stage {
            SaveStage::Avatar => match avatar.clone() {
                Some(bytes) => upload_photo(cx, Arc::clone(api), bytes, false).await,
                None => continue,
            },
            SaveStage::Banner => match banner.clone() {
                Some(bytes) => upload_photo(cx, Arc::clone(api), bytes, true).await,
                None => continue,
            },
            SaveStage::BannerRemoval => {
                let api = Arc::clone(api);
                cx.background_spawn(
                    async move { call_blocking(&api, XClient::remove_profile_banner) },
                )
                .await
            }
            SaveStage::Text => {
                let update = update.clone();
                let api = Arc::clone(api);
                cx.background_spawn(async move {
                    call_blocking(&api, |api| api.update_profile(&update))
                })
                .await
            }
        };
        match result {
            Ok(user) => saved = Some(user),
            Err(err) => return (saved, Some(err)),
        }
    }
    (saved, None)
}

/// Uploads one picture and publishes it as the avatar or banner.
///
/// The STATUS polls wait on the app's timer, not on a parked thread, so a
/// picture X is still processing never blocks a worker.
async fn upload_photo(
    cx: &mut gpui::AsyncApp,
    api: Arc<XClient>,
    bytes: Vec<u8>,
    banner: bool,
) -> anyhow::Result<User> {
    let started = {
        let api = Arc::clone(&api);
        cx.background_spawn(async move {
            call_blocking(&api, |api| api.start_profile_photo_upload(&bytes))
        })
        .await?
    };
    let mut status = started.status;
    let mut polls = 0;
    while let crate::api::upload::MediaStatus::Pending { after_secs } = status {
        if polls >= crate::api::upload::MAX_STATUS_POLLS {
            anyhow::bail!(
                "media {} was still processing after {} polls",
                started.media_id,
                crate::api::upload::MAX_STATUS_POLLS
            );
        }
        let wait = std::time::Duration::from_secs(after_secs.clamp(1, 5));
        cx.background_executor().timer(wait).await;
        let api = Arc::clone(&api);
        let media_id = started.media_id.clone();
        status = cx
            .background_spawn(async move {
                call_blocking(&api, |api| api.poll_profile_photo(&media_id))
            })
            .await?;
        polls = polls.saturating_add(1);
    }
    if let crate::api::upload::MediaStatus::Failed(message) = status {
        anyhow::bail!("media {} failed: {message}", started.media_id);
    }
    let api = Arc::clone(&api);
    let media_id = started.media_id;
    cx.background_spawn(async move {
        call_blocking(&api, |api| api.publish_profile_photo(&media_id, banner))
    })
    .await
}

/// Saves the Edit profile modal's fields and republishes the updated account.
///
/// X answers with the account itself, which replaces the viewer profile in the
/// auth state; every page that reads the profile from there redraws. A failure
/// keeps the previous profile and is reported as `ServiceEvent::Profile`.
pub fn update_profile(update: ProfileUpdate, cx: &mut App) {
    if use_fixtures(cx) {
        let mut user = super::viewer(cx).unwrap_or_else(fixtures::me);
        apply_update(&mut user, &update);
        super::apply_auth(cx, AuthState::LoggedIn(Some(user)));
        events::emit(
            cx,
            ServiceEvent::Profile {
                outcome: ProfileOutcome::Saved,
            },
        );
        return;
    }
    let Some(api) = client(cx) else {
        emit_profile(cx, ProfileOutcome::Failed("not signed in".to_owned()));
        return;
    };
    cx.spawn(async move |cx| {
        let saved = update.clone();
        let result = cx
            .background_spawn(async move { call_blocking(&api, |api| api.update_profile(&saved)) })
            .await;
        let expired = result.as_ref().err().is_some_and(is_auth_failure);
        let outcome = match result {
            Ok(user) => {
                cx.update(|cx| super::apply_auth(cx, AuthState::LoggedIn(Some(user))));
                ProfileOutcome::Saved
            }
            Err(err) => ProfileOutcome::Failed(err.to_string()),
        };
        cx.update(|cx| {
            if expired {
                expire_session(cx);
            }
            emit_profile(cx, outcome);
        });
    })
    .detach();
}

/// Copies the modal's fields onto a profile, with empty values clearing the
/// optional ones.
fn apply_update(user: &mut User, update: &ProfileUpdate) {
    update.name.trim().clone_into(&mut user.name);
    user.bio = optional(update.description.trim());
    user.location = optional(update.location.trim());
    user.url = optional(update.url.trim());
    user.url_display = user.url.clone();
}

/// An optional profile field: an empty box clears it.
fn optional(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_owned())
}

/// Reports one step of a running profile save.
fn emit_progress(cx: &mut App, stage: SaveStage) {
    events::emit(cx, ServiceEvent::ProfileProgress { stage });
}

/// Reports a finished profile save.
fn emit_profile(cx: &mut App, outcome: ProfileOutcome) {
    if let ProfileOutcome::Failed(reason) = &outcome {
        log::warn!("profile update failed: {reason}");
    }
    events::emit(cx, ServiceEvent::Profile { outcome });
}

/// Casts a poll vote: the choice shows at once, and a refused send reverts it
/// with a toast.
pub fn vote_poll(cx: &mut App, post_id: &str, poll: &crate::data::models::Poll, choice: usize) {
    if !poll.can_vote() || !store::vote(cx, post_id, choice) {
        return;
    }
    if use_fixtures(cx) {
        log::debug!("poll vote on {post_id} applied in fixture mode");
        return;
    }
    let Some(api) = client(cx) else {
        store::revert_vote(cx, post_id);
        crate::shell::toast::show_message(cx, "Your vote wasn't sent. Try again.");
        return;
    };
    let id = post_id.to_owned();
    let card_uri = poll.card_uri.clone();
    let card_name = poll.card_name.clone();
    let vote_path = poll.vote_path.clone();
    let tweet_id = post_id.to_owned();
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move {
                call_blocking(&api, |api| {
                    api.vote_poll(&card_uri, &tweet_id, &card_name, choice, &vote_path)
                        .map(|_| ())
                })
            })
            .await;
        if result.is_err() {
            cx.update(|cx| {
                store::revert_vote(cx, &id);
                crate::shell::toast::show_message(cx, "Your vote wasn't sent. Try again.");
            });
        }
    })
    .detach();
}

/// Runs one optimistic mutation: fixtures answer locally, otherwise X is called off-thread.
///
/// `on` is the state being dispatched; the store records it (and its count
/// change) before the request leaves, so every view shows the toggle at once.
fn dispatch<F>(
    action: MutationAction,
    post_id: Option<String>,
    on: Option<bool>,
    cx: &mut App,
    call: F,
) where
    F: FnOnce(&XClient) -> anyhow::Result<()> + Send + 'static,
{
    if let (Some(id), Some(on)) = (post_id.as_deref(), on) {
        store::optimistic(cx, id, action, on);
    }
    if use_fixtures(cx) {
        log::debug!(
            "{} on {} applied in fixture mode",
            action.as_str(),
            post_id.as_deref().unwrap_or("-")
        );
        emit_outcome(cx, action, post_id, MutationOutcome::Applied);
        return;
    }
    let Some(api) = client(cx) else {
        emit_outcome(
            cx,
            action,
            post_id,
            MutationOutcome::Failed("not signed in".to_owned()),
        );
        return;
    };
    let request_client = Arc::clone(&api);
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move { call_blocking(&api, call) })
            .await;
        let expired = result.as_ref().err().is_some_and(is_auth_failure);
        let outcome = match result {
            Ok(()) => MutationOutcome::Applied,
            Err(err) => MutationOutcome::Failed(err.to_string()),
        };
        cx.update(|cx| {
            if !super::is_current_client(cx, &request_client) {
                return;
            }
            if expired {
                expire_session(cx);
            }
            emit_outcome(cx, action, post_id, outcome);
        });
    })
    .detach();
}

/// The sentence x-web shows after a bookmark toggle.
fn bookmark_toast(saved: bool) -> &'static str {
    if saved {
        "Added to your Bookmarks"
    } else {
        "Removed from your Bookmarks"
    }
}

fn emit_outcome(
    cx: &mut App,
    action: MutationAction,
    post_id: Option<String>,
    outcome: MutationOutcome,
) {
    if let MutationOutcome::Failed(reason) = &outcome {
        log::warn!(
            "{} on {} failed: {reason}",
            action.as_str(),
            post_id.as_deref().unwrap_or("-")
        );
    }
    // x-web confirms a bookmark toggle with its own sentence (the served i18n:
    // "Added to your Bookmarks" / "Removed from your Bookmarks").
    if action == MutationAction::Bookmark
        && matches!(outcome, MutationOutcome::Applied)
        && let Some(saved) = post_id.as_deref().and_then(|id| store::bookmarked(id, cx))
    {
        crate::shell::toast::show_message(cx, bookmark_toast(saved));
    }
    if action == MutationAction::Delete
        && matches!(outcome, MutationOutcome::Applied)
        && let Some(id) = post_id.as_deref()
    {
        store::tombstone(id, cx);
    }
    store::settle(cx, action, post_id.as_deref(), &outcome);
    events::emit(
        cx,
        ServiceEvent::Mutation {
            action,
            post_id,
            outcome,
        },
    );
}

/// What a refused post says: x-web keeps its composer open with the reason,
/// while xrs has already closed the sheet, so the refusal is a toast.
fn create_failure(editing: bool) -> &'static str {
    if editing {
        "X wouldn't accept the edit"
    } else {
        "Couldn't post. Try again."
    }
}

/// A local post for fixture mode; its id is unique for the session, the timestamp is left
/// empty because nothing fabricated should claim a real time.
fn draft_post(text: &str, reply_to: Option<&str>) -> Post {
    Post {
        id: format!("draft-{}", DRAFT_IDS.fetch_add(1, Ordering::Relaxed)),
        author: fixtures::me(),
        text: text.to_owned(),
        replying_to: reply_to.map(str::to_owned),
        ..Post::default()
    }
}

#[cfg(test)]
mod tests {
    use super::{apply_update, draft_post, save_steps};
    use crate::api::ProfileUpdate;
    use crate::data::User;
    use crate::service::SaveStage;

    fn ada() -> User {
        User {
            name: String::from("Ada"),
            bio: Some(String::from("old bio")),
            location: Some(String::from("London")),
            url: Some(String::from("https://old.example")),
            url_display: Some(String::from("old.example")),
            ..User::default()
        }
    }

    #[test]
    fn a_profile_update_replaces_every_field_and_trims_whitespace() {
        let mut user = ada();
        apply_update(
            &mut user,
            &ProfileUpdate {
                name: String::from("  Ada Lovelace  "),
                description: String::from(" Builds engines. "),
                location: String::from(" Paris "),
                url: String::from("https://example.com"),
                ..ProfileUpdate::default()
            },
        );
        assert_eq!(user.name, "Ada Lovelace");
        assert_eq!(user.bio.as_deref(), Some("Builds engines."));
        assert_eq!(user.location.as_deref(), Some("Paris"));
        assert_eq!(user.url.as_deref(), Some("https://example.com"));
        assert_eq!(user.url_display.as_deref(), Some("https://example.com"));
    }

    #[test]
    fn an_empty_bio_location_or_website_clears_the_profile_field() {
        let mut user = ada();
        apply_update(
            &mut user,
            &ProfileUpdate {
                name: String::from("Ada"),
                description: String::new(),
                location: String::new(),
                url: String::new(),
                ..ProfileUpdate::default()
            },
        );
        assert_eq!(user.bio, None);
        assert_eq!(user.location, None);
        assert_eq!(user.url, None);
        assert_eq!(user.url_display, None);
    }

    #[test]
    fn drafts_get_unique_ids_and_keep_the_reply_target() {
        let first = draft_post("hello", None);
        let second = draft_post("hello again", Some("42"));
        assert_ne!(first.id, second.id);
        assert_eq!(first.text, "hello");
        assert!(first.replying_to.is_none());
        assert_eq!(second.replying_to.as_deref(), Some("42"));
        assert_eq!(
            first.author.screen_name,
            crate::data::fixtures::me().screen_name
        );
    }

    #[test]
    fn a_save_uploads_the_pictures_before_the_text() {
        assert_eq!(save_steps(false, false, false), [SaveStage::Text]);
        assert_eq!(
            save_steps(true, false, false),
            [SaveStage::Avatar, SaveStage::Text]
        );
        assert_eq!(
            save_steps(false, true, false),
            [SaveStage::Banner, SaveStage::Text]
        );
        assert_eq!(
            save_steps(true, true, true),
            [
                SaveStage::Avatar,
                SaveStage::Banner,
                SaveStage::BannerRemoval,
                SaveStage::Text
            ]
        );
    }

    #[test]
    fn a_bookmark_toggle_confirms_with_x_webs_sentences() {
        // The bundle's pair: "Added to your Bookmarks" and "Removed from your
        // Bookmarks".
        assert_eq!(super::bookmark_toast(true), "Added to your Bookmarks");
        assert_eq!(super::bookmark_toast(false), "Removed from your Bookmarks");
    }
}
