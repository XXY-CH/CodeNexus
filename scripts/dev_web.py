#!/usr/bin/env python3
"""Serve a disposable same-origin frontend, API and Python judge for integration work."""

import argparse
from contextlib import ExitStack
import os
import secrets
import signal
import subprocess
import threading

from bench_status_http import ROOT, loopback_binds, stop_process, wait_server
from practice_fixture import practice_fixture


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=8080)
    args = parser.parse_args()
    if not 1 <= args.port <= 65535:
        parser.error("--port must be 1..65535")
    bind = f"127.0.0.1:{args.port}"
    origin = "http://" + bind
    stopped = threading.Event()
    for sig in (signal.SIGINT, signal.SIGTERM):
        signal.signal(sig, lambda *_: stopped.set())

    with ExitStack() as cleanup:
        gateway_auth = {"CODENEXUS_INTERNAL_AUTH_TOKEN": secrets.token_urlsafe(32)}
        _, url, upstream, sql = cleanup.enter_context(practice_fixture(status_env=gateway_auth))
        sql("""
            BEGIN;
            INSERT INTO codenexus_v2_problem_versions(problem_id,revision,cases)
              VALUES ('plus-one','v1','[{"input":"1","expected":"2"},{"input":"8","expected":"9"}]');
            INSERT INTO codenexus_v2_public_catalog(problem_id,revision,title,statement,difficulty,tags,samples)
              VALUES ('plus-one','v1','Plus one','Read an integer and print its successor.',
                      'introductory',ARRAY['math'],'[{"id":"sample-1","input":"1","expected":"2"}]');
            COMMIT;
        """)
        env = os.environ | {"CODENEXUS_WEB_BIND": bind, "CODENEXUS_WEB_UPSTREAM": upstream,
                            "CODENEXUS_WEB_ORIGIN": origin, "CODENEXUS_DATABASE_URL": url,
                            "CODENEXUS_WEB_STATIC_DIR": str(ROOT / "prototype")}
        env.setdefault("CODENEXUS_PYTHON_IMAGE", "public.ecr.aws/docker/library/python:3.12-alpine")
        sample_addr = next(addr for addr in loopback_binds() if addr not in (bind, upstream))
        sample_env = {
            "CODENEXUS_SAMPLES_ADDR": sample_addr,
            "CODENEXUS_WEB_SAMPLES_UPSTREAM": sample_addr,
            "CODENEXUS_SAMPLES_TOKEN": secrets.token_urlsafe(32),
        }
        children = []
        for binary in ("codenexus-worker", "codenexus-samples", "codenexus-web"):
            child_env = env if binary == "codenexus-worker" else env | sample_env
            if binary == "codenexus-web":
                child_env = child_env | gateway_auth
            child = subprocess.Popen([ROOT / "target/release" / binary], cwd=ROOT, env=child_env)
            cleanup.callback(stop_process, child)
            children.append(child)
        wait_server(children[-1], [bind])
        print(f"{origin}  |  plus-one / v1  |  Ctrl+C stops the stack and removes its data.", flush=True)
        while not stopped.wait(1):
            if any(child.poll() is not None for child in children):
                raise RuntimeError("The web server or judge stopped unexpectedly")


if __name__ == "__main__":
    main()
