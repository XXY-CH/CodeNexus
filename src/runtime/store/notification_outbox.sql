CREATE TABLE IF NOT EXISTS public.codenexus_v2_notification_outbox (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    recipient_id text NOT NULL,
    kind text NOT NULL,
    title text NOT NULL,
    body text NOT NULL DEFAULT '',
    link_hash text NOT NULL DEFAULT '',
    created_at bigint NOT NULL DEFAULT floor(extract(epoch FROM clock_timestamp()))::bigint
);

CREATE INDEX IF NOT EXISTS codenexus_v2_notification_outbox_recipient_idx
    ON public.codenexus_v2_notification_outbox (recipient_id, id ASC);

-- Microsecond-precision timestamps for single-writer revision reconciliation:
-- Core inserts submissions (recording `created_at_ts`), while Teaching is the
-- sole writer to `codenexus_v2_assignment_revisions` (recording `opened_at_ts`).
ALTER TABLE IF EXISTS public.codenexus_v2_submissions
    ADD COLUMN IF NOT EXISTS created_at_ts timestamptz NOT NULL DEFAULT clock_timestamp();

ALTER TABLE IF EXISTS public.codenexus_v2_assignment_revisions
    ADD COLUMN IF NOT EXISTS opened_at_ts timestamptz NOT NULL DEFAULT clock_timestamp();
