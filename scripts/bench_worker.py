#!/usr/bin/env python3
"""Benchmark preloaded PostgreSQL queues using real Docker-backed workers."""

import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import statistics
import subprocess
import time
import uuid


def docker(*args, input_text=None):
    return subprocess.run(
        ["docker", *args], input=input_text, text=True, capture_output=True,
        check=True, timeout=30,
    ).stdout.strip()


def psql(container, sql):
    return docker(
        "exec", "-i", "-u", "postgres", container, "psql", "-XAt",
        "-v", "ON_ERROR_STOP=1", "-d", "bench", input_text=sql,
    )


def literal(value):
    return "'" + value.replace("'", "''") + "'"


def load_queue(container, count, case_count):
    cases = [
        {"input": f"{value}\n", "expected": f"{2 * value}\n"}
        for value in range(1, case_count + 1)
    ]
    programs = (
        ("print(2 * int(input()))", "accepted"),
        ("print(0)", "wrong_answer"),
        ("print(2 * int(input()))", "accepted"),
        ("raise ValueError('invalid')", "runtime_error"),
        ("print(2 * int(input()))", "accepted"),
        ("n = int(input())\nprint(2 * n if n < 2 else 0)", "wrong_answer"),
        ("print(2 * int(input()))", "accepted"),
        ("if", "compilation_error"),
    )
    expected = {}
    submissions = []
    for index in range(count):
        key = f"bench-{index:04}"
        source, verdict = programs[index % len(programs)]
        expected[key] = verdict
        submissions.append(f"('{key}', 'learner', 'bench', '1', 0, decode('{source.encode().hex()}', 'hex'))")
    psql(container, f"""
        BEGIN;
        -- Each round reuses the same submission IDs. Older baselines lack an outbox.
        DO $$
        BEGIN
            IF to_regclass('public.codenexus_v2_outbox') IS NOT NULL THEN
                TRUNCATE public.codenexus_v2_outbox;
            END IF;
        END $$;
        TRUNCATE codenexus_v2_tasks, codenexus_v2_submissions, codenexus_v2_problem_versions CASCADE;
        INSERT INTO codenexus_v2_problem_versions VALUES ('bench', '1', {literal(json.dumps(cases))});
        INSERT INTO codenexus_v2_submissions (id, learner_id, problem_id, revision, received_at, source)
        VALUES {', '.join(submissions)};
        INSERT INTO codenexus_v2_tasks (submission_id)
        SELECT id FROM codenexus_v2_submissions ORDER BY id;
        COMMIT;
    """)
    return expected


def drain(binary, url, image, concurrency, process_limit):
    processes = []
    deadline = time.monotonic() + 300
    try:
        for offset in range(0, concurrency, process_limit):
            workers = min(process_limit, concurrency - offset)
            env = dict(
                os.environ, CODENEXUS_DATABASE_URL=url, CODENEXUS_PYTHON_IMAGE=image,
                CODENEXUS_WORKER_CONCURRENCY=str(workers),
            )
            processes.append(subprocess.Popen([binary, "--drain"], env=env))
        for process in processes:
            status = process.wait(timeout=max(0, deadline - time.monotonic()))
            if status:
                raise RuntimeError(f"{binary} exited with status {status}")
    finally:
        for process in processes:
            if process.poll() is None:
                process.kill()
                process.wait()


def verify_queue(container, expected):
    rows = psql(container, """
        SELECT json_build_array(submission_id, attempt, result, lease_until IS NULL)
        FROM codenexus_v2_tasks ORDER BY submission_id;
    """)
    actual = {row[0]: row[1:] for row in map(json.loads, rows.splitlines())}
    desired = {key: [1, verdict, True] for key, verdict in expected.items()}
    if actual != desired:
        wrong = [(key, value, actual.get(key)) for key, value in desired.items() if value != actual.get(key)]
        raise RuntimeError(f"queue validation failed ({len(actual)} rows): {wrong}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", required=True, type=Path)
    parser.add_argument("--candidate", type=Path)
    parser.add_argument("--python-image", required=True, help="locally available trusted Python image")
    parser.add_argument("--postgres-image", default="public.ecr.aws/docker/library/postgres:16-alpine")
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--tasks", type=int, default=32)
    parser.add_argument("--cases", type=int, default=4)
    parser.add_argument("--concurrency", type=int, nargs="+", default=[4, 16, 32])
    parser.add_argument("--process-limit", type=int, default=16, help="maximum concurrency per worker process")
    args = parser.parse_args()
    if min(args.rounds, args.tasks, *args.concurrency, args.process_limit) < 1 or args.cases < 2:
        parser.error("use positive counts and at least two cases")

    cpus = int(docker("info", "--format", "{{.NCPU}}"))
    image = docker("image", "inspect", "--format", "{{.Id}}", args.python_image)
    variants = [("baseline", args.baseline.resolve(strict=True))]
    if args.candidate:
        variants.append(("candidate", args.candidate.resolve(strict=True)))
    print(json.dumps({"docker_cpus": cpus, "python_image": image, "tasks": args.tasks,
                      "cases": args.cases, "rounds": args.rounds,
                      "process_limit": args.process_limit}), flush=True)
    timings = {}
    with ExitStack() as stack:
        container = f"codenexus-bench-{uuid.uuid4().hex[:12]}"
        password = uuid.uuid4().hex
        stack.callback(
            subprocess.run, ["docker", "rm", "-f", container], stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL, timeout=30,
        )
        docker(
            "run", "--detach", "--rm", "--pull=never", "--name", container,
            "--publish", "127.0.0.1::5432", "--env", f"POSTGRES_PASSWORD={password}",
            "--env", "POSTGRES_DB=bench", args.postgres_image,
        )
        port = docker("port", container, "5432/tcp").rsplit(":", 1)[-1]
        url = f"postgres://postgres:{password}@127.0.0.1:{port}/bench"
        deadline = time.monotonic() + 30
        while True:
            try:
                docker("exec", container, "pg_isready", "-h", "127.0.0.1", "-U", "postgres", "-d", "bench")
                break
            except subprocess.CalledProcessError:
                if time.monotonic() >= deadline:
                    raise RuntimeError("PostgreSQL did not become ready") from None
                time.sleep(0.2)

        for _, binary in variants:
            drain(binary, url, image, 1, args.process_limit)
        for round_index in range(args.rounds):
            # Reverse each pair on alternating rounds to vary which variant goes first.
            order = variants if round_index % 2 == 0 else list(reversed(variants))
            for concurrency in args.concurrency:
                for name, binary in order:
                    expected = load_queue(container, args.tasks, args.cases)
                    start = time.monotonic()
                    drain(binary, url, image, concurrency, args.process_limit)
                    seconds = time.monotonic() - start
                    verify_queue(container, expected)
                    timings.setdefault((concurrency, name), []).append(seconds)
                    print(json.dumps({"round": round_index + 1, "concurrency": concurrency,
                                      "variant": name, "seconds": round(seconds, 3),
                                      "tasks_per_second": round(args.tasks / seconds, 3)}), flush=True)

    for (concurrency, name), samples in timings.items():
        median = statistics.median(samples)
        print(json.dumps({"summary": name, "concurrency": concurrency,
                          "median_seconds": round(median, 3),
                          "median_tasks_per_second": round(args.tasks / median, 3)}))


if __name__ == "__main__":
    main()
