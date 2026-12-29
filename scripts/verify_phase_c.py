#!/usr/bin/env python3
"""End-to-end HTTP & Docker acceptance suite for Phase C (C1–C5) community & collaboration.

Verifies:
- C2 (Class & Grade Scoped Announcements): teacher publishes class notice & school admin
      publishes grade notice -> strict enrollment scoping (outsiders cannot see, anonymous
      site banner does not leak), automatic C1 notification delivery, and deactivation.
- C1 (Direct Messages & Unified Notification Center): send DM, reject self/missing user,
      peer thread & unread counters, mark DM read, and mark notifications read.
- C3 (Teams & Study Groups): create group with invite code, join by invite code, outsider
      404 isolation, shared problem lists with catalog validation, live Docker AC reflected
      in group checkin leaderboard, owner non-empty leave conflict (409), and clean leave.
- C4 (User Follows & Public Activity Feed): follow/unfollow, guest follow-status counts,
      public-only feed aggregation (public AC + visible discussion), unfollow clears feed.
- C5 (Discussion Reporting & Content Moderation): report discussion, duplicate open report
      409 guard, student 403 on moderation queue, teacher hide action removes discussion
      from public listing & feed, immutable audit (re-resolve 400), and reporter notification.
"""

from contextlib import contextmanager
from http.cookies import SimpleCookie
import json
from urllib.parse import quote

from practice_fixture import practice_fixture
from verify_web import COOKIE, REGISTER, SESSION, http_requests, run_worker, web_fixture


PASSWORD = "phase-c-acceptance"
TEACHER = "pc-teacher"
FOREIGN_TEACHER = "pc-south-teacher"
ALICE = "pc-alice"
BOB = "pc-bob"
OUTSIDER = "pc-outsider"
OK_PY = "print(int(input()) + 1)\n"


def setup_accounts(request, origin, sql, cookie_name=COOKIE):
    headers = {"Origin": origin}
    accounts = (TEACHER, FOREIGN_TEACHER, ALICE, BOB, OUTSIDER)
    for account in accounts:
        request("POST", REGISTER, 201, payload={"id": account, "password": PASSWORD}, headers=headers)
    sql("""
        UPDATE codenexus_v2_accounts SET role = 'teacher'
        WHERE id IN ('pc-teacher', 'pc-south-teacher');
        INSERT INTO codenexus_v2_school_admins (school_id, teacher_id)
        VALUES ('north', 'pc-teacher'), ('south', 'pc-south-teacher');
    """)
    cookies = {}
    for account in accounts:
        resp, _ = request("POST", SESSION, 204, payload={"id": account, "password": PASSWORD}, headers=headers)
        cookies[account] = SimpleCookie(resp["Set-Cookie"])[cookie_name].value
    return cookies


@contextmanager
def phase_c_fixture(gateway=web_fixture, *, cookie_name=COOKIE):
    with practice_fixture() as (_, database_url, upstream, sql):
        sql("""
            INSERT INTO public.codenexus_v2_problem_versions (problem_id, revision, cases, subtasks) VALUES
              ('P-C101', 'v1', '[{"input":"5\\n","expected":"6\\n"}]', '[]');
            INSERT INTO public.codenexus_v2_public_catalog (problem_id, revision, title, statement, difficulty, tags, samples) VALUES
              ('P-C101', 'v1', 'Community Plus One', 'Print x+1', 'basic', ARRAY['math'], '[{"id":"s1","input":"5\\n","expected":"6\\n"}]');
        """)

        with gateway(database_url, upstream, {"CODENEXUS_GUEST_PUBLIC_ACCESS": "1"}) as (address, origin):
            request = http_requests(address, cookie_name=cookie_name)
            cookies = setup_accounts(request, origin, sql, cookie_name)

            def api(method, path, expected=200, *, actor=None, payload=None):
                headers = {"Origin": origin}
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

            # Seed north (ALICE, BOB) & south (OUTSIDER) rosters
            north = api(
                "POST",
                "/v2/schools/north/rosters/2026/10",
                200,
                actor=TEACHER,
                payload={"classes": [{"label": "1", "students": [ALICE, BOB], "teachers": [TEACHER]}]},
            )
            api(
                "POST",
                "/v2/schools/south/rosters/2026/10",
                200,
                actor=FOREIGN_TEACHER,
                payload={"classes": [{"label": "1", "students": [OUTSIDER], "teachers": [FOREIGN_TEACHER]}]},
            )
            north_class_id = north["classes"][0]["class_id"]

            # ─── C2: Scoped Class & Grade Announcements ──────────────────────
            api(
                "POST",
                "/v2/scoped-announcements",
                403,
                actor=ALICE,
                payload={"scope_kind": "class", "scope_id": north_class_id, "title": "Nope", "body": "Student blocked"},
            )
            cls_ann = api(
                "POST",
                "/v2/scoped-announcements",
                201,
                actor=TEACHER,
                payload={
                    "scope_kind": "class",
                    "scope_id": north_class_id,
                    "title": "Class 1 Lab Reminder",
                    "body": "Bring laptop on Friday",
                    "severity": "info",
                },
            )
            grade_ann = api(
                "POST",
                "/v2/scoped-announcements",
                201,
                actor=TEACHER,
                payload={
                    "scope_kind": "grade",
                    "scope_id": "north:2026:10",
                    "title": "Grade 10 Midterm",
                    "body": "Starts next Monday",
                    "severity": "warning",
                },
            )
            # Anonymous site announcements MUST NOT leak scoped notices!
            assert api("GET", "/v2/announcements", 200)["announcements"] == []
            alice_anns = api("GET", "/v2/scoped-announcements", 200, actor=ALICE)["announcements"]
            assert {a["id"] for a in alice_anns} == {cls_ann["id"], grade_ann["id"]}
            assert api("GET", "/v2/scoped-announcements", 200, actor=OUTSIDER)["announcements"] == []
            # Automatic C1 notifications delivered to enrolled students
            alice_notifs = api("GET", "/v2/me/notifications", 200, actor=ALICE)
            assert alice_notifs["unread_count"] >= 2
            api("DELETE", f"/v2/scoped-announcements/{cls_ann['id']}", 204, actor=TEACHER)
            alice_anns_after = api("GET", "/v2/scoped-announcements", 200, actor=ALICE)["announcements"]
            assert [a["id"] for a in alice_anns_after] == [grade_ann["id"]]
            print("[PASS] C2: class & grade scoped announcements, strict isolation, and auto notifications")

            # ─── C1: Direct Messages & Unified Notification Center ───────────
            request("POST", "/v2/me/messages", 403, cookie=cookies[ALICE],
                    payload={"recipient_id": BOB, "body": "Missing Origin"})
            api("POST", "/v2/me/messages", 400, actor=ALICE, payload={"recipient_id": ALICE, "body": "self"})
            api("POST", "/v2/me/messages", 404, actor=ALICE, payload={"recipient_id": "no-such-user", "body": "hi"})
            dm = api("POST", "/v2/me/messages", 201, actor=ALICE, payload={"recipient_id": BOB, "body": "Ready for DP practice?"})
            assert dm["sender_id"] == ALICE and dm["recipient_id"] == BOB
            bob_dm = api("GET", f"/v2/me/messages?peer={quote(ALICE, safe='')}", 200, actor=BOB)
            assert bob_dm["unread_messages"] == 1
            assert len(bob_dm["messages"]) == 1 and bob_dm["messages"][0]["body"] == "Ready for DP practice?"
            api("POST", f"/v2/me/messages/{quote(ALICE, safe='')}/read", 204, actor=BOB)
            assert api("GET", "/v2/me/messages", 200, actor=BOB)["unread_messages"] == 0
            bob_notifs = api("GET", "/v2/me/notifications", 200, actor=BOB)
            assert any(n["kind"] == "direct_message" for n in bob_notifs["notifications"])
            read_res = api("POST", "/v2/me/notifications/read", 200, actor=BOB, payload={"all": True})
            assert read_res["unread_count"] == 0
            print("[PASS] C1: direct messages, unread counters, and unified notification center")

            # ─── C3: Teams & Study Groups ────────────────────────────────────
            grp = api("POST", "/v2/groups", 201, actor=ALICE, payload={"name": "DP Squad", "description": "Weekly drills"})
            gid = grp["group_id"]
            assert grp["invite_code"].startswith("GRP-")
            api("GET", f"/v2/groups/{quote(gid, safe='')}", 404, actor=OUTSIDER)
            joined = api("POST", "/v2/groups/join", 200, actor=BOB, payload={"invite_code": grp["invite_code"]})
            assert joined["group_id"] == gid and joined["member_count"] == 2
            # Invalid catalog problem rejected
            api(
                "POST",
                f"/v2/groups/{quote(gid, safe='')}/lists",
                400,
                actor=ALICE,
                payload={"title": "Bad", "problem_ids": ["NON-EXISTENT"]},
            )
            glist = api(
                "POST",
                f"/v2/groups/{quote(gid, safe='')}/lists",
                201,
                actor=ALICE,
                payload={"title": "Week 1", "problem_ids": ["P-C101"]},
            )
            # Alice solves P-C101 via Docker worker -> leaderboard reflects checkin progress
            submission = api(
                "POST",
                "/v2/practice/submissions",
                202,
                actor=ALICE,
                payload={"problem_id": "P-C101", "revision": "v1", "language": "python3", "source": OK_PY, "request_id": "pc-c3-ac"},
            )
            run_worker(database_url)
            detail = api("GET", f"/v2/groups/{quote(gid, safe='')}", 200, actor=BOB)
            assert detail["total_list_problems"] == 1
            assert detail["members"][0]["account_id"] == ALICE and detail["members"][0]["list_solved"] == 1
            assert detail["members"][1]["account_id"] == BOB and detail["members"][1]["list_solved"] == 0
            # Owner cannot leave non-empty group; Bob leaves, then owner leaves cleanly
            api("DELETE", f"/v2/groups/{quote(gid, safe='')}/members/me", 409, actor=ALICE)
            api("DELETE", f"/v2/groups/{quote(gid, safe='')}/lists/{glist['id']}", 204, actor=ALICE)
            api("DELETE", f"/v2/groups/{quote(gid, safe='')}/members/me", 204, actor=BOB)
            api("DELETE", f"/v2/groups/{quote(gid, safe='')}/members/me", 204, actor=ALICE)
            assert api("GET", "/v2/groups", 200, actor=ALICE)["groups"] == []
            print("[PASS] C3: study groups, invite join, shared lists, live checkin leaderboard, and leave rules")

            # ─── C4: User Follows & Public Activity Feed ─────────────────────
            api("PUT", f"/v2/me/following/{quote(BOB, safe='')}", 400, actor=BOB)
            fstat = api("PUT", f"/v2/me/following/{quote(ALICE, safe='')}", 200, actor=BOB)
            assert fstat["follower_count"] == 1 and fstat["is_following"] is True
            guest_fstat = api("GET", f"/v2/users/{quote(ALICE, safe='')}/follow-status", 200)
            assert guest_fstat["follower_count"] == 1 and guest_fstat["is_following"] is False
            post = api(
                "POST",
                "/v2/problems/P-C101/discussions",
                201,
                actor=ALICE,
                payload={"kind": "discussion", "title": "Clean O(1) idea", "body": "Just add 1 to input."},
            )
            feed = api("GET", "/v2/me/feed", 200, actor=BOB)["items"]
            kinds = {item["kind"] for item in feed}
            assert "public_ac" in kinds and "discussion" in kinds
            print("[PASS] C4: user follows, guest follow-status, and public activity feed")

            # ─── C5: Discussion Reporting & Content Moderation ───────────────
            report = api(
                "POST",
                "/v2/reports",
                201,
                actor=BOB,
                payload={"target_kind": "discussion", "target_id": post["id"], "reason": "Full spoiler in discussion"},
            )
            assert report["status"] == "open"
            # Duplicate open report blocked
            api(
                "POST",
                "/v2/reports",
                409,
                actor=BOB,
                payload={"target_kind": "discussion", "target_id": post["id"], "reason": "Duplicate"},
            )
            # Student cannot view or resolve moderation queue
            api("GET", "/v2/moderation/reports", 403, actor=BOB)
            api("POST", f"/v2/moderation/reports/{report['id']}/resolve", 403, actor=BOB, payload={"action": "hide", "note": "no"})
            open_reports = api("GET", "/v2/moderation/reports?status=open", 200, actor=TEACHER)["reports"]
            assert any(r["id"] == report["id"] for r in open_reports)
            resolved = api(
                "POST",
                f"/v2/moderation/reports/{report['id']}/resolve",
                200,
                actor=TEACHER,
                payload={"action": "hide", "note": "Hidden per spoiler policy"},
            )
            assert resolved["status"] == "hidden" and resolved["handled_by"] == TEACHER
            # Immutable once resolved
            api("POST", f"/v2/moderation/reports/{report['id']}/resolve", 400, actor=TEACHER, payload={"action": "dismiss", "note": "flip"})
            # Hidden discussion immediately vanishes from problem discussions & following feed!
            assert api("GET", "/v2/problems/P-C101/discussions", 200, actor=BOB)["posts"] == []
            feed_after_hide = api("GET", "/v2/me/feed", 200, actor=BOB)["items"]
            assert not any(item["kind"] == "discussion" for item in feed_after_hide)
            # Reporter received C1 moderation notification
            bob_notifs_after = api("GET", "/v2/me/notifications", 200, actor=BOB)
            assert any(n["kind"] == "moderation" for n in bob_notifs_after["notifications"])
            # Unfollow clears remaining feed
            api("DELETE", f"/v2/me/following/{quote(ALICE, safe='')}", 200, actor=BOB)
            assert api("GET", "/v2/me/feed", 200, actor=BOB)["items"] == []
            print("[PASS] C5: discussion reporting, teacher moderation hide, audit immutability, and feed scrub")

            yield address, origin, cookies, submission["submission_id"], database_url, upstream


def main():
    with phase_c_fixture():
        print("ALL PHASE C (C1-C5) CHECKS PASSED!")


if __name__ == "__main__":
    main()
