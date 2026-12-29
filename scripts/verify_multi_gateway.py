#!/usr/bin/env python3
"""Run after cargo build --release --locked --bins with local Postgres and Python images."""

from concurrent.futures import ThreadPoolExecutor
from contextlib import closing, contextmanager
from http.client import HTTPConnection
import json
import time

from practice_fixture import practice_fixture
from verify_phase_d import ALICE, BOB, ORGANIZER, PLUS1_OK, setup_accounts
from verify_web import COOKIE, http_requests, run_worker, web_fixture


CONTEST = '/v2/contests/dual-oi'


def status_event(response):
    event = response.readline()
    assert event == b'event: status\n', event
    data = response.readline()
    assert data.startswith(b'data: ') and response.readline() == b'\n', data
    return json.loads(data[6:])


def terminal(response, expected):
    status = status_event(response)
    if status['state'] == 'running':
        assert status['result'] is None and status['score_basis_points'] is None, status
        status = status_event(response)
    assert status == expected, status
    tail = response.read()
    assert tail == b'event: done\ndata: {}\n\n', tail


def verify(url, sql, first, second):
    cookies = setup_accounts(http_requests(first[0]), first[1], sql)
    sql(r"""
        INSERT INTO codenexus_v2_problem_versions (problem_id, revision, cases)
        VALUES ('P-D1', 'v1', '[{"input":"5\n","expected":"6\n"}]');
        INSERT INTO codenexus_v2_problem_authors (problem_id, teacher_id)
        VALUES ('P-D1', 'pd-organizer');
        INSERT INTO codenexus_v2_problem_statements
          (problem_id, revision, title, statement, difficulty, tags, samples, public_at)
        VALUES ('P-D1','v1','Plus one','Print x+1','basic',ARRAY['math'],'[]',now());
    """)

    def api(gateway, path, method='GET', code=200, actor=ALICE, payload=None, **headers):
        address, origin = gateway
        _, body = http_requests(address)(method, path, code, cookie=cookies[actor],
                                         payload=payload, headers={'Origin': origin, **headers})
        return json.loads(body) if body else None

    now = int(time.time())
    for cid, auto in [('dual-oi', True), ('manual-oi', False)]:
        api(first, '/v2/contests', 'POST', actor=ORGANIZER, payload={
            'contest_id': cid, 'title': cid, 'format': 'OI', 'auto_unfreeze': auto,
            'starts_at': now - 30, 'ends_at': now + 3600, 'spectator_scoreboard': True,
            'problems': [{'problem_id': 'P-D1', 'revision': 'v1'}],
        })
    api(first, CONTEST + '/register', 'POST', 204)
    sid = api(first, CONTEST + '/problems/P-D1/submissions', 'POST', 202,
              payload={'revision': 'v1', 'language': 'python3', 'source': PLUS1_OK},
              **{'Idempotency-Key': 'dual-submit'})['submission_id']
    submission = f'/v2/submissions/{sid}'
    stream = submission + '/stream'
    api(second, stream, code=404, actor=BOB)
    queued = dict(submission_id=sid, problem_id='P-D1', revision='v1', state='queued',
                  result=None, score_basis_points=None)
    masked = dict(queued, state='submitted')

    @contextmanager
    def subscribe(gateway):
        with closing(HTTPConnection(gateway[0], timeout=10)) as conn:
            conn.request('GET', stream, headers={'Cookie': f'{COOKIE}={cookies[ALICE]}'})
            with conn.getresponse() as response:
                assert response.status == 200, response.status
                assert response.headers.get_content_type() == 'text/event-stream'
                yield response

    with subscribe(second) as response:
        initial = status_event(response)
        assert initial == queued, initial
        run_worker(url)
        terminal(response, masked)

    def check_views(expected, hidden):
        for gateway in (first, second):
            status = api(gateway, submission + '/status')
            assert all(status[k] == v for k, v in expected.items()), status
            with subscribe(gateway) as response:
                terminal(response, expected)
            board = api(gateway, CONTEST + '/scoreboard')
            assert board.get('hidden', False) == hidden, board
            if hidden:
                assert board['rows'] == [], board
            else:
                assert board['rows'][0]['total_basis_points'] == 10000, board

    def snapshot():
        rows = sql('SELECT contest_id, unfrozen, standings_revision FROM codenexus_v2_contests')
        fields = (line.split('|') for line in rows.splitlines())
        return {cid: (flag, int(rev)) for cid, flag, rev in fields}

    check_views(masked, True)
    before = snapshot()
    assert before['dual-oi'][0] == before['manual-oi'][0] == 'f', before
    expected = before.copy()
    expected['dual-oi'] = ('t', before['dual-oi'][1] + 1)
    # End both rounds after the worker commits, keeping this independent of worker speed.
    sql('UPDATE codenexus_v2_contests SET ends_at = floor(extract(epoch FROM now())) + 1')
    deadline = time.monotonic() + 22
    while time.monotonic() < deadline:
        after = snapshot()
        if after['dual-oi'][0] == 't':
            break
        time.sleep(0.5)
    assert after == expected, (before, after)
    check_views(dict(queued, state='finished', result='accepted', score_basis_points=10000), False)
    print('Cross-gateway SSE, OI masking, ticker reveal and scoreboard passed', flush=True)

    def unfreeze(gateway, contest):
        api(gateway, contest + '/unfreeze', 'POST', 204, ORGANIZER)

    with ThreadPoolExecutor(max_workers=2) as pool:
        for contest in (CONTEST, '/v2/contests/manual-oi'):
            list(pool.map(unfreeze, (first, second), (contest, contest)))
    expected['manual-oi'] = ('t', before['manual-oi'][1] + 1)
    actual = snapshot()
    assert actual == expected, (expected, actual)
    print('Concurrent unfreeze retries preserved standings_revision')


if __name__ == '__main__':
    with practice_fixture() as (_, database_url, upstream, execute):
        with web_fixture(database_url, upstream) as a, web_fixture(database_url, upstream) as b:
            verify(database_url, execute, a, b)
