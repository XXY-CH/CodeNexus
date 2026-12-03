#!/usr/bin/env python3
"""Provision explicitly mapped V2 accounts and practice revisions from a UOJ archive."""

import argparse
import json
from pathlib import Path
import re
import sys

from uoj_import import command, copy_field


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
        content = stream.read(65537)
    if len(content) > 65536 or b"\x00" in content:
        raise ValueError("test input and expected output must fit in 64 KiB without NUL bytes")
    return content.decode("utf-8")


def load_mapping(path):
    path = path.resolve()
    config = json.loads(path.read_text(encoding="utf-8"))
    fields(config, ("instance", "accounts", "problems"))
    identifier(config["instance"])
    for name in ("accounts", "problems"):
        if not isinstance(config[name], list):
            raise ValueError("accounts and problems must be arrays")
    if not config["accounts"] and not config["problems"]:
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
        fields(item, ("source", "id", "revision", "publish", "cases"), ("allow_hidden",))
        if type(item["source"]) is not int or not 1 <= item["source"] <= 4294967295:
            raise ValueError("source problem must be a positive UOJ problem ID")
        if item["publish"] is not True or type(item.get("allow_hidden", False)) is not bool:
            raise ValueError("publish must be true and allow_hidden must be a boolean")
        if not isinstance(item["cases"], list) or not 1 <= len(item["cases"]) <= 16:
            raise ValueError("publish requires 1–16 test cases")
        cases = []
        for case in item["cases"]:
            fields(case, ("input", "expected"))
            cases.append({key: case_text(path.parent, case[key]) for key in ("input", "expected")})
        rows.append({"entity": "problems", "source_key": [item["source"]],
                     "target_key": [identifier(item["id"]), identifier(item["revision"])],
                     "spec": {"allow_hidden": item.get("allow_hidden", False), "cases": cases}})
    return config["instance"], rows


def activate(instance, rows):
    data = "\n".join(copy_field(json.dumps(row, ensure_ascii=False)) for row in rows)
    sql = r"""
BEGIN;
SELECT pg_advisory_xact_lock(2096291037);
LOCK TABLE public.codenexus_v2_accounts, public.codenexus_v2_problem_versions IN SHARE ROW EXCLUSIVE MODE;
CREATE TEMP TABLE activation_input (row jsonb NOT NULL) ON COMMIT DROP;
COPY activation_input FROM STDIN;
""" + data + r"""
\.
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
DECLARE
    instance constant text := '""" + instance + r"""';
    item record;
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
        instance, rows = load_mapping(args.mapping)
        activate(instance, rows)
    except (OSError, ValueError, TypeError) as error:
        print(f"UOJ activation failed: {error}", file=sys.stderr)
        return 1
    print(json.dumps({"instance": instance, "accounts": sum(row["entity"] == "user_info" for row in rows),
                      "problems": sum(row["entity"] == "problems" for row in rows)}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
