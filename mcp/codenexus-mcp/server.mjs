#!/usr/bin/env node
/**
 * Official CodeNexus OJ MCP Server (Zero-dependency Node.js 18+ ESM)
 *
 * Exposes strongly-typed MCP tools & resources over stdio JSON-RPC 2.0
 * (auto-detects newline-delimited JSON and Content-Length framed transport).
 *
 * Authentication (in priority order):
 *   1. CODENEXUS_API_KEY="cn_ak_..."  (recommended: scoped, auditable PAT)
 *   2. CODENEXUS_USERNAME + CODENEXUS_PASSWORD (auto POST /v2/sessions + 401 refresh)
 *   3. Anonymous (public catalog & rankings read-only)
 */

import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, "../..");

const BASE_URL = (process.env.CODENEXUS_BASE_URL || "http://127.0.0.1:8080").replace(/\/+$/, "");
const API_KEY = (process.env.CODENEXUS_API_KEY || "").trim();
const USERNAME = (process.env.CODENEXUS_USERNAME || "").trim();
const PASSWORD = process.env.CODENEXUS_PASSWORD || "";
const REQUEST_TIMEOUT_MS = Math.max(2000, Number(process.env.CODENEXUS_TIMEOUT_MS) || 35000);

const ALL_LANGUAGES = ["python3", "cpp", "java", "rust", "go"];
const MAX_STDIO_BUFFER_BYTES = 4 * 1024 * 1024;

let cachedSessionToken = "";
let inFlightLogin = null;

function enc(segment) {
  return encodeURIComponent(String(segment));
}

function buildQuery(params = {}) {
  const qs = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) {
    if (v !== undefined && v !== null && v !== "") {
      qs.set(k, String(v));
    }
  }
  const s = qs.toString();
  return s ? `?${s}` : "";
}

async function getBearerToken({ forceRefresh = false } = {}) {
  if (API_KEY) return API_KEY;
  if (cachedSessionToken && !forceRefresh) return cachedSessionToken;
  if (!USERNAME || !PASSWORD) return "";
  if (inFlightLogin) return inFlightLogin;

  inFlightLogin = (async () => {
    const res = await fetch(`${BASE_URL}/v2/sessions`, {
      method: "POST",
      headers: { "Content-Type": "application/json", Accept: "application/json" },
      body: JSON.stringify({ id: USERNAME, password: PASSWORD }),
      signal: AbortSignal.timeout(10000),
    });
    if (!res.ok) {
      const text = await res.text().catch(() => "");
      throw new Error(`CodeNexus login failed (${res.status}): ${text || res.statusText}`);
    }
    const data = await res.json();
    if (!data?.token) {
      throw new Error("CodeNexus login response did not include a token");
    }
    cachedSessionToken = data.token;
    return cachedSessionToken;
  })();

  try {
    return await inFlightLogin;
  } finally {
    inFlightLogin = null;
  }
}

async function ojRequest(method, apiPath, { body, headers = {}, auth = true, retryAuth = true } = {}) {
  const reqHeaders = { Accept: "application/json", ...headers };
  if (auth) {
    const token = await getBearerToken();
    if (token) reqHeaders.Authorization = `Bearer ${token}`;
  }
  let payload;
  if (body !== undefined) {
    payload = JSON.stringify(body);
    reqHeaders["Content-Type"] = "application/json";
  }
  const res = await fetch(`${BASE_URL}${apiPath}`, {
    method,
    headers: reqHeaders,
    body: payload,
    signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
  });

  if (res.status === 401 && auth && retryAuth && !API_KEY && USERNAME && PASSWORD) {
    await getBearerToken({ forceRefresh: true });
    return ojRequest(method, apiPath, { body, headers, auth, retryAuth: false });
  }

  const text = await res.text();
  let parsed = null;
  if (text.trim()) {
    try {
      parsed = JSON.parse(text);
    } catch {
      parsed = text;
    }
  }
  if (!res.ok) {
    const detail = typeof parsed === "object" && parsed !== null ? JSON.stringify(parsed) : String(parsed || res.statusText);
    const err = new Error(`HTTP ${res.status} on ${method} ${apiPath}: ${detail}`);
    err.status = res.status;
    err.body = parsed;
    throw err;
  }
  return { status: res.status, data: parsed };
}

function requireConfirm(args, actionName) {
  if (args?.confirm !== true) {
    throw new Error(
      `Safety gate: '${actionName}' is a high-impact operation. Review parameters carefully and re-invoke with confirm: true.`
    );
  }
}

// ─── Tool Registry ──────────────────────────────────────────────────────────
const TOOLS = [
  {
    name: "oj_health",
    description: "Check CodeNexus gateway health (/healthz) and built-in AI model readiness (/v2/ai/status).",
    inputSchema: { type: "object", properties: {}, additionalProperties: false },
    handler: async () => {
      const health = await ojRequest("GET", "/healthz", { auth: false });
      let aiStatus = null;
      try {
        aiStatus = (await ojRequest("GET", "/v2/ai/status")).data;
      } catch (e) {
        aiStatus = { error: e.message };
      }
      return {
        base_url: BASE_URL,
        auth_mode: API_KEY ? "scoped_api_key" : USERNAME ? "session_credentials" : "anonymous",
        healthz: health.status === 200 ? "ok" : health.status,
        ai: aiStatus,
      };
    },
  },
  {
    name: "oj_list_problems",
    description: "Browse or search the public problem catalog with unified case-insensitive 'q' (problem code like P1001/1001 or title), or specific difficulty, tag, title, id, or personal progress filters.",
    inputSchema: {
      type: "object",
      properties: {
        q: { type: "string", description: "Case-insensitive search across both problem ID (e.g. P1001, p1001, 1001) and title." },
        difficulty: { type: "string", enum: ["unrated", "introductory", "basic", "intermediate", "advanced", "challenge", "elite", "extreme"] },
        tag: { type: "string" },
        title: { type: "string" },
        id: { type: "string" },
        solved: { type: "boolean" },
        progress: { type: "string", enum: ["unattempted", "attempted", "solved"] },
        after: { type: "string" },
        limit: { type: "integer", minimum: 1, maximum: 100 },
      },
      additionalProperties: false,
    },
    handler: async (args) => (await ojRequest("GET", `/v2/problems${buildQuery(args)}`)).data,
  },
  {
    name: "oj_get_problem",
    description: "Read a public problem's full statement, public samples, tags, difficulty, and execution limits.",
    inputSchema: {
      type: "object",
      required: ["problem_id"],
      properties: { problem_id: { type: "string" } },
      additionalProperties: false,
    },
    handler: async ({ problem_id }) => (await ojRequest("GET", `/v2/problems/${enc(problem_id)}`)).data,
  },
  {
    name: "oj_list_rankings",
    description: "Read either the difficulty-weighted public practice leaderboard ('practice') or the independent Elo contest leaderboard ('contests').",
    inputSchema: {
      type: "object",
      properties: {
        board: { type: "string", enum: ["practice", "contests"], default: "practice" },
        offset: { type: "integer", minimum: 0 },
        limit: { type: "integer", minimum: 1, maximum: 100 },
      },
      additionalProperties: false,
    },
    handler: async ({ board = "practice", offset, limit }) => {
      const endpoint = board === "contests" ? "/v2/rankings/contests" : "/v2/rankings/practice";
      return (await ojRequest("GET", `${endpoint}${buildQuery({ offset, limit })}`, { auth: false })).data;
    },
  },
  {
    name: "oj_my_profile",
    description: "Read the authenticated account's practice score, difficulty breakdown, level, and independent contest Elo rating history.",
    inputSchema: { type: "object", properties: {}, additionalProperties: false },
    handler: async () => {
      const [profile, contestRating] = await Promise.all([
        ojRequest("GET", "/v2/me/profile"),
        ojRequest("GET", "/v2/me/contest-ratings"),
      ]);
      return { profile: profile.data, contest_ratings: contestRating.data };
    },
  },
  {
    name: "oj_list_teacher_problems",
    description: "List problem IDs owned by the teacher account, or list revisions of a specific problem.",
    inputSchema: {
      type: "object",
      properties: {
        problem_id: { type: "string", description: "If set, lists all revisions of this problem instead of all problem IDs." },
        after: { type: "string" },
        limit: { type: "integer", minimum: 1, maximum: 100 },
      },
      additionalProperties: false,
    },
    handler: async ({ problem_id, after, limit }) => {
      if (problem_id) {
        return (await ojRequest("GET", `/v2/teacher/problems/${enc(problem_id)}/revisions${buildQuery({ after, limit })}`)).data;
      }
      return (await ojRequest("GET", `/v2/teacher/problems${buildQuery({ after, limit })}`)).data;
    },
  },
  {
    name: "oj_get_problem_draft",
    description: "Read an owned unpublished teacher problem draft (statement, samples, hidden test cases, subtasks, limits).",
    inputSchema: {
      type: "object",
      required: ["problem_id"],
      properties: {
        problem_id: { type: "string" },
        revision: { type: "string", default: "v1" },
      },
      additionalProperties: false,
    },
    handler: async ({ problem_id, revision = "v1" }) =>
      (await ojRequest("GET", `/v2/teacher/problems/${enc(problem_id)}/draft${buildQuery({ revision })}`)).data,
  },
  {
    name: "oj_allocate_problem_ids",
    description: "Atomically allocate 1 to 50 unused standard letter+4-digit problem codes (P=public main, B=beginner, T=teacher private, U=imported; requires teacher role + problems:draft scope).",
    inputSchema: {
      type: "object",
      properties: {
        prefix: { type: "string", enum: ["P", "B", "T", "U"], default: "P" },
        count: { type: "integer", minimum: 1, maximum: 50, default: 1 },
      },
      additionalProperties: false,
    },
    handler: async ({ prefix = "P", count = 1 } = {}) =>
      (await ojRequest("POST", "/v2/teacher/problems/allocate-id", { body: { prefix, count } })).data,
  },
  {
    name: "oj_save_problem_draft",
    description: "Create or update a teacher problem draft including statement, difficulty, tags, samples, hidden_cases, subtasks, and limits. If problem_id is omitted, automatically allocates a standard P/B/T/U code (requires problems:draft scope).",
    inputSchema: {
      type: "object",
      required: ["title", "statement", "difficulty"],
      properties: {
        problem_id: { type: "string", description: "Optional. Omit to atomically allocate a standard code like P1007." },
        prefix: { type: "string", enum: ["P", "B", "T", "U"], default: "P", description: "Prefix used when problem_id is omitted." },
        revision: { type: "string", default: "v1" },
        title: { type: "string" },
        statement: { type: "string" },
        difficulty: { type: "string", enum: ["unrated", "introductory", "basic", "intermediate", "advanced", "challenge", "elite", "extreme"] },
        tags: { type: "array", items: { type: "string" } },
        limits: {
          type: "object",
          properties: {
            time_ms: { type: "integer" },
            memory_mib: { type: "integer" },
            time_policy: { type: "string", enum: ["uniform", "language_v1"] },
          },
        },
        samples: {
          type: "array",
          items: {
            type: "object",
            required: ["id", "input", "expected"],
            properties: { id: { type: "string" }, input: { type: "string" }, expected: { type: "string" } },
          },
        },
        hidden_cases: {
          type: "array",
          items: {
            type: "object",
            required: ["id", "input", "expected"],
            properties: { id: { type: "string" }, input: { type: "string" }, expected: { type: "string" } },
          },
        },
        subtasks: {
          type: "array",
          items: {
            type: "object",
            required: ["case_count", "score_basis_points"],
            properties: {
              case_count: { type: "integer", minimum: 1 },
              score_basis_points: { type: "integer", minimum: 1, maximum: 10000 },
            },
            additionalProperties: false,
          },
        },
      },
      additionalProperties: false,
    },
    handler: async ({ problem_id, prefix = "P", revision = "v1", ...draft }) => {
      let pid = problem_id ? String(problem_id).trim() : "";
      if (!pid) {
        const alloc = (await ojRequest("POST", "/v2/teacher/problems/allocate-id", { body: { prefix, count: 1 } })).data;
        pid = alloc.problem_id;
      }
      const res = await ojRequest(
        "PUT",
        `/v2/teacher/problems/${enc(pid)}/draft${buildQuery({ revision })}`,
        { body: draft }
      );
      return { saved: true, problem_id: pid, revision, result: res.data };
    },
  },
  {
    name: "oj_set_draft_judge_mode",
    description: "Configure custom judge mode ('text', 'checker', or 'interactive') on an owned draft (requires problems:draft scope).",
    inputSchema: {
      type: "object",
      required: ["problem_id", "mode"],
      properties: {
        problem_id: { type: "string" },
        revision: { type: "string", default: "v1" },
        mode: { type: "string", enum: ["text", "checker", "interactive"] },
        source: { type: "string", description: "Required Python judge source when mode is 'checker' or 'interactive'." },
      },
      additionalProperties: false,
    },
    handler: async ({ problem_id, revision = "v1", mode, source }) => {
      const body = mode === "text" ? { mode } : { mode, source };
      await ojRequest("PUT", `/v2/teacher/problems/${enc(problem_id)}/draft/judge${buildQuery({ revision })}`, { body });
      return { updated: true, problem_id, revision, mode };
    },
  },
  {
    name: "oj_publish_problem",
    description: "Publish an owned problem draft revision to 'public_now', 'scoped' (private), or 'public_at' (scheduled) (requires problems:publish scope).",
    inputSchema: {
      type: "object",
      required: ["problem_id", "visibility"],
      properties: {
        problem_id: { type: "string" },
        revision: { type: "string", default: "v1" },
        visibility: { type: "string", enum: ["public_now", "scoped", "public_at"] },
        public_at: { type: "integer", description: "Unix epoch seconds when visibility='public_at'." },
      },
      additionalProperties: false,
    },
    handler: async ({ problem_id, revision = "v1", visibility, public_at }) => {
      const body = visibility === "public_at" ? { visibility, public_at } : { visibility };
      const res = await ojRequest("POST", `/v2/teacher/problems/${enc(problem_id)}/publish${buildQuery({ revision })}`, { body });
      return { published: true, problem_id, revision, visibility, result: res.data };
    },
  },
  {
    name: "oj_set_problem_publication",
    description: "Update visibility of an already-published problem revision ('public_now', 'scoped', 'public_at') (requires problems:publish scope).",
    inputSchema: {
      type: "object",
      required: ["problem_id", "visibility"],
      properties: {
        problem_id: { type: "string" },
        revision: { type: "string", default: "v1" },
        visibility: { type: "string", enum: ["public_now", "scoped", "public_at"] },
        public_at: { type: "integer" },
      },
      additionalProperties: false,
    },
    handler: async ({ problem_id, revision = "v1", visibility, public_at }) => {
      const body = visibility === "public_at" ? { visibility, public_at } : { visibility };
      await ojRequest("PUT", `/v2/teacher/problems/${enc(problem_id)}/publication${buildQuery({ revision })}`, { body });
      return { updated: true, problem_id, revision, visibility };
    },
  },
  {
    name: "oj_replace_reference_solutions",
    description: "Replace saved reference solutions on a problem revision for similarity checking (requires problems:draft scope).",
    inputSchema: {
      type: "object",
      required: ["problem_id", "revision", "references"],
      properties: {
        problem_id: { type: "string" },
        revision: { type: "string" },
        references: {
          type: "array",
          items: {
            type: "object",
            required: ["language", "source"],
            properties: {
              language: { type: "string", enum: ALL_LANGUAGES },
              source: { type: "string" },
            },
          },
        },
      },
      additionalProperties: false,
    },
    handler: async ({ problem_id, revision, references }) => {
      await ojRequest(
        "PUT",
        `/v2/teacher/problems/${enc(problem_id)}/revisions/${enc(revision)}/reference-solutions`,
        { body: { references } }
      );
      return { updated: true, problem_id, revision, count: references.length };
    },
  },
  {
    name: "oj_check_problem_similarity",
    description: "Compare structural algorithmic similarity between two problem revisions (optionally supplying ad-hoc reference solutions).",
    inputSchema: {
      type: "object",
      required: ["left", "right"],
      properties: {
        left: {
          type: "object",
          required: ["problem_id", "revision"],
          properties: { problem_id: { type: "string" }, revision: { type: "string" } },
        },
        right: {
          type: "object",
          required: ["problem_id", "revision"],
          properties: { problem_id: { type: "string" }, revision: { type: "string" } },
        },
        left_references: { type: "array", items: { type: "object" } },
        right_references: { type: "array", items: { type: "object" } },
      },
      additionalProperties: false,
    },
    handler: async (args) => (await ojRequest("POST", "/v2/teacher/problems/similarity", { body: args })).data,
  },
  {
    name: "oj_ai_generate_problem_draft",
    description: "Invoke CodeNexus built-in AI to generate a complete structured problem draft with samples, hidden testcases, and reference solution (requires teacher role + ai:invoke scope).",
    inputSchema: {
      type: "object",
      required: ["topic"],
      properties: {
        topic: { type: "string" },
        difficulty: { type: "string", enum: ["unrated", "introductory", "basic", "intermediate", "advanced", "challenge", "elite", "extreme"] },
        sample_count: { type: "integer", minimum: 1, maximum: 5 },
        hidden_case_count: { type: "integer", minimum: 1, maximum: 10 },
        extra_requirements: { type: "string" },
      },
      additionalProperties: false,
    },
    handler: async (args) => (await ojRequest("POST", "/v2/teacher/ai/problem-draft", { body: args })).data,
  },
  {
    name: "oj_ai_student_hint",
    description: "Request a progressive Socratic hint (level 1-3) for a public or classroom assignment problem (disabled in contests; requires ai:invoke scope).",
    inputSchema: {
      type: "object",
      required: ["problem_id"],
      properties: {
        problem_id: { type: "string" },
        context: { type: "string", enum: ["public", "assignment"], default: "public" },
        class_id: { type: "string" },
        assignment_id: { type: "string" },
        level: { type: "integer", minimum: 1, maximum: 3, default: 1 },
        language: { type: "string", enum: ALL_LANGUAGES },
        code_excerpt: { type: "string" },
        diagnostic: { type: "string" },
        question: { type: "string" },
      },
      additionalProperties: false,
    },
    handler: async (args) => (await ojRequest("POST", "/v2/ai/hint", { body: args })).data,
  },
  {
    name: "oj_list_contests",
    description: "List contests visible to the authenticated user.",
    inputSchema: {
      type: "object",
      properties: { after: { type: "string" }, limit: { type: "integer", minimum: 1, maximum: 100 } },
      additionalProperties: false,
    },
    handler: async (args) => (await ojRequest("GET", `/v2/contests${buildQuery(args)}`)).data,
  },
  {
    name: "oj_create_contest",
    description: "Create a new ACM, IOI, or OI contest with optional team size and hack settings (requires teacher role + contests:manage scope).",
    inputSchema: {
      type: "object",
      required: ["contest_id", "format", "starts_at", "ends_at", "problems"],
      properties: {
        contest_id: { type: "string" },
        title: { type: "string" },
        format: { type: "string", enum: ["ACM", "IOI", "OI"] },
        starts_at: { type: "integer", description: "Unix epoch seconds" },
        ends_at: { type: "integer", description: "Unix epoch seconds" },
        freeze_at: { type: "integer", description: "Optional scoreboard freeze Unix epoch seconds" },
        spectator_scoreboard: { type: "boolean" },
        team_size_max: { type: "integer", minimum: 1, maximum: 5, description: "Max members per team (1 = individual, 2-5 = team contest)." },
        allow_hacks: { type: "boolean", description: "Enable participant hacking and post-contest system test rejudge." },
        eligibility: { type: "object", description: "e.g. { kind: 'open' } or { kind: 'restricted', invited_students: [...] }" },
        problems: {
          type: "array",
          items: {
            type: "object",
            required: ["problem_id", "revision"],
            properties: { problem_id: { type: "string" }, revision: { type: "string" } },
          },
        },
      },
      additionalProperties: false,
    },
    handler: async (args) => (await ojRequest("POST", "/v2/contests", { body: args })).data,
  },
  {
    name: "oj_get_contest_scoreboard",
    description: "Read a contest's metadata and live/final scoreboard.",
    inputSchema: {
      type: "object",
      required: ["contest_id"],
      properties: { contest_id: { type: "string" } },
      additionalProperties: false,
    },
    handler: async ({ contest_id }) => {
      const [info, scoreboard] = await Promise.all([
        ojRequest("GET", `/v2/contests/${enc(contest_id)}`),
        ojRequest("GET", `/v2/contests/${enc(contest_id)}/scoreboard`),
      ]);
      return { contest: info.data, scoreboard: scoreboard.data };
    },
  },
  {
    name: "oj_unfreeze_contest",
    description: "Unfreeze a contest scoreboard and trigger independent Elo Rating settlement (high-impact: requires confirm: true + contests:manage scope).",
    inputSchema: {
      type: "object",
      required: ["contest_id", "confirm"],
      properties: {
        contest_id: { type: "string" },
        confirm: { type: "boolean", description: "Must be true to execute unfreeze." },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      requireConfirm(args, "oj_unfreeze_contest");
      await ojRequest("POST", `/v2/contests/${enc(args.contest_id)}/unfreeze`);
      return { unfrozen: true, contest_id: args.contest_id };
    },
  },
  {
    name: "oj_list_classes",
    description: "List classes owned by or enrolling the authenticated user.",
    inputSchema: {
      type: "object",
      properties: { academic_year: { type: "integer" } },
      additionalProperties: false,
    },
    handler: async (args) => (await ojRequest("GET", `/v2/me/classes${buildQuery(args)}`)).data,
  },
  {
    name: "oj_list_assignments",
    description: "List single-problem assignments and multi-problem homeworks in a class.",
    inputSchema: {
      type: "object",
      required: ["class_id"],
      properties: {
        class_id: { type: "string" },
        limit: { type: "integer", minimum: 1, maximum: 100 },
      },
      additionalProperties: false,
    },
    handler: async ({ class_id, limit }) => {
      const [assignments, homework] = await Promise.all([
        ojRequest("GET", `/v2/classes/${enc(class_id)}/assignments${buildQuery({ limit })}`),
        ojRequest("GET", `/v2/classes/${enc(class_id)}/homework`),
      ]);
      return { assignments: assignments.data, homework: homework.data };
    },
  },
  {
    name: "oj_publish_assignment",
    description: "Publish a single-problem assignment to a roster class (requires teacher role + teaching:manage scope).",
    inputSchema: {
      type: "object",
      required: ["class_id", "assignment_id", "problem_id", "revision", "deadline"],
      properties: {
        class_id: { type: "string" },
        assignment_id: { type: "string" },
        problem_id: { type: "string" },
        revision: { type: "string" },
        target_tiers: { type: "array", items: { type: "string", enum: ["foundation", "standard", "advanced"] } },
        deadline: { type: "integer", description: "Unix epoch seconds" },
      },
      additionalProperties: false,
    },
    handler: async ({ class_id, ...body }) =>
      (await ojRequest("POST", `/v2/classes/${enc(class_id)}/assignments`, { body })).data,
  },
  {
    name: "oj_get_assignment_report",
    description: "Read a class assignment report and optionally run built-in classroom AI teaching analysis (requires ai:invoke when run_ai_analysis=true).",
    inputSchema: {
      type: "object",
      required: ["class_id", "assignment_id"],
      properties: {
        class_id: { type: "string" },
        assignment_id: { type: "string" },
        run_ai_analysis: { type: "boolean", default: false },
      },
      additionalProperties: false,
    },
    handler: async ({ class_id, assignment_id, run_ai_analysis = false }) => {
      const base = `/v2/classes/${enc(class_id)}/assignments/${enc(assignment_id)}`;
      const report = (await ojRequest("GET", `${base}/report`)).data;
      const analysis = (
        await ojRequest(run_ai_analysis ? "POST" : "GET", `${base}/analysis`)
      ).data;
      return { report, analysis };
    },
  },
  {
    name: "oj_manage_roster",
    description: "Read, initialize, regroup, or promote a school grade roster. 'regroup' and 'promote' require confirm: true + teaching:manage scope.",
    inputSchema: {
      type: "object",
      required: ["action", "school_id", "academic_year", "grade"],
      properties: {
        action: { type: "string", enum: ["read", "initialize", "regroup", "promote"] },
        school_id: { type: "string" },
        academic_year: { type: "integer" },
        grade: { type: "integer" },
        classes: { type: "array", items: { type: "object" } },
        teachers: { type: "array", items: { type: "object" } },
        confirm: { type: "boolean" },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const base = `/v2/schools/${enc(args.school_id)}/rosters/${enc(args.academic_year)}/${enc(args.grade)}`;
      if (args.action === "read") return (await ojRequest("GET", base)).data;
      requireConfirm(args, `oj_manage_roster:${args.action}`);
      if (args.action === "initialize") {
        return (await ojRequest("POST", base, { body: { classes: args.classes || [] } })).data;
      }
      if (args.action === "regroup") {
        return (await ojRequest("POST", `${base}/regroup`, { body: { classes: args.classes || [] } })).data;
      }
      return (await ojRequest("POST", `${base}/promote`, { body: { teachers: args.teachers || [] } })).data;
    },
  },
  {
    name: "oj_submit_practice",
    description: "Submit source code to public practice (requires practice:write scope) or poll an existing submission's status/details/diagnostic.",
    inputSchema: {
      type: "object",
      properties: {
        action: { type: "string", enum: ["submit", "status"], default: "submit" },
        problem_id: { type: "string" },
        revision: { type: "string" },
        language: { type: "string", enum: ALL_LANGUAGES },
        source: { type: "string" },
        request_id: { type: "string" },
        submission_id: { type: "string", description: "Required when action='status'." },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      if (args.action === "status") {
        if (!args.submission_id) throw new Error("submission_id is required for action='status'");
        const id = enc(args.submission_id);
        const status = (await ojRequest("GET", `/v2/submissions/${id}/status`)).data;
        let details = null;
        let diagnostic = null;
        if (status?.state === "finished") {
          try {
            details = (await ojRequest("GET", `/v2/submissions/${id}/details`)).data;
          } catch (err) {
            if (!/\(404\)|\(409\)/.test(String(err?.message || ""))) throw err;
          }
          if (status?.result === "compilation_error") {
            try {
              diagnostic = (await ojRequest("GET", `/v2/submissions/${id}/compilation-diagnostic`)).data;
            } catch (err) {
              if (!/\(404\)/.test(String(err?.message || ""))) throw err;
            }
          }
        }
        return { status, details, diagnostic };
      }
      const reqId = args.request_id || `mcp-${crypto.randomBytes(8).toString("hex")}`;
      return (
        await ojRequest("POST", "/v2/practice/submissions", {
          body: {
            problem_id: args.problem_id,
            revision: args.revision,
            request_id: reqId,
            language: args.language,
            source: args.source,
          },
        })
      ).data;
    },
  },
  {
    name: "oj_ops_submission",
    description: "High-privilege operations: inspect a submission, rejudge a single submission, or trigger bulk judge-revision correction rejudge (requires ops:manage scope + DB operator grant; writes require confirm: true).",
    inputSchema: {
      type: "object",
      required: ["action"],
      properties: {
        action: { type: "string", enum: ["inspect", "rejudge", "correction"] },
        school_id: { type: "string", description: "Optional school scope; omit for site operator scope." },
        submission_id: { type: "string" },
        request_id: { type: "string" },
        context: { type: "object" },
        problem_id: { type: "string" },
        original_revision: { type: "string" },
        expected_judge_revision: { type: "string" },
        judge_revision: { type: "string" },
        confirm: { type: "boolean" },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const qs = buildQuery({ school_id: args.school_id });
      if (args.action === "inspect") {
        if (!args.submission_id) throw new Error("submission_id is required");
        return (await ojRequest("GET", `/v2/ops/submissions/${enc(args.submission_id)}${qs}`)).data;
      }
      requireConfirm(args, `oj_ops_submission:${args.action}`);
      const reqId = args.request_id || `mcp-ops-${crypto.randomBytes(6).toString("hex")}`;
      if (args.action === "rejudge") {
        if (!args.submission_id) throw new Error("submission_id is required");
        return (
          await ojRequest("POST", `/v2/ops/submissions/${enc(args.submission_id)}/rejudge${qs}`, {
            body: { request_id: reqId },
          })
        ).data;
      }
      return (
        await ojRequest("POST", `/v2/ops/corrections${qs}`, {
          body: {
            context: args.context,
            problem_id: args.problem_id,
            original_revision: args.original_revision,
            expected_judge_revision: args.expected_judge_revision,
            judge_revision: args.judge_revision,
            request_id: reqId,
          },
        })
      ).data;
    },
  },
  {
    name: "oj_get_user_profile",
    description: "Fetch a sanitized public user profile (practice score, level, Elo rating, 26-week activity heatmap, and recent public submissions).",
    inputSchema: {
      type: "object",
      required: ["user_id"],
      properties: { user_id: { type: "string" } },
      additionalProperties: false,
    },
    handler: async ({ user_id }) => (await ojRequest("GET", `/v2/users/${enc(user_id)}/profile`)).data,
  },
  {
    name: "oj_list_announcements",
    description: "List active site-wide announcement banners.",
    inputSchema: { type: "object", properties: {}, additionalProperties: false },
    handler: async () => (await ojRequest("GET", "/v2/announcements")).data,
  },
  {
    name: "oj_start_virtual_contest",
    description: "Start or inspect a personal virtual contest session on a finished contest (strictly unofficial, requires practice:write for start).",
    inputSchema: {
      type: "object",
      required: ["contest_id"],
      properties: {
        contest_id: { type: "string" },
        action: { type: "string", enum: ["get", "start"], default: "get" },
      },
      additionalProperties: false,
    },
    handler: async ({ contest_id, action = "get" }) => {
      if (action === "start") {
        return (await ojRequest("POST", `/v2/contests/${enc(contest_id)}/virtual/start`)).data;
      }
      return (await ojRequest("GET", `/v2/contests/${enc(contest_id)}/virtual`)).data;
    },
  },
  {
    name: "oj_scan_student_plagiarism",
    description: "Run pairwise Tree-sitter AST plagiarism comparison across students in a teacher's assignment or organizer's contest (requires teaching:manage).",
    inputSchema: {
      type: "object",
      required: ["scope", "problem_id"],
      properties: {
        scope: { type: "string", enum: ["assignment", "contest"] },
        class_id: { type: "string" },
        assignment_id: { type: "string" },
        contest_id: { type: "string" },
        problem_id: { type: "string" },
        min_coverage: { type: "number", minimum: 0, maximum: 1, default: 0.65 },
      },
      additionalProperties: false,
    },
    handler: async (args) => (await ojRequest("POST", "/v2/teacher/plagiarism/scan", { body: args })).data,
  },
  {
    name: "oj_ops_announcements",
    description: "List, publish, or deactivate site-wide announcements (requires ops:manage and site operator role; publish/deactivate require confirm=true).",
    inputSchema: {
      type: "object",
      required: ["action"],
      properties: {
        action: { type: "string", enum: ["list", "create", "deactivate"] },
        id: { type: "integer", minimum: 1 },
        title: { type: "string" },
        body: { type: "string" },
        severity: { type: "string", enum: ["info", "warning", "maintenance"], default: "info" },
        confirm: { type: "boolean" },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      if (args.action === "list") {
        return (await ojRequest("GET", "/v2/ops/announcements")).data;
      }
      requireConfirm(args, `oj_ops_announcements:${args.action}`);
      if (args.action === "create") {
        const title = String(args.title || "").trim();
        const body = String(args.body || "").trim();
        if (!title || !body) {
          throw new Error("Both non-empty title and body are required for action='create'");
        }
        return (
          await ojRequest("POST", "/v2/ops/announcements", {
            body: { title, body, severity: args.severity || "info" },
          })
        ).data;
      }
      if (!args.id) throw new Error("id is required for deactivate");
      return (await ojRequest("DELETE", `/v2/ops/announcements/${enc(args.id)}`)).data;
    },
  },
  {
    name: "oj_list_ops_accounts",
    description: "Read-only site-operator account directory lookup (requires ops:manage; account mutations remain interactive session-only).",
    inputSchema: {
      type: "object",
      properties: {
        q: { type: "string" },
        limit: { type: "integer", minimum: 1, maximum: 100, default: 50 },
      },
      additionalProperties: false,
    },
    handler: async ({ q, limit = 50 }) =>
      (await ojRequest("GET", `/v2/ops/accounts${buildQuery({ q, limit })}`)).data,
  },
  {
    name: "oj_list_recent_submissions",
    description: "List recent public practice submissions (sanitized, no source code).",
    inputSchema: {
      type: "object",
      properties: {
        problem_id: { type: "string" },
        limit: { type: "integer", minimum: 1, maximum: 100, default: 30 },
      },
      additionalProperties: false,
    },
    handler: async ({ problem_id, limit = 30 } = {}) =>
      (await ojRequest("GET", `/v2/submissions/recent${buildQuery({ problem_id, limit })}`, { auth: false })).data,
  },
  {
    name: "oj_problem_discussions",
    description: "List or publish discussion/editorial posts on a public problem.",
    inputSchema: {
      type: "object",
      required: ["problem_id"],
      properties: {
        action: { type: "string", enum: ["list", "create"], default: "list" },
        problem_id: { type: "string" },
        title: { type: "string" },
        body: { type: "string" },
        kind: { type: "string", enum: ["discussion", "editorial"], default: "discussion" },
        limit: { type: "integer", minimum: 1, maximum: 100, default: 50 },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const base = `/v2/problems/${enc(args.problem_id)}/discussions`;
      if ((args.action || "list") === "list") {
        return (await ojRequest("GET", `${base}${buildQuery({ limit: args.limit || 50 })}`)).data;
      }
      if (!String(args.title || "").trim() || !String(args.body || "").trim()) {
        throw new Error("title and body are required for action='create'");
      }
      return (
        await ojRequest("POST", base, {
          body: { title: args.title, body: args.body, kind: args.kind || "discussion" },
        })
      ).data;
    },
  },
  {
    name: "oj_contest_clarifications",
    description: "List, submit, or reply to contest clarifications.",
    inputSchema: {
      type: "object",
      required: ["contest_id"],
      properties: {
        action: { type: "string", enum: ["list", "ask", "reply"], default: "list" },
        contest_id: { type: "string" },
        problem_id: { type: "string" },
        question: { type: "string" },
        clarification_id: { type: "integer", minimum: 1 },
        answer: { type: "string" },
        is_public: { type: "boolean", default: false },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const base = `/v2/contests/${enc(args.contest_id)}/clarifications`;
      const action = args.action || "list";
      if (action === "list") return (await ojRequest("GET", base)).data;
      if (action === "ask") {
        if (!String(args.question || "").trim()) throw new Error("question is required");
        return (await ojRequest("POST", base, { body: { problem_id: args.problem_id || null, question: args.question } })).data;
      }
      if (!args.clarification_id || !String(args.answer || "").trim()) {
        throw new Error("clarification_id and answer are required for action='reply'");
      }
      return (
        await ojRequest("POST", `${base}/${enc(args.clarification_id)}/reply`, {
          body: { answer: args.answer, is_public: Boolean(args.is_public) },
        })
      ).data;
    },
  },
  {
    name: "oj_code_annotations",
    description: "List, add, or delete line-level teacher annotations on a student's assignment submission (A1).",
    inputSchema: {
      type: "object",
      required: ["class_id", "assignment_id"],
      properties: {
        action: { type: "string", enum: ["list", "create", "delete"], default: "list" },
        class_id: { type: "string" },
        assignment_id: { type: "string" },
        submission_id: { type: "string" },
        line_number: { type: "integer", minimum: 1, maximum: 100000 },
        body: { type: "string" },
        annotation_id: { type: "integer", minimum: 1 },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const base = `/v2/classes/${enc(args.class_id)}/assignments/${enc(args.assignment_id)}`;
      const action = args.action || "list";
      if (action === "delete") {
        if (!args.annotation_id) throw new Error("annotation_id is required for delete");
        await ojRequest("DELETE", `${base}/annotations/${enc(args.annotation_id)}`);
        return { deleted: true, annotation_id: args.annotation_id };
      }
      if (!args.submission_id) throw new Error("submission_id is required");
      const subPath = `${base}/submissions/${enc(args.submission_id)}/annotations`;
      if (action === "list") return (await ojRequest("GET", subPath)).data;
      return (await ojRequest("POST", subPath, { body: { line_number: args.line_number, body: args.body } })).data;
    },
  },
  {
    name: "oj_assignment_revision",
    description: "Request a student assignment revision or review a resubmitted revision (approve/reject) (A2).",
    inputSchema: {
      type: "object",
      required: ["action", "class_id", "assignment_id", "learner_id"],
      properties: {
        action: { type: "string", enum: ["request", "review"] },
        class_id: { type: "string" },
        assignment_id: { type: "string" },
        learner_id: { type: "string" },
        approved: { type: "boolean" },
        teacher_note: { type: "string" },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const base = `/v2/classes/${enc(args.class_id)}/assignments/${enc(args.assignment_id)}/learners/${enc(args.learner_id)}`;
      if (args.action === "request") {
        return (await ojRequest("POST", `${base}/revision-request`, { body: { teacher_note: args.teacher_note || "" } })).data;
      }
      return (
        await ojRequest("POST", `${base}/revision-review`, {
          body: { approved: Boolean(args.approved), teacher_note: args.teacher_note || "" },
        })
      ).data;
    },
  },
  {
    name: "oj_assignment_extension",
    description: "Grant or revoke an individual deadline extension for one student on an assignment (A3).",
    inputSchema: {
      type: "object",
      required: ["action", "class_id", "assignment_id", "learner_id"],
      properties: {
        action: { type: "string", enum: ["set", "delete"] },
        class_id: { type: "string" },
        assignment_id: { type: "string" },
        learner_id: { type: "string" },
        extended_deadline: { type: "integer" },
        reason: { type: "string" },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const pathStr = `/v2/classes/${enc(args.class_id)}/assignments/${enc(args.assignment_id)}/learners/${enc(args.learner_id)}/extension`;
      if (args.action === "delete") {
        await ojRequest("DELETE", pathStr);
        return { deleted: true };
      }
      return (
        await ojRequest("PUT", pathStr, {
          body: { extended_deadline: args.extended_deadline, reason: args.reason || "" },
        })
      ).data;
    },
  },
  {
    name: "oj_grade_appeals",
    description: "List, submit (student), or resolve (teacher, with optional override_score_bp) assignment grade appeals (A4).",
    inputSchema: {
      type: "object",
      required: ["class_id", "assignment_id"],
      properties: {
        action: { type: "string", enum: ["list", "create", "resolve"], default: "list" },
        class_id: { type: "string" },
        assignment_id: { type: "string" },
        submission_id: { type: "string" },
        reason: { type: "string" },
        appeal_id: { type: "integer", minimum: 1 },
        approved: { type: "boolean" },
        override_score_bp: { type: "integer", minimum: 0, maximum: 10000 },
        teacher_reply: { type: "string" },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const base = `/v2/classes/${enc(args.class_id)}/assignments/${enc(args.assignment_id)}/appeals`;
      const action = args.action || "list";
      if (action === "list") return (await ojRequest("GET", base)).data;
      if (action === "create") {
        return (await ojRequest("POST", base, { body: { submission_id: args.submission_id || null, reason: args.reason } })).data;
      }
      if (!args.appeal_id) throw new Error("appeal_id is required for resolve");
      return (
        await ojRequest("POST", `${base}/${enc(args.appeal_id)}/resolve`, {
          body: {
            approved: Boolean(args.approved),
            override_score_bp: args.override_score_bp ?? null,
            teacher_reply: args.teacher_reply || "",
          },
        })
      ).data;
    },
  },
  {
    name: "oj_class_tiers",
    description: "List or batch-update per-class student instruction tiers (foundation/standard/advanced) (A5).",
    inputSchema: {
      type: "object",
      required: ["class_id"],
      properties: {
        action: { type: "string", enum: ["list", "set"], default: "list" },
        class_id: { type: "string" },
        tiers: {
          type: "array",
          items: {
            type: "object",
            required: ["learner_id", "tier"],
            properties: {
              learner_id: { type: "string" },
              tier: { type: "string", enum: ["foundation", "standard", "advanced"] },
            },
          },
        },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const pathStr = `/v2/classes/${enc(args.class_id)}/tiers`;
      if ((args.action || "list") === "list") return (await ojRequest("GET", pathStr)).data;
      return (await ojRequest("PUT", pathStr, { body: { tiers: args.tiers || [] } })).data;
    },
  },
  {
    name: "oj_wrong_book",
    description: "List, update notes/review schedule, or dismiss entries in the caller's automatic wrong book (B1).",
    inputSchema: {
      type: "object",
      properties: {
        action: { type: "string", enum: ["list", "update", "delete"], default: "list" },
        filter: { type: "string", enum: ["all", "active", "due", "mastered"] },
        problem_id: { type: "string" },
        notes: { type: "string" },
        review_action: { type: "string", enum: ["review", "master", "reopen", "add"] },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const action = args.action || "list";
      if (action === "list") {
        const q = args.filter ? `?filter=${enc(args.filter)}` : "";
        return (await ojRequest("GET", `/v2/me/wrong-book${q}`)).data;
      }
      if (!args.problem_id) throw new Error("problem_id is required");
      const itemPath = `/v2/me/wrong-book/${enc(args.problem_id)}`;
      if (action === "delete") {
        await ojRequest("DELETE", itemPath);
        return { deleted: true, problem_id: args.problem_id };
      }
      const body = {};
      if (args.notes !== undefined) body.notes = args.notes;
      if (args.review_action !== undefined) body.action = args.review_action;
      return (await ojRequest("PUT", itemPath, { body })).data;
    },
  },
  {
    name: "oj_code_drafts",
    description: "List, save, or delete cross-device cloud code drafts for the caller (B2).",
    inputSchema: {
      type: "object",
      properties: {
        action: { type: "string", enum: ["list", "save", "delete"], default: "list" },
        scope_key: { type: "string" },
        problem_id: { type: "string" },
        language: { type: "string", enum: ["python3", "cpp", "java", "rust", "go"] },
        source: { type: "string" },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const action = args.action || "list";
      if (action === "save") {
        return (
          await ojRequest("PUT", "/v2/me/drafts", {
            body: {
              scope_key: args.scope_key || "public",
              problem_id: args.problem_id,
              language: args.language,
              source: args.source ?? "",
            },
          })
        ).data;
      }
      const params = new URLSearchParams();
      if (args.scope_key) params.set("scope_key", args.scope_key);
      if (args.problem_id) params.set("problem_id", args.problem_id);
      if (args.language) params.set("language", args.language);
      const qs = params.toString() ? `?${params.toString()}` : "";
      if (action === "delete") {
        await ojRequest("DELETE", `/v2/me/drafts${qs}`);
        return { deleted: true };
      }
      return (await ojRequest("GET", `/v2/me/drafts${qs}`)).data;
    },
  },
  {
    name: "oj_code_templates",
    description: "List, create, update, or delete custom per-language code templates (B4).",
    inputSchema: {
      type: "object",
      properties: {
        action: { type: "string", enum: ["list", "create", "update", "delete"], default: "list" },
        template_id: { type: "integer", minimum: 1 },
        language: { type: "string", enum: ["python3", "cpp", "java", "rust", "go"] },
        name: { type: "string" },
        source: { type: "string" },
        is_default: { type: "boolean" },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const action = args.action || "list";
      if (action === "list") {
        const q = args.language ? `?language=${enc(args.language)}` : "";
        return (await ojRequest("GET", `/v2/me/templates${q}`)).data;
      }
      if (action === "create") {
        return (
          await ojRequest("POST", "/v2/me/templates", {
            body: {
              language: args.language,
              name: args.name,
              source: args.source,
              is_default: Boolean(args.is_default),
            },
          })
        ).data;
      }
      if (!args.template_id) throw new Error("template_id is required");
      const itemPath = `/v2/me/templates/${enc(args.template_id)}`;
      if (action === "delete") {
        await ojRequest("DELETE", itemPath);
        return { deleted: true, template_id: args.template_id };
      }
      return (
        await ojRequest("PUT", itemPath, {
          body: {
            name: args.name,
            source: args.source,
            is_default: Boolean(args.is_default),
          },
        })
      ).data;
    },
  },
  {
    name: "oj_knowledge_mastery",
    description: "Compute the caller's personal algorithm-tag mastery scores and breakdown (B5).",
    inputSchema: { type: "object", properties: {}, additionalProperties: false },
    handler: async () => (await ojRequest("GET", "/v2/me/mastery")).data,
  },
  {
    name: "oj_notifications_and_messages",
    description: "Inspect or mark read unified notifications, or list/send direct messages (C1).",
    inputSchema: {
      type: "object",
      properties: {
        action: { type: "string", enum: ["list_notifications", "mark_all_read", "list_messages", "send_message"], default: "list_notifications" },
        unread_only: { type: "boolean" },
        peer: { type: "string" },
        recipient_id: { type: "string" },
        body: { type: "string" },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const action = args.action || "list_notifications";
      if (action === "list_notifications") {
        const q = args.unread_only ? "?unread_only=true" : "";
        return (await ojRequest("GET", `/v2/me/notifications${q}`)).data;
      }
      if (action === "mark_all_read") {
        return (await ojRequest("POST", "/v2/me/notifications/read", { body: { all: true } })).data;
      }
      if (action === "list_messages") {
        const q = args.peer ? `?peer=${enc(args.peer)}` : "";
        return (await ojRequest("GET", `/v2/me/messages${q}`)).data;
      }
      return (await ojRequest("POST", "/v2/me/messages", { body: { recipient_id: args.recipient_id, body: args.body } })).data;
    },
  },
  {
    name: "oj_scoped_announcements",
    description: "List, publish, or deactivate class/grade announcements (C2).",
    inputSchema: {
      type: "object",
      properties: {
        action: { type: "string", enum: ["list", "create", "delete"], default: "list" },
        scope_kind: { type: "string", enum: ["class", "grade", "site"] },
        scope_id: { type: "string" },
        title: { type: "string" },
        body: { type: "string" },
        severity: { type: "string", enum: ["info", "warning", "maintenance"] },
        announcement_id: { type: "integer", minimum: 1 },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const action = args.action || "list";
      if (action === "list") return (await ojRequest("GET", "/v2/scoped-announcements")).data;
      if (action === "delete") {
        if (!args.announcement_id) throw new Error("announcement_id is required");
        await ojRequest("DELETE", `/v2/scoped-announcements/${enc(args.announcement_id)}`);
        return { deleted: true };
      }
      return (
        await ojRequest("POST", "/v2/scoped-announcements", {
          body: {
            scope_kind: args.scope_kind,
            scope_id: args.scope_id || "",
            title: args.title,
            body: args.body,
            severity: args.severity || "info",
          },
        })
      ).data;
    },
  },
  {
    name: "oj_study_groups",
    description: "List, create, join, inspect, or add shared problem lists to study groups (C3).",
    inputSchema: {
      type: "object",
      properties: {
        action: { type: "string", enum: ["list", "create", "join", "detail", "create_list"], default: "list" },
        group_id: { type: "string" },
        name: { type: "string" },
        description: { type: "string" },
        invite_code: { type: "string" },
        title: { type: "string" },
        problem_ids: { type: "array", items: { type: "string" } },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const action = args.action || "list";
      if (action === "list") return (await ojRequest("GET", "/v2/groups")).data;
      if (action === "create") {
        return (await ojRequest("POST", "/v2/groups", { body: { name: args.name, description: args.description || "" } })).data;
      }
      if (action === "join") {
        return (await ojRequest("POST", "/v2/groups/join", { body: { invite_code: args.invite_code } })).data;
      }
      if (!args.group_id) throw new Error("group_id is required");
      if (action === "detail") return (await ojRequest("GET", `/v2/groups/${enc(args.group_id)}`)).data;
      return (
        await ojRequest("POST", `/v2/groups/${enc(args.group_id)}/lists`, {
          body: { title: args.title, problem_ids: args.problem_ids || [] },
        })
      ).data;
    },
  },
  {
    name: "oj_follows_and_feed",
    description: "Follow/unfollow users, list followed accounts, or read the public following activity feed (C4).",
    inputSchema: {
      type: "object",
      properties: {
        action: { type: "string", enum: ["feed", "list_following", "follow", "unfollow"], default: "feed" },
        account_id: { type: "string" },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const action = args.action || "feed";
      if (action === "feed") return (await ojRequest("GET", "/v2/me/feed")).data;
      if (action === "list_following") return (await ojRequest("GET", "/v2/me/following")).data;
      if (!args.account_id) throw new Error("account_id is required");
      const method = action === "follow" ? "PUT" : "DELETE";
      return (await ojRequest(method, `/v2/me/following/${enc(args.account_id)}`)).data;
    },
  },
  {
    name: "oj_content_moderation",
    description: "Submit a discussion report or list/resolve moderation reports (teacher/operator) (C5).",
    inputSchema: {
      type: "object",
      properties: {
        action: { type: "string", enum: ["report", "list_reports", "resolve"], default: "list_reports" },
        target_id: { type: "integer", minimum: 1 },
        reason: { type: "string" },
        status: { type: "string", enum: ["open", "all", "hidden", "dismissed"] },
        report_id: { type: "integer", minimum: 1 },
        decision: { type: "string", enum: ["hide", "dismiss"] },
        note: { type: "string" },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const action = args.action || "list_reports";
      if (action === "report") {
        return (
          await ojRequest("POST", "/v2/reports", {
            body: { target_kind: "discussion", target_id: args.target_id, reason: args.reason },
          })
        ).data;
      }
      if (action === "list_reports") {
        const q = args.status ? `?status=${enc(args.status)}` : "";
        return (await ojRequest("GET", `/v2/moderation/reports${q}`)).data;
      }
      if (!args.report_id) throw new Error("report_id is required");
      return (
        await ojRequest("POST", `/v2/moderation/reports/${enc(args.report_id)}/resolve`, {
          body: { action: args.decision, note: args.note || "" },
        })
      ).data;
    },
  },
  {
    name: "oj_contest_teams",
    description: "List, create, join, or leave a contest team before contest start (D1).",
    inputSchema: {
      type: "object",
      required: ["contest_id"],
      properties: {
        contest_id: { type: "string" },
        action: { type: "string", enum: ["list", "create", "join", "leave"], default: "list" },
        name: { type: "string" },
        invite_code: { type: "string" },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const action = args.action || "list";
      const base = `/v2/contests/${enc(args.contest_id)}/teams`;
      if (action === "list") return (await ojRequest("GET", base)).data;
      if (action === "create") return (await ojRequest("POST", base, { body: { name: args.name } })).data;
      if (action === "join") return (await ojRequest("POST", `${base}/join`, { body: { invite_code: args.invite_code } })).data;
      await ojRequest("POST", `${base}/leave`);
      return { left: true, contest_id: args.contest_id };
    },
  },
  {
    name: "oj_contest_scoreboard_replay",
    description: "Fetch chronological scoreboard replay events for an ended and unfrozen/published contest (D3).",
    inputSchema: {
      type: "object",
      required: ["contest_id"],
      properties: { contest_id: { type: "string" } },
      additionalProperties: false,
    },
    handler: async ({ contest_id }) => (await ojRequest("GET", `/v2/contests/${enc(contest_id)}/scoreboard/replay`)).data,
  },
  {
    name: "oj_contest_hacks",
    description: "List hacks, list hackable targets, submit a hack counterexample, or trigger organizer system test rejudge (confirm: true required for rejudge) (D4).",
    inputSchema: {
      type: "object",
      required: ["contest_id"],
      properties: {
        contest_id: { type: "string" },
        action: { type: "string", enum: ["list", "targets", "submit", "rejudge"], default: "list" },
        problem_id: { type: "string" },
        target_submission_id: { type: "string" },
        hack_input: { type: "string" },
        submission_id: { type: "string" },
        confirm: { type: "boolean" },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const action = args.action || "list";
      const base = `/v2/contests/${enc(args.contest_id)}`;
      if (action === "list") return (await ojRequest("GET", `${base}/hacks`)).data;
      if (action === "targets") {
        const q = args.problem_id ? `?problem_id=${enc(args.problem_id)}` : "";
        return (await ojRequest("GET", `${base}/hacks/targets${q}`)).data;
      }
      if (action === "submit") {
        return (
          await ojRequest("POST", `${base}/hacks`, {
            body: { target_submission_id: args.target_submission_id, hack_input: args.hack_input },
          })
        ).data;
      }
      requireConfirm(args, "oj_contest_hacks(rejudge)");
      const body = {};
      if (args.problem_id) body.problem_id = args.problem_id;
      if (args.submission_id) body.submission_id = args.submission_id;
      return (await ojRequest("POST", `${base}/rejudge`, { body })).data;
    },
  },
  {
    name: "oj_contest_appeals",
    description: "List contest grade appeals, file a post-contest appeal, or arbitrate an appeal as organizer (D5).",
    inputSchema: {
      type: "object",
      required: ["contest_id"],
      properties: {
        contest_id: { type: "string" },
        action: { type: "string", enum: ["list", "create", "resolve"], default: "list" },
        submission_id: { type: "string" },
        reason: { type: "string" },
        appeal_id: { type: "integer", minimum: 1 },
        decision: { type: "string", enum: ["upheld", "rejected", "rejudged"] },
        ruling_note: { type: "string" },
        trigger_rejudge: { type: "boolean" },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const action = args.action || "list";
      const base = `/v2/contests/${enc(args.contest_id)}/appeals`;
      if (action === "list") return (await ojRequest("GET", base)).data;
      if (action === "create") {
        return (
          await ojRequest("POST", base, {
            body: { submission_id: args.submission_id, reason: args.reason },
          })
        ).data;
      }
      if (!args.appeal_id) throw new Error("appeal_id is required");
      return (
        await ojRequest("POST", `${base}/${enc(args.appeal_id)}/resolve`, {
          body: {
            decision: args.decision,
            ruling_note: args.ruling_note,
            trigger_rejudge: Boolean(args.trigger_rejudge),
          },
        })
      ).data;
    },
  },
  {
    name: "oj_error_clusters",
    description: "Cluster failing student submissions by verdict, first failing case, normalized compiler signature, and AST similarity for a class assignment or contest problem (E2).",
    inputSchema: {
      type: "object",
      required: ["scope_kind"],
      properties: {
        scope_kind: { type: "string", enum: ["assignment", "contest"] },
        class_id: { type: "string" },
        assignment_id: { type: "string" },
        contest_id: { type: "string" },
        problem_id: { type: "string" },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      if (args.scope_kind === "contest") {
        if (!args.contest_id || !args.problem_id) throw new Error("contest_id and problem_id are required");
        return (await ojRequest("GET", `/v2/contests/${enc(args.contest_id)}/problems/${enc(args.problem_id)}/error-clusters`)).data;
      }
      if (!args.class_id || !args.assignment_id) throw new Error("class_id and assignment_id are required");
      return (await ojRequest("GET", `/v2/classes/${enc(args.class_id)}/assignments/${enc(args.assignment_id)}/error-clusters`)).data;
    },
  },
  {
    name: "oj_generate_review_kit",
    description: "Generate a structured Markdown classroom or contest review-kit lesson sheet from E2 error clusters and reference solutions (with optional AI polish) (E1).",
    inputSchema: {
      type: "object",
      required: ["scope_kind"],
      properties: {
        scope_kind: { type: "string", enum: ["assignment", "contest"] },
        class_id: { type: "string" },
        assignment_id: { type: "string" },
        contest_id: { type: "string" },
        problem_id: { type: "string" },
        use_ai: { type: "boolean", default: false },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      const body = { use_ai: Boolean(args.use_ai) };
      if (args.scope_kind === "contest") {
        if (!args.contest_id || !args.problem_id) throw new Error("contest_id and problem_id are required");
        return (await ojRequest("POST", `/v2/contests/${enc(args.contest_id)}/problems/${enc(args.problem_id)}/review-kit`, { body })).data;
      }
      if (!args.class_id || !args.assignment_id) throw new Error("class_id and assignment_id are required");
      return (await ojRequest("POST", `/v2/classes/${enc(args.class_id)}/assignments/${enc(args.assignment_id)}/review-kit`, { body })).data;
    },
  },
  {
    name: "oj_recommend_next_problems",
    description: "Recommend Top-K unsolved problems targeting the caller's weakest knowledge tags, wrong book, and stretch difficulty (E3).",
    inputSchema: {
      type: "object",
      properties: {
        limit: { type: "integer", minimum: 1, maximum: 20, default: 5 },
      },
      additionalProperties: false,
    },
    handler: async (args) => (await ojRequest("GET", `/v2/me/recommendations${buildQuery(args)}`)).data,
  },
  {
    name: "oj_problem_variants",
    description: "Find deterministic same-topic variant problems in the catalog or (for teachers) generate AI variant drafts saved for review (E4).",
    inputSchema: {
      type: "object",
      required: ["problem_id"],
      properties: {
        problem_id: { type: "string" },
        mode: { type: "string", enum: ["catalog", "teacher_generate"], default: "catalog" },
        limit: { type: "integer", minimum: 1, maximum: 12, default: 5 },
        count: { type: "integer", minimum: 1, maximum: 3, default: 1 },
        target_difficulty: { type: "string" },
        generate_ai_draft: { type: "boolean", default: false },
        save_as_draft: { type: "boolean", default: true },
        extra_requirements: { type: "string" },
      },
      additionalProperties: false,
    },
    handler: async (args) => {
      if (args.mode === "teacher_generate") {
        return (
          await ojRequest("POST", `/v2/teacher/problems/${enc(args.problem_id)}/variants`, {
            body: {
              count: args.count ?? 1,
              target_difficulty: args.target_difficulty,
              generate_ai_draft: Boolean(args.generate_ai_draft),
              save_as_draft: args.save_as_draft !== false,
              extra_requirements: args.extra_requirements,
            },
          })
        ).data;
      }
      return (await ojRequest("GET", `/v2/problems/${enc(args.problem_id)}/variants${buildQuery({ limit: args.limit })}`)).data;
    },
  },
  {
    name: "oj_growth_portfolio",
    description: "Read a student's long-term programming growth portfolio (full metrics for self/instructor, sanitized public view for others) (E5).",
    inputSchema: {
      type: "object",
      required: ["user_id"],
      properties: {
        user_id: { type: "string" },
      },
      additionalProperties: false,
    },
    handler: async ({ user_id }) => (await ojRequest("GET", `/v2/users/${enc(user_id)}/growth-portfolio`)).data,
  },
  {
    name: "oj_ops_status",
    description: "Inspect live judge queue depths, enabled languages, and system error telemetry (requires ops:manage).",
    inputSchema: { type: "object", properties: {}, additionalProperties: false },
    handler: async () => (await ojRequest("GET", "/v2/ops/status")).data,
  },
  {
    name: "oj_list_api_keys_and_audit",
    description: "Inspect caller's scoped API keys (metadata only) and recent API key audit trail (requires read scope).",
    inputSchema: {
      type: "object",
      properties: {
        key_id: { type: "string" },
        limit: { type: "integer", minimum: 1, maximum: 200, default: 25 },
      },
      additionalProperties: false,
    },
    handler: async ({ key_id, limit = 25 }) => {
      const [keys, audit] = await Promise.all([
        ojRequest("GET", "/v2/me/api-keys"),
        ojRequest("GET", `/v2/me/api-keys/audit${buildQuery({ key_id, limit })}`),
      ]);
      return { ...keys.data, audit: audit.data.entries };
    },
  },
];

const TOOL_MAP = new Map(TOOLS.map((t) => [t.name, t]));

const RESOURCES = [
  {
    uri: "codenexus://openapi",
    name: "CodeNexus OpenAPI 3.1 Specification",
    description: "Complete HTTP API schema for CodeNexus V2.",
    mimeType: "application/yaml",
    filePath: path.join(REPO_ROOT, "docs/openapi.yaml"),
  },
  {
    uri: "codenexus://ai-integration-guide",
    name: "CodeNexus AI & MCP Integration Guide",
    description: "Scoped API keys, built-in AI config, and MCP workflow documentation.",
    mimeType: "text/markdown",
    filePath: path.join(REPO_ROOT, "docs/ai-integration.md"),
  },
];

// ─── JSON-RPC 2.0 Stdio Framing (NDJSON + Content-Length auto-detect) ───────
let useContentLengthFraming = false;

function sendMessage(msg) {
  const json = JSON.stringify(msg);
  if (useContentLengthFraming) {
    const bytes = Buffer.byteLength(json, "utf8");
    process.stdout.write(`Content-Length: ${bytes}\r\n\r\n${json}`);
  } else {
    process.stdout.write(`${json}\n`);
  }
}

async function handleRequest(msg) {
  if (!msg || typeof msg !== "object" || Array.isArray(msg)) {
    sendMessage({
      jsonrpc: "2.0",
      id: null,
      error: { code: -32600, message: "Invalid Request: expected JSON object" },
    });
    return;
  }
  const { id, method, params = {} } = msg;
  const hasId = id !== undefined && id !== null;
  if (typeof method !== "string" || !method) {
    if (hasId) {
      sendMessage({
        jsonrpc: "2.0",
        id,
        error: { code: -32600, message: "Invalid Request: method must be a non-empty string" },
      });
    }
    return;
  }

  if (method === "notifications/initialized" || method === "notifications/cancelled") {
    return;
  }

  try {
    if (method === "initialize") {
      const clientVersion = params?.protocolVersion || "2024-11-05";
      if (hasId) {
        sendMessage({
          jsonrpc: "2.0",
          id,
          result: {
            protocolVersion: clientVersion,
            capabilities: { tools: {}, resources: {} },
            serverInfo: { name: "codenexus-mcp", version: "2.0.2" },
          },
        });
      }
      return;
    }

    if (method === "ping") {
      if (hasId) sendMessage({ jsonrpc: "2.0", id, result: {} });
      return;
    }

    if (method === "tools/list") {
      if (hasId) {
        sendMessage({
          jsonrpc: "2.0",
          id,
          result: {
            tools: TOOLS.map(({ name, description, inputSchema }) => ({
              name,
              description,
              inputSchema,
            })),
          },
        });
      }
      return;
    }

    if (method === "tools/call") {
      const tool = TOOL_MAP.get(params?.name);
      if (!tool) {
        if (hasId) {
          sendMessage({
            jsonrpc: "2.0",
            id,
            error: { code: -32602, message: `Unknown tool: ${params?.name}` },
          });
        }
        return;
      }
      try {
        const result = await tool.handler(params?.arguments || {});
        if (hasId) {
          sendMessage({
            jsonrpc: "2.0",
            id,
            result: {
              content: [{ type: "text", text: JSON.stringify(result, null, 2) }],
              isError: false,
            },
          });
        }
      } catch (err) {
        if (hasId) {
          sendMessage({
            jsonrpc: "2.0",
            id,
            result: {
              content: [{ type: "text", text: String(err?.message || err) }],
              isError: true,
            },
          });
        }
      }
      return;
    }

    if (method === "resources/list") {
      if (hasId) {
        sendMessage({
          jsonrpc: "2.0",
          id,
          result: {
            resources: RESOURCES.map(({ uri, name, description, mimeType }) => ({
              uri,
              name,
              description,
              mimeType,
            })),
          },
        });
      }
      return;
    }

    if (method === "resources/read") {
      const res = RESOURCES.find((r) => r.uri === params?.uri);
      if (!res) {
        if (hasId) {
          sendMessage({
            jsonrpc: "2.0",
            id,
            error: { code: -32602, message: `Unknown resource URI: ${params?.uri}` },
          });
        }
        return;
      }
      const text = fs.existsSync(res.filePath)
        ? fs.readFileSync(res.filePath, "utf8")
        : `Resource file not bundled in standalone package (${res.uri}). Clone the CodeNexus repository to inspect ${path.basename(res.filePath)}.`;
      if (hasId) {
        sendMessage({
          jsonrpc: "2.0",
          id,
          result: { contents: [{ uri: res.uri, mimeType: res.mimeType, text }] },
        });
      }
      return;
    }

    if (hasId) {
      sendMessage({
        jsonrpc: "2.0",
        id,
        error: { code: -32601, message: `Method not found: ${method}` },
      });
    }
  } catch (err) {
    if (hasId) {
      sendMessage({
        jsonrpc: "2.0",
        id,
        error: { code: -32603, message: String(err?.message || err) },
      });
    }
  }
}

let buffer = Buffer.alloc(0);
let dispatchChain = Promise.resolve();

function enqueueJson(raw) {
  dispatchChain = dispatchChain
    .then(async () => {
      let parsed;
      try {
        parsed = JSON.parse(raw);
      } catch (err) {
        sendMessage({ jsonrpc: "2.0", id: null, error: { code: -32700, message: String(err.message) } });
        return;
      }
      await handleRequest(parsed);
    })
    .catch((err) => {
      sendMessage({ jsonrpc: "2.0", id: null, error: { code: -32603, message: String(err?.message || err) } });
    });
}

function drainBuffer() {
  if (buffer.length > MAX_STDIO_BUFFER_BYTES) {
    buffer = Buffer.alloc(0);
    sendMessage({ jsonrpc: "2.0", id: null, error: { code: -32600, message: "Request frame exceeded 4 MiB limit" } });
    return;
  }
  while (buffer.length > 0) {
    // Strip leading whitespace/newlines
    let start = 0;
    while (start < buffer.length && (buffer[start] === 0x20 || buffer[start] === 0x09 || buffer[start] === 0x0d || buffer[start] === 0x0a)) {
      start++;
    }
    if (start > 0) buffer = buffer.subarray(start);
    if (buffer.length === 0) break;

    // Detect Content-Length header vs newline-delimited JSON
    const startsWithHeader = buffer.subarray(0, 15).toString("ascii").toLowerCase().startsWith("content-length:");
    if (startsWithHeader) {
      const headerEnd = buffer.indexOf("\r\n\r\n");
      if (headerEnd === -1) break;
      const headerText = buffer.subarray(0, headerEnd).toString("ascii");
      const match = /Content-Length:\s*(\d+)/i.exec(headerText);
      if (!match) {
        buffer = buffer.subarray(headerEnd + 4);
        continue;
      }
      const len = Number(match[1]);
      if (!Number.isFinite(len) || len < 0 || len > MAX_STDIO_BUFFER_BYTES) {
        buffer = buffer.subarray(headerEnd + 4);
        sendMessage({ jsonrpc: "2.0", id: null, error: { code: -32600, message: "Invalid Content-Length" } });
        continue;
      }
      const bodyStart = headerEnd + 4;
      if (buffer.length < bodyStart + len) break;
      useContentLengthFraming = true;
      const raw = buffer.subarray(bodyStart, bodyStart + len).toString("utf8");
      buffer = buffer.subarray(bodyStart + len);
      enqueueJson(raw);
    } else {
      const nl = buffer.indexOf(0x0a);
      if (nl === -1) break;
      const raw = buffer.subarray(0, nl).toString("utf8").trim();
      buffer = buffer.subarray(nl + 1);
      if (!raw) continue;
      enqueueJson(raw);
    }
  }
}

process.stdin.on("data", (chunk) => {
  buffer = Buffer.concat([buffer, chunk]);
  drainBuffer();
});

process.stdin.on("end", () => {
  // Flush trailing JSON line without final newline if any
  const tail = buffer.toString("utf8").trim();
  if (tail.startsWith("{")) {
    try {
      handleRequest(JSON.parse(tail));
    } catch {
      // ignore
    }
  }
});
