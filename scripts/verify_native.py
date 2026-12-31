#!/usr/bin/env python3
"""Verify a dedicated Linux nsjail node with psql and a disposable database.

Set CODENEXUS_NSJAIL, CODENEXUS_NATIVE_ROOTFS and CODENEXUS_CGROUP_ROOT.
Set CODENEXUS_NATIVE_GCC_ROOTFS and CODENEXUS_NATIVE_FULL_ROOTFS for the nine-language node.
Use PGUSER, PGPASSWORD and PGPORT for a test server at 127.0.0.1 with CREATEDB.
"""

import argparse
import base64
import hashlib
import http.client
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import time
from urllib.parse import quote


SOURCE = "print(sum(map(int, input().split())))"
GCC_INVALID = "int main( {"
GCC_BUSY = "int main(void) { for (;;) {} }"
GCC_SOURCES = {
    "c11": r'''#include <stdio.h>
_Static_assert(__STDC_VERSION__ == 201112L, "C11");
int main(void) {
    int a, b;
    if (scanf("%d%d", &a, &b) != 2) return 1;
    printf("%d\n", a + b);
}''',
    "cpp": r'''#include <iostream>
static_assert(__cplusplus == 201703L);
int main() {
    int a, b;
    std::cin >> a >> b;
    std::cout << a + b << '\n';
}''',
    "cpp20": r'''#include <iostream>
static_assert(__cplusplus == 202002L);
int sum(auto a, auto b) { return a + b; }
int main() {
    int a, b;
    std::cin >> a >> b;
    std::cout << sum(a, b) << '\n';
}''',
}


FULL_SOURCES = {
    "java": "import java.util.Scanner; class Main { public static void main(String[] args) { Scanner s = new Scanner(System.in); System.out.println(s.nextInt()+s.nextInt()); } }",
    "rust": "fn main(){let mut s=String::new();std::io::stdin().read_line(&mut s).unwrap();println!(\"{}\",s.split_whitespace().map(|x|x.parse::<i32>().unwrap()).sum::<i32>());}",
    "go": 'package main\nimport "fmt"\nfunc main(){var x,y int;fmt.Scan(&x,&y);fmt.Println(x+y)}',
    "nodejs": "console.log(require('fs').readFileSync(0,'utf8').trim().split(/\\s+/).map(Number).reduce((a,b)=>a+b));",
    "pypy3": SOURCE,
}


def sql(database, statement):
    # Keep libpq on the same loopback server as the Rust processes.
    pg_env = {key: os.environ[key] for key in ("PATH", "PGUSER", "PGPASSWORD")}
    pg_env["PGPORT"] = os.environ.get("PGPORT", "5432")
    result = subprocess.run(
        ["psql", "-XAtqw", "-v", "ON_ERROR_STOP=1", "-h", "127.0.0.1", "-d", database],
        input=statement, text=True, capture_output=True, timeout=30, env=pg_env,
    )
    if result.returncode:
        message = result.stderr.splitlines()[0] if result.stderr else result.returncode
        raise RuntimeError(f"psql failed in {database}: {message}")
    return result.stdout.strip()


def judge_once(bin_dir, env, database, name, source, cases, limit_ms, language="python3", *, policy="uniform"):
    tasks = "codenexus_v2_tasks" if language == "python3" else "codenexus_v2_cpp_tasks"
    pending = sql(database, f"""
        BEGIN;
        INSERT INTO codenexus_v2_problem_versions(problem_id,revision,cases,time_limit_ms,time_policy)
          VALUES ('{name}','r1','{json.dumps(cases)}',{limit_ms},'{policy}');
        INSERT INTO codenexus_v2_submissions(id,learner_id,problem_id,revision,received_at,source,language)
          VALUES ('{name}','student','{name}','r1',1,decode('{source.encode().hex()}','hex'),'{language}');
        INSERT INTO {tasks}(submission_id) VALUES ('{name}');
        COMMIT;
        SELECT attempt FROM {tasks} WHERE submission_id='{name}'
          AND lease_until IS NULL AND result IS NULL;
    """)
    if pending != "0":
        raise RuntimeError("expected a pending task at attempt 0")
    subprocess.run([bin_dir / "codenexus-worker", "--once"], env=env, check=True, timeout=60)
    receipt = sql(database, f"""
        SELECT d.details FROM codenexus_v2_all_tasks t
        JOIN codenexus_v2_judge_details d USING (submission_id, attempt)
        WHERE t.submission_id='{name}' AND t.attempt=1 AND t.lease_until IS NULL
          AND t.result=d.details->'verdict'
          AND t.score_basis_points=(d.details->>'score_basis_points')::int;
    """)
    if not receipt:
        raise RuntimeError(f"missing completed {name} attempt or inconsistent judge details")
    details = json.loads(receipt)
    if details["attempt"] != 1 or len(details["cases"]) != len(cases):
        raise RuntimeError(f"unexpected {name} attempt details")
    if details["verdict"] == "compilation_error" and language not in ("python3", "pypy3", "nodejs"):
        diagnostic = sql(database, f"""
            SELECT length(message) FROM codenexus_v2_compile_diagnostics
            WHERE submission_id='{name}' AND attempt=1;
        """)
        if not diagnostic or int(diagnostic) <= 0:
            raise RuntimeError(f"{name} missing compiler diagnostic")
        for index, case in enumerate(details["cases"]):
            if case["case_index"] != index or case["state"] != "skipped" or case["verdict"] is not None:
                raise RuntimeError(f"{name} ran case {index} after compilation failed")
        return details
    for index, case in enumerate(details["cases"]):
        if case["case_index"] != index or case["state"] != "judged" or case["verdict"] != details["verdict"]:
            raise RuntimeError(f"unexpected {name} case {index} verdict")
        for metric in ("cpu_time_us", "judged_cpu_time_us", "peak_memory_bytes"):
            if type(case.get(metric)) is not int or case[metric] <= 0:
                raise RuntimeError(f"{name} case {index} missing positive {metric}")
        if case["judged_cpu_time_us"] > case["cpu_time_us"]:
            raise RuntimeError(f"{name} case {index} charged more CPU than the whole group")
    return details


def verify_worker(bin_dir, env, database):
    cases = [{"input": "2 3", "expected": "5"}, {"input": "-21 63", "expected": "42"}]
    details = judge_once(bin_dir, env, database, "sum", SOURCE, cases, 2000)
    if details["verdict"] != "accepted" or details["score_basis_points"] != 10000:
        raise RuntimeError("expected a full-score sum submission")
    print("worker --once: attempt 0 -> 1, accepted, score=10000, lease released")
    for index, case in enumerate(details["cases"]):
        print(f"case {index}: accepted cpu_time_us={case['cpu_time_us']} "
              f"peak_memory_bytes={case['peak_memory_bytes']}")


def verify_gcc(bin_dir, env, database):
    cases = [{"input": "2 3", "expected": "5"}, {"input": "-21 63", "expected": "42"}]
    for language, source in GCC_SOURCES.items():
        workloads = [
            ("accepted", source, cases, 2000),
            ("compilation_error", GCC_INVALID, cases, 2000),
            ("time_limit_exceeded", GCC_BUSY, cases[:1], 250),
        ]
        for expected, program, inputs, limit in workloads:
            name = f"{language}-{expected}"
            details = judge_once(bin_dir, env, database, name, program, inputs, limit, language)
            score = 10000 if expected == "accepted" else 0
            if details["verdict"] != expected or details["score_basis_points"] != score:
                raise RuntimeError(f"{name}: got {details['verdict']} score={details['score_basis_points']}")
            print(f"worker {language}: {expected}, score={score}, cases={len(inputs)}")


def verify_full(bin_dir, env, database):
    cases = [{"input": "2 3", "expected": "5"}, {"input": "-21 63", "expected": "42"}]
    for language, source in FULL_SOURCES.items():
        details = judge_once(bin_dir, env, database, language + "-ok", source, cases, 2000, language)
        assert details["verdict"] == "accepted" and details["score_basis_points"] == 10000, language
        if language in ("java", "rust", "go"):
            ce = judge_once(bin_dir, env, database, language + "-ce", "invalid !", cases, 2000, language)
            assert ce["verdict"] == "compilation_error" and ce["score_basis_points"] == 0, language
        print(f"worker {language} accepted, score=10000, cases=2")


def verify_limits(bin_dir, env, database):
    # A 250 ms CPU budget gives a 1250 ms wall deadline. Equal-duration
    # compute and sleep workloads should therefore have different verdicts.
    workloads = {
        "cpu": "import time\nend = time.process_time() + 0.6\nwhile time.process_time() < end: pass",
        "sleep": "import time; time.sleep(0.6)",
        "wall": "import time; time.sleep(4)",
    }
    for name, source in workloads.items():
        program = source + "\nprint(7)"
        cases = [{"input": "", "expected": "7"}]
        details = judge_once(bin_dir, env, database, name, program, cases, 250)
        case = details["cases"][0]
        cpu = case["judged_cpu_time_us"]
        wall = case["learner_wall_ms"]
        verdict = case["verdict"]
        print(f"{name}: {verdict} judged_cpu_time_us={cpu} learner_wall_ms={wall}")
        expected = "accepted" if name == "sleep" else "time_limit_exceeded"
        if verdict != expected or type(wall) is not int:
            raise RuntimeError(f"unexpected {name} result")
        if name == "cpu" and (cpu < 250000 or wall >= 1250):
            raise RuntimeError("CPU timeout did not precede the wall deadline")
        if name == "sleep" and wall < 600:
            raise RuntimeError("short sleep did not complete")
        if name == "wall" and (cpu >= 250000 or not 1200 <= wall < 2000):
            raise RuntimeError("long sleep did not reach the wall deadline below the CPU budget")

    # A second application of the Python multiplier would let this program finish.
    details = judge_once(bin_dir, env, database, "adjusted", workloads["cpu"] + "\nprint(7)",
                         [{"input": "", "expected": "7"}], 50, policy="language_v1")
    charged = details["cases"][0]["judged_cpu_time_us"]
    if details["verdict"] != "time_limit_exceeded" or charged < 355_000:
        raise RuntimeError(f"unexpected adjusted Python cutoff at {charged} us")
    print(f"language_v1: 50 ms base, 355 ms Python budget, TLE at {charged} us")


def verify_samples(bin_dir, env, database):
    secret = secrets.token_urlsafe(32)
    session = secrets.token_bytes(32)
    digest = hashlib.sha256(session).hexdigest()
    sql(database, f"""
        INSERT INTO codenexus_v2_accounts(id,role,password_hash) VALUES ('student','student','');
        INSERT INTO codenexus_v2_sessions(token_digest,account_id,expires_at)
          VALUES (decode('{digest}','hex'),'student',now()+interval '5 minutes');
        INSERT INTO codenexus_v2_public_catalog(problem_id,revision,title,statement,difficulty,tags,samples)
          VALUES ('sum','r1','Sum','Add integers','basic','{{}}',
                  '[{{"id":"demo","input":"11 17","expected":"28"}}]');
    """)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        host, port = sock.getsockname()
    sample_env = env | {"CODENEXUS_SAMPLES_TOKEN": secret, "CODENEXUS_SAMPLES_ADDR": f"{host}:{port}"}
    service = subprocess.Popen([bin_dir / "codenexus-samples"], env=sample_env)
    connection = http.client.HTTPConnection(host, port, timeout=40)
    try:
        deadline = time.monotonic() + 15
        while True:
            if service.poll() is not None or time.monotonic() >= deadline:
                raise RuntimeError("sample service failed to start")
            try:
                connection.connect()
                break
            except ConnectionRefusedError:
                time.sleep(0.1)
        payload = {"problem_id": "sum", "revision": "r1", "sample_id": "demo",
                   "scope": {"kind": "practice"}}
        headers = {"Authorization": f"Bearer {secret}", "Content-Type": "application/json",
                   "x-codenexus-session": base64.urlsafe_b64encode(session).decode().rstrip("=")}
        workloads = [("python3", SOURCE, "accepted")]
        if "CODENEXUS_NATIVE_GCC_ROOTFS" in env:
            for language, source in GCC_SOURCES.items():
                workloads.extend([
                    (language, source, "accepted"),
                    (language, GCC_INVALID, "compilation_error"),
                    (language, GCC_BUSY, "time_limit_exceeded"),
                ])
        if "CODENEXUS_NATIVE_FULL_ROOTFS" in env:
            workloads.extend((language, source, "accepted") for language, source in FULL_SOURCES.items())
        for language, source, expected in workloads:
            payload.update(language=language, source=source)
            connection.request("POST", "/v2/sample-runs", json.dumps(payload), headers)
            response = connection.getresponse()
            if response.status != 200:
                raise RuntimeError(f"{language} sample run returned HTTP {response.status}")
            feedback = json.load(response)
            if feedback["result"] != expected:
                raise RuntimeError(f"{language} sample expected {expected}, got {feedback['result']}")
            if expected == "accepted" and feedback["actual"]["text"] != "28\n":
                raise RuntimeError(f"incorrect {language} sample output")
            if expected == "compilation_error":
                if feedback["actual"] is not None or not feedback["diagnostic"]["text"]:
                    raise RuntimeError(f"incorrect {language} sample diagnostic")
            print(f"samples POST /v2/sample-runs {language}: {expected}")
        sql(database, "UPDATE codenexus_v2_problem_versions SET time_limit_ms=10000 WHERE problem_id='sum' AND revision='r1'")
        started = time.monotonic()
        payload.update(language="python3", source="import time; time.sleep(40); print(28)")
        connection.request("POST", "/v2/sample-runs", json.dumps(payload), headers)
        response = connection.getresponse()
        feedback = json.load(response)
        elapsed = time.monotonic() - started
        if response.status != 200 or feedback["result"] != "time_limit_exceeded" or not 28 <= elapsed < 35:
            raise RuntimeError(f"Samples 35s deadline check failed: HTTP {response.status}, {feedback.get('result')}, {elapsed:.2f}s")
        print(f"samples API deadline: HTTP 200 TLE in {elapsed:.2f}s, before 35s")
    finally:
        connection.close()
        service.terminate()
        try:
            service.wait(timeout=10)
        except subprocess.TimeoutExpired:
            service.kill()
            service.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", type=Path, default=Path(__file__).resolve().parents[1] / "target/release")
    bin_dir = parser.parse_args().bin_dir.resolve()
    env = {key: os.environ[key] for key in (
        "PATH", "CODENEXUS_NSJAIL", "CODENEXUS_NATIVE_ROOTFS", "CODENEXUS_CGROUP_ROOT",
    )}
    env.update(CODENEXUS_JUDGE_BACKEND="nsjail", CODENEXUS_WORKER_CONCURRENCY="1", RUST_LOG="warn")
    init = [bin_dir / "codenexus-init"]
    if "CODENEXUS_NATIVE_GCC_ROOTFS" in os.environ:
        env["CODENEXUS_NATIVE_GCC_ROOTFS"] = os.environ["CODENEXUS_NATIVE_GCC_ROOTFS"]
        init.extend(["--enable-c11", "--enable-cpp", "--enable-cpp20"])
    if os.environ.get("CODENEXUS_NATIVE_FULL_ROOTFS"):
        env["CODENEXUS_NATIVE_FULL_ROOTFS"] = os.environ["CODENEXUS_NATIVE_FULL_ROOTFS"]
        init.extend(f"--enable-{language}" for language in FULL_SOURCES)
    subprocess.run([bin_dir / "codenexus-worker", "--check-sandbox"], env=env, check=True, timeout=90)
    user = quote(os.environ["PGUSER"], safe="")
    password = quote(os.environ["PGPASSWORD"], safe="")
    port = int(os.environ.get("PGPORT", "5432"))
    database = "cn_native_" + secrets.token_hex(8)
    env["CODENEXUS_DATABASE_URL"] = f"postgresql://{user}:{password}@127.0.0.1:{port}/{database}"
    sql("postgres", f"CREATE DATABASE {database} TEMPLATE template0")
    try:
        subprocess.run(init, env=env, check=True, timeout=60)
        migration = sql(database, """
            SELECT version, name FROM codenexus_v2_schema_migrations WHERE version=6;
        """)
        if migration != "6|learning_judgments":
            raise RuntimeError("missing v6 learning_judgments migration")
        print("PostgreSQL", sql(database, "SHOW server_version"), "initialized", migration)
        verify_worker(bin_dir, env, database)
        verify_limits(bin_dir, env, database)
        if "CODENEXUS_NATIVE_GCC_ROOTFS" in env:
            verify_gcc(bin_dir, env, database)
        if "CODENEXUS_NATIVE_FULL_ROOTFS" in env:
            verify_full(bin_dir, env, database)
        verify_samples(bin_dir, env, database)
    finally:
        sql("postgres", f"DROP DATABASE {database}")
        print("temporary database dropped")


if __name__ == "__main__":
    main()
