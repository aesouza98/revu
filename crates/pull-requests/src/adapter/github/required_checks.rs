//! Each listed pull request's required checks ([`RequiredCi`]), the CI value
//! the PR list sorts on.
//!
//! `isRequired` needs the pull request's number, so it can't be asked in the
//! search that finds the list: one more query asks it for the whole page,
//! one alias per pull request. Checks the base branch's rulesets require but
//! that haven't reported yet are found through `baseRef.rules`: they have no
//! check run to mark as required.

use std::collections::HashMap;

use async_trait::async_trait;
use revu_kernel::PullRequestRef;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{GithubPullRequests, to_domain_error};
use crate::domain::{RequiredCi, RequiredCiReport};
use crate::port::outbound::RequiredChecksReader;

/// Checks and statuses read per pull request. More than that is rare; the
/// value is unknown then, unless a required one already failed.
const CONTEXTS: u32 = 100;

/// Pull requests asked about in one query.
const CHUNK: usize = 50;

#[async_trait]
impl RequiredChecksReader for GithubPullRequests {
    async fn required_ci(&self, pull_requests: &[PullRequestRef]) -> RequiredCiReport {
        let mut report = RequiredCiReport::default();
        for chunk in pull_requests.chunks(CHUNK) {
            let (query, variables) = query(chunk);
            match self
                .client
                .graphql::<HashMap<String, Option<Value>>>(&query, variables)
                .await
            {
                Ok(response) => {
                    let mut unread = 0;
                    for (i, id) in chunk.iter().enumerate() {
                        let ci = response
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
                            })
                            .and_then(required_ci);
                        match ci {
                            Some(ci) => report.results.push((id.clone(), ci)),
                            None => unread += 1,
                        }
                    }
                    if unread > 0 {
                        let why = response.errors.first().map_or_else(
                            || "see the log".to_owned(),
                            |error| format!("GitHub said: {error}"),
                        );
                        report.warnings.push(format!(
                            "required checks of {unread} pull request(s) could not be read ({why}); sorting by CI puts them last"
                        ));
                    }
                }
                Err(error) => {
                    let error = to_domain_error(error);
                    tracing::warn!(%error, "loading required checks failed");
                    report.warnings.push(format!(
                        "required checks could not be read ({error}); sorting by CI puts these pull requests last"
                    ));
                }
            }
        }
        report
    }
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

/// The required checks' verdict; `None` when it can't be told.
///
/// A check counts as required when GitHub says so (`isRequired`) or when it
/// matches a ruleset's required check, by name and, if the rule names one,
/// by the app that must report it. A required check from the rules with
/// nothing reported yet is running: missing is never passed.
fn required_ci(pr: PrChecks) -> Option<RequiredCi> {
    let expected: Vec<RequiredCheck> = pr
        .base_ref
        .map(|base| base.rules.nodes)
        .unwrap_or_default()
        .into_iter()
        .flatten()
        .filter(|rule| rule.kind == "REQUIRED_STATUS_CHECKS")
        .filter_map(|rule| rule.parameters)
        .flat_map(|parameters| parameters.required_status_checks.unwrap_or_default())
        .collect();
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
    } else if truncated {
        // A required check may be among those not read.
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequiredCheck {
    context: String,
    integration_id: Option<i64>,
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
        assert_eq!(required_ci(failed), Some(RequiredCi::Failed));
        // Only the fork's check has run: the required one hasn't reported.
        let waiting = pr(
            vec![check("looks-good", Some("SUCCESS"), false, ACTIONS)],
            &[("ci", Some(ACTIONS))],
        );
        assert_eq!(required_ci(waiting), Some(RequiredCi::Running));
    }

    #[test]
    fn a_required_check_from_another_app_doesnt_count() {
        // A check named like the required one, from an app the rule doesn't name.
        let spoofed = pr(
            vec![check("ci", Some("SUCCESS"), false, 999)],
            &[("ci", Some(ACTIONS))],
        );
        assert_eq!(required_ci(spoofed), Some(RequiredCi::Running));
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
        assert_eq!(required_ci(passed), Some(RequiredCi::Passed));
        let running = pr(
            vec![
                check("ci", Some("SUCCESS"), true, ACTIONS),
                check("lint", None, true, ACTIONS),
            ],
            &[],
        );
        assert_eq!(required_ci(running), Some(RequiredCi::Running));
        let errored = pr(vec![status("deploy", "ERROR", true)], &[]);
        assert_eq!(required_ci(errored), Some(RequiredCi::Failed));
        let pending = pr(vec![status("deploy", "PENDING", true)], &[]);
        assert_eq!(required_ci(pending), Some(RequiredCi::Running));
    }

    #[test]
    fn rules_name_checks_that_github_marks_as_required_too() {
        // `isRequired` alone (branch protection), and a rule alone.
        let protected = pr(vec![check("ci", Some("SUCCESS"), true, ACTIONS)], &[]);
        assert_eq!(required_ci(protected), Some(RequiredCi::Passed));
        let ruled = pr(
            vec![check("ci", Some("CANCELLED"), false, ACTIONS)],
            &[("ci", None)],
        );
        assert_eq!(required_ci(ruled), Some(RequiredCi::Failed));
    }

    #[test]
    fn nothing_required_is_its_own_value() {
        let none = pr(vec![check("ci", Some("SUCCESS"), false, ACTIONS)], &[]);
        assert_eq!(required_ci(none), Some(RequiredCi::NoneRequired));
        let no_checks: PrChecks = serde_json::from_value(json!({
            "baseRef": null,
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": null } }] },
        }))
        .unwrap();
        assert_eq!(required_ci(no_checks), Some(RequiredCi::NoneRequired));
    }

    #[test]
    fn checks_not_read_make_it_unknown_unless_one_failed() {
        let partial = pr_with_total(150, vec![check("ci", Some("SUCCESS"), true, ACTIONS)], &[]);
        assert_eq!(required_ci(partial), None);
        let failed = pr_with_total(150, vec![check("ci", Some("FAILURE"), true, ACTIONS)], &[]);
        assert_eq!(required_ci(failed), Some(RequiredCi::Failed));
    }

    #[test]
    fn unknown_states_are_never_passed() {
        let odd = pr(vec![check("ci", Some("SOMETHING_NEW"), true, ACTIONS)], &[]);
        assert_eq!(required_ci(odd), Some(RequiredCi::Running));
        let odd = pr(vec![status("ci", "SOMETHING_NEW", true)], &[]);
        assert_eq!(required_ci(odd), Some(RequiredCi::Running));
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
