#!/usr/bin/env python3
"""Verify the same-origin Web gateway with PostgreSQL and a real Python worker."""

from contextlib import contextmanager
import http.client
from http.cookies import SimpleCookie
import json
import os
import subprocess
from urllib.parse import quote, urlencode

from bench_status_http import ROOT, loopback_binds, stop_process, wait_server
from practice_fixture import practice_fixture


COOKIE = "__Host-codenexus_session"
SESSION = "/v2/browser/session"
REGISTER = "/v2/browser/students"
BOOTSTRAP = "/v2/browser/bootstrap"
SUBMIT = "/v2/practice/submissions"
HISTORY = "/v2/me/submissions"
PROFILE = "/v2/me/profile"
PROBLEM = "plus/one+%加"
ALICE = {"id": "web-alice", "password": "alice-acceptance"}
BOB = {"id": "web-bob", "password": "bob-acceptance"}


@contextmanager
def web_fixture(database_url, upstream, overrides=None, *, address=None):
    address = address or loopback_binds()[0]
    origin = "http://" + address
    env = os.environ | {
        "CODENEXUS_DATABASE_URL": database_url,
        "CODENEXUS_WEB_BIND": address,
        "CODENEXUS_WEB_ORIGIN": origin,
        "CODENEXUS_WEB_UPSTREAM": upstream,
        "CODENEXUS_WEB_STATIC_DIR": str(ROOT / "prototype"),
    }
    env.pop("CODENEXUS_WEB_TRUSTED_PROXY", None)
    if overrides:
        env.update(overrides)
    process = subprocess.Popen([ROOT / "target/release/codenexus-web"], cwd=ROOT, env=env)
    try:
        wait_server(process, [address], headers={"X-CodeNexus-Client-IP": "127.0.0.1"})
        yield address, origin
    finally:
        stop_process(process)


def fixtures(sql):
    sql(r"""
        INSERT INTO codenexus_v2_problem_versions (problem_id, revision, cases)
        VALUES ('plus/one+%加','v1','[{"input":"10\n","expected":"11\n"}]');
        INSERT INTO codenexus_v2_public_catalog VALUES
          ('plus/one+%加','v1','加一','Output the integer plus one.',
           'introductory',ARRAY['math'],
           '[{"id":"demo","input":"1","expected":"2"}]');
    """)


def run_worker(database_url):
    env = os.environ | {
        "CODENEXUS_DATABASE_URL": database_url,
        "CODENEXUS_PYTHON_IMAGE": os.environ.get(
            "CODENEXUS_PYTHON_IMAGE", "public.ecr.aws/docker/library/python:3.12-alpine"
        ),
    }
    env.pop("CODENEXUS_CPP_IMAGE", None)
    subprocess.run(
        [ROOT / "target/release/codenexus-worker", "--once"], check=True, env=env, timeout=60
    )


def http_requests(address, *, cookie_name=COOKIE):
    def request(method, path, status=200, *, payload=None, cookie=None, headers=None):
        headers = dict(headers or {})
        if cookie is not None:
            headers["Cookie"] = f"{cookie_name}={cookie}"
        if payload is not None:
            headers["Content-Type"] = "application/json"
        conn = http.client.HTTPConnection(address, timeout=40)
        try:
            conn.request(method, path, None if payload is None else json.dumps(payload), headers)
            response = conn.getresponse()
            body = response.read()
            assert response.status == status, (method, path, response.status, status)
            return response.headers, body
        finally:
            conn.close()
    return request


def verify(address, origin, database_url, sql):
    request = http_requests(address)

    def get(path, cookie=None, *, status=200, headers=None):
        response, body = request("GET", path, status, cookie=cookie, headers=headers)
        if path.startswith(("/v2/me/", "/v2/submissions/", "/v2/browser/")):
            assert response["Cache-Control"] == "no-store", path
        return json.loads(body) if status == 200 else None

    def check_cookie(headers, *, deleted=False):
        values = headers.get_all("Set-Cookie")
        assert len(values or []) == 1
        cookie = SimpleCookie(values[0])[COOKIE]
        assert cookie["secure"] and cookie["httponly"]
        assert cookie["samesite"].lower() == "lax"
        assert cookie["path"] == "/" and not cookie["domain"]
        if deleted:
            assert cookie["max-age"] == "0" and not cookie.value
        else:
            assert len(cookie.value) == 43
        return cookie.value

    def login(account):
        response, body = request("POST", SESSION, 204, payload=account, headers=same_origin)
        assert not body
        assert response["Cache-Control"] == "no-store"
        return check_cookie(response)

    def submit(payload, cookie, status=202, *, headers=None):
        _, body = request("POST", SUBMIT, status, payload=payload, cookie=cookie, headers=headers)
        return json.loads(body)["submission_id"] if status == 202 else None

    def status_path(submission):
        return f"/v2/submissions/{quote(submission, safe='')}/status"

    same_origin = {"Origin": origin}
    cross_origin = {"Origin": "https://other.invalid"}
    accept_html = {"Accept": "text/html"}
    root = request("GET", "/", headers=accept_html)[1]
    assert b"<html" in root
    assert request("GET", "/practice", headers=accept_html)[1] == root
    response, script = request("GET", "/app.js")
    assert "javascript" in response["Content-Type"] and script
    request("GET", "/v2/unknown", 404, headers=accept_html)
    request("GET", "/missing.js", 404, headers=accept_html)
    request("POST", "/v2/problems", 404, headers=accept_html)

    policy = {"allow_self_registration": True, "guest_public_access": True}
    guest = {"viewer": None, "entries": ["practice"], "policy": policy}
    assert get(BOOTSTRAP) == guest
    response, body = request("GET", BOOTSTRAP, cookie="invalid")
    assert json.loads(body) == guest
    check_cookie(response, deleted=True)
    query = urlencode({"id": PROBLEM, "title": "加", "tag": "math"})
    assert get("/v2/problems?" + query)["problems"][0]["problem_id"] == PROBLEM
    detail = get("/v2/problems/" + quote(PROBLEM, safe=""))
    assert detail["samples"][0]["expected"] == "2" and "cases" not in detail
    get(PROFILE, status=401)

    for path in (REGISTER, SESSION):
        for headers in ({}, cross_origin):
            request("POST", path, 403, payload=ALICE, headers=headers)
    for account in (ALICE, BOB):
        response, _ = request("POST", REGISTER, 201, payload=account, headers=same_origin)
        assert response["Cache-Control"] == "no-store"
    request("POST", SESSION, 401, payload=ALICE | {"password": "incorrect"}, headers=same_origin)
    alice = login(ALICE)
    bob = login(BOB)
    viewer = {
        "viewer": {"id": ALICE["id"], "role": "student", "is_site_operator": False, "admin_schools": []},
        "entries": ["practice", "classroom", "contests"],
        "policy": policy,
    }
    assert get(BOOTSTRAP, alice) == viewer
    sql("""INSERT INTO codenexus_v2_legacy_receipts
        (instance,source_id,owner,problem_id,submitted_at,language,status,source_score)
        SELECT 'fixture',n,'web-alice',problem_id,'legacy time','Python3','Judged',100
        FROM codenexus_v2_public_catalog CROSS JOIN generate_series(1,2) n;
    """)
    legacy = "/v2/me/legacy-submissions?instance=fixture&limit=1"
    first_page = get(legacy, alice)
    assert first_page["entries"][0]["source_id"] == 2 and first_page["next"] == 2
    second_page = get(legacy + "&before=2", alice)
    assert second_page["entries"][0]["source_id"] == 1 and second_page["next"] is None
    assert get(legacy, bob) == {"entries": [], "next": None}

    wrong = {
        "problem_id": PROBLEM, "revision": "v1", "language": "python3",
        "source": "print(0)", "request_id": "wrong",
    }
    submit(wrong, alice, 403)
    submit(wrong, alice, 403, headers=cross_origin | {"X-Forwarded-Host": address})
    wrong_id = submit(wrong, alice, headers=same_origin)
    assert get(status_path(wrong_id), alice)["state"] == "queued"
    run_worker(database_url)
    assert get(status_path(wrong_id), alice)["result"] == "wrong_answer"
    accepted = wrong | {"source": "print(int(input()) + 1)", "request_id": "correct"}
    accepted_id = submit(accepted, alice, headers=same_origin)
    assert submit(accepted, alice, headers=same_origin) == accepted_id
    submit(accepted | {"source": wrong["source"]}, alice, 409, headers=same_origin)
    run_worker(database_url)
    assert get(status_path(accepted_id), alice)["result"] == "accepted"
    details_path = status_path(accepted_id).removesuffix("/status") + "/details"
    assert get(details_path, alice)["verdict"] == "accepted"
    get(status_path(accepted_id), bob, status=404)
    get(details_path, bob, status=404)
    assert get(HISTORY, bob)["entries"] == []
    first = get(HISTORY + "?limit=1", alice)
    assert len(first["entries"]) == 1 and first["next"]
    second = get(HISTORY + "?" + urlencode({"before": first["next"]}), alice)
    assert len(second["entries"]) == 1 and second["next"] is None
    assert {row["submission_id"] for row in first["entries"] + second["entries"]} == {
        accepted_id, wrong_id,
    }
    assert get(PROFILE, alice)["public_solved"] == 1

    _, body = request("POST", "/v2/sessions", payload=ALICE)
    bearer = {"Authorization": "Bearer " + json.loads(body)["token"]}
    assert get(PROFILE, bob, headers=bearer)["user_id"] == ALICE["id"]
    assert get(status_path(accepted_id), headers=bearer)["result"] == "accepted"
    get(PROFILE, alice, status=401, headers={"Authorization": "Bearer invalid"})
    assert submit(accepted, bob, headers=bearer) == accepted_id

    for headers in ({}, cross_origin):
        request("DELETE", SESSION, 403, cookie=alice, headers=headers)
    assert get(BOOTSTRAP, alice) == viewer
    for cookie in (alice, alice, None):
        response, body = request("DELETE", SESSION, 204, cookie=cookie, headers=same_origin)
        assert not body and response["Cache-Control"] == "no-store"
        check_cookie(response, deleted=True)
    get(PROFILE, alice, status=401)
    get(status_path(accepted_id), status=401, headers={"Authorization": f"Bearer {alice}"})
    assert get(BOOTSTRAP, alice) == guest
    assert get(PROFILE, headers=bearer)["user_id"] == ALICE["id"]

    sql("""UPDATE codenexus_v2_sessions SET expires_at = statement_timestamp()
           WHERE account_id = 'web-bob';""")
    response, body = request("GET", BOOTSTRAP, cookie=bob)
    assert json.loads(body) == guest
    check_cookie(response, deleted=True)
    get(PROFILE, bob, status=401)


def main():
    with practice_fixture() as (_, database_url, upstream, sql):
        fixtures(sql)
        # This scenario exercises anonymous public practice and open signup.
        policy = {"CODENEXUS_GUEST_PUBLIC_ACCESS": "1", "CODENEXUS_ALLOW_SELF_REGISTRATION": "1"}
        with web_fixture(database_url, upstream, policy) as (address, origin):
            verify(address, origin, database_url, sql)
    print("Web gateway verified with PostgreSQL and Python worker (wrong answer → accepted).")


if __name__ == "__main__":
    main()
