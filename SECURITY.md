# Security policy

`revu` holds a GitHub token, shows text written by other people and can start an AI agent, so we take
security reports seriously.

## Reporting a vulnerability

Please **do not open a public issue**. Report it privately with GitHub's
[private vulnerability reporting](https://github.com/lucian-augusto/revu/security/advisories/new)
(*Security* tab → *Report a vulnerability*).

Include what you found, how to reproduce it and what an attacker could do with it. We aim to reply within
a week. Once a fix is released, the advisory is published with credit to you, unless you'd
rather stay anonymous.

## Supported versions

`revu` has no releases yet. Fixes go to `main`.

## Scope

Examples of what we want to hear about:

- the GitHub token leaking (logs, error messages, non-GitHub hosts, child processes)
- text from a pull request changing what the terminal shows or does (escape sequences, bidi tricks)
- a pull request making the AI assistant read files or run commands outside its limits
  ([design](docs/ARCHITECTURE.md#71-security-design-not-implemented-yet))
- anything that posts to GitHub without the user confirming it
