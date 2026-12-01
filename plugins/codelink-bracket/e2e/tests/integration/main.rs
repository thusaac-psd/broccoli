// Tests are clients: they read the wall clock the way a contestant's machine
// does. The server itself keeps time by the platform clock.
#![allow(clippy::disallowed_methods)]

mod common {
    pub use test_support::app::*;
}

mod codelink_bracket;
mod codelink_bracket_gating;
mod codelink_bracket_timing;
mod shared_problem_contests;
