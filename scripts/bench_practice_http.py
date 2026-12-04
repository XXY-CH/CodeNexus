#!/usr/bin/env python3
"""Measure 300 independently arriving authenticated HTTP submission receipts, without a Worker."""

import argparse
import base64
import hashlib
from pathlib import Path
from statistics import median
from concurrent.futures import ThreadPoolExecutor
import http.client
import json
from math import ceil
import threading
import time

from bench_status_http import seed
from practice_fixture import practice_fixture

COUNT = 300


def measure(address, sql, variant):
    samples = []
    with ThreadPoolExecutor(COUNT) as executor:
        for number in range(1, 4):
            gate = threading.Barrier(COUNT + 1, timeout=30)

            def submit(index):
                conn = http.client.HTTPConnection(address, timeout=30)
                token = (
                    base64.urlsafe_b64encode(index.to_bytes(32, "big"))
                    .rstrip(b"=")
                    .decode()
                )
                try:
                    conn.request("GET", "/healthz")
                    warm = conn.getresponse()
                    assert warm.status == 200 and warm.read() == b"{}"
                    body = json.dumps(
                        {
                            "problem_id": "bench-problem",
                            "revision": "r1",
                            "language": "python3",
                            "source": "print(42)",
                            "request_id": f"burst-{number}",
                        }
                    )
                    gate.wait()
                    sent = time.perf_counter_ns()
                    conn.request(
                        "POST",
                        "/v2/practice/submissions",
                        body=body,
                        headers={
                            "Authorization": "Bearer " + token,
                            "Content-Type": "application/json",
                        },
                    )
                    response = conn.getresponse()
                    payload = response.read()
                    elapsed = (time.perf_counter_ns() - sent) / 1e6
                    return (
                        response.status,
                        json.loads(payload)["submission_id"] if payload else None,
                        elapsed,
                    )
                finally:
                    conn.close()

            tasks = [executor.submit(submit, i) for i in range(1, COUNT + 1)]
            gate.wait()
            rows = [t.result() for t in tasks]
            times = sorted(row[2] for row in rows)
            owners = [f"bench-student-{i}" for i in range(1, COUNT + 1)]
            ids = [
                "practice-"
                + base64.urlsafe_b64encode(
                    hashlib.sha256(f"{owner}\0burst-{number}".encode()).digest()
                )
                .decode()
                .rstrip("=")
                for owner in owners
            ]
            errors = sum(row[0] != 202 for row in rows)
            result = {
                "variant": variant,
                "round": number,
                "requests": COUNT,
                "errors": errors,
                **{
                    f"p{p}_ms": round(times[ceil(COUNT * p / 100) - 1], 3)
                    for p in (50, 95, 99)
                },
            }
            print(json.dumps(result), flush=True)
            samples.append(result)
            assert errors == 0 and [row[1] for row in rows] == ids
            stored = sql(
                "SELECT s.id, s.learner_id FROM codenexus_v2_submissions s WHERE s.id LIKE 'practice-%'"
            )
            receipts = dict(line.split("|") for line in stored.splitlines())
            assert all(receipts[id] == owner for id, owner in zip(ids, owners))
            checked = sql("""SELECT count(*), count(DISTINCT learner_id), bool_and(t.attempt=0 AND t.result IS NULL AND s.source=convert_to('print(42)','UTF8'))
                FROM codenexus_v2_submissions s JOIN codenexus_v2_tasks t ON t.submission_id=s.id
                WHERE s.id LIKE 'practice-%'""")
            assert checked == f"{number * COUNT}|{COUNT}|t", checked

    return samples


def run(variant, binary):
    with practice_fixture(binary) as (name, _, address, sql):
        seed(name, COUNT)
        sql(
            "INSERT INTO codenexus_v2_public_catalog VALUES('bench-problem','r1','Example','Print 42','basic','{}','[]')"
        )
        return measure(address, sql, variant)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--baseline", type=Path, help="saved baseline server for an A/B/B/A comparison"
    )
    options = parser.parse_args()
    if options.baseline is None:
        run("candidate", None)
        return
    samples = {"baseline": [], "candidate": []}
    for variant in ("baseline", "candidate", "candidate", "baseline"):
        samples[variant].extend(
            run(variant, options.baseline.resolve() if variant == "baseline" else None)
        )
    summary = {
        variant: {
            metric: median(row[metric] for row in rows)
            for metric in ("p50_ms", "p95_ms", "p99_ms")
        }
        for variant, rows in samples.items()
    }
    print(json.dumps(summary))


if __name__ == "__main__":
    main()
