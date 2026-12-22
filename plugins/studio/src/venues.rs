//! A contest's venue in the plugin's tables (`schema`): its groups, one row
//! per contest versioned like the brand kit, and its screens, one row each.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::relay::{hash_of, new_secret};
use crate::venue::{
    CODE_MINUTES, IDENTIFY_SECS, Item, KEY_PICKUP_SECS, Plan, SCREENS_MAX, WAITING_MAX,
    WAITING_SECS, code_of,
};

/// The groups at a version. A contest that never saved any has the starting
/// groups at version 0.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "StoredVenue"))]
pub struct Stored {
    pub version: i64,
    pub plan: Plan,
}

/// `contest_id`'s groups. A stored plan that does not parse fails the read.
pub fn read(host: &Host, contest_id: i32) -> Result<Stored, SdkError> {
    #[derive(Deserialize)]
    struct Row {
        version: i64,
        body: Plan,
    }
    let row: Option<Row> = host.db.query_one_with_args(
        "SELECT version, body FROM studio_venue WHERE contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    Ok(row.map_or_else(
        || Stored {
            version: 0,
            plan: Plan::default(),
        },
        |r| Stored {
            version: r.version,
            plan: r.body,
        },
    ))
}

/// Saves `plan` (already checked) over the one read at `expected`; refused
/// with the version it is at when someone saved since.
pub fn save(
    host: &Host,
    contest_id: i32,
    expected: i64,
    plan: &Plan,
    by: &str,
) -> Result<Result<Stored, i64>, SdkError> {
    #[derive(Deserialize)]
    struct Version {
        version: i64,
    }
    let txn = host.db.begin()?;
    // The first save makes the row; later ones lock it.
    txn.execute_with_args(
        "INSERT INTO studio_venue (contest_id, version, body, changed_at, changed_by) \
         VALUES ($1, 0, '{}'::jsonb, now(), $2) ON CONFLICT (contest_id) DO NOTHING",
        &[Value::from(contest_id), Value::from(by)],
    )?;
    let current: Option<Version> = txn.query_one_with_args(
        "SELECT version FROM studio_venue WHERE contest_id = $1 FOR UPDATE",
        &[Value::from(contest_id)],
    )?;
    let current = current.map_or(0, |c| c.version);
    if current != expected {
        txn.rollback()?;
        return Ok(Err(current));
    }
    let version = current + 1;
    txn.execute_with_args(
        "UPDATE studio_venue SET version = $2, body = $3::jsonb, \
           changed_at = now(), changed_by = $4 \
         WHERE contest_id = $1",
        &[
            Value::from(contest_id),
            Value::from(version),
            serde_json::to_value(plan)?,
            Value::from(by),
        ],
    )?;
    txn.commit()?;
    Ok(Ok(Stored {
        version,
        plan: plan.clone(),
    }))
}

/// What a screen says of itself each time it asks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "ScreenReport"))]
pub struct Report {
    /// Its size in CSS pixels.
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    /// Whether it hears changes as they happen; false while it asks again
    /// every few seconds instead.
    #[serde(default)]
    pub live: bool,
    /// What it draws now, as a short name: `program`, a scene, `slate`,
    /// `holding` while it has nothing to draw.
    #[serde(default)]
    pub showing: String,
    /// Why it falls short, when it does: `no-key`, `offline`.
    #[serde(default)]
    pub fault: Option<String>,
}

impl Report {
    /// The report with its text cut to what the Screens page shows.
    pub fn trimmed(mut self) -> Self {
        self.showing = self.showing.chars().take(40).collect();
        self.fault = self.fault.map(|f| f.chars().take(40).collect());
        self
    }
}

/// One screen as the Screens page lists it. A waiting screen has no name
/// and shows `code`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "VenueScreen"))]
pub struct Screen {
    pub id: i64,
    pub name: Option<String>,
    pub group: Option<String>,
    pub item: Option<Item>,
    pub code: Option<String>,
    /// Epoch milliseconds the screen was paired at; absent while it waits.
    pub paired_at_ms: Option<i64>,
    /// Epoch milliseconds the screen last asked.
    pub seen_at_ms: i64,
    pub report: Option<Report>,
    /// The browser it runs in, as it names itself.
    pub agent: Option<String>,
    /// The broadcast key made for it when it was paired.
    pub key_id: Option<i32>,
    /// Its key waits for it to pick it up.
    pub key_waiting: bool,
}

const SCREEN_COLUMNS: &str = "id, name, group_id AS group, item, \
    CASE WHEN name IS NULL AND code_expires_at > now() THEN code END AS code, \
    (extract(epoch FROM paired_at) * 1000)::bigint AS paired_at_ms, \
    (extract(epoch FROM seen_at) * 1000)::bigint AS seen_at_ms, \
    report, agent, key_id, key_pending IS NOT NULL AS key_waiting";

/// Drops what has run out: waiting screens unheard for [`WAITING_SECS`],
/// and pairings whose key was never picked up, which wait again for a new
/// code (their key is revoked by the Screens page, which sees it unused).
fn sweep(host: &Host, contest_id: i32) -> Result<(), SdkError> {
    host.db.execute_with_args(
        "DELETE FROM studio_venue_screen WHERE contest_id = $1 AND name IS NULL \
           AND seen_at < now() - make_interval(secs => $2::double precision)",
        &[Value::from(contest_id), Value::from(WAITING_SECS)],
    )?;
    host.db.execute_with_args(
        "UPDATE studio_venue_screen SET name = NULL, group_id = NULL, item = NULL, \
           paired_at = NULL, key_id = NULL, key_pending = NULL, key_pending_until = NULL, \
           code = NULL, code_expires_at = NULL \
         WHERE contest_id = $1 AND key_pending_until < now()",
        &[Value::from(contest_id)],
    )?;
    Ok(())
}

/// Every screen of `contest_id`: the paired ones by name, then those
/// waiting, newest first.
pub fn screens(host: &Host, contest_id: i32) -> Result<Vec<Screen>, SdkError> {
    sweep(host, contest_id)?;
    host.db.query_with_args(
        &format!(
            "SELECT {SCREEN_COLUMNS} FROM studio_venue_screen WHERE contest_id = $1 \
             ORDER BY name IS NULL, name, created_at DESC"
        ),
        &[Value::from(contest_id)],
    )
}

/// What a screen learns when it asks: its own secret (new when it had
/// none), and either how it is paired or the code it shows until it is.
#[derive(Debug, Clone)]
pub struct Hello {
    pub token: String,
    pub screen: Screen,
    /// Its broadcast key, given once: the first ask after pairing.
    pub key: Option<String>,
    /// Milliseconds it shows its name large for.
    pub identify_ms: i64,
    /// The contest's title, for the card a screen holds when it has
    /// nothing to draw.
    pub contest_title: String,
}

/// Why a screen could not be answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelloRefused {
    /// No such contest.
    NoContest,
    /// The contest has [`SCREENS_MAX`] paired screens.
    Full,
}

#[derive(Deserialize)]
struct Found {
    #[serde(flatten)]
    screen: Screen,
    key_pending: Option<String>,
    identify_ms: Option<i64>,
}

/// The screen holding `token` in `contest_id`, heard now with `report`;
/// a new waiting screen when the token is unknown. A waiting screen's code
/// is renewed once it runs out.
pub fn hello(
    host: &Host,
    contest_id: i32,
    token: Option<&str>,
    report: &Report,
    agent: Option<&str>,
) -> Result<Result<Hello, HelloRefused>, SdkError> {
    #[derive(Deserialize)]
    struct Count {
        n: i64,
    }
    #[derive(Deserialize)]
    struct Contest {
        title: String,
    }
    let contest: Option<Contest> = host.db.query_one_with_args(
        "SELECT title FROM contest WHERE id = $1",
        &[Value::from(contest_id)],
    )?;
    let Some(Contest {
        title: contest_title,
    }) = contest
    else {
        return Ok(Err(HelloRefused::NoContest));
    };
    sweep(host, contest_id)?;
    let report = serde_json::to_value(report)?;
    let agent = agent.map(|a| a.chars().take(200).collect::<String>());
    if let Some(token) = token {
        let found: Option<Found> = host.db.query_one_with_args(
            &format!(
                "SELECT {SCREEN_COLUMNS}, key_pending, \
                   GREATEST(0, (extract(epoch FROM identify_until - now()) * 1000)::bigint) \
                     AS identify_ms \
                 FROM studio_venue_screen WHERE contest_id = $1 AND token_hash = {}",
                hash_of(2)
            ),
            &[Value::from(contest_id), Value::from(token)],
        )?;
        if let Some(Found {
            mut screen,
            key_pending,
            identify_ms,
        }) = found
        {
            // Heard now; the key goes out once, so a screen that loses the
            // answer pairs again.
            host.db.execute_with_args(
                "UPDATE studio_venue_screen SET seen_at = now(), report = $2::jsonb, agent = $3, \
                   key_pending = NULL, key_pending_until = NULL \
                 WHERE id = $1",
                &[
                    Value::from(screen.id),
                    report.clone(),
                    agent.clone().map_or(Value::Null, Value::from),
                ],
            )?;
            screen.key_waiting = false;
            if screen.name.is_none() && screen.code.is_none() {
                let code = new_code(host)?;
                host.db.execute_with_args(
                    "UPDATE studio_venue_screen SET code = $2, \
                       code_expires_at = now() + make_interval(mins => $3::int) \
                     WHERE id = $1",
                    &[
                        Value::from(screen.id),
                        Value::from(code.clone()),
                        Value::from(CODE_MINUTES),
                    ],
                )?;
                screen.code = Some(code);
            }
            return Ok(Ok(Hello {
                token: token.to_string(),
                screen,
                key: key_pending,
                identify_ms: identify_ms.unwrap_or(0),
                contest_title,
            }));
        }
    }
    let paired: Option<Count> = host.db.query_one_with_args(
        "SELECT count(*) AS n FROM studio_venue_screen WHERE contest_id = $1 AND name IS NOT NULL",
        &[Value::from(contest_id)],
    )?;
    if paired.map_or(0, |c| c.n) >= SCREENS_MAX {
        return Ok(Err(HelloRefused::Full));
    }
    // Past the waiting cap, the waiting screen unheard longest makes way.
    host.db.execute_with_args(
        "DELETE FROM studio_venue_screen WHERE id IN ( \
           SELECT id FROM studio_venue_screen WHERE contest_id = $1 AND name IS NULL \
           ORDER BY seen_at DESC OFFSET ($2::bigint - 1))",
        &[Value::from(contest_id), Value::from(WAITING_MAX)],
    )?;
    #[derive(Deserialize)]
    struct Id {
        id: i64,
    }
    let id: Option<Id> = host
        .db
        .query_one("SELECT nextval(pg_get_serial_sequence('studio_venue_screen', 'id')) AS id")?;
    let id = id
        .ok_or_else(|| SdkError::Other("the database made no screen id".into()))?
        .id;
    let token = new_secret(host)?;
    let code = new_code(host)?;
    host.db.execute_with_args(
        &format!(
            "INSERT INTO studio_venue_screen \
               (id, contest_id, token_hash, code, code_expires_at, created_at, seen_at, report, agent) \
             VALUES ($1, $2, {}, $4, now() + make_interval(mins => $5::int), now(), now(), \
               $6::jsonb, $7)",
            hash_of(3)
        ),
        &[
            Value::from(id),
            Value::from(contest_id),
            Value::from(token.clone()),
            Value::from(code),
            Value::from(CODE_MINUTES),
            report,
            agent.map_or(Value::Null, Value::from),
        ],
    )?;
    let screen: Option<Screen> = host.db.query_one_with_args(
        &format!("SELECT {SCREEN_COLUMNS} FROM studio_venue_screen WHERE id = $1"),
        &[Value::from(id)],
    )?;
    let screen = screen.ok_or_else(|| SdkError::Other("the database lost a new screen".into()))?;
    Ok(Ok(Hello {
        token,
        screen,
        key: None,
        identify_ms: 0,
        contest_title,
    }))
}

fn new_code(host: &Host) -> Result<String, SdkError> {
    code_of(&new_secret(host)?)
        .ok_or_else(|| SdkError::Other("the database made a secret that is not hex".into()))
}

/// Pairs the waiting screen of `contest_id` that shows `code` (already
/// normalized), naming it, putting it in `group` and leaving it `key` to
/// pick up; None when no screen shows that code now.
pub fn pair(
    host: &Host,
    contest_id: i32,
    code: &str,
    name: &str,
    group: &str,
    key: &str,
    key_id: i32,
) -> Result<Option<i64>, SdkError> {
    #[derive(Deserialize)]
    struct Id {
        id: i64,
    }
    let txn = host.db.begin()?;
    let waiting: Option<Id> = txn.query_one_with_args(
        "SELECT id FROM studio_venue_screen \
         WHERE contest_id = $1 AND code = $2 AND name IS NULL AND code_expires_at > now() \
         ORDER BY created_at DESC LIMIT 1 FOR UPDATE",
        &[Value::from(contest_id), Value::from(code)],
    )?;
    let Some(Id { id }) = waiting else {
        txn.rollback()?;
        return Ok(None);
    };
    txn.execute_with_args(
        "UPDATE studio_venue_screen \
         SET name = $2, group_id = $3, code = NULL, code_expires_at = NULL, paired_at = now(), \
             key_id = $4, key_pending = $5, \
             key_pending_until = now() + make_interval(secs => $6::double precision), \
             identify_until = now() + make_interval(secs => $7::double precision) \
         WHERE id = $1",
        &[
            Value::from(id),
            Value::from(name),
            Value::from(group),
            Value::from(key_id),
            Value::from(key),
            Value::from(KEY_PICKUP_SECS),
            Value::from(IDENTIFY_SECS),
        ],
    )?;
    txn.commit()?;
    Ok(Some(id))
}

/// Renames a paired screen, moves it to `group`, and gives it its own
/// item or none; false when the contest has no such paired screen.
pub fn update(
    host: &Host,
    contest_id: i32,
    id: i64,
    name: &str,
    group: &str,
    item: Option<&Item>,
) -> Result<bool, SdkError> {
    let item = item.map(serde_json::to_value).transpose()?;
    let changed = host.db.execute_with_args(
        "UPDATE studio_venue_screen SET name = $3, group_id = $4, item = $5::jsonb \
         WHERE contest_id = $1 AND id = $2 AND name IS NOT NULL",
        &[
            Value::from(contest_id),
            Value::from(id),
            Value::from(name),
            Value::from(group),
            item.unwrap_or(Value::Null),
        ],
    )?;
    Ok(changed > 0)
}

/// Has a paired screen show its name large for [`IDENTIFY_SECS`]; false
/// when the contest has no such paired screen.
pub fn identify(host: &Host, contest_id: i32, id: i64) -> Result<bool, SdkError> {
    let changed = host.db.execute_with_args(
        "UPDATE studio_venue_screen \
         SET identify_until = now() + make_interval(secs => $3::double precision) \
         WHERE contest_id = $1 AND id = $2 AND name IS NOT NULL",
        &[
            Value::from(contest_id),
            Value::from(id),
            Value::from(IDENTIFY_SECS),
        ],
    )?;
    Ok(changed > 0)
}

/// Forgets a screen: its browser has to pair again. The key made for it,
/// for the Screens page to revoke; None when the contest has no such
/// screen.
pub fn forget(host: &Host, contest_id: i32, id: i64) -> Result<Option<Option<i32>>, SdkError> {
    #[derive(Deserialize)]
    struct Gone {
        key_id: Option<i32>,
    }
    let args = [Value::from(contest_id), Value::from(id)];
    let gone: Option<Gone> = host.db.query_one_with_args(
        "SELECT key_id FROM studio_venue_screen WHERE contest_id = $1 AND id = $2",
        &args,
    )?;
    host.db.execute_with_args(
        "DELETE FROM studio_venue_screen WHERE contest_id = $1 AND id = $2",
        &args,
    )?;
    Ok(gone.map(|g| g.key_id))
}

/// Forgets every screen waiting to be paired; how many there were.
pub fn clear_waiting(host: &Host, contest_id: i32) -> Result<u64, SdkError> {
    host.db.execute_with_args(
        "DELETE FROM studio_venue_screen WHERE contest_id = $1 AND name IS NULL",
        &[Value::from(contest_id)],
    )
}
