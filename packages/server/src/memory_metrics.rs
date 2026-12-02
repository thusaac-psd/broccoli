//! Gauges that say where a server's memory goes, so an operator can size a
//! host from `/metrics` instead of guessing from the process's resident set.
//!
//! - `broccoli_server_resident_bytes`: the process's resident set, the
//!   number the plugin memory budget is compared with
//!   (`plugin.memory_budget`, see `plugin_core::memory`).
//! - `broccoli_server_jemalloc_{allocated,active,resident,retained}_bytes`:
//!   the allocator's own counters. `allocated` is what the server's native
//!   code holds live, `active` the pages those allocations occupy,
//!   `resident` what the allocator keeps resident (its metadata and the
//!   dirty pages it has not returned yet included), and `retained` address
//!   space it has unmapped from RAM but kept reserved. The resident set minus
//!   jemalloc's `resident` is roughly the plugins' wasm linear memories plus
//!   code and stacks.
//! - `broccoli_server_cache_bytes{cache}` and
//!   `broccoli_server_cache_entries{cache}`: what each bounded cache holds,
//!   for `shared_reads` (plugin route answers shared per viewer class,
//!   [`crate::services::shared_reads::MAX_BYTES`] at most) and
//!   `visibility_answers` (visibility plugin answers, 64 MiB at most).
//!
//! Every value is read when `/metrics` is scraped, so a server nobody
//! scrapes pays nothing for them.

use opentelemetry::KeyValue;
use opentelemetry::metrics::{Meter, ObservableGauge};

use crate::services::shared_reads::SharedReads;
use crate::visibility::PluginAnswers;

/// The gauges [`register`] made. Keep it alive as long as the server runs:
/// the gauges report while it is held.
pub struct MemoryGauges {
    _gauges: Vec<ObservableGauge<u64>>,
}

/// Register the memory gauges on `meter`, reading the caches of
/// `shared_reads` and `visibility_answers`.
pub fn register(
    meter: &Meter,
    shared_reads: SharedReads,
    visibility_answers: PluginAnswers,
) -> MemoryGauges {
    let mut gauges = vec![
        meter
            .u64_observable_gauge("broccoli.server.resident")
            .with_unit("By")
            .with_description("Resident set of the server process")
            .with_callback(|observer| {
                observer.observe(plugin_core::memory::resident_set_bytes(), &[]);
            })
            .build(),
    ];
    for (name, description, read) in JEMALLOC_STATS {
        gauges.push(
            meter
                .u64_observable_gauge(format!("broccoli.server.jemalloc.{name}"))
                .with_unit("By")
                .with_description(*description)
                .with_callback(move |observer| {
                    // The counters are a snapshot taken at the last epoch:
                    // move it so this scrape reads current values.
                    if tikv_jemalloc_ctl::epoch::advance().is_ok()
                        && let Ok(bytes) = read()
                    {
                        observer.observe(bytes as u64, &[]);
                    }
                })
                .build(),
        );
    }
    let (reads, answers) = (shared_reads.clone(), visibility_answers.clone());
    gauges.push(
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
            .build(),
    );
    gauges.push(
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
            .build(),
    );
    MemoryGauges { _gauges: gauges }
}

type StatReader = fn() -> tikv_jemalloc_ctl::Result<usize>;

/// The allocator counters reported, by name suffix.
const JEMALLOC_STATS: &[(&str, &str, StatReader)] = &[
    (
        "allocated",
        "Bytes the server's native code holds allocated",
        tikv_jemalloc_ctl::stats::allocated::read,
    ),
    (
        "active",
        "Bytes of the pages holding live allocations",
        tikv_jemalloc_ctl::stats::active::read,
    ),
    (
        "resident",
        "Bytes the allocator keeps resident, dirty pages not yet returned included",
        tikv_jemalloc_ctl::stats::resident::read,
    ),
    (
        "retained",
        "Bytes of address space the allocator returned to the OS but keeps reserved",
        tikv_jemalloc_ctl::stats::retained::read,
    ),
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

    /// Every sample of the gauges, by family name and `cache` label.
    fn samples(registry: &prometheus::Registry) -> HashMap<(String, String), f64> {
        let mut out = HashMap::new();
        for family in registry.gather() {
            for metric in family.get_metric() {
                let cache = metric
                    .get_label()
                    .iter()
                    .find(|l| l.name() == "cache")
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
        let _gauges = register(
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

        // This test binary allocates through jemalloc too.
        let stat = |name: &str| {
            full[&(
                format!("broccoli_server_jemalloc_{name}_bytes"),
                String::new(),
            )]
        };
        assert!(stat("allocated") > 0.0);
        assert!(stat("active") >= stat("allocated"));
        assert!(stat("resident") >= stat("active"));
        // Reported, whatever its value: a fresh process may have retained none.
        assert!(stat("retained") >= 0.0);
        assert!(full[&("broccoli_server_resident_bytes".to_owned(), String::new())] > 0.0);
    }
}
