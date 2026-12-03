CREATE TABLE IF NOT EXISTS public.codenexus_v2_problem_versions (
    problem_id text NOT NULL,
    revision text NOT NULL,
    cases jsonb NOT NULL CHECK (jsonb_typeof(cases) = 'array'),
    PRIMARY KEY (problem_id, revision)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_submissions (
    id text PRIMARY KEY,
    learner_id text NOT NULL,
    problem_id text NOT NULL,
    revision text NOT NULL,
    received_at bigint NOT NULL,
    source bytea NOT NULL,
    FOREIGN KEY (problem_id, revision)
        REFERENCES public.codenexus_v2_problem_versions (problem_id, revision)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_tasks (
    submission_id text PRIMARY KEY REFERENCES public.codenexus_v2_submissions (id),
    queued_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    attempt bigint NOT NULL DEFAULT 0 CHECK (attempt >= 0),
    lease_until timestamptz,
    result jsonb,
    CHECK (
        (attempt = 0 AND lease_until IS NULL AND result IS NULL)
        OR (attempt > 0 AND ((lease_until IS NULL) <> (result IS NULL)))
    )
);

CREATE INDEX IF NOT EXISTS codenexus_v2_pending_tasks
    ON public.codenexus_v2_tasks (queued_at, submission_id)
    WHERE result IS NULL;
