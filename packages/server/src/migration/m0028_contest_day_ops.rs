use sea_orm_migration::prelude::*;

/// What the contest-day operations view reads and controls.
///
/// `judging_hold`: judging an administrator holds, for every problem (a row
/// with no `problem_id`) or for one problem. A held unit stays `Queued` and
/// the claim takes it once the hold is released
/// (`services::judging_holds`). At most one hold per scope.
///
/// `worker_sighting`: each worker the servers saw live recently, with when
/// they last saw it, so a worker that stops heartbeating shows as offline
/// instead of vanishing from the list (`services::worker_sightings`).
///
/// `client_issue`: what signed-in users' browsers ran into (a page crash, a
/// request the server failed or never answered, a lost connection, an
/// outdated copy of the app) and the problems they reported themselves,
/// grouped per user and fingerprint while it repeats
/// (`services::client_issues`), so operators see who is affected without
/// walking to the room.
///
/// The `finalized_at` and `created_at` indexes serve the view's windowed
/// reads of recent judging (`services::ops_pulse`).
///
/// Additive (release/docs/upgrade.md): servers of the previous release never
/// read the new tables, and the indexes change no query they run.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0028_contest_day_ops"
    }
}

const UP: &str = r#"
CREATE TABLE public.judging_hold (
    id integer GENERATED ALWAYS AS IDENTITY,
    problem_id integer,
    reason text NOT NULL,
    held_by integer,
    held_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT judging_hold_pkey PRIMARY KEY (id),
    CONSTRAINT judging_hold_scope_key UNIQUE NULLS NOT DISTINCT (problem_id),
    CONSTRAINT judging_hold_problem_fkey FOREIGN KEY (problem_id)
        REFERENCES public.problem (id) ON DELETE CASCADE,
    CONSTRAINT judging_hold_held_by_fkey FOREIGN KEY (held_by)
        REFERENCES public."user" (id) ON DELETE SET NULL
);
CREATE TABLE public.worker_sighting (
    worker_id character varying NOT NULL,
    hostname character varying,
    ip_addresses jsonb NOT NULL DEFAULT '[]'::jsonb,
    first_seen_at timestamp with time zone NOT NULL DEFAULT now(),
    last_seen_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT worker_sighting_pkey PRIMARY KEY (worker_id)
);
CREATE TABLE public.client_issue (
    id bigint GENERATED ALWAYS AS IDENTITY,
    user_id integer NOT NULL,
    contest_id integer,
    kind character varying NOT NULL,
    fingerprint character varying NOT NULL,
    summary text NOT NULL,
    detail jsonb NOT NULL DEFAULT '{}'::jsonb,
    occurrences integer NOT NULL DEFAULT 1,
    client_addr character varying,
    first_at timestamp with time zone NOT NULL DEFAULT now(),
    last_at timestamp with time zone NOT NULL DEFAULT now(),
    resolved_at timestamp with time zone,
    resolved_by integer,
    CONSTRAINT client_issue_pkey PRIMARY KEY (id),
    CONSTRAINT client_issue_user_fkey FOREIGN KEY (user_id)
        REFERENCES public."user" (id) ON DELETE CASCADE,
    CONSTRAINT client_issue_contest_fkey FOREIGN KEY (contest_id)
        REFERENCES public.contest (id) ON DELETE SET NULL,
    CONSTRAINT client_issue_resolved_by_fkey FOREIGN KEY (resolved_by)
        REFERENCES public."user" (id) ON DELETE SET NULL
);
CREATE INDEX idx_client_issue_last ON public.client_issue (last_at);
CREATE INDEX idx_client_issue_group ON public.client_issue (user_id, kind, fingerprint, last_at);
CREATE INDEX idx_client_issue_user_first ON public.client_issue (user_id, first_at);
CREATE INDEX idx_submission_judgement_finalized ON public.submission_judgement (finalized_at)
    WHERE finalized_at IS NOT NULL;
CREATE INDEX idx_submission_created ON public.submission (created_at);
"#;

const DOWN: &str = r#"
DROP INDEX public.idx_submission_created;
DROP INDEX public.idx_submission_judgement_finalized;
DROP TABLE public.client_issue;
DROP TABLE public.worker_sighting;
DROP TABLE public.judging_hold;
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(UP).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(DOWN).await?;
        Ok(())
    }
}
