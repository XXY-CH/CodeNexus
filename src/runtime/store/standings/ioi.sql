WITH best AS (
    SELECT s.learner_id, s.problem_id, max(t.score_basis_points) AS points
    FROM public.codenexus_v2_submissions AS s
    JOIN public.codenexus_v2_all_tasks AS t ON t.submission_id = s.id
    WHERE s.contest_id = $1 AND s.contest_official
      AND ($2::bigint IS NULL OR s.contest_received_at_us < $2)
      AND t.score_basis_points IS NOT NULL
    GROUP BY s.learner_id, s.problem_id
), totals AS (
    SELECT r.learner_id, count(*) FILTER (WHERE b.points = 10000) AS solved,
           coalesce(sum(b.points), 0)::bigint AS total,
           coalesce(jsonb_object_agg(b.problem_id, b.points) FILTER (WHERE b.problem_id IS NOT NULL), '{}'::jsonb) AS by_problem
    FROM public.codenexus_v2_active_contest_registrations AS r
    LEFT JOIN best AS b USING (learner_id)
    WHERE r.contest_id = $1
    GROUP BY r.learner_id
)
SELECT learner_id, rank() OVER (ORDER BY total DESC), solved, total, by_problem
FROM totals ORDER BY total DESC, learner_id COLLATE "C"
