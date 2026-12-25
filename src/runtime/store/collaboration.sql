-- Phase C (C1–C5): Unified Notifications & Direct Messages, Scoped Class/Grade
-- Announcements, Study Groups, User Follows, and Discussion Moderation Reports.
-- Strictly additive, idempotent DDL.

-- C1: Unified Notification Center
CREATE TABLE IF NOT EXISTS public.codenexus_v2_notifications (
    id           BIGSERIAL PRIMARY KEY,
    recipient_id TEXT NOT NULL,
    kind         TEXT NOT NULL,
    title        TEXT NOT NULL,
    body         TEXT NOT NULL DEFAULT '',
    link_hash    TEXT NOT NULL DEFAULT '',
    read_at      BIGINT,
    created_at   BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint
);

CREATE INDEX IF NOT EXISTS codenexus_v2_notifications_recipient_idx
    ON public.codenexus_v2_notifications (recipient_id, read_at, created_at DESC, id DESC);

-- C1: Direct Messages
CREATE TABLE IF NOT EXISTS public.codenexus_v2_direct_messages (
    id           BIGSERIAL PRIMARY KEY,
    sender_id    TEXT NOT NULL,
    recipient_id TEXT NOT NULL,
    body         TEXT NOT NULL,
    read_at      BIGINT,
    created_at   BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    CHECK (sender_id <> recipient_id)
);

CREATE INDEX IF NOT EXISTS codenexus_v2_dm_recipient_idx
    ON public.codenexus_v2_direct_messages (recipient_id, created_at DESC, id DESC);

CREATE INDEX IF NOT EXISTS codenexus_v2_dm_sender_idx
    ON public.codenexus_v2_direct_messages (sender_id, created_at DESC, id DESC);

-- C2: Scoped Class & Grade Announcements (additive columns on existing announcements table)
ALTER TABLE public.codenexus_v2_announcements
    ADD COLUMN IF NOT EXISTS scope_kind TEXT NOT NULL DEFAULT 'site'
        CHECK (scope_kind IN ('site', 'grade', 'class')),
    ADD COLUMN IF NOT EXISTS scope_id TEXT NOT NULL DEFAULT '';

CREATE INDEX IF NOT EXISTS codenexus_v2_announcements_scope_idx
    ON public.codenexus_v2_announcements (scope_kind, scope_id, active, created_at DESC, id DESC);

-- C3: Teams & Study Groups
CREATE TABLE IF NOT EXISTS public.codenexus_v2_study_groups (
    group_id    TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    owner_id    TEXT NOT NULL,
    invite_code TEXT NOT NULL UNIQUE,
    created_at  BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_study_group_members (
    group_id   TEXT NOT NULL REFERENCES public.codenexus_v2_study_groups(group_id) ON DELETE CASCADE,
    account_id TEXT NOT NULL,
    role       TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'member')),
    joined_at  BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    PRIMARY KEY (group_id, account_id)
);

CREATE INDEX IF NOT EXISTS codenexus_v2_study_group_members_account_idx
    ON public.codenexus_v2_study_group_members (account_id, joined_at DESC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_study_group_lists (
    id          BIGSERIAL PRIMARY KEY,
    group_id    TEXT NOT NULL REFERENCES public.codenexus_v2_study_groups(group_id) ON DELETE CASCADE,
    title       TEXT NOT NULL,
    problem_ids TEXT[] NOT NULL DEFAULT '{}',
    created_by  TEXT NOT NULL,
    created_at  BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint
);

CREATE INDEX IF NOT EXISTS codenexus_v2_study_group_lists_group_idx
    ON public.codenexus_v2_study_group_lists (group_id, created_at DESC, id DESC);

-- C4: User Follows
CREATE TABLE IF NOT EXISTS public.codenexus_v2_user_follows (
    follower_id TEXT NOT NULL,
    followee_id TEXT NOT NULL,
    created_at  BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    PRIMARY KEY (follower_id, followee_id),
    CHECK (follower_id <> followee_id)
);

CREATE INDEX IF NOT EXISTS codenexus_v2_user_follows_followee_idx
    ON public.codenexus_v2_user_follows (followee_id, created_at DESC);

-- C5: Discussion Moderation & Content Reports
ALTER TABLE public.codenexus_v2_problem_discussions
    ADD COLUMN IF NOT EXISTS hidden_at BIGINT,
    ADD COLUMN IF NOT EXISTS hidden_by TEXT;

CREATE TABLE IF NOT EXISTS public.codenexus_v2_content_reports (
    id           BIGSERIAL PRIMARY KEY,
    target_kind  TEXT NOT NULL CHECK (target_kind IN ('discussion')),
    target_id    BIGINT NOT NULL,
    reporter_id  TEXT NOT NULL,
    reason       TEXT NOT NULL,
    status       TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'hidden', 'dismissed')),
    handled_by   TEXT,
    action_taken TEXT NOT NULL DEFAULT '',
    created_at   BIGINT NOT NULL DEFAULT floor(extract(epoch FROM statement_timestamp()))::bigint,
    resolved_at  BIGINT
);

CREATE UNIQUE INDEX IF NOT EXISTS codenexus_v2_content_reports_open_uniq
    ON public.codenexus_v2_content_reports (target_kind, target_id, reporter_id)
    WHERE status = 'open';

CREATE INDEX IF NOT EXISTS codenexus_v2_content_reports_status_idx
    ON public.codenexus_v2_content_reports (status, created_at DESC, id DESC);
