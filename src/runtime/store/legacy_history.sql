-- A minimal online projection. Request-serving roles do not need raw archive access.
CREATE TABLE IF NOT EXISTS public.codenexus_v2_legacy_receipts (
    instance text NOT NULL,
    source_id bigint NOT NULL,
    owner text NOT NULL REFERENCES public.codenexus_v2_accounts(id),
    problem_id text NOT NULL,
    submitted_at text NOT NULL,
    language text NOT NULL,
    status text NOT NULL,
    source_score integer,
    PRIMARY KEY (instance, source_id)
);
CREATE INDEX IF NOT EXISTS codenexus_v2_legacy_owner_page
    ON public.codenexus_v2_legacy_receipts(owner, instance, source_id DESC);

ALTER TABLE public.codenexus_v2_legacy_receipts
    ADD COLUMN IF NOT EXISTS confirmed_public_ac boolean NOT NULL DEFAULT false;
CREATE INDEX IF NOT EXISTS codenexus_v2_legacy_confirmed_solves
    ON public.codenexus_v2_legacy_receipts(owner, problem_id) WHERE confirmed_public_ac;
