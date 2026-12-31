#!/usr/bin/env python3
"""A3 Formal Contest Extreme Outage Survival E2E verification.

Proves all three v2 architectural guarantees together against real processes,
real sandboxed judging, and least-privilege PostgreSQL roles:
- A1: Standalone binaries (`codenexus-web`, `codenexus-status`, `codenexus-samples`,
      `codenexus-worker`, `codenexus-community`, `codenexus-learning`,
      `codenexus-teaching`, `codenexus-events`, `codenexus-analysis`, `codenexus-ai`).
- A2: Single-writer PostgreSQL roles (`codenexus-web` connected strictly as
      `codenexus_core`, never superuser; cross-domain notifications bridged via
      `codenexus_v2_notification_outbox`).
- A3: Simultaneous `SIGKILL` crash of Community, Learning, Teaching, Analysis,
      and AI — PLUS `ALTER ROLE ... NOLOGIN` on their DB roles — has ZERO impact
      on formal contest login, registration, statements, IDE drafts, sample runs,
      contest submissions, real-time SSE, worker judging (positive CPU time),
      judge details, clarifications, hacks (queuing into `notification_outbox`),
      scoreboard freeze/unfreeze, or public practice. Restarting optional
      services cleanly drains all queued notifications and judge events with
      zero data loss.
"""

from contextlib import ExitStack, closing
from http.client import HTTPConnection
from http.cookies import SimpleCookie
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
import secrets
import signal
import socket
import subprocess
from threading import Thread
import time
from urllib.parse import quote, urlsplit

from bench_status_http import ROOT, docker, loopback_binds, stop_process, wait_server
from practice_fixture import database
from verify_web import COOKIE as DEFAULT_COOKIE, REGISTER, SESSION, SUBMIT, http_requests

COOKIE = "codenexus_session"
PASSWORD = "contest-survival-password"
ORGANIZER = "surv-organizer"
ALICE = "surv-alice"
BOB = "surv-bob"
CHARLIE = "surv-charlie"
CONTEST = "cup-survival"
PROBLEM = "P-SURV"

PYTHON_IMAGE = os.environ.get(
    "CODENEXUS_PYTHON_IMAGE", "public.ecr.aws/docker/library/python:3.12-alpine"
)
POSTGRES_IMAGE = os.environ.get("CODENEXUS_POSTGRES_IMAGE", "postgres:16-alpine")

REF_SOURCE = "print(int(input()) + 1)\n"
BUGGY_SOURCE = "x = int(input())\nprint(6 if x == 5 else 0)\n"
WRONG_SOURCE = "print(-1)\n"

ALL_ROLES = (
    "codenexus_core",
    "codenexus_web",
    "codenexus_worker",
    "codenexus_status",
    "codenexus_samples",
    "codenexus_community",
    "codenexus_learning",
    "codenexus_teaching",
    "codenexus_events",
)


class StubModelHandler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        if length:
            self.rfile.read(length)
        payload = json.dumps(
            {
                "choices": [
                    {
                        "message": {
                            "content": json.dumps(
                                {
                                    "summary": "Check edge inputs",
                                    "hints": ["Read an integer from stdin and add one."],
                                    "next_step": "Test with negative numbers.",
                                    "pitfalls": [],
                                }
                            )
                        }
                    }
                ]
            }
        ).encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


def role_url(base_url, role, password):
    parts = urlsplit(base_url)
    return f"{parts.scheme}://{role}:{quote(password, safe='')}@{parts.hostname}:{parts.port}{parts.path}"


def wait_port(proc, addr, timeout=15.0):
    host, port = addr.rsplit(":", 1)
    deadline = time.monotonic() + timeout
    while True:
        try:
            with socket.create_connection((host, int(port)), timeout=1):
                return
        except OSError:
            if proc.poll() is not None or time.monotonic() >= deadline:
                raise RuntimeError(f"service on {addr} failed to start (rc={proc.poll()})") from None
            time.sleep(0.05)


def wait_healthz(proc, addr, timeout=15.0):
    deadline = time.monotonic() + timeout
    while True:
        try:
            http_requests(addr)("GET", "/healthz", 200)
            return
        except Exception:
            if proc.poll() is not None or time.monotonic() >= deadline:
                raise RuntimeError(f"service on {addr} did not pass /healthz (rc={proc.poll()})") from None
            time.sleep(0.05)


def status_event(response):
    event = response.readline()
    assert event == b"event: status\n", event
    data = response.readline()
    assert data.startswith(b"data: ") and response.readline() == b"\n", data
    return json.loads(data[6:])


def read_terminal_sse(response):
    last = None
    while True:
        event = response.readline()
        if not event:
            raise AssertionError("SSE closed before done event")
        if event.startswith(b":"):
            continue
        data = response.readline()
        sep = response.readline()
        assert data.startswith(b"data: ") and sep == b"\n", (event, data, sep)
        if event == b"event: done\n":
            return last
        assert event == b"event: status\n", event
        last = json.loads(data[6:])


def run_worker_as_role(worker_db_url):
    env = os.environ | {
        "CODENEXUS_DATABASE_URL": worker_db_url,
        "CODENEXUS_PYTHON_IMAGE": PYTHON_IMAGE,
    }
    env.pop("CODENEXUS_CPP_IMAGE", None)
    subprocess.run(
        [ROOT / "target/release/codenexus-worker", "--drain"],
        cwd=ROOT,
        env=env,
        check=True,
        timeout=120,
    )


def main():
    binds = loopback_binds(9)
    (
        web_addr,
        status_addr,
        samples_addr,
        community_addr,
        learning_addr,
        teaching_addr,
        analysis_addr,
        ai_addr,
        _extra,
    ) = binds
    origin = f"http://{web_addr}"
    tokens = {
        "samples": secrets.token_hex(32),
        "community": secrets.token_hex(32),
        "learning": secrets.token_hex(32),
        "teaching": secrets.token_hex(32),
        "analysis": secrets.token_hex(32),
        "ai": secrets.token_hex(32),
        "internal": secrets.token_hex(32),
    }
    session_pepper = secrets.token_hex(32)
    python_image_id = (docker("image", "inspect", "--format", "{{.Id}}", PYTHON_IMAGE)
                       if os.getenv("CODENEXUS_JUDGE_BACKEND") == "docker" else "")

    with ExitStack() as stack:
        model_srv = ThreadingHTTPServer(("127.0.0.1", 0), StubModelHandler)
        model_thread = Thread(target=model_srv.serve_forever, daemon=True)
        model_thread.start()
        stack.callback(model_srv.shutdown)
        stack.callback(model_srv.server_close)

        pg_name, admin_url = stack.enter_context(database("survival", POSTGRES_IMAGE))

        def sql(statement):
            return docker(
                "exec",
                "-i",
                pg_name,
                "psql",
                "-XAt",
                "-v",
                "ON_ERROR_STOP=1",
                "-U",
                "postgres",
                "-d",
                "bench",
                input=statement,
            )

        # 1. Initialize schema (migrations 1..12) and provision all 9 least-privilege roles.
        init_env = os.environ | {"CODENEXUS_DATABASE_URL": admin_url}
        subprocess.run([ROOT / "target/release/codenexus-init"], cwd=ROOT, env=init_env, check=True, timeout=60)

        role_passwords = {role: secrets.token_urlsafe(24) for role in ALL_ROLES}
        role_urls = {role: role_url(admin_url, role, pw) for role, pw in role_passwords.items()}
        ddl = ["CREATE ROLE codenexus NOLOGIN"]
        ddl.extend(
            f"CREATE ROLE {role} WITH LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE PASSWORD '{pw}'"
            for role, pw in role_passwords.items()
        )
        ddl.append("REVOKE CREATE ON SCHEMA public FROM PUBLIC")
        ddl.append("DELETE FROM public.codenexus_v2_schema_migrations WHERE version IN (7, 8, 9, 10, 11, 12)")
        sql(";\n".join(ddl) + ";")
        subprocess.run([ROOT / "target/release/codenexus-init"], cwd=ROOT, env=init_env, check=True, timeout=60)

        # Verify codenexus_core is strictly non-superuser.
        is_super = sql("SELECT rolsuper FROM pg_roles WHERE rolname = 'codenexus_core';")
        assert is_super == "f", f"codenexus_core must not be superuser: {is_super}"

        common_env = os.environ | {
            "CODENEXUS_SESSION_PEPPER": session_pepper,
            "CODENEXUS_WEB_ORIGIN": origin,
            "CODENEXUS_ALLOW_INSECURE_COOKIE": "1",
        }

        def start_proc(binary, env_extra, *, healthz_addr=None, port_addr=None):
            proc = subprocess.Popen(
                [ROOT / "target/release" / binary],
                cwd=ROOT,
                env=common_env | env_extra,
            )
            stack.callback(stop_process, proc)
            if healthz_addr:
                wait_healthz(proc, healthz_addr)
            elif port_addr:
                wait_port(proc, port_addr)
            return proc

        # 2. Launch Core runtime services under their least-privilege roles.
        status_proc = start_proc(
            "codenexus-status",
            {
                "CODENEXUS_DATABASE_URL": role_urls["codenexus_status"],
                "CODENEXUS_STATUS_BIND": status_addr,
                "CODENEXUS_INTERNAL_AUTH_TOKEN": tokens["internal"],
            },
            healthz_addr=status_addr,
        )
        samples_proc = start_proc(
            "codenexus-samples",
            {
                "CODENEXUS_DATABASE_URL": role_urls["codenexus_samples"],
                "CODENEXUS_SAMPLES_ADDR": samples_addr,
                "CODENEXUS_SAMPLES_TOKEN": tokens["samples"],
                "CODENEXUS_PYTHON_IMAGE": python_image_id,
            },
            port_addr=samples_addr,
        )

        # 3. Launch all 5 optional standalone services under their least-privilege roles.
        def start_community():
            return start_proc(
                "codenexus-community",
                {
                    "CODENEXUS_COMMUNITY_DATABASE_URL": role_urls["codenexus_community"],
                    "CODENEXUS_COMMUNITY_ADDR": community_addr,
                    "CODENEXUS_COMMUNITY_TOKEN": tokens["community"],
                },
                healthz_addr=community_addr,
            )

        def start_learning():
            return start_proc(
                "codenexus-learning",
                {
                    "CODENEXUS_LEARNING_DATABASE_URL": role_urls["codenexus_learning"],
                    "CODENEXUS_LEARNING_ADDR": learning_addr,
                    "CODENEXUS_LEARNING_TOKEN": tokens["learning"],
                },
                healthz_addr=learning_addr,
            )

        def start_teaching():
            return start_proc(
                "codenexus-teaching",
                {
                    "CODENEXUS_TEACHING_DATABASE_URL": role_urls["codenexus_teaching"],
                    "CODENEXUS_TEACHING_ADDR": teaching_addr,
                    "CODENEXUS_TEACHING_TOKEN": tokens["teaching"],
                },
                healthz_addr=teaching_addr,
            )

        def start_analysis():
            return start_proc(
                "codenexus-analysis",
                {
                    "CODENEXUS_ANALYSIS_BIND": analysis_addr,
                    "CODENEXUS_ANALYSIS_TOKEN": tokens["analysis"],
                    "CODENEXUS_ANALYSIS_TIMEOUT_MS": "5000",
                },
                port_addr=analysis_addr,
            )

        def start_ai():
            return start_proc(
                "codenexus-ai",
                {
                    "CODENEXUS_AI_BIND": ai_addr,
                    "CODENEXUS_AI_TOKEN": tokens["ai"],
                    "CODENEXUS_AI_ENDPOINT": f"http://127.0.0.1:{model_srv.server_port}/model",
                    "CODENEXUS_AI_MODEL": "fixture",
                    "CODENEXUS_AI_API_KEY": secrets.token_hex(16),
                },
                healthz_addr=ai_addr,
            )

        factories = {
            "community": start_community, "learning": start_learning, "teaching": start_teaching,
            "analysis": start_analysis, "ai": start_ai,
        }
        optional = {name: start() for name, start in factories.items()}

        # 4. Launch codenexus-web strictly as least-privilege `codenexus_core` in full remote mode.
        web_env = {
            "CODENEXUS_DATABASE_URL": role_urls["codenexus_core"],
            "CODENEXUS_WEB_BIND": web_addr,
            "CODENEXUS_WEB_UPSTREAM": status_addr,
            "CODENEXUS_WEB_STATIC_DIR": str(ROOT / "prototype"),
            "CODENEXUS_INTERNAL_AUTH_TOKEN": tokens["internal"],
            "CODENEXUS_WEB_SAMPLES_UPSTREAM": samples_addr,
            "CODENEXUS_SAMPLES_TOKEN": tokens["samples"],
            "CODENEXUS_COMMUNITY_MODE": "remote",
            "CODENEXUS_COMMUNITY_ADDR": community_addr,
            "CODENEXUS_COMMUNITY_TOKEN": tokens["community"],
            "CODENEXUS_LEARNING_MODE": "remote",
            "CODENEXUS_LEARNING_ADDR": learning_addr,
            "CODENEXUS_LEARNING_TOKEN": tokens["learning"],
            "CODENEXUS_TEACHING_MODE": "remote",
            "CODENEXUS_TEACHING_ADDR": teaching_addr,
            "CODENEXUS_TEACHING_TOKEN": tokens["teaching"],
            "CODENEXUS_ANALYSIS_MODE": "remote",
            "CODENEXUS_ANALYSIS_URL": f"http://{analysis_addr}",
            "CODENEXUS_ANALYSIS_TOKEN": tokens["analysis"],
            "CODENEXUS_AI_MODE": "remote",
            "CODENEXUS_AI_URL": f"http://{ai_addr}",
            "CODENEXUS_AI_TOKEN": tokens["ai"],
        }

        def start_web(enabled):
            modes = {f"CODENEXUS_{name.upper()}_MODE": "disabled" if name == "ai" else "off"
                     for name in factories if name not in enabled}
            return start_proc("codenexus-web", web_env | modes, healthz_addr=web_addr)

        web_proc = start_web(optional)
        assert status_proc.poll() is None and samples_proc.poll() is None and web_proc.poll() is None

        req = http_requests(web_addr, cookie_name=COOKIE)
        cookies = {}

        def login(uid):
            resp, _ = req(
                "POST",
                SESSION,
                204,
                payload={"id": uid, "password": PASSWORD},
                headers={"Origin": origin},
            )
            cookies[uid] = SimpleCookie(resp["Set-Cookie"])[COOKIE].value

        def api(method, path, expected=200, *, actor=None, payload=None, extra_headers=None):
            headers = {"Origin": origin}
            if extra_headers:
                headers.update(extra_headers)
            resp, body = req(
                method,
                path,
                expected,
                cookie=cookies[actor] if actor else None,
                payload=payload,
                headers=headers,
            )
            if not body:
                return None
            if "application/json" in (resp.get("Content-Type") or ""):
                return json.loads(body)
            return body.decode("utf-8", "replace")

        # ── PHASE 1: Healthy full-stack baseline ─────────────────────────────
        for uid in (ORGANIZER, ALICE, BOB, CHARLIE):
            req("POST", REGISTER, 201, payload={"id": uid, "password": PASSWORD}, headers={"Origin": origin})
        sql(f"UPDATE public.codenexus_v2_accounts SET role = 'teacher' WHERE id = '{ORGANIZER}';")
        login(ORGANIZER)
        login(ALICE)

        # Verify all 5 optional services are alive before the crash.
        assert api("GET", "/v2/me/notifications", 200, actor=ALICE)["unread_count"] == 0
        assert api("GET", "/v2/me/wrong-book", 200, actor=ALICE)["total_active"] == 0
        api("GET", "/v2/schools/survival-school/rosters/2026/10", 403, actor=ORGANIZER)
        # Seed problem & contest
        draft = {
            "title": "Survival Plus One",
            "statement": "Read an integer x and print x + 1.",
            "difficulty": "basic",
            "tags": ["math"],
            "samples": [{"id": "s1", "input": "5\n", "expected": "6\n"}],
            "hidden_cases": [{"input": "5\n", "expected": "6\n"}],
            "limits": {"time_ms": 1500, "memory_mib": 128},
        }
        api("PUT", f"/v2/teacher/problems/{PROBLEM}/draft?revision=v1", 204, actor=ORGANIZER, payload=draft)
        api("POST", f"/v2/teacher/problems/{PROBLEM}/publish?revision=v1", 204, actor=ORGANIZER, payload={"visibility": "public_now"})
        api("PUT", "/v2/teacher/problems/P-PRAC/draft?revision=v1", 204, actor=ORGANIZER, payload=draft)
        api("POST", "/v2/teacher/problems/P-PRAC/publish?revision=v1", 204, actor=ORGANIZER, payload={"visibility": "public_now"})
        api(
            "PUT",
            f"/v2/teacher/problems/{PROBLEM}/revisions/v1/reference-solutions",
            204,
            actor=ORGANIZER,
            payload={"references": [{"language": "python3", "source": REF_SOURCE}]},
        )
        hint_ok = api(
            "POST",
            "/v2/ai/hint",
            200,
            actor=ALICE,
            payload={"problem_id": PROBLEM, "level": 1, "language": "python3", "code_excerpt": "print(0)"},
        )
        assert hint_ok["status"] == "ok", hint_ok

        now = int(time.time())
        api(
            "POST",
            "/v2/contests",
            200,
            actor=ORGANIZER,
            payload={
                "contest_id": CONTEST,
                "title": "Formal Contest Outage Survival Cup",
                "format": "ACM",
                "starts_at": now - 60,
                "ends_at": now + 3600,
                "freeze_at": now + 1800,
                "spectator_scoreboard": True,
                "allow_hacks": True,
                "problems": [{"problem_id": PROBLEM, "revision": "v1"}],
            },
        )
        api("POST", f"/v2/contests/{CONTEST}/register", 204, actor=ALICE)
        print("[PASS] Phase 1: full 10-service least-privilege baseline verified", flush=True)

        def read_baseline(label):
            samples = []
            for _ in range(20):
                started = time.monotonic_ns()
                board = api("GET", f"/v2/contests/{CONTEST}/scoreboard", actor=ALICE)
                samples.append((time.monotonic_ns() - started) / 1e6)
                assert any(row["learner_id"] == ALICE for row in board["rows"])
            print(f"[scoreboard] {label} n=20 p95_ms={sorted(samples)[18]:.3f}", flush=True)

        def compare_contest(contest_id):
            path = f"/v2/contests/{contest_id}"
            api("POST", "/v2/contests", actor=ORGANIZER, payload={
                "contest_id": contest_id, "title": "Release parity", "format": "ACM",
                "starts_at": now - 60, "ends_at": now + 3600, "freeze_at": now + 1800,
                "spectator_scoreboard": True, "problems": [{"problem_id": PROBLEM, "revision": "v1"}],
            })
            api("POST", path + "/register", 204, actor=ALICE)
            sid = api("POST", path + f"/problems/{PROBLEM}/submissions", 202, actor=ALICE,
                      payload={"revision": "v1", "language": "python3", "source": REF_SOURCE},
                      extra_headers={"Idempotency-Key": contest_id})["submission_id"]
            status = f"/v2/submissions/{quote(sid, safe='')}/status"
            for attempt in (1, 2):
                if attempt == 2:
                    api("POST", path + "/rejudge", 403, actor=ALICE, payload={})
                    result = api("POST", path + "/rejudge", actor=ORGANIZER, payload={})
                    assert result["requeued"] == 1, result
                run_worker_as_role(role_urls["codenexus_worker"])
                receipt = api("GET", status, actor=ALICE)
                assert receipt["result"] == "accepted" and receipt["score_basis_points"] == 10000, receipt
                board = api("GET", path + "/scoreboard", actor=ALICE)
                assert [(r["learner_id"], r["solved"]) for r in board["rows"]] == [(ALICE, 1)], board
                api("GET", status, 404, actor=BOB)

        login(BOB)
        stop_process(web_proc)
        for process in optional.values():
            stop_process(process)
        optional.clear()
        web_proc = start_web(optional)
        compare_contest("minimal-cup")
        read_baseline("minimal")
        for name, start in factories.items():
            stop_process(web_proc)
            optional[name] = start()
            web_proc = start_web(optional)
            read_baseline(f"enabled-through-{name}")
        compare_contest("full-cup")
        for name, start in factories.items():
            stop_process(optional[name])
            read_baseline(f"{name}-down")
            optional[name] = start()
        print("[PASS] Minimal and Full submission, rejudge, scoreboard and access checks", flush=True)

        # ── PHASE 2: TOTAL NON-CORE CATASTROPHE (SIGKILL + DB NOLOGIN) ───────
        for proc in optional.values():
            proc.send_signal(signal.SIGKILL)
            proc.wait(timeout=10)
        sql(
            """
            ALTER ROLE codenexus_community NOLOGIN;
            ALTER ROLE codenexus_learning NOLOGIN;
            ALTER ROLE codenexus_teaching NOLOGIN;
            """
        )

        # Confirm all 5 dead optional domains fail fast and cleanly.
        for path in (
            "/v2/me/notifications",
            "/v2/me/messages",
            f"/v2/problems/{PROBLEM}/discussions",
            "/v2/me/wrong-book",
            "/v2/me/favorites",
            "/v2/tracks",
            "/v2/schools/survival-school/rosters/2026/10",
            "/v2/classes/c1/tiers",
        ):
            api("GET", path, 503, actor=ORGANIZER)
        api(
            "POST",
            "/v2/teacher/plagiarism/scan",
            503,
            actor=ORGANIZER,
            payload={"scope": "contest", "contest_id": CONTEST, "problem_id": PROBLEM, "min_coverage": 0.65},
        )
        # Confirm contest anti-cheating still blocks AI hints for registered contestants (ALICE -> 403),
        # while non-contestant CHARLIE fails fast with graceful AI transport error when codenexus-ai is dead.
        api(
            "POST",
            "/v2/ai/hint",
            403,
            actor=ALICE,
            payload={"problem_id": PROBLEM, "level": 1, "language": "python3", "code_excerpt": "print(0)"},
        )
        login(BOB)
        login(CHARLIE)
        hint_down = api(
            "POST",
            "/v2/ai/hint",
            200,
            actor=CHARLIE,
            payload={"problem_id": "P-PRAC", "level": 1, "language": "python3", "code_excerpt": "print(0)"},
        )
        assert hint_down["status"] == "failed" and hint_down["error"] == "transport", hint_down
        print("[PASS] Phase 2a: all 5 killed optional services fail fast (503 / transport) & contest AI guard intact", flush=True)

        read_baseline("all-down")
        # 1. Fresh logins & bootstrap during total non-core outage.
        boot = api("GET", "/v2/browser/bootstrap", 200, actor=BOB)
        assert boot["viewer"] and boot["viewer"]["id"] == BOB, boot

        # 2. Contest listing, detail, late registration & problem statement read.
        listed = api("GET", "/v2/contests", 200, actor=BOB)["contests"]
        assert any(c["contest_id"] == CONTEST for c in listed), listed
        api("POST", f"/v2/contests/{CONTEST}/register", 204, actor=BOB)
        stmt = api("GET", f"/v2/contests/{CONTEST}/problems/{PROBLEM}", 200, actor=BOB)
        assert stmt["problem_id"] == PROBLEM and "hidden_cases" not in stmt, stmt

        # 3. Cloud IDE draft save & reload during Learning outage.
        api(
            "PUT",
            "/v2/me/drafts",
            200,
            actor=BOB,
            payload={"scope_key": f"contest:{CONTEST}", "problem_id": PROBLEM, "language": "python3", "source": REF_SOURCE},
        )
        drafts = api("GET", f"/v2/me/drafts?scope_key=contest:{CONTEST}&problem_id={PROBLEM}", 200, actor=BOB)["drafts"]
        assert len(drafts) == 1 and drafts[0]["source"] == REF_SOURCE, drafts

        # 4. Live sample run via codenexus-samples (running as codenexus_samples).
        sample_res = api(
            "POST",
            "/v2/sample-runs",
            200,
            actor=BOB,
            payload={
                "problem_id": PROBLEM,
                "revision": "v1",
                "sample_id": "s1",
                "language": "python3",
                "source": REF_SOURCE,
                "scope": {"kind": "contest", "contest_id": CONTEST},
            },
        )
        assert sample_res["result"] == "accepted" and sample_res["actual"]["text"] == "6\n", sample_res

        # 5. Formal contest submissions + real-time SSE + least-privilege worker judging.
        alice_sid = api(
            "POST",
            f"/v2/contests/{CONTEST}/problems/{PROBLEM}/submissions",
            202,
            actor=ALICE,
            payload={"revision": "v1", "language": "python3", "source": BUGGY_SOURCE},
            extra_headers={"Idempotency-Key": "surv-alice-1"},
        )["submission_id"]
        bob_sid = api(
            "POST",
            f"/v2/contests/{CONTEST}/problems/{PROBLEM}/submissions",
            202,
            actor=BOB,
            payload={"revision": "v1", "language": "python3", "source": REF_SOURCE},
            extra_headers={"Idempotency-Key": "surv-bob-1"},
        )["submission_id"]

        stream_path = f"/v2/submissions/{quote(bob_sid, safe='')}/stream"
        with closing(HTTPConnection(web_addr, timeout=30)) as conn:
            conn.request("GET", stream_path, headers={"Cookie": f"{COOKIE}={cookies[BOB]}"})
            with conn.getresponse() as sse_resp:
                assert sse_resp.status == 200, sse_resp.status
                initial = status_event(sse_resp)
                assert initial["submission_id"] == bob_sid and initial["state"] == "queued", initial
                run_worker_as_role(role_urls["codenexus_worker"])
                final_ev = read_terminal_sse(sse_resp)
                assert final_ev["state"] == "finished" and final_ev["result"] == "accepted", final_ev
                assert final_ev["score_basis_points"] == 10000, final_ev

        # Per-case details remain hidden while the contest is still live.
        api("GET", f"/v2/submissions/{quote(bob_sid, safe='')}/details", 404, actor=BOB)

        # 6. Scoreboard, clarification, contest hack (writing notification_outbox!), and unfreeze.
        board_before = api("GET", f"/v2/contests/{CONTEST}/scoreboard", 200, actor=BOB)
        solved_by = {row["learner_id"]: row["solved"] for row in board_before["rows"]}
        assert solved_by.get(ALICE) == 1 and solved_by.get(BOB) == 1, board_before

        clar = api(
            "POST",
            f"/v2/contests/{CONTEST}/clarifications",
            201,
            actor=BOB,
            payload={"problem_id": PROBLEM, "question": "Is x within 64-bit integer range?"},
        )
        api(
            "POST",
            f"/v2/contests/{CONTEST}/clarifications/{clar['id']}/reply",
            200,
            actor=ORGANIZER,
            payload={"answer": "Yes.", "is_public": True},
        )

        # Hack Alice's buggy submission while Community is dead -> notification queued into outbox!
        hack = api(
            "POST",
            f"/v2/contests/{CONTEST}/hacks",
            202,
            actor=BOB,
            payload={"target_submission_id": alice_sid, "hack_input": "7\n"},
        )
        run_worker_as_role(role_urls["codenexus_worker"])
        hacks = {h["id"]: h for h in api("GET", f"/v2/contests/{CONTEST}/hacks", 200, actor=BOB)["hacks"]}
        assert hacks[hack["id"]]["status"] == "succeeded", hacks[hack["id"]]
        alice_after_hack = api("GET", f"/v2/submissions/{quote(alice_sid, safe='')}/status", 200, actor=ALICE)
        assert alice_after_hack["result"] == "wrong_answer", alice_after_hack

        outbox_queued = int(sql("SELECT count(*) FROM public.codenexus_v2_notification_outbox;"))
        notif_direct = int(sql("SELECT count(*) FROM public.codenexus_v2_notifications;"))
        assert outbox_queued >= 1, f"expected hack notifications in outbox, got {outbox_queued}"
        assert notif_direct == 0, f"Core/Worker must never write notifications directly, got {notif_direct}"

        # End & unfreeze the contest -> scoreboard updates and per-case judge details reveal with CPU time.
        sql(
            f"UPDATE public.codenexus_v2_contests "
            f"SET freeze_at = starts_at + 1, "
            f"    ends_at = floor(extract(epoch FROM statement_timestamp()))::bigint - 1 "
            f"WHERE contest_id = '{CONTEST}';"
        )
        api("POST", f"/v2/contests/{CONTEST}/unfreeze", 204, actor=ORGANIZER)
        board_after = api("GET", f"/v2/contests/{CONTEST}/scoreboard", 200, actor=BOB)
        solved_after = {row["learner_id"]: row["solved"] for row in board_after["rows"]}
        assert solved_after.get(BOB) == 1 and solved_after.get(ALICE) == 0, board_after
        bob_details = api("GET", f"/v2/submissions/{quote(bob_sid, safe='')}/details", 200, actor=BOB)
        assert bob_details["verdict"] == "accepted" and bob_details["cases"][0]["verdict"] == "accepted", bob_details
        assert (bob_details["cases"][0].get("cpu_time_us") or 0) > 0, bob_details

        # 7. Public practice continuity (through codenexus-status as codenexus_status).
        wa_sid = api(
            "POST",
            SUBMIT,
            202,
            actor=CHARLIE,
            payload={
                "problem_id": PROBLEM,
                "revision": "v1",
                "language": "python3",
                "source": WRONG_SOURCE,
                "request_id": "surv-charlie-wa",
            },
        )["submission_id"]
        ac_sid = api(
            "POST",
            SUBMIT,
            202,
            actor=CHARLIE,
            payload={
                "problem_id": PROBLEM,
                "revision": "v1",
                "language": "python3",
                "source": REF_SOURCE,
                "request_id": "surv-charlie-ac",
            },
        )["submission_id"]
        run_worker_as_role(role_urls["codenexus_worker"])
        assert api("GET", f"/v2/submissions/{quote(wa_sid, safe='')}/status", 200, actor=CHARLIE)["result"] == "wrong_answer"
        assert api("GET", f"/v2/submissions/{quote(ac_sid, safe='')}/status", 200, actor=CHARLIE)["result"] == "accepted"
        recent = api("GET", "/v2/submissions/recent", 200, actor=CHARLIE)["entries"]
        assert any(
            e["learner_id"] == CHARLIE and e["problem_id"] == PROBLEM and e["result"] == "accepted"
            for e in recent
        ), recent
        print("[PASS] Phase 2b: 100% formal contest & practice continuity under codenexus_core during total non-core outage", flush=True)

        # ── PHASE 3: Recovery & zero-loss outbox + event drain ───────────────
        sql(
            """
            ALTER ROLE codenexus_community LOGIN;
            ALTER ROLE codenexus_learning LOGIN;
            ALTER ROLE codenexus_teaching LOGIN;
            """
        )
        start_community()
        start_learning()
        start_teaching()
        subprocess.run(
            [ROOT / "target/release/codenexus-events", "--drain"],
            cwd=ROOT,
            env=common_env | {"CODENEXUS_EVENTS_DATABASE_URL": role_urls["codenexus_events"]},
            check=True,
            timeout=60,
        )

        # Community drains notification_outbox -> Alice receives her hack notification!
        alice_notifs = api("GET", "/v2/me/notifications", 200, actor=ALICE)
        assert alice_notifs["unread_count"] >= 1, alice_notifs
        assert any(n["kind"] == "contest_hack" for n in alice_notifs["notifications"]), alice_notifs
        # Drain Bob's queued notifications too and confirm outbox is empty.
        bob_notifs = api("GET", "/v2/me/notifications", 200, actor=BOB)
        assert any(n["kind"] == "contest_hack" for n in bob_notifs["notifications"]), bob_notifs
        assert int(sql("SELECT count(*) FROM public.codenexus_v2_notification_outbox;")) == 0

        # Learning reflects all judge events drained by codenexus-events!
        charlie_wb = api("GET", "/v2/me/wrong-book", 200, actor=CHARLIE)
        assert len(charlie_wb["entries"]) == 1, charlie_wb
        assert charlie_wb["entries"][0]["problem_id"] == PROBLEM and charlie_wb["entries"][0]["solved_since_fail"] is True, charlie_wb
        charlie_mastery = api("GET", "/v2/me/mastery", 200, actor=CHARLIE)
        assert charlie_mastery["solved_problems"] >= 1, charlie_mastery
        print("[PASS] Phase 3: optional services recovered; notification_outbox and judge events drained with zero loss", flush=True)
        print("CONTEST_SURVIVAL_A3_OK", flush=True)


if __name__ == "__main__":
    main()
