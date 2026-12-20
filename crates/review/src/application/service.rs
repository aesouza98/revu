use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use revu_kernel::PullRequestRef;

use crate::domain::{CommentText, PostError, ReviewSubmission};
use crate::port::inbound::ReviewCommands;
use crate::port::outbound::ReviewGateway;

/// Application service: implements [`ReviewCommands`] with a
/// [`ReviewGateway`]. What makes a review valid was settled when the
/// [`ReviewSubmission`] was prepared; this only sends it, once.
pub struct ReviewService {
    gateway: Arc<dyn ReviewGateway>,
}

impl ReviewService {
    pub fn new(gateway: Arc<dyn ReviewGateway>) -> Self {
        Self { gateway }
    }
}

impl fmt::Debug for ReviewService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReviewService").finish_non_exhaustive()
    }
}

#[async_trait]
impl ReviewCommands for ReviewService {
    async fn submit(&self, review: ReviewSubmission) -> Result<(), PostError> {
        tracing::info!(
            pull_request = %review.pull_request(),
            verdict = ?review.verdict(),
            comments = review.comments().len(),
            "submitting a review"
        );
        self.gateway.submit(&review).await
    }

    async fn comment(
        &self,
        pull_request: PullRequestRef,
        body: CommentText,
    ) -> Result<(), PostError> {
        tracing::info!(%pull_request, "posting a comment");
        self.gateway.comment(&pull_request, &body).await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use revu_kernel::CommitSha;

    use super::*;
    use crate::domain::{ReviewDraft, Verdict};

    /// Records what it was asked to post, and fails with `error` if set.
    #[derive(Default)]
    struct FakeGateway {
        posted: Mutex<Vec<String>>,
        error: Option<PostError>,
    }

    #[async_trait]
    impl ReviewGateway for FakeGateway {
        async fn submit(&self, review: &ReviewSubmission) -> Result<(), PostError> {
            self.posted
                .lock()
                .unwrap()
                .push(format!("review {:?}", review.verdict()));
            self.error.clone().map_or(Ok(()), Err)
        }

        async fn comment(
            &self,
            pull_request: &PullRequestRef,
            body: &CommentText,
        ) -> Result<(), PostError> {
            self.posted
                .lock()
                .unwrap()
                .push(format!("comment on {pull_request}: {body}"));
            self.error.clone().map_or(Ok(()), Err)
        }
    }

    fn pr() -> PullRequestRef {
        PullRequestRef::new("acme/api".parse().unwrap(), 7).unwrap()
    }

    fn review() -> ReviewSubmission {
        let sha = CommitSha::new("0123456789abcdef0123456789abcdef01234567").unwrap();
        ReviewDraft::new(pr(), sha)
            .unwrap()
            .prepare(Verdict::Approve, None)
            .unwrap()
    }

    #[tokio::test]
    async fn each_call_posts_once() {
        let gateway = Arc::new(FakeGateway::default());
        let service = ReviewService::new(gateway.clone());
        service.submit(review()).await.unwrap();
        service
            .comment(pr(), CommentText::parse("thanks").unwrap())
            .await
            .unwrap();
        assert_eq!(
            *gateway.posted.lock().unwrap(),
            ["review Approve", "comment on acme/api#7: thanks"]
        );
    }

    #[tokio::test]
    async fn a_failure_is_passed_on_and_not_retried() {
        let gateway = Arc::new(FakeGateway {
            error: Some(PostError::Unknown("timed out".into())),
            ..FakeGateway::default()
        });
        let service = ReviewService::new(gateway.clone());
        let error = service.submit(review()).await.unwrap_err();
        assert!(error.may_have_posted());
        assert_eq!(gateway.posted.lock().unwrap().len(), 1);
    }
}
