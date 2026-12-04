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

CREATE TABLE IF NOT EXISTS public.codenexus_v2_judge_faults (
    submission_id text NOT NULL REFERENCES public.codenexus_v2_submissions(id),
    attempt bigint NOT NULL,
    reason text NOT NULL,
    recorded_at timestamptz DEFAULT clock_timestamp(),
    PRIMARY KEY (submission_id, attempt)
);
