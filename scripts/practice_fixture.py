"""Disposable PostgreSQL and HTTP service used by practice acceptance tests."""

from contextlib import contextmanager, ExitStack
import os
import subprocess
import uuid

from bench_status_http import (
    ROOT,
    docker,
    loopback_binds,
    stop_process,
    wait_database,
    wait_server,
)


@contextmanager
def database(prefix, image):
    name = f"cn-{prefix}-{uuid.uuid4().hex[:12]}"
    password = uuid.uuid4().hex
    with ExitStack() as cleanup:
        docker(
            "run",
            "--rm",
            "--detach",
            "--pull=never",
            "--name",
            name,
            "-p",
            "127.0.0.1::5432",
            "-e",
            "POSTGRES_PASSWORD",
            "-e",
            "POSTGRES_DB=bench",
            image,
            env=os.environ | {"POSTGRES_PASSWORD": password},
        )
        cleanup.callback(docker, "rm", "-f", name)
        wait_database(name)
        port = docker("port", name, "5432/tcp").rsplit(":", 1)[-1]
        yield name, f"postgres://postgres:{password}@127.0.0.1:{port}/bench"


@contextmanager
def practice_fixture(binary=None):
    with database(
        "practice", os.environ.get("CODENEXUS_POSTGRES_IMAGE", "postgres:16-alpine")
    ) as (name, url):

        def sql(statement):
            return docker(
                "exec",
                "-i",
                name,
                "psql",
                "-XAt",
                "-v",
                "ON_ERROR_STOP=1",
                "-U",
                "postgres",
                "-d",
                "bench",
                input=statement,
            )

        subprocess.run([ROOT / "target/release/codenexus-init"], check=True,
                       env=os.environ | {"CODENEXUS_DATABASE_URL": url})
        address = loopback_binds()[0]
        env = os.environ | {
            "CODENEXUS_DATABASE_URL": url,
            "CODENEXUS_STATUS_BIND": address,
        }
        subprocess.run([ROOT / "target/release/codenexus-init"], env=env, check=True)
        server = subprocess.Popen([binary or ROOT / "target/release/codenexus-status"], env=env)
        try:
            wait_server(server, [address])
            yield name, url, address, sql
        finally:
            stop_process(server)
