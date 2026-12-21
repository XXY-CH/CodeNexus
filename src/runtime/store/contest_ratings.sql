CREATE TABLE IF NOT EXISTS public.codenexus_v2_contest_rating_runs (
    contest_id text PRIMARY KEY REFERENCES public.codenexus_v2_contests(contest_id) ON DELETE CASCADE,
    standings_revision bigint NOT NULL,
    participant_count integer NOT NULL CHECK (participant_count >= 0),
    settled_at bigint NOT NULL
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_contest_rating_history (
    contest_id text NOT NULL REFERENCES public.codenexus_v2_contests(contest_id) ON DELETE CASCADE,
    account_id text NOT NULL REFERENCES public.codenexus_v2_accounts(id) ON DELETE CASCADE,
    rank bigint NOT NULL CHECK (rank >= 1),
    rating_before integer NOT NULL,
    rating_after integer NOT NULL,
    delta integer NOT NULL,
    performance integer NOT NULL,
    settled_at bigint NOT NULL,
    PRIMARY KEY (contest_id, account_id)
);

CREATE INDEX IF NOT EXISTS codenexus_v2_contest_rating_history_account
    ON public.codenexus_v2_contest_rating_history (account_id, settled_at DESC, contest_id COLLATE "C" DESC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_contest_ratings (
    account_id text PRIMARY KEY REFERENCES public.codenexus_v2_accounts(id) ON DELETE CASCADE,
    rating integer NOT NULL,
    max_rating integer NOT NULL,
    contests_rated integer NOT NULL CHECK (contests_rated >= 0),
    last_delta integer NOT NULL,
    last_contest_id text,
    updated_at bigint NOT NULL
);

CREATE INDEX IF NOT EXISTS codenexus_v2_contest_ratings_rank
    ON public.codenexus_v2_contest_ratings (rating DESC, max_rating DESC, contests_rated DESC, account_id COLLATE "C");
