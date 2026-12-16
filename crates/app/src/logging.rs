use std::fs::{self, File};
use std::path::PathBuf;
use std::sync::Mutex;

use tracing_subscriber::EnvFilter;

/// Log to `<cache dir>/revu/revu.log`: the terminal belongs to the TUI.
/// Returns the log path, or `None` if logging couldn't be set up.
pub fn init() -> Option<PathBuf> {
    let dir = dirs::cache_dir()?.join("revu");
    fs::create_dir_all(&dir).ok()?;
    let path = dir.join("revu.log");
    let file = File::options().create(true).append(true).open(&path).ok()?;
    let filter = EnvFilter::try_from_env("REVU_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(Mutex::new(file))
        .with_ansi(false)
        .try_init()
        .ok()?;
    Some(path)
}
