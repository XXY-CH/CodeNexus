CREATE TABLE IF NOT EXISTS public.codenexus_v2_problem_references (
    problem_id text NOT NULL REFERENCES public.codenexus_v2_problem_authors(problem_id),
    revision text NOT NULL,
    reference_solutions jsonb NOT NULL CHECK (
        jsonb_typeof(reference_solutions) = 'array'
        AND jsonb_array_length(reference_solutions) BETWEEN 1 AND 4
    ),
    PRIMARY KEY (problem_id, revision)
);
