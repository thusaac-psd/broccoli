# conquer-once 0.4.0, patched

This is the published `conquer-once` 0.4.0 crate
(<https://github.com/oliver-giersch/conquer-once>, MIT or Apache-2.0, see
`LICENSE-MIT` and `LICENSE-APACHE`) with the one patch below. The root
`Cargo.toml` points the workspace at it through `[patch.crates-io]`. Every file
except this one is the published crate as it is, apart from the patch.

testcontainers' `watchdog` feature (on for the tests on Unix) keeps its
container list in a `conquer_once::Lazy`, first touched when a container starts.
Two tests starting their first containers at once can race in
`OnceCell::try_get_or_init`: one sees the cell uninitialized, the other finishes
initializing it, and the first's `try_block` then returns `AlreadyInit`, which
`From<TryBlockError> for WouldBlockError` declared `unreachable!()`. The test
panicked with "internal error: entered unreachable code" in
`testcontainers::watchdog::register` (worker `cache_leader_election`, CI, Dec 10
2026).

## The patches

`src/cell.rs`: `AlreadyInit` converts to `WouldBlockError` like `WouldBlock`
does. `get_or_init` then calls `block`, which returns at once on a cell that is
ready, and reads the value.

`src/state.rs`: `TryBlockError::WouldBlock`'s field, which the published crate
never reads, is marked `#[allow(dead_code)]`, so the workspace's clippy run with
`-D warnings` passes over the crate.

Drop this crate and its `[patch.crates-io]` line once a released conquer-once
fixes the race, or once testcontainers no longer uses it.
