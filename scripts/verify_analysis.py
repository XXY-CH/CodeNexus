#!/usr/bin/env python3
"""Exercise the teacher scan and problem comparison APIs against local, remote and disabled analysis."""

from contextlib import contextmanager
import json
import os
import secrets
import subprocess
import time

from bench_status_http import ROOT, loopback_binds, stop_process
from practice_fixture import practice_fixture
from verify_phase_e import ALICE, BOB, FOREIGN_TEACHER, TEACHER, setup_accounts
from verify_web import PROFILE, SUBMIT, http_requests, run_worker, web_fixture


SCAN = "/v2/teacher/plagiarism/scan"
PAYLOAD = {"scope": "contest", "contest_id": "analysis", "problem_id": "P1001", "min_coverage": 0.65}


def seed_contest(sql):
    now = int(sql("SELECT floor(extract(epoch FROM statement_timestamp()))::bigint;"))
    sql(fr"""
        INSERT INTO codenexus_v2_problem_versions (problem_id, revision, cases, subtasks)
        VALUES ('P1001', 'v1', '[{{"input":"1 2\n","expected":"3\n"}}]',
                '[{{"case_count":1,"score_basis_points":10000}}]');
        INSERT INTO codenexus_v2_public_catalog
            (problem_id, revision, title, statement, difficulty, tags, samples)
        VALUES ('P1001', 'v1', 'A+B', 'Add two integers', 'introductory', ARRAY['math'],
                '[{{"id":"demo","input":"1 2","expected":"3"}}]');
        INSERT INTO codenexus_v2_contests
            (contest_id, title, organizer_id, starts_at, ends_at, unfrozen, format)
        VALUES ('analysis', 'Analysis', '{TEACHER}', {now - 7200}, {now - 3600}, true, 'ACM');
        INSERT INTO codenexus_v2_contest_problems (contest_id, problem_id, revision)
        VALUES ('analysis', 'P1001', 'v1');
        INSERT INTO codenexus_v2_contest_registrations (contest_id, learner_id)
        VALUES ('analysis', '{ALICE}'), ('analysis', '{BOB}');
        INSERT INTO codenexus_v2_submissions
            (id, learner_id, problem_id, revision, received_at, source, language,
             contest_id, contest_official, contest_received_at_us)
        SELECT 'scan-' || learner_id, learner_id, 'P1001', 'v1', {now - 6000},
               $code$import sys
def total(values):
    result = 0
    for index in range(len(values)):
        value = int(values[index])
        if value != 0:
            result += value
    return result
print(total(sys.stdin.read().split()[:2]))
$code$, 'python3', 'analysis', true, {(now - 6000) * 1000000}
        FROM codenexus_v2_contest_registrations WHERE contest_id = 'analysis';
        INSERT INTO codenexus_v2_tasks (submission_id, attempt, result)
        VALUES ('scan-{ALICE}', 1, '"accepted"'), ('scan-{BOB}', 1, '"accepted"');
        INSERT INTO codenexus_v2_assignments
            (class_id, assignment_id, problem_id, revision, deadline, students, teachers)
        SELECT 'class61', 'scan61', 'P1001', 'v1', {now},
               array_agg('student' || lpad(n::text, 2, '0')), ARRAY['{TEACHER}']
        FROM generate_series(1, 61) AS n;
        INSERT INTO codenexus_v2_submissions
            (id, learner_id, problem_id, revision, received_at, source, language, class_id, assignment_id)
        SELECT 'class-' || student, student, 'P1001', 'v1', {now - 1},
               CASE WHEN student <= 'student11' OR student = 'student61'
                    THEN s.source ELSE 'print(1)'::bytea END, 'python3', 'class61', 'scan61'
        FROM codenexus_v2_assignments a, unnest(a.students) AS student, codenexus_v2_submissions s
        WHERE a.class_id = 'class61' AND s.id = 'scan-{ALICE}';
        INSERT INTO codenexus_v2_tasks (submission_id, attempt, result)
        SELECT id, 1, '"accepted"' FROM codenexus_v2_submissions WHERE class_id = 'class61';
    """)


@contextmanager
def analysis_fixture():
    bind = loopback_binds(1)[0]
    config = {
        "CODENEXUS_ANALYSIS_TOKEN": secrets.token_hex(32),
        "CODENEXUS_ANALYSIS_TIMEOUT_MS": "5000",
    }
    process = subprocess.Popen(
        [ROOT / "target/release/codenexus-analysis"],
        env=os.environ | config | {"CODENEXUS_ANALYSIS_BIND": bind},
    )
    try:
        request = http_requests(bind)
        deadline = time.monotonic() + 10
        while True:
            try:
                request("POST", "/internal/v1/plagiarism/scan", 401, payload={})
                request("POST", "/internal/v1/problems/similarity", 401, payload={})
                break
            except ConnectionRefusedError:
                if process.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError("analysis service did not become ready")
                time.sleep(0.1)
        yield process, config | {"CODENEXUS_ANALYSIS_URL": "http://" + bind}
    finally:
        stop_process(process)


SIMILARITY = "/v2/teacher/problems/similarity"
REFERENCE = {"language": "python3", "source": """
def score(values):
    total = 0
    largest = 0
    for i in range(len(values)):
        current = values[i] * 2
        if current > largest:
            largest += current
        total += current - largest
    return total + largest
"""}
LEFT = {"problem_id": "P-Left", "revision": "v1"}
RIGHT = {"problem_id": "P-Right", "revision": "v1"}


def seed_references(address, origin, cookies):
    request = http_requests(address)
    draft = {
        "title": "Sum", "statement": "Sum positive numbers.", "difficulty": "basic",
        "tags": ["math"], "samples": [{"id": "s1", "input": "1", "expected": "1"}],
        "hidden_cases": [{"input": "2", "expected": "2"}],
        "limits": {"time_ms": 1000, "memory_mib": 128},
    }
    auth = {"cookie": cookies[TEACHER], "headers": {"Origin": origin}}
    for key in (LEFT, RIGHT):
        base = "/v2/teacher/problems/" + key["problem_id"]
        request("PUT", base + "/draft?revision=v1", 204, payload=draft, **auth)
    request("PUT", "/v2/teacher/problems/P-Left/revisions/v1/reference-solutions", 204,
            payload={"references": [REFERENCE]}, **auth)


def verify_similarity(address, origin, cookies, status):
    request = http_requests(address)
    payload = {"left": LEFT, "right": RIGHT, "right_references": [REFERENCE]}

    def compare(actor, expected, data):
        _, body = request("POST", SIMILARITY, expected, payload=data,
                          cookie=cookies.get(actor), headers={"Origin": origin})
        if expected == 200:
            return json.loads(body)

    compare(None, 401, payload)
    compare(ALICE, 403, payload)
    compare(FOREIGN_TEACHER, 404, payload | {"left_references": [REFERENCE]})
    compare(TEACHER, 404, payload | {"right": RIGHT | {"revision": "missing"}})
    compare(TEACHER, 400, payload | {"right_references": [REFERENCE] * 5})
    report = compare(TEACHER, status, payload)
    if status == 200:
        assert report["status"] == "structural_candidate", report
        assert report["comparable_pairs"] == 1 and report["best_match"]["linked_coverage"] == 1
        empty = compare(TEACHER, 200, {"left": LEFT, "right": RIGHT})
        assert empty == {"status": "insufficient_evidence", "left_references": ["usable"],
                         "right_references": [], "comparable_pairs": 0, "best_match": None}
    print(f"[PASS] problem comparison and resource permissions ({status})", flush=True)
    return report


def scan_api(address, origin, cookies):
    request = http_requests(address)

    def scan(actor, status, payload=PAYLOAD):
        _, body = request(
            "POST", SCAN, status, payload=payload, cookie=cookies.get(actor), headers={"Origin": origin}
        )
        if status == 200:
            return json.loads(body)

    scan(None, 401)
    scan(ALICE, 403)
    scan(FOREIGN_TEACHER, 404)
    return scan


def verify_class(scan):
    payload = {
        "scope": "assignment", "class_id": "class61", "assignment_id": "scan61",
        "problem_id": "P1001", "min_coverage": 0.65,
    }
    scan(FOREIGN_TEACHER, 404, payload)
    report = scan(TEACHER, 200, payload)
    assert report["submissions_scanned"] == report["total_students"] == 61
    assert report["truncated"] is False and report["pairs_compared"] == 1830
    assert report["pairs_matched"] == 66 and report["pairs_truncated"] is True
    pairs = [(p["left_learner"], p["right_learner"]) for p in report["pairs"]]
    assert len(pairs) == len(set(pairs)) == 50
    assert ("student01", "student61") in pairs
    print("[PASS] 61 students, 1830 comparisons, 66 matches, top 50 includes 01/61", flush=True)
    return report


def verify_unavailable(scan, address, cookies):
    scan(TEACHER, 503)
    _, body = http_requests(address)("GET", PROFILE, cookie=cookies[ALICE])
    assert json.loads(body)["user_id"] == ALICE


def verify_judging(address, origin, cookie, database_url, sql):
    request = http_requests(address)
    _, body = request(
        "POST", SUBMIT, 202, cookie=cookie, headers={"Origin": origin},
        payload={
            "problem_id": "P1001", "revision": "v1", "language": "python3",
            # Make learner wall time distinguishable from a zero default.
            "source": "import time\ntime.sleep(0.08)\nprint(sum(map(int, input().split())))",
            "request_id": "analysis-down",
        },
    )
    submission_id = json.loads(body)["submission_id"]
    path = f"/v2/submissions/{submission_id}"
    _, body = request("GET", path + "/status", cookie=cookie)
    assert json.loads(body)["state"] == "queued"
    run_worker(database_url)
    _, body = request("GET", path + "/status", cookie=cookie)
    status = json.loads(body)
    assert status["state"] == "finished" and status["result"] == "accepted", status
    assert status["score_basis_points"] == 10000, status
    _, body = request("GET", path + "/details", cookie=cookie)
    details = json.loads(body)
    wall_ms = details["cases"][0]["learner_wall_ms"]
    assert type(wall_ms) is int and wall_ms >= 79, details
    stored = sql(f"""
        SELECT d.details #> '{{cases,0,learner_wall_ms}}'
        FROM codenexus_v2_judge_details d
        JOIN codenexus_v2_tasks t USING (submission_id, attempt)
        WHERE d.submission_id = '{submission_id.replace("'", "''")}';
    """)
    assert stored == str(wall_ms), (stored, wall_ms)
    print(f"[PASS] analysis down, Python accepted 10000/10000, stored learner_wall_ms={wall_ms}")


def main():
    with practice_fixture() as (_, database_url, upstream, sql):
        with web_fixture(database_url, upstream, {"CODENEXUS_ANALYSIS_MODE": "local"}) as (address, origin):
            cookies = setup_accounts(http_requests(address), origin, sql)
            seed_contest(sql)
            seed_references(address, origin, cookies)
            comparison = verify_similarity(address, origin, cookies, 200)
            scan = scan_api(address, origin, cookies)
            local = scan(TEACHER, 200)
            assert local["submissions_scanned"] == local["total_students"] == 2
            assert local["truncated"] is False
            assert local["pairs_compared"] == 1, local["pairs_compared"]
            assert len(local["pairs"]) == 1, len(local["pairs"])
            assert local["pairs_matched"] == 1 and local["pairs_truncated"] is False
            class_report = verify_class(scan)
            pair = local["pairs"][0]
            assert {pair["left_learner"], pair["right_learner"]} == {ALICE, BOB}
            assert pair["ordered_coverage"] >= 0.75
            print("[PASS] local scan and access control", flush=True)

        with analysis_fixture() as (service, config):
            off = config | {"CODENEXUS_ANALYSIS_MODE": "off"}
            with web_fixture(database_url, upstream, off) as (address, origin):
                scan = scan_api(address, origin, cookies)
                verify_unavailable(scan, address, cookies)
                verify_similarity(address, origin, cookies, 503)
                print("[PASS] off returns 503 with a live analysis service, profile available", flush=True)

            remote = config | {"CODENEXUS_ANALYSIS_MODE": "remote"}
            with web_fixture(database_url, upstream, remote) as (address, origin):
                scan = scan_api(address, origin, cookies)
                assert verify_similarity(address, origin, cookies, 200) == comparison
                report = scan(TEACHER, 200)
                assert verify_class(scan) == class_report
                assert report == local, "remote scan differs from local scan"
                print("[PASS] remote report matches local and access control holds", flush=True)
                assert service.poll() is None
                stop_process(service)
                if os.name == "posix":
                    assert service.returncode == 0, "analysis service failed to drain on SIGTERM"
                verify_unavailable(scan, address, cookies)
                verify_similarity(address, origin, cookies, 503)
                print("[PASS] disconnected analysis returns 503, profile available")
                verify_judging(address, origin, cookies[ALICE], database_url, sql)


if __name__ == "__main__":
    main()
