CREATE TABLE IF NOT EXISTS public.codenexus_v2_problem_sequences (
    prefix TEXT PRIMARY KEY CHECK (prefix IN ('P', 'B', 'T', 'U')),
    next_number INTEGER NOT NULL CHECK (next_number >= 1000)
);

INSERT INTO public.codenexus_v2_problem_sequences (prefix, next_number)
VALUES
    ('P', 1001),
    ('B', 1001),
    ('T', 1001),
    ('U', 1001)
ON CONFLICT (prefix) DO NOTHING;
