#!/usr/bin/env python3
"""Run the backend functional contract against disposable local databases and judge images."""

import argparse
from contextlib import contextmanager, ExitStack
import json
import os
import subprocess
import sys
import time
import uuid

from bench_status_http import ROOT, docker
from practice_fixture import database

# HTTP tests run in verify_personal_http, which starts its own server. Performance tests
# measure a different contract and have dedicated commands in docs/performance.md.
# Every ignored integration target is included unless another runner owns it.
EXTERNAL = {"public_catalog", "practice_http", "mixed_runtime", "poll_capacity", "write_capacity"}
PG_TESTS = sorted(p.stem for p in (ROOT / 'tests').glob('*.rs')
                  if p.stem not in EXTERNAL and '#[ignore' in p.read_text())


def run(cmd, env):
    subprocess.run(cmd, check=True, env=env, cwd=ROOT)


@contextmanager
def uoj_source():
    name = 'cn-uoj-' + uuid.uuid4().hex[:12]
    image = os.environ.get('CODENEXUS_MARIADB_IMAGE', 'public.ecr.aws/docker/library/mariadb:10.11')
    with ExitStack() as cleanup:
        docker('run', '--detach', '--rm', '--pull=never', '--network=none', '--name', name,
               '-e', 'MARIADB_ALLOW_EMPTY_ROOT_PASSWORD=yes', image)
        cleanup.callback(docker, 'rm', '-f', name)
        cmd = ['docker', 'exec', '-i', name, 'mariadb', '-uroot']
        deadline = time.monotonic() + 60
        while time.monotonic() < deadline:
            if subprocess.run(cmd + ['-e', 'SELECT 1'], capture_output=True).returncode == 0:
                break
            time.sleep(.25)
        else:
            raise RuntimeError('MariaDB did not start')
        for file in ('app_uoj233.sql', 'app_uoj233.synthetic.sql'):
            sql = (ROOT / 'tests/fixtures/uoj' / file).read_bytes()
            subprocess.run(cmd, input=b'CREATE DATABASE IF NOT EXISTS app_uoj233; USE app_uoj233;\n' + sql,
                           check=True)
        yield json.dumps(cmd + ['app_uoj233'])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--only', choices=PG_TESTS, help='run one database integration suite')
    args = parser.parse_args()
    env = os.environ | {'PYTHONDONTWRITEBYTECODE': '1'}
    env.setdefault('CODENEXUS_PYTHON_IMAGE', 'public.ecr.aws/docker/library/python:3.12-alpine')
    reference = env.get('CODENEXUS_JUDGE_BACKEND') == 'docker'
    if reference and 'CODENEXUS_CPP_IMAGE' not in env and args.only in (None, 'cpp_runtime', 'ide_sample_runtime', 'subtask_runtime', 'special_judge', 'interactive_judge'):
        env['CODENEXUS_CPP_IMAGE'] = docker('image', 'inspect', 'public.ecr.aws/docker/library/gcc:14',
                                              '--format', '{{index .RepoDigests 0}}')
    features = ['--features', 'docker-reference'] if reference else []
    cargo = ['cargo', 'test', '--release', '--locked', *features]
    if not args.only:
        run(['cargo', 'build', '--release', '--locked', '--bins', *features], env)
        run(cargo, env)
        run([sys.executable, 'scripts/verify_personal_http.py'], env)
        run([sys.executable, 'scripts/verify_auth_http.py'], env)
    targets = [args.only] if args.only else PG_TESTS + ['--lib']
    with database('verify', env.get('CODENEXUS_POSTGRES_IMAGE', 'postgres:16-alpine')) as (pg, url):
        for target in targets:
            selector = ['-p', 'codenexus-core', '--lib'] if target == '--lib' else ['--test', target]
            # The separate Linux node suite in docs/native-judge.md owns nsjail tests.
            selection = ['--skip', 'runtime::runner::native::'] if target == '--lib' else []
            listing = subprocess.check_output(cargo + selector + ['--', '--ignored', '--list'] + selection,
                                              cwd=ROOT, env=env, text=True)
            tests = [line.removesuffix(': test') for line in listing.splitlines() if line.endswith(': test')]
            if not tests:
                raise RuntimeError(f'{target} has no ignored tests')
            for i, test in enumerate(tests):
                with ExitStack() as fixture:
                    name = f'test_{target.strip("-")}_{i}'
                    docker('exec', pg, 'createdb', '-U', 'postgres', name)
                    test_env = env | {'CODENEXUS_TEST_DATABASE_URL': url.rsplit('/', 1)[0] + '/' + name}
                    if target == 'uoj_activation':
                        test_env['UOJ_MYSQL_COMMAND'] = fixture.enter_context(uoj_source())
                        test_env['UOJ_PSQL_COMMAND'] = json.dumps(['docker', 'exec', '-i', pg, 'psql', '-U', 'postgres', '-d', name])
                    run(cargo + selector + ['--', '--ignored', '--exact', test], test_env)
        print('Backend functional checks passed.', flush=True)


if __name__ == '__main__':
    main()
