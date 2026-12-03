CREATE TABLE IF NOT EXISTS public.codenexus_v2_accounts (
    id text PRIMARY KEY CHECK (length(btrim(id)) > 0),
    role text NOT NULL CHECK (role IN ('student', 'teacher')),
    enabled boolean NOT NULL DEFAULT true,
    password_hash text NOT NULL
);
CREATE TABLE IF NOT EXISTS public.codenexus_v2_sessions (
    token_digest bytea PRIMARY KEY CHECK (octet_length(token_digest) = 32),
    account_id text NOT NULL REFERENCES public.codenexus_v2_accounts(id) ON DELETE CASCADE,
    expires_at timestamptz NOT NULL
);
CREATE INDEX IF NOT EXISTS codenexus_v2_session_accounts ON public.codenexus_v2_sessions(account_id);
CREATE INDEX IF NOT EXISTS codenexus_v2_session_expiry ON public.codenexus_v2_sessions(expires_at);
