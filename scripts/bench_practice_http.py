#!/usr/bin/env python3
"""Measure 300 independently arriving authenticated HTTP submission receipts, without a Worker."""

import base64
from concurrent.futures import ThreadPoolExecutor
import http.client
import json
from math import ceil
import threading
import time

from bench_status_http import seed
from practice_fixture import practice_fixture

COUNT = 300


def measure(address, sql):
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
            ids = {row[1] for row in rows if row[0] == 202}
            errors = sum(row[0] != 202 for row in rows)
            print(
                json.dumps(
                    {
                        "round": number,
                        "requests": COUNT,
                        "errors": errors,
                        **{
                            f"p{p}_ms": round(times[ceil(COUNT * p / 100) - 1], 3)
                            for p in (50, 95, 99)
                        },
                    }
                ),
                flush=True,
            )
            assert errors == 0 and len(ids) == COUNT
            checked = sql("""SELECT count(*), count(DISTINCT learner_id), bool_and(t.attempt=0 AND t.result IS NULL AND s.source=convert_to('print(42)','UTF8'))
                FROM codenexus_v2_submissions s JOIN codenexus_v2_tasks t ON t.submission_id=s.id
                WHERE s.id LIKE 'practice-%'""")
            assert checked == f"{number * COUNT}|{COUNT}|t", checked


def main():
    with practice_fixture() as (name, _, address, sql):
        seed(name, COUNT)
        sql(
            "INSERT INTO codenexus_v2_public_catalog VALUES('bench-problem','r1','Example','Print 42','basic','{}','[]')"
        )
        measure(address, sql)


if __name__ == "__main__":
    main()
