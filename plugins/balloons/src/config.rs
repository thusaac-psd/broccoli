//! The `balloons` config namespace, at contest scope.

use broccoli_server_sdk::{Host, error::SdkError};
use serde::Deserialize;

pub const NAMESPACE: &str = "balloons";

/// The `balloons` namespace. Its defaults and bounds live in its schema in
/// `plugin.toml`; the host fills the defaults in, so every field is present.
#[derive(Debug, Clone, Deserialize)]
pub struct BalloonConfig {
    /// Whether runners see the queue of this contest.
    pub enabled: bool,
    /// Balloons for solves in this many last minutes of the contest wait until
    /// it ends; 0 holds none.
    pub hold_last_minutes: i32,
}

pub fn load(host: &Host, contest_id: i32) -> Result<BalloonConfig, SdkError> {
    host.config.get_contest(contest_id, NAMESPACE)?.parse()
}
