-- Synthetic source rows for an empty database initialized with app_uoj233.sql.
-- Load once into a disposable source DB. Repeatability tests rerun the V2
-- importer against that same source, not this seed against an existing DB.
-- Plain source text and verdict strings below are fixture conventions.
INSERT INTO user_info
    (username, email, password, svn_password, qq, ac_num, register_time,
     remote_addr, http_x_forwarded_for, remember_token, motto)
VALUES
    ('fixture_ada', 'ada@example.invalid', '', '', 0, 2, '2026-01-01 09:00:00', '', '', '', ''),
    ('fixture_lin', 'lin@example.invalid', '', '', 0, 0, '2026-01-01 09:05:00', '', '', '', '');

INSERT INTO problems (id, title, is_hidden, zan, ac_num, submit_num) VALUES
    (101, 'Print seven', 0, 0, 1, 3),
    (102, 'Print eight', 1, 0, 1, 1);
INSERT INTO problems_contents (id, statement, statement_md) VALUES
    (101, '<p>Print 7.</p>', 'Print 7.'),
    (102, '<p>Print 8.</p>', 'Print 8.');

INSERT INTO contests (id, name, start_time, last_min, player_num, status, extra_config, zan)
VALUES (201, 'Fixture round', '2026-01-05 10:00:00', 60, 1, 'finished', '{}', 0);
INSERT INTO contests_problems (problem_id, contest_id) VALUES (102, 201);
INSERT INTO contests_registrants (username, user_rating, contest_id, has_participated, `rank`)
VALUES ('fixture_ada', 1500, 201, 1, 1);

INSERT INTO submissions
    (id, problem_id, contest_id, submit_time, submitter, content, language,
     tot_size, judge_time, result, status, score, used_time, used_memory, is_hidden, status_details)
VALUES
    (301, 101, NULL, '2026-01-04 10:00:00', 'fixture_lin', 'print(0)', 'Python3', 8,
     '2026-01-04 10:00:01', 'Wrong Answer', 'Judged', 0, 10, 1024, 0, ''),
    (302, 101, NULL, '2026-01-04 10:01:00', 'fixture_ada', 'print(7)', 'Python3', 8,
     '2026-01-04 10:01:01', 'Accepted', 'Judged', 100, 10, 1024, 0, ''),
    (303, 101, NULL, '2026-01-04 10:02:00', 'fixture_ada', 'print(7)', 'Python3', 8,
     '2026-01-04 10:02:01', 'Accepted', 'Judged', 100, 11, 1024, 0, ''),
    (304, 102, 201, '2026-01-05 10:10:00', 'fixture_ada', 'print(8)', 'Python3', 8,
     '2026-01-05 10:10:01', 'Accepted', 'Judged', 100, 10, 1024, 1, '');

INSERT INTO contests_submissions (contest_id, submitter, problem_id, submission_id, score, penalty)
VALUES (201, 'fixture_ada', 102, 304, 100, 600);
