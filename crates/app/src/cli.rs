//! The command line: what to do, decided before anything starts.

use anyhow::{Context, bail};
use revu_kernel::PullRequestRef;

use crate::target;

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
    target::parse(target).context("can't open that pull request (see `revu --help`)")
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
        for target in ["acme/api#42", "https://github.com/acme/api/pull/42"] {
            assert_eq!(
                run(&[target]).unwrap(),
                Command::Run(Some(expected.clone())),
                "{target}"
            );
        }
        assert!(error(&["https://evil.example/acme/api/pull/42"]).contains("see `revu --help`"));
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
