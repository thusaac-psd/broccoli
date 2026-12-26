//! Station auth. Station routes carry no `permission`, so the proxy passes them
//! through and we validate the `PrintStation <token>` header ourselves.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::prelude::*;

use crate::refusal::Refusal;

use crate::config::{self, StationCredential};

const SCHEME: &str = "PrintStation ";

/// An authenticated station. `name` comes from the credential that matched,
/// never from the request, so a station can only act as itself. It is
/// qualified by the config scope that lists the credential (`global/<name>` or
/// `contest-<id>/<name>`), so a contest's stations can never take the
/// identity of a deployment-wide station or another contest's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StationAuth {
    pub name: String,
    /// None grants every contest. Some(id) restricts to one contest.
    pub contest_filter: Option<i32>,
    /// Which rooms' jobs the station prints. A deployment-wide station's
    /// `contests` are filled per request, for the contests its jobs are in.
    pub route: RoomRoute,
}

/// Which rooms' jobs a station prints: those of `own` when it lists rooms,
/// otherwise those of every room no station in `listed` covers, and jobs of
/// contestants with no room. `listed` holds the rooms of every station in
/// the station's own list and the deployment-wide one; `contests`, the rooms
/// each contest's own stations list, which only that contest's jobs go by.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoomRoute {
    pub own: Vec<String>,
    pub listed: Vec<String>,
    pub contests: Vec<(i32, Vec<String>)>,
}

/// A room as two spellings of it compare: trimmed and case-folded.
pub fn room_key(room: &str) -> String {
    room.trim().to_lowercase()
}

fn room_keys(rooms: &[String]) -> Vec<String> {
    rooms
        .iter()
        .map(|room| room_key(room))
        .filter(|room| !room.is_empty())
        .collect()
}

/// The rooms the stations of `lists` print by name. A station with no token
/// prints nothing.
pub fn listed_rooms(lists: &[&[StationCredential]]) -> Vec<String> {
    let mut listed: Vec<String> = lists
        .iter()
        .flat_map(|list| list.iter())
        .filter(|s| !s.token.is_empty())
        .flat_map(|s| room_keys(&s.rooms))
        .collect();
    listed.sort();
    listed.dedup();
    listed
}

impl RoomRoute {
    pub fn of(station: &StationCredential, lists: &[&[StationCredential]]) -> Self {
        Self {
            own: room_keys(&station.rooms),
            listed: listed_rooms(lists),
            contests: Vec::new(),
        }
    }
}

pub fn extract_token(req: &PluginHttpRequest) -> Option<String> {
    let value = req.headers.get("authorization")?;
    let token = value.strip_prefix(SCHEME)?.trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

/// Constant-time compare so a token can't be recovered through timing.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// The station whose token matches. Compares against every credential without
/// short-circuiting, so the matching position stays unobservable.
fn station_for<'a>(
    token: &str,
    stations: &'a [StationCredential],
) -> Option<&'a StationCredential> {
    let mut found = None;
    for s in stations {
        if !s.token.is_empty()
            && constant_time_eq(s.token.as_bytes(), token.as_bytes())
            && found.is_none()
        {
            found = Some(s);
        }
    }
    found
}

/// A global credential passes outright. A contest's credential passes when the
/// request names that contest in `contest_id`: the station's `[[server]]`
/// entry says which contest lists its token, and the client sends it with
/// every request.
pub fn authenticate_station(host: &Host, req: &PluginHttpRequest) -> Result<StationAuth, ApiError> {
    let token = extract_token(req).ok_or_else(|| {
        PluginHttpResponse::refuse(
            403,
            Refusal::StationTokenMissing,
            "Missing print-station token",
        )
    })?;

    let global = config::load_global_config(host)?;
    if let Some(station) = station_for(&token, &global.stations) {
        return Ok(StationAuth {
            name: format!("global/{}", station.name),
            contest_filter: None,
            route: RoomRoute::of(station, &[&global.stations]),
        });
    }

    let Some(contest_id) = req
        .query
        .get("contest_id")
        .and_then(|s| s.parse::<i32>().ok())
    else {
        return Err(PluginHttpResponse::refuse(
            403,
            Refusal::StationTokenInvalid,
            "Invalid print-station token: no deployment-wide station has it, \
             and the request names no contest",
        )
        .into());
    };
    let contest = config::load_contest_config(host, contest_id)?;
    match station_for(&token, &contest.stations) {
        Some(station) => Ok(StationAuth {
            name: format!("contest-{contest_id}/{}", station.name),
            contest_filter: Some(contest_id),
            route: RoomRoute::of(station, &[&contest.stations, &global.stations]),
        }),
        None => Err(PluginHttpResponse::refuse(
            403,
            Refusal::StationTokenInvalid,
            format!("Invalid print-station token for contest {contest_id}"),
        )
        .into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;

    fn req_with_auth(value: Option<&str>, contest_id: Option<&str>) -> PluginHttpRequest {
        let mut headers = HashMap::new();
        if let Some(v) = value {
            headers.insert("authorization".to_string(), v.to_string());
        }
        let mut query = HashMap::new();
        if let Some(c) = contest_id {
            query.insert("contest_id".to_string(), c.to_string());
        }
        PluginHttpRequest {
            method: "GET".into(),
            path: String::new(),
            params: HashMap::new(),
            query,
            headers,
            body: None,
            auth: None,
            contest: None,
            problem_id: None,
            viewer: None,
        }
    }

    #[test]
    fn a_station_whose_token_is_unset_authenticates_nothing() {
        let stations = [StationCredential {
            name: "desk".into(),
            token: String::new(),
            rooms: Vec::new(),
        }];
        assert!(station_for("", &stations).is_none());
        assert!(station_for("anything", &stations).is_none());
    }

    #[test]
    fn extracts_print_station_token() {
        let req = req_with_auth(Some("PrintStation secret-123"), None);
        assert_eq!(extract_token(&req).as_deref(), Some("secret-123"));
    }

    #[test]
    fn ignores_bearer_tokens() {
        let req = req_with_auth(Some("Bearer jwt.here"), None);
        assert_eq!(extract_token(&req), None);
    }

    #[test]
    fn global_token_grants_unrestricted_access() {
        let host = Host::mock();
        host.config.seed(
            "plugin",
            "",
            config::NAMESPACE,
            json!({ "stations": [{ "name": "hall", "token": "G" }] }),
        );
        let req = req_with_auth(Some("PrintStation G"), None);
        let auth = authenticate_station(&host, &req).unwrap();
        assert_eq!(auth.contest_filter, None);
        assert_eq!(auth.name, "global/hall");
    }

    #[test]
    fn contest_token_is_restricted_to_that_contest() {
        let host = Host::mock();
        host.config.seed(
            "contest",
            "7",
            config::NAMESPACE,
            json!({ "stations": [{ "name": "room-7", "token": "C7" }] }),
        );
        let req = req_with_auth(Some("PrintStation C7"), Some("7"));
        let auth = authenticate_station(&host, &req).unwrap();
        assert_eq!(auth.contest_filter, Some(7));
        assert_eq!(auth.name, "contest-7/room-7");
    }

    #[test]
    fn constant_time_eq_matches_only_identical_bytes() {
        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secreX"));
        assert!(!constant_time_eq(b"secret", b"secre")); // length mismatch
        assert!(constant_time_eq(b"", b""));
    }

    #[test]
    fn each_token_identifies_its_own_station() {
        let stations = ["a", "b", "c"]
            .map(|n| StationCredential {
                name: format!("station-{n}"),
                token: n.to_string(),
                rooms: Vec::new(),
            })
            .to_vec();
        let name = |token| station_for(token, &stations).map(|s| s.name.as_str());
        assert_eq!(name("a"), Some("station-a"));
        assert_eq!(name("c"), Some("station-c"));
        assert_eq!(name("d"), None);
        assert_eq!(name(""), None);
    }

    #[test]
    fn a_station_routes_its_own_rooms_and_knows_every_room_another_station_lists() {
        let host = Host::mock();
        host.config.seed(
            "plugin",
            "",
            config::NAMESPACE,
            json!({ "stations": [
                { "name": "hall", "token": "G" },
                { "name": "unset", "rooms": ["Lab 9"] },
            ] }),
        );
        host.config.seed(
            "contest",
            "7",
            config::NAMESPACE,
            json!({ "stations": [
                { "name": "a", "token": "A", "rooms": [" Hall A ", "hall a", ""] },
                { "name": "b", "token": "B", "rooms": ["Hall B"] },
            ] }),
        );
        let a = authenticate_station(&host, &req_with_auth(Some("PrintStation A"), Some("7")));
        let route = a.unwrap().route;
        assert_eq!(route.own, ["hall a", "hall a"]);
        assert_eq!(route.contests, []);
        assert_eq!(
            route.listed,
            ["hall a", "hall b"],
            "a station with no token routes nothing"
        );
        let hall = authenticate_station(&host, &req_with_auth(Some("PrintStation G"), None));
        assert_eq!(hall.unwrap().route, RoomRoute::default());
    }

    #[test]
    fn unknown_token_is_rejected() {
        let host = Host::mock();
        host.config.seed(
            "plugin",
            "",
            config::NAMESPACE,
            json!({ "stations": [{ "name": "hall", "token": "G" }] }),
        );
        let req = req_with_auth(Some("PrintStation nope"), Some("7"));
        let err = authenticate_station(&host, &req).unwrap_err();
        assert_eq!(err.into_response().status, 403);
    }

    #[test]
    fn missing_token_is_refused() {
        let host = Host::mock();
        let req = req_with_auth(None, None);
        let err = authenticate_station(&host, &req).unwrap_err();
        assert_eq!(err.into_response().status, 403);
    }

    #[test]
    fn a_contest_station_never_shares_a_global_station_identity() {
        let host = Host::mock();
        let hall = |token: &str| json!({ "stations": [{ "name": "hall", "token": token }] });
        host.config.seed("plugin", "", config::NAMESPACE, hall("G"));
        host.config
            .seed("contest", "7", config::NAMESPACE, hall("C7"));
        let global = authenticate_station(&host, &req_with_auth(Some("PrintStation G"), None));
        let contest =
            authenticate_station(&host, &req_with_auth(Some("PrintStation C7"), Some("7")));
        assert_ne!(global.unwrap().name, contest.unwrap().name);
    }
}
