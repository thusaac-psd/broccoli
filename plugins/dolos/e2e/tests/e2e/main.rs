// Tests are clients: they read the wall clock the way a contestant's machine
// does. The server itself keeps time by the platform clock.
#![allow(clippy::disallowed_methods)]

#[path = "../common/mod.rs"]
mod common;
mod similarity;
