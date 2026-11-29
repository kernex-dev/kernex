# kernex-pipelines

Multi-agent topology definitions for the [Kernex](https://github.com/kernex-dev/kernex) AI agent runtime.

Loads and validates declarative pipeline topologies: a `TOPOLOGY.toml` with phases, agents, model tiers, retry settings and validation rules, plus one `.md` file per agent. `LoadedTopology::phase_groups()` groups consecutive phases that share a `parallel_group` name. The crate does not run phases: an embedder or the [`kx`](https://github.com/kernex-dev/kernex-agent) CLI calls a `Provider` for each phase and applies the retry and validation settings.

A topology can describe patterns like:

- **2-phase analyst → synthesizer** (a planner reviews a problem, a builder turns the plan into output)
- **N-way reality-check fan-out** (one agent produces, several review, a reducer aggregates)
- **Sequential evaluators** with a final ship/reject gate

[`kernex-runtime`](https://crates.io/crates/kernex-runtime) re-exports this crate as `kernex_runtime::pipelines`. The runtime does not load or run topologies itself; call `load_topology(data_dir, name)` and drive the phases from your own code.

## Documentation

- API reference: <https://docs.rs/kernex-pipelines>
- Project overview: <https://github.com/kernex-dev/kernex>

## License

Apache-2.0 OR MIT.
