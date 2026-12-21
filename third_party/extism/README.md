# extism 1.41.0, patched

This is the published `extism` 1.41.0 crate (the Extism runtime and Rust SDK,
<https://github.com/extism/extism>, BSD-3-Clause, see `LICENSE`) with the
patches below. The root `Cargo.toml` points the workspace at it through
`[patch.crates-io]`; a path patch keeps offline bundle builds working. Every
file except this README and `LICENSE` is the published crate as it is, apart
from the patches. The upstream SDK documentation is the crate's page on
crates.io and docs.rs.

The patches make a call's cancel (`CancelHandle::cancel`) and its manifest
timeout bound every piece of guest code the call runs, leave a failed call's
report to the caller, let the embedder take a guest's log lines and report how
much linear memory a plugin holds. They are in `src/plugin.rs`, apart from the
log sink in `src/pdk.rs` and the memory count in `src/current_plugin.rs`.

## wasmtime 51

`Cargo.toml` asks for wasmtime and wasmtime-wasi 51.0.2 where the published
crate asks for 49. wasmtime 49 left support with 14 security advisories
(RUSTSEC-2026-0633 to -0643 and -0646 to -0648) and no patched 49.x release; the
crate builds against 51 unchanged. 51.0.2 is the first 51.x release patched for
RUSTSEC-2026-0691 to -0693. Move it to whatever patched wasmtime the root
`Cargo.toml` names, and drop this section once a released extism asks for that
version or later.

## The deadline is armed before the call registers

`Plugin::raw_call` arms the store's epoch deadline (`epoch_deadline_trap` and
`set_epoch_deadline(1)`) before it sends `TimerAction::Start` to the timer
thread.

The timer thread handles a `Cancel`, or a call's manifest timeout, by removing
the call's entry and incrementing the engine epoch. `set_epoch_deadline(1)` sets
the deadline one past the engine's current epoch. With the published ordering,
`Start` first and the arm after it, a `Cancel` the timer thread handles between
the two increments the epoch first; the deadline then lands one past the
incremented epoch, and the entry is gone, so that cancel, every later cancel and
the manifest timeout are all lost and the guest runs unbounded. Arming first
means every epoch increment the timer thread makes for the call happens after
the arm and traps the guest.

## Instantiation runs inside the registered call

- `raw_call` registers the call (arm, then `Start`) right after replacing the
  store when it needs replacing and before it instantiates the guest. The
  published crate registers after instantiation, so the guest's start function
  and its `_initialize` (or `__wasm_call_ctors`, `hs_init`) run with no cancel
  and no timeout. The steps between registration and the export call move into
  `Plugin::prepare_call`, and every error from them stops the timer through
  `Plugin::stop_timer`, the same step a finished call takes.
- `relink` does not link the main module into the linker unless another module
  imports it. wasmtime instantiates a module linked that way as a reactor at
  once, so the published crate runs the main module's start function and
  `_initialize` while it builds the plugin, outside any call, in an instance no
  call uses. The main module is instantiated through `instance_pre` inside each
  call, as before.
- When instantiation or initialization fails, a cancelled one included, the next
  call starts from a fresh store. The published crate keeps an instance whose
  `_initialize` trapped and runs the next call on it without initializing it
  again.

## A call that did not return normally resets the store

`raw_call` marks the store for reset after any export call that returned an
error from wasmtime: a trap (a cancel, a timeout, running out of fuel, a guest
panic), a failed host function or a WASI exit. Each stops the guest
mid-execution and can leave its memory half updated (allocator state, guest
locks, half-written data); the published crate runs the next call on that
memory. An error the guest reports through its output returns normally and keeps
the store. The decision sits in `raw_call` because only there is the outcome
still typed: the error a caller receives has turned an interrupt into the
message `timeout` and a memory limit into `oom`.

## The caller reports a failed call

`raw_call` logs a failed call at `debug`, not `error`, in one line: an error the
guest set with its message, and an error from wasmtime (a trap, a failed host
function) with its root cause. The published crate logs each at `error`, the
wasmtime one in the error's `Debug` form, which carries the whole wasm backtrace
wasmtime attaches as context: tens of lines for every expected failure (a
plugin's missing dependency, a statement cut at its deadline). The caller has
the error and knows what it means: a host function that marked its call
unavailable (a busy host, a database outage, a deadline cut) expects it, and
Broccoli's host logs any other failure once, with its reason (`plugin_core`
"Plugin call failed").
`a_failed_call_logs_one_line_and_an_unavailable_one_logs_nothing` in
`packages/plugin-core/src/traits/tests.rs` pins it.

## The embedder takes a guest's log lines

`pdk::log`, behind the `log_*` imports every instance links, hands the line to
the sink the embedder set with `set_guest_log` (the level the guest asked for
and its message) instead of logging it under extism's instance id. Without a
sink it logs as the published crate does. Broccoli's sink,
`plugin_core::guest_log`, names the Broccoli plugin, bounds each line and each
plugin's rate, and keeps a guest's lines below the host's `ERROR`.

## A plugin reports the linear memory it holds

`Plugin::memory_bytes` returns the bytes of linear memory the plugin's store
holds: every memory's initial size plus each growth, the kernel's included.
`MemoryLimiter` counts them in `held_bytes` as it grants each growth
(`memory_growing`, which wasmtime also calls when it creates a memory). The
store gets its limiter right after it is created, before `relink` instantiates
the kernel, both when the plugin is built and when `reset_store` replaces the
store; the published crate installs it after, so the kernel's initial memory
never passes through it. The kernel's 16 pages (1 MiB) are therefore charged
against the memory limit too, until the store's first instantiation of the guest
resets the limiter's allowance: the guest's initial memory must fit in the
maximum less 1 MiB. It is the size the limiter granted, not resident pages:
memory a guest grew into but never touched counts in full. Linear memory never
shrinks and every memory lives as long as its store, so the count only rises
until the store is replaced, which starts a fresh limiter; the limiter's
per-instantiation `reset` leaves it alone. The limiter exists only for a plugin
with a memory maximum (`Manifest::with_memory_max`), so for one without, it
returns 0. The published crate exposes no memory size. Broccoli's memory budget
(`plugin_core::memory`) sums it over every live instance.
`packages/plugin-core/tests/extism_memory.rs` pins it.

## The test hook

The patch emits a trace event, `call registered with the timer`, on the calling
thread right after `Start` is sent.
`packages/plugin-core/tests/extism_cancel.rs` delivers a cancel from inside that
event and checks that the guest traps, in an export, in a start function and in
`_initialize`, that a zero manifest timeout stops a start function, that the
call after a cancelled `_initialize` initializes the guest again, and that the
call after a guest cancelled mid-export runs on a fresh instance. Against the
published crate each of these tests hangs or fails.

Upstream report: `<link to upstream issue>`.

## Removing the patch

Once a released extism contains these fixes: bump the `extism` version in the
root `Cargo.toml`, delete this folder and the `[patch.crates-io]` entry, and
refresh `Cargo.lock`. If the release does not emit the trace event, rework
`packages/plugin-core/tests/extism_cancel.rs` to deliver its cancels through
whatever the release offers, or drop the tests upstream carries an equivalent
of. If the release reports no memory size, keep the budget's signal some other
way before dropping the patch: `plugin_core::pool::WasmMemory` is where it reads
it.
