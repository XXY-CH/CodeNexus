CREATE TABLE public.codenexus_v2_learning_judgments (
    submission_id text PRIMARY KEY,
    attempt bigint NOT NULL CHECK (attempt > 0),
    revoked boolean NOT NULL,
    verdict text,
    score_basis_points smallint CHECK (score_basis_points BETWEEN 0 AND 10000),
    CHECK (CASE WHEN revoked THEN verdict IS NULL AND score_basis_points IS NULL
                ELSE verdict IS NOT NULL AND CASE verdict
                    WHEN 'system_error' THEN score_basis_points IS NULL
                    WHEN 'accepted' THEN score_basis_points IS NOT DISTINCT FROM 10000
                    WHEN 'compilation_error' THEN score_basis_points IS NOT DISTINCT FROM 0
                    ELSE verdict IN ('wrong_answer', 'time_limit_exceeded', 'memory_limit_exceeded',
                                     'runtime_error', 'output_limit_exceeded')
                         AND score_basis_points IS NOT NULL AND score_basis_points < 10000
                END END)
);

CREATE INDEX codenexus_v2_pending_judgment_by_submission
    ON public.codenexus_v2_outbox (submission_id)
    WHERE published_at IS NULL
      AND event_type IN ('submission.judged.v1', 'submission.judgment_revoked.v1');

-- A settled tombstone suppresses fallback too. Inline this relation so callers
-- can still use submission_id lookups on both sides of the UNION ALL.
CREATE VIEW public.codenexus_v2_learning_results AS
WITH settled AS NOT MATERIALIZED (
    SELECT j.submission_id, j.revoked, j.verdict
    FROM public.codenexus_v2_learning_judgments j
    WHERE NOT EXISTS (
        SELECT FROM public.codenexus_v2_outbox o
        WHERE o.submission_id = j.submission_id AND o.published_at IS NULL
          AND o.event_type IN ('submission.judged.v1', 'submission.judgment_revoked.v1')
    )
)
SELECT submission_id, to_jsonb(verdict) AS result FROM settled WHERE NOT revoked
UNION ALL
SELECT t.submission_id, t.result FROM public.codenexus_v2_all_tasks t
WHERE t.result IS NOT NULL
  AND NOT EXISTS (SELECT FROM settled s WHERE s.submission_id = t.submission_id);

ALTER TABLE public.codenexus_v2_wrong_book ADD COLUMN user_managed boolean NOT NULL DEFAULT true;
