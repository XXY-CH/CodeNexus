#!/usr/bin/env python3
"""Run kernel benchmarks on isolated databases without starting a judge. Exit 1 below target."""

import argparse
import json
import os
import re
from statistics import median
import subprocess

from bench_status_http import ROOT, docker
from practice_fixture import database


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--postgres-image", default="postgres:16-alpine")
    args = parser.parse_args()
    results = {}
    with database("nonjudge", args.postgres_image) as (name, root_url):

        def benchmark(db, target, settings):
            docker("exec", name, "createdb", "-U", "postgres", db)
            url = root_url.rsplit("/", 1)[0] + "/" + db
            env = (
                os.environ
                | settings
                | {
                    "CODENEXUS_TEST_DATABASE_URL": url,
                    "CODENEXUS_WRITE_CAPACITY_DB": url,
                }
            )
            output = subprocess.run(
                [
                    "cargo",
                    "test",
                    "--locked",
                    "--release",
                    *target,
                    "--",
                    "--ignored",
                    "--nocapture",
                ],
                cwd=ROOT,
                env=env,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
            )
            # Never include the ephemeral database credential in captured output.
            print(output.stdout.replace(url, "[database]"), flush=True)
            output.check_returncode()
            return output.stdout

        reads = benchmark(
            "reads", ["--test", "poll_capacity"], {"CODENEXUS_BENCH_POLL_300": "1"}
        )
        for percentile in ("p50", "p95", "p99"):

            def samples(path):
                values = re.findall(
                    rf"^{path} round=\d users=300 .*?\b{percentile}=([\d.]+)ms",
                    reads,
                    re.M,
                )
                if len(values) != 3:
                    raise RuntimeError(f"missing {path} {percentile} rounds")
                return median(map(float, values))

            results["status_300_" + percentile] = samples("baseline") / samples(
                "candidate"
            )

        writes = benchmark("writes", ["--test", "write_capacity"], {})

        def times(batch, workers):
            values = re.findall(
                rf"batch={batch} workers={workers} committed=300 elapsed_ms=([\d.]+)",
                writes,
            )
            if len(values) != 3:
                raise RuntimeError("missing write rounds")
            return median(map(float, values))

        results["commit_300_wall"] = times("false", 4) / times("true", 1)

        boards = benchmark(
            "boards",
            ["--lib", "scoreboard_postgres"],
            {"CODENEXUS_BENCH_SCOREBOARD": "1"},
        )
        grouped = re.search(
            r"board cohort=300 sequential_hot_ms=([\d.]+) batch_hot_ms=([\d.]+)", boards
        )
        if grouped is None:
            raise RuntimeError("missing 300-viewer benchmark")
        results["board_300_hot_wall"] = float(grouped[1]) / float(grouped[2])
        match = re.search(r"^p50 ([\d.]+)x, p95 ([\d.]+)x", boards, re.M)
        if match is None:
            raise RuntimeError("missing scoreboard measurements")
        results["board_serial_hot_p50"], results["board_serial_hot_p95"] = map(
            float, match.groups()
        )
    print(json.dumps(results, indent=2))
    return 0 if all(value >= 100 for value in results.values()) else 1


if __name__ == "__main__":
    raise SystemExit(main())
