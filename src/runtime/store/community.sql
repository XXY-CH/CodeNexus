CREATE TABLE IF NOT EXISTS public.codenexus_v2_problem_discussions (
    id BIGSERIAL PRIMARY KEY,
    problem_id TEXT NOT NULL,
    author_id TEXT NOT NULL,
    author_role TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('discussion', 'editorial')),
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    created_at BIGINT NOT NULL
);

CREATE INDEX IF NOT EXISTS codenexus_v2_problem_discussions_problem_idx
    ON public.codenexus_v2_problem_discussions (problem_id, id DESC);
