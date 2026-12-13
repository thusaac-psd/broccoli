//! Schema bootstrap run by `init` on every replica, so the plugin needs no
//! separate migration step.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;

const STATEMENTS: &[&str] = &[
    // Each contest's show (`show::Show`): one row, written by every move.
    r#"
    CREATE TABLE IF NOT EXISTS broadcast_show (
        contest_id  INTEGER PRIMARY KEY,
        version     BIGINT      NOT NULL,
        program     JSONB       NOT NULL,
        preview     JSONB       NOT NULL,
        previous    JSONB,
        held        BOOLEAN     NOT NULL,
        changed_at  TIMESTAMPTZ NOT NULL,
        changed_by  TEXT        NOT NULL
    )
    "#,
    // Every move, so the log answers what was on air when, and who put it
    // there. `shot` is what went on air (take, undo) or into preview.
    r#"
    CREATE TABLE IF NOT EXISTS broadcast_show_log (
        id          BIGSERIAL PRIMARY KEY,
        contest_id  INTEGER     NOT NULL,
        version     BIGINT      NOT NULL,
        action      TEXT        NOT NULL,
        shot        JSONB,
        held        BOOLEAN     NOT NULL,
        at          TIMESTAMPTZ NOT NULL,
        by_user     INTEGER,
        by_name     TEXT        NOT NULL
    )
    "#,
    r#"
    CREATE INDEX IF NOT EXISTS broadcast_show_log_contest
        ON broadcast_show_log (contest_id, id DESC)
    "#,
];

pub fn create_tables(host: &Host) -> Result<(), SdkError> {
    host.db.ensure_schema("broadcast", STATEMENTS)
}
