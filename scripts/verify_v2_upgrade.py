#!/usr/bin/env python3
"""Upgrade the last shipped schema with a finished and a pending legacy submission."""

import os
import subprocess

from bench_status_http import ROOT, docker
from practice_fixture import database


BASELINE = "ae659f26798ac0c9c2db744696ce960022dfc057"
# Store::init bootstrap order in this specific release.
SCHEMAS = ("schema", "contest_scoreboard", "accounts", "school", "store/catalog/authoring",
           "store/legacy_history", "operations", "store/collections", "store/practice_evidence")


def main():
    with database("upgrade", os.environ.get("CODENEXUS_POSTGRES_IMAGE", "postgres:16-alpine")) as (pg, url):
        def sql(statement):
            return docker("exec", "-i", pg, "psql", "-XAt", "-v", "ON_ERROR_STOP=1",
                          "-U", "postgres", "-d", "bench", input=statement)

        for schema in SCHEMAS:
            sql(subprocess.check_output(
                ["git", "show", f"{BASELINE}:src/runtime/{schema}.sql"], cwd=ROOT, text=True))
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
        receipts = sql("""
            SELECT s.id,s.revision,t.attempt,t.result,t.score_basis_points
            FROM codenexus_v2_submissions s JOIN codenexus_v2_all_tasks t ON t.submission_id=s.id
            ORDER BY s.id
        """).splitlines()
        assert receipts == ['done|r1|1|"accepted"|10000', 'pending|r1|1|"accepted"|10000'], receipts
        print("Upgrade preserved both receipts and judged the original queued submission.")


if __name__ == "__main__":
    main()
