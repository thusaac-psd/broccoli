// Tests are clients: they read the wall clock the way a contestant's machine
// does. The server itself keeps time by the platform clock.
#![allow(clippy::disallowed_methods)]

mod common {
    pub use plugin_e2e_support::*;

    /// The plugins these tests boot the server with: an IOI contest, so the
    /// show is seen to need no ICPC.
    pub fn stack() -> E2eOptions {
        plugin_e2e_support::stack_with(&["studio", "ioi"])
    }
}

mod capture;
mod capture_install;
mod capture_media;
mod clics;
mod crib;
mod director;
mod feeds;
mod floor;
mod on_demand_media;
mod presets;
mod recording;
mod recording_media;
mod relay;
mod relay_media;
mod replay;
mod replay_media;
mod show;
mod slates;
mod suggestions;
mod venue;
mod viewers;
mod warm;
