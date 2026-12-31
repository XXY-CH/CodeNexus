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


def seed(container, count, mixed=False):
    # In mixed mode the live Python worker consumes the measured submissions.
    # Keep the fixed HTTP verification records on the inactive C++ queue.
    language = "'cpp'" if mixed else "CASE WHEN i % 2 = 0 THEN 'python3' ELSE 'cpp' END"
    python_rows = "false" if mixed else "i % 2 = 0"
    cpp_rows = "true" if mixed else "i % 2 = 1"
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
    convert_to('fixture', 'UTF8'), {language}
FROM generate_series(1, {count}) AS i;
INSERT INTO public.codenexus_v2_tasks (submission_id, attempt, lease_until, result)
SELECT 'bench-sub-' || i, (i % 3 != 0)::integer,
    CASE WHEN i % 3 = 1 THEN statement_timestamp() + INTERVAL '12 hours' END,
    CASE WHEN i % 3 = 2 THEN '"accepted"'::jsonb END
FROM generate_series(1, {count}) AS i WHERE {python_rows};
INSERT INTO public.codenexus_v2_cpp_tasks (submission_id, attempt, lease_until, result)
SELECT 'bench-sub-' || i, (i % 3 != 0)::integer,
    CASE WHEN i % 3 = 1 THEN statement_timestamp() + INTERVAL '12 hours' END,
    CASE WHEN i % 3 = 2 THEN '"accepted"'::jsonb END
FROM generate_series(1, {count}) AS i WHERE {cpp_rows};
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


def wait_server(process, binds, *, headers=None):
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    deadline = time.monotonic() + 30
    for bind in binds:
        request = urllib.request.Request(f"http://{bind}/healthz", headers=headers or {})
        while True:
            try:
                with opener.open(request, timeout=1) as response:
                    if response.status == 200:
                        break
            except (OSError, urllib.error.URLError):
                pass
            if time.monotonic() >= deadline or process.poll() is not None:
                raise RuntimeError("status service did not become ready")
            time.sleep(0.1)


def loopback_binds(count=8):
    with ExitStack() as stack:
        sockets = [stack.enter_context(socket.socket()) for _ in range(count)]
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
    parser.add_argument("--mixed", action="store_true", help="run concurrent classroom, contest and Python judging workload during the polling interval")
    parser.add_argument("--web", action="store_true",
                        help="poll through eight local codenexus-web gateways using browser session cookies")
    parser.add_argument("--web-poll-upstream", type=int,
                        help="override each gateway's poll request budget (default: use the gateway setting)")
    parser.add_argument("--worker-binary", type=Path, default=ROOT / "target/release/codenexus-worker")
    parser.add_argument("--python-image", default="public.ecr.aws/docker/library/python:3.12-alpine")
    parser.add_argument("--judge-workers", type=int, default=4, choices=range(1, 65), metavar="1..64")
    args = parser.parse_args()
    if args.mixed and (len(args.connections) != 1 or args.poll_rounds < 1):
        parser.error("mixed load needs one connection count and positive poll rounds")
    if args.mixed and args.web:
        parser.error("web and mixed modes are measured separately")
    if args.web_poll_upstream is not None and (not args.web or not 1 <= args.web_poll_upstream <= 100_000):
        parser.error("--web-poll-upstream requires --web and a budget of 1..100000")
    if min(args.connections) < 2 or min(args.workers, args.batch, args.queue) < 1:
        parser.error("use at least two connections and positive workers, batch, and queue")
    if min(args.rounds, args.sustained_reads, args.poll_rounds) < 0:
        parser.error("rounds, sustained reads, and poll rounds must be nonnegative")
    if args.rounds == 0 and any(
        not ((count <= 300 and args.sustained_reads) or
             (count == max(args.connections) and args.poll_rounds))
        for count in args.connections
    ):
        parser.error("each cohort needs at least one measured phase")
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
               *(["-c", "track_commit_timestamp=on"] if args.mixed else []),
               env=os.environ | {"POSTGRES_PASSWORD": password})
        wait_database(container)
        port = docker("port", container, "5432/tcp").rsplit(":", 1)[-1]
        subprocess.run([ROOT / "target/release/codenexus-init"], check=True,
                       env=os.environ | {"CODENEXUS_DATABASE_URL": f"postgres://postgres:{password}@127.0.0.1:{port}/bench"})
        seed(container, max(args.connections), mixed=args.mixed)
        addresses = loopback_binds(16 if args.web else 8)
        binds, web_binds = addresses[:8], addresses[8:]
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
                if args.web:
                    web_env = {key: value for key, value in env.items()
                               if not key.startswith("CODENEXUS_WEB_")}
                    web_env.update({
                        "CODENEXUS_WEB_STATIC_DIR": str(ROOT / "prototype"),
                        "CODENEXUS_WEB_POLL_RATE": "24000",
                        "CODENEXUS_WEB_POLL_BURST": "32000",
                    })
                    if args.web_poll_upstream is not None:
                        web_env["CODENEXUS_WEB_POLL_UPSTREAM"] = str(args.web_poll_upstream)
                    for address, upstream in zip(web_binds, binds, strict=True):
                        gateway = subprocess.Popen([ROOT / "target/release/codenexus-web"], cwd=ROOT,
                            env=web_env | {
                                "CODENEXUS_WEB_BIND": address,
                                "CODENEXUS_WEB_ORIGIN": f"http://{address}",
                                "CODENEXUS_WEB_UPSTREAM": upstream,
                            })
                        stack.callback(stop_process, gateway)
                        wait_server(gateway, [address])
                if args.mixed:
                    env.update({
                        "CODENEXUS_TEST_DATABASE_URL": env["CODENEXUS_DATABASE_URL"],
                        "CODENEXUS_WORKER_CONCURRENCY": str(args.judge_workers),
                        **{f"CN_MIXED_{s.upper()}": str(temporary / s) for s in ("start", "stop", "ready")},
                    })
                    env.pop("CODENEXUS_CPP_IMAGE", None)
                    # The background status fixtures must stay on the inactive C++ queue.
                    if env.get("CODENEXUS_JUDGE_BACKEND", "nsjail") == "docker":
                        env["CODENEXUS_PYTHON_IMAGE"] = docker("image", "inspect", "--format", "{{.Id}}", args.python_image)
                    else:
                        env.pop("CODENEXUS_NATIVE_GCC_ROOTFS", None)
                        env.pop("CODENEXUS_NATIVE_FULL_ROOTFS", None)
                    worker = subprocess.Popen([args.worker_binary.resolve(strict=True)], env=env)
                    stack.callback(stop_process, worker)
                    features = ["--features", "docker-reference"] if env.get("CODENEXUS_JUDGE_BACKEND") == "docker" else []
                    build = subprocess.check_output(["cargo", "test", "--release", "--locked", *features,
                        "--test", "mixed_runtime", "--no-run", "--message-format=json"],
                        cwd=ROOT, text=True, timeout=180)
                    driver = next(msg["executable"] for msg in map(json.loads, build.splitlines())
                                  if msg.get("target", {}).get("name") == "mixed_runtime" and msg.get("executable"))
                    workload = subprocess.Popen([driver, "--ignored", "--exact",
                        "mixed_runtime_postgres_worker", "--nocapture"], cwd=ROOT, env=env)
                    stack.callback(stop_process, workload)
                    deadline = time.monotonic() + 180
                    while not (temporary / "ready").exists():
                        if workload.poll() is not None or worker.poll() is not None or time.monotonic() > deadline:
                            raise RuntimeError("mixed workload failed to initialize")
                        time.sleep(0.1)
                print(json.dumps({"phase": "config", "postgres_image": args.postgres_image,
                                  "postgres_version": docker("exec", container, "postgres", "--version"),
                                  "host_cpus": os.cpu_count(),
                                  "docker_cpus": int(docker("info", "--format", "{{.NCPU}}")),
                                  "listeners": len(binds), "workers": args.workers,
                                  "batch": args.batch, "queue": args.queue,
                                  "gateway_processes": len(web_binds),
                                  "gateway_poll_rate_per_source": 24_000 if args.web else None,
                                  "gateway_poll_burst_per_source": 32_000 if args.web else None,
                                  "gateway_poll_upstream_per_process": args.web_poll_upstream,
                                  "judge_backend": env.get("CODENEXUS_JUDGE_BACKEND", "nsjail") if args.mixed else None,
                                  "judge_workers": args.judge_workers if args.mixed else 0}), flush=True)
                for count in args.connections:
                    sustained = args.sustained_reads if count <= 300 else 0
                    poll_rounds = args.poll_rounds if count == max(args.connections) else 0
                    subprocess.run([client, "--binds", ",".join(web_binds or binds), "--connections", str(count),
                                    "--rounds", str(args.rounds), "--sustained", str(sustained),
                                    "--poll-rounds", str(poll_rounds), *(["--cookie"] if args.web else [])],
                                   check=True, timeout=300 + 2.5 * poll_rounds, env=env)
                if args.mixed and (workload.wait(timeout=180) != 0 or worker.poll() is not None):
                    raise RuntimeError("mixed workload failed")
            finally:
                stop_process(server)


if __name__ == "__main__":
    main()
