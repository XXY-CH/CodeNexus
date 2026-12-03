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
    IF NOT EXISTS (
        SELECT FROM pg_trigger
        WHERE tgrelid = 'public.codenexus_v2_tasks'::regclass
          AND tgname = 'codenexus_v2_completed_task_standings_changed'
    ) THEN
        CREATE TRIGGER codenexus_v2_completed_task_standings_changed
        AFTER INSERT ON public.codenexus_v2_tasks
        FOR EACH ROW WHEN (NEW.result IS NOT NULL)
        EXECUTE FUNCTION public.codenexus_v2_result_standings_changed();
    END IF;
    IF NOT EXISTS (
        SELECT FROM pg_trigger
        WHERE tgrelid = 'public.codenexus_v2_tasks'::regclass
          AND tgname = 'codenexus_v2_result_standings_changed'
    ) THEN
        CREATE TRIGGER codenexus_v2_result_standings_changed
        AFTER UPDATE OF result ON public.codenexus_v2_tasks
        FOR EACH ROW WHEN (OLD.result IS DISTINCT FROM NEW.result)
        EXECUTE FUNCTION public.codenexus_v2_result_standings_changed();
    END IF;
END;
$$;
