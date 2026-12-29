-- Personal code remains accessible independently of enabled judge runtimes.
ALTER TABLE public.codenexus_v2_code_drafts
    DROP CONSTRAINT codenexus_v2_code_drafts_language_check,
    ADD CONSTRAINT codenexus_v2_code_drafts_language_check CHECK (
        language IN ('python3', 'cpp', 'c11', 'cpp20', 'java', 'rust', 'go', 'nodejs', 'pypy3')
    );

ALTER TABLE public.codenexus_v2_code_templates
    DROP CONSTRAINT codenexus_v2_code_templates_language_check,
    ADD CONSTRAINT codenexus_v2_code_templates_language_check CHECK (
        language IN ('python3', 'cpp', 'c11', 'cpp20', 'java', 'rust', 'go', 'nodejs', 'pypy3')
    );
