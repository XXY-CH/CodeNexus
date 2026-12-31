# Multi-question classroom homework

Teachers assigned to a class can save and update a homework draft with `PUT /v2/classes/{class}/homework/{homework}` and publish it with `POST /v2/classes/{class}/homework/{homework}/publish`. Both return the homework, including its `definition` and `published` state. Use the same session and write-origin headers as the single-question classroom APIs.

```json
{
  "title": "Week 5",
  "deadline": 1796500800,
  "allow_late": true,
  "problems": [
    { "problem_id": "sum", "revision": "v1" },
    { "problem_id": "product", "revision": "v2" }
  ]
}
```

The deadline is expressed in Unix seconds. A draft can have zero questions. Publication requires 1 to 100 distinct problem IDs and uses the specified published revision of each problem. Publication preserves the order of the problems and locks the definition. Each question in the published response has a 1-based `position` and its own stable `assignment_id`.

`GET /v2/classes/{class}/homework` returns the class's homework under `homework`. `GET /v2/classes/{class}/homework/{homework}` returns one homework. The teacher who created a draft can read, update, and publish it. Enrolled students and assigned teachers can see published homework. A resource outside the caller's scope returns `404`.

Use the returned `assignment_id` as a URL-encoded value in `/v2/classes/{class}/assignments/{assignment}`. The existing question endpoints serve the problem at `/problem` and receive submissions in the languages enabled by `GET /v2/judge/languages` at `/submissions` with an `Idempotency-Key`. A new submission received after the deadline with `allow_late: false` returns `409` with `error: "deadline_passed"`. An accepted receipt can still be replayed using its original key and input.

Students read their grades at `GET /v2/classes/{class}/homework/{homework}/grade`. Its `questions` array contains each question's grade in publication order. The `totals` object sums each question's best on-time score in `on_time_basis_points` and its best late score in `late_basis_points`. `max_basis_points` is 10,000 times the number of questions. Missing judged scores add zero to their respective totals.

Assigned teachers read the class report at `GET /v2/classes/{class}/homework/{homework}/report`. Its `questions` array contains the existing per-question class reports in publication order. The `learners` array contains one row per enrolled student with their `learner_id` and `totals`, including students who have yet to submit.

Each question pins a revision and its time policy. Read `language_time_ms[language]` when present, otherwise use `limits.time_ms`. The CPU budget applies to each case. Homework deadlines use the server receipt time. [Language calibration](native-judge.md)

On a configured Linux judge node, run `cargo build --workspace --release --locked --bins` and then `python3 scripts/verify_homework_http.py`. The suite uses disposable PostgreSQL and a real Worker to exercise draft visibility, publication, scoped reads, submissions, deadlines and grade totals.
