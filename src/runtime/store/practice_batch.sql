, candidates AS (
    SELECT DISTINCT ON (r.id COLLATE "C") r.* FROM requests r
    JOIN public.codenexus_v2_visible_catalog c ON c.problem_id=r.problem AND c.revision=r.revision
    WHERE r.id IS NOT NULL AND r.enabled ORDER BY r.id COLLATE "C", r.ord
), inserted AS (
    INSERT INTO public.codenexus_v2_submissions(id,learner_id,problem_id,revision,received_at,source,language)
    SELECT id,owner,problem,revision,floor(extract(epoch FROM statement_timestamp()))::bigint,source,lang
    FROM candidates ORDER BY id COLLATE "C" ON CONFLICT(id) DO NOTHING RETURNING id,language
), python_tasks AS (
    INSERT INTO public.codenexus_v2_tasks(submission_id) SELECT id FROM inserted WHERE language='python3'
), cpp_tasks AS (
    INSERT INTO public.codenexus_v2_cpp_tasks(submission_id) SELECT id FROM inserted WHERE language<>'python3'
)
SELECT r.owner, r.id, (i.id IS NOT NULL AND c.ord = r.ord) IS TRUE AS created, r.enabled
FROM requests r LEFT JOIN candidates c ON c.id=r.id LEFT JOIN inserted i ON i.id=r.id ORDER BY r.ord
