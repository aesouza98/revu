//! Each listed pull request's required checks ([`RequiredCi`]), the CI value
//! the PR list sorts on.
//!
//! `isRequired` needs the pull request's number, so it can't be asked in the
//! search that finds the list: one more query asks it for the whole page,
//! one alias per pull request. Checks the base branch requires but that
//! haven't reported yet have no check run to mark as required, so they are
//! found from the branch's own settings: its rulesets through
//! `baseRef.rules`, and classic branch protection through the REST branch
//! endpoint, once per base branch (GraphQL's `branchProtectionRule` is null
//! without admin access; the REST endpoint answers anyone who can read).

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures::StreamExt;
use revu_github::{GithubError, GraphQlResponse};
use revu_kernel::{PullRequestRef, RepoName};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{GithubPullRequests, to_domain_error};
use crate::domain::{CiReading, CiStatus, RequiredCi, RequiredCiReport};
use crate::port::outbound::RequiredChecksReader;

/// Checks and statuses read per pull request. More than that is rare; the
/// value is unknown then, unless a required one already failed.
const CONTEXTS: u32 = 100;

/// Pull requests asked about in one query. The queries for a page go out
/// together, at most [`PARALLEL_QUERIES`] at a time. Measured with 50 pull
/// requests: two queries of 25 returned in half the time of one of 50
/// (1.15 s against 2.38 s) for the same rate-limit cost (2 points); five
/// of 10 cost 5 points for no further gain.
const CHUNK: usize = 25;

/// Checks queries in flight at once. A page (50 pull requests) needs two;
/// the cap holds if pages grow, as GitHub discourages many concurrent
/// requests.
const PARALLEL_QUERIES: usize = 2;

/// Base branches whose protection is read at once.
const PARALLEL_BRANCHES: usize = 8;

/// How long a base branch's protection is reused, across tabs and
/// refreshes: a change to a repository's required checks shows within it.
const PROTECTION_TTL: Duration = Duration::from_secs(5 * 60);

#[async_trait]
impl RequiredChecksReader for GithubPullRequests {
    async fn required_ci(&self, pull_requests: &[PullRequestRef]) -> RequiredCiReport {
        let mut report = RequiredCiReport::default();
        let mut read: Vec<(&PullRequestRef, PrChecks)> = Vec::new();
        let mut unread = 0;
        let mut why: Option<String> = None;
        // Handled in the order asked, so each answer meets its own batch and
        // the report keeps the pull requests' order.
        let chunks: Vec<&[PullRequestRef]> = pull_requests.chunks(CHUNK).collect();
        let mut answers: Vec<ChecksAnswer> = Vec::with_capacity(chunks.len());
        for group in chunks.chunks(PARALLEL_QUERIES) {
            answers.extend(
                futures::future::join_all(group.iter().map(|chunk| self.ask_checks(chunk))).await,
            );
        }
        for (&chunk, answer) in chunks.iter().zip(answers) {
            match answer {
                Ok(response) => {
                    for (i, id) in chunk.iter().enumerate() {
                        let checks = response
                            .data
                            .get(&format!("p{i}"))
                            .and_then(Option::as_ref)
                            .and_then(|repo| repo.get("pullRequest"))
                            .and_then(|node| {
                                serde_json::from_value::<PrChecks>(node.clone())
                                    .inspect_err(|error| {
                                        tracing::warn!(%id, %error, "unreadable required checks");
                                    })
                                    .ok()
                            });
                        match checks {
                            Some(checks) => read.push((id, checks)),
                            None => unread += 1,
                        }
                    }
                    if why.is_none() {
                        why = response
                            .errors
                            .first()
                            .map(|error| format!("GitHub said: {error}"));
                    }
                }
                Err(error) => {
                    let error = to_domain_error(error);
                    tracing::warn!(%error, "loading required checks failed");
                    unread += chunk.len();
                    why.get_or_insert_with(|| error.to_string());
                }
            }
        }

        let branches: BTreeSet<(RepoName, String)> = read
            .iter()
            .filter_map(|(id, checks)| Some((id.repo().clone(), checks.base_ref_name.clone()?)))
            .collect();
        // Read only the branches not read in the last few minutes.
        let now = Instant::now();
        let mut protections: HashMap<(RepoName, String), Protection> = HashMap::new();
        let mut to_read = Vec::new();
        for key in branches {
            match self.protections.get(&key, now) {
                Some(known) => {
                    protections.insert(key, known);
                }
                None => to_read.push(key),
            }
        }
        let reused = protections.len();
        let fresh: Vec<((RepoName, String), Protection)> = futures::stream::iter(to_read)
            .map(|(repo, branch)| async move {
                let protection = self.protection(&repo, &branch).await;
                ((repo, branch), protection)
            })
            .buffer_unordered(PARALLEL_BRANCHES)
            .collect()
            .await;
        tracing::debug!(reused, read = fresh.len(), "base branch protection");
        for (key, protection) in fresh {
            self.protections.put(&key, &protection, Instant::now());
            protections.insert(key, protection);
        }

        let mut unprotected_unknown = 0;
        for (id, checks) in read {
            let protection = checks
                .base_ref_name
                .clone()
                .and_then(|branch| protections.get(&(id.repo().clone(), branch)))
                .unwrap_or(&Protection::Unreadable);
            let all = all_checks(&checks);
            let required = required_ci(checks, protection);
            match required {
                Some(_) => {}
                None if *protection == Protection::Unreadable => unprotected_unknown += 1,
                None => unread += 1,
            }
            report
                .results
                .push((id.clone(), CiReading { required, all }));
        }
        if unread > 0 {
            let why = why.unwrap_or_else(|| "see the log".to_owned());
            report.warnings.push(format!(
                "required checks of {unread} pull request(s) could not be read ({why}); sorting by CI puts them last"
            ));
        }
        if unprotected_unknown > 0 {
            report.warnings.push(format!(
                "branch protection of {unprotected_unknown} pull request(s) could not be read, so a required check that hasn't reported can't be told; sorting by CI puts them last"
            ));
        }
        report
    }
}

/// One query's answer: each alias `p<i>`, or GitHub's error.
type ChecksAnswer = Result<GraphQlResponse<HashMap<String, Option<Value>>>, GithubError>;

impl GithubPullRequests {
    /// Ask about `chunk` in one query.
    async fn ask_checks(&self, chunk: &[PullRequestRef]) -> ChecksAnswer {
        let (query, variables) = query(chunk);
        self.client.graphql(&query, variables).await
    }

    /// The checks classic branch protection requires on `branch`. Read from
    /// the branch itself, which anyone who can read the repository may see.
    async fn protection(&self, repo: &RepoName, branch: &str) -> Protection {
        // Git allows none of these, and a URL reads `%2E%2E` as `..`.
        if matches!(branch, "" | "." | "..") {
            return Protection::Unreadable;
        }
        let path = format!(
            "/repos/{}/{}/branches/{}",
            segment(repo.owner()),
            segment(repo.name()),
            segment(branch)
        );
        match self.client.get::<Branch>(&path).await {
            Ok(branch) => branch.protection(),
            Err(error) => {
                let error = to_domain_error(error);
                tracing::warn!(%repo, %error, "reading branch protection failed");
                Protection::Unreadable
            }
        }
    }
}

/// `text` as one URL path segment: everything but unreserved characters is
/// percent-encoded, `/`, `?`, `#` and `..` included, so a branch name can't
/// reach another endpoint.
fn segment(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// A base branch: its repository and name.
type BranchKey = (RepoName, String);

/// Base branches' classic protection, as last read. Only what was read is
/// kept: a branch that couldn't be read is asked again next time. An expired
/// entry stays until it's read again; there are only as many as base
/// branches seen in one run.
#[derive(Debug, Default)]
pub(super) struct ProtectionCache {
    entries: Mutex<HashMap<BranchKey, (Instant, Vec<RequiredCheck>)>>,
}

impl ProtectionCache {
    /// The protection read less than [`PROTECTION_TTL`] before `now`.
    fn get(&self, key: &BranchKey, now: Instant) -> Option<Protection> {
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let (read_at, checks) = entries.get(key)?;
        (now.saturating_duration_since(*read_at) < PROTECTION_TTL)
            .then(|| Protection::Read(checks.clone()))
    }

    /// Keep what was read at `now`; forget a branch that couldn't be read.
    fn put(&self, key: &BranchKey, protection: &Protection, now: Instant) {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        match protection {
            Protection::Read(checks) => {
                entries.insert(key.clone(), (now, checks.clone()));
            }
            Protection::Unreadable => {
                entries.remove(key);
            }
        }
    }
}

/// What classic branch protection requires of a base branch.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Protection {
    /// Its required checks; none when the branch isn't protected or
    /// protection requires no checks.
    Read(Vec<RequiredCheck>),
    /// Couldn't be read: a required check that hasn't reported can't be
    /// told from none being required.
    Unreadable,
}

/// One alias per pull request, `p<i>`; owner, name and number go in as
/// variables, not query text.
fn query(prs: &[PullRequestRef]) -> (String, Value) {
    let mut parameters = Vec::new();
    let mut fields = Vec::new();
    let mut variables = serde_json::Map::new();
    for (i, id) in prs.iter().enumerate() {
        parameters.push(format!("$o{i}: String!, $r{i}: String!, $n{i}: Int!"));
        fields.push(format!(
            "p{i}: repository(owner: $o{i}, name: $r{i}) {{ pullRequest(number: $n{i}) {{
  baseRefName
  baseRef {{ rules(first: 50) {{ nodes {{ type parameters {{
    ... on RequiredStatusChecksParameters {{ requiredStatusChecks {{ context integrationId }} }}
  }} }} }} }}
  commits(last: 1) {{ nodes {{ commit {{ statusCheckRollup {{ contexts(first: {CONTEXTS}) {{
    totalCount
    nodes {{
      __typename
      ... on CheckRun {{ name status conclusion isRequired(pullRequestNumber: $n{i}) checkSuite {{ app {{ databaseId }} }} }}
      ... on StatusContext {{ context state isRequired(pullRequestNumber: $n{i}) }}
    }}
  }} }} }} }} }}
}} }}"
        ));
        variables.insert(format!("o{i}"), json!(id.repo().owner()));
        variables.insert(format!("r{i}"), json!(id.repo().name()));
        variables.insert(format!("n{i}"), json!(id.number()));
    }
    let query = format!(
        "query({}) {{\n{}\n}}",
        parameters.join(", "),
        fields.join("\n")
    );
    (query, Value::Object(variables))
}

/// Every check's verdict, for display only (see [`CiStatus`]), as GitHub's
/// rollup gives it: failed if any failed, running if any is running, passed
/// if all passed. `None` with no checks, or when some weren't read and none
/// of those read failed or is running.
fn all_checks(pr: &PrChecks) -> Option<CiStatus> {
    let rollup = pr
        .commits
        .nodes
        .iter()
        .flatten()
        .last()?
        .commit
        .status_check_rollup
        .as_ref()?;
    let states: Vec<State> = rollup
        .contexts
        .nodes
        .iter()
        .flatten()
        .map(Context::state)
        .collect();
    let truncated = rollup.contexts.total_count > states.len();
    if states.contains(&State::Failed) {
        Some(CiStatus::Failed)
    } else if states.contains(&State::Running) {
        Some(CiStatus::Running)
    } else if truncated || states.is_empty() {
        None
    } else {
        Some(CiStatus::Passed)
    }
}

/// The required checks' verdict; `None` when it can't be told.
///
/// A check counts as required when GitHub says so (`isRequired`) or when it
/// matches a required check of the base branch's rulesets or classic
/// protection, by name and, if the rule names one, by the app that must
/// report it. A required check with nothing reported yet is running: missing
/// is never passed. When classic protection couldn't be read, a missing
/// check can't be seen, so only failed and running are told.
fn required_ci(pr: PrChecks, protection: &Protection) -> Option<RequiredCi> {
    let mut expected: Vec<RequiredCheck> = pr
        .base_ref
        .map(|base| base.rules.nodes)
        .unwrap_or_default()
        .into_iter()
        .flatten()
        .filter(|rule| rule.kind == "REQUIRED_STATUS_CHECKS")
        .filter_map(|rule| rule.parameters)
        .flat_map(|parameters| parameters.required_status_checks.unwrap_or_default())
        .collect();
    if let Protection::Read(classic) = protection {
        expected.extend(classic.iter().cloned());
    }
    let contexts = pr
        .commits
        .nodes
        .into_iter()
        .flatten()
        .last()
        .and_then(|node| node.commit.status_check_rollup)
        .map(|rollup| rollup.contexts);
    let (total, contexts): (usize, Vec<Context>) = match contexts {
        Some(contexts) => (
            contexts.total_count,
            contexts.nodes.into_iter().flatten().collect(),
        ),
        None => (0, Vec::new()),
    };
    let truncated = total > contexts.len();

    let matches = |check: &RequiredCheck, context: &Context| {
        context.name() == Some(check.context.as_str())
            && check
                .integration_id
                .is_none_or(|app| context.app_id() == Some(app))
    };
    let required: Vec<&Context> = contexts
        .iter()
        .filter(|context| {
            context.is_required() || expected.iter().any(|check| matches(check, context))
        })
        .collect();
    let missing = expected
        .iter()
        .any(|check| !contexts.iter().any(|context| matches(check, context)));

    let states: Vec<State> = required.iter().map(|context| context.state()).collect();
    if states.contains(&State::Failed) {
        Some(RequiredCi::Failed)
    } else if states.contains(&State::Running) || (missing && !truncated) {
        Some(RequiredCi::Running)
    } else if truncated || *protection == Protection::Unreadable {
        // A required check may be among those not read, or not known.
        None
    } else if required.is_empty() {
        Some(RequiredCi::NoneRequired)
    } else {
        Some(RequiredCi::Passed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Passed,
    Failed,
    Running,
}

// --- GitHub payloads (private to this adapter) ---

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrChecks {
    base_ref_name: Option<String>,
    base_ref: Option<BaseRef>,
    commits: Commits,
}

#[derive(Deserialize)]
struct BaseRef {
    rules: Rules,
}

#[derive(Deserialize)]
struct Rules {
    nodes: Vec<Option<Rule>>,
}

#[derive(Deserialize)]
struct Rule {
    #[serde(rename = "type")]
    kind: String,
    parameters: Option<RuleParameters>,
}

/// Other rules' parameters arrive as `{}`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RuleParameters {
    required_status_checks: Option<Vec<RequiredCheck>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequiredCheck {
    context: String,
    integration_id: Option<i64>,
}

/// `GET /repos/{owner}/{repo}/branches/{branch}`, the parts read.
#[derive(Deserialize)]
struct Branch {
    protected: bool,
    protection: Option<BranchProtection>,
}

#[derive(Deserialize)]
struct BranchProtection {
    required_status_checks: Option<ClassicChecks>,
}

#[derive(Deserialize)]
struct ClassicChecks {
    enforcement_level: Option<String>,
    #[serde(default)]
    checks: Vec<ClassicCheck>,
    /// The names alone; older answers have only these.
    #[serde(default)]
    contexts: Vec<String>,
}

#[derive(Deserialize)]
struct ClassicCheck {
    context: String,
    app_id: Option<i64>,
}

impl Branch {
    fn protection(self) -> Protection {
        if !self.protected {
            return Protection::Read(Vec::new());
        }
        // Protected, but its settings weren't shown to us.
        let Some(protection) = self.protection else {
            return Protection::Unreadable;
        };
        let Some(checks) = protection.required_status_checks else {
            return Protection::Read(Vec::new());
        };
        if checks.enforcement_level.as_deref() == Some("off") {
            return Protection::Read(Vec::new());
        }
        let required = if checks.checks.is_empty() {
            checks
                .contexts
                .into_iter()
                .map(|context| RequiredCheck {
                    context,
                    integration_id: None,
                })
                .collect()
        } else {
            checks
                .checks
                .into_iter()
                .map(|check| RequiredCheck {
                    context: check.context,
                    // No app, or -1, means any app may report it.
                    integration_id: check.app_id.filter(|&app| app > 0),
                })
                .collect()
        };
        Protection::Read(required)
    }
}

#[derive(Deserialize)]
struct Commits {
    nodes: Vec<Option<CommitNode>>,
}

#[derive(Deserialize)]
struct CommitNode {
    commit: Commit,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Commit {
    status_check_rollup: Option<Rollup>,
}

#[derive(Deserialize)]
struct Rollup {
    contexts: Contexts,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Contexts {
    total_count: usize,
    nodes: Vec<Option<Context>>,
}

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum Context {
    #[serde(rename_all = "camelCase")]
    CheckRun {
        name: String,
        status: String,
        conclusion: Option<String>,
        is_required: bool,
        check_suite: Option<CheckSuite>,
    },
    #[serde(rename_all = "camelCase")]
    StatusContext {
        context: String,
        state: String,
        is_required: bool,
    },
}

#[derive(Deserialize)]
struct CheckSuite {
    app: Option<App>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct App {
    database_id: Option<i64>,
}

impl Context {
    fn name(&self) -> Option<&str> {
        match self {
            Self::CheckRun { name, .. } => Some(name),
            Self::StatusContext { context, .. } => Some(context),
        }
    }

    fn is_required(&self) -> bool {
        match self {
            Self::CheckRun { is_required, .. } | Self::StatusContext { is_required, .. } => {
                *is_required
            }
        }
    }

    /// The app that reported a check run; statuses have none.
    fn app_id(&self) -> Option<i64> {
        match self {
            Self::CheckRun { check_suite, .. } => check_suite.as_ref()?.app.as_ref()?.database_id,
            Self::StatusContext { .. } => None,
        }
    }

    /// As branch protection reads them: neutral and skipped pass. Anything
    /// unknown is running, so it's never taken as passed.
    fn state(&self) -> State {
        match self {
            Self::CheckRun {
                status, conclusion, ..
            } => match (status.as_str(), conclusion.as_deref()) {
                ("COMPLETED", Some("SUCCESS" | "NEUTRAL" | "SKIPPED")) => State::Passed,
                (
                    "COMPLETED",
                    Some(
                        "FAILURE" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED"
                        | "STARTUP_FAILURE" | "STALE",
                    ),
                ) => State::Failed,
                _ => State::Running,
            },
            Self::StatusContext { state, .. } => match state.as_str() {
                "SUCCESS" => State::Passed,
                "FAILURE" | "ERROR" => State::Failed,
                _ => State::Running,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACTIONS: i64 = 15368;

    /// The verdict where the base branch has no classic protection.
    fn verdict(pr: PrChecks) -> Option<RequiredCi> {
        required_ci(pr, &Protection::Read(Vec::new()))
    }

    fn classic(checks: &[(&str, Option<i64>)]) -> Protection {
        Protection::Read(
            checks
                .iter()
                .map(|&(context, app)| RequiredCheck {
                    context: context.to_owned(),
                    integration_id: app,
                })
                .collect(),
        )
    }

    fn check(name: &str, conclusion: Option<&str>, required: bool, app: i64) -> Value {
        json!({
            "__typename": "CheckRun",
            "name": name,
            "status": if conclusion.is_some() { "COMPLETED" } else { "IN_PROGRESS" },
            "conclusion": conclusion,
            "isRequired": required,
            "checkSuite": { "app": { "databaseId": app } },
        })
    }

    fn status(context: &str, state: &str, required: bool) -> Value {
        json!({ "__typename": "StatusContext", "context": context, "state": state, "isRequired": required })
    }

    /// A pull request with these checks; `rules` are the base branch's
    /// required checks, as `(context, app)`.
    fn pr(contexts: Vec<Value>, rules: &[(&str, Option<i64>)]) -> PrChecks {
        pr_with_total(contexts.len(), contexts, rules)
    }

    fn pr_with_total(
        total: usize,
        contexts: Vec<Value>,
        rules: &[(&str, Option<i64>)],
    ) -> PrChecks {
        let required: Vec<Value> = rules
            .iter()
            .map(|(context, app)| json!({ "context": context, "integrationId": app }))
            .collect();
        serde_json::from_value(json!({
            "baseRef": { "rules": { "nodes": [
                { "type": "DELETION", "parameters": null },
                { "type": "PULL_REQUEST", "parameters": {} },
                { "type": "REQUIRED_STATUS_CHECKS", "parameters": { "requiredStatusChecks": required } },
            ] } },
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": {
                "contexts": { "totalCount": total, "nodes": contexts }
            } } }] },
        }))
        .unwrap()
    }

    #[test]
    fn a_forks_passing_check_that_isnt_required_changes_nothing() {
        // The fork's own workflow passed; the required `ci` failed.
        let failed = pr(
            vec![
                check("ci", Some("FAILURE"), true, ACTIONS),
                check("looks-good", Some("SUCCESS"), false, ACTIONS),
            ],
            &[("ci", Some(ACTIONS))],
        );
        assert_eq!(verdict(failed), Some(RequiredCi::Failed));
        // Only the fork's check has run: the required one hasn't reported.
        let waiting = pr(
            vec![check("looks-good", Some("SUCCESS"), false, ACTIONS)],
            &[("ci", Some(ACTIONS))],
        );
        assert_eq!(verdict(waiting), Some(RequiredCi::Running));
    }

    #[test]
    fn a_required_check_from_another_app_doesnt_count() {
        // A check named like the required one, from an app the rule doesn't name.
        let spoofed = pr(
            vec![check("ci", Some("SUCCESS"), false, 999)],
            &[("ci", Some(ACTIONS))],
        );
        assert_eq!(verdict(spoofed), Some(RequiredCi::Running));
    }

    #[test]
    fn every_required_check_must_pass() {
        let passed = pr(
            vec![
                check("ci", Some("SUCCESS"), true, ACTIONS),
                check("lint", Some("SKIPPED"), true, ACTIONS),
                status("deploy/preview", "SUCCESS", true),
                check("optional", Some("FAILURE"), false, ACTIONS),
            ],
            &[],
        );
        assert_eq!(verdict(passed), Some(RequiredCi::Passed));
        let running = pr(
            vec![
                check("ci", Some("SUCCESS"), true, ACTIONS),
                check("lint", None, true, ACTIONS),
            ],
            &[],
        );
        assert_eq!(verdict(running), Some(RequiredCi::Running));
        let errored = pr(vec![status("deploy", "ERROR", true)], &[]);
        assert_eq!(verdict(errored), Some(RequiredCi::Failed));
        let pending = pr(vec![status("deploy", "PENDING", true)], &[]);
        assert_eq!(verdict(pending), Some(RequiredCi::Running));
    }

    #[test]
    fn rules_name_checks_that_github_marks_as_required_too() {
        // `isRequired` alone (branch protection), and a rule alone.
        let protected = pr(vec![check("ci", Some("SUCCESS"), true, ACTIONS)], &[]);
        assert_eq!(verdict(protected), Some(RequiredCi::Passed));
        let ruled = pr(
            vec![check("ci", Some("CANCELLED"), false, ACTIONS)],
            &[("ci", None)],
        );
        assert_eq!(verdict(ruled), Some(RequiredCi::Failed));
    }

    #[test]
    fn nothing_required_is_its_own_value() {
        let none = pr(vec![check("ci", Some("SUCCESS"), false, ACTIONS)], &[]);
        assert_eq!(verdict(none), Some(RequiredCi::NoneRequired));
        let no_checks: PrChecks = serde_json::from_value(json!({
            "baseRef": null,
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": null } }] },
        }))
        .unwrap();
        assert_eq!(verdict(no_checks), Some(RequiredCi::NoneRequired));
    }

    #[test]
    fn checks_not_read_make_it_unknown_unless_one_failed() {
        let partial = pr_with_total(150, vec![check("ci", Some("SUCCESS"), true, ACTIONS)], &[]);
        assert_eq!(verdict(partial), None);
        let failed = pr_with_total(150, vec![check("ci", Some("FAILURE"), true, ACTIONS)], &[]);
        assert_eq!(verdict(failed), Some(RequiredCi::Failed));
    }

    #[test]
    fn every_check_gives_the_dimmed_status() {
        let all = |contexts: Vec<Value>| all_checks(&pr(contexts, &[]));
        // Not required, still counted: this is the display-only status.
        let passed = all(vec![
            check("lint", Some("SUCCESS"), false, ACTIONS),
            check("docs", Some("SKIPPED"), false, ACTIONS),
            status("deploy", "SUCCESS", false),
        ]);
        assert_eq!(passed, Some(CiStatus::Passed));
        let running = all(vec![
            check("lint", Some("SUCCESS"), false, ACTIONS),
            status("deploy", "PENDING", false),
        ]);
        assert_eq!(running, Some(CiStatus::Running));
        let failed = all(vec![
            check("lint", None, false, ACTIONS),
            check("test", Some("FAILURE"), false, ACTIONS),
        ]);
        assert_eq!(failed, Some(CiStatus::Failed));
        assert_eq!(all(vec![]), None);
        // Some not read: only a failure or a running check is told.
        let partial = |state| {
            all_checks(&pr_with_total(
                150,
                vec![check("ci", state, false, ACTIONS)],
                &[],
            ))
        };
        assert_eq!(partial(Some("SUCCESS")), None);
        assert_eq!(partial(Some("FAILURE")), Some(CiStatus::Failed));
        assert_eq!(partial(None), Some(CiStatus::Running));
        let no_rollup: PrChecks = serde_json::from_value(json!({
            "baseRef": null,
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": null } }] },
        }))
        .unwrap();
        assert_eq!(all_checks(&no_rollup), None);
    }

    #[test]
    fn unknown_states_are_never_passed() {
        let odd = pr(vec![check("ci", Some("SOMETHING_NEW"), true, ACTIONS)], &[]);
        assert_eq!(verdict(odd), Some(RequiredCi::Running));
        let odd = pr(vec![status("ci", "SOMETHING_NEW", true)], &[]);
        assert_eq!(verdict(odd), Some(RequiredCi::Running));
    }

    #[test]
    fn classic_protections_missing_check_is_running_never_passed() {
        // Classic protection requires `build`, which hasn't reported; the
        // other required check passed.
        let waiting = || pr(vec![check("lint", Some("SUCCESS"), true, ACTIONS)], &[]);
        let build = classic(&[("build", None), ("lint", None)]);
        assert_eq!(required_ci(waiting(), &build), Some(RequiredCi::Running));
        // Reported by the app classic protection names: it counts.
        let reported = pr(
            vec![
                check("lint", Some("SUCCESS"), true, ACTIONS),
                check("build", Some("SUCCESS"), false, ACTIONS),
            ],
            &[],
        );
        let from_actions = classic(&[("build", Some(ACTIONS))]);
        assert_eq!(
            required_ci(reported, &from_actions),
            Some(RequiredCi::Passed)
        );
        // From another app: it doesn't.
        let spoofed = pr(vec![check("build", Some("SUCCESS"), false, 999)], &[]);
        assert_eq!(
            required_ci(spoofed, &from_actions),
            Some(RequiredCi::Running)
        );
    }

    #[test]
    fn unreadable_protection_tells_only_failed_and_running() {
        let unreadable = Protection::Unreadable;
        let passed = pr(vec![check("lint", Some("SUCCESS"), true, ACTIONS)], &[]);
        assert_eq!(required_ci(passed, &unreadable), None);
        let none = pr(vec![check("lint", Some("SUCCESS"), false, ACTIONS)], &[]);
        assert_eq!(required_ci(none, &unreadable), None);
        let failed = pr(vec![check("lint", Some("FAILURE"), true, ACTIONS)], &[]);
        assert_eq!(required_ci(failed, &unreadable), Some(RequiredCi::Failed));
        let running = pr(vec![check("lint", None, true, ACTIONS)], &[]);
        assert_eq!(required_ci(running, &unreadable), Some(RequiredCi::Running));
    }

    #[test]
    fn the_branch_endpoint_gives_classic_protections_checks() {
        let branch = |value: Value| {
            serde_json::from_value::<Branch>(value)
                .unwrap()
                .protection()
        };
        assert_eq!(branch(json!({ "protected": false })), classic(&[]));
        // Protected, but the settings weren't shown.
        assert_eq!(branch(json!({ "protected": true })), Protection::Unreadable);
        let off = json!({ "protected": true, "protection": { "required_status_checks": {
            "enforcement_level": "off", "checks": [], "contexts": [] } } });
        assert_eq!(branch(off), classic(&[]));
        let checks = json!({ "protected": true, "protection": { "required_status_checks": {
            "enforcement_level": "non_admins",
            "checks": [
                { "context": "build", "app_id": 15368 },
                { "context": "lint", "app_id": null },
                { "context": "docs", "app_id": -1 },
            ],
            "contexts": ["build", "lint", "docs"] } } });
        assert_eq!(
            branch(checks),
            classic(&[("build", Some(ACTIONS)), ("lint", None), ("docs", None)])
        );
        let names_only = json!({ "protected": true, "protection": { "required_status_checks": {
            "enforcement_level": "everyone", "contexts": ["build"] } } });
        assert_eq!(branch(names_only), classic(&[("build", None)]));
    }

    #[test]
    fn protection_is_reused_for_a_few_minutes_and_only_when_read() {
        let cache = ProtectionCache::default();
        let key = ("acme/api".parse::<RepoName>().unwrap(), "main".to_owned());
        let read_at = Instant::now();
        let build = classic(&[("build", Some(ACTIONS))]);
        assert_eq!(cache.get(&key, read_at), None);
        cache.put(&key, &build, read_at);
        assert_eq!(cache.get(&key, read_at), Some(build.clone()));
        let later = |secs| read_at + Duration::from_secs(secs);
        assert_eq!(cache.get(&key, later(299)), Some(build.clone()));
        assert_eq!(cache.get(&key, later(300)), None, "expired");
        // Another branch of the same repository is its own entry.
        let other = (key.0.clone(), "release".to_owned());
        assert_eq!(cache.get(&other, read_at), None);
        // A branch that couldn't be read is forgotten, not kept as unreadable.
        cache.put(&key, &Protection::Unreadable, read_at);
        assert_eq!(cache.get(&key, read_at), None);
    }

    #[test]
    fn a_branch_name_stays_one_path_segment() {
        assert_eq!(segment("main"), "main");
        assert_eq!(segment("release-1.2_x~"), "release-1%2E2_x~");
        assert_eq!(segment("feat/x?y=1#z"), "feat%2Fx%3Fy%3D1%23z");
        assert_eq!(segment("../../user"), "%2E%2E%2F%2E%2E%2Fuser");
        assert_eq!(segment("café"), "caf%C3%A9");
    }

    #[test]
    fn the_query_passes_names_as_variables() {
        let in_repo =
            |repo: &str, number| PullRequestRef::new(repo.parse().unwrap(), number).unwrap();
        let prs = [in_repo("acme/api", 7), in_repo("acme/web", 9)];
        let (query, variables) = query(&prs);
        assert!(
            query.contains("p1: repository(owner: $o1, name: $r1)"),
            "{query}"
        );
        assert!(
            query.contains("isRequired(pullRequestNumber: $n0)"),
            "{query}"
        );
        assert!(!query.contains("acme"), "{query}");
        assert_eq!(variables["o1"], "acme");
        assert_eq!(variables["r1"], "web");
        assert_eq!(variables["n1"], 9);
    }
}
