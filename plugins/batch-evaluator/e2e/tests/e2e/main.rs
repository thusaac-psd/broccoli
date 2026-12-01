// Tests are clients: they read the wall clock the way a contestant's machine
// does. The server itself keeps time by the platform clock.
#![allow(clippy::disallowed_methods)]

mod common {
    pub use plugin_e2e_support::*;

    /// The plugins these tests boot the server with.
    pub fn stack() -> E2eOptions {
        plugin_e2e_support::stack()
    }
}

mod binary_data;
mod code_run;
mod identifier_text;
mod lifecycle;
mod remote_lab;
mod submission;
mod verdicts;
