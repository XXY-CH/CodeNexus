#!/usr/bin/env python3
"""Exercise the two personal read endpoints through a real HTTP server and PostgreSQL."""

import base64
import http.client
import json
import os
import subprocess

from bench_status_http import ROOT, seed
from practice_fixture import practice_fixture


def verify(address, sql):
    conn = http.client.HTTPConnection(address, timeout=10)
    history = "/v2/me/submissions"
    profile = "/v2/me/profile"

    def get(path, user=2, expected=200):
        token = base64.urlsafe_b64encode(user.to_bytes(32, "big")).rstrip(b"=").decode()
        conn.request("GET", path, headers={"Authorization": "Bearer " + token})
        response = conn.getresponse()
        body = response.read()
        assert response.status == expected, (path, response.status, expected)
        assert response.getheader("Cache-Control") == "no-store"
        return json.loads(body) if body else None

    try:
        sql("""INSERT INTO codenexus_v2_submissions (id, learner_id, problem_id, revision, received_at, source, language)
               SELECT name, 'bench-student-2','bench-problem','r1',0,'private-source','cpp'
               FROM unnest(ARRAY['other-a','other-b']) name;
               INSERT INTO codenexus_v2_cpp_tasks(submission_id,attempt,result) VALUES
                    ('other-a',1,'\"accepted\"'),('other-b',1,'\"wrong_answer\"');""")
        # Formal test data alone must never expose an unpublished problem.
        assert get("/v2/problems")["problems"] == []
        get("/v2/problems/bench-problem", expected=404)
        assert get(profile)["solved_by_difficulty"] == {}
        sql("""INSERT INTO codenexus_v2_problem_versions VALUES ('b2','r1','[]');
               INSERT INTO codenexus_v2_public_catalog VALUES
                 ('bench-problem','r1','Example','Read two numbers','basic',ARRAY['math'],'[]'),
                 ('b2','r1','Example 2','Compute a sum','advanced',ARRAY['math'],'[]');""")
        catalog = get("/v2/problems?limit=1")
        assert [x["problem_id"] for x in catalog["problems"]] == ["b2"]
        assert (
            get("/v2/problems?after=" + catalog["next"])["problems"][0]["problem_id"]
            == "bench-problem"
        )
        assert (
            get("/v2/problems?difficulty=basic&tag=math")["problems"][0]["color"]
            == "orange"
        )
        assert get("/v2/problems?id=b2")["problems"][0]["color"] == "green"
        assert [p["problem_id"] for p in get("/v2/problems?title=example+2")["problems"]] == ["b2"]
        assert get("/v2/problems?title=xAmPlE&progress=solved")["problems"][0]["problem_id"] == "bench-problem"
        assert get("/v2/problems?progress=solved", user=1)["problems"] == []
        assert [p["problem_id"] for p in get("/v2/problems?progress=attempted", user=1)["problems"]] == ["bench-problem"]
        assert [p["problem_id"] for p in get("/v2/problems?progress=unattempted")["problems"]] == ["b2"]
        # Solving the same visible problem in class changes neither practice status nor levels.
        sql(r"""INSERT INTO codenexus_v2_assignments
                   (class_id, assignment_id, problem_id, revision, deadline, students, teachers)
                 VALUES ('class-a','homework','b2','r1',0,ARRAY['bench-student-3'],ARRAY['protected-teacher']);
                 INSERT INTO codenexus_v2_submissions
                   (id, learner_id, problem_id, revision, received_at, source, class_id, assignment_id)
                 VALUES ('class-only','bench-student-3','b2','r1',-1,'class-source','class-a','homework');
                 INSERT INTO codenexus_v2_tasks (submission_id,attempt,result) VALUES ('class-only',1,'"accepted"');""")
        assert [p["problem_id"] for p in get("/v2/problems?progress=unattempted", user=3)["problems"]] == ["b2"]
        assert get(profile, 3)["solved_by_difficulty"] == {}
        detail = get("/v2/problems/bench-problem")
        assert (
            detail["statement"] == "Read two numbers"
            and detail["samples"] == []
            and "cases" not in detail
        )
        get("/v2/problems?difficulty=unknown", expected=400)
        first = get(history + "?limit=1")
        assert [x["submission_id"] for x in first["entries"]] == ["other-b"]
        assert first["entries"][0]["score_basis_points"] == 0
        tail = get(history + "?limit=2&before=" + first["next"])
        assert [x["submission_id"] for x in tail["entries"]] == [
            "other-a",
            "bench-sub-2",
        ]
        assert tail["next"] is None
        assert all(
            x["result"] == "accepted" and x["score_basis_points"] == 10000
            for x in tail["entries"]
        )
        assert all("source" not in x for x in first["entries"] + tail["entries"])
        assert get(profile) == {
            "user_id": "bench-student-2",
            "public_solved": 1,
            "solved_by_difficulty": {"basic": 1},
            "practice_score": 2,
            "level": "起步",
            "color": "gray",
            "remaining_to_next": 18,
            "contest_rating": None,
            "contest_max_rating": None,
            "contests_rated": 0,
            "contest_last_delta": None,
            "contest_tier_id": None,
            "contest_tier": None,
        }
        other = get(history + "?before=" + first["next"], user=1)
        assert [x["submission_id"] for x in other["entries"]] == ["bench-sub-1"]
        assert (
            other["entries"][0]["state"] == "running"
            and get(profile, 1)["public_solved"] == 0
        )
        assert get(history, 3)["entries"][0]["state"] == "queued"
        for query in (
            "limit=0",
            "limit=101",
            "limit=two",
            "before=bad",
            "limit=2&limit=3",
            "user_id=bench-student-1",
        ):
            get(history + "?" + query, expected=400)
        # Revocation must also apply to already-open HTTP connections.
        sql("DELETE FROM codenexus_v2_sessions WHERE account_id='bench-student-2'")
        get(profile, expected=401)
        get(history, expected=401)
        get("/v2/problems", expected=401)
    finally:
        conn.close()


def main():
    features = ["--features", "docker-reference"] if os.getenv("CODENEXUS_JUDGE_BACKEND") == "docker" else []
    with practice_fixture() as (name, db_url, address, sql):
        subprocess.run(
            [
                "cargo",
                "test",
                "--release",
                "--locked",
                *features,
                "--test",
                "public_catalog",
                "--",
                "--ignored",
            ],
            cwd=ROOT,
            env=os.environ | {"CODENEXUS_TEST_DATABASE_URL": db_url},
            check=True,
        )
        sql(
            "DELETE FROM codenexus_v2_public_catalog; DELETE FROM codenexus_v2_problem_versions;"
        )
        image = os.environ.get(
            "CODENEXUS_PYTHON_IMAGE", "public.ecr.aws/docker/library/python:3.12-alpine"
        )
        subprocess.run(
            [
                "cargo",
                "test",
                "--release",
                "--locked",
                *features,
                "--test",
                "practice_http",
                "--",
                "--ignored",
            ],
            cwd=ROOT,
            env=os.environ
            | {
                "CODENEXUS_TEST_DATABASE_URL": db_url,
                "CODENEXUS_TEST_HTTP": "http://" + address,
                "CODENEXUS_PYTHON_IMAGE": image,
            },
            check=True,
        )
        sql("DELETE FROM codenexus_v2_public_catalog;")
        seed(name, 3)
        verify(address, sql)
        print(
            "Personal profile, history pagination, result states, ownership and revocation passed."
        )


if __name__ == "__main__":
    main()
