#!/usr/bin/env python3
"""Verify a running, disposable Compose stack. Leaves all rows for inspection.

    python3 scripts/verify_compose.py
    python3 scripts/verify_compose.py --origin http://127.0.0.1:18089 --languages python3,cpp
"""

import argparse
from functools import partial
from http.cookies import SimpleCookie
import os
import secrets
import subprocess
import sys
from time import monotonic, sleep
from urllib.parse import quote, urlencode, urlsplit

from bench_status_http import ROOT
from verify_k1_k6 import api_call
from verify_web import BOOTSTRAP, PROBLEM, REGISTER, SESSION, SUBMIT, fixtures, http_requests
from verify_web_phase2 import CORRECT_SOURCE, SAMPLE, SAMPLES


CPP = """#include <iostream>
int main() {
    int x;
    std::cin >> x;
    std::cout << x + 1 << std::endl;
}
"""
SOURCES = {
    "python3": CORRECT_SOURCE,
    "cpp": CPP,
    "c11": r'''#include <stdio.h>
int main(void) {
    int x;
    if (scanf("%d", &x) != 1) return 1;
    printf("%d\n", x + 1);
    return 0;
}
''',
    "cpp20": CPP,
    "java": """import java.util.Scanner;
public class Main {
    public static void main(String[] args) {
        System.out.println(new Scanner(System.in).nextInt() + 1);
    }
}
""",
    "rust": """fn main() {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
    println!("{}", line.trim().parse::<i32>().unwrap() + 1);
}
""",
    "go": """package main
import "fmt"
func main() {
    var x int
    fmt.Scan(&x)
    fmt.Println(x + 1)
}
""",
    "nodejs": 'console.log(Number(require("fs").readFileSync(0, "utf8")) + 1);\n',
    "pypy3": CORRECT_SOURCE,
}


def seed_empty_database(compose, statement):
    guard = """
        DO $$ BEGIN
            IF EXISTS (SELECT FROM public.codenexus_v2_accounts)
               OR EXISTS (SELECT FROM public.codenexus_v2_problem_versions) THEN
                RAISE EXCEPTION 'compose verification requires an empty database';
            END IF;
        END; $$;
    """
    statement += """
        UPDATE codenexus_v2_problem_versions SET time_policy='language_v1', time_limit_ms=500
        WHERE problem_id = 'plus/one+%加' AND revision = 'v1';
        UPDATE codenexus_v2_public_catalog
        SET samples = samples || '[{"id":"demo2","input":"-3","expected":"-2"}]'::jsonb
        WHERE problem_id = 'plus/one+%加' AND revision = 'v1';
    """
    result = subprocess.run(
        [*compose, "exec", "-T", "postgres", "psql", "-X", "-1", "-f", "-",
         "-v", "ON_ERROR_STOP=1", "-U", "codenexus", "-d", "codenexus"],
        cwd=ROOT, input=guard + statement, text=True, capture_output=True, timeout=30,
    )
    if result.returncode:
        if "compose verification requires an empty database" in result.stderr:
            raise AssertionError("database already contains accounts or problems")
        raise AssertionError(f"compose exec postgres fixture failed (exit {result.returncode})")


def verify_topology(command, cluster):
    def compose(*args):
        return subprocess.check_output(
            [*command, *args], cwd=ROOT, timeout=30, text=True,
        ).splitlines()

    expected = {"postgres", "web", "status", "worker", "samples"}
    databases = {"codenexus"}
    if cluster:
        expected.update({"redis", "community", "learning", "teaching", "events", "analysis"})
        databases.update({"codenexus_community", "codenexus_learning", "codenexus_teaching"})
    running = set(compose("ps", "--status", "running", "--services"))
    assert running == expected, running
    actual = compose("exec", "-T", "postgres", "psql", "-XAt", "-U", "codenexus", "-d", "codenexus",
                     "-c", "SELECT datname FROM pg_database WHERE datname LIKE 'codenexus%'")
    assert set(actual) == databases, actual
    cache = compose("exec", "-T", "web", "sh", "-c",
                    'if [ -n "$CODENEXUS_REDIS_URL" ]; then echo enabled; else echo off; fi')
    assert cache == (["enabled"] if cluster else ["off"]), cache
    print(f"Topology: services={len(expected)} databases={len(databases)} Redis={cache[0]}", flush=True)


def verify_native_services(compose):
    for service in ("worker", "samples"):
        container = subprocess.check_output(
            [*compose, "ps", "-q", service], cwd=ROOT, text=True, timeout=30
        ).strip()
        settings = subprocess.check_output(
            ["docker", "inspect", "--format", '{{range .Config.Env}}{{println .}}{{end}}', container],
            cwd=ROOT, text=True, timeout=30,
        ).splitlines()
        assert "CODENEXUS_JUDGE_BACKEND=nsjail" in settings, service
        mounts = subprocess.check_output(
            ["docker", "inspect", "--format", '{{range .Mounts}}{{println .Destination}}{{end}}', container],
            cwd=ROOT, text=True, timeout=30,
        )
        assert "docker.sock" not in mounts, service
        namespace = subprocess.check_output(
            ["docker", "inspect", "--format", "{{.HostConfig.CgroupnsMode}}", container],
            cwd=ROOT, text=True, timeout=30,
        )
        assert namespace.strip() == "private", service


def student_api(request, origin):
    account = {"id": "compose-" + secrets.token_hex(8), "password": secrets.token_urlsafe(24)}
    api_call(request, origin, "POST", REGISTER, 201, payload=account)
    headers, _ = request("POST", SESSION, 204, headers={"Origin": origin}, payload=account)
    cookie = SimpleCookie(headers.get("Set-Cookie", "")).get("codenexus_session")
    if not cookie or not cookie.value or cookie["secure"] or not cookie["httponly"]:
        raise AssertionError("expected Compose HTTP session cookie")

    # verify_web's cookie argument uses the HTTPS-only __Host- name.
    def authenticated(method, path, status, *, headers, **kwargs):
        headers["Cookie"] = f"{cookie.key}={cookie.value}"
        return request(method, path, status, headers=headers, **kwargs)

    api = partial(api_call, authenticated, origin)
    viewer = api("GET", BOOTSTRAP)["viewer"]
    if viewer["id"] != account["id"] or viewer["role"] != "student" or viewer["is_site_operator"]:
        raise AssertionError("unexpected self-service student identity")
    return api


def verify_editor(api, language, source):
    filters = {"scope_key": "public", "problem_id": PROBLEM, "language": language}
    draft = filters | {"source": source}
    api("PUT", "/v2/me/drafts", payload=draft)
    drafts = api("GET", "/v2/me/drafts?" + urlencode(filters))["drafts"]
    if len(drafts) != 1 or not draft.items() <= drafts[0].items():
        raise AssertionError("draft round trip failed")
    template = {"language": language, "name": "Plus one", "source": source, "is_default": True}
    saved = api("POST", "/v2/me/templates", 201, payload=template)
    templates = api("GET", "/v2/me/templates?language=" + language)["templates"]
    if templates != [saved] or not template.items() <= saved.items():
        raise AssertionError("default template round trip failed")


def verify_sample(api, solution, mode, sample_id, stdin, stdout):
    fields = {"sample_id": sample_id} if mode == "text" else {"custom_input": stdin}
    payload = solution | {"scope": SAMPLE["scope"]} | fields
    feedback = api("POST", SAMPLES, payload=payload)
    job = feedback["job_id"]
    assert 0 < feedback["judged_cpu_time_us"] <= feedback["cpu_time_us"] and feedback["peak_memory_bytes"] > 0
    print(f"  {mode} job={job} result={feedback['result']}", flush=True)
    expected = {"sample_id": sample_id, "judge_mode": mode, "result": "accepted",
                "input": {"text": stdin, "truncated": False},
                "actual": {"text": stdout, "truncated": False}}
    for field, value in expected.items():
        if feedback[field] != value:
            raise AssertionError(f"{mode} {field}={feedback[field]!r}, expected {value!r}")
    if api("GET", SAMPLES + "/" + quote(job, safe="")) != feedback:
        raise AssertionError(f"{mode} persisted feedback differs")


def verify_submission(api, solution, timeout):
    payload = solution | {"request_id": "compose-" + secrets.token_hex(12)}
    submission = api("POST", SUBMIT, 202, payload=payload)["submission_id"]
    print(f"  submission={submission}", flush=True)
    path = "/v2/submissions/" + quote(submission, safe="")
    deadline = monotonic() + timeout
    while True:
        status = api("GET", path + "/status")
        if status["state"] not in ("queued", "running"):
            break
        if monotonic() >= deadline:
            raise AssertionError(f"timeout after {timeout}s in {status['state']}")
        sleep(1)
    expected = {"submission_id": submission, "problem_id": PROBLEM, "revision": "v1",
                "state": "finished", "result": "accepted", "score_basis_points": 10000}
    if not expected.items() <= status.items():
        raise AssertionError(f"status {status['state']} result={status['result']} score={status['score_basis_points']}")
    details = api("GET", path + "/details")
    if details["revision"] != "v1" or details["verdict"] != "accepted" or details["score_basis_points"] != 10000:
        raise AssertionError(f"details verdict={details['verdict']} score={details['score_basis_points']}")
    cases = details["cases"]
    assert 0 < cases[0]["judged_cpu_time_us"] <= cases[0]["cpu_time_us"] and cases[0]["peak_memory_bytes"] > 0
    case = {"case_index": 0, "state": "judged", "verdict": "accepted"}
    if len(cases) != 1 or not case.items() <= cases[0].items():
        raise AssertionError("expected one accepted hidden case")


def failure_message(error):
    # Only assertion messages carry verifier-controlled diagnostics. Other
    # exceptions can include raw headers or Compose environment values.
    return str(error) if isinstance(error, AssertionError) else type(error).__name__


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    port = os.getenv("CODENEXUS_PORT", "8080")
    parser.add_argument("--origin", default=os.getenv("CODENEXUS_WEB_ORIGIN", f"http://127.0.0.1:{port}"))
    parser.add_argument("--env-file", help="Compose environment file for the disposable project")
    parser.add_argument("--languages", help="comma-separated enabled subset (default: all nine)")
    parser.add_argument("--timeout", type=int, default=180, help="judge wait in seconds per submission")
    topology = parser.add_mutually_exclusive_group()
    topology.add_argument("--single-db", action="store_true", help="require the five-service stack without Redis")
    topology.add_argument("--cluster", action="store_true", help="require all four databases and Redis")
    args = parser.parse_args()
    origin = args.origin.rstrip("/")
    url = urlsplit(origin)
    if url.scheme != "http" or not url.hostname or url.username is not None or url.path or url.query or url.fragment:
        parser.error("expected a Compose HTTP origin")
    languages = list(SOURCES) if args.languages is None else [s.strip() for s in args.languages.split(",")]
    if len(set(languages)) != len(languages) or not set(languages) <= SOURCES.keys():
        parser.error("select distinct IDs from " + ",".join(SOURCES))
    if args.timeout <= 0:
        parser.error("timeout must be positive")
    request = http_requests(url.netloc)
    compose = ["docker", "compose"]
    if args.env_file:
        compose.extend(["--env-file", os.path.abspath(args.env_file)])
    if args.single_db or args.cluster:
        verify_topology(compose, args.cluster)
    verify_native_services(compose)
    fixtures(partial(seed_empty_database, compose))
    api = student_api(request, origin)
    enabled = api("GET", "/v2/judge/languages")["languages"]
    print("Enabled:", ",".join(enabled), flush=True)
    if len(set(enabled)) != len(enabled) or not set(languages) <= set(enabled) <= SOURCES.keys():
        raise AssertionError("unexpected language list or missing requested languages")
    problem = api("GET", "/v2/problems/" + quote(PROBLEM, safe=""))
    samples = [
        {"id": "demo", "input": "1", "expected": "2"},
        {"id": "demo2", "input": "-3", "expected": "-2"},
    ]
    if problem["samples"] != samples or "cases" in problem:
        raise AssertionError("unexpected public problem fixture")
    times = problem["language_time_ms"]
    assert problem["limits"]["time_policy"] == "language_v1"
    assert set(times) == set(SOURCES) and times["cpp"] == 500 and times["python3"] > 800
    if "python3" in languages:
        # Both paths must use the same effective CPU budget. This program would
        # exceed the base limit even with no startup or scheduling overhead.
        source = "import time\nwhile time.process_time() < 0.8: pass\n" + CORRECT_SOURCE
        timed = {"language": "python3", "source": source, "problem_id": PROBLEM, "revision": "v1"}
        verify_sample(api, timed, "text", "demo", "1", "2\n")
        verify_submission(api, timed, args.timeout)
        print("[PASS] adjusted CPU budget in Samples and Worker", flush=True)
    failed = []
    for language in languages:
        print(f"[{language}]", flush=True)
        solution = {"language": language, "source": SOURCES[language], "problem_id": PROBLEM, "revision": "v1"}
        stage = "draft/template"
        try:
            verify_editor(api, language, solution["source"])
            stage = "public sample"
            for sample in samples:
                verify_sample(api, solution, "text", sample["id"], sample["input"], sample["expected"] + "\n")
            stage = "custom stdin"
            verify_sample(api, solution, "custom", "__custom__", "41\n", "42\n")
            stage = "formal submission"
            verify_submission(api, solution, args.timeout)
        except Exception as error:
            failed.append(language)
            print(f"[FAIL] {language} {stage}: {failure_message(error)}", file=sys.stderr)
        else:
            print(f"[PASS] {language} accepted 10000/10000", flush=True)
    if failed:
        raise AssertionError("failed languages: " + ",".join(failed))


if __name__ == "__main__":
    if not __debug__:
        sys.exit("HTTP checks require Python assertions enabled")
    try:
        main()
    except Exception as error:
        sys.exit(f"[FAIL] {failure_message(error)}")
