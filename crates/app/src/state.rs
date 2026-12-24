//! What revu remembers between runs: `state.toml` next to the config file
//! (see [`path`]). revu writes it when it quits, when the repository or
//! author filter changed, and reads it when it starts. It isn't meant to be
//! edited by hand.
//!
//! A missing file means the defaults. A file with a mistake is logged and
//! ignored, rather than stopping revu.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{Context, bail};
use revu_kernel::RepoName;
use serde::Deserialize;

use crate::config;
use crate::tui::{Pick, SavedFilters};

/// Written at the top of the file, so a reader knows what it is.
const HEADER: &str = "# Written by revu when it quits. The repositories and authors the PR list hides or shows (f, u).\n";

/// Where the state file is: `state.toml` next to the config file.
pub fn path() -> Option<PathBuf> {
    Some(config::path()?.with_file_name("state.toml"))
}

/// Read the saved filters; the defaults if there are none, or they're unreadable.
pub fn load() -> SavedFilters {
    let Some(path) = path() else {
        return SavedFilters::default();
    };
    load_from(&path).unwrap_or_else(|error| {
        tracing::warn!("ignoring the saved filters: {error:#}");
        SavedFilters::default()
    })
}

/// Read the saved filters at `path`; the defaults if there is no file there.
pub fn load_from(path: &Path) -> anyhow::Result<SavedFilters> {
    read(path).with_context(|| format!("state file {}", path.display()))
}

fn read(path: &Path) -> anyhow::Result<SavedFilters> {
    parse(&config::read_text(path)?.unwrap_or_default())
}

/// Save `filters` at [`path`], creating the file if there is none. Returns the
/// file written.
pub fn save(filters: &SavedFilters) -> anyhow::Result<PathBuf> {
    let path = path().context("no config directory: $HOME isn't set")?;
    save_to(&path, filters)
}

/// Save `filters` at `path`. When `path` is a link, the file it points to is
/// replaced, not the link.
pub fn save_to(path: &Path, filters: &SavedFilters) -> anyhow::Result<PathBuf> {
    let target = config::resolve(path).with_context(|| format!("state file {}", path.display()))?;
    let text = format!("{HEADER}{}", document(filters));
    config::replace_file(&target, &text)
        .with_context(|| format!("state file {}", target.display()))?;
    Ok(target)
}

/// The file's text for `filters`.
fn document(filters: &SavedFilters) -> toml_edit::DocumentMut {
    let mut doc = toml_edit::DocumentMut::new();
    doc.insert(
        "repo_filter",
        toml_edit::Item::Table(section(&filters.repos)),
    );
    doc.insert(
        "author_filter",
        toml_edit::Item::Table(section(&filters.authors)),
    );
    doc
}

/// The table for `filter`: `All` is an empty `hidden` list.
fn section<T: ToString + Ord>(filter: &Pick<T>) -> toml_edit::Table {
    let mut section = toml_edit::Table::new();
    match filter {
        Pick::All => {
            section.insert("hidden", toml_edit::value(toml_edit::Array::new()));
        }
        Pick::Hidden(hidden) => {
            let names = hidden.iter().map(ToString::to_string);
            section.insert(
                "hidden",
                toml_edit::value(toml_edit::Array::from_iter(names)),
            );
        }
        Pick::Only(only) => {
            section.insert("only", toml_edit::value(only.to_string()));
        }
    }
    section
}

/// Parse the text of a state file.
fn parse(text: &str) -> anyhow::Result<SavedFilters> {
    let file: File = toml::from_str(text)?;
    Ok(SavedFilters {
        repos: filter_of(file.repo_filter, "repo_filter", "owner/name", |repo| {
            Ok(RepoName::from_str(repo)?)
        })?,
        authors: filter_of(
            file.author_filter,
            "author_filter",
            "a GitHub login",
            |author| {
                if author.is_empty() {
                    bail!("an empty login");
                }
                Ok(author.to_owned())
            },
        )?,
    })
}

/// The filter a section names: `only`, `hidden`, or neither for all. `expected`
/// says what each value is, for the error.
fn filter_of<T: Ord>(
    section: Section,
    name: &str,
    expected: &str,
    parse: impl Fn(&str) -> anyhow::Result<T>,
) -> anyhow::Result<Pick<T>> {
    match (section.only, section.hidden.is_empty()) {
        (Some(_), false) => bail!("in [{name}] only and hidden can't both be set"),
        (Some(only), true) => {
            let only =
                parse(only.as_str()).with_context(|| format!("in [{name}] only ({expected})"))?;
            Ok(Pick::Only(only))
        }
        (None, true) => Ok(Pick::All),
        (None, false) => {
            let hidden = section
                .hidden
                .iter()
                .map(|value| parse(value.as_str()))
                .collect::<anyhow::Result<BTreeSet<T>>>()
                .with_context(|| format!("in [{name}] hidden ({expected})"))?;
            Ok(Pick::Hidden(hidden))
        }
    }
}

// --- The file's layout; unknown keys are mistakes. ---

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    repo_filter: Section,
    #[serde(default)]
    author_filter: Section,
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

    type RepoFilter = Pick<RepoName>;
    type AuthorFilter = Pick<String>;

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

    fn with_repos(repos: RepoFilter) -> SavedFilters {
        SavedFilters {
            repos,
            ..SavedFilters::default()
        }
    }

    #[test]
    fn saved_filters_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("revu").join("state.toml");
        let bots = BTreeSet::from(["dependabot[bot]".to_owned()]);
        for filters in [
            SavedFilters::default(),
            SavedFilters {
                repos: hidden(&["acme/api", "zeta/cli"]),
                authors: AuthorFilter::Hidden(bots.clone()),
            },
            SavedFilters {
                repos: RepoFilter::Only(repo("acme/web")),
                authors: AuthorFilter::Only("dependabot[bot]".to_owned()),
            },
        ] {
            assert_eq!(save_to(&path, &filters).unwrap(), path);
            assert_eq!(load_from(&path).unwrap(), filters);
        }
    }

    #[test]
    fn no_file_and_an_empty_file_mean_all() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        assert_eq!(load_from(&path).unwrap(), SavedFilters::default());
        fs::write(&path, "").unwrap();
        assert_eq!(load_from(&path).unwrap(), SavedFilters::default());
        assert_eq!(parse("[repo_filter]").unwrap(), SavedFilters::default());
        assert_eq!(parse("[author_filter]").unwrap(), SavedFilters::default());
    }

    #[test]
    fn a_file_without_author_filter_reads_authors_all() {
        let saved = parse("[repo_filter]\nonly = \"acme/web\"\n").unwrap();
        assert_eq!(saved, with_repos(RepoFilter::Only(repo("acme/web"))));
        assert_eq!(saved.authors, AuthorFilter::All);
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
    fn author_mistakes_are_errors() {
        assert!(error("[author_filters]\nhidden = []").contains("unknown field `author_filters`"));
        assert!(error("[author_filter]\nhidden = []\nshow = []").contains("unknown field `show`"));
        let both = error("[author_filter]\nonly = \"ana\"\nhidden = [\"bo\"]");
        assert!(
            both.contains("in [author_filter] only and hidden can't both be set"),
            "{both}"
        );
        let empty = error("[author_filter]\nhidden = [\"\"]");
        assert!(
            empty.contains("in [author_filter] hidden (a GitHub login)"),
            "{empty}"
        );
        assert!(error("[author_filter]\nonly = \"\"").contains("in [author_filter] only"));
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
        save_to(&path, &with_repos(hidden(&["acme/api"]))).unwrap();
        save_to(&path, &SavedFilters::default()).unwrap();
        assert_eq!(load_from(&path).unwrap(), SavedFilters::default());
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# Written by revu"), "{text}");
        assert!(text.contains("[repo_filter]"), "{text}");
        assert!(text.contains("[author_filter]"), "{text}");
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

        let written = save_to(&link, &with_repos(hidden(&["acme/api"]))).unwrap();
        assert_eq!(written, real.canonicalize().unwrap());
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(load_from(&link).unwrap(), with_repos(hidden(&["acme/api"])));
        let mode = fs::metadata(&real).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn the_path_ends_in_revu_state_toml() {
        let path = path().unwrap();
        assert!(path.ends_with(Path::new("revu").join("state.toml")));
    }
}
