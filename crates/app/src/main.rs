//! revu: review GitHub pull requests from your terminal.
//!
//! This crate is the composition root: it builds the adapters, injects them
//! into the feature services ([`bootstrap`]) and runs the TUI ([`tui`]).

mod bootstrap;
mod cli;
mod config;
mod logging;
mod state;
mod target;
mod tui;

use cli::Command;
use revu_github::WEB_HOST;
use revu_kernel::WebUrl;

const HELP: &str = "\
revu: review GitHub pull requests from your terminal

USAGE:
    revu [OPTIONS] [PULL_REQUEST]

PULL_REQUEST:
    Open this one straight away, as owner/repo#123 or its GitHub link.
    Without it, revu starts on the list.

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

    Up to 100 in all. The PR list's sort (Ctrl+S in its sort menu saves it),
    and whether the list refreshes on its own (p pauses it while revu runs):

        [pr_list]
        sort = \"review\"       # pull-request, title, author, changes, ci, review, age
        order = \"descending\"  # optional: ascending if left out
        auto_refresh = false  # optional: every 30 seconds if left out

    A mistake in the file stops revu and says where.

STATE:
    The repositories and the authors the PR list hides or shows (f, u)
    are saved when revu quits, in state.toml next to the config file.

LOGS:
    Written to the user cache directory (revu/revu.log).
    Set REVU_LOG (e.g. REVU_LOG=debug) to change the level of revu's own
    lines; libraries log warnings only. At debug, it also records how long
    each GitHub request, each load and any slow screen draw takes.
    A full filter is used as written: REVU_LOG=debug,h2=debug.
";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let pull_request = match cli::parse(std::env::args().skip(1))? {
        Command::Help => {
            print!("{HELP}");
            return Ok(());
        }
        Command::Version => {
            println!("revu {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Command::Run(pull_request) => pull_request,
    };
    // Built before the UI takes over the terminal, so an error is readable.
    let pull_request = pull_request
        .map(|id| WebUrl::pull_request(WEB_HOST, &id).map(|url| (id, url)))
        .transpose()?;

    match logging::init() {
        Ok(path) => tracing::info!(log = %path.display(), "revu starting"),
        // Printed before the TUI takes over; it is still there after you quit.
        Err(reason) => eprintln!("revu: running without a log ({reason})"),
    }
    let config = config::load()?;
    let sort = config.sort;
    let auto_refresh = config.auto_refresh;
    let saved = state::load();
    let services = bootstrap::wire(config).await?;
    let shown = tui::run(services, pull_request, sort, auto_refresh, saved.clone()).await?;
    if shown != saved
        && let Err(error) = state::save(&shown)
    {
        tracing::warn!("the filters were not saved: {error:#}");
        eprintln!("revu: the filters were not saved ({error:#})");
    }
    Ok(())
}
