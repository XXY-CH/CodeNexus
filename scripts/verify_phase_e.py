#!/usr/bin/env python3
"""End-to-end HTTP & Docker acceptance suite for Phase E (E1–E5) intelligent teaching & growth.

Verifies:
- E2 (Error Clustering): assignment & contest error clustering across failing students
      (grouped by verdict, 1-indexed first failing testcase, normalized CE signature,
      and Tree-sitter AST / token-shingle similarity with anonymized excerpts); RBAC
      enforcement (403 student, 404 foreign teacher).
- E1 (Auto Review-Kit Lesson Materials): deterministic Markdown deck generation for both
      assignments and contests embedding class stats, top error clusters, official reference
      solution, and catalog follow-up drills; graceful fallback when use_ai=true without
      external AI configured; RBAC enforcement.
- E3 (Knowledge-Gap Next Problem Recommendations): prioritizes active wrong-book & weak
      knowledge tags, excludes already-solved problems, includes explainable reason text,
      and validates limit bounds.
- E4 (Same-Topic Variant Training): public catalog variant matching excluding source and
      unrelated tags while surfacing shared_tags & solved status; teacher variant endpoint
      returning catalog_variants + ai_status='disabled' (or 'skipped') without external AI,
      and rejecting students (403).
- E5 (Student Long-Term Growth Portfolio): strict privacy scoping — visibility='full' with
      classroom stats for self and active class teacher, visibility='public' with classroom
      omitted and no monthly assignments_completed for unrelated teachers & students; accurate
      First-Try AC rate, languages, 12-month trend, mastery summary, and 404 for unknown users.
"""

from http.cookies import SimpleCookie
import json
import os
import subprocess
import time
from urllib.parse import quote

from bench_status_http import ROOT
from practice_fixture import practice_fixture
from verify_web import COOKIE, REGISTER, SESSION, http_requests, web_fixture


def drain_worker(database_url):
    env = os.environ | {
        "CODENEXUS_DATABASE_URL": database_url,
        "CODENEXUS_PYTHON_IMAGE": os.environ.get(
            "CODENEXUS_PYTHON_IMAGE", "public.ecr.aws/docker/library/python:3.12-alpine"
        ),
    }
    env.pop("CODENEXUS_CPP_IMAGE", None)
    subprocess.run(
        [ROOT / "target/release/codenexus-worker", "--drain"],
        check=True,
        env=env,
        timeout=120,
    )


PASSWORD = "phase-e-acceptance"
TEACHER = "pe-teacher"
FOREIGN_TEACHER = "pe-foreign-teacher"
ALICE = "pe-alice"
BOB = "pe-bob"
CHARLIE = "pe-charlie"
OUTSIDER = "pe-outsider"

DOUBLE_REF = "print(int(input()) * 2)\n"
DOUBLE_BUG_ALICE = """# Alice attempt
val = int(input())
if val == 1:
    print(2)
else:
    print(val + 1)
"""
DOUBLE_BUG_BOB = """# Bob attempt
num = int(input())
if num == 1:
    print(2)
else:
    print(num + 1)
"""
SYNTAX_ERR = "def broken(:\n    print(1)\n"
PLUS1_OK = "print(int(input()) + 1)\n"
SQUARE_WA = "print(0)\n"


def setup_accounts(request, origin, sql):
    headers = {"Origin": origin}
    accounts = (TEACHER, FOREIGN_TEACHER, ALICE, BOB, CHARLIE, OUTSIDER)
    for account in accounts:
        request("POST", REGISTER, 201, payload={"id": account, "password": PASSWORD}, headers=headers)
    sql("""
        UPDATE codenexus_v2_accounts SET role = 'teacher'
        WHERE id IN ('pe-teacher', 'pe-foreign-teacher');
        INSERT INTO codenexus_v2_school_admins (school_id, teacher_id)
        VALUES ('north', 'pe-teacher'), ('south', 'pe-foreign-teacher');
    """)
    cookies = {}
    for account in accounts:
        resp, _ = request("POST", SESSION, 204, payload={"id": account, "password": PASSWORD}, headers=headers)
        cookies[account] = SimpleCookie(resp["Set-Cookie"])[COOKIE].value
    return cookies


def main():
    with practice_fixture() as (_, database_url, upstream, sql):
        with web_fixture(database_url, upstream) as (address, origin):
            request = http_requests(address)
            cookies = setup_accounts(request, origin, sql)

            def api(method, path, expected=200, *, actor=None, payload=None, key=None):
                headers = {"Origin": origin}
                if key:
                    headers["Idempotency-Key"] = key
                resp, body = request(
                    method,
                    path,
                    expected,
                    cookie=cookies[actor] if actor else None,
                    payload=payload,
                    headers=headers,
                )
                if not body:
                    return None
                if "application/json" in (resp.get("Content-Type") or ""):
                    return json.loads(body)
                return body.decode("utf-8", "replace")

            # Seed public catalog problems spanning tags & difficulties
            problems = [
                (
                    "P-E1",
                    {
                        "title": "Double DP Math",
                        "statement": "Read an integer n and output 2 * n.",
                        "difficulty": "basic",
                        "tags": ["dp", "math"],
                        "samples": [{"id": "s1", "input": "1\n", "expected": "2\n"}],
                        "hidden_cases": [
                            {"input": "1\n", "expected": "2\n"},
                            {"input": "2\n", "expected": "4\n"},
                            {"input": "5\n", "expected": "10\n"},
                        ],
                        "limits": {"time_ms": 1000, "memory_mib": 128},
                    },
                ),
                (
                    "P-E2",
                    {
                        "title": "Intro Plus One",
                        "statement": "Read n and output n + 1.",
                        "difficulty": "introductory",
                        "tags": ["math"],
                        "samples": [{"id": "s1", "input": "4\n", "expected": "5\n"}],
                        "hidden_cases": [{"input": "4\n", "expected": "5\n"}],
                        "limits": {"time_ms": 1000, "memory_mib": 128},
                    },
                ),
                (
                    "P-E3",
                    {
                        "title": "Basic DP Square",
                        "statement": "Read n and output n * n.",
                        "difficulty": "basic",
                        "tags": ["dp"],
                        "samples": [{"id": "s1", "input": "3\n", "expected": "9\n"}],
                        "hidden_cases": [{"input": "3\n", "expected": "9\n"}],
                        "limits": {"time_ms": 1000, "memory_mib": 128},
                    },
                ),
                (
                    "P-E4",
                    {
                        "title": "Intermediate DP Greedy",
                        "statement": "Read n and output n + 10.",
                        "difficulty": "intermediate",
                        "tags": ["dp", "greedy"],
                        "samples": [{"id": "s1", "input": "5\n", "expected": "15\n"}],
                        "hidden_cases": [{"input": "5\n", "expected": "15\n"}],
                        "limits": {"time_ms": 1000, "memory_mib": 128},
                    },
                ),
                (
                    "P-E5",
                    {
                        "title": "Unrelated Graph Echo",
                        "statement": "Read n and output n.",
                        "difficulty": "basic",
                        "tags": ["graph"],
                        "samples": [{"id": "s1", "input": "1\n", "expected": "1\n"}],
                        "hidden_cases": [{"input": "1\n", "expected": "1\n"}],
                        "limits": {"time_ms": 1000, "memory_mib": 128},
                    },
                ),
            ]
            now_pub = int(time.time()) - 60
            for pid, draft in problems:
                base = f"/v2/teacher/problems/{quote(pid, safe='')}"
                api("PUT", f"{base}/draft?revision=v1", 204, actor=TEACHER, payload=draft)
                api(
                    "POST",
                    f"{base}/publish?revision=v1",
                    204,
                    actor=TEACHER,
                    payload={"visibility": "public_at", "public_at": now_pub},
                )

            # Official reference solution for P-E1 (embedded into Review Kit)
            api(
                "PUT",
                "/v2/teacher/problems/P-E1/revisions/v1/reference-solutions",
                204,
                actor=TEACHER,
                payload={"references": [{"language": "python3", "source": DOUBLE_REF}]},
            )

            # Create North & South school rosters
            north = api(
                "POST",
                "/v2/schools/north/rosters/2026/10",
                200,
                actor=TEACHER,
                payload={"classes": [{"label": "1", "students": [ALICE, BOB, CHARLIE], "teachers": [TEACHER]}]},
            )
            api(
                "POST",
                "/v2/schools/south/rosters/2026/10",
                200,
                actor=FOREIGN_TEACHER,
                payload={"classes": [{"label": "1", "students": [OUTSIDER], "teachers": [FOREIGN_TEACHER]}]},
            )
            class_id = north["classes"][0]["class_id"]
            cls_base = f"/v2/classes/{quote(class_id, safe='')}"
            now = int(time.time())

            # Create assignment on P-E1
            api(
                "POST",
                f"{cls_base}/assignments",
                201,
                actor=TEACHER,
                payload={
                    "assignment_id": "assign-e1",
                    "problem_id": "P-E1",
                    "revision": "v1",
                    "deadline": now + 3600,
                },
            )

            # Submit failing assignment attempts: Alice & Bob same structural WA on Case #2, Charlie CE
            sub_alice_asgn = api(
                "POST",
                f"{cls_base}/assignments/assign-e1/submissions",
                202,
                actor=ALICE,
                key="pe-asgn-alice",
                payload={"language": "python3", "source": DOUBLE_BUG_ALICE},
            )["submission_id"]
            api(
                "POST",
                f"{cls_base}/assignments/assign-e1/submissions",
                202,
                actor=BOB,
                key="pe-asgn-bob",
                payload={"language": "python3", "source": DOUBLE_BUG_BOB},
            )
            api(
                "POST",
                f"{cls_base}/assignments/assign-e1/submissions",
                202,
                actor=CHARLIE,
                key="pe-asgn-charlie",
                payload={"language": "python3", "source": SYNTAX_ERR},
            )

            # Teacher adds 1 line annotation on Alice's assignment submission (checked in E5)
            api(
                "POST",
                f"{cls_base}/assignments/assign-e1/submissions/{quote(sub_alice_asgn, safe='')}/annotations",
                201,
                actor=TEACHER,
                payload={"line_number": 5, "body": "Multiply by 2 instead of adding 1."},
            )

            # Create an active contest with P-E1 for Contest E2 & E1
            contest_id = "phase-e-contest"
            api(
                "POST",
                "/v2/contests",
                200,
                actor=TEACHER,
                payload={
                    "contest_id": contest_id,
                    "title": "Phase E Review Cup",
                    "format": "ACM",
                    "starts_at": now - 60,
                    "ends_at": now + 3600,
                    "spectator_scoreboard": True,
                    "problems": [{"problem_id": "P-E1", "revision": "v1"}],
                },
            )
            api("POST", f"/v2/contests/{contest_id}/register", 204, actor=ALICE)
            api("POST", f"/v2/contests/{contest_id}/register", 204, actor=BOB)
            api(
                "POST",
                f"/v2/contests/{contest_id}/problems/P-E1/submissions",
                202,
                actor=ALICE,
                key="pe-ct-alice",
                payload={"revision": "v1", "language": "python3", "source": DOUBLE_BUG_ALICE},
            )
            api(
                "POST",
                f"/v2/contests/{contest_id}/problems/P-E1/submissions",
                202,
                actor=BOB,
                key="pe-ct-bob",
                payload={"revision": "v1", "language": "python3", "source": DOUBLE_BUG_BOB},
            )

            # Public practice submissions for E3 (recommendations) & E5 (growth portfolio):
            # Alice solves P-E2 (math, introductory) on FIRST TRY, fails P-E3 (dp, basic -> wrong book)
            api(
                "POST",
                "/v2/practice/submissions",
                202,
                actor=ALICE,
                payload={
                    "problem_id": "P-E2",
                    "revision": "v1",
                    "language": "python3",
                    "source": PLUS1_OK,
                    "request_id": "pe-pub-e2-ac",
                },
            )
            api(
                "POST",
                "/v2/practice/submissions",
                202,
                actor=ALICE,
                payload={
                    "problem_id": "P-E3",
                    "revision": "v1",
                    "language": "python3",
                    "source": SQUARE_WA,
                    "request_id": "pe-pub-e3-wa",
                },
            )

            # Drain all queued submissions in real Docker sandbox
            drain_worker(database_url)

            # ─── E2: Assignment Error Clustering ─────────────────────────────
            ec_url = f"{cls_base}/assignments/assign-e1/error-clusters"
            api("GET", ec_url, 403, actor=ALICE)
            api("GET", ec_url, 404, actor=FOREIGN_TEACHER)

            ec = api("GET", ec_url, 200, actor=TEACHER)
            assert ec["scope_kind"] == "assignment"
            assert ec["problem_id"] == "P-E1"
            assert ec["summary"]["enrolled_count"] == 3
            assert ec["summary"]["submitted_count"] == 3
            assert ec["summary"]["accepted_count"] == 0
            assert ec["summary"]["failing_student_count"] == 3
            clusters = ec["clusters"]
            assert len(clusters) == 2, f"expected 2 error clusters, got {clusters}"

            top = clusters[0]
            assert top["student_count"] == 2
            assert top["verdict"] == "wrong_answer"
            assert top["first_failing_case"] == 2
            assert top["ast_similarity_avg"] >= 0.55
            assert len(top["sample_submission_ids"]) == 2
            assert top["anonymized_excerpt"].strip() != ""

            ce = clusters[1]
            assert ce["student_count"] == 1
            assert ce["verdict"] == "compilation_error"
            assert ce.get("compiler_signature")
            print("[PASS] E2: assignment error clustering (AST/case grouping, CE signature, RBAC)")

            # ─── E1: Automatic Review-Kit Lesson Material (Assignment & Contest) ──
            rk_url = f"{cls_base}/assignments/assign-e1/review-kit"
            api("POST", rk_url, 403, actor=ALICE, payload={"use_ai": False})
            api("POST", rk_url, 404, actor=FOREIGN_TEACHER, payload={"use_ai": False})

            rk = api("POST", rk_url, 200, actor=TEACHER, payload={"use_ai": False})
            assert rk["scope_kind"] == "assignment"
            assert rk["ai_enhanced"] is False
            assert rk.get("ai_model") is None
            assert len(rk["clusters"]) == 2
            assert len(rk["follow_up_variants"]) >= 1
            md = rk["markdown"]
            assert "P-E1" in md and "Double DP Math" in md
            assert "int(input()) * 2" in md, "official reference solution missing from review kit"
            assert "2 人" in md or "2人" in md

            # Graceful deterministic fallback when use_ai=True without external AI configured
            rk_ai_fallback = api("POST", rk_url, 200, actor=TEACHER, payload={"use_ai": True})
            assert rk_ai_fallback["ai_enhanced"] is False
            assert "P-E1" in rk_ai_fallback["markdown"]

            # Contest E2 & E1
            c_ec_url = f"/v2/contests/{contest_id}/problems/P-E1/error-clusters"
            c_rk_url = f"/v2/contests/{contest_id}/problems/P-E1/review-kit"
            api("GET", c_ec_url, 403, actor=ALICE)
            api("GET", c_ec_url, 404, actor=FOREIGN_TEACHER)
            c_ec = api("GET", c_ec_url, 200, actor=TEACHER)
            assert c_ec["scope_kind"] == "contest"
            assert len(c_ec["clusters"]) == 1
            assert c_ec["clusters"][0]["student_count"] == 2
            assert c_ec["clusters"][0]["first_failing_case"] == 2

            c_rk = api("POST", c_rk_url, 200, actor=TEACHER, payload={"use_ai": False})
            assert c_rk["scope_kind"] == "contest"
            assert "P-E1" in c_rk["markdown"]
            print("[PASS] E1: automatic review-kit lesson materials (assignment + contest + AI fallback)")

            # ─── E3: Knowledge-Gap Next Problem Recommendations ──────────────
            api("GET", "/v2/me/recommendations?limit=0", 400, actor=ALICE)
            api("GET", "/v2/me/recommendations?limit=50", 400, actor=ALICE)
            recs_resp = api("GET", "/v2/me/recommendations?limit=5", 200, actor=ALICE)
            recs = recs_resp["recommendations"]
            rec_ids = [r["problem_id"] for r in recs]
            assert "P-E2" not in rec_ids, "already solved P-E2 must not be recommended"
            assert "P-E3" in rec_ids, f"wrong-book problem P-E3 missing from recommendations: {rec_ids}"
            e3_item = next(r for r in recs if r["problem_id"] == "P-E3")
            assert e3_item["in_wrong_book"] is True
            assert e3_item["target_tag"] == "dp"
            assert e3_item["reason"].strip() != ""
            assert recs[0]["problem_id"] == "P-E3", f"wrong-book problem should rank #1, got {recs[0]}"
            print("[PASS] E3: knowledge-gap recommendations (wrong-book boost, solved exclusion, explainability)")

            # ─── E4: Same-Topic Variant Training (Public + Teacher) ──────────
            api("GET", "/v2/problems/P-E1/variants?limit=0", 400, actor=ALICE)
            pv = api("GET", "/v2/problems/P-E1/variants?limit=5", 200, actor=ALICE)
            assert pv["source_problem_id"] == "P-E1"
            v_ids = [v["problem_id"] for v in pv["variants"]]
            assert "P-E1" not in v_ids
            assert "P-E5" not in v_ids, "unrelated graph problem must not match dp/math variants"
            assert "P-E3" in v_ids and "P-E4" in v_ids and "P-E2" in v_ids
            v_by_id = {v["problem_id"]: v for v in pv["variants"]}
            assert v_by_id["P-E2"]["solved"] is True
            assert v_by_id["P-E3"]["solved"] is False
            assert "dp" in v_by_id["P-E3"]["shared_tags"]

            # Teacher variant generator
            tv_url = "/v2/teacher/problems/P-E1/variants"
            api("POST", tv_url, 403, actor=ALICE, payload={"count": 1, "generate_ai_draft": True})
            tv_ai = api(
                "POST",
                tv_url,
                200,
                actor=TEACHER,
                payload={"count": 1, "generate_ai_draft": True, "save_as_draft": True},
            )
            assert tv_ai["ai_status"] == "disabled"
            assert tv_ai["generated_drafts"] == []
            assert len(tv_ai["catalog_variants"]) >= 2

            tv_cat = api("POST", tv_url, 200, actor=TEACHER, payload={"generate_ai_draft": False})
            assert tv_cat["ai_status"] == "skipped"
            assert len(tv_cat["catalog_variants"]) >= 2
            print("[PASS] E4: same-topic variant matching and teacher generator RBAC + deterministic fallback")

            # ─── E5: Student Long-Term Growth Portfolio & Privacy ────────────
            api("GET", "/v2/users/nonexistent-account-e5/growth-portfolio", 404, actor=ALICE)

            # 1) Self view -> full visibility with classroom stats
            self_pf = api("GET", f"/v2/users/{ALICE}/growth-portfolio", 200, actor=ALICE)
            assert self_pf["visibility"] == "full"
            assert self_pf["profile"]["account_id"] == ALICE
            assert self_pf["profile"]["public_solved"] == 1
            assert self_pf["profile"]["practice_score"] == 1
            assert self_pf["metrics"]["first_try_ac_rate_bp"] == 10000
            assert self_pf["metrics"]["first_try_solved_count"] == 1
            assert self_pf["metrics"]["wrong_book_active"] >= 1
            assert len(self_pf["languages"]) >= 1
            assert self_pf["languages"][0]["language"] == "python3"
            assert 1 <= len(self_pf["monthly_trend"]) <= 12
            assert self_pf["monthly_trend"][-1]["newly_solved"] == 1
            assert self_pf["monthly_trend"][-1]["points_earned"] == 1
            assert self_pf["classroom"] is not None
            assert self_pf["classroom"]["total_assignments"] == 1
            assert self_pf["classroom"]["submitted_assignments"] == 1
            assert self_pf["classroom"]["annotations_received"] == 1
            assert any("assignments_completed" in pt for pt in self_pf["monthly_trend"])

            # 2) Active class teacher -> full visibility with classroom stats
            teacher_pf = api("GET", f"/v2/users/{ALICE}/growth-portfolio", 200, actor=TEACHER)
            assert teacher_pf["visibility"] == "full"
            assert teacher_pf["classroom"] is not None
            assert teacher_pf["classroom"]["annotations_received"] == 1

            # 3) Foreign teacher (NOT teaching Alice) -> strictly public visibility
            foreign_pf = api("GET", f"/v2/users/{ALICE}/growth-portfolio", 200, actor=FOREIGN_TEACHER)
            assert foreign_pf["visibility"] == "public"
            assert "classroom" not in foreign_pf or foreign_pf["classroom"] is None
            assert all("assignments_completed" not in pt for pt in foreign_pf["monthly_trend"])

            # 4) Unrelated student -> strictly public visibility (no classroom or private wrong-book leaks)
            outsider_pf = api("GET", f"/v2/users/{ALICE}/growth-portfolio", 200, actor=OUTSIDER)
            assert outsider_pf["visibility"] == "public"
            assert "classroom" not in outsider_pf or outsider_pf["classroom"] is None
            assert outsider_pf["metrics"]["wrong_book_active"] == 0
            assert outsider_pf["metrics"]["wrong_book_mastered"] == 0
            assert all("assignments_completed" not in pt for pt in outsider_pf["monthly_trend"])
            print("[PASS] E5: growth portfolio metrics, 12-month trend, and strict teacher/public privacy boundary")

    print("PHASE_E_E2E_OK")


if __name__ == "__main__":
    main()
