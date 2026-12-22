-- Owners see their live public-practice attempts and explicitly confirmed historical ACs.
-- Catalog consumers apply current publication visibility and count distinct online IDs.
-- Prune per-language task tables so accepted-task partial indexes can be used directly.
CREATE OR REPLACE VIEW public.codenexus_v2_practice_evidence AS
    SELECT s.learner_id AS owner, s.problem_id, (t.result = '"accepted"'::jsonb) AS solved
    FROM public.codenexus_v2_submissions s
    JOIN public.codenexus_v2_tasks t ON t.submission_id = s.id
    WHERE s.class_id IS NULL AND s.contest_id IS NULL AND s.language = 'python3'
    UNION ALL
    SELECT s.learner_id AS owner, s.problem_id, (t.result = '"accepted"'::jsonb) AS solved
    FROM public.codenexus_v2_submissions s
    JOIN public.codenexus_v2_cpp_tasks t ON t.submission_id = s.id
    WHERE s.class_id IS NULL AND s.contest_id IS NULL AND s.language <> 'python3'
    UNION ALL
    SELECT owner, problem_id, true FROM public.codenexus_v2_legacy_receipts WHERE confirmed_public_ac;
