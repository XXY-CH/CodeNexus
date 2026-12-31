-- Legacy drafts and published revisions keep their original replay semantics.
ALTER TABLE public.codenexus_v2_problem_versions
    ADD COLUMN IF NOT EXISTS time_policy text NOT NULL DEFAULT 'uniform'
    CHECK (time_policy IN ('uniform', 'language_v1'));
ALTER TABLE public.codenexus_v2_problem_drafts
    ADD COLUMN IF NOT EXISTS time_policy text NOT NULL DEFAULT 'uniform'
    CHECK (time_policy IN ('uniform', 'language_v1'));
