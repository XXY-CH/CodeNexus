CREATE TABLE IF NOT EXISTS public.codenexus_v2_practice_ranking_names (
    account_id text PRIMARY KEY REFERENCES public.codenexus_v2_accounts(id) ON DELETE CASCADE,
    display_name text NOT NULL CHECK (octet_length(display_name) BETWEEN 1 AND 128)
);
