<h1 align="center">
  <br>
  <img src="favicon.svg" alt="Kernex" width="120">
  <br>
  Kernex
  <br>
</h1>

<h4 align="center">The Rust runtime for AI agents.</h4>

<p align="center">
  <a href="https://github.com/kernex-dev/kernex/actions"><img src="https://img.shields.io/github/actions/workflow/status/kernex-dev/kernex/ci.yml?branch=main&style=flat-square" alt="CI"></a>
  <a href="https://crates.io/crates/kernex-runtime"><img src="https://img.shields.io/crates/v/kernex-runtime?style=flat-square" alt="crates.io"></a>
  <a href="https://docs.rs/kernex-runtime"><img src="https://img.shields.io/docsrs/kernex-runtime?style=flat-square" alt="docs.rs"></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-Apache--2.0%20OR%20MIT-blue?style=flat-square" alt="License"></a>
  <a href="https://github.com/kernex-dev/kernex"><img src="https://img.shields.io/github/stars/kernex-dev/kernex?style=flat-square" alt="Stars"></a>
</p>

<p align="center">
  <a href="#prerequisites">Prerequisites</a> &bull;
  <a href="#features">Features</a> &bull;
  <a href="#quick-start">Quick Start</a> &bull;
  <a href="#runtime-api">Runtime API</a> &bull;
  <a href="#hooks">Hooks</a> &bull;
  <a href="#providers">Providers</a> &bull;
  <a href="#skills">Skills</a> &bull;
  <a href="#contributing">Contributing</a>
</p>

---

**Kernex** is a composable Rust framework for building AI agent systems. It provides sandboxed execution, multi-provider AI backends, persistent memory with reward-based learning, skill loading, and topology-driven multi-agent pipelines — all as independent, embeddable crates.

## Prerequisites

- **Rust 1.86+** — Install from [rustup.rs](https://rustup.rs)
- **Cargo** — Comes with Rust

For running examples:
- **Ollama** (optional) — For local AI without API keys. [Install](https://ollama.com)
- **Node.js 18+** (optional) — For MCP-based skills. [Install](https://nodejs.org)

## Features

- **Sandbox-first execution** — tool subprocesses, MCP servers and the agent CLI providers run under Seatbelt (macOS, deny by default) or Landlock (Linux 5.13+, enforcing from 6.2). Writes are confined to the workspace, temp and toolchain cache directories; credential stores and the runtime's own database and config are unreadable; network is off unless a tool declares it, except for the agent CLI providers, which always get the network. In-process file tools reach the workspace and `allowed_paths`, plus `read_paths` and the runtime's `skills/` and `projects/` for reads. See [SECURITY.md](SECURITY.md) for the limits per platform
- **12 AI providers** — Claude Code CLI, OpenCode CLI, Anthropic, OpenAI, Ollama, OpenRouter, Gemini, Groq, Mistral, DeepSeek, Fireworks, xAI; AWS Bedrock via optional `bedrock` feature
- **OpenAI-compatible base URL** — works with LiteLLM, Cerebras, Hugging Face, and any OpenAI-compatible endpoint
- **Dynamic instantiation** — instantiate any provider from a config map at runtime via `ProviderFactory`
- **Streaming API** — `Runtime::complete_stream()` surfaces provider streaming through the public API via `tokio::sync::mpsc::Receiver<StreamEvent>`
- **Agentic run loop** — `Runtime::run()` with configurable turn limits; providers handle tool dispatch internally
- **Hook system** — intercept the tool calls that the HTTP providers run through the built-in tool executor with `HookRunner`: allow, block, audit, or rate-limit before execution. Tool calls made inside the `claude-code` and `opencode` CLIs do not reach the hooks
- **Guardrails** — `GuardrailRunner` trait for semantic input/output filtering: Allow, Block, or Sanitize at the pipeline layer
- **Typed tool schemas** — Auto-generated JSON Schema for tool parameters via `schemars`
- **MCP client** — stdio-based Model Context Protocol for external tool integration; servers start inside the sandbox, only when the skill lists their command in `permissions.commands`, and without network unless the skill declares it
- **Persistent memory** — SQLite-backed conversations, facts, and lessons and outcomes for reward-based learning. The scheduled-task and audit-log tables are storage APIs only: the workspace has no scheduler and no audit writer, so the embedder calls them
- **Pipeline checkpointing** — a SQLite table and `Store` methods for per-phase state (`PhaseCheckpoint`). The code that runs the phases writes the rows and reads them back to resume after a failure
- **Parallel pipeline phases** — declare `parallel_group` on consecutive topology phases; `LoadedTopology::phase_groups()` returns them as one group for the executor to run concurrently
- **Skills.sh compatible** — load skills from `SKILL.md` files with TOML/YAML frontmatter; 12 agent persona skills in `examples/skills/builtin/`
- **Multi-agent pipeline definitions** — `kernex-pipelines` loads and validates TOML topologies (phases, agents, model tiers, retry settings for corrective loops, validation rules). It does not run them: an embedder or the [`kx`](https://github.com/kernex-dev/kernex-agent) CLI executes the phases
- **Declarative agent definitions** — `RuntimeBuilder::from_file(path)` loads TOML agent config without Rust code; YAML (`.yaml` / `.yml`) needs `kernex-core` with the `yaml` feature
- **Trait-based composition** — implement `Provider` or `Store` to plug in your own backends
- **Secure by default** — subprocesses start from a cleared environment, `web_fetch` is off until the host allows hosts, `allowed_tools` offers only the tools it names, recalled memory is marked as data, and provider configs redact API keys in `Debug` output; prompt caching support for Anthropic
- **OpenTelemetry** — the runtime emits `tracing` spans (`kernex.complete`, `kernex.stream`, `kernex.run`). The optional `opentelemetry` feature adds the `opentelemetry` and `tracing-opentelemetry` dependencies and `telemetry::shutdown()`; the embedder installs the exporter and the tracing layer
- **Configurable HTTP timeouts** — `timeout_secs` in `ProviderConfig` (default: 120 s) sets the request timeout of the HTTP providers built by `ProviderFactory`. It does not apply to Bedrock (fixed 120 s) or to the `claude-code` and `opencode` providers (fixed 3600 s per CLI run when built by the factory)

## Architecture

Kernex is a Cargo workspace with 9 composable crates published to crates.io. Two more, `kernex-brain` and `kernex-presets`, are workspace-internal scaffolds (`publish = false`), and `bench/` holds the criterion benchmarks. The published crates:

```mermaid
graph TD
    classDef facade fill:#2B6CB0,stroke:#2C5282,stroke-width:2px,color:#fff
    classDef core fill:#4A5568,stroke:#2D3748,stroke-width:2px,color:#fff
    classDef impl fill:#319795,stroke:#285E61,stroke-width:2px,color:#fff

    U[kernex]:::facade
    R[kernex-runtime]:::facade
    C[kernex-core]:::core
    AC[kernex-adapter-core]:::core
    S[kernex-sandbox]:::impl
    P[kernex-providers]:::impl
    M[kernex-memory]:::impl
    K[kernex-skills]:::impl
    PL[kernex-pipelines]:::impl

    U --> R
    R --> C
    R --> AC
    R --> S
    R --> P
    R --> M
    R --> K
    R --> PL

    AC --> C
    P --> C
    M --> C
    K --> C
    PL --> C
    S -.->|OS Protection| P
```


| Crate | crates.io | Description |
|-------|-----------|-------------|
| [`kernex`](crates/kernex) | [![](https://img.shields.io/crates/v/kernex?style=flat-square)](https://crates.io/crates/kernex) | Umbrella crate; re-exports `kernex-runtime` |
| [`kernex-core`](crates/kernex-core) | [![](https://img.shields.io/crates/v/kernex-core?style=flat-square)](https://crates.io/crates/kernex-core) | Shared types, traits, config, sanitization |
| [`kernex-adapter-core`](crates/kernex-adapter-core) | [![](https://img.shields.io/crates/v/kernex-adapter-core?style=flat-square)](https://crates.io/crates/kernex-adapter-core) | `Adapter` trait + `AdapterId`, `Capability`, `AdapterRegistry` |
| [`kernex-sandbox`](crates/kernex-sandbox) | [![](https://img.shields.io/crates/v/kernex-sandbox?style=flat-square)](https://crates.io/crates/kernex-sandbox) | OS-level sandbox (Seatbelt + Landlock) |
| [`kernex-providers`](crates/kernex-providers) | [![](https://img.shields.io/crates/v/kernex-providers?style=flat-square)](https://crates.io/crates/kernex-providers) | 12 AI providers (+ Bedrock optional), tool executor, MCP client |
| [`kernex-memory`](crates/kernex-memory) | [![](https://img.shields.io/crates/v/kernex-memory?style=flat-square)](https://crates.io/crates/kernex-memory) | SQLite memory, FTS5 search, reward learning, `MemoryStore` trait, soft-delete |
| [`kernex-skills`](crates/kernex-skills) | [![](https://img.shields.io/crates/v/kernex-skills?style=flat-square)](https://crates.io/crates/kernex-skills) | Skill/project loader, trigger matching |
| [`kernex-pipelines`](crates/kernex-pipelines) | [![](https://img.shields.io/crates/v/kernex-pipelines?style=flat-square)](https://crates.io/crates/kernex-pipelines) | TOML topology, multi-agent orchestration |
| [`kernex-runtime`](crates/kernex-runtime) | [![](https://img.shields.io/crates/v/kernex-runtime?style=flat-square)](https://crates.io/crates/kernex-runtime) | Facade crate with `RuntimeBuilder` |

## Quick Start

Add Kernex to your project:

```toml
[dependencies]
kernex-runtime = "0.14"
kernex-core = "0.14"
kernex-providers = "0.14"
tokio = { version = "1", features = ["full"] }
anyhow = "1"
```

Send a message and get a response with persistent memory:

```rust
use kernex_runtime::RuntimeBuilder;
use kernex_core::message::Request;
use kernex_providers::factory::{ProviderConfig, ProviderFactory};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Elegant, environment-based construction via `from_env()`
    // Uses $KERNEX_DATA_DIR, $KERNEX_SYSTEM_PROMPT, and $KERNEX_CHANNEL
    let runtime = RuntimeBuilder::from_env().build().await?;

    let mut config = ProviderConfig::default();
    config.model = Some("llama3.2".to_string());
    config.base_url = Some("http://localhost:11434".to_string());

    let provider = ProviderFactory::create("ollama", config)?;

    let request = Request::text("user-1", "What is Rust?");
    let response = runtime.complete(provider.as_ref(), &request).await?;
    println!("{}", response.text);

    Ok(())
}
```

`runtime.complete()` handles the full pipeline: build context from memory → enrich with skills → send to provider → save exchange.

Use individual crates for fine-grained control:

```rust
use kernex_providers::openai::OpenAiProvider;
use kernex_memory::Store;
use kernex_skills::load_skills;
use kernex_pipelines::load_topology;
```

## Runtime API

`RuntimeBuilder` assembles all subsystems. All options are optional — defaults work out of the box:

```rust
use std::sync::Arc;
use kernex_runtime::RuntimeBuilder;

let runtime = RuntimeBuilder::new()
    .data_dir("~/.my-agent")         // persistent data root, default: ~/.kernex
    .system_prompt("You are...")     // base system prompt prepended every turn
    .channel("cli")                  // channel ID for memory scoping
    .project("my-project")           // project scope for facts and lessons
    .hook_runner(Arc::new(my_hooks)) // lifecycle hook runner (see Hooks section)
    .build()
    .await?;
```

Two completion methods:

| Method | When to use |
|--------|-------------|
| `runtime.complete(&provider, &request)` | Single context-enriched turn. Memory is built, provider runs its internal loop. |
| `runtime.run(&provider, &request, &config)` | Explicit turn-limit control. Sets `max_turns` on the context and fires `on_stop` after completion. |

```rust
use kernex_core::run::{RunConfig, RunOutcome};

let config = RunConfig { max_turns: 20, token_budget: Some(200_000), ..Default::default() };

// `provider` is a concrete provider here. With the `Box<dyn Provider>` that
// `ProviderFactory::create` returns, pass `provider.as_ref()` instead of `&provider`.
match runtime.run(&provider, &request, &config).await? {
    RunOutcome::EndTurn(response) => println!("{}", response.text),
    RunOutcome::MaxTurns => eprintln!("turn limit reached"),
    RunOutcome::BudgetExhausted => eprintln!("token budget reached"),
}
```

## Hooks

Implement `HookRunner` to intercept the tool calls that the HTTP providers run through the built-in tool executor. The `claude-code` and `opencode` providers run tools inside their CLI, where the hooks do not see them:

```rust
use kernex_core::hooks::{HookRunner, HookOutcome};
use async_trait::async_trait;
use serde_json::Value;

#[derive(Debug)]
struct AuditHooks;

#[async_trait]
impl HookRunner for AuditHooks {
    async fn pre_tool(&self, tool_name: &str, _input: &Value) -> HookOutcome {
        tracing::info!("tool: {tool_name}");
        HookOutcome::Allow
        // or: HookOutcome::Blocked("reason".into())  to cancel execution
    }
    async fn post_tool(&self, tool_name: &str, _result: &str, is_error: bool) {
        tracing::debug!("{tool_name} finished, error={is_error}");
    }
    async fn on_stop(&self, _final_text: &str) {}
}

let runtime = RuntimeBuilder::new()
    .hook_runner(Arc::new(AuditHooks))
    .build().await?;
```

`pre_tool` runs before dispatch; returning `Blocked` cancels the tool and returns the reason as a tool error. `post_tool` fires after completion. `on_stop` fires at the end of `Runtime::run()`.

## Providers

Kernex ships with 12 built-in AI providers, plus AWS Bedrock behind an optional feature:

| Provider | Module | API Key Required |
|----------|--------|-----------------|
| Claude Code CLI | `claude_code` | OAuth token or `ANTHROPIC_API_KEY` (or a login in the CLI's own state directory) |
| OpenCode CLI | `opencode` | The API key variable of the model's provider (none for local Ollama) |
| Anthropic | `anthropic` | Yes |
| OpenAI | `openai` | Yes |
| Ollama | `ollama` | No (local) |
| OpenRouter | `openrouter` | Yes |
| Gemini | `gemini` | Yes |
| Groq | `openai` (factory name `groq`) | Yes |
| Mistral | `openai` (factory name `mistral`) | Yes |
| DeepSeek | `openai` (factory name `deepseek`) | Yes |
| Fireworks | `openai` (factory name `fireworks`) | Yes |
| xAI | `openai` (factory name `xai`) | Yes |
| AWS Bedrock | `bedrock` | Yes (SigV4 / AWS creds) |

### Sandboxed coding agents without vendor lock-in

`claude-code` and `opencode` both run a full coding agent CLI inside the kernex OS sandbox (Seatbelt on macOS, Landlock on Linux). Without a workspace path each call gets an empty temporary directory. `opencode` works with any model OpenCode supports, local Ollama models included. Pass the model as `provider/model`:

```rust
use kernex_providers::factory::{ProviderConfig, ProviderFactory};

let provider = ProviderFactory::create("opencode", ProviderConfig {
    model: Some("ollama/qwen3-coder:30b".into()),
    workspace_path: Some("/path/to/workspace".into()),
    ..Default::default()
})?;
```

Tool permissions (`Context::allowed_tools`) and MCP servers are injected per call through `OPENCODE_CONFIG_CONTENT`. Permissions are always `allow` or `deny`, never `ask`, so a headless run cannot stall on a prompt. `None` offers every tool, an empty list none. Without a list the CLI keeps its own permission checks; set `ProviderConfig::cli_permission_bypass` to turn them off. Only MCP servers that declare network access are passed to a CLI, since the CLI starts them itself. The CLIs' own fetch and search tools run only when `web_fetch` is `AllowAll`. Both CLIs keep their state under `cli/` in the data directory and read none of your own config (`~/.claude`, `~/.config/opencode`). Claude Code needs an OAuth token, `ANTHROPIC_API_KEY`, or a login made once with `CLAUDE_CONFIG_DIR` set to `ClaudeCodeProvider::cli_config_dir()`. OpenCode gets new config, data and cache directories for every call, does not use `opencode auth login` logins and keeps no session between calls. It receives only the API key variable of the provider its model names; `OpenCodeProvider::with_env_passthrough` adds others.

### Prompt caching (Anthropic)

Place `KERNEX_CACHE_BOUNDARY` in your system prompt to split it into a cached stable prefix and a dynamic per-turn suffix. Anthropic caches the stable prefix across turns, reducing token costs on long sessions.

```rust
use kernex_providers::anthropic::CACHE_BOUNDARY;

let system = format!(
    "You are a coding assistant.\n{CACHE_BOUNDARY}\nActive project: {}.",
    project_name
);

let runtime = RuntimeBuilder::new()
    .system_prompt(&system)
    .build().await?;
```

Text before the marker gets `cache_control: ephemeral`. Text after is sent as a plain block each turn. Prompt caching is generally available, so no `anthropic-beta` header is sent.

### Using any OpenAI-compatible endpoint

The OpenAI provider accepts a custom `base_url`, making it work with any compatible service:

```rust
use kernex_providers::openai::OpenAiProvider;

// LiteLLM proxy
let provider = OpenAiProvider::from_config(
    "http://localhost:4000/v1".into(),
    "sk-...".into(),
    "gpt-4".into(),
    None,
)?;

// DeepSeek
let provider = OpenAiProvider::from_config(
    "https://api.deepseek.com/v1".into(),
    "sk-...".into(),
    "deepseek-flash".into(),
    None,
)?;

// Cerebras
let provider = OpenAiProvider::from_config(
    "https://api.cerebras.ai/v1".into(),
    "csk-...".into(),
    "gpt-oss-120b".into(),
    None,
)?;
```

### Implementing a custom provider

```rust
use kernex_core::traits::Provider;
use kernex_core::context::Context;
use kernex_core::message::Response;

#[async_trait::async_trait]
impl Provider for MyProvider {
    fn name(&self) -> &str { "my-provider" }
    fn requires_api_key(&self) -> bool { true }
    async fn is_available(&self) -> bool { true }

    async fn complete(&self, context: &Context) -> kernex_core::error::Result<Response> {
        // Your implementation here
        todo!()
    }
}
```

## Project Structure

```
~/.kernex/                  # Default data directory
├── config.toml             # Optional; read only when its path is passed to RuntimeBuilder::from_file
├── memory.db               # SQLite persistent memory
├── cli/                    # State for the claude-code and opencode CLIs
├── mcp/                    # Working directory for MCP servers
├── skills/                 # Skill definitions
│   └── my-skill/
│       └── SKILL.md        # TOML/YAML frontmatter + instructions
├── projects/               # Project definitions
│   └── my-project/
│       └── AGENTS.md       # Project instructions + skills (or ROLE.md)
└── topologies/             # Pipeline definitions
    └── my-pipeline/
        ├── TOPOLOGY.toml   # Phase definitions
        └── agents/         # Agent .md files
```

## Examples

| Example | Description | Prerequisites | Run |
|---------|-------------|---------------|-----|
| `hello_world` | One request to a local LLM, no memory or skills | Ollama running | `cargo run --example hello_world` |
| `simple_chat` | Interactive chat with local LLM | Ollama running | `cargo run --example simple_chat` |
| `memory_agent` | Stores facts and lessons in an in-memory store, then exits with a `CHECK constraint failed` error at its outcome step (it passes a score of 5; the table accepts -1, 0 and 1) | None | `cargo run --example memory_agent` |
| `skill_loader` | Load skills and match triggers | None | `cargo run --example skill_loader` |
| `pipeline_loader` | Multi-agent topology demo | None | `cargo run --example pipeline_loader` |
| `full_stack` | Meant to show memory, skill matching and two sequential `Runtime::complete` calls against a mock provider (no corrective loop, no topology). It exits at step 2 with the same `CHECK constraint failed` error when it stores an outcome with score 5, before the skill matching and provider calls run | None | `cargo run --example full_stack` |

All examples are in [`crates/kernex-runtime/examples/`](crates/kernex-runtime/examples/).

## Skills

Kernex supports [Skills.sh](https://skills.sh) compatible skills. 21 ready-to-use skills included: 9 tool-integration skills and 12 builtin agent personas.

### Tool skills

| Skill | Backend | Description |
|-------|---------|-------------|
| **filesystem** | MCP | Secure file operations |
| **git** | MCP | Repository operations |
| **playwright** | MCP | Browser automation |
| **github** | MCP | GitHub API integration |
| **postgres** | MCP | PostgreSQL read-only access |
| **sqlite** | MCP | SQLite read/write access |
| **brave-search** | MCP | Web search via Brave API |
| **pdf** | CLI | Extract text from PDFs |
| **webhook** | CLI | Send HTTP webhooks |

See [examples/skills/](examples/skills/) for documentation and templates.

### Builtin agent skills

12 agent persona skills ship in `examples/skills/builtin/`. Install all at once:

```bash
cp -r examples/skills/builtin/* ~/.kernex/skills/
```

| Skill | Purpose |
|-------|---------|
| `frontend-developer` | UI/UX, component architecture |
| `backend-architect` | APIs, databases, system design |
| `security-engineer` | Threat modeling, secure code review |
| `devops-automator` | CI/CD, infrastructure, containers |
| `reality-checker` | Assumptions audit, edge case analysis |
| `api-tester` | API contract and integration testing |
| `performance-benchmarker` | Profiling and optimization |
| `senior-developer` | Cross-domain code review |
| `ai-engineer` | ML/AI integration patterns |
| `accessibility-auditor` | WCAG, a11y review |
| `agents-orchestrator` | Multi-agent workflow design |
| `project-manager` | Planning, scope, delivery |

Skills activate automatically when a message matches their `trigger` frontmatter. No configuration needed beyond placing the file.

### Creating custom skills

```bash
# Copy the template
cp -r examples/skills/_template ~/.kernex/skills/my-skill

# Edit SKILL.md with your triggers and MCP config
# See examples/skills/README.md for full guide
```

## Common Errors

### "Unknown provider type: xyz"

The provider name is matched case-insensitively. Valid values: `openai`, `anthropic`, `ollama`, `gemini`, `openrouter`, `claude-code`, `opencode`, `groq`, `mistral`, `deepseek`, `fireworks`, `xai`, plus `bedrock` when the `bedrock` feature is enabled.

### "config error: failed to create data dir"

Ensure `~/.kernex/` is writable:

```bash
mkdir -p ~/.kernex && chmod 755 ~/.kernex
```

### "<provider> request failed: ..."

An HTTP request failed on every attempt. One cause is a response slower than the configured timeout (default 120 s). Check your internet connection or set `timeout_secs` in `ProviderConfig` to a higher value.

### "Ollama not available"

Ollama server isn't running. Start it in a separate terminal:

```bash
ollama serve
```

### "model not found" (Ollama)

Pull the model first:

```bash
ollama pull llama3.2
```

## Development

```bash
# Build all crates
cargo build --workspace

# Run all tests
cargo test --workspace

# Lint
cargo clippy --workspace -- -D warnings

# Format
cargo fmt --check
```

### Benchmarks

`cargo bench -p kernex-bench` runs the criterion benchmarks in [`bench/`](bench/). CI fails a change that pushes the `memory_search_cold_start` median past 50 ms. Committed baseline: [`docs/bench-baseline-2026-05-10-cold-start.txt`](docs/bench-baseline-2026-05-10-cold-start.txt).

## Versioning

This project follows [Semantic Versioning](https://semver.org/). All published crates share the same version number. Before 1.0, a minor bump (0.12 to 0.13) can break the API; see the Breaking sections in [CHANGELOG.md](CHANGELOG.md).

- **MAJOR** — breaking API changes
- **MINOR** — new features, backward compatible
- **PATCH** — bug fixes, backward compatible

See [CHANGELOG.md](CHANGELOG.md) for release history. Security fixes land on the current and previous minor; see [SECURITY.md](SECURITY.md#supported-versions).

## Contributing

Contributions are welcome. Please:

1. Fork the repository
2. Create a feature branch (`git checkout -b feat/my-feature`)
3. Ensure all checks pass: `cargo build && cargo clippy -- -D warnings && cargo test && cargo fmt --check`
4. Commit with conventional commits (`feat:`, `fix:`, `refactor:`, `docs:`, `test:`)
5. Open a Pull Request

## License

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option.
