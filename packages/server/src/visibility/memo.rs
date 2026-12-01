//! Visibility plugin answers kept across requests, so a resource read over
//! and over (a submission its author polls while it is judged) costs one
//! plugin call per [`REUSE_FOR`] instead of one per read.
//!
//! An answer is filed under everything the host knows it can depend on:
//! the plugin, its function and loaded code, the exact query the plugin is
//! sent (viewer, permissions, action, each resource with its contest and
//! phase), the plugin configuration generation, the plugin's write epoch
//! (`SharedReads::write_epoch`: a write one of its routes accepted, or a
//! timer of it, here), and the state of each resource's rows
//! ([`ResourceState`]). A change to any of these files the next read under
//! a new key, so it calls the plugin. What the host cannot see (a clock
//! inside the plugin, a write on another server) shows within
//! [`REUSE_FOR`].
//!
//! An answer older than that is never served as the plugin's answer. When
//! the plugin cannot answer ([`plugin_core::error::PluginError::is_unavailable`]),
//! an answer younger than [`STALE_FOR`] to the same question narrows the
//! outage further and never widens it: the plugin may have hidden more since,
//! by a freeze it starts from its own clock.

use std::sync::Arc;
use std::time::{Duration, Instant};

use dashmap::DashMap;

use super::Decision;

/// How long an answer is served without calling the plugin.
pub const REUSE_FOR: Duration = Duration::from_secs(3);

/// How old an answer may be and still narrow what a plugin that cannot
/// answer withholds.
pub const STALE_FOR: Duration = Duration::from_secs(60);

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
    /// Younger than `stale_for`: the answer, which only narrows what an
    /// outage withholds.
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
        }
    }

    /// The key the answer of a querier (`names`: its plugin, function and
    /// loaded code) to `query` (its serialized input) is filed under, at
    /// configuration `generation` and the plugin's route write epoch
    /// `writes`, for resources in `states` (positional with the query's
    /// resources). Taking the write epoch before the call means an answer
    /// from a call a write overtook is never served.
    pub(crate) fn key(
        names: [&str; 3],
        generation: u64,
        writes: u64,
        query: &[u8],
        states: impl Iterator<Item = ResourceState>,
    ) -> Vec<u8> {
        let mut key = Vec::with_capacity(query.len() + 128);
        for part in names.iter().map(|n| n.as_bytes()).chain([query]) {
            key.extend_from_slice(&(part.len() as u64).to_le_bytes());
            key.extend_from_slice(part);
        }
        key.extend_from_slice(&generation.to_le_bytes());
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

    fn key(query: &str) -> Vec<u8> {
        PluginAnswers::key(
            ["plugin", "decide", "1.0"],
            0,
            0,
            query.as_bytes(),
            [ResourceState(1)].into_iter(),
        )
    }

    #[test]
    fn an_answer_is_fresh_then_stale_then_gone() {
        let answers = PluginAnswers::new(Duration::from_secs(3), Duration::from_secs(60));
        let t0 = Instant::now();
        answers.remember(key("q"), vec![Decision::Deny], t0);

        assert_eq!(
            answers.recall(&key("q"), t0 + Duration::from_secs(2)),
            Recall::Fresh(vec![Decision::Deny])
        );
        assert_eq!(
            answers.recall(&key("q"), t0 + Duration::from_secs(3)),
            Recall::Stale(vec![Decision::Deny], Duration::from_secs(3))
        );
        assert_eq!(
            answers.recall(&key("q"), t0 + Duration::from_secs(60)),
            Recall::Missing
        );
        assert_eq!(answers.recall(&key("other"), t0), Recall::Missing);
    }

    #[test]
    fn every_part_of_the_key_tells_answers_apart() {
        let base = || [ResourceState(1)].into_iter();
        let keys = [
            PluginAnswers::key(["a", "f", "1.0"], 0, 0, b"q", base()),
            PluginAnswers::key(["b", "f", "1.0"], 0, 0, b"q", base()),
            PluginAnswers::key(["a", "g", "1.0"], 0, 0, b"q", base()),
            PluginAnswers::key(["a", "f", "1.0"], 1, 0, b"q", base()),
            PluginAnswers::key(["a", "f", "1.0"], 0, 0, b"r", base()),
            PluginAnswers::key(
                ["a", "f", "1.0"],
                0,
                0,
                b"q",
                [ResourceState(2)].into_iter(),
            ),
            PluginAnswers::key(["a", "f", "2.0"], 0, 0, b"q", base()),
            PluginAnswers::key(["a", "f", "1.0"], 0, 1, b"q", base()),
            // Shifting a byte between the plugin id and the function.
            PluginAnswers::key(["af", "", "1.0"], 0, 0, b"q", base()),
        ];
        let distinct: std::collections::HashSet<_> = keys.iter().collect();
        assert_eq!(distinct.len(), keys.len());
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
