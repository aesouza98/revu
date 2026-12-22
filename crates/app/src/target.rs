//! A pull request named by the user: `owner/repo#123`, or its link as
//! copied from the browser. Used by the command line and the PR list.

use anyhow::bail;
use revu_github::WEB_HOST;
use revu_kernel::{PullRequestRef, RepoName, WebUrl};

/// Read `target`. Errors quote it escaped, so a pasted control character
/// can't reach the terminal.
pub fn parse(target: &str) -> anyhow::Result<PullRequestRef> {
    if target.contains("://") {
        from_link(target)
    } else {
        Ok(target.parse()?)
    }
}

/// The link of any of the pull request's pages (its files, a comment).
fn from_link(link: &str) -> anyhow::Result<PullRequestRef> {
    let url = WebUrl::parse(link, WEB_HOST)?;
    let path = url
        .as_str()
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .trim_start_matches("https://");
    // The host, then the path.
    let mut parts = path.split('/').skip(1);
    let (Some(owner), Some(repo), Some("pull"), Some(number)) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        bail!("the link isn't a pull request's (expected https://{WEB_HOST}/owner/repo/pull/123)");
    };
    let repo = RepoName::new(owner, repo)?;
    Ok(format!("{repo}#{number}").parse()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pull_request_by_name_or_link() {
        let expected = PullRequestRef::new("acme/api".parse().unwrap(), 42).unwrap();
        for target in [
            "acme/api#42",
            "https://github.com/acme/api/pull/42",
            "https://github.com/acme/api/pull/42/",
            "https://github.com/acme/api/pull/42/files?w=1",
            "https://github.com/acme/api/pull/42#issuecomment-1",
        ] {
            assert_eq!(parse(target).unwrap(), expected, "{target}");
        }
    }

    #[test]
    fn other_links_are_refused() {
        for link in [
            "https://github.com/acme/api",
            "https://github.com/acme/api/issues/42",
            "https://github.com/acme/api/pull/",
            "https://github.com/acme/api/pull/new",
            "https://github.com/acme/api%2f..%2fx/pull/42",
            "http://github.com/acme/api/pull/42",
            "https://evil.example/acme/api/pull/42",
            "https://github.com@evil.example/acme/api/pull/42",
        ] {
            assert!(parse(link).is_err(), "{link}");
        }
    }

    #[test]
    fn mistakes_are_explained_escaped() {
        let error = |target| format!("{:#}", parse(target).unwrap_err());
        assert!(error("acme/api").contains("expected owner/name#number"));
        assert!(!error("a/b\x1b[2J#1").contains('\x1b'));
        assert!(!error("https://github.com/a\x1b[2J/b/pull/1").contains('\x1b'));
    }
}
