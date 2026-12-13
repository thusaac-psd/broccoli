-- The Dolos tables as the release with reference solutions (v0.3.0-rc.13 to
-- rc.16) created them: what a plugin upgrade finds on a database that ran it.
CREATE TABLE IF NOT EXISTS dolos_run (
        id            BIGSERIAL PRIMARY KEY,
        contest_id    INTEGER NOT NULL,
        problem_id    INTEGER NOT NULL,
        status        TEXT    NOT NULL DEFAULT 'queued',
        trigger       TEXT    NOT NULL DEFAULT 'manual',
        requested_by  INTEGER,
        submissions   INTEGER NOT NULL DEFAULT 0,
        pairs         INTEGER NOT NULL DEFAULT 0,
        error         TEXT,
        created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        started_at    TIMESTAMPTZ,
        finished_at   TIMESTAMPTZ
    );

CREATE INDEX IF NOT EXISTS dolos_run_contest_idx ON dolos_run (contest_id, problem_id, id DESC);

CREATE INDEX IF NOT EXISTS dolos_run_status_idx ON dolos_run (status, id);

CREATE UNIQUE INDEX IF NOT EXISTS dolos_run_one_active_idx ON dolos_run (contest_id, problem_id) WHERE status IN ('queued', 'running');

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
    );

CREATE INDEX IF NOT EXISTS dolos_pair_run_idx ON dolos_pair (run_id, similarity DESC);

CREATE INDEX IF NOT EXISTS dolos_pair_users_idx ON dolos_pair (contest_id, left_user, right_user);

CREATE TABLE IF NOT EXISTS dolos_review (
        contest_id   INTEGER NOT NULL,
        problem_id   INTEGER NOT NULL,
        left_user    INTEGER NOT NULL,
        right_user   INTEGER NOT NULL,
        status       TEXT    NOT NULL,
        note         TEXT    NOT NULL DEFAULT '',
        reviewed_by  INTEGER,
        reviewed_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        PRIMARY KEY (contest_id, problem_id, left_user, right_user)
    );

CREATE TABLE IF NOT EXISTS dolos_reference (
        id          BIGSERIAL PRIMARY KEY,
        contest_id  INTEGER NOT NULL,
        problem_id  INTEGER NOT NULL,
        language    TEXT    NOT NULL,
        label       TEXT    NOT NULL,
        source      TEXT    NOT NULL,
        added_by    INTEGER,
        added_at    TIMESTAMPTZ NOT NULL DEFAULT NOW()
    );

CREATE INDEX IF NOT EXISTS dolos_reference_problem_idx ON dolos_reference (contest_id, problem_id, id);

CREATE TABLE IF NOT EXISTS dolos_reference_match (
        id               BIGSERIAL PRIMARY KEY,
        run_id           BIGINT  NOT NULL REFERENCES dolos_run (id) ON DELETE CASCADE,
        contest_id       INTEGER NOT NULL,
        problem_id       INTEGER NOT NULL,
        grammar          TEXT    NOT NULL,
        submission_id    INTEGER NOT NULL,
        user_id          INTEGER NOT NULL,
        reference_id     BIGINT  NOT NULL,
        reference_label  TEXT    NOT NULL,
        reference_language TEXT  NOT NULL,
        reference_source TEXT    NOT NULL,
        similarity       DOUBLE PRECISION NOT NULL,
        longest          INTEGER NOT NULL,
        overlap          INTEGER NOT NULL,
        submission_total INTEGER NOT NULL,
        reference_total  INTEGER NOT NULL,
        fragments        JSONB   NOT NULL DEFAULT '[]'::jsonb
    );

CREATE INDEX IF NOT EXISTS dolos_reference_match_run_idx ON dolos_reference_match (run_id, similarity DESC);

CREATE INDEX IF NOT EXISTS dolos_reference_match_user_idx ON dolos_reference_match (contest_id, user_id);

CREATE TABLE IF NOT EXISTS dolos_reference_review (
        contest_id   INTEGER NOT NULL,
        problem_id   INTEGER NOT NULL,
        user_id      INTEGER NOT NULL,
        status       TEXT    NOT NULL,
        note         TEXT    NOT NULL DEFAULT '',
        reviewed_by  INTEGER,
        reviewed_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        PRIMARY KEY (contest_id, problem_id, user_id)
    );

CREATE TABLE IF NOT EXISTS dolos_auto (
        contest_id  INTEGER PRIMARY KEY,
        queued_at   TIMESTAMPTZ NOT NULL DEFAULT NOW()
    );

