# revu - agent instructions

## Branches
- `main`: the only long-lived branch of the fork. The installed binary is built from it.
- `main` has the upstream `main` (`lucian-augusto/revu`) as of the last sync, and the fork-only changes: the release workflow, the recent filter (`R`), the repo and author filters (`f`, `u`: one popup), the link copy (`y`), the agent review (`A`), the draft toggle (`W`), the merge and close keys (`M`, `X`), the terminal title, this file.
- `feat/<name>`: a short-lived branch for one change. Start it from `main`. Merge it into `main` when the owner accepts the change. Then delete it.
- A branch for a pull request to the upstream repository starts from the upstream `main`. Keep fork-only changes out of it. Keep it on `origin` while the pull request is open.
- Open upstream pull requests: `feat/draft-toggle` (#95), `feat/terminal-title` (#110).
- Do not push, and do not open a pull request, without the owner's go-ahead.

## Local binary
- The installed binary is `~/.local/bin/revu`. It is a symlink to `target/release/revu` in the main checkout (`~/Projects/revu`).
- After a merge into `main` that changes the app code (`crates/`), build there, on `main`:
  `cargo build --release --locked -p revu`
- If the symlink is missing or broken, create it again:
  `ln -sfn "$PWD/target/release/revu" ~/.local/bin/revu`
- Confirm with `revu --version`.

## Test binaries
- Before a merge, give the owner a binary to test the change. Build on the feature branch (a git worktree is permitted), then link the binary:
  `cargo build --release --locked -p revu`
  `ln -sfn "$PWD/target/release/revu" ~/.local/bin/revu_<name>`
- `<name>` is the branch name without `feat/`. Example: `feat/agent-review` gives `revu_agent-review`.
- Do not replace `~/.local/bin/revu` with a test binary.
- After the merge, or when the change is dropped, remove `~/.local/bin/revu_<name>`, the worktree and the branch.
- This rule replaces the global `<tool>_beta` rule in this repository.

## Checks before a commit
- `cargo fmt --all --check`
- `cargo clippy --workspace --all-targets --locked -- -D warnings`
- `cargo test --workspace --locked`
- `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`
- `actionlint` after a change in `.github/workflows/`.

## Release
- `.github/workflows/build.yml` builds Linux and Windows binaries on each push to `main`.
- A tag `v<version>` also publishes a GitHub Release with the binaries.
- The tag must match `version` in `Cargo.toml`. See `README.md`, section Releases.
