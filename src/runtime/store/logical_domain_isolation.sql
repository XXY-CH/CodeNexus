-- Migration 10: Logical 4-database domain isolation (`codenexus_core`, `codenexus_community`,
-- `codenexus_learning`, `codenexus_teaching`) and Redis Streams transactional outbox CDC.
--
-- Core owns its own outboxes (`codenexus_v2_outbox`, `codenexus_v2_notification_outbox`,
-- `codenexus_v2_domain_outbox`), its consumer idempotency log (`codenexus_v2_core_consumed_events`),
-- and 9 read-only local projections (`codenexus_v2_core_proj_*`) of Teaching & Community state
-- so formal contests and student classroom continuity keep working even if Teaching/Community DBs
-- are completely offline (A3).

CREATE TABLE IF NOT EXISTS public.codenexus_v2_domain_outbox (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    stream_name TEXT NOT NULL,
    event_type TEXT NOT NULL,
    entity_key TEXT NOT NULL,
    payload JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    published_at TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS codenexus_v2_domain_outbox_pending_idx
    ON public.codenexus_v2_domain_outbox (id)
    WHERE published_at IS NULL;

CREATE TABLE IF NOT EXISTS public.codenexus_v2_core_consumed_events (
    event_id TEXT PRIMARY KEY,
    stream_name TEXT NOT NULL,
    event_type TEXT NOT NULL,
    consumed_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);

-- Core-local read-only projection tables (sole writer: codenexus_events / single-DB CDC trigger)
CREATE TABLE IF NOT EXISTS public.codenexus_v2_core_proj_announcements (
    id BIGINT PRIMARY KEY,
    scope_kind TEXT NOT NULL DEFAULT 'site',
    scope_id TEXT NOT NULL DEFAULT '',
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    severity TEXT NOT NULL DEFAULT 'info',
    active BOOLEAN NOT NULL DEFAULT true,
    created_by TEXT NOT NULL,
    created_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS codenexus_v2_core_proj_announcements_active_idx
    ON public.codenexus_v2_core_proj_announcements (active, created_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_core_proj_content_reports (
    id BIGINT PRIMARY KEY,
    target_kind TEXT NOT NULL,
    target_id BIGINT NOT NULL,
    reporter_id TEXT NOT NULL,
    reason TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'open',
    handled_by TEXT,
    action_taken TEXT NOT NULL DEFAULT '',
    created_at BIGINT NOT NULL,
    resolved_at BIGINT
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_core_proj_school_rosters (
    school_id TEXT NOT NULL,
    academic_year BIGINT NOT NULL,
    grade SMALLINT NOT NULL,
    publication TEXT NOT NULL,
    classes JSONB NOT NULL,
    PRIMARY KEY (school_id, academic_year, grade)
);
CREATE INDEX IF NOT EXISTS codenexus_v2_core_proj_rosters_gin
    ON public.codenexus_v2_core_proj_school_rosters USING gin (classes jsonb_path_ops);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_core_proj_homework (
    class_id TEXT NOT NULL,
    homework_id TEXT NOT NULL,
    creator_id TEXT NOT NULL,
    definition JSONB NOT NULL,
    students TEXT[],
    teachers TEXT[],
    target_tiers TEXT[],
    PRIMARY KEY (class_id, homework_id)
);
CREATE INDEX IF NOT EXISTS codenexus_v2_core_proj_homework_students_gin
    ON public.codenexus_v2_core_proj_homework USING gin (students) WHERE students IS NOT NULL;
CREATE INDEX IF NOT EXISTS codenexus_v2_core_proj_homework_teachers_gin
    ON public.codenexus_v2_core_proj_homework USING gin (teachers) WHERE teachers IS NOT NULL;

CREATE TABLE IF NOT EXISTS public.codenexus_v2_core_proj_assignments (
    class_id TEXT NOT NULL,
    assignment_id TEXT NOT NULL,
    problem_id TEXT NOT NULL,
    revision TEXT NOT NULL,
    deadline BIGINT NOT NULL,
    students TEXT[] NOT NULL,
    teachers TEXT[] NOT NULL,
    homework_id TEXT,
    homework_position SMALLINT,
    allow_late BOOLEAN NOT NULL DEFAULT true,
    target_tiers TEXT[],
    PRIMARY KEY (class_id, assignment_id),
    UNIQUE (class_id, assignment_id, problem_id, revision)
);
CREATE INDEX IF NOT EXISTS codenexus_v2_core_proj_assignments_students_gin
    ON public.codenexus_v2_core_proj_assignments USING gin (students);
CREATE INDEX IF NOT EXISTS codenexus_v2_core_proj_assignments_teachers_gin
    ON public.codenexus_v2_core_proj_assignments USING gin (teachers);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_core_proj_assignment_extensions (
    class_id TEXT NOT NULL,
    assignment_id TEXT NOT NULL,
    learner_id TEXT NOT NULL,
    extended_deadline BIGINT NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    granted_by TEXT NOT NULL,
    granted_at BIGINT NOT NULL,
    PRIMARY KEY (class_id, assignment_id, learner_id)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_core_proj_assignment_revisions (
    class_id TEXT NOT NULL,
    assignment_id TEXT NOT NULL,
    learner_id TEXT NOT NULL,
    status TEXT NOT NULL,
    teacher_note TEXT NOT NULL DEFAULT '',
    revision_submission_id TEXT,
    requested_by TEXT NOT NULL,
    requested_at BIGINT NOT NULL,
    submitted_at BIGINT,
    reviewed_by TEXT,
    reviewed_at BIGINT,
    opened_at_ts TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (class_id, assignment_id, learner_id)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_core_proj_grade_appeals (
    id BIGINT PRIMARY KEY,
    class_id TEXT NOT NULL,
    assignment_id TEXT NOT NULL,
    learner_id TEXT NOT NULL,
    submission_id TEXT,
    reason TEXT NOT NULL,
    status TEXT NOT NULL,
    override_score_bp INTEGER,
    teacher_reply TEXT NOT NULL DEFAULT '',
    handled_by TEXT,
    created_at BIGINT NOT NULL,
    resolved_at BIGINT
);
CREATE INDEX IF NOT EXISTS codenexus_v2_core_proj_grade_appeals_assign_idx
    ON public.codenexus_v2_core_proj_grade_appeals (class_id, assignment_id, created_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_core_proj_class_tiers (
    class_id TEXT NOT NULL,
    learner_id TEXT NOT NULL,
    tier TEXT NOT NULL,
    updated_by TEXT NOT NULL,
    updated_at BIGINT NOT NULL,
    PRIMARY KEY (class_id, learner_id)
);

-- Backfill Core projections from existing single-DB tables (if upgrading an existing DB)
-- BEFORE replacing cross-domain foreign keys.
DO $$
BEGIN
    IF to_regclass('public.codenexus_v2_announcements') IS NOT NULL THEN
        INSERT INTO public.codenexus_v2_core_proj_announcements
            (id, scope_kind, scope_id, title, body, severity, active, created_by, created_at)
        SELECT id, scope_kind, scope_id, title, body, severity, active, created_by, created_at
        FROM public.codenexus_v2_announcements
        ON CONFLICT (id) DO NOTHING;
    END IF;
    IF to_regclass('public.codenexus_v2_content_reports') IS NOT NULL THEN
        INSERT INTO public.codenexus_v2_core_proj_content_reports
            (id, target_kind, target_id, reporter_id, reason, status, handled_by, action_taken, created_at, resolved_at)
        SELECT id, target_kind, target_id, reporter_id, reason, status, handled_by, action_taken, created_at, resolved_at
        FROM public.codenexus_v2_content_reports
        ON CONFLICT (id) DO NOTHING;
    END IF;
    IF to_regclass('public.codenexus_v2_school_rosters') IS NOT NULL THEN
        INSERT INTO public.codenexus_v2_core_proj_school_rosters
            (school_id, academic_year, grade, publication, classes)
        SELECT school_id, academic_year, grade, publication, classes
        FROM public.codenexus_v2_school_rosters
        ON CONFLICT (school_id, academic_year, grade) DO NOTHING;
    END IF;
    IF to_regclass('public.codenexus_v2_homework') IS NOT NULL THEN
        INSERT INTO public.codenexus_v2_core_proj_homework
            (class_id, homework_id, creator_id, definition, students, teachers, target_tiers)
        SELECT class_id, homework_id, creator_id, definition, students, teachers, target_tiers
        FROM public.codenexus_v2_homework
        ON CONFLICT (class_id, homework_id) DO NOTHING;
    END IF;
    IF to_regclass('public.codenexus_v2_assignments') IS NOT NULL THEN
        INSERT INTO public.codenexus_v2_core_proj_assignments
            (class_id, assignment_id, problem_id, revision, deadline, students, teachers,
             homework_id, homework_position, allow_late, target_tiers)
        SELECT class_id, assignment_id, problem_id, revision, deadline, students, teachers,
               homework_id, homework_position, allow_late, target_tiers
        FROM public.codenexus_v2_assignments
        ON CONFLICT (class_id, assignment_id) DO NOTHING;
    END IF;
    IF to_regclass('public.codenexus_v2_assignment_extensions') IS NOT NULL THEN
        INSERT INTO public.codenexus_v2_core_proj_assignment_extensions
            (class_id, assignment_id, learner_id, extended_deadline, reason, granted_by, granted_at)
        SELECT class_id, assignment_id, learner_id, extended_deadline, reason, granted_by, granted_at
        FROM public.codenexus_v2_assignment_extensions
        ON CONFLICT (class_id, assignment_id, learner_id) DO NOTHING;
    END IF;
    IF to_regclass('public.codenexus_v2_assignment_revisions') IS NOT NULL THEN
        INSERT INTO public.codenexus_v2_core_proj_assignment_revisions
            (class_id, assignment_id, learner_id, status, teacher_note, revision_submission_id,
             requested_by, requested_at, submitted_at, reviewed_by, reviewed_at, opened_at_ts)
        SELECT class_id, assignment_id, learner_id, status, teacher_note, revision_submission_id,
               requested_by, requested_at, submitted_at, reviewed_by, reviewed_at, opened_at_ts
        FROM public.codenexus_v2_assignment_revisions
        ON CONFLICT (class_id, assignment_id, learner_id) DO NOTHING;
    END IF;
    IF to_regclass('public.codenexus_v2_grade_appeals') IS NOT NULL THEN
        INSERT INTO public.codenexus_v2_core_proj_grade_appeals
            (id, class_id, assignment_id, learner_id, submission_id, reason, status,
             override_score_bp, teacher_reply, handled_by, created_at, resolved_at)
        SELECT id, class_id, assignment_id, learner_id, submission_id, reason, status,
               override_score_bp, teacher_reply, handled_by, created_at, resolved_at
        FROM public.codenexus_v2_grade_appeals
        ON CONFLICT (id) DO NOTHING;
    END IF;
    IF to_regclass('public.codenexus_v2_class_tiers') IS NOT NULL THEN
        INSERT INTO public.codenexus_v2_core_proj_class_tiers
            (class_id, learner_id, tier, updated_by, updated_at)
        SELECT class_id, learner_id, tier, updated_by, updated_at
        FROM public.codenexus_v2_class_tiers
        ON CONFLICT (class_id, learner_id) DO NOTHING;
    END IF;
END $$;

-- Sever all 5 cross-domain foreign keys so each logical database stands completely alone.
DO $$
DECLARE
    fk RECORD;
BEGIN
    -- 1. Core submissions -> Teaching assignments (replace with Core-local projection FK)
    IF to_regclass('public.codenexus_v2_submissions') IS NOT NULL THEN
        ALTER TABLE public.codenexus_v2_submissions
            DROP CONSTRAINT IF EXISTS codenexus_v2_submission_assignment;
        IF NOT EXISTS (
            SELECT FROM pg_constraint
            WHERE conrelid = 'public.codenexus_v2_submissions'::regclass
              AND conname = 'codenexus_v2_submission_assignment_proj'
        ) THEN
            ALTER TABLE public.codenexus_v2_submissions
                ADD CONSTRAINT codenexus_v2_submission_assignment_proj
                FOREIGN KEY (class_id, assignment_id, problem_id, revision)
                REFERENCES public.codenexus_v2_core_proj_assignments
                    (class_id, assignment_id, problem_id, revision);
        END IF;
    END IF;

    -- 2-5. Drop any FKs from Teaching/Learning tables pointing to Core tables
    FOR fk IN
        SELECT conrelid::regclass::text AS tbl, conname
        FROM pg_constraint
        WHERE contype = 'f'
          AND conrelid::regclass::text IN (
              'public.codenexus_v2_assignments', 'codenexus_v2_assignments',
              'public.codenexus_v2_homework', 'codenexus_v2_homework',
              'public.codenexus_v2_personal_lists', 'codenexus_v2_personal_lists',
              'public.codenexus_v2_training_tracks', 'codenexus_v2_training_tracks'
          )
          AND confrelid::regclass::text IN (
              'public.codenexus_v2_problem_versions', 'codenexus_v2_problem_versions',
              'public.codenexus_v2_accounts', 'codenexus_v2_accounts'
          )
    LOOP
        EXECUTE format('ALTER TABLE %s DROP CONSTRAINT IF EXISTS %I', fk.tbl, fk.conname);
    END LOOP;
END $$;

-- Sanitized Core CDC outbox trigger: NEVER exports password_hash, source code,
-- hidden_cases, statement/samples, or session/API-key secrets!
CREATE OR REPLACE FUNCTION public.codenexus_v2_core_capture_outbox()
RETURNS trigger
LANGUAGE plpgsql
SECURITY DEFINER
AS $$
DECLARE
    v_op TEXT := CASE WHEN TG_OP = 'DELETE' THEN 'DELETE' ELSE 'UPSERT' END;
    v_src JSONB := CASE WHEN TG_OP = 'DELETE' THEN to_jsonb(OLD) ELSE to_jsonb(NEW) END;
    v_sanitized JSONB;
    v_row JSONB;
    v_old JSONB;
    v_sync BOOLEAN := current_setting('codenexus.disable_in_db_sync', true) IS DISTINCT FROM '1';
BEGIN
    -- Strict per-table column allowlist (security boundary).
    CASE TG_TABLE_NAME
        WHEN 'codenexus_v2_accounts' THEN
            v_sanitized := jsonb_build_object(
                'id', v_src->'id',
                'role', v_src->'role',
                'enabled', v_src->'enabled'
            );
        WHEN 'codenexus_v2_practice_ranking_names' THEN
            v_sanitized := jsonb_build_object(
                'account_id', v_src->'account_id',
                'display_name', v_src->'display_name'
            );
        WHEN 'codenexus_v2_site_operators' THEN
            v_sanitized := jsonb_build_object('teacher_id', v_src->'teacher_id');
        WHEN 'codenexus_v2_school_admins' THEN
            v_sanitized := jsonb_build_object(
                'school_id', v_src->'school_id',
                'teacher_id', v_src->'teacher_id'
            );
        WHEN 'codenexus_v2_problem_versions' THEN
            v_sanitized := jsonb_build_object(
                'problem_id', v_src->'problem_id',
                'revision', v_src->'revision'
            );
        WHEN 'codenexus_v2_problem_authors' THEN
            v_sanitized := jsonb_build_object(
                'problem_id', v_src->'problem_id',
                'teacher_id', v_src->'teacher_id'
            );
        WHEN 'codenexus_v2_problem_statements' THEN
            v_sanitized := jsonb_build_object(
                'problem_id', v_src->'problem_id',
                'revision', v_src->'revision',
                'title', v_src->'title',
                'difficulty', v_src->'difficulty',
                'tags', v_src->'tags',
                'public_at', v_src->'public_at',
                'publication_order', v_src->'publication_order'
            );
        WHEN 'codenexus_v2_public_catalog' THEN
            v_sanitized := jsonb_build_object(
                'problem_id', v_src->'problem_id',
                'revision', v_src->'revision',
                'title', v_src->'title',
                'difficulty', v_src->'difficulty',
                'tags', v_src->'tags'
            );
        WHEN 'codenexus_v2_legacy_problem_grants' THEN
            v_sanitized := jsonb_build_object(
                'problem_id', v_src->'problem_id',
                'revision', v_src->'revision',
                'teacher_id', v_src->'teacher_id'
            );
        WHEN 'codenexus_v2_submissions' THEN
            v_sanitized := jsonb_build_object(
                'id', v_src->'id',
                'learner_id', v_src->'learner_id',
                'problem_id', v_src->'problem_id',
                'revision', v_src->'revision',
                'language', v_src->'language',
                'class_id', v_src->'class_id',
                'assignment_id', v_src->'assignment_id',
                'contest_id', v_src->'contest_id',
                'received_at', v_src->'received_at',
                'created_at_ts', v_src->'created_at_ts'
            );
        WHEN 'codenexus_v2_tasks', 'codenexus_v2_cpp_tasks' THEN
            v_sanitized := jsonb_build_object(
                'submission_id', v_src->'submission_id',
                'attempt', v_src->'attempt',
                'result', v_src->'result',
                'partial_score', v_src->'partial_score'
            );
        WHEN 'codenexus_v2_legacy_receipts' THEN
            v_sanitized := jsonb_build_object(
                'instance', v_src->'instance',
                'source_id', v_src->'source_id',
                'owner', v_src->'owner',
                'problem_id', v_src->'problem_id',
                'submitted_at', v_src->'submitted_at',
                'language', v_src->'language',
                'status', v_src->'status',
                'source_score', v_src->'source_score',
                'confirmed_public_ac', v_src->'confirmed_public_ac'
            );
        WHEN 'codenexus_v2_contests' THEN
            v_sanitized := jsonb_build_object(
                'contest_id', v_src->'contest_id',
                'title', v_src->'title'
            );
        WHEN 'codenexus_v2_contest_ratings' THEN
            v_sanitized := v_src;
        WHEN 'codenexus_v2_contest_rating_history' THEN
            v_sanitized := v_src;
        ELSE
            RETURN NULL;
    END CASE;

    v_row := CASE WHEN TG_OP = 'DELETE' THEN NULL ELSE v_sanitized END;
    v_old := CASE WHEN TG_OP = 'DELETE' THEN v_sanitized ELSE NULL END;

    INSERT INTO public.codenexus_v2_domain_outbox (stream_name, event_type, entity_key, payload)
    VALUES (
        'codenexus:events:core',
        'domain.row_changed.v1',
        TG_TABLE_NAME,
        jsonb_build_object(
            'source_domain', 'core',
            'table', TG_TABLE_NAME,
            'op', v_op,
            'row', v_row,
            'old', v_old
        )
    );

    -- Single-DB dev/fixture synchronous mirror (no-op in isolated 4-DB cluster mode where
    -- foreign domain projection tables do not exist in codenexus_core DB).
    IF NOT v_sync THEN
        RETURN NULL;
    END IF;

    IF TG_TABLE_NAME = 'codenexus_v2_accounts' THEN
        IF to_regclass('public.codenexus_v2_community_proj_accounts') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_community_proj_accounts WHERE id = OLD.id;
            ELSE
                INSERT INTO public.codenexus_v2_community_proj_accounts (id, role, enabled)
                VALUES (NEW.id, NEW.role, NEW.enabled)
                ON CONFLICT (id) DO UPDATE SET role = EXCLUDED.role, enabled = EXCLUDED.enabled;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_learning_proj_accounts') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_learning_proj_accounts WHERE id = OLD.id;
            ELSE
                INSERT INTO public.codenexus_v2_learning_proj_accounts (id, role, enabled)
                VALUES (NEW.id, NEW.role, NEW.enabled)
                ON CONFLICT (id) DO UPDATE SET role = EXCLUDED.role, enabled = EXCLUDED.enabled;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_teaching_proj_accounts') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_teaching_proj_accounts WHERE id = OLD.id;
            ELSE
                INSERT INTO public.codenexus_v2_teaching_proj_accounts (id, role, enabled)
                VALUES (NEW.id, NEW.role, NEW.enabled)
                ON CONFLICT (id) DO UPDATE SET role = EXCLUDED.role, enabled = EXCLUDED.enabled;
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_practice_ranking_names' THEN
        IF to_regclass('public.codenexus_v2_community_proj_ranking_names') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_community_proj_ranking_names WHERE account_id = OLD.account_id;
            ELSE
                INSERT INTO public.codenexus_v2_community_proj_ranking_names (account_id, display_name)
                VALUES (NEW.account_id, NEW.display_name)
                ON CONFLICT (account_id) DO UPDATE SET display_name = EXCLUDED.display_name;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_learning_proj_ranking_names') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_learning_proj_ranking_names WHERE account_id = OLD.account_id;
            ELSE
                INSERT INTO public.codenexus_v2_learning_proj_ranking_names (account_id, display_name)
                VALUES (NEW.account_id, NEW.display_name)
                ON CONFLICT (account_id) DO UPDATE SET display_name = EXCLUDED.display_name;
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_site_operators' THEN
        IF to_regclass('public.codenexus_v2_community_proj_site_operators') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_community_proj_site_operators WHERE teacher_id = OLD.teacher_id;
            ELSE
                INSERT INTO public.codenexus_v2_community_proj_site_operators (teacher_id) VALUES (NEW.teacher_id) ON CONFLICT DO NOTHING;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_learning_proj_site_operators') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_learning_proj_site_operators WHERE teacher_id = OLD.teacher_id;
            ELSE
                INSERT INTO public.codenexus_v2_learning_proj_site_operators (teacher_id) VALUES (NEW.teacher_id) ON CONFLICT DO NOTHING;
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_school_admins' THEN
        IF to_regclass('public.codenexus_v2_community_proj_school_admins') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_community_proj_school_admins WHERE school_id = OLD.school_id AND teacher_id = OLD.teacher_id;
            ELSE
                INSERT INTO public.codenexus_v2_community_proj_school_admins (school_id, teacher_id) VALUES (NEW.school_id, NEW.teacher_id) ON CONFLICT DO NOTHING;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_teaching_proj_school_admins') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_teaching_proj_school_admins WHERE school_id = OLD.school_id AND teacher_id = OLD.teacher_id;
            ELSE
                INSERT INTO public.codenexus_v2_teaching_proj_school_admins (school_id, teacher_id) VALUES (NEW.school_id, NEW.teacher_id) ON CONFLICT DO NOTHING;
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_problem_versions' THEN
        IF to_regclass('public.codenexus_v2_teaching_proj_problem_versions') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_teaching_proj_problem_versions WHERE problem_id = OLD.problem_id AND revision = OLD.revision;
            ELSE
                INSERT INTO public.codenexus_v2_teaching_proj_problem_versions (problem_id, revision) VALUES (NEW.problem_id, NEW.revision) ON CONFLICT DO NOTHING;
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_problem_authors' THEN
        IF to_regclass('public.codenexus_v2_community_proj_problem_authors') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_community_proj_problem_authors WHERE problem_id = OLD.problem_id;
            ELSE
                INSERT INTO public.codenexus_v2_community_proj_problem_authors (problem_id, teacher_id) VALUES (NEW.problem_id, NEW.teacher_id)
                ON CONFLICT (problem_id) DO UPDATE SET teacher_id = EXCLUDED.teacher_id;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_learning_proj_problem_authors') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_learning_proj_problem_authors WHERE problem_id = OLD.problem_id;
            ELSE
                INSERT INTO public.codenexus_v2_learning_proj_problem_authors (problem_id, teacher_id) VALUES (NEW.problem_id, NEW.teacher_id)
                ON CONFLICT (problem_id) DO UPDATE SET teacher_id = EXCLUDED.teacher_id;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_teaching_proj_problem_authors') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_teaching_proj_problem_authors WHERE problem_id = OLD.problem_id;
            ELSE
                INSERT INTO public.codenexus_v2_teaching_proj_problem_authors (problem_id, teacher_id) VALUES (NEW.problem_id, NEW.teacher_id)
                ON CONFLICT (problem_id) DO UPDATE SET teacher_id = EXCLUDED.teacher_id;
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_problem_statements' THEN
        IF to_regclass('public.codenexus_v2_community_proj_problem_statements') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_community_proj_problem_statements WHERE problem_id = OLD.problem_id AND revision = OLD.revision;
            ELSE
                INSERT INTO public.codenexus_v2_community_proj_problem_statements (problem_id, revision, title, difficulty, tags, public_at, publication_order)
                VALUES (NEW.problem_id, NEW.revision, NEW.title, NEW.difficulty, NEW.tags, NEW.public_at, NEW.publication_order)
                ON CONFLICT (problem_id, revision) DO UPDATE SET title = EXCLUDED.title, difficulty = EXCLUDED.difficulty, tags = EXCLUDED.tags, public_at = EXCLUDED.public_at, publication_order = EXCLUDED.publication_order;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_learning_proj_problem_statements') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_learning_proj_problem_statements WHERE problem_id = OLD.problem_id AND revision = OLD.revision;
            ELSE
                INSERT INTO public.codenexus_v2_learning_proj_problem_statements (problem_id, revision, title, difficulty, tags, public_at, publication_order)
                VALUES (NEW.problem_id, NEW.revision, NEW.title, NEW.difficulty, NEW.tags, NEW.public_at, NEW.publication_order)
                ON CONFLICT (problem_id, revision) DO UPDATE SET title = EXCLUDED.title, difficulty = EXCLUDED.difficulty, tags = EXCLUDED.tags, public_at = EXCLUDED.public_at, publication_order = EXCLUDED.publication_order;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_teaching_proj_problem_statements') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_teaching_proj_problem_statements WHERE problem_id = OLD.problem_id AND revision = OLD.revision;
            ELSE
                INSERT INTO public.codenexus_v2_teaching_proj_problem_statements (problem_id, revision, public_at, publication_order)
                VALUES (NEW.problem_id, NEW.revision, NEW.public_at, NEW.publication_order)
                ON CONFLICT (problem_id, revision) DO UPDATE SET public_at = EXCLUDED.public_at, publication_order = EXCLUDED.publication_order;
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_public_catalog' THEN
        IF to_regclass('public.codenexus_v2_community_proj_public_catalog') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_community_proj_public_catalog WHERE problem_id = OLD.problem_id;
            ELSE
                INSERT INTO public.codenexus_v2_community_proj_public_catalog (problem_id, revision, title, difficulty, tags)
                VALUES (NEW.problem_id, NEW.revision, NEW.title, NEW.difficulty, NEW.tags)
                ON CONFLICT (problem_id) DO UPDATE SET revision = EXCLUDED.revision, title = EXCLUDED.title, difficulty = EXCLUDED.difficulty, tags = EXCLUDED.tags;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_learning_proj_public_catalog') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_learning_proj_public_catalog WHERE problem_id = OLD.problem_id;
            ELSE
                INSERT INTO public.codenexus_v2_learning_proj_public_catalog (problem_id, revision, title, difficulty, tags)
                VALUES (NEW.problem_id, NEW.revision, NEW.title, NEW.difficulty, NEW.tags)
                ON CONFLICT (problem_id) DO UPDATE SET revision = EXCLUDED.revision, title = EXCLUDED.title, difficulty = EXCLUDED.difficulty, tags = EXCLUDED.tags;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_teaching_proj_public_catalog') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_teaching_proj_public_catalog WHERE problem_id = OLD.problem_id;
            ELSE
                INSERT INTO public.codenexus_v2_teaching_proj_public_catalog (problem_id, revision)
                VALUES (NEW.problem_id, NEW.revision)
                ON CONFLICT (problem_id) DO UPDATE SET revision = EXCLUDED.revision;
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_legacy_problem_grants' THEN
        IF to_regclass('public.codenexus_v2_teaching_proj_legacy_problem_grants') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_teaching_proj_legacy_problem_grants WHERE problem_id = OLD.problem_id AND revision = OLD.revision AND teacher_id = OLD.teacher_id;
            ELSE
                INSERT INTO public.codenexus_v2_teaching_proj_legacy_problem_grants (problem_id, revision, teacher_id)
                VALUES (NEW.problem_id, NEW.revision, NEW.teacher_id) ON CONFLICT DO NOTHING;
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_submissions' THEN
        IF to_regclass('public.codenexus_v2_community_proj_submissions') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_community_proj_submissions WHERE id = OLD.id;
            ELSE
                INSERT INTO public.codenexus_v2_community_proj_submissions (id, learner_id, problem_id, language, class_id, contest_id, received_at)
                VALUES (NEW.id, NEW.learner_id, NEW.problem_id, NEW.language, NEW.class_id, NEW.contest_id, NEW.received_at)
                ON CONFLICT (id) DO UPDATE SET learner_id = EXCLUDED.learner_id, problem_id = EXCLUDED.problem_id, language = EXCLUDED.language, class_id = EXCLUDED.class_id, contest_id = EXCLUDED.contest_id, received_at = EXCLUDED.received_at;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_learning_proj_submissions') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_learning_proj_submissions WHERE id = OLD.id;
            ELSE
                INSERT INTO public.codenexus_v2_learning_proj_submissions (id, learner_id, problem_id, revision, language, class_id, assignment_id, contest_id, received_at)
                VALUES (NEW.id, NEW.learner_id, NEW.problem_id, NEW.revision, NEW.language, NEW.class_id, NEW.assignment_id, NEW.contest_id, NEW.received_at)
                ON CONFLICT (id) DO UPDATE SET learner_id = EXCLUDED.learner_id, problem_id = EXCLUDED.problem_id, revision = EXCLUDED.revision, language = EXCLUDED.language, class_id = EXCLUDED.class_id, assignment_id = EXCLUDED.assignment_id, contest_id = EXCLUDED.contest_id, received_at = EXCLUDED.received_at;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_teaching_proj_submissions') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_teaching_proj_submissions WHERE id = OLD.id;
            ELSE
                INSERT INTO public.codenexus_v2_teaching_proj_submissions (id, learner_id, problem_id, revision, language, class_id, assignment_id, received_at, created_at_ts)
                VALUES (NEW.id, NEW.learner_id, NEW.problem_id, NEW.revision, NEW.language, NEW.class_id, NEW.assignment_id, NEW.received_at, NEW.created_at_ts)
                ON CONFLICT (id) DO UPDATE SET learner_id = EXCLUDED.learner_id, problem_id = EXCLUDED.problem_id, revision = EXCLUDED.revision, language = EXCLUDED.language, class_id = EXCLUDED.class_id, assignment_id = EXCLUDED.assignment_id, received_at = EXCLUDED.received_at, created_at_ts = EXCLUDED.created_at_ts;
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME IN ('codenexus_v2_tasks', 'codenexus_v2_cpp_tasks') AND TG_OP <> 'DELETE' THEN
        IF to_regclass('public.codenexus_v2_community_proj_submissions') IS NOT NULL THEN
            UPDATE public.codenexus_v2_community_proj_submissions
            SET result = NEW.result,
                score_basis_points = CASE WHEN NEW.result IS NULL OR NEW.result = '"system_error"'::jsonb THEN NULL
                                          WHEN NEW.result = '"accepted"'::jsonb THEN 10000
                                          ELSE COALESCE(NEW.partial_score, 0) END
            WHERE id = NEW.submission_id;
        END IF;
        IF to_regclass('public.codenexus_v2_learning_proj_submissions') IS NOT NULL THEN
            UPDATE public.codenexus_v2_learning_proj_submissions
            SET attempt = NEW.attempt,
                result = NEW.result,
                score_basis_points = CASE WHEN NEW.result IS NULL OR NEW.result = '"system_error"'::jsonb THEN NULL
                                          WHEN NEW.result = '"accepted"'::jsonb THEN 10000
                                          ELSE COALESCE(NEW.partial_score, 0) END
            WHERE id = NEW.submission_id;
        END IF;
        IF to_regclass('public.codenexus_v2_teaching_proj_submissions') IS NOT NULL THEN
            UPDATE public.codenexus_v2_teaching_proj_submissions
            SET result = NEW.result,
                partial_score = NEW.partial_score
            WHERE id = NEW.submission_id;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_legacy_receipts' THEN
        IF to_regclass('public.codenexus_v2_community_proj_legacy_receipts') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_community_proj_legacy_receipts WHERE instance = OLD.instance AND source_id = OLD.source_id;
            ELSE
                INSERT INTO public.codenexus_v2_community_proj_legacy_receipts (instance, source_id, owner, problem_id, confirmed_public_ac)
                VALUES (NEW.instance, NEW.source_id, NEW.owner, NEW.problem_id, NEW.confirmed_public_ac)
                ON CONFLICT (instance, source_id) DO UPDATE SET confirmed_public_ac = EXCLUDED.confirmed_public_ac;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_learning_proj_legacy_receipts') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_learning_proj_legacy_receipts WHERE instance = OLD.instance AND source_id = OLD.source_id;
            ELSE
                INSERT INTO public.codenexus_v2_learning_proj_legacy_receipts
                    (instance, source_id, owner, problem_id, submitted_at, language, status, source_score, confirmed_public_ac)
                VALUES (NEW.instance, NEW.source_id, NEW.owner, NEW.problem_id, NEW.submitted_at, NEW.language, NEW.status, NEW.source_score, NEW.confirmed_public_ac)
                ON CONFLICT (instance, source_id) DO UPDATE SET confirmed_public_ac = EXCLUDED.confirmed_public_ac, status = EXCLUDED.status, source_score = EXCLUDED.source_score;
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_contests' THEN
        IF to_regclass('public.codenexus_v2_community_proj_contests') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_community_proj_contests WHERE contest_id = OLD.contest_id;
            ELSE
                INSERT INTO public.codenexus_v2_community_proj_contests (contest_id, title) VALUES (NEW.contest_id, NEW.title)
                ON CONFLICT (contest_id) DO UPDATE SET title = EXCLUDED.title;
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_contest_ratings' THEN
        IF to_regclass('public.codenexus_v2_learning_proj_contest_ratings') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_learning_proj_contest_ratings WHERE account_id = OLD.account_id;
            ELSE
                INSERT INTO public.codenexus_v2_learning_proj_contest_ratings
                    (account_id, rating, max_rating, contests_rated, last_delta, last_contest_id, updated_at)
                VALUES (NEW.account_id, NEW.rating, NEW.max_rating, NEW.contests_rated, NEW.last_delta, NEW.last_contest_id, NEW.updated_at)
                ON CONFLICT (account_id) DO UPDATE SET
                    rating = EXCLUDED.rating, max_rating = EXCLUDED.max_rating, contests_rated = EXCLUDED.contests_rated,
                    last_delta = EXCLUDED.last_delta, last_contest_id = EXCLUDED.last_contest_id, updated_at = EXCLUDED.updated_at;
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_contest_rating_history' THEN
        IF to_regclass('public.codenexus_v2_community_proj_contest_rating_history') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_community_proj_contest_rating_history WHERE contest_id = OLD.contest_id AND account_id = OLD.account_id;
            ELSE
                INSERT INTO public.codenexus_v2_community_proj_contest_rating_history
                    (contest_id, account_id, rank, rating_before, rating_after, delta, performance, settled_at)
                VALUES (NEW.contest_id, NEW.account_id, NEW.rank, NEW.rating_before, NEW.rating_after, NEW.delta, NEW.performance, NEW.settled_at)
                ON CONFLICT (contest_id, account_id) DO UPDATE SET
                    rank = EXCLUDED.rank, rating_before = EXCLUDED.rating_before, rating_after = EXCLUDED.rating_after,
                    delta = EXCLUDED.delta, performance = EXCLUDED.performance, settled_at = EXCLUDED.settled_at;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_learning_proj_contest_rating_history') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_learning_proj_contest_rating_history WHERE contest_id = OLD.contest_id AND account_id = OLD.account_id;
            ELSE
                INSERT INTO public.codenexus_v2_learning_proj_contest_rating_history
                    (contest_id, account_id, rank, rating_before, rating_after, delta, performance, settled_at)
                VALUES (NEW.contest_id, NEW.account_id, NEW.rank, NEW.rating_before, NEW.rating_after, NEW.delta, NEW.performance, NEW.settled_at)
                ON CONFLICT (contest_id, account_id) DO UPDATE SET
                    rank = EXCLUDED.rank, rating_before = EXCLUDED.rating_before, rating_after = EXCLUDED.rating_after,
                    delta = EXCLUDED.delta, performance = EXCLUDED.performance, settled_at = EXCLUDED.settled_at;
            END IF;
        END IF;
    END IF;
    RETURN NULL;
END;
$$;

DO $$
DECLARE tbl text;
BEGIN
    FOREACH tbl IN ARRAY ARRAY[
        'codenexus_v2_accounts',
        'codenexus_v2_practice_ranking_names',
        'codenexus_v2_site_operators',
        'codenexus_v2_school_admins',
        'codenexus_v2_problem_versions',
        'codenexus_v2_problem_authors',
        'codenexus_v2_problem_statements',
        'codenexus_v2_public_catalog',
        'codenexus_v2_legacy_problem_grants',
        'codenexus_v2_submissions',
        'codenexus_v2_tasks',
        'codenexus_v2_cpp_tasks',
        'codenexus_v2_legacy_receipts',
        'codenexus_v2_contests',
        'codenexus_v2_contest_ratings',
        'codenexus_v2_contest_rating_history'
    ] LOOP
        IF to_regclass(format('public.%I', tbl)) IS NOT NULL THEN
            EXECUTE format('DROP TRIGGER IF EXISTS %I ON public.%I', tbl || '_cdc', tbl);
            EXECUTE format(
                'CREATE TRIGGER %I AFTER INSERT OR UPDATE OR DELETE ON public.%I FOR EACH ROW EXECUTE FUNCTION public.codenexus_v2_core_capture_outbox()',
                tbl || '_cdc', tbl
            );
        END IF;
    END LOOP;
END $$;

-- Least-privilege grants for Core projections, domain outbox, and Events relay/consumer.
DO $$
DECLARE
    tbl text;
    r text;
    seq text;
    core_proj_tables text[] := ARRAY[
        'codenexus_v2_core_proj_announcements',
        'codenexus_v2_core_proj_content_reports',
        'codenexus_v2_core_proj_school_rosters',
        'codenexus_v2_core_proj_homework',
        'codenexus_v2_core_proj_assignments',
        'codenexus_v2_core_proj_assignment_extensions',
        'codenexus_v2_core_proj_assignment_revisions',
        'codenexus_v2_core_proj_grade_appeals',
        'codenexus_v2_core_proj_class_tiers'
    ];
BEGIN
    -- Revoke any broad pre-existing grants on newly introduced Core isolation tables.
    FOREACH r IN ARRAY ARRAY[
        'codenexus_core', 'codenexus_web', 'codenexus_worker', 'codenexus_status',
        'codenexus_samples', 'codenexus_community', 'codenexus_learning',
        'codenexus_teaching', 'codenexus_events'
    ] LOOP
        IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = r) THEN
            FOREACH tbl IN ARRAY core_proj_tables || ARRAY['codenexus_v2_domain_outbox', 'codenexus_v2_core_consumed_events'] LOOP
                IF to_regclass(format('public.%I', tbl)) IS NOT NULL THEN
                    EXECUTE format('REVOKE ALL PRIVILEGES ON TABLE public.%I FROM %I', tbl, r);
                END IF;
            END LOOP;
        END IF;
    END LOOP;

    -- Core runtime readers: SELECT only on Core local projection tables.
    FOREACH r IN ARRAY ARRAY['codenexus_core', 'codenexus_web', 'codenexus_worker', 'codenexus_status', 'codenexus_samples'] LOOP
        IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = r) THEN
            FOREACH tbl IN ARRAY core_proj_tables LOOP
                IF to_regclass(format('public.%I', tbl)) IS NOT NULL THEN
                    EXECUTE format('GRANT SELECT ON TABLE public.%I TO %I', tbl, r);
                END IF;
            END LOOP;
        END IF;
    END LOOP;

    -- Core/Worker/Status: INSERT-only on codenexus_v2_domain_outbox.
    FOREACH r IN ARRAY ARRAY['codenexus_core', 'codenexus_web', 'codenexus_worker', 'codenexus_status'] LOOP
        IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = r) THEN
            EXECUTE format('GRANT INSERT ON TABLE public.codenexus_v2_domain_outbox TO %I', r);
            FOR seq IN
                SELECT sequence.relname
                FROM pg_catalog.pg_class AS sequence
                JOIN pg_catalog.pg_depend AS dependency ON dependency.objid = sequence.oid
                WHERE sequence.relkind = 'S'
                  AND dependency.refobjid = to_regclass('public.codenexus_v2_domain_outbox')
                  AND dependency.deptype IN ('a', 'i')
            LOOP
                EXECUTE format('GRANT USAGE, SELECT ON SEQUENCE public.%I TO %I', seq, r);
            END LOOP;
        END IF;
    END LOOP;

    -- Events daemon: sole writer on Core projection tables + core_consumed_events,
    -- and consumer/relay on outbox, domain_outbox, and notification_outbox.
    IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_events') THEN
        EXECUTE format('GRANT CONNECT ON DATABASE %I TO codenexus_events', current_database());
        EXECUTE 'GRANT USAGE ON SCHEMA public TO codenexus_events';
        EXECUTE 'GRANT SELECT, UPDATE, DELETE ON TABLE public.codenexus_v2_domain_outbox TO codenexus_events';
        EXECUTE 'GRANT SELECT, UPDATE, DELETE ON TABLE public.codenexus_v2_notification_outbox TO codenexus_events';
        EXECUTE 'GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE public.codenexus_v2_core_consumed_events TO codenexus_events';
        FOREACH tbl IN ARRAY ARRAY[
            'codenexus_v2_core_proj_announcements',
            'codenexus_v2_core_proj_content_reports',
            'codenexus_v2_core_proj_school_rosters',
            'codenexus_v2_core_proj_homework',
            'codenexus_v2_core_proj_assignments',
            'codenexus_v2_core_proj_assignment_extensions',
            'codenexus_v2_core_proj_assignment_revisions',
            'codenexus_v2_core_proj_grade_appeals',
            'codenexus_v2_core_proj_class_tiers'
        ] LOOP
            IF to_regclass(format('public.%I', tbl)) IS NOT NULL THEN
                EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE public.%I TO codenexus_events', tbl);
            END IF;
        END LOOP;
    END IF;
END $$;
