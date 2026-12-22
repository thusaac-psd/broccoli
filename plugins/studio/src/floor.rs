//! Where each team sits, for a slate's floor map: the room and seat of the
//! contest's seat plan, and the machine the capture agent enrolled at that
//! seat, so a map laid out from a lab's own list of hostnames finds its
//! teams.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One team's place on the floor; a field the contest has not set is left
/// out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Place {
    pub user_id: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub room: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub seat: Option<String>,
    /// The first, by name, of the machines enrolled for the team.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub hostname: Option<String>,
}

/// The floor as a broadcast reader reads it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Floor {
    pub places: Vec<Place>,
}

/// Every team of `contest_id` with a room, a seat or a machine.
pub fn read(host: &Host, contest_id: i32) -> Result<Floor, SdkError> {
    let places: Vec<Place> = host.db.query_with_args(
        "SELECT cu.user_id, cu.room, cu.seat, \
                (SELECT min(a.hostname) FROM studio_capture_agent a \
                  WHERE a.contest_id = cu.contest_id AND a.user_id = cu.user_id) AS hostname \
         FROM contest_user cu JOIN \"user\" u ON u.id = cu.user_id \
         WHERE cu.contest_id = $1 AND u.deleted_at IS NULL",
        &[Value::from(contest_id)],
    )?;
    Ok(Floor {
        places: places
            .into_iter()
            .filter(|p| p.room.is_some() || p.seat.is_some() || p.hostname.is_some())
            .collect(),
    })
}
