#!/usr/bin/env python3
"""Run Phase A remotely and verify classroom continuity without Teaching."""

from contextlib import contextmanager
import os
import secrets
import subprocess
from time import time
from urllib.parse import quote

from bench_status_http import ROOT, loopback_binds, stop_process, wait_server
from verify_phase_a import (
    CORRECT_SOURCE, DRAFT, PROBLEM, REVISION, STU_ADV, STU_FND, TEACHER,
    phase_a_api, phase_a_fixture,
)
from verify_web import http_requests, run_worker, web_fixture

COOKIE = "codenexus_session"
TOKEN_HEADER = "x-codenexus-teaching-token"
ROSTER = "/v2/schools/north/rosters/2026/10"
SECOND = "P-A101"


def extend_phase_a(api, base, class_id):
    classes = [
        {"label": "A1", "students": [STU_ADV], "teachers": [TEACHER]},
        {"label": "B1", "students": [STU_FND], "teachers": [TEACHER]},
    ]
    regrouped = api("POST", ROSTER + "/regroup", actor=TEACHER, payload={"classes": classes})
    assert regrouped["academic_year"] == 2027
    promoted = api("POST", "/v2/schools/north/rosters/2027/11/promote", actor=TEACHER,
                   payload={"teachers": [{"label": "A1", "teachers": [TEACHER]},
                                          {"label": "B1", "teachers": [TEACHER]}]})
    assert promoted["grade"] == 12
    batch = api("POST", base + "/assignments/asgn-all/workflow/batch", actor=TEACHER, payload={
        "action": "set_extension", "learner_ids": [STU_FND], "extended_deadline": int(time()) + 7200,
    })
    assert batch["updated_learners"] == [STU_FND]
    author = f"/v2/teacher/problems/{SECOND}"
    api("PUT", f"{author}/draft?revision={REVISION}", 204, actor=TEACHER, payload=DRAFT)
    api("POST", f"{author}/publish?revision={REVISION}", 204, actor=TEACHER, payload={"visibility": "scoped"})
    homework = base + "/homework/multi"
    api("PUT", homework, actor=TEACHER, payload={
        "title": "Teaching continuity", "deadline": int(time()) + 3600, "allow_late": False,
        "problems": [{"problem_id": pid, "revision": REVISION} for pid in (PROBLEM, SECOND)],
    })
    published = api("POST", homework + "/publish", actor=TEACHER)
    assert published["published"] and len(published["questions"]) == 2
    clone = api("POST", homework + "/clone", actor=TEACHER, payload={
        "target_class_id": class_id, "new_homework_id": "copy", "publish_now": False,
    })
    assert not clone["published"] and clone["definition"] == published["definition"]
    return published


def snapshot(api, base, sid):
    assignment = base + "/assignments/asgn-all"
    homework = base + "/homework/multi"
    paths = (
        ROSTER, "/v2/schools/north/rosters/2028/12", base + "/tiers", base + "/homework/copy",
        assignment + "/workflow", assignment + "/appeals",
        f"{assignment}/submissions/{quote(sid, safe='')}/annotations",
        assignment + "/report", assignment + "/report.csv", homework + "/report", homework + "/report.csv",
    )
    data = {path: api("GET", path, actor=TEACHER) for path in paths}
    single = {row["learner_id"]: row for row in data[assignment + "/report.csv"]}
    assert single[STU_ADV]["on_time_score_basis_points"] == "8500"
    multi = {row["learner_id"]: row for row in data[homework + "/report.csv"]}
    assert set(multi) == {STU_ADV, STU_FND}
    assert multi[STU_FND]["max_score"] == "200" and multi[STU_FND]["on_time_score"] == "0"
    assert multi[STU_FND][PROBLEM] == multi[STU_FND][SECOND] == "'-"
    assert data[assignment + "/workflow"]["extensions"][0]["learner_id"] == STU_FND
    return data


def verify_unavailable(api, base, sid, mode, published):
    assignments = base + "/assignments"
    assignment = assignments + "/asgn-all"
    homework = base + "/homework/multi"
    learner = f"{assignment}/learners/{STU_FND}"
    annotations = f"{assignment}/submissions/{quote(sid, safe='')}/annotations"
    for path in (ROSTER, base + "/tiers", assignment + "/workflow", assignment + "/appeals", annotations,
                 assignment + "/report", assignment + "/report.csv", homework + "/report", homework + "/report.csv"):
        api("GET", path, 503, actor=TEACHER)
    for path in (ROSTER, ROSTER + "/regroup", ROSTER + "/promote", assignments,
                 homework + "/publish", homework + "/clone", assignment + "/workflow/batch",
                 learner + "/revision-review", assignment + "/appeals/1/resolve"):
        api("POST", path, 503, actor=TEACHER, payload={})
    api("PUT", base + "/homework/copy", 503, actor=TEACHER, payload=published["definition"])
    api("PUT", base + "/tiers", 503, actor=TEACHER, payload={"tiers": [{"learner_id": STU_FND, "tier": "advanced"}]})
    api("POST", annotations, 503, actor=TEACHER, payload={"line_number": 1, "body": mode})
    api("DELETE", assignment + "/annotations/1", 503, actor=TEACHER)
    api("POST", learner + "/revision-request", 503, actor=TEACHER, payload={"teacher_note": mode})
    api("PUT", learner + "/extension", 503, actor=TEACHER, payload={"extended_deadline": int(time()) + 9000})
    api("DELETE", learner + "/extension", 503, actor=TEACHER)
    api("POST", assignment + "/appeals", 503, actor=STU_FND, payload={"reason": mode})

    account = "import-" + mode
    report = api("POST", "/v2/schools/north/accounts/batch-import", actor=TEACHER,
                 payload={"accounts": [{"id": account}]})
    assert [entry["id"] for entry in report["created"]] == [account]
    classes = api("GET", "/v2/me/classes?academic_year=2026", actor=STU_FND)["classes"]
    assert classes[0]["class_id"] == published["class_id"]
    assert api("GET", assignment, actor=STU_FND) in api("GET", assignments, actor=STU_FND)["assignments"]
    assert published in api("GET", base + "/homework", actor=STU_FND)["homework"]
    assert api("GET", homework, actor=STU_FND) == published
    assert api("GET", homework + "/grade", actor=STU_FND)["totals"]["max_basis_points"] == 20000
    print(f"[PASS] {mode}: Teaching reads/writes returned 503, Web import and student reads available")


def submit_during_outage(api, base, published, database_url):
    aid = published["questions"][0]["assignment_id"]
    question = f"{base}/assignments/{quote(aid, safe='')}"
    problem = api("GET", question + "/problem", actor=STU_FND)
    assert problem["samples"] == DRAFT["samples"] and "hidden_cases" not in problem
    receipt = api("POST", question + "/submissions", 202, actor=STU_FND, key="teaching-outage",
                  payload={"language": "python3", "source": CORRECT_SOURCE})
    grade = api("GET", question + "/grade", actor=STU_FND)
    for _ in range(5):
        if not grade["has_pending"]:
            break
        run_worker(database_url)
        grade = api("GET", question + "/grade", actor=STU_FND)
    assert grade["on_time"] is not None and grade["on_time"]["score_basis_points"] == 10000, grade
    homework = api("GET", base + "/homework/multi/grade", actor=STU_FND)
    assert homework["questions"][0] == grade and homework["totals"]["on_time_basis_points"] == 10000
    history = api("GET", f"{question}/learners/{STU_FND}/submissions", actor=STU_FND)
    assert history["entries"][0]["submission_id"] == receipt["submission_id"]
    source = f"{question}/submissions/{quote(receipt['submission_id'], safe='')}/source"
    assert api("GET", source, actor=TEACHER)["source"] == CORRECT_SOURCE
    print("[PASS] Published question scored 10000 during shutdown, grades, history and source available")


def main():
    gateway, teaching = loopback_binds(2)
    token = secrets.token_hex(32)
    settings = {
        "CODENEXUS_TEACHING_ADDR": teaching,
        "CODENEXUS_TEACHING_TOKEN": token,
        "CODENEXUS_ALLOW_INSECURE_COOKIE": "1",
    }
    service = None

    @contextmanager
    def remote_gateway(database_url, upstream):
        nonlocal service
        env = os.environ | settings | {
            "CODENEXUS_DATABASE_URL": database_url,
            "CODENEXUS_WEB_ORIGIN": "http://" + gateway,
        }
        service = subprocess.Popen([ROOT / "target/release/codenexus-web", "--teaching"], env=env)
        try:
            wait_server(service, [teaching])
            remote = settings | {"CODENEXUS_TEACHING_MODE": "remote"}
            with web_fixture(database_url, upstream, remote, address=gateway) as web:
                yield web
        finally:
            stop_process(service)

    with phase_a_fixture(remote_gateway, cookie_name=COOKIE) as fixture:
        api, cookies, class_id, sid, database_url, upstream = fixture
        base = f"/v2/classes/{quote(class_id, safe='')}"
        direct = http_requests(teaching, cookie_name=COOKIE)
        direct("GET", ROSTER, 401, cookie=cookies[TEACHER])
        direct("GET", ROSTER, 401, cookie=cookies[TEACHER], headers={TOKEN_HEADER: secrets.token_hex(32)})
        direct("GET", ROSTER, cookie=cookies[TEACHER], headers={TOKEN_HEADER: token})
        published = extend_phase_a(api, base, class_id)
        saved = snapshot(api, base, sid)
        print("[PASS] Remote Phase A, Teaching token, roster changes, clone, batch and both CSV reports")
        off = settings | {"CODENEXUS_TEACHING_MODE": "off"}
        with web_fixture(database_url, upstream, off) as (address, origin):
            disabled = phase_a_api(http_requests(address, cookie_name=COOKIE), origin, cookies)
            verify_unavailable(disabled, base, sid, "off", published)
        assert service.poll() is None
        stop_process(service)
        if os.name == "posix":
            assert service.returncode == 0, "Teaching failed to drain on SIGTERM"
        verify_unavailable(api, base, sid, "disconnected", published)
        local = settings | {"CODENEXUS_TEACHING_MODE": "local"}
        with web_fixture(database_url, upstream, local) as (address, origin):
            read = phase_a_api(http_requests(address, cookie_name=COOKIE), origin, cookies)
            assert snapshot(read, base, sid) == saved, "local Teaching data differs from remote writes"
            print("[PASS] Local roster, homework, workflow, reports and CSV match remote data")
            submit_during_outage(api, base, published, database_url)
            rows = read("GET", base + "/homework/multi/report.csv", actor=TEACHER)
            row = next(row for row in rows if row["learner_id"] == STU_FND)
            assert row["on_time_score"] == "100" and row[PROBLEM] == "100"


if __name__ == "__main__":
    main()
