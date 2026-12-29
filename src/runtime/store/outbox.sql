CREATE TABLE public.codenexus_v2_outbox (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    event_type text NOT NULL,
    submission_id text NOT NULL,
    attempt bigint NOT NULL CHECK (attempt > 0),
    payload jsonb NOT NULL CHECK (jsonb_typeof(payload) = 'object'),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    published_at timestamptz,
    UNIQUE (event_type, submission_id, attempt)
);

CREATE INDEX codenexus_v2_outbox_pending ON public.codenexus_v2_outbox (id)
    WHERE published_at IS NULL;
