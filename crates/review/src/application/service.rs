use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use revu_kernel::PullRequestRef;

use crate::domain::{Arrival, CommentText, PostError, ReviewSubmission, new_ids};
use crate::port::inbound::ReviewCommands;
use crate::port::outbound::{PostedLookup, ReviewGateway};

/// How long to wait after no clear answer before looking: GitHub can take a
/// moment to list what it has just taken.
const SETTLE: Duration = Duration::from_secs(2);

/// Application service: implements [`ReviewCommands`] with a
/// [`ReviewGateway`]. What makes a review valid was settled when the
/// [`ReviewSubmission`] was prepared; this only sends it, once.
///
/// After no clear answer it looks, with a [`PostedLookup`], whether the
/// attempt arrived, and says what it found ([`PostError::Unclear`]). It
/// never sends again on its own: that is the person's call.
pub struct ReviewService {
    gateway: Arc<dyn ReviewGateway>,
    lookup: Arc<dyn PostedLookup>,
    settle: Duration,
}

impl ReviewService {
    pub fn new(gateway: Arc<dyn ReviewGateway>, lookup: Arc<dyn PostedLookup>) -> Self {
        Self {
            gateway,
            lookup,
            settle: SETTLE,
        }
    }

    /// Wait `settle` instead of two seconds before looking.
    pub fn with_settle(mut self, settle: Duration) -> Self {
        self.settle = settle;
        self
    }

    /// Whether `review` is among your reviews now and wasn't among `before`.
    async fn find_review(
        &self,
        review: &ReviewSubmission,
        before: Result<Vec<u64>, PostError>,
    ) -> Arrival {
        let Ok(before) = before else {
            return Arrival::Unchecked("your reviews couldn't be listed before sending".into());
        };
        tokio::time::sleep(self.settle).await;
        let pr = review.pull_request();
        let after = match self.lookup.my_reviews(pr).await {
            Ok(after) => after,
            Err(error) => return Arrival::Unchecked(error.to_string()),
        };
        let new = new_ids(&before, after.iter().map(|r| r.id));
        let expected = review.comments().len();
        for posted in after.iter().filter(|r| new.contains(&r.id)) {
            // The cheap checks first: a count costs a request.
            if !review.is_posted_as(posted, expected) {
                continue;
            }
            match self.lookup.review_comment_count(pr, posted.id).await {
                Ok(count) if review.is_posted_as(posted, count) => return Arrival::Found,
                Ok(_) => {}
                Err(error) => return Arrival::Unchecked(error.to_string()),
            }
        }
        Arrival::NotFound
    }

    /// Whether `body` is among your comments now and wasn't among `before`.
    async fn find_comment(
        &self,
        pull_request: &PullRequestRef,
        body: &CommentText,
        before: Result<Vec<u64>, PostError>,
    ) -> Arrival {
        let Ok(before) = before else {
            return Arrival::Unchecked("your comments couldn't be listed before sending".into());
        };
        tokio::time::sleep(self.settle).await;
        let after = match self.lookup.my_comments(pull_request).await {
            Ok(after) => after,
            Err(error) => return Arrival::Unchecked(error.to_string()),
        };
        let new = new_ids(&before, after.iter().map(|c| c.id));
        if after
            .iter()
            .any(|c| new.contains(&c.id) && body.is_posted_as(c))
        {
            Arrival::Found
        } else {
            Arrival::NotFound
        }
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
        // Noted first, to tell afterwards what is new. If it fails, the
        // review is sent all the same: only an unclear answer would need it.
        let before = self
            .lookup
            .my_reviews(review.pull_request())
            .await
            .map(|reviews| reviews.iter().map(|r| r.id).collect());
        if let Err(error) = &before {
            tracing::warn!(%error, "couldn't list your reviews before sending");
        }
        match self.gateway.submit(&review).await {
            Err(PostError::Unknown(reason)) => {
                let arrival = self.find_review(&review, before).await;
                tracing::info!(%arrival, "looked for a review after no clear answer");
                Err(PostError::Unclear { reason, arrival })
            }
            other => other,
        }
    }

    async fn comment(
        &self,
        pull_request: PullRequestRef,
        body: CommentText,
    ) -> Result<(), PostError> {
        tracing::info!(%pull_request, "posting a comment");
        let before = self
            .lookup
            .my_comments(&pull_request)
            .await
            .map(|comments| comments.iter().map(|c| c.id).collect());
        if let Err(error) = &before {
            tracing::warn!(%error, "couldn't list your comments before sending");
        }
        match self.gateway.comment(&pull_request, &body).await {
            Err(PostError::Unknown(reason)) => {
                let arrival = self.find_comment(&pull_request, &body, before).await;
                tracing::info!(%arrival, "looked for a comment after no clear answer");
                Err(PostError::Unclear { reason, arrival })
            }
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, VecDeque};
    use std::sync::Mutex;

    use revu_kernel::CommitSha;

    use super::*;
    use crate::domain::{PostedComment, PostedReview, ReviewDraft, Verdict};

    const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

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

    /// Answers each list call with the next answer in line: the one before
    /// sending, then the one after.
    #[derive(Default)]
    struct FakeLookup {
        reviews: Mutex<VecDeque<Result<Vec<PostedReview>, PostError>>>,
        comments: Mutex<VecDeque<Result<Vec<PostedComment>, PostError>>>,
        counts: HashMap<u64, usize>,
    }

    #[async_trait]
    impl PostedLookup for FakeLookup {
        async fn my_reviews(&self, _: &PullRequestRef) -> Result<Vec<PostedReview>, PostError> {
            self.reviews
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(Vec::new()))
        }

        async fn review_comment_count(
            &self,
            _: &PullRequestRef,
            review: u64,
        ) -> Result<usize, PostError> {
            Ok(self.counts.get(&review).copied().unwrap_or(0))
        }

        async fn my_comments(&self, _: &PullRequestRef) -> Result<Vec<PostedComment>, PostError> {
            self.comments
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(Vec::new()))
        }
    }

    fn pr() -> PullRequestRef {
        PullRequestRef::new("acme/api".parse().unwrap(), 7).unwrap()
    }

    fn review() -> ReviewSubmission {
        ReviewDraft::new(pr(), CommitSha::new(HEAD).unwrap())
            .unwrap()
            .prepare(Verdict::Approve, None)
            .unwrap()
    }

    fn approval(id: u64, body: &str) -> PostedReview {
        PostedReview {
            id,
            commit: Some(CommitSha::new(HEAD).unwrap()),
            verdict: Some(Verdict::Approve),
            body: body.into(),
        }
    }

    fn comment(id: u64, body: &str) -> PostedComment {
        PostedComment {
            id,
            body: body.into(),
        }
    }

    fn timed_out() -> Arc<FakeGateway> {
        Arc::new(FakeGateway {
            error: Some(PostError::Unknown("timed out".into())),
            ..FakeGateway::default()
        })
    }

    fn service(gateway: Arc<FakeGateway>, lookup: FakeLookup) -> ReviewService {
        ReviewService::new(gateway, Arc::new(lookup)).with_settle(Duration::ZERO)
    }

    fn arrival(result: Result<(), PostError>) -> Arrival {
        match result {
            Err(PostError::Unclear { reason, arrival }) => {
                assert_eq!(reason, "timed out");
                arrival
            }
            other => panic!("not unclear: {other:?}"),
        }
    }

    #[tokio::test]
    async fn each_call_posts_once() {
        let gateway = Arc::new(FakeGateway::default());
        let service = service(gateway.clone(), FakeLookup::default());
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
    async fn a_clear_failure_is_passed_on_without_looking() {
        let gateway = Arc::new(FakeGateway {
            error: Some(PostError::Refused(
                "Can not approve your own pull request".into(),
            )),
            ..FakeGateway::default()
        });
        let service = service(gateway.clone(), FakeLookup::default());
        let error = service.submit(review()).await.unwrap_err();
        assert!(matches!(error, PostError::Refused(_)));
        assert_eq!(gateway.posted.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn after_no_clear_answer_a_new_matching_review_was_found() {
        let lookup = FakeLookup {
            // An older, identical approval must not count: only a new id.
            reviews: Mutex::new(VecDeque::from([
                Ok(vec![approval(1, "")]),
                Ok(vec![approval(1, ""), approval(2, "")]),
            ])),
            ..FakeLookup::default()
        };
        let gateway = timed_out();
        let found = arrival(service(gateway.clone(), lookup).submit(review()).await);
        assert_eq!(found, Arrival::Found);
        assert_eq!(gateway.posted.lock().unwrap().len(), 1, "never sent again");
    }

    #[tokio::test]
    async fn an_older_identical_review_is_not_mistaken_for_it() {
        let lookup = FakeLookup {
            reviews: Mutex::new(VecDeque::from([
                Ok(vec![approval(1, "")]),
                Ok(vec![approval(1, "")]),
            ])),
            ..FakeLookup::default()
        };
        let found = arrival(service(timed_out(), lookup).submit(review()).await);
        assert_eq!(found, Arrival::NotFound);
    }

    #[tokio::test]
    async fn a_new_review_with_other_inline_comments_is_not_it() {
        let lookup = FakeLookup {
            reviews: Mutex::new(VecDeque::from([Ok(vec![]), Ok(vec![approval(2, "")])])),
            counts: HashMap::from([(2, 3)]),
            ..FakeLookup::default()
        };
        let found = arrival(service(timed_out(), lookup).submit(review()).await);
        assert_eq!(found, Arrival::NotFound);
    }

    #[tokio::test]
    async fn without_a_list_from_before_it_can_only_say_it_may_have_arrived() {
        let lookup = FakeLookup {
            reviews: Mutex::new(VecDeque::from([
                Err(PostError::RateLimited),
                Ok(vec![approval(2, "")]),
            ])),
            ..FakeLookup::default()
        };
        let gateway = timed_out();
        let found = arrival(service(gateway.clone(), lookup).submit(review()).await);
        assert!(matches!(found, Arrival::Unchecked(_)), "{found:?}");
        assert_eq!(gateway.posted.lock().unwrap().len(), 1, "sent all the same");
    }

    #[tokio::test]
    async fn a_failed_look_says_so() {
        let lookup = FakeLookup {
            reviews: Mutex::new(VecDeque::from([
                Ok(vec![]),
                Err(PostError::Failed("too many reviews to check".into())),
            ])),
            ..FakeLookup::default()
        };
        let found = arrival(service(timed_out(), lookup).submit(review()).await);
        assert_eq!(
            found,
            Arrival::Unchecked("too many reviews to check".into())
        );
    }

    #[tokio::test]
    async fn a_comment_is_looked_for_by_its_text() {
        let lookup = || FakeLookup {
            comments: Mutex::new(VecDeque::from([
                Ok(vec![comment(1, "thanks")]),
                Ok(vec![comment(1, "thanks"), comment(4, "thanks")]),
            ])),
            ..FakeLookup::default()
        };
        let thanks = CommentText::parse("thanks").unwrap();
        let found = arrival(service(timed_out(), lookup()).comment(pr(), thanks).await);
        assert_eq!(found, Arrival::Found);

        let other = CommentText::parse("thanks!").unwrap();
        let found = arrival(service(timed_out(), lookup()).comment(pr(), other).await);
        assert_eq!(found, Arrival::NotFound);
    }

    #[test]
    fn an_unclear_answer_says_what_the_look_found() {
        let unclear = |arrival| PostError::Unclear {
            reason: "timed out".into(),
            arrival,
        };
        assert_eq!(
            unclear(Arrival::NotFound).to_string(),
            "no clear answer from GitHub (timed out), and it isn't on the pull request: it \
             didn't arrive"
        );
        assert!(unclear(Arrival::NotFound).may_have_posted());
        assert_eq!(
            unclear(Arrival::Found).to_string(),
            "no clear answer from GitHub (timed out), but it is on the pull request"
        );
    }
}
