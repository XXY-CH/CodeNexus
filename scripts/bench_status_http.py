#!/usr/bin/env python3
"""Verify authenticated status polling on temporary loopback HTTP and PostgreSQL instances."""

import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
import uuid


ROOT = Path(__file__).resolve().parents[1]


def docker(*args, **kwargs):
    return subprocess.run(
        ["docker", *args], check=True, text=True, capture_output=True, timeout=60, **kwargs
    ).stdout.strip()


def seed(container, count):
    docker("exec", "-i", container, "psql", "-X", "-U", "postgres", "-d", "bench",
           "-v", "ON_ERROR_STOP=1", input=f"""
BEGIN;
INSERT INTO public.codenexus_v2_problem_versions (problem_id, revision, cases)
VALUES ('bench-problem', 'r1', '[]');
INSERT INTO public.codenexus_v2_accounts (id, role, password_hash)
SELECT 'bench-student-' || i, 'student', 'bench-session-only'
FROM generate_series(1, {count}) AS i;
INSERT INTO public.codenexus_v2_sessions (token_digest, account_id, expires_at)
SELECT sha256(decode(lpad(to_hex(i), 64, '0'), 'hex')),
    'bench-student-' || i, statement_timestamp() + INTERVAL '12 hours'
FROM generate_series(1, {count}) AS i;
INSERT INTO public.codenexus_v2_submissions (id, learner_id, problem_id, revision, received_at, source, language)
SELECT 'bench-sub-' || i, 'bench-student-' || i, 'bench-problem', 'r1', 0,
    convert_to('fixture', 'UTF8'), CASE WHEN i % 2 = 0 THEN 'python3' ELSE 'cpp' END
FROM generate_series(1, {count}) AS i;
INSERT INTO public.codenexus_v2_tasks (submission_id, attempt, lease_until, result)
SELECT 'bench-sub-' || i, (i % 3 != 0)::integer,
    CASE WHEN i % 3 = 1 THEN statement_timestamp() + INTERVAL '12 hours' END,
    CASE WHEN i % 3 = 2 THEN '"accepted"'::jsonb END
FROM generate_series(1, {count}) AS i WHERE i % 2 = 0;
INSERT INTO public.codenexus_v2_cpp_tasks (submission_id, attempt, lease_until, result)
SELECT 'bench-sub-' || i, (i % 3 != 0)::integer,
    CASE WHEN i % 3 = 1 THEN statement_timestamp() + INTERVAL '12 hours' END,
    CASE WHEN i % 3 = 2 THEN '"accepted"'::jsonb END
FROM generate_series(1, {count}) AS i WHERE i % 2 = 1;
COMMIT;
ANALYZE;
""")


def wait_database(container):
    deadline = time.monotonic() + 30
    while True:
        try:
            docker("exec", container, "pg_isready", "-h", "127.0.0.1", "-U", "postgres", "-d", "bench")
            return
        except subprocess.CalledProcessError:
            if time.monotonic() >= deadline:
                raise RuntimeError("temporary PostgreSQL did not become ready") from None
            time.sleep(0.2)


def wait_server(process, binds):
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    deadline = time.monotonic() + 30
    for bind in binds:
        while True:
            try:
                with opener.open(f"http://{bind}/healthz", timeout=1) as response:
                    if response.status == 200:
                        break
            except (OSError, urllib.error.URLError):
                pass
            if time.monotonic() >= deadline or process.poll() is not None:
                raise RuntimeError("status service did not become ready")
            time.sleep(0.1)


def loopback_binds():
    with ExitStack() as stack:
        sockets = [stack.enter_context(socket.socket()) for _ in range(8)]
        for sock in sockets:
            sock.bind(("127.0.0.1", 0))
        return [f"127.0.0.1:{sock.getsockname()[1]}" for sock in sockets]


def stop_process(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/codenexus-status")
    parser.add_argument("--postgres-image", default="public.ecr.aws/docker/library/postgres:16-alpine")
    parser.add_argument("--connections", type=int, nargs="+", default=[300, 30_000])
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--sustained-reads", type=int, default=50)
    parser.add_argument("--poll-rounds", type=int, default=24,
                        help="staggered polls per client at 2.5-second intervals on the largest cohort")
    parser.add_argument("--workers", type=int, default=4)
    parser.add_argument("--batch", type=int, default=256)
    parser.add_argument("--queue", type=int, default=40_000)
    args = parser.parse_args()
    if min(args.connections) < 2 or min(args.rounds, args.workers, args.batch, args.queue) < 1:
        parser.error("use at least two connections and positive rounds, workers, batch, and queue")
    if min(args.sustained_reads, args.poll_rounds) < 0:
        parser.error("sustained reads and poll rounds must be nonnegative")
    binary = args.binary.resolve(strict=True)
    if shutil.which("go") is None:
        parser.error("Go is required to build the HTTP client")
    container = f"codenexus-status-bench-{uuid.uuid4().hex[:12]}"
    with ExitStack() as stack:
        temporary = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="codenexus-status-")))
        client = temporary / "client"
        subprocess.run(["go", "build", "-o", str(client), str(ROOT / "scripts/bench_status_http.go")],
                       check=True, timeout=60)
        stack.callback(subprocess.run, ["docker", "rm", "-f", container],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=30)
        password = uuid.uuid4().hex
        docker("run", "--detach", "--rm", "--pull=never", "--name", container,
               "--publish", "127.0.0.1::5432", "--env", "POSTGRES_PASSWORD",
               "--env", "POSTGRES_DB=bench", args.postgres_image,
               env=os.environ | {"POSTGRES_PASSWORD": password})
        wait_database(container)
        for name in ("schema.sql", "contest_scoreboard.sql", "accounts.sql", "school.sql"):
            docker("exec", "-i", container, "psql", "-X", "-U", "postgres", "-d", "bench",
                   "-v", "ON_ERROR_STOP=1", input=(ROOT / "src/runtime" / name).read_text())
        seed(container, max(args.connections))
        port = docker("port", container, "5432/tcp").rsplit(":", 1)[-1]
        binds = loopback_binds()
        env = os.environ | {
            "CODENEXUS_DATABASE_URL": f"postgres://postgres:{password}@127.0.0.1:{port}/bench",
            "CODENEXUS_STATUS_BIND": ",".join(binds),
            "CODENEXUS_POLL_WORKERS": str(args.workers),
            "CODENEXUS_POLL_BATCH": str(args.batch),
            "CODENEXUS_POLL_QUEUE": str(args.queue),
        }
        with subprocess.Popen([binary], env=env) as server:
            try:
                wait_server(server, binds)
                print(json.dumps({"phase": "config", "postgres_image": args.postgres_image,
                                  "postgres_version": docker("exec", container, "postgres", "--version"),
                                  "host_cpus": os.cpu_count(),
                                  "docker_cpus": int(docker("info", "--format", "{{.NCPU}}")),
                                  "listeners": len(binds), "workers": args.workers,
                                  "batch": args.batch, "queue": args.queue}), flush=True)
                for count in args.connections:
                    sustained = args.sustained_reads if count <= 300 else 0
                    poll_rounds = args.poll_rounds if count == max(args.connections) else 0
                    subprocess.run([client, "--binds", ",".join(binds), "--connections", str(count),
                                    "--rounds", str(args.rounds), "--sustained", str(sustained),
                                    "--poll-rounds", str(poll_rounds)],
                                   check=True, timeout=300 + 2.5 * poll_rounds)
            finally:
                stop_process(server)


if __name__ == "__main__":
    main()
