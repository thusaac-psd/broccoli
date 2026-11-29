//! How the host logs an answer it sends with each code: an outage of the
//! infrastructure every request needs (the database, the queue, storage)
//! reaches an operator at warn, while every other designed state (a plugin
//! out, a pool busy, a quota full) is a debug line a retrying client asks
//! for over and over.

use broccoli_api_types::error::{DesignedLevel, HostCode};

#[test]
fn every_code_logs_at_the_level_its_declaration_gives() {
    let infrastructure = [
        HostCode::DatabaseUnavailable,
        HostCode::QueueUnavailable,
        HostCode::StorageUnavailable,
    ];
    for &code in HostCode::ALL {
        let expected = if infrastructure.contains(&code) {
            Some(DesignedLevel::Warn)
        } else if code.is_retryable() {
            Some(DesignedLevel::Debug)
        } else {
            None
        };
        assert_eq!(code.designed_level(), expected, "{}", code.as_str());
        if code.is_infrastructure_down() {
            assert!(
                code.is_retryable(),
                "{} is an outage clients retry",
                code.as_str()
            );
            assert!(!code.names_plugin(), "{} is no plugin's", code.as_str());
        }
    }
    // A busy pool and a plugin out are designed states, not outages.
    for code in [
        HostCode::DatabaseBusy,
        HostCode::PluginNotLoadedHere,
        HostCode::PluginUnavailable,
        HostCode::QueueOverloaded,
    ] {
        assert_eq!(
            code.designed_level(),
            Some(DesignedLevel::Debug),
            "{}",
            code.as_str()
        );
    }
}
