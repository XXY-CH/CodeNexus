-- Phase A (A1-A5): Teacher Code Annotations, Assignment Revisions, Individual Extensions,
-- Grade Appeals, and Tiered Class Instruction (all additive & backward compatible).

-- A1: Line-level teacher annotations on student assignment submissions
CREATE TABLE IF NOT EXISTS public.codenexus_v2_code_annotations (
    id            BIGSERIAL PRIMARY KEY,
    class_id      TEXT NOT NULL,
    assignment_id TEXT NOT NULL,
    submission_id TEXT NOT NULL,
    line_number   INTEGER NOT NULL CHECK (line_number > 0 AND line_number <= 100000),
    author_id     TEXT NOT NULL,
    body          TEXT NOT NULL,
    created_at    BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    updated_at    BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    FOREIGN KEY (class_id, assignment_id)
        REFERENCES public.codenexus_v2_assignments (class_id, assignment_id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS codenexus_v2_code_annotations_sub_idx
    ON public.codenexus_v2_code_annotations (submission_id, line_number, id);

-- A2: Assignment revision requests & review loop (required -> submitted -> approved | rejected)
CREATE TABLE IF NOT EXISTS public.codenexus_v2_assignment_revisions (
    class_id               TEXT NOT NULL,
    assignment_id          TEXT NOT NULL,
    learner_id             TEXT NOT NULL,
    status                 TEXT NOT NULL CHECK (status IN ('required', 'submitted', 'approved', 'rejected')),
    teacher_note           TEXT NOT NULL DEFAULT '',
    revision_submission_id TEXT,
    requested_by           TEXT NOT NULL,
    requested_at           BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    submitted_at           BIGINT,
    reviewed_by            TEXT,
    reviewed_at            BIGINT,
    PRIMARY KEY (class_id, assignment_id, learner_id),
    FOREIGN KEY (class_id, assignment_id)
        REFERENCES public.codenexus_v2_assignments (class_id, assignment_id) ON DELETE CASCADE
);

-- A3: Per-student individual deadline extensions
CREATE TABLE IF NOT EXISTS public.codenexus_v2_assignment_extensions (
    class_id          TEXT NOT NULL,
    assignment_id     TEXT NOT NULL,
    learner_id        TEXT NOT NULL,
    extended_deadline BIGINT NOT NULL,
    reason            TEXT NOT NULL DEFAULT '',
    granted_by        TEXT NOT NULL,
    granted_at        BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    PRIMARY KEY (class_id, assignment_id, learner_id),
    FOREIGN KEY (class_id, assignment_id)
        REFERENCES public.codenexus_v2_assignments (class_id, assignment_id) ON DELETE CASCADE
);

-- A4: Immutable student grade appeals & teacher resolution audit log
CREATE TABLE IF NOT EXISTS public.codenexus_v2_grade_appeals (
    id                BIGSERIAL PRIMARY KEY,
    class_id          TEXT NOT NULL,
    assignment_id     TEXT NOT NULL,
    learner_id        TEXT NOT NULL,
    submission_id     TEXT,
    reason            TEXT NOT NULL,
    status            TEXT NOT NULL CHECK (status IN ('open', 'approved', 'rejected')),
    override_score_bp INTEGER CHECK (override_score_bp IS NULL OR (override_score_bp >= 0 AND override_score_bp <= 10000)),
    teacher_reply     TEXT NOT NULL DEFAULT '',
    handled_by        TEXT,
    created_at        BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    resolved_at       BIGINT,
    FOREIGN KEY (class_id, assignment_id)
        REFERENCES public.codenexus_v2_assignments (class_id, assignment_id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS codenexus_v2_grade_appeals_assign_idx
    ON public.codenexus_v2_grade_appeals (class_id, assignment_id, created_at DESC, id DESC);

-- A5: Per-class student tiers (foundation / standard / advanced) & optional tiered assignments
CREATE TABLE IF NOT EXISTS public.codenexus_v2_class_tiers (
    class_id   TEXT NOT NULL,
    learner_id TEXT NOT NULL,
    tier       TEXT NOT NULL CHECK (tier IN ('foundation', 'standard', 'advanced')),
    updated_by TEXT NOT NULL,
    updated_at BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    PRIMARY KEY (class_id, learner_id)
);

ALTER TABLE public.codenexus_v2_assignments
    ADD COLUMN IF NOT EXISTS target_tiers TEXT[] DEFAULT NULL;

ALTER TABLE public.codenexus_v2_homework
    ADD COLUMN IF NOT EXISTS target_tiers TEXT[] DEFAULT NULL;
