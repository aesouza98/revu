//! The command line: what to do, decided before anything starts.

use anyhow::{Context, bail};
use revu_github::WEB_HOST;
use revu_kernel::{PullRequestRef, RepoName, WebUrl};

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    /// Start the UI, on this pull request if one was named.
    Run(Option<PullRequestRef>),
}

/// Read the arguments after the program's name. Errors quote them escaped,
/// so a pasted control character can't reach the terminal.
pub fn parse(args: impl IntoIterator<Item = String>) -> anyhow::Result<Command> {
    let mut args = args.into_iter();
    let Some(arg) = args.next() else {
        return Ok(Command::Run(None));
    };
    let command = match arg.as_str() {
        "-h" | "--help" => Command::Help,
        "-V" | "--version" => Command::Version,
        option if option.starts_with('-') => {
            bail!("unknown option {option:?} (see `revu --help`)")
        }
        target => Command::Run(Some(pull_request(target)?)),
    };
    if let Some(extra) = args.next() {
        bail!("unexpected argument {extra:?} (see `revu --help`)");
    }
    Ok(command)
}

/// `owner/repo#123`, or the pull request's link as copied from the browser.
fn pull_request(target: &str) -> anyhow::Result<PullRequestRef> {
    let parsed = if target.contains("://") {
        from_link(target)
    } else {
        target.parse().map_err(anyhow::Error::from)
    };
    parsed.context("can't open that pull request (see `revu --help`)")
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

    fn run(args: &[&str]) -> anyhow::Result<Command> {
        parse(args.iter().map(|&a| a.to_owned()))
    }

    fn error(args: &[&str]) -> String {
        format!("{:#}", run(args).unwrap_err())
    }

    #[test]
    fn options_and_no_arguments() {
        assert_eq!(run(&[]).unwrap(), Command::Run(None));
        for (arg, command) in [
            ("-h", Command::Help),
            ("--help", Command::Help),
            ("-V", Command::Version),
            ("--version", Command::Version),
        ] {
            assert_eq!(run(&[arg]).unwrap(), command);
        }
    }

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
            assert_eq!(
                run(&[target]).unwrap(),
                Command::Run(Some(expected.clone())),
                "{target}"
            );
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
            assert!(run(&[link]).is_err(), "{link}");
        }
    }

    #[test]
    fn mistakes_are_explained() {
        assert!(error(&["acme/api"]).contains("expected owner/name#number"));
        assert!(error(&["--open"]).contains("unknown option \"--open\""));
        assert!(error(&["acme/api#42", "acme/api#43"]).contains("unexpected argument"));
        assert!(!error(&["a/b\x1b[2J#1"]).contains('\x1b'));
        assert!(!error(&["-\x1b[2J"]).contains('\x1b'));
    }
}
