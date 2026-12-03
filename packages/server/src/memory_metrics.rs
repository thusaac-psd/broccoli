//! Gauges that say where a server's memory goes, so an operator can size a
//! host from `/metrics` instead of guessing from the process's resident set.
//!
//! - `broccoli_server_resident_bytes`: the process's resident set, native
//!   heap and plugin instances together. The plugin memory budget
//!   (`plugin.memory_budget`) counts only the instances' linear memory,
//!   `broccoli_plugin_wasm_memory_bytes` (see `plugin_core::memory`).
//! - `broccoli_server_jemalloc_bytes{stat}`: the allocator's own counters,
//!   all four read from one snapshot per scrape. `allocated` is what the
//!   server's native code holds live, `active` the pages those allocations
//!   occupy, `resident` what the allocator keeps resident (its metadata and
//!   the dirty pages it has not returned yet included), and `retained`
//!   address space it has unmapped from RAM but kept reserved. The resident
//!   set minus jemalloc's `resident` is roughly the plugins' wasm linear
//!   memories plus compiled code and thread stacks.
//! - `broccoli_server_cache_bytes{cache}` and
//!   `broccoli_server_cache_entries{cache}`: what each bounded cache holds,
//!   for `shared_reads` (plugin route answers shared per viewer class,
//!   [`crate::services::shared_reads::MAX_BYTES`] at most) and
//!   `visibility_answers` (visibility plugin answers, 64 MiB at most).
//!
//! Every value is read when `/metrics` is scraped, so a server nobody
//! scrapes pays nothing for them. The callbacks, and the cache handles they
//! hold, live as long as the meter provider.

use opentelemetry::KeyValue;
use opentelemetry::metrics::Meter;

use crate::services::shared_reads::SharedReads;
use crate::visibility::PluginAnswers;

/// Register the memory gauges on `meter`, reading the caches of
/// `shared_reads` and `visibility_answers`.
pub fn register(meter: &Meter, shared_reads: SharedReads, visibility_answers: PluginAnswers) {
    meter
        .u64_observable_gauge("broccoli.server.resident")
        .with_unit("By")
        .with_description("Resident set of the server process")
        .with_callback(|observer| {
            observer.observe(plugin_core::memory::resident_set_bytes(), &[]);
        })
        .build();
    meter
        .u64_observable_gauge("broccoli.server.jemalloc")
        .with_unit("By")
        .with_description("The allocator's counters, by stat, from one snapshot")
        .with_callback(|observer| {
            // The counters are a snapshot taken at the last epoch: move it
            // once so this scrape reads current values, all from one
            // snapshot.
            if tikv_jemalloc_ctl::epoch::advance().is_err() {
                return;
            }
            for (name, read) in JEMALLOC_STATS {
                if let Ok(bytes) = read() {
                    observer.observe(bytes as u64, &[KeyValue::new("stat", *name)]);
                }
            }
        })
        .build();
    let (reads, answers) = (shared_reads.clone(), visibility_answers.clone());
    meter
        .u64_observable_gauge("broccoli.server.cache")
        .with_unit("By")
        .with_description("Bytes a bounded server cache holds")
        .with_callback(move |observer| {
            observer.observe(
                reads.bytes() as u64,
                &[KeyValue::new("cache", "shared_reads")],
            );
            observer.observe(
                answers.bytes() as u64,
                &[KeyValue::new("cache", "visibility_answers")],
            );
        })
        .build();
    meter
        .u64_observable_gauge("broccoli.server.cache.entries")
        .with_description("Entries a bounded server cache holds")
        .with_callback(move |observer| {
            observer.observe(
                shared_reads.keys() as u64,
                &[KeyValue::new("cache", "shared_reads")],
            );
            observer.observe(
                visibility_answers.len() as u64,
                &[KeyValue::new("cache", "visibility_answers")],
            );
        })
        .build();
}

type StatReader = fn() -> tikv_jemalloc_ctl::Result<usize>;

/// The allocator counters reported, by `stat` label.
const JEMALLOC_STATS: &[(&str, StatReader)] = &[
    ("allocated", tikv_jemalloc_ctl::stats::allocated::read),
    ("active", tikv_jemalloc_ctl::stats::active::read),
    ("resident", tikv_jemalloc_ctl::stats::resident::read),
    ("retained", tikv_jemalloc_ctl::stats::retained::read),
];

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::time::{Duration, Instant};

    use opentelemetry::metrics::MeterProvider;
    use plugin_core::http::PluginHttpRequest;

    use super::*;
    use crate::services::shared_reads::{Answer, shared_request};
    use crate::visibility::{Decision, ResourceState};

    /// A Prometheus registry fed by a meter of a local provider, as
    /// `common::observability::init_metrics` builds the server's.
    fn registry() -> (
        prometheus::Registry,
        opentelemetry_sdk::metrics::SdkMeterProvider,
    ) {
        let registry = prometheus::Registry::new();
        let exporter = opentelemetry_prometheus::exporter()
            .with_registry(registry.clone())
            .build()
            .expect("exporter builds");
        let provider = opentelemetry_sdk::metrics::SdkMeterProvider::builder()
            .with_reader(exporter)
            .build();
        (registry, provider)
    }

    /// Every sample of the gauges, by family name and `cache` or `stat`
    /// label.
    fn samples(registry: &prometheus::Registry) -> HashMap<(String, String), f64> {
        let mut out = HashMap::new();
        for family in registry.gather() {
            for metric in family.get_metric() {
                let cache = metric
                    .get_label()
                    .iter()
                    .find(|l| l.name() == "cache" || l.name() == "stat")
                    .map(|l| l.value().to_owned())
                    .unwrap_or_default();
                out.insert(
                    (family.name().to_owned(), cache),
                    metric.get_gauge().value(),
                );
            }
        }
        out
    }

    fn board_request() -> PluginHttpRequest {
        shared_request(
            &PluginHttpRequest {
                method: "GET".into(),
                path: "/contests/7/standings".into(),
                params: Default::default(),
                query: Default::default(),
                headers: Default::default(),
                body: None,
                auth: None,
                contest: None,
                problem_id: None,
                viewer: None,
            },
            &[],
        )
    }

    /// The gauges report the allocator's counters, the resident set, and
    /// what each cache holds at the moment of the scrape.
    #[tokio::test]
    async fn the_memory_gauges_report_the_allocator_the_resident_set_and_each_cache() {
        let (registry, provider) = registry();
        let reads = SharedReads::default();
        let answers = PluginAnswers::default();
        register(
            &provider.meter("broccoli-server"),
            reads.clone(),
            answers.clone(),
        );

        let empty = samples(&registry);
        let cache = |s: &HashMap<(String, String), f64>, family: &str, name: &str| {
            s[&(family.to_owned(), name.to_owned())]
        };
        assert_eq!(
            cache(&empty, "broccoli_server_cache_bytes", "shared_reads"),
            0.0
        );
        assert_eq!(
            cache(
                &empty,
                "broccoli_server_cache_entries",
                "visibility_answers"
            ),
            0.0
        );

        reads
            .get_or_compute::<(), _>(
                "p",
                "standings",
                &board_request(),
                Duration::from_secs(2),
                Some(0),
                async || Ok(Answer::shared(200, vec![b'x'; 4096])),
            )
            .await
            .unwrap();
        answers.remember(
            PluginAnswers::key(
                ["plugin", "decide", "1.0"],
                0,
                0,
                b"query",
                [ResourceState(1)].into_iter(),
            ),
            vec![Decision::Allow],
            Instant::now(),
        );

        let full = samples(&registry);
        assert_eq!(
            cache(&full, "broccoli_server_cache_bytes", "shared_reads"),
            reads.bytes() as f64
        );
        assert!(reads.bytes() > 4096);
        assert_eq!(
            cache(&full, "broccoli_server_cache_entries", "shared_reads"),
            1.0
        );
        assert_eq!(
            cache(&full, "broccoli_server_cache_bytes", "visibility_answers"),
            answers.bytes() as f64
        );
        assert!(answers.bytes() > 0);
        assert_eq!(
            cache(&full, "broccoli_server_cache_entries", "visibility_answers"),
            1.0
        );

        // This test binary allocates through jemalloc too. The four counters
        // come from one snapshot, so they order whatever other tests allocate.
        let stat =
            |name: &str| full[&("broccoli_server_jemalloc_bytes".to_owned(), name.to_owned())];
        assert!(stat("allocated") > 0.0);
        assert!(stat("active") >= stat("allocated"));
        assert!(stat("resident") >= stat("active"));
        // Reported, whatever its value: a fresh process may have retained none.
        assert!(full.contains_key(&(
            "broccoli_server_jemalloc_bytes".to_owned(),
            "retained".to_owned()
        )));
        assert!(full[&("broccoli_server_resident_bytes".to_owned(), String::new())] > 0.0);
    }
}
