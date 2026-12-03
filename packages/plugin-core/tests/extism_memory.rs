//! `Plugin::memory_bytes`, the patched extism's count of the linear memory a
//! plugin's store holds. The memory budget sums it over every live instance
//! (`plugin_core::memory`).

use std::sync::Arc;

use extism::{Manifest, Plugin, Wasm};
use plugin_core::memory::MemoryBudget;
use plugin_core::pool::{InstancePool, PluginSource};

/// A guest with a two-page memory: `grow` adds ten pages, `trap` traps and
/// `noop` does nothing.
const GUEST: &str = r#"(module
    (memory (export "memory") 2)
    (func (export "grow") (result i32) (drop (memory.grow (i32.const 10))) (i32.const 0))
    (func (export "trap") (result i32) (unreachable))
    (func (export "noop") (result i32) (i32.const 0)))"#;

const PAGE: u64 = 64 << 10;

/// The extism kernel's initial memory (`extism-runtime.wasm`, `memory 16`),
/// instantiated when a plugin is built.
const KERNEL: u64 = 16 * PAGE;

fn plugin(manifest: Manifest) -> Plugin {
    Plugin::new(manifest, [], false).expect("guest builds")
}

fn limited() -> Plugin {
    plugin(Manifest::new([Wasm::data(GUEST)]).with_memory_max(1024))
}

#[test]
fn memory_bytes_counts_the_initial_memory_and_every_growth() {
    let mut plugin = limited();
    let built = plugin.memory_bytes();
    assert!(
        built >= KERNEL,
        "the kernel's initial memory counts: {built}"
    );
    plugin.call::<_, ()>("noop", "").expect("noop returns");
    let instantiated = plugin.memory_bytes();
    assert!(
        instantiated >= built + 2 * PAGE,
        "the guest's initial two pages count: {built} -> {instantiated}"
    );

    plugin.call::<_, ()>("grow", "").expect("grow returns");
    let grown = plugin.memory_bytes();
    assert!(
        grown >= instantiated + 10 * PAGE,
        "the ten pages it grew by count: {instantiated} -> {grown}"
    );
}

#[test]
fn a_store_reset_starts_the_count_again() {
    let mut plugin = limited();
    plugin.call::<_, ()>("grow", "").expect("grow returns");
    let grown = plugin.memory_bytes();
    assert!(plugin.call::<_, ()>("trap", "").is_err());
    // The trap resets the store, so this call runs on fresh memory.
    plugin.call::<_, ()>("noop", "").expect("noop returns");
    let fresh = plugin.memory_bytes();
    assert!(
        fresh + 10 * PAGE <= grown,
        "the dropped store's growth no longer counts: {grown} -> {fresh}"
    );
    assert!(
        fresh >= KERNEL + 2 * PAGE,
        "the fresh store's kernel and guest memory count: {fresh}"
    );
}

#[test]
fn without_a_memory_maximum_nothing_is_counted() {
    let mut plugin = plugin(Manifest::new([Wasm::data(GUEST)]));
    plugin.call::<_, ()>("grow", "").expect("grow returns");
    assert_eq!(plugin.memory_bytes(), 0);
}

/// Real instances through a pool: the budget sums what they hold, and
/// trims idle ones only when that sum, not anything else in the process, is
/// over it.
#[test]
fn the_budget_sums_real_instances_and_trims_on_their_memory() {
    let source: PluginSource = Arc::new(|| Ok(limited()));
    let roomy = MemoryBudget::new(1 << 30);
    let pool = InstancePool::new("guest", source.clone(), roomy.clone(), None);
    let leases: Vec<_> = (0..3)
        .map(|_| {
            let mut lease = pool.get().expect("an instance builds");
            lease.call::<_, ()>("grow", "").expect("grow returns");
            lease
        })
        .collect();
    drop(leases);
    let held = roomy.memory_bytes();
    assert!(
        held >= 3 * (KERNEL + 12 * PAGE),
        "three grown instances count: {held}"
    );
    assert_eq!(roomy.trim(), 0, "a sum under the budget trims nothing");

    // A budget below what the three hold: the two spare idle instances go,
    // the warm one stays.
    let tight = MemoryBudget::new(held / 2);
    let pool = InstancePool::new("guest", source, tight.clone(), None);
    let leases: Vec<_> = (0..3)
        .map(|_| {
            let mut lease = pool.get().expect("an instance builds");
            lease.call::<_, ()>("grow", "").expect("grow returns");
            lease
        })
        .collect();
    drop(leases);
    tight.trim();
    assert!(
        tight.memory_bytes() <= held / 3 + PAGE,
        "only the warm instance is left: {}",
        tight.memory_bytes()
    );
}
