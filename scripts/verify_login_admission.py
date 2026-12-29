"""Exercise account admission through one Status process and both Web login routes."""
import json
import secrets
import time

from practice_fixture import practice_fixture
from verify_web import SESSION, http_requests, web_fixture


def verify():
    internal = {"CODENEXUS_INTERNAL_AUTH_TOKEN": secrets.token_hex(32)}
    with practice_fixture(status_env=internal) as (_, url, status, sql), web_fixture(
        url, status, internal | {"CODENEXUS_WEB_AUTH_BURST": "64"}
    ) as (web, origin):
        direct = http_requests(status)
        gateway = http_requests(web)
        trusted = {"X-CodeNexus-Internal-Auth": internal["CODENEXUS_INTERNAL_AUTH_TOKEN"]}
        browser = {"Origin": origin}
        sessions = "/v2/sessions"
        alice = {"id": "login-alice", "password": "temporary-alice"}
        bob = {"id": "login-bob", "password": "temporary-bob"}
        for account in (alice, bob):
            direct("POST", "/v2/students", 201, payload=account, headers=trusted)

        for name in ("login-unknown", alice["id"]):
            wrong = {"id": name, "password": "incorrect"}
            for i in range(4):
                headers = trusted | {"X-CodeNexus-Internal-Client-IP": f"192.0.2.{i + 1}"}
                direct("POST", sessions, 401, payload=wrong, headers=headers)
            gateway("POST", sessions, 401, payload=wrong)
            for request, path, headers in (
                (gateway, SESSION, browser), (gateway, sessions, {}), (direct, sessions, trusted)
            ):
                response, _ = request("POST", path, 429, payload=wrong, headers=headers)
                assert 1 <= int(response["Retry-After"]) <= 12
                assert "Set-Cookie" not in response

        response, _ = direct("POST", sessions, 429, payload=alice, headers=trusted)
        retry_at = time.monotonic() + int(response["Retry-After"])

        # The same peer can still complete first login with one attempt left.
        sql("UPDATE codenexus_v2_accounts SET must_change_password=true WHERE id='login-bob'")
        for _ in range(4):
            gateway("POST", SESSION, 401, payload=bob | {"password": "incorrect"}, headers=browser)
        _, body = gateway("POST", SESSION, 409, payload=bob, headers=browser)
        assert json.loads(body)["error"] == "password_change_required"
        response, _ = gateway(
            "POST", SESSION, 204, payload=bob | {"new_password": "personal-bob"}, headers=browser
        )
        assert response["Set-Cookie"]
        time.sleep(max(0, retry_at - time.monotonic()))
        direct("POST", sessions, 200, payload=alice, headers=trusted)


if __name__ == "__main__":
    verify()
