//! revu: review GitHub pull requests from your terminal.
//!
//! This crate is the composition root: it builds the adapters, injects them
//! into the feature services ([`bootstrap`]) and runs the TUI ([`tui`]).

mod bootstrap;
mod logging;
mod tui;

const HELP: &str = "\
revu: review GitHub pull requests from your terminal

USAGE:
    revu [OPTIONS]

OPTIONS:
    -h, --help       Print this help
    -V, --version    Print the version

GITHUB ACCESS:
    revu uses $GITHUB_TOKEN, then $GH_TOKEN, then `gh auth token`.

LOGS:
    Written to the user cache directory (revu/revu.log).
    Set REVU_LOG (e.g. REVU_LOG=debug) to change the level.
";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if let Some(arg) = std::env::args().nth(1) {
        match arg.as_str() {
            "-h" | "--help" => print!("{HELP}"),
            "-V" | "--version" => println!("revu {}", env!("CARGO_PKG_VERSION")),
            other => anyhow::bail!("unknown argument `{other}` (see `revu --help`)"),
        }
        return Ok(());
    }

    if let Some(path) = logging::init() {
        tracing::info!(log = %path.display(), "revu starting");
    }
    let services = bootstrap::wire().await?;
    tui::run(services).await
}
