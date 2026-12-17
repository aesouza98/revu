//! Test data shared by the reducer and view tests.

use jiff::{SignedDuration, Timestamp};
use revu_kernel::{CommitSha, PullRequestRef, WebUrl};
use revu_pull_requests::domain::{
    Association, ChangedFile, Comment, FileDiff, FileStatus, Incomplete, PatchBudget, PullRequest,
    PullRequestDetails, PullRequestState, PullRequestSummary, Review, ReviewDecision, ReviewState,
};

pub fn id(number: u64) -> PullRequestRef {
    PullRequestRef::new("acme/api".parse().unwrap(), number).unwrap()
}

pub fn summary(number: u64) -> PullRequestSummary {
    let id = id(number);
    PullRequestSummary {
        url: WebUrl::pull_request("github.com", &id).unwrap(),
        id,
        title: format!("PR {number}"),
        author: "octocat".into(),
        is_draft: false,
        updated_at: Timestamp::now(),
        additions: 1,
        deletions: 1,
        review_decision: None,
        ci: None,
    }
}

pub fn hours_ago(hours: i64) -> Timestamp {
    Timestamp::now() - SignedDuration::from_hours(hours)
}

pub fn review(author: &str, association: Association, state: ReviewState, body: &str) -> Review {
    Review {
        author: author.into(),
        association,
        state,
        body: body.into(),
        submitted_at: Some(hours_ago(2)),
        commit: None,
    }
}

/// Open PR #42 by octocat with two files, an approval and a comment.
pub fn pull_request(number: u64) -> PullRequest {
    let id = id(number);
    PullRequest {
        details: PullRequestDetails {
            url: WebUrl::pull_request("github.com", &id).unwrap(),
            id,
            title: "Add per-token rate limiting".into(),
            body: "Why:\n\tbursts hit the API.".into(),
            author: "octocat".into(),
            author_association: Association::FirstTimeContributor,
            state: PullRequestState::Open,
            is_draft: false,
            base_branch: "main".into(),
            head_branch: "rate-limit".into(),
            head_sha: CommitSha::new("0123456789abcdef").unwrap(),
            review_decision: Some(ReviewDecision::ReviewRequired),
            created_at: hours_ago(72),
            updated_at: hours_ago(2),
        },
        files: ["src/limits.rs", "src/bucket.rs"]
            .into_iter()
            .map(|path| ChangedFile {
                path: path.into(),
                previous_path: None,
                status: FileStatus::Modified,
                additions: 90,
                deletions: 11,
                diff: FileDiff::Unavailable,
            })
            .collect(),
        reviews: vec![review(
            "mona",
            Association::Member,
            ReviewState::Approved,
            "Ship it",
        )],
        conversation: vec![Comment {
            author: "bo".into(),
            association: Association::Contributor,
            body: "Does this cover webhooks?".into(),
            created_at: hours_ago(5),
        }],
        threads: Vec::new(),
        incomplete: Incomplete::default(),
    }
}

/// Two hunks: a change in `check`, then one in `reset` whose last line has
/// no newline at the end.
pub const PATCH: &str = "@@ -12,3 +12,4 @@ impl Limiter {
     pub fn check(&self) {
-        old();
+        new();
+        more();
     }
@@ -40,2 +41,2 @@ fn reset
-a
+b
 c
\\ No newline at end of file";

pub fn file(path: &str, status: FileStatus, diff: FileDiff) -> ChangedFile {
    ChangedFile {
        path: path.into(),
        previous_path: None,
        status,
        additions: 3,
        deletions: 2,
        diff,
    }
}

pub fn parsed(patch: &str) -> FileDiff {
    let diff = FileDiff::from_patch(Some(patch), &mut PatchBudget::default());
    assert!(matches!(diff, FileDiff::Parsed(_)), "{diff:?}");
    diff
}

/// PR #42 with three files: a parsed diff, a binary file, and a renamed file
/// past the line budget.
pub fn with_files(number: u64) -> PullRequest {
    let mut pr = pull_request(number);
    let mut renamed = file("src/new.rs", FileStatus::Renamed, FileDiff::NotLoaded);
    renamed.previous_path = Some("src/old.rs".into());
    pr.files = vec![
        file("src/limits.rs", FileStatus::Modified, parsed(PATCH)),
        file("logo.png", FileStatus::Added, FileDiff::Unavailable),
        renamed,
    ];
    pr
}
