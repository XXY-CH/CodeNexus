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

CREATE TABLE IF NOT EXISTS public.codenexus_v2_contests (
    contest_id text PRIMARY KEY,
    organizer_id text NOT NULL,
    starts_at bigint NOT NULL CHECK (starts_at >= 0),
    ends_at bigint NOT NULL CHECK (ends_at > starts_at),
    freeze_at bigint CHECK (freeze_at >= starts_at AND freeze_at < ends_at),
    unfrozen boolean NOT NULL DEFAULT false
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_contest_problems (
    contest_id text NOT NULL REFERENCES public.codenexus_v2_contests (contest_id),
    problem_id text NOT NULL,
    revision text NOT NULL,
    PRIMARY KEY (contest_id, problem_id),
    UNIQUE (contest_id, problem_id, revision),
    FOREIGN KEY (problem_id, revision)
        REFERENCES public.codenexus_v2_problem_versions (problem_id, revision)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_contest_registrations (
    contest_id text NOT NULL REFERENCES public.codenexus_v2_contests (contest_id),
    learner_id text NOT NULL,
    PRIMARY KEY (contest_id, learner_id)
);

ALTER TABLE public.codenexus_v2_submissions
    ADD COLUMN IF NOT EXISTS contest_id text,
    ADD COLUMN IF NOT EXISTS contest_official boolean,
    ADD COLUMN IF NOT EXISTS contest_received_at_us bigint;

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT FROM pg_constraint
        WHERE conrelid = 'public.codenexus_v2_submissions'::regclass
            AND conname = 'codenexus_v2_submission_contest'
    ) THEN
        ALTER TABLE public.codenexus_v2_submissions
            ADD CONSTRAINT codenexus_v2_submission_contest
            FOREIGN KEY (contest_id, problem_id, revision)
            REFERENCES public.codenexus_v2_contest_problems (contest_id, problem_id, revision),
            ADD FOREIGN KEY (contest_id, learner_id)
            REFERENCES public.codenexus_v2_contest_registrations (contest_id, learner_id),
            ADD CHECK (
                (contest_id IS NULL AND contest_official IS NULL AND contest_received_at_us IS NULL)
                OR (contest_id IS NOT NULL AND class_id IS NULL
                    AND contest_official IS NOT NULL AND contest_received_at_us IS NOT NULL)
            );
    END IF;
END;
$$;

CREATE INDEX IF NOT EXISTS codenexus_v2_contest_standings
    ON public.codenexus_v2_submissions
        (contest_id, learner_id, problem_id, contest_received_at_us, id)
    WHERE contest_official;

-- Keep C++ tasks outside the table used by Python-only workers. Existing
-- submissions get the Python3 default, including inserts from older processes.
ALTER TABLE public.codenexus_v2_submissions
    ADD COLUMN IF NOT EXISTS language text NOT NULL DEFAULT 'python3'
        CHECK (language IN ('python3', 'cpp'));

CREATE TABLE IF NOT EXISTS public.codenexus_v2_cpp_tasks (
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

CREATE INDEX IF NOT EXISTS codenexus_v2_pending_cpp_tasks
    ON public.codenexus_v2_cpp_tasks (queued_at, submission_id)
    WHERE result IS NULL;

CREATE OR REPLACE VIEW public.codenexus_v2_all_tasks AS
    SELECT submission_id, queued_at, attempt, lease_until, result
    FROM public.codenexus_v2_tasks
    UNION ALL
    SELECT submission_id, queued_at, attempt, lease_until, result
    FROM public.codenexus_v2_cpp_tasks;

-- Seek directly to a learner's newest submissions, including stable ties.
CREATE INDEX IF NOT EXISTS codenexus_v2_owner_history
    ON public.codenexus_v2_submissions (learner_id, received_at DESC, id COLLATE "C" DESC);

-- Only explicit catalog publication exposes a problem to public practice.
CREATE TABLE IF NOT EXISTS public.codenexus_v2_public_catalog (
    problem_id text PRIMARY KEY,
    revision text NOT NULL,
    title text NOT NULL,
    statement text NOT NULL,
    difficulty text NOT NULL CHECK (difficulty IN ('unrated','introductory','basic','intermediate','advanced','challenge','elite','extreme')),
    tags text[] NOT NULL,
    samples jsonb NOT NULL CHECK (jsonb_typeof(samples)='array'),
    FOREIGN KEY (problem_id, revision) REFERENCES public.codenexus_v2_problem_versions (problem_id, revision)
);
