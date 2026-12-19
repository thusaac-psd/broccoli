//! `host.live.publish`: a plugin tells a contest's pages that one of its own
//! topics changed (see [`crate::services::live_events`]); and
//! `host.live.hold_changed`: a contest type tells every server that its
//! results hold rule for a contest changed (see
//! [`crate::services::results_hold`]).

use std::sync::Arc;

use broccoli_server_sdk::types::host_io::{HoldChangedInput, LivePublishInput};
use extism::host_fn;

use crate::services::live_events::{LiveEvent, LiveEvents};
use crate::services::results_hold::HoldRules;

/// The longest topic name a plugin may publish.
pub const MAX_NAME_LEN: usize = 40;

/// Whether `name` is a topic name a plugin may publish: 1 to
/// [`MAX_NAME_LEN`] of `a-z`, `0-9`, `_` and `-`.
pub fn valid_name(name: &str) -> bool {
    (1..=MAX_NAME_LEN).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// The event `plugin_id` publishes for `input`: its topic is always under
/// the plugin's own id, so a plugin never speaks for the host or another
/// plugin.
pub fn event_of(plugin_id: &str, input: LivePublishInput) -> Result<LiveEvent, String> {
    if !valid_name(&input.name) {
        return Err(format!(
            "a live topic name is 1 to {MAX_NAME_LEN} of a-z, 0-9, _ and -, not {:?}",
            input.name
        ));
    }
    Ok(LiveEvent {
        topic: format!("{plugin_id}.{}", input.name),
        contest_id: input.contest_id,
        audience: input.audience.into(),
        subject: None,
    })
}

host_fn!(pub live_publish(user_data: Arc<(String, LiveEvents)>; input: String) -> () {
    let call = super::HostCall::enter(&user_data, "live_publish")?;
    let (plugin_id, live) = &*call;
    let parsed: LivePublishInput = serde_json::from_str(&input)
        .map_err(|e| extism::Error::new(e).context("Invalid live_publish input"))?;
    live.publish(event_of(plugin_id, parsed).map_err(extism::Error::msg)?);
    Ok(())
});

host_fn!(pub live_hold_changed(user_data: Arc<(String, LiveEvents, HoldRules)>; input: String) -> () {
    let call = super::HostCall::enter(&user_data, "live_hold_changed")?;
    let (_, live, rules) = &*call;
    let parsed: HoldChangedInput = serde_json::from_str(&input)
        .map_err(|e| extism::Error::new(e).context("Invalid live_hold_changed input"))?;
    crate::services::results_hold::changed(rules, live, parsed.contest_id);
    Ok(())
});

#[cfg(test)]
mod tests {
    use super::*;
    use broccoli_server_sdk::types::host_io::LiveAudience;

    #[test]
    fn a_plugin_publishes_only_under_its_own_id() {
        let event = event_of(
            "queue-board",
            LivePublishInput {
                contest_id: Some(4),
                name: "queue".into(),
                audience: LiveAudience::Staff,
            },
        )
        .unwrap();
        assert_eq!(event.topic, "queue-board.queue");
        assert_eq!(event.contest_id, Some(4));
        // With no contest, a site event: the topic is still the plugin's.
        let site = event_of(
            "queue-board",
            serde_json::from_str(
                r#"{"name":"stations","audience":{"kind":"permission","permission":"queue-board:manage"}}"#,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(site.topic, "queue-board.stations");
        assert_eq!(site.contest_id, None);
        for bad in ["", "Queue", "a.b", "../x", &"x".repeat(MAX_NAME_LEN + 1)] {
            let input = LivePublishInput {
                contest_id: Some(4),
                name: bad.into(),
                audience: LiveAudience::Contest,
            };
            assert!(event_of("queue-board", input).is_err(), "{bad:?}");
        }
    }
}
