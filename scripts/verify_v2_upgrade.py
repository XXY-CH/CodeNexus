#!/usr/bin/env python3
"""Upgrade released V2 schemas and verify existing receipts and enrollment policy."""

import os
import subprocess

from bench_status_http import ROOT, docker
from practice_fixture import database


BASELINE = "ae659f26798ac0c9c2db744696ce960022dfc057"
INVITATION_RELEASE = "c047ccedd9516a15f75614438c22befb7bbd9270"
# Store::init bootstrap order in each release.
SCHEMAS = ("schema", "contest_scoreboard", "accounts", "school", "store/catalog/authoring",
           "store/legacy_history", "operations", "store/collections", "store/practice_evidence")
INVITATION_SCHEMAS = ("schema", "store/judge_cases", "store/judge_languages", "contest_scoreboard",
                      "accounts", "school", "store/contest/eligibility", *SCHEMAS[4:])


def verify_release(revision, schemas):
    with database("upgrade", os.environ.get("CODENEXUS_POSTGRES_IMAGE", "postgres:16-alpine")) as (pg, url):
        def sql(statement):
            return docker("exec", "-i", pg, "psql", "-XAt", "-v", "ON_ERROR_STOP=1",
                          "-U", "postgres", "-d", "bench", input=statement)

        for schema in schemas:
            sql(subprocess.check_output(
                ["git", "show", f"{revision}:src/runtime/{schema}.sql"], cwd=ROOT, text=True))
        if revision == INVITATION_RELEASE:
            sql("""
                INSERT INTO codenexus_v2_accounts(id,role,password_hash)
                  VALUES ('organizer','teacher',''),('student','student','');
                INSERT INTO codenexus_v2_contests(contest_id,organizer_id,starts_at,ends_at,eligibility_policy)
                  VALUES ('legacy','organizer',1,100,'{"roster":null,"invited_students":["student","unassigned"]}');
                INSERT INTO codenexus_v2_contest_eligible_students(contest_id,learner_id)
                  VALUES ('legacy','student'),('legacy','unassigned');
                INSERT INTO codenexus_v2_contest_registrations(contest_id,learner_id) VALUES ('legacy','student');
            """)
        sql("""
            INSERT INTO codenexus_v2_problem_versions(problem_id,revision,cases)
              VALUES ('sum','r1','[{"input":"1","expected":"2"}]');
            INSERT INTO codenexus_v2_submissions(id,learner_id,problem_id,revision,received_at,source)
              SELECT id,'student','sum','r1',20,convert_to('print(int(input())+1)','UTF8')
              FROM unnest(ARRAY['done','pending']) id;
            INSERT INTO codenexus_v2_tasks(submission_id,attempt,result) VALUES
              ('done',1,'"accepted"'),('pending',0,NULL);
        """)
        env = os.environ | {"CODENEXUS_DATABASE_URL": url}
        env.setdefault("CODENEXUS_PYTHON_IMAGE", "public.ecr.aws/docker/library/python:3.12-alpine")
        for binary, args in [("codenexus-init", []), ("codenexus-init", []), ("codenexus-worker", ["--once"])]:
            subprocess.run([ROOT / "target/release" / binary, *args], env=env, check=True)
        versions = sql("SELECT version FROM public.codenexus_v2_schema_migrations ORDER BY version")
        assert versions.splitlines() == ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12"], versions
        assert sql("SELECT DISTINCT time_policy FROM public.codenexus_v2_problem_versions") == "uniform"
        assert sql("SELECT count(*) FROM public.codenexus_v2_learning_judgments") == "0"
        assert sql("SELECT submission_id FROM public.codenexus_v2_outbox") == "pending"
        for _ in range(2):
            subprocess.run([ROOT / "target/release/codenexus-events", "--backfill", "--drain"],
                           env=env, check=True)
        judgments = sql("""
            SELECT submission_id,attempt,revoked,verdict,score_basis_points
            FROM public.codenexus_v2_learning_judgments ORDER BY submission_id
        """).splitlines()
        assert judgments == ["done|1|f|accepted|10000", "pending|1|f|accepted|10000"], judgments
        assert sql("SELECT count(*),count(published_at) FROM public.codenexus_v2_outbox") == "2|2"
        receipts = sql("""
            SELECT s.id,s.revision,t.attempt,t.result,t.score_basis_points
            FROM codenexus_v2_submissions s JOIN codenexus_v2_all_tasks t ON t.submission_id=s.id
            ORDER BY s.id
        """).splitlines()
        assert receipts == ['done|r1|1|"accepted"|10000', 'pending|r1|1|"accepted"|10000'], receipts
        if revision == INVITATION_RELEASE:
            preserved = sql("""
                SELECT count(*) FROM codenexus_v2_contest_registrations
                WHERE contest_id='legacy' AND learner_id='student'
            """)
            assert preserved == "1", preserved
            eligible = sql("""
                SELECT public.codenexus_v2_contest_eligible('legacy', false, id)
                FROM unnest(ARRAY['student','unassigned']) id
            """).splitlines()
            assert eligible == ["f", "f"], eligible
        print(f"Upgrade from {revision[:7]} passed.")


if __name__ == "__main__":
    verify_release(BASELINE, SCHEMAS)
    verify_release(INVITATION_RELEASE, INVITATION_SCHEMAS)
