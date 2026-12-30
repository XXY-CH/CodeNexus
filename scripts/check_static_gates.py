#!/usr/bin/env python3
"""Deterministic static & smoke gates shared by local development and GitHub Actions CI.

Checks (zero external npm dependencies):
1. JS/MJS syntax (`node --check`) across `prototype/` and `mcp/codenexus-mcp/`.
2. Safari 15.4+ compatibility: forbid regex lookbehinds (`(?<=` / `(?<!`) in `prototype/*.js`
   and smoke-test `prototype/markdown.js` (math rendering, URL sanitization, deep-nesting DoS cap).
3. Python script syntax (`py_compile`) across `scripts/*.py`.
4. OpenAPI 3.1 validation (`docs/openapi.yaml`) including internal `$ref` resolution.
5. MCP stdio server JSON-RPC smoke test (`initialize`, `tools/list`, `resources/list`).
6. README local asset & document link integrity (`README.md`, `README.zh-CN.md`).
"""

from __future__ import annotations

from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import py_compile
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]


def check_js_syntax() -> None:
    files = sorted((ROOT / "prototype").glob("*.js")) + sorted(
        (ROOT / "mcp" / "codenexus-mcp").glob("*.mjs")
    )
    assert files, "No JS/MJS files found"

    def _check_one(path: Path) -> tuple[Path, int, str]:
        res = subprocess.run(
            ["node", "--check", str(path)],
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
        )
        return path, res.returncode, res.stderr

    with ThreadPoolExecutor(max_workers=6) as pool:
        for path, rc, stderr in pool.map(_check_one, files):
            if rc != 0:
                raise AssertionError(f"node --check failed for {path.relative_to(ROOT)}:\n{stderr}")
    print(f"[PASS] JS/MJS syntax ({len(files)} files)")


def check_frontend_compat_and_markdown() -> None:
    # Safari 15.4–16.3 throws SyntaxError at module parse time on regex lookbehinds.
    lookbehind_re = re.compile(r"(?<!\\)\(\?<[=!]")
    for path in sorted((ROOT / "prototype").glob("*.js")):
        text = path.read_text(encoding="utf-8")
        for lineno, line in enumerate(text.splitlines(), 1):
            stripped = line.strip()
            if stripped.startswith("//") or stripped.startswith("*"):
                continue
            if lookbehind_re.search(line):
                raise AssertionError(
                    f"Safari 15.4 incompatible regex lookbehind in "
                    f"{path.relative_to(ROOT)}:{lineno}: {stripped}"
                )

    # Dark-mode selector gate: root uses [data-mode="dark"], never [data-theme="dark"].
    for path in sorted((ROOT / "prototype").glob("*.css")):
        css_text = path.read_text(encoding="utf-8")
        for lineno, line in enumerate(css_text.splitlines(), 1):
            if "[data-theme=" in line:
                raise AssertionError(
                    f"Invalid dark-mode selector [data-theme=...] (use [data-mode=...]) in "
                    f"{path.relative_to(ROOT)}:{lineno}: {line.strip()}"
                )

    # DOM Form property shadowing gate: <input name="id"> shadows HTMLFormElement.id!
    form_id_shadow_re = re.compile(r"<(?:input|select|textarea|button)\b[^>]*\bname=\"id\"", re.IGNORECASE)
    for path in sorted((ROOT / "prototype").glob("*.js")) + sorted((ROOT / "prototype").glob("*.html")):
        text = path.read_text(encoding="utf-8")
        for lineno, line in enumerate(text.splitlines(), 1):
            if form_id_shadow_re.search(line):
                raise AssertionError(
                    f"Form control name=\"id\" shadows HTMLFormElement.id in "
                    f"{path.relative_to(ROOT)}:{lineno}: {line.strip()}"
                )

    res = subprocess.run(
        ["node", str(ROOT / "scripts" / "test_frontend_units.mjs")],
        cwd=ROOT,
        capture_output=True,
        text=True,
        timeout=20,
    )
    if res.returncode != 0 or "FRONTEND_UNIT_TESTS_OK" not in res.stdout:
        raise AssertionError(f"Frontend unit tests failed:\n{res.stdout}\n{res.stderr}")

    vendor_purify = ROOT / "prototype" / "vendor" / "purify.es.mjs"
    assert vendor_purify.is_file(), "Missing vendored DOMPurify at prototype/vendor/purify.es.mjs"
    nm_purify = ROOT / "node_modules" / "dompurify" / "dist" / "purify.es.mjs"
    if nm_purify.is_file():
        assert vendor_purify.read_bytes() == nm_purify.read_bytes(), (
            "prototype/vendor/purify.es.mjs drifted from node_modules/dompurify/dist/purify.es.mjs"
        )
    md_text = (ROOT / "prototype" / "markdown.js").read_text(encoding="utf-8")
    assert "import.meta.env?.PROD" not in md_text, (
        "markdown.js must load DOMPurify in both dev and prod builds"
    )
    print("[PASS] Safari 15.4 regex gate, DOMPurify dev/prod parity & frontend unit tests")


def check_python_syntax() -> None:
    files = sorted((ROOT / "scripts").glob("*.py"))
    assert files, "No Python scripts found"
    for path in files:
        py_compile.compile(str(path), doraise=True)
    print(f"[PASS] Python scripts compile ({len(files)} files)")


def _load_yaml(path: Path) -> dict:
    try:
        import yaml  # type: ignore

        with path.open("r", encoding="utf-8") as f:
            return yaml.safe_load(f)
    except ImportError:
        pass
    ruby_cmd = [
        "ruby",
        "-ryaml",
        "-rjson",
        "-e",
        "puts JSON.generate(YAML.load_file(ARGV[0]))",
        str(path),
    ]
    res = subprocess.run(ruby_cmd, capture_output=True, text=True, timeout=20)
    if res.returncode != 0:
        raise AssertionError(f"YAML parse failed for {path.relative_to(ROOT)}:\n{res.stderr}")
    return json.loads(res.stdout)


def check_openapi() -> None:
    spec_path = ROOT / "docs" / "openapi.yaml"
    doc = _load_yaml(spec_path)
    assert isinstance(doc, dict), "OpenAPI root must be a mapping"
    assert str(doc.get("openapi", "")).startswith("3."), f"Unexpected openapi version: {doc.get('openapi')}"
    paths = doc.get("paths") or {}
    schemas = (doc.get("components") or {}).get("schemas") or {}
    assert len(paths) >= 80, f"Unexpectedly few OpenAPI paths: {len(paths)}"
    assert len(schemas) >= 60, f"Unexpectedly few OpenAPI schemas: {len(schemas)}"

    missing_refs: list[str] = []

    def walk(node: object) -> None:
        if isinstance(node, dict):
            ref = node.get("$ref")
            if isinstance(ref, str) and ref.startswith("#/components/schemas/"):
                name = ref.split("/", 3)[-1]
                if name not in schemas:
                    missing_refs.append(ref)
            for v in node.values():
                walk(v)
        elif isinstance(node, list):
            for item in node:
                walk(item)

    walk(doc)
    assert not missing_refs, f"Unresolved OpenAPI $ref(s): {sorted(set(missing_refs))}"

    # Verify every {param} path placeholder has a matching `in: path` parameter name
    comp_params = (doc.get("components") or {}).get("parameters") or {}
    path_param_re = re.compile(r"\{([^}]+)\}")
    param_mismatches: list[str] = []

    def resolve_param_names(param_list: list) -> set[str]:
        names: set[str] = set()
        for item in param_list or []:
            if not isinstance(item, dict):
                continue
            target = item
            ref = item.get("$ref")
            if isinstance(ref, str) and ref.startswith("#/components/parameters/"):
                target = comp_params.get(ref.split("/", 3)[-1], {})
            if target.get("in") == "path" and isinstance(target.get("name"), str):
                names.add(target["name"])
        return names

    for route, spec in paths.items():
        if not isinstance(spec, dict):
            continue
        expected = set(path_param_re.findall(route))
        if not expected:
            continue
        shared = resolve_param_names(spec.get("parameters") or [])
        for method, op in spec.items():
            if method.lower() not in ("get", "post", "put", "patch", "delete") or not isinstance(op, dict):
                continue
            declared = shared | resolve_param_names(op.get("parameters") or [])
            missing = expected - declared
            if missing:
                param_mismatches.append(f"{method.upper()} {route}: missing path param(s) {sorted(missing)}")
    assert not param_mismatches, f"OpenAPI path parameter mismatches: {param_mismatches[:10]}"

    # Verify key live backend routes are present in OpenAPI (hard parity gate)
    required_paths = [
        "/v2/submissions/recent",
        "/v2/submissions/{submission_id}/stream",
        "/v2/problems/{problem_id}/discussions",
        "/v2/problems/{problem_id}/discussions/{post_id}",
        "/v2/classes/{class_id}/homework/{homework_id}/report.csv",
        "/v2/classes/{class_id}/tiers",
        "/v2/classes/{class_id}/assignments/{assignment_id}/workflow",
        "/v2/classes/{class_id}/assignments/{assignment_id}/submissions/{submission_id}/annotations",
        "/v2/classes/{class_id}/assignments/{assignment_id}/learners/{learner_id}/revision-request",
        "/v2/classes/{class_id}/assignments/{assignment_id}/learners/{learner_id}/revision-review",
        "/v2/classes/{class_id}/assignments/{assignment_id}/learners/{learner_id}/extension",
        "/v2/classes/{class_id}/assignments/{assignment_id}/appeals",
        "/v2/classes/{class_id}/assignments/{assignment_id}/appeals/{appeal_id}/resolve",
        "/v2/me/wrong-book",
        "/v2/me/wrong-book/{problem_id}",
        "/v2/me/drafts",
        "/v2/me/templates",
        "/v2/me/templates/{template_id}",
        "/v2/me/mastery",
        "/v2/me/notifications",
        "/v2/me/notifications/read",
        "/v2/me/messages",
        "/v2/scoped-announcements",
        "/v2/groups",
        "/v2/groups/join",
        "/v2/users/{account_id}/follow-status",
        "/v2/me/following/{account_id}",
        "/v2/me/feed",
        "/v2/reports",
        "/v2/moderation/reports",
        "/v2/moderation/reports/{report_id}/resolve",
        "/v2/ops/site-policy",
        "/v2/ops/accounts",
        "/v2/ops/accounts/batch-import",
        "/v2/schools/{school_id}/accounts/batch-import",
        "/v2/teacher/problems/{id}/testdata.zip",
        "/v2/tracks",
        "/v2/tracks/{track_id}",
        "/v2/teacher/media",
        "/v2/media/{media_id}",
        "/v2/classes/{class_id}/homework/{homework_id}/clone",
        "/v2/classes/{class_id}/assignments/{assignment_id}/workflow/batch",
        "/v2/events/stream",
        "/v2/ops/audit-export",
        "/v2/contests/{contest_id}/clarifications",
        "/v2/contests/{contest_id}/clarifications/{clarification_id}/reply",
        "/v2/ops/status",
        "/v2/ops/accounts",
        "/v2/ops/accounts/{account_id}",
        "/v2/ops/announcements",
        "/v2/teacher/plagiarism/scan",
    ]
    missing_paths = [p for p in required_paths if p not in paths]
    assert not missing_paths, f"Missing required OpenAPI path(s): {missing_paths}"
    print(f"[PASS] OpenAPI spec valid (paths={len(paths)}, schemas={len(schemas)}, refs=OK)")


def check_mcp_server() -> None:
    server = ROOT / "mcp" / "codenexus-mcp" / "server.mjs"
    reqs = [
        {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05"}},
        {"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}},
        {"jsonrpc": "2.0", "id": 3, "method": "resources/list", "params": {}},
        None,  # Must return JSON-RPC -32600 instead of crashing
    ]
    payload = "".join(json.dumps(r) + "\n" for r in reqs) + "{malformed-json\n"
    env = os.environ | {"CODENEXUS_BASE_URL": "http://127.0.0.1:1"}
    res = subprocess.run(
        ["node", str(server)],
        input=payload,
        capture_output=True,
        text=True,
        env=env,
        timeout=15,
    )
    if res.returncode != 0:
        raise AssertionError(f"MCP server exited {res.returncode}:\n{res.stderr}")
    msgs = [json.loads(line) for line in res.stdout.splitlines() if line.strip()]
    by_id = {m.get("id"): m for m in msgs if m.get("id") is not None}
    err_codes = {m.get("error", {}).get("code") for m in msgs if "error" in m}
    assert 1 in by_id and "result" in by_id[1], f"MCP initialize failed: {msgs}"
    assert -32600 in err_codes and -32700 in err_codes, f"MCP malformed frame handling failed: {msgs}"
    tools = by_id.get(2, {}).get("result", {}).get("tools", [])
    resources = by_id.get(3, {}).get("result", {}).get("resources", [])
    assert len(tools) >= 35, f"Expected >=35 MCP tools, got {len(tools)}"
    assert all(t.get("name") and isinstance(t.get("inputSchema"), dict) for t in tools)
    assert len(resources) >= 2, f"Expected >=2 MCP resources, got {len(resources)}"
    print(f"[PASS] MCP server stdio JSON-RPC smoke & fuzz test ({len(tools)} tools, {len(resources)} resources)")


def check_readme_links() -> None:
    link_re = re.compile(r"""(?:src|href)=["']([^"']+)["']|\]\(([^)#\s]+)\)""")
    checked = 0
    missing: list[str] = []
    for name in ("README.md", "README.zh-CN.md"):
        text = (ROOT / name).read_text(encoding="utf-8")
        for m in link_re.finditer(text):
            target = (m.group(1) or m.group(2) or "").strip()
            if not target or target.startswith(("http://", "https://", "mailto:", "#")):
                continue
            checked += 1
            if not (ROOT / target).exists():
                missing.append(f"{name} -> {target}")
    assert not missing, f"Broken README local link(s): {missing}"
    print(f"[PASS] README local asset & doc links ({checked} links verified)")


def _parse_cargo_section_deps(path: Path, section: str) -> set[str]:
    in_section = False
    deps: set[str] = set()
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        if line.startswith("["):
            in_section = line == f"[{section}]"
            continue
        if in_section and "=" in line:
            deps.add(line.split("=", 1)[0].strip())
    return deps


def _parse_table_ownership() -> tuple[dict[str, str], dict[str, tuple[set[str], set[str]]]]:
    text = (ROOT / "crates" / "contracts" / "src" / "ownership.rs").read_text(encoding="utf-8")
    owned: dict[str, str] = {}
    outboxes: dict[str, tuple[set[str], set[str]]] = {}
    owned_re = re.compile(
        r'"(codenexus_v2_[a-z0-9_]+)"\s*,\s*TableKind::Owned\(TableOwner::([A-Za-z]+)\)',
        re.MULTILINE,
    )
    for m in owned_re.finditer(text):
        table, owner = m.group(1), m.group(2).lower()
        assert table not in owned and table not in outboxes, f"Duplicate ownership entry: {table}"
        owned[table] = owner

    outbox_re = re.compile(
        r'"(codenexus_v2_[a-z0-9_]+)"\s*,\s*TableKind::OutboxQueue\s*\{'
        r'\s*producers:\s*&\[([^\]]+)\]\s*,\s*consumers:\s*&\[([^\]]+)\]\s*,?\s*\}',
        re.MULTILINE | re.DOTALL,
    )
    for m in outbox_re.finditer(text):
        table = m.group(1)
        producers = {p.lower() for p in re.findall(r"TableOwner::([A-Za-z]+)", m.group(2))}
        consumers = {c.lower() for c in re.findall(r"TableOwner::([A-Za-z]+)", m.group(3))}
        assert table not in owned and table not in outboxes, f"Duplicate ownership entry: {table}"
        outboxes[table] = (producers, consumers)

    return owned, outboxes


def _strip_cfg_test(source: str) -> str:
    idx = source.find("#[cfg(test)]")
    return source if idx == -1 else source[:idx]


def check_workspace_dag_and_table_ownership() -> None:
    # 1. Enforce acyclic domain dependency DAG at the Cargo manifest level.
    core_deps = _parse_cargo_section_deps(ROOT / "Cargo.toml", "dependencies")
    forbidden_in_core = {"codenexus-community", "codenexus-learning", "codenexus-teaching", "codenexus-web"}
    leaked = sorted(core_deps & forbidden_in_core)
    assert not leaked, f"codenexus-core [dependencies] must not depend on downstream crates: {leaked}"

    siblings = ("community", "learning", "teaching")
    for crate in siblings:
        deps = _parse_cargo_section_deps(ROOT / "crates" / crate / "Cargo.toml", "dependencies")
        forbidden = {f"codenexus-{other}" for other in siblings if other != crate} | {"codenexus-web"}
        bad = sorted(deps & forbidden)
        assert not bad, f"codenexus-{crate} [dependencies] must stay decoupled from siblings/web: {bad}"

    # 2. Enforce 100% parity between CREATE TABLE statements in src/+crates/ and TABLE_OWNERSHIP.
    owned, outboxes = _parse_table_ownership()
    manifest_tables = set(owned) | set(outboxes)
    schema_tables: set[str] = set()
    create_re = re.compile(
        r"CREATE\s+TABLE\s+(?:IF\s+NOT\s+EXISTS\s+)?(?:public\.)?(codenexus_v2_[a-z0-9_]+)",
        re.IGNORECASE,
    )
    for root in (ROOT / "src", ROOT / "crates"):
        for sql_path in sorted(root.rglob("*.sql")):
            text = sql_path.read_text(encoding="utf-8")
            for m in create_re.finditer(text):
                schema_tables.add(m.group(1))
    for mig_rs in (
        ROOT / "src" / "runtime" / "store" / "migrations.rs",
        ROOT / "crates" / "community" / "src" / "migrations.rs",
        ROOT / "crates" / "learning" / "src" / "migrations.rs",
        ROOT / "crates" / "teaching" / "src" / "migrations.rs",
    ):
        for m in create_re.finditer(_strip_cfg_test(mig_rs.read_text(encoding="utf-8"))):
            schema_tables.add(m.group(1))
    missing_from_manifest = sorted(schema_tables - manifest_tables)
    stale_in_manifest = sorted(manifest_tables - schema_tables)
    assert not missing_from_manifest and not stale_in_manifest, (
        f"TABLE_OWNERSHIP mismatch vs SQL schema: missing={missing_from_manifest}, stale={stale_in_manifest}"
    )

    # 3. Enforce single-writer SQL DML rules AND zero cross-domain SQL reads across all 4 logical DBs.
    dml_re = re.compile(
        r"\b(INSERT\s+INTO|UPDATE(?:\s+ONLY)?|DELETE\s+FROM(?:\s+ONLY)?|TRUNCATE(?:\s+TABLE)?)"
        r"\s+(?:public\.)?(codenexus_v2_[a-z0-9_]+)",
        re.IGNORECASE,
    )
    ref_re = re.compile(r"\b(?:public\.)?(codenexus_v2_[a-z0-9_]+)\b")
    domain_files: list[tuple[Path, set[str]]] = []
    for path in sorted((ROOT / "src" / "runtime" / "store").rglob("*.rs")):
        rel = path.relative_to(ROOT).as_posix()
        if rel == "src/runtime/store/sample.rs":
            domain_files.append((path, {"samples"}))
        elif rel == "src/runtime/store/outbox.rs":
            domain_files.append((path, {"core", "events"}))
        elif rel == "src/runtime/store/migrations.rs":
            domain_files.append((path, {"core"}))
        else:
            domain_files.append((path, {"core"}))
    for crate in ("community", "learning", "teaching"):
        for path in sorted((ROOT / "crates" / crate / "src").rglob("*.rs")):
            # In 4-DB cluster mode, Learning's Redis Streams consumer (`crates/learning/src/sync.rs`)
            # projects `codenexus.judge.v1` events into its local `codenexus_v2_learning_judgments`.
            domains = {crate, "events"} if (crate == "learning" and path.name == "sync.rs") else {crate}
            domain_files.append((path, domains))
    for path in sorted((ROOT / "crates" / "web" / "src").rglob("*.rs")):
        domain_files.append((path, {"core"}))

    # Map each domain to its logical database boundary for strict read isolation.
    def _table_db(table: str) -> str | None:
        if table in owned:
            owner = owned[table]
            if owner in ("core", "samples"):
                return "core"
            if owner == "events":
                return "learning" if table == "codenexus_v2_learning_judgments" else "core"
            return owner
        if table in outboxes:
            return "core"
        return None

    violations: list[str] = []
    read_violations: list[str] = []
    dml_checked = 0
    for path, domains in domain_files:
        text = _strip_cfg_test(path.read_text(encoding="utf-8"))
        cleaned = "\n".join(
            line for line in text.splitlines() if not line.lstrip().startswith("//")
        )
        for m in dml_re.finditer(cleaned):
            op_raw = m.group(1).upper().split()[0]
            table = m.group(2)
            dml_checked += 1
            if table in owned:
                owner = owned[table]
                if owner not in domains:
                    violations.append(
                        f"{path.relative_to(ROOT)}: {op_raw} {table} (owned by {owner}, writer domain={sorted(domains)})"
                    )
            elif table in outboxes:
                producers, consumers = outboxes[table]
                if op_raw == "INSERT":
                    if not (domains & (producers | consumers)):
                        violations.append(
                            f"{path.relative_to(ROOT)}: INSERT {table} (allowed producers={sorted(producers)}, writer={sorted(domains)})"
                        )
                else:
                    if not (domains & consumers):
                        violations.append(
                            f"{path.relative_to(ROOT)}: {op_raw} {table} (consumers={sorted(consumers)}, writer={sorted(domains)})"
                        )
            else:
                violations.append(
                    f"{path.relative_to(ROOT)}: {op_raw} unregistered table {table}"
                )

        # Enforce ZERO cross-database SQL reads across all 4 logical DBs.
        if path.name in ("migrations.rs", "sync.rs", "outbox.rs"):
            continue
        file_dbs = {
            ("core" if d in ("core", "samples", "events") else d) for d in domains
        }
        for m in ref_re.finditer(cleaned):
            table = m.group(1)
            target_db = _table_db(table)
            if target_db is None or target_db in file_dbs:
                continue
            # Single-DB fallback guard in community mod.rs (checked via to_regclass before query).
            if (
                path.as_posix().endswith("crates/community/src/store/mod.rs")
                and table == "codenexus_v2_notification_outbox"
            ):
                continue
            read_violations.append(
                f"{path.relative_to(ROOT)}: reads/references {table} (db={target_db}, file_db={sorted(file_dbs)})"
            )

    assert not violations, "Cross-domain SQL write violation(s):\n  " + "\n  ".join(violations)
    assert not read_violations, "Cross-database SQL read violation(s):\n  " + "\n  ".join(
        sorted(set(read_violations))
    )

    # 4. Guard embedded Node.js supervisor script against accidental Rust syntax corruption.
    sup_src = (ROOT / "src" / "runtime" / "runner" / "supervisor.rs").read_text(encoding="utf-8")
    node_m = re.search(r'pub\(super\)\s+const\s+NODE_SUPERVISOR:\s*&str\s*=\s*r#"(.*?)"#;', sup_src, re.S)
    assert node_m, "NODE_SUPERVISOR constant not found in supervisor.rs"
    assert "pub(" not in node_m.group(1), "NODE_SUPERVISOR contains stray Rust visibility keyword"
    node_check = subprocess.run(
        ["node", "--check", "-"],
        input=node_m.group(1),
        capture_output=True,
        text=True,
        timeout=10,
    )
    assert node_check.returncode == 0, f"NODE_SUPERVISOR invalid JS:\n{node_check.stderr}"

    print(
        f"[PASS] Workspace DAG, single-writer & zero-cross-DB SQL gate "
        f"({len(manifest_tables)} tables, {dml_checked} DML statements across {len(domain_files)} files, 0 cross-DB reads)"
    )


def main() -> None:
    check_js_syntax()
    check_frontend_compat_and_markdown()
    check_python_syntax()
    check_openapi()
    check_mcp_server()
    check_readme_links()
    check_workspace_dag_and_table_ownership()
    print("ALL STATIC GATES PASSED")


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        print(f"STATIC GATE FAILED: {exc}", file=sys.stderr)
        sys.exit(1)
