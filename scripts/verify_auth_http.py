#!/usr/bin/env python3
"""Verify authentication admission and submission isolation on disposable PostgreSQL."""

import base64
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
import http.client
import json
import os
import secrets
import subprocess
import time

from bench_status_http import seed
from practice_fixture import practice_fixture
from verify_web import http_requests, web_fixture


def post(address, path, body, **headers):
    conn = http.client.HTTPConnection(address, timeout=15)
    try:
        conn.request("POST", path, json.dumps(body), headers)
        response = conn.getresponse()
        return response.status, response.getheader("Retry-After"), response.read()
    finally:
        conn.close()


def verify_queue(name, address, sql):
    seed(name, 1)
    sql("""INSERT INTO codenexus_v2_public_catalog VALUES
           ('bench-problem','r1','Example','Print a number','basic',ARRAY['math'],'[]');""")
    token = base64.urlsafe_b64encode((1).to_bytes(32, "big")).rstrip(b"=").decode()
    with ThreadPoolExecutor(3) as clients:
        locker = subprocess.Popen(
            ["docker", "exec", "-i", name, "psql", "-XAt", "-v", "ON_ERROR_STOP=1",
             "-U", "postgres", "-d", "bench"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
        )
        try:
            locker.stdin.write("BEGIN; LOCK codenexus_v2_accounts IN SHARE MODE;\n")
            locker.stdin.flush()
            assert locker.stdout.readline().strip() == "BEGIN"
            assert locker.stdout.readline().strip() == "LOCK TABLE"

            def register(index):
                return post(address, "/v2/students", {
                    "id": f"auth-check-{index}", "password": "auth-acceptance"
                })

            active = clients.submit(register, 1)
            deadline = time.monotonic() + 5
            while sql("""SELECT EXISTS (SELECT FROM pg_stat_activity WHERE
                         wait_event_type = 'Lock' AND query LIKE
                         'INSERT INTO public.codenexus_v2_accounts %');""") != "t":
                assert time.monotonic() < deadline, "registration did not reach the lock"
                time.sleep(0.02)
            pending = [clients.submit(register, i) for i in (2, 3)]
            completed, queued = wait(pending, timeout=5, return_when=FIRST_COMPLETED)
            assert len(completed) == len(queued) == 1
            assert completed.pop().result()[:2] == (503, None)
            assert not active.done()
            status, _, receipt = post(address, "/v2/practice/submissions", {
                "problem_id": "bench-problem", "revision": "r1", "language": "python3",
                "source": "print(42)", "request_id": "auth-queue-check"
            }, Authorization="Bearer " + token)
            assert status == 202
            submission = json.loads(receipt)["submission_id"]
            assert sql(f"""SELECT count(*) FROM codenexus_v2_tasks
                           JOIN codenexus_v2_submissions s ON s.id=submission_id
                           WHERE s.id='{submission}' AND learner_id='bench-student-1';""") == "1"
        finally:
            locker.communicate("ROLLBACK;\n", timeout=5)
        assert locker.returncode == 0
        assert active.result()[0] == queued.pop().result()[0] == 201
    status, _, body = post(address, "/v2/sessions", {
        "id": "auth-check-1", "password": "auth-acceptance"
    })
    assert status == 200 and len(json.loads(body)["token"]) == 43


def verify_gateway_admission(database_url, upstream, token):
    status_request = http_requests(upstream)
    status_request("GET", "/healthz")
    status_request("GET", "/v2/judge/languages", 401)
    status_request(
        "GET", "/v2/judge/languages", headers={"X-CodeNexus-Internal-Auth": token}
    )
    web_settings = {
        "CODENEXUS_INTERNAL_AUTH_TOKEN": token,
        "CODENEXUS_WEB_TRUSTED_PROXY": "127.0.0.1",
        "CODENEXUS_WEB_AUTH_RATE": "10000",
        "CODENEXUS_WEB_AUTH_BURST": "100",
    }
    with web_fixture(database_url, upstream, web_settings) as (address, origin):
        request = http_requests(address)
        first = {"Origin": origin, "X-CodeNexus-Client-IP": "192.0.2.1"}
        second = {"Origin": origin, "X-CodeNexus-Client-IP": "192.0.2.2"}
        alice = {"id": "auth-gateway-alice", "password": "alice-acceptance"}
        request("POST", "/v2/browser/students", 201, payload=alice, headers=first)
        headers, _ = request("POST", "/v2/sessions", 429, payload=alice, headers=first)
        assert headers["Retry-After"] == "1"
        _, body = request("POST", "/v2/sessions", 200, payload=alice, headers=second)
        assert len(json.loads(body)["token"]) == 43
        headers, _ = request("POST", "/v2/browser/session", 429, payload=alice, headers=second)
        assert headers["Retry-After"] == "1"


def main():
    os.environ.pop("CODENEXUS_INTERNAL_AUTH_TOKEN", None)
    os.environ.update(CODENEXUS_AUTH_WORKERS="1", CODENEXUS_AUTH_QUEUE="1",
                      CODENEXUS_AUTH_RATE="16", CODENEXUS_AUTH_BURST="64",
                      CODENEXUS_AUTH_UPLOADS="16")
    with practice_fixture() as (name, _, address, sql):
        verify_queue(name, address, sql)
    os.environ.update(CODENEXUS_AUTH_RATE="1", CODENEXUS_AUTH_BURST="1")
    with practice_fixture() as (_, _, address, _):
        assert post(address, "/v2/students", {})[:2] == (400, None)
        forwarding = {
            "X-Forwarded-For": "192.0.2.1",
            "X-CodeNexus-Internal-Client-IP": "192.0.2.1",
        }
        assert post(address, "/v2/sessions", {}, **forwarding)[:2] == (429, "1")
        time.sleep(1)
        assert post(address, "/v2/sessions", {})[:2] == (400, None)
    token = secrets.token_urlsafe(32)
    with practice_fixture(status_env={"CODENEXUS_INTERNAL_AUTH_TOKEN": token}) as (
        _, database_url, address, _
    ):
        verify_gateway_admission(database_url, address, token)
    print("authentication queue, submission receipt, direct and gateway IP limits verified")


if __name__ == "__main__":
    main()
