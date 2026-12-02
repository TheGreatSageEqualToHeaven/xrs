//! X account draft transport and safe reopening of unsent posts.

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use super::XClient;
use crate::data::ComposeDraft;

/// The part of x-web's draft editor body the native composer can express.
#[derive(Clone, Copy, Default)]
pub(crate) struct DraftContent<'a> {
    pub text: &'a str,
    pub reply_to: Option<&'a str>,
    pub quote_url: Option<&'a str>,
    pub media_ids: &'a [String],
}

/// One operation on account drafts, separate from published post editing.
#[derive(Clone, Copy)]
pub(crate) enum DraftOperation<'a> {
    Create(DraftContent<'a>),
    Fetch,
    Edit {
        id: &'a str,
        draft: DraftContent<'a>,
    },
    Delete(&'a [String]),
}

/// What the draft endpoint returned.
#[derive(Debug, PartialEq)]
pub(crate) enum DraftReply {
    Saved(String),
    Rows(Vec<Value>),
    Deleted,
}

struct Request {
    name: &'static str,
    variables: Value,
    is_read: bool,
}

impl Request {
    /// x-web does not send a features object or field toggles: these four
    /// descriptors have empty lists for both.
    fn body(&self, qid: &str) -> Value {
        json!({"variables": self.variables, "queryId": qid})
    }

    fn path(&self, qid: &str) -> String {
        format!("https://x.com/i/api/graphql/{qid}/{}", self.name)
    }

    fn params(&self) -> [(&'static str, String); 1] {
        [("variables", self.variables.to_string())]
    }
}

impl DraftOperation<'_> {
    fn request(self) -> Request {
        let (name, variables) = match self {
            Self::Create(draft) => (
                "CreateDraftTweet",
                json!({"post_tweet_request": post_request(draft)}),
            ),
            Self::Fetch => ("FetchDraftTweets", json!({"ascending": false})),
            Self::Edit { id, draft } => (
                "EditDraftTweet",
                json!({"draft_tweet_id": id, "post_tweet_request": post_request(draft)}),
            ),
            Self::Delete(ids) => ("DeleteDraftTweets", json!({"draft_tweet_ids": ids})),
        };
        Request {
            name,
            variables,
            is_read: matches!(self, Self::Fetch),
        }
    }

    fn reply(self, answer: &Value) -> Result<DraftReply> {
        match self {
            Self::Create(_) => answer
                .pointer("/data/tweet/rest_id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
                .map(|id| DraftReply::Saved(id.to_owned()))
                .ok_or_else(|| anyhow!("draft creation answer carried no id")),
            Self::Fetch => answer
                .pointer("/data/viewer/draft_list/response_data")
                .and_then(Value::as_array)
                .map(|rows| DraftReply::Rows(rows.clone()))
                .ok_or_else(|| anyhow!("draft list answer carried no rows")),
            Self::Edit { id, .. } => Ok(DraftReply::Saved(id.to_owned())),
            Self::Delete(_) => Ok(DraftReply::Deleted),
        }
    }
}

/// x-web builds a legacy post request after uploading media. Drafts omit
/// poll, place and published-post editing fields. The native composer is
/// single-post, so both the excluded reply users and thread arrays are empty.
fn post_request(draft: DraftContent<'_>) -> Value {
    let mut request = json!({
        "status": draft.text,
        "auto_populate_reply_metadata": draft.reply_to.is_some(),
        "exclude_reply_user_ids": [],
        "media_ids": draft.media_ids,
        "thread_tweets": []
    });
    if let Some(id) = draft.reply_to {
        request["in_reply_to_status_id"] = json!(id);
    }
    if let Some(url) = draft.quote_url {
        request["attachment_url"] = json!(url);
    }
    request
}

/// One account draft shown in the Unsent posts list.
pub(crate) struct AccountDraft {
    pub id: String,
    pub draft: ComposeDraft,
    pub editable: bool,
}

impl AccountDraft {
    fn parse(row: &Value) -> Option<Self> {
        let id = row["rest_id"]
            .as_str()
            .filter(|id| !id.is_empty())?
            .to_owned();
        let request = super::parse::unsent_post_request(row);
        let text = request
            .as_ref()
            .and_then(|r| r["status"].as_str())
            .unwrap_or_default();
        let editable = request.as_ref().is_some_and(is_editable);
        let mut draft = ComposeDraft::new(text);
        if let Some(request) = request {
            draft.reply_to = request["in_reply_to_status_id"].as_str().map(str::to_owned);
            draft.quote_url = request["attachment_url"].as_str().map(str::to_owned);
        }
        Some(Self {
            id,
            draft,
            editable,
        })
    }
}

fn is_editable(request: &Value) -> bool {
    request.as_object().is_some_and(|fields| {
        fields.iter().all(|(key, value)| match key.as_str() {
            "status" | "in_reply_to_status_id" | "attachment_url" => value.is_string(),
            "auto_populate_reply_metadata" => value.is_boolean(),
            "media_ids" | "thread_tweets" | "exclude_reply_user_ids" => {
                value.as_array().is_some_and(Vec::is_empty)
            }
            _ => value.is_null(),
        })
    })
}

impl XClient {
    /// Loads the signed-in account's saved drafts, newest first.
    pub(crate) fn fetch_drafts(&self) -> Result<Vec<AccountDraft>> {
        let DraftReply::Rows(rows) = self.sync_draft(DraftOperation::Fetch)? else {
            return Err(anyhow!("expected a draft list"));
        };
        Ok(rows.iter().filter_map(AccountDraft::parse).collect())
    }

    /// Saves an unsent post, updating the same ID when reopened from X.
    pub(crate) fn save_draft(&self, id: Option<&str>, draft: &ComposeDraft) -> Result<String> {
        let content = DraftContent {
            text: &draft.text,
            reply_to: draft.reply_to.as_deref(),
            quote_url: draft.quote_url.as_deref(),
            media_ids: &draft.media_ids,
        };
        let operation = id.map_or(DraftOperation::Create(content), |id| DraftOperation::Edit {
            id,
            draft: content,
        });
        let DraftReply::Saved(id) = self.sync_draft(operation)? else {
            return Err(anyhow!("expected a saved draft ID"));
        };
        Ok(id)
    }

    /// Deletes just the named account draft.
    pub(crate) fn delete_draft(&self, id: String) -> Result<()> {
        self.sync_draft(DraftOperation::Delete(&[id])).map(|_| ())
    }

    /// Executes one web draft operation.
    pub(crate) fn sync_draft(&self, operation: DraftOperation<'_>) -> Result<DraftReply> {
        let request = operation.request();
        let qid = self.query_id(request.name)?;
        let url = request.path(&qid);
        let answer = if request.is_read {
            self.authenticated_get(request.name, &url, &request.params())?
        } else {
            self.authenticated_post(request.name, &url, &request.body(&qid))?
        };
        operation.reply(&answer)
    }
}

#[cfg(test)]
mod tests {
    use super::{DraftContent, DraftOperation, DraftReply};
    use crate::api::QIDS;
    use serde_json::{Value, json};

    #[test]
    fn draft_list_keeps_ids_and_protects_rich_content_from_overwrite() {
        let plain =
            super::AccountDraft::parse(&json!({"rest_id": "81", "legacy": {"full_text": "test"}}))
                .unwrap();
        assert_eq!(plain.id, "81");
        assert_eq!(plain.draft.text, "test");
        assert!(plain.editable);
        let rich = super::AccountDraft::parse(&json!({
            "rest_id": "82", "post_tweet_request": {"status": "photo", "media_ids": ["50"]},
        }))
        .unwrap();
        assert!(!rich.editable);
        assert_eq!(rich.draft.text, "photo");
        assert!(super::AccountDraft::parse(&json!({"legacy": {"full_text": "No ID"}})).is_none());
    }

    fn bundle_examples() -> Value {
        serde_json::from_str(include_str!("../../tests/fixtures/draft_operations.json"))
            .expect("saved compose chunk contract")
    }

    #[test]
    fn all_four_requests_match_the_saved_bundle_contract() {
        let media_ids = [String::from("101"), String::from("102")];
        let ids = [String::from("draft-1"), String::from("draft-2")];
        let draft = DraftContent {
            text: "Sample reply",
            reply_to: Some("42"),
            quote_url: Some("https://x.com/example/status/7"),
            media_ids: &media_ids,
        };
        let operations = [
            DraftOperation::Create(draft),
            DraftOperation::Fetch,
            DraftOperation::Edit {
                id: "draft-1",
                draft,
            },
            DraftOperation::Delete(&ids),
        ];
        let examples = bundle_examples();
        for operation in operations {
            let request = operation.request();
            let example = &examples[request.name];
            let qid = example["id"].as_str().expect("bundle query id");
            assert!(QIDS.contains(&(request.name, qid)));
            assert!(
                request
                    .path(qid)
                    .ends_with(&format!("/{qid}/{}", request.name))
            );
            if request.is_read {
                assert_eq!(example["method"], "GET");
                let [(key, value)] = request.params();
                assert_eq!(key, "variables");
                assert_eq!(
                    serde_json::from_str::<Value>(&value).unwrap(),
                    example["variables"]
                );
            } else {
                assert_eq!(example["method"], "POST");
                assert_eq!(request.body(qid), example["body"]);
            }
        }
    }

    #[test]
    fn a_plain_draft_leaves_out_quote_and_reply_ids() {
        let request = DraftOperation::Create(DraftContent {
            text: "Sample post",
            ..DraftContent::default()
        })
        .request();
        assert_eq!(
            request.variables,
            json!({
                "post_tweet_request": {
                    "status": "Sample post",
                    "auto_populate_reply_metadata": false,
                    "exclude_reply_user_ids": [],
                    "media_ids": [],
                    "thread_tweets": []
                }
            })
        );
    }

    #[test]
    fn create_fetch_edit_and_delete_use_the_webs_result_paths() {
        let create = DraftOperation::Create(DraftContent::default());
        let answer = json!({"data": {"tweet": {"rest_id": "draft-1"}}});
        assert_eq!(
            create.reply(&answer).unwrap(),
            DraftReply::Saved("draft-1".to_owned())
        );
        assert!(create.reply(&json!({"data": {"tweet": {}}})).is_err());

        let row = json!({"rest_id": "draft-1", "legacy": {"full_text": "Sample post"}});
        let list = json!({"data": {"viewer": {"draft_list": {"response_data": [row.clone()]}}}});
        assert_eq!(
            DraftOperation::Fetch.reply(&list).unwrap(),
            DraftReply::Rows(vec![row])
        );
        assert!(DraftOperation::Fetch.reply(&json!({"data": {}})).is_err());

        let edited = DraftOperation::Edit {
            id: "draft-1",
            draft: DraftContent::default(),
        };
        let success = json!({"data": {}});
        assert_eq!(
            edited.reply(&success).unwrap(),
            DraftReply::Saved("draft-1".to_owned())
        );
        assert_eq!(
            DraftOperation::Delete(&[]).reply(&success).unwrap(),
            DraftReply::Deleted
        );
    }
}
