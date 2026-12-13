//! Schema bootstrap run by `init` on every replica, so the plugin needs no
//! separate migration step.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;

const STATEMENTS: &[&str] = &[
    // One check of one contest problem. Only the newest finished run of a
    // problem is shown; older ones are deleted when a newer one finishes.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_run (
        id            BIGSERIAL PRIMARY KEY,
        contest_id    INTEGER NOT NULL,
        problem_id    INTEGER NOT NULL,
        status        TEXT    NOT NULL DEFAULT 'queued',
        trigger       TEXT    NOT NULL DEFAULT 'manual',
        requested_by  INTEGER,
        submissions   INTEGER NOT NULL DEFAULT 0,
        pairs         INTEGER NOT NULL DEFAULT 0,
        recheck       BOOLEAN NOT NULL DEFAULT false,
        error         TEXT,
        created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        started_at    TIMESTAMPTZ,
        finished_at   TIMESTAMPTZ
    )
    "#,
    "CREATE INDEX IF NOT EXISTS dolos_run_contest_idx ON dolos_run (contest_id, problem_id, id DESC)",
    "CREATE INDEX IF NOT EXISTS dolos_run_status_idx ON dolos_run (status, id)",
    // At most one check of a problem waits or runs at a time, however many
    // replicas or clicks queue one.
    "CREATE UNIQUE INDEX IF NOT EXISTS dolos_run_one_active_idx ON dolos_run (contest_id, problem_id) \
     WHERE status IN ('queued', 'running')",
    // One reported pair. `left_user < right_user`, so a pair of contestants
    // keys its review the same way in every run.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_pair (
        id               BIGSERIAL PRIMARY KEY,
        run_id           BIGINT  NOT NULL REFERENCES dolos_run (id) ON DELETE CASCADE,
        contest_id       INTEGER NOT NULL,
        problem_id       INTEGER NOT NULL,
        grammar          TEXT    NOT NULL,
        left_submission  INTEGER NOT NULL,
        right_submission INTEGER NOT NULL,
        left_user        INTEGER NOT NULL,
        right_user       INTEGER NOT NULL,
        similarity       DOUBLE PRECISION NOT NULL,
        longest          INTEGER NOT NULL,
        overlap          INTEGER NOT NULL,
        left_total       INTEGER NOT NULL,
        right_total      INTEGER NOT NULL,
        fragments        JSONB   NOT NULL DEFAULT '[]'::jsonb
    )
    "#,
    "CREATE INDEX IF NOT EXISTS dolos_pair_run_idx ON dolos_pair (run_id, similarity DESC)",
    "CREATE INDEX IF NOT EXISTS dolos_pair_users_idx ON dolos_pair (contest_id, left_user, right_user)",
    // A reviewer's decision on a pair of contestants for a problem. It
    // outlives runs, so a re-check keeps what was decided.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_review (
        contest_id   INTEGER NOT NULL,
        problem_id   INTEGER NOT NULL,
        left_user    INTEGER NOT NULL,
        right_user   INTEGER NOT NULL,
        left_submission INTEGER NOT NULL,
        right_submission INTEGER NOT NULL,
        status       TEXT    NOT NULL,
        note         TEXT    NOT NULL DEFAULT '',
        reviewed_by  INTEGER,
        reviewed_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        PRIMARY KEY (contest_id, problem_id, left_user, right_user)
    )
    "#,
    // A reference solution to a contest problem, such as one an AI model
    // wrote before the contest. Every check of the problem compares each
    // contestant with its references.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_reference (
        id          BIGSERIAL PRIMARY KEY,
        contest_id  INTEGER NOT NULL,
        problem_id  INTEGER NOT NULL,
        language    TEXT    NOT NULL,
        label       TEXT    NOT NULL,
        source      TEXT    NOT NULL,
        revision    INTEGER NOT NULL DEFAULT 1,
        added_by    INTEGER,
        added_at    TIMESTAMPTZ NOT NULL DEFAULT NOW()
    )
    "#,
    "CREATE INDEX IF NOT EXISTS dolos_reference_problem_idx ON dolos_reference (contest_id, problem_id, id)",
    // Publish contestant pairs before the separate reference pass. Each
    // batch advances its cursor in the same transaction as the matches.
    "CREATE TABLE IF NOT EXISTS dolos_reference_job (
         run_id BIGINT PRIMARY KEY REFERENCES dolos_run(id) ON DELETE CASCADE,
         last_id INTEGER NOT NULL,
         processed INTEGER NOT NULL DEFAULT 0,
         attempt INTEGER NOT NULL DEFAULT 0,
         ignored JSONB NOT NULL,
         min_distinct INTEGER NOT NULL,
         min_similarity DOUBLE PRECISION NOT NULL,
         status TEXT NOT NULL DEFAULT 'queued',
         started_at TIMESTAMPTZ,
         error TEXT
    )",
    // One snapshot per reference per check, even when many versions match it.
    "CREATE TABLE IF NOT EXISTS dolos_run_reference (
         run_id BIGINT NOT NULL REFERENCES dolos_run(id) ON DELETE CASCADE,
         reference_id BIGINT NOT NULL,
         revision INTEGER NOT NULL,
         label TEXT NOT NULL,
         language TEXT NOT NULL,
         source TEXT NOT NULL,
         PRIMARY KEY (run_id, reference_id)
    )",
    r#"
    CREATE TABLE IF NOT EXISTS dolos_reference_match (
        id               BIGSERIAL PRIMARY KEY,
        run_id           BIGINT  NOT NULL REFERENCES dolos_run (id) ON DELETE CASCADE,
        contest_id       INTEGER NOT NULL,
        problem_id       INTEGER NOT NULL,
        grammar          TEXT    NOT NULL,
        submission_id    INTEGER NOT NULL,
        user_id          INTEGER NOT NULL,
        reference_id     BIGINT  NOT NULL,
        submission_share DOUBLE PRECISION NOT NULL,
        reference_share DOUBLE PRECISION NOT NULL,
        UNIQUE (run_id, submission_id),
        similarity       DOUBLE PRECISION NOT NULL,
        longest          INTEGER NOT NULL,
        overlap          INTEGER NOT NULL,
        submission_total INTEGER NOT NULL,
        reference_total  INTEGER NOT NULL,
        fragments        JSONB   NOT NULL DEFAULT '[]'::jsonb
    )
    "#,
    "CREATE INDEX IF NOT EXISTS dolos_reference_match_run_idx ON dolos_reference_match (run_id, similarity DESC)",
    "CREATE INDEX IF NOT EXISTS dolos_reference_match_user_idx ON dolos_reference_match (contest_id, user_id)",
    // Publish a complete pass only. An edit invalidates the old snapshot.
    // Deletion leaves its snapshot available until the next check.
    "CREATE OR REPLACE VIEW dolos_published_match AS
       SELECT m.*,r.label AS reference_label,r.language AS reference_language,
              r.source AS reference_source,r.revision
       FROM dolos_reference_match m
       JOIN dolos_reference_job j ON j.run_id=m.run_id AND j.status='done'
       JOIN dolos_run_reference r ON r.run_id=m.run_id AND r.reference_id=m.reference_id
       LEFT JOIN dolos_reference live ON live.id=r.reference_id
       WHERE live.id IS NULL OR live.revision=r.revision",
    // A reference review applies to the exact evidence seen by staff.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_reference_review (
        contest_id   INTEGER NOT NULL,
        problem_id   INTEGER NOT NULL,
        user_id      INTEGER NOT NULL,
        submission_id INTEGER NOT NULL,
        reference_id BIGINT NOT NULL,
        revision INTEGER NOT NULL,
        status       TEXT    NOT NULL,
        note         TEXT    NOT NULL DEFAULT '',
        reviewed_by  INTEGER,
        reviewed_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        PRIMARY KEY (contest_id, problem_id, submission_id, reference_id, revision)
    )
    "#,
    r#"
    CREATE TABLE IF NOT EXISTS dolos_common (
        id BIGSERIAL PRIMARY KEY,
        run_id BIGINT NOT NULL REFERENCES dolos_run(id) ON DELETE CASCADE,
        submission_id INTEGER NOT NULL,
        first_line INTEGER NOT NULL,
        last_line INTEGER NOT NULL,
        holders INTEGER NOT NULL,
        shared_by JSONB NOT NULL,
        length INTEGER NOT NULL
    )
    "#,
    "CREATE INDEX IF NOT EXISTS dolos_common_run ON dolos_common(run_id)",
    // A short-lived snapshot survives a re-check while the reviewer downloads it.
    "CREATE TABLE IF NOT EXISTS dolos_export_page (
        export_id TEXT NOT NULL,
        page INTEGER NOT NULL,
        contest_id INTEGER NOT NULL,
        owner_id INTEGER NOT NULL,
        expires_at TIMESTAMPTZ NOT NULL DEFAULT NOW() + INTERVAL '15 minutes',
        data JSONB NOT NULL,
        PRIMARY KEY (export_id, page)
    )",
    "CREATE INDEX IF NOT EXISTS dolos_export_expiry ON dolos_export_page (expires_at)",
    // Contests whose automatic after-contest check was queued.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_auto (
        contest_id  INTEGER PRIMARY KEY,
        queued_at   TIMESTAMPTZ NOT NULL DEFAULT NOW()
    )
    "#,
];

pub fn create_tables(host: &Host) -> Result<(), SdkError> {
    host.db.ensure_schema("dolos", STATEMENTS)
}
