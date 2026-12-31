#!/usr/bin/env python3
"""Verify problem authoring and classroom judging through the Web gateway."""

import base64
import csv
import hashlib
from http.client import HTTPConnection
from http.cookies import SimpleCookie
from io import StringIO
import json
from time import sleep, time
from urllib.parse import quote

from practice_fixture import practice_fixture
from verify_web import COOKIE, REGISTER, SESSION, http_requests, run_worker, web_fixture


PASSWORD = "phase3-acceptance"
AUTHOR = "author"
ADMIN = "north-admin"
FOREIGN_ADMIN = "south-admin"
FOREIGN_TEACHER = "south-teacher"
LEARNER = "learner"
ABSENT = '=absent,"csv"'
OUTSIDER = "south-student"
PROBLEM = "class/plus+one"
REVISION = "v1"
PUBLIC_PROBLEM = "/v2/problems/" + quote(PROBLEM, safe="")
AUTHOR_PROBLEMS = "/v2/teacher/problems"
AUTHOR_PROBLEM = AUTHOR_PROBLEMS + "/" + quote(PROBLEM, safe="")
HIDDEN = {"input": "97654321\n", "expected": "97654322\n"}
SAMPLE = {"id": "sample", "input": "1\n", "expected": "2\n"}
DRAFT = {
    "title": "Plus one",
    "statement": "Print the integer plus one.",
    "difficulty": "introductory",
    "tags": ["math"],
    "samples": [SAMPLE],
    "hidden_cases": [HIDDEN],
    "limits": {"time_ms": 1000, "memory_mib": 128, "time_policy": "language_v1"},
    "subtasks": [{"case_count": 1, "score_basis_points": 10000}],
}
CORRECT_SOURCE = "print(int(input()) + 1)\n"


def register_accounts(request, origin, sql):
    headers = {"Origin": origin}
    teachers = (AUTHOR, ADMIN, FOREIGN_ADMIN, FOREIGN_TEACHER)
    accounts = teachers + (LEARNER, ABSENT, OUTSIDER)
    for account in accounts:
        request("POST", REGISTER, 201, payload={"id": account, "password": PASSWORD}, headers=headers)
    # Privileged roles and school grants are provisioned outside the browser API.
    sql("""
        UPDATE codenexus_v2_accounts SET role = 'teacher'
        WHERE id IN ('author', 'north-admin', 'south-admin', 'south-teacher');
        INSERT INTO codenexus_v2_school_admins (school_id, teacher_id)
        VALUES ('north', 'north-admin'), ('south', 'south-admin');
    """)
    cookies = {}
    for account in accounts:
        response, _ = request(
            "POST", SESSION, 204, payload={"id": account, "password": PASSWORD}, headers=headers
        )
        cookies[account] = SimpleCookie(response["Set-Cookie"])[COOKIE].value
    return cookies


def verify_diagram(address, origin, request, cookies):
    png = base64.b64decode(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
    )
    for actor, status in [(LEARNER, 403), (AUTHOR, 201)]:
        conn = HTTPConnection(address, timeout=10)
        try:
            conn.request("POST", "/v2/teacher/media", png, {
                "Origin": origin, "Cookie": f"{COOKIE}={cookies[actor]}", "Content-Type": "image/png",
            })
            response = conn.getresponse()
            body = response.read()
            assert response.status == status, (actor, response.status)
        finally:
            conn.close()
    asset = json.loads(body)
    assert asset["size_bytes"] == len(png) and asset["sha256"] == hashlib.sha256(png).hexdigest()
    headers, image = request("GET", asset["url"], cookie=cookies[LEARNER])
    assert image == png and headers["Content-Type"] == "image/png"
    assert headers["X-Content-Type-Options"] == "nosniff"
    assert "default-src 'none'" in headers["Content-Security-Policy"]


def verify_authoring(api):
    draft = AUTHOR_PROBLEM + "/draft?revision=" + REVISION
    publish = AUTHOR_PROBLEM + "/publish?revision=" + REVISION
    publication = AUTHOR_PROBLEM + "/publication?revision=" + REVISION
    revisions = AUTHOR_PROBLEM + "/revisions"
    revision = AUTHOR_PROBLEM + "/revisions/" + REVISION
    api("GET", AUTHOR_PROBLEMS, 401)
    api("PUT", draft, 403, actor=LEARNER, payload=DRAFT)
    api("PUT", draft, 403, actor=AUTHOR, payload=DRAFT, origin="https://other.invalid")
    api("PUT", draft, 400, actor=AUTHOR,
        payload=DRAFT | {"limits": DRAFT["limits"] | {"time_policy": "unknown"}})
    api("PUT", draft, 204, actor=AUTHOR, payload=DRAFT)
    assert api("GET", AUTHOR_PROBLEMS, actor=AUTHOR)["problems"] == [PROBLEM]
    authored = api("GET", draft, actor=AUTHOR)
    assert authored["problem"]["samples"] == [SAMPLE]
    assert authored["problem"]["limits"] == DRAFT["limits"]
    assert authored["hidden_cases"] == [HIDDEN]
    assert authored["subtasks"] == DRAFT["subtasks"]
    assert api("GET", revisions, actor=AUTHOR)["revisions"] == [{
        "revision": REVISION, "title": DRAFT["title"], "published": False, "public_at": None,
    }]
    api("GET", draft, 404, actor=FOREIGN_TEACHER)
    api("GET", PUBLIC_PROBLEM, 404)
    api("POST", publish, 204, actor=AUTHOR, payload={"visibility": "scoped"})
    assert api("GET", revision, actor=AUTHOR)["hidden_cases"] == [HIDDEN]
    api("GET", revision, 404, actor=FOREIGN_TEACHER)
    scheduled = int(time()) + 3600
    api("PUT", publication, 204, actor=AUTHOR, payload={
        "visibility": "public_at", "public_at": scheduled,
    })
    assert api("GET", revisions, actor=AUTHOR)["revisions"] == [{
        "revision": REVISION, "title": DRAFT["title"], "published": True, "public_at": scheduled,
    }]
    api("GET", PUBLIC_PROBLEM, 404, actor=LEARNER)


def verify_rosters(api):
    north = "/v2/schools/north/rosters/2026/10"
    south = "/v2/schools/south/rosters/2026/10"
    enrolled = [LEARNER, ABSENT]
    initial = {"classes": [{"label": "1", "students": enrolled, "teachers": [AUTHOR]}]}
    other_school = {
        "classes": [{"label": "1", "students": [OUTSIDER], "teachers": [FOREIGN_TEACHER]}]
    }
    api("POST", north, 403, actor=FOREIGN_ADMIN, payload=initial)
    api("POST", north, 403, actor=AUTHOR, payload=initial)
    snapshot = api("POST", north, actor=ADMIN, payload=initial)
    assert set(snapshot["classes"][0]["students"]) == set(enrolled)
    class_id = snapshot["classes"][0]["class_id"]
    other_id = api("POST", south, actor=FOREIGN_ADMIN, payload=other_school)["classes"][0]["class_id"]
    assert other_id != class_id
    assert api("GET", north, actor=ADMIN) == snapshot
    api("GET", north, 403, actor=AUTHOR)
    api("GET", north, 403, actor=FOREIGN_ADMIN)
    api("GET", south, 403, actor=ADMIN)

    next_classes = [
        {"label": "A1", "students": [LEARNER], "teachers": [AUTHOR]},
        {"label": "B1", "students": [ABSENT], "teachers": []},
    ]
    regroup = north + "/regroup"
    api("POST", regroup, 400, actor=ADMIN, payload={"classes": next_classes[:1]})
    next_roster = api("POST", regroup, actor=ADMIN, payload={"classes": next_classes})
    assert next_roster["academic_year"] == 2027 and next_roster["grade"] == 11
    assert {row["label"]: row["students"] for row in next_roster["classes"]} == {
        "A1": [LEARNER], "B1": [ABSENT],
    }
    promote = "/v2/schools/north/rosters/2027/11/promote"
    promoted = api("POST", promote, actor=ADMIN, payload={
        "teachers": [{"label": "A1", "teachers": []}, {"label": "B1", "teachers": [AUTHOR]}],
    })
    assert promoted["academic_year"] == 2028 and promoted["grade"] == 12
    assert {row["label"]: row["students"] for row in promoted["classes"]} == {
        "A1": [LEARNER], "B1": [ABSENT],
    }
    assert {row["label"]: row["teachers"] for row in promoted["classes"]} == {
        "A1": [], "B1": [AUTHOR],
    }
    assert api("GET", north, actor=ADMIN) == snapshot
    my_classes = "/v2/me/classes?academic_year=2026"
    assert api("GET", my_classes, actor=LEARNER)["classes"] == [{
        "class_id": class_id, "school_id": "north", "academic_year": 2026,
        "grade": 10, "label": "1", "teachers": [AUTHOR],
    }]
    assert api("GET", my_classes, actor=OUTSIDER)["classes"][0]["class_id"] == other_id
    return class_id


def assert_student_problem(problem):
    assert problem["revision"] == REVISION
    assert problem["samples"] == [SAMPLE]
    assert problem["limits"] == DRAFT["limits"]
    times = problem["language_time_ms"]
    assert len(times) == 9 and times["python3"] > times["cpp"] == 1000
    serialized = json.dumps(problem)
    for value in ("hidden_cases", "checker_source", "interactor_source",
                  HIDDEN["input"].strip(), HIDDEN["expected"].strip()):
        assert value not in serialized, value


def verify_assignment(api, database_url, sql, class_id):
    assignments = f"/v2/classes/{quote(class_id, safe='')}/assignments"
    assignment = assignments + "/week-1"

    def database_seconds():
        return int(sql("SELECT floor(extract(epoch FROM statement_timestamp()))::bigint;"))

    deadline = database_seconds() + 5
    definition = {
        "assignment_id": "week-1", "problem_id": PROBLEM, "revision": REVISION, "deadline": deadline,
    }
    api("POST", assignments, 403, actor=LEARNER, payload=definition)
    api("POST", assignments, 404, actor=FOREIGN_TEACHER, payload=definition)
    published = api("POST", assignments, 201, actor=AUTHOR, payload=definition)
    assert published == definition | {"class_id": class_id}
    submissions = assignment + "/submissions"
    # This passes the sample but fails the distinct input used by formal judging.
    first = {"language": "python3", "source": "print(2)\n"}
    on_time = api("POST", submissions, 202, actor=LEARNER, payload=first, key="attempt")

    assert api("POST", assignments, 201, actor=AUTHOR, payload=definition) == published
    api("POST", assignments, 409, actor=AUTHOR, payload=definition | {"deadline": deadline + 60})
    assert api("GET", assignments, actor=LEARNER)["assignments"] == [published]
    assert api("GET", assignment, actor=LEARNER) == published
    assert_student_problem(api("GET", assignment + "/problem", actor=LEARNER))
    for suffix in ("", "/problem", "/grade"):
        api("GET", assignment + suffix, 404, actor=OUTSIDER)
    for suffix in ("/report", "/report.csv"):
        api("GET", assignment + suffix, 403, actor=LEARNER)
        api("GET", assignment + suffix, 404, actor=FOREIGN_TEACHER)
        api("GET", assignment + suffix, 404, actor=ADMIN)

    api("POST", submissions, 401, payload=first, key="attempt")
    api("POST", submissions, 404, actor=OUTSIDER, payload=first, key="attempt")
    api("POST", submissions, 400, actor=LEARNER, payload=first)
    assert api("POST", submissions, 202, actor=LEARNER, payload=first, key="attempt") == on_time
    correct = first | {"source": CORRECT_SOURCE}
    api("POST", submissions, 409, actor=LEARNER, payload=correct, key="attempt")
    assert api("GET", assignment + "/grade", actor=LEARNER)["has_pending"] is True
    run_worker(database_url)

    # Receipt timestamps use whole seconds and include the deadline in on-time grading.
    sleep(max(0, deadline + 1 - database_seconds()))
    late = api("POST", submissions, 202, actor=LEARNER, payload=correct, key="late")
    run_worker(database_url)
    assert api("POST", submissions, 202, actor=LEARNER, payload=first, key="attempt") == on_time
    assert late != on_time
    grade = api("GET", assignment + "/grade", actor=LEARNER)
    assert grade["has_submission"] and not grade["has_pending"] and not grade["has_system_error"]
    assert grade["on_time"]["submission_id"] == on_time["submission_id"], grade
    assert grade["on_time"]["result"] == "wrong_answer"
    assert grade["on_time"]["score_basis_points"] == 0
    assert grade["on_time"]["received_at"] <= deadline < grade["late"]["received_at"]
    assert grade["late"]["submission_id"] == late["submission_id"]
    assert grade["late"]["result"] == "accepted" and grade["late"]["score_basis_points"] == 10000
    absent = api("GET", assignment + "/grade", actor=ABSENT)
    assert absent == {
        "learner_id": ABSENT, "has_submission": False, "has_pending": False,
        "has_system_error": False, "on_time": None, "late": None,
    }
    report = api("GET", assignment + "/report", actor=AUTHOR)
    assert {row["learner_id"]: row for row in report["learners"]} == {LEARNER: grade, ABSENT: absent}

    history = f"{assignment}/learners/{LEARNER}/submissions"
    entries = api("GET", history, actor=AUTHOR)["entries"]
    assert [row["submission_id"] for row in entries] == [late["submission_id"], on_time["submission_id"]]
    assert api("GET", history, actor=LEARNER)["entries"] == entries
    api("GET", history, 404, actor=ABSENT)
    source = f"{submissions}/{late['submission_id']}/source"
    assert api("GET", source, actor=AUTHOR)["source"] == CORRECT_SOURCE
    api("GET", source, 404, actor=FOREIGN_TEACHER)
    rows = api("GET", assignment + "/report.csv", actor=AUTHOR)
    csv_report = {row["learner_id"]: row for row in rows}
    assert csv_report[LEARNER]["on_time_score_basis_points"] == "0"
    assert csv_report[LEARNER]["late_score_basis_points"] == "10000"
    assert csv_report["'" + ABSENT]["has_submission"] == "false"
    assert csv_report["'" + ABSENT]["on_time_score_basis_points"] == ""

    ops = "/v2/ops/submissions/" + late["submission_id"]
    api("GET", ops + "?school_id=north", 403, actor=AUTHOR)
    api("GET", ops + "?school_id=south", 404, actor=FOREIGN_ADMIN)
    api("GET", ops, 403, actor=ADMIN)
    assert api("GET", ops + "?school_id=north", actor=ADMIN)["result"] == "accepted"
    retry = ops + "/rejudge?school_id=north"
    body = {"request_id": "teacher-review"}
    assert api("POST", retry, 202, actor=ADMIN, payload=body)["outcome"] == "requeued"
    run_worker(database_url)
    assert api("POST", retry, actor=ADMIN, payload=body)["outcome"] == "already_requested"
    assert api("GET", assignment + "/grade", actor=LEARNER)["late"] == grade["late"]


def main():
    with practice_fixture() as (_, database_url, upstream, sql):
        with web_fixture(database_url, upstream, {"CODENEXUS_GUEST_PUBLIC_ACCESS": "1"}) as (address, web_origin):
            request = http_requests(address)
            cookies = register_accounts(request, web_origin, sql)
            verify_diagram(address, web_origin, request, cookies)

            def api(method, path, status=200, *, actor=None, payload=None, key=None, origin=web_origin):
                headers = {"Origin": origin}
                if key is not None:
                    headers["Idempotency-Key"] = key
                response, body = request(
                    method, path, status, cookie=cookies.get(actor), payload=payload, headers=headers,
                )
                if not path.startswith("/v2/problems"):
                    assert response["Cache-Control"] == "no-store", path
                if status < 300 and body:
                    if path.endswith(".csv"):
                        assert response["Content-Type"].startswith("text/csv")
                        return list(csv.DictReader(StringIO(body.decode())))
                    return json.loads(body)

            verify_authoring(api)
            class_id = verify_rosters(api)
            verify_assignment(api, database_url, sql, class_id)
            api("PUT", AUTHOR_PROBLEM + "/publication?revision=" + REVISION, 204,
                actor=AUTHOR, payload={"visibility": "public_now"})
            assert_student_problem(api("GET", PUBLIC_PROBLEM))
    print("Web phase 3 verified with PostgreSQL, Axum, and Docker judging.")


if __name__ == "__main__":
    main()
