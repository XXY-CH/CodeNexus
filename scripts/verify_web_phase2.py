#!/usr/bin/env python3
"""Verify sample runs, formal judging, and personal collections through Axum."""

from contextlib import contextmanager
from http.cookies import SimpleCookie
import json
import os
import socket
import subprocess
import sys
from tempfile import TemporaryFile
from time import monotonic, sleep
from urllib.parse import quote, urlencode
from uuid import uuid4

from bench_status_http import ROOT, docker, loopback_binds, stop_process
from practice_fixture import practice_fixture
from verify_web import (
    ALICE, BOB, COOKIE, HISTORY, PROBLEM, REGISTER, SESSION, SUBMIT,
    fixtures, http_requests, run_worker, web_fixture,
)


SAMPLES = "/v2/sample-runs"
FAVORITES = "/v2/me/favorites"
LISTS = "/v2/me/problem-lists"
PYTHON_IMAGE = "public.ecr.aws/docker/library/python:3.12-alpine"
CPP_IMAGE = "public.ecr.aws/docker/library/gcc:14"
CORRECT_SOURCE = "print(int(input()) + 1)\n"
SAMPLE = {
    "problem_id": PROBLEM,
    "revision": "v1",
    "sample_id": "demo",
    "language": "python3",
    "source": CORRECT_SOURCE,
    "scope": {"kind": "practice"},
}


@contextmanager
def samples_fixture(database_url, address, token, *, python_image=None):
    def image_id(variable, default):
        return docker("image", "inspect", "--format", "{{.Id}}", os.environ.get(variable, default))

    env = os.environ | {
        "CODENEXUS_DATABASE_URL": database_url,
        "CODENEXUS_SAMPLES_ADDR": address,
        "CODENEXUS_SAMPLES_TOKEN": token,
        "CODENEXUS_PYTHON_IMAGE": python_image or image_id("CODENEXUS_PYTHON_IMAGE", PYTHON_IMAGE),
        "CODENEXUS_CPP_IMAGE": image_id("CODENEXUS_CPP_IMAGE", CPP_IMAGE),
    }
    with TemporaryFile(mode="w+t", errors="replace") as stderr:
        process = subprocess.Popen(
            [ROOT / "target/release/codenexus-samples"], cwd=ROOT, env=env, stderr=stderr
        )
        try:
            wait_for_samples(process, address)
            yield
        finally:
            stop_process(process)
            stderr.seek(0)
            diagnostics = stderr.read()
            sys.stderr.write(diagnostics)
            if process.returncode or "panicked at" in diagnostics:
                raise RuntimeError(f"sample service panicked or failed to exit cleanly (exit {process.returncode})")


def wait_for_samples(process, address):
    host, port = address.rsplit(":", 1)
    deadline = monotonic() + 10
    while True:
        try:
            with socket.create_connection((host, int(port)), timeout=1):
                return
        except OSError:
            if process.poll() is not None or monotonic() >= deadline:
                raise RuntimeError("sample service did not start listening") from None
            sleep(0.1)


def verify_samples(api, sample_address, alice, bob, sql):
    api("POST", SAMPLES, 401, payload=SAMPLE)
    api("POST", SAMPLES, 403, cookie=alice, payload=SAMPLE, headers={"Origin": "https://other.invalid"})
    api("POST", SAMPLES, 400, cookie=alice, payload=SAMPLE | {"language": "unknown_lang"})
    api("POST", SAMPLES, 422, cookie=alice, payload=SAMPLE | {"language": "rust"})
    api("POST", SAMPLES, 400, cookie=alice, payload=SAMPLE | {"scope": {"kind": "invalid"}})
    api("POST", SAMPLES, 413, cookie=alice, payload=SAMPLE | {"source": "a" * 65_537})
    for fields in ({"sample_id": "hidden"}, {"revision": "stale"}, {"problem_id": "missing"}):
        api("POST", SAMPLES, 404, cookie=alice, payload=SAMPLE | fields)
    cpp = SAMPLE | {"language": "cpp", "source": "int main() { syntax error; }"}
    api("POST", SAMPLES, 422, cookie=alice, payload=cpp)

    accepted = api("POST", SAMPLES, cookie=alice, payload=SAMPLE)
    assert accepted["result"] == "accepted"
    assert accepted["sample_id"] == "demo"
    assert accepted["input"]["text"] == "1"
    assert accepted["expected"]["text"] == "2"
    assert accepted["actual"]["text"] == "2\n"
    assert accepted["first_different_line"] is None and accepted["diagnostic"] is None
    path = f'{SAMPLES}/{quote(accepted["job_id"], safe="")}'
    assert api("GET", path, cookie=alice) == accepted
    api("GET", path, 404, cookie=bob)
    api("GET", path, 401)
    http_requests(sample_address)("GET", path, 401, headers={"X-Codenexus-Session": alice})

    wrong = api("POST", SAMPLES, cookie=alice, payload=SAMPLE | {"source": "print(0)"})
    assert wrong["job_id"] != accepted["job_id"] and wrong["result"] == "wrong_answer"
    assert wrong["first_different_line"] == 1 and wrong["actual"]["text"] == "0\n"
    timeout = api("POST", SAMPLES, cookie=alice, payload=SAMPLE | {"source": "while True: pass"})
    assert timeout["result"] == "time_limit_exceeded"
    sql("UPDATE codenexus_v2_judge_languages SET cpp_enabled = true WHERE singleton;")
    try:
        compilation = api("POST", SAMPLES, cookie=alice, payload=cpp)
        assert compilation["result"] == "compilation_error"
        assert "error:" in compilation["diagnostic"]["text"] and compilation["actual"] is None
    finally:
        sql("UPDATE codenexus_v2_judge_languages SET cpp_enabled = false WHERE singleton;")
    assert api("GET", HISTORY, cookie=alice)["entries"] == []
    return path, accepted


def verify_collections(api, alice, bob):
    item = f"{FAVORITES}/{quote(PROBLEM, safe='')}"
    api("GET", FAVORITES, 401)
    api("PUT", item, 403, cookie=alice, headers={})
    api("PUT", f"{FAVORITES}/missing", 404, cookie=alice)
    for _ in range(2):
        api("PUT", item, 204, cookie=alice)
    page = api("GET", FAVORITES, cookie=alice)
    assert [row["problem_id"] for row in page["problems"]] == [PROBLEM]
    assert api("GET", FAVORITES, cookie=bob) == {"problems": [], "next": None}
    for query in ("limit=0", "limit=101", "limit=invalid"):
        api("GET", f"{FAVORITES}?{query}", 400, cookie=alice)

    first = {"key": "practice", "title": "Practice"}
    second = {"key": "review", "title": "Review"}
    for row in (first, second):
        assert api("POST", LISTS, 201, cookie=alice, payload=row) == row
    api("POST", LISTS, 409, cookie=alice, payload=first)
    api("POST", LISTS, 400, cookie=alice, payload=first | {"title": ""})
    assert api("GET", LISTS, cookie=bob) == {"lists": [], "next": None}
    page = api("GET", LISTS + "?limit=1", cookie=alice)
    assert page["lists"] == [first] and page["next"]
    query = urlencode({"after": page["next"], "limit": 1})
    assert api("GET", f"{LISTS}?{query}", cookie=alice) == {"lists": [second], "next": None}

    detail = f"{LISTS}/{first['key']}"
    problems = f"{detail}/problems"
    entry = f"{problems}/{quote(PROBLEM, safe='')}"
    api("PUT", detail, 404, cookie=bob, payload={"title": "Hijacked"})
    api("DELETE", detail, 404, cookie=bob)
    api("PUT", entry, 404, cookie=bob)
    api("PUT", detail, 204, cookie=alice, payload={"title": "Renamed"})
    assert api("GET", LISTS, cookie=alice)["lists"][0] == first | {"title": "Renamed"}
    for _ in range(2):
        api("PUT", entry, 204, cookie=alice)
    page = api("GET", problems, cookie=alice)
    assert [row["problem_id"] for row in page["problems"]] == [PROBLEM]
    assert api("POST", LISTS, 201, cookie=bob, payload=first) == first
    assert api("GET", problems, cookie=bob) == {"problems": [], "next": None}

    for _ in range(2):
        api("DELETE", entry, 204, cookie=alice)
        api("DELETE", item, 204, cookie=alice)
    assert api("GET", problems, cookie=alice) == {"problems": [], "next": None}
    assert api("GET", FAVORITES, cookie=alice) == {"problems": [], "next": None}
    api("PUT", entry, 204, cookie=alice)
    api("DELETE", detail, 204, cookie=alice)
    assert api("GET", LISTS, cookie=alice)["lists"] == [second]
    assert api("GET", LISTS, cookie=bob)["lists"] == [first]


def verify_formal(api, alice, bob, database_url, sql):
    submission = {
        "problem_id": PROBLEM, "revision": "v1", "language": "python3",
        "source": CORRECT_SOURCE, "request_id": "recovery",
    }
    receipt = api("POST", SUBMIT, 202, cookie=alice, payload=submission)
    submission_id = receipt["submission_id"]
    path = f"/v2/submissions/{quote(submission_id, safe='')}"
    assert api("GET", path + "/status", cookie=alice)["state"] == "queued"
    assert api("GET", path + "/source", cookie=alice) == {
        key: submission[key] for key in ("problem_id", "revision", "language", "source")
    }
    api("GET", path + "/source", 404, cookie=bob)
    api("GET", path + "/source", 401)
    api("GET", path + "/compilation-diagnostic", 404, cookie=alice)

    # The disposable queue has exactly one task. Model a worker dying after claim.
    sql("UPDATE codenexus_v2_tasks SET attempt = 1, lease_until = now() + interval '1 minute';")
    assert api("GET", path + "/status", cookie=alice)["state"] == "running"
    sql("UPDATE codenexus_v2_tasks SET lease_until = now();")
    assert api("POST", SUBMIT, 202, cookie=alice, payload=submission) == receipt
    assert api("GET", path + "/status", cookie=alice)["state"] == "queued"
    run_worker(database_url)
    status = api("GET", path + "/status", cookie=alice)
    assert status["result"] == "accepted"
    assert sql("SELECT attempt FROM codenexus_v2_tasks;") == "2"
    api("GET", path + "/compilation-diagnostic", 404, cookie=alice)

    malformed = submission | {"source": "def broken(:\n", "request_id": "syntax"}
    submission_id = api("POST", SUBMIT, 202, cookie=alice, payload=malformed)["submission_id"]
    path = f"/v2/submissions/{quote(submission_id, safe='')}"
    run_worker(database_url)
    assert api("GET", path + "/status", cookie=alice)["result"] == "compilation_error"
    assert api("GET", path + "/source", cookie=alice)["source"] == malformed["source"]
    diagnostic_path = path + "/compilation-diagnostic"
    diagnostic = api("GET", diagnostic_path, cookie=alice)
    assert "SyntaxError" in diagnostic["text"] and diagnostic["truncated"] is False
    api("GET", diagnostic_path, 404, cookie=bob)
    api("GET", diagnostic_path, 401)


def main():
    sample_address = loopback_binds()[0]
    token = uuid4().hex
    web_env = {
        "CODENEXUS_WEB_SAMPLES_UPSTREAM": sample_address,
        "CODENEXUS_SAMPLES_TOKEN": token,
    }
    with practice_fixture() as (_, database_url, upstream, sql):
        fixtures(sql)
        with web_fixture(database_url, upstream, web_env) as (address, origin):
            request = http_requests(address)

            def api(method, path, status=200, *, cookie=None, payload=None, headers=None):
                if headers is None:
                    headers = {"Origin": origin}
                response, body = request(method, path, status, cookie=cookie, payload=payload, headers=headers)
                assert response["Cache-Control"] == "no-store", path
                if status < 300:
                    return json.loads(body) if body else None

            cookies = []
            for account in (ALICE, BOB):
                request("POST", REGISTER, 201, payload=account, headers={"Origin": origin})
                response, _ = request("POST", SESSION, 204, payload=account, headers={"Origin": origin})
                cookies.append(SimpleCookie(response["Set-Cookie"])[COOKIE].value)
            alice, bob = cookies

            with samples_fixture(database_url, sample_address, token):
                path, accepted = verify_samples(api, sample_address, alice, bob, sql)
            api("POST", SAMPLES, 503, cookie=alice, payload=SAMPLE)
            verify_formal(api, alice, bob, database_url, sql)
            with samples_fixture(
                database_url, sample_address, token, python_image="sha256:" + uuid4().hex * 2
            ):
                assert api("GET", path, cookie=alice) == accepted
                api("POST", SAMPLES, 503, cookie=alice, payload=SAMPLE)
            verify_collections(api, alice, bob)
    print("Web phase 2 verified with PostgreSQL, isolated sample runs, and Docker judging.")


if __name__ == "__main__":
    main()
