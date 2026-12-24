# revu

[![CI](https://github.com/lucian-augusto/revu/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/lucian-augusto/revu/actions/workflows/ci.yml?query=branch%3Amain)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/lucian-augusto/revu/badge)](https://scorecard.dev/viewer/?uri=github.com/lucian-augusto/revu)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#license)
[![MSRV](https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Flucian-augusto%2Frevu%2Fmain%2FCargo.toml&query=%24.workspace.package%5B%27rust-version%27%5D&label=MSRV&prefix=%E2%89%A5%20&color=blue)](Cargo.toml)

> Review GitHub pull requests from your terminal, with an AI co-reviewer.

`revu` is a terminal UI for the review side of GitHub:

- see the open PRs that need you (review requested, involved, yours, your repos, your favourites);
- read the description, the changed files and a coloured diff, with existing comments in place;
- leave inline comments, approve, request changes or comment;
- start an AI review session (Claude Code) next to the diff and ask follow-up questions.
  The assistant only reads; you decide what gets posted.

> **Status:** early development. See [docs/ROADMAP.md](docs/ROADMAP.md) for what works today.

## Requirements

- Rust 1.88+ (edition 2024)
- A GitHub token: `revu` uses `$GITHUB_TOKEN`, `$GH_TOKEN` or your [`gh`](https://cli.github.com/) login, in that order
- Optional, for the AI assistant: [Claude Code](https://code.claude.com) (`claude`) on your `PATH`

## Build and run

```sh
cargo run --release
```

To open one pull request straight away, name it or paste its link. It can be closed or merged, too; `q` goes
to the list:

```sh
cargo run --release -- 'owner/repo#123'
cargo run --release -- https://github.com/owner/repo/pull/123
```

With revu running, `o` on the PR list does the same: type the name or paste the link, then `Enter`.
`O` opens the selected pull request on GitHub. `y` copies its link and title to the clipboard, as `<link> - <title>`; it works on the pull request's screen too.

`A` picks an agent, Claude Code or Devin CLI, then a skill, `/review` or `/deep-review`. It hands the terminal to the agent with the skill and `org/repo#N` as its first prompt: the agent needs both skills. revu comes back when the agent exits.

`R` on the PR list shows only the pull requests updated in the last 2 weeks; `R` again shows all.

`f` on the PR list picks the repositories shown: `Space` hides or shows one, `Enter` shows only that one, `a` shows all again. `u` does the same for authors: it hides the pull requests of the authors you pick. Both are in one popup: `Tab` switches between the repositories and the authors. revu saves both choices when it quits (`state.toml`, next to the config file) and starts with them.

`W` marks a pull request you opened, or one picked on the *My repos* tab, ready for review, or a draft again. `M` merges and `X` closes one the same way. revu reads it from GitHub first and asks for the key again.

## Install

There are no release binaries: build `revu` on your machine.

```sh
git clone https://github.com/aesouza98/revu
cd revu
cargo build --release --locked -p revu
install -m 755 target/release/revu ~/.local/bin/revu   # or any directory on your PATH
```

On Windows, copy `target\release\revu.exe` to a directory on your `PATH`.

Or, in one step (the binary goes to `~/.cargo/bin`):

```sh
cargo install --locked --git https://github.com/aesouza98/revu revu
```

To update, `git pull` in the clone, then build and install again.

## Configuration (optional)

`revu` runs without a config file. To add a *Favourites* tab, the first one, with the open pull requests
of the repositories and organizations you follow, create `~/.config/revu/config.toml`
(`$XDG_CONFIG_HOME/revu/config.toml` if that is set, `%APPDATA%\revu\config.toml` on Windows):

```toml
[favourites]
repos = ["acme/api", "acme/web"]
orgs = ["acme-platform"]   # every repository of an organization (or a user)
```

Up to 100 favourites in all. The *My repos* tab covers repositories you own or were added to as a
collaborator; repositories you reach through an organization's teams aren't in it, so add the
organization here. A favourite GitHub doesn't know (a typo, or one your token can't see) gets a warning
on the tab.

The PR list starts sorted by age, youngest first. To start with another sort, pick it in the sort menu
(`s`) and press `Ctrl+S` to save it, or write it yourself:

```toml
[pr_list]
sort = "review"       # pull-request, title, author, changes, ci, review or age
order = "descending"  # optional: ascending if left out
```

Saving changes only those two lines: your comments, layout and other sections stay as you wrote them.

A mistake in the file, such as an unknown key or an invalid name, stops `revu` with a message that says
where.

## Which GitHub token to use

`revu` can do whatever its token can do, so give it no more than it needs. Your `gh` login usually also has
`workflow`, `gist` and `admin:public_key` access, which `revu` doesn't use.

- **Fine-grained token (recommended)**: [create one](https://github.com/settings/personal-access-tokens/new)
  with *Pull requests: Read and write* and *Contents: Read* (*Metadata: Read* is added automatically), an
  expiry date, and only the repositories you review. A fine-grained token covers one account or
  organization, and some organizations must approve it first. To merge, it also needs *Contents: Read and
  write*; closing needs only *Pull requests: Read and write*. A token without it still does everything else.
- **Classic token**, if you review across many organizations: `repo` scope (`public_repo` if you only review
  public repositories).

Don't type the token on the command line (`GITHUB_TOKEN=ghp_… revu`): it stays in your shell history.
Either let `gh` store it in your system keychain (where there is none, as on headless Linux or in
containers, `gh` warns and keeps it in plain text in `~/.config/gh/hosts.yml`):

```sh
gh auth login --with-token   # paste the token, then Ctrl+D
revu
```

or read it without echoing it, for the current shell session only (`read -rs` is bash/zsh syntax):

```sh
read -rs GITHUB_TOKEN && export GITHUB_TOKEN   # paste the token, then Enter
revu
```

`revu` sends the token only over HTTPS to the GitHub API and never writes it to its log.

## Security

See [SECURITY.md](SECURITY.md) to report a vulnerability.

## Design

`revu` is a modular monolith. Each feature (`pull-requests`, `review`, `ai-assistant`) is its own crate,
built as a hexagon: `domain`, `port` and `adapter`.

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): structure, rules and patterns
- [docs/diagrams.html](docs/diagrams.html): diagrams of the architecture and the main flows
- [docs/ROADMAP.md](docs/ROADMAP.md): implementation phases

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion
in this work, as defined in the Apache-2.0 license, shall be dual licensed as above, without any
additional terms or conditions.
