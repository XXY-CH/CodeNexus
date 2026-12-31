#!/usr/bin/env python3
"""B1a + B2b + B3 End-to-End 4-Database Cluster, Redis Streams MQ, Shared Cache & Fault-Injection Suite.

Proves all cluster & message-queue invariants against real standalone binaries,
4 physically separated logical PostgreSQL databases, Redis 7 Streams (AOF + auth),
real sandboxed judging, and 2 concurrent gateway replicas:

1. Physical 4-DB isolation & independent versioned migrations:
   - `codenexus-init --core-only` creates ZERO Community/Learning/Teaching base tables in `codenexus_core`.
   - `codenexus-{community,learning,teaching} --migrate` each manage an independent migration table
     and contain ZERO foreign owned base tables.
2. Transactional Outbox -> Redis Streams -> Idempotent Consumer Groups across all 4 DBs:
   - Core -> `codenexus:events:core` & `codenexus:events:judge` -> Community, Learning, Teaching.
   - Teaching -> `codenexus:events:teaching` & `codenexus:events:notifications` -> Core, Community, Learning.
   - Community -> `codenexus:events:community` -> Core.
   - Direct internal auth introspection (`POST /internal/v2/auth/introspect` via `CODENEXUS_CORE_AUTH_URL`).
3. Zero-secrets Redis Streams audit:
   - `XRANGE` across all 5 streams must NEVER contain passwords/hashes, student source code,
     hidden test cases, or session cookies.
4. Multi-gateway shared Redis cache coherence:
   - Announcement created on Gateway 1 invalidates shared Redis cache so Gateway 2 observes it immediately.
5. Redis crash & zero-loss / zero-duplicate auto-recovery:
   - `docker stop redis` -> live contest submit/judge/hack + Teaching annotation + fail-open scoreboard reads
     continue without error -> `docker start redis` -> all Core & Teaching outboxes drain with zero loss
     and zero duplicate deliveries.
6. Simultaneous 3-domain-DB outage (`REVOKE CONNECT` + `pg_terminate_backend` on Community, Learning,
   and Teaching logical DBs):
   - Formal contest path AND existing student assignment submission stay 100% operational strictly on
     `codenexus_core` DB alone (A3 strengthened to logical DB isolation).
7. Independent per-domain backup & single-domain restore:
   - `scripts/backup_postgres.sh --all-domains` produces 4 verified `.dump` + `.sha256` archives + manifest.
   - `scripts/restore_postgres.sh --domain teaching <dump> --yes` cleanly restores ONLY the Teaching domain
     into an isolated verification DB without touching Core, Community, or Learning.
"""

from contextlib import ExitStack, closing
import hashlib
from http.client import HTTPConnection
from http.cookies import SimpleCookie
import json
import os
from pathlib import Path
import secrets
import shutil
import socket
import subprocess
import tempfile
import time
from urllib.parse import quote, urlsplit
import uuid

from bench_status_http import ROOT, docker, loopback_binds, stop_process
from practice_fixture import database
from verify_web import REGISTER, SESSION, SUBMIT, http_requests

COOKIE = "codenexus_session"
PASSWORD = "cluster-mq-secret-pw-941"
SOURCE_CANARY = "SECRET_STUDENT_SOURCE_CANARY_88421"
HIDDEN_INPUT_CANARY = "777666555"
HIDDEN_EXPECTED_CANARY = "777666556"

TEACHER = "clu-teacher"
ALICE = "clu-alice"
BOB = "clu-bob"
SCHOOL = "clu-school"
PROBLEM = "P-CLU-1"
CONTEST = "cup-redis-down"

REF_SOURCE = f"# {SOURCE_CANARY}\nprint(int(input()) + 1)\n"
BUGGY_SOURCE = f"# {SOURCE_CANARY}\nx = int(input())\nprint(x + 1 if x in (5, {HIDDEN_INPUT_CANARY}) else 0)\n"
WRONG_SOURCE = f"# {SOURCE_CANARY}\nprint(-1)\n"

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

DOMAIN_DBS = (
    "codenexus_core",
    "codenexus_community",
    "codenexus_learning",
    "codenexus_teaching",
)

STREAMS = (
    "codenexus:events:core",
    "codenexus:events:judge",
    "codenexus:events:notifications",
    "codenexus:events:teaching",
    "codenexus:events:community",
)


def resolve_image(env_key, *candidates):
    ordered = []
    if os.environ.get(env_key):
        ordered.append(os.environ[env_key])
    ordered.extend(candidates)
    for ref in ordered:
        probe = subprocess.run(
            ["docker", "image", "inspect", "--format", "{{.Id}}", ref],
            capture_output=True,
            text=True,
        )
        if probe.returncode == 0 and probe.stdout.strip():
            return ref, probe.stdout.strip()
    raise RuntimeError(f"Required Docker image not present locally (tried {ordered})")


def db_url(base_url, *, user=None, password=None, dbname=None):
    parts = urlsplit(base_url)
    u = user if user is not None else parts.username
    p = password if password is not None else parts.password
    db = dbname if dbname is not None else parts.path.lstrip("/")
    return f"{parts.scheme}://{u}:{quote(p or '', safe='')}@{parts.hostname}:{parts.port}/{db}"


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


def wait_healthz(proc, addr, timeout=20.0):
    deadline = time.monotonic() + timeout
    while True:
        try:
            http_requests(addr)("GET", "/healthz", 200)
            return
        except Exception:
            if proc.poll() is not None or time.monotonic() >= deadline:
                raise RuntimeError(f"service on {addr} did not pass /healthz (rc={proc.poll()})") from None
            time.sleep(0.05)


def wait_until(desc, fn, timeout=15.0, interval=0.1):
    deadline = time.monotonic() + timeout
    last_val = None
    last_err = None
    while time.monotonic() < deadline:
        try:
            val = fn()
            if val:
                return val
            last_val = val
            last_err = None
        except Exception as exc:
            last_err = exc
        time.sleep(interval)
    raise AssertionError(f"Timed out waiting for {desc} (last_val={last_val!r}, last_err={last_err!r})")


def wait_redis(container_name, password, timeout=20.0):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        res = subprocess.run(
            ["docker", "exec", "-e", f"REDISCLI_AUTH={password}", container_name, "redis-cli", "PING"],
            capture_output=True,
            text=True,
        )
        if res.returncode == 0 and res.stdout.strip() == "PONG":
            return
        time.sleep(0.1)
    raise RuntimeError(f"Redis container {container_name} did not respond PONG within {timeout}s")


def redis_cmd(container_name, password, *args):
    res = subprocess.run(
        ["docker", "exec", "-e", f"REDISCLI_AUTH={password}", container_name, "redis-cli", "--raw", *args],
        capture_output=True,
        text=True,
        check=True,
        timeout=15,
    )
    return res.stdout


def main():
    pg_image, _ = resolve_image("CODENEXUS_POSTGRES_IMAGE", "postgres:16-alpine", "public.ecr.aws/docker/library/postgres:16-alpine")
    redis_image, _ = resolve_image("CODENEXUS_REDIS_IMAGE", "redis:7-alpine", "public.ecr.aws/docker/library/redis:7-alpine")
    python_image = python_image_id = ""
    if os.getenv("CODENEXUS_JUDGE_BACKEND") == "docker":
        python_image, python_image_id = resolve_image(
            "CODENEXUS_PYTHON_IMAGE", "python:3.12-alpine", "public.ecr.aws/docker/library/python:3.12-alpine",
        )

    binds = loopback_binds(8)
    (
        web1_addr,
        web2_addr,
        status_addr,
        samples_addr,
        community_addr,
        learning_addr,
        teaching_addr,
        redis_addr,
    ) = binds
    redis_port = redis_addr.rsplit(":", 1)[-1]
    origin1 = f"http://{web1_addr}"
    origin2 = f"http://{web2_addr}"
    tokens = {
        "samples": secrets.token_hex(32),
        "community": secrets.token_hex(32),
        "learning": secrets.token_hex(32),
        "teaching": secrets.token_hex(32),
        "internal": secrets.token_hex(32),
    }
    session_pepper = secrets.token_hex(32)
    redis_password = secrets.token_urlsafe(24)
    redis_name = f"cn-redis-{uuid.uuid4().hex[:12]}"

    with ExitStack() as stack:
        pg_name, admin_bench_url = stack.enter_context(database("cluster-mq", pg_image))

        # Start disposable Redis 7 on a fixed loopback port so docker stop/start keeps the same endpoint.
        docker(
            "run",
            "--detach",
            "--pull=never",
            "--name",
            redis_name,
            "-p",
            f"127.0.0.1:{redis_port}:6379",
            redis_image,
            "redis-server",
            "--appendonly",
            "yes",
            "--requirepass",
            redis_password,
        )
        stack.callback(docker, "rm", "-f", redis_name)
        wait_redis(redis_name, redis_password)
        redis_url = f"redis://:{quote(redis_password, safe='')}@127.0.0.1:{redis_port}/0"

        def sql(dbname, statement):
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
                dbname,
                input=statement,
            )

        # ── PHASE 1: Provision 4 logical DBs + 9 roles + independent migrations ──
        role_passwords = {role: secrets.token_urlsafe(24) for role in ALL_ROLES}
        role_ddl = ["CREATE ROLE codenexus NOLOGIN"]
        role_ddl.extend(
            f"CREATE ROLE {role} WITH LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE PASSWORD '{pw}'"
            for role, pw in role_passwords.items()
        )
        sql("postgres", ";\n".join(role_ddl) + ";")

        for db in DOMAIN_DBS + ("codenexus_teaching_restore_check",):
            sql("postgres", f"CREATE DATABASE {db};")
            sql(db, "REVOKE CREATE ON SCHEMA public FROM PUBLIC;")

        admin_urls = {db: db_url(admin_bench_url, dbname=db) for db in DOMAIN_DBS}
        restore_check_url = db_url(admin_bench_url, dbname="codenexus_teaching_restore_check")

        core_role_urls = {
            role: db_url(admin_urls["codenexus_core"], user=role, password=role_passwords[role])
            for role in ("codenexus_core", "codenexus_worker", "codenexus_status", "codenexus_samples", "codenexus_events")
        }
        community_role_url = db_url(
            admin_urls["codenexus_community"],
            user="codenexus_community",
            password=role_passwords["codenexus_community"],
        )
        learning_role_url = db_url(
            admin_urls["codenexus_learning"],
            user="codenexus_learning",
            password=role_passwords["codenexus_learning"],
        )
        teaching_role_url = db_url(
            admin_urls["codenexus_teaching"],
            user="codenexus_teaching",
            password=role_passwords["codenexus_teaching"],
        )

        # Run independent migrations twice to verify idempotency.
        for _ in range(2):
            subprocess.run(
                [ROOT / "target/release/codenexus-init", "--core-only"],
                cwd=ROOT,
                env=os.environ | {"CODENEXUS_DATABASE_URL": admin_urls["codenexus_core"]},
                check=True,
                timeout=60,
            )
            subprocess.run(
                [ROOT / "target/release/codenexus-community", "--migrate"],
                cwd=ROOT,
                env=os.environ | {"CODENEXUS_COMMUNITY_DATABASE_URL": admin_urls["codenexus_community"]},
                check=True,
                timeout=60,
            )
            subprocess.run(
                [ROOT / "target/release/codenexus-learning", "--migrate"],
                cwd=ROOT,
                env=os.environ | {"CODENEXUS_LEARNING_DATABASE_URL": admin_urls["codenexus_learning"]},
                check=True,
                timeout=60,
            )
            subprocess.run(
                [ROOT / "target/release/codenexus-teaching", "--migrate"],
                cwd=ROOT,
                env=os.environ | {"CODENEXUS_TEACHING_DATABASE_URL": admin_urls["codenexus_teaching"]},
                check=True,
                timeout=60,
            )

        for db in DOMAIN_DBS:
            allowed = set(core_role_urls) | {"codenexus_web"} if db == "codenexus_core" else {db}
            connected = sql(db, """
                SELECT rolname FROM pg_roles
                WHERE rolname LIKE 'codenexus_%'
                  AND has_database_privilege(rolname, current_database(), 'CONNECT');
            """)
            assert set(connected.splitlines()) == allowed, (db, connected)
            assert sql(db, """
                SELECT count(*) FROM pg_proc
                WHERE proname LIKE 'codenexus_v2_%' AND prosecdef
                  AND (NOT COALESCE(proconfig @> ARRAY['search_path=pg_catalog, pg_temp'], false)
                       OR has_function_privilege('codenexus_worker', oid, 'EXECUTE'));
            """) == "0", db

        def base_tables(dbname):
            out = sql(
                dbname,
                "SELECT c.relname FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace "
                "WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p') AND c.relname LIKE 'codenexus_v2_%' "
                "ORDER BY c.relname;",
            )
            return set(out.splitlines())

        core_tables = base_tables("codenexus_core")
        comm_tables = base_tables("codenexus_community")
        learn_tables = base_tables("codenexus_learning")
        teach_tables = base_tables("codenexus_teaching")

        # Assert strict physical DB isolation (zero foreign owned base tables in any DB).
        assert "codenexus_v2_accounts" in core_tables and "codenexus_v2_submissions" in core_tables
        assert not (core_tables & {
            "codenexus_v2_notifications", "codenexus_v2_announcements", "codenexus_v2_wrong_book",
            "codenexus_v2_learning_judgments", "codenexus_v2_assignments", "codenexus_v2_school_rosters",
        }), core_tables
        assert "codenexus_v2_community_migrations" in comm_tables and "codenexus_v2_notifications" in comm_tables
        assert not (comm_tables & {
            "codenexus_v2_accounts", "codenexus_v2_submissions", "codenexus_v2_sessions",
            "codenexus_v2_assignments", "codenexus_v2_wrong_book",
        }), comm_tables
        assert "codenexus_v2_learning_migrations" in learn_tables and "codenexus_v2_wrong_book" in learn_tables
        assert not (learn_tables & {
            "codenexus_v2_accounts", "codenexus_v2_submissions", "codenexus_v2_notifications",
            "codenexus_v2_assignments",
        }), learn_tables
        assert "codenexus_v2_teaching_migrations" in teach_tables and "codenexus_v2_assignments" in teach_tables
        assert not (teach_tables & {
            "codenexus_v2_accounts", "codenexus_v2_submissions", "codenexus_v2_notifications",
            "codenexus_v2_wrong_book",
        }), teach_tables
        print(
            f"[PASS] Phase 1: 4 physically separated logical DBs & independent migrations "
            f"(core={len(core_tables)}, community={len(comm_tables)}, learning={len(learn_tables)}, teaching={len(teach_tables)} tables)",
            flush=True,
        )

        # ── Launch all standalone services + 2 Web gateway replicas ──────────
        common_env = os.environ | {
            "CODENEXUS_SESSION_PEPPER": session_pepper,
            "CODENEXUS_ALLOW_INSECURE_COOKIE": "1",
            "CODENEXUS_REDIS_URL": redis_url,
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

        start_proc(
            "codenexus-status",
            {
                "CODENEXUS_DATABASE_URL": core_role_urls["codenexus_status"],
                "CODENEXUS_STATUS_BIND": status_addr,
                "CODENEXUS_INTERNAL_AUTH_TOKEN": tokens["internal"],
            },
            healthz_addr=status_addr,
        )
        start_proc(
            "codenexus-samples",
            {
                "CODENEXUS_DATABASE_URL": core_role_urls["codenexus_samples"],
                "CODENEXUS_SAMPLES_ADDR": samples_addr,
                "CODENEXUS_SAMPLES_TOKEN": tokens["samples"],
                "CODENEXUS_PYTHON_IMAGE": python_image_id,
            },
            port_addr=samples_addr,
        )
        events_proc = start_proc(
            "codenexus-events",
            {
                "CODENEXUS_EVENTS_DATABASE_URL": core_role_urls["codenexus_events"],
            },
        )
        start_proc(
            "codenexus-community",
            {
                "CODENEXUS_COMMUNITY_DATABASE_URL": community_role_url,
                "CODENEXUS_COMMUNITY_ADDR": community_addr,
                "CODENEXUS_COMMUNITY_TOKEN": tokens["community"],
                "CODENEXUS_CORE_AUTH_URL": origin1,
                "CODENEXUS_WEB_ORIGIN": origin1,
            },
            healthz_addr=community_addr,
        )
        start_proc(
            "codenexus-learning",
            {
                "CODENEXUS_LEARNING_DATABASE_URL": learning_role_url,
                "CODENEXUS_LEARNING_ADDR": learning_addr,
                "CODENEXUS_LEARNING_TOKEN": tokens["learning"],
                "CODENEXUS_CORE_AUTH_URL": origin1,
                "CODENEXUS_WEB_ORIGIN": origin1,
            },
            healthz_addr=learning_addr,
        )
        start_proc(
            "codenexus-teaching",
            {
                "CODENEXUS_TEACHING_DATABASE_URL": teaching_role_url,
                "CODENEXUS_TEACHING_ADDR": teaching_addr,
                "CODENEXUS_TEACHING_TOKEN": tokens["teaching"],
                "CODENEXUS_CORE_AUTH_URL": origin1,
                "CODENEXUS_WEB_ORIGIN": origin1,
            },
            healthz_addr=teaching_addr,
        )

        def start_gateway(bind_addr, origin):
            return start_proc(
                "codenexus-web",
                {
                    "CODENEXUS_DATABASE_URL": core_role_urls["codenexus_core"],
                    "CODENEXUS_WEB_BIND": bind_addr,
                    "CODENEXUS_WEB_ORIGIN": origin,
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
                },
                healthz_addr=bind_addr,
            )

        start_gateway(web1_addr, origin1)
        start_gateway(web2_addr, origin2)
        assert events_proc.poll() is None

        req1 = http_requests(web1_addr, cookie_name=COOKIE)
        req2 = http_requests(web2_addr, cookie_name=COOKIE)
        cookies = {}

        def login(uid):
            resp, _ = req1(
                "POST",
                SESSION,
                204,
                payload={"id": uid, "password": PASSWORD},
                headers={"Origin": origin1},
            )
            cookies[uid] = SimpleCookie(resp["Set-Cookie"])[COOKIE].value

        def api(gw, method, path, expected=200, *, actor=None, payload=None, extra_headers=None):
            req = req1 if gw == 1 else req2
            origin = origin1 if gw == 1 else origin2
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

        def run_worker():
            env = os.environ | {
                "CODENEXUS_DATABASE_URL": core_role_urls["codenexus_worker"],
                "CODENEXUS_PYTHON_IMAGE": python_image,
            }
            env.pop("CODENEXUS_CPP_IMAGE", None)
            subprocess.run(
                [ROOT / "target/release/codenexus-worker", "--drain"],
                cwd=ROOT,
                env=env,
                check=True,
                timeout=120,
            )

        # ── PHASE 2: End-to-End 4-DB + Redis Streams Flow & Zero-Secrets Audit ──
        for uid in (TEACHER, ALICE, BOB):
            req1("POST", REGISTER, 201, payload={"id": uid, "password": PASSWORD}, headers={"Origin": origin1})
        sql(
            "codenexus_core",
            f"UPDATE public.codenexus_v2_accounts SET role = 'teacher' WHERE id = '{TEACHER}';"
            f"INSERT INTO public.codenexus_v2_site_operators (teacher_id) VALUES ('{TEACHER}');"
            f"INSERT INTO public.codenexus_v2_school_admins (school_id, teacher_id) VALUES ('{SCHOOL}', '{TEACHER}');",
        )
        login(TEACHER)
        login(ALICE)
        login(BOB)

        # Verify /v2/ops/status reports Redis enabled.
        ops = api(1, "GET", "/v2/ops/status", 200, actor=TEACHER)
        assert ops["services"].get("redis") in ("enabled", "ok", "remote", True), ops["services"]

        # Verify direct internal auth introspection on Community service without gateway principal header!
        comm_direct = http_requests(community_addr, cookie_name=COOKIE)
        _, direct_body = comm_direct(
            "GET",
            "/v2/me/notifications",
            200,
            cookie=cookies[ALICE],
            headers={"Origin": origin1, "X-CodeNexus-Community-Token": tokens["community"]},
        )
        assert json.loads(direct_body)["unread_count"] == 0

        # Wait for Core -> Redis -> Teaching/Learning/Community account & role projections.
        wait_until(
            "Teaching school_admins projection",
            lambda: sql(
                "codenexus_teaching",
                f"SELECT count(*) FROM public.codenexus_v2_teaching_proj_school_admins WHERE school_id = '{SCHOOL}' AND teacher_id = '{TEACHER}';",
            ) == "1",
        )
        wait_until(
            "Community site_operators projection",
            lambda: sql(
                "codenexus_community",
                f"SELECT count(*) FROM public.codenexus_v2_community_proj_site_operators WHERE teacher_id = '{TEACHER}';",
            ) == "1",
        )

        # Author & publish problem with canary hidden testcase in Core DB.
        draft = {
            "title": "Cluster Plus One",
            "statement": "Read an integer x and print x + 1.",
            "difficulty": "basic",
            "tags": ["math"],
            "samples": [{"id": "s1", "input": "5\n", "expected": "6\n"}],
            "hidden_cases": [
                {"input": "5\n", "expected": "6\n"},
                {"input": f"{HIDDEN_INPUT_CANARY}\n", "expected": f"{HIDDEN_EXPECTED_CANARY}\n"},
            ],
            "limits": {"time_ms": 1500, "memory_mib": 128},
        }
        api(1, "PUT", f"/v2/teacher/problems/{PROBLEM}/draft?revision=v1", 204, actor=TEACHER, payload=draft)
        api(1, "POST", f"/v2/teacher/problems/{PROBLEM}/publish?revision=v1", 204, actor=TEACHER, payload={"visibility": "public_now"})
        api(
            1,
            "PUT",
            f"/v2/teacher/problems/{PROBLEM}/revisions/v1/reference-solutions",
            204,
            actor=TEACHER,
            payload={"references": [{"language": "python3", "source": REF_SOURCE}]},
        )

        wait_until(
            "Teaching problem_versions projection",
            lambda: sql(
                "codenexus_teaching",
                f"SELECT count(*) FROM public.codenexus_v2_teaching_proj_problem_versions WHERE problem_id = '{PROBLEM}' AND revision = 'v1';",
            ) == "1",
        )
        wait_until(
            "Learning visible_catalog projection",
            lambda: sql(
                "codenexus_learning",
                f"SELECT count(*) FROM public.codenexus_v2_learning_proj_visible_catalog WHERE problem_id = '{PROBLEM}';",
            ) == "1",
        )

        # Publish roster + assignment in Teaching DB -> verify projected into Core, Community, Learning!
        roster = api(
            1,
            "POST",
            f"/v2/schools/{SCHOOL}/rosters/2026/10",
            200,
            actor=TEACHER,
            payload={"classes": [{"label": "1", "students": [ALICE, BOB], "teachers": [TEACHER]}]},
        )
        class_id = roster["classes"][0]["class_id"]
        cls_base = f"/v2/classes/{quote(class_id, safe='')}"
        now = int(time.time())
        api(
            1,
            "POST",
            f"{cls_base}/assignments",
            201,
            actor=TEACHER,
            payload={
                "assignment_id": "asgn-mq",
                "problem_id": PROBLEM,
                "revision": "v1",
                "deadline": now + 3600,
            },
        )
        wait_until(
            "Core assignment projection",
            lambda: sql(
                "codenexus_core",
                f"SELECT count(*) FROM public.codenexus_v2_core_proj_assignments WHERE class_id = '{class_id}' AND assignment_id = 'asgn-mq';",
            ) == "1",
        )
        wait_until(
            "Learning assignment projection",
            lambda: sql(
                "codenexus_learning",
                f"SELECT count(*) FROM public.codenexus_v2_learning_proj_assignments WHERE class_id = '{class_id}' AND assignment_id = 'asgn-mq';",
            ) == "1",
        )

        # Student submits WA + AC in public practice and AC in assignment; judge with worker.
        api(
            1,
            "POST",
            SUBMIT,
            202,
            actor=ALICE,
            payload={"problem_id": PROBLEM, "revision": "v1", "language": "python3", "source": WRONG_SOURCE, "request_id": "clu-wa"},
        )
        api(
            1,
            "POST",
            SUBMIT,
            202,
            actor=ALICE,
            payload={"problem_id": PROBLEM, "revision": "v1", "language": "python3", "source": REF_SOURCE, "request_id": "clu-ac"},
        )
        asgn_sub_id = api(
            1,
            "POST",
            f"{cls_base}/assignments/asgn-mq/submissions",
            202,
            actor=ALICE,
            payload={"language": "python3", "source": REF_SOURCE},
            extra_headers={"Idempotency-Key": "clu-asgn-1"},
        )["submission_id"]
        run_worker()

        # Verify Learning receives judge events & updates wrong-book + mastery across Redis Streams!
        wb = wait_until(
            "Learning wrong-book projection",
            lambda: (
                res := api(1, "GET", "/v2/me/wrong-book", 200, actor=ALICE)
            )
            and any(e["problem_id"] == PROBLEM and e["solved_since_fail"] is True for e in res["entries"])
            and res,
        )
        assert wb["entries"][0]["problem_id"] == PROBLEM, wb
        mastery = api(1, "GET", "/v2/me/mastery", 200, actor=ALICE)
        assert mastery["solved_problems"] >= 1, mastery

        # Wait for Teaching submissions projection -> verify teacher report + post code annotation!
        wait_until(
            "Teaching assignment submission projection",
            lambda: sql(
                "codenexus_teaching",
                f"SELECT count(*) FROM public.codenexus_v2_teaching_proj_submissions WHERE id = '{asgn_sub_id}' AND result = '\"accepted\"'::jsonb;",
            ) == "1",
        )
        grade = api(1, "GET", f"{cls_base}/assignments/asgn-mq/grade", 200, actor=ALICE)
        assert grade["on_time"]["score_basis_points"] == 10000, grade

        ann_path = f"{cls_base}/assignments/asgn-mq/submissions/{quote(asgn_sub_id, safe='')}/annotations"
        api(1, "POST", ann_path, 201, actor=TEACHER, payload={"line_number": 1, "body": "Clean solution via 4-DB cluster!"})

        # Verify Teaching -> Redis `notifications` -> Community DB delivery!
        notifs = wait_until(
            "Teaching->Redis->Community annotation notification",
            lambda: (
                res := api(1, "GET", "/v2/me/notifications", 200, actor=ALICE)
            )
            and any(n["kind"] == "code_annotation" for n in res["notifications"])
            and res,
        )
        assert notifs["unread_count"] >= 1, notifs

        # Zero-secrets Redis Streams audit across all 5 streams!
        total_stream_payload = []
        for stream in STREAMS:
            raw = redis_cmd(redis_name, redis_password, "XRANGE", stream, "-", "+")
            total_stream_payload.append(raw)
            for forbidden in (
                PASSWORD,
                "$argon2",
                "password_hash",
                SOURCE_CANARY,
                HIDDEN_INPUT_CANARY,
                HIDDEN_EXPECTED_CANARY,
                cookies[ALICE],
                cookies[TEACHER],
            ):
                assert forbidden not in raw, f"SECRET LEAKED into Redis stream {stream}: found {forbidden!r}"
        assert any(s.strip() for s in total_stream_payload), "Expected non-empty Redis streams"

        # Verify codenexus-events --status reports redis_streams.
        ev_status = subprocess.run(
            [ROOT / "target/release/codenexus-events", "--status"],
            cwd=ROOT,
            env=common_env | {"CODENEXUS_EVENTS_DATABASE_URL": core_role_urls["codenexus_events"]},
            capture_output=True,
            text=True,
            check=True,
            timeout=30,
        ).stdout.strip()
        assert "redis_streams=" in ev_status and "codenexus:events:judge:len=" in ev_status, ev_status
        print("[PASS] Phase 2: 4-DB + Redis Streams end-to-end flow & zero-secrets stream audit passed", flush=True)

        # ── PHASE 3: Multi-Gateway Shared Redis Cache Coherence ──────────────
        ann_before_1 = api(1, "GET", "/v2/announcements", 200, actor=ALICE)
        ann_before_2 = api(2, "GET", "/v2/announcements", 200, actor=BOB)
        assert ann_before_1["announcements"] == [] and ann_before_2["announcements"] == []
        # Confirm Redis cache key was populated.
        cached_val = redis_cmd(redis_name, redis_password, "GET", "codenexus:cache:announcements").strip()
        assert cached_val, "Expected Redis shared cache key codenexus:cache:announcements to be populated"

        api(
            1,
            "POST",
            "/v2/ops/announcements",
            201,
            actor=TEACHER,
            payload={"title": "Cluster Live", "body": "Redis cache invalidation works across replicas.", "severity": "info"},
        )
        # Wait for Community -> Redis -> Core projection & verify Gateway 2 sees the announcement promptly!
        wait_until(
            "Core announcements projection",
            lambda: sql("codenexus_core", "SELECT count(*) FROM public.codenexus_v2_core_proj_announcements;") == "1",
        )
        ann_after_2 = wait_until(
            "Gateway 2 sees invalidated announcement immediately",
            lambda: (
                res := api(2, "GET", "/v2/announcements", 200, actor=BOB)
            )
            and any(a["title"] == "Cluster Live" for a in res["announcements"])
            and res,
            timeout=3.0,  # Strictly shorter than 5s ANN_CACHE_TTL to prove active invalidation!
        )
        assert ann_after_2["announcements"][0]["title"] == "Cluster Live"
        print("[PASS] Phase 3: multi-gateway shared Redis cache coherence & active invalidation verified", flush=True)

        # ── PHASE 4: Redis Crash & Zero-Loss / Zero-Duplicate Auto-Recovery ──
        # Create formal contest before stopping Redis.
        api(
            1,
            "POST",
            "/v2/contests",
            200,
            actor=TEACHER,
            payload={
                "contest_id": CONTEST,
                "title": "Redis Outage Resilience Cup",
                "format": "ACM",
                "starts_at": now - 60,
                "ends_at": now + 3600,
                "freeze_at": now + 1800,
                "spectator_scoreboard": True,
                "allow_hacks": True,
                "problems": [{"problem_id": PROBLEM, "revision": "v1"}],
            },
        )
        api(1, "POST", f"/v2/contests/{CONTEST}/register", 204, actor=ALICE)
        api(1, "POST", f"/v2/contests/{CONTEST}/register", 204, actor=BOB)

        # CRASH REDIS!
        docker("stop", redis_name)

        # Fail-open cache reads on BOTH gateways still succeed cleanly!
        assert api(1, "GET", "/v2/announcements", 200, actor=ALICE)["announcements"][0]["title"] == "Cluster Live"
        board_down = api(2, "GET", f"/v2/contests/{CONTEST}/scoreboard", 200, actor=BOB)
        assert len(board_down["rows"]) == 2 and all(r["solved"] == 0 for r in board_down["rows"]), board_down

        # Live contest submissions, judging, hack (Core notification outbox) + Teaching annotation while Redis is DEAD!
        alice_c_sid = api(
            1,
            "POST",
            f"/v2/contests/{CONTEST}/problems/{PROBLEM}/submissions",
            202,
            actor=ALICE,
            payload={"revision": "v1", "language": "python3", "source": BUGGY_SOURCE},
            extra_headers={"Idempotency-Key": "redis-down-alice"},
        )["submission_id"]
        bob_c_sid = api(
            2,
            "POST",
            f"/v2/contests/{CONTEST}/problems/{PROBLEM}/submissions",
            202,
            actor=BOB,
            payload={"revision": "v1", "language": "python3", "source": REF_SOURCE},
            extra_headers={"Idempotency-Key": "redis-down-bob"},
        )["submission_id"]
        run_worker()
        assert api(2, "GET", f"/v2/submissions/{quote(bob_c_sid, safe='')}/status", 200, actor=BOB)["result"] == "accepted"

        hack = api(
            1,
            "POST",
            f"/v2/contests/{CONTEST}/hacks",
            202,
            actor=BOB,
            payload={"target_submission_id": alice_c_sid, "hack_input": "7\n"},
        )
        run_worker()
        hacks = {h["id"]: h for h in api(1, "GET", f"/v2/contests/{CONTEST}/hacks", 200, actor=BOB)["hacks"]}
        assert hacks[hack["id"]]["status"] == "succeeded", hacks[hack["id"]]

        # Teaching annotation during Redis outage -> buffered in codenexus_v2_teaching_notification_outbox.
        api(1, "POST", ann_path, 201, actor=TEACHER, payload={"line_number": 2, "body": "Buffered during Redis crash!"})

        assert int(sql("codenexus_core", "SELECT count(*) FROM public.codenexus_v2_notification_outbox;")) >= 1
        assert int(sql("codenexus_core", "SELECT count(*) FROM public.codenexus_v2_outbox WHERE published_at IS NULL;")) >= 1
        assert int(sql("codenexus_teaching", "SELECT count(*) FROM public.codenexus_v2_teaching_notification_outbox;")) >= 1

        # RECOVER REDIS!
        docker("start", redis_name)
        wait_redis(redis_name, redis_password)

        # Wait for all outboxes across Core & Teaching to drain cleanly into Redis & consumers!
        wait_until(
            "Core outboxes drained after Redis recovery",
            lambda: (
                int(sql("codenexus_core", "SELECT count(*) FROM public.codenexus_v2_notification_outbox;")) == 0
                and int(sql("codenexus_core", "SELECT count(*) FROM public.codenexus_v2_outbox WHERE published_at IS NULL;")) == 0
            ),
            timeout=20.0,
        )
        wait_until(
            "Teaching notification outbox drained after Redis recovery",
            lambda: int(sql("codenexus_teaching", "SELECT count(*) FROM public.codenexus_v2_teaching_notification_outbox;")) == 0,
            timeout=20.0,
        )
        alice_after_recovery = wait_until(
            "Alice receives both hack & buffered annotation notifications",
            lambda: (
                res := api(1, "GET", "/v2/me/notifications", 200, actor=ALICE)
            )
            and any(n["kind"] == "contest_hack" for n in res["notifications"])
            and sum(1 for n in res["notifications"] if n["kind"] == "code_annotation") == 2
            and res,
            timeout=20.0,
        )
        # Confirm zero duplicate notifications!
        ann_notifs = [n for n in alice_after_recovery["notifications"] if n["kind"] == "code_annotation"]
        assert len(ann_notifs) == 2, ann_notifs
        hack_notifs = [n for n in alice_after_recovery["notifications"] if n["kind"] == "contest_hack"]
        assert len(hack_notifs) == 1, hack_notifs
        # Confirm Learning received Bob's contest judgment with zero duplicates.
        wait_until(
            "Learning receives Bob's contest judgment",
            lambda: sql(
                "codenexus_learning",
                f"SELECT verdict FROM public.codenexus_v2_learning_judgments WHERE submission_id = '{bob_c_sid}';",
            ) == "accepted",
            timeout=20.0,
        )
        print("[PASS] Phase 4: Redis crash & auto-recovery verified (fail-open cache + zero-loss, zero-duplicate drain)", flush=True)

        # ── PHASE 5: Simultaneous 3-Domain-DB Outage (A3 at Physical DB Boundary) ──
        for db, role in (
            ("codenexus_community", "codenexus_community"),
            ("codenexus_learning", "codenexus_learning"),
            ("codenexus_teaching", "codenexus_teaching"),
        ):
            sql("postgres", f"REVOKE CONNECT ON DATABASE {db} FROM PUBLIC, {role};")
            sql(
                "postgres",
                f"SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = '{db}' AND pid <> pg_backend_pid();",
            )

        try:
            # Verify all 3 non-core domain endpoints fail cleanly (500/503) while Core stays 100% healthy!
            for path in ("/v2/me/notifications", "/v2/me/wrong-book", f"{cls_base}/tiers"):
                with closing(HTTPConnection(web1_addr, timeout=15)) as conn:
                    conn.request(
                        "GET",
                        path,
                        headers={"Origin": origin1, "Cookie": f"{COOKIE}={cookies[ALICE]}"},
                    )
                    resp = conn.getresponse()
                    resp.read()
                    assert resp.status in (500, 502, 503), (path, resp.status)

            # Formal contest continuity + sample run + existing assignment submission strictly on codenexus_core DB!
            sample_res = api(
                1,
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

            # Student can STILL submit to an existing assignment even while codenexus_teaching DB is completely down!
            asgn_outage_sid = api(
                1,
                "POST",
                f"{cls_base}/assignments/asgn-mq/submissions",
                202,
                actor=BOB,
                payload={"language": "python3", "source": REF_SOURCE},
                extra_headers={"Idempotency-Key": "clu-asgn-outage"},
            )["submission_id"]
            contest_outage_sid = api(
                2,
                "POST",
                f"/v2/contests/{CONTEST}/problems/{PROBLEM}/submissions",
                202,
                actor=BOB,
                payload={"revision": "v1", "language": "python3", "source": REF_SOURCE},
                extra_headers={"Idempotency-Key": "clu-contest-outage"},
            )["submission_id"]
            run_worker()
            assert api(1, "GET", f"/v2/submissions/{quote(asgn_outage_sid, safe='')}/status", 200, actor=BOB)["result"] == "accepted"
            assert api(2, "GET", f"/v2/submissions/{quote(contest_outage_sid, safe='')}/status", 200, actor=BOB)["result"] == "accepted"
            board = api(2, "GET", f"/v2/contests/{CONTEST}/scoreboard", 200, actor=BOB)
            assert any(r["learner_id"] == BOB and r["solved"] == 1 for r in board["rows"]), board
            print("[PASS] Phase 5: simultaneous 3-domain-DB outage survival (formal contest + assignment submit 100% intact)", flush=True)
        finally:
            for db, role in (
                ("codenexus_community", "codenexus_community"),
                ("codenexus_learning", "codenexus_learning"),
                ("codenexus_teaching", "codenexus_teaching"),
            ):
                sql("postgres", f"GRANT CONNECT ON DATABASE {db} TO {role};")

        # ── PHASE 6: Independent Per-Domain Backup & Verified Single-Domain Restore ──
        if shutil.which("pg_dump") and shutil.which("pg_restore"):
            backup_dir = Path(tempfile.mkdtemp(prefix="codenexus-4db-backup-"))
            stack.callback(shutil.rmtree, backup_dir, True)
            # Include a literal matching the PG17 header and enough COPY data to
            # truncate the archive after its TOC during the recovery drill.
            sql("codenexus_teaching", """
                CREATE TABLE public.restore_markers (value text);
                INSERT INTO public.restore_markers VALUES ('SET transaction_timeout = 0;');
                INSERT INTO public.restore_markers SELECT i::text FROM generate_series(1, 50000) AS i;
            """)
            backup_env = os.environ | {
                "CODENEXUS_DATABASE_URL": admin_urls["codenexus_core"],
                "CODENEXUS_COMMUNITY_DATABASE_URL": admin_urls["codenexus_community"],
                "CODENEXUS_LEARNING_DATABASE_URL": admin_urls["codenexus_learning"],
                "CODENEXUS_TEACHING_DATABASE_URL": admin_urls["codenexus_teaching"],
            }
            subprocess.run(
                [str(ROOT / "scripts/backup_postgres.sh"), "--all-domains", str(backup_dir)],
                cwd=ROOT,
                env=backup_env,
                check=True,
                timeout=120,
            )
            assert all(path.stat().st_mode & 0o077 == 0 for path in backup_dir.iterdir())
            manifests = list(backup_dir.glob("MANIFEST-*.txt"))
            assert len(manifests) == 1, manifests
            for d in ("core", "community", "learning", "teaching"):
                latest = (backup_dir / f"LATEST-{d}").read_text().strip()
                dump_path = backup_dir / latest
                assert dump_path.exists() and (backup_dir / f"{latest}.sha256").exists(), latest

            teaching_dump = backup_dir / (backup_dir / "LATEST-teaching").read_text().strip()
            subprocess.run(
                [str(ROOT / "scripts/restore_postgres.sh"), "--domain", "teaching", str(teaching_dump), "--dry-run"],
                cwd=ROOT,
                env=backup_env,
                check=True,
                timeout=60,
            )
            subprocess.run(
                [str(ROOT / "scripts/restore_postgres.sh"), "--domain", "teaching", str(teaching_dump), "--yes"],
                cwd=ROOT,
                env=os.environ | {"CODENEXUS_TEACHING_DATABASE_URL": restore_check_url},
                check=True,
                timeout=120,
            )
            restored_asgns = int(sql("codenexus_teaching_restore_check", "SELECT count(*) FROM public.codenexus_v2_assignments;"))
            restored_anns = int(sql("codenexus_teaching_restore_check", "SELECT count(*) FROM public.codenexus_v2_code_annotations;"))
            assert restored_asgns == 1 and restored_anns == 2, (restored_asgns, restored_anns)
            # An incomplete archive can have a readable TOC. A decoding failure
            # must leave the previous recovery point and its data intact.
            check_db = "codenexus_teaching_restore_check"
            assert sql(check_db, "SELECT count(*) FROM public.restore_markers;") == "50001"
            sql(check_db, "INSERT INTO public.restore_markers VALUES ('keep');")
            broken = backup_dir / "incomplete.dump"
            shutil.copyfile(teaching_dump, broken)
            restore_args = [str(ROOT / "scripts/restore_postgres.sh"), "--domain", "teaching", str(broken), "--yes"]
            restore_env = os.environ | {"CODENEXUS_TEACHING_DATABASE_URL": restore_check_url}

            def expect_rejected():
                result = subprocess.run(restore_args, cwd=ROOT, env=restore_env, timeout=60, capture_output=True)
                assert result.returncode != 0, "invalid backup was accepted"
                assert sql(check_db, "SELECT count(*) FROM public.restore_markers WHERE value='keep';") == "1"

            expect_rejected()  # Missing checksum
            checksum = backup_dir / "incomplete.dump.sha256"
            core_file = (backup_dir / "LATEST-core").read_text().strip()
            shutil.copyfile(backup_dir / f"{core_file}.sha256", checksum)
            expect_rejected()  # A valid checksum belonging to a different archive
            with broken.open("r+b") as archive:
                archive.truncate(broken.stat().st_size - 4096)
            subprocess.run(["pg_restore", "--list", broken], stdout=subprocess.DEVNULL, check=True, timeout=30)
            checksum.write_text(hashlib.sha256(broken.read_bytes()).hexdigest() + "  incomplete.dump")
            expect_rejected()  # Correct checksum and readable TOC, incomplete COPY data
            subprocess.run(
                [ROOT / "target/release/codenexus-teaching", "--migrate"],
                cwd=ROOT, env=restore_env, check=True, timeout=60,
            )
            assert sql(check_db, "SELECT has_table_privilege('codenexus_teaching', 'public.codenexus_v2_assignments', 'INSERT');") == "t"
            print("[PASS] Phase 6: independent 4-domain backup (--all-domains) & isolated Teaching restore verified", flush=True)
        else:
            raise RuntimeError("pg_dump and pg_restore are required to verify Phase 6 backup/restore")

        print("CLUSTER_MQ_4DB_OK", flush=True)


if __name__ == "__main__":
    main()
