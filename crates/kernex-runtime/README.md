# kernex-runtime

Top-level runtime that ties the [Kernex](https://github.com/kernex-dev/kernex) workspace together.

Most consumers should start here. `RuntimeBuilder` composes:

- A `Provider` from [`kernex-providers`](https://crates.io/crates/kernex-providers) (or your own)
- The `Store` from [`kernex-memory`](https://crates.io/crates/kernex-memory) (SQLite-backed history, facts, recall, outcomes, token usage)
- Skill loading and trigger matching from [`kernex-skills`](https://crates.io/crates/kernex-skills)
- Tool execution with sandbox enforcement from [`kernex-sandbox`](https://crates.io/crates/kernex-sandbox)
- The topology loader from [`kernex-pipelines`](https://crates.io/crates/kernex-pipelines), re-exported as `kernex_runtime::pipelines`. The runtime does not run pipelines; an embedder or the [`kx`](https://github.com/kernex-dev/kernex-agent) CLI executes the phases

A typical request flows: build context from memory → enrich with matched skills → call provider → persist exchange → record token usage. `Runtime::complete` and `Runtime::complete_stream` cover the standard and streaming paths; `Runtime::run` makes one provider call with the turn limit and token budget of a `RunConfig`. When the provider ends its turn normally, it fires the `on_stop` hook; a run that stops at the turn limit or the token budget returns `RunOutcome::MaxTurns` or `RunOutcome::BudgetExhausted` without firing it. Recalled memory reaches the provider inside a block marked as data. A call whose `ContextNeeds::store` is `false` (`complete_with_needs`, `complete_stream_with_needs`, or `RunConfig::needs`) leaves memory as it was.

The runtime does not build providers. Give a provider the runtime's data directory (`ProviderConfig::data_dir`, or `SandboxDirs`) so its tool calls cannot write the runtime's own state, and turn `web_fetch` on through `ProviderConfig::web_fetch` if your agents need it.

## Quick start

```rust,ignore
use kernex_runtime::RuntimeBuilder;
use kernex_core::message::Request;

let runtime = RuntimeBuilder::new()
    .data_dir("~/.kernex")
    .system_prompt("You are a helpful assistant.")
    .build()
    .await?;

let request = Request::text("user-1", "Hello!");
let response = runtime.complete(&provider, &request).await?;
println!("{}", response.text);
```

## Documentation

- API reference: <https://docs.rs/kernex-runtime>
- Project overview: <https://github.com/kernex-dev/kernex>

## License

Apache-2.0 OR MIT.
