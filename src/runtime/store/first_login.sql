ALTER TABLE public.codenexus_v2_accounts
    ADD COLUMN IF NOT EXISTS must_change_password boolean NOT NULL DEFAULT false;

-- A request authenticated just before a reset can still be waiting to mint a key.
CREATE OR REPLACE FUNCTION public.codenexus_v2_check_key_owner() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM 1 FROM public.codenexus_v2_accounts
    WHERE id = NEW.account_id AND enabled AND NOT must_change_password FOR SHARE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'inactive key owner';
    END IF;
    RETURN NEW;
END;
$$;

CREATE OR REPLACE TRIGGER codenexus_v2_check_key_owner
    BEFORE INSERT ON public.codenexus_v2_api_keys
    FOR EACH ROW EXECUTE FUNCTION public.codenexus_v2_check_key_owner();
