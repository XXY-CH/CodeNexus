CREATE TABLE IF NOT EXISTS public.codenexus_v2_virtual_sessions (
    contest_id text NOT NULL REFERENCES public.codenexus_v2_contests(contest_id) ON DELETE CASCADE,
    learner_id text NOT NULL,
    started_at bigint NOT NULL,
    ends_at bigint NOT NULL CHECK (ends_at > started_at),
    PRIMARY KEY (contest_id, learner_id)
);
