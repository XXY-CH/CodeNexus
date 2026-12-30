<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/logo-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/logo-light.svg">
  <img src="docs/assets/logo-light.svg" alt="CodeNexus" width="84" height="84">
</picture>

# CodeNexus

Open-source Online Judge for algorithm practice, school classroom teaching, and competitive programming.

**English** · [简体中文](README.zh-CN.md)

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/screenshots/en/ide-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/screenshots/en/ide-light.png">
  <img src="docs/assets/screenshots/en/ide-light.png" alt="CodeNexus Split-Pane IDE" width="100%">
</picture>

</div>

---

## Overview

CodeNexus V2 combines a Rust domain core, a PostgreSQL 16 backing store, isolated Docker sandboxes for 9 languages (Python 3, C11, C++17, C++20, Java 21, Rust, Go, Node.js, and PyPy 3), a batched status/polling gateway, and a Vite-built same-origin web frontend with native Chinese / English i18n (`zh-CN` / `en`) and Light / Dark themes.

Classroom data limits per revision are 256 cases, 1 MiB per input or expected output and 16 MiB combined. The 16 MiB expanded ZIP limit includes metadata.

### Core Capabilities

- **Problem Bank, Training Tracks & Practice Growth** — Atomic `P/B/T/U` problem codes with unified prefix/number search, public pass-rate statistics (`AC / Total`), 8-tier difficulty schedule (`+1` to `+35` points per first public AC), tags, bookmarks, personal problem lists, curated official and teacher-authored Training Tracks (`#view=tracks`) with sequential stage unlocking and live progress tracking, automatic wrong book with spaced-repetition review schedules (`1d/3d/7d/14d`) and reflection notes, 6-tier learner progression, knowledge-tag mastery radar and progress breakdown, 26-week activity heatmaps, public user profile pages (`#view=user&id=...`), and a learner-only public practice leaderboard with opt-in display names.
- **Split-Pane Coding IDE, File I/O & Isolated Self-Testing** — High-density workspace with resizable horizontal and vertical panes, quick problem switcher drawer, focus mode, global keyboard shortcuts, zero-dependency syntax highlighting (Python 3, C11, C++17, C++20, Java 21, Rust, Go, Node.js, PyPy 3), synchronized line numbers, cross-device cloud code drafts (2s debounced sync with local offline buffer), custom per-language code templates with default starter override, submission version Diff (unified and side-by-side), local file upload/download, clean `@media print` statement printing, keyboard submission (`⌘↵`), batch sample runs and custom `stdin` self-tests (`codenexus-samples`) with worker and learner timing where available, named file I/O (`<name>.in` / `<name>.out`), Answer-Only (`answer_only`) judging, grouped Subtask DAG dependencies (`depends_on`) with per-testcase breakdown (`SKIPPED` aware), compilation diagnostics, and Markdown + LaTeX rendering with DOMPurify in packaged builds backed by a bounded `O(1)` LRU cache.
- **ACM, IOI & OI Contests** — Fixed-revision contest problems, multi-member team contests (`team_size_max` up to 5 with invite codes, pre-start roster lock, and team-aggregated standings), OI format with masked live verdicts/standings and post-contest final-submission reveal, automated contest lifecycle scheduling (`auto_unfreeze`), live 1-second countdowns, centered per-problem `A / B / C` matrix scoreboards with First Blood (`★`) highlights, formula-safe CSV scoreboard export, post-contest dynamic scoreboard replay (timeline scrubber, playback speed, and rank deltas), sandboxed Hack counterexample verification with contest-scoped hack testcases and one-click organizer System Test rejudge, post-contest grade appeals with judge arbitration and rejudge triggers, personal Virtual Contests on finished contests (strictly isolated from official standings and Elo), scoreboard freeze and organizer unfreeze, contest announcements and clarifications, contest-isolated submission history, anti-cheat hiding of mid-contest details/hints/discussions, and independent Elo contest ratings settled only on completed unfrozen solo contests.
- **School Governance, Classroom Teaching & Pairwise Plagiarism** — Cold-start CLI (`codenexus-init`) and Ops Web UI account provisioning (single-account creation with generated passwords, `.csv`/`.txt` batch student/teacher import, UTF-8 BOM Excel-safe credential CSV export and TSV clipboard copy), live toggles to disable student self-registration (`403 registration_disabled`) and enforce a minimalist Guest Portal (`401 authentication_required` on private APIs); academic-year school rosters supporting Grade 10 numeric initialization, Grade 10 → 11 A/B regrouping, and Grade 11 → 12 promotion; master-detail single and multi-problem homework (draft/publish, cross-class homework cloning, server-timestamp late policy, bulk grading matrix multi-select for batch revision requests and deadline extensions, assignment revision loops with resubmission review, line-level teacher code annotations, immutable student grade appeals with optional score overrides, per-class tiered instruction `foundation`/`standard`/`advanced`, CSV grade export, source inspector drawer, tag analytics, and pairwise Tree-sitter AST student plagiarism scans with side-by-side source comparison across assignments and contests).
- **Authoring, Testdata Packages, Media Hosting & Operations** — Multi-revision problem publishing (public, scheduled, or private), Standard Diff / Python Checker / Interactive Interactor / Answer-Only modes, named file I/O configuration, visual Subtask DAG editor, pure-Rust `.zip` testdata import/export (`GET/POST /v2/teacher/problems/{id}/testdata.zip`), magic-byte-verified raster diagram upload hosting (`POST /v2/teacher/media`, PNG/JPEG/GIF/WEBP with `nosniff` and `default-src 'none'`, blocking SVG/HTML), client-side import for Hydro/UOJ `.zip`, FPS `.xml`, CodeNexus `.json`, Markdown, and `.in/.out/.ans` pairs, Tree-sitter AST reference similarity checking, self-service password change (with cross-device session revocation), site-operator account management and site-wide announcement banners, unified compliance audit log export (`GET /v2/ops/audit-export` CSV/JSON), automated PostgreSQL backup & verified restore scripts (`scripts/backup_postgres.sh`, `scripts/restore_postgres.sh`), live queue health strip, submission diagnostics, and single or batch revision rejudging.
- **Community, Real-Time SSE, API Keys & Optional Helpers** — Modern social community feed, real-time Server-Sent Events (`GET /v2/events/stream`) syncing unread notifications, direct messages, and announcements live, unified notification center and rate-limited direct messages, scoped class and grade announcements with automatic notification delivery, invite-code study groups with shared problem lists and member checkin leaderboards, user follows and public-only activity feeds, discussion reporting and teacher/operator moderation queues, sanitized public recent-submissions feed (excluding private code, homework, and contest runs), problem discussions and solve-gated editorials, least-privilege scoped API keys (`cn_ak_...`) with audit logging, an official MCP server (`mcp/codenexus-mcp`), and optional, unobtrusive built-in assistants (guided L1–L3 hints disabled in contests, collapsed draft helper, and classroom notes).
- **Intelligent Teaching, Error Clustering & Growth Portfolios** — Automatic student error clustering across assignments and contests (grouped by first failing testcase/subtask, verdict, normalized compiler signature, and Tree-sitter AST similarity with anonymized code excerpts), one-click Markdown Review-Kit lesson generation (deterministic template + optional AI polish, copy/download/print), explainable knowledge-gap next-problem recommendations combining mastery and wrong-book signals, same-topic catalog variant training with optional teacher AI variant draft generation, and privacy-scoped Long-Term Student Growth Portfolios (dual-track monthly solved & Elo SVG trend chart, First-Try AC rate, language breakdown, strongest/focus knowledge tags, classroom metrics for self/teachers only, and print/PDF export).
- **Judge Hardening, Concurrency & Compatibility** — Bounded parallel Docker container slot pool (`CODENEXUS_DOCKER_MAX_CONCURRENT`), managed container labels (`codenexus.managed=judge`) with startup and 60-second background stale-container reaping, transient Docker daemon error retry with backoff and resilient `docker rm -f` cleanup; concurrent `RwLock` bounded TTL read caches on hot problem/feed routes, `StandingsCache` for contest scoreboards, HTTP `PollDispatcher` batching, static asset `Cache-Control` headers, Chrome 109+ sRGB token fallbacks, and non-HTTPS campus LAN support.

---

## Interface

All screenshots below are captured directly from the live 5-service Docker stack at native desktop resolution (`1440×900` @2x Retina).

### Coding IDE — Light & Dark

Resizable statement/editor/drawer panes, cached Markdown + LaTeX rendering, live Docker sample & custom `stdin` execution with time and peak memory reporting.

| Light Mode | Dark Mode |
| :---: | :---: |
| ![IDE Light](docs/assets/screenshots/en/ide-light.png) | ![IDE Dark](docs/assets/screenshots/en/ide-dark.png) |

### Problem Bank & Public Submissions

Unified `P/B/T/U` code search, difficulty and tag filters, real-time sanitized public submission feed, and instant `⌘K` command palette.

![Problem Bank](docs/assets/screenshots/en/problems.png)

![Public Submissions](docs/assets/screenshots/en/submissions.png)

### Contests & Independent Rankings

Live countdowns, ACM/IOI per-problem `A / B / C` matrix scoreboards, clarifications, and strictly separated Practice Points vs. Contest Elo ratings.

![Contest Scoreboard](docs/assets/screenshots/en/contest-scoreboard.png)

![Practice & Contest Rankings](docs/assets/screenshots/en/leaderboard.png)

### Classroom Grading & Judge Operations

Multi-problem homework grading with CSV export, academic roster transitions, live Python/C++ queue health, and per-testcase submission diagnostics.

![Classroom Grading](docs/assets/screenshots/en/classroom.png)

![Judge Operations](docs/assets/screenshots/en/ops.png)

---

## Architecture

| Component | Path / Binary | Responsibility |
| --- | --- | --- |
| Web Frontend | `prototype/` | Vite-built same-origin SPA (15 views incl. Training Tracks & Guest Portal), `zh-CN` / `en` i18n, Light/Dark themes, live SSE sync, Markdown + LaTeX LRU cache |
| Same-Origin Gateway | `codenexus-web` | Serves static assets (`Cache-Control`), Cookie sessions (`/v2/browser/*`), site-policy gate, CSRF Origin checks, contest auto-unfreeze ticker, SSE streams, teaching/contest/track/media/community/ops APIs, proxies status routes |
| Status & Polling Service | `codenexus-status` | Hyper service for auth, cached public catalog, batched status polling (`PollDispatcher`), and public submissions |
| Judge Worker | `codenexus-worker` | Lease-based PostgreSQL queue worker executing 9 language runtimes (incl. File I/O, Answer-Only, Subtask DAGs) inside bounded, reaped, networkless, non-root Docker containers |
| Sample Runner | `codenexus-samples` | Isolated Docker executor for public sample runs (stdio + File I/O) and custom `stdin` self-tests (`/v2/sample-runs`) with shared container pool & reaper |
| Optional analysis | `codenexus-analysis` | Student code comparison and reference solution similarity |
| Optional AI | `codenexus-ai` | Model requests, provider credentials and inference concurrency |
| Optional community | `codenexus-community` (`crates/community`) | Standalone service with independent DB (`codenexus_community`, `--migrate`) and sole writer for 9 community tables; consumes Redis Streams notifications & projections |
| Optional learning | `codenexus-learning` (`crates/learning`) | Standalone service with independent DB (`codenexus_learning`, `--migrate`) and sole writer for 5 learning tables; consumes Redis Streams judge & core projections |
| Optional teaching | `codenexus-teaching` (`crates/teaching`) | Standalone service with independent DB (`codenexus_teaching`, `--migrate`) and sole writer for 8 teaching tables; publishes rosters, assignments & notifications via Redis Streams |
| Events & MQ Relay | `codenexus-events` + `crates/messaging` | Transactional outbox relay & consumer across Redis 7 Streams (`codenexus:events:{judge,notifications,core,teaching,community}`) + fail-open multi-gateway Redis cache (`--status`, `--backfill`, `--prune`) |
| Schema Initializer | `codenexus-init` | Transactional PostgreSQL 16 schema initialization (migrations 1–10 incl. `--core-only` 4-DB isolation & single-writer role grants), 9-language toggles, cold-start account provisioning, and site policy |
| Domain Core | `src/` (`codenexus-core`) + `crates/{contracts,judging}` | Core OJ kernel (zero cross-DB SQL, zero dependency on Community/Learning/Teaching), 129-table ownership registry, judge state machine, Subtask DAGs, pure-Rust `.zip` codec, Elo ratings, and UOJ migration |
| MCP Server | `mcp/codenexus-mcp/` | Official stdio Model Context Protocol bridge authenticating with scoped `cn_ak_...` API keys |

---

## Quick Start

### Local nine-language Compose stack

Requires Python 3, Docker Engine and Compose v2 or later. The first-run helper pins seven toolchains to local image IDs and creates a private `.env` in the repository root. For an existing database, preserve credentials first using the [upgrade notes](docs/v2.0.0-refactor.md).

~~~sh
python3 scripts/prepare_compose.py
docker compose build init
docker compose up -d --no-build --wait
~~~

Open `http://127.0.0.1:8080`. The stack includes Samples and starts with an empty catalog. On a dedicated empty test instance, `python3 scripts/verify_compose.py` creates a student and a problem and verifies all nine languages. Docker remains the default judge. A separate Linux node can run the [experimental nsjail Python / C11 / C++17 / C++20 stdio backend](docs/native-judge.md).

### 1. Local Full-Stack Development

Requires stable Rust, Python 3, a running Docker daemon, and the base images:

```sh
docker pull postgres:16-alpine
docker pull public.ecr.aws/docker/library/python:3.12-alpine
cargo build --workspace --locked --release --bins
python3 scripts/dev_web.py --port 8080
```

Open `http://127.0.0.1:8080` (append `?lang=en` or use the top-right `EN / 中文` toggle). `scripts/dev_web.py` launches an ephemeral PostgreSQL 16 instance, initializes the schema, seeds a starter problem, and starts `codenexus-status`, `codenexus-web`, `codenexus-worker`, and `codenexus-samples`. Press `Ctrl+C` to stop and clean up.

### 2. Standalone Service Deployment

Against an existing PostgreSQL 16 database (see [HTTP API Guide](docs/backend-api.md) and [Backend Integration](docs/backend-integration.md) for all environment variables):

```sh
export CODENEXUS_DATABASE_URL="postgres://user:pass@127.0.0.1:5432/codenexus"
# Initialize schema, enable languages, provision initial teacher/site operator, and optionally lock down registration
target/release/codenexus-init --enable-cpp --enable-cpp20 \
  --create-account admin:teacher:ChangeMe123! \
  --grant-site-operator admin
target/release/codenexus-status

CODENEXUS_ALLOW_INSECURE_COOKIE=1 CODENEXUS_WEB_ORIGIN=http://127.0.0.1:8080 \
  target/release/codenexus-web

docker pull gcc:14
CODENEXUS_PYTHON_IMAGE=public.ecr.aws/docker/library/python:3.12-alpine \
CODENEXUS_CPP_IMAGE="$(docker image inspect --format '{{.Id}}' gcc:14)" \
CODENEXUS_WORKER_CONCURRENCY=4 \
CODENEXUS_DOCKER_MAX_CONCURRENT=16 \
  target/release/codenexus-worker
```

---

## Documentation

- [v2.0.0 refactoring plan and acceptance criteria (Chinese)](docs/v2.0.0-refactor.md)

- **Web & Integration** — [Frontend Guide](docs/frontend-guide.md) · [HTTP API Guide](docs/backend-api.md) · [OpenAPI 3.1](docs/openapi.yaml) · [MCP & AI Integration](docs/ai-integration.md) · [MCP Server README](mcp/codenexus-mcp/README.md)
- **Domain Specs** — [Core Overview](docs/core-overview.md) · [Core API](docs/core-api.md) · [Contest Rules](docs/contest-core.md) · [Rankings](docs/rankings.md) · [Multi-Problem Homework](docs/multi-assignments.md) · [Special Judge & Interactor](docs/special-judge.md) · [AST Similarity](docs/similarity-api.md)
- **Operations & Performance** — [Judge Operations](docs/judge-operations.md) · [Backup & Recovery Runbook](docs/backup-and-recovery.md) · [Judge Admin API](docs/judge-admin-api.md) · [UOJ Migration](docs/uoj-import.md) · [Deployment Capacity](docs/deployment-capacity.md) · [Benchmarks & Acceptance](docs/practice-acceptance.md)

---

## License

Original CodeNexus code is licensed under the [Apache License 2.0](LICENSE). Third-party dependencies and imported content retain their own licenses.

## Testing & Verification

```sh
# Rust unit tests (domain rules, parsers, AST similarity, security invariants)
cargo test --locked

# Static & smoke gates (JS syntax, Safari 15.4 compat, OpenAPI $ref, MCP stdio, README links)
python3 scripts/check_static_gates.py

# End-to-end HTTP integration suites (requires local PostgreSQL & Docker images)
python3 scripts/verify_web.py
python3 scripts/verify_web_phase2.py
python3 scripts/verify_web_phase3.py
python3 scripts/verify_web_phase4.py
python3 scripts/verify_k1_k6.py
python3 scripts/verify_phase_a.py
python3 scripts/verify_phase_b.py
python3 scripts/verify_phase_c.py
python3 scripts/verify_phase_d.py
python3 scripts/verify_phase_e.py
python3 scripts/verify_contest_survival.py
python3 scripts/verify_cluster_mq.py
python3 scripts/verify_core.py
```

GitHub Actions workflows in `.github/workflows/` enforce these checks automatically on `push` / `pull_request` (`ci.yml`), run weekly RustSec dependency audits (`security.yml`), and require CI on the tagged commit, a matching Cargo version, checksums and artifact attestations before publication (`release.yml`).
