# kernex-bench

Criterion benchmarks for the Kernex runtime.

## Benchmarks

### `cold_start`

This benchmark holds two measurements.

`cold_start/RuntimeBuilder::build` measures `RuntimeBuilder::build()`
wall-clock time: from calling `RuntimeBuilder::new()` through the awaited
`build()` completion, on a new temporary data directory each iteration.

This includes:

- Data directory creation (`tokio::fs::create_dir_all`)
- SQLite store initialization (`Store::new`, schema migration)

`cold_start/memory_search_cold_start` opens a SQLite store that already holds
200 seeded exchanges (`Store::new`) and runs one FTS5 search on it.

### `memory`

Builds 1, 5, and 10 `Runtime` instances in parallel with
`futures::future::join_all` and prints the difference in process RSS between
just before the builds and just after them, while the instances are alive.

The two platforms read different values. On Linux, RSS is the current
resident set (`VmRSS` in `/proc/self/status`). On macOS it is the peak
resident set of the process so far (`ru_maxrss` from
`getrusage(RUSAGE_SELF)`), which never goes down, so the printed delta is
zero for any iteration that does not set a new peak. On other platforms the
benchmark reports zero.

**Note:** RSS includes shared library pages mapped once per process, and
absolute numbers vary across OS and toolchain versions. The time Criterion
reports for this benchmark is the time to create, build and drop the
instances, not a memory figure.

## Running

```bash
# All benchmarks
cargo bench

# Single benchmark
cargo bench --bench cold_start
cargo bench --bench memory

# Print RSS deltas to stderr
cargo bench --bench memory -- --nocapture
```

HTML reports are written to `../target/criterion/`.

## Environment

This file gives no reference figures: results depend on hardware, storage,
OS and toolchain. Times will be higher on spinning disks or network-mounted
storage because `build()` performs file I/O.
