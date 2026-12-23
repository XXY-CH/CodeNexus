#!/usr/bin/env python3
"""Verify contest scoring and classroom analysis through the Web gateway."""

from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from threading import Thread
from time import sleep
from urllib.parse import quote
from unittest.mock import patch

from practice_fixture import practice_fixture
from verify_web import HISTORY, http_requests, run_worker, web_fixture
from verify_web_phase3 import (
    ABSENT, AUTHOR, AUTHOR_PROBLEM, CORRECT_SOURCE, DRAFT, FOREIGN_TEACHER,
    LEARNER, OUTSIDER, PROBLEM, REVISION, assert_student_problem, register_accounts,
    verify_rosters,
)


MODEL_PATH = "/v1/chat/completions"
OBSERVATION = "One learner earned full credit."
ACTION = "Review partial-credit solutions in class."
PRIVATE_TAG = "private-fixture-tag"
PARTIAL_SOURCE = "value = int(input())\nprint(0 if value == 6 else value + 1)\n"
WRONG_SOURCE = "print(0)\n"
VERSION = {"problem_id": PROBLEM, "revision": REVISION}


def api_for(address, origin, cookies):
    request = http_requests(address)

    def api(method, path, status=200, *, actor=None, payload=None, key=None, request_origin=origin):
        headers = {"Origin": request_origin}
        if key is not None:
            headers["Idempotency-Key"] = key
        response, body = request(
            method, path, status, cookie=cookies.get(actor), payload=payload, headers=headers,
        )
        assert response["Cache-Control"] == "no-store", path
        if status in (200, 201, 202):
            return json.loads(body)

    return api


def publish_problem(api):
    draft = DRAFT | {
        "tags": ["mathematics", PRIVATE_TAG],
        "hidden_cases": DRAFT["hidden_cases"] + [{"input": "6\n", "expected": "7\n"}],
        "subtasks": [
            {"case_count": 1, "score_basis_points": 4000},
            {"case_count": 1, "score_basis_points": 6000},
        ],
    }
    api("PUT", AUTHOR_PROBLEM + "/draft?revision=" + REVISION, 204, actor=AUTHOR, payload=draft)
    api("POST", AUTHOR_PROBLEM + "/publish?revision=" + REVISION, 204,
        actor=AUTHOR, payload={"visibility": "scoped"})


def database_seconds(sql):
    return int(sql("SELECT floor(extract(epoch FROM statement_timestamp()))::bigint;"))


def verify_contests(api, database_url, sql):
    now = database_seconds(sql)
    contests = "/v2/contests"
    acm = contests + "/acm"
    ioi = contests + "/ioi"
    problem = "/problems/" + quote(PROBLEM, safe="")
    definition = {
        "contest_id": "acm", "title": "ACM fixture", "starts_at": now - 60,
        "ends_at": now + 3600, "freeze_at": now + 1800, "format": "ACM",
        "problems": [VERSION],
        "eligibility": {"kind": "restricted", "invited_students": [LEARNER, ABSENT]},
    }
    api("POST", contests, 401, payload=definition)
    api("POST", contests, 403, actor=LEARNER, payload=definition)
    api("POST", contests, 403, actor=AUTHOR, payload=definition, request_origin="https://other.invalid")
    published = api("POST", contests, actor=AUTHOR, payload=definition)
    assert published["organizer"] and published["rules"]["format"] == "ACM"
    assert api("GET", acm + "/rules", actor=LEARNER)["penalty_minutes_per_wrong_before_first_ac"] == 20
    api("POST", contests, actor=AUTHOR, payload=definition | {
        "contest_id": "ioi", "title": "IOI fixture", "format": "IOI", "spectator_scoreboard": True,
    })
    page = api("GET", contests + "?limit=1", actor=LEARNER)
    assert len(page["contests"]) == 1 and page["next"], page
    next_page = api("GET", contests + "?limit=1&after=" + quote(page["next"], safe=""), actor=LEARNER)
    assert {page["contests"][0]["contest_id"], next_page["contests"][0]["contest_id"]} == {"acm", "ioi"}
    for contest in (acm, ioi):
        eligible = api("GET", contest, actor=LEARNER)
        assert eligible["registration_eligible"] and eligible["registration_open"]
        assert not eligible["registered"]
        assert not api("GET", contest, actor=OUTSIDER)["registration_eligible"]
        assert api("GET", contest + "/problems", actor=AUTHOR)["problems"] == [VERSION]
        api("GET", contest + problem, 404, actor=LEARNER)
        api("GET", contest + problem, 404, actor=OUTSIDER)
        api("POST", contest + "/register", 409, actor=OUTSIDER)
        api("POST", contest + "/register", 204, actor=LEARNER)
        api("POST", contest + "/register", 204, actor=LEARNER)
        assert api("GET", contest, actor=LEARNER)["registered"]
        assert_student_problem(api("GET", contest + problem, actor=LEARNER))

    api("GET", acm + "/invitations", 404, actor=FOREIGN_TEACHER)
    api("GET", acm + "/scoreboard", 404, actor=OUTSIDER)
    api("POST", ioi + "/register", 204, actor=ABSENT)

    def submit(contest, source, key, *, actor=LEARNER, status=202):
        return api("POST", contest + problem + "/submissions", status, actor=actor, key=key,
                   payload={"revision": REVISION, "language": "python3", "source": source})

    submit(acm, CORRECT_SOURCE, "acm-first", actor=ABSENT, status=404)
    wrong = submit(acm, WRONG_SOURCE, "acm-first")
    assert wrong["official"]
    assert submit(acm, WRONG_SOURCE, "acm-first") == wrong
    submit(acm, CORRECT_SOURCE, "acm-first", status=409)
    partial = submit(ioi, PARTIAL_SOURCE, "ioi-partial")
    assert partial["official"]
    run_worker(database_url)
    run_worker(database_url)
    visible = api("GET", ioi + "/scoreboard", actor=OUTSIDER)
    assert not visible["frozen"]
    assert visible["rows"][0]["total_basis_points"] == 4000, visible
    assert visible["rows"][0]["problem_basis_points"] == {PROBLEM: 4000}

    # Advance only the disposable contest schedules to avoid waiting for a full contest.
    freeze_at = database_seconds(sql) + 1
    sql(f"UPDATE codenexus_v2_contests SET freeze_at = {freeze_at};")
    while database_seconds(sql) < freeze_at:
        sleep(0.1)
    accepted = {contest: submit(contest, CORRECT_SOURCE, "full") for contest in (acm, ioi)}
    for receipt in accepted.values():
        assert receipt["official"] and receipt["received_at_us"] >= freeze_at * 1_000_000
        run_worker(database_url)
    assert api("GET", acm + "/scoreboard", actor=LEARNER)["frozen"]
    assert api("GET", acm + "/scoreboard", actor=LEARNER)["rows"][0]["solved"] == 0
    assert api("GET", ioi + "/scoreboard", actor=LEARNER)["rows"][0]["total_basis_points"] == 4000
    assert api("GET", ioi + "/scoreboard", actor=OUTSIDER)["rows"][0]["total_basis_points"] == 4000
    acm_live = api("GET", acm + "/scoreboard", actor=AUTHOR)
    assert not acm_live["frozen"]
    row = acm_live["rows"][0]
    penalty = (accepted[acm]["received_at_us"] // 1_000_000 - definition["starts_at"]) // 60
    assert row == {
        "learner_id": LEARNER,
        "rank": 1,
        "solved": 1,
        "penalty_minutes": penalty + 20,
        "problem_results": {
            PROBLEM: {
                "solved": True,
                "wrong_attempts": 1,
                "solve_minutes": penalty,
                "first_blood": True,
            }
        },
    }, row
    ioi_live = api("GET", ioi + "/scoreboard", actor=AUTHOR)
    assert ioi_live["rows"][0]["total_basis_points"] == 10000
    api("POST", acm + "/unfreeze", 409, actor=AUTHOR)
    sql(f"UPDATE codenexus_v2_contests SET ends_at = {database_seconds(sql) + 1};")
    while api("GET", acm, actor=LEARNER)["registration_open"]:
        sleep(0.1)
    upsolve = submit(ioi, CORRECT_SOURCE, "upsolve", actor=ABSENT)
    assert not upsolve["official"]
    run_worker(database_url)
    [attempt] = api("GET", HISTORY, actor=ABSENT)["entries"]
    assert attempt["submission_id"] == upsolve["submission_id"]
    assert attempt["context"] == "contest" and attempt["result"] == "accepted"
    assert attempt["score_basis_points"] == 10000
    own_source = "/v2/submissions/" + quote(upsolve["submission_id"], safe="") + "/source"
    assert api("GET", own_source, actor=ABSENT)["source"] == CORRECT_SOURCE
    api("GET", own_source, 404, actor=LEARNER)
    assert api("GET", ioi + "/scoreboard", actor=AUTHOR) == ioi_live
    api("POST", acm + "/register", 409, actor=ABSENT)
    api("POST", acm + "/unfreeze", 404, actor=FOREIGN_TEACHER)
    for contest, live in ((acm, acm_live), (ioi, ioi_live)):
        api("POST", contest + "/unfreeze", 204, actor=AUTHOR)
        assert api("GET", contest + "/scoreboard", actor=LEARNER) == live


@contextmanager
def model_fixture():
    class ModelHandler(BaseHTTPRequestHandler):
        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            self.server.requests.append((self.path, body))
            evidence = json.loads(body["messages"][1]["content"])
            evidence_id = evidence["tags"][0]["evidence_id"] if self.server.valid else "unknown-tag"
            message = {"insights": [{
                "observation": OBSERVATION, "teaching_action": ACTION, "evidence_ids": [evidence_id],
            }]}
            result = json.dumps({
                "choices": [{"finish_reason": "stop", "message": {"content": json.dumps(message)}}],
            }).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(result)))
            self.end_headers()
            self.wfile.write(result)

        def log_message(self, *_):
            pass

    with HTTPServer(("127.0.0.1", 0), ModelHandler) as server:
        server.requests = []
        server.valid = True
        thread = Thread(target=server.serve_forever)
        thread.start()
        try:
            yield server, f"http://127.0.0.1:{server.server_port}{MODEL_PATH}"
        finally:
            server.shutdown()
            thread.join()


def verify_aggregate(api, database_url, sql, class_id):
    assignments = f"/v2/classes/{quote(class_id, safe='')}/assignments"
    assignment = assignments + "/model-fixture"
    analysis = assignment + "/analysis"
    api("POST", assignments, 201, actor=AUTHOR, payload=VERSION | {
        "assignment_id": "model-fixture", "deadline": database_seconds(sql) + 3600,
    })
    api("GET", analysis, 401)
    api("GET", analysis, 403, actor=LEARNER)
    api("GET", analysis, 404, actor=FOREIGN_TEACHER)
    api("POST", analysis, 403, actor=AUTHOR, request_origin="https://other.invalid")
    for key, source in (("analysis-first", PARTIAL_SOURCE), ("analysis-second", CORRECT_SOURCE)):
        api("POST", assignment + "/submissions", 202, actor=LEARNER, key=key,
            payload={"language": "python3", "source": source})
        run_worker(database_url)
    response = api("GET", analysis, actor=AUTHOR)
    assert response["model"] == {"status": "not_requested"}, response
    aggregate = response["aggregate"]
    counts = {
        "problem_count": 1, "attempt_count": 2, "learner_count": 1,
        "learner_problem_count": 1, "passed_learner_problem_count": 1,
    }
    assert {key: aggregate[key] for key in counts} == counts, aggregate
    assert aggregate["enrollment"] == {"enrolled": 2, "submitted": 1, "unsubmitted": 1}
    assert {tag["tag"] for tag in aggregate["tags"]} == {"mathematics", PRIVATE_TAG}
    assert api("POST", analysis, actor=AUTHOR) == {
        "aggregate": aggregate, "model": {"status": "disabled"},
    }
    return analysis, aggregate


def verify_model(api, server, path, aggregate, class_id):
    assert api("GET", path, actor=AUTHOR) == {
        "aggregate": aggregate, "model": {"status": "not_requested"},
    }
    assert not server.requests
    response = api("POST", path, actor=AUTHOR)
    evidence = next(tag for tag in aggregate["tags"] if tag["tag"] == "mathematics")
    assert response == {"aggregate": aggregate, "model": {"status": "available", "insights": [{
        "observation": OBSERVATION, "teaching_action": ACTION, "evidence_ids": [evidence["evidence_id"]],
    }]}}, response
    [(request_path, body)] = server.requests
    assert request_path == MODEL_PATH and body["model"] == "phase4-fixture"
    supplied = json.loads(body["messages"][1]["content"])
    assert supplied == aggregate | {"tags": [evidence]}, supplied
    serialized = json.dumps(body)
    for private in (LEARNER, ABSENT, PROBLEM, class_id, PRIVATE_TAG, CORRECT_SOURCE.strip()):
        # Compare whole quoted identifiers when they also occur in generic field names.
        assert json.dumps(private) not in body["messages"][1]["content"], private
    assert all(value not in serialized for value in ("97654321", "97654322"))
    server.valid = False
    response = api("POST", path, actor=AUTHOR)
    assert response == {
        "aggregate": aggregate, "model": {"status": "failed", "error": "invalid_response"},
    }, response
    assert len(server.requests) == 2


def main():
    with patch.dict(os.environ), practice_fixture() as (_, database_url, upstream, sql):
        os.environ.pop("CODENEXUS_WEB_ANALYSIS_ENDPOINT", None)
        os.environ.pop("CODENEXUS_WEB_ANALYSIS_MODEL", None)
        os.environ.pop("CODENEXUS_WEB_ANALYSIS_API_KEY", None)
        with web_fixture(database_url, upstream) as (address, origin):
            cookies = register_accounts(http_requests(address), origin, sql)
            api = api_for(address, origin, cookies)
            publish_problem(api)
            class_id = verify_rosters(api)
            verify_contests(api, database_url, sql)
            analysis, aggregate = verify_aggregate(api, database_url, sql, class_id)
        with model_fixture() as (server, endpoint):
            settings = {
                "CODENEXUS_WEB_ANALYSIS_ENDPOINT": endpoint,
                "CODENEXUS_WEB_ANALYSIS_MODEL": "phase4-fixture",
            }
            with web_fixture(database_url, upstream, settings) as (address, origin):
                verify_model(api_for(address, origin, cookies), server, analysis, aggregate, class_id)
    print("Web phase 4 verified with PostgreSQL, Axum, Docker judging, and a local model endpoint.")


if __name__ == "__main__":
    main()
