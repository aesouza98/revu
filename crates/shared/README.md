# Shared libraries

Crates here have no domain and no ports. They are the plumbing several features need, so that
none of them has to own it.

| Crate | Who may use it |
|---|---|
| `kernel` | every crate, `domain/` included: value objects and the untrusted-text filter, no I/O |
| `github` | a feature's `adapter/` and `app` only: the GitHub client (auth, HTTP, pagination) |

Business rules don't belong here. If something here grows rules of its own, it becomes a feature
crate of its own, directly under `crates/`. See [docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md), section 2.
