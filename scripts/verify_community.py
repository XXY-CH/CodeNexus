#!/usr/bin/env python3
"""Exercise remote Phase C, live SSE and gateway isolation after community shutdown."""

from contextlib import closing, contextmanager
from http.client import HTTPConnection
import json
import os
import secrets
import subprocess
from urllib.parse import quote

from bench_status_http import ROOT, loopback_binds, stop_process, wait_server
from verify_phase_c import ALICE, BOB, OK_PY, TEACHER, phase_c_fixture
from verify_web import SUBMIT, http_requests, run_worker, web_fixture

COOKIE = "codenexus_session"
TOKEN_HEADER = "x-codenexus-community-token"
EVENTS = "/v2/events/stream"
MESSAGES = "/v2/me/messages"


def read_sync(response):
    assert response.readline() == b"event: sync\n"
    data = response.readline()
    assert data.startswith(b"data: ") and response.readline() == b"\n"
    return json.loads(data[6:])


def verify_events(address, origin, cookies):
    headers = {"Origin": origin, "Cookie": f"{COOKIE}={cookies[BOB]}"}
    with closing(HTTPConnection(address, timeout=10)) as conn:
        conn.request("GET", EVENTS, headers=headers)
        with conn.getresponse() as response:
            assert response.status == 200, response.status
            assert response.headers.get_content_type() == "text/event-stream"
            before = read_sync(response)
            http_requests(address, cookie_name=COOKIE)(
                "POST", MESSAGES, 201, cookie=cookies[ALICE], headers={"Origin": origin},
                payload={"recipient_id": BOB, "body": "Live event check"},
            )
            after = read_sync(response)
            assert after["unread_messages"] == before["unread_messages"] + 1
            assert after["latest_dm_id"] > before["latest_dm_id"]
            assert after["latest_dm_sender"] == ALICE
    print("[PASS] Remote SSE delivered initial sync and live message update")


def verify_unavailable(address, origin, cookies, submission_id):
    request = http_requests(address, cookie_name=COOKIE)
    for path in (
        MESSAGES, "/v2/me/notifications", EVENTS, "/v2/me/feed", "/v2/me/following", "/v2/groups",
        "/v2/scoped-announcements", f"/v2/users/{ALICE}/follow-status",
        "/v2/moderation/reports", "/v2/problems/P-C101/discussions",
    ):
        request("GET", path, 503, cookie=cookies[TEACHER])
    request(
        "POST", MESSAGES, 503, cookie=cookies[ALICE], headers={"Origin": origin},
        payload={"recipient_id": BOB, "body": "Unavailable"},
    )

    def get(path):
        return json.loads(request("GET", path, cookie=cookies[ALICE])[1])

    assert get("/v2/announcements")["announcements"] == []
    assert sum(day["accepted"] for day in get("/v2/me/activity")["days"]) == 1
    assert get(f"/v2/users/{ALICE}/profile")["public_solved"] == 1
    assert get("/v2/submissions/recent")["entries"][0]["problem_id"] == "P-C101"
    stream = f"/v2/submissions/{quote(submission_id, safe='')}/stream"
    headers, body = request("GET", stream, cookie=cookies[ALICE])
    assert headers.get_content_type() == "text/event-stream"
    assert body.startswith(b"event: status\ndata: ") and body.endswith(b"event: done\ndata: {}\n\n")
    status = json.loads(body.splitlines()[1][6:])
    assert status["submission_id"] == submission_id and status["state"] == "finished"


def main():
    token = secrets.token_hex(32)
    community_addr = None
    service = None

    @contextmanager
    def remote_gateway(database_url, upstream, overrides):
        nonlocal service, community_addr
        # Select both ports after the status service owns its listener. Its
        # health endpoint also returns 200, even for a misdirected Web probe.
        gateway_addr, community_addr = loopback_binds(2)
        settings = {
            "CODENEXUS_COMMUNITY_ADDR": community_addr,
            "CODENEXUS_COMMUNITY_TOKEN": token,
            "CODENEXUS_ALLOW_INSECURE_COOKIE": "1",
        }
        env = os.environ | overrides | settings | {
            "CODENEXUS_DATABASE_URL": database_url,
            "CODENEXUS_WEB_ORIGIN": "http://" + gateway_addr,
        }
        service = subprocess.Popen([ROOT / "target/release/codenexus-community"], env=env)
        try:
            wait_server(service, [community_addr])
            remote = overrides | settings | {"CODENEXUS_COMMUNITY_MODE": "remote"}
            with web_fixture(database_url, upstream, remote, address=gateway_addr) as gateway:
                yield gateway
        finally:
            stop_process(service)

    with phase_c_fixture(remote_gateway, cookie_name=COOKIE) as fixture:
        address, origin, cookies, sid, database_url, upstream = fixture
        direct = http_requests(community_addr, cookie_name=COOKIE)
        direct("GET", MESSAGES, 401, cookie=cookies[BOB])
        direct("GET", MESSAGES, 401, cookie=cookies[BOB], headers={TOKEN_HEADER: secrets.token_hex(32)})
        direct("GET", MESSAGES, cookie=cookies[BOB], headers={TOKEN_HEADER: token})
        print("[PASS] Anonymous health check, internal token enforcement and remote Phase C")
        verify_events(address, origin, cookies)
        off = {"CODENEXUS_COMMUNITY_MODE": "off", "CODENEXUS_ALLOW_INSECURE_COOKIE": "1"}
        with web_fixture(database_url, upstream, off) as (off_address, off_origin):
            verify_unavailable(off_address, off_origin, cookies, sid)
            print("[PASS] Off mode returned community 503 with core reads and submission SSE available")
        assert service.poll() is None
        stop_process(service)
        if os.name == "posix":
            assert service.returncode == 0, "community service failed to drain on SIGTERM"
        verify_unavailable(address, origin, cookies, sid)
        print("[PASS] Remote shutdown returned community 503 with core reads and submission SSE available")
        request = http_requests(address, cookie_name=COOKIE)
        _, receipt = request(
            "POST", SUBMIT, 202, cookie=cookies[BOB], headers={"Origin": origin},
            payload={"problem_id": "P-C101", "revision": "v1", "language": "python3",
                     "source": OK_PY, "request_id": "community-outage"},
        )
        run_worker(database_url)
        new_id = json.loads(receipt)["submission_id"]
        assert new_id != sid
        _, body = request("GET", f"/v2/submissions/{quote(new_id, safe='')}/status", cookie=cookies[BOB])
        verdict = json.loads(body)
        assert verdict["result"] == "accepted" and verdict["score_basis_points"] == 10000
        print("[PASS] New submission judged at full score during the outage")


if __name__ == "__main__":
    main()
