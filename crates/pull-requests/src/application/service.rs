use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use revu_kernel::PullRequestRef;

use crate::domain::{
    Favourites, InboxFilter, InboxPage, PullRequestError, RequiredCiReport, inbox,
};
use crate::port::inbound::BrowsePullRequests;
use crate::port::outbound::{PullRequestFinder, RequiredChecksReader};

/// Application service: implements the inbound ports using the outbound ones.
pub struct PullRequestService {
    finder: Arc<dyn PullRequestFinder>,
    checks: Arc<dyn RequiredChecksReader>,
    favourites: Favourites,
}

impl PullRequestService {
    pub fn new(finder: Arc<dyn PullRequestFinder>, checks: Arc<dyn RequiredChecksReader>) -> Self {
        Self {
            finder,
            checks,
            favourites: Favourites::default(),
        }
    }

    /// Offer the *Favourites* filter, for these.
    pub fn with_favourites(mut self, favourites: Favourites) -> Self {
        self.favourites = favourites;
        self
    }
}

impl fmt::Debug for PullRequestService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PullRequestService").finish_non_exhaustive()
    }
}

#[async_trait]
impl BrowsePullRequests for PullRequestService {
    fn filters(&self) -> Vec<InboxFilter> {
        InboxFilter::offered(&self.favourites)
    }

    async fn inbox(&self, filter: InboxFilter) -> Result<InboxPage, PullRequestError> {
        let mut page = match filter {
            InboxFilter::Favourites if self.favourites.is_empty() => InboxPage::default(),
            InboxFilter::Favourites => self.finder.find_favourites(&self.favourites).await?,
            _ => self.finder.find(filter).await?,
        };
        page.pull_requests = inbox::organize(page.pull_requests);
        Ok(page)
    }

    async fn required_ci(&self, pull_requests: &[PullRequestRef]) -> RequiredCiReport {
        if pull_requests.is_empty() {
            return RequiredCiReport::default();
        }
        self.checks.required_ci(pull_requests).await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::domain::fixtures::summary;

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

        async fn find_favourites(
            &self,
            favourites: &Favourites,
        ) -> Result<InboxPage, PullRequestError> {
            assert!(!favourites.is_empty());
            self.asked.lock().unwrap().push(InboxFilter::Favourites);
            Ok(self.page.clone())
        }
    }

    struct FailingFinder;

    #[async_trait]
    impl PullRequestFinder for FailingFinder {
        async fn find(&self, _: InboxFilter) -> Result<InboxPage, PullRequestError> {
            Err(PullRequestError::RateLimited)
        }

        async fn find_favourites(&self, _: &Favourites) -> Result<InboxPage, PullRequestError> {
            Err(PullRequestError::RateLimited)
        }
    }

    /// In-memory reader: records what it was asked for.
    #[derive(Default)]
    struct FakeChecks {
        asked: Mutex<Vec<Vec<PullRequestRef>>>,
    }

    #[async_trait]
    impl RequiredChecksReader for FakeChecks {
        async fn required_ci(&self, pull_requests: &[PullRequestRef]) -> RequiredCiReport {
            self.asked.lock().unwrap().push(pull_requests.to_vec());
            RequiredCiReport {
                results: pull_requests
                    .iter()
                    .map(|id| (id.clone(), passed()))
                    .collect(),
                warnings: Vec::new(),
            }
        }
    }

    fn passed() -> crate::domain::CiReading {
        crate::domain::CiReading {
            required: Some(crate::domain::RequiredCi::Passed),
            all: Some(crate::domain::CiStatus::Passed),
        }
    }

    fn with_finder(finder: Arc<dyn PullRequestFinder>) -> PullRequestService {
        PullRequestService::new(finder, Arc::new(FakeChecks::default()))
    }

    fn favourites() -> Favourites {
        Favourites::new(vec!["acme/api".parse().unwrap()], vec![]).unwrap()
    }

    #[test]
    fn favourites_come_first_only_when_there_are_some() {
        let finder: Arc<dyn PullRequestFinder> = Arc::new(FailingFinder);
        let plain = with_finder(finder.clone());
        assert_eq!(plain.filters(), InboxFilter::ALL);
        let with = with_finder(finder).with_favourites(favourites());
        assert_eq!(with.filters()[0], InboxFilter::Favourites);
        assert_eq!(with.filters()[1..], InboxFilter::ALL);
    }

    #[tokio::test]
    async fn the_favourites_filter_asks_for_the_favourites() {
        let finder = Arc::new(FakeFinder::default());
        let service = with_finder(finder.clone()).with_favourites(favourites());
        service.inbox(InboxFilter::Favourites).await.unwrap();
        assert_eq!(*finder.asked.lock().unwrap(), [InboxFilter::Favourites]);
        // Without favourites, nothing is asked.
        let finder = Arc::new(FakeFinder::default());
        let service = with_finder(finder.clone());
        let page = service.inbox(InboxFilter::Favourites).await.unwrap();
        assert!(page.pull_requests.is_empty());
        assert!(finder.asked.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn inbox_asks_the_finder_and_applies_the_inbox_policy() {
        let finder = Arc::new(FakeFinder {
            page: InboxPage {
                pull_requests: vec![
                    summary(1, 8, false),
                    summary(2, 9, false),
                    summary(1, 8, false),
                ],
                total_matches: 120,
                warnings: vec!["hidden".into()],
            },
            ..Default::default()
        });
        let service = with_finder(finder.clone());

        let inbox = service.inbox(InboxFilter::Involved).await.unwrap();

        assert_eq!(*finder.asked.lock().unwrap(), [InboxFilter::Involved]);
        let numbers: Vec<_> = inbox
            .pull_requests
            .iter()
            .map(|pr| pr.id.number())
            .collect();
        assert_eq!(numbers, [2, 1]);
        assert_eq!((inbox.total_matches, inbox.warnings.len()), (120, 1));
    }

    #[tokio::test]
    async fn required_checks_are_asked_only_for_pull_requests() {
        let checks = Arc::new(FakeChecks::default());
        let service = PullRequestService::new(Arc::new(FailingFinder), checks.clone());
        assert_eq!(service.required_ci(&[]).await, RequiredCiReport::default());
        assert!(checks.asked.lock().unwrap().is_empty());
        let id = summary(7, 0, false).id;
        let report = service.required_ci(std::slice::from_ref(&id)).await;
        assert_eq!(report.results, [(id.clone(), passed())]);
        assert_eq!(*checks.asked.lock().unwrap(), [vec![id]]);
    }

    #[tokio::test]
    async fn inbox_propagates_finder_errors() {
        let service = with_finder(Arc::new(FailingFinder));
        let error = service.inbox(InboxFilter::Authored).await.unwrap_err();
        assert!(matches!(error, PullRequestError::RateLimited));
    }
}
