#!/usr/bin/env python3
"""Exercise a running Compose stack seeded with verify_compose's two public samples.

    python scripts/verify_ide.py --browser chromium
    python scripts/verify_ide.py --browser webkit --languages cpp20,go

Requires Playwright and the selected browser. Each run leaves a new student and results.
"""

import argparse
import os
import secrets
import sys
import traceback
from urllib.parse import quote, urlencode, urlsplit

from playwright.sync_api import expect, sync_playwright

from verify_compose import PROBLEM, SOURCES
from verify_web import REGISTER, SESSION, SUBMIT
from verify_web_phase2 import SAMPLES


EXTENSIONS = {"python3": "py", "pypy3": "py", "cpp": "cpp", "cpp20": "cpp",
              "c11": "c", "java": "java", "rust": "rs", "go": "go", "nodejs": "js"}


def response_for(page, path, method="POST", *, timeout=None, **fields):
    def matches(response):
        request = response.request
        return (request.method == method and urlsplit(response.url).path == path
                and (not fields or fields.items() <= request.post_data_json.items()))

    return page.expect_response(matches, timeout=timeout)


def register(page, origin):
    page.goto(origin + "/#view=auth")
    page.click('[data-auth-tab="register"]')
    page.fill("#auth-handle", "ide-" + secrets.token_hex(8))
    page.fill("#auth-pass", secrets.token_urlsafe(24))
    # Registration automatically signs the student in.
    with response_for(page, REGISTER) as account, response_for(page, SESSION) as session:
        page.click("#form-auth button[type=submit]")
    assert account.value.status == 201 and session.value.status == 204
    page.locator('[data-nav="problems"]:visible').first.click()
    page.locator(f'[data-open-problem="{PROBLEM}"]:visible').first.click()
    expect(page.locator("#ide-lang")).to_be_visible()


def action(page, name):
    return page.locator(f'[data-action="{name}"]')


def editor_checks(page, language, source, limit_ms):
    select = page.locator("#ide-lang")
    select.select_option(language)
    expect(select).to_have_value(language)
    expect(page.locator(".statement-meta")).to_contain_text(f"{limit_ms} ms")
    editor = page.locator("#ide-editor-mount textarea")
    focus = action(page, "toggle-ide-focus")
    for pressed in ("true", "false"):
        focus.click()
        expect(focus).to_have_attribute("aria-pressed", pressed)
    size = page.locator(".ide-font-stepper__val")
    initial = size.inner_text()
    action(page, "ide-font-inc").click()
    expect(size).not_to_have_text(initial)
    action(page, "ide-font-dec").click()
    expect(size).to_have_text(initial)

    draft = dict(scope_key="public", problem_id=PROBLEM, language=language)
    buttons = page.locator("#btn-run-sample, #btn-submit-code").element_handles()
    assert len(buttons) == 2
    with response_for(page, "/v2/me/drafts", "PUT", **draft, source=source) as saved:
        editor.fill(source)
    assert saved.value.ok
    expect(page.locator("#ide-draft-status .draft-sync-pill--synced")).to_be_visible()
    assert all(button.evaluate("button => button.isConnected") for button in buttons), \
        "Draft autosave detached the Run or Submit button"
    response = page.request.get("/v2/me/drafts?" + urlencode(draft))
    assert response.ok and [item["source"] for item in response.json()["drafts"]] == [source]

    action(page, "toggle-ide-template-save").click()
    page.fill("#ide-tpl-name", "Plus one " + language)
    page.check("#ide-tpl-default")
    with response_for(page, "/v2/me/templates") as template:
        page.click("#form-ide-save-template button[type=submit]")
    assert template.value.status == 201
    item = template.value.json()
    assert item["language"] == language and item["source"] == source and item["is_default"]
    editor.fill("temporary")
    page.select_option("#ide-template-select", str(item["id"]))
    expect(editor).to_have_value(source)

    with page.expect_download() as download:
        action(page, "download-ide-code").click()
    file = download.value
    assert file.suggested_filename.endswith("." + EXTENSIONS[language])
    assert file.path().read_bytes() == source.encode()
    editor.fill("temporary")
    reset = page.locator('[data-editor-action="reset"]')
    reset.click()
    reset.click()
    expect(editor).not_to_have_value("temporary")
    editor.fill("")
    with page.expect_file_chooser() as chooser:
        action(page, "upload-ide-code").click()
    chooser.value.set_files({"name": file.suggested_filename, "mimeType": "text/plain",
                             "buffer": file.path().read_bytes()})
    expect(editor).to_have_value(source)
    expect(select).to_have_value(language)


def check_run(response, solution, sample, output):
    if not response.ok:
        sys.exit(f"[FAIL] {sample} HTTP {response.status}")
    payload = response.request.post_data_json
    for key, expected in solution.items():
        if payload.get(key) != expected:
            sys.exit(f"[FAIL] {sample} request mismatch in {key}")
    result = response.json()
    assert result["sample_id"] == sample and result["result"] == "accepted"
    assert result["actual"] == {"text": output + "\n", "truncated": False}
    return result["job_id"]


def samples(page, solution, timeout):
    output = page.locator("#ide-judge-drawer .sample-diff-grid pre").last
    page.select_option("#ide-sample-select", "demo")
    with response_for(page, SAMPLES, timeout=timeout) as single:
        page.click("#btn-run-sample")
    job = check_run(single.value, solution, "demo", "2")
    expect(output).to_have_text("2")
    with response_for(page, SAMPLES + "/" + quote(job, safe=""), "GET") as refreshed:
        action(page, "refresh-sample-run").click()
    assert refreshed.value.json() == single.value.json()

    with response_for(page, SAMPLES, timeout=timeout, sample_id="demo") as first, \
            response_for(page, SAMPLES, timeout=2 * timeout, sample_id="demo2") as second:
        action(page, "run-all-samples").click()
    check_run(first.value, solution, "demo", "2")
    check_run(second.value, solution, "demo2", "-2")
    expect(page.locator(".sample-batch-bar")).to_contain_text("2/2")
    for index, expected in enumerate(("2", "-2")):
        page.click(f'[data-select-batch-sample="{index}"]')
        expect(output).to_have_text(expected)

    page.click('[data-load-sample-custom="1"]')
    expect(page.locator("#ide-custom-input")).to_have_value("-3")
    page.fill("#ide-custom-input", "41\n")
    page.fill("#ide-custom-expected", "42\n")
    with response_for(page, SAMPLES, timeout=timeout) as custom:
        page.click("#btn-run-sample")
    check_run(custom.value, solution, "__custom__", "42")
    assert custom.value.request.post_data_json["custom_expected"].strip() == "42"
    expect(output).to_have_text("42")


def submit(page, solution, timeout):
    with response_for(page, SUBMIT) as posted:
        page.click("#btn-submit-code")
    assert posted.value.status == 202 and solution.items() <= posted.value.request.post_data_json.items()
    submission = posted.value.json()["submission_id"]
    print(f"  submission={submission}", flush=True)
    title = page.locator("#ide-judge-drawer .judge-drawer__title")
    expect(title.locator(".copy-id-btn")).to_have_attribute("data-copy-text", submission, timeout=timeout)
    expect(title).to_contain_text("100 / 100", timeout=timeout)
    path = "/v2/submissions/" + quote(submission, safe="")
    status = page.request.get(path + "/status").json()
    assert status["state"] == "finished" and status["result"] == "accepted"
    assert status["score_basis_points"] == 10000 and status["problem_id"] == PROBLEM
    details = page.request.get(path + "/details").json()
    assert details["score_basis_points"] == 10000 and details["verdict"] == "accepted"
    assert [case["verdict"] for case in details["cases"]] == ["accepted"]
    page.click('[data-ide-tab="submissions"]')
    row = page.locator(f'tr[data-select-judge="{submission}"]')
    expect(row.locator("td").nth(2)).to_have_text("100")
    row.locator("button").click()
    expect(title).to_contain_text("100 / 100")
    page.click('[data-ide-tab="statement"]')


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    port = os.getenv("CODENEXUS_PORT", "8080")
    parser.add_argument("--origin", default=os.getenv("CODENEXUS_WEB_ORIGIN", f"http://127.0.0.1:{port}"))
    parser.add_argument("--browser", choices=("chromium", "webkit"), default="chromium")
    parser.add_argument("--languages", default=",".join(SOURCES), help="comma-separated language IDs")
    parser.add_argument("--timeout", type=int, default=180, help="judge timeout in seconds")
    args = parser.parse_args()
    languages = [value.strip() for value in args.languages.split(",")]
    if len(set(languages)) != len(languages) or not set(languages) <= SOURCES.keys():
        parser.error("select distinct IDs from " + ",".join(SOURCES))
    if args.timeout <= 0:
        parser.error("timeout must be positive")
    origin = args.origin.rstrip("/")
    timeout = args.timeout * 1000
    with sync_playwright() as playwright:
        browser = getattr(playwright, args.browser).launch()
        page = browser.new_page(base_url=origin, locale="zh-CN", viewport={"width": 1680, "height": 1050})
        page.set_default_timeout(12000)
        print(f"[{args.browser}] registration and login", flush=True)
        register(page, origin)
        problem = page.request.get("/v2/problems/" + quote(PROBLEM, safe="")).json()
        times = problem["language_time_ms"]
        for language in languages:
            solution = dict(problem_id=PROBLEM, revision="v1", language=language, source=SOURCES[language])
            print(f"[{language}] editor", flush=True)
            editor_checks(page, language, solution["source"], times[language])
            print(f"[{language}] samples", flush=True)
            samples(page, solution, timeout)
            print(f"[{language}] submission", flush=True)
            submit(page, solution, timeout)
            print(f"[PASS] {language} accepted 10000/10000", flush=True)
        browser.close()


if __name__ == "__main__":
    if not __debug__:
        sys.exit("IDE checks require Python assertions enabled")
    try:
        main()
    except Exception as error:
        # Playwright error logs may include form values. Only report verifier locations.
        frames = traceback.extract_tb(error.__traceback__)
        frame = next(f for f in reversed(frames) if f.filename == __file__)
        sys.exit(f"[FAIL] {type(error).__name__} in {frame.name} at line {frame.lineno}")
