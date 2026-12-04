ALTER TABLE public.codenexus_v2_contests
    ADD COLUMN IF NOT EXISTS standings_revision bigint NOT NULL DEFAULT 0;

CREATE OR REPLACE FUNCTION public.codenexus_v2_registration_standings_changed()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE public.codenexus_v2_contests
    SET standings_revision = standings_revision + 1
    WHERE contest_id = NEW.contest_id;
    RETURN NULL;
END;
$$;

CREATE OR REPLACE FUNCTION public.codenexus_v2_result_standings_changed()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE public.codenexus_v2_contests AS contest
    SET standings_revision = standings_revision + 1
    FROM public.codenexus_v2_submissions AS submission
    WHERE submission.id = NEW.submission_id AND submission.contest_official
      AND contest.contest_id = submission.contest_id;
    RETURN NULL;
END;
$$;

DO $$
DECLARE
    task_table regclass;
BEGIN
    IF NOT EXISTS (
        SELECT FROM pg_trigger
        WHERE tgrelid = 'public.codenexus_v2_contest_registrations'::regclass
          AND tgname = 'codenexus_v2_registration_standings_changed'
    ) THEN
        CREATE TRIGGER codenexus_v2_registration_standings_changed
        AFTER INSERT ON public.codenexus_v2_contest_registrations
        FOR EACH ROW EXECUTE FUNCTION public.codenexus_v2_registration_standings_changed();
    END IF;
    FOREACH task_table IN ARRAY ARRAY[
        'public.codenexus_v2_tasks'::regclass, 'public.codenexus_v2_cpp_tasks'::regclass
    ] LOOP
        IF NOT EXISTS (
            SELECT FROM pg_trigger
            WHERE tgrelid = task_table
              AND tgname = 'codenexus_v2_completed_task_standings_changed'
        ) THEN
            EXECUTE format(
                'CREATE TRIGGER codenexus_v2_completed_task_standings_changed
                AFTER INSERT ON %s
                FOR EACH ROW WHEN (NEW.result IS NOT NULL)
                EXECUTE FUNCTION public.codenexus_v2_result_standings_changed()', task_table);
        END IF;
        IF NOT EXISTS (
            SELECT FROM pg_trigger
            WHERE tgrelid = task_table
              AND tgname = 'codenexus_v2_result_standings_changed'
        ) THEN
            EXECUTE format(
                'CREATE TRIGGER codenexus_v2_result_standings_changed
                AFTER UPDATE OF result ON %s
                FOR EACH ROW WHEN (OLD.result IS DISTINCT FROM NEW.result)
                EXECUTE FUNCTION public.codenexus_v2_result_standings_changed()', task_table);
        END IF;
        IF NOT EXISTS (
            SELECT FROM pg_trigger
            WHERE tgrelid = task_table AND tgname = 'codenexus_v2_partial_score_changed'
        ) THEN
            EXECUTE format(
                'CREATE TRIGGER codenexus_v2_partial_score_changed
                 AFTER UPDATE OF partial_score ON %s FOR EACH ROW
                 WHEN (OLD.partial_score IS DISTINCT FROM NEW.partial_score AND OLD.result IS NOT DISTINCT FROM NEW.result)
                 EXECUTE FUNCTION public.codenexus_v2_result_standings_changed()', task_table);
        END IF;
    END LOOP;
END;
$$;

-- A NULL closing time keeps legacy contests open for registration until they end.
ALTER TABLE public.codenexus_v2_contests
    ADD COLUMN IF NOT EXISTS format text NOT NULL DEFAULT 'ACM' CHECK (format IN ('ACM','IOI')),
    ADD COLUMN IF NOT EXISTS title text,
    ADD COLUMN IF NOT EXISTS registration_opens_at bigint NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS registration_closes_at bigint,
    ADD COLUMN IF NOT EXISTS spectator_scoreboard boolean NOT NULL DEFAULT false;

CREATE INDEX IF NOT EXISTS codenexus_v2_contest_directory
    ON public.codenexus_v2_contests (contest_id COLLATE "C");

-- Shared by the contest problem list and scoped statement lookup.
CREATE OR REPLACE FUNCTION public.codenexus_v2_visible_contest_problems(
    contest_key text, viewer_id text, is_teacher boolean
) RETURNS TABLE (problem_id text, revision text) LANGUAGE sql STABLE AS $$
    SELECT p.problem_id, p.revision
    FROM public.codenexus_v2_contests AS c
    JOIN public.codenexus_v2_contest_problems AS p USING (contest_id)
    WHERE c.contest_id = contest_key AND (
        (is_teacher AND c.organizer_id = viewer_id) OR
        (NOT is_teacher AND extract(epoch FROM statement_timestamp()) >= c.starts_at
         AND EXISTS (SELECT FROM public.codenexus_v2_contest_registrations AS r
                     WHERE r.contest_id = c.contest_id AND r.learner_id = viewer_id)))
$$;
