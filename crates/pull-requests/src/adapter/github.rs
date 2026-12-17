//! GitHub implementation of the outbound ports, using the GraphQL search API
//! (and, for *My repos*, the repositories I collaborate on).

use std::collections::HashMap;

use async_trait::async_trait;
use jiff::Timestamp;
use revu_github::{GithubClient, GithubError, WEB_HOST};
use revu_kernel::{PullRequestRef, RepoName, WebUrl};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::domain::{
    CiStatus, DELETED_ACCOUNT, Favourites, InboxFilter, InboxPage, PullRequestError,
    PullRequestSummary, ReviewDecision,
};
use crate::port::outbound::PullRequestFinder;

/// How many pull requests one inbox tab shows.
const PAGE_SIZE: u32 = 50;

/// How many repositories I collaborate on *My repos* looks in: the most
/// recently pushed. Repositories I own are searched, without a limit.
const COLLABORATOR_REPOS: u32 = 50;

const SEARCH_QUERY: &str = "
query($q: String!, $first: Int!) {
  search(query: $q, type: ISSUE, first: $first) {
    issueCount
    nodes { ...PrFields }
  }
}";

/// Open pull requests in the repositories I collaborate on (search can't
/// name them). Each repository returns its newest [`PAGE_SIZE`], so the
/// newest [`PAGE_SIZE`] of all of them are always among the results.
///
/// Listing repositories is slow: for those I own, a search is several times
/// faster (live, 1.7 s against 4-10 s with 50 repositories), and has no
/// limit. Someone who collaborates on many busy repositories still pays
/// that (about 25 rate-limit points a load, mostly CI status); fine while
/// loads are manual. If they ever repeat on their own, load CI for the
/// shown pull requests only (`nodes(ids:)`, about 1.4 s for 50).
const COLLABORATOR_QUERY: &str = "
query($repos: Int!, $first: Int!) {
  viewer {
    repositories(
      first: $repos
      affiliations: [COLLABORATOR]
      orderBy: { field: PUSHED_AT, direction: DESC }
    ) {
      totalCount
      nodes {
        isArchived
        pullRequests(states: OPEN, first: $first, orderBy: { field: UPDATED_AT, direction: DESC }) {
          totalCount
          nodes { ...PrFields }
        }
      }
    }
  }
}";

const PR_FIELDS: &str = "
fragment PrFields on PullRequest {
  number title isDraft updatedAt additions deletions reviewDecision
  author { login }
  repository { nameWithOwner }
  commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
}";

#[derive(Debug, Clone)]
pub struct GithubPullRequests {
    pub(super) client: GithubClient,
}

impl GithubPullRequests {
    pub fn new(client: GithubClient) -> Self {
        Self { client }
    }
}

#[async_trait]
impl PullRequestFinder for GithubPullRequests {
    async fn find(&self, filter: InboxFilter) -> Result<InboxPage, PullRequestError> {
        if filter == InboxFilter::MyRepos {
            let (owned, collaborating) =
                futures::try_join!(self.search(OWNED_REPOS_QUERY), self.collaborator_repos())?;
            return Ok(merge(owned, collaborating));
        }
        let Some(query) = search_query(filter) else {
            return Err(PullRequestError::Provider(
                "favourites are found with their list".into(),
            ));
        };
        self.search(&query).await
    }

    async fn find_favourites(
        &self,
        favourites: &Favourites,
    ) -> Result<InboxPage, PullRequestError> {
        let query = favourites_query(favourites);
        let (mut page, missing) =
            futures::try_join!(self.search(&query), self.missing(favourites))?;
        // What I asked for but can't see comes first: it explains an empty
        // or short list.
        page.warnings.splice(0..0, missing);
        Ok(page)
    }
}

impl GithubPullRequests {
    async fn search(&self, query: &str) -> Result<InboxPage, PullRequestError> {
        let variables = json!({ "q": query, "first": PAGE_SIZE });
        let response = self
            .client
            .graphql::<SearchData>(&format!("{SEARCH_QUERY}{PR_FIELDS}"), variables)
            .await
            .map_err(to_domain_error)?;
        Ok(page_from_search(response.data.search, response.errors))
    }

    /// Search ignores names it doesn't know, so each favourite is looked
    /// up: one warning per favourite that isn't there, or can't be seen.
    async fn missing(&self, favourites: &Favourites) -> Result<Vec<String>, PullRequestError> {
        let (query, variables) = lookup_query(favourites);
        let response = self
            .client
            .graphql::<HashMap<String, Option<Value>>>(&query, variables)
            .await
            .map_err(to_domain_error)?;
        // GitHub's own errors say the same as these, less plainly.
        Ok(missing_favourites(favourites, &response.data))
    }

    async fn collaborator_repos(&self) -> Result<InboxPage, PullRequestError> {
        let variables = json!({ "repos": COLLABORATOR_REPOS, "first": PAGE_SIZE });
        let response = self
            .client
            .graphql::<ViewerData>(&format!("{COLLABORATOR_QUERY}{PR_FIELDS}"), variables)
            .await
            .map_err(to_domain_error)?;
        Ok(page_from_repositories(
            response.data.viewer.repositories,
            response.errors,
        ))
    }
}

/// One page from two: the newest [`PAGE_SIZE`] of both, every match
/// counted, every warning kept once.
fn merge(a: InboxPage, b: InboxPage) -> InboxPage {
    let mut pull_requests = a.pull_requests;
    pull_requests.extend(b.pull_requests);
    pull_requests.sort_by_key(|pr| std::cmp::Reverse(pr.updated_at));
    pull_requests.truncate(PAGE_SIZE as usize);
    let mut warnings = a.warnings;
    for warning in b.warnings {
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
    InboxPage {
        pull_requests,
        total_matches: a.total_matches + b.total_matches,
        warnings,
    }
}

/// Build the page, keeping what couldn't be shown visible: GitHub's errors
/// (e.g. SSO-protected organizations) become warnings, and `total_matches`
/// keeps the full count when results were cut at [`PAGE_SIZE`] or skipped.
fn page_from_search(results: SearchResults, errors: Vec<String>) -> InboxPage {
    let fetched = results.nodes.len();
    // GitHub returns `null` for a result it won't show and says why in
    // `errors`; any other result we drop needs a warning of its own.
    let hidden = if errors.is_empty() {
        0
    } else {
        results.nodes.iter().filter(|node| node.is_null()).count()
    };
    let pull_requests: Vec<_> = results
        .nodes
        .into_iter()
        .filter_map(summary_from_node)
        .collect();

    let mut warnings: Vec<String> = Vec::new();
    for error in errors {
        if !warnings.contains(&error) {
            warnings.push(error);
        }
    }
    let skipped = fetched - pull_requests.len() - hidden;
    if skipped > 0 {
        warnings.push(format!(
            "{skipped} result(s) could not be read; see the log"
        ));
    }

    InboxPage {
        total_matches: results.issue_count.max(fetched),
        pull_requests,
        warnings,
    }
}

/// The newest [`PAGE_SIZE`] open pull requests across the repositories I
/// collaborate on. Archived ones are left out, as the search filters do.
/// What couldn't be shown gets a warning, as on a search page: GitHub's
/// errors, results that couldn't be read, and repositories past
/// [`COLLABORATOR_REPOS`].
fn page_from_repositories(repos: Repositories, errors: Vec<String>) -> InboxPage {
    let looked_in = repos.nodes.len();
    let mut nodes = Vec::new();
    let mut total = 0;
    let mut unexplained_repos = 0;
    for repo in repos.nodes {
        // GitHub sends `null` for what it won't show (e.g. a repository an
        // SSO organization protects) and says why in `errors`.
        let Some(repo) = repo else {
            unexplained_repos += usize::from(errors.is_empty());
            continue;
        };
        if repo.is_archived {
            continue;
        }
        let Some(prs) = repo.pull_requests else {
            unexplained_repos += usize::from(errors.is_empty());
            continue;
        };
        total += prs.total_count;
        nodes.extend(prs.nodes);
    }
    let fetched = nodes.len();
    let explained = if errors.is_empty() {
        0
    } else {
        nodes.iter().filter(|node| node.is_null()).count()
    };
    let mut pull_requests: Vec<_> = nodes.into_iter().filter_map(summary_from_node).collect();
    let skipped = fetched - pull_requests.len() - explained;
    pull_requests.sort_by_key(|pr| std::cmp::Reverse(pr.updated_at));
    pull_requests.truncate(PAGE_SIZE as usize);

    let mut warnings: Vec<String> = Vec::new();
    for error in errors {
        if !warnings.contains(&error) {
            warnings.push(error);
        }
    }
    if unexplained_repos > 0 {
        warnings.push(format!(
            "{unexplained_repos} repository(ies) could not be read"
        ));
    }
    if skipped > 0 {
        warnings.push(format!(
            "{skipped} result(s) could not be read; see the log"
        ));
    }
    if repos.total_count > looked_in {
        warnings.push(format!(
            "only the {looked_in} most recently pushed repositories you collaborate on are included, of {}",
            repos.total_count
        ));
    }

    InboxPage {
        total_matches: total.max(fetched),
        pull_requests,
        warnings,
    }
}

/// *My repos*, in the repositories I own; those I collaborate on are listed
/// with [`COLLABORATOR_QUERY`].
const OWNED_REPOS_QUERY: &str = "is:pr is:open archived:false user:@me sort:updated-desc";

/// GitHub search syntax for each inbox filter; `None` for *Favourites*,
/// which needs the list ([`favourites_query`]).
fn search_query(filter: InboxFilter) -> Option<String> {
    let qualifiers = match filter {
        InboxFilter::ReviewRequested => "review-requested:@me",
        InboxFilter::Involved => "involves:@me -author:@me",
        InboxFilter::Authored => "author:@me",
        InboxFilter::MyRepos => return Some(OWNED_REPOS_QUERY.to_owned()),
        InboxFilter::Favourites => return None,
    };
    Some(format!(
        "is:pr is:open archived:false {qualifiers} sort:updated-desc"
    ))
}

/// One search for every favourite: search reads several `repo:` and `org:`
/// qualifiers as "any of them" (checked live, with 200 of them). The names
/// are safe to put in a query as they are: `RepoName` and `OrgName` take
/// no spaces, quotes or `:`.
fn favourites_query(favourites: &Favourites) -> String {
    let mut query = String::from("is:pr is:open archived:false");
    for repo in favourites.repos() {
        query.push_str(&format!(" repo:{repo}"));
    }
    for org in favourites.orgs() {
        query.push_str(&format!(" org:{org}"));
    }
    query.push_str(" sort:updated-desc");
    query
}

/// A query that looks up every favourite by name: `r<i>` for repositories,
/// `o<i>` for organizations (or any account). The names go in as variables,
/// not query text.
fn lookup_query(favourites: &Favourites) -> (String, Value) {
    let mut parameters = Vec::new();
    let mut fields = Vec::new();
    let mut variables = serde_json::Map::new();
    for (i, repo) in favourites.repos().iter().enumerate() {
        parameters.push(format!("$r{i}o: String!, $r{i}n: String!"));
        fields.push(format!(
            "r{i}: repository(owner: $r{i}o, name: $r{i}n) {{ id }}"
        ));
        variables.insert(format!("r{i}o"), json!(repo.owner()));
        variables.insert(format!("r{i}n"), json!(repo.name()));
    }
    for (i, org) in favourites.orgs().iter().enumerate() {
        parameters.push(format!("$o{i}: String!"));
        // Any account: `org:` searches a user's repositories too.
        fields.push(format!("o{i}: repositoryOwner(login: $o{i}) {{ id }}"));
        variables.insert(format!("o{i}"), json!(org.as_str()));
    }
    let query = format!(
        "query({}) {{ {} }}",
        parameters.join(", "),
        fields.join(" ")
    );
    (query, Value::Object(variables))
}

/// One warning per favourite the lookup didn't find.
fn missing_favourites(
    favourites: &Favourites,
    found: &HashMap<String, Option<Value>>,
) -> Vec<String> {
    let absent = |key: String| !matches!(found.get(&key), Some(Some(_)));
    let repos = favourites
        .repos()
        .iter()
        .enumerate()
        .filter(|&(i, _)| absent(format!("r{i}")))
        .map(|(_, repo)| format!("favourite {repo}: not found, or your token can't see it"));
    let orgs = favourites
        .orgs()
        .iter()
        .enumerate()
        .filter(|&(i, _)| absent(format!("o{i}")))
        .map(|(_, org)| {
            format!("favourite organization {org}: not found, or your token can't see it")
        });
    repos.chain(orgs).collect()
}

pub(super) fn to_domain_error(error: GithubError) -> PullRequestError {
    match error {
        GithubError::NoCredentials(_) | GithubError::InvalidToken | GithubError::Unauthorized => {
            PullRequestError::Unauthorized(error.to_string())
        }
        GithubError::RateLimited => PullRequestError::RateLimited,
        GithubError::NotFound(what) => PullRequestError::NotFound(what),
        other => PullRequestError::Provider(other.to_string()),
    }
}

/// A node that can't be read is logged and skipped rather than failing the
/// whole inbox.
fn summary_from_node(node: Value) -> Option<PullRequestSummary> {
    let node: PrNode = serde_json::from_value(node)
        .inspect_err(|error| tracing::warn!(%error, "skipping unreadable search result"))
        .ok()?;
    let repo: RepoName = node
        .repository
        .name_with_owner
        .parse()
        .inspect_err(|error| tracing::warn!(%error, "skipping search result"))
        .ok()?;
    let id = PullRequestRef::new(repo, node.number)
        .inspect_err(|error| tracing::warn!(%error, "skipping search result"))
        .ok()?;
    // Built from the id rather than taken from the server's `url` field.
    let url = WebUrl::pull_request(WEB_HOST, &id)
        .inspect_err(|error| tracing::warn!(%error, "skipping search result"))
        .ok()?;
    Some(PullRequestSummary {
        id,
        title: node.title,
        author: node
            .author
            .map_or_else(|| DELETED_ACCOUNT.to_owned(), |a| a.login),
        url,
        is_draft: node.is_draft,
        updated_at: node.updated_at,
        additions: node.additions,
        deletions: node.deletions,
        review_decision: node.review_decision.as_deref().and_then(review_decision),
        ci: latest_rollup(node.commits).and_then(|state| ci_status(&state)),
    })
}

/// The rollup state of the head commit, if it has checks or statuses.
fn latest_rollup(commits: Option<Commits>) -> Option<String> {
    let commit = commits?.nodes.into_iter().flatten().last()?.commit;
    Some(commit.status_check_rollup?.state)
}

/// GitHub's `StatusState`; an unknown state shows as no CI rather than a
/// guess.
fn ci_status(state: &str) -> Option<CiStatus> {
    match state {
        "SUCCESS" => Some(CiStatus::Passed),
        "FAILURE" | "ERROR" => Some(CiStatus::Failed),
        "PENDING" | "EXPECTED" => Some(CiStatus::Running),
        _ => None,
    }
}

pub(super) fn review_decision(value: &str) -> Option<ReviewDecision> {
    match value {
        "APPROVED" => Some(ReviewDecision::Approved),
        "CHANGES_REQUESTED" => Some(ReviewDecision::ChangesRequested),
        "REVIEW_REQUIRED" => Some(ReviewDecision::ReviewRequired),
        _ => None,
    }
}

// --- GitHub payloads (private to this adapter) ---

#[derive(Deserialize)]
struct SearchData {
    search: SearchResults,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchResults {
    issue_count: usize,
    /// Kept raw so one unexpected node can be skipped on its own.
    nodes: Vec<Value>,
}

#[derive(Deserialize)]
struct ViewerData {
    viewer: Viewer,
}

#[derive(Deserialize)]
struct Viewer {
    repositories: Repositories,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repositories {
    total_count: usize,
    nodes: Vec<Option<RepositoryNode>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepositoryNode {
    is_archived: bool,
    /// Optional so that one repository whose pull requests can't be read
    /// gets a warning instead of failing the whole page.
    #[serde(default)]
    pull_requests: Option<PullRequests>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullRequests {
    total_count: usize,
    /// Kept raw so one unexpected node can be skipped on its own.
    nodes: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrNode {
    number: u64,
    title: String,
    is_draft: bool,
    updated_at: Timestamp,
    additions: u32,
    deletions: u32,
    review_decision: Option<String>,
    author: Option<Actor>,
    repository: Repository,
    /// Optional so that a pull request whose commits can't be read is still
    /// listed, without a CI status.
    #[serde(default)]
    commits: Option<Commits>,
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
    status_check_rollup: Option<StatusCheckRollup>,
}

#[derive(Deserialize)]
struct StatusCheckRollup {
    state: String,
}

#[derive(Deserialize)]
struct Actor {
    login: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repository {
    name_with_owner: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node() -> Value {
        json!({
            "number": 42,
            "title": "Add inbox",
            "isDraft": false,
            "updatedAt": "2026-12-01T10:00:00Z",
            "additions": 120,
            "deletions": 7,
            "reviewDecision": "CHANGES_REQUESTED",
            "author": { "login": "octocat" },
            "repository": { "nameWithOwner": "o/r" },
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "state": "FAILURE" } } }] }
        })
    }

    #[test]
    fn maps_a_search_node_to_a_summary() {
        let pr = summary_from_node(node()).unwrap();
        assert_eq!(pr.id.to_string(), "o/r#42");
        assert_eq!(pr.title, "Add inbox");
        assert_eq!(pr.author, "octocat");
        assert_eq!((pr.additions, pr.deletions), (120, 7));
        assert_eq!(pr.review_decision, Some(ReviewDecision::ChangesRequested));
        assert_eq!(pr.updated_at.to_string(), "2026-12-01T10:00:00Z");
        assert_eq!(pr.url.as_str(), "https://github.com/o/r/pull/42");
        assert_eq!(pr.ci, Some(CiStatus::Failed));
    }

    #[test]
    fn ci_states() {
        let ci = |state: Value| {
            let mut node = node();
            node["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["state"] = state;
            summary_from_node(node).unwrap().ci
        };
        assert_eq!(ci(json!("SUCCESS")), Some(CiStatus::Passed));
        assert_eq!(ci(json!("FAILURE")), Some(CiStatus::Failed));
        assert_eq!(ci(json!("ERROR")), Some(CiStatus::Failed));
        assert_eq!(ci(json!("PENDING")), Some(CiStatus::Running));
        assert_eq!(ci(json!("EXPECTED")), Some(CiStatus::Running));
        assert_eq!(ci(json!("SOMETHING_NEW")), None);
    }

    #[test]
    fn no_ci_still_lists_the_pull_request() {
        let mut no_checks = node();
        no_checks["commits"]["nodes"][0]["commit"]["statusCheckRollup"] = Value::Null;
        let mut no_commits = node();
        no_commits["commits"]["nodes"] = json!([]);
        let mut null_commit = node();
        null_commit["commits"]["nodes"] = json!([null]);
        let mut unreadable = node();
        unreadable["commits"] = Value::Null;
        let mut absent = node();
        absent.as_object_mut().unwrap().remove("commits");
        for node in [no_checks, no_commits, null_commit, unreadable, absent] {
            assert_eq!(summary_from_node(node).unwrap().ci, None);
        }
    }

    #[test]
    fn the_link_ignores_whatever_url_the_server_sends() {
        let mut node = node();
        node["url"] = json!("https://evil.example/o/r/pull/42");
        let pr = summary_from_node(node).unwrap();
        assert_eq!(pr.url.as_str(), "https://github.com/o/r/pull/42");
    }

    #[test]
    fn deleted_authors_become_ghost_and_unknown_decisions_none() {
        let mut node = node();
        node["author"] = Value::Null;
        node["reviewDecision"] = Value::Null;
        let pr = summary_from_node(node).unwrap();
        assert_eq!(pr.author, "ghost");
        assert_eq!(pr.review_decision, None);
    }

    #[test]
    fn unreadable_nodes_are_skipped() {
        assert!(summary_from_node(json!({})).is_none());
        let mut bad_repo = node();
        bad_repo["repository"]["nameWithOwner"] = json!("not-a-repo");
        assert!(summary_from_node(bad_repo).is_none());
        let mut traversal = node();
        traversal["repository"]["nameWithOwner"] = json!("o/../../user");
        assert!(summary_from_node(traversal).is_none());
        let mut zero = node();
        zero["number"] = json!(0);
        assert!(summary_from_node(zero).is_none());
    }

    fn results(issue_count: usize, nodes: Vec<Value>) -> SearchResults {
        SearchResults { issue_count, nodes }
    }

    #[test]
    fn a_complete_page() {
        let page = page_from_search(results(1, vec![node()]), vec![]);
        assert_eq!((page.pull_requests.len(), page.total_matches), (1, 1));
        assert!(page.is_complete());
        assert!(page.warnings.is_empty());
    }

    #[test]
    fn a_page_cut_at_the_page_size_is_incomplete() {
        let page = page_from_search(results(120, vec![node(), node()]), vec![]);
        assert_eq!(page.total_matches, 120);
        assert!(!page.is_complete());
    }

    #[test]
    fn graphql_errors_become_deduplicated_warnings() {
        let sso = "Resource protected by organization SAML enforcement.".to_owned();
        let page = page_from_search(
            results(3, vec![node(), Value::Null, Value::Null]),
            vec![sso.clone(), sso.clone()],
        );
        assert_eq!(page.warnings, [sso]);
        assert_eq!((page.pull_requests.len(), page.total_matches), (1, 3));
    }

    #[test]
    fn skipped_results_without_an_explanation_get_a_warning() {
        let page = page_from_search(results(2, vec![node(), json!({})]), vec![]);
        assert_eq!(
            page.warnings,
            ["1 result(s) could not be read; see the log"]
        );
        assert!(!page.is_complete());
    }

    #[test]
    fn graphql_errors_do_not_hide_unreadable_results() {
        let sso = "Resource protected by organization SAML enforcement.".to_owned();
        let page = page_from_search(
            results(3, vec![node(), Value::Null, json!({})]),
            vec![sso.clone()],
        );
        assert_eq!(
            page.warnings,
            [sso, "1 result(s) could not be read; see the log".to_owned()]
        );
    }

    #[test]
    fn search_queries_per_filter() {
        let search_query = |filter| search_query(filter).unwrap();
        assert_eq!(
            search_query(InboxFilter::ReviewRequested),
            "is:pr is:open archived:false review-requested:@me sort:updated-desc"
        );
        assert_eq!(
            search_query(InboxFilter::Involved),
            "is:pr is:open archived:false involves:@me -author:@me sort:updated-desc"
        );
        assert_eq!(
            search_query(InboxFilter::Authored),
            "is:pr is:open archived:false author:@me sort:updated-desc"
        );
        assert_eq!(
            search_query(InboxFilter::MyRepos),
            "is:pr is:open archived:false user:@me sort:updated-desc"
        );
    }

    // --- My repos ---

    /// A pull request in `repo`, updated `hour` hours into the day.
    fn pr(repo: &str, number: u64, hour: u32) -> Value {
        let mut node = node();
        node["repository"]["nameWithOwner"] = json!(repo);
        node["number"] = json!(number);
        node["updatedAt"] = json!(format!("2026-12-01T{hour:02}:00:00Z"));
        node
    }

    fn repo(total: usize, prs: Vec<Value>) -> Option<RepositoryNode> {
        Some(RepositoryNode {
            is_archived: false,
            pull_requests: Some(PullRequests {
                total_count: total,
                nodes: prs,
            }),
        })
    }

    fn repos(total: usize, nodes: Vec<Option<RepositoryNode>>) -> Repositories {
        Repositories {
            total_count: total,
            nodes,
        }
    }

    fn ids(page: &InboxPage) -> Vec<String> {
        page.pull_requests
            .iter()
            .map(|p| p.id.to_string())
            .collect()
    }

    #[test]
    fn my_repos_merges_every_repository_newest_first() {
        let page = page_from_repositories(
            repos(
                2,
                vec![
                    repo(2, vec![pr("me/a", 1, 9), pr("me/a", 2, 7)]),
                    repo(1, vec![pr("team/b", 3, 8)]),
                ],
            ),
            vec![],
        );
        assert_eq!(ids(&page), ["me/a#1", "team/b#3", "me/a#2"]);
        assert_eq!(page.total_matches, 3);
        assert!(page.is_complete());
        assert!(page.warnings.is_empty());
    }

    #[test]
    fn my_repos_keeps_the_newest_page_of_all() {
        // One an hour from 00:00 in a, 30 at 23:00 in b: of the 54, the 50
        // newest leave out a's four oldest.
        let a = (0..24).map(|h| pr("me/a", u64::from(h) + 1, h)).collect();
        let b = (0..30).map(|n| pr("me/b", n + 1, 23)).collect();
        let page = page_from_repositories(repos(2, vec![repo(24, a), repo(30, b)]), vec![]);
        assert_eq!(page.pull_requests.len(), 50);
        assert_eq!(page.total_matches, 54);
        assert!(!page.is_complete());
        let oldest_kept = page.pull_requests.last().unwrap().updated_at;
        assert_eq!(oldest_kept.to_string(), "2026-12-01T04:00:00Z");
    }

    #[test]
    fn my_repos_counts_pull_requests_past_a_repository_page() {
        let page = page_from_repositories(repos(1, vec![repo(80, vec![pr("me/a", 1, 9)])]), vec![]);
        assert_eq!(page.total_matches, 80);
        assert!(!page.is_complete());
    }

    #[test]
    fn my_repos_leaves_archived_repositories_out() {
        let mut archived = repo(1, vec![pr("me/old", 1, 9)]);
        archived.as_mut().unwrap().is_archived = true;
        let page = page_from_repositories(
            repos(2, vec![archived, repo(1, vec![pr("me/a", 2, 8)])]),
            vec![],
        );
        assert_eq!(ids(&page), ["me/a#2"]);
        assert_eq!(page.total_matches, 1);
    }

    #[test]
    fn my_repos_says_when_repositories_were_left_out() {
        let page = page_from_repositories(repos(73, vec![repo(0, vec![])]), vec![]);
        assert_eq!(
            page.warnings,
            ["only the 1 most recently pushed repositories you collaborate on are included, of 73"]
        );
    }

    #[test]
    fn my_repos_warns_about_what_it_could_not_show() {
        let sso = "Resource protected by organization SAML enforcement.".to_owned();
        // A repository withheld, explained by GitHub's error, and a
        // pull request that can't be read.
        let page = page_from_repositories(
            repos(2, vec![None, repo(2, vec![pr("me/a", 1, 9), json!({})])]),
            vec![sso.clone(), sso.clone()],
        );
        assert_eq!(
            page.warnings,
            [sso, "1 result(s) could not be read; see the log".to_owned()]
        );
        assert_eq!(ids(&page), ["me/a#1"]);
        // Withheld without an explanation: the repository, or its pull
        // requests.
        let no_prs = Some(RepositoryNode {
            is_archived: false,
            pull_requests: None,
        });
        let page = page_from_repositories(
            repos(3, vec![None, no_prs, repo(1, vec![pr("me/a", 1, 9)])]),
            vec![],
        );
        assert_eq!(page.warnings, ["2 repository(ies) could not be read"]);
        assert_eq!(ids(&page), ["me/a#1"]);
    }

    // --- Favourites ---

    fn favourites() -> Favourites {
        Favourites::new(
            vec!["acme/api".parse().unwrap(), "acme/web".parse().unwrap()],
            vec!["acme-platform".parse().unwrap()],
        )
        .unwrap()
    }

    #[test]
    fn favourites_are_one_search() {
        assert_eq!(search_query(InboxFilter::Favourites), None);
        assert_eq!(
            favourites_query(&favourites()),
            "is:pr is:open archived:false repo:acme/api repo:acme/web org:acme-platform sort:updated-desc"
        );
    }

    #[test]
    fn favourites_are_looked_up_with_variables() {
        let (query, variables) = lookup_query(&favourites());
        assert_eq!(
            query,
            "query($r0o: String!, $r0n: String!, $r1o: String!, $r1n: String!, $o0: String!) { \
             r0: repository(owner: $r0o, name: $r0n) { id } \
             r1: repository(owner: $r1o, name: $r1n) { id } \
             o0: repositoryOwner(login: $o0) { id } }"
        );
        assert_eq!(
            variables,
            json!({"r0o": "acme", "r0n": "api", "r1o": "acme", "r1n": "web", "o0": "acme-platform"})
        );
    }

    #[test]
    fn favourites_not_found_get_a_warning_each() {
        let found: HashMap<String, Option<Value>> = serde_json::from_value(json!({
            "r0": { "id": "R_1" },
            "r1": null,
        }))
        .unwrap();
        assert_eq!(
            missing_favourites(&favourites(), &found),
            [
                "favourite acme/web: not found, or your token can't see it",
                "favourite organization acme-platform: not found, or your token can't see it",
            ]
        );
    }

    #[test]
    fn a_repository_without_pull_requests_field_still_reads() {
        let repos: Repositories = serde_json::from_value(json!({
            "totalCount": 1,
            "nodes": [{ "isArchived": false, "pullRequests": null }]
        }))
        .unwrap();
        assert!(repos.nodes[0].as_ref().unwrap().pull_requests.is_none());
    }

    #[test]
    fn my_repos_lists_only_the_repositories_search_cannot_name() {
        // Owned repositories are searched; listing them too would show
        // their pull requests twice and count them twice.
        assert!(COLLABORATOR_QUERY.contains("affiliations: [COLLABORATOR]"));
        assert!(COLLABORATOR_QUERY.contains("PUSHED_AT, direction: DESC"));
        assert!(COLLABORATOR_QUERY.contains("states: OPEN"));
    }

    #[test]
    fn merge_keeps_the_newest_of_both_and_counts_all() {
        let owned = page_from_search(
            results(
                60,
                (0..24).map(|h| pr("me/a", u64::from(h) + 1, h)).collect(),
            ),
            vec!["sso".into()],
        );
        let collaborating = page_from_repositories(
            repos(
                1,
                vec![repo(30, (0..30).map(|n| pr("team/b", n + 1, 23)).collect())],
            ),
            vec!["sso".into(), "other".into()],
        );
        let page = merge(owned, collaborating);
        assert_eq!(page.pull_requests.len(), 50);
        assert_eq!(page.total_matches, 90);
        assert_eq!(page.warnings, ["sso", "other"]);
        let oldest_kept = page.pull_requests.last().unwrap().updated_at;
        assert_eq!(oldest_kept.to_string(), "2026-12-01T04:00:00Z");
    }
}
