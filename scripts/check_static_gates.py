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
    for path in files:
        res = subprocess.run(["node", "--check", str(path)], capture_output=True, text=True)
        if res.returncode != 0:
            raise AssertionError(f"node --check failed for {path.relative_to(ROOT)}:\n{res.stderr}")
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

    smoke_js = r"""
import { renderMarkdownCached, getMarkdownCacheStats, clearMarkdownCache } from './prototype/markdown.js';
clearMarkdownCache();
const math = renderMarkdownCached('Compute $a + b$ and $10^9$ safely.');
if (!math.includes('cn-math') || !math.includes('<sup>9</sup>')) {
  throw new Error('Inline math failed: ' + math);
}
const math2 = renderMarkdownCached('Compute $a + b$ and $10^9$ safely.');
if (math2 !== math || getMarkdownCacheStats().hits < 1) {
  throw new Error('Markdown LRU cache did not record hit');
}
const currency = renderMarkdownCached('Price is $100 and $200 today.');
if (currency.includes('cn-math')) {
  throw new Error('Currency misparsed as math: ' + currency);
}
const evil = renderMarkdownCached('[click](//evil.example/phish) [js](javascript:alert(1)) [ok](https://example.com)');
if (evil.includes('//evil.example') || evil.includes('javascript:')) {
  throw new Error('Unsafe link leaked: ' + evil);
}
if (!evil.includes('https://example.com') || !evil.includes('noopener noreferrer')) {
  throw new Error('Safe external link broken: ' + evil);
}
const deep = '$' + '{'.repeat(200) + 'x' + '}'.repeat(200) + '$';
const deepOut = renderMarkdownCached(deep);
if (!deepOut || !deepOut.includes('x')) {
  throw new Error('Deep math nesting failed');
}
console.log('MARKDOWN_SMOKE_OK');
"""
    res = subprocess.run(
        ["node", "--input-type=module", "-e", smoke_js],
        cwd=ROOT,
        capture_output=True,
        text=True,
        timeout=15,
    )
    if res.returncode != 0 or "MARKDOWN_SMOKE_OK" not in res.stdout:
        raise AssertionError(f"markdown.js smoke test failed:\n{res.stdout}\n{res.stderr}")
    print("[PASS] Safari 15.4 regex gate & markdown.js security/math smoke test")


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
    print(f"[PASS] OpenAPI spec valid (paths={len(paths)}, schemas={len(schemas)}, refs=OK)")


def check_mcp_server() -> None:
    server = ROOT / "mcp" / "codenexus-mcp" / "server.mjs"
    reqs = [
        {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05"}},
        {"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}},
        {"jsonrpc": "2.0", "id": 3, "method": "resources/list", "params": {}},
    ]
    payload = "".join(json.dumps(r) + "\n" for r in reqs)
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
    by_id = {m.get("id"): m for m in msgs}
    assert 1 in by_id and "result" in by_id[1], f"MCP initialize failed: {msgs}"
    tools = by_id.get(2, {}).get("result", {}).get("tools", [])
    resources = by_id.get(3, {}).get("result", {}).get("resources", [])
    assert len(tools) >= 20, f"Expected >=20 MCP tools, got {len(tools)}"
    assert all(t.get("name") and isinstance(t.get("inputSchema"), dict) for t in tools)
    assert len(resources) >= 2, f"Expected >=2 MCP resources, got {len(resources)}"
    print(f"[PASS] MCP server stdio JSON-RPC smoke test ({len(tools)} tools, {len(resources)} resources)")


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


def main() -> None:
    check_js_syntax()
    check_frontend_compat_and_markdown()
    check_python_syntax()
    check_openapi()
    check_mcp_server()
    check_readme_links()
    print("ALL STATIC GATES PASSED")


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        print(f"STATIC GATE FAILED: {exc}", file=sys.stderr)
        sys.exit(1)
