#!/usr/bin/env python3
"""End-to-end HTTP & Docker acceptance suite for Phase B (B1–B5) student practice experience.

Verifies:
- B1 (Automatic Wrong Book & Review Plan): non-AC public practice auto-ingests into wrong book,
      per-user isolation, notes persistence, solved_since_fail flag after AC without losing notes,
      spaced-repetition stage progression (0->1->2->3->4->mastered), reopen, dismiss without
      resurrection of old failures, and clean re-entry upon a new post-dismissal failure.
- B2 (Cross-Device Cloud Code Drafts): upsert/list/filter/delete drafts, 64 KiB cap & language
      validation, strict owner isolation.
- B3 (Submission Version Diff): owner fetches both old/new submission sources cleanly while
      peers receive 404 isolation.
- B4 (Custom Code Templates): create/update/delete per-language templates, atomic single
      is_default per (account, language), strict owner isolation.
- B5 (Knowledge Tag Mastery Graph): deterministic mastery scores across solved, partial,
      and unsolved attempted tags (including weak cap on unsolved tags).
"""

from concurrent.futures import ThreadPoolExecutor
from http.cookies import SimpleCookie
import json
from time import sleep
from urllib.parse import quote

from practice_fixture import practice_fixture
from verify_web import COOKIE, REGISTER, SESSION, http_requests, run_worker, web_fixture


PASSWORD = "phase-b-acceptance"
ALICE = "pb-alice"
BOB = "pb-bob"
LANGUAGES = ("python3", "cpp", "c11", "cpp20", "java", "rust", "go", "nodejs", "pypy3")
WRONG_PY = "print(0)\n"
OK_PY = "print(int(input()) + 1)\n"


def setup_accounts(request, origin):
    headers = {"Origin": origin}
    cookies = {}
    for account in (ALICE, BOB):
        request("POST", REGISTER, 201, payload={"id": account, "password": PASSWORD}, headers=headers)
        resp, _ = request("POST", SESSION, 204, payload={"id": account, "password": PASSWORD}, headers=headers)
        cookies[account] = SimpleCookie(resp["Set-Cookie"])[COOKIE].value
    return cookies


def main():
    with practice_fixture() as (_, database_url, upstream, sql):
        sql("""
            INSERT INTO public.codenexus_v2_problem_versions (problem_id, revision, cases, subtasks) VALUES
              ('P-B101', 'v1', '[{"input":"1\\n","expected":"2\\n"}]', '[]'),
              ('P-B102', 'v1', '[{"input":"10\\n","expected":"11\\n"}]', '[]'),
              ('P-B103', 'v1', '[{"input":"20\\n","expected":"21\\n"}]', '[]');
            INSERT INTO public.codenexus_v2_public_catalog (problem_id, revision, title, statement, difficulty, tags, samples) VALUES
              ('P-B101', 'v1', 'Warmup Math DP', 'Print x+1', 'introductory', ARRAY['math', 'dp'], '[{"id":"s1","input":"1\\n","expected":"2\\n"}]'),
              ('P-B102', 'v1', 'Mid DP Graph', 'Print x+1', 'intermediate', ARRAY['dp', 'graph'], '[{"id":"s1","input":"10\\n","expected":"11\\n"}]'),
              ('P-B103', 'v1', 'Hard Graph', 'Print x+1', 'advanced', ARRAY['graph'], '[{"id":"s1","input":"20\\n","expected":"21\\n"}]');
        """)

        with web_fixture(database_url, upstream) as (address, origin):
            request = http_requests(address)
            cookies = setup_accounts(request, origin)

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

            # ─── B1: Automatic Wrong Book & Review Plan ──────────────────────
            sub_wrong_1 = api(
                "POST",
                "/v2/practice/submissions",
                202,
                actor=ALICE,
                payload={"problem_id": "P-B101", "revision": "v1", "language": "python3", "source": WRONG_PY, "request_id": "pb-b1-wrong-1"},
            )["submission_id"]
            run_worker(database_url)

            wb_alice = api("GET", "/v2/me/wrong-book", 200, actor=ALICE)
            assert wb_alice["total_active"] == 1 and wb_alice["mastered_count"] == 0
            assert len(wb_alice["entries"]) == 1
            entry = wb_alice["entries"][0]
            assert entry["problem_id"] == "P-B101"
            assert entry["fail_count"] == 1
            assert entry["review_stage"] == 0
            assert entry["last_verdict"] == "wrong_answer"
            assert entry["solved_since_fail"] is False
            # Strict per-user isolation
            wb_bob = api("GET", "/v2/me/wrong-book", 200, actor=BOB)
            assert wb_bob["entries"] == [] and wb_bob["total_active"] == 0

            # Notes persist even after solving the problem
            updated_note = api(
                "PUT",
                "/v2/me/wrong-book/P-B101",
                200,
                actor=ALICE,
                payload={"notes": "Remember to read input() instead of printing 0"},
            )
            assert "read input()" in updated_note["notes"]

            sub_ok_1 = api(
                "POST",
                "/v2/practice/submissions",
                202,
                actor=ALICE,
                payload={"problem_id": "P-B101", "revision": "v1", "language": "python3", "source": OK_PY, "request_id": "pb-b1-ok-1"},
            )["submission_id"]
            run_worker(database_url)

            wb_after_ac = api("GET", "/v2/me/wrong-book", 200, actor=ALICE)
            assert wb_after_ac["entries"][0]["solved_since_fail"] is True
            assert "read input()" in wb_after_ac["entries"][0]["notes"]

            # Spaced-repetition progression: 0 -> 1 -> 2 -> 3 -> 4 -> mastered
            for expected_stage in (1, 2, 3, 4):
                step = api("PUT", "/v2/me/wrong-book/P-B101", 200, actor=ALICE, payload={"action": "review"})
                assert step["review_stage"] == expected_stage and step["mastered_at"] is None
            mastered = api("PUT", "/v2/me/wrong-book/P-B101", 200, actor=ALICE, payload={"action": "review"})
            assert mastered["mastered_at"] is not None and mastered["next_review_at"] is None
            wb_mastered = api("GET", "/v2/me/wrong-book?filter=mastered", 200, actor=ALICE)
            assert wb_mastered["mastered_count"] == 1 and len(wb_mastered["entries"]) == 1

            # Reopen, dismiss, verify no resurrection of old failure, then re-enter on a fresh failure
            reopened = api("PUT", "/v2/me/wrong-book/P-B101", 200, actor=ALICE, payload={"action": "reopen"})
            assert reopened["mastered_at"] is None and reopened["review_stage"] == 0
            api("DELETE", "/v2/me/wrong-book/P-B101", 204, actor=ALICE)
            assert api("GET", "/v2/me/wrong-book", 200, actor=ALICE)["entries"] == []
            sleep(1.1)
            api(
                "POST",
                "/v2/practice/submissions",
                202,
                actor=ALICE,
                payload={"problem_id": "P-B101", "revision": "v1", "language": "python3", "source": WRONG_PY, "request_id": "pb-b1-wrong-2"},
            )
            run_worker(database_url)
            wb_reentered = api("GET", "/v2/me/wrong-book", 200, actor=ALICE)
            assert len(wb_reentered["entries"]) == 1 and wb_reentered["entries"][0]["fail_count"] == 2
            print("[PASS] B1: automatic wrong book, notes, spaced repetition, dismiss & re-entry")

            # ─── B2: Cross-Device Cloud Code Drafts ──────────────────────────
            for language in LANGUAGES:
                draft = {"scope_key": "public", "problem_id": "P-B101", "language": language}
                for version in (1, 2):
                    source = f"草稿 {language} v{version}"
                    saved = api("PUT", "/v2/me/drafts", actor=ALICE, payload={**draft, "source": source})
                    assert saved["language"] == language and saved["byte_len"] == len(source.encode())
            for language in LANGUAGES:
                path = f"/v2/me/drafts?scope_key=public&problem_id=P-B101&language={language}"
                row, = api("GET", path, actor=ALICE)["drafts"]
                assert row["language"] == language and row["source"] == f"草稿 {language} v2"
                api("DELETE", path, 204, actor=ALICE)
            for invalid in ("", "python", "ruby"):
                for resource in ("drafts", "templates"):
                    api("GET", f"/v2/me/{resource}?language={invalid}", 400, actor=ALICE)
                api("POST", "/v2/me/templates", 400, actor=ALICE,
                    payload={"language": invalid, "name": "Invalid", "source": "x"})
            api(
                "PUT",
                "/v2/me/drafts",
                400,
                actor=ALICE,
                payload={"scope_key": "public", "problem_id": "P-B101", "language": "ruby", "source": "puts 1"},
            )
            api(
                "PUT",
                "/v2/me/drafts",
                400,
                actor=ALICE,
                payload={"scope_key": "public", "problem_id": "P-B101", "language": "python3", "source": "x" * 70000},
            )
            saved_py = api(
                "PUT",
                "/v2/me/drafts",
                200,
                actor=ALICE,
                payload={"scope_key": "public", "problem_id": "P-B101", "language": "python3", "source": "# draft v1\nprint(1)\n"},
            )
            assert saved_py["byte_len"] == len("# draft v1\nprint(1)\n")
            api(
                "PUT",
                "/v2/me/drafts",
                200,
                actor=ALICE,
                payload={"scope_key": "public", "problem_id": "P-B101", "language": "cpp", "source": "int main() { return 0; }\n"},
            )
            fetched = api("GET", "/v2/me/drafts?scope_key=public&problem_id=P-B101&language=python3", 200, actor=ALICE)
            assert len(fetched["drafts"]) == 1 and fetched["drafts"][0]["source"] == "# draft v1\nprint(1)\n"
            assert api("GET", "/v2/me/drafts", 200, actor=BOB)["drafts"] == []
            api("DELETE", "/v2/me/drafts?scope_key=public&problem_id=P-B101&language=python3", 204, actor=ALICE)
            api("DELETE", "/v2/me/drafts?scope_key=public&problem_id=P-B101&language=python3", 404, actor=ALICE)
            print("[PASS] B2: cross-device cloud code drafts, validation caps, and owner isolation")

            # ─── B3: Submission Version Diff Source Isolation ────────────────
            src_old = api("GET", f"/v2/submissions/{quote(sub_wrong_1, safe='')}/source", 200, actor=ALICE)
            src_new = api("GET", f"/v2/submissions/{quote(sub_ok_1, safe='')}/source", 200, actor=ALICE)
            assert src_old["source"] == WRONG_PY and src_new["source"] == OK_PY
            api("GET", f"/v2/submissions/{quote(sub_ok_1, safe='')}/source", 404, actor=BOB)
            print("[PASS] B3: submission version diff source retrieval and peer isolation")

            # ─── B4: Custom Code Templates ───────────────────────────────────
            for language in LANGUAGES:
                api("POST", "/v2/me/templates", 201, actor=ALICE, payload={
                    "language": language, "name": "Base", "source": f"模板 {language}", "is_default": True,
                })
            for language in LANGUAGES:
                row, = api("GET", f"/v2/me/templates?language={language}", actor=ALICE)["templates"]
                assert row["language"] == language and row["source"] == f"模板 {language}" and row["is_default"]
                api("DELETE", f"/v2/me/templates/{row['id']}", 204, actor=ALICE)
            t1 = api(
                "POST",
                "/v2/me/templates",
                201,
                actor=ALICE,
                payload={"language": "cpp", "name": "Fast IO", "source": "#include <bits/stdc++.h>\n", "is_default": True},
            )
            t2 = api(
                "POST",
                "/v2/me/templates",
                201,
                actor=ALICE,
                payload={"language": "cpp", "name": "Contest Base", "source": "#include <iostream>\n", "is_default": True},
            )
            assert t1["is_default"] is True and t2["is_default"] is True
            cpp_tpls = api("GET", "/v2/me/templates?language=cpp", 200, actor=ALICE)["templates"]
            by_id = {t["id"]: t for t in cpp_tpls}
            assert by_id[t1["id"]]["is_default"] is False
            assert by_id[t2["id"]]["is_default"] is True
            def create_default(index):
                return api("POST", "/v2/me/templates", 201, actor=ALICE, payload={
                    "language": "python3", "name": f"Template {index}", "source": "pass", "is_default": True,
                })

            with ThreadPoolExecutor(max_workers=4) as pool:
                created = list(pool.map(create_default, range(4)))
            templates = api("GET", "/v2/me/templates?language=python3", actor=ALICE)["templates"]
            assert {t["id"] for t in templates} == {t["id"] for t in created}
            assert sum(t["is_default"] for t in templates) == 1
            # Owner isolation on list / update / delete
            assert api("GET", "/v2/me/templates", 200, actor=BOB)["templates"] == []
            api("PUT", f"/v2/me/templates/{t1['id']}", 404, actor=BOB, payload={"name": "Hijack", "source": "x", "is_default": False})
            api("DELETE", f"/v2/me/templates/{t1['id']}", 404, actor=BOB)
            upd = api(
                "PUT",
                f"/v2/me/templates/{t1['id']}",
                200,
                actor=ALICE,
                payload={"name": "Fast IO v2", "source": "#include <cstdio>\n", "is_default": True},
            )
            assert upd["name"] == "Fast IO v2" and upd["is_default"] is True
            api("DELETE", f"/v2/me/templates/{t2['id']}", 204, actor=ALICE)
            print("[PASS] B4: custom per-language templates, atomic single default, and owner isolation")

            # ─── B5: Knowledge Tag Mastery Graph ─────────────────────────────
            # Alice fails P-B102 (dp, graph) so math=solved, dp=partial, graph=attempted/unsolved
            api(
                "POST",
                "/v2/practice/submissions",
                202,
                actor=ALICE,
                payload={"problem_id": "P-B102", "revision": "v1", "language": "python3", "source": WRONG_PY, "request_id": "pb-b5-fail-102"},
            )
            run_worker(database_url)

            mastery_alice = api("GET", "/v2/me/mastery", 200, actor=ALICE)
            assert mastery_alice["solved_problems"] == 1
            assert mastery_alice["overall_score"] > 0
            tags_map = {t["tag"]: t for t in mastery_alice["tags"]}
            assert set(tags_map.keys()) == {"math", "dp", "graph"}
            assert tags_map["math"]["solved_count"] == 1 and tags_map["math"]["score"] > tags_map["dp"]["score"]
            assert tags_map["dp"]["solved_count"] == 1 and tags_map["dp"]["attempted_count"] == 2
            assert tags_map["graph"]["solved_count"] == 0 and tags_map["graph"]["attempted_count"] == 1
            assert tags_map["graph"]["score"] <= 20 and tags_map["graph"]["level"] == "weak"

            mastery_bob = api("GET", "/v2/me/mastery", 200, actor=BOB)
            assert mastery_bob["overall_score"] == 0 and mastery_bob["attempted_tags"] == 0
            print("[PASS] B5: knowledge-tag mastery scoring across solved, partial, and weak tags")

            print("ALL PHASE B (B1-B5) CHECKS PASSED!")


if __name__ == "__main__":
    main()
