//! Posting reviews and conversation comments, over REST.

use async_trait::async_trait;
use revu_kernel::{DiffSide, PullRequestRef};
use serde::Serialize;
use serde::de::IgnoredAny;

use super::{GithubReviews, path, to_post_error};
use crate::domain::{CommentText, PostError, ReviewSubmission, Verdict};
use crate::port::outbound::ReviewGateway;

#[async_trait]
impl ReviewGateway for GithubReviews {
    async fn submit(&self, review: &ReviewSubmission) -> Result<(), PostError> {
        let path = path(review.pull_request(), "pulls", "reviews");
        self.client
            .post::<_, IgnoredAny>(&path, &ReviewRequest::from(review))
            .await
            .map(drop)
            .map_err(to_post_error)
    }

    async fn comment(
        &self,
        pull_request: &PullRequestRef,
        body: &CommentText,
    ) -> Result<(), PostError> {
        let path = path(pull_request, "issues", "comments");
        let request = CommentRequest {
            body: body.as_str(),
        };
        self.client
            .post::<_, IgnoredAny>(&path, &request)
            .await
            .map(drop)
            .map_err(to_post_error)
    }

    async fn reply(
        &self,
        pull_request: &PullRequestRef,
        thread: u64,
        body: &CommentText,
    ) -> Result<(), PostError> {
        let path = path(pull_request, "pulls", &reply_list(thread));
        let request = CommentRequest {
            body: body.as_str(),
        };
        self.client
            .post::<_, IgnoredAny>(&path, &request)
            .await
            .map(drop)
            .map_err(to_post_error)
    }
}

/// `comments/{id}/replies`, under `/pulls/{n}/`: `POST …/pulls/{n}/comments/
/// {id}/replies`. The id is an integer, so nothing comes from free text.
fn reply_list(thread: u64) -> String {
    format!("comments/{thread}/replies")
}

/// `POST /repos/{o}/{r}/pulls/{n}/reviews`: the whole review in one
/// request, so GitHub takes all of it or none.
#[derive(Debug, Serialize)]
struct ReviewRequest<'a> {
    commit_id: &'a str,
    /// Always sent: without it GitHub would leave the review pending, unseen
    /// by anyone, instead of submitting it.
    event: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<&'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    comments: Vec<InlineComment<'a>>,
}

#[derive(Debug, Serialize)]
struct InlineComment<'a> {
    path: &'a str,
    line: u32,
    side: &'static str,
    body: &'a str,
}

impl<'a> From<&'a ReviewSubmission> for ReviewRequest<'a> {
    fn from(review: &'a ReviewSubmission) -> Self {
        Self {
            commit_id: review.commit().as_str(),
            event: match review.verdict() {
                Verdict::Approve => "APPROVE",
                Verdict::RequestChanges => "REQUEST_CHANGES",
                Verdict::Comment => "COMMENT",
            },
            body: review.body().map(CommentText::as_str),
            comments: review
                .comments()
                .iter()
                .map(|(anchor, body)| InlineComment {
                    path: &anchor.path,
                    line: anchor.line,
                    side: match anchor.side {
                        DiffSide::Left => "LEFT",
                        DiffSide::Right => "RIGHT",
                    },
                    body: body.as_str(),
                })
                .collect(),
        }
    }
}

/// `POST /repos/{o}/{r}/issues/{n}/comments`, and the body of a reply.
#[derive(Debug, Serialize)]
struct CommentRequest<'a> {
    body: &'a str,
}

#[cfg(test)]
mod tests {
    use revu_kernel::{CommitSha, LineAnchor};
    use serde_json::json;

    use super::*;
    use crate::domain::ReviewDraft;

    const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

    fn draft() -> ReviewDraft {
        let pr = PullRequestRef::new("acme/api".parse().unwrap(), 7).unwrap();
        ReviewDraft::new(pr, CommitSha::new(HEAD).unwrap()).unwrap()
    }

    fn text(s: &str) -> CommentText {
        CommentText::parse(s).unwrap()
    }

    fn json_of(review: &ReviewSubmission) -> serde_json::Value {
        serde_json::to_value(ReviewRequest::from(review)).unwrap()
    }

    #[test]
    fn a_reply_goes_under_its_threads_first_comment() {
        let id = PullRequestRef::new("o/r".parse().unwrap(), 7).unwrap();
        assert_eq!(
            path(&id, "pulls", &reply_list(41)),
            "/repos/o/r/pulls/7/comments/41/replies"
        );
    }

    #[test]
    fn a_review_is_sent_whole_with_its_commit() {
        let mut draft = draft();
        let on = |path: &str, line, side| LineAnchor {
            path: path.into(),
            line,
            side,
        };
        draft.add(on("src/a.rs", 12, DiffSide::Right), text("why `unwrap`?"));
        draft.add(on("src/b.rs", 3, DiffSide::Left), text("this was needed"));
        let review = draft
            .prepare(Verdict::RequestChanges, Some(text("See inline.")))
            .unwrap();
        assert_eq!(
            json_of(&review),
            json!({
                "commit_id": HEAD,
                "event": "REQUEST_CHANGES",
                "body": "See inline.",
                "comments": [
                    { "path": "src/a.rs", "line": 12, "side": "RIGHT", "body": "why `unwrap`?" },
                    { "path": "src/b.rs", "line": 3, "side": "LEFT", "body": "this was needed" },
                ],
            })
        );
    }

    #[test]
    fn every_verdict_names_its_event_so_nothing_is_left_pending() {
        let mut draft = draft();
        draft.add(
            LineAnchor {
                path: "a.rs".into(),
                line: 1,
                side: DiffSide::Right,
            },
            text("nit"),
        );
        for (verdict, event) in [
            (Verdict::Approve, "APPROVE"),
            (Verdict::RequestChanges, "REQUEST_CHANGES"),
            (Verdict::Comment, "COMMENT"),
        ] {
            let review = draft.prepare(verdict, Some(text("body"))).unwrap();
            assert_eq!(json_of(&review)["event"], event);
        }
    }

    #[test]
    fn a_bare_approval_sends_no_body_and_no_comments() {
        let review = draft().prepare(Verdict::Approve, None).unwrap();
        assert_eq!(
            json_of(&review),
            json!({ "commit_id": HEAD, "event": "APPROVE" })
        );
    }

    #[test]
    fn text_is_sent_as_typed() {
        let body = "  ```rust\nlet x = 1;\n```\n\n- \"quoted\" \\ and <html>";
        let request = CommentRequest { body };
        assert_eq!(
            serde_json::to_value(&request).unwrap(),
            json!({ "body": body })
        );
    }
}
