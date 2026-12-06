ALTER TABLE public.codenexus_v2_contests ADD COLUMN IF NOT EXISTS eligibility_policy jsonb;

CREATE TABLE IF NOT EXISTS public.codenexus_v2_contest_eligible_students (
    contest_id text NOT NULL REFERENCES public.codenexus_v2_contests (contest_id),
    learner_id text NOT NULL,
    PRIMARY KEY (contest_id, learner_id)
);

-- Old snapshots merged roster and invitation sources. An explicit legacy
-- entry has no evidence that the student account existed at publication.
DO $$
BEGIN
    IF NOT EXISTS (
        SELECT FROM pg_attribute
        WHERE attrelid = 'public.codenexus_v2_contest_eligible_students'::regclass
          AND attname = 'invitation_pending' AND NOT attisdropped
    ) THEN
        ALTER TABLE public.codenexus_v2_contest_eligible_students
            ADD COLUMN invitation_pending boolean NOT NULL DEFAULT true;

        UPDATE public.codenexus_v2_contest_eligible_students s SET invitation_pending = false
        FROM public.codenexus_v2_contests c
        WHERE c.contest_id = s.contest_id
          AND NOT coalesce((c.eligibility_policy->'invited_students') ? s.learner_id, false);

        UPDATE public.codenexus_v2_contests c SET standings_revision = standings_revision + 1
        WHERE EXISTS (SELECT FROM public.codenexus_v2_contest_eligible_students s
                      WHERE s.contest_id = c.contest_id AND s.invitation_pending);
    END IF;
END;
$$;

CREATE OR REPLACE FUNCTION public.codenexus_v2_contest_eligible(text, boolean, text)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT $2 OR EXISTS (
        SELECT FROM public.codenexus_v2_contest_eligible_students s
        WHERE s.contest_id = $1 AND s.learner_id = $3 AND NOT s.invitation_pending
    );
$$;

CREATE OR REPLACE VIEW public.codenexus_v2_active_contest_registrations AS
    SELECT r.contest_id, r.learner_id
    FROM public.codenexus_v2_contest_registrations r
    JOIN public.codenexus_v2_contests c USING (contest_id)
    WHERE public.codenexus_v2_contest_eligible(c.contest_id, c.eligibility_policy IS NULL, r.learner_id);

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
         AND EXISTS (SELECT FROM public.codenexus_v2_active_contest_registrations AS r
                     WHERE r.contest_id = c.contest_id AND r.learner_id = viewer_id)))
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

CREATE INDEX IF NOT EXISTS codenexus_v2_contest_pending_invites
    ON public.codenexus_v2_contest_eligible_students (contest_id, learner_id)
    WHERE invitation_pending;
