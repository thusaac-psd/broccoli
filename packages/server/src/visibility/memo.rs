//! Visibility plugin answers kept across requests, so a resource read over
//! and over (a submission its author polls while it is judged) costs one
//! plugin call per [`PluginAnswers::reuse_for`] instead of one per read,
//! and a plugin that cannot answer right now is answered for by its last
//! answer to the same question.
//!
//! An answer is filed under everything the host knows it can depend on:
//! the plugin and function, the exact query the plugin is sent (viewer,
//! permissions, action, each resource with its contest and phase), the
//! plugin configuration generation, and the state of each resource's rows
//! ([`ResourceState`]). A change to any of these files the next read under
//! a new key, so it calls the plugin. What the host cannot see (the
//! plugin's own storage and tables, a clock inside the plugin) is reflected
//! within `reuse_for`.
//!
//! An answer older than `reuse_for` is never served while the plugin
//! answers. It is served only when the plugin cannot answer
//! ([`plugin_core::error::PluginError::is_unavailable`]), and only while
//! younger than `stale_for`: past that, what the plugin governs is withheld
//! as before.

use std::sync::Arc;
use std::time::{Duration, Instant};

use dashmap::DashMap;

use super::Decision;

/// How long an answer is served without calling the plugin.
pub const REUSE_FOR: Duration = Duration::from_secs(3);

/// How old an answer may be and still answer for a plugin that cannot.
pub const STALE_FOR: Duration = Duration::from_secs(60);

/// A claim-channel payload announcing that the plugin named after it wrote;
/// see [`wrote_payload`].
const WROTE_PREFIX: &str = "plugin-wrote:";

/// The claim-channel payload a server sends after a plugin route that may
/// write ran, so every server stops serving that plugin's earlier answers.
pub fn wrote_payload(plugin_id: &str) -> String {
    format!("{WROTE_PREFIX}{plugin_id}")
}

/// Answers kept at most; past this, those older than `stale_for` are
/// dropped, and all of them when that does not free half.
const MAX_ANSWERS: usize = 200_000;

/// A digest of the rows the host read for one resource of a batch (its
/// submission, its contest, the viewer's registration there). Part of the
/// key an answer is filed under, never sent to a plugin.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct ResourceState(pub u64);

/// What [`PluginAnswers::recall`] found under a key.
#[derive(Debug, PartialEq)]
pub(crate) enum Recall {
    /// Younger than `reuse_for`: the answer, without calling the plugin.
    Fresh(Vec<Decision>),
    /// Younger than `stale_for`: the answer, for when the plugin cannot give
    /// one.
    Stale(Vec<Decision>, Duration),
    Missing,
}

struct Answer {
    at: Instant,
    decisions: Vec<Decision>,
}

/// See the module docs. Cheap to clone; clones share answers.
#[derive(Clone)]
pub struct PluginAnswers {
    reuse_for: Duration,
    stale_for: Duration,
    answers: Arc<DashMap<Vec<u8>, Answer>>,
    /// Per plugin, the writes this server heard it make; see
    /// [`Self::plugin_wrote`].
    writes: Arc<DashMap<String, u64>>,
}

impl Default for PluginAnswers {
    fn default() -> Self {
        Self::new(REUSE_FOR, STALE_FOR)
    }
}

impl PluginAnswers {
    pub fn new(reuse_for: Duration, stale_for: Duration) -> Self {
        Self {
            reuse_for,
            stale_for,
            answers: Arc::new(DashMap::new()),
            writes: Arc::new(DashMap::new()),
        }
    }

    /// A plugin route that may write ran: answers of `plugin_id` given before
    /// it are no longer served, nor answer for it.
    pub fn plugin_wrote(&self, plugin_id: &str) {
        *self.writes.entry(plugin_id.to_owned()).or_default() += 1;
    }

    /// Handle a claim-channel payload; true when it announced a plugin's
    /// write ([`wrote_payload`]) on some server.
    pub fn observe_notification(&self, payload: &str) -> bool {
        match payload.strip_prefix(WROTE_PREFIX) {
            Some(plugin_id) => {
                self.plugin_wrote(plugin_id);
                true
            }
            None => false,
        }
    }

    /// Forget every answer, for when writes may have gone unannounced.
    pub fn clear(&self) {
        self.answers.clear();
    }

    /// The key the answer of a querier (`names`: its plugin, function and
    /// loaded code) to `query` (its serialized input) is filed under, at
    /// configuration `generation`, for resources in `states` (positional
    /// with the query's resources). It takes the plugin's writes so far, so
    /// an answer from a call a write overtook is never served.
    pub(crate) fn key(
        &self,
        names: [&str; 3],
        generation: u64,
        query: &[u8],
        states: impl Iterator<Item = ResourceState>,
    ) -> Vec<u8> {
        let mut key = Vec::with_capacity(query.len() + 128);
        for part in names.iter().map(|n| n.as_bytes()).chain([query]) {
            key.extend_from_slice(&(part.len() as u64).to_le_bytes());
            key.extend_from_slice(part);
        }
        key.extend_from_slice(&generation.to_le_bytes());
        let writes = self.writes.get(names[0]).map_or(0, |w| *w);
        key.extend_from_slice(&writes.to_le_bytes());
        for state in states {
            key.extend_from_slice(&state.0.to_le_bytes());
        }
        key
    }

    pub(crate) fn recall(&self, key: &[u8], now: Instant) -> Recall {
        let Some(answer) = self.answers.get(key) else {
            return Recall::Missing;
        };
        let age = now.saturating_duration_since(answer.at);
        if age < self.reuse_for {
            Recall::Fresh(answer.decisions.clone())
        } else if age < self.stale_for {
            Recall::Stale(answer.decisions.clone(), age)
        } else {
            Recall::Missing
        }
    }

    pub(crate) fn remember(&self, key: Vec<u8>, decisions: Vec<Decision>, now: Instant) {
        if self.answers.len() >= MAX_ANSWERS {
            let stale_for = self.stale_for;
            self.answers
                .retain(|_, answer| now.saturating_duration_since(answer.at) < stale_for);
            if self.answers.len() >= MAX_ANSWERS / 2 {
                self.answers.clear();
            }
        }
        self.answers.insert(key, Answer { at: now, decisions });
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.answers.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(answers: &PluginAnswers, query: &str) -> Vec<u8> {
        answers.key(
            ["plugin", "decide", "1.0"],
            0,
            query.as_bytes(),
            [ResourceState(1)].into_iter(),
        )
    }

    #[test]
    fn an_answer_is_fresh_then_stale_then_gone() {
        let answers = PluginAnswers::new(Duration::from_secs(3), Duration::from_secs(60));
        let t0 = Instant::now();
        answers.remember(key(&answers, "q"), vec![Decision::Deny], t0);

        assert_eq!(
            answers.recall(&key(&answers, "q"), t0 + Duration::from_secs(2)),
            Recall::Fresh(vec![Decision::Deny])
        );
        assert_eq!(
            answers.recall(&key(&answers, "q"), t0 + Duration::from_secs(3)),
            Recall::Stale(vec![Decision::Deny], Duration::from_secs(3))
        );
        assert_eq!(
            answers.recall(&key(&answers, "q"), t0 + Duration::from_secs(60)),
            Recall::Missing
        );
        assert_eq!(answers.recall(&key(&answers, "other"), t0), Recall::Missing);
    }

    #[test]
    fn every_part_of_the_key_tells_answers_apart() {
        let answers = PluginAnswers::default();
        let base = || [ResourceState(1)].into_iter();
        let keys = [
            answers.key(["a", "f", "1.0"], 0, b"q", base()),
            answers.key(["b", "f", "1.0"], 0, b"q", base()),
            answers.key(["a", "g", "1.0"], 0, b"q", base()),
            answers.key(["a", "f", "1.0"], 1, b"q", base()),
            answers.key(["a", "f", "1.0"], 0, b"r", base()),
            answers.key(["a", "f", "1.0"], 0, b"q", [ResourceState(2)].into_iter()),
            answers.key(["a", "f", "2.0"], 0, b"q", base()),
            // Shifting a byte between the plugin id and the function.
            answers.key(["af", "", "1.0"], 0, b"q", base()),
        ];
        let distinct: std::collections::HashSet<_> = keys.iter().collect();
        assert_eq!(distinct.len(), keys.len());
    }

    #[test]
    fn a_write_of_the_plugin_retires_its_answers_on_every_server() {
        let here = PluginAnswers::default();
        let there = PluginAnswers::default();
        let t0 = Instant::now();
        let ask = |answers: &PluginAnswers, plugin: &str| {
            answers.key(
                [plugin, "decide", "1.0"],
                0,
                b"q",
                [ResourceState(1)].into_iter(),
            )
        };
        for answers in [&here, &there] {
            answers.remember(ask(answers, "a"), vec![Decision::Deny], t0);
            answers.remember(ask(answers, "b"), vec![Decision::Deny], t0);
        }

        here.plugin_wrote("a");
        assert!(there.observe_notification(&wrote_payload("a")));
        assert!(!there.observe_notification("config"));

        for answers in [&here, &there] {
            assert_eq!(answers.recall(&ask(answers, "a"), t0), Recall::Missing);
            assert_eq!(
                answers.recall(&ask(answers, "b"), t0),
                Recall::Fresh(vec![Decision::Deny]),
                "another plugin's answers stand"
            );
        }
    }

    #[test]
    fn a_full_memo_drops_old_answers_first() {
        let answers = PluginAnswers::new(Duration::from_secs(3), Duration::from_secs(60));
        let t0 = Instant::now();
        for i in 0..MAX_ANSWERS - 1 {
            answers.remember(i.to_le_bytes().to_vec(), vec![Decision::Allow], t0);
        }
        let later = t0 + Duration::from_secs(61);
        answers.remember(b"recent".to_vec(), vec![Decision::Allow], later);
        answers.remember(b"newest".to_vec(), vec![Decision::Allow], later);

        assert_eq!(answers.len(), 2);
        assert_eq!(
            answers.recall(b"recent", later),
            Recall::Fresh(vec![Decision::Allow])
        );
    }
}
