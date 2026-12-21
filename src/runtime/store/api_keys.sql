CREATE TABLE IF NOT EXISTS public.codenexus_v2_api_keys (
    key_id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES public.codenexus_v2_accounts(id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (char_length(trim(name)) BETWEEN 1 AND 80),
    key_prefix TEXT NOT NULL,
    token_digest BYTEA NOT NULL UNIQUE,
    scopes TEXT[] NOT NULL CHECK (cardinality(scopes) >= 1),
    created_at TIMESTAMPTZ NOT NULL DEFAULT statement_timestamp(),
    expires_at TIMESTAMPTZ,
    last_used_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS codenexus_v2_api_keys_account_idx
    ON public.codenexus_v2_api_keys (account_id, created_at DESC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_api_key_audit (
    audit_id BIGSERIAL PRIMARY KEY,
    key_id TEXT NOT NULL REFERENCES public.codenexus_v2_api_keys(key_id) ON DELETE CASCADE,
    account_id TEXT NOT NULL,
    method TEXT NOT NULL,
    path TEXT NOT NULL,
    scope TEXT NOT NULL,
    status_code SMALLINT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT statement_timestamp()
);

CREATE INDEX IF NOT EXISTS codenexus_v2_api_key_audit_account_idx
    ON public.codenexus_v2_api_key_audit (account_id, audit_id DESC);

CREATE INDEX IF NOT EXISTS codenexus_v2_api_key_audit_key_idx
    ON public.codenexus_v2_api_key_audit (key_id, audit_id DESC);
