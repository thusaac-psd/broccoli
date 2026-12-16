//! The CLICS bridge: a contest served as the CLICS Contest API (2026-01) to
//! ICPC tools (a resolver, a CDS, a presentation client), built from the
//! board and run feeds every contest plugin serves to overlays.

pub mod accounts;
pub mod journal;
pub mod model;
pub mod run;
pub mod serve;
pub mod source;

/// Where the API listens unless told: this machine only. Basic auth over
/// plain HTTP belongs on the closed contest network, never further.
pub const DEFAULT_BIND: &str = "127.0.0.1:8090";
