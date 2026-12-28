CREATE TABLE IF NOT EXISTS public.codenexus_v2_judge_languages (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    cpp_enabled boolean NOT NULL DEFAULT false,
    java_enabled boolean NOT NULL DEFAULT false,
    rust_enabled boolean NOT NULL DEFAULT false,
    go_enabled boolean NOT NULL DEFAULT false
);

ALTER TABLE public.codenexus_v2_judge_languages
    ADD COLUMN IF NOT EXISTS java_enabled boolean NOT NULL DEFAULT false,
    ADD COLUMN IF NOT EXISTS rust_enabled boolean NOT NULL DEFAULT false,
    ADD COLUMN IF NOT EXISTS go_enabled boolean NOT NULL DEFAULT false,
    ADD COLUMN IF NOT EXISTS c11_enabled boolean NOT NULL DEFAULT false,
    ADD COLUMN IF NOT EXISTS cpp20_enabled boolean NOT NULL DEFAULT false,
    ADD COLUMN IF NOT EXISTS nodejs_enabled boolean NOT NULL DEFAULT false,
    ADD COLUMN IF NOT EXISTS pypy3_enabled boolean NOT NULL DEFAULT false;

INSERT INTO public.codenexus_v2_judge_languages DEFAULT VALUES
ON CONFLICT (singleton) DO NOTHING;

DO $$
DECLARE
    con_name text;
BEGIN
    SELECT c.conname INTO con_name
    FROM pg_constraint c
    WHERE c.conrelid = 'public.codenexus_v2_submissions'::regclass
      AND c.contype = 'c'
      AND pg_get_constraintdef(c.oid) LIKE '%language%'
      AND pg_get_constraintdef(c.oid) NOT LIKE '%pypy3%'
    LIMIT 1;
    IF con_name IS NOT NULL THEN
        EXECUTE format('ALTER TABLE public.codenexus_v2_submissions DROP CONSTRAINT %I', con_name);
        ALTER TABLE public.codenexus_v2_submissions
            ADD CONSTRAINT codenexus_v2_submissions_language_check
            CHECK (language IN ('python3', 'cpp', 'c11', 'cpp20', 'java', 'rust', 'go', 'nodejs', 'pypy3'));
    END IF;
END;
$$;

CREATE OR REPLACE FUNCTION public.codenexus_v2_language_enabled(language text)
RETURNS boolean LANGUAGE sql STABLE SET search_path = pg_catalog
AS $$
    SELECT CASE language
        WHEN 'python3' THEN true
        WHEN 'cpp' THEN (SELECT cpp_enabled FROM public.codenexus_v2_judge_languages WHERE singleton)
        WHEN 'c11' THEN (SELECT c11_enabled FROM public.codenexus_v2_judge_languages WHERE singleton)
        WHEN 'cpp20' THEN (SELECT cpp20_enabled FROM public.codenexus_v2_judge_languages WHERE singleton)
        WHEN 'java' THEN (SELECT java_enabled FROM public.codenexus_v2_judge_languages WHERE singleton)
        WHEN 'rust' THEN (SELECT rust_enabled FROM public.codenexus_v2_judge_languages WHERE singleton)
        WHEN 'go' THEN (SELECT go_enabled FROM public.codenexus_v2_judge_languages WHERE singleton)
        WHEN 'nodejs' THEN (SELECT nodejs_enabled FROM public.codenexus_v2_judge_languages WHERE singleton)
        WHEN 'pypy3' THEN (SELECT pypy3_enabled FROM public.codenexus_v2_judge_languages WHERE singleton)
        ELSE false
    END IS TRUE
$$;
