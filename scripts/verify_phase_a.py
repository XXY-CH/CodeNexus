#!/usr/bin/env python3
"""End-to-end HTTP & Docker acceptance suite for Phase A (A1–A5) teaching workflow.

Verifies:
- A5 (Tiered Instruction): class tier assignment (GET/PUT /v2/classes/{c}/tiers),
      tiered single assignment & tiered multi-problem homework student filtering + RBAC,
      and backward-compatible untiered assignment JSON (target_tiers omitted when None).
- A1 (Teacher Code Annotations): line-level teacher comments on student submissions,
      read access for teacher + owning student, 404 isolation for peers & foreign teachers,
      student write rejection (403), validation, ordering, and deletion.
- A3 (Individual Deadline Extensions): closed expired assignment (allow_late=false) rejects
      submission (409 deadline_passed), teacher grants individual extension -> student submits
      and scores on_time (10000 bp) while non-extended peer remains blocked -> revoke extension.
- A2 (Assignment Revision Loop): teacher requests revision on closed assignment -> unlocks
      resubmission even past deadline -> student resubmits -> status auto-advances to submitted
      with revision_submission_id -> teacher rejects -> student resubmits again -> teacher approves
      -> submission closes again.
- A4 (Grade Appeals & Immutable Audit): student submits appeal -> isolated from classmates ->
      teacher resolves with override_score_bp=8500 -> immutable against re-resolution ->
      both student grade & teacher report immediately reflect 8500 bp.
"""

from contextlib import contextmanager
import csv
from http.cookies import SimpleCookie
from io import StringIO
import json
from time import time
from urllib.parse import quote

from practice_fixture import practice_fixture
from verify_web import COOKIE, REGISTER, SESSION, http_requests, run_worker, web_fixture


PASSWORD = "phase-a-acceptance"
TEACHER = "north-teacher"
FOREIGN_TEACHER = "south-teacher"
STU_ADV = "stu-advanced"
STU_FND = "stu-foundation"
STU_OUT = "south-student"
PROBLEM = "P-A100"
REVISION = "v1"
AUTHOR_PROBLEM = "/v2/teacher/problems/" + quote(PROBLEM, safe="")

DRAFT = {
    "title": "Phase A Plus One",
    "statement": "Read an integer and print x + 1.",
    "difficulty": "introductory",
    "tags": ["math"],
    "samples": [{"id": "s1", "input": "1\n", "expected": "2\n"}],
    "hidden_cases": [{"input": "41\n", "expected": "42\n"}],
    "limits": {"time_ms": 1000, "memory_mib": 128},
    "subtasks": [{"case_count": 1, "score_basis_points": 10000}],
}
WRONG_SOURCE = "# line 1 comment\nprint(0)\n"
CORRECT_SOURCE = "# fixed\nprint(int(input()) + 1)\n"


def setup_accounts(request, origin, sql, cookie_name=COOKIE):
    headers = {"Origin": origin}
    accounts = (TEACHER, FOREIGN_TEACHER, STU_ADV, STU_FND, STU_OUT)
    for account in accounts:
        request("POST", REGISTER, 201, payload={"id": account, "password": PASSWORD}, headers=headers)
    sql("""
        UPDATE codenexus_v2_accounts SET role = 'teacher'
        WHERE id IN ('north-teacher', 'south-teacher');
        INSERT INTO codenexus_v2_school_admins (school_id, teacher_id)
        VALUES ('north', 'north-teacher'), ('south', 'south-teacher');
    """)
    cookies = {}
    for account in accounts:
        response, _ = request(
            "POST", SESSION, 204, payload={"id": account, "password": PASSWORD}, headers=headers
        )
        cookies[account] = SimpleCookie(response["Set-Cookie"])[cookie_name].value
    return cookies


def phase_a_api(request, origin, cookies):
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
        if path.endswith("/report.csv") and expected == 200:
            assert resp.get_content_type() == "text/csv"
            return list(csv.DictReader(StringIO(body.decode("utf-8-sig"))))
        if "application/json" in (resp.get("Content-Type") or ""):
            return json.loads(body)
        return body.decode("utf-8", "replace")

    return api


@contextmanager
def phase_a_fixture(gateway=web_fixture, *, cookie_name=COOKIE):
    with practice_fixture() as (_, database_url, upstream, sql):
        with gateway(database_url, upstream) as (address, origin):
            request = http_requests(address, cookie_name=cookie_name)
            cookies = setup_accounts(request, origin, sql, cookie_name)
            api = phase_a_api(request, origin, cookies)

            # Seed problem & school rosters
            api("PUT", f"{AUTHOR_PROBLEM}/draft?revision={REVISION}", 204, actor=TEACHER, payload=DRAFT)
            api("POST", f"{AUTHOR_PROBLEM}/publish?revision={REVISION}", 204, actor=TEACHER, payload={"visibility": "scoped"})

            north = api(
                "POST",
                "/v2/schools/north/rosters/2026/10",
                200,
                actor=TEACHER,
                payload={"classes": [{"label": "1", "students": [STU_ADV, STU_FND], "teachers": [TEACHER]}]},
            )
            api(
                "POST",
                "/v2/schools/south/rosters/2026/10",
                200,
                actor=FOREIGN_TEACHER,
                payload={"classes": [{"label": "1", "students": [STU_OUT], "teachers": [FOREIGN_TEACHER]}]},
            )
            class_id = north["classes"][0]["class_id"]
            cls_base = f"/v2/classes/{quote(class_id, safe='')}"

            # ─── A5: Class Tiers & Tiered Publication ────────────────────────
            initial_tiers = api("GET", f"{cls_base}/tiers", 200, actor=TEACHER)
            assert {e["learner_id"]: e["tier"] for e in initial_tiers["tiers"]} == {
                STU_ADV: "standard",
                STU_FND: "standard",
            }
            stu_own_tier = api("GET", f"{cls_base}/tiers", 200, actor=STU_ADV)
            assert [e["learner_id"] for e in stu_own_tier["tiers"]] == [STU_ADV]
            api(
                "PUT",
                f"{cls_base}/tiers",
                403,
                actor=STU_ADV,
                payload={"tiers": [{"learner_id": STU_ADV, "tier": "advanced"}]},
            )
            api("GET", f"{cls_base}/tiers", 404, actor=FOREIGN_TEACHER)
            api(
                "PUT",
                f"{cls_base}/tiers",
                400,
                actor=TEACHER,
                payload={"tiers": [{"learner_id": STU_ADV, "tier": "platinum"}]},
            )
            api(
                "PUT",
                f"{cls_base}/tiers",
                400,
                actor=TEACHER,
                payload={"tiers": [{"learner_id": STU_OUT, "tier": "advanced"}]},
            )
            updated_tiers = api(
                "PUT",
                f"{cls_base}/tiers",
                200,
                actor=TEACHER,
                payload={
                    "tiers": [
                        {"learner_id": STU_ADV, "tier": "advanced"},
                        {"learner_id": STU_FND, "tier": "foundation"},
                    ]
                },
            )
            assert {e["learner_id"]: e["tier"] for e in updated_tiers["tiers"]} == {
                STU_ADV: "advanced",
                STU_FND: "foundation",
            }

            now = int(time())
            # Tiered single assignment targeting only "advanced"
            adv_asgn = api(
                "POST",
                f"{cls_base}/assignments",
                201,
                actor=TEACHER,
                payload={
                    "assignment_id": "asgn-adv",
                    "problem_id": PROBLEM,
                    "revision": REVISION,
                    "deadline": now + 3600,
                    "target_tiers": ["advanced"],
                },
            )
            assert adv_asgn["target_tiers"] == ["advanced"]
            assert any(a["assignment_id"] == "asgn-adv" for a in api("GET", f"{cls_base}/assignments", actor=STU_ADV)["assignments"])
            assert not any(a["assignment_id"] == "asgn-adv" for a in api("GET", f"{cls_base}/assignments", actor=STU_FND)["assignments"])
            api("GET", f"{cls_base}/assignments/asgn-adv", 404, actor=STU_FND)
            api(
                "POST",
                f"{cls_base}/assignments/asgn-adv/submissions",
                404,
                actor=STU_FND,
                key="tiered-blocked",
                payload={"language": "python3", "source": CORRECT_SOURCE},
            )
            adv_report = api("GET", f"{cls_base}/assignments/asgn-adv/report", actor=TEACHER)
            assert [l["learner_id"] for l in adv_report["learners"]] == [STU_ADV]

            # Tiered multi-problem homework targeting only "foundation"
            api(
                "PUT",
                f"{cls_base}/homework/hw-fnd",
                200,
                actor=TEACHER,
                payload={
                    "title": "Foundation Drill",
                    "deadline": now + 3600,
                    "allow_late": True,
                    "target_tiers": ["foundation"],
                    "problems": [{"problem_id": PROBLEM, "revision": REVISION}],
                },
            )
            api("POST", f"{cls_base}/homework/hw-fnd/publish", 200, actor=TEACHER)
            api("GET", f"{cls_base}/homework/hw-fnd", 200, actor=STU_FND)
            api("GET", f"{cls_base}/homework/hw-fnd", 404, actor=STU_ADV)
            hw_fnd_report = api("GET", f"{cls_base}/homework/hw-fnd/report", actor=TEACHER)
            assert [l["learner_id"] for l in hw_fnd_report["learners"]] == [STU_FND]

            # Untiered assignment: target_tiers omitted from JSON, visible to both students
            all_asgn = api(
                "POST",
                f"{cls_base}/assignments",
                201,
                actor=TEACHER,
                payload={
                    "assignment_id": "asgn-all",
                    "problem_id": PROBLEM,
                    "revision": REVISION,
                    "deadline": now + 3600,
                },
            )
            assert "target_tiers" not in all_asgn
            api("GET", f"{cls_base}/assignments/asgn-all", 200, actor=STU_ADV)
            api("GET", f"{cls_base}/assignments/asgn-all", 200, actor=STU_FND)
            print("[PASS] A5: class tiers, tiered single & homework publication, and RBAC isolation")

            # ─── A1: Teacher Line-Level Code Annotations ─────────────────────
            wrong_receipt = api(
                "POST",
                f"{cls_base}/assignments/asgn-all/submissions",
                202,
                actor=STU_ADV,
                key="a1-wrong-sub",
                payload={"language": "python3", "source": WRONG_SOURCE},
            )
            wrong_sub_id = wrong_receipt["submission_id"]
            run_worker(database_url)
            grade_before = api("GET", f"{cls_base}/assignments/asgn-all/grade", actor=STU_ADV)
            assert grade_before["on_time"]["score_basis_points"] == 0

            ann_base = f"{cls_base}/assignments/asgn-all/submissions/{quote(wrong_sub_id, safe='')}/annotations"
            # Validation & student write rejection
            api("POST", ann_base, 400, actor=TEACHER, payload={"line_number": 0, "body": "bad line"})
            api("POST", ann_base, 400, actor=TEACHER, payload={"line_number": 1, "body": "   "})
            api("POST", ann_base, 403, actor=STU_ADV, payload={"line_number": 2, "body": "student cannot annotate"})

            ann2 = api(
                "POST",
                ann_base,
                201,
                actor=TEACHER,
                payload={"line_number": 2, "body": "Do not hardcode 0; read input()."},
            )
            ann1 = api(
                "POST",
                ann_base,
                201,
                actor=TEACHER,
                payload={"line_number": 1, "body": "Good comment style."},
            )
            assert ann1["author_id"] == TEACHER and ann1["line_number"] == 1
            # Ordered ascending by line_number
            teacher_anns = api("GET", ann_base, actor=TEACHER)["annotations"]
            assert [a["line_number"] for a in teacher_anns] == [1, 2]
            student_anns = api("GET", ann_base, actor=STU_ADV)["annotations"]
            assert [a["id"] for a in student_anns] == [ann1["id"], ann2["id"]]
            # Peer & foreign teacher cannot read annotations
            api("GET", ann_base, 404, actor=STU_FND)
            api("GET", ann_base, 404, actor=FOREIGN_TEACHER)
            # Student cannot delete; teacher deletes ann2
            api("DELETE", f"{cls_base}/assignments/asgn-all/annotations/{ann2['id']}", 403, actor=STU_ADV)
            api("DELETE", f"{cls_base}/assignments/asgn-all/annotations/{ann2['id']}", 204, actor=TEACHER)
            remaining_anns = api("GET", ann_base, actor=STU_ADV)["annotations"]
            assert [a["id"] for a in remaining_anns] == [ann1["id"]]
            print("[PASS] A1: line-level teacher code annotations, RBAC, ordering, and deletion")

            # ─── A3: Individual Deadline Extensions ──────────────────────────
            # Create a closed expired homework question (allow_late=false, deadline in the past)
            past_deadline = now - 600
            api(
                "PUT",
                f"{cls_base}/homework/hw-closed",
                200,
                actor=TEACHER,
                payload={
                    "title": "Closed Quiz",
                    "deadline": past_deadline,
                    "allow_late": False,
                    "problems": [{"problem_id": PROBLEM, "revision": REVISION}],
                },
            )
            hw_closed = api("POST", f"{cls_base}/homework/hw-closed/publish", 200, actor=TEACHER)
            closed_aid = hw_closed["questions"][0]["assignment_id"]
            closed_base = f"{cls_base}/assignments/{quote(closed_aid, safe='')}"

            # Both students blocked before extension
            api(
                "POST",
                f"{closed_base}/submissions",
                409,
                actor=STU_ADV,
                key="a3-before-ext",
                payload={"language": "python3", "source": CORRECT_SOURCE},
            )
            # Extension must exceed base deadline
            api(
                "PUT",
                f"{closed_base}/learners/{STU_ADV}/extension",
                400,
                actor=TEACHER,
                payload={"extended_deadline": past_deadline, "reason": "too early"},
            )
            # Teacher grants extension to STU_ADV
            ext_deadline = now + 3600
            ext_rec = api(
                "PUT",
                f"{closed_base}/learners/{STU_ADV}/extension",
                200,
                actor=TEACHER,
                payload={"extended_deadline": ext_deadline, "reason": "Medical leave"},
            )
            assert ext_rec["extended_deadline"] == ext_deadline
            # STU_ADV can submit and is graded on_time; STU_FND remains blocked!
            api(
                "POST",
                f"{closed_base}/submissions",
                202,
                actor=STU_ADV,
                key="a3-after-ext",
                payload={"language": "python3", "source": CORRECT_SOURCE},
            )
            api(
                "POST",
                f"{closed_base}/submissions",
                409,
                actor=STU_FND,
                key="a3-peer-blocked",
                payload={"language": "python3", "source": CORRECT_SOURCE},
            )
            run_worker(database_url)
            adv_closed_grade = api("GET", f"{closed_base}/grade", actor=STU_ADV)
            assert adv_closed_grade["on_time"]["score_basis_points"] == 10000
            assert adv_closed_grade["late"] is None
            closed_rep = api("GET", f"{closed_base}/report", actor=TEACHER)
            adv_rep_row = next(r for r in closed_rep["learners"] if r["learner_id"] == STU_ADV)
            assert adv_rep_row["on_time"]["score_basis_points"] == 10000
            homework = f"{cls_base}/homework/hw-closed"
            assert api("GET", f"{homework}/grade", actor=STU_ADV)["questions"][0] == adv_closed_grade
            appeal = api("POST", f"{closed_base}/appeals", 201, actor=STU_ADV,
                         payload={"reason": "Review homework score"})
            api("POST", f"{closed_base}/appeals/{appeal['id']}/resolve", actor=TEACHER,
                payload={"approved": True, "override_score_bp": 8750, "teacher_reply": "Reviewed"})
            updated = api("GET", f"{homework}/grade", actor=STU_ADV)["questions"][0]
            assert updated["on_time"]["score_basis_points"] == 8750 and updated["late"] is None
            report = api("GET", f"{homework}/report", actor=TEACHER)["questions"][0]
            assert updated in report["learners"], report
            # Delete extension and confirm removed from workflow
            api("DELETE", f"{closed_base}/learners/{STU_ADV}/extension", 204, actor=TEACHER)
            wf_after_del = api("GET", f"{closed_base}/workflow", actor=TEACHER)
            assert wf_after_del["extensions"] == []
            print("[PASS] A3: individual deadline extension, on-time grading, peer isolation, and revocation")

            # ─── A2: Assignment Revision Loop ────────────────────────────────
            # STU_FND is still past the closed deadline; teacher requests revision
            rev_req = api(
                "POST",
                f"{closed_base}/learners/{STU_FND}/revision-request",
                200,
                actor=TEACHER,
                payload={"teacher_note": "Fix edge case and resubmit"},
            )
            assert rev_req["status"] == "required"
            api("POST", f"{closed_base}/learners/{STU_FND}/revision-review", 404,
                actor=TEACHER, payload={"approved": True, "teacher_note": "Premature"})
            # Revision open unlocks resubmission even when allow_late=false and deadline passed
            rev_sub_1 = api(
                "POST",
                f"{closed_base}/submissions",
                202,
                actor=STU_FND,
                key="a2-rev-sub-1",
                payload={"language": "python3", "source": WRONG_SOURCE},
            )["submission_id"]
            wf_sub_1 = api("GET", f"{closed_base}/workflow", actor=TEACHER)
            fnd_rev_1 = next(r for r in wf_sub_1["revisions"] if r["learner_id"] == STU_FND)
            assert fnd_rev_1["status"] == "submitted"
            assert fnd_rev_1["revision_submission_id"] == rev_sub_1

            # Teacher rejects first revision -> remains open for second attempt
            rev_rej = api(
                "POST",
                f"{closed_base}/learners/{STU_FND}/revision-review",
                200,
                actor=TEACHER,
                payload={"approved": False, "teacher_note": "Still outputs 0"},
            )
            assert rev_rej["status"] == "rejected"
            rev_sub_2 = api(
                "POST",
                f"{closed_base}/submissions",
                202,
                actor=STU_FND,
                key="a2-rev-sub-2",
                payload={"language": "python3", "source": CORRECT_SOURCE},
            )["submission_id"]
            wf_sub_2 = api("GET", f"{closed_base}/workflow", actor=STU_FND)
            assert len(wf_sub_2["revisions"]) == 1
            assert wf_sub_2["revisions"][0]["status"] == "submitted"
            assert wf_sub_2["revisions"][0]["revision_submission_id"] == rev_sub_2

            # Teacher approves revision -> closed assignment rejects further submissions
            rev_ok = api(
                "POST",
                f"{closed_base}/learners/{STU_FND}/revision-review",
                200,
                actor=TEACHER,
                payload={"approved": True, "teacher_note": "Correct now"},
            )
            assert rev_ok["status"] == "approved"
            api(
                "POST",
                f"{closed_base}/submissions",
                409,
                actor=STU_FND,
                key="a2-after-approved",
                payload={"language": "python3", "source": CORRECT_SOURCE},
            )
            print("[PASS] A2: revision request -> auto-submitted -> reject -> resubmit -> approve loop")

            # ─── A4: Grade Appeals & Immutable Score Override ────────────────
            appeal_base = f"{cls_base}/assignments/asgn-all/appeals"
            appeal = api(
                "POST",
                appeal_base,
                201,
                actor=STU_ADV,
                payload={"submission_id": wrong_sub_id, "reason": "Request partial credit for approach"},
            )
            assert appeal["status"] == "open" and appeal["learner_id"] == STU_ADV
            # Peer cannot see STU_ADV's appeal
            assert api("GET", appeal_base, actor=STU_FND)["appeals"] == []
            assert len(api("GET", appeal_base, actor=TEACHER)["appeals"]) == 1
            # Student cannot resolve own appeal
            api(
                "POST",
                f"{appeal_base}/{appeal['id']}/resolve",
                403,
                actor=STU_ADV,
                payload={"approved": True, "override_score_bp": 10000, "teacher_reply": "self"},
            )
            # Teacher approves with override_score_bp = 8500
            resolved = api(
                "POST",
                f"{appeal_base}/{appeal['id']}/resolve",
                200,
                actor=TEACHER,
                payload={
                    "approved": True,
                    "override_score_bp": 8500,
                    "teacher_reply": "Partial credit granted after manual review",
                },
            )
            assert resolved["status"] == "approved"
            assert resolved["override_score_bp"] == 8500
            assert resolved["handled_by"] == TEACHER
            # Immutable once resolved (cannot re-resolve)
            api(
                "POST",
                f"{appeal_base}/{appeal['id']}/resolve",
                400,
                actor=TEACHER,
                payload={"approved": False, "teacher_reply": "change mind"},
            )
            # Both student grade and teacher report now reflect override 8500 bp!
            grade_after = api("GET", f"{cls_base}/assignments/asgn-all/grade", actor=STU_ADV)
            assert grade_after["on_time"]["score_basis_points"] == 8500
            rep_after = api("GET", f"{cls_base}/assignments/asgn-all/report", actor=TEACHER)
            adv_after = next(r for r in rep_after["learners"] if r["learner_id"] == STU_ADV)
            assert adv_after["on_time"]["score_basis_points"] == 8500
            wf_all_stu = api("GET", f"{cls_base}/assignments/asgn-all/workflow", actor=STU_ADV)
            assert len(wf_all_stu["appeals"]) == 1 and wf_all_stu["appeals"][0]["override_score_bp"] == 8500
            print("[PASS] A4: grade appeal creation, isolation, immutable resolution, and 8500 bp score override")

            yield api, cookies, class_id, wrong_sub_id, database_url, upstream


def main():
    with phase_a_fixture():
        print("ALL PHASE A (A1-A5) CHECKS PASSED!")


if __name__ == "__main__":
    main()
