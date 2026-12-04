#!/usr/bin/env python3
"""Verify multi-question classroom homework against Axum, PostgreSQL and the judge."""

import json
from urllib.parse import quote

from practice_fixture import practice_fixture
from verify_web import http_requests, run_worker, web_fixture
from verify_web_phase3 import (
    ABSENT, AUTHOR, AUTHOR_PROBLEMS, CORRECT_SOURCE, DRAFT, FOREIGN_TEACHER,
    LEARNER, OUTSIDER, PROBLEM, REVISION, assert_student_problem, register_accounts,
    verify_rosters,
)
from verify_web_phase4 import api_for, database_seconds, publish_problem


def verify_homework(api, request, origin, cookies, database_url, sql, class_id):
    class_path = f"/v2/classes/{quote(class_id, safe='')}"
    base = class_path + "/homework"
    homework = base + "/multi"
    another_problem = "homework-second"
    author_path = AUTHOR_PROBLEMS + "/" + another_problem
    api("PUT", author_path + "/draft?revision=" + REVISION, 204, actor=AUTHOR, payload=DRAFT)
    api("POST", author_path + "/publish?revision=" + REVISION, 204,
        actor=AUTHOR, payload={"visibility": "scoped"})
    now = database_seconds(sql)
    definition = {
        "title": "Two problems",
        "deadline": now + 3600,
        "allow_late": True,
        "problems": [
            {"problem_id": PROBLEM, "revision": REVISION},
            {"problem_id": another_problem, "revision": REVISION},
        ],
    }

    api("GET", base, 401)
    api("GET", base, 404, actor=OUTSIDER)
    api("PUT", homework, 403, actor=LEARNER, payload=definition)
    api("PUT", homework, 404, actor=FOREIGN_TEACHER, payload=definition)
    api("PUT", homework, 403, actor=AUTHOR, payload=definition,
        request_origin="https://other.invalid")
    api("PUT", homework, actor=AUTHOR, payload=definition | {"problems": []})
    api("POST", homework + "/publish", 400, actor=AUTHOR)
    invalid_problem = definition["problems"][1] | {"revision": "missing"}
    invalid = definition | {"problems": [definition["problems"][0], invalid_problem]}
    invalid_draft = api("PUT", homework, actor=AUTHOR, payload=invalid)
    api("POST", homework + "/publish", 404, actor=AUTHOR)
    assert api("GET", homework, actor=AUTHOR) == invalid_draft
    draft = api("PUT", homework, actor=AUTHOR, payload=definition | {"title": "Draft"})
    assert not draft["published"] and draft["questions"] == []
    assert api("GET", base, actor=AUTHOR)["homework"] == [draft]
    assert api("GET", homework, actor=AUTHOR) == draft
    assert api("GET", base, actor=LEARNER)["homework"] == []
    api("GET", homework, 404, actor=LEARNER)
    api("GET", homework + "/report", 404, actor=AUTHOR)
    api("GET", homework + "/grade", 404, actor=LEARNER)
    updated = api("PUT", homework, actor=AUTHOR, payload=definition)
    assert updated["definition"] == definition
    api("POST", homework + "/publish", 403, actor=LEARNER)
    api("POST", homework + "/publish", 404, actor=FOREIGN_TEACHER)
    published = api("POST", homework + "/publish", actor=AUTHOR)
    assert published["published"] and published["definition"] == definition
    assert api("POST", homework + "/publish", actor=AUTHOR) == published
    assert api("GET", base, actor=LEARNER)["homework"] == [published]
    assert api("GET", homework, actor=LEARNER) == published
    api("PUT", homework, 409, actor=AUTHOR, payload=definition)
    api("GET", homework + "/report", 403, actor=LEARNER)
    api("GET", homework + "/report", 404, actor=FOREIGN_TEACHER)
    api("GET", homework + "/grade", 403, actor=AUTHOR)
    api("GET", homework + "/grade", 404, actor=OUTSIDER)

    assignments = class_path + "/assignments"
    assert api("GET", assignments, actor=LEARNER)["assignments"] == []

    def question_paths(homework_detail):
        assert [row["position"] for row in homework_detail["questions"]] == [1, 2]
        paths = [
            assignments + "/" + quote(row["assignment_id"], safe="")
            for row in homework_detail["questions"]
        ]
        assert len(set(paths)) == 2
        for path, problem in zip(paths, definition["problems"]):
            assert api("GET", path, actor=LEARNER)["problem_id"] == problem["problem_id"]
            assert_student_problem(api("GET", path + "/problem", actor=LEARNER))
            api("GET", path + "/problem", 404, actor=OUTSIDER)
        return paths

    def submit(question, key, *, actor=LEARNER, status=202):
        return api("POST", question + "/submissions", status, actor=actor, key=key,
                   payload={"language": "python3", "source": CORRECT_SOURCE})

    first, second = question_paths(published)
    submit(first, "one", actor=OUTSIDER, status=404)
    first_receipt = submit(first, "one")
    assert submit(first, "one") == first_receipt
    assert submit(second, "one") != first_receipt
    run_worker(database_url)
    run_worker(database_url)

    def assert_grade(path, on_time, late):
        totals = {
            "on_time_basis_points": on_time,
            "late_basis_points": late,
            "max_basis_points": 20000,
        }
        grade = api("GET", path + "/grade", actor=LEARNER)
        assert len(grade["questions"]) == 2 and grade["totals"] == totals, grade
        report = api("GET", path + "/report", actor=AUTHOR)
        assert len(report["questions"]) == 2, report
        by_learner = {row["learner_id"]: row["totals"] for row in report["learners"]}
        assert by_learner == {
            LEARNER: totals,
            ABSENT: totals | {"on_time_basis_points": 0, "late_basis_points": 0},
        }, report

    assert_grade(homework, 20000, 0)
    for late_allowed in (True, False):
        path = base + ("/late" if late_allowed else "/closed")
        api("PUT", path, actor=AUTHOR, payload=definition | {
            "deadline": now - 60, "allow_late": late_allowed,
        })
        [question, _] = question_paths(api("POST", path + "/publish", actor=AUTHOR))
        if late_allowed:
            submit(question, "after-deadline")
            run_worker(database_url)
            assert_grade(path, 0, 10000)
        else:
            _, body = request("POST", question + "/submissions", 409, cookie=cookies[LEARNER],
                              payload={"language": "python3", "source": CORRECT_SOURCE},
                              headers={"Origin": origin, "Idempotency-Key": "after-deadline"})
            assert json.loads(body)["error"] == "deadline_passed", body
            assert_grade(path, 0, 0)


def main():
    with practice_fixture() as (_, database_url, upstream, sql):
        with web_fixture(database_url, upstream) as (address, origin):
            request = http_requests(address)
            cookies = register_accounts(request, origin, sql)
            api = api_for(address, origin, cookies)
            publish_problem(api)
            class_id = verify_rosters(api)
            verify_homework(api, request, origin, cookies, database_url, sql, class_id)
    print("Multi-question homework verified with PostgreSQL, Axum and Docker judging.")


if __name__ == "__main__":
    main()
