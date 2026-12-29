#!/usr/bin/env python3
"""Exercise remote Learning, shared local data and Web isolation during outages."""

from http.cookies import SimpleCookie
import json
import os
import secrets
import subprocess
from urllib.parse import quote

from bench_status_http import ROOT, loopback_binds, stop_process, wait_server
from practice_fixture import practice_fixture
from verify_phase_b import OK_PY, WRONG_PY
from verify_web import ALICE, PROBLEM, REGISTER, SESSION, SUBMIT, fixtures, http_requests, run_worker, web_fixture
from verify_web_phase2 import FAVORITES, LISTS

COOKIE = "codenexus_session"
TOKEN_HEADER = "x-codenexus-learning-token"
WRONG = "/v2/me/wrong-book"
MASTERY = "/v2/me/mastery"
GROWTH = f"/v2/users/{ALICE['id']}/growth-portfolio"
RECOMMEND = "/v2/me/recommendations?limit=5"
TRACKS = "/v2/tracks"
ITEM = quote(PROBLEM, safe="")
SHELF = {"key": "review", "title": "Remote review"}
MEMBERS = f"{LISTS}/{SHELF['key']}/problems"
NOTE = {"notes": "Read the input before adding one."}


def login(address, origin):
    request = http_requests(address, cookie_name=COOKIE)
    headers = {"Origin": origin}
    request("POST", REGISTER, 201, payload=ALICE, headers=headers)
    response, _ = request("POST", SESSION, 204, payload=ALICE, headers=headers)
    return SimpleCookie(response["Set-Cookie"])[COOKIE].value


def client(address, origin, cookie):
    request = http_requests(address, cookie_name=COOKIE)

    def api(method, path, status=200, payload=None):
        _, body = request(method, path, status, cookie=cookie, headers={"Origin": origin}, payload=payload)
        if body and status < 300:
            return json.loads(body)

    return api


def judge(api, database_url, source, key):
    receipt = api("POST", SUBMIT, 202, {
        "problem_id": PROBLEM, "revision": "v1", "language": "python3",
        "source": source, "request_id": key,
    })
    run_worker(database_url)
    base = "/v2/submissions/" + quote(receipt["submission_id"], safe="")
    status = api("GET", base + "/status")
    assert status["state"] == "finished"
    assert api("GET", base + "/details")["verdict"] == status["result"]
    assert api("GET", base + "/source")["source"] == source
    return status


def snapshot(api):
    return {path: api("GET", path) for path in (WRONG, FAVORITES, LISTS, MEMBERS)}


def verify_remote(api):
    api("PUT", f"{WRONG}/{ITEM}", 200, NOTE)
    api("PUT", f"{FAVORITES}/{ITEM}", 204)
    assert api("POST", LISTS, 201, SHELF) == SHELF
    api("PUT", f"{MEMBERS}/{ITEM}", 204)
    data = snapshot(api)
    entry, = data[WRONG]["entries"]
    assert entry["problem_id"] == PROBLEM and entry["notes"] == NOTE["notes"]
    assert data[LISTS]["lists"] == [SHELF]
    for path in (FAVORITES, MEMBERS):
        assert [p["problem_id"] for p in data[path]["problems"]] == [PROBLEM]
    assert api("GET", MASTERY)["attempted_tags"] == 1
    assert api("GET", GROWTH)["metrics"]["wrong_book_active"] == 1
    assert api("GET", RECOMMEND)["recommendations"][0]["problem_id"] == PROBLEM
    api("GET", "/v2/me/recommendations?limit=0", 400)
    assert isinstance(api("GET", TRACKS)["tracks"], list)
    return data


def verify_unavailable(api, mode):
    for path in (WRONG, MASTERY, FAVORITES, LISTS, MEMBERS, TRACKS, TRACKS + "/missing", GROWTH, RECOMMEND):
        api("GET", path, 503)
    api("PUT", f"{WRONG}/{ITEM}", 503, {"notes": mode})
    api("DELETE", f"{FAVORITES}/{ITEM}", 503)
    api("DELETE", f"{MEMBERS}/{ITEM}", 503)
    draft = {"scope_key": "public", "problem_id": PROBLEM, "language": "python3", "source": f"# {mode}\n" + OK_PY}
    api("PUT", "/v2/me/drafts", 200, draft)
    row, = api("GET", "/v2/me/drafts")["drafts"]
    assert row["source"] == draft["source"] and row["problem_id"] == PROBLEM
    assert api("GET", "/v2/me/templates")["templates"] == []
    api("POST", "/v2/me/password", 403, {"current_password": "incorrect", "new_password": "learning-change"})
    api("GET", "/v2/media/missing", 404)
    api("GET", f"/v2/problems/{ITEM}/variants")
    api("POST", f"/v2/teacher/problems/{ITEM}/variants", 403, {"count": 1, "generate_ai_draft": True})
    print(f"[PASS] {mode}: Learning returned 503, Web drafts and adjacent routes available")


def main():
    gateway, learning = loopback_binds(2)
    token = secrets.token_hex(32)
    settings = {
        "CODENEXUS_LEARNING_ADDR": learning,
        "CODENEXUS_LEARNING_TOKEN": token,
        "CODENEXUS_ALLOW_INSECURE_COOKIE": "1",
    }
    with practice_fixture() as (_, database_url, upstream, sql):
        fixtures(sql)
        env = os.environ | settings | {
            "CODENEXUS_DATABASE_URL": database_url,
            "CODENEXUS_WEB_ORIGIN": "http://" + gateway,
        }
        service = subprocess.Popen([ROOT / "target/release/codenexus-web", "--learning"], env=env)
        try:
            wait_server(service, [learning])
            remote = settings | {"CODENEXUS_LEARNING_MODE": "remote"}
            with web_fixture(database_url, upstream, remote, address=gateway) as web:
                cookie = login(*web)
                api = client(*web, cookie)
                direct = http_requests(learning, cookie_name=COOKIE)
                direct("GET", WRONG, 401, cookie=cookie)
                direct("GET", WRONG, 401, cookie=cookie, headers={TOKEN_HEADER: secrets.token_hex(32)})
                direct("GET", WRONG, cookie=cookie, headers={TOKEN_HEADER: token})
                assert judge(api, database_url, WRONG_PY, "learning-wrong")["result"] == "wrong_answer"
                saved = verify_remote(api)
                print("[PASS] Learning internal token, remote writes and learning reads")
                off = settings | {"CODENEXUS_LEARNING_MODE": "off"}
                with web_fixture(database_url, upstream, off) as disabled:
                    verify_unavailable(client(*disabled, cookie), "off")
                assert service.poll() is None
                stop_process(service)
                if os.name == "posix":
                    assert service.returncode == 0, "Learning did not drain on SIGTERM"
                verify_unavailable(api, "disconnected")
                local = settings | {"CODENEXUS_LEARNING_MODE": "local"}
                with web_fixture(database_url, upstream, local) as fallback:
                    read = client(*fallback, cookie)
                    assert snapshot(read) == saved, "local data differs from remote writes"
                    print("[PASS] Local wrong book, favorites, lists and members match remote writes")
                    verdict = judge(api, database_url, OK_PY, "learning-outage")
                    assert verdict["result"] == "accepted" and verdict["score_basis_points"] == 10000
                    assert read("GET", MASTERY)["solved_problems"] == 1
                    assert read("GET", WRONG)["entries"][0]["solved_since_fail"]
                    print("[PASS] Disconnected gateway submission scored 10000 and updated local mastery")
        finally:
            stop_process(service)


if __name__ == "__main__":
    main()
