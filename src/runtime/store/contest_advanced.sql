-- Phase D (D1-D5): Advanced Contest System
-- D1: Team Contests (team_size_max, contest teams & members, submission team_id)
-- D2: OI Format (format IN ('ACM','IOI','OI'), post-contest unified reveal)
-- D3: Scoreboard Dynamic Replay (reads official contest submissions & tasks)
-- D4: Hack & Post-Contest System Test Rejudge (contest_hacks & contest_hack_cases)
-- D5: Contest Grade Appeals & Arbitration (contest_appeals)

-- Upgrade format check constraint idempotently to allow 'OI' alongside 'ACM' and 'IOI'.
DO $$
DECLARE
    con_name text;
BEGIN
    FOR con_name IN
        SELECT c.conname
        FROM pg_constraint c
        WHERE c.conrelid = 'public.codenexus_v2_contests'::regclass
          AND c.contype = 'c'
          AND pg_get_constraintdef(c.oid) LIKE '%format%'
          AND pg_get_constraintdef(c.oid) NOT LIKE '%''OI''%'
    LOOP
        EXECUTE format('ALTER TABLE public.codenexus_v2_contests DROP CONSTRAINT %I', con_name);
    END LOOP;

    IF NOT EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conrelid = 'public.codenexus_v2_contests'::regclass
          AND conname = 'codenexus_v2_contests_format_v2_check'
    ) THEN
        ALTER TABLE public.codenexus_v2_contests
            ADD CONSTRAINT codenexus_v2_contests_format_v2_check
            CHECK (format IN ('ACM', 'IOI', 'OI'));
    END IF;
END;
$$;

ALTER TABLE public.codenexus_v2_contests
    ADD COLUMN IF NOT EXISTS team_size_max integer NOT NULL DEFAULT 1
        CHECK (team_size_max BETWEEN 1 AND 5),
    ADD COLUMN IF NOT EXISTS allow_hacks boolean NOT NULL DEFAULT false,
    ADD COLUMN IF NOT EXISTS auto_unfreeze boolean NOT NULL DEFAULT true;

-- D1: Contest teams & members
CREATE TABLE IF NOT EXISTS public.codenexus_v2_contest_teams (
    team_id text PRIMARY KEY,
    contest_id text NOT NULL REFERENCES public.codenexus_v2_contests (contest_id) ON DELETE CASCADE,
    name text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 80),
    captain_id text NOT NULL REFERENCES public.codenexus_v2_accounts (id),
    invite_code text NOT NULL CHECK (char_length(btrim(invite_code)) BETWEEN 4 AND 32),
    created_at bigint NOT NULL,
    UNIQUE (contest_id, name),
    UNIQUE (contest_id, invite_code)
);

CREATE INDEX IF NOT EXISTS codenexus_v2_contest_teams_contest
    ON public.codenexus_v2_contest_teams (contest_id, created_at ASC, team_id COLLATE "C");

CREATE TABLE IF NOT EXISTS public.codenexus_v2_contest_team_members (
    contest_id text NOT NULL REFERENCES public.codenexus_v2_contests (contest_id) ON DELETE CASCADE,
    team_id text NOT NULL REFERENCES public.codenexus_v2_contest_teams (team_id) ON DELETE CASCADE,
    learner_id text NOT NULL REFERENCES public.codenexus_v2_accounts (id),
    joined_at bigint NOT NULL,
    PRIMARY KEY (team_id, learner_id),
    UNIQUE (contest_id, learner_id)
);

CREATE INDEX IF NOT EXISTS codenexus_v2_contest_team_members_contest
    ON public.codenexus_v2_contest_team_members (contest_id, team_id, joined_at ASC);

ALTER TABLE public.codenexus_v2_submissions
    ADD COLUMN IF NOT EXISTS team_id text
        REFERENCES public.codenexus_v2_contest_teams (team_id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS codenexus_v2_submissions_contest_team
    ON public.codenexus_v2_submissions (contest_id, team_id)
    WHERE team_id IS NOT NULL;

-- Bump standings_revision when team membership changes.
CREATE OR REPLACE FUNCTION public.codenexus_v2_team_standings_changed()
RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    target_contest text;
BEGIN
    target_contest := COALESCE(NEW.contest_id, OLD.contest_id);
    UPDATE public.codenexus_v2_contests
    SET standings_revision = standings_revision + 1
    WHERE contest_id = target_contest;
    RETURN NULL;
END;
$$;

DROP TRIGGER IF EXISTS codenexus_v2_team_member_standings_changed
    ON public.codenexus_v2_contest_team_members;
CREATE TRIGGER codenexus_v2_team_member_standings_changed
AFTER INSERT OR UPDATE OR DELETE ON public.codenexus_v2_contest_team_members
FOR EACH ROW EXECUTE FUNCTION public.codenexus_v2_team_standings_changed();

-- D4: Contest hacks & contest-scoped appended hack test cases
CREATE TABLE IF NOT EXISTS public.codenexus_v2_contest_hacks (
    id bigserial PRIMARY KEY,
    contest_id text NOT NULL REFERENCES public.codenexus_v2_contests (contest_id) ON DELETE CASCADE,
    problem_id text NOT NULL,
    revision text NOT NULL,
    hacker_id text NOT NULL REFERENCES public.codenexus_v2_accounts (id),
    target_submission_id text NOT NULL REFERENCES public.codenexus_v2_submissions (id) ON DELETE CASCADE,
    target_learner_id text NOT NULL,
    hack_input bytea NOT NULL CHECK (octet_length(hack_input) BETWEEN 1 AND 262144),
    expected_output bytea,
    status text NOT NULL DEFAULT 'queued'
        CHECK (status IN ('queued', 'running', 'succeeded', 'unsuccessful', 'invalid_input', 'error')),
    verdict text,
    detail text NOT NULL DEFAULT '',
    lease_until timestamptz,
    appended_to_tests boolean NOT NULL DEFAULT false,
    created_at bigint NOT NULL,
    judged_at bigint
);

CREATE INDEX IF NOT EXISTS codenexus_v2_contest_hacks_pending
    ON public.codenexus_v2_contest_hacks (created_at ASC, id ASC)
    WHERE status IN ('queued', 'running');

CREATE INDEX IF NOT EXISTS codenexus_v2_contest_hacks_contest
    ON public.codenexus_v2_contest_hacks (contest_id, created_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_contest_hack_cases (
    id bigserial PRIMARY KEY,
    contest_id text NOT NULL REFERENCES public.codenexus_v2_contests (contest_id) ON DELETE CASCADE,
    problem_id text NOT NULL,
    revision text NOT NULL,
    hack_id bigint NOT NULL UNIQUE REFERENCES public.codenexus_v2_contest_hacks (id) ON DELETE CASCADE,
    case_index integer NOT NULL CHECK (case_index >= 0),
    payload jsonb NOT NULL CHECK (jsonb_typeof(payload) = 'object'),
    created_at bigint NOT NULL,
    UNIQUE (contest_id, problem_id, revision, case_index)
);

CREATE INDEX IF NOT EXISTS codenexus_v2_contest_hack_cases_lookup
    ON public.codenexus_v2_contest_hack_cases (contest_id, problem_id, revision, case_index);

-- D5: Contest grade appeals & arbitration
CREATE TABLE IF NOT EXISTS public.codenexus_v2_contest_appeals (
    id bigserial PRIMARY KEY,
    contest_id text NOT NULL REFERENCES public.codenexus_v2_contests (contest_id) ON DELETE CASCADE,
    submission_id text NOT NULL REFERENCES public.codenexus_v2_submissions (id) ON DELETE CASCADE,
    appellant_id text NOT NULL REFERENCES public.codenexus_v2_accounts (id),
    reason text NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 1 AND 2000),
    status text NOT NULL DEFAULT 'open'
        CHECK (status IN ('open', 'upheld', 'rejected', 'rejudged')),
    ruling_note text NOT NULL DEFAULT '',
    judge_id text REFERENCES public.codenexus_v2_accounts (id),
    rejudge_triggered boolean NOT NULL DEFAULT false,
    created_at bigint NOT NULL,
    resolved_at bigint
);

CREATE INDEX IF NOT EXISTS codenexus_v2_contest_appeals_contest
    ON public.codenexus_v2_contest_appeals (contest_id, created_at DESC, id DESC);

-- Preserve prior rulings and leave legacy duplicate requests available for manual review.
-- The submission row lock also serializes new requests on databases with duplicates.
DO $$
BEGIN
    IF to_regclass('public.codenexus_v2_contest_appeals_open') IS NULL AND NOT EXISTS (
        SELECT 1 FROM public.codenexus_v2_contest_appeals WHERE status = 'open'
        GROUP BY contest_id, submission_id HAVING count(*) > 1
    ) THEN
        CREATE UNIQUE INDEX IF NOT EXISTS codenexus_v2_contest_appeals_open
            ON public.codenexus_v2_contest_appeals (contest_id, submission_id) WHERE status = 'open';
    END IF;
END $$;
CREATE INDEX IF NOT EXISTS codenexus_v2_hacks_by_actor
    ON public.codenexus_v2_contest_hacks (contest_id, hacker_id, created_at DESC);
