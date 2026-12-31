#!/usr/bin/env python3
"""Prepare a new local Compose deployment on the active Docker daemon."""

import argparse
import os
from pathlib import Path
import re
import secrets
import subprocess
import tempfile


def check_host():
    def docker(*args):
        return subprocess.check_output(["docker", *args], text=True, timeout=15).strip()

    def version(value):
        match = re.match(r"v?(\d+)\.(\d+)", value)
        if not match:
            raise ValueError("cannot determine Docker version")
        return tuple(map(int, match.groups()))

    if version(docker("compose", "version", "--short")) < (2, 15):
        raise ValueError("cgroup: private requires Docker Compose 2.15 or newer")
    platform, api = docker("version", "--format", "{{.Server.Os}} {{.Server.APIVersion}}").split()
    if platform != "linux" or version(api) < (1, 41):
        raise ValueError("private cgroup namespaces require Linux Docker Engine 20.10+ (API 1.41+)")
    if docker("info", "--format", "{{.CgroupVersion}}") != "2":
        raise ValueError("the judge requires cgroups v2 on the Docker host")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--env-file", type=Path, default=Path(__file__).resolve().parents[1] / ".env")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true", help="check the active Docker host without writing credentials")
    mode.add_argument("--cluster", action="store_true", help="prepare a new four-database Redis Streams stack")
    mode.add_argument(
        "--upgrade-existing",
        action="store_true",
        help="add service database credentials to an existing private Compose env file",
    )
    parser.add_argument("--with-redis", action="store_true", help="enable the Redis cache for a single database")
    args = parser.parse_args()
    if args.with_redis and (args.check or args.cluster):
        parser.error("use --with-redis for single-database setups")
    if args.check:
        try:
            check_host()
        except (ValueError, OSError, subprocess.SubprocessError) as error:
            parser.error(f"{error}. Use a dedicated Linux host or VM. See docs/native-judge.md.")
        print("Docker Engine, Compose and cgroups v2 checks passed. Use a dedicated Linux host or VM.")
        return
    path = args.env_file
    if path.exists() and not args.upgrade_existing:
        parser.error(f"{path} already exists. Use --upgrade-existing to add missing credentials.")
    if args.upgrade_existing and not path.exists():
        parser.error(f"{path} does not exist. Run without --upgrade-existing to prepare it.")
    content = path.read_text() if args.upgrade_existing else ""
    existing = {
        line.split("=", 1)[0].strip()
        for line in content.splitlines()
        if "=" in line and not line.lstrip().startswith("#")
    }
    values = {}

    def credential(name):
        key = f"CODENEXUS_{name}"
        if key in existing:
            return
        value = os.getenv(key, secrets.token_hex(32))
        if not re.fullmatch(r"[A-Za-z0-9._~-]+", value):
            parser.error(f"Use URL-safe characters for {key} in this local setup")
        if name.endswith("_TOKEN") and not 32 <= len(value) <= 256:
            parser.error(f"Use 32 to 256 characters for {key}")
        values[key] = value

    if not args.upgrade_existing:
        for name in ("DB_PASSWORD", "SESSION_PEPPER", "SAMPLES_TOKEN", "ANALYSIS_TOKEN",
                     "AI_TOKEN", "COMMUNITY_TOKEN", "LEARNING_TOKEN", "TEACHING_TOKEN"):
            credential(name)
    for role in ("CORE", "WEB", "WORKER", "STATUS", "SAMPLES", "COMMUNITY", "LEARNING", "TEACHING", "EVENTS"):
        credential(f"{role}_DB_PASSWORD")
    if args.cluster or args.with_redis:
        credential("REDIS_PASSWORD")
        if "CODENEXUS_REDIS_URL" not in existing:
            values["CODENEXUS_REDIS_URL"] = "redis://:${CODENEXUS_REDIS_PASSWORD}@redis:6379/0"
        if "COMPOSE_PROFILES" not in existing:
            values["COMPOSE_PROFILES"] = "cluster" if args.cluster else "redis"
    if args.cluster:
        values["CODENEXUS_CORE_ONLY_DB"] = "1"
        for name in ("COMMUNITY", "LEARNING", "TEACHING", "ANALYSIS"):
            values[f"CODENEXUS_{name}_MODE"] = "remote"
    additions = "".join(f"{key}={value}\n" for key, value in values.items())
    if args.upgrade_existing:
        if additions:
            separator = "" if not content or content.endswith("\n") else "\n"
            with tempfile.NamedTemporaryFile(mode="w", dir=path.parent, delete=False) as tmp:
                tmp.write(content + separator + additions)
                temporary_path = Path(tmp.name)
            temporary_path.replace(path)
        print(f"Added missing settings to {path}. Keep this file private.")
        return
    # Link only the complete, private file. Concurrent setup cannot replace it.
    with tempfile.NamedTemporaryFile(mode="w", dir=path.parent) as tmp:
        tmp.write(additions)
        tmp.flush()
        os.link(tmp.name, path)
    print(f"Created {path}. Keep this file private.")


if __name__ == "__main__":
    main()
