//! The media relay's side of studio: the feed tokens a broadcast key trades
//! for the right to watch team feeds, the relay's own config, and the check
//! the relay asks before every publish and read.
//!
//! Plugins have no randomness or HMAC, so a token or secret is two random
//! UUIDs from the database, and only its SHA-256 is kept. A token is a row:
//! it expires on the database clock and is checked by one lookup.

use broccoli_server_sdk::prelude::*;
use serde::Deserialize;
use serde_json::Value;

/// How long a feed token reads team feeds; the overlay asks for a new one
/// well before.
pub const READ_TOKEN_SECS: i64 = 600;

/// SQL for a new random secret: the hex digits of two random UUIDs.
const NEW_SECRET_SQL: &str = "replace(gen_random_uuid()::text || gen_random_uuid()::text, '-', '')";

/// The SQL hash of a secret held in parameter `$n`.
fn hash_of(n: usize) -> String {
    format!("encode(sha256(convert_to(${n}, 'UTF8')), 'hex')")
}

#[derive(Deserialize)]
struct Issued {
    token: String,
}

/// A new random secret. Read apart from the write that keeps its hash,
/// since the host runs a query as a `SELECT` and a write cannot answer one.
fn new_secret(host: &Host) -> Result<String, SdkError> {
    let issued: Option<Issued> = host
        .db
        .query_one(&format!("SELECT {NEW_SECRET_SQL} AS token"))?;
    issued
        .map(|i| i.token)
        .ok_or_else(|| SdkError::Other("the database made no secret".into()))
}

/// A new feed token for contest `contest_id`'s team feeds, valid for
/// [`READ_TOKEN_SECS`]. Tokens past their time are cleared as it is made.
pub fn issue_read_token(host: &Host, contest_id: i32) -> Result<String, SdkError> {
    host.db
        .execute("DELETE FROM studio_feed_token WHERE expires_at < now()")?;
    let token = new_secret(host)?;
    host.db.execute_with_args(
        &format!(
            "INSERT INTO studio_feed_token (token_hash, contest_id, kind, expires_at) \
             VALUES ({}, $2, 'read', now() + make_interval(secs => $3::double precision))",
            hash_of(1)
        ),
        &[
            Value::from(token.as_str()),
            Value::from(contest_id),
            Value::from(READ_TOKEN_SECS),
        ],
    )?;
    Ok(token)
}

/// A new secret for contest `contest_id`'s relay, replacing any before it:
/// the relay's sign-in check answers only for the newest.
pub fn rotate_relay_secret(host: &Host, contest_id: i32) -> Result<String, SdkError> {
    let secret = new_secret(host)?;
    host.db.execute_with_args(
        &format!(
            "INSERT INTO studio_feed (contest_id, relay_url, changed_at, changed_by, \
                                      relay_secret_hash, relay_seen_at) \
             VALUES ($2, NULL, now(), 'relay', {}, now()) \
             ON CONFLICT (contest_id) DO UPDATE \
               SET relay_secret_hash = EXCLUDED.relay_secret_hash, \
                   relay_seen_at = EXCLUDED.relay_seen_at",
            hash_of(1)
        ),
        &[Value::from(secret.as_str()), Value::from(contest_id)],
    )?;
    Ok(secret)
}

/// What the relay asks before letting a client publish or read: MediaMTX's
/// `authMethod: http` request body.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct AuthRequest {
    pub action: String,
    pub path: String,
    pub token: String,
    pub password: String,
}

/// A team feed's path on the relay: `c{contest}/u{user}/{cam|screen}`, by
/// the team's user id, which never changes and is safe in any path.
#[derive(Debug, PartialEq, Eq)]
pub struct FeedPath<'a> {
    pub contest_id: i32,
    pub user_id: i32,
    pub kind: &'a str,
}

/// The positive id `digits` spells, with no sign, space or leading zero.
fn id_of(digits: &str) -> Option<i32> {
    if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|id: &i32| *id > 0)
}

/// The feed `path` names, if it is a team feed's path.
pub fn feed_path(path: &str) -> Option<FeedPath<'_>> {
    let mut parts = path.split('/');
    let contest_id = id_of(parts.next()?.strip_prefix('c')?)?;
    let user_id = id_of(parts.next()?.strip_prefix('u')?)?;
    let kind = parts.next()?;
    if parts.next().is_some() || !matches!(kind, "cam" | "screen") {
        return None;
    }
    Some(FeedPath {
        contest_id,
        user_id,
        kind,
    })
}

/// Whether the relay holding `secret` may let `request` through. Only a
/// read of one of the relay's own contest's team feeds, with a feed token
/// of that contest still in its time, passes; a publish, a playback and
/// every other action are refused until a token kind exists for them.
pub fn allows(host: &Host, secret: &str, request: &AuthRequest) -> Result<bool, SdkError> {
    if request.action != "read" {
        return Ok(false);
    }
    let Some(path) = feed_path(&request.path) else {
        return Ok(false);
    };
    // WHEP sends the token as a bearer token; RTSP as the password.
    let token = if request.token.is_empty() {
        request.password.as_str()
    } else {
        request.token.as_str()
    };
    if token.is_empty() || secret.is_empty() {
        return Ok(false);
    }
    let found: Option<Value> = host.db.query_one_with_args(
        &format!(
            "SELECT true AS ok FROM studio_feed f \
             JOIN studio_feed_token t ON t.contest_id = f.contest_id \
             WHERE f.relay_secret_hash = {} AND f.contest_id = $3 \
               AND t.token_hash = {} AND t.kind = 'read' AND t.expires_at > now()",
            hash_of(1),
            hash_of(2)
        ),
        &[
            Value::from(secret),
            Value::from(token),
            Value::from(path.contest_id),
        ],
    )?;
    Ok(found.is_some())
}

/// Where the relay asks its sign-in check, under the server's address.
pub fn auth_path(secret: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/relay/{secret}/auth")
}

/// MediaMTX's config for contest `contest_id`'s relay. The sign-in check's
/// address is the one setting the relay supplies itself
/// (`MTX_AUTHHTTPADDRESS`, the server's address and [`auth_path`]), since
/// only it knows how it reaches the server. Only team feed paths of this
/// contest exist; the API, for the relay's own health report, listens on
/// loopback alone.
pub fn mediamtx_config(contest_id: i32) -> String {
    format!(
        "# Generated by Broccoli studio for contest {contest_id}. Do not edit:\n\
         # the relay fetches it again each time it starts MediaMTX.\n\
         logLevel: info\n\
         api: yes\n\
         apiAddress: 127.0.0.1:9997\n\
         metrics: no\n\
         pprof: no\n\
         playback: no\n\
         rtmp: no\n\
         hls: no\n\
         srt: no\n\
         moq: no\n\
         rtsp: yes\n\
         rtspAddress: :8554\n\
         rtspTransports: [tcp]\n\
         webrtc: yes\n\
         webrtcAddress: :8889\n\
         webrtcAllowOrigins: ['*']\n\
         authMethod: http\n\
         authHTTPExclude:\n\
         - action: api\n\
         paths:\n\
         \x20 '~^c{contest_id}/u[1-9][0-9]*/(cam|screen)$': {{}}\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_feed_path_names_a_contest_a_team_and_cam_or_screen() {
        assert_eq!(
            feed_path("c12/u345/cam"),
            Some(FeedPath {
                contest_id: 12,
                user_id: 345,
                kind: "cam"
            })
        );
        assert!(feed_path("c12/u345/screen").is_some());
        for path in [
            "c12/u345/audio",
            "c12/u345",
            "c12//cam",
            "c12/u/cam",
            "c12/team001/cam",
            "c12/u0/cam",
            "c12/u012/cam",
            "c12/u-3/cam",
            "c12/u3x/cam",
            "c12/u345/cam/x",
            "12/u345/cam",
            "c0/u345/cam",
            "c012/u345/cam",
            "c-1/u345/cam",
            "c1x/u345/cam",
            "",
        ] {
            assert_eq!(feed_path(path), None, "{path}");
        }
    }

    #[test]
    fn the_config_serves_only_this_contests_feeds_with_its_api_on_loopback() {
        let config = mediamtx_config(7);
        assert!(config.contains("authMethod: http\n"));
        assert!(config.contains("apiAddress: 127.0.0.1:9997\n"));
        assert!(config.contains("'~^c7/u[1-9][0-9]*/(cam|screen)$': {}"));
        assert!(!config.contains("all_others"));
        assert!(!config.contains("authHTTPAddress"));
    }
}
