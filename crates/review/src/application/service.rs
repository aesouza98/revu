use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use revu_kernel::PullRequestRef;

use crate::domain::{
    Arrival, CommentText, PostError, PostedComment, ReviewSubmission, Seen, new_ids,
};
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
    async fn find_review(&self, review: &ReviewSubmission, before: &[u64]) -> Arrival {
        let pr = review.pull_request();
        let after = match self.lookup.my_reviews(pr).await {
            Ok(after) => after,
            Err(error) => return Arrival::Unchecked(error.to_string()),
        };
        let new = new_ids(before, after.iter().map(|r| r.id));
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
        Arrival::NotFound(Seen(before.to_vec()))
    }

    /// Your comments where `thread` says: the conversation, or a thread.
    async fn my_comments_in(
        &self,
        pull_request: &PullRequestRef,
        thread: Option<u64>,
    ) -> Result<Vec<PostedComment>, PostError> {
        match thread {
            None => self.lookup.my_comments(pull_request).await,
            Some(thread) => self.lookup.my_replies(pull_request, thread).await,
        }
    }

    /// Whether `body` is among your comments there now and wasn't among
    /// `before`.
    async fn find_comment(
        &self,
        pull_request: &PullRequestRef,
        thread: Option<u64>,
        body: &CommentText,
        before: &[u64],
    ) -> Arrival {
        let after = match self.my_comments_in(pull_request, thread).await {
            Ok(after) => after,
            Err(error) => return Arrival::Unchecked(error.to_string()),
        };
        let new = new_ids(before, after.iter().map(|c| c.id));
        if after
            .iter()
            .any(|c| new.contains(&c.id) && body.is_posted_as(c))
        {
            Arrival::Found
        } else {
            Arrival::NotFound(Seen(before.to_vec()))
        }
    }

    /// Post a comment on the conversation (`thread` `None`) or a reply in a
    /// thread, once, looking afterwards if the answer is unclear.
    async fn post_comment(
        &self,
        pull_request: PullRequestRef,
        thread: Option<u64>,
        body: CommentText,
        recheck: Option<Seen>,
    ) -> Result<(), PostError> {
        let before = match recheck {
            Some(Seen(before)) => {
                match self
                    .find_comment(&pull_request, thread, &body, &before)
                    .await
                {
                    Arrival::NotFound(_) => Some(before),
                    arrival => return Err(not_sent(arrival)),
                }
            }
            None => match self.my_comments_in(&pull_request, thread).await {
                Ok(comments) => Some(comments.iter().map(|c| c.id).collect()),
                Err(error) => {
                    tracing::warn!(%error, "couldn't list your comments before sending");
                    None
                }
            },
        };
        let sent = match thread {
            None => self.gateway.comment(&pull_request, &body).await,
            Some(thread) => self.gateway.reply(&pull_request, thread, &body).await,
        };
        match sent {
            Err(PostError::Unknown(reason)) => {
                let before = before.as_deref();
                let arrival = self
                    .look(
                        before,
                        self.find_comment(&pull_request, thread, &body, before.unwrap_or(&[])),
                    )
                    .await;
                tracing::info!(%arrival, "looked for a comment after no clear answer");
                Err(PostError::Unclear { reason, arrival })
            }
            other => other,
        }
    }

    /// After no clear answer: wait for GitHub to list it, then look.
    async fn look(&self, before: Option<&[u64]>, find: impl Future<Output = Arrival>) -> Arrival {
        if before.is_none() {
            return Arrival::Unchecked("what was there before couldn't be listed".into());
        }
        tokio::time::sleep(self.settle).await;
        find.await
    }
}

/// The answer when a look before sending again finds the first attempt.
const ARRIVED_LATE: &str = "the first attempt arrived after the look";

/// The answer when the look before sending again fails: nothing is known.
const RECHECK_FAILED: &str = "the look before sending again failed";

/// Why nothing was sent after the look before sending again: each reason
/// says only what that look found.
fn not_sent(arrival: Arrival) -> PostError {
    let reason = match arrival {
        Arrival::Found => ARRIVED_LATE,
        _ => RECHECK_FAILED,
    };
    PostError::Unclear {
        reason: reason.into(),
        arrival,
    }
}

impl fmt::Debug for ReviewService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReviewService").finish_non_exhaustive()
    }
}

#[async_trait]
impl ReviewCommands for ReviewService {
    async fn submit(
        &self,
        review: ReviewSubmission,
        recheck: Option<Seen>,
    ) -> Result<(), PostError> {
        tracing::info!(
            pull_request = %review.pull_request(),
            verdict = ?review.verdict(),
            comments = review.comments().len(),
            recheck = recheck.is_some(),
            "submitting a review"
        );
        let before = match recheck {
            // Looked once and not found: it may have arrived since.
            Some(Seen(before)) => match self.find_review(&review, &before).await {
                Arrival::NotFound(_) => Some(before),
                arrival => return Err(not_sent(arrival)),
            },
            // Noted first, to tell afterwards what is new. If it fails, the
            // review is sent all the same: only an unclear answer needs it.
            None => match self.lookup.my_reviews(review.pull_request()).await {
                Ok(reviews) => Some(reviews.iter().map(|r| r.id).collect()),
                Err(error) => {
                    tracing::warn!(%error, "couldn't list your reviews before sending");
                    None
                }
            },
        };
        match self.gateway.submit(&review).await {
            Err(PostError::Unknown(reason)) => {
                let before = before.as_deref();
                let arrival = self
                    .look(before, self.find_review(&review, before.unwrap_or(&[])))
                    .await;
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
        recheck: Option<Seen>,
    ) -> Result<(), PostError> {
        tracing::info!(%pull_request, recheck = recheck.is_some(), "posting a comment");
        self.post_comment(pull_request, None, body, recheck).await
    }

    async fn reply(
        &self,
        pull_request: PullRequestRef,
        thread: u64,
        body: CommentText,
        recheck: Option<Seen>,
    ) -> Result<(), PostError> {
        tracing::info!(%pull_request, thread, recheck = recheck.is_some(), "posting a reply");
        self.post_comment(pull_request, Some(thread), body, recheck)
            .await
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, VecDeque};
    use std::sync::Mutex;

    use revu_kernel::CommitSha;

    use super::*;
    use crate::domain::{PostedComment, PostedReview, ReviewDraft, Seen, Verdict};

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

        async fn reply(
            &self,
            pull_request: &PullRequestRef,
            thread: u64,
            body: &CommentText,
        ) -> Result<(), PostError> {
            self.posted
                .lock()
                .unwrap()
                .push(format!("reply on {pull_request} in {thread}: {body}"));
            self.error.clone().map_or(Ok(()), Err)
        }
    }

    /// Answers to list calls, in order.
    type Answers<T> = VecDeque<Result<Vec<T>, PostError>>;

    /// Answers each list call with the next answer in line: the one before
    /// sending, then the one after.
    #[derive(Default)]
    struct FakeLookup {
        reviews: Mutex<Answers<PostedReview>>,
        comments: Mutex<Answers<PostedComment>>,
        /// Replies, by thread: only the thread asked for answers.
        replies: Mutex<HashMap<u64, Answers<PostedComment>>>,
        counts: HashMap<u64, usize>,
        /// Fails every count, if set.
        count_error: Option<PostError>,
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
            if let Some(error) = &self.count_error {
                return Err(error.clone());
            }
            Ok(self.counts.get(&review).copied().unwrap_or(0))
        }

        async fn my_comments(&self, _: &PullRequestRef) -> Result<Vec<PostedComment>, PostError> {
            self.comments
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(Vec::new()))
        }

        async fn my_replies(
            &self,
            _: &PullRequestRef,
            thread: u64,
        ) -> Result<Vec<PostedComment>, PostError> {
            self.replies
                .lock()
                .unwrap()
                .get_mut(&thread)
                .and_then(VecDeque::pop_front)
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
        service.submit(review(), None).await.unwrap();
        service
            .comment(pr(), CommentText::parse("thanks").unwrap(), None)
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
        let error = service.submit(review(), None).await.unwrap_err();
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
        let found = arrival(
            service(gateway.clone(), lookup)
                .submit(review(), None)
                .await,
        );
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
        let found = arrival(service(timed_out(), lookup).submit(review(), None).await);
        assert!(matches!(found, Arrival::NotFound(_)), "{found:?}");
    }

    #[tokio::test]
    async fn a_new_review_with_other_inline_comments_is_not_it() {
        let lookup = FakeLookup {
            reviews: Mutex::new(VecDeque::from([Ok(vec![]), Ok(vec![approval(2, "")])])),
            counts: HashMap::from([(2, 3)]),
            ..FakeLookup::default()
        };
        let found = arrival(service(timed_out(), lookup).submit(review(), None).await);
        assert!(matches!(found, Arrival::NotFound(_)), "{found:?}");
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
        let found = arrival(
            service(gateway.clone(), lookup)
                .submit(review(), None)
                .await,
        );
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
        let found = arrival(service(timed_out(), lookup).submit(review(), None).await);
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
        let found = arrival(
            service(timed_out(), lookup())
                .comment(pr(), thanks, None)
                .await,
        );
        assert_eq!(found, Arrival::Found);

        let other = CommentText::parse("thanks!").unwrap();
        let found = arrival(
            service(timed_out(), lookup())
                .comment(pr(), other, None)
                .await,
        );
        assert!(matches!(found, Arrival::NotFound(_)), "{found:?}");
    }

    #[tokio::test]
    async fn sending_again_after_not_found_looks_first_and_sends_nothing_if_it_arrived() {
        // Not found at the first look; there by the time you send again.
        let lookup = FakeLookup {
            reviews: Mutex::new(VecDeque::from([
                Ok(vec![approval(1, "")]),
                Ok(vec![approval(1, "")]),
                Ok(vec![approval(1, ""), approval(2, "")]),
            ])),
            ..FakeLookup::default()
        };
        let gateway = timed_out();
        let service = service(gateway.clone(), lookup);
        let Arrival::NotFound(seen) = arrival(service.submit(review(), None).await) else {
            panic!("found too early");
        };
        let again = service.submit(review(), Some(seen)).await;
        assert_eq!(
            again,
            Err(PostError::Unclear {
                reason: ARRIVED_LATE.into(),
                arrival: Arrival::Found
            })
        );
        assert_eq!(gateway.posted.lock().unwrap().len(), 1, "not sent again");
    }

    #[tokio::test]
    async fn sending_again_after_not_found_sends_if_it_still_isnt_there() {
        // Looking again: only the old one. Then the send goes through.
        let lookup = FakeLookup {
            reviews: Mutex::new(VecDeque::from([Ok(vec![approval(1, "")])])),
            ..FakeLookup::default()
        };
        let gateway = Arc::new(FakeGateway::default());
        let service = service(gateway.clone(), lookup);
        service.submit(review(), Some(Seen(vec![1]))).await.unwrap();
        assert_eq!(gateway.posted.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn sending_again_when_the_look_fails_sends_nothing_and_says_so() {
        let lookup = FakeLookup {
            reviews: Mutex::new(VecDeque::from([Err(PostError::RateLimited)])),
            comments: Mutex::new(VecDeque::from([Err(PostError::RateLimited)])),
            ..FakeLookup::default()
        };
        let gateway = Arc::new(FakeGateway::default());
        let service = service(gateway.clone(), lookup);
        let again = service.submit(review(), Some(Seen(vec![1]))).await;
        match &again {
            Err(PostError::Unclear {
                reason,
                arrival: Arrival::Unchecked(_),
            }) => assert_eq!(reason, RECHECK_FAILED, "it doesn't claim it arrived"),
            other => panic!("{other:?}"),
        }
        let text = CommentText::parse("thanks").unwrap();
        let again = service.comment(pr(), text, Some(Seen(vec![1]))).await;
        assert!(
            matches!(&again, Err(PostError::Unclear { reason, .. }) if reason == RECHECK_FAILED),
            "{again:?}"
        );
        assert!(gateway.posted.lock().unwrap().is_empty(), "nothing sent");
    }

    #[tokio::test]
    async fn a_comment_that_arrived_late_is_not_posted_again() {
        let lookup = FakeLookup {
            comments: Mutex::new(VecDeque::from([Ok(vec![
                comment(1, "x"),
                comment(4, "thanks"),
            ])])),
            ..FakeLookup::default()
        };
        let gateway = Arc::new(FakeGateway::default());
        let service = service(gateway.clone(), lookup);
        let text = CommentText::parse("thanks").unwrap();
        let again = service.comment(pr(), text, Some(Seen(vec![1]))).await;
        assert!(
            matches!(
                again,
                Err(PostError::Unclear {
                    arrival: Arrival::Found,
                    ..
                })
            ),
            "{again:?}"
        );
        assert!(gateway.posted.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_reply_goes_to_its_thread_once() {
        let gateway = Arc::new(FakeGateway::default());
        let service = service(gateway.clone(), FakeLookup::default());
        let text = CommentText::parse("good point").unwrap();
        service.reply(pr(), 41, text, None).await.unwrap();
        assert_eq!(
            *gateway.posted.lock().unwrap(),
            ["reply on acme/api#7 in 41: good point"]
        );
    }

    #[tokio::test]
    async fn after_no_clear_answer_a_reply_is_looked_for_in_its_own_thread() {
        let text = CommentText::parse("good point").unwrap();
        let in_thread_41 = || {
            Mutex::new(HashMap::from([(
                41,
                VecDeque::from([Ok(vec![]), Ok(vec![comment(5, "good point")])]),
            )]))
        };

        // There, in its thread.
        let lookup = FakeLookup {
            replies: in_thread_41(),
            ..FakeLookup::default()
        };
        let found = arrival(
            service(timed_out(), lookup)
                .reply(pr(), 41, text.clone(), None)
                .await,
        );
        assert_eq!(found, Arrival::Found);

        // Not in this thread: the same text in the conversation, or in
        // another thread, isn't it.
        let lookup = FakeLookup {
            comments: Mutex::new(VecDeque::from([
                Ok(vec![]),
                Ok(vec![comment(3, "good point")]),
            ])),
            replies: in_thread_41(),
            ..FakeLookup::default()
        };
        let found = arrival(
            service(timed_out(), lookup)
                .reply(pr(), 42, text, None)
                .await,
        );
        assert!(matches!(found, Arrival::NotFound(_)), "{found:?}");
    }

    #[tokio::test]
    async fn a_count_that_fails_mid_look_leaves_it_unchecked() {
        // A new approval like the one sent: only its inline comments are
        // left to count, and counting fails.
        let lookup = FakeLookup {
            reviews: Mutex::new(VecDeque::from([Ok(vec![]), Ok(vec![approval(9, "")])])),
            count_error: Some(PostError::Failed(
                "too many inline comments to check".into(),
            )),
            ..FakeLookup::default()
        };
        let result = service(timed_out(), lookup).submit(review(), None).await;
        assert_eq!(
            arrival(result),
            Arrival::Unchecked("too many inline comments to check".into()),
            "never found, nor not found"
        );
    }

    #[tokio::test]
    async fn a_comment_is_sent_even_when_listing_yours_first_fails() {
        let comments = || {
            Mutex::new(VecDeque::from([Err(PostError::Failed(
                "rate limited".into(),
            ))]))
        };
        let gateway = Arc::new(FakeGateway::default());
        let lookup = FakeLookup {
            comments: comments(),
            ..FakeLookup::default()
        };
        let body = CommentText::parse("thanks").unwrap();
        service(gateway.clone(), lookup)
            .comment(pr(), body.clone(), None)
            .await
            .unwrap();
        assert_eq!(gateway.posted.lock().unwrap().len(), 1);

        // With nothing to compare with, an unclear answer can't be checked.
        let lookup = FakeLookup {
            comments: comments(),
            ..FakeLookup::default()
        };
        let result = service(timed_out(), lookup).comment(pr(), body, None).await;
        assert_eq!(
            arrival(result),
            Arrival::Unchecked("what was there before couldn't be listed".into())
        );
    }

    #[tokio::test]
    async fn a_comment_sent_again_after_not_found_is_posted_once_more() {
        let gateway = Arc::new(FakeGateway::default());
        let lookup = FakeLookup {
            comments: Mutex::new(VecDeque::from([Ok(vec![comment(3, "other")])])),
            ..FakeLookup::default()
        };
        service(gateway.clone(), lookup)
            .comment(
                pr(),
                CommentText::parse("thanks").unwrap(),
                Some(Seen(vec![3])),
            )
            .await
            .unwrap();
        assert_eq!(
            *gateway.posted.lock().unwrap(),
            ["comment on acme/api#7: thanks"]
        );
    }

    #[test]
    fn an_unclear_answer_says_what_the_look_found() {
        let unclear = |arrival| PostError::Unclear {
            reason: "timed out".into(),
            arrival,
        };
        assert_eq!(
            unclear(Arrival::NotFound(Seen(vec![]))).to_string(),
            "no clear answer from GitHub (timed out), and it isn't on the pull request yet"
        );
        assert!(unclear(Arrival::NotFound(Seen(vec![]))).may_have_posted());
        assert_eq!(
            unclear(Arrival::Found).to_string(),
            "no clear answer from GitHub (timed out), but it is on the pull request"
        );
    }
}
