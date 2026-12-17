//! revu: review GitHub pull requests from your terminal.
//!
//! This crate is the composition root: it builds the adapters, injects them
//! into the feature services ([`bootstrap`]) and runs the TUI ([`tui`]).

mod bootstrap;
mod config;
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

CONFIG:
    Optional: ~/.config/revu/config.toml ($XDG_CONFIG_HOME/revu if set;
    %APPDATA%\\revu on Windows). Favourites get a tab of their own, first:

        [favourites]
        repos = [\"acme/api\", \"acme/web\"]
        orgs = [\"acme-platform\"]    # every repository of an organization

    Up to 100 in all. A mistake in the file stops revu and says where.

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

    match logging::init() {
        Ok(path) => tracing::info!(log = %path.display(), "revu starting"),
        // Printed before the TUI takes over; it is still there after you quit.
        Err(reason) => eprintln!("revu: running without a log ({reason})"),
    }
    let config = config::load()?;
    let services = bootstrap::wire(config).await?;
    tui::run(services).await
}
