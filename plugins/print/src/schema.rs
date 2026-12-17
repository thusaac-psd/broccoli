//! Schema bootstrap run by `init` on every replica, so the plugin needs no
//! separate migration step.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;

const STATEMENTS: &[&str] = &[
    r#"
    CREATE TABLE IF NOT EXISTS print_job (
        id              BIGSERIAL PRIMARY KEY,
        contest_id      INTEGER,
        user_id         INTEGER NOT NULL,
        username        TEXT    NOT NULL,
        display_name    TEXT,
        problem_label   TEXT,
        submission_id   INTEGER,
        language        TEXT    NOT NULL DEFAULT 'text',
        filename        TEXT    NOT NULL,
        source          TEXT    NOT NULL,
        pages_est       INTEGER,
        target_printer  TEXT,
        status          TEXT    NOT NULL DEFAULT 'pending',
        claimed_by      TEXT,
        claimed_printer TEXT,
        pages           INTEGER,
        error           TEXT,
        created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        claimed_at      TIMESTAMPTZ,
        printed_at      TIMESTAMPTZ
    )
    "#,
    "CREATE INDEX IF NOT EXISTS print_job_claimable_idx ON print_job (status, contest_id, created_at)",
    "CREATE INDEX IF NOT EXISTS print_job_user_idx ON print_job (user_id, created_at)",
    // Whether the job holds one of its author's prints (`print_quota`), so a
    // job that fails or is canceled gives exactly that one back.
    "ALTER TABLE print_job ADD COLUMN IF NOT EXISTS quota_counted BOOLEAN NOT NULL DEFAULT false",
    r#"
    CREATE TABLE IF NOT EXISTS print_quota (
        contest_id  INTEGER NOT NULL,
        user_id     INTEGER NOT NULL,
        jobs        INTEGER NOT NULL,
        PRIMARY KEY (contest_id, user_id)
    )
    "#,
    r#"
    CREATE TABLE IF NOT EXISTS print_station (
        name        TEXT PRIMARY KEY,
        printers    JSONB NOT NULL DEFAULT '[]'::jsonb,
        version     TEXT,
        queue_seen  INTEGER,
        last_seen   TIMESTAMPTZ NOT NULL DEFAULT NOW()
    )
    "#,
    // A station lists its printers with their health, `{name, state}`; a row a
    // station wrote as bare names reads as printers of unknown state until
    // its next check-in rewrites it.
    r#"
    UPDATE print_station SET printers = (
        SELECT COALESCE(jsonb_agg(jsonb_build_object('name', e, 'state', 'unknown')), '[]'::jsonb)
        FROM jsonb_array_elements_text(printers) e
    )
    WHERE jsonb_typeof(printers -> 0) = 'string'
    "#,
];

pub fn create_tables(host: &Host) -> Result<(), SdkError> {
    host.db.ensure_schema("print", STATEMENTS)
}
