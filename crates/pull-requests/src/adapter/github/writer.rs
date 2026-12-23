//! Changing a pull request through GitHub: one GraphQL read for the facts,
//! then one write, sent once. Draft state is a GraphQL mutation; merge and
//! close are REST writes.

use async_trait::async_trait;
use revu_github::GithubError;
use revu_kernel::{CommitSha, PullRequestRef};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::json;

use super::{GithubPullRequests, to_domain_error};
use crate::domain::{
    ChangeError, ChangeOptions, Close, DraftChange, Merge, MergeMethod, MergeReadiness,
    PullRequestError, PullRequestState,
};
use crate::port::outbound::PullRequestWriter;

const OPTIONS_QUERY: &str = "
query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed viewerDefaultMergeMethod
    pullRequest(number: $number) {
      id title state isDraft baseRefName headRefOid viewerDidAuthor mergeStateStatus
    }
  }
}";

const READY_MUTATION: &str = "
mutation($id: ID!) {
  markPullRequestReadyForReview(input: {pullRequestId: $id}) { pullRequest { isDraft } }
}";

const DRAFT_MUTATION: &str = "
mutation($id: ID!) {
  convertPullRequestToDraft(input: {pullRequestId: $id}) { pullRequest { isDraft } }
}";

#[async_trait]
impl PullRequestWriter for GithubPullRequests {
    async fn change_options(&self, id: &PullRequestRef) -> Result<ChangeOptions, PullRequestError> {
        // GraphQL numbers are 32-bit; no pull request is numbered higher.
        let number =
            i32::try_from(id.number()).map_err(|_| PullRequestError::NotFound(id.to_string()))?;
        let variables = json!({
            "owner": id.repo().owner(),
            "name": id.repo().name(),
            "number": number,
        });
        let response = self
            .client
            .graphql::<OptionsData>(OPTIONS_QUERY, variables)
            .await
            .map_err(to_domain_error)?;
        for error in &response.errors {
            tracing::warn!(%id, %error, "GitHub reported an error with the pull request");
        }
        options_from(id, response.data)
    }

    async fn set_draft(&self, change: &DraftChange) -> Result<(), ChangeError> {
        let query = if change.to_draft() {
            DRAFT_MUTATION
        } else {
            READY_MUTATION
        };
        let response = self
            .client
            .graphql::<DraftData>(query, json!({ "id": change.node_id() }))
            .await
            .map_err(to_change_error)?;
        answer(response.data, &response.errors, change.to_draft())
    }

    async fn merge(&self, merge: &Merge) -> Result<(), ChangeError> {
        let body = MergeBody {
            merge_method: wire_name(merge.method()),
            sha: merge.head().as_str(),
        };
        self.client
            .put::<_, IgnoredAny>(&pull_path(merge.pull_request(), "/merge"), &body)
            .await
            .map(|_| ())
            .map_err(to_change_error)
    }

    async fn close(&self, close: &Close) -> Result<(), ChangeError> {
        let body = CloseBody { state: "closed" };
        self.client
            .patch::<_, IgnoredAny>(&pull_path(close.pull_request(), ""), &body)
            .await
            .map(|_| ())
            .map_err(to_change_error)
    }
}

#[derive(Deserialize)]
struct OptionsData {
    repository: Option<OptionsRepository>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OptionsRepository {
    merge_commit_allowed: bool,
    squash_merge_allowed: bool,
    rebase_merge_allowed: bool,
    viewer_default_merge_method: Option<String>,
    #[serde(rename = "pullRequest")]
    pull_request: Option<OptionsPullRequest>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OptionsPullRequest {
    id: String,
    title: String,
    state: String,
    is_draft: bool,
    base_ref_name: String,
    head_ref_oid: String,
    viewer_did_author: bool,
    merge_state_status: String,
}

/// Either mutation's answer: the field is `null` when GitHub refused it.
#[derive(Deserialize)]
struct DraftData {
    #[serde(
        alias = "markPullRequestReadyForReview",
        alias = "convertPullRequestToDraft"
    )]
    payload: Option<DraftPayload>,
}

#[derive(Deserialize)]
struct DraftPayload {
    #[serde(rename = "pullRequest")]
    pull_request: Option<DraftPullRequest>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DraftPullRequest {
    is_draft: bool,
}

#[derive(serde::Serialize)]
struct MergeBody<'a> {
    merge_method: &'static str,
    sha: &'a str,
}

#[derive(serde::Serialize)]
struct CloseBody {
    state: &'static str,
}

/// `/repos/{owner}/{name}/pulls/{number}` plus `rest`. Owner and name are
/// validated `RepoName` parts and the number is an integer, so nothing in
/// the path comes from free text.
fn pull_path(id: &PullRequestRef, rest: &str) -> String {
    let repo = id.repo();
    format!(
        "/repos/{}/{}/pulls/{}{rest}",
        repo.owner(),
        repo.name(),
        id.number()
    )
}

/// GitHub's merge method names in the REST body.
fn wire_name(method: MergeMethod) -> &'static str {
    match method {
        MergeMethod::Merge => "merge",
        MergeMethod::Squash => "squash",
        MergeMethod::Rebase => "rebase",
    }
}

fn options_from(id: &PullRequestRef, data: OptionsData) -> Result<ChangeOptions, PullRequestError> {
    let not_found = || PullRequestError::NotFound(id.to_string());
    let repo = data.repository.ok_or_else(not_found)?;
    let pr = repo.pull_request.ok_or_else(not_found)?;
    let provider = |what: String| PullRequestError::Provider(format!("{id}: {what}"));
    let state = match pr.state.as_str() {
        "OPEN" => PullRequestState::Open,
        "CLOSED" => PullRequestState::Closed,
        "MERGED" => PullRequestState::Merged,
        other => return Err(provider(format!("unknown state {other:?}"))),
    };
    let allowed = [
        (repo.merge_commit_allowed, MergeMethod::Merge),
        (repo.squash_merge_allowed, MergeMethod::Squash),
        (repo.rebase_merge_allowed, MergeMethod::Rebase),
    ];
    Ok(ChangeOptions {
        id: id.clone(),
        node_id: pr.id,
        title: pr.title,
        state,
        is_draft: pr.is_draft,
        base_branch: pr.base_ref_name,
        head_sha: CommitSha::new(pr.head_ref_oid).map_err(|e| provider(e.to_string()))?,
        authored_by_me: pr.viewer_did_author,
        methods: allowed
            .into_iter()
            .filter_map(|(ok, method)| ok.then_some(method))
            .collect(),
        default_method: match repo.viewer_default_merge_method.as_deref() {
            Some("MERGE") => Some(MergeMethod::Merge),
            Some("SQUASH") => Some(MergeMethod::Squash),
            Some("REBASE") => Some(MergeMethod::Rebase),
            _ => None,
        },
        readiness: readiness(&pr.merge_state_status),
    })
}

/// GitHub's `MergeStateStatus`; an unknown value is `Unknown`, not a guess.
fn readiness(status: &str) -> MergeReadiness {
    match status {
        "CLEAN" | "HAS_HOOKS" => MergeReadiness::Ready,
        "UNSTABLE" => MergeReadiness::Unstable,
        "BLOCKED" | "DRAFT" => MergeReadiness::Blocked,
        "BEHIND" => MergeReadiness::Behind,
        "DIRTY" => MergeReadiness::Conflicts,
        _ => MergeReadiness::Unknown,
    }
}

/// What GitHub answered: done, refused with its reason, or an answer that
/// doesn't show the change.
fn answer(data: DraftData, errors: &[String], to_draft: bool) -> Result<(), ChangeError> {
    let Some(payload) = data.payload else {
        let reason = if errors.is_empty() {
            "GitHub gave no reason".to_owned()
        } else {
            errors.join("; ")
        };
        return Err(ChangeError::Refused(reason));
    };
    match payload.pull_request {
        Some(pr) if pr.is_draft == to_draft => Ok(()),
        Some(_) => Err(ChangeError::Failed(
            "GitHub answered, but the draft state did not change".to_owned(),
        )),
        None => Err(ChangeError::Failed(
            "GitHub answered without the pull request".to_owned(),
        )),
    }
}

/// GitHub's errors for a change, in this feature's terms. A refused merge
/// (405, 409) carries GitHub's reason; an unclear answer may have changed
/// the pull request.
fn to_change_error(error: GithubError) -> ChangeError {
    if error.outcome_unknown() {
        return ChangeError::Unknown(error.to_string());
    }
    match error {
        GithubError::NoCredentials(_) | GithubError::InvalidToken | GithubError::Unauthorized => {
            ChangeError::Unauthorized(error.to_string())
        }
        GithubError::NotFound(what) => ChangeError::NotFound(what),
        GithubError::Rejected(reason) | GithubError::GraphQl(reason) => {
            ChangeError::Refused(reason)
        }
        GithubError::Http {
            status: 405 | 409,
            message,
        } => ChangeError::Refused(message),
        GithubError::RateLimited => ChangeError::RateLimited,
        other => ChangeError::Failed(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const HEAD_SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    fn id() -> PullRequestRef {
        PullRequestRef::new("acme/api".parse().unwrap(), 7).unwrap()
    }

    /// The options answer for PR #7: mine, squash and merge commit allowed.
    fn answer_json(merge_state: &str, default: Value, is_draft: bool) -> Value {
        json!({
            "repository": {
                "mergeCommitAllowed": true,
                "squashMergeAllowed": true,
                "rebaseMergeAllowed": false,
                "viewerDefaultMergeMethod": default,
                "pullRequest": {
                    "id": "PR_kwDO7",
                    "title": "Add rate limiting",
                    "state": "OPEN",
                    "isDraft": is_draft,
                    "baseRefName": "main",
                    "headRefOid": HEAD_SHA,
                    "viewerDidAuthor": true,
                    "mergeStateStatus": merge_state
                }
            }
        })
    }

    fn options(answer: Value) -> Result<ChangeOptions, PullRequestError> {
        let data: OptionsData = serde_json::from_value(answer).unwrap();
        options_from(&id(), data)
    }

    fn draft_data(answer: Value) -> DraftData {
        serde_json::from_value(answer).unwrap()
    }

    #[test]
    fn the_options_come_from_the_answer() {
        let read = options(answer_json("CLEAN", json!("SQUASH"), true)).unwrap();
        assert_eq!(read.node_id, "PR_kwDO7");
        assert_eq!(read.title, "Add rate limiting");
        assert_eq!(read.state, PullRequestState::Open);
        assert_eq!(read.base_branch, "main");
        assert!(read.is_draft);
        assert!(read.authored_by_me);
        assert_eq!(read.methods, [MergeMethod::Merge, MergeMethod::Squash]);
        assert_eq!(read.default_method, Some(MergeMethod::Squash));
        assert_eq!(read.readiness, MergeReadiness::Ready);
    }

    #[test]
    fn every_merge_state_status_is_read() {
        let cases = [
            ("CLEAN", MergeReadiness::Ready),
            ("HAS_HOOKS", MergeReadiness::Ready),
            ("UNSTABLE", MergeReadiness::Unstable),
            ("BLOCKED", MergeReadiness::Blocked),
            ("DRAFT", MergeReadiness::Blocked),
            ("BEHIND", MergeReadiness::Behind),
            ("DIRTY", MergeReadiness::Conflicts),
            ("UNKNOWN", MergeReadiness::Unknown),
            ("SOMETHING_NEW", MergeReadiness::Unknown),
        ];
        for (status, expected) in cases {
            let read = options(answer_json(status, json!(null), false)).unwrap();
            assert_eq!(read.readiness, expected, "{status}");
        }
    }

    #[test]
    fn an_unknown_default_method_is_no_default() {
        let read = options(answer_json("CLEAN", json!("SOMETHING"), false)).unwrap();
        assert_eq!(read.default_method, None);
    }

    #[test]
    fn a_default_the_repository_disallows_is_kept_out_of_the_methods() {
        let read = options(answer_json("CLEAN", json!("REBASE"), false)).unwrap();
        assert_eq!(read.default_method, Some(MergeMethod::Rebase));
        assert!(!read.methods.contains(&MergeMethod::Rebase));
    }

    #[test]
    fn a_missing_repository_or_pull_request_is_not_found() {
        let no_repo = options(json!({ "repository": null }));
        assert!(matches!(no_repo, Err(PullRequestError::NotFound(_))));
        let mut no_pr = answer_json("CLEAN", json!(null), false);
        no_pr["repository"]["pullRequest"] = json!(null);
        assert!(matches!(options(no_pr), Err(PullRequestError::NotFound(_))));
    }

    #[test]
    fn a_change_that_shows_the_new_state_is_done() {
        let done = draft_data(json!({ "markPullRequestReadyForReview": {
            "pullRequest": { "isDraft": false } } }));
        assert_eq!(answer(done, &[], false), Ok(()));
        let drafted = draft_data(json!({ "convertPullRequestToDraft": {
            "pullRequest": { "isDraft": true } } }));
        assert_eq!(answer(drafted, &[], true), Ok(()));
    }

    #[test]
    fn a_null_payload_is_a_refusal_with_githubs_reason() {
        let refused = draft_data(json!({ "markPullRequestReadyForReview": null }));
        let errors = ["Resource not accessible by integration".to_owned()];
        assert_eq!(
            answer(refused, &errors, false),
            Err(ChangeError::Refused(
                "Resource not accessible by integration".into()
            ))
        );
        let silent = draft_data(json!({ "convertPullRequestToDraft": null }));
        assert_eq!(
            answer(silent, &[], true),
            Err(ChangeError::Refused("GitHub gave no reason".into()))
        );
    }

    #[test]
    fn a_state_that_did_not_change_is_a_failure() {
        let unchanged = draft_data(json!({ "markPullRequestReadyForReview": {
            "pullRequest": { "isDraft": true } } }));
        assert!(matches!(
            answer(unchanged, &[], false),
            Err(ChangeError::Failed(_))
        ));
    }

    #[test]
    fn a_merge_body_names_the_method_and_the_head() {
        let body = MergeBody {
            merge_method: wire_name(MergeMethod::Squash),
            sha: HEAD_SHA,
        };
        assert_eq!(
            serde_json::to_value(body).unwrap(),
            json!({ "merge_method": "squash", "sha": HEAD_SHA })
        );
    }

    #[test]
    fn a_close_body_sets_the_state() {
        assert_eq!(
            serde_json::to_value(CloseBody { state: "closed" }).unwrap(),
            json!({ "state": "closed" })
        );
    }

    #[test]
    fn a_refused_merge_carries_githubs_reason() {
        let refused = GithubError::Http {
            status: 405,
            message: "Pull Request is not mergeable".into(),
        };
        assert_eq!(
            to_change_error(refused),
            ChangeError::Refused("Pull Request is not mergeable".into())
        );
        let moved_on = GithubError::Http {
            status: 409,
            message: "Head branch was modified".into(),
        };
        assert_eq!(
            to_change_error(moved_on),
            ChangeError::Refused("Head branch was modified".into())
        );
    }

    #[test]
    fn a_graphql_failure_is_a_refusal_and_a_server_error_may_have_changed() {
        assert_eq!(
            to_change_error(GithubError::GraphQl("Something broke".into())),
            ChangeError::Refused("Something broke".into())
        );
        let unclear = to_change_error(GithubError::Http {
            status: 502,
            message: "Bad Gateway".into(),
        });
        assert!(unclear.may_have_changed());
        assert!(matches!(
            to_change_error(GithubError::Unauthorized),
            ChangeError::Unauthorized(_)
        ));
    }
}
