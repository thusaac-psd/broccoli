//! What a studio broadcast is worth cutting to, from the public board and
//! run feeds and the contest clock.
//!
//! [`stories`] finds each kind of story by its own rule. [`engine::Engine`]
//! keeps what one read needs from the last (who led, where each team
//! stood), ranks the stories and returns the short list the director's
//! console, the MC's tablet and Auto read. Scores and weights stay here: the
//! list is ordered, and that is all a reader needs.

pub mod engine;
pub mod stories;

pub use engine::{Engine, MAX_SUGGESTIONS, Shot, Suggestion};
pub use stories::{Reason, Stakes};
