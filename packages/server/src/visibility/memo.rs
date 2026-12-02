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
//! inside the plugin, a write from an evaluator callback or a hook, a write
//! on another server) shows within [`REUSE_FOR`]. Callbacks and hooks do not
//! move the write epoch: a contest plugin's evaluator callback runs for every
//! judged submission, and moving the epoch that often would recompute its
//! shared reads and these answers on every judgement.
//!
//! An answer older than that is never served as the plugin's answer. When
//! the plugin cannot answer ([`plugin_core::error::PluginError::is_unavailable`]),
//! an answer younger than [`STALE_FOR`] to the same question narrows the
//! outage further and never widens it: the plugin may have hidden more since,
//! by a freeze it starts from its own clock.
//!
//! The answers are bounded by bytes ([`MAX_BYTES`]) and dropped oldest first,
//! for age or for room, a few on each write: no write scans them all, and
//! they are never cleared at once.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::Decision;

/// How long an answer is served without calling the plugin.
pub const REUSE_FOR: Duration = Duration::from_secs(3);

/// How old an answer may be and still narrow what a plugin that cannot
/// answer withholds.
pub const STALE_FOR: Duration = Duration::from_secs(60);

/// Bytes of answers kept at most, keys and decisions together (as
/// [`weight`] counts them). Past it the oldest answers are dropped, a few at
/// a time, never all at once.
pub const MAX_BYTES: usize = 64 << 20;

/// One answer may weigh at most this share of the budget (1/256, 256 KiB of
/// [`MAX_BYTES`]): a larger batch (a long list page, rarely read again under
/// the same key) is not kept, so no one answer pushes out hundreds of
/// others.
const ANSWER_SHARE: usize = 256;

/// What one decision costs beyond its masked paths: the enum.
const DECISION_BYTES: usize = std::mem::size_of::<Decision>();

/// What a masked path costs beyond its text: its share of a `BTreeSet`
/// node (a one-path set allocates a whole leaf, about 270 B) and the
/// string's allocation.
const PATH_BYTES: usize = 320;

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
    bytes: usize,
    decisions: Vec<Decision>,
}

/// The answers, and the order they were kept in: the oldest are dropped
/// first, whether for age or for room, so no write scans the whole map.
#[derive(Default)]
struct Kept {
    answers: HashMap<Arc<[u8]>, Answer>,
    /// Each answer kept, oldest first. An entry whose key was kept again
    /// since (a later `at` in `answers`) is skipped when it comes up.
    order: VecDeque<(Arc<[u8]>, Instant)>,
    bytes: usize,
}

impl Kept {
    /// Drop the oldest answer, if the oldest entry of `order` is still it.
    fn drop_oldest(&mut self) {
        let Some((key, at)) = self.order.pop_front() else {
            return;
        };
        if self.answers.get(&key).is_some_and(|a| a.at == at)
            && let Some(answer) = self.answers.remove(&key)
        {
            self.bytes -= answer.bytes;
        }
    }
}

/// What an answer under `key` holding `decisions` weighs against
/// [`MAX_BYTES`].
fn weight(key: &[u8], decisions: &[Decision]) -> usize {
    let masks: usize = decisions
        .iter()
        .map(|d| match d {
            Decision::Redact(mask) | Decision::Withheld { mask, .. } => {
                mask.paths().map(|p| p.len() + PATH_BYTES).sum()
            }
            Decision::Allow | Decision::Deny => 0,
        })
        .sum();
    key.len() + decisions.len() * DECISION_BYTES + masks
}

/// See the module docs. Cheap to clone; clones share answers.
#[derive(Clone)]
pub struct PluginAnswers {
    reuse_for: Duration,
    stale_for: Duration,
    max_bytes: usize,
    kept: Arc<Mutex<Kept>>,
}

impl Default for PluginAnswers {
    fn default() -> Self {
        Self::new(REUSE_FOR, STALE_FOR)
    }
}

impl PluginAnswers {
    pub fn new(reuse_for: Duration, stale_for: Duration) -> Self {
        Self::with_budget(reuse_for, stale_for, MAX_BYTES)
    }

    fn with_budget(reuse_for: Duration, stale_for: Duration, max_bytes: usize) -> Self {
        Self {
            reuse_for,
            stale_for,
            max_bytes,
            kept: Arc::default(),
        }
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.kept.lock().expect("plugin answers are never poisoned")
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
        let kept = self.kept();
        let Some(answer) = kept.answers.get(key) else {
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

    /// Keep `decisions` under `key`, then drop the oldest answers while they
    /// are older than `stale_for` or the budget is exceeded. Each write drops
    /// what it pushed out, so the work is proportional to what is dropped.
    pub(crate) fn remember(&self, key: Vec<u8>, decisions: Vec<Decision>, now: Instant) {
        let bytes = weight(&key, &decisions);
        if bytes > self.max_bytes / ANSWER_SHARE {
            return;
        }
        let mut kept = self.kept();
        // A key kept again shares the cached allocation, so the age queue
        // holds no copies the budget does not count.
        let key: Arc<[u8]> = match kept.answers.get_key_value(&key[..]) {
            Some((cached, _)) => cached.clone(),
            None => key.into(),
        };
        kept.order.push_back((key.clone(), now));
        if let Some(old) = kept.answers.insert(
            key,
            Answer {
                at: now,
                bytes,
                decisions,
            },
        ) {
            kept.bytes -= old.bytes;
        }
        kept.bytes += bytes;
        while let Some((_, at)) = kept.order.front() {
            let aged = now.saturating_duration_since(*at) >= self.stale_for;
            if !aged && kept.bytes <= self.max_bytes {
                break;
            }
            kept.drop_oldest();
        }
    }

    /// How many answers are kept.
    pub fn len(&self) -> usize {
        self.kept().answers.len()
    }

    /// Whether no answer is kept.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The bytes the kept answers weigh: keys, decisions and masked paths.
    pub fn bytes(&self) -> usize {
        self.kept().bytes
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

    /// A batch of `n` resources, each redacted down to its outcome, as a
    /// list page of frozen peer submissions is.
    fn redacted_page(n: usize) -> Vec<Decision> {
        let mask = super::super::FieldMask::new(
            [
                "verdict",
                "score",
                "time_used",
                "memory_used",
                "test_case_results",
            ]
            .map(String::from),
        );
        vec![Decision::Redact(mask); n]
    }

    #[test]
    fn answers_stay_within_their_byte_budget_dropping_the_oldest_first() {
        let budget = 4 << 20;
        let answers =
            PluginAnswers::with_budget(Duration::from_secs(3), Duration::from_secs(60), budget);
        let t0 = Instant::now();
        let page = redacted_page(5);
        let one = weight(&key("page 0"), &page);
        assert!(one <= budget / ANSWER_SHARE, "a page of 5 is kept");

        for i in 0..2_000 {
            answers.remember(key(&format!("page {i}")), page.clone(), t0);
            assert!(answers.bytes() <= budget, "over budget after page {i}");
        }
        assert!(
            answers.len() >= budget / one - 1,
            "the budget is used, not cleared"
        );
        assert_eq!(answers.recall(&key("page 0"), t0), Recall::Missing);
        assert_eq!(
            answers.recall(&key("page 1999"), t0),
            Recall::Fresh(page.clone())
        );
    }

    #[test]
    fn answers_past_stale_for_are_dropped_by_the_next_write() {
        let answers = PluginAnswers::new(Duration::from_secs(3), Duration::from_secs(60));
        let t0 = Instant::now();
        answers.remember(key("old"), vec![Decision::Allow], t0);
        answers.remember(key("kept again"), vec![Decision::Allow], t0);
        answers.remember(
            key("kept again"),
            vec![Decision::Deny],
            t0 + Duration::from_secs(30),
        );

        answers.remember(
            key("new"),
            vec![Decision::Allow],
            t0 + Duration::from_secs(61),
        );
        assert_eq!(answers.len(), 2, "only the answer past stale_for is gone");
        assert_eq!(
            answers.recall(&key("kept again"), t0 + Duration::from_secs(61)),
            Recall::Stale(vec![Decision::Deny], Duration::from_secs(31))
        );
        assert_eq!(
            answers.bytes(),
            weight(&key("kept again"), &[Decision::Deny]) + weight(&key("new"), &[Decision::Allow])
        );
    }

    #[test]
    fn an_answer_too_large_for_its_share_of_the_budget_is_not_kept() {
        let answers =
            PluginAnswers::with_budget(Duration::from_secs(3), Duration::from_secs(60), 64 << 10);
        let t0 = Instant::now();
        answers.remember(key("small"), vec![Decision::Allow], t0);
        answers.remember(key("large"), redacted_page(100), t0);
        assert_eq!(answers.recall(&key("large"), t0), Recall::Missing);
        assert_eq!(
            answers.recall(&key("small"), t0),
            Recall::Fresh(vec![Decision::Allow]),
            "a refused answer pushes nothing out"
        );
    }

    #[test]
    fn a_masked_path_weighs_what_its_set_allocates() {
        // A one-path mask allocates a B-tree leaf (about 270 B for
        // `BTreeSet<String>`) and the string's own buffer beside the enum.
        let path = "verdict";
        let one = Decision::Redact(super::super::FieldMask::new([path.to_string()]));
        let counted = weight(b"", &[one]) - DECISION_BYTES;
        assert!(
            counted >= 280 + path.len(),
            "a one-path mask is counted as {counted} B"
        );
    }

    #[test]
    fn keeping_a_cached_key_again_copies_no_key() {
        let answers = PluginAnswers::default();
        let t0 = Instant::now();
        for i in 0..3 {
            answers.remember(
                key("polled"),
                vec![Decision::Allow],
                t0 + Duration::from_secs(i),
            );
        }
        let kept = answers.kept();
        let (cached, _) = kept
            .answers
            .get_key_value(&key("polled")[..])
            .expect("kept");
        assert_eq!(kept.order.len(), 3);
        assert!(
            kept.order.iter().all(|(k, _)| Arc::ptr_eq(k, cached)),
            "every record of the age queue shares the cached key"
        );
    }
}
