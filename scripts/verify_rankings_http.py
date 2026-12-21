#!/usr/bin/env python3
"""Verify public practice rankings through the Web gateway and PostgreSQL."""

import json
from http.cookies import SimpleCookie

from practice_fixture import practice_fixture
from verify_web import COOKIE, REGISTER, SESSION, http_requests, web_fixture


BOARD = "/v2/rankings/practice"
PREFERENCES = "/v2/me/ranking-preferences"


def verify(address, origin, sql):
    request = http_requests(address)
    same_origin = {"Origin": origin}
    actors = ("school-private-a", "school-private-b", "school-private-c", "school-private-d")
    cookies = []
    for actor in actors:
        credentials = {"id": actor, "password": "ranking-test-password"}
        request("POST", REGISTER, 201, payload=credentials, headers=same_origin)
        headers, _ = request("POST", SESSION, 204, payload=credentials, headers=same_origin)
        cookies.append(SimpleCookie(headers["Set-Cookie"])[COOKIE].value)

    def api(method, path, status=200, **kwargs):
        headers, body = request(method, path, status, **kwargs)
        assert headers["Cache-Control"] == "no-store"
        return json.loads(body) if body else None

    def opt(index, name):
        return api("PUT", PREFERENCES, cookie=cookies[index], headers=same_origin,
                   payload={"display_name": name})

    sql(r"""
        INSERT INTO codenexus_v2_problem_versions (problem_id, revision, cases)
        SELECT id,'r1','[]' FROM unnest(ARRAY['p1','p2','p3','hidden']) id;
        INSERT INTO codenexus_v2_public_catalog
        SELECT problem_id,revision,problem_id,'statement','basic',ARRAY['math'],'[]'
        FROM codenexus_v2_problem_versions WHERE problem_id <> 'hidden';
        INSERT INTO codenexus_v2_submissions (id,learner_id,problem_id,revision,received_at,source,language) VALUES
          ('a1','school-private-a','p1','r1',0,'source','python3'),
          ('a2','school-private-a','p1','r1',0,'source','cpp'),
          ('a3','school-private-a','p2','r1',0,'source','python3'),
          ('b1','school-private-b','p1','r1',0,'source','python3'),
          ('b2','school-private-b','hidden','r1',0,'source','python3'),
          ('c1','school-private-c','p3','r1',0,'source','cpp'),
          ('d1','school-private-d','p1','r1',0,'source','python3');
        INSERT INTO codenexus_v2_tasks (submission_id,attempt,result) VALUES
          ('a1',1,'"accepted"'), ('a3',1,'"accepted"'), ('b1',1,'"accepted"'),
          ('b2',1,'"accepted"'), ('d1',1,'"accepted"');
        INSERT INTO codenexus_v2_cpp_tasks (submission_id,attempt,result) VALUES
          ('a2',1,'"accepted"'), ('c1',1,'"accepted"');
        INSERT INTO codenexus_v2_legacy_receipts
          (instance,source_id,owner,problem_id,submitted_at,language,status,confirmed_public_ac) VALUES
          ('history',1,'school-private-a','p1','past','cpp','accepted',true),
          ('history',2,'school-private-b','p2','past','cpp','accepted',true),
          ('history',3,'school-private-b','p3','past','cpp','accepted',false);
        INSERT INTO codenexus_v2_assignments
          (class_id,assignment_id,problem_id,revision,deadline,students,teachers)
        VALUES ('class-a','homework','p3','r1',0,ARRAY['school-private-a'],ARRAY['private-teacher']);
        INSERT INTO codenexus_v2_submissions
          (id,learner_id,problem_id,revision,received_at,source,class_id,assignment_id)
        VALUES ('class-ac','school-private-a','p3','r1',0,'source','class-a','homework');
        INSERT INTO codenexus_v2_tasks (submission_id,attempt,result) VALUES ('class-ac',1,'"accepted"');
        INSERT INTO codenexus_v2_contests (contest_id,organizer_id,starts_at,ends_at)
        VALUES ('contest-a','private-teacher',0,1);
        INSERT INTO codenexus_v2_contest_problems VALUES ('contest-a','p3','r1');
        INSERT INTO codenexus_v2_contest_registrations (contest_id,learner_id)
        VALUES ('contest-a','school-private-a');
        INSERT INTO codenexus_v2_submissions
          (id,learner_id,problem_id,revision,received_at,source,contest_id,contest_official,contest_received_at_us)
        VALUES ('contest-ac','school-private-a','p3','r1',0,'source','contest-a',true,0);
        INSERT INTO codenexus_v2_tasks (submission_id,attempt,result) VALUES ('contest-ac',1,'"accepted"');
    """)
    api("GET", PREFERENCES, 401)
    api("PUT", PREFERENCES, 401, headers=same_origin, payload={"display_name": "Guest"})
    assert api("GET", PREFERENCES, cookie=cookies[0]) == {"display_name": None}
    assert api("GET", BOARD) == {"entries": [], "next_offset": None}
    api("PUT", PREFERENCES, 403, cookie=cookies[0], payload={"display_name": "Wrong origin"})
    api("PUT", PREFERENCES, 403, cookie=cookies[0], payload={"display_name": "Wrong origin"},
        headers={"Origin": "https://other.invalid"})
    for invalid in ({}, {"display_name": ""}, {"display_name": "a\x00b"},
                    {"display_name": "名" * 43},
                    {"display_name": "Allowed", "account_id": actors[1]}):
        api("PUT", PREFERENCES, 400, cookie=cookies[0], headers=same_origin, payload=invalid)
    for invalid in ("?offset=-1", "?limit=0", "?limit=101", "?limit=2&limit=3", "?user_id=x"):
        api("GET", BOARD + invalid, 400)

    assert opt(0, "  Shared  ") == {"display_name": "Shared"}
    assert api("GET", PREFERENCES, cookie=cookies[1]) == {"display_name": None}
    assert opt(1, "Shared") == {"display_name": "Shared"}
    assert opt(2, "Third") == {"display_name": "Third"}
    shared = {"rank": 1, "display_name": "Shared", "score": 4, "solved": 2}
    third = {"rank": 3, "display_name": "Third", "score": 2, "solved": 1}
    assert api("GET", BOARD + "?limit=1") == {"entries": [shared], "next_offset": 1}
    assert api("GET", BOARD + "?offset=1&limit=2") == {
        "entries": [shared, third], "next_offset": None}
    assert api("GET", BOARD + "?offset=3") == {"entries": [], "next_offset": None}

    # Simulate the committed current task result after correction.
    sql("""UPDATE codenexus_v2_tasks SET result='"wrong_answer"' WHERE submission_id='a3'""")
    expected = [shared, {"rank": 2, "display_name": "Shared", "score": 2, "solved": 1},
                {"rank": 2, "display_name": "Third", "score": 2, "solved": 1}]
    assert api("GET", BOARD)["entries"] == expected

    sql("DELETE FROM codenexus_v2_public_catalog WHERE problem_id='p1'")
    assert api("GET", BOARD)["entries"] == [
        {"rank": 1, "display_name": "Shared", "score": 2, "solved": 1},
        {"rank": 1, "display_name": "Third", "score": 2, "solved": 1},
    ]
    assert opt(1, None) == {"display_name": None}
    sql("UPDATE codenexus_v2_accounts SET enabled=false WHERE id='school-private-c'")
    api("GET", PREFERENCES, 401, cookie=cookies[2])
    assert api("GET", BOARD)["entries"] == []


def main():
    with practice_fixture() as (_, url, upstream, sql):
        with web_fixture(url, upstream) as (address, origin):
            verify(address, origin, sql)
    print("Public practice ranking HTTP acceptance passed.")


if __name__ == "__main__":
    main()
