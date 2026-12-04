CREATE TABLE IF NOT EXISTS public.codenexus_v2_judge_languages (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    cpp_enabled boolean NOT NULL DEFAULT false
);

INSERT INTO public.codenexus_v2_judge_languages DEFAULT VALUES
ON CONFLICT (singleton) DO NOTHING;

CREATE OR REPLACE FUNCTION public.codenexus_v2_language_enabled(language text)
RETURNS boolean LANGUAGE sql STABLE SET search_path = pg_catalog
AS $$
    SELECT CASE language
        WHEN 'python3' THEN true
        WHEN 'cpp' THEN (SELECT cpp_enabled FROM public.codenexus_v2_judge_languages WHERE singleton)
        ELSE false
    END IS TRUE
$$;
