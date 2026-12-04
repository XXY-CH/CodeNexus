#!/usr/bin/env python3
"""Verify judge configuration, sample execution, and audited correction via HTTP."""

from concurrent.futures import ThreadPoolExecutor
import json
from uuid import uuid4

from bench_status_http import loopback_binds
from practice_fixture import practice_fixture
from verify_web import COOKIE, SUBMIT, http_requests, run_worker, web_fixture
from verify_web_phase2 import SAMPLES, samples_fixture
from verify_web_phase3 import (
    ADMIN, AUTHOR, AUTHOR_PROBLEM, DRAFT, FOREIGN_TEACHER, LEARNER, OUTSIDER,
    PROBLEM, PUBLIC_PROBLEM, register_accounts,
)


CHECKER = "def check(problem_input, expected, actual):\n return actual.strip() == b'3'\n"
INTERACTOR = (
    "def interact(problem_input, expected, send_line, read_line):\n"
    " send_line(problem_input.strip())\n"
    " return read_line() == expected.strip()\n"
)


def verify(address, origin, database_url, sql):
    request = http_requests(address)
    cookies = register_accounts(request, origin, sql)
    sql("INSERT INTO codenexus_v2_site_operators (teacher_id) VALUES ('author');")

    def api(method, path, status=200, *, actor=AUTHOR, payload=None):
        response, body = request(method, path, status, cookie=cookies.get(actor),
                                 headers={"Origin": origin}, payload=payload)
        if path.startswith(("/v2/teacher", "/v2/ops", SAMPLES)):
            assert response["Cache-Control"] == "no-store"
        return json.loads(body) if body and status < 300 else None

    def edit(suffix, revision):
        return f"{AUTHOR_PROBLEM}/{suffix}?revision={revision}"

    checker_body = {"mode": "checker", "source": CHECKER}
    judge = edit("draft/judge", "v2")
    api("PUT", judge, 404, payload=checker_body)
    for rev in ("v1", "v2", "v3"):
        api("PUT", edit("draft", rev), 204, payload=DRAFT)
    api("PUT", judge, 401, actor=None, payload=checker_body)
    api("PUT", judge, 403, actor=LEARNER, payload=checker_body)
    api("PUT", judge, 404, actor=FOREIGN_TEACHER, payload=checker_body)
    api("PUT", judge, 400, payload=checker_body | {"interactor_source": INTERACTOR})
    api("PUT", judge, 400, payload=checker_body | {"source": ""})
    api("PUT", judge, 204, payload={"mode": "interactive", "source": INTERACTOR})
    api("PUT", judge, 204, payload={"mode": "text"})
    assert api("GET", edit("draft", "v2"))["interactor_source"] is None
    api("PUT", judge, 204, payload=checker_body)
    api("PUT", edit("draft", "v2"), 204, payload=DRAFT)
    draft = api("GET", edit("draft", "v2"))
    assert draft["checker_source"] == CHECKER and draft["interactor_source"] is None
    api("PUT", edit("draft/judge", "v3"), 204,
        payload={"mode": "interactive", "source": INTERACTOR})

    def publish(rev):
        api("POST", edit("publish", rev), 204, payload={"visibility": "public_now"})

    publish("v1")
    submission = {
        "problem_id": PROBLEM, "revision": "v1", "request_id": "original",
        "language": "python3", "source": "print(3)",
    }
    receipt = api("POST", SUBMIT, 202, actor=LEARNER, payload=submission)
    run_worker(database_url)
    ops = "/v2/ops/submissions/" + receipt["submission_id"]
    assert api("GET", ops)["result"] == "wrong_answer"
    publish("v2")
    api("PUT", judge, 409, payload={"mode": "text"})
    released = f"{AUTHOR_PROBLEM}/revisions/v2"
    assert api("GET", released)["checker_source"] == CHECKER
    api("GET", released, 404, actor=FOREIGN_TEACHER)
    student_problem = api("GET", PUBLIC_PROBLEM, actor=LEARNER)
    assert {"checker_source", "interactor_source", "hidden_cases"}.isdisjoint(student_problem)

    sample = {
        "problem_id": PROBLEM, "revision": "v2", "sample_id": "sample",
        "language": "python3", "source": "print(3)", "scope": {"kind": "practice"},
    }
    feedback = api("POST", SAMPLES, actor=LEARNER, payload=sample)
    assert feedback["result"] == "accepted" and feedback["judge_mode"] == "checker", feedback
    assert feedback["actual"]["text"] == "3\n" and feedback["first_different_line"] is None
    job = SAMPLES + "/" + feedback["job_id"]
    assert api("GET", job, actor=LEARNER) == feedback
    api("GET", job, 404, actor=OUTSIDER)
    rejected = api("POST", SAMPLES, actor=LEARNER, payload=sample | {"source": "print(2)"})
    assert rejected["result"] == "wrong_answer" and rejected["first_different_line"] is None

    correction = {
        "context": {"kind": "practice"}, "problem_id": PROBLEM, "original_revision": "v1",
        "expected_judge_revision": "v1", "judge_revision": "v2", "request_id": "correct-practice",
    }
    correction_path = "/v2/ops/corrections"
    api("POST", correction_path, 403, actor=LEARNER, payload=correction)
    api("POST", correction_path + "?school_id=north", 404, actor=ADMIN, payload=correction)
    # Each client can observe either result depending on which transaction gets the key first.
    def correct():
        from http.client import HTTPConnection
        conn = HTTPConnection(address, timeout=40)
        try:
            conn.request("POST", correction_path, json.dumps(correction), headers={
                "Origin": origin, "Cookie": f"{COOKIE}={cookies[AUTHOR]}",
                "Content-Type": "application/json",
            })
            response = conn.getresponse()
            return response.status, json.loads(response.read())
        finally:
            conn.close()
    with ThreadPoolExecutor(max_workers=2) as pool:
        results = sorted(pool.map(lambda _: correct(), range(2)))
    assert results == [
        (200, {"outcome": "already_requested", "submissions": 1}),
        (202, {"outcome": "requeued", "submissions": 1}),
    ], results
    api("POST", correction_path, 409, payload=correction | {"judge_revision": "other"})
    api("POST", correction_path, 409, payload=correction | {"request_id": "stale"})
    assert sql("SELECT count(*) FROM codenexus_v2_correction_attempts;") == "1"
    run_worker(database_url)
    corrected = api("GET", ops)
    assert corrected["result"] == "accepted"
    assert corrected["revision"] == "v1" and corrected["judge_revision"] == "v2"

    publish("v3")
    interactive = api("POST", SAMPLES, actor=LEARNER, payload=sample | {
        "revision": "v3", "source": "print(int(input()) + 1, flush=True)",
    })
    assert interactive["result"] == "accepted" and interactive["judge_mode"] == "interactive"
    assert interactive["actual"] is None and interactive["first_different_line"] is None
    interactive_receipt = api("POST", SUBMIT, 202, actor=LEARNER, payload=submission | {
        "revision": "v3", "request_id": "interactive", "source": "print(int(input()) + 1, flush=True)",
    })
    run_worker(database_url)
    assert api("GET", "/v2/ops/submissions/" + interactive_receipt["submission_id"])["result"] == "accepted"


def main():
    sample_address = loopback_binds()[0]
    token = uuid4().hex
    env = {"CODENEXUS_WEB_SAMPLES_UPSTREAM": sample_address, "CODENEXUS_SAMPLES_TOKEN": token}
    with practice_fixture() as (_, url, upstream, sql):
        with samples_fixture(url, sample_address, token), web_fixture(url, upstream, env) as (address, origin):
            verify(address, origin, url, sql)
    print("Judge configuration, samples, and correction HTTP acceptance passed.")


if __name__ == "__main__":
    main()
