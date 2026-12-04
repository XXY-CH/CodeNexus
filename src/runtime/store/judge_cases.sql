ALTER TABLE public.codenexus_v2_problem_versions
    ADD COLUMN IF NOT EXISTS case_count integer;

CREATE TABLE IF NOT EXISTS public.codenexus_v2_judge_cases (
    problem_id text NOT NULL,
    revision text NOT NULL,
    case_index integer NOT NULL CHECK (case_index >= 0),
    payload jsonb NOT NULL,
    PRIMARY KEY (problem_id, revision, case_index),
    FOREIGN KEY (problem_id, revision)
        REFERENCES public.codenexus_v2_problem_versions (problem_id, revision) ON DELETE CASCADE
);

CREATE OR REPLACE FUNCTION public.codenexus_v2_set_case_count()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    NEW.case_count := jsonb_array_length(NEW.cases);
    RETURN NEW;
END
$$;

CREATE OR REPLACE FUNCTION public.codenexus_v2_index_cases()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE' THEN
        DELETE FROM public.codenexus_v2_judge_cases
        WHERE problem_id = OLD.problem_id AND revision = OLD.revision;
    END IF;
    INSERT INTO public.codenexus_v2_judge_cases (problem_id, revision, case_index, payload)
    SELECT NEW.problem_id, NEW.revision, (ordinality - 1)::integer, payload
    FROM jsonb_array_elements(NEW.cases) WITH ORDINALITY AS c(payload, ordinality);
    RETURN NULL;
END
$$;

DROP TRIGGER IF EXISTS codenexus_v2_set_case_count ON public.codenexus_v2_problem_versions;
CREATE TRIGGER codenexus_v2_set_case_count
BEFORE INSERT OR UPDATE OF cases ON public.codenexus_v2_problem_versions
FOR EACH ROW EXECUTE FUNCTION public.codenexus_v2_set_case_count();

DROP TRIGGER IF EXISTS codenexus_v2_index_cases ON public.codenexus_v2_problem_versions;
CREATE TRIGGER codenexus_v2_index_cases
AFTER INSERT OR UPDATE OF cases ON public.codenexus_v2_problem_versions
FOR EACH ROW EXECUTE FUNCTION public.codenexus_v2_index_cases();

UPDATE public.codenexus_v2_problem_versions SET cases = cases WHERE case_count IS NULL;
ALTER TABLE public.codenexus_v2_problem_versions ALTER COLUMN case_count SET NOT NULL;
