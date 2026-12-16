use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;

use super::{InboxFilter, InboxPage, PullRequestError, inbox};
use crate::port::inbound::BrowsePullRequests;
use crate::port::outbound::PullRequestFinder;

/// Application service: implements the inbound ports using the outbound ones.
pub struct PullRequestService {
    finder: Arc<dyn PullRequestFinder>,
}

impl PullRequestService {
    pub fn new(finder: Arc<dyn PullRequestFinder>) -> Self {
        Self { finder }
    }
}

impl fmt::Debug for PullRequestService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PullRequestService").finish_non_exhaustive()
    }
}

#[async_trait]
impl BrowsePullRequests for PullRequestService {
    async fn inbox(&self, filter: InboxFilter) -> Result<InboxPage, PullRequestError> {
        let mut page = self.finder.find(filter).await?;
        page.pull_requests = inbox::organize(page.pull_requests);
        Ok(page)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use revu_kernel::PullRequestRef;

    use super::*;
    use crate::domain::PullRequestSummary;

    /// In-memory finder: records the filters it was asked for.
    #[derive(Default)]
    struct FakeFinder {
        page: InboxPage,
        asked: Mutex<Vec<InboxFilter>>,
    }

    #[async_trait]
    impl PullRequestFinder for FakeFinder {
        async fn find(&self, filter: InboxFilter) -> Result<InboxPage, PullRequestError> {
            self.asked.lock().unwrap().push(filter);
            Ok(self.page.clone())
        }
    }

    struct FailingFinder;

    #[async_trait]
    impl PullRequestFinder for FailingFinder {
        async fn find(&self, _: InboxFilter) -> Result<InboxPage, PullRequestError> {
            Err(PullRequestError::RateLimited)
        }
    }

    fn pr(number: u64, hour: u32) -> PullRequestSummary {
        PullRequestSummary {
            id: PullRequestRef::new("o/r".parse().unwrap(), number),
            title: String::new(),
            author: String::new(),
            url: String::new(),
            is_draft: false,
            updated_at: Utc.with_ymd_and_hms(2026, 12, 1, hour, 0, 0).unwrap(),
            additions: 0,
            deletions: 0,
            review_decision: None,
        }
    }

    #[tokio::test]
    async fn inbox_asks_the_finder_and_applies_the_inbox_policy() {
        let finder = Arc::new(FakeFinder {
            page: InboxPage {
                pull_requests: vec![pr(1, 8), pr(2, 9), pr(1, 8)],
                total_matches: 120,
                warnings: vec!["hidden".into()],
            },
            ..Default::default()
        });
        let service = PullRequestService::new(finder.clone());

        let inbox = service.inbox(InboxFilter::Involved).await.unwrap();

        assert_eq!(*finder.asked.lock().unwrap(), [InboxFilter::Involved]);
        let numbers: Vec<_> = inbox.pull_requests.iter().map(|pr| pr.id.number).collect();
        assert_eq!(numbers, [2, 1]);
        assert_eq!((inbox.total_matches, inbox.warnings.len()), (120, 1));
    }

    #[tokio::test]
    async fn inbox_propagates_finder_errors() {
        let service = PullRequestService::new(Arc::new(FailingFinder));
        let error = service.inbox(InboxFilter::Authored).await.unwrap_err();
        assert!(matches!(error, PullRequestError::RateLimited));
    }
}
