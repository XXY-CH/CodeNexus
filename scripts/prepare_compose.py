#!/usr/bin/env python3
"""Prepare a new local Compose deployment on the active Docker daemon."""

import argparse
import os
from pathlib import Path
import re
import secrets
import subprocess
import tempfile


IMAGES = {
    "PYTHON": "python:3.12-alpine",
    "CPP": "gcc:14",
    "JAVA": "eclipse-temurin:21-jdk-alpine",
    "GO": "golang:alpine",
    "RUST": "rust:alpine",
    "NODE": "node:22-alpine",
    "PYPY": "pypy:3.10-slim",
}


def image_candidates(ref):
    short = ref.removeprefix("public.ecr.aws/docker/library/").removeprefix("mirror.gcr.io/library/")
    if "/" not in short:
        ordered = [
            f"mirror.gcr.io/library/{short}",
            short,
            f"public.ecr.aws/docker/library/{short}",
        ]
        if ref not in ordered:
            ordered.insert(0, ref)
        return ordered
    return [ref]


def image_id(ref):
    candidates = image_candidates(ref)
    for candidate in candidates:
        inspect = ["docker", "image", "inspect", "--format", "{{.Id}}", "--", candidate]
        result = subprocess.run(inspect, text=True, capture_output=True)
        if result.returncode == 0:
            digest = result.stdout.strip()
            if not re.fullmatch(r"sha256:[0-9a-f]{64}", digest):
                raise SystemExit("Docker returned an invalid image ID")
            return digest
    last_error = 1
    for candidate in candidates:
        pull = subprocess.run(["docker", "pull", "--", candidate], text=True)
        if pull.returncode == 0:
            inspect = ["docker", "image", "inspect", "--format", "{{.Id}}", "--", candidate]
            result = subprocess.run(inspect, text=True, stdout=subprocess.PIPE, check=True)
            digest = result.stdout.strip()
            if not re.fullmatch(r"sha256:[0-9a-f]{64}", digest):
                raise SystemExit("Docker returned an invalid image ID")
            return digest
        last_error = pull.returncode
    raise SystemExit(f"Failed to pull {ref} from any registry mirror (exit {last_error})")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--env-file", type=Path, default=Path(__file__).resolve().parents[1] / ".env")
    parser.add_argument(
        "--upgrade-existing",
        action="store_true",
        help="add service database credentials to an existing private Compose env file",
    )
    args = parser.parse_args()
    path = args.env_file
    if path.exists():
        if not args.upgrade_existing:
            parser.error(f"{path} already exists. Use --upgrade-existing to add service database credentials.")
        content = path.read_text()
        existing = {
            line.split("=", 1)[0]
            for line in content.splitlines()
            if "=" in line and not line.lstrip().startswith("#")
        }
        additions = []
        for name in (
            "DB_ADMIN", "CORE", "WEB", "WORKER", "STATUS", "SAMPLES",
            "COMMUNITY", "LEARNING", "TEACHING", "EVENTS",
        ):
            key = ("CODENEXUS_DB_ADMIN_PASSWORD" if name == "DB_ADMIN"
                   else f"CODENEXUS_{name}_DB_PASSWORD")
            if key in existing:
                continue
            value = os.getenv(key, secrets.token_urlsafe(32))
            if not re.fullmatch(r"[A-Za-z0-9._~-]+", value):
                parser.error(f"Use URL-safe characters for {key}")
            additions.append(f"{key}={value}")
        if "CODENEXUS_REDIS_PASSWORD" not in existing:
            value = os.getenv("CODENEXUS_REDIS_PASSWORD", secrets.token_urlsafe(32))
            if not re.fullmatch(r"[A-Za-z0-9._~-]+", value):
                parser.error("Use URL-safe characters for CODENEXUS_REDIS_PASSWORD")
            additions.append(f"CODENEXUS_REDIS_PASSWORD={value}")
        if additions:
            separator = "" if not content or content.endswith("\n") else "\n"
            updated = content + separator + "\n".join(additions) + "\n"
            with tempfile.NamedTemporaryFile(mode="w", dir=path.parent, delete=False) as tmp:
                tmp.write(updated)
                temporary_path = Path(tmp.name)
            temporary_path.chmod(0o600)
            temporary_path.replace(path)
        print(f"Added missing service database credentials to {path}. Keep this file private.")
        return
    if args.upgrade_existing:
        parser.error(f"{path} does not exist. Run without --upgrade-existing to prepare it.")
    values = {}
    for name in (
        "DB_PASSWORD", "SESSION_PEPPER", "SAMPLES_TOKEN", "ANALYSIS_TOKEN",
        "AI_TOKEN", "COMMUNITY_TOKEN", "LEARNING_TOKEN", "TEACHING_TOKEN",
    ):
        key = f"CODENEXUS_{name}"
        value = os.getenv(key, secrets.token_hex(32))
        if not re.fullmatch(r"[A-Za-z0-9._~-]+", value):
            parser.error(f"Use URL-safe characters for {key} in this local setup")
        if name.endswith("_TOKEN") and not 32 <= len(value) <= 256:
            parser.error(f"Use 32 to 256 characters for {key}")
        values[key] = value
    for name in (
        "DB_ADMIN", "CORE", "WEB", "WORKER", "STATUS", "SAMPLES",
        "COMMUNITY", "LEARNING", "TEACHING", "EVENTS",
    ):
        key = ("CODENEXUS_DB_ADMIN_PASSWORD" if name == "DB_ADMIN"
               else f"CODENEXUS_{name}_DB_PASSWORD")
        value = os.getenv(key, secrets.token_urlsafe(32))
        if not re.fullmatch(r"[A-Za-z0-9._~-]+", value):
            parser.error(f"Use URL-safe characters for {key}")
        values[key] = value
    redis_pw = os.getenv("CODENEXUS_REDIS_PASSWORD", secrets.token_urlsafe(32))
    if not re.fullmatch(r"[A-Za-z0-9._~-]+", redis_pw):
        parser.error("Use URL-safe characters for CODENEXUS_REDIS_PASSWORD")
    values["CODENEXUS_REDIS_PASSWORD"] = redis_pw
    for name, default in IMAGES.items():
        key = f"CODENEXUS_{name}_IMAGE"
        values[key] = image_id(os.getenv(key, default))
        print(f"Pinned {name} on the active daemon.")
    # Link only the complete, private file. Concurrent setup cannot replace it.
    with tempfile.NamedTemporaryFile(mode="w", dir=path.parent) as tmp:
        for key, value in values.items():
            tmp.write(f"{key}={value}\n")
        tmp.flush()
        os.link(tmp.name, path)
    print(f"Created {path}. Keep this file private and use the same Docker daemon for Compose.")


if __name__ == "__main__":
    main()
