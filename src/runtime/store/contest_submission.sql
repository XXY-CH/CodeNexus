WITH eligible AS (
    SELECT contest_id, starts_at, ends_at,
           (EXTRACT(EPOCH FROM statement_timestamp()) * 1000000)::bigint AS received_at_us
    FROM public.codenexus_v2_contests
    JOIN public.codenexus_v2_active_contest_registrations USING (contest_id)
    WHERE contest_id = $1 AND learner_id = $2
      AND EXTRACT(EPOCH FROM statement_timestamp()) >= starts_at
), matching_problem AS (
    SELECT eligible.contest_id, ends_at, received_at_us, problem_id, revision,
           (SELECT tm.team_id FROM public.codenexus_v2_contest_team_members tm
            WHERE tm.contest_id = eligible.contest_id AND tm.learner_id = $2
            LIMIT 1) AS team_id
    FROM eligible
    JOIN public.codenexus_v2_contest_problems USING (contest_id)
    WHERE problem_id = $4 AND revision = $5
), enabled AS (
    SELECT public.codenexus_v2_language_enabled($6) AS language_enabled
), inserted AS (
    INSERT INTO public.codenexus_v2_submissions
        (id, learner_id, problem_id, revision, received_at, source, contest_id,
         contest_official, contest_received_at_us, language, contest_request_key, team_id)
    SELECT $8, $2, problem_id, revision, received_at_us / 1000000, $7, contest_id,
           EXTRACT(EPOCH FROM statement_timestamp()) < ends_at, received_at_us, $6, $3, team_id
    FROM matching_problem, enabled
    WHERE language_enabled
    ON CONFLICT (contest_id, learner_id, contest_request_key)
        WHERE contest_request_key IS NOT NULL DO NOTHING
    RETURNING id, language, contest_received_at_us, contest_official
), python_tasks AS (
    INSERT INTO public.codenexus_v2_tasks (submission_id)
    SELECT id FROM inserted WHERE language = 'python3'
), cpp_tasks AS (
    INSERT INTO public.codenexus_v2_cpp_tasks (submission_id)
    SELECT id FROM inserted WHERE language <> 'python3'
)
SELECT (SELECT contest_received_at_us FROM inserted) AS received_at_us,
       (SELECT contest_official FROM inserted) AS official,
       EXISTS (SELECT FROM eligible) AS eligible,
       EXISTS (SELECT FROM matching_problem) AS problem_matches,
       language_enabled
FROM enabled
