#!/usr/bin/env python3
"""Archive a UOJ database snapshot without writing to CodeNexus operational tables."""

import argparse
from collections import Counter
import json
import os
import re
import subprocess
import sys

# Explicit allowlist. User credentials, email, IP history and private messages
# are deliberately excluded. The schema inventory still records their column names.
TABLES = {
    "user_info": ("username", "username usergroup rating ac_num register_time motto"),
    "problems": ("id", "id title is_hidden submission_requirement hackable extra_config zan ac_num submit_num"),
    "problems_contents": ("id", "id statement statement_md"),
    "problems_permissions": ("username problem_id", "username problem_id"),
    "problems_tags": ("id", "id problem_id tag"),
    "contests": ("id", "id name start_time last_min player_num status extra_config zan"),
    "contests_problems": ("problem_id contest_id", "problem_id contest_id"),
    "contests_permissions": ("username contest_id", "username contest_id"),
    "contests_registrants": ("contest_id username", "username user_rating contest_id has_participated rank"),
    "submissions": ("id", "id problem_id contest_id submit_time submitter content language tot_size judge_time result status result_error score used_time used_memory is_hidden status_details"),
    "contests_submissions": ("contest_id submitter problem_id", "contest_id submitter problem_id submission_id score penalty"),
}
NUMERIC = set("id problem_id contest_id submission_id is_hidden hackable zan ac_num submit_num rating last_min player_num user_rating has_participated rank tot_size score used_time used_memory penalty".split())
REFERENCES = {
    "problems_contents": {"id": "problems"},
    "problems_permissions": {"username": "user_info", "problem_id": "problems"},
    "problems_tags": {"problem_id": "problems"},
    "contests_problems": {"problem_id": "problems", "contest_id": "contests"},
    "contests_permissions": {"username": "user_info", "contest_id": "contests"},
    "contests_registrants": {"username": "user_info", "contest_id": "contests"},
    "submissions": {"submitter": "user_info", "problem_id": "problems", "contest_id": "contests"},
    "contests_submissions": {"submitter": "user_info", "problem_id": "problems", "contest_id": "contests", "submission_id": "submissions"},
}


def command(var, default, flags, sql, stage):
    args = json.loads(os.environ.get(var, json.dumps(default)))
    if not isinstance(args, list) or not args or not all(isinstance(arg, str) for arg in args):
        raise ValueError(f"{var} must contain a nonempty JSON argument array")
    result = subprocess.run(args + flags, input=sql, encoding="utf-8",
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False)
    if result.returncode:
        if "UOJ_ARCHIVE_MISMATCH" in result.stderr:
            raise ValueError("archive differs from source or does not exist; transaction rolled back")
        raise ValueError(f"{stage} failed (client exit {result.returncode}); verify connection, schema and permissions")
    return result.stdout


def source_snapshot():
    inventory = """SELECT 'schema', TABLE_NAME, COLUMN_NAME, COLUMN_TYPE
                   FROM information_schema.COLUMNS WHERE TABLE_SCHEMA=DATABASE();"""
    lock = ", ".join(f"`{table}` READ" for table in TABLES)
    queries = [f"SET time_zone='+00:00'; {inventory}", f"LOCK TABLES {lock};"]
    for table, (_, fields) in TABLES.items():
        cells = ", ".join(
            f"HEX(CAST(`{field}` AS CHAR))" if field in NUMERIC else f"HEX(`{field}`)"
            for field in fields.split()
        )
        queries.append(f"SELECT '{table}', {cells} FROM `{table}`;")
    queries.append("UNLOCK TABLES;")
    data = command("UOJ_MYSQL_COMMAND", ["mariadb"],
                   ["--batch", "--skip-column-names", "--raw", "--default-character-set=utf8mb4"],
                   "\n".join(queries), "source snapshot")

    schema = {}
    tables = {table: {} for table in TABLES}
    for line in data.splitlines():
        table, *cells = line.split("\t")
        if table == "schema":
            source_table, field, column_type = cells
            schema.setdefault(source_table, {})[field] = column_type
            continue
        pk, fields = TABLES[table]
        row = {field: decode(field, cell) for field, cell in zip(fields.split(), cells, strict=True)}
        key = tuple(row[field] for field in pk.split())
        if None in key or key in tables[table]:
            raise ValueError(f"source {table} contains a missing or duplicate source key")
        tables[table][key] = row
    return schema, tables


def decode(field, cell):
    if cell == "NULL":
        return None
    blob = bytes.fromhex(cell)
    if field == "result":
        return blob.hex()
    value = blob.decode("utf-8")
    # A JSONB string cannot hold a NUL. Retain the exact source bytes instead.
    if "\x00" in value:
        return {"utf8_hex": blob.hex()}
    return int(value) if field in NUMERIC else value


def archive_records(schema, tables):
    report = {"unknown_tables": sorted(set(schema) - TABLES.keys()),
              "unimported_columns": {
                  table: sorted(set(schema.get(table, {})) - set(fields.split()))
                  for table, (_, fields) in TABLES.items()
                  if set(schema.get(table, {})) - set(fields.split())
              }}
    counts = Counter()
    records = {}
    for table, rows in tables.items():
        for key, row in rows.items():
            missing = [
                field for field, referenced in REFERENCES.get(table, {}).items()
                if row[field] is not None and (row[field],) not in tables[referenced]
            ]
            diagnostics = [f"missing_reference:{field}" for field in missing]
            if table == "problems":
                if key not in tables["problems_contents"]:
                    diagnostics.append("missing_problem_statement")
                diagnostics.extend(["owner_unmapped", "judge_data_not_supplied"])
            if table == "submissions":
                diagnostics.append("submission_files_unverified")
                if row["contest_id"] is None:
                    diagnostics.append("practice_context_unverified")
                if row["language"] not in ("C", "C++", "C++11", "C++14", "C++17", "Python3"):
                    diagnostics.append("unmapped_language")
                if row["status"] != "Judged":
                    diagnostics.append("unmapped_or_unfinished_status")
                if row["score"] is not None and not 0 <= row["score"] <= 100:
                    diagnostics.append("score_outside_uoj_scale")
                linked = tables["contests_problems"]
                if row["contest_id"] is not None and (row["problem_id"], row["contest_id"]) not in linked:
                    diagnostics.append("missing_contest_problem_link")
            if table == "contests_submissions":
                submission = tables["submissions"].get((row["submission_id"],))
                if submission and any(row[field] != submission[field]
                                      for field in ("contest_id", "problem_id", "submitter")):
                    diagnostics.append("conflicting_contest_submission_link")
            if "is_hidden" in row and row["is_hidden"] not in (0, 1):
                diagnostics.append("invalid_visibility")
            counts.update(diagnostics)
            records[(table, key)] = {"raw": row, "diagnostics": diagnostics}
    report["diagnostic_counts"] = dict(sorted(counts.items()))
    report["counts"] = {table: len(rows) for table, rows in tables.items()}
    records[("_snapshot", ())] = {"format": 1, "source_schema": schema, "report": report}
    return records, report


def copy_field(value):
    return value.replace("\\", "\\\\").replace("\t", "\\t").replace("\n", "\\n").replace("\r", "\\r")


def sync_archive(instance, records, mode):
    # The instance is already constrained to identifier-safe ASCII. Every other
    # untrusted value is encoded as COPY text rather than SQL syntax.
    payload = ["BEGIN;", """
CREATE TEMP TABLE uoj_incoming (
    entity text NOT NULL,
    source_key jsonb NOT NULL,
    record jsonb NOT NULL,
    PRIMARY KEY (entity, source_key)
) ON COMMIT DROP;
COPY uoj_incoming FROM STDIN;"""]
    for (entity, key), record in records.items():
        fields = (entity, json.dumps(key, ensure_ascii=False),
                  json.dumps(record, ensure_ascii=False))
        payload.append("\t".join(map(copy_field, fields)))
    payload.append(r"\.")
    payload.append("SELECT pg_advisory_xact_lock(2096291037);")
    if mode == "import":
        payload.append(f"""
CREATE SCHEMA IF NOT EXISTS codenexus_uoj_history;
REVOKE ALL ON SCHEMA codenexus_uoj_history FROM PUBLIC;
CREATE TABLE IF NOT EXISTS codenexus_uoj_history.archive (
    source_instance text NOT NULL,
    entity text NOT NULL,
    source_key jsonb NOT NULL,
    record jsonb NOT NULL,
    PRIMARY KEY (source_instance, entity, source_key)
);
REVOKE ALL ON codenexus_uoj_history.archive FROM PUBLIC;
INSERT INTO codenexus_uoj_history.archive (source_instance, entity, source_key, record)
SELECT '{instance}', entity, source_key, record FROM uoj_incoming
WHERE NOT EXISTS (
    SELECT 1 FROM codenexus_uoj_history.archive WHERE source_instance = '{instance}'
);""")
    payload.append(f"""
DO $check$
BEGIN
    IF to_regclass('codenexus_uoj_history.archive') IS NULL THEN
        RAISE EXCEPTION 'UOJ_ARCHIVE_MISMATCH';
    END IF;
    IF EXISTS (
        SELECT 1 FROM uoj_incoming incoming
        FULL JOIN (
            SELECT entity, source_key, record
            FROM codenexus_uoj_history.archive
            WHERE source_instance = '{instance}'
        ) stored USING (entity, source_key)
        WHERE incoming.record IS DISTINCT FROM stored.record
    ) THEN
        RAISE EXCEPTION 'UOJ_ARCHIVE_MISMATCH';
    END IF;
END
$check$;
SELECT entity, count(*) FROM codenexus_uoj_history.archive
WHERE source_instance = '{instance}' GROUP BY entity ORDER BY entity;
COMMIT;""")
    result = command("UOJ_PSQL_COMMAND", ["psql"],
                     ["-X", "-qAt", "-v", "ON_ERROR_STOP=1"],
                     "\n".join(payload), "Postgres archive")
    return {entity: int(count) for line in result.splitlines() if line
            for entity, count in [line.split("|", 1)] if entity != "_snapshot"}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("import", "verify"))
    parser.add_argument("--instance", required=True, help="immutable source snapshot identifier")
    args = parser.parse_args()
    if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_-]{0,79}", args.instance):
        parser.error("instance must use 1–80 ASCII letters, digits, underscores or hyphens")
    try:
        schema, tables = source_snapshot()
        records, report = archive_records(schema, tables)
        counts = sync_archive(args.instance, records, args.mode)
    except (OSError, ValueError, TypeError, KeyError) as error:
        print(f"UOJ migration failed: {error}", file=sys.stderr)
        return 1
    report["target_counts"] = {table: counts.get(table, 0) for table in TABLES}
    report["instance"] = args.instance
    print(json.dumps(report, ensure_ascii=False, sort_keys=True, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
