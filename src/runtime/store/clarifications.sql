CREATE TABLE IF NOT EXISTS public.codenexus_v2_contest_clarifications (
    id BIGSERIAL PRIMARY KEY,
    contest_id TEXT NOT NULL REFERENCES public.codenexus_v2_contests(contest_id) ON DELETE CASCADE,
    author_id TEXT NOT NULL,
    problem_id TEXT,
    is_announcement BOOLEAN NOT NULL DEFAULT false,
    question TEXT NOT NULL,
    answer TEXT,
    answered_by TEXT,
    answered_at BIGINT,
    is_public BOOLEAN NOT NULL DEFAULT false,
    created_at BIGINT NOT NULL
);

CREATE INDEX IF NOT EXISTS codenexus_v2_contest_clarifications_contest_idx
    ON public.codenexus_v2_contest_clarifications (contest_id, id DESC);
