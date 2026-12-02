//! x-web's "Is this post relevant to your search?" answer.
//!
//! A Top search page carries the question as its own entry
//! (`relevanceprompt-0`, a `TimelinePrompt`): the question, the two chip
//! labels and one `/2/timeline/feedback.json` endpoint per answer. Answering
//! posts to that endpoint the way every timeline feedback does
//! (`postCustomEndpoint`: `feedback_type` and `undo=false`, signed over the
//! path), which is what `XClient::post_feedback` sends.

use std::rc::Rc;

use gpui::{App, Window};

use crate::data::RelevancePrompt;

/// The answer a relevance chip records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relevance {
    No,
    Yes,
}

impl Relevance {
    /// x-web's feedback type for this answer (the bundle's enum:
    /// `SearchNotRelevant` / `SearchRelevant`).
    pub fn feedback_type(self) -> &'static str {
        match self {
            Self::No => "SearchNotRelevant",
            Self::Yes => "SearchRelevant",
        }
    }

    /// The endpoint the question names for this answer.
    pub fn endpoint(self, question: &RelevancePrompt) -> &str {
        match self {
            Self::No => &question.no_endpoint,
            Self::Yes => &question.yes_endpoint,
        }
    }
}

/// What the page does with an answer: sends it, then drops the row.
pub type AnswerHandler = Rc<dyn Fn(&RelevancePrompt, Relevance, &mut Window, &mut App)>;

/// Whether the question still belongs on the page: x-web removes it once
/// answered, and a new query starts with a fresh one.
pub fn shows_bar(answered: Option<&str>, query: &str) -> bool {
    answered != Some(query.trim())
}

#[cfg(test)]
mod tests {
    use super::{Relevance, shows_bar};
    use crate::data::fixtures::relevance_prompt;

    #[test]
    fn the_answers_use_x_webs_feedback_types() {
        assert_eq!(Relevance::No.feedback_type(), "SearchNotRelevant");
        assert_eq!(Relevance::Yes.feedback_type(), "SearchRelevant");
    }

    #[test]
    fn each_answer_posts_to_its_own_endpoint() {
        let question = relevance_prompt();
        let no = Relevance::No.endpoint(&question);
        let yes = Relevance::Yes.endpoint(&question);
        // The endpoint names the same feedback type the body carries, and the
        // action metadata rides in its query string.
        assert!(no.ends_with("feedback_type=SearchNotRelevant&action_metadata=TEST"));
        assert!(yes.ends_with("feedback_type=SearchRelevant&action_metadata=TEST"));
    }

    #[test]
    fn the_bar_hides_for_the_answered_query_only() {
        assert!(shows_bar(None, "rust"));
        assert!(!shows_bar(Some("rust"), "rust"));
        assert!(shows_bar(Some("rust"), "gpui"));
        // The query is trimmed before it is remembered.
        assert!(!shows_bar(Some("rust"), " rust "));
    }
}
