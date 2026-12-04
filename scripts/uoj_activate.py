#!/usr/bin/env python3
"""Provision explicitly mapped V2 accounts and practice revisions from a UOJ archive."""

import argparse
import json
from pathlib import Path
import re
import sys

from uoj_import import command, copy_field

MAX_TEST_CASES = 256
MAX_CASE_BYTES = 1024 * 1024
MAX_PACKAGE_BYTES = 16 * 1024 * 1024


def identifier(value):
    if not isinstance(value, str) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]{0,79}", value):
        raise ValueError("mapping IDs must use 1–80 ASCII letters, digits, dots, underscores or hyphens")
    return value


def fields(value, required, optional=()):
    if not isinstance(value, dict) or set(required) - value.keys() or value.keys() - set(required) - set(optional):
        raise ValueError("unexpected or missing mapping fields")


def case_text(base, name):
    if not isinstance(name, str) or not name or Path(name).is_absolute():
        raise ValueError("test files must use relative paths")
    path = (base / name).resolve()
    if not path.is_relative_to(base) or not path.is_file():
        raise ValueError("test files must exist in the mapping directory")
    with path.open("rb") as stream:
        content = stream.read(MAX_CASE_BYTES + 1)
    if len(content) > MAX_CASE_BYTES or b"\x00" in content:
        raise ValueError("test input and expected output must fit in 1 MiB without NUL bytes")
    return content.decode("utf-8"), len(content)


def load_mapping(path):
    path = path.resolve()
    config = json.loads(path.read_text(encoding="utf-8"))
    fields(config, ("instance", "accounts", "problems"), ("confirmed_public_ac",))
    identifier(config["instance"])
    for name in ("accounts", "problems"):
        if not isinstance(config[name], list):
            raise ValueError("accounts and problems must be arrays")
    confirmed = config.get("confirmed_public_ac", [])
    if (not isinstance(confirmed, list) or
            any(type(n) is not int or not 1 <= n <= 4294967295 for n in confirmed) or
            len(confirmed) != len(set(confirmed))):
        raise ValueError("confirmed_public_ac must be a list of distinct positive UOJ submission IDs")
    if not config["accounts"] and not config["problems"] and not confirmed:
        raise ValueError("mapping must include an account or problem")
    rows = []
    for item in config["accounts"]:
        fields(item, ("source", "id", "role"))
        if not isinstance(item["source"], str) or not item["source"] or "\x00" in item["source"]:
            raise ValueError("source account must be a nonempty username")
        identifier(item["id"])
        if item["role"] not in ("student", "teacher"):
            raise ValueError("online account role must be student or teacher")
        rows.append({"entity": "user_info", "source_key": [item["source"]],
                     "target_key": [item["id"]], "spec": {"role": item["role"]}})
    for item in config["problems"]:
        fields(item, ("source", "id", "revision", "publish", "cases"), ("allow_hidden", "catalog"))
        if type(item["source"]) is not int or not 1 <= item["source"] <= 4294967295:
            raise ValueError("source problem must be a positive UOJ problem ID")
        if item["publish"] is not True or type(item.get("allow_hidden", False)) is not bool:
            raise ValueError("publish must be true and allow_hidden must be a boolean")
        if type(item.get("catalog", False)) is not bool:
            raise ValueError("catalog must be a boolean")
        if not isinstance(item["cases"], list) or not 1 <= len(item["cases"]) <= MAX_TEST_CASES:
            raise ValueError(f"publish requires 1–{MAX_TEST_CASES} test cases")
        cases = []
        total_bytes = 0
        for case in item["cases"]:
            fields(case, ("input", "expected"))
            input_text, input_bytes = case_text(path.parent, case["input"])
            expected_text, expected_bytes = case_text(path.parent, case["expected"])
            total_bytes += input_bytes + expected_bytes
            if total_bytes > MAX_PACKAGE_BYTES:
                raise ValueError("test input and expected output together must fit in 16 MiB per revision")
            cases.append({"input": input_text, "expected": expected_text})
        rows.append({"entity": "problems", "source_key": [item["source"]],
                     "target_key": [identifier(item["id"]), identifier(item["revision"])],
                     "catalog": item.get("catalog", False),
                     "spec": {"allow_hidden": item.get("allow_hidden", False), "cases": cases}})
    return config["instance"], rows, confirmed


def activate(instance, rows, confirmed):
    data = "".join(copy_field(json.dumps(row, ensure_ascii=False)) + "\n" for row in rows)
    sql = r"""
BEGIN;
SELECT pg_advisory_xact_lock(2096291037);
CREATE TEMP TABLE activation_input (row jsonb NOT NULL) ON COMMIT DROP;
COPY activation_input FROM STDIN;
""" + data + r"""\.
-- Serialize against teacher draft ownership as well as trusted publishing of the same ID.
SELECT pg_advisory_xact_lock(hashtextextended(problem_id,9471)) FROM (
    SELECT DISTINCT row->'target_key'->>0 AS problem_id FROM activation_input
    WHERE row->>'entity'='problems' ORDER BY problem_id
) targets;
LOCK TABLE public.codenexus_v2_accounts, public.codenexus_v2_problem_versions IN SHARE ROW EXCLUSIVE MODE;
CREATE TABLE IF NOT EXISTS codenexus_uoj_history.activation (
    source_instance text NOT NULL,
    entity text NOT NULL CHECK (entity IN ('user_info', 'problems')),
    source_key jsonb NOT NULL,
    target_key jsonb NOT NULL,
    spec jsonb NOT NULL,
    PRIMARY KEY (source_instance, entity, source_key, target_key),
    UNIQUE (entity, target_key),
    FOREIGN KEY (source_instance, entity, source_key)
        REFERENCES codenexus_uoj_history.archive (source_instance, entity, source_key)
);
REVOKE ALL ON codenexus_uoj_history.activation FROM PUBLIC;
DO $activate$
<<activation>>
DECLARE
    instance constant text := '""" + instance + r"""';
    item record;
    checked_ids bigint[] := ARRAY[""" + ",".join(map(str, confirmed)) + r"""]::bigint[];
    checked_count integer;
    source_row jsonb;
    prior codenexus_uoj_history.activation%ROWTYPE;
    target_id text;
    revision_id text;
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM codenexus_uoj_history.archive AS a
        WHERE a.source_instance = instance AND a.entity = '_snapshot'
    ) OR EXISTS (
        SELECT 1 FROM activation_input
        GROUP BY row->>'entity', row->'target_key' HAVING count(*) > 1
    ) THEN
        RAISE EXCEPTION 'UOJ_ACTIVATION_INVALID';
    END IF;
    FOR item IN
        SELECT parsed.*
        FROM activation_input,
             jsonb_to_record(row) AS parsed(entity text, source_key jsonb, target_key jsonb, spec jsonb)
    LOOP
        SELECT a.record->'raw' INTO source_row FROM codenexus_uoj_history.archive AS a
        WHERE a.source_instance = instance AND a.entity = item.entity AND a.source_key = item.source_key;
        IF NOT FOUND THEN
            RAISE EXCEPTION 'UOJ_ACTIVATION_INVALID';
        END IF;
        target_id := item.target_key->>0;
        revision_id := item.target_key->>1;
        SELECT a.* INTO prior FROM codenexus_uoj_history.activation AS a
        WHERE a.entity = item.entity AND a.target_key = item.target_key;
        IF FOUND THEN
            IF prior.source_instance <> instance OR prior.source_key <> item.source_key
                OR prior.spec <> item.spec THEN
                RAISE EXCEPTION 'UOJ_ACTIVATION_CONFLICT';
            END IF;
            IF item.entity = 'user_info' THEN
                PERFORM 1 FROM public.codenexus_v2_accounts AS a
                WHERE a.id = target_id AND a.role = item.spec->>'role' FOR SHARE;
            ELSE
                PERFORM 1 FROM public.codenexus_v2_problem_versions AS p
                WHERE p.problem_id = target_id AND p.revision = revision_id
                    AND p.cases = item.spec->'cases' FOR SHARE;
            END IF;
            IF NOT FOUND THEN
                RAISE EXCEPTION 'UOJ_ACTIVATION_CONFLICT';
            END IF;
            CONTINUE;
        END IF;
        IF item.entity = 'user_info' THEN
            IF EXISTS (
                SELECT 1 FROM codenexus_uoj_history.activation AS a
                WHERE a.source_instance = instance AND a.entity = item.entity AND a.source_key = item.source_key
            ) THEN
                RAISE EXCEPTION 'UOJ_ACTIVATION_CONFLICT';
            END IF;
            INSERT INTO public.codenexus_v2_accounts (id, role, enabled, password_hash)
            VALUES (target_id, item.spec->>'role', false, '');
        ELSE
            IF (source_row->'is_hidden' IS DISTINCT FROM '0'::jsonb AND
                (source_row->'is_hidden' IS DISTINCT FROM '1'::jsonb OR item.spec->'allow_hidden' <> 'true'::jsonb))
                OR NOT EXISTS (
                    SELECT 1 FROM codenexus_uoj_history.archive AS a
                    WHERE a.source_instance = instance AND a.entity = 'problems_contents'
                        AND a.source_key = item.source_key
                        AND (
                            (jsonb_typeof(a.record->'raw'->'statement_md') = 'string' AND
                             btrim(a.record->'raw'->>'statement_md') <> '')
                            OR (jsonb_typeof(a.record->'raw'->'statement') = 'string' AND
                             btrim(a.record->'raw'->>'statement') <> '')
                        )
                ) THEN
                RAISE EXCEPTION 'UOJ_ACTIVATION_INVALID';
            END IF;
            IF EXISTS (
                SELECT 1 FROM codenexus_uoj_history.activation AS a
                WHERE a.entity = item.entity
                    AND (a.target_key->>0 = target_id AND
                        (a.source_instance <> instance OR a.source_key <> item.source_key)
                        OR a.source_instance = instance AND a.source_key = item.source_key
                        AND a.target_key->>0 <> target_id)
            ) OR EXISTS (
                SELECT 1 FROM public.codenexus_v2_problem_versions AS p
                WHERE p.problem_id = target_id AND NOT EXISTS (
                    SELECT 1 FROM codenexus_uoj_history.activation AS a
                    WHERE a.entity = item.entity AND a.target_key = jsonb_build_array(p.problem_id, p.revision)
                )
            ) THEN
                RAISE EXCEPTION 'UOJ_ACTIVATION_CONFLICT';
            END IF;
            INSERT INTO public.codenexus_v2_problem_versions (problem_id, revision, cases)
            VALUES (target_id, revision_id, item.spec->'cases');
        END IF;
        INSERT INTO codenexus_uoj_history.activation (source_instance, entity, source_key, target_key, spec)
        VALUES (instance, item.entity, item.source_key, item.target_key, item.spec);
    END LOOP;
    -- Only an explicit catalog selection opens the migrated statement for practice.
    IF EXISTS (SELECT 1 FROM activation_input i
        JOIN public.codenexus_v2_problem_authors a ON a.problem_id = i.row->'target_key'->>0
        WHERE i.row->>'entity' = 'problems') THEN
        RAISE EXCEPTION 'UOJ_ACTIVATION_CONFLICT';
    END IF;
    INSERT INTO public.codenexus_v2_public_catalog
        (problem_id, revision, title, statement, difficulty, tags, samples)
    SELECT i.row->'target_key'->>0, i.row->'target_key'->>1, p.record->'raw'->>'title',
           CASE WHEN jsonb_typeof(c.record->'raw'->'statement_md') = 'string'
                AND btrim(c.record->'raw'->>'statement_md') <> '' THEN c.record->'raw'->>'statement_md'
                ELSE c.record->'raw'->>'statement' END,
           'unrated', '{}', '[]'
    FROM activation_input i
    JOIN codenexus_uoj_history.archive p ON p.source_instance = instance
        AND p.entity = 'problems' AND p.source_key = i.row->'source_key'
    JOIN codenexus_uoj_history.archive c ON c.source_instance = instance
        AND c.entity = 'problems_contents' AND c.source_key = p.source_key
    WHERE i.row->'catalog' = 'true'::jsonb
    ON CONFLICT (problem_id) DO UPDATE SET revision=excluded.revision, title=excluded.title,
        statement=excluded.statement, difficulty=excluded.difficulty, tags=excluded.tags, samples=excluded.samples
    WHERE public.codenexus_v2_public_catalog.revision <> excluded.revision;

    INSERT INTO public.codenexus_v2_problem_statements
        (problem_id, revision, title, statement, difficulty, tags, samples)
    SELECT c.problem_id, c.revision, c.title, c.statement, c.difficulty, c.tags, c.samples
    FROM activation_input i JOIN public.codenexus_v2_public_catalog c
        ON c.problem_id=i.row->'target_key'->>0 AND c.revision=i.row->'target_key'->>1
    WHERE i.row->'catalog'='true'::jsonb ON CONFLICT DO NOTHING;

    -- Historical receipts have a separate origin. Never import source or raw judge output online.
    INSERT INTO public.codenexus_v2_legacy_receipts
        (instance, source_id, owner, problem_id, submitted_at, language, status, source_score)
    SELECT instance, (a.source_key->>0)::bigint, u.target_key->>0, p.target_key->>0,
           a.record->'raw'->>'submit_time', a.record->'raw'->>'language', a.record->'raw'->>'status',
           (a.record->'raw'->>'score')::integer
    FROM codenexus_uoj_history.archive a
    JOIN codenexus_uoj_history.activation u ON u.source_instance=a.source_instance AND u.entity='user_info'
        AND u.source_key=jsonb_build_array(a.record->'raw'->'submitter')
    JOIN codenexus_uoj_history.activation p ON p.source_instance=a.source_instance AND p.entity='problems'
        AND p.source_key=jsonb_build_array(a.record->'raw'->'problem_id')
    JOIN codenexus_uoj_history.archive orig ON orig.source_instance=p.source_instance
        AND orig.entity=p.entity AND orig.source_key=p.source_key AND orig.record->'raw'->'is_hidden'='0'::jsonb
    WHERE a.source_instance=instance AND a.entity='submissions'
        AND a.record->'raw'->'is_hidden'='0'::jsonb AND a.record->'raw'->'contest_id'='null'::jsonb
        AND NOT EXISTS (SELECT 1 FROM codenexus_uoj_history.archive cs WHERE cs.source_instance=a.source_instance
            AND cs.entity='contests_submissions' AND cs.record->'raw'->'submission_id'=a.source_key->0)
    ON CONFLICT DO NOTHING;
    -- Explicit human-reviewed evidence for both practice origin and accepted verdict.
    UPDATE public.codenexus_v2_legacy_receipts h SET confirmed_public_ac=true
    WHERE h.instance=activation.instance
        AND h.source_id=ANY(checked_ids) AND h.status='Judged' AND h.source_score=100;
    GET DIAGNOSTICS checked_count = ROW_COUNT;
    IF checked_count <> cardinality(checked_ids) THEN
        RAISE EXCEPTION 'UOJ_ACTIVATION_INVALID';
    END IF;
END
$activate$;
COMMIT;
"""
    command("UOJ_PSQL_COMMAND", ["psql"], ["-X", "-qAt", "-v", "ON_ERROR_STOP=1"],
            sql, "UOJ activation (check source mappings, hidden authorization, target ownership, online schema and permissions)")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mapping", type=Path)
    args = parser.parse_args()
    try:
        instance, rows, confirmed = load_mapping(args.mapping)
        activate(instance, rows, confirmed)
    except (OSError, ValueError, TypeError) as error:
        print(f"UOJ activation failed: {error}", file=sys.stderr)
        return 1
    print(json.dumps({"instance": instance, "accounts": sum(row["entity"] == "user_info" for row in rows),
                      "problems": sum(row["entity"] == "problems" for row in rows)}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
