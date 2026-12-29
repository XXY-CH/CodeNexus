#!/usr/bin/env python3
"""Verify codenexus-events status and bounded pruning against disposable PostgreSQL."""

import os
from pathlib import Path
import re
import subprocess
import time

from practice_fixture import practice_fixture

ROOT = Path(__file__).resolve().parents[1]
EVENTS = ROOT / "target/release/codenexus-events"


def invoke(database_url, *args):
    result = subprocess.run(
        [EVENTS, *args],
        env=os.environ | {"CODENEXUS_DATABASE_URL": database_url},
        check=True,
        capture_output=True,
        text=True,
        timeout=30,
    )
    return result.stdout.strip()


def verify(database_url, sql):
    sql("""
        INSERT INTO public.codenexus_v2_outbox
            (event_type, submission_id, attempt, payload, created_at, published_at)
        VALUES
            ('submission.judged.v1', 'old-one', 1, '{}', now() - interval '90 days', now() - interval '40 days'),
            ('submission.judgment_revoked.v1', 'old-two', 1, '{}', now() - interval '80 days', now() - interval '35 days'),
            ('submission.judged.v1', 'recent', 1, '{}', now() - interval '3 days', now() - interval '2 days'),
            ('submission.judged.v1', 'pending', 1, '{}', now() - interval '91 days', NULL),
            ('unrelated.event.v1', 'unrelated', 1, '{}', now() - interval '120 days', now() - interval '100 days');
    """)

    status = invoke(database_url, "--status")
    match = re.fullmatch(
        r"pending=(\d+) oldest_pending_age_seconds=(\d+|none) "
        r"latest_published_at_unix_seconds=(\d+|none)",
        status,
    )
    assert match, status
    pending, oldest, latest = match.groups()
    assert pending == "1" and oldest.isdigit() and int(oldest) >= 91 * 24 * 60 * 60, status
    assert latest.isdigit(), status
    assert abs(int(latest) - (int(time.time()) - 2 * 24 * 60 * 60)) <= 10, status
    print("[PASS] events --status reports pending age and latest supported publication", flush=True)

    first = invoke(database_url, "--prune", "--retention-days", "30", "--batch-size", "1")
    second = invoke(database_url, "--prune", "--retention-days", "30", "--batch-size", "1")
    assert first == "pruned=1 retention_days=30 batch_limit=1", first
    assert second == first, second
    remaining = sql("""
        SELECT event_type || '|' || submission_id
        FROM public.codenexus_v2_outbox ORDER BY submission_id;
    """).splitlines()
    assert remaining == [
        "submission.judged.v1|pending",
        "submission.judged.v1|recent",
        "unrelated.event.v1|unrelated",
    ], remaining
    print("[PASS] events --prune honors batch limit and keeps pending, recent and unrelated events", flush=True)


def main():
    with practice_fixture() as (_, database_url, _address, sql):
        verify(database_url, sql)
    print("Events status/prune integration verified.", flush=True)


if __name__ == "__main__":
    main()
