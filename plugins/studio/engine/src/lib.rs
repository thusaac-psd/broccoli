//! What a studio broadcast is worth cutting to, from the public board and
//! run feeds and the contest clock.
//!
//! [`stories`] finds each kind of story by its own rule. [`engine::Engine`]
//! keeps what one read needs from the last (who led, where each team
//! stood), ranks the stories and returns the short list the director's
//! console, the MC's tablet and Auto read. Scores and weights stay here: the
//! list is ordered, and that is all a reader needs.
//!
//! The run feed holds a contest's latest runs only, which at a busy
//! contest's pace is well under a minute. The engine remembers every run it
//! is handed until no story needs it, so a runner hands it each run once at
//! least: the pages after the last run it read (`run_feed::AFTER_PARAM`), so
//! none is skipped, and the latest runs, so a result that lands replaces the
//! run that waited for it.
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
