-- G2: Official/Teacher Curated Training Tracks & Problem Media Hosting.
-- Strictly additive, idempotent DDL.

CREATE TABLE IF NOT EXISTS public.codenexus_v2_training_tracks (
    track_id        TEXT PRIMARY KEY,
    title           TEXT NOT NULL CHECK (char_length(btrim(title)) BETWEEN 1 AND 160),
    description     TEXT NOT NULL DEFAULT '' CHECK (char_length(description) <= 4000),
    difficulty_band TEXT NOT NULL DEFAULT 'general'
        CHECK (difficulty_band IN ('general', 'beginner', 'intermediate', 'advanced', 'competition')),
    author_id       TEXT NOT NULL REFERENCES public.codenexus_v2_accounts(id),
    is_official     BOOLEAN NOT NULL DEFAULT false,
    published       BOOLEAN NOT NULL DEFAULT true,
    created_at      BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    updated_at      BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_track_stages (
    stage_id            BIGSERIAL PRIMARY KEY,
    track_id            TEXT NOT NULL REFERENCES public.codenexus_v2_training_tracks(track_id) ON DELETE CASCADE,
    position            INTEGER NOT NULL CHECK (position >= 1 AND position <= 50),
    title               TEXT NOT NULL CHECK (char_length(btrim(title)) BETWEEN 1 AND 160),
    description         TEXT NOT NULL DEFAULT '' CHECK (char_length(description) <= 2000),
    problem_ids         TEXT[] NOT NULL DEFAULT '{}',
    required_pass_count INTEGER NOT NULL DEFAULT 1 CHECK (required_pass_count >= 0),
    UNIQUE (track_id, position)
);

CREATE INDEX IF NOT EXISTS codenexus_v2_track_stages_track_idx
    ON public.codenexus_v2_track_stages (track_id, position ASC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_media_assets (
    media_id     TEXT PRIMARY KEY,
    uploader_id  TEXT NOT NULL REFERENCES public.codenexus_v2_accounts(id),
    content_type TEXT NOT NULL CHECK (content_type IN ('image/png', 'image/jpeg', 'image/webp', 'image/gif')),
    bytes        BYTEA NOT NULL CHECK (octet_length(bytes) BETWEEN 1 AND 2097152),
    size_bytes   INTEGER NOT NULL CHECK (size_bytes BETWEEN 1 AND 2097152),
    sha256       TEXT NOT NULL,
    created_at   BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint
);

CREATE INDEX IF NOT EXISTS codenexus_v2_media_assets_uploader_idx
    ON public.codenexus_v2_media_assets (uploader_id, created_at DESC);
