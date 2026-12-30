#!/usr/bin/env python3
"""Run the deterministic backend acceptance gate.

--quick checks migrations, judge/outbox behavior, Learning service modes, and
the Community, Learning, Teaching, AI and Analysis services. --full adds the
isolated nine-language Compose API contract. Every subprocess has a finite
timeout.
"""

import argparse
from contextlib import contextmanager
import os
from pathlib import Path
import shutil
import socket
import secrets
import subprocess
import sys
import tempfile
import time
from urllib.parse import quote, urlsplit
import uuid

from practice_fixture import practice_fixture

ROOT = Path(__file__).resolve().parents[1]
PYTHON = sys.executable

CORE_SUITES = (
    "outbox_delivery",
    "learning_rejudge",
    "judge_operations",
    "judge_corrections",
)
MIGRATION_HISTORY = (
    "1|baseline",
    "2|outbox",
    "3|draft_languages",
    "4|first_login",
    "5|ai_quota",
    "6|learning_judgments",
    "7|service_database_roles",
    "8|core_runtime_roles",
    "9|strict_table_ownership",
)
SERVICE_SUITES = (
    ("Community service", "verify_community.py"),
    ("Learning remote/off/disconnect", "verify_learning.py"),
    ("Teaching service", "verify_teaching.py"),
    ("Events status/prune", "verify_events.py"),
    ("AI service", "verify_ai_service.py"),
    ("Analysis service", "verify_analysis.py"),
    ("Formal contest outage survival (A3)", "verify_contest_survival.py"),
)


def run(label, command, *, env=None, timeout=600):
    started = time.monotonic()
    print(f"[RUN] {label}", flush=True)
    try:
        subprocess.run(command, cwd=ROOT, env=env, check=True, timeout=timeout)
    except subprocess.CalledProcessError as error:
        print(f"[FAIL] {label} (exit status {error.returncode})", file=sys.stderr, flush=True)
        raise
    print(f"[PASS] {label} ({time.monotonic() - started:.1f}s)", flush=True)


def run_input(label, command, input_text, *, env, timeout=60):
    started = time.monotonic()
    print(f"[RUN] {label}", flush=True)
    subprocess.run(
        command, cwd=ROOT, env=env, input=input_text, text=True,
        check=True, timeout=timeout,
    )
    print(f"[PASS] {label} ({time.monotonic() - started:.1f}s)", flush=True)


def verify_migrations():
    with practice_fixture() as (_, database_url, _address, sql):
        history = sql("""
            SELECT version || '|' || name
            FROM public.codenexus_v2_schema_migrations ORDER BY version;
        """).splitlines()
        assert history == list(MIGRATION_HISTORY), history
        subprocess.run(
            [ROOT / "target/release/codenexus-init"],
            cwd=ROOT,
            env=os.environ | {"CODENEXUS_DATABASE_URL": database_url},
            check=True,
            timeout=60,
        )
        repeated = sql("""
            SELECT version || '|' || name
            FROM public.codenexus_v2_schema_migrations ORDER BY version;
        """).splitlines()
        assert repeated == history, repeated
    print("[PASS] migrations 1..9 apply in order and reapply idempotently", flush=True)


def verify_service_database_roles():
    role_names = (
        "codenexus_core", "codenexus_web", "codenexus_worker", "codenexus_status", "codenexus_samples",
        "codenexus_community", "codenexus_learning", "codenexus_teaching", "codenexus_events",
    )
    with practice_fixture() as (_, database_url, _address, sql):
        role_passwords = {role: secrets.token_urlsafe(32) for role in role_names}
        statements = ["CREATE ROLE codenexus NOLOGIN"]
        statements.extend(
            f"CREATE ROLE {role} WITH LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE PASSWORD '{password}'"
            for role, password in role_passwords.items()
        )
        roles = ", ".join(role_names)
        statements.extend((
            f"GRANT ALL PRIVILEGES ON ALL TABLES IN SCHEMA public TO {roles}",
            f"GRANT ALL PRIVILEGES ON ALL SEQUENCES IN SCHEMA public TO {roles}",
            f"ALTER DEFAULT PRIVILEGES FOR ROLE codenexus IN SCHEMA public GRANT ALL ON TABLES TO {roles}",
            f"ALTER DEFAULT PRIVILEGES FOR ROLE codenexus IN SCHEMA public GRANT ALL ON SEQUENCES TO {roles}",
            "REVOKE CREATE ON SCHEMA public FROM PUBLIC",
        ))
        statements.append("DELETE FROM public.codenexus_v2_schema_migrations WHERE version IN (7, 8, 9)")
        sql(";\n".join(statements) + ";")
        subprocess.run(
            [ROOT / "target/release/codenexus-init"],
            cwd=ROOT,
            env=os.environ | {"CODENEXUS_DATABASE_URL": database_url},
            check=True,
            timeout=60,
        )
        parsed = urlsplit(database_url)
        host = parsed.hostname or "127.0.0.1"
        port = parsed.port or 5432
        database_name = parsed.path.lstrip("/")
        test_env = os.environ | {
            "CODENEXUS_TEST_DATABASE_ADMIN_URL": database_url,
            "CODENEXUS_CORE_DATABASE_URL": (
                f"postgresql://codenexus_core:{quote(role_passwords['codenexus_core'], safe='')}@{host}:{port}/{database_name}"
            ),
            "CODENEXUS_WEB_DATABASE_URL": (
                f"postgresql://codenexus_web:{quote(role_passwords['codenexus_web'], safe='')}@{host}:{port}/{database_name}"
            ),
            "CODENEXUS_WORKER_DATABASE_URL": (
                f"postgresql://codenexus_worker:{quote(role_passwords['codenexus_worker'], safe='')}@{host}:{port}/{database_name}"
            ),
            "CODENEXUS_STATUS_DATABASE_URL": (
                f"postgresql://codenexus_status:{quote(role_passwords['codenexus_status'], safe='')}@{host}:{port}/{database_name}"
            ),
            "CODENEXUS_SAMPLES_DATABASE_URL": (
                f"postgresql://codenexus_samples:{quote(role_passwords['codenexus_samples'], safe='')}@{host}:{port}/{database_name}"
            ),
            "CODENEXUS_COMMUNITY_DATABASE_URL": (
                f"postgresql://codenexus_community:{quote(role_passwords['codenexus_community'], safe='')}@{host}:{port}/{database_name}"
            ),
            "CODENEXUS_LEARNING_DATABASE_URL": (
                f"postgresql://codenexus_learning:{quote(role_passwords['codenexus_learning'], safe='')}@{host}:{port}/{database_name}"
            ),
            "CODENEXUS_TEACHING_DATABASE_URL": (
                f"postgresql://codenexus_teaching:{quote(role_passwords['codenexus_teaching'], safe='')}@{host}:{port}/{database_name}"
            ),
            "CODENEXUS_EVENTS_DATABASE_URL": (
                f"postgresql://codenexus_events:{quote(role_passwords['codenexus_events'], safe='')}@{host}:{port}/{database_name}"
            ),
        }
        run(
            "service_database_roles runtime permissions and failure isolation",
            ["cargo", "test", "--release", "--locked", "--test", "service_database_roles", "--", "--ignored"],
            env=test_env,
            timeout=900,
        )


def native_configuration(require_native):
    nsjail = os.environ.get("CODENEXUS_NSJAIL") or shutil.which("nsjail")
    required = ["CODENEXUS_NATIVE_ROOTFS", "CODENEXUS_CGROUP_ROOT", "PGUSER", "PGPASSWORD"]
    if require_native:
        required.append("CODENEXUS_NATIVE_GCC_ROOTFS")
    missing = []
    if sys.platform != "linux":
        missing.append("Linux")
    if not nsjail:
        missing.append("nsjail")
    missing.extend(key for key in required if not os.environ.get(key))
    return nsjail, missing


def verify_native(require_native):
    nsjail, missing = native_configuration(require_native)
    if missing:
        message = "native nsjail unavailable: " + ", ".join(missing)
        if require_native:
            raise RuntimeError("[FAIL] --require-native " + message)
        print("[SKIP] native nsjail: " + ", ".join(missing), flush=True)
        return False
    env = os.environ | {"CODENEXUS_NSJAIL": nsjail}
    for key in (
        "CODENEXUS_NATIVE_JAVA_ROOTFS",
        "CODENEXUS_NATIVE_RUST_ROOTFS",
        "CODENEXUS_NATIVE_GO_ROOTFS",
        "CODENEXUS_NATIVE_NODE_ROOTFS",
        "CODENEXUS_NATIVE_PYPY_ROOTFS",
    ):
        env.pop(key, None)
    run("native nsjail worker", [PYTHON, "scripts/verify_native.py"], env=env, timeout=900)
    if not os.environ.get("CODENEXUS_NATIVE_GCC_ROOTFS"):
        print("[SKIP] native GCC C11/C++17/C++20: CODENEXUS_NATIVE_GCC_ROOTFS is not configured", flush=True)
        return False
    print("[INFO] Native scope passed: Python and GCC C11/C++17/C++20. "
          "Java, Rust, Go, Node.js and PyPy are out of scope.", flush=True)
    return True


def free_port():
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        return listener.getsockname()[1]


@contextmanager
def isolated_compose():
    project = "codenexus-backend-" + uuid.uuid4().hex[:12]
    port = free_port()
    env_dir = Path(tempfile.mkdtemp(prefix="codenexus-backend-"))
    env_path = env_dir / ".env"
    env = os.environ | {"COMPOSE_PROJECT_NAME": project, "CODENEXUS_PORT": str(port)}
    try:
        run("prepare isolated Compose environment",
            [PYTHON, "scripts/prepare_compose.py", "--env-file", str(env_path)],
            env=env, timeout=900)
        env.update(
            line.split("=", 1)
            for line in env_path.read_text().splitlines()
            if "=" in line
        )
        env["COMPOSE_PROJECT_NAME"] = project
        env["CODENEXUS_PORT"] = str(port)
        compose = ["docker", "compose", "--project-name", project]
        run("build isolated Compose init", compose + ["build", "init"], env=env, timeout=900)
        run("start isolated Compose PostgreSQL",
            compose + ["up", "-d", "--wait", "--wait-timeout", "90", "postgres"],
            env=env, timeout=180)
        roles = (
            ("codenexus_core", "CODENEXUS_CORE_DB_PASSWORD"),
            ("codenexus_web", "CODENEXUS_WEB_DB_PASSWORD"),
            ("codenexus_worker", "CODENEXUS_WORKER_DB_PASSWORD"),
            ("codenexus_status", "CODENEXUS_STATUS_DB_PASSWORD"),
            ("codenexus_samples", "CODENEXUS_SAMPLES_DB_PASSWORD"),
            ("codenexus_community", "CODENEXUS_COMMUNITY_DB_PASSWORD"),
            ("codenexus_learning", "CODENEXUS_LEARNING_DB_PASSWORD"),
            ("codenexus_teaching", "CODENEXUS_TEACHING_DB_PASSWORD"),
            ("codenexus_events", "CODENEXUS_EVENTS_DB_PASSWORD"),
        )
        role_sql = "\n".join(
            f"CREATE ROLE {role} WITH LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE PASSWORD '{env[password_key]}';"
            for role, password_key in roles
        ) + "\nREVOKE CREATE ON SCHEMA public FROM PUBLIC;\n"
        run_input(
            "create isolated runtime database roles",
            compose + ["exec", "-T", "postgres", "psql", "-X", "-v", "ON_ERROR_STOP=1", "-U", "codenexus", "-d", "codenexus"],
            role_sql,
            env=env,
        )
        run("apply schema and service-role migration to isolated database",
            compose + ["run", "--rm", "--no-deps", "init"], env=env, timeout=120)
        run("start isolated Compose gateway, Samples and worker",
            compose + ["up", "-d", "--no-build", "--no-deps", "--wait", "--wait-timeout", "90",
                       "web", "status", "samples", "worker"],
            env=env, timeout=180)
        yield env, f"http://127.0.0.1:{port}"
    finally:
        try:
            if env_path.exists() and env_path.stat().st_size:
                cleanup_env = env | dict(
                    line.split("=", 1) for line in env_path.read_text().splitlines() if "=" in line
                )
                cleanup_env["COMPOSE_PROJECT_NAME"] = project
                cleanup = subprocess.run(
                    ["docker", "compose", "--project-name", project, "down", "--volumes", "--remove-orphans"],
                    cwd=ROOT, env=cleanup_env, check=False, timeout=180,
                    capture_output=True, text=True,
                )
                if cleanup.returncode:
                    print(f"[WARN] owned Compose project cleanup exited {cleanup.returncode}: {project}",
                          file=sys.stderr, flush=True)
        except (OSError, subprocess.TimeoutExpired):
            print(f"[WARN] cleanup timed out for owned Compose project {project}", file=sys.stderr, flush=True)
        finally:
            env_path.unlink(missing_ok=True)
            env_dir.rmdir()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--quick", action="store_true", help="run deterministic service and judge contracts")
    mode.add_argument("--full", action="store_true", help="also run all nine Docker language API contracts")
    parser.add_argument("--require-native", action="store_true",
                        help="fail unless Linux nsjail, Python/GCC rootfs, cgroup and PostgreSQL are configured")
    args = parser.parse_args()
    started = time.monotonic()
    if args.require_native:
        _, missing = native_configuration(True)
        if missing:
            raise RuntimeError("[FAIL] --require-native missing " + ", ".join(missing))

    verify_migrations()
    verify_service_database_roles()
    for suite in CORE_SUITES:
        run(f"core {suite}", [PYTHON, "scripts/verify_core.py", "--only", suite], timeout=900)
    for label, script in SERVICE_SUITES:
        run(label, [PYTHON, "scripts/" + script], timeout=900)
    native_passed = verify_native(args.require_native)

    if args.full:
        with isolated_compose() as (env, origin):
            run("Docker nine-language IDE/API contract",
                [PYTHON, "scripts/verify_compose.py", "--origin", origin, "--timeout", "150"],
                env=env, timeout=1800)
    else:
        print("[INFO] Docker nine-language IDE/API contract is selected by --full", flush=True)

    elapsed = time.monotonic() - started
    selected_mode = "full" if args.full else "quick"
    if native_passed:
        print(f"[PASS] Backend acceptance completed in {elapsed:.1f}s ({selected_mode}, native required check passed).",
              flush=True)
    else:
        print(f"[INCOMPLETE] Hosted backend suites finished in {elapsed:.1f}s ({selected_mode}); "
              "native remains a separate required check.", flush=True)


if __name__ == "__main__":
    try:
        main()
    except subprocess.TimeoutExpired as error:
        print(f"[FAIL] timed out after {error.timeout}s: {error.cmd}", file=sys.stderr)
        raise SystemExit(1)
