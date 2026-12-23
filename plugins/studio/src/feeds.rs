//! Where the overlays play team feeds from: the media relay's address,
//! where each team's webcam and screen are published as
//! `c{contest}/u{user}/{cam|screen}`, by the team's user id, and played over
//! WHEP. No address means no relay: the overlays draw the team's picture or
//! a tile instead.

use broccoli_server_sdk::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The longest address the relay setting keeps.
pub const RELAY_URL_MAX: usize = 300;

/// A contest's feed settings, as the overlays and the setup page read them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "FeedsRequest"))]
pub struct Feeds {
    /// The relay's WHEP address, such as `http://10.0.0.5:8889`, with no
    /// trailing slash; `None` while no relay is set.
    pub relay_url: Option<String>,
}

/// Why a relay address is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invalid {
    /// Not an `http` or `https` address with a host.
    NotHttp,
    /// Longer than [`RELAY_URL_MAX`].
    TooLong,
    /// It carries a query, a fragment or credentials, which the overlays
    /// would leak into every feed address.
    Extra,
}

impl Feeds {
    /// The settings with the address trimmed, a trailing slash dropped and
    /// an empty one cleared, or why the address is refused.
    pub fn checked(self) -> Result<Self, Invalid> {
        let Some(url) = self.relay_url else {
            return Ok(Self::default());
        };
        let url = url.trim().trim_end_matches('/');
        if url.is_empty() {
            return Ok(Self::default());
        }
        if url.chars().count() > RELAY_URL_MAX {
            return Err(Invalid::TooLong);
        }
        let rest = url
            .strip_prefix("http://")
            .or_else(|| url.strip_prefix("https://"))
            .ok_or(Invalid::NotHttp)?;
        let host = rest.split('/').next().unwrap_or("");
        if host.is_empty() || rest.chars().any(char::is_whitespace) {
            return Err(Invalid::NotHttp);
        }
        if rest.contains(['?', '#', '@']) {
            return Err(Invalid::Extra);
        }
        Ok(Self {
            relay_url: Some(url.to_owned()),
        })
    }
}

#[derive(Deserialize)]
struct Row {
    relay_url: Option<String>,
    #[serde(default)]
    enforced: bool,
    #[serde(default)]
    screens_while_held: bool,
    #[serde(default)]
    small_copies: Option<bool>,
}

/// The feed settings as read: the relay address, and whether the relay has
/// fetched its config, so it checks feed tokens.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FeedsView {
    pub relay_url: Option<String>,
    pub tokens_enforced: bool,
    /// Team screens may go on air while results are hidden. Off unless
    /// staff turned it on: a screen can show its team's own verdicts.
    pub screens_while_held: bool,
    /// Machines send each feed's small copy, so an on-air slot can play
    /// it while the full feed warms or drops; off, it asks for none.
    pub small_copies: bool,
}

impl Default for FeedsView {
    fn default() -> Self {
        Self {
            relay_url: None,
            tokens_enforced: false,
            screens_while_held: false,
            small_copies: true,
        }
    }
}

/// `contest_id`'s feed settings; none while nothing was saved.
pub fn read(host: &Host, contest_id: i32) -> Result<FeedsView, SdkError> {
    // Small copies are on until staff turn them off, with or without a
    // capture row.
    let row: Option<Row> = host.db.query_one_with_args(
        "SELECT f.relay_url, f.relay_seen_at IS NOT NULL AS enforced, \
                COALESCE(f.screens_while_held, false) AS screens_while_held, \
                c.thumbs AS small_copies \
         FROM (SELECT $1::int AS contest_id) one \
         LEFT JOIN studio_feed f ON f.contest_id = one.contest_id \
         LEFT JOIN studio_capture c ON c.contest_id = one.contest_id",
        &[Value::from(contest_id)],
    )?;
    Ok(row.map_or_else(FeedsView::default, |r| FeedsView {
        relay_url: r.relay_url,
        tokens_enforced: r.enforced,
        screens_while_held: r.screens_while_held,
        small_copies: r.small_copies.unwrap_or(true),
    }))
}

/// Replaces `contest_id`'s feed settings with `feeds`, already checked.
pub fn write(host: &Host, contest_id: i32, feeds: &Feeds, by: &str) -> Result<(), SdkError> {
    host.db.execute_with_args(
        "INSERT INTO studio_feed (contest_id, relay_url, changed_at, changed_by) \
         VALUES ($1, $2, now(), $3) \
         ON CONFLICT (contest_id) DO UPDATE \
           SET relay_url = EXCLUDED.relay_url, changed_at = EXCLUDED.changed_at, \
               changed_by = EXCLUDED.changed_by",
        &[
            Value::from(contest_id),
            feeds.relay_url.clone().map_or(Value::Null, Value::from),
            Value::from(by),
        ],
    )?;
    Ok(())
}

/// Lets team screens on air while `contest_id`'s results are hidden, or
/// stops it, and writes who did so into the show's log.
pub fn set_screens_while_held(
    host: &Host,
    contest_id: i32,
    on: bool,
    by_user: Option<i32>,
    by: &str,
) -> Result<(), SdkError> {
    let txn = host.db.begin()?;
    txn.execute_with_args(
        "INSERT INTO studio_feed (contest_id, relay_url, screens_while_held, changed_at, changed_by) \
         VALUES ($1, NULL, $2, now(), $3) \
         ON CONFLICT (contest_id) DO UPDATE \
           SET screens_while_held = EXCLUDED.screens_while_held, \
               changed_at = EXCLUDED.changed_at, changed_by = EXCLUDED.changed_by",
        &[Value::from(contest_id), Value::from(on), Value::from(by)],
    )?;
    txn.execute_with_args(
        "INSERT INTO studio_show_log \
           (contest_id, version, action, shot, held, at, by_user, by_name) \
         SELECT $1, COALESCE(s.version, 0), $2, NULL, COALESCE(s.held, false), now(), $3, $4 \
         FROM (SELECT 1) one LEFT JOIN studio_show s ON s.contest_id = $1",
        &[
            Value::from(contest_id),
            Value::from(if on {
                "screens-while-held-on"
            } else {
                "screens-while-held-off"
            }),
            by_user.map_or(Value::Null, Value::from),
            Value::from(by),
        ],
    )?;
    txn.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relay(url: &str) -> Result<Option<String>, Invalid> {
        Feeds {
            relay_url: Some(url.to_owned()),
        }
        .checked()
        .map(|f| f.relay_url)
    }

    #[test]
    fn a_relay_address_is_an_http_address_kept_without_its_trailing_slash() {
        assert_eq!(
            relay(" http://10.0.0.5:8889/ "),
            Ok(Some("http://10.0.0.5:8889".into()))
        );
        assert_eq!(
            relay("https://relay.lab/feeds"),
            Ok(Some("https://relay.lab/feeds".into()))
        );
        assert_eq!(relay("   "), Ok(None));
        assert_eq!(Feeds::default().checked(), Ok(Feeds::default()));
    }

    #[test]
    fn a_relay_address_that_is_not_plain_http_is_refused() {
        for url in [
            "rtsp://10.0.0.5",
            "10.0.0.5:8889",
            "http://",
            "http:// x",
            "javascript:alert(1)",
        ] {
            assert_eq!(relay(url), Err(Invalid::NotHttp), "{url}");
        }
        for url in ["http://a/?token=1", "http://a/#x", "http://user:pw@a"] {
            assert_eq!(relay(url), Err(Invalid::Extra), "{url}");
        }
        assert_eq!(
            relay(&format!("http://{}", "a".repeat(RELAY_URL_MAX))),
            Err(Invalid::TooLong)
        );
    }
}
