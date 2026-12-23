CREATE TABLE IF NOT EXISTS public.codenexus_v2_problem_versions (
    problem_id text NOT NULL,
    revision text NOT NULL,
    cases jsonb NOT NULL CHECK (jsonb_typeof(cases) = 'array'),
    PRIMARY KEY (problem_id, revision)
);

ALTER TABLE public.codenexus_v2_problem_versions
    ADD COLUMN IF NOT EXISTS time_limit_ms integer NOT NULL DEFAULT 2000 CHECK (time_limit_ms BETWEEN 50 AND 10000),
    ADD COLUMN IF NOT EXISTS memory_limit_mib integer NOT NULL DEFAULT 128 CHECK (memory_limit_mib BETWEEN 16 AND 512);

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
    ADD COLUMN IF NOT EXISTS assignment_id text,
    ADD COLUMN IF NOT EXISTS assignment_request_key text;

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

CREATE UNIQUE INDEX IF NOT EXISTS codenexus_v2_assignment_request
    ON public.codenexus_v2_submissions (class_id, assignment_id, learner_id, assignment_request_key)
    WHERE assignment_request_key IS NOT NULL;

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
    ADD COLUMN IF NOT EXISTS contest_received_at_us bigint,
    ADD COLUMN IF NOT EXISTS contest_request_key text CHECK (
        contest_request_key IS NULL OR contest_id IS NOT NULL
    );

CREATE UNIQUE INDEX IF NOT EXISTS codenexus_v2_contest_request_key
    ON public.codenexus_v2_submissions (contest_id, learner_id, contest_request_key)
    WHERE contest_request_key IS NOT NULL;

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
        CHECK (language IN ('python3', 'cpp', 'java', 'rust', 'go'));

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

ALTER TABLE public.codenexus_v2_problem_versions
    ADD COLUMN IF NOT EXISTS subtasks jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(subtasks)='array');

-- Null means traditional verdict scoring. Older workers and existing receipts
-- therefore keep their original interpretation without a table rewrite.
ALTER TABLE public.codenexus_v2_tasks ADD COLUMN IF NOT EXISTS partial_score smallint
    CHECK (partial_score IS NULL OR (partial_score BETWEEN 1 AND 9999 AND result IS NOT NULL AND result NOT IN ('"accepted"','"system_error"','"compilation_error"')));
ALTER TABLE public.codenexus_v2_cpp_tasks ADD COLUMN IF NOT EXISTS partial_score smallint
    CHECK (partial_score IS NULL OR (partial_score BETWEEN 1 AND 9999 AND result IS NOT NULL AND result NOT IN ('"accepted"','"system_error"','"compilation_error"')));

CREATE OR REPLACE VIEW public.codenexus_v2_all_tasks AS
    SELECT submission_id, queued_at, attempt, lease_until, result,
        CASE WHEN result IS NULL OR result='"system_error"' THEN NULL
             WHEN result='"accepted"' THEN 10000 ELSE coalesce(partial_score,0) END AS score_basis_points
    FROM (
        SELECT submission_id, queued_at, attempt, lease_until, result, partial_score FROM public.codenexus_v2_tasks
        UNION ALL
        SELECT submission_id, queued_at, attempt, lease_until, result, partial_score FROM public.codenexus_v2_cpp_tasks
    ) tasks;

-- Seek directly to a learner's newest submissions, including stable ties.
CREATE INDEX IF NOT EXISTS codenexus_v2_owner_history
    ON public.codenexus_v2_submissions (learner_id, received_at DESC, id COLLATE "C" DESC);

CREATE INDEX IF NOT EXISTS codenexus_v2_owner_practice_progress
    ON public.codenexus_v2_submissions (learner_id, problem_id) INCLUDE (id)
    WHERE class_id IS NULL AND contest_id IS NULL;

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

-- A sample trial only stores its owner-visible, bounded result. Trials never enter
-- the official submission queues, scores, or standings.
CREATE TABLE IF NOT EXISTS public.codenexus_v2_sample_results (
    job_id text PRIMARY KEY,
    owner_id text NOT NULL,
    feedback bytea NOT NULL
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_compile_diagnostics (
    submission_id text NOT NULL REFERENCES public.codenexus_v2_submissions(id),
    attempt bigint NOT NULL,
    message bytea NOT NULL CHECK(octet_length(message) <= 4096),
    truncated boolean NOT NULL,
    PRIMARY KEY (submission_id,attempt)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_judge_details (
    submission_id text NOT NULL REFERENCES public.codenexus_v2_submissions(id),
    attempt bigint NOT NULL CHECK (attempt > 0),
    details jsonb NOT NULL CHECK (jsonb_typeof(details) = 'object'),
    PRIMARY KEY (submission_id,attempt)
);

-- Covering partial indexes for worker lease claiming (skip leased tasks without heap fetches)
-- and partial indexes for accepted tasks (index-only lookups in practice progress and rankings).
CREATE INDEX IF NOT EXISTS codenexus_v2_pending_tasks_lease
    ON public.codenexus_v2_tasks (queued_at, submission_id) INCLUDE (lease_until)
    WHERE result IS NULL;

CREATE INDEX IF NOT EXISTS codenexus_v2_pending_cpp_tasks_lease
    ON public.codenexus_v2_cpp_tasks (queued_at, submission_id) INCLUDE (lease_until)
    WHERE result IS NULL;

CREATE INDEX IF NOT EXISTS codenexus_v2_tasks_accepted
    ON public.codenexus_v2_tasks (submission_id)
    WHERE result = '"accepted"'::jsonb;

CREATE INDEX IF NOT EXISTS codenexus_v2_cpp_tasks_accepted
    ON public.codenexus_v2_cpp_tasks (submission_id)
    WHERE result = '"accepted"'::jsonb;

-- Covering assignment submission index for ordered learner history and grade aggregation.
CREATE INDEX IF NOT EXISTS codenexus_v2_assignment_submissions_history
    ON public.codenexus_v2_submissions
        (class_id, assignment_id, learner_id, received_at DESC, id COLLATE "C" DESC)
    INCLUDE (language)
    WHERE class_id IS NOT NULL;

-- Covering public-practice progress index with language for task-table pruning.
CREATE INDEX IF NOT EXISTS codenexus_v2_owner_practice_progress_lang
    ON public.codenexus_v2_submissions (learner_id, problem_id) INCLUDE (id, language)
    WHERE class_id IS NULL AND contest_id IS NULL;

-- Reverse lookup indexes for student registration collision checks and organizer/entrant queries.
CREATE INDEX IF NOT EXISTS codenexus_v2_contest_registrations_learner
    ON public.codenexus_v2_contest_registrations (learner_id, contest_id);

CREATE INDEX IF NOT EXISTS codenexus_v2_contests_organizer
    ON public.codenexus_v2_contests (organizer_id, contest_id);

-- GIN membership indexes for assignment roster checks.
CREATE INDEX IF NOT EXISTS codenexus_v2_assignments_students_gin
    ON public.codenexus_v2_assignments USING gin (students);

CREATE INDEX IF NOT EXISTS codenexus_v2_assignments_teachers_gin
    ON public.codenexus_v2_assignments USING gin (teachers);

-- Public catalog pagination (COLLATE "C"), difficulty filter, and tag GIN search.
CREATE INDEX IF NOT EXISTS codenexus_v2_public_catalog_id_c
    ON public.codenexus_v2_public_catalog (problem_id COLLATE "C");

CREATE INDEX IF NOT EXISTS codenexus_v2_public_catalog_difficulty
    ON public.codenexus_v2_public_catalog (difficulty, problem_id COLLATE "C");

CREATE INDEX IF NOT EXISTS codenexus_v2_public_catalog_tags
    ON public.codenexus_v2_public_catalog USING gin (tags);

-- Supports 1-hour operational health & Prometheus metrics rollups without full table scans.
CREATE INDEX IF NOT EXISTS codenexus_v2_submissions_received_at_idx
    ON public.codenexus_v2_submissions (received_at DESC);
