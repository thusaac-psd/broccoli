//! Bilibili danmaku: a live room's chat, which the agent
//! (`broccoli-feeds danmaku`) posts to the contest's inbox for the director
//! to pick from. It is off until staff turn it on for the contest; while
//! off the inbox takes nothing, and the console and setup show nothing of
//! it. The inbox token only posts: it reads nothing and moves nothing, and
//! only its SHA-256 is kept. A message goes on air only when a signed-in
//! director readies it in preview and takes it, as the shot's `chat`,
//! copied here from what the inbox stored, so nothing else airs as a
//! viewer's words.

use broccoli_server_sdk::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::relay::{hash_of, new_secret};

/// The shot parameter a danmaku rides on air in.
pub const CHAT: &str = "chat";

/// How long a danmaku stays on air once taken; the overlays take it off
/// by themselves after.
pub const ON_AIR_MS: i64 = 12_000;

/// How long the agent may go unheard before setup and the console call it
/// lost: it posts every 5 seconds.
pub const LOST_AFTER_MS: i64 = 30_000;

/// The most danmaku one post carries, and the most bytes a post takes.
pub const BATCH_MAX: usize = 100;
pub const POST_MAX_BYTES: usize = 64 * 1024;

/// The longest message id and sender name taken, and the longest text
/// kept; a longer text is cut.
pub const ID_MAX: usize = 64;
pub const NAME_MAX: usize = 64;
pub const TEXT_MAX: usize = 200;

/// The longest danmaku shown on air, in characters, before an ellipsis.
pub const ON_AIR_TEXT_MAX: usize = 40;
/// The longest sender name shown on air.
pub const ON_AIR_NAME_MAX: usize = 20;

/// How many danmaku the contest keeps, newest first; older ones go.
pub const KEPT: i64 = 500;
/// How many the console reads.
pub const LISTED: i64 = 100;

/// The posts the inbox takes in one window, and the window: the agent
/// posts about once a second.
pub const POSTS_PER_WINDOW: i64 = 30;
pub const WINDOW_SECS: i64 = 10;

/// How the agent stands, as it last said.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "DanmakuAgent"))]
pub struct AgentState {
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub room_id: Option<i64>,
    #[serde(default)]
    pub anchor: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

impl AgentState {
    /// The state with every text cut to what the console shows.
    fn trimmed(self) -> Self {
        Self {
            anchor: self.anchor.map(|a| cut(&a, NAME_MAX)),
            error: self.error.map(|e| cut(&e, 300)),
            ..self
        }
    }
}

/// One danmaku as the agent posts it.
#[derive(Debug, Clone, Deserialize)]
pub struct Posted {
    pub msg_id: String,
    #[serde(default)]
    pub open_id: String,
    pub uname: String,
    pub text: String,
    /// Unix seconds, as Bilibili stamped it.
    #[serde(default)]
    pub at: i64,
}

/// A post to the inbox.
#[derive(Debug, Deserialize)]
pub struct Post {
    pub contest_id: i32,
    #[serde(default)]
    pub state: AgentState,
    #[serde(default)]
    pub messages: Vec<Posted>,
}

/// What is wrong with a post, if anything.
pub fn check_post(post: &Post) -> Result<(), String> {
    if post.messages.len() > BATCH_MAX {
        return Err(format!("A post carries at most {BATCH_MAX} danmaku"));
    }
    for m in &post.messages {
        if m.msg_id.is_empty() || m.msg_id.chars().count() > ID_MAX {
            return Err(format!("A danmaku's id is 1 to {ID_MAX} characters"));
        }
        if m.uname.chars().count() > NAME_MAX || m.open_id.chars().count() > ID_MAX {
            return Err(format!("A sender's name is at most {NAME_MAX} characters"));
        }
        if m.text.chars().count() > TEXT_MAX * 4 {
            return Err(format!("A danmaku is at most {TEXT_MAX} characters"));
        }
    }
    Ok(())
}

/// `text` cut to `max` characters, with an ellipsis when it was longer.
pub fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut kept: String = text.chars().take(max.saturating_sub(1)).collect();
    kept.push('…');
    kept
}

/// `text` as one plain line: control and formatting characters gone,
/// newlines and runs of spaces as one space, trimmed.
pub fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        // Control characters, and the formatting ones (bidirectional
        // overrides, zero-width joiners) that turn text around or hide it.
        if c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
        {
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    out
}

/// A stored danmaku as the console lists it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "DanmakuMessage"))]
pub struct Message {
    pub msg_id: String,
    pub uname: String,
    pub text: String,
    /// Epoch milliseconds the inbox took it.
    pub received_at_ms: i64,
}

impl Message {
    /// The danmaku as a shot carries it on air: one plain line each, cut.
    pub fn on_air(&self) -> Value {
        let mut chat = Map::new();
        chat.insert("msg_id".into(), Value::from(self.msg_id.as_str()));
        chat.insert(
            "name".into(),
            Value::from(cut(&one_line(&self.uname), ON_AIR_NAME_MAX)),
        );
        chat.insert(
            "text".into(),
            Value::from(cut(&one_line(&self.text), ON_AIR_TEXT_MAX)),
        );
        Value::Object(chat)
    }
}

/// Danmaku for a contest, as setup and the console read it.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "Danmaku"))]
pub struct Status {
    pub enabled: bool,
    /// An inbox token was issued.
    pub has_token: bool,
    /// How the agent stands, as it last said; none before it first posts.
    pub agent: Option<AgentState>,
    /// The agent has not posted for [`LOST_AFTER_MS`] while on.
    pub lost: bool,
    /// Epoch milliseconds the agent last posted.
    pub seen_at_ms: Option<i64>,
    pub messages: Vec<Message>,
}

#[derive(Deserialize)]
struct Row {
    enabled: bool,
    has_token: bool,
    agent: Option<AgentState>,
    seen_at_ms: Option<i64>,
    now_ms: i64,
}

/// Whether danmaku is on for `contest_id`.
pub fn enabled(host: &Host, contest_id: i32) -> Result<bool, SdkError> {
    #[derive(Deserialize)]
    struct On {
        enabled: bool,
    }
    let row: Option<On> = host.db.query_one_with_args(
        "SELECT enabled FROM studio_danmaku WHERE contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    Ok(row.is_some_and(|r| r.enabled))
}

/// Danmaku for `contest_id`, with its newest [`LISTED`] messages while on.
pub fn status(host: &Host, contest_id: i32) -> Result<Status, SdkError> {
    let row: Option<Row> = host.db.query_one_with_args(
        "SELECT enabled, inbox_hash IS NOT NULL AS has_token, agent, \
           (extract(epoch FROM seen_at) * 1000)::bigint AS seen_at_ms, \
           (extract(epoch FROM clock_timestamp()) * 1000)::bigint AS now_ms \
         FROM studio_danmaku WHERE contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    let Some(row) = row else {
        return Ok(Status {
            enabled: false,
            has_token: false,
            agent: None,
            lost: false,
            seen_at_ms: None,
            messages: Vec::new(),
        });
    };
    let messages = if row.enabled {
        host.db.query_with_args(
            "SELECT msg_id, uname, text, \
               (extract(epoch FROM received_at) * 1000)::bigint AS received_at_ms \
             FROM studio_danmaku_message WHERE contest_id = $1 \
             ORDER BY id DESC LIMIT $2",
            &[Value::from(contest_id), Value::from(LISTED)],
        )?
    } else {
        Vec::new()
    };
    Ok(Status {
        enabled: row.enabled,
        has_token: row.has_token,
        lost: row.enabled && is_lost(row.seen_at_ms, row.now_ms, row.has_token),
        agent: row.agent,
        seen_at_ms: row.seen_at_ms,
        messages,
    })
}

/// Whether an agent last heard at `seen_at_ms` is lost at `now_ms`. One
/// never heard is lost only once a token was issued, since until then no
/// agent could post.
pub fn is_lost(seen_at_ms: Option<i64>, now_ms: i64, has_token: bool) -> bool {
    match seen_at_ms {
        Some(seen) => now_ms - seen >= LOST_AFTER_MS,
        None => has_token,
    }
}

/// Turns danmaku on or off for `contest_id`. Off keeps the token, so
/// turning it on again needs no new one, and clears the stored danmaku.
pub fn set_enabled(host: &Host, contest_id: i32, on: bool, by: &str) -> Result<(), SdkError> {
    host.db.execute_with_args(
        "INSERT INTO studio_danmaku (contest_id, enabled, changed_at, changed_by) \
         VALUES ($1, $2, now(), $3) \
         ON CONFLICT (contest_id) DO UPDATE \
           SET enabled = EXCLUDED.enabled, changed_at = now(), changed_by = EXCLUDED.changed_by",
        &[Value::from(contest_id), Value::from(on), Value::from(by)],
    )?;
    if !on {
        host.db.execute_with_args(
            "DELETE FROM studio_danmaku_message WHERE contest_id = $1",
            &[Value::from(contest_id)],
        )?;
    }
    Ok(())
}

/// A new inbox token for `contest_id`, replacing any before it, which
/// stops posting at once.
pub fn issue_token(host: &Host, contest_id: i32, by: &str) -> Result<String, SdkError> {
    let token = new_secret(host)?;
    host.db.execute_with_args(
        &format!(
            "INSERT INTO studio_danmaku (contest_id, enabled, inbox_hash, changed_at, changed_by) \
             VALUES ($2, true, {}, now(), $3) \
             ON CONFLICT (contest_id) DO UPDATE \
               SET inbox_hash = EXCLUDED.inbox_hash, seen_at = NULL, agent = NULL, \
                   changed_at = now(), changed_by = EXCLUDED.changed_by",
            hash_of(1)
        ),
        &[
            Value::from(token.as_str()),
            Value::from(contest_id),
            Value::from(by),
        ],
    )?;
    Ok(token)
}

/// What the inbox did with a post.
#[derive(Debug, PartialEq, Eq)]
pub enum Taken {
    Taken,
    /// The token is no contest's current one, or another contest's.
    Unknown,
    /// Danmaku is off for the contest.
    Off,
    /// Past [`POSTS_PER_WINDOW`] in this window.
    TooMany,
}

#[derive(Deserialize)]
struct Holder {
    contest_id: i32,
    enabled: bool,
}

/// Whether `token` has the shape [`issue_token`] gives every inbox token, 64
/// lowercase hex digits: anything else is refused before it costs the
/// database a lookup or the server a parse of the post.
pub fn token_shaped(token: &str) -> bool {
    token.len() == 64
        && token
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Takes `post` from the agent holding `token`: its state, and its danmaku,
/// once each by id, keeping the contest's newest [`KEPT`].
pub fn take(host: &Host, token: &str, post: &Post) -> Result<Taken, SdkError> {
    if !token_shaped(token) {
        return Ok(Taken::Unknown);
    }
    let holder: Option<Holder> = host.db.query_one_with_args(
        &format!(
            "SELECT contest_id, enabled FROM studio_danmaku WHERE inbox_hash = {}",
            hash_of(1)
        ),
        &[Value::from(token)],
    )?;
    let Some(holder) = holder.filter(|h| h.contest_id == post.contest_id) else {
        return Ok(Taken::Unknown);
    };
    if !holder.enabled {
        return Ok(Taken::Off);
    }
    let state = serde_json::to_value(post.state.clone().trimmed())
        .map_err(|e| SdkError::Other(format!("the agent's state: {e}")))?;
    let admitted = host.db.execute_with_args(
        &format!(
            "UPDATE studio_danmaku SET seen_at = now(), agent = $3::jsonb, \
               window_posts = CASE WHEN window_from > now() - make_interval(secs => $5) \
                                   THEN window_posts + 1 ELSE 1 END, \
               window_from = CASE WHEN window_from > now() - make_interval(secs => $5) \
                                  THEN window_from ELSE now() END \
             WHERE contest_id = $2 AND inbox_hash = {} AND enabled \
               AND (window_from IS NULL OR window_from <= now() - make_interval(secs => $5) \
                    OR window_posts < $4)",
            hash_of(1)
        ),
        &[
            Value::from(token),
            Value::from(holder.contest_id),
            Value::from(state.to_string()),
            Value::from(POSTS_PER_WINDOW),
            Value::from(WINDOW_SECS),
        ],
    )?;
    if admitted == 0 {
        return Ok(Taken::TooMany);
    }
    if post.messages.is_empty() {
        return Ok(Taken::Taken);
    }
    let rows: Vec<Value> = post
        .messages
        .iter()
        .map(|m| {
            serde_json::json!({
                "msg_id": m.msg_id,
                "open_id": m.open_id,
                "uname": m.uname,
                "text": cut(&m.text, TEXT_MAX),
                "sent_at": m.at,
            })
        })
        .collect();
    host.db.execute_with_args(
        "INSERT INTO studio_danmaku_message \
           (contest_id, msg_id, open_id, uname, text, sent_at, received_at) \
         SELECT $1, r.msg_id, r.open_id, r.uname, r.text, r.sent_at, now() \
         FROM jsonb_to_recordset($2::jsonb) \
           AS r(msg_id text, open_id text, uname text, text text, sent_at bigint) \
         ON CONFLICT (contest_id, msg_id) DO NOTHING",
        &[
            Value::from(holder.contest_id),
            Value::from(Value::from(rows).to_string()),
        ],
    )?;
    host.db.execute_with_args(
        "DELETE FROM studio_danmaku_message WHERE contest_id = $1 AND id < ( \
           SELECT min(id) FROM (SELECT id FROM studio_danmaku_message \
             WHERE contest_id = $1 ORDER BY id DESC LIMIT $2) newest)",
        &[Value::from(holder.contest_id), Value::from(KEPT)],
    )?;
    Ok(Taken::Taken)
}

/// Stored danmaku `msg_id` of `contest_id`, while danmaku is on.
pub fn message(host: &Host, contest_id: i32, msg_id: &str) -> Result<Option<Message>, SdkError> {
    host.db.query_one_with_args(
        "SELECT m.msg_id, m.uname, m.text, \
           (extract(epoch FROM m.received_at) * 1000)::bigint AS received_at_ms \
         FROM studio_danmaku_message m \
         JOIN studio_danmaku d ON d.contest_id = m.contest_id AND d.enabled \
         WHERE m.contest_id = $1 AND m.msg_id = $2",
        &[Value::from(contest_id), Value::from(msg_id)],
    )
}

#[cfg(test)]
mod tests {

    #[test]
    fn only_a_token_of_the_issued_shape_reaches_the_database() {
        assert!(token_shaped(&"0123456789abcdef".repeat(4)));
        assert!(!token_shaped(""));
        assert!(!token_shaped(&"0123456789ABCDEF".repeat(4)));
        assert!(!token_shaped(&"0123456789abcdef".repeat(3)));
        assert!(!token_shaped(&"0123456789abcdeg".repeat(4)));
    }

    use super::*;

    #[test]
    fn a_danmaku_airs_as_one_plain_line_cut_to_fit() {
        assert_eq!(one_line("  AC\n\tagain  "), "AC again");
        assert_eq!(one_line("a\u{202e}b\u{200b}c\u{7}"), "abc");
        assert_eq!(one_line("<b>hi</b>"), "<b>hi</b>", "text, never markup");
        let long = "好".repeat(50);
        let cut_text = cut(&long, ON_AIR_TEXT_MAX);
        assert_eq!(cut_text.chars().count(), ON_AIR_TEXT_MAX);
        assert!(cut_text.ends_with('…'));
        assert_eq!(cut("short", ON_AIR_TEXT_MAX), "short");
        let message = Message {
            msg_id: "m".into(),
            uname: "Ada\nLovelace".into(),
            text: long,
            received_at_ms: 0,
        };
        let chat = message.on_air();
        assert_eq!(chat["name"], "Ada Lovelace");
        assert_eq!(
            chat["text"].as_str().unwrap().chars().count(),
            ON_AIR_TEXT_MAX
        );
    }

    #[test]
    fn the_agent_is_lost_after_thirty_silent_seconds() {
        assert!(!is_lost(Some(0), LOST_AFTER_MS - 1, true));
        assert!(is_lost(Some(0), LOST_AFTER_MS, true));
        assert!(is_lost(None, 0, true), "a token issued and never used");
        assert!(!is_lost(None, 0, false), "no agent could post yet");
    }

    #[test]
    fn a_post_is_bounded() {
        let message = |id: &str, text: &str| Posted {
            msg_id: id.into(),
            open_id: String::new(),
            uname: "u".into(),
            text: text.into(),
            at: 0,
        };
        let post = |messages| Post {
            contest_id: 1,
            state: AgentState::default(),
            messages,
        };
        assert!(check_post(&post(vec![message("m", "hi")])).is_ok());
        assert!(check_post(&post(vec![message("", "hi")])).is_err());
        assert!(
            check_post(&post(
                (0..=BATCH_MAX)
                    .map(|i| message(&i.to_string(), "x"))
                    .collect()
            ))
            .is_err()
        );
        assert!(check_post(&post(vec![message("m", &"x".repeat(TEXT_MAX * 4 + 1))])).is_err());
    }
}
