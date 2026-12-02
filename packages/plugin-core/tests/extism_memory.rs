//! `Plugin::memory_bytes`, the patched extism's count of the linear memory a
//! plugin's store holds. The memory budget sums it over every live instance
//! (`plugin_core::memory`).

use extism::{Manifest, Plugin, Wasm};

/// A guest with a two-page memory: `grow` adds ten pages, `trap` traps and
/// `noop` does nothing.
const GUEST: &str = r#"(module
    (memory (export "memory") 2)
    (func (export "grow") (result i32) (drop (memory.grow (i32.const 10))) (i32.const 0))
    (func (export "trap") (result i32) (unreachable))
    (func (export "noop") (result i32) (i32.const 0)))"#;

const PAGE: u64 = 64 << 10;

fn plugin(manifest: Manifest) -> Plugin {
    Plugin::new(manifest, [], false).expect("guest builds")
}

fn limited() -> Plugin {
    plugin(Manifest::new([Wasm::data(GUEST)]).with_memory_max(1024))
}

#[test]
fn memory_bytes_counts_the_initial_memory_and_every_growth() {
    let mut plugin = limited();
    plugin.call::<_, ()>("noop", "").expect("noop returns");
    let instantiated = plugin.memory_bytes();
    assert!(
        instantiated >= 2 * PAGE,
        "the guest's initial two pages count: {instantiated}"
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
}

#[test]
fn without_a_memory_maximum_nothing_is_counted() {
    let mut plugin = plugin(Manifest::new([Wasm::data(GUEST)]));
    plugin.call::<_, ()>("grow", "").expect("grow returns");
    assert_eq!(plugin.memory_bytes(), 0);
}
