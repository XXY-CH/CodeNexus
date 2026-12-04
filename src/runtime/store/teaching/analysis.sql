SELECT a.problem_id, COALESCE(p.tags, ARRAY[]::text[]) AS tags,
       cardinality(a.students) AS enrolled, activity.*
FROM public.codenexus_v2_assignments a
LEFT JOIN public.codenexus_v2_scoped_statements p USING (problem_id, revision)
CROSS JOIN LATERAL (
    SELECT count(DISTINCT s.learner_id) AS submitted,
           count(*) FILTER (WHERE t.result <> $5) AS graded_attempts,
           count(DISTINCT s.learner_id) FILTER (WHERE t.result <> $5) AS graded_learners,
           count(DISTINCT s.learner_id) FILTER (WHERE t.result = $4) AS passed_learners
    FROM public.codenexus_v2_submissions s
    LEFT JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
    WHERE s.class_id = a.class_id AND s.assignment_id = a.assignment_id
      AND s.learner_id = ANY(a.students)
) activity
WHERE a.class_id = $1 AND a.assignment_id = $2 AND $3 = ANY(a.teachers)
