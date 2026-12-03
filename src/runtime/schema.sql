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

CREATE TABLE IF NOT EXISTS public.codenexus_v2_assignments (
    class_id text NOT NULL,
    assignment_id text NOT NULL,
    problem_id text NOT NULL,
    revision text NOT NULL,
    deadline bigint NOT NULL,
    students text[] NOT NULL,
    teachers text[] NOT NULL,
    PRIMARY KEY (class_id, assignment_id),
    UNIQUE (class_id, assignment_id, problem_id, revision),
    FOREIGN KEY (problem_id, revision)
        REFERENCES public.codenexus_v2_problem_versions (problem_id, revision)
);

ALTER TABLE public.codenexus_v2_submissions
    ADD COLUMN IF NOT EXISTS class_id text,
    ADD COLUMN IF NOT EXISTS assignment_id text;

-- The original public rows have NULL scope in both columns.
DO $$
BEGIN
    IF NOT EXISTS (
        SELECT FROM pg_constraint
        WHERE conrelid = 'public.codenexus_v2_submissions'::regclass
            AND conname = 'codenexus_v2_submission_assignment'
    ) THEN
        ALTER TABLE public.codenexus_v2_submissions
            ADD CONSTRAINT codenexus_v2_submission_assignment
            FOREIGN KEY (class_id, assignment_id, problem_id, revision)
            REFERENCES public.codenexus_v2_assignments
                (class_id, assignment_id, problem_id, revision),
            ADD CHECK ((class_id IS NULL) = (assignment_id IS NULL));
    END IF;
END;
$$;

CREATE INDEX IF NOT EXISTS codenexus_v2_assignment_submissions
    ON public.codenexus_v2_submissions (class_id, assignment_id, learner_id)
    WHERE class_id IS NOT NULL;
