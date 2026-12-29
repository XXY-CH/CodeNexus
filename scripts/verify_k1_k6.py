#!/usr/bin/env python3
"""End-to-end HTTP & Docker acceptance suite for K1–K6 features and security invariants.

Verifies:
- K1: Self-service password change (Argon2id + cross-device session revocation),
      Site Operator account directory & enable/disable/role/password-reset,
      self-demotion block, and SessionOnly API-key hardening on /v2/ops/accounts/{id}.
- K2: Public problem pass-rate counters (strictly excluding contest/assignment runs),
      182-day activity heatmap (/v2/me/activity), and sanitized public user profiles (/v2/users/{id}/profile).
- K3: Contest First Blood (first_blood=true), formula-safe UTF-8 BOM scoreboard CSV export,
      and personal Virtual Contests on finished contests (strictly unofficial, isolated from official standings).
- K4: Pairwise Tree-sitter AST student plagiarism scan across assignments & contests.
- K5: Multi-subtask scoring breakdown (groups & per-case group_index) in /v2/submissions/{id}/details.
- K6: Multi-language Docker compilation & execution (Python 3, C++20, Go, Java 21, Rust when images are present)
      plus site-wide announcements (/v2/announcements & /v2/ops/announcements).
"""

import http.client
import json
import os
import subprocess
import time
from urllib.parse import quote

from bench_status_http import ROOT, docker
from practice_fixture import practice_fixture
from verify_web import COOKIE, REGISTER, SESSION, http_requests, web_fixture


PYTHON_IMG = os.environ.get("CODENEXUS_PYTHON_IMAGE", "public.ecr.aws/docker/library/python:3.12-alpine")
CPP_TAG = os.environ.get("CODENEXUS_CPP_TAG", "public.ecr.aws/docker/library/gcc:14")
GO_TAG = os.environ.get("CODENEXUS_GO_IMAGE", "public.ecr.aws/docker/library/golang:alpine")
JAVA_TAG = os.environ.get("CODENEXUS_JAVA_IMAGE", "public.ecr.aws/docker/library/eclipse-temurin:21-jdk-alpine")
RUST_TAG = os.environ.get("CODENEXUS_RUST_IMAGE", "public.ecr.aws/docker/library/rust:alpine")


def inspect_image_id(tag):
    try:
        out = docker("image", "inspect", "--format", "{{.Id}}", tag)
        return out.strip() or None
    except Exception:
        return None


def login(req, origin, uid, password, *, new_password=None):
    payload = {"id": uid, "password": password}
    headers = {"Origin": origin}
    if new_password is not None:
        pending, body = req("POST", SESSION, 409, payload=payload, headers=headers)
        assert not pending.get_all("Set-Cookie"), "temporary password issued a cookie"
        assert json.loads(body)["error"] == "password_change_required"
        payload["new_password"] = new_password
    hdrs, _ = req("POST", SESSION, 204, payload=payload, headers=headers)
    for h in hdrs.get_all("Set-Cookie") or []:
        if h.startswith(f"{COOKIE}="):
            return h.split("=", 1)[1].split(";", 1)[0]
    raise AssertionError(f"missing session cookie for {uid}")


def api_call(req, origin, method, path, status=200, *, cookie=None, bearer=None, payload=None, key=None):
    headers = {"Origin": origin}
    if bearer:
        headers["Authorization"] = f"Bearer {bearer}"
    if key:
        headers["Idempotency-Key"] = key
    hdrs, body = req(method, path, status, cookie=cookie, payload=payload, headers=headers)
    if status in (200, 201, 202) and "application/json" in (hdrs.get("Content-Type") or ""):
        return json.loads(body)
    return body.decode("utf-8", "replace")


def run_worker_once(database_url, lang_env):
    env = os.environ | lang_env | {"CODENEXUS_DATABASE_URL": database_url}
    subprocess.run(
        [ROOT / "target/release/codenexus-worker", "--once"],
        check=True,
        env=env,
        timeout=90,
    )


def verify_all():
    cpp_img = inspect_image_id(CPP_TAG)
    go_img = inspect_image_id(GO_TAG)
    java_img = inspect_image_id(JAVA_TAG)
    rust_img = inspect_image_id(RUST_TAG)
    print(
        f"K1-K6 Docker images: python=True cpp={bool(cpp_img)} go={bool(go_img)} java={bool(java_img)} rust={bool(rust_img)}",
        flush=True,
    )

    with practice_fixture() as (_, database_url, upstream, sql):
        init_cmd = [str(ROOT / "target/release/codenexus-init")]
        if cpp_img:
            init_cmd.append("--enable-cpp")
        if go_img:
            init_cmd.append("--enable-go")
        if java_img:
            init_cmd.append("--enable-java")
        if rust_img:
            init_cmd.append("--enable-rust")
        subprocess.run(init_cmd, cwd=ROOT, env=os.environ | {"CODENEXUS_DATABASE_URL": database_url}, check=True)

        now = int(sql("SELECT floor(extract(epoch FROM statement_timestamp()))::bigint;"))
        sql(
            """
            INSERT INTO public.codenexus_v2_problem_versions (problem_id, revision, cases, subtasks) VALUES
              ('P1001', 'v1', '[{"input":"1 2\\n","expected":"3\\n"},{"input":"10 20\\n","expected":"30\\n"}]',
               '[{"case_count":1,"score_basis_points":4000},{"case_count":1,"score_basis_points":6000}]'),
              ('P1002', 'v1', '[{"input":"5\\n","expected":"6\\n"}]', '[]');
            INSERT INTO public.codenexus_v2_public_catalog (problem_id, revision, title, statement, difficulty, tags, samples) VALUES
              ('P1001', 'v1', 'A+B', 'Add two ints', 'introductory', ARRAY['math'], '[{"id":"s1","input":"1 2\\n","expected":"3\\n"}]'),
              ('P1002', 'v1', 'Plus One', 'Add one', 'basic', ARRAY['math'], '[{"id":"s1","input":"5\\n","expected":"6\\n"}]');
            """
        )

        with web_fixture(database_url, upstream, {"CODENEXUS_GUEST_PUBLIC_ACCESS": "1"}) as (address, origin):
            req = http_requests(address)
            for uid, pwd in [
                ("k-alice", "alice-pass-123"),
                ("k-bob", "bob-pass-123"),
                ("k-ops", "ops-pass-123"),
            ]:
                req("POST", REGISTER, 201, payload={"id": uid, "password": pwd}, headers={"Origin": origin})

            sql(
                """
                UPDATE public.codenexus_v2_accounts SET role = 'teacher' WHERE id = 'k-ops';
                INSERT INTO public.codenexus_v2_site_operators (teacher_id) VALUES ('k-ops');
                """
            )

            alice_ck1 = login(req, origin, "k-alice", "alice-pass-123")
            alice_ck2 = login(req, origin, "k-alice", "alice-pass-123")
            bob_ck = login(req, origin, "k-bob", "bob-pass-123")
            ops_ck = login(req, origin, "k-ops", "ops-pass-123")

            # ── K1: Self-service password change + cross-device session revocation ──
            api_call(
                req, origin, "POST", "/v2/me/password", 403, cookie=alice_ck1,
                payload={"current_password": "wrong-pass", "new_password": "alice-new-456"},
            )
            api_call(
                req, origin, "POST", "/v2/me/password", 204, cookie=alice_ck1,
                payload={"current_password": "alice-pass-123", "new_password": "alice-new-456"},
            )
            # Current session stays valid; other device session is revoked!
            api_call(req, origin, "GET", "/v2/me/profile", 200, cookie=alice_ck1)
            api_call(req, origin, "GET", "/v2/me/profile", 401, cookie=alice_ck2)
            # New password works
            alice_ck = login(req, origin, "k-alice", "alice-new-456")

            # ── K1: Operator account management & API key SessionOnly boundary ──
            ops_key = api_call(
                req, origin, "POST", "/v2/me/api-keys", 201, cookie=ops_ck,
                payload={"name": "ops-audit-key", "scopes": ["read", "ops:manage", "teaching:manage"]},
            )["token"]
            # API key can read accounts, CANNOT mutate account role/password/enabled!
            accts = api_call(req, origin, "GET", "/v2/ops/accounts?q=k-", 200, bearer=ops_key)["accounts"]
            assert len(accts) >= 3, accts
            api_call(req, origin, "POST", "/v2/ops/accounts/k-bob", 403, bearer=ops_key, payload={"enabled": False})
            # Interactive operator cannot disable or demote self
            api_call(req, origin, "POST", "/v2/ops/accounts/k-ops", 400, cookie=ops_ck, payload={"enabled": False})
            api_call(req, origin, "POST", "/v2/ops/accounts/k-ops", 400, cookie=ops_ck, payload={"role": "student"})
            # Interactive operator can disable, re-enable, and reset another account
            upd = api_call(req, origin, "POST", "/v2/ops/accounts/k-bob", 200, cookie=ops_ck, payload={"enabled": False})
            assert upd["enabled"] is False
            api_call(req, origin, "GET", "/v2/me/profile", 401, cookie=bob_ck)
            upd = api_call(
                req, origin, "POST", "/v2/ops/accounts/k-bob", 200, cookie=ops_ck,
                payload={"enabled": True, "reset_password": "bob-reset-789"},
            )
            assert upd["enabled"] is True
            bob_ck = login(req, origin, "k-bob", "bob-reset-789", new_password="bob-personal-456")

            # ── K6: Site-wide announcements ──
            ann = api_call(
                req, origin, "POST", "/v2/ops/announcements", 201, cookie=ops_ck,
                payload={"title": "Maintenance", "body": "Scheduled upgrade", "severity": "warning"},
            )
            active_anns = api_call(req, origin, "GET", "/v2/announcements", 200)["announcements"]
            assert any(a["id"] == ann["id"] for a in active_anns), active_anns
            api_call(req, origin, "DELETE", f"/v2/ops/announcements/{ann['id']}", 204, cookie=ops_ck)

            # ── K5 + K6: Multi-language live Docker judging + Subtask breakdown ──
            lang_env = {"CODENEXUS_PYTHON_IMAGE": PYTHON_IMG}
            if cpp_img:
                lang_env["CODENEXUS_CPP_IMAGE"] = cpp_img
            if go_img:
                lang_env["CODENEXUS_GO_IMAGE"] = go_img
            if java_img:
                lang_env["CODENEXUS_JAVA_IMAGE"] = java_img
            if rust_img:
                lang_env["CODENEXUS_RUST_IMAGE"] = rust_img

            enabled_langs = api_call(req, origin, "GET", "/v2/judge/languages", 200)["languages"]
            print("Enabled judge languages:", enabled_langs, flush=True)

            lang_sources = [
                ("python3", "import sys\na, b = map(int, sys.stdin.read().split()[:2])\nprint(a + b)\n"),
            ]
            if cpp_img:
                lang_sources.append((
                    "cpp",
                    "#include <iostream>\nint main(){long long a,b;if(std::cin>>a>>b)std::cout<<(a+b)<<'\\n';}\n",
                ))
            if go_img:
                lang_sources.append((
                    "go",
                    'package main\nimport "fmt"\nfunc main(){var a,b int64; fmt.Scan(&a,&b); fmt.Println(a+b)}\n',
                ))
            if java_img:
                lang_sources.append((
                    "java",
                    "import java.util.*;\npublic class Main{public static void main(String[] a){Scanner s=new Scanner(System.in);System.out.println(s.nextLong()+s.nextLong());}}\n",
                ))
            if rust_img:
                lang_sources.append((
                    "rust",
                    "use std::io::{self, Read};\nfn main(){let mut s=String::new();io::stdin().read_to_string(&mut s).unwrap();let mut it=s.split_whitespace().map(|x| x.parse::<i64>().unwrap());println!(\"{}\", it.next().unwrap()+it.next().unwrap());}\n",
                ))

            for idx, (lang, src) in enumerate(lang_sources):
                sub = api_call(
                    req, origin, "POST", "/v2/practice/submissions", 202, cookie=alice_ck,
                    payload={
                        "problem_id": "P1001", "revision": "v1", "language": lang,
                        "source": src, "request_id": f"k6-{lang}-{idx}",
                    },
                )
                sub_id = sub["submission_id"]
                run_worker_once(database_url, lang_env)
                st = api_call(req, origin, "GET", f"/v2/submissions/{sub_id}/status", 200, cookie=alice_ck)
                assert st["result"] == "accepted" and st["score_basis_points"] == 10000, (lang, st)
                det = api_call(req, origin, "GET", f"/v2/submissions/{sub_id}/details", 200, cookie=alice_ck)
                assert len(det["groups"]) == 2, (lang, det)
                assert det["groups"][0]["earned_basis_points"] == 4000
                assert det["groups"][1]["earned_basis_points"] == 6000
                print(f"  [PASS] live Docker {lang}: accepted 100/100 (subtasks 40+60, peak={det['cases'][0].get('peak_memory_bytes')}B)", flush=True)

            # Also verify Compilation Error diagnostic on Go/Java/Rust when enabled
            ce_cases = []
            if go_img:
                ce_cases.append(("go", "package main\nfunc main(){ bad syntax }\n"))
            if java_img:
                ce_cases.append(("java", "public class Main { broken }\n"))
            if rust_img:
                ce_cases.append(("rust", "fn main() { let x: i32 = \"nope\"; }\n"))
            for idx, (lang, bad_src) in enumerate(ce_cases):
                sub = api_call(
                    req, origin, "POST", "/v2/practice/submissions", 202, cookie=bob_ck,
                    payload={
                        "problem_id": "P1001", "revision": "v1", "language": lang,
                        "source": bad_src, "request_id": f"k6-ce-{lang}-{idx}",
                    },
                )
                run_worker_once(database_url, lang_env)
                st = api_call(req, origin, "GET", f"/v2/submissions/{sub['submission_id']}/status", 200, cookie=bob_ck)
                assert st["result"] == "compilation_error", (lang, st)
                diag = api_call(req, origin, "GET", f"/v2/submissions/{sub['submission_id']}/compilation-diagnostic", 200, cookie=bob_ck)
                assert diag.get("text"), (lang, diag)
                print(f"  [PASS] live Docker {lang} CE diagnostic verified", flush=True)

            # ── K2: Pass-rate stats, 182-day activity heatmap & public user profile ──
            catalog = api_call(req, origin, "GET", "/v2/problems?q=P1001", 200)
            p1 = next(p for p in catalog["problems"] if p["problem_id"] == "P1001")
            assert p1["accepted_count"] == len(lang_sources), p1
            assert p1["submission_count"] == len(lang_sources) + len(ce_cases), p1

            act = api_call(req, origin, "GET", "/v2/me/activity", 200, cookie=alice_ck)["days"]
            assert sum(d["accepted"] for d in act) == len(lang_sources), act

            pub_prof = api_call(req, origin, "GET", "/v2/users/k-alice/profile", 200)
            assert pub_prof["user_id"] == "k-alice" and pub_prof["public_solved"] == 1
            assert len(pub_prof["recent_submissions"]) >= 1
            assert "source" not in pub_prof["recent_submissions"][0]

            # ── K3: First Blood, Scoreboard CSV & Virtual Contests ──
            sql(
                f"""
                INSERT INTO public.codenexus_v2_contests
                  (contest_id, title, organizer_id, starts_at, ends_at, freeze_at, unfrozen, format, spectator_scoreboard)
                VALUES
                  ('k-past', 'Past ACM', 'k-ops', {now - 7200}, {now - 3600}, NULL, true, 'ACM', true);
                INSERT INTO public.codenexus_v2_contest_problems (contest_id, problem_id, revision) VALUES
                  ('k-past', 'P1001', 'v1');
                INSERT INTO public.codenexus_v2_contest_registrations (contest_id, learner_id) VALUES
                  ('k-past', 'k-alice'), ('k-past', 'k-bob');
                INSERT INTO public.codenexus_v2_submissions
                  (id, learner_id, problem_id, revision, received_at, source, language, contest_id, contest_official, contest_received_at_us)
                VALUES
                  ('kc-1', 'k-alice', 'P1001', 'v1', {now - 6600}, E'import sys\\ndef f(xs):\\n    s = 0\\n    for i in range(len(xs)):\\n        v = int(xs[i])\\n        if v != 0: s += v\\n    return s\\nprint(f(sys.stdin.read().split()[:2]))\\n', 'python3', 'k-past', true, {(now - 6600) * 1000000}),
                  ('kc-2', 'k-bob', 'P1001', 'v1', {now - 6000}, E'import sys\\ndef g(ys):\\n    t = 0\\n    for j in range(len(ys)):\\n        w = int(ys[j])\\n        if w != 0: t += w\\n    return t\\nprint(g(sys.stdin.read().split()[:2]))\\n', 'python3', 'k-past', true, {(now - 6000) * 1000000});
                INSERT INTO public.codenexus_v2_tasks (submission_id, attempt, result) VALUES
                  ('kc-1', 1, '"accepted"'), ('kc-2', 1, '"accepted"');
                """
            )
            sb = api_call(req, origin, "GET", "/v2/contests/k-past/scoreboard", 200, cookie=alice_ck)
            alice_row = next(r for r in sb["rows"] if r["learner_id"] == "k-alice")
            bob_row = next(r for r in sb["rows"] if r["learner_id"] == "k-bob")
            assert alice_row["problem_results"]["P1001"]["first_blood"] is True, alice_row
            assert not bob_row["problem_results"]["P1001"].get("first_blood", False), bob_row

            csv_text = api_call(req, origin, "GET", "/v2/contests/k-past/scoreboard.csv", 200, cookie=alice_ck)
            assert csv_text.startswith("\ufeff") and "[FB]" in csv_text and "k-alice" in csv_text, csv_text

            v_start = api_call(req, origin, "POST", "/v2/contests/k-past/virtual/start", 201, cookie=bob_ck)
            assert v_start["session"]["active"] is True and v_start["session"]["solved"] == 0
            # Submit in virtual mode (unofficial)
            v_sub = api_call(
                req, origin, "POST", "/v2/contests/k-past/problems/P1001/submissions", 202, cookie=bob_ck,
                key="vsub-1",
                payload={"revision": "v1", "language": "python3", "source": "a,b=map(int,input().split());print(a+b)\n"},
            )
            assert v_sub["official"] is False
            run_worker_once(database_url, lang_env)
            v_after = api_call(req, origin, "GET", "/v2/contests/k-past/virtual", 200, cookie=bob_ck)["session"]
            assert v_after["solved"] == 1 and v_after["virtual_rank"] == 1, v_after

            # ── K4: Pairwise AST Plagiarism Scan (incl. total_students & truncated metadata) ──
            plag = api_call(
                req, origin, "POST", "/v2/teacher/plagiarism/scan", 200, bearer=ops_key,
                payload={"scope": "contest", "contest_id": "k-past", "problem_id": "P1001", "min_coverage": 0.65},
            )
            assert plag["submissions_scanned"] == 2 and plag["total_students"] == 2 and plag["truncated"] is False, plag
            assert len(plag["pairs"]) == 1 and plag["pairs"][0]["ordered_coverage"] >= 0.75, plag

            # ── M5/M6: Real-time SSE stream, Prometheus /metrics & active-contest AI anti-cheat gate ──
            sse_body = api_call(req, origin, "GET", f"/v2/submissions/{v_sub['submission_id']}/stream", 200, cookie=bob_ck)
            assert "event: status" in sse_body and '"finished"' in sse_body and "event: done" in sse_body, sse_body

            metrics_body = api_call(req, origin, "GET", "/metrics", 200)
            assert "codenexus_web_requests_total" in metrics_body and "codenexus_active_sessions" in metrics_body, metrics_body

            sql(
                f"""
                INSERT INTO public.codenexus_v2_contests
                  (contest_id, title, organizer_id, starts_at, ends_at, freeze_at, unfrozen, format, spectator_scoreboard)
                VALUES
                  ('k-live', 'Live Contest AI Block', 'k-ops', {now - 600}, {now + 3600}, NULL, false, 'ACM', true);
                INSERT INTO public.codenexus_v2_contest_problems (contest_id, problem_id, revision) VALUES
                  ('k-live', 'P1001', 'v1');
                """
            )
            # Learner attempting context="public" for a problem in a live contest MUST receive 403 contest_ai_disabled
            api_call(
                req, origin, "POST", "/v2/ai/hint", 403, cookie=alice_ck,
                payload={"problem_id": "P1001", "context": "public", "level": 1},
            )

    print("verify_k1_k6: ALL PASSED", flush=True)


if __name__ == "__main__":
    verify_all()
