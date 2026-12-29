#!/usr/bin/env python3
"""Exercise Web -> codenexus-ai -> a loopback model with disposable PostgreSQL."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
import secrets
import subprocess
from threading import Event, Thread
import time
from unittest.mock import patch

from bench_status_http import ROOT, loopback_binds, stop_process
from practice_fixture import practice_fixture
from verify_phase_e import ALICE, TEACHER, setup_accounts
from verify_web import http_requests, web_fixture

BIN = ROOT / 'target/release/codenexus-ai'
DRAFT = '/v2/teacher/ai/problem-draft'
HINT = '/v2/ai/hint'
VARIANTS = '/v2/teacher/problems/P1001/variants'
ASSIGNMENT = '/v2/classes/demo/assignments/week1/'
ANALYSIS = ASSIGNMENT + 'analysis'
POLISH = ASSIGNMENT + 'review-kit'


class Model(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        assert self.path == '/model' and body['model'] == 'fixture'
        assert self.headers['Authorization'] == 'Bearer ' + self.server.key
        tokens = body['max_tokens']
        self.server.calls.append(tokens)
        if self.server.failure == 'http':
            self.send_error(503, 'fixture upstream error')
            return
        if self.server.failure == 'blocked':
            assert self.server.resume.wait(10)
        if tokens == 1500:
            data = body['messages'][1]['content']
            assert ALICE not in data and 'private-tag' not in data
            evidence = json.loads(data)['tags'][0]['evidence_id']
            result = {'insights': [{'observation': 'Counts', 'teaching_action': 'Discuss',
                                    'evidence_ids': [evidence]}]}
        elif tokens == 3200:
            case = {'input': '1', 'expected': '2', 'id': 'one'}
            result = {'title': 'Plus one', 'statement': 'Increment', 'samples': [case],
                      'hidden_cases': [case | {'id': 'two'}]}
        elif tokens == 1200:
            result = {'summary': 'Hint', 'hints': ['Read input'], 'next_step': 'Try', 'pitfalls': []}
        else:
            assert tokens == 1000
            result = {'teaching_notes': 'Discuss the examples.'}
        response = json.dumps({'choices': [{'message': {'content': json.dumps(result)}}]}).encode()
        if self.server.failure == 'malformed':
            response = b'{"choices":[]}'
        self.send_response(200)
        self.send_header('Content-Length', str(len(response)))
        self.end_headers()
        self.wfile.write(response)


@contextmanager
def service(model):
    bind = loopback_binds(1)[0]
    token = secrets.token_hex(32)
    env = os.environ | {'CODENEXUS_AI_TOKEN': token, 'CODENEXUS_AI_BIND': bind,
                        'CODENEXUS_AI_ENDPOINT': f'http://127.0.0.1:{model.server_port}/model',
                        'CODENEXUS_AI_MODEL': 'fixture', 'CODENEXUS_AI_API_KEY': model.key}
    for invalid in [{'CODENEXUS_AI_TOKEN': ''}, {'CODENEXUS_AI_TOKEN': model.key},
                    {'CODENEXUS_AI_BIND': '0.0.0.0:0'}]:
        rejected = subprocess.run([BIN], env=env | invalid, timeout=5, capture_output=True)
        assert rejected.returncode != 0
        assert all(s.encode() not in rejected.stderr for s in (token, model.key))
    process = subprocess.Popen([BIN], env=env)
    try:
        call = http_requests(bind)
        deadline = time.monotonic() + 10
        while True:
            try:
                call('GET', '/healthz')
                break
            except ConnectionRefusedError:
                if process.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError('AI failed to start')
                time.sleep(0.05)
        call('POST', '/v1/chat', 401, payload={})
        call('POST', '/v1/chat', 401, headers={'Authorization': 'Bearer wrong'}, payload={})
        auth = {'Authorization': 'Bearer ' + token}
        for body in [{'operation': 'unknown', 'payload': {}},
                     {'operation': 'hint', 'payload': {}, 'endpoint': 'override'}]:
            call('POST', '/v1/chat', 400, headers=auth, payload=body)
        call('POST', '/v1/chat', 413, headers=auth, payload={'payload': 'x' * 262144})
        assert not model.calls
        verify_capacity(call, auth, model)
        yield process, {'CODENEXUS_AI_MODE': 'remote', 'CODENEXUS_AI_URL': 'http://' + bind,
                        'CODENEXUS_AI_TOKEN': token, 'CODENEXUS_AI_DAILY_REQUEST_LIMIT': '8'}
    finally:
        stop_process(process)


def verify_capacity(call, auth, model):
    def invoke(status):
        call('POST', '/v1/chat', status, headers=auth, payload={'operation': 'hint', 'payload': {}})

    model.resume = Event()
    model.failure = 'blocked'
    with ThreadPoolExecutor(max_workers=4) as pool:
        jobs = [pool.submit(invoke, 200) for _ in range(4)]
        try:
            deadline = time.monotonic() + 5
            while len(model.calls) < 4 and time.monotonic() < deadline:
                time.sleep(0.02)
            assert len(model.calls) == 4
            invoke(503)
            call('GET', '/healthz')
        finally:
            model.resume.set()
        for job in jobs:
            job.result()
    model.failure = 'malformed'
    invoke(422)
    assert model.calls == [1200] * 5
    model.calls.clear()
    model.failure = None


def verify(model, process, settings, url, upstream, sql):
    with web_fixture(url, upstream, settings) as (address, origin):
        request = http_requests(address)
        cookies = setup_accounts(request, origin, sql)
        sql(fr"""
            INSERT INTO codenexus_v2_problem_versions (problem_id, revision, cases)
            VALUES ('P1001', 'v1', '[{{"input":"1","expected":"2"}}]');
            INSERT INTO codenexus_v2_public_catalog
              (problem_id, revision, title, statement, difficulty, tags, samples)
            VALUES ('P1001','v1','Plus one','Increment','basic',ARRAY['mathematics','private-tag'],'[]');
            INSERT INTO codenexus_v2_assignments
              (class_id, assignment_id, problem_id, revision, deadline, students, teachers)
            VALUES ('demo','week1','P1001','v1',2000000000,ARRAY['{ALICE}'],ARRAY['{TEACHER}']);
        """)

        def post(path, payload=None, actor=TEACHER, status=200):
            _, body = request('POST', path, status, payload=payload, cookie=cookies[actor],
                              headers={'Origin': origin})
            assert model.key.encode() not in body and settings['CODENEXUS_AI_TOKEN'].encode() not in body
            return json.loads(body) if status == 200 else None

        topic = {'topic': 'addition'}
        problem = {'problem_id': 'P1001'}
        variants = {'generate_ai_draft': True, 'save_as_draft': False}
        post(DRAFT, topic, ALICE, 403)
        post(HINT, problem | {'context': 'contest'}, ALICE, 403)
        assert not model.calls
        assert post(DRAFT, topic)['status'] == 'ok'
        assert post(HINT, problem, ALICE)['status'] == 'ok'
        report = post(ANALYSIS)
        assert report['model']['status'] == 'available'
        assert post(POLISH, {'use_ai': True})['ai_enhanced']
        assert len(post(VARIANTS, variants | {'count': 2})['generated_drafts']) == 2
        assert model.calls == [3200, 1200, 1500, 1000, 3200, 3200]
        model.failure = 'http'
        assert post(HINT, problem, ALICE)['error'] == 'upstream_http_error'
        stop_process(process)
        if os.name == 'posix':
            assert process.returncode == 0, 'AI service failed to drain on SIGTERM'
        failed = post(ANALYSIS)
        assert failed['aggregate'] == report['aggregate'] and failed['model']['status'] == 'failed'
        kit = post(POLISH, {'use_ai': True})
        assert not kit['ai_enhanced'] and kit['markdown']
        assert post(VARIANTS, variants)['ai_status'] == 'failed'
        post(DRAFT, topic, status=429)
        assert post(HINT, problem, ALICE)['status'] == 'failed'
        for actor, count in [(TEACHER, 8), (ALICE, 3)]:
            assert sql(f"SELECT sum(request_count) FROM codenexus_v2_ai_quota WHERE account_id='{actor}'") == str(count)
    with web_fixture(url, upstream, settings) as (address, origin):
        request = http_requests(address)
        post(DRAFT, topic, status=429)
    model.failure = None
    local = {'CODENEXUS_AI_MODE': 'local', 'CODENEXUS_AI_MODEL': 'fixture',
             'CODENEXUS_AI_ENDPOINT': f'http://127.0.0.1:{model.server_port}/model',
             'CODENEXUS_AI_API_KEY': model.key}
    for config, expected in [(local, 'ok'), (local | {'CODENEXUS_AI_MODE': 'disabled'}, 'disabled'),
                             (settings | {'CODENEXUS_AI_URL': 'http://192.0.2.1:8085'}, 'failed')]:
        with web_fixture(url, upstream, config) as (address, origin):
            request = http_requests(address)
            assert post(HINT, problem, ALICE)['status'] == expected
    assert model.calls[6:] == [1200, 1200]


def main():
    with patch.dict(os.environ), ThreadingHTTPServer(('127.0.0.1', 0), Model) as model:
        for name in list(os.environ):
            if name.startswith(('CODENEXUS_AI_', 'CODENEXUS_WEB_ANALYSIS_')):
                del os.environ[name]
        model.key = secrets.token_hex(32)
        model.calls = []
        model.failure = None
        Thread(target=model.serve_forever, daemon=True).start()
        try:
            with service(model) as (process, settings), practice_fixture() as (_, url, upstream, sql):
                verify(model, process, settings, url, upstream, sql)
        finally:
            model.shutdown()
    print('AI service verified: five Web flows, permissions, quotas, failures, local and disabled modes.')


if __name__ == '__main__':
    main()
