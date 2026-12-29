-- One admitted model attempt per unit. No token usage or monetary cost is inferred.
CREATE TABLE public.codenexus_v2_ai_quota (
    account_id text NOT NULL REFERENCES public.codenexus_v2_accounts(id),
    day_utc date NOT NULL,
    request_count bigint NOT NULL CHECK (request_count > 0),
    PRIMARY KEY (account_id, day_utc)
);
