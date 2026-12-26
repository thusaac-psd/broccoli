//! What a studio broadcast is worth cutting to, from the public board and
//! run feeds and the contest clock.
//!
//! [`stories`] finds each kind of story by its own rule. [`engine::Engine`]
//! keeps what one read needs from the last (who led, where each team
//! stood), ranks the stories and returns the short list the director's
//! console, the MC's tablet and Auto read. Scores and weights stay here: the
//! list is ordered, and that is all a reader needs.
//!
//! A runner hands the engine every run of the contest on every read, as they
//! now stand: the run route's latest runs alone hold well under a minute of a
//! busy contest, so it pages the feed (`run_feed::AFTER_PARAM`) and keeps
//! what it read. The engine remembers no run itself, so a run that left the
//! feed (its problem withdrawn, its team removed) tells no story.
//!
//! Every time is on the contest's own clock, and `now` goes on past the
//! contest's end, so what was news at the end grows old after it.
//!
//! The stories read solved problems, misses and places. A contest scored by
//! points has no solved count or misses on its board, so it gets first
//! solves, the leader, and moves into and inside the top ten, until the
//! stakes field lets a contest type say what its own moments are.

pub mod engine;
pub mod stories;

pub use engine::{
    Engine, HEARTBEAT_MS, ID_MAX, MAX_SUGGESTIONS, SERVED, STALE_MS, Shot, Suggestion,
    VERDICT_MAX_AGE_MS,
};
pub use stories::{Reason, Stakes};
