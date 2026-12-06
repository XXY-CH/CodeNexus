CREATE TABLE IF NOT EXISTS public.codenexus_v2_personal_lists (
    owner text NOT NULL REFERENCES public.codenexus_v2_accounts(id) ON DELETE CASCADE,
    list_key text NOT NULL,
    title text NOT NULL,
    PRIMARY KEY (owner, list_key)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_saved_problems (
    owner text NOT NULL,
    list_key text NOT NULL,
    problem_id text NOT NULL,
    PRIMARY KEY (owner, list_key, problem_id),
    FOREIGN KEY (owner, list_key) REFERENCES public.codenexus_v2_personal_lists (owner, list_key) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS codenexus_v2_personal_lists_owner_c
    ON public.codenexus_v2_personal_lists (owner, list_key COLLATE "C") INCLUDE (title)
    WHERE list_key <> '';

CREATE INDEX IF NOT EXISTS codenexus_v2_saved_problems_shelf_c
    ON public.codenexus_v2_saved_problems (owner, list_key, problem_id COLLATE "C");
