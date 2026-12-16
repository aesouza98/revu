# revu — architecture

> Review GitHub pull requests from your terminal, with an AI co-reviewer.

A terminal UI for reviewing GitHub pull requests, with an optional AI review
assistant. Rust, modular monolith, package-by-feature, hexagonal modules.

## 1. Big picture

```
                         ┌──────────────────────────────────────────┐
                         │  app  (binary `revu`)                    │
                         │  ├─ bootstrap.rs   composition root (DI) │
                         │  ├─ config.rs                            │
                         │  ├─ context.rs     feature-to-feature    │
                         │  │                 mapping (ACL)         │
                         │  └─ tui/           driving adapter       │
                         └───────┬──────────────┬─────────────┬─────┘
                  inbound ports  │              │             │
              ┌──────────────────▼──┐ ┌─────────▼───────┐ ┌───▼────────────────┐
              │ pull-requests       │ │ review          │ │ ai-assistant       │
              │  domain/  port/     │ │  domain/ port/  │ │  domain/  port/    │
              │  adapter/github     │ │  adapter/github │ │  adapter/claude_code│
              └─────────┬───────────┘ └───────┬─────────┘ └──────┬─────────────┘
                        │ outbound ports      │                  │
                  ┌─────▼─────────────────────▼──┐        ┌──────▼──────┐
                  │ github  (HTTP/GraphQL infra) │        │ `claude` CLI│
                  └──────────────────────────────┘        └─────────────┘
                  ┌──────────────────────────────┐
                  │ kernel  (shared value objects)│  ← used by every crate
                  └──────────────────────────────┘
```

### Why a Cargo workspace?

Each module is its own crate, so **the compiler enforces module boundaries**.
A feature crate does not list the other feature crates as dependencies, so it
cannot reach into them. Only the `app` crate sees every feature, and it does
the wiring.

## 2. Crates

| Crate | Kind | Responsibility |
|---|---|---|
| `kernel` | shared kernel | Identity value objects: `RepoName`, `PullRequestRef`, `CommitSha`, `DiffSide`, `LineAnchor`. No behaviour, no I/O. |
| `github` | technical infra | Authenticated REST + GraphQL client, pagination, error mapping, token discovery (chain of responsibility: `$GITHUB_TOKEN` → `$GH_TOKEN` → `gh auth token`). No business rules. |
| `pull-requests` | feature | Inbox (PRs that involve me), PR details, changed files, diff parsing, existing comments and reviews. |
| `review` | feature | Draft reviews (inline comments), verdict rules (approve / request changes / comment), publishing, conversation comments. |
| `ai-assistant` | feature | AI review sessions: prompt policy, transcript, streaming agent events. |
| `app` | composition root + UI | Config, DI wiring, mapping between features, ratatui TUI. |

## 3. Inside a feature module (hexagonal)

```
crates/<feature>/src/
├── lib.rs
├── domain/          entities, value objects, domain services, errors
│   ├── model.rs     pure data + invariants (no I/O, no async)
│   └── service.rs   application service: implements inbound ports by
│                    orchestrating domain objects + outbound ports
├── port/
│   ├── inbound.rs   use cases the feature offers (driving side), e.g. `BrowsePullRequests`
│   └── outbound.rs  what it needs from the world (driven side), e.g. `PullRequestFinder`
└── adapter/
    └── github.rs    implements outbound ports; private DTOs; maps errors
```

Rules:

1. `domain` depends on nothing but `kernel` and the std/time/error crates.
   It contains no `reqwest`, `serde` DTOs or terminal code.
2. `port` holds traits (`#[async_trait]`, `Send + Sync`) that use domain types only.
3. `adapter` depends on `port` + `domain` + infra. DTOs never leak out of an adapter.
4. Services receive their dependencies through the constructor as
   `Arc<dyn OutboundPort>`. The UI receives `Arc<dyn InboundPort>`.
   **No service locator, no global state.**
5. Each feature has its own error enum (`thiserror`). Adapters translate infra
   errors into it. Only the binary uses `anyhow`.

## 4. Principles, and where they apply

| Principle / pattern | Where |
|---|---|
| **SRP** | One reason to change per type: the diff parser, the draft-review rules and the prompt policy are separate. |
| **OCP** | New AI backend (raw Messages API, another CLI) = a new `ReviewAgent` adapter; nothing else changes. Same for GitLab later. |
| **LSP** | Any `PullRequestReader` (GitHub, fake, cached) is interchangeable; tests use in-memory fakes. |
| **ISP** | Small ports: `PullRequestFinder` (search) and `PullRequestReader` (details), not one fat "GitHubService". |
| **DIP** | Domain/services depend on port traits; the binary wires concrete adapters. |
| Chain of responsibility | Token discovery (`ChainTokenSource`). |
| Builder | Adapter configuration (`ClaudeCodeAgent::new(..).with_model(..)`). |
| Elm architecture / Command | TUI: `update(&mut App, Msg) -> Vec<Effect>` is pure; an `EffectRunner` performs I/O and feeds results back as `Msg`. |
| Anti-corruption layer | `app/context.rs` maps `pull_requests::PullRequest` → `ai_assistant::ReviewContext`, so features never import each other. |
| Parse, don't validate | `ReviewSubmission` can only be built through `ReviewDraft::prepare`, so an invalid review can't reach the gateway. |

## 5. Key domain concepts

- **Inbox filters:** *Review requested*, *Involved*, *Mine*, *My repos*
  (open PRs in repos I own or collaborate on, or an explicit `watch` list in config).
- **Patch / DiffLine:** a parsed unified diff, with old and new line numbers for
  each line. `DiffLine::anchor()` gives the GitHub `(path, line, side)`
  triple that inline comments attach to.
- **ReviewDraft (aggregate):** pending inline comments kept per PR, plus the commit they were
  written against. `prepare(verdict, body)` enforces:
  - request-changes requires an explanation;
  - comment-only requires a body or at least one inline comment;
  - comments can't be empty.
- **AgentSession:** transcript + status (idle/working) + session id for resuming.
  It is updated only by applying `AgentEvent`s (`SessionStarted`, `Message`,
  `ToolUse`, `Finished`, `Failed`).

## 6. GitHub API usage

| Need | Endpoint |
|---|---|
| Inbox | GraphQL `search(type: ISSUE)` with `is:pr is:open …`; *My repos* = `viewer.repositories` + aliased `repository{pullRequests}` query |
| Details | `GET /repos/{o}/{r}/pulls/{n}` |
| Files + patches | `GET /repos/{o}/{r}/pulls/{n}/files` (paginated) |
| Inline comments | `GET /repos/{o}/{r}/pulls/{n}/comments` |
| Conversation | `GET /repos/{o}/{r}/issues/{n}/comments` |
| Reviews | `GET /repos/{o}/{r}/pulls/{n}/reviews` |
| Submit review | `POST /repos/{o}/{r}/pulls/{n}/reviews` `{commit_id, event, body, comments[{path,line,side,body}]}` |
| Comment | `POST /repos/{o}/{r}/issues/{n}/comments` |

## 7. AI assistant

Port: `ReviewAgent::run(AgentTurn) -> Stream<AgentEvent>`.

First adapter is **Claude Code headless**: `claude -p --output-format stream-json --verbose`.
- The prompt is sent on stdin, so large diffs never hit argv limits.
- `--resume <session_id>` is used for follow-up questions.
- The session's working directory is the local checkout when one is configured, otherwise a scratch dir.
- **Read-only tools only:** `Read`, `Grep`, `Glob`, `git log/show/diff/blame`, `gh pr view/diff`.
  `Edit`/`Write` are disallowed. The agent never posts to GitHub; the human decides.
- The system prompt marks the PR description and diff as **untrusted data**, to guard against prompt injection from PR content.
- Stdout JSON lines are mapped to `AgentEvent`s. When the UI cancels (drops the stream), the child process is killed.

Later, a second adapter could call the Claude Messages API directly over raw HTTP,
because Rust has no official SDK. That would be a new adapter behind the same port.

## 8. TUI

Screens: **Inbox** → **Pull request** (tabs: *Summary*, *Files*, *Assistant*) plus modals
(compose text, help).

| Where | Keys |
|---|---|
| Global | `?` help · `Ctrl+C` quit · `o` open in browser · `r` reload |
| Inbox | `j/k` move · `Tab`/`1-4` filter · `Enter` open · `q` quit |
| PR | `Tab`/`1-3` tabs · `q`/`Esc` back · `a` approve · `x` request changes · `s` submit as comment · `C` conversation comment |
| Files | `j/k` line · `n/p` file · `Ctrl+d/u` page · `c` inline comment · `d` delete draft comment · `A` ask AI about this line |
| Assistant | type + `Enter` send (empty Enter on a new session = full review) · `Esc` cancel/leave · `PgUp/PgDn` scroll |
| Compose modal | `Ctrl+S` submit · `Esc` cancel |

Drafts and AI sessions are kept **per PR**, so leaving a PR loses nothing.

**Untrusted text.** PR titles, bodies, comments, logins, GitHub messages and agent output are written by
other people. Views pass them through `format::plain` before drawing. Each screen's tests render it with
`view::hostile::TEXT` in every such field and call `hostile::assert_safe` on the result.
