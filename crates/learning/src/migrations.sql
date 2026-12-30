-- Independent logical database schema for `codenexus_learning` (version 1).
-- Zero cross-database foreign keys or queries to Core, Community, or Teaching tables.

CREATE TABLE IF NOT EXISTS public.codenexus_v2_personal_lists (
    owner TEXT NOT NULL,
    list_key TEXT NOT NULL,
    title TEXT NOT NULL,
    PRIMARY KEY (owner, list_key)
);
CREATE INDEX IF NOT EXISTS codenexus_v2_personal_lists_owner_c
    ON public.codenexus_v2_personal_lists (owner, list_key COLLATE "C") INCLUDE (title)
    WHERE list_key <> '';

CREATE TABLE IF NOT EXISTS public.codenexus_v2_saved_problems (
    owner TEXT NOT NULL,
    list_key TEXT NOT NULL,
    problem_id TEXT NOT NULL,
    PRIMARY KEY (owner, list_key, problem_id),
    FOREIGN KEY (owner, list_key)
        REFERENCES public.codenexus_v2_personal_lists (owner, list_key) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS codenexus_v2_saved_problems_shelf_c
    ON public.codenexus_v2_saved_problems (owner, list_key, problem_id COLLATE "C");

CREATE TABLE IF NOT EXISTS public.codenexus_v2_wrong_book (
    account_id TEXT NOT NULL,
    problem_id TEXT NOT NULL,
    first_failed_at BIGINT NOT NULL,
    last_failed_at BIGINT NOT NULL,
    fail_count INTEGER NOT NULL DEFAULT 1 CHECK (fail_count >= 0),
    last_verdict TEXT NOT NULL DEFAULT 'wrong_answer',
    mastered_at BIGINT,
    next_review_at BIGINT,
    review_stage SMALLINT NOT NULL DEFAULT 0 CHECK (review_stage BETWEEN 0 AND 4),
    notes TEXT NOT NULL DEFAULT '',
    dismissed_at BIGINT,
    updated_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    user_managed BOOLEAN NOT NULL DEFAULT true,
    PRIMARY KEY (account_id, problem_id)
);
ALTER TABLE public.codenexus_v2_wrong_book
    ADD COLUMN IF NOT EXISTS user_managed BOOLEAN NOT NULL DEFAULT true;
CREATE INDEX IF NOT EXISTS codenexus_v2_wrong_book_review_idx
    ON public.codenexus_v2_wrong_book (account_id, dismissed_at, mastered_at, next_review_at);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_training_tracks (
    track_id TEXT PRIMARY KEY,
    title TEXT NOT NULL CHECK (char_length(btrim(title)) BETWEEN 1 AND 160),
    description TEXT NOT NULL DEFAULT '' CHECK (char_length(description) <= 4000),
    difficulty_band TEXT NOT NULL DEFAULT 'general'
        CHECK (difficulty_band IN ('general', 'beginner', 'intermediate', 'advanced', 'competition')),
    author_id TEXT NOT NULL,
    is_official BOOLEAN NOT NULL DEFAULT false,
    published BOOLEAN NOT NULL DEFAULT true,
    created_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    updated_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_track_stages (
    stage_id BIGSERIAL PRIMARY KEY,
    track_id TEXT NOT NULL REFERENCES public.codenexus_v2_training_tracks(track_id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position >= 1 AND position <= 50),
    title TEXT NOT NULL CHECK (char_length(btrim(title)) BETWEEN 1 AND 160),
    description TEXT NOT NULL DEFAULT '' CHECK (char_length(description) <= 2000),
    problem_ids TEXT[] NOT NULL DEFAULT '{}',
    required_pass_count INTEGER NOT NULL DEFAULT 1 CHECK (required_pass_count >= 0),
    UNIQUE (track_id, position)
);
CREATE INDEX IF NOT EXISTS codenexus_v2_track_stages_track_idx
    ON public.codenexus_v2_track_stages (track_id, position ASC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_learning_judgments (
    submission_id TEXT PRIMARY KEY,
    attempt BIGINT NOT NULL CHECK (attempt > 0),
    revoked BOOLEAN NOT NULL,
    verdict TEXT,
    score_basis_points SMALLINT CHECK (score_basis_points BETWEEN 0 AND 10000),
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

CREATE TABLE IF NOT EXISTS public.codenexus_v2_learning_consumed_events (
    event_id TEXT PRIMARY KEY,
    stream_name TEXT NOT NULL,
    event_type TEXT NOT NULL,
    consumed_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);

-- Learning-local read-only projection tables (populated via Redis Streams)
CREATE TABLE IF NOT EXISTS public.codenexus_v2_learning_proj_accounts (
    id TEXT PRIMARY KEY,
    role TEXT NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT true
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_learning_proj_ranking_names (
    account_id TEXT PRIMARY KEY,
    display_name TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_learning_proj_site_operators (
    teacher_id TEXT PRIMARY KEY
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_learning_proj_public_catalog (
    problem_id TEXT PRIMARY KEY,
    revision TEXT NOT NULL,
    title TEXT NOT NULL,
    difficulty TEXT NOT NULL,
    tags TEXT[] NOT NULL
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_learning_proj_problem_authors (
    problem_id TEXT PRIMARY KEY,
    teacher_id TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_learning_proj_problem_statements (
    problem_id TEXT NOT NULL,
    revision TEXT NOT NULL,
    title TEXT NOT NULL,
    difficulty TEXT NOT NULL,
    tags TEXT[] NOT NULL,
    public_at TIMESTAMPTZ,
    publication_order BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (problem_id, revision)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_learning_proj_submissions (
    id TEXT PRIMARY KEY,
    learner_id TEXT NOT NULL,
    problem_id TEXT NOT NULL,
    revision TEXT NOT NULL DEFAULT '',
    language TEXT NOT NULL DEFAULT 'python3',
    class_id TEXT,
    assignment_id TEXT,
    contest_id TEXT,
    received_at BIGINT NOT NULL,
    attempt BIGINT NOT NULL DEFAULT 0,
    result JSONB,
    score_basis_points INTEGER
);
CREATE INDEX IF NOT EXISTS codenexus_v2_learning_proj_sub_learner_idx
    ON public.codenexus_v2_learning_proj_submissions (learner_id, problem_id, received_at DESC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_learning_proj_legacy_receipts (
    instance TEXT NOT NULL,
    source_id BIGINT NOT NULL,
    owner TEXT NOT NULL,
    problem_id TEXT NOT NULL,
    submitted_at TEXT NOT NULL DEFAULT '',
    language TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT '',
    source_score INTEGER,
    confirmed_public_ac BOOLEAN NOT NULL DEFAULT false,
    PRIMARY KEY (instance, source_id)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_learning_proj_contest_ratings (
    account_id TEXT PRIMARY KEY,
    rating INTEGER NOT NULL,
    max_rating INTEGER NOT NULL,
    contests_rated INTEGER NOT NULL,
    last_delta INTEGER NOT NULL,
    last_contest_id TEXT,
    updated_at BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_learning_proj_contest_rating_history (
    contest_id TEXT NOT NULL,
    account_id TEXT NOT NULL,
    rank BIGINT NOT NULL,
    rating_before INTEGER NOT NULL,
    rating_after INTEGER NOT NULL,
    delta INTEGER NOT NULL,
    performance INTEGER NOT NULL,
    settled_at BIGINT NOT NULL,
    PRIMARY KEY (contest_id, account_id)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_learning_proj_school_rosters (
    school_id TEXT NOT NULL,
    academic_year BIGINT NOT NULL,
    grade SMALLINT NOT NULL,
    publication TEXT NOT NULL,
    classes JSONB NOT NULL,
    PRIMARY KEY (school_id, academic_year, grade)
);
CREATE INDEX IF NOT EXISTS codenexus_v2_learning_proj_rosters_gin
    ON public.codenexus_v2_learning_proj_school_rosters USING gin (classes jsonb_path_ops);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_learning_proj_assignments (
    class_id TEXT NOT NULL,
    assignment_id TEXT NOT NULL,
    problem_id TEXT NOT NULL,
    revision TEXT NOT NULL,
    deadline BIGINT NOT NULL,
    students TEXT[] NOT NULL,
    teachers TEXT[] NOT NULL,
    PRIMARY KEY (class_id, assignment_id)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_learning_proj_assignment_extensions (
    class_id TEXT NOT NULL,
    assignment_id TEXT NOT NULL,
    learner_id TEXT NOT NULL,
    extended_deadline BIGINT NOT NULL,
    PRIMARY KEY (class_id, assignment_id, learner_id)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_learning_proj_assignment_revisions (
    class_id TEXT NOT NULL,
    assignment_id TEXT NOT NULL,
    learner_id TEXT NOT NULL,
    status TEXT NOT NULL,
    PRIMARY KEY (class_id, assignment_id, learner_id)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_learning_proj_code_annotations (
    id BIGINT PRIMARY KEY,
    class_id TEXT NOT NULL,
    assignment_id TEXT NOT NULL,
    submission_id TEXT NOT NULL
);

CREATE OR REPLACE VIEW public.codenexus_v2_learning_proj_visible_catalog AS
    SELECT c.problem_id, c.revision, c.title, c.difficulty, c.tags
    FROM public.codenexus_v2_learning_proj_public_catalog c
    WHERE NOT EXISTS (
        SELECT 1 FROM public.codenexus_v2_learning_proj_problem_authors a
        WHERE a.problem_id = c.problem_id
    )
    UNION ALL
    SELECT a.problem_id, v.revision, v.title, v.difficulty, v.tags
    FROM public.codenexus_v2_learning_proj_problem_authors a
    CROSS JOIN LATERAL (
        SELECT s.revision, s.title, s.difficulty, s.tags
        FROM public.codenexus_v2_learning_proj_problem_statements s
        WHERE s.problem_id = a.problem_id AND s.public_at <= statement_timestamp()
        ORDER BY s.public_at DESC, s.publication_order DESC
        LIMIT 1
    ) v;

-- Authoritative Learning judge result view (zero dependency on Core outbox/tasks).
CREATE OR REPLACE VIEW public.codenexus_v2_learning_proj_results AS
WITH settled AS NOT MATERIALIZED (
    SELECT j.submission_id, j.revoked, j.verdict
    FROM public.codenexus_v2_learning_judgments j
    LEFT JOIN public.codenexus_v2_learning_proj_submissions s ON s.id = j.submission_id
    WHERE s.id IS NULL
       OR (
           s.attempt <= j.attempt
           AND NOT (s.result IS NULL AND s.attempt = j.attempt AND NOT j.revoked)
       )
)
SELECT submission_id, to_jsonb(verdict) AS result FROM settled WHERE NOT revoked
UNION ALL
SELECT s.id AS submission_id, s.result
FROM public.codenexus_v2_learning_proj_submissions s
WHERE s.result IS NOT NULL
  AND NOT EXISTS (SELECT 1 FROM settled j WHERE j.submission_id = s.id);
