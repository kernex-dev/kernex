# AGENTS.md

Instructions for coding agents (Codex, Cursor, Gemini, Aider, Claude Code
and others) that work in this repository.

## Quick links

- Architecture, crates and API overview: [`README.md`](README.md)
- Code standards, tracing rules and commit style: [`CONTRIBUTING.md`](CONTRIBUTING.md)
- Security policy and sandbox limits: [`SECURITY.md`](SECURITY.md)
- Release history: [`CHANGELOG.md`](CHANGELOG.md)

## Pre-commit gate

Every change must pass:

```
cargo build --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo fmt --all -- --check
cargo deny check
```

CI runs the same set on Linux and macOS. See
[`.github/workflows/ci.yml`](.github/workflows/ci.yml).

## Authorship

Do not add `Co-Authored-By` trailers or rewrite AI-tool authorship via
`.mailmap`. Commits are signed by the human who reviewed and pushed them; the
agent's involvement is a working detail, not a contributor.
