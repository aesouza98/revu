//! What revu remembers between runs: `state.toml` next to the config file
//! (see [`path`]). revu writes it when it quits, when the repository filter
//! changed, and reads it when it starts. It isn't meant to be edited by hand.
//!
//! A missing file means the defaults. A file with a mistake is logged and
//! ignored, rather than stopping revu.

use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{Context, bail};
use revu_kernel::RepoName;
use serde::Deserialize;

use crate::config;
use crate::tui::RepoFilter;

/// Written at the top of the file, so a reader knows what it is.
const HEADER: &str =
    "# Written by revu when it quits. The repositories the PR list hides or shows (f).\n";

/// Where the state file is: `state.toml` next to the config file.
pub fn path() -> Option<PathBuf> {
    Some(config::path()?.with_file_name("state.toml"))
}

/// Read the saved repository filter; `All` if there is none, or it's unreadable.
pub fn load() -> RepoFilter {
    let Some(path) = path() else {
        return RepoFilter::All;
    };
    load_from(&path).unwrap_or_else(|error| {
        tracing::warn!("ignoring the saved repository filter: {error:#}");
        RepoFilter::All
    })
}

/// Read the repository filter at `path`; `All` if there is no file there.
pub fn load_from(path: &Path) -> anyhow::Result<RepoFilter> {
    read(path).with_context(|| format!("state file {}", path.display()))
}

fn read(path: &Path) -> anyhow::Result<RepoFilter> {
    parse(&config::read_text(path)?.unwrap_or_default())
}

/// Save `filter` at [`path`], creating the file if there is none. Returns the
/// file written.
pub fn save(filter: &RepoFilter) -> anyhow::Result<PathBuf> {
    let path = path().context("no config directory: $HOME isn't set")?;
    save_to(&path, filter)
}

/// Save `filter` at `path`. When `path` is a link, the file it points to is
/// replaced, not the link.
pub fn save_to(path: &Path, filter: &RepoFilter) -> anyhow::Result<PathBuf> {
    let target = config::resolve(path).with_context(|| format!("state file {}", path.display()))?;
    let text = format!("{HEADER}{}", document(filter));
    config::replace_file(&target, &text)
        .with_context(|| format!("state file {}", target.display()))?;
    Ok(target)
}

/// The file's text for `filter`: `All` is an empty `hidden` list.
fn document(filter: &RepoFilter) -> toml_edit::DocumentMut {
    let mut section = toml_edit::Table::new();
    match filter {
        RepoFilter::All => {
            section.insert("hidden", toml_edit::value(toml_edit::Array::new()));
        }
        RepoFilter::Hidden(hidden) => {
            let names = hidden.iter().map(ToString::to_string);
            section.insert(
                "hidden",
                toml_edit::value(toml_edit::Array::from_iter(names)),
            );
        }
        RepoFilter::Only(repo) => {
            section.insert("only", toml_edit::value(repo.to_string()));
        }
    }
    let mut doc = toml_edit::DocumentMut::new();
    doc.insert("repo_filter", toml_edit::Item::Table(section));
    doc
}

/// Parse the text of a state file.
fn parse(text: &str) -> anyhow::Result<RepoFilter> {
    let file: File = toml::from_str(text)?;
    let section = file.repo_filter;
    match (section.only, section.hidden.is_empty()) {
        (Some(_), false) => bail!("in [repo_filter] only and hidden can't both be set"),
        (Some(repo), true) => {
            let repo = RepoName::from_str(&repo).context("in [repo_filter] only (owner/name)")?;
            Ok(RepoFilter::Only(repo))
        }
        (None, true) => Ok(RepoFilter::All),
        (None, false) => {
            let hidden = section
                .hidden
                .iter()
                .map(|repo| RepoName::from_str(repo))
                .collect::<Result<_, _>>()
                .context("in [repo_filter] hidden (owner/name)")?;
            Ok(RepoFilter::Hidden(hidden))
        }
    }
}

// --- The file's layout; unknown keys are mistakes. ---

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    repo_filter: Section,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Section {
    only: Option<String>,
    #[serde(default)]
    hidden: Vec<String>,
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn repo(name: &str) -> RepoName {
        name.parse().unwrap()
    }

    /// The error and every cause, as revu prints them.
    fn error(text: &str) -> String {
        format!("{:#}", parse(text).unwrap_err())
    }

    fn hidden(names: &[&str]) -> RepoFilter {
        RepoFilter::Hidden(names.iter().map(|name| repo(name)).collect())
    }

    #[test]
    fn saved_filters_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("revu").join("state.toml");
        for filter in [
            RepoFilter::All,
            hidden(&["acme/api", "zeta/cli"]),
            RepoFilter::Only(repo("acme/web")),
        ] {
            assert_eq!(save_to(&path, &filter).unwrap(), path);
            assert_eq!(load_from(&path).unwrap(), filter);
        }
    }

    #[test]
    fn no_file_and_an_empty_file_mean_all() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        assert_eq!(load_from(&path).unwrap(), RepoFilter::All);
        fs::write(&path, "").unwrap();
        assert_eq!(load_from(&path).unwrap(), RepoFilter::All);
        assert_eq!(parse("[repo_filter]").unwrap(), RepoFilter::All);
    }

    #[test]
    fn mistakes_are_errors() {
        assert!(error("[repo_filters]\nhidden = []").contains("unknown field `repo_filters`"));
        assert!(
            error("[repo_filter]\nonly = \"acme/web\"\nshow = []").contains("unknown field `show`")
        );
        let both = error("[repo_filter]\nonly = \"acme/web\"\nhidden = [\"acme/api\"]");
        assert!(both.contains("can't both be set"), "{both}");
        let name = error("[repo_filter]\nhidden = [\"acme\"]");
        assert!(name.contains("in [repo_filter] hidden"), "{name}");
        assert!(name.contains("\"acme\""), "{name}");
        assert!(error("[repo_filter]\nonly = \"acme\"").contains("in [repo_filter] only"));
    }

    #[test]
    fn a_huge_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        fs::write(&path, "#".repeat(64 * 1024 + 1)).unwrap();
        let message = format!("{:#}", load_from(&path).unwrap_err());
        assert!(message.contains("a file is at most"), "{message}");
    }

    #[test]
    fn saving_all_over_a_saved_filter_reads_back_as_all() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        save_to(&path, &hidden(&["acme/api"])).unwrap();
        save_to(&path, &RepoFilter::All).unwrap();
        assert_eq!(load_from(&path).unwrap(), RepoFilter::All);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# Written by revu"), "{text}");
        assert!(text.contains("[repo_filter]"), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn saving_through_a_link_keeps_the_link() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let dir = tempfile::tempdir().unwrap();
        let dotfiles = dir.path().join("dotfiles");
        fs::create_dir(&dotfiles).unwrap();
        let real = dotfiles.join("state.toml");
        fs::write(&real, "").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.path().join("state-link.toml");
        symlink(&real, &link).unwrap();

        let written = save_to(&link, &hidden(&["acme/api"])).unwrap();
        assert_eq!(written, real.canonicalize().unwrap());
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(load_from(&link).unwrap(), hidden(&["acme/api"]));
        let mode = fs::metadata(&real).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn the_path_ends_in_revu_state_toml() {
        let path = path().unwrap();
        assert!(path.ends_with(Path::new("revu").join("state.toml")));
    }
}
