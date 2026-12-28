CREATE TABLE IF NOT EXISTS public.codenexus_v2_site_settings (
    id SMALLINT PRIMARY KEY CHECK (id = 1),
    allow_self_registration BOOLEAN NOT NULL DEFAULT true,
    guest_public_access BOOLEAN NOT NULL DEFAULT false,
    updated_by TEXT REFERENCES public.codenexus_v2_accounts(id) ON DELETE SET NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT statement_timestamp()
);

INSERT INTO public.codenexus_v2_site_settings (id, allow_self_registration, guest_public_access)
VALUES (1, true, false)
ON CONFLICT (id) DO NOTHING;
