-- A site-wide operations grant is provisioned explicitly for a teacher account.
CREATE TABLE IF NOT EXISTS public.codenexus_v2_site_operators (
    teacher_id text PRIMARY KEY REFERENCES public.codenexus_v2_accounts(id)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_rejudges (
    submission_id text NOT NULL REFERENCES public.codenexus_v2_submissions(id),
    operator_id text NOT NULL REFERENCES public.codenexus_v2_accounts(id),
    request_key text NOT NULL,
    previous_attempt bigint NOT NULL,
    previous_result jsonb,
    requested_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (submission_id, operator_id, request_key)
);

ALTER TABLE public.codenexus_v2_rejudges ADD COLUMN IF NOT EXISTS previous_partial_score smallint;

ALTER TABLE public.codenexus_v2_submissions ADD COLUMN IF NOT EXISTS judge_revision text;
DO $$
BEGIN
    IF NOT EXISTS (
        SELECT FROM pg_constraint
        WHERE conrelid = 'public.codenexus_v2_submissions'::regclass
          AND conname = 'codenexus_v2_submission_judge_revision'
    ) THEN
        ALTER TABLE public.codenexus_v2_submissions
            ADD CONSTRAINT codenexus_v2_submission_judge_revision
            FOREIGN KEY (problem_id, judge_revision)
            REFERENCES public.codenexus_v2_problem_versions (problem_id, revision);
    END IF;
END;
$$;

CREATE TABLE IF NOT EXISTS public.codenexus_v2_judge_corrections (
    scope text NOT NULL CHECK (scope IN ('practice', 'assignment', 'contest')),
    scope_id text NOT NULL,
    assignment_id text NOT NULL,
    problem_id text NOT NULL,
    original_revision text NOT NULL,
    judge_revision text NOT NULL,
    PRIMARY KEY (scope, scope_id, assignment_id, problem_id, original_revision),
    FOREIGN KEY (problem_id, original_revision)
        REFERENCES public.codenexus_v2_problem_versions (problem_id, revision),
    FOREIGN KEY (problem_id, judge_revision)
        REFERENCES public.codenexus_v2_problem_versions (problem_id, revision)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_correction_requests (
    operator_id text NOT NULL REFERENCES public.codenexus_v2_accounts(id),
    request_key text NOT NULL,
    scope text NOT NULL,
    scope_id text NOT NULL,
    assignment_id text NOT NULL,
    problem_id text NOT NULL,
    original_revision text NOT NULL,
    previous_revision text NOT NULL,
    judge_revision text NOT NULL,
    requeued bigint NOT NULL,
    requested_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (operator_id, request_key)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_correction_attempts (
    operator_id text NOT NULL,
    request_key text NOT NULL,
    submission_id text NOT NULL REFERENCES public.codenexus_v2_submissions(id),
    previous_attempt bigint NOT NULL,
    previous_result jsonb,
    previous_partial_score smallint,
    PRIMARY KEY (operator_id, request_key, submission_id),
    FOREIGN KEY (operator_id, request_key)
        REFERENCES public.codenexus_v2_correction_requests(operator_id, request_key)
);

CREATE INDEX IF NOT EXISTS codenexus_v2_correction_attempts_by_submission
    ON public.codenexus_v2_correction_attempts(submission_id);

CREATE OR REPLACE FUNCTION public.codenexus_v2_route_submission_judge_revision()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    -- Matching exclusive transaction lock is acquired by a correction before
    -- it reads receipts. All enqueue paths can share this lock concurrently.
    PERFORM pg_advisory_xact_lock_shared(1229603928, hashtext(NEW.problem_id));
    SELECT c.judge_revision INTO NEW.judge_revision
    FROM public.codenexus_v2_judge_corrections c
    WHERE c.scope = CASE WHEN NEW.class_id IS NOT NULL THEN 'assignment'
                         WHEN NEW.contest_id IS NOT NULL THEN 'contest' ELSE 'practice' END
      AND c.scope_id = coalesce(NEW.class_id, NEW.contest_id, '')
      AND c.assignment_id = coalesce(NEW.assignment_id, '')
      AND c.problem_id = NEW.problem_id AND c.original_revision = NEW.revision;
    RETURN NEW;
END;
$$;

CREATE OR REPLACE TRIGGER codenexus_v2_route_submission_judge_revision
BEFORE INSERT ON public.codenexus_v2_submissions
FOR EACH ROW EXECUTE FUNCTION public.codenexus_v2_route_submission_judge_revision();

CREATE INDEX IF NOT EXISTS codenexus_v2_practice_correction_receipts
    ON public.codenexus_v2_submissions(problem_id, revision)
    WHERE class_id IS NULL AND contest_id IS NULL;

CREATE INDEX IF NOT EXISTS codenexus_v2_contest_correction_receipts
    ON public.codenexus_v2_submissions(contest_id, problem_id, revision)
    WHERE contest_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS public.codenexus_v2_judge_faults (
    submission_id text NOT NULL REFERENCES public.codenexus_v2_submissions(id),
    attempt bigint NOT NULL,
    reason text NOT NULL,
    recorded_at timestamptz DEFAULT clock_timestamp(),
    PRIMARY KEY (submission_id, attempt)
);
