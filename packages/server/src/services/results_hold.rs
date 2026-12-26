//! Whether a contest's results are held now, for a plugin route that asks
//! (`results_held = true` in its manifest).
//!
//! The contest's type declares the rule ([`ResultsHold`]) through its
//! `results_hold` query; the host works the value out on each request from
//! that rule, the contest's length as it stands and the platform clock. Only
//! the rule is cached, so the instant a hold starts the next request reads
//! it held, whatever the cache holds.
//!
//! - A rule is kept [`RULE_FRESH`] on a replica. A contest type that changes
//!   what its rule reads (a reveal, a new freeze length, a feedback level)
//!   calls `hold_changed`, which drops it on every replica at once
//!   ([`changed`]); a replica that misses that word reads the old rule for
//!   at most [`RULE_FRESH`]. The host drops it itself when the contest's
//!   times or type change.
//! - A contest type that declares no query, or whose answer fails or takes
//!   longer than [`ANSWER_WITHIN`], reads [`ResultsHeld::Unknown`], which a
//!   reader that shows something only while results are public treats as
//!   held. A miss is kept [`MISS_FRESH`], so a broken query is not called on
//!   every request. The request never waits past [`ANSWER_WITHIN`]: a call
//!   still running then ends at its own deadline, which cancels its guest.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use broccoli_server_sdk::types::{ResultsHeld, ResultsHold, ResultsHoldQuery};
use sea_orm::EntityTrait;

use crate::entity::contest;
use crate::providers::{FleetProvider, Provided};
use crate::services::live_events::{Audience, LiveEvent, LiveEvents, Signal};
use crate::state::AppState;

/// The `[[server.queries]]` topic a contest type answers its rule on.
pub const QUERY_TOPIC: &str = "results_hold";

/// The live topic that tells every replica a contest's rule changed. It
/// reaches only contest staff's streams, and no page reads it.
pub const CHANGED_TOPIC: &str = "results_hold";

/// How long a replica keeps a contest's rule.
pub const RULE_FRESH: Duration = Duration::from_secs(10);
/// How long a replica keeps a failed or late answer.
pub const MISS_FRESH: Duration = Duration::from_secs(2);
/// The longest a request waits for the contest type's answer.
pub const ANSWER_WITHIN: Duration = Duration::from_millis(200);

/// A contest's rule as this replica read it, and when: `None` for a miss.
type Kept = (Instant, Option<ResultsHold>);

/// Each contest's rule as this replica last read it, and how long a request
/// waits for one. Cheap to clone; clones share entries.
#[derive(Clone)]
pub struct HoldRules {
    kept: Arc<Mutex<HashMap<i32, Kept>>>,
    answer_within: Duration,
}

impl Default for HoldRules {
    fn default() -> Self {
        Self::answering_within(ANSWER_WITHIN)
    }
}

impl HoldRules {
    /// Rules asked for within `answer_within` in place of [`ANSWER_WITHIN`]:
    /// for a test that checks what a contest type answers, not how fast.
    pub fn answering_within(answer_within: Duration) -> Self {
        Self {
            kept: Arc::default(),
            answer_within,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<i32, Kept>> {
        self.kept
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The rule kept for `contest_id`, while fresh at `now`: `Some(None)`
    /// for a miss still kept.
    fn recall(&self, contest_id: i32, now: Instant) -> Option<Option<ResultsHold>> {
        let rules = self.lock();
        let (at, rule) = rules.get(&contest_id)?;
        let fresh = if rule.is_some() {
            RULE_FRESH
        } else {
            MISS_FRESH
        };
        (now.saturating_duration_since(*at) < fresh).then_some(*rule)
    }

    fn remember(&self, contest_id: i32, rule: Option<ResultsHold>, now: Instant) {
        self.lock().insert(contest_id, (now, rule));
    }

    /// Drop `contest_id`'s rule on this replica.
    pub fn forget(&self, contest_id: i32) {
        self.lock().remove(&contest_id);
    }

    /// Drop every rule on this replica.
    pub fn clear(&self) {
        self.lock().clear();
    }

    /// What a live signal retires: a changed rule, or every rule after
    /// events may have been lost.
    pub fn on_live_signal(&self, signal: &Signal) {
        match signal {
            Signal::Event(delivered) if delivered.event.topic == CHANGED_TOPIC => {
                match delivered.event.contest_id {
                    Some(contest_id) => self.forget(contest_id),
                    None => self.clear(),
                }
            }
            Signal::Reset => self.clear(),
            _ => {}
        }
    }
}

/// Tell every replica that `contest_id`'s rule changed: it is dropped here
/// at once, and on every other replica as it hears the word. A plugin's own
/// topics are always `<plugin>.<name>`, so none can speak this one.
pub fn changed(rules: &HoldRules, live: &LiveEvents, contest_id: i32) {
    rules.forget(contest_id);
    announce(live, Some(contest_id));
}

/// Tell every replica that every contest's rule may have changed (a
/// plugin-wide setting a rule reads was saved): each drops all it keeps.
pub fn changed_everywhere(rules: &HoldRules, live: &LiveEvents) {
    rules.clear();
    announce(live, None);
}

fn announce(live: &LiveEvents, contest_id: Option<i32>) {
    live.publish(LiveEvent {
        topic: CHANGED_TOPIC.to_owned(),
        contest_id,
        audience: Audience::Staff,
        subject: None,
    });
}

/// The plugin and function that answer `contest_type`'s rule: its
/// fleet-wide provider, when it is loaded here and declares the query.
fn querier(state: &AppState, contest_type: &str) -> Option<(String, String)> {
    let FleetProvider::Plugin(plugin_id) = state
        .plugin_lifecycle
        .provider(Provided::ContestType, contest_type)
    else {
        return None;
    };
    let registry = state.plugins.get_registry().read().ok()?;
    let entry = registry.get(&plugin_id)?;
    if entry.status != plugin_core::registry::PluginStatus::Loaded {
        return None;
    }
    let function = entry
        .manifest
        .server
        .as_ref()?
        .queries
        .iter()
        .find(|query| query.topic == QUERY_TOPIC)?
        .function
        .clone();
    Some((plugin_id, function))
}

/// Ask the contest type for `contest_id`'s rule, within the wait
/// [`HoldRules`] carries: [`ANSWER_WITHIN`] outside tests.
async fn ask(state: &AppState, contest_id: i32, contest_type: &str) -> Option<ResultsHold> {
    let (plugin_id, function) = querier(state, contest_type)?;
    let input = serde_json::to_vec(&ResultsHoldQuery { contest_id }).ok()?;
    let answer_within = state.hold_rules.answer_within;
    let deadline = (Instant::now() + answer_within).min(crate::request_deadline());
    let options = crate::request_call(plugin_core::admission::CallKind::Request, deadline);
    let call = state
        .plugins
        .call_raw(&plugin_id, &function, input, options);
    match tokio::time::timeout(answer_within, call).await {
        Ok(Ok(bytes)) => match serde_json::from_slice::<ResultsHold>(&bytes) {
            Ok(rule) => Some(rule),
            Err(error) => {
                plugin_core::guest_log::about(
                    &plugin_id,
                    "A results hold answer does not parse",
                    &format!("contest {contest_id}: {error}"),
                );
                None
            }
        },
        Ok(Err(error)) => {
            plugin_core::guest_log::about(
                &plugin_id,
                "A results hold query failed",
                &format!("contest {contest_id}: {error:#}"),
            );
            None
        }
        Err(_) => {
            tracing::warn!(%plugin_id, contest_id, "results hold query answered too late");
            None
        }
    }
}

/// The contest's rule: kept, or asked for and kept.
async fn rule(state: &AppState, contest_id: i32, contest_type: &str) -> Option<ResultsHold> {
    let now = Instant::now();
    if let Some(rule) = state.hold_rules.recall(contest_id, now) {
        return rule;
    }
    let rule = ask(state, contest_id, contest_type).await;
    state.hold_rules.remember(contest_id, rule, now);
    rule
}

/// Whether `contest_id`'s results are held now.
pub async fn results_held(state: &AppState, contest_id: i32) -> ResultsHeld {
    match contest::Entity::find_by_id(contest_id).one(&state.db).await {
        Ok(Some(contest)) => results_of(state, &contest).await.0,
        Ok(None) => ResultsHeld::Unknown,
        Err(error) => {
            tracing::warn!(%error, contest_id, "could not read the contest for its results hold");
            ResultsHeld::Unknown
        }
    }
}

/// [`results_held`] of a contest row already read, with the rule it was
/// worked out from: `None` when the contest's type declares none or cannot
/// answer.
pub async fn results_of(
    state: &AppState,
    contest: &contest::Model,
) -> (ResultsHeld, Option<ResultsHold>) {
    let Some(contest_type) = contest.contest_type.as_deref() else {
        return (ResultsHeld::Unknown, None);
    };
    let Some(rule) = rule(state, contest.id, contest_type).await else {
        return (ResultsHeld::Unknown, None);
    };
    let now = state.clock.now();
    // A contest held until its end is held until its last contestant's end:
    // one with extra time still competes past everyone else's.
    let held =
        if rule == ResultsHold::UntilEnd && now < crate::utils::contest::closes_at(contest, now) {
            ResultsHeld::Held
        } else {
            rule.at(
                &crate::utils::contest::clock(contest),
                now.timestamp_millis(),
            )
        };
    (held, Some(rule))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: ResultsHold = ResultsHold::LastMinutes {
        minutes: 60,
        revealed: false,
        opened_ms: None,
    };

    #[test]
    fn a_rule_is_kept_ten_seconds_and_a_miss_two() {
        let rules = HoldRules::default();
        let at = Instant::now();
        rules.remember(1, Some(RULE), at);
        rules.remember(2, None, at);
        assert_eq!(
            rules.recall(1, at + Duration::from_secs(9)),
            Some(Some(RULE))
        );
        assert_eq!(rules.recall(1, at + RULE_FRESH), None);
        assert_eq!(rules.recall(2, at + Duration::from_secs(1)), Some(None));
        assert_eq!(rules.recall(2, at + MISS_FRESH), None);
        assert_eq!(rules.recall(3, at), None);
    }

    #[test]
    fn a_changed_word_drops_its_contest_and_a_word_for_all_or_a_reset_drops_every_one() {
        use crate::services::live_events::Delivered;
        let rules = HoldRules::default();
        let at = Instant::now();
        rules.remember(1, Some(RULE), at);
        rules.remember(2, Some(RULE), at);
        let event = |topic: &str, contest_id: Option<i32>| {
            Signal::Event(std::sync::Arc::new(Delivered {
                id: crate::services::live_events::EntryId::parse("1-0").unwrap(),
                event: LiveEvent {
                    topic: topic.to_owned(),
                    contest_id,
                    audience: Audience::Staff,
                    subject: None,
                },
            }))
        };
        rules.on_live_signal(&event("fixture.board", Some(1)));
        assert!(rules.recall(1, at).is_some(), "another topic keeps it");
        rules.on_live_signal(&event(CHANGED_TOPIC, Some(1)));
        assert!(rules.recall(1, at).is_none());
        assert!(rules.recall(2, at).is_some());
        rules.on_live_signal(&event(CHANGED_TOPIC, None));
        assert!(rules.recall(2, at).is_none());
        rules.remember(3, Some(RULE), at);
        rules.on_live_signal(&Signal::Reset);
        assert!(rules.recall(3, at).is_none());
    }
}
