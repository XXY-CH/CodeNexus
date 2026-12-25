WITH entrants AS (
    SELECT t.team_id AS entrant_id,
           t.team_id AS team_id,
           t.name AS team_name,
           array_agg(m.learner_id ORDER BY m.joined_at ASC, m.learner_id COLLATE "C") AS members
    FROM public.codenexus_v2_contest_teams AS t
    JOIN public.codenexus_v2_contest_team_members AS m ON m.team_id = t.team_id
    JOIN public.codenexus_v2_active_contest_registrations AS r
      ON r.contest_id = m.contest_id AND r.learner_id = m.learner_id
    WHERE t.contest_id = $1
    GROUP BY t.team_id, t.name
    UNION ALL
    SELECT r.learner_id AS entrant_id,
           NULL::text AS team_id,
           NULL::text AS team_name,
           NULL::text[] AS members
    FROM public.codenexus_v2_active_contest_registrations AS r
    WHERE r.contest_id = $1
      AND NOT EXISTS (
          SELECT 1 FROM public.codenexus_v2_contest_team_members AS m
          WHERE m.contest_id = r.contest_id AND m.learner_id = r.learner_id
      )
), latest AS (
    SELECT DISTINCT ON (COALESCE(s.team_id, m.team_id, s.learner_id), s.problem_id)
           COALESCE(s.team_id, m.team_id, s.learner_id) AS entrant_id,
           s.problem_id,
           t.score_basis_points AS points
    FROM public.codenexus_v2_submissions AS s
    LEFT JOIN public.codenexus_v2_contest_team_members AS m
      ON m.contest_id = s.contest_id AND m.learner_id = s.learner_id
    JOIN public.codenexus_v2_all_tasks AS t ON t.submission_id = s.id
    WHERE s.contest_id = $1 AND s.contest_official
      AND ($2::bigint IS NULL OR s.contest_received_at_us < $2)
      AND t.score_basis_points IS NOT NULL
    ORDER BY COALESCE(s.team_id, m.team_id, s.learner_id),
             s.problem_id,
             s.contest_received_at_us DESC,
             s.id COLLATE "C" DESC
), totals AS (
    SELECT e.entrant_id,
           e.team_id,
           e.team_name,
           e.members,
           count(*) FILTER (WHERE l.points = 10000) AS solved,
           coalesce(sum(l.points), 0)::bigint AS total,
           coalesce(jsonb_object_agg(l.problem_id, l.points) FILTER (WHERE l.problem_id IS NOT NULL), '{}'::jsonb) AS by_problem
    FROM entrants AS e
    LEFT JOIN latest AS l USING (entrant_id)
    GROUP BY e.entrant_id, e.team_id, e.team_name, e.members
)
SELECT entrant_id, rank() OVER (ORDER BY total DESC), solved, total, by_problem,
       team_id, team_name, members
FROM totals ORDER BY total DESC, entrant_id COLLATE "C"
