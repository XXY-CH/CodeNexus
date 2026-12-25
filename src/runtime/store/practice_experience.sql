-- Phase B (B1, B2, B4): Automatic Wrong Book & Review Plan, Cloud Code Drafts,
-- and Custom Code Templates. Strictly additive, idempotent DDL.

-- B1: Automatic Wrong Book & Spaced-Repetition Review Plan
CREATE TABLE IF NOT EXISTS public.codenexus_v2_wrong_book (
    account_id      TEXT NOT NULL,
    problem_id      TEXT NOT NULL,
    first_failed_at BIGINT NOT NULL,
    last_failed_at  BIGINT NOT NULL,
    fail_count      INTEGER NOT NULL DEFAULT 1 CHECK (fail_count >= 0),
    last_verdict    TEXT NOT NULL DEFAULT 'wrong_answer',
    mastered_at     BIGINT,
    next_review_at  BIGINT,
    review_stage    SMALLINT NOT NULL DEFAULT 0 CHECK (review_stage BETWEEN 0 AND 4),
    notes           TEXT NOT NULL DEFAULT '',
    dismissed_at    BIGINT,
    updated_at      BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    PRIMARY KEY (account_id, problem_id)
);

CREATE INDEX IF NOT EXISTS codenexus_v2_wrong_book_review_idx
    ON public.codenexus_v2_wrong_book (account_id, dismissed_at, mastered_at, next_review_at);

-- B2: Cross-Device Cloud Code Drafts (capped at 64 KiB per draft, 200 per account)
CREATE TABLE IF NOT EXISTS public.codenexus_v2_code_drafts (
    account_id  TEXT NOT NULL,
    scope_key   TEXT NOT NULL,
    problem_id  TEXT NOT NULL,
    language    TEXT NOT NULL CHECK (language IN ('python3', 'cpp', 'java', 'rust', 'go')),
    source      BYTEA NOT NULL,
    updated_at  BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    PRIMARY KEY (account_id, scope_key, problem_id, language)
);

CREATE INDEX IF NOT EXISTS codenexus_v2_code_drafts_account_idx
    ON public.codenexus_v2_code_drafts (account_id, updated_at DESC);

-- B4: Custom Code Templates per Language (capped at 32 KiB per template, 50 per account)
CREATE TABLE IF NOT EXISTS public.codenexus_v2_code_templates (
    id          BIGSERIAL PRIMARY KEY,
    account_id  TEXT NOT NULL,
    language    TEXT NOT NULL CHECK (language IN ('python3', 'cpp', 'java', 'rust', 'go')),
    name        TEXT NOT NULL,
    source      BYTEA NOT NULL,
    is_default  BOOLEAN NOT NULL DEFAULT false,
    created_at  BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    updated_at  BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint
);

CREATE INDEX IF NOT EXISTS codenexus_v2_code_templates_account_idx
    ON public.codenexus_v2_code_templates (account_id, language, is_default DESC, updated_at DESC);

-- Keep the most recently updated default when upgrading an existing database.
DO $$
BEGIN
    IF to_regclass('public.codenexus_v2_template_default') IS NULL THEN
        WITH ranked AS (
            SELECT id, row_number() OVER (PARTITION BY account_id, language ORDER BY updated_at DESC, id DESC) AS position
            FROM public.codenexus_v2_code_templates WHERE is_default
        )
        UPDATE public.codenexus_v2_code_templates t SET is_default = false
        FROM ranked r WHERE t.id = r.id AND r.position > 1;
        CREATE UNIQUE INDEX IF NOT EXISTS codenexus_v2_template_default
            ON public.codenexus_v2_code_templates (account_id, language) WHERE is_default;
    END IF;
END $$;
