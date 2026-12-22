//! The agent's working directory: a fresh folder only the user can open,
//! holding only the files revu wrote. Under `--restricted` the agent's
//! file tools can't leave it.

use std::fs;
use std::io;
use std::path::{Component, Path};

use tempfile::TempDir;

use crate::domain::ScratchFile;

/// A new, empty, private folder, removed when dropped.
pub fn create() -> io::Result<TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("revu-assistant-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder.tempdir()
}

/// Write `files` into `dir`. revu names them, but a name is checked again
/// here, where it touches the disk: plain relative parts only.
pub fn write(dir: &Path, files: &[ScratchFile]) -> io::Result<()> {
    for file in files {
        if !is_plain(&file.name) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("not a plain relative file name: {:?}", file.name),
            ));
        }
        let path = dir.join(&file.name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, &file.content)?;
    }
    Ok(())
}

/// ASCII letters, digits, `.`, `_` and `-` in parts joined by `/`; no
/// empty part, `.` or `..`, nothing absolute.
fn is_plain(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'))
        && name.split('/').all(|part| !part.is_empty())
        && Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> ScratchFile {
        ScratchFile {
            name: name.into(),
            content: "data".into(),
        }
    }

    #[test]
    fn files_are_written_where_revu_named_them() {
        let dir = create().unwrap();
        write(dir.path(), &[file("diff/0001.diff"), file("notes.txt")]).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("diff/0001.diff")).unwrap(),
            "data"
        );
        assert!(dir.path().join("notes.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_can_open_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = create().unwrap();
        let mode = fs::metadata(dir.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn a_name_that_could_leave_the_folder_is_refused() {
        let dir = create().unwrap();
        for bad in [
            "",
            "../x",
            "diff/../../x",
            "/etc/passwd",
            "a//b",
            "./a",
            "a/",
            "C:\\x",
            "a\\..\\b",
            "ü",
        ] {
            assert!(write(dir.path(), &[file(bad)]).is_err(), "{bad:?}");
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
