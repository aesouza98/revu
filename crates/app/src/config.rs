//! The config file: `~/.config/revu/config.toml` (see [`path`]).
//!
//! Optional: without a file, revu runs with the defaults. A file that can't
//! be read or has a mistake stops revu with a message that says where,
//! rather than running with part of it: a misspelt key would otherwise be
//! ignored without a word.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use revu_kernel::{OrgName, RepoName};
use revu_pull_requests::domain::Favourites;
use serde::Deserialize;

/// A config file larger than this is refused: it's a handful of lines.
const MAX_BYTES: u64 = 64 * 1024;

/// What the config file sets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    /// Repositories and organizations for the *Favourites* tab.
    pub favourites: Favourites,
}

/// Where the config file is looked for: `$XDG_CONFIG_HOME/revu/config.toml`,
/// else `~/.config/revu/config.toml`, as `gh` does (macOS included); on
/// Windows, `%APPDATA%\revu\config.toml`.
pub fn path() -> Option<PathBuf> {
    let dir = if cfg!(windows) {
        dirs::config_dir()
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            // The spec ignores a relative path.
            .filter(|dir| dir.is_absolute())
            .or_else(|| dirs::home_dir().map(|home| home.join(".config")))
    };
    Some(dir?.join("revu").join("config.toml"))
}

/// Read the config at [`path`]; the defaults if there is no file.
pub fn load() -> anyhow::Result<Config> {
    match path() {
        Some(path) => load_from(&path),
        None => Ok(Config::default()),
    }
}

/// Read the config at `path`; the defaults if there is no file there.
pub fn load_from(path: &Path) -> anyhow::Result<Config> {
    read(path).with_context(|| format!("config file {}", path.display()))
}

fn read(path: &Path) -> anyhow::Result<Config> {
    let size = match fs::metadata(path) {
        Ok(meta) => meta.len(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(error) => return Err(error.into()),
    };
    if size > MAX_BYTES {
        bail!("{size} bytes: a config file is at most {MAX_BYTES}");
    }
    parse(&fs::read_to_string(path)?)
}

/// Parse the text of a config file.
fn parse(text: &str) -> anyhow::Result<Config> {
    let file: File = toml::from_str(text)?;
    let repos = file
        .favourites
        .repos
        .iter()
        .map(|repo| repo.parse::<RepoName>())
        .collect::<Result<_, _>>()
        .context("in [favourites] repos (owner/name)")?;
    let orgs = file
        .favourites
        .orgs
        .iter()
        .map(|org| org.parse::<OrgName>())
        .collect::<Result<_, _>>()
        .context("in [favourites] orgs")?;
    let favourites = Favourites::new(repos, orgs).context("in [favourites]")?;
    Ok(Config { favourites })
}

// --- The file's layout; unknown keys are mistakes. ---

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    favourites: FavouritesSection,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FavouritesSection {
    #[serde(default)]
    repos: Vec<String>,
    #[serde(default)]
    orgs: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The error and every cause, as revu prints them.
    fn error(text: &str) -> String {
        format!("{:#}", parse(text).unwrap_err())
    }

    #[test]
    fn reads_favourites() {
        let config = parse(
            r#"
            [favourites]
            repos = ["acme/api", "acme/web"]
            orgs = ["acme-platform"]
            "#,
        )
        .unwrap();
        let repos: Vec<String> = config
            .favourites
            .repos()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(repos, ["acme/api", "acme/web"]);
        assert_eq!(config.favourites.orgs()[0].as_str(), "acme-platform");
    }

    #[test]
    fn everything_is_optional() {
        assert_eq!(parse("").unwrap(), Config::default());
        assert_eq!(parse("[favourites]").unwrap(), Config::default());
        let only_orgs = parse("[favourites]\norgs = [\"acme\"]").unwrap();
        assert!(only_orgs.favourites.repos().is_empty());
    }

    #[test]
    fn misspelt_keys_are_mistakes() {
        assert!(error("[favorites]\nrepos = [\"acme/api\"]").contains("unknown field `favorites`"));
        assert!(error("[favourites]\nrepo = [\"acme/api\"]").contains("unknown field `repo`"));
    }

    #[test]
    fn mistakes_say_where() {
        let wrong_type = error("[favourites]\n\nrepos = \"acme/api\"");
        assert!(wrong_type.contains("line 3"), "{wrong_type}");
    }

    #[test]
    fn names_are_checked() {
        let repo = error("[favourites]\nrepos = [\"acme\"]");
        assert!(repo.contains("in [favourites] repos"), "{repo}");
        assert!(repo.contains("\"acme\""), "{repo}");
        // A name that would add a search qualifier is refused.
        let org = error("[favourites]\norgs = [\"acme is:closed\"]");
        assert!(org.contains("in [favourites] orgs"), "{org}");
        assert!(org.contains("invalid organization name"), "{org}");
    }

    #[test]
    fn too_many_favourites_are_refused() {
        let repos: Vec<String> = (0..101).map(|i| format!("\"o/r{i}\"")).collect();
        let text = format!("[favourites]\nrepos = [{}]", repos.join(", "));
        assert!(error(&text).contains("too many favourites: 101"));
    }

    #[test]
    fn a_missing_file_means_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let config = load_from(&dir.path().join("config.toml")).unwrap();
        assert_eq!(config, Config::default());
    }

    #[test]
    fn a_file_with_a_mistake_names_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "[favourites]\nrepos = [\"acme\"]").unwrap();
        let message = format!("{:#}", load_from(&path).unwrap_err());
        assert!(message.starts_with("config file "), "{message}");
        assert!(message.contains("config.toml"), "{message}");
    }

    #[test]
    fn a_huge_file_is_refused_unread() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "#".repeat(MAX_BYTES as usize + 1)).unwrap();
        let message = format!("{:#}", load_from(&path).unwrap_err());
        assert!(message.contains("a config file is at most"), "{message}");
    }

    #[test]
    fn the_path_ends_in_revu_config_toml() {
        let path = path().unwrap();
        assert!(path.ends_with(Path::new("revu").join("config.toml")));
    }
}
