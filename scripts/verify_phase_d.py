#!/usr/bin/env python3
"""End-to-end HTTP & Docker acceptance suite for Phase D (D1–D5) advanced contest system.

Verifies:
- D1 (Team Contests): team_size_max=2 creation, invite-code join, captain notification,
      capacity limit (409 team_full), pre-start leave/disband, post-start roster lock
      (409 team_roster_locked), automatic team_id binding on submissions, aggregated team
      scoreboard row (Alice WA + Bob AC merged penalty & First Blood) and CSV export.
- D2 (OI Format Post-Contest Reveal): live submissions return state='submitted' with
      masked verdict/score, compilation errors remain visible, participant scoreboard
      returns hidden=true & empty rows while organizer can preview, post-end unfreeze
      publishes final-submission OI scores (latest WA overwrites earlier AC) & reveals
      submission statuses and judge details.
- D3 (Scoreboard Dynamic Replay): blocked (409) before contest end/reveal; returns
      chronological official replay events after end & reveal.
- D4 (Hack & Post-Contest System Test Rejudge): reference solution validation in real
      Docker sandbox, target listing (hiding own code), self-hack guard (400), unsuccessful
      and invalid-input hacks, successful hack appending contest-scoped hack testcase +
      auto-rejudging target + C1 notifications, and organizer System Test rejudge turning
      other buggy submissions WA while correct submissions remain AC.
- D5 (Contest Grade Appeals & Arbitration): pre-end rejection (409), post-end appeal
      submission, duplicate open guard (409), student resolve rejection (403), organizer
      arbitration with trigger_rejudge + C1 notification, and immutable re-resolve guard (400).
"""

from http.cookies import SimpleCookie
import json
import os
import subprocess
import time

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


PASSWORD = "phase-d-acceptance"
ORGANIZER = "pd-organizer"
ALICE = "pd-alice"
BOB = "pd-bob"
CHARLIE = "pd-charlie"

PLUS1_OK = "print(int(input()) + 1)\n"
PLUS1_WA = "print(int(input()) + 999)\n"
PLUS1_CE = "def broken(:\n"

DOUBLE_REF = "print(int(input()) * 2)\n"
DOUBLE_BUGGY = "x = int(input())\nprint(4 if x == 2 else 0)\n"


def setup_accounts(request, origin, sql):
    headers = {"Origin": origin}
    accounts = (ORGANIZER, ALICE, BOB, CHARLIE)
    for account in accounts:
        request("POST", REGISTER, 201, payload={"id": account, "password": PASSWORD}, headers=headers)
    sql("UPDATE codenexus_v2_accounts SET role = 'teacher' WHERE id = 'pd-organizer';")
    cookies = {}
    for account in accounts:
        resp, _ = request("POST", SESSION, 204, payload={"id": account, "password": PASSWORD}, headers=headers)
        cookies[account] = SimpleCookie(resp["Set-Cookie"])[COOKIE].value
    return cookies


def wait_until_epoch(target_ts, extra=1.2):
    remaining = (target_ts - time.time()) + extra
    if remaining > 0:
        time.sleep(remaining)


def main():
    with practice_fixture() as (_, database_url, upstream, sql):
        with web_fixture(database_url, upstream) as (address, origin):
            request = http_requests(address)
            cookies = setup_accounts(request, origin, sql)

            sql("""
                INSERT INTO public.codenexus_v2_problem_versions (problem_id, revision, cases, subtasks) VALUES
                  ('P-D1', 'v1', '[{"input":"5\\n","expected":"6\\n"}]', '[]'),
                  ('P-D2', 'v1', '[{"input":"10\\n","expected":"11\\n"}]', '[]'),
                  ('P-HACK', 'v1', '[{"input":"2\\n","expected":"4\\n"}]', '[]');
                INSERT INTO public.codenexus_v2_problem_authors (problem_id, teacher_id) VALUES
                  ('P-D1', 'pd-organizer'),
                  ('P-D2', 'pd-organizer'),
                  ('P-HACK', 'pd-organizer');
                INSERT INTO public.codenexus_v2_problem_statements
                  (problem_id, revision, title, statement, difficulty, tags, samples, public_at) VALUES
                  ('P-D1', 'v1', 'Contest Plus One A', 'Print x+1', 'basic', ARRAY['math'], '[{"id":"s1","input":"5\\n","expected":"6\\n"}]', now()),
                  ('P-D2', 'v1', 'Contest Plus One B', 'Print x+1', 'basic', ARRAY['math'], '[{"id":"s1","input":"10\\n","expected":"11\\n"}]', now()),
                  ('P-HACK', 'v1', 'Hackable Double', 'Print 2*x', 'basic', ARRAY['math'], '[{"id":"s1","input":"2\\n","expected":"4\\n"}]', now());
            """)

            def api(method, path, expected=200, *, actor=None, payload=None, extra_headers=None):
                headers = {"Origin": origin}
                if extra_headers:
                    headers.update(extra_headers)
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

            # Save official reference solution for P-HACK (D4)
            api(
                "PUT",
                "/v2/teacher/problems/P-HACK/revisions/v1/reference-solutions",
                204,
                actor=ORGANIZER,
                payload={"references": [{"language": "python3", "source": DOUBLE_REF}]},
            )

            now = int(time.time())

            # ─── D1: Team Contest (ACM, team_size_max=2) ─────────────────────
            team_cid = "phase-d-team-acm"
            team_starts = now + 4
            team_ends = now + 3600
            created_team_contest = api(
                "POST",
                "/v2/contests",
                200,
                actor=ORGANIZER,
                payload={
                    "contest_id": team_cid,
                    "title": "Team ACM Cup",
                    "format": "ACM",
                    "starts_at": team_starts,
                    "ends_at": team_ends,
                    "spectator_scoreboard": True,
                    "team_size_max": 2,
                    "allow_hacks": False,
                    "problems": [
                        {"problem_id": "P-D1", "revision": "v1"},
                        {"problem_id": "P-D2", "revision": "v1"},
                    ],
                },
            )
            assert created_team_contest["team_size_max"] == 2, created_team_contest

            # Alice creates team Alpha; Bob joins with invite code; Charlie hits 409 team_full
            alpha = api("POST", f"/v2/contests/{team_cid}/teams", 201, actor=ALICE, payload={"name": "Alpha"})
            assert alpha["name"] == "Alpha" and alpha["invite_code"], alpha
            joined = api(
                "POST",
                f"/v2/contests/{team_cid}/teams/join",
                200,
                actor=BOB,
                payload={"invite_code": alpha["invite_code"]},
            )
            assert len(joined["members"]) == 2, joined

            # Alice should receive a C1 contest_team notification
            alice_notifs = api("GET", "/v2/me/notifications", 200, actor=ALICE)
            assert any(n["kind"] == "contest_team" for n in alice_notifs["notifications"]), alice_notifs

            full_err = api(
                "POST",
                f"/v2/contests/{team_cid}/teams/join",
                409,
                actor=CHARLIE,
                payload={"invite_code": alpha["invite_code"]},
            )
            assert full_err["error"] == "team_full", full_err

            duplicate_name = api("POST", f"/v2/contests/{team_cid}/teams", 409, actor=CHARLIE,
                                 payload={"name": " aLPHa "})
            assert duplicate_name["error"] == "team_name_taken", duplicate_name
            # Charlie creates and leaves a temporary team before start
            api("POST", f"/v2/contests/{team_cid}/teams", 201, actor=CHARLIE, payload={"name": "TempSolo"})
            api("POST", f"/v2/contests/{team_cid}/teams/leave", 204, actor=CHARLIE)
            teams_before = api("GET", f"/v2/contests/{team_cid}/teams", 200, actor=ORGANIZER)
            assert len(teams_before["teams"]) == 1, teams_before

            # Wait for contest start -> roster locks!
            wait_until_epoch(team_starts)
            lock_create = api("POST", f"/v2/contests/{team_cid}/teams", 409, actor=CHARLIE, payload={"name": "TooLate"})
            assert lock_create["error"] == "team_roster_locked", lock_create
            lock_leave = api("POST", f"/v2/contests/{team_cid}/teams/leave", 409, actor=BOB)
            assert lock_leave["error"] == "team_roster_locked", lock_leave

            # Alice submits WA on P-D2 and AC on P-D1; Bob submits AC on P-D2
            api(
                "POST",
                f"/v2/contests/{team_cid}/problems/P-D2/submissions",
                202,
                actor=ALICE,
                payload={"revision": "v1", "language": "python3", "source": PLUS1_WA},
                extra_headers={"Idempotency-Key": "d1-alice-d2-wa"},
            )
            api(
                "POST",
                f"/v2/contests/{team_cid}/problems/P-D1/submissions",
                202,
                actor=ALICE,
                payload={"revision": "v1", "language": "python3", "source": PLUS1_OK},
                extra_headers={"Idempotency-Key": "d1-alice-d1-ac"},
            )
            api(
                "POST",
                f"/v2/contests/{team_cid}/problems/P-D2/submissions",
                202,
                actor=BOB,
                payload={"revision": "v1", "language": "python3", "source": PLUS1_OK},
                extra_headers={"Idempotency-Key": "d1-bob-d2-ac"},
            )
            drain_worker(database_url)

            team_sb = api("GET", f"/v2/contests/{team_cid}/scoreboard", 200, actor=ORGANIZER)
            alpha_rows = [r for r in team_sb["rows"] if r.get("team_name") == "Alpha"]
            assert len(alpha_rows) == 1, team_sb
            arow = alpha_rows[0]
            assert arow["solved"] == 2, arow
            assert sorted(arow["team_members"]) == [ALICE, BOB], arow
            assert arow["problem_results"]["P-D2"]["solved"] is True, arow
            assert arow["problem_results"]["P-D2"]["wrong_attempts"] == 1, arow
            assert arow["problem_results"]["P-D1"]["first_blood"] is True, arow
            csv_text = api("GET", f"/v2/contests/{team_cid}/scoreboard.csv", 200, actor=ORGANIZER)
            assert "Alpha" in csv_text, csv_text

            # ─── D2: OI Format (Hidden Live Verdicts & Final-Submission Reveal) ─
            oi_now = int(time.time())
            oi_cid = "phase-d-oi-reveal"
            oi_ends = oi_now + 6
            oi_info = api(
                "POST",
                "/v2/contests",
                200,
                actor=ORGANIZER,
                payload={
                    "contest_id": oi_cid,
                    "title": "OI Final Submission Round",
                    "format": "OI",
                    "starts_at": oi_now - 30,
                    "ends_at": oi_ends,
                    "spectator_scoreboard": True,
                    "problems": [{"problem_id": "P-D1", "revision": "v1"}],
                },
            )
            assert oi_info["rules"]["format"] == "OI", oi_info
            api("POST", f"/v2/contests/{oi_cid}/register", 204, actor=ALICE)

            # Sub 1: AC; Sub 2: CE; Sub 3: WA (final submission -> overwrites AC in OI!)
            sub_oi_ac = api(
                "POST",
                f"/v2/contests/{oi_cid}/problems/P-D1/submissions",
                202,
                actor=ALICE,
                payload={"revision": "v1", "language": "python3", "source": PLUS1_OK},
                extra_headers={"Idempotency-Key": "d2-oi-1-ac"},
            )["submission_id"]
            sub_oi_ce = api(
                "POST",
                f"/v2/contests/{oi_cid}/problems/P-D1/submissions",
                202,
                actor=ALICE,
                payload={"revision": "v1", "language": "python3", "source": PLUS1_CE},
                extra_headers={"Idempotency-Key": "d2-oi-2-ce"},
            )["submission_id"]
            sub_oi_wa = api(
                "POST",
                f"/v2/contests/{oi_cid}/problems/P-D1/submissions",
                202,
                actor=ALICE,
                payload={"revision": "v1", "language": "python3", "source": PLUS1_WA},
                extra_headers={"Idempotency-Key": "d2-oi-3-wa"},
            )["submission_id"]
            drain_worker(database_url)

            # Verify OI live masking: AC & WA show state='submitted' with null result/score; CE stays visible
            st_ac = api("GET", f"/v2/submissions/{sub_oi_ac}/status", 200, actor=ALICE)
            assert st_ac["state"] == "submitted" and st_ac["result"] is None and st_ac["score_basis_points"] is None, st_ac
            st_wa = api("GET", f"/v2/submissions/{sub_oi_wa}/status", 200, actor=ALICE)
            assert st_wa["state"] == "submitted" and st_wa["result"] is None, st_wa
            st_ce = api("GET", f"/v2/submissions/{sub_oi_ce}/status", 200, actor=ALICE)
            assert st_ce["state"] == "finished" and st_ce["result"] == "compilation_error", st_ce

            # History also masks OI non-CE submissions before reveal
            hist = api("GET", "/v2/me/submissions?limit=20", 200, actor=ALICE)
            hist_map = {e["submission_id"]: e for e in hist["entries"]}
            assert hist_map[sub_oi_ac]["state"] == "submitted" and hist_map[sub_oi_ac]["result"] is None, hist_map[sub_oi_ac]

            # Participant scoreboard is hidden; CSV returns 409; replay returns 409; organizer can preview
            sb_hidden = api("GET", f"/v2/contests/{oi_cid}/scoreboard", 200, actor=ALICE)
            assert sb_hidden.get("hidden") is True and sb_hidden["rows"] == [], sb_hidden
            api("GET", f"/v2/contests/{oi_cid}/scoreboard.csv", 409, actor=ALICE)
            api("GET", f"/v2/contests/{oi_cid}/scoreboard/replay", 409, actor=ALICE)
            sb_org_preview = api("GET", f"/v2/contests/{oi_cid}/scoreboard", 200, actor=ORGANIZER)
            assert sb_org_preview.get("hidden", False) is False and len(sb_org_preview["rows"]) == 1, sb_org_preview

            # Wait for OI contest end, then organizer publishes OI results via /unfreeze
            wait_until_epoch(oi_ends)
            api("GET", f"/v2/contests/{oi_cid}/appeals", 409, actor=ALICE)
            masked = api("POST", f"/v2/contests/{oi_cid}/appeals", 409, actor=ALICE,
                         payload={"submission_id": sub_oi_wa, "reason": "Before reveal"})
            assert masked["error"] == "oi_results_hidden", masked
            api("POST", f"/v2/contests/{oi_cid}/unfreeze", 204, actor=ORGANIZER)

            # Now verdicts, judge details, and OI final-submission scoreboard are revealed!
            st_ac_after = api("GET", f"/v2/submissions/{sub_oi_ac}/status", 200, actor=ALICE)
            assert st_ac_after["state"] == "finished" and st_ac_after["result"] == "accepted" and st_ac_after["score_basis_points"] == 10000, st_ac_after
            st_wa_after = api("GET", f"/v2/submissions/{sub_oi_wa}/status", 200, actor=ALICE)
            assert st_wa_after["state"] == "finished" and st_wa_after["result"] == "wrong_answer" and st_wa_after["score_basis_points"] == 0, st_wa_after

            sb_revealed = api("GET", f"/v2/contests/{oi_cid}/scoreboard", 200, actor=ALICE)
            assert sb_revealed.get("hidden", False) is False and len(sb_revealed["rows"]) == 1, sb_revealed
            # OI scores by FINAL submission (sub_oi_wa = 0), NOT best submission (sub_oi_ac = 10000)!
            assert sb_revealed["rows"][0]["total_basis_points"] == 0, sb_revealed["rows"][0]

            # ─── D3: Scoreboard Dynamic Replay ───────────────────────────────
            replay = api("GET", f"/v2/contests/{oi_cid}/scoreboard/replay", 200, actor=ALICE)
            assert replay["format"] == "OI" and len(replay["events"]) == 3, replay
            assert replay["events"][0]["submission_id"] == sub_oi_ac and replay["events"][0]["verdict"] == "accepted", replay["events"]
            assert replay["events"][2]["submission_id"] == sub_oi_wa and replay["events"][2]["verdict"] == "wrong_answer", replay["events"]

            # ─── D4: Hack & Post-Contest System Test Rejudge ─────────────────
            hack_now = int(time.time())
            hack_cid = "phase-d-hack-round"
            api(
                "POST",
                "/v2/contests",
                200,
                actor=ORGANIZER,
                payload={
                    "contest_id": hack_cid,
                    "title": "Hack Arena",
                    "format": "ACM",
                    "starts_at": hack_now - 30,
                    "ends_at": hack_now + 600,
                    "spectator_scoreboard": True,
                    "allow_hacks": True,
                    "problems": [{"problem_id": "P-HACK", "revision": "v1"}],
                },
            )
            for user in (ALICE, BOB, CHARLIE):
                api("POST", f"/v2/contests/{hack_cid}/register", 204, actor=user)

            sub_alice_buggy = api(
                "POST",
                f"/v2/contests/{hack_cid}/problems/P-HACK/submissions",
                202,
                actor=ALICE,
                payload={"revision": "v1", "language": "python3", "source": DOUBLE_BUGGY},
                extra_headers={"Idempotency-Key": "d4-alice-buggy"},
            )["submission_id"]
            sub_charlie_buggy = api(
                "POST",
                f"/v2/contests/{hack_cid}/problems/P-HACK/submissions",
                202,
                actor=CHARLIE,
                payload={"revision": "v1", "language": "python3", "source": DOUBLE_BUGGY},
                extra_headers={"Idempotency-Key": "d4-charlie-buggy"},
            )["submission_id"]
            sub_bob_ok = api(
                "POST",
                f"/v2/contests/{hack_cid}/problems/P-HACK/submissions",
                202,
                actor=BOB,
                payload={"revision": "v1", "language": "python3", "source": DOUBLE_REF},
                extra_headers={"Idempotency-Key": "d4-bob-ok"},
            )["submission_id"]
            drain_worker(database_url)

            # All three pass the initial single pretest (input=2 -> output=4)
            for u, sid in ((ALICE, sub_alice_buggy), (CHARLIE, sub_charlie_buggy), (BOB, sub_bob_ok)):
                st = api("GET", f"/v2/submissions/{sid}/status", 200, actor=u)
                assert st["result"] == "accepted", (u, st)

            # Bob lists hackable targets (sees Alice & Charlie, not self)
            targets = api("GET", f"/v2/contests/{hack_cid}/hacks/targets?problem_id=P-HACK", 200, actor=BOB)["targets"]
            target_ids = {t["submission_id"] for t in targets}
            assert sub_alice_buggy in target_ids and sub_charlie_buggy in target_ids and sub_bob_ok not in target_ids, targets

            # Self-hack rejected
            self_err = api(
                "POST",
                f"/v2/contests/{hack_cid}/hacks",
                400,
                actor=BOB,
                payload={"target_submission_id": sub_bob_ok, "hack_input": "5\n"},
            )
            assert self_err["error"] == "cannot_hack_own_submission", self_err

            # 1) Unsuccessful hack (input 2\n passes buggy code)
            h_fail = api(
                "POST",
                f"/v2/contests/{hack_cid}/hacks",
                202,
                actor=BOB,
                payload={"target_submission_id": sub_alice_buggy, "hack_input": "2\n"},
            )
            duplicate = api("POST", f"/v2/contests/{hack_cid}/hacks", 409, actor=BOB,
                            payload={"target_submission_id": sub_alice_buggy, "hack_input": "2\n"})
            assert duplicate["error"] == "hack_already_pending", duplicate
            # 2) Invalid input hack (reference crashes on non-int)
            h_inv = api(
                "POST",
                f"/v2/contests/{hack_cid}/hacks",
                202,
                actor=BOB,
                payload={"target_submission_id": sub_alice_buggy, "hack_input": "not-an-integer\n"},
            )
            # 3) Successful hack (input 5\n: reference outputs 10, Alice outputs 0 -> WA!)
            h_ok = api(
                "POST",
                f"/v2/contests/{hack_cid}/hacks",
                202,
                actor=BOB,
                payload={"target_submission_id": sub_alice_buggy, "hack_input": "5\n"},
            )
            drain_worker(database_url)

            hacks = {h["id"]: h for h in api("GET", f"/v2/contests/{hack_cid}/hacks", 200, actor=BOB)["hacks"]}
            assert hacks[h_fail["id"]]["status"] == "unsuccessful" and not hacks[h_fail["id"]]["appended_to_tests"], hacks[h_fail["id"]]
            assert hacks[h_inv["id"]]["status"] == "invalid_input" and not hacks[h_inv["id"]]["appended_to_tests"], hacks[h_inv["id"]]
            assert hacks[h_ok["id"]]["status"] == "succeeded" and hacks[h_ok["id"]]["appended_to_tests"] is True, hacks[h_ok["id"]]

            # Alice's submission was automatically rejudged and is now wrong_answer!
            st_alice_hacked = api("GET", f"/v2/submissions/{sub_alice_buggy}/status", 200, actor=ALICE)
            assert st_alice_hacked["result"] == "wrong_answer", st_alice_hacked

            # Organizer runs System Test Rejudge across the entire contest -> Charlie also fails, Bob stays AC!
            rejudge_res = api("POST", f"/v2/contests/{hack_cid}/rejudge", 200, actor=ORGANIZER, payload={})
            assert rejudge_res["requeued"] == 3 and rejudge_res["hack_cases_active"] == 1, rejudge_res
            drain_worker(database_url)

            assert api("GET", f"/v2/submissions/{sub_charlie_buggy}/status", 200, actor=CHARLIE)["result"] == "wrong_answer"
            assert api("GET", f"/v2/submissions/{sub_bob_ok}/status", 200, actor=BOB)["result"] == "accepted"

            hack_sb = api("GET", f"/v2/contests/{hack_cid}/scoreboard", 200, actor=ORGANIZER)
            solved_map = {r["learner_id"]: r["solved"] for r in hack_sb["rows"]}
            assert solved_map[BOB] == 1 and solved_map[ALICE] == 0 and solved_map[CHARLIE] == 0, solved_map

            # ─── D5: Contest Grade Appeals & Arbitration ─────────────────────
            # Live contest rejects appeal (409 contest_not_ended)
            live_appeal = api(
                "POST",
                f"/v2/contests/{hack_cid}/appeals",
                409,
                actor=ALICE,
                payload={"submission_id": sub_alice_buggy, "reason": "Too early"},
            )
            assert live_appeal["error"] == "contest_not_ended", live_appeal

            # Ended OI contest accepts appeal
            appeal = api(
                "POST",
                f"/v2/contests/{oi_cid}/appeals",
                201,
                actor=ALICE,
                payload={"submission_id": sub_oi_wa, "reason": "Requesting judge review of final submission"},
            )
            assert appeal["status"] == "open", appeal

            # Duplicate open appeal rejected
            dup_appeal = api(
                "POST",
                f"/v2/contests/{oi_cid}/appeals",
                409,
                actor=ALICE,
                payload={"submission_id": sub_oi_wa, "reason": "Duplicate"},
            )
            assert dup_appeal["error"] == "appeal_already_open", dup_appeal

            # Student cannot arbitrate appeals (403)
            api(
                "POST",
                f"/v2/contests/{oi_cid}/appeals/{appeal['id']}/resolve",
                403,
                actor=ALICE,
                payload={"decision": "upheld", "ruling_note": "Self approve"},
            )

            # Organizer inspects appeal (includes submission source) and resolves with trigger_rejudge=True
            org_appeals = api("GET", f"/v2/contests/{oi_cid}/appeals", 200, actor=ORGANIZER)["appeals"]
            assert any(a["id"] == appeal["id"] and PLUS1_WA.strip() in (a.get("submission_source") or "") for a in org_appeals), org_appeals

            resolved = api(
                "POST",
                f"/v2/contests/{oi_cid}/appeals/{appeal['id']}/resolve",
                200,
                actor=ORGANIZER,
                payload={
                    "decision": "rejudged",
                    "ruling_note": "Triggered official arbitration rejudge.",
                    "trigger_rejudge": True,
                },
            )
            assert resolved["status"] == "rejudged" and resolved["rejudge_triggered"] is True, resolved

            # Re-resolving already resolved appeal is forbidden (400 appeal_already_resolved)
            re_res = api(
                "POST",
                f"/v2/contests/{oi_cid}/appeals/{appeal['id']}/resolve",
                400,
                actor=ORGANIZER,
                payload={"decision": "rejected", "ruling_note": "Overwrite attempt"},
            )
            assert re_res["error"] == "appeal_already_resolved", re_res

            # Appellant receives C1 contest_appeal notification
            notifs_after = api("GET", "/v2/me/notifications", 200, actor=ALICE)["notifications"]
            assert any(n["kind"] == "contest_appeal" for n in notifs_after), notifs_after

            # Drain the arbitration rejudge cleanly
            drain_worker(database_url)
            assert api("GET", f"/v2/submissions/{sub_oi_wa}/status", 200, actor=ALICE)["state"] == "finished"

            # Exercise private and frozen views with the existing contest fixtures.
            sql("""
                UPDATE public.codenexus_v2_contests
                SET spectator_scoreboard = false, eligibility_policy = '{"kind":"restricted"}'
                WHERE contest_id = 'phase-d-team-acm';
            """)
            api("GET", f"/v2/contests/{team_cid}/teams", 404, actor=CHARLIE)
            api("GET", f"/v2/contests/{team_cid}/teams", 200, actor=ORGANIZER)
            sql(f"UPDATE public.codenexus_v2_contests SET freeze_at = starts_at WHERE contest_id = '{hack_cid}'")
            hacks_path = f"/v2/contests/{hack_cid}/hacks"
            for path in (hacks_path, f"{hacks_path}/targets?problem_id=P-HACK"):
                frozen = api("GET", path, 409, actor=BOB)
                assert frozen["error"] == "scoreboard_frozen", frozen
                api("GET", path, 200, actor=ORGANIZER)
            api("POST", hacks_path, 409, actor=BOB,
                payload={"target_submission_id": sub_alice_buggy, "hack_input": "4"})
            print("PHASE_D_E2E_OK")


if __name__ == "__main__":
    main()
