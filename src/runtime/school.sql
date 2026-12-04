CREATE TABLE IF NOT EXISTS public.codenexus_v2_school_admins (
    school_id text NOT NULL CHECK (school_id <> ''),
    teacher_id text NOT NULL REFERENCES public.codenexus_v2_accounts(id),
    PRIMARY KEY (school_id, teacher_id)
);

CREATE TABLE IF NOT EXISTS public.codenexus_v2_school_rosters (
    school_id text NOT NULL CHECK (school_id <> ''),
    academic_year bigint NOT NULL CHECK (academic_year BETWEEN 1 AND 4294967295),
    grade smallint NOT NULL CHECK (grade BETWEEN 10 AND 12),
    publication text NOT NULL CHECK (publication IN ('initialize', 'regroup', 'promote')),
    classes jsonb NOT NULL CHECK (jsonb_typeof(classes) = 'array'),
    PRIMARY KEY (school_id, academic_year, grade)
);

-- Narrow membership discovery to candidate snapshots before expanding classes.
CREATE INDEX IF NOT EXISTS codenexus_v2_school_roster_member_idx
    ON public.codenexus_v2_school_rosters USING gin (classes jsonb_path_ops);
