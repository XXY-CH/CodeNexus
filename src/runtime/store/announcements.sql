CREATE TABLE IF NOT EXISTS public.codenexus_v2_announcements (
    id bigserial PRIMARY KEY,
    title text NOT NULL CHECK (length(btrim(title)) BETWEEN 1 AND 160),
    body text NOT NULL CHECK (length(btrim(body)) BETWEEN 1 AND 2000),
    severity text NOT NULL DEFAULT 'info' CHECK (severity IN ('info', 'warning', 'maintenance')),
    active boolean NOT NULL DEFAULT true,
    created_by text NOT NULL,
    created_at bigint NOT NULL
);

CREATE INDEX IF NOT EXISTS codenexus_v2_announcements_active_idx
    ON public.codenexus_v2_announcements (active, created_at DESC, id DESC);
