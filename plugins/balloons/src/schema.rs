//! Schema bootstrap run by `init` on every replica, so the plugin needs no
//! separate migration step.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;

const STATEMENTS: &[&str] = &[
    // What has happened to a balloon a contestant earned. A balloon with no
    // row is waiting: which balloons are earned is read from the contest's
    // accepted submissions every time (`board::SOLVES`), so a rejudge moves
    // the queue without anything here having to follow it. `room` and `seat`
    // are where it was delivered, for a team since removed from the contest.
    r#"
    CREATE TABLE IF NOT EXISTS balloon (
        contest_id    INTEGER NOT NULL,
        user_id       INTEGER NOT NULL,
        problem_id    INTEGER NOT NULL,
        state         TEXT    NOT NULL CHECK (state IN ('claimed', 'delivered')),
        runner_id     INTEGER NOT NULL,
        runner_name   TEXT    NOT NULL,
        claimed_at    TIMESTAMPTZ NOT NULL,
        delivered_at  TIMESTAMPTZ,
        room          TEXT,
        seat          TEXT,
        PRIMARY KEY (contest_id, user_id, problem_id)
    )
    "#,
    // A table made without the seat gains it: `CREATE TABLE IF NOT EXISTS`
    // leaves an existing table as it is.
    "ALTER TABLE balloon ADD COLUMN IF NOT EXISTS room TEXT, \
       ADD COLUMN IF NOT EXISTS seat TEXT",
    // The balloon color of each problem of a contest.
    r#"
    CREATE TABLE IF NOT EXISTS balloon_color (
        contest_id  INTEGER NOT NULL,
        problem_id  INTEGER NOT NULL,
        color       TEXT    NOT NULL,
        color_name  TEXT    NOT NULL DEFAULT '',
        PRIMARY KEY (contest_id, problem_id)
    )
    "#,
    // Where a contest's hold opened (`board::record_hold`).
    r#"
    CREATE TABLE IF NOT EXISTS balloon_hold (
        contest_id  INTEGER PRIMARY KEY,
        start_ms    BIGINT NOT NULL,
        opened_ms   BIGINT NOT NULL
    )
    "#,
];

pub fn create_tables(host: &Host) -> Result<(), SdkError> {
    host.db.ensure_schema("balloons", STATEMENTS)
}
