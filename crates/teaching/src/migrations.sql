-- Independent logical database schema for `codenexus_teaching` (version 1).
-- Zero cross-database foreign keys or queries to Core, Community, or Learning tables.

CREATE TABLE IF NOT EXISTS public.codenexus_v2_school_rosters (
    school_id TEXT NOT NULL CHECK (school_id <> ''),
    academic_year BIGINT NOT NULL CHECK (academic_year BETWEEN 1 AND 4294967295),
    grade SMALLINT NOT NULL CHECK (grade BETWEEN 10 AND 12),
    publication TEXT NOT NULL CHECK (publication IN ('initialize', 'regroup', 'promote')),
    classes JSONB NOT NULL CHECK (jsonb_typeof(classes) = 'array'),
    PRIMARY KEY (school_id, academic_year, grade)
);
CREATE INDEX IF NOT EXISTS codenexus_v2_school_roster_member_idx
    ON public.codenexus_v2_school_rosters USING gin (classes jsonb_path_ops);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_homework (
    class_id TEXT NOT NULL,
    homework_id TEXT NOT NULL,
    creator_id TEXT NOT NULL,
    definition JSONB NOT NULL,
    students TEXT[],
    teachers TEXT[],
    target_tiers TEXT[] DEFAULT NULL,
    PRIMARY KEY (class_id, homework_id),
    CHECK ((students IS NULL) = (teachers IS NULL))
);
ALTER TABLE public.codenexus_v2_homework
    ADD COLUMN IF NOT EXISTS target_tiers TEXT[] DEFAULT NULL;
CREATE INDEX IF NOT EXISTS codenexus_v2_homework_class_c
    ON public.codenexus_v2_homework (class_id, homework_id COLLATE "C");
CREATE INDEX IF NOT EXISTS codenexus_v2_homework_students_gin
    ON public.codenexus_v2_homework USING gin (students) WHERE students IS NOT NULL;
CREATE INDEX IF NOT EXISTS codenexus_v2_homework_teachers_gin
    ON public.codenexus_v2_homework USING gin (teachers) WHERE teachers IS NOT NULL;

CREATE TABLE IF NOT EXISTS public.codenexus_v2_assignments (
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
    target_tiers TEXT[] DEFAULT NULL,
    PRIMARY KEY (class_id, assignment_id),
    UNIQUE (class_id, assignment_id, problem_id, revision),
    FOREIGN KEY (class_id, homework_id)
        REFERENCES public.codenexus_v2_homework (class_id, homework_id),
    CHECK ((homework_id IS NULL AND homework_position IS NULL)
        OR (homework_id IS NOT NULL AND homework_position IS NOT NULL
            AND homework_position BETWEEN 1 AND 100))
);
CREATE UNIQUE INDEX IF NOT EXISTS codenexus_v2_assignment_homework_idx
    ON public.codenexus_v2_assignments (class_id, homework_id, homework_position)
    WHERE homework_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS codenexus_v2_assignments_class_c
    ON public.codenexus_v2_assignments (class_id, assignment_id COLLATE "C")
    WHERE homework_id IS NULL;
CREATE INDEX IF NOT EXISTS codenexus_v2_assignments_students_gin
    ON public.codenexus_v2_assignments USING gin (students);
CREATE INDEX IF NOT EXISTS codenexus_v2_assignments_teachers_gin
    ON public.codenexus_v2_assignments USING gin (teachers);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_code_annotations (
    id BIGSERIAL PRIMARY KEY,
    class_id TEXT NOT NULL,
    assignment_id TEXT NOT NULL,
    submission_id TEXT NOT NULL,
    line_number INTEGER NOT NULL CHECK (line_number > 0 AND line_number <= 100000),
    author_id TEXT NOT NULL,
    body TEXT NOT NULL,
    created_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    updated_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    FOREIGN KEY (class_id, assignment_id)
        REFERENCES public.codenexus_v2_assignments (class_id, assignment_id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS codenexus_v2_code_annotations_sub_idx
    ON public.codenexus_v2_code_annotations (submission_id, line_number, id);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_assignment_revisions (
    class_id TEXT NOT NULL,
    assignment_id TEXT NOT NULL,
    learner_id TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('required', 'submitted', 'approved', 'rejected')),
    teacher_note TEXT NOT NULL DEFAULT '',
    revision_submission_id TEXT,
    requested_by TEXT NOT NULL,
    requested_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    submitted_at BIGINT,
    reviewed_by TEXT,
    reviewed_at BIGINT,
    opened_at_ts TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (class_id, assignment_id, learner_id),
    FOREIGN KEY (class_id, assignment_id)
        REFERENCES public.codenexus_v2_assignments (class_id, assignment_id) ON DELETE CASCADE
);
ALTER TABLE public.codenexus_v2_assignment_revisions
    ADD COLUMN IF NOT EXISTS opened_at_ts TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp();

CREATE TABLE IF NOT EXISTS public.codenexus_v2_assignment_extensions (
    class_id TEXT NOT NULL,
    assignment_id TEXT NOT NULL,
    learner_id TEXT NOT NULL,
    extended_deadline BIGINT NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    granted_by TEXT NOT NULL,
    granted_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    PRIMARY KEY (class_id, assignment_id, learner_id),
    FOREIGN KEY (class_id, assignment_id)
        REFERENCES public.codenexus_v2_assignments (class_id, assignment_id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_grade_appeals (
    id BIGSERIAL PRIMARY KEY,
    class_id TEXT NOT NULL,
    assignment_id TEXT NOT NULL,
    learner_id TEXT NOT NULL,
    submission_id TEXT,
    reason TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('open', 'approved', 'rejected')),
    override_score_bp INTEGER CHECK (override_score_bp IS NULL OR (override_score_bp >= 0 AND override_score_bp <= 10000)),
    teacher_reply TEXT NOT NULL DEFAULT '',
    handled_by TEXT,
    created_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    resolved_at BIGINT,
    FOREIGN KEY (class_id, assignment_id)
        REFERENCES public.codenexus_v2_assignments (class_id, assignment_id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS codenexus_v2_grade_appeals_assign_idx
    ON public.codenexus_v2_grade_appeals (class_id, assignment_id, created_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_class_tiers (
    class_id TEXT NOT NULL,
    learner_id TEXT NOT NULL,
    tier TEXT NOT NULL CHECK (tier IN ('foundation', 'standard', 'advanced')),
    updated_by TEXT NOT NULL,
    updated_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    PRIMARY KEY (class_id, learner_id)
);

-- Teaching transactional outboxes & consumer idempotency log
CREATE TABLE IF NOT EXISTS public.codenexus_v2_teaching_outbox (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    stream_name TEXT NOT NULL,
    event_type TEXT NOT NULL,
    entity_key TEXT NOT NULL,
    payload JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    published_at TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS codenexus_v2_teaching_outbox_pending_idx
    ON public.codenexus_v2_teaching_outbox (id)
    WHERE published_at IS NULL;

CREATE TABLE IF NOT EXISTS public.codenexus_v2_teaching_notification_outbox (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    recipient_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL DEFAULT '',
    link_hash TEXT NOT NULL DEFAULT '',
    created_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM clock_timestamp()))::bigint
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_teaching_consumed_events (
    event_id TEXT PRIMARY KEY,
    stream_name TEXT NOT NULL,
    event_type TEXT NOT NULL,
    consumed_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);

-- Teaching-local read-only projection tables (populated via Redis Streams from Core)
CREATE TABLE IF NOT EXISTS public.codenexus_v2_teaching_proj_accounts (
    id TEXT PRIMARY KEY,
    role TEXT NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT true
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_teaching_proj_school_admins (
    school_id TEXT NOT NULL,
    teacher_id TEXT NOT NULL,
    PRIMARY KEY (school_id, teacher_id)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_teaching_proj_problem_versions (
    problem_id TEXT NOT NULL,
    revision TEXT NOT NULL,
    PRIMARY KEY (problem_id, revision)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_teaching_proj_problem_authors (
    problem_id TEXT PRIMARY KEY,
    teacher_id TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_teaching_proj_problem_statements (
    problem_id TEXT NOT NULL,
    revision TEXT NOT NULL,
    public_at TIMESTAMPTZ,
    publication_order BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (problem_id, revision)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_teaching_proj_public_catalog (
    problem_id TEXT PRIMARY KEY,
    revision TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_teaching_proj_legacy_problem_grants (
    problem_id TEXT NOT NULL,
    revision TEXT NOT NULL,
    teacher_id TEXT NOT NULL,
    PRIMARY KEY (problem_id, revision, teacher_id)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_teaching_proj_submissions (
    id TEXT PRIMARY KEY,
    learner_id TEXT NOT NULL,
    problem_id TEXT NOT NULL,
    revision TEXT NOT NULL DEFAULT '',
    language TEXT NOT NULL DEFAULT 'python3',
    class_id TEXT,
    assignment_id TEXT,
    received_at BIGINT NOT NULL,
    created_at_ts TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    result JSONB,
    partial_score SMALLINT
);
CREATE INDEX IF NOT EXISTS codenexus_v2_teaching_proj_sub_assign_idx
    ON public.codenexus_v2_teaching_proj_submissions (class_id, assignment_id, learner_id)
    WHERE class_id IS NOT NULL;

CREATE OR REPLACE VIEW public.codenexus_v2_teaching_proj_visible_catalog AS
    SELECT c.problem_id, c.revision
    FROM public.codenexus_v2_teaching_proj_public_catalog c
    WHERE NOT EXISTS (
        SELECT 1 FROM public.codenexus_v2_teaching_proj_problem_authors a
        WHERE a.problem_id = c.problem_id
    )
    UNION ALL
    SELECT a.problem_id, v.revision
    FROM public.codenexus_v2_teaching_proj_problem_authors a
    CROSS JOIN LATERAL (
        SELECT s.revision
        FROM public.codenexus_v2_teaching_proj_problem_statements s
        WHERE s.problem_id = a.problem_id AND s.public_at <= statement_timestamp()
        ORDER BY s.public_at DESC, s.publication_order DESC
        LIMIT 1
    ) v;

-- CDC outbox trigger on all 8 Teaching tables replicated to Core, Community & Learning.
CREATE OR REPLACE FUNCTION public.codenexus_v2_teaching_capture_outbox()
RETURNS trigger
LANGUAGE plpgsql
SECURITY DEFINER
AS $$
DECLARE
    v_op TEXT := CASE WHEN TG_OP = 'DELETE' THEN 'DELETE' ELSE 'UPSERT' END;
    v_row JSONB := CASE WHEN TG_OP = 'DELETE' THEN NULL ELSE to_jsonb(NEW) END;
    v_old JSONB := CASE WHEN TG_OP = 'DELETE' THEN to_jsonb(OLD) ELSE NULL END;
    v_sync BOOLEAN := current_setting('codenexus.disable_in_db_sync', true) IS DISTINCT FROM '1';
BEGIN
    INSERT INTO public.codenexus_v2_teaching_outbox (stream_name, event_type, entity_key, payload)
    VALUES (
        'codenexus:events:teaching',
        'domain.row_changed.v1',
        TG_TABLE_NAME,
        jsonb_build_object(
            'source_domain', 'teaching',
            'table', TG_TABLE_NAME,
            'op', v_op,
            'row', v_row,
            'old', v_old
        )
    );

    -- Single-DB dev/fixture mirror (no-op in isolated 4-DB cluster mode).
    IF NOT v_sync THEN
        RETURN NULL;
    END IF;

    IF TG_TABLE_NAME = 'codenexus_v2_school_rosters' THEN
        IF to_regclass('public.codenexus_v2_core_proj_school_rosters') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_core_proj_school_rosters
                WHERE school_id = OLD.school_id AND academic_year = OLD.academic_year AND grade = OLD.grade;
            ELSE
                INSERT INTO public.codenexus_v2_core_proj_school_rosters (school_id, academic_year, grade, publication, classes)
                VALUES (NEW.school_id, NEW.academic_year, NEW.grade, NEW.publication, NEW.classes)
                ON CONFLICT (school_id, academic_year, grade) DO UPDATE SET publication = EXCLUDED.publication, classes = EXCLUDED.classes;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_community_proj_school_rosters') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_community_proj_school_rosters
                WHERE school_id = OLD.school_id AND academic_year = OLD.academic_year AND grade = OLD.grade;
            ELSE
                INSERT INTO public.codenexus_v2_community_proj_school_rosters (school_id, academic_year, grade, publication, classes)
                VALUES (NEW.school_id, NEW.academic_year, NEW.grade, NEW.publication, NEW.classes)
                ON CONFLICT (school_id, academic_year, grade) DO UPDATE SET publication = EXCLUDED.publication, classes = EXCLUDED.classes;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_learning_proj_school_rosters') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_learning_proj_school_rosters
                WHERE school_id = OLD.school_id AND academic_year = OLD.academic_year AND grade = OLD.grade;
            ELSE
                INSERT INTO public.codenexus_v2_learning_proj_school_rosters (school_id, academic_year, grade, publication, classes)
                VALUES (NEW.school_id, NEW.academic_year, NEW.grade, NEW.publication, NEW.classes)
                ON CONFLICT (school_id, academic_year, grade) DO UPDATE SET publication = EXCLUDED.publication, classes = EXCLUDED.classes;
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_homework' AND to_regclass('public.codenexus_v2_core_proj_homework') IS NOT NULL THEN
        IF TG_OP = 'DELETE' THEN
            DELETE FROM public.codenexus_v2_core_proj_homework WHERE class_id = OLD.class_id AND homework_id = OLD.homework_id;
        ELSE
            INSERT INTO public.codenexus_v2_core_proj_homework (class_id, homework_id, creator_id, definition, students, teachers, target_tiers)
            VALUES (NEW.class_id, NEW.homework_id, NEW.creator_id, NEW.definition, NEW.students, NEW.teachers, NEW.target_tiers)
            ON CONFLICT (class_id, homework_id) DO UPDATE SET definition = EXCLUDED.definition, students = EXCLUDED.students, teachers = EXCLUDED.teachers, target_tiers = EXCLUDED.target_tiers;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_assignments' THEN
        IF to_regclass('public.codenexus_v2_core_proj_assignments') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_core_proj_assignments WHERE class_id = OLD.class_id AND assignment_id = OLD.assignment_id;
            ELSE
                INSERT INTO public.codenexus_v2_core_proj_assignments
                    (class_id, assignment_id, problem_id, revision, deadline, students, teachers, homework_id, homework_position, allow_late, target_tiers)
                VALUES (NEW.class_id, NEW.assignment_id, NEW.problem_id, NEW.revision, NEW.deadline, NEW.students, NEW.teachers, NEW.homework_id, NEW.homework_position, NEW.allow_late, NEW.target_tiers)
                ON CONFLICT (class_id, assignment_id) DO UPDATE SET
                    problem_id = EXCLUDED.problem_id, revision = EXCLUDED.revision, deadline = EXCLUDED.deadline,
                    students = EXCLUDED.students, teachers = EXCLUDED.teachers, homework_id = EXCLUDED.homework_id,
                    homework_position = EXCLUDED.homework_position, allow_late = EXCLUDED.allow_late, target_tiers = EXCLUDED.target_tiers;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_learning_proj_assignments') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_learning_proj_assignments WHERE class_id = OLD.class_id AND assignment_id = OLD.assignment_id;
            ELSE
                INSERT INTO public.codenexus_v2_learning_proj_assignments
                    (class_id, assignment_id, problem_id, revision, deadline, students, teachers)
                VALUES (NEW.class_id, NEW.assignment_id, NEW.problem_id, NEW.revision, NEW.deadline, NEW.students, NEW.teachers)
                ON CONFLICT (class_id, assignment_id) DO UPDATE SET
                    problem_id = EXCLUDED.problem_id, revision = EXCLUDED.revision, deadline = EXCLUDED.deadline,
                    students = EXCLUDED.students, teachers = EXCLUDED.teachers;
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_assignment_extensions' THEN
        IF to_regclass('public.codenexus_v2_core_proj_assignment_extensions') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_core_proj_assignment_extensions WHERE class_id = OLD.class_id AND assignment_id = OLD.assignment_id AND learner_id = OLD.learner_id;
            ELSE
                INSERT INTO public.codenexus_v2_core_proj_assignment_extensions
                    (class_id, assignment_id, learner_id, extended_deadline, reason, granted_by, granted_at)
                VALUES (NEW.class_id, NEW.assignment_id, NEW.learner_id, NEW.extended_deadline, NEW.reason, NEW.granted_by, NEW.granted_at)
                ON CONFLICT (class_id, assignment_id, learner_id) DO UPDATE SET
                    extended_deadline = EXCLUDED.extended_deadline, reason = EXCLUDED.reason, granted_by = EXCLUDED.granted_by, granted_at = EXCLUDED.granted_at;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_learning_proj_assignment_extensions') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_learning_proj_assignment_extensions WHERE class_id = OLD.class_id AND assignment_id = OLD.assignment_id AND learner_id = OLD.learner_id;
            ELSE
                INSERT INTO public.codenexus_v2_learning_proj_assignment_extensions (class_id, assignment_id, learner_id, extended_deadline)
                VALUES (NEW.class_id, NEW.assignment_id, NEW.learner_id, NEW.extended_deadline)
                ON CONFLICT (class_id, assignment_id, learner_id) DO UPDATE SET extended_deadline = EXCLUDED.extended_deadline;
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_assignment_revisions' THEN
        IF to_regclass('public.codenexus_v2_core_proj_assignment_revisions') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_core_proj_assignment_revisions WHERE class_id = OLD.class_id AND assignment_id = OLD.assignment_id AND learner_id = OLD.learner_id;
            ELSE
                INSERT INTO public.codenexus_v2_core_proj_assignment_revisions
                    (class_id, assignment_id, learner_id, status, teacher_note, revision_submission_id, requested_by, requested_at, submitted_at, reviewed_by, reviewed_at, opened_at_ts)
                VALUES (NEW.class_id, NEW.assignment_id, NEW.learner_id, NEW.status, NEW.teacher_note, NEW.revision_submission_id, NEW.requested_by, NEW.requested_at, NEW.submitted_at, NEW.reviewed_by, NEW.reviewed_at, NEW.opened_at_ts)
                ON CONFLICT (class_id, assignment_id, learner_id) DO UPDATE SET
                    status = EXCLUDED.status, teacher_note = EXCLUDED.teacher_note, revision_submission_id = EXCLUDED.revision_submission_id,
                    requested_by = EXCLUDED.requested_by, requested_at = EXCLUDED.requested_at, submitted_at = EXCLUDED.submitted_at,
                    reviewed_by = EXCLUDED.reviewed_by, reviewed_at = EXCLUDED.reviewed_at, opened_at_ts = EXCLUDED.opened_at_ts;
            END IF;
        END IF;
        IF to_regclass('public.codenexus_v2_learning_proj_assignment_revisions') IS NOT NULL THEN
            IF TG_OP = 'DELETE' THEN
                DELETE FROM public.codenexus_v2_learning_proj_assignment_revisions WHERE class_id = OLD.class_id AND assignment_id = OLD.assignment_id AND learner_id = OLD.learner_id;
            ELSE
                INSERT INTO public.codenexus_v2_learning_proj_assignment_revisions (class_id, assignment_id, learner_id, status)
                VALUES (NEW.class_id, NEW.assignment_id, NEW.learner_id, NEW.status)
                ON CONFLICT (class_id, assignment_id, learner_id) DO UPDATE SET status = EXCLUDED.status;
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_grade_appeals' AND to_regclass('public.codenexus_v2_core_proj_grade_appeals') IS NOT NULL THEN
        IF TG_OP = 'DELETE' THEN
            DELETE FROM public.codenexus_v2_core_proj_grade_appeals WHERE id = OLD.id;
        ELSE
            INSERT INTO public.codenexus_v2_core_proj_grade_appeals
                (id, class_id, assignment_id, learner_id, submission_id, reason, status, override_score_bp, teacher_reply, handled_by, created_at, resolved_at)
            VALUES (NEW.id, NEW.class_id, NEW.assignment_id, NEW.learner_id, NEW.submission_id, NEW.reason, NEW.status, NEW.override_score_bp, NEW.teacher_reply, NEW.handled_by, NEW.created_at, NEW.resolved_at)
            ON CONFLICT (id) DO UPDATE SET
                status = EXCLUDED.status, override_score_bp = EXCLUDED.override_score_bp, teacher_reply = EXCLUDED.teacher_reply,
                handled_by = EXCLUDED.handled_by, resolved_at = EXCLUDED.resolved_at;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_class_tiers' AND to_regclass('public.codenexus_v2_core_proj_class_tiers') IS NOT NULL THEN
        IF TG_OP = 'DELETE' THEN
            DELETE FROM public.codenexus_v2_core_proj_class_tiers WHERE class_id = OLD.class_id AND learner_id = OLD.learner_id;
        ELSE
            INSERT INTO public.codenexus_v2_core_proj_class_tiers (class_id, learner_id, tier, updated_by, updated_at)
            VALUES (NEW.class_id, NEW.learner_id, NEW.tier, NEW.updated_by, NEW.updated_at)
            ON CONFLICT (class_id, learner_id) DO UPDATE SET tier = EXCLUDED.tier, updated_by = EXCLUDED.updated_by, updated_at = EXCLUDED.updated_at;
        END IF;
    ELSIF TG_TABLE_NAME = 'codenexus_v2_code_annotations' AND to_regclass('public.codenexus_v2_learning_proj_code_annotations') IS NOT NULL THEN
        IF TG_OP = 'DELETE' THEN
            DELETE FROM public.codenexus_v2_learning_proj_code_annotations WHERE id = OLD.id;
        ELSE
            INSERT INTO public.codenexus_v2_learning_proj_code_annotations (id, class_id, assignment_id, submission_id)
            VALUES (NEW.id, NEW.class_id, NEW.assignment_id, NEW.submission_id)
            ON CONFLICT (id) DO NOTHING;
        END IF;
    END IF;
    RETURN NULL;
END;
$$;

-- Single-DB mirror for Teaching notification outbox -> shared notification_outbox (no-op in 4-DB cluster mode).
CREATE OR REPLACE FUNCTION public.codenexus_v2_teaching_notif_bridge()
RETURNS trigger
LANGUAGE plpgsql
SECURITY DEFINER
AS $$
BEGIN
    IF current_setting('codenexus.disable_in_db_sync', true) IS DISTINCT FROM '1'
       AND to_regclass('public.codenexus_v2_notification_outbox') IS NOT NULL THEN
        INSERT INTO public.codenexus_v2_notification_outbox
            (recipient_id, kind, title, body, link_hash, created_at)
        VALUES (NEW.recipient_id, NEW.kind, NEW.title, NEW.body, NEW.link_hash, NEW.created_at);
    END IF;
    RETURN NULL;
END;
$$;

DROP TRIGGER IF EXISTS codenexus_v2_teaching_notif_bridge_trg ON public.codenexus_v2_teaching_notification_outbox;
CREATE TRIGGER codenexus_v2_teaching_notif_bridge_trg
    AFTER INSERT ON public.codenexus_v2_teaching_notification_outbox
    FOR EACH ROW EXECUTE FUNCTION public.codenexus_v2_teaching_notif_bridge();

DO $$
DECLARE tbl text;
BEGIN
    FOREACH tbl IN ARRAY ARRAY[
        'codenexus_v2_school_rosters',
        'codenexus_v2_homework',
        'codenexus_v2_assignments',
        'codenexus_v2_code_annotations',
        'codenexus_v2_assignment_revisions',
        'codenexus_v2_assignment_extensions',
        'codenexus_v2_grade_appeals',
        'codenexus_v2_class_tiers'
    ] LOOP
        EXECUTE format('DROP TRIGGER IF EXISTS %I ON public.%I', tbl || '_cdc', tbl);
        EXECUTE format(
            'CREATE TRIGGER %I AFTER INSERT OR UPDATE OR DELETE ON public.%I FOR EACH ROW EXECUTE FUNCTION public.codenexus_v2_teaching_capture_outbox()',
            tbl || '_cdc', tbl
        );
    END LOOP;
END $$;
