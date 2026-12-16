use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tracing_subscriber::EnvFilter;

/// When the log grows past this, it is moved to `revu.log.old` at start-up.
const MAX_LOG_BYTES: u64 = 10 * 1024 * 1024;

/// Log to `<cache dir>/revu/revu.log`: the terminal belongs to the TUI.
/// Returns the log path, or `None` if logging couldn't be set up.
pub fn init() -> Option<PathBuf> {
    let dir = dirs::cache_dir()?.join("revu");
    let (path, file) = open_log(&dir).ok()?;
    let filter = EnvFilter::try_from_env("REVU_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(Mutex::new(file))
        .with_ansi(false)
        .try_init()
        .ok()?;
    Some(path)
}

/// The log names private repositories and quotes GitHub errors, so on Unix
/// only the user can read it: the directory is 0700 and the file 0600, even
/// if an older version created them with looser permissions.
fn open_log(dir: &Path) -> io::Result<(PathBuf, File)> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)?;
    restrict(dir, 0o700)?;

    let path = dir.join("revu.log");
    if fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_LOG_BYTES) {
        fs::rename(&path, dir.join("revu.log.old"))?;
    }

    let mut options = File::options();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(&path)?;
    restrict(&path, 0o600)?;
    Ok((path, file))
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn restrict(_: &Path, _: u32) -> io::Result<()> {
    // Windows: the per-user cache directory is already private to the user.
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("revu-log-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[cfg(unix)]
    #[test]
    fn log_is_private_to_the_user() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("private");
        // Simulate files left by an older version with default permissions.
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(dir.join("revu.log"), "old").unwrap();
        fs::set_permissions(dir.join("revu.log"), fs::Permissions::from_mode(0o644)).unwrap();

        let (path, _file) = open_log(&dir).unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&path), 0o600);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_large_log_is_moved_aside() {
        let dir = temp_dir("rotate");
        fs::create_dir_all(&dir).unwrap();
        let big = File::create(dir.join("revu.log")).unwrap();
        big.set_len(MAX_LOG_BYTES + 1).unwrap();

        let (path, _file) = open_log(&dir).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
        assert!(dir.join("revu.log.old").exists());
        fs::remove_dir_all(dir).ok();
    }
}
