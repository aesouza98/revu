# revu - agent instructions

## Branches
- `main`: the fork's main. It has fork-only changes: the release workflow, the recent filter (`R`), the repo and author filters (`f`, `u`: one popup), the link copy (`y`), the agent review (`A`), this file.
- `feat/draft-toggle`: for the pull request to the upstream repository (`lucian-augusto/revu`). It starts from the upstream `main`. Keep fork-only changes out of it.
- `feat/polling`: only on `origin`. The upstream pull request #94 is closed. It is not in `integration`: the auto-refresh was removed there.
- `feat/merge-close`: fork only. It is stacked on `feat/draft-toggle`.
- `integration`: `main`, the upstream `main`, the upstream pull request #91 and every `feat/` branch but `feat/polling`, merged. The local binary is built from it.
- Do not push, and do not open a pull request, without the owner's go-ahead.

## Local binary
- After a change to the app code (`crates/`), merge the changed branch into `integration`. Then build there:
  `cargo build --release --locked -p revu`
- The installed binary is `~/.local/bin/revu`. It is a symlink to `target/release/revu`. The build updates it.
- If the symlink is missing or broken, create it again:
  `ln -sfn "$PWD/target/release/revu" ~/.local/bin/revu`
- Confirm with `revu --version`.

## One binary only
- Keep one installed binary: `~/.local/bin/revu`.
- Do not copy the binary. Do not create `revu_beta`, versioned names or backups.
- Do not use `--target`, `--target-dir`, `cargo install` or git worktrees for local builds. They create more binaries.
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
