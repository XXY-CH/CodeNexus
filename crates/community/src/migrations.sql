-- Independent logical database schema for `codenexus_community` (version 1).
-- Zero cross-database foreign keys or queries to Core, Learning, or Teaching tables.

CREATE TABLE IF NOT EXISTS public.codenexus_v2_problem_discussions (
    id BIGSERIAL PRIMARY KEY,
    problem_id TEXT NOT NULL,
    author_id TEXT NOT NULL,
    author_role TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('discussion', 'editorial')),
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    hidden_at BIGINT,
    hidden_by TEXT
);
ALTER TABLE public.codenexus_v2_problem_discussions
    ADD COLUMN IF NOT EXISTS hidden_at BIGINT,
    ADD COLUMN IF NOT EXISTS hidden_by TEXT;
CREATE INDEX IF NOT EXISTS codenexus_v2_problem_discussions_problem_idx
    ON public.codenexus_v2_problem_discussions (problem_id, id DESC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_announcements (
    id BIGSERIAL PRIMARY KEY,
    title TEXT NOT NULL CHECK (length(btrim(title)) BETWEEN 1 AND 160),
    body TEXT NOT NULL CHECK (length(btrim(body)) BETWEEN 1 AND 2000),
    severity TEXT NOT NULL DEFAULT 'info' CHECK (severity IN ('info', 'warning', 'maintenance')),
    active BOOLEAN NOT NULL DEFAULT true,
    created_by TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    scope_kind TEXT NOT NULL DEFAULT 'site' CHECK (scope_kind IN ('site', 'grade', 'class')),
    scope_id TEXT NOT NULL DEFAULT ''
);
ALTER TABLE public.codenexus_v2_announcements
    ADD COLUMN IF NOT EXISTS scope_kind TEXT NOT NULL DEFAULT 'site'
        CHECK (scope_kind IN ('site', 'grade', 'class')),
    ADD COLUMN IF NOT EXISTS scope_id TEXT NOT NULL DEFAULT '';
CREATE INDEX IF NOT EXISTS codenexus_v2_announcements_active_idx
    ON public.codenexus_v2_announcements (active, created_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS codenexus_v2_announcements_scope_idx
    ON public.codenexus_v2_announcements (scope_kind, scope_id, active, created_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_notifications (
    id BIGSERIAL PRIMARY KEY,
    recipient_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL DEFAULT '',
    link_hash TEXT NOT NULL DEFAULT '',
    read_at BIGINT,
    created_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint
);
CREATE INDEX IF NOT EXISTS codenexus_v2_notifications_recipient_idx
    ON public.codenexus_v2_notifications (recipient_id, read_at, created_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_direct_messages (
    id BIGSERIAL PRIMARY KEY,
    sender_id TEXT NOT NULL,
    recipient_id TEXT NOT NULL,
    body TEXT NOT NULL,
    read_at BIGINT,
    created_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    CHECK (sender_id <> recipient_id)
);
CREATE INDEX IF NOT EXISTS codenexus_v2_dm_recipient_idx
    ON public.codenexus_v2_direct_messages (recipient_id, created_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS codenexus_v2_dm_sender_idx
    ON public.codenexus_v2_direct_messages (sender_id, created_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_study_groups (
    group_id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    owner_id TEXT NOT NULL,
    invite_code TEXT NOT NULL UNIQUE,
    created_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_study_group_members (
    group_id TEXT NOT NULL REFERENCES public.codenexus_v2_study_groups(group_id) ON DELETE CASCADE,
    account_id TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'member')),
    joined_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    PRIMARY KEY (group_id, account_id)
);
CREATE INDEX IF NOT EXISTS codenexus_v2_study_group_members_account_idx
    ON public.codenexus_v2_study_group_members (account_id, joined_at DESC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_study_group_lists (
    id BIGSERIAL PRIMARY KEY,
    group_id TEXT NOT NULL REFERENCES public.codenexus_v2_study_groups(group_id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    problem_ids TEXT[] NOT NULL DEFAULT '{}',
    created_by TEXT NOT NULL,
    created_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint
);
CREATE INDEX IF NOT EXISTS codenexus_v2_study_group_lists_group_idx
    ON public.codenexus_v2_study_group_lists (group_id, created_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_user_follows (
    follower_id TEXT NOT NULL,
    followee_id TEXT NOT NULL,
    created_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    PRIMARY KEY (follower_id, followee_id),
    CHECK (follower_id <> followee_id)
);
CREATE INDEX IF NOT EXISTS codenexus_v2_user_follows_followee_idx
    ON public.codenexus_v2_user_follows (followee_id, created_at DESC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_content_reports (
    id BIGSERIAL PRIMARY KEY,
    target_kind TEXT NOT NULL CHECK (target_kind IN ('discussion')),
    target_id BIGINT NOT NULL,
    reporter_id TEXT NOT NULL,
    reason TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'hidden', 'dismissed')),
    handled_by TEXT,
    action_taken TEXT NOT NULL DEFAULT '',
    created_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    resolved_at BIGINT
);
CREATE UNIQUE INDEX IF NOT EXISTS codenexus_v2_content_reports_open_uniq
    ON public.codenexus_v2_content_reports (target_kind, target_id, reporter_id)
    WHERE status = 'open';
CREATE INDEX IF NOT EXISTS codenexus_v2_content_reports_status_idx
    ON public.codenexus_v2_content_reports (status, created_at DESC, id DESC);

-- Community transactional outbox & consumer idempotency log
CREATE TABLE IF NOT EXISTS public.codenexus_v2_community_outbox (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    stream_name TEXT NOT NULL,
    event_type TEXT NOT NULL,
    entity_key TEXT NOT NULL,
    payload JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    published_at TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS codenexus_v2_community_outbox_pending_idx
    ON public.codenexus_v2_community_outbox (id)
    WHERE published_at IS NULL;

CREATE TABLE IF NOT EXISTS public.codenexus_v2_community_consumed_events (
    event_id TEXT PRIMARY KEY,
    stream_name TEXT NOT NULL,
    event_type TEXT NOT NULL,
    consumed_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);

-- Community-local read-only projection tables (populated via Redis Streams)
CREATE TABLE IF NOT EXISTS public.codenexus_v2_community_proj_accounts (
    id TEXT PRIMARY KEY,
    role TEXT NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT true
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_community_proj_ranking_names (
    account_id TEXT PRIMARY KEY,
    display_name TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_community_proj_site_operators (
    teacher_id TEXT PRIMARY KEY
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_community_proj_school_admins (
    school_id TEXT NOT NULL,
    teacher_id TEXT NOT NULL,
    PRIMARY KEY (school_id, teacher_id)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_community_proj_school_rosters (
    school_id TEXT NOT NULL,
    academic_year BIGINT NOT NULL,
    grade SMALLINT NOT NULL,
    publication TEXT NOT NULL,
    classes JSONB NOT NULL,
    PRIMARY KEY (school_id, academic_year, grade)
);
CREATE INDEX IF NOT EXISTS codenexus_v2_community_proj_rosters_gin
    ON public.codenexus_v2_community_proj_school_rosters USING gin (classes jsonb_path_ops);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_community_proj_public_catalog (
    problem_id TEXT PRIMARY KEY,
    revision TEXT NOT NULL,
    title TEXT NOT NULL,
    difficulty TEXT NOT NULL,
    tags TEXT[] NOT NULL
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_community_proj_problem_authors (
    problem_id TEXT PRIMARY KEY,
    teacher_id TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_community_proj_problem_statements (
    problem_id TEXT NOT NULL,
    revision TEXT NOT NULL,
    title TEXT NOT NULL,
    difficulty TEXT NOT NULL,
    tags TEXT[] NOT NULL,
    public_at TIMESTAMPTZ,
    publication_order BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (problem_id, revision)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_community_proj_submissions (
    id TEXT PRIMARY KEY,
    learner_id TEXT NOT NULL,
    problem_id TEXT NOT NULL,
    language TEXT NOT NULL DEFAULT 'python3',
    class_id TEXT,
    contest_id TEXT,
    received_at BIGINT NOT NULL,
    result JSONB,
    score_basis_points INTEGER
);
CREATE INDEX IF NOT EXISTS codenexus_v2_community_proj_sub_learner_idx
    ON public.codenexus_v2_community_proj_submissions (learner_id, problem_id, received_at DESC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_community_proj_legacy_receipts (
    instance TEXT NOT NULL,
    source_id BIGINT NOT NULL,
    owner TEXT NOT NULL,
    problem_id TEXT NOT NULL,
    confirmed_public_ac BOOLEAN NOT NULL DEFAULT false,
    PRIMARY KEY (instance, source_id)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_community_proj_contests (
    contest_id TEXT PRIMARY KEY,
    title TEXT
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_community_proj_contest_rating_history (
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

CREATE OR REPLACE VIEW public.codenexus_v2_community_proj_visible_catalog AS
    SELECT c.problem_id, c.revision, c.title, c.difficulty, c.tags
    FROM public.codenexus_v2_community_proj_public_catalog c
    WHERE NOT EXISTS (
        SELECT 1 FROM public.codenexus_v2_community_proj_problem_authors a
        WHERE a.problem_id = c.problem_id
    )
    UNION ALL
    SELECT a.problem_id, v.revision, v.title, v.difficulty, v.tags
    FROM public.codenexus_v2_community_proj_problem_authors a
    CROSS JOIN LATERAL (
        SELECT s.revision, s.title, s.difficulty, s.tags
        FROM public.codenexus_v2_community_proj_problem_statements s
        WHERE s.problem_id = a.problem_id AND s.public_at <= statement_timestamp()
        ORDER BY s.public_at DESC, s.publication_order DESC
        LIMIT 1
    ) v;

CREATE OR REPLACE VIEW public.codenexus_v2_community_proj_practice_evidence AS
    SELECT s.learner_id AS owner, s.problem_id, (s.result = '"accepted"'::jsonb) AS solved
    FROM public.codenexus_v2_community_proj_submissions s
    WHERE s.class_id IS NULL AND s.contest_id IS NULL
    UNION ALL
    SELECT owner, problem_id, true AS solved
    FROM public.codenexus_v2_community_proj_legacy_receipts
    WHERE confirmed_public_ac;

-- CDC outbox trigger on Community tables replicated to Core (`announcements`, `content_reports`).
CREATE OR REPLACE FUNCTION public.codenexus_v2_community_capture_outbox()
RETURNS trigger
LANGUAGE plpgsql
SECURITY DEFINER
AS $$
DECLARE
    v_op TEXT := CASE WHEN TG_OP = 'DELETE' THEN 'DELETE' ELSE 'UPSERT' END;
    v_row JSONB := CASE WHEN TG_OP = 'DELETE' THEN NULL ELSE to_jsonb(NEW) END;
    v_old JSONB := CASE WHEN TG_OP = 'DELETE' THEN to_jsonb(OLD) ELSE NULL END;
    v_key TEXT := COALESCE((CASE WHEN TG_OP = 'DELETE' THEN to_jsonb(OLD) ELSE to_jsonb(NEW) END)->>'id', '');
    v_sync BOOLEAN := current_setting('codenexus.disable_in_db_sync', true) IS DISTINCT FROM '1';
BEGIN
    INSERT INTO public.codenexus_v2_community_outbox (stream_name, event_type, entity_key, payload)
    VALUES (
        'codenexus:events:community',
        'domain.row_changed.v1',
        TG_TABLE_NAME || ':' || v_key,
        jsonb_build_object(
            'source_domain', 'community',
            'table', TG_TABLE_NAME,
            'op', v_op,
            'row', v_row,
            'old', v_old
        )
    );

    -- Single-DB dev/fixture mirror (no-op in isolated 4-DB cluster mode where Core tables do not exist here).
    IF v_sync AND TG_TABLE_NAME = 'codenexus_v2_announcements'
       AND to_regclass('public.codenexus_v2_core_proj_announcements') IS NOT NULL THEN
        IF TG_OP = 'DELETE' THEN
            DELETE FROM public.codenexus_v2_core_proj_announcements WHERE id = OLD.id;
        ELSE
            INSERT INTO public.codenexus_v2_core_proj_announcements
                (id, scope_kind, scope_id, title, body, severity, active, created_by, created_at)
            VALUES (NEW.id, NEW.scope_kind, NEW.scope_id, NEW.title, NEW.body, NEW.severity, NEW.active, NEW.created_by, NEW.created_at)
            ON CONFLICT (id) DO UPDATE SET
                scope_kind = EXCLUDED.scope_kind,
                scope_id = EXCLUDED.scope_id,
                title = EXCLUDED.title,
                body = EXCLUDED.body,
                severity = EXCLUDED.severity,
                active = EXCLUDED.active,
                created_by = EXCLUDED.created_by,
                created_at = EXCLUDED.created_at;
        END IF;
    ELSIF v_sync AND TG_TABLE_NAME = 'codenexus_v2_content_reports'
       AND to_regclass('public.codenexus_v2_core_proj_content_reports') IS NOT NULL THEN
        IF TG_OP = 'DELETE' THEN
            DELETE FROM public.codenexus_v2_core_proj_content_reports WHERE id = OLD.id;
        ELSE
            INSERT INTO public.codenexus_v2_core_proj_content_reports
                (id, target_kind, target_id, reporter_id, reason, status, handled_by, action_taken, created_at, resolved_at)
            VALUES (NEW.id, NEW.target_kind, NEW.target_id, NEW.reporter_id, NEW.reason, NEW.status, NEW.handled_by, NEW.action_taken, NEW.created_at, NEW.resolved_at)
            ON CONFLICT (id) DO UPDATE SET
                status = EXCLUDED.status,
                handled_by = EXCLUDED.handled_by,
                action_taken = EXCLUDED.action_taken,
                resolved_at = EXCLUDED.resolved_at;
        END IF;
    END IF;
    RETURN NULL;
END;
$$;

DROP TRIGGER IF EXISTS codenexus_v2_announcements_cdc ON public.codenexus_v2_announcements;
CREATE TRIGGER codenexus_v2_announcements_cdc
    AFTER INSERT OR UPDATE OR DELETE ON public.codenexus_v2_announcements
    FOR EACH ROW EXECUTE FUNCTION public.codenexus_v2_community_capture_outbox();

DROP TRIGGER IF EXISTS codenexus_v2_content_reports_cdc ON public.codenexus_v2_content_reports;
CREATE TRIGGER codenexus_v2_content_reports_cdc
    AFTER INSERT OR UPDATE OR DELETE ON public.codenexus_v2_content_reports
    FOR EACH ROW EXECUTE FUNCTION public.codenexus_v2_community_capture_outbox();
