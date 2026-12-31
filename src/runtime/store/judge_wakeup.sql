-- Wake listeners at commit. A constant, empty payload also lets PostgreSQL
-- coalesce a bulk enqueue into one wake-up without exposing submission data.
CREATE OR REPLACE FUNCTION public.codenexus_v2_wake_judge()
RETURNS trigger LANGUAGE plpgsql SET search_path = pg_catalog AS $$
BEGIN
    PERFORM pg_notify('codenexus_v2_judge_ready', '');
    RETURN NEW;
END;
$$;

CREATE OR REPLACE TRIGGER codenexus_v2_wake_judge
AFTER INSERT OR UPDATE OF result, lease_until ON public.codenexus_v2_tasks
FOR EACH ROW WHEN (NEW.result IS NULL AND NEW.lease_until IS NULL)
EXECUTE FUNCTION public.codenexus_v2_wake_judge();

CREATE OR REPLACE TRIGGER codenexus_v2_wake_judge
AFTER INSERT OR UPDATE OF result, lease_until ON public.codenexus_v2_cpp_tasks
FOR EACH ROW WHEN (NEW.result IS NULL AND NEW.lease_until IS NULL)
EXECUTE FUNCTION public.codenexus_v2_wake_judge();

CREATE OR REPLACE TRIGGER codenexus_v2_wake_judge
AFTER INSERT OR UPDATE OF status ON public.codenexus_v2_contest_hacks
FOR EACH ROW WHEN (NEW.status = 'queued')
EXECUTE FUNCTION public.codenexus_v2_wake_judge();
