CREATE TABLE IF NOT EXISTS public.codenexus_v2_homework (
    class_id text NOT NULL,
    homework_id text NOT NULL,
    creator_id text NOT NULL REFERENCES public.codenexus_v2_accounts(id),
    definition jsonb NOT NULL,
    students text[],
    teachers text[],
    PRIMARY KEY (class_id, homework_id),
    CHECK ((students IS NULL) = (teachers IS NULL))
);

ALTER TABLE public.codenexus_v2_assignments
    ADD COLUMN IF NOT EXISTS homework_id text,
    ADD COLUMN IF NOT EXISTS homework_position smallint,
    ADD COLUMN IF NOT EXISTS allow_late boolean NOT NULL DEFAULT true;

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT FROM pg_constraint
        WHERE conrelid = 'public.codenexus_v2_assignments'::regclass
            AND conname = 'codenexus_v2_assignment_homework'
    ) THEN
        ALTER TABLE public.codenexus_v2_assignments
            ADD CONSTRAINT codenexus_v2_assignment_homework
                FOREIGN KEY (class_id, homework_id)
                REFERENCES public.codenexus_v2_homework (class_id, homework_id),
            ADD CONSTRAINT codenexus_v2_assignment_homework_position
                CHECK ((homework_id IS NULL AND homework_position IS NULL)
                    OR (homework_id IS NOT NULL AND homework_position IS NOT NULL
                        AND homework_position BETWEEN 1 AND 100));
    END IF;
END;
$$;

CREATE UNIQUE INDEX IF NOT EXISTS codenexus_v2_assignment_homework_idx
    ON public.codenexus_v2_assignments (class_id, homework_id, homework_position)
    WHERE homework_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS codenexus_v2_assignments_class_c
    ON public.codenexus_v2_assignments (class_id, assignment_id COLLATE "C")
    WHERE homework_id IS NULL;

CREATE INDEX IF NOT EXISTS codenexus_v2_homework_class_c
    ON public.codenexus_v2_homework (class_id, homework_id COLLATE "C");

CREATE INDEX IF NOT EXISTS codenexus_v2_homework_students_gin
    ON public.codenexus_v2_homework USING gin (students)
    WHERE students IS NOT NULL;

CREATE INDEX IF NOT EXISTS codenexus_v2_homework_teachers_gin
    ON public.codenexus_v2_homework USING gin (teachers)
    WHERE teachers IS NOT NULL;
