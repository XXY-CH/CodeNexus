CREATE TABLE IF NOT EXISTS public.codenexus_v2_problem_authors (
    problem_id text PRIMARY KEY,
    teacher_id text NOT NULL REFERENCES public.codenexus_v2_accounts(id)
);
CREATE INDEX IF NOT EXISTS codenexus_v2_teacher_problems
    ON public.codenexus_v2_problem_authors(teacher_id, problem_id);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_legacy_problem_grants (
    problem_id text NOT NULL,
    revision text NOT NULL,
    teacher_id text NOT NULL REFERENCES public.codenexus_v2_accounts(id) ON DELETE CASCADE,
    PRIMARY KEY (problem_id, revision, teacher_id),
    FOREIGN KEY (problem_id, revision) REFERENCES public.codenexus_v2_problem_versions
        (problem_id, revision) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_problem_drafts (
    problem_id text NOT NULL REFERENCES public.codenexus_v2_problem_authors(problem_id),
    revision text NOT NULL,
    title text NOT NULL, statement text NOT NULL, difficulty text NOT NULL,
    tags text[] NOT NULL, samples jsonb NOT NULL, cases jsonb NOT NULL,
    time_limit_ms integer NOT NULL CHECK(time_limit_ms BETWEEN 50 AND 10000),
    memory_limit_mib integer NOT NULL CHECK(memory_limit_mib BETWEEN 16 AND 512),
    PRIMARY KEY (problem_id, revision)
);

ALTER TABLE public.codenexus_v2_problem_versions ADD COLUMN IF NOT EXISTS checker_source text
    CHECK (octet_length(checker_source) BETWEEN 1 AND 65536);
ALTER TABLE public.codenexus_v2_problem_drafts ADD COLUMN IF NOT EXISTS checker_source text
    CHECK (octet_length(checker_source) BETWEEN 1 AND 65536);

ALTER TABLE public.codenexus_v2_problem_drafts
    ADD COLUMN IF NOT EXISTS subtasks jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(subtasks)='array');

-- Both modes accept custom code but have different input and verdict protocols.
ALTER TABLE public.codenexus_v2_problem_versions ADD COLUMN IF NOT EXISTS interactor_source text
    CHECK (interactor_source IS NULL OR (octet_length(interactor_source) BETWEEN 1 AND 65536 AND checker_source IS NULL));
ALTER TABLE public.codenexus_v2_problem_drafts ADD COLUMN IF NOT EXISTS interactor_source text
    CHECK (interactor_source IS NULL OR (octet_length(interactor_source) BETWEEN 1 AND 65536 AND checker_source IS NULL));

-- G1: NOI/CSP File I/O and Answer-Only judge mode.
ALTER TABLE public.codenexus_v2_problem_versions
    ADD COLUMN IF NOT EXISTS io_mode text NOT NULL DEFAULT 'stdio' CHECK (io_mode IN ('stdio', 'file')),
    ADD COLUMN IF NOT EXISTS io_filename text CHECK (io_filename IS NULL OR io_filename ~ '^[A-Za-z0-9_-]{1,48}$'),
    ADD COLUMN IF NOT EXISTS answer_only boolean NOT NULL DEFAULT false;
ALTER TABLE public.codenexus_v2_problem_drafts
    ADD COLUMN IF NOT EXISTS io_mode text NOT NULL DEFAULT 'stdio' CHECK (io_mode IN ('stdio', 'file')),
    ADD COLUMN IF NOT EXISTS io_filename text CHECK (io_filename IS NULL OR io_filename ~ '^[A-Za-z0-9_-]{1,48}$'),
    ADD COLUMN IF NOT EXISTS answer_only boolean NOT NULL DEFAULT false;

-- Learner-readable versioned statements contain only explicitly public samples.
CREATE TABLE IF NOT EXISTS public.codenexus_v2_problem_statements (
    problem_id text NOT NULL, revision text NOT NULL,
    title text NOT NULL, statement text NOT NULL, difficulty text NOT NULL,
    tags text[] NOT NULL, samples jsonb NOT NULL,
    public_at timestamptz,
    publication_order bigint GENERATED ALWAYS AS IDENTITY,
    PRIMARY KEY (problem_id, revision),
    FOREIGN KEY (problem_id, revision) REFERENCES public.codenexus_v2_problem_versions
        (problem_id, revision) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS codenexus_v2_problem_release_time
    ON public.codenexus_v2_problem_statements(problem_id, public_at DESC, publication_order DESC)
    WHERE public_at IS NOT NULL;

-- Snapshot the catalog already present on upgrade, including externally imported rows.
INSERT INTO public.codenexus_v2_problem_statements
    (problem_id, revision, title, statement, difficulty, tags, samples)
SELECT c.problem_id, c.revision, c.title, c.statement, c.difficulty, c.tags, c.samples
FROM public.codenexus_v2_public_catalog c
WHERE NOT EXISTS (SELECT 1 FROM public.codenexus_v2_problem_authors a WHERE a.problem_id=c.problem_id)
  AND NOT EXISTS (SELECT 1 FROM public.codenexus_v2_problem_statements s
                  WHERE s.problem_id=c.problem_id AND s.revision=c.revision)
ON CONFLICT DO NOTHING;

-- Include each teacher's most recent release that has actually gone live.
-- An authored ID is never resolved through the legacy catalog, including while private.
CREATE OR REPLACE VIEW public.codenexus_v2_visible_catalog AS
    SELECT c.problem_id, c.revision, c.title, c.statement, c.difficulty, c.tags, c.samples
    FROM public.codenexus_v2_public_catalog c
    WHERE NOT EXISTS (SELECT 1 FROM public.codenexus_v2_problem_authors a WHERE a.problem_id=c.problem_id)
    UNION ALL
    SELECT a.problem_id, v.revision, v.title, v.statement, v.difficulty, v.tags, v.samples
    FROM public.codenexus_v2_problem_authors a CROSS JOIN LATERAL (
        SELECT s.revision, s.title, s.statement, s.difficulty, s.tags, s.samples
        FROM public.codenexus_v2_problem_statements s
        WHERE s.problem_id=a.problem_id AND s.public_at <= statement_timestamp()
        ORDER BY s.public_at DESC, s.publication_order DESC LIMIT 1
    ) v;

CREATE OR REPLACE VIEW public.codenexus_v2_scoped_statements AS
    SELECT problem_id, revision, title, difficulty, tags, statement, samples
    FROM public.codenexus_v2_problem_statements
    UNION ALL
    SELECT c.problem_id, c.revision, c.title, c.difficulty, c.tags, c.statement, c.samples
    FROM public.codenexus_v2_public_catalog c
    WHERE NOT EXISTS (SELECT 1 FROM public.codenexus_v2_problem_authors a WHERE a.problem_id=c.problem_id)
      AND NOT EXISTS (SELECT 1 FROM public.codenexus_v2_problem_statements s
                      WHERE s.problem_id=c.problem_id AND s.revision=c.revision);

CREATE INDEX IF NOT EXISTS codenexus_v2_teacher_problems_c
    ON public.codenexus_v2_problem_authors (teacher_id, problem_id COLLATE "C");

CREATE INDEX IF NOT EXISTS codenexus_v2_problem_authors_id_c
    ON public.codenexus_v2_problem_authors (problem_id COLLATE "C");

CREATE INDEX IF NOT EXISTS codenexus_v2_problem_statements_tags
    ON public.codenexus_v2_problem_statements USING gin (tags)
    WHERE public_at IS NOT NULL;

CREATE INDEX IF NOT EXISTS codenexus_v2_problem_statements_difficulty
    ON public.codenexus_v2_problem_statements (difficulty, problem_id COLLATE "C")
    WHERE public_at IS NOT NULL;
