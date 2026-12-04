ALTER TABLE public.codenexus_v2_contests ADD COLUMN IF NOT EXISTS eligibility_policy jsonb;

CREATE TABLE IF NOT EXISTS public.codenexus_v2_contest_eligible_students (
    contest_id text NOT NULL REFERENCES public.codenexus_v2_contests (contest_id),
    learner_id text NOT NULL,
    PRIMARY KEY (contest_id, learner_id)
);

CREATE OR REPLACE FUNCTION public.codenexus_v2_contest_eligible(text, boolean, text)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT $2 OR EXISTS (
        SELECT FROM public.codenexus_v2_contest_eligible_students s
        WHERE s.contest_id = $1 AND s.learner_id = $3
    );
$$;

CREATE OR REPLACE FUNCTION public.codenexus_v2_enforce_contest_eligibility()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS (
        SELECT FROM public.codenexus_v2_contests c
        WHERE c.contest_id = NEW.contest_id
          AND NOT public.codenexus_v2_contest_eligible(c.contest_id, c.eligibility_policy IS NULL, NEW.learner_id)
    ) THEN
        RAISE EXCEPTION 'contest registration is unavailable' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS codenexus_v2_enforce_contest_eligibility
    ON public.codenexus_v2_contest_registrations;
CREATE TRIGGER codenexus_v2_enforce_contest_eligibility BEFORE INSERT OR UPDATE OF contest_id, learner_id
    ON public.codenexus_v2_contest_registrations
    FOR EACH ROW EXECUTE FUNCTION public.codenexus_v2_enforce_contest_eligibility();
