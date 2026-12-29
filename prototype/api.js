// CodeNexus V2 Same-Origin Browser HTTP API Client
// Zero-dependency ES module aligned verbatim with docs/openapi.yaml,
// docs/backend-api.md, docs/rankings.md, and docs/multi-assignments.md.

const DEFAULT_POLL_INTERVAL_MS = 350;
const DEFAULT_POLL_MAX_INTERVAL_MS = 2400;
const DEFAULT_POLL_BACKOFF_FACTOR = 1.45;
const DEFAULT_POLL_MAX_ATTEMPTS = 60;
const DEFAULT_READ_CACHE_TTL_MS = 4000;
const DEFAULT_FETCH_TIMEOUT_MS = 25000;
const MAX_READ_CACHE_ENTRIES = 128;

const UNCACHEABLE_GET_PATTERNS = [
  /\/status(?:$|\?)/,
  /\/stream(?:$|\?)/,
  /\/sample-runs\//,
  /^\/healthz(?:$|\?)/,
  /^\/v2\/browser\/bootstrap(?:$|\?)/,
];

const getCache = new Map();
const inFlightGets = new Map();
let cacheEpoch = 0;

function isCacheableGetPath(path) {
  return !UNCACHEABLE_GET_PATTERNS.some((re) => re.test(path));
}

function cloneCachedValue(value) {
  if (value === null || value === undefined || typeof value !== "object") {
    return value;
  }
  if (typeof globalThis.structuredClone === "function") {
    try {
      return globalThis.structuredClone(value);
    } catch {
      // Fallback to JSON clone below
    }
  }
  try {
    return JSON.parse(JSON.stringify(value));
  } catch {
    return value;
  }
}

/**
 * Clear all cached GET responses and in-flight deduplication entries.
 * Must be called on authentication state changes (login/logout/account switch).
 */
export function clearApiCache() {
  cacheEpoch += 1;
  getCache.clear();
  inFlightGets.clear();
}

/**
 * Validate a URL against a strict protocol allowlist.
 * Allows only relative `#...`, same-origin relative `/...` (not `//...`), `http:`, and `https:`.
 * Blocks `javascript:`, `data:`, `vbscript:`, protocol-relative `//`, and control characters.
 * @param {string | null | undefined} rawUrl
 * @param {string} [fallback="#"]
 * @returns {string}
 */
export function sanitizeUrl(rawUrl, fallback = "#") {
  const s = String(rawUrl ?? "").trim();
  if (!s) return fallback;
  // Reject ASCII control characters (prevents `java\tscript:` / `\x00` obfuscation)
  if (/[\x00-\x1f\x7f]/.test(s)) return fallback;
  if (s.startsWith("#")) return s;
  if (s.startsWith("/") && !s.startsWith("//")) return s;
  const schemeMatch = /^([A-Za-z][A-Za-z0-9+.-]*):/.exec(s);
  if (!schemeMatch) return fallback;
  const scheme = schemeMatch[1].toLowerCase();
  if (scheme === "http" || scheme === "https") {
    return s;
  }
  return fallback;
}

/**
 * Generate a cryptographically strong integer in [min, maxExclusive) using
 * crypto.getRandomValues (available in Chrome 109+ even on plain LAN HTTP),
 * falling back to Math.random only when Web Crypto is unavailable.
 * @param {number} min
 * @param {number} maxExclusive
 * @returns {number}
 */
export function secureRandomInt(min, maxExclusive) {
  const lo = Math.ceil(Number(min) || 0);
  const hi = Math.floor(Number(maxExclusive) || lo + 1);
  const range = hi - lo;
  if (range <= 1) return lo;
  try {
    if (typeof globalThis.crypto?.getRandomValues === "function") {
      const buf = new Uint32Array(1);
      const maxUnbiased = Math.floor(0x100000000 / range) * range;
      let val = 0;
      do {
        globalThis.crypto.getRandomValues(buf);
        val = buf[0];
      } while (val >= maxUnbiased);
      return lo + (val % range);
    }
  } catch {
    // Fall through to Math.random fallback.
  }
  return lo + Math.floor(Math.random() * range);
}

/**
 * Map HTTP status / gateway error code to a crisp, terse Chinese OJ message.
 * @param {number} status
 * @param {string | null} code
 * @param {number | string | null} retryAfter
 * @returns {string}
 */
export function mapApiErrorMessage(status, code = null, retryAfter = null) {
  if (status === 0) {
    return "网络连接失败，请检查服务是否可用";
  }
  const codeMessages = {
    same_correction_revision: "目标判题版本必须与原判题版本不同",
    invalid_request_key: "请求幂等键格式无效",
    correction_key_conflict: "该幂等键已被其他参数占用，请更换或留空自动生成",
    roster_source_missing: "未找到前置年级名册（请先初始化高一，再分班升入高二，或升入高三）",
    roster_already_published: "目标学年年级的名册已发布，不可重复覆盖",
    roster_transition_required: "请通过分班重组（高一→高二）或升年级指派（高二→高三）完成升级",
    roster_student_in_other_grade: "部分学生已存在于其他年级名册中，不能重复编入",
    roster_invalid_class_label: "班号格式不合法：高一请使用数字班号（如 1、2），高二/高三分班请使用字母+数字（如 A1、B1）",
    roster_invalid_transition: "年级流转不合法：分班重组适用于高一(10)→高二(11)，升年级指派适用于高二(11)→高三(12)",
    roster_duplicate_student: "同一名册中存在重复的学生账号，请检查各班名单",
    roster_duplicate_class: "存在重复的班号，请确保每个班级班号唯一",
    roster_invalid_members: "学生或教师账号不存在、未启用或角色不匹配，且重组须包含原年级全部学生",
    roster_validation_failed: "名册校验未通过，请确认学生集合完整且班号符合年级规范",
    editorial_requires_solve: "需先在公开题库通过本题，方可发布题解（普通讨论不限）",
    contest_ai_disabled: "正式比赛期间已禁用辅助提示",
    language_disabled: "当前评测环境未启用所选语言",
    password_change_required: "首次登录须先修改初始密码",
    wrong_current_password: "当前密码不正确，请重试",
    invalid_password: "新密码长度须在 8 到 1024 字节之间",
    cannot_modify_self: "不能禁用或降级当前登录的运维账号",
    invalid_announcement: "请填写有效的公告标题、正文与级别",
    invalid_annotation: "批注行号或评语内容无效",
    invalid_revision: "订正指令或复核结论无效",
    invalid_extension: "延期截止时间或说明格式无效",
    extension_must_exceed_deadline: "延期截止时间必须晚于作业原截止时间",
    invalid_appeal: "请填写有效的成绩申诉说明",
    invalid_appeal_resolution: "申诉裁决状态或改分数值无效（须为 0–100）",
    appeal_already_resolved: "该成绩申诉已结案，不可重复裁决",
    invalid_tier: "分层标识无效，仅支持 foundation / standard / advanced",
    invalid_tier_entry: "分层名单中包含不在本班名册中的学生或无效分层",
    invalid_wrong_book_filter: "错题本筛选参数无效",
    invalid_wrong_book_notes: "错题笔记过长或包含非法字符（最多 4000 字）",
    invalid_wrong_book_action: "错题复习操作类型无效",
    invalid_code_draft: "云端草稿参数无效或代码超过 64 KiB 上限",
    invalid_draft_scope: "草稿作用域标识无效",
    invalid_code_template: "模板名称或代码内容无效（最长 32 KiB）",
    template_limit_exceeded: "个人代码模板数量已达上限（最多 50 个）",
    invalid_direct_message: "私信对象无效（不能给自己发私信）或正文超过 2000 字",
    invalid_grade_scope: "年级公告范围格式无效，须为 学校ID:学年:年级",
    invalid_group: "小组名称或简介格式无效",
    group_limit_exceeded: "个人创建的学习小组数量已达上限（最多 20 个）",
    invalid_invite_code: "小组邀请码格式无效",
    invalid_group_list: "共享题单标题或题号列表无效",
    invalid_group_list_problems: "共享题单中包含不存在或未公开的题号",
    owner_cannot_leave_nonempty_group: "小组尚有其他成员，组长无法直接退出",
    cannot_follow_target: "无法关注自己或目标账号无效",
    invalid_report: "请填写有效的举报理由",
    report_already_open: "你已举报过该条内容，请等待审核处理",
    invalid_moderation_action: "审核动作或备注无效",
    report_already_resolved: "该举报已处理完毕，不可重复操作",
    invalid_team_name: "队伍名称无效（1–80 个字符）",
    teams_not_enabled: "本场竞赛未开启团队赛模式",
    team_roster_locked: "比赛已开始，队伍成员名单已锁定",
    registration_unavailable: "当前不在报名窗口内或无本场参赛资格",
    already_in_team: "你已加入本场竞赛的其他队伍",
    team_name_taken: "本场竞赛中已存在同名队伍",
    team_full: "该队伍人数已满",
    replay_not_available: "榜单回放仅在比赛结束且已解封/公布成绩后开放",
    oi_results_hidden: "OI 赛制成绩尚未统一公布",
    hacks_disabled: "本场竞赛未开启 Hack 机制",
    contest_not_started: "比赛尚未开始",
    contest_not_ended: "比赛尚未结束，赛后方可发起成绩申诉",
    target_not_accepted: "仅可对已通过（AC）的正式提交发起 Hack",
    cannot_hack_own_submission: "不能对自己或本队的提交发起 Hack",
    no_reference_solution: "该题尚未配置官方参考解，暂无法校验 Hack 反例",
    invalid_hack_input: "反例输入不能为空且须小于 256 KiB",
    invalid_appeal_input: "请填写有效的申诉提交编号与理由",
    appeal_already_open: "该提交已有待处理的申诉记录",
  };
  if (code && codeMessages[code]) {
    return codeMessages[code];
  }
  switch (status) {
    case 400:
      return "请求参数无效，请检查输入内容";
    case 401:
      return "未登录或会话已失效，请重新登录";
    case 403:
      return "权限不足或同源校验未通过";
    case 404:
      return "目标资源不存在或当前无权访问";
    case 405:
      return "当前路由不支持该请求方法";
    case 408:
      return "请求超时，请稍后重试";
    case 409:
      if (code === "deadline_passed") {
        return "作业已过截止时间，且不允许补交";
      }
      if (code === "revision_changed") {
        return "题目评测版本已变更，请刷新后重试";
      }
      return "操作冲突，目标已存在或与原幂等请求不一致";
    case 413:
      return "请求体或源码体积超出限制";
    case 415:
      return "请求头 Content-Type 必须为 application/json";
    case 422:
      if (code === "language_disabled") {
        return "所选编程语言当前未开放提交";
      }
      return "当前语言或提交配置不可用";
    case 429:
      if (retryAfter !== null && retryAfter !== undefined && retryAfter !== "") {
        return `请求过于频繁，请在 ${retryAfter} 秒后重试`;
      }
      return "请求过于频繁、已达调用额度上限，或已有试跑正在执行，请稍后再试";
    case 502:
      return "上游服务返回异常响应，请稍后重试";
    case 503:
      return "当前功能对应的服务暂不可用或已关闭，请稍后重试";
    default:
      if (status >= 500) {
        return `服务内部异常（HTTP ${status}）`;
      }
      return `请求失败（HTTP ${status}）`;
  }
}

export class ApiError extends Error {
  /**
   * @param {{
   *   status: number,
   *   code?: string | null,
   *   requestId?: string | null,
   *   retryAfter?: number | string | null,
   *   body?: string,
   *   userMessage?: string,
   *   cause?: unknown,
   * }} info
   */
  constructor({
    status,
    code = null,
    requestId = null,
    retryAfter = null,
    body = "",
    userMessage,
    cause,
  }) {
    const resolvedMessage = userMessage || mapApiErrorMessage(status, code, retryAfter);
    super(resolvedMessage, cause !== undefined ? { cause } : undefined);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
    this.requestId = requestId;
    this.retryAfter = retryAfter;
    this.body = body;
    this.userMessage = resolvedMessage;
  }
}

function seg(value) {
  return encodeURIComponent(String(value));
}

function withQuery(path, params) {
  if (!params || typeof params !== "object") return path;
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) {
    if (value === undefined || value === null || value === "") continue;
    search.set(key, String(value));
  }
  const qs = search.toString();
  return qs ? `${path}?${qs}` : path;
}

function parseRetryAfter(headerValue) {
  if (headerValue == null) return null;
  const trimmed = String(headerValue).trim();
  if (!trimmed) return null;
  if (/^\d+$/.test(trimmed)) return Number(trimmed);
  return trimmed;
}

async function buildApiError(response) {
  const body = await response.text().catch(() => "");
  let parsed = null;
  const contentType = response.headers.get("Content-Type") || "";
  if (body && (contentType.includes("application/json") || body.trimStart().startsWith("{"))) {
    try {
      parsed = JSON.parse(body);
    } catch {
      parsed = null;
    }
  }
  const code = parsed && typeof parsed === "object"
    ? (parsed.error ?? parsed.outcome ?? null)
    : null;
  const requestId = (parsed && typeof parsed === "object" && parsed.request_id)
    || response.headers.get("x-request-id")
    || null;
  const retryAfter = parseRetryAfter(response.headers.get("Retry-After"));
  return new ApiError({
    status: response.status,
    code,
    requestId,
    retryAfter,
    body,
  });
}

function isAbortError(err) {
  return Boolean(err && typeof err === "object" && err.name === "AbortError");
}

/**
 * Generate an idempotent request key matching ^[A-Za-z0-9._-]{1,128}$.
 * Safe in plain LAN HTTP (insecure context where crypto.randomUUID is undefined)
 * and Chrome 109+.
 * @returns {string}
 */
export function createRequestId() {
  try {
    if (typeof globalThis.crypto?.randomUUID === "function") {
      return globalThis.crypto.randomUUID();
    }
  } catch {
    // Fall through to getRandomValues / Math.random in restricted contexts.
  }
  try {
    if (typeof globalThis.crypto?.getRandomValues === "function") {
      const bytes = new Uint8Array(16);
      globalThis.crypto.getRandomValues(bytes);
      bytes[6] = (bytes[6] & 0x0f) | 0x40;
      bytes[8] = (bytes[8] & 0x3f) | 0x80;
      const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
      return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
    }
  } catch {
    // Fall through to Math.random fallback.
  }
  const partA = Math.random().toString(36).slice(2, 10);
  const partB = Math.random().toString(36).slice(2, 10);
  return `req-${Date.now().toString(36)}-${partA}${partB}`;
}

/**
 * Core same-origin JSON HTTP helper. Always uses relative URLs and credentials: "same-origin".
 * Deduplicates concurrent identical GETs and caches safe GET responses briefly (invalidated on mutations).
 * @param {string} path
 * @param {{ method?: string, json?: unknown, headers?: Record<string, string>, signal?: AbortSignal, cache?: boolean, cacheTtlMs?: number }} [options]
 * @returns {Promise<any>}
 */
export async function api(path, { method = "GET", json, headers = {}, signal, timeoutMs = DEFAULT_FETCH_TIMEOUT_MS, cache = true, cacheTtlMs = DEFAULT_READ_CACHE_TTL_MS } = {}) {
  const normalizedMethod = String(method || "GET").toUpperCase();
  const safePath = String(path ?? "");
  if (!safePath.startsWith("/") || safePath.startsWith("//") || /[\x00-\x1f\x7f]/.test(safePath)) {
    throw new ApiError({
      status: 400,
      code: "invalid_same_origin_path",
      userMessage: "非法请求路径（仅允许同源相对路径）",
    });
  }

  const isMutation = normalizedMethod !== "GET" && normalizedMethod !== "HEAD";
  if (isMutation) {
    // Bump cacheEpoch & clear inFlightGets so pre-mutation GETs settling late cannot re-poison cache.
    cacheEpoch += 1;
    getCache.clear();
    inFlightGets.clear();
  }

  const requestEpoch = cacheEpoch;
  const canCache = normalizedMethod === "GET" && cache !== false && !signal && Object.keys(headers).length === 0 && isCacheableGetPath(safePath);
  if (canCache) {
    const cached = getCache.get(safePath);
    if (cached && cached.expiresAt > Date.now()) {
      return cloneCachedValue(cached.value);
    }
    if (cached) {
      getCache.delete(safePath);
    }
    const existing = inFlightGets.get(safePath);
    if (existing) {
      return cloneCachedValue(await existing);
    }
  }

  const execute = async () => {
    const reqHeaders = {
      ...(json === undefined ? {} : { "Content-Type": "application/json" }),
      ...headers,
    };
    const effectiveTimeout = Number(timeoutMs) > 0 ? Number(timeoutMs) : 0;
    const ctrl = effectiveTimeout && typeof AbortController === "function" ? new AbortController() : null;
    let timedOut = false;
    let timerId = null;
    const onParentAbort = () => ctrl?.abort(signal?.reason);
    if (ctrl) {
      if (signal?.aborted) {
        ctrl.abort(signal.reason);
      } else if (signal) {
        signal.addEventListener("abort", onParentAbort, { once: true });
      }
      timerId = setTimeout(() => {
        timedOut = true;
        ctrl.abort();
      }, effectiveTimeout);
    }
    let response;
    try {
      response = await fetch(safePath, {
        method: normalizedMethod,
        credentials: "same-origin",
        headers: reqHeaders,
        body: json === undefined ? undefined : JSON.stringify(json),
        signal: ctrl ? ctrl.signal : signal,
      });
    } catch (err) {
      if (timedOut) {
        throw new ApiError({
          status: 408,
          code: "request_timeout",
          userMessage: "请求超时，请检查网络或稍后重试",
          cause: err,
        });
      }
      if (isAbortError(err)) throw err;
      throw new ApiError({
        status: 0,
        code: "network_error",
        requestId: null,
        retryAfter: null,
        body: "",
        cause: err,
      });
    } finally {
      if (timerId !== null) clearTimeout(timerId);
      if (ctrl && signal) signal.removeEventListener("abort", onParentAbort);
    }

    if (!response.ok) {
      throw await buildApiError(response);
    }

    if (response.status === 204) {
      return undefined;
    }

    const contentType = response.headers.get("Content-Type") || "";
    const text = await response.text();
    if (!text) {
      return undefined;
    }
    if (contentType.includes("application/json") || text.trimStart().startsWith("{") || text.trimStart().startsWith("[")) {
      return JSON.parse(text);
    }
    return text;
  };

  if (!canCache) {
    return execute();
  }

  const promise = execute()
    .then((result) => {
      if (cacheTtlMs > 0 && requestEpoch === cacheEpoch) {
        if (getCache.size >= MAX_READ_CACHE_ENTRIES) {
          const oldestKey = getCache.keys().next().value;
          if (oldestKey !== undefined) getCache.delete(oldestKey);
        }
        getCache.set(safePath, {
          value: cloneCachedValue(result),
          expiresAt: Date.now() + cacheTtlMs,
        });
      }
      return result;
    })
    .finally(() => {
      if (inFlightGets.get(safePath) === promise) {
        inFlightGets.delete(safePath);
      }
    });

  inFlightGets.set(safePath, promise);
  return cloneCachedValue(await promise);
}

/**
 * Probe whether same-origin codenexus-web backend is live.
 * Returns { online: true, bootstrap } on HTTP 200 JSON bootstrap.
 * Returns { online: false, bootstrap: null } ONLY when HTTP 404, non-JSON static fallback,
 * or network failure indicates static-file preview mode without codenexus-web.
 * Rethrows real backend errors (e.g. 429/500/503) and AbortError.
 * @param {{ signal?: AbortSignal }} [options]
 * @returns {Promise<{ online: boolean, bootstrap: { viewer: { id: string, role: "student" | "teacher" } | null, entries: string[] } | null }>}
 */
export async function probeBackend({ signal } = {}) {
  let response;
  try {
    response = await fetch("/v2/browser/bootstrap", {
      method: "GET",
      credentials: "same-origin",
      headers: { Accept: "application/json" },
      signal,
    });
  } catch (err) {
    if (isAbortError(err)) throw err;
    return { online: false, bootstrap: null };
  }

  if (response.status === 404) {
    return { online: false, bootstrap: null };
  }

  if (!response.ok) {
    throw await buildApiError(response);
  }

  const contentType = response.headers.get("Content-Type") || "";
  if (!contentType.includes("application/json")) {
    // Guard against static SPA servers returning index.html with 200 OK
    return { online: false, bootstrap: null };
  }

  let bootstrap;
  try {
    bootstrap = await response.json();
  } catch {
    return { online: false, bootstrap: null };
  }

  if (!bootstrap || typeof bootstrap !== "object" || !Array.isArray(bootstrap.entries)) {
    return { online: false, bootstrap: null };
  }

  return { online: true, bootstrap };
}

// ============================================================================
// Health & Browser Session (/healthz, /v2/browser/*)
// ============================================================================

export function checkHealth(opts = {}) {
  return api("/healthz", { signal: opts.signal });
}

export function getBootstrap(opts = {}) {
  return api("/v2/browser/bootstrap", { signal: opts.signal });
}

export function registerStudent(id, password, opts = {}) {
  return api("/v2/browser/students", {
    method: "POST",
    json: { id, password },
    signal: opts.signal,
  });
}

export function loginSession(id, password, opts = {}) {
  return api("/v2/browser/session", {
    method: "POST",
    json: { id, password },
    signal: opts.signal,
  });
}

export function logoutSession(opts = {}) {
  return api("/v2/browser/session", {
    method: "DELETE",
    signal: opts.signal,
  });
}

// ============================================================================
// Catalog, Languages, Profile, Submissions, Favorites & Problem Lists
// ============================================================================

/**
 * GET /v2/problems
 * @param {{ limit?: number, id?: string, title?: string, q?: string, tag?: string, difficulty?: string, progress?: "unattempted"|"attempted"|"solved", solved?: boolean, after?: string }} [params]
 */
export function listPublicProblems(params = {}, opts = {}) {
  const query = {
    limit: params.limit,
    id: params.id,
    title: params.title,
    q: params.q,
    tag: params.tag,
    difficulty: params.difficulty,
    after: params.after,
  };
  // OpenAPI requires supplying at most one of `progress` and `solved`.
  if (params.progress) {
    query.progress = params.progress;
  } else if (params.solved !== undefined && params.solved !== null && params.solved !== "") {
    query.solved = params.solved;
  }
  return api(withQuery("/v2/problems", query), { signal: opts.signal });
}

export function getPublicProblem(problemId, opts = {}) {
  return api(`/v2/problems/${seg(problemId)}`, { signal: opts.signal });
}

export function getEnabledLanguages(opts = {}) {
  return api("/v2/judge/languages", { signal: opts.signal });
}

export function getMyProfile(opts = {}) {
  return api("/v2/me/profile", { signal: opts.signal });
}

/**
 * GET /v2/me/submissions
 * @param {{ limit?: number, before?: string }} [params]
 */
export function listMySubmissions(params = {}, opts = {}) {
  return api(
    withQuery("/v2/me/submissions", { limit: params.limit, before: params.before }),
    { signal: opts.signal },
  );
}

/**
 * GET /v2/me/legacy-submissions
 * @param {{ instance: string, before?: number, limit?: number }} params
 */
export function listMyLegacySubmissions(params, opts = {}) {
  return api(
    withQuery("/v2/me/legacy-submissions", {
      instance: params?.instance,
      before: params?.before,
      limit: params?.limit,
    }),
    { signal: opts.signal },
  );
}

export function listFavorites(params = {}, opts = {}) {
  return api(
    withQuery("/v2/me/favorites", { after: params.after, limit: params.limit }),
    { signal: opts.signal },
  );
}

export function addFavorite(problemId, opts = {}) {
  return api(`/v2/me/favorites/${seg(problemId)}`, {
    method: "PUT",
    signal: opts.signal,
  });
}

export function removeFavorite(problemId, opts = {}) {
  return api(`/v2/me/favorites/${seg(problemId)}`, {
    method: "DELETE",
    signal: opts.signal,
  });
}

export function listProblemLists(params = {}, opts = {}) {
  return api(
    withQuery("/v2/me/problem-lists", { after: params.after, limit: params.limit }),
    { signal: opts.signal },
  );
}

export function createProblemList(key, title, opts = {}) {
  return api("/v2/me/problem-lists", {
    method: "POST",
    json: { key, title },
    signal: opts.signal,
  });
}

export function renameProblemList(key, title, opts = {}) {
  return api(`/v2/me/problem-lists/${seg(key)}`, {
    method: "PUT",
    json: { title },
    signal: opts.signal,
  });
}

export function deleteProblemList(key, opts = {}) {
  return api(`/v2/me/problem-lists/${seg(key)}`, {
    method: "DELETE",
    signal: opts.signal,
  });
}

export function listProblemListProblems(key, params = {}, opts = {}) {
  return api(
    withQuery(`/v2/me/problem-lists/${seg(key)}/problems`, {
      after: params.after,
      limit: params.limit,
    }),
    { signal: opts.signal },
  );
}

export function addProblemToList(key, problemId, opts = {}) {
  return api(`/v2/me/problem-lists/${seg(key)}/problems/${seg(problemId)}`, {
    method: "PUT",
    signal: opts.signal,
  });
}

export function removeProblemFromList(key, problemId, opts = {}) {
  return api(`/v2/me/problem-lists/${seg(key)}/problems/${seg(problemId)}`, {
    method: "DELETE",
    signal: opts.signal,
  });
}

// ============================================================================
// Scoped AI API Keys & Audit Log + Built-in AI Endpoints
// ============================================================================

export function listApiKeys(opts = {}) {
  return api("/v2/me/api-keys", { signal: opts.signal });
}

export function createApiKey({ name, scopes, expires_in_days }, opts = {}) {
  const payload = { name, scopes };
  if (expires_in_days !== null && expires_in_days !== undefined && expires_in_days !== "") {
    payload.expires_in_days = Number(expires_in_days);
  }
  return api("/v2/me/api-keys", {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export function revokeApiKey(keyId, opts = {}) {
  return api(`/v2/me/api-keys/${seg(keyId)}`, {
    method: "DELETE",
    signal: opts.signal,
  });
}

export function listApiKeyAudit(params = {}, opts = {}) {
  return api(
    withQuery("/v2/me/api-keys/audit", {
      key_id: params.key_id,
      limit: params.limit,
    }),
    { signal: opts.signal },
  );
}

export function getAiStatus(opts = {}) {
  return api("/v2/ai/status", { signal: opts.signal });
}

export function generateAiProblemDraft(payload, opts = {}) {
  return api("/v2/teacher/ai/problem-draft", {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export function allocateProblemIds({ prefix = "P", count = 1 } = {}, opts = {}) {
  return api("/v2/teacher/problems/allocate-id", {
    method: "POST",
    json: { prefix, count },
    signal: opts.signal,
  });
}

export function requestAiHint(payload, opts = {}) {
  return api("/v2/ai/hint", {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

// ============================================================================
// IDE Sample Runs & Formal Practice Submissions
// ============================================================================

/**
 * POST /v2/sample-runs
 * @param {{
 *   scope?: { kind: "practice" } | { kind: "assignment", class_id: string, assignment_id: string } | { kind: "contest", contest_id: string },
 *   problem_id: string,
 *   revision: string,
 *   sample_id: string,
 *   language: "python3" | "cpp",
 *   source: string,
 * }} payload
 */
export function runSample(
  {
    scope = { kind: "practice" },
    problem_id,
    revision,
    sample_id,
    custom_input,
    custom_expected,
    language,
    source,
  },
  opts = {},
) {
  const payload = { scope, problem_id, revision, language, source };
  if (custom_input !== undefined && custom_input !== null) {
    payload.custom_input = custom_input;
    if (custom_expected !== undefined && custom_expected !== null && custom_expected !== "") {
      payload.custom_expected = custom_expected;
    }
  } else {
    payload.sample_id = sample_id;
  }
  return api("/v2/sample-runs", {
    method: "POST",
    timeoutMs: opts.timeoutMs ?? 90000,
    json: payload,
    signal: opts.signal,
  });
}

export function getSampleRun(jobId, opts = {}) {
  return api(`/v2/sample-runs/${seg(jobId)}`, { signal: opts.signal });
}

/**
 * POST /v2/practice/submissions
 * @param {{ problem_id: string, revision: string, language: "python3" | "cpp", source: string, request_id?: string }} payload
 */
export function submitPractice(
  { problem_id, revision, language, source, request_id },
  opts = {},
) {
  return api("/v2/practice/submissions", {
    method: "POST",
    json: {
      problem_id,
      revision,
      language,
      source,
      request_id: request_id || createRequestId(),
    },
    signal: opts.signal,
  });
}

export function getSubmissionStatus(id, opts = {}) {
  return api(`/v2/submissions/${seg(id)}/status`, { signal: opts.signal });
}

export async function getSubmissionDetails(id, opts = {}) {
  try {
    return await api(`/v2/submissions/${seg(id)}/details`, { signal: opts.signal });
  } catch (err) {
    if (err instanceof ApiError && err.status === 404) {
      return null;
    }
    throw err;
  }
}

export function getSubmissionSource(id, opts = {}) {
  return api(`/v2/submissions/${seg(id)}/source`, { signal: opts.signal });
}

export async function getCompilationDiagnostic(id, opts = {}) {
  try {
    return await api(`/v2/submissions/${seg(id)}/compilation-diagnostic`, { signal: opts.signal });
  } catch (err) {
    if (err instanceof ApiError && err.status === 404) {
      return null;
    }
    throw err;
  }
}

function sleep(ms, signal) {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) {
      reject(signal.reason instanceof Error ? signal.reason : new DOMException("Aborted", "AbortError"));
      return;
    }
    const timer = setTimeout(() => {
      signal?.removeEventListener("abort", onAbort);
      resolve();
    }, ms);
    function onAbort() {
      clearTimeout(timer);
      reject(signal.reason instanceof Error ? signal.reason : new DOMException("Aborted", "AbortError"));
    }
    signal?.addEventListener("abort", onAbort, { once: true });
  });
}

function waitUntilVisible(signal) {
  if (typeof document === "undefined" || document.visibilityState !== "hidden") {
    return Promise.resolve();
  }
  return new Promise((resolve, reject) => {
    if (signal?.aborted) {
      reject(signal.reason instanceof Error ? signal.reason : new DOMException("Aborted", "AbortError"));
      return;
    }
    const cleanup = () => {
      document.removeEventListener("visibilitychange", onVis);
      signal?.removeEventListener("abort", onAbort);
    };
    function onVis() {
      if (document.visibilityState !== "hidden") {
        cleanup();
        resolve();
      }
    }
    function onAbort() {
      cleanup();
      reject(signal.reason instanceof Error ? signal.reason : new DOMException("Aborted", "AbortError"));
    }
    document.addEventListener("visibilitychange", onVis);
    signal?.addEventListener("abort", onAbort, { once: true });
  });
}

/**
 * Stream submission status via Server-Sent Events (GET /v2/submissions/{id}/stream) when supported,
 * automatically falling back to adaptive exponential-backoff HTTP polling (with Page Visibility pause).
 * Returns the final status object (with `_pollTimedOut: true` if maxAttempts exhausted before finish).
 * @param {string} id
 * @param {{ onTick?: (status: any, attempt: number) => void, intervalMs?: number, maxIntervalMs?: number, backoff?: boolean, maxAttempts?: number, signal?: AbortSignal, useSse?: boolean }} [options]
 */
export async function pollSubmission(
  id,
  {
    onTick,
    intervalMs = DEFAULT_POLL_INTERVAL_MS,
    maxIntervalMs = DEFAULT_POLL_MAX_INTERVAL_MS,
    backoff = true,
    maxAttempts = DEFAULT_POLL_MAX_ATTEMPTS,
    signal,
    useSse = true,
  } = {},
) {
  if (useSse && typeof globalThis.EventSource === "function") {
    const sseResult = await new Promise((resolve, reject) => {
      if (signal?.aborted) {
        reject(signal.reason instanceof Error ? signal.reason : new DOMException("Aborted", "AbortError"));
        return;
      }
      let settled = false;
      let tickCount = 0;
      const es = new globalThis.EventSource(`/v2/submissions/${seg(id)}/stream`, {
        withCredentials: true,
      });
      const finish = (fn, val) => {
        if (settled) return;
        settled = true;
        es.close();
        if (signal) signal.removeEventListener("abort", onAbort);
        fn(val);
      };
      const onAbort = () =>
        finish(reject, signal?.reason instanceof Error ? signal.reason : new DOMException("Aborted", "AbortError"));
      if (signal) signal.addEventListener("abort", onAbort, { once: true });

      es.addEventListener("status", (evt) => {
        try {
          const data = JSON.parse(evt.data);
          tickCount += 1;
          if (typeof onTick === "function") onTick(data, tickCount);
          if (data?.state === "finished" || data?.state === "submitted") {
            finish(resolve, data);
          }
        } catch {
          // Ignore malformed event frames; fallback triggers on error.
        }
      });
      es.addEventListener("done", () => finish(resolve, null));
      es.onerror = () => finish(resolve, null);
    });
    if (sseResult && (sseResult.state === "finished" || sseResult.state === "submitted")) {
      return sseResult;
    }
  }

  let latest = null;
  const totalAttempts = Math.max(1, maxAttempts);
  let currentDelay = Math.max(100, Number(intervalMs) || DEFAULT_POLL_INTERVAL_MS);
  const capDelay = Math.max(currentDelay, Number(maxIntervalMs) || DEFAULT_POLL_MAX_INTERVAL_MS);
  for (let attempt = 1; attempt <= totalAttempts; attempt += 1) {
    if (signal?.aborted) {
      throw signal.reason instanceof Error ? signal.reason : new DOMException("Aborted", "AbortError");
    }
    await waitUntilVisible(signal);
    latest = await getSubmissionStatus(id, { signal });
    if (typeof onTick === "function") {
      onTick(latest, attempt);
    }
    if (latest?.state === "finished" || latest?.state === "submitted") {
      return latest;
    }
    if (attempt < totalAttempts) {
      await sleep(currentDelay, signal);
      if (backoff) {
        currentDelay = Math.min(capDelay, Math.round(currentDelay * DEFAULT_POLL_BACKOFF_FACTOR));
      }
    }
  }
  return latest ? { ...latest, _pollTimedOut: true } : { state: "queued", _pollTimedOut: true };
}

// ============================================================================
// Public Practice Rankings & Preferences (docs/rankings.md)
// ============================================================================

/**
 * GET /v2/rankings/practice
 * Response: { entries: [{ rank, display_name, score, solved }], next_offset: number | null }
 * @param {{ offset?: number, limit?: number }} [params]
 */
export function listPracticeRankings(params = {}, opts = {}) {
  return api(
    withQuery("/v2/rankings/practice", {
      offset: params.offset,
      limit: params.limit,
    }),
    { signal: opts.signal },
  );
}

/**
 * GET /v2/rankings/contests
 * Response: { entries: [{ rank, display_name, rating, max_rating, contests_rated, last_delta }], next_offset: number | null }
 * @param {{ offset?: number, limit?: number }} [params]
 */
export function listContestRankings(params = {}, opts = {}) {
  return api(
    withQuery("/v2/rankings/contests", {
      offset: params.offset,
      limit: params.limit,
    }),
    { signal: opts.signal },
  );
}

/**
 * GET /v2/me/contest-ratings
 * Response: { rating, max_rating, contests_rated, last_delta, tier, history: [...] }
 */
export function getMyContestRating(opts = {}) {
  return api("/v2/me/contest-ratings", { signal: opts.signal });
}

/**
 * GET /v2/me/ranking-preferences
 * Response: { display_name: string | null }
 */
export function getRankingPreferences(opts = {}) {
  return api("/v2/me/ranking-preferences", { signal: opts.signal });
}

/**
 * PUT /v2/me/ranking-preferences
 * Pass a non-empty nickname string to opt in / rename, or null to hide from public rankings.
 * Also accepts { display_name: string | null }.
 * Response: { display_name: string | null }
 */
export function setRankingPreferences(displayNameOrObj, opts = {}) {
  const displayName = displayNameOrObj !== null && typeof displayNameOrObj === "object"
    ? (displayNameOrObj.display_name ?? null)
    : (displayNameOrObj ?? null);
  return api("/v2/me/ranking-preferences", {
    method: "PUT",
    json: { display_name: displayName },
    signal: opts.signal,
  });
}

// ============================================================================
// Classes, Single-Problem Assignments, Reports & AI Analysis
// ============================================================================

/**
 * GET /v2/me/classes
 * @param {number | string | { academic_year?: number | string }} [academicYear]
 */
export function listMyClasses(academicYear, opts = {}) {
  const year = academicYear && typeof academicYear === "object"
    ? academicYear.academic_year
    : academicYear;
  return api(
    withQuery("/v2/me/classes", { academic_year: year }),
    { signal: opts.signal },
  );
}

export function listClassAssignments(classId, params = {}, opts = {}) {
  return api(
    withQuery(`/v2/classes/${seg(classId)}/assignments`, {
      after: params.after,
      limit: params.limit,
    }),
    { signal: opts.signal },
  );
}

/**
 * POST /v2/classes/{class}/assignments
 * @param {string} classId
 * @param {{ assignment_id: string, problem_id: string, revision: string, deadline: number }} payload
 */
export function createClassAssignment(classId, payload, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/assignments`, {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export function getClassAssignment(classId, assignmentId, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}`, {
    signal: opts.signal,
  });
}

export function getAssignmentProblem(classId, assignmentId, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/problem`, {
    signal: opts.signal,
  });
}

/**
 * POST /v2/classes/{class}/assignments/{assignment}/submissions
 * @param {string} classId
 * @param {string} assignmentId
 * @param {{ language: "python3" | "cpp", source: string, idempotencyKey?: string }} payload
 */
export function submitAssignment(
  classId,
  assignmentId,
  { language, source, idempotencyKey },
  opts = {},
) {
  return api(`/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/submissions`, {
    method: "POST",
    headers: { "Idempotency-Key": idempotencyKey || createRequestId() },
    json: { language, source },
    signal: opts.signal,
  });
}

export function getAssignmentGrade(classId, assignmentId, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/grade`, {
    signal: opts.signal,
  });
}

export function getAssignmentReport(classId, assignmentId, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/report`, {
    signal: opts.signal,
  });
}

export function getAssignmentReportCsvUrl(classId, assignmentId) {
  return `/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/report.csv`;
}

/**
 * GET /v2/classes/{class}/assignments/{assignment}/learners/{learner}/submissions
 * @param {string} classId
 * @param {string} assignmentId
 * @param {string} learnerId
 * @param {{ before_at?: number, before_id?: string, limit?: number }} [params]
 */
export function getAssignmentLearnerSubmissions(
  classId,
  assignmentId,
  learnerId,
  params = {},
  opts = {},
) {
  return api(
    withQuery(
      `/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/learners/${seg(learnerId)}/submissions`,
      {
        before_at: params.before_at,
        before_id: params.before_id,
        limit: params.limit,
      },
    ),
    { signal: opts.signal },
  );
}

export function getAssignmentSubmissionSource(classId, assignmentId, submissionId, opts = {}) {
  return api(
    `/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/submissions/${seg(submissionId)}/source`,
    { signal: opts.signal },
  );
}

export function getAssignmentAnalysis(classId, assignmentId, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/analysis`, {
    signal: opts.signal,
  });
}

export function requestAssignmentAnalysis(classId, assignmentId, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/analysis`, {
    method: "POST",
    signal: opts.signal,
  });
}

// ============================================================================
// Multi-Problem Classroom Homework (docs/multi-assignments.md)
// ============================================================================

/**
 * GET /v2/classes/{class}/homework
 * Response: { homework: HomeworkDetail[] }
 */
export function listHomework(classId, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/homework`, { signal: opts.signal });
}

/**
 * GET /v2/classes/{class}/homework/{homework}
 * Response: { class_id, homework_id, definition: { title, deadline, allow_late, problems }, published, questions: [{ position, assignment_id }] }
 */
export function getHomework(classId, homeworkId, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/homework/${seg(homeworkId)}`, {
    signal: opts.signal,
  });
}

/**
 * PUT /v2/classes/{class}/homework/{homework}
 * Creates or updates a homework draft.
 * @param {string} classId
 * @param {string} homeworkId
 * @param {{ title: string, deadline: number, allow_late: boolean, problems: Array<{ problem_id: string, revision: string }> }} definition
 */
export function saveHomeworkDraft(classId, homeworkId, definition, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/homework/${seg(homeworkId)}`, {
    method: "PUT",
    json: definition,
    signal: opts.signal,
  });
}

/**
 * Alias for saveHomeworkDraft(classId, homeworkId, definition, opts).
 */
export function createHomework(classId, homeworkId, definition, opts = {}) {
  return saveHomeworkDraft(classId, homeworkId, definition, opts);
}

/**
 * POST /v2/classes/{class}/homework/{homework}/publish
 */
export function publishHomework(classId, homeworkId, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/homework/${seg(homeworkId)}/publish`, {
    method: "POST",
    signal: opts.signal,
  });
}

/**
 * GET /v2/classes/{class}/homework/{homework}/grade
 * Response: { questions: LearnerAssignmentReport[], totals: { on_time_basis_points, late_basis_points, max_basis_points } }
 */
export function getHomeworkGrade(classId, homeworkId, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/homework/${seg(homeworkId)}/grade`, {
    signal: opts.signal,
  });
}

/**
 * GET /v2/classes/{class}/homework/{homework}/report
 * Response: { questions: AssignmentReport[], learners: [{ learner_id, totals: { on_time_basis_points, late_basis_points, max_basis_points } }] }
 */
export function getHomeworkReport(classId, homeworkId, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/homework/${seg(homeworkId)}/report`, {
    signal: opts.signal,
  });
}

export function getHomeworkReportCsvUrl(classId, homeworkId) {
  return `/v2/classes/${seg(classId)}/homework/${seg(homeworkId)}/report.csv`;
}

/**
 * Per-question homework helpers: published homework questions use their stable `assignment_id`
 * on the standard `/v2/classes/{class}/assignments/{assignment}/*` routes.
 */
export function getHomeworkProblem(classId, assignmentId, opts = {}) {
  return getAssignmentProblem(classId, assignmentId, opts);
}

export function submitHomeworkProblem(classId, assignmentId, payload, opts = {}) {
  return submitAssignment(classId, assignmentId, payload, opts);
}

export function getHomeworkAnalysis(classId, assignmentId, opts = {}) {
  return getAssignmentAnalysis(classId, assignmentId, opts);
}

export function requestHomeworkAnalysis(classId, assignmentId, opts = {}) {
  return requestAssignmentAnalysis(classId, assignmentId, opts);
}

// ============================================================================
// Teaching Workflow: Code Annotations (A1), Revisions (A2), Extensions (A3),
// Grade Appeals (A4), and Class Tiered Instruction (A5)
// ============================================================================

export function getAssignmentWorkflow(classId, assignmentId, opts = {}) {
  return api(
    `/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/workflow`,
    { signal: opts.signal },
  );
}

export function listCodeAnnotations(classId, assignmentId, submissionId, opts = {}) {
  return api(
    `/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/submissions/${seg(submissionId)}/annotations`,
    { signal: opts.signal },
  );
}

export function createCodeAnnotation(classId, assignmentId, submissionId, payload, opts = {}) {
  return api(
    `/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/submissions/${seg(submissionId)}/annotations`,
    { method: "POST", json: payload, signal: opts.signal },
  );
}

export function deleteCodeAnnotation(classId, assignmentId, annotationId, opts = {}) {
  return api(
    `/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/annotations/${seg(annotationId)}`,
    { method: "DELETE", signal: opts.signal },
  );
}

export function requestAssignmentRevision(classId, assignmentId, learnerId, payload = {}, opts = {}) {
  return api(
    `/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/learners/${seg(learnerId)}/revision-request`,
    { method: "POST", json: payload, signal: opts.signal },
  );
}

export function reviewAssignmentRevision(classId, assignmentId, learnerId, payload, opts = {}) {
  return api(
    `/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/learners/${seg(learnerId)}/revision-review`,
    { method: "POST", json: payload, signal: opts.signal },
  );
}

export function setAssignmentExtension(classId, assignmentId, learnerId, payload, opts = {}) {
  return api(
    `/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/learners/${seg(learnerId)}/extension`,
    { method: "PUT", json: payload, signal: opts.signal },
  );
}

export function deleteAssignmentExtension(classId, assignmentId, learnerId, opts = {}) {
  return api(
    `/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/learners/${seg(learnerId)}/extension`,
    { method: "DELETE", signal: opts.signal },
  );
}

export function listGradeAppeals(classId, assignmentId, opts = {}) {
  return api(
    `/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/appeals`,
    { signal: opts.signal },
  );
}

export function createGradeAppeal(classId, assignmentId, payload, opts = {}) {
  return api(
    `/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/appeals`,
    { method: "POST", json: payload, signal: opts.signal },
  );
}

export function resolveGradeAppeal(classId, assignmentId, appealId, payload, opts = {}) {
  return api(
    `/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/appeals/${seg(appealId)}/resolve`,
    { method: "POST", json: payload, signal: opts.signal },
  );
}

export function listClassTiers(classId, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/tiers`, { signal: opts.signal });
}

export function setClassTiers(classId, tiers, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/tiers`, {
    method: "PUT",
    json: { tiers },
    signal: opts.signal,
  });
}

// ============================================================================
// Phase B: Wrong Book (B1), Cloud Drafts (B2), Templates (B4), Mastery (B5)
// ============================================================================

export function listWrongBook(filter = "all", opts = {}) {
  return api(withQuery("/v2/me/wrong-book", { filter }), { signal: opts.signal });
}

export function updateWrongBookEntry(problemId, payload, opts = {}) {
  return api(`/v2/me/wrong-book/${seg(problemId)}`, {
    method: "PUT",
    json: payload,
    signal: opts.signal,
  });
}

export function deleteWrongBookEntry(problemId, opts = {}) {
  return api(`/v2/me/wrong-book/${seg(problemId)}`, {
    method: "DELETE",
    signal: opts.signal,
  });
}

export function listCodeDrafts(params = {}, opts = {}) {
  return api(
    withQuery("/v2/me/drafts", {
      scope_key: params.scope_key,
      problem_id: params.problem_id,
      language: params.language,
    }),
    { signal: opts.signal },
  );
}

export function upsertCodeDraft(payload, opts = {}) {
  return api("/v2/me/drafts", {
    method: "PUT",
    json: payload,
    signal: opts.signal,
  });
}

export function deleteCodeDraft(params, opts = {}) {
  return api(
    withQuery("/v2/me/drafts", {
      scope_key: params.scope_key,
      problem_id: params.problem_id,
      language: params.language,
    }),
    { method: "DELETE", signal: opts.signal },
  );
}

export function listCodeTemplates(language, opts = {}) {
  return api(withQuery("/v2/me/templates", { language }), { signal: opts.signal });
}

export function createCodeTemplate(payload, opts = {}) {
  return api("/v2/me/templates", {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export function updateCodeTemplate(id, payload, opts = {}) {
  return api(`/v2/me/templates/${seg(id)}`, {
    method: "PUT",
    json: payload,
    signal: opts.signal,
  });
}

export function deleteCodeTemplate(id, opts = {}) {
  return api(`/v2/me/templates/${seg(id)}`, {
    method: "DELETE",
    signal: opts.signal,
  });
}

export function getKnowledgeMastery(opts = {}) {
  return api("/v2/me/mastery", { signal: opts.signal });
}

// ============================================================================
// Phase C: Notifications & DMs (C1), Scoped Announcements (C2), Study Groups (C3),
// User Follows & Feed (C4), Discussion Moderation Reports (C5)
// ============================================================================

export function listNotifications(params = {}, opts = {}) {
  return api(
    withQuery("/v2/me/notifications", {
      unread_only: params.unread_only ? "true" : undefined,
      limit: params.limit,
    }),
    { signal: opts.signal },
  );
}

export function markNotificationsRead(payload, opts = {}) {
  return api("/v2/me/notifications/read", {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export function listDirectMessages(params = {}, opts = {}) {
  return api(
    withQuery("/v2/me/messages", { peer: params.peer, limit: params.limit }),
    { signal: opts.signal },
  );
}

export function sendDirectMessage(recipientId, body, opts = {}) {
  return api("/v2/me/messages", {
    method: "POST",
    json: { recipient_id: recipientId, body },
    signal: opts.signal,
  });
}

export function markDirectMessagesRead(peerId, opts = {}) {
  return api(`/v2/me/messages/${seg(peerId)}/read`, {
    method: "POST",
    signal: opts.signal,
  });
}

export function listScopedAnnouncements(includeSite = false, opts = {}) {
  return api(
    withQuery("/v2/scoped-announcements", { include_site: includeSite ? "true" : undefined }),
    { signal: opts.signal },
  );
}

export function createScopedAnnouncement(payload, opts = {}) {
  return api("/v2/scoped-announcements", {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export function deactivateScopedAnnouncement(id, opts = {}) {
  return api(`/v2/scoped-announcements/${seg(id)}`, {
    method: "DELETE",
    signal: opts.signal,
  });
}

export function listStudyGroups(opts = {}) {
  return api("/v2/groups", { signal: opts.signal });
}

export function createStudyGroup(payload, opts = {}) {
  return api("/v2/groups", {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export function joinStudyGroup(inviteCode, opts = {}) {
  return api("/v2/groups/join", {
    method: "POST",
    json: { invite_code: inviteCode },
    signal: opts.signal,
  });
}

export function getStudyGroupDetail(groupId, opts = {}) {
  return api(`/v2/groups/${seg(groupId)}`, { signal: opts.signal });
}

export function createStudyGroupList(groupId, payload, opts = {}) {
  return api(`/v2/groups/${seg(groupId)}/lists`, {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export function deleteStudyGroupList(groupId, listId, opts = {}) {
  return api(`/v2/groups/${seg(groupId)}/lists/${seg(listId)}`, {
    method: "DELETE",
    signal: opts.signal,
  });
}

export function leaveStudyGroup(groupId, opts = {}) {
  return api(`/v2/groups/${seg(groupId)}/members/me`, {
    method: "DELETE",
    signal: opts.signal,
  });
}

export function getFollowStatus(accountId, opts = {}) {
  return api(`/v2/users/${seg(accountId)}/follow-status`, { signal: opts.signal });
}

export function listFollowing(opts = {}) {
  return api("/v2/me/following", { signal: opts.signal });
}

export function followUser(accountId, opts = {}) {
  return api(`/v2/me/following/${seg(accountId)}`, {
    method: "PUT",
    signal: opts.signal,
  });
}

export function unfollowUser(accountId, opts = {}) {
  return api(`/v2/me/following/${seg(accountId)}`, {
    method: "DELETE",
    signal: opts.signal,
  });
}

export function getFollowingFeed(limit = 40, opts = {}) {
  return api(withQuery("/v2/me/feed", { limit }), { signal: opts.signal });
}

export function createContentReport(payload, opts = {}) {
  return api("/v2/reports", {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export function listModerationReports(status = "open", opts = {}) {
  return api(withQuery("/v2/moderation/reports", { status }), { signal: opts.signal });
}

export function resolveModerationReport(id, payload, opts = {}) {
  return api(`/v2/moderation/reports/${seg(id)}/resolve`, {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

// ============================================================================
// Contests (/v2/contests/*)
// ============================================================================

export function listContests(params = {}, opts = {}) {
  return api(
    withQuery("/v2/contests", { after: params.after, limit: params.limit }),
    { signal: opts.signal },
  );
}

export function createContest(payload, opts = {}) {
  return api("/v2/contests", {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export function getContest(contestId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}`, { signal: opts.signal });
}

export function getContestRules(contestId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/rules`, { signal: opts.signal });
}

export function registerContest(contestId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/register`, {
    method: "POST",
    signal: opts.signal,
  });
}

export function getContestInvitations(contestId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/invitations`, { signal: opts.signal });
}

export function confirmContestInvitation(contestId, learnerId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/invitations/${seg(learnerId)}/confirm`, {
    method: "POST",
    signal: opts.signal,
  });
}

export function listContestProblems(contestId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/problems`, { signal: opts.signal });
}

export function getContestProblem(contestId, problemId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/problems/${seg(problemId)}`, {
    signal: opts.signal,
  });
}

/**
 * POST /v2/contests/{contest_id}/problems/{problem_id}/submissions
 * @param {string} contestId
 * @param {string} problemId
 * @param {{ revision: string, language: "python3" | "cpp", source: string, idempotencyKey?: string }} payload
 */
export function submitContestProblem(
  contestId,
  problemId,
  { revision, language, source, idempotencyKey },
  opts = {},
) {
  return api(`/v2/contests/${seg(contestId)}/problems/${seg(problemId)}/submissions`, {
    method: "POST",
    headers: { "Idempotency-Key": idempotencyKey || createRequestId() },
    json: { revision, language, source },
    signal: opts.signal,
  });
}

export function getContestScoreboard(contestId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/scoreboard`, { signal: opts.signal });
}

export function unfreezeContest(contestId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/unfreeze`, {
    method: "POST",
    signal: opts.signal,
  });
}

export function getContestScoreboardReplay(contestId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/scoreboard/replay`, { signal: opts.signal });
}

export function rejudgeContest(contestId, payload = {}, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/rejudge`, {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export function listContestTeams(contestId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/teams`, { signal: opts.signal });
}

export function createContestTeam(contestId, { name }, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/teams`, {
    method: "POST",
    json: { name },
    signal: opts.signal,
  });
}

export function joinContestTeam(contestId, { invite_code }, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/teams/join`, {
    method: "POST",
    json: { invite_code },
    signal: opts.signal,
  });
}

export function leaveContestTeam(contestId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/teams/leave`, {
    method: "POST",
    signal: opts.signal,
  });
}

export function listContestHacks(contestId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/hacks`, { signal: opts.signal });
}

export function listHackableTargets(contestId, params = {}, opts = {}) {
  return api(
    withQuery(`/v2/contests/${seg(contestId)}/hacks/targets`, {
      problem_id: params.problem_id || undefined,
    }),
    { signal: opts.signal },
  );
}

export function submitContestHack(contestId, { target_submission_id, hack_input }, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/hacks`, {
    method: "POST",
    json: { target_submission_id, hack_input },
    signal: opts.signal,
  });
}

export function listContestAppeals(contestId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/appeals`, { signal: opts.signal });
}

export function createContestAppeal(contestId, { submission_id, reason }, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/appeals`, {
    method: "POST",
    json: { submission_id, reason },
    signal: opts.signal,
  });
}

export function resolveContestAppeal(contestId, appealId, { decision, ruling_note, trigger_rejudge = false }, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/appeals/${seg(appealId)}/resolve`, {
    method: "POST",
    json: { decision, ruling_note, trigger_rejudge: Boolean(trigger_rejudge) },
    signal: opts.signal,
  });
}

// ============================================================================
// Phase E: Error Clustering (E2), Review Kit (E1), Recommendations (E3),
// Same-Topic Variants (E4), and Long-Term Growth Portfolio (E5)
// ============================================================================

export function getAssignmentErrorClusters(classId, assignmentId, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/error-clusters`, {
    signal: opts.signal,
  });
}

export function generateAssignmentReviewKit(classId, assignmentId, { use_ai = false } = {}, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/review-kit`, {
    method: "POST",
    json: { use_ai: Boolean(use_ai) },
    timeoutMs: opts.timeoutMs ?? (use_ai ? 35000 : undefined),
    signal: opts.signal,
  });
}

export function getContestErrorClusters(contestId, problemId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/problems/${seg(problemId)}/error-clusters`, {
    signal: opts.signal,
  });
}

export function generateContestReviewKit(contestId, problemId, { use_ai = false } = {}, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/problems/${seg(problemId)}/review-kit`, {
    method: "POST",
    json: { use_ai: Boolean(use_ai) },
    timeoutMs: opts.timeoutMs ?? (use_ai ? 35000 : undefined),
    signal: opts.signal,
  });
}

export function getMyRecommendations(params = {}, opts = {}) {
  return api(withQuery("/v2/me/recommendations", { limit: params.limit }), {
    signal: opts.signal,
  });
}

export function getProblemVariants(problemId, params = {}, opts = {}) {
  return api(withQuery(`/v2/problems/${seg(problemId)}/variants`, { limit: params.limit }), {
    signal: opts.signal,
  });
}

export function generateTeacherProblemVariants(
  problemId,
  { count = 1, target_difficulty, generate_ai_draft = false, save_as_draft = true, extra_requirements } = {},
  opts = {},
) {
  const body = {
    count,
    generate_ai_draft: Boolean(generate_ai_draft),
    save_as_draft: Boolean(save_as_draft),
  };
  if (target_difficulty) body.target_difficulty = target_difficulty;
  if (extra_requirements) body.extra_requirements = extra_requirements;
  return api(`/v2/teacher/problems/${seg(problemId)}/variants`, {
    method: "POST",
    json: body,
    timeoutMs: opts.timeoutMs ?? (generate_ai_draft ? Math.max(45000, Number(count || 1) * 35000) : undefined),
    signal: opts.signal,
  });
}

export function getUserGrowthPortfolio(userId, opts = {}) {
  return api(`/v2/users/${seg(userId)}/growth-portfolio`, {
    signal: opts.signal,
  });
}

export function listContestClarifications(contestId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/clarifications`, { signal: opts.signal });
}

export function createContestClarification(contestId, { problem_id, question, is_announcement = false }, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/clarifications`, {
    method: "POST",
    json: {
      problem_id: problem_id || null,
      question,
      is_announcement: Boolean(is_announcement),
    },
    signal: opts.signal,
  });
}

export function replyContestClarification(contestId, clarificationId, { answer, is_public = true }, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/clarifications/${seg(clarificationId)}/reply`, {
    method: "POST",
    json: { answer, is_public: Boolean(is_public) },
    signal: opts.signal,
  });
}

// ============================================================================
// Public Submissions Feed & Problem Discussions (/v2/submissions/recent, /v2/problems/{id}/discussions)
// ============================================================================

export function listRecentPublicSubmissions(params = {}, opts = {}) {
  return api(
    withQuery("/v2/submissions/recent", {
      problem_id: params.problem_id,
      limit: params.limit,
    }),
    { signal: opts.signal },
  );
}

export function listProblemDiscussions(problemId, params = {}, opts = {}) {
  return api(
    withQuery(`/v2/problems/${seg(problemId)}/discussions`, { limit: params.limit }),
    { signal: opts.signal },
  );
}

export function createProblemDiscussion(problemId, { kind = "discussion", title, body }, opts = {}) {
  return api(`/v2/problems/${seg(problemId)}/discussions`, {
    method: "POST",
    json: { kind, title, body },
    signal: opts.signal,
  });
}

export function deleteProblemDiscussion(problemId, postId, opts = {}) {
  return api(`/v2/problems/${seg(problemId)}/discussions/${seg(postId)}`, {
    method: "DELETE",
    signal: opts.signal,
  });
}

// ============================================================================
// Password Change, Activity Heatmap, Public Profiles, Virtual Contests & Plagiarism
// ============================================================================

export function changeMyPassword(currentPassword, newPassword, opts = {}) {
  return api("/v2/me/password", {
    method: "POST",
    json: { current_password: currentPassword, new_password: newPassword },
    signal: opts.signal,
  });
}

export function getMyActivity(opts = {}) {
  return api("/v2/me/activity", { signal: opts.signal });
}

export function getPublicUserProfile(userId, opts = {}) {
  return api(`/v2/users/${seg(userId)}/profile`, { signal: opts.signal });
}

export function listActiveAnnouncements(opts = {}) {
  return api("/v2/announcements", { signal: opts.signal });
}

export function getContestScoreboardCsvUrl(contestId) {
  return `/v2/contests/${seg(contestId)}/scoreboard.csv`;
}

export function getVirtualContest(contestId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/virtual`, { signal: opts.signal });
}

export function startVirtualContest(contestId, opts = {}) {
  return api(`/v2/contests/${seg(contestId)}/virtual/start`, {
    method: "POST",
    signal: opts.signal,
  });
}

export function scanStudentPlagiarism(payload, opts = {}) {
  return api("/v2/teacher/plagiarism/scan", {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export function listOpsAccounts(params = {}, opts = {}) {
  return api(
    withQuery("/v2/ops/accounts", { q: params.q || undefined, limit: params.limit || 50 }),
    { signal: opts.signal },
  );
}

export function createOpsAccount(payload, opts = {}) {
  return api("/v2/ops/accounts", {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export function batchImportOpsAccounts(accounts, opts = {}) {
  return api("/v2/ops/accounts/batch-import", {
    method: "POST",
    json: { accounts },
    signal: opts.signal,
  });
}

export function batchImportSchoolStudents(schoolId, accounts, opts = {}) {
  return api(`/v2/schools/${seg(schoolId)}/accounts/batch-import`, {
    method: "POST",
    json: { accounts },
    signal: opts.signal,
  });
}

export function getOpsSitePolicy(opts = {}) {
  return api("/v2/ops/site-policy", { signal: opts.signal });
}

export function updateOpsSitePolicy(payload, opts = {}) {
  return api("/v2/ops/site-policy", {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export function updateOpsAccount(accountId, payload, opts = {}) {
  return api(`/v2/ops/accounts/${seg(accountId)}`, {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export function listOpsAnnouncements(opts = {}) {
  return api("/v2/ops/announcements", { signal: opts.signal });
}

export function createOpsAnnouncement(payload, opts = {}) {
  return api("/v2/ops/announcements", {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export function deactivateOpsAnnouncement(id, opts = {}) {
  return api(`/v2/ops/announcements/${seg(id)}`, {
    method: "DELETE",
    signal: opts.signal,
  });
}

// ============================================================================
// Teacher Problem Authoring, Judge Mode & Similarity (/v2/teacher/problems/*)
// ============================================================================

export function listTeacherProblems(params = {}, opts = {}) {
  return api(
    withQuery("/v2/teacher/problems", { after: params.after, limit: params.limit }),
    { signal: opts.signal },
  );
}

export function listTeacherProblemRevisions(problemId, params = {}, opts = {}) {
  return api(
    withQuery(`/v2/teacher/problems/${seg(problemId)}/revisions`, {
      after: params.after,
      limit: params.limit,
    }),
    { signal: opts.signal },
  );
}

export function getTeacherProblemDraft(problemId, revision, opts = {}) {
  return api(
    withQuery(`/v2/teacher/problems/${seg(problemId)}/draft`, { revision }),
    { signal: opts.signal },
  );
}

export function saveTeacherProblemDraft(problemId, revision, draft, opts = {}) {
  return api(
    withQuery(`/v2/teacher/problems/${seg(problemId)}/draft`, { revision }),
    { method: "PUT", json: draft, signal: opts.signal },
  );
}

export function setTeacherProblemDraftJudge(problemId, revision, judgeConfig, opts = {}) {
  return api(
    withQuery(`/v2/teacher/problems/${seg(problemId)}/draft/judge`, { revision }),
    { method: "PUT", json: judgeConfig, signal: opts.signal },
  );
}

export async function downloadTeacherProblemTestdataZip(problemId, revision) {
  const url = withQuery(`/v2/teacher/problems/${seg(problemId)}/testdata.zip`, { revision });
  const res = await fetch(url, { credentials: "same-origin" });
  if (!res.ok) {
    throw new ApiError(res.status, `HTTP ${res.status}`, { userMessage: "导出测试数据 ZIP 失败。" });
  }
  const blob = await res.blob();
  const objUrl = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = objUrl;
  a.download = `${problemId}-${revision}-testdata.zip`;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(objUrl), 1000);
}

export async function uploadTeacherProblemTestdataZip(problemId, revision, file) {
  const url = withQuery(`/v2/teacher/problems/${seg(problemId)}/testdata.zip`, { revision });
  const buf = await file.arrayBuffer();
  const res = await fetch(url, {
    method: "POST",
    credentials: "same-origin",
    headers: { "Content-Type": "application/zip" },
    body: buf,
  });
  const text = await res.text();
  let parsed = null;
  try { parsed = text ? JSON.parse(text) : null; } catch {}
  if (!res.ok) {
    throw new ApiError(res.status, parsed?.message || `HTTP ${res.status}`, {
      code: parsed?.error || null,
      userMessage: parsed?.message || `上传测试数据 ZIP 失败（HTTP ${res.status}）`,
    });
  }
  return parsed;
}

export function getTeacherProblemRevision(problemId, revision, opts = {}) {
  return api(`/v2/teacher/problems/${seg(problemId)}/revisions/${seg(revision)}`, {
    signal: opts.signal,
  });
}

export function publishTeacherProblemDraft(problemId, revision, pub, opts = {}) {
  return api(
    withQuery(`/v2/teacher/problems/${seg(problemId)}/publish`, { revision }),
    { method: "POST", json: pub, signal: opts.signal },
  );
}

export function setTeacherProblemPublication(problemId, revision, pub, opts = {}) {
  return api(
    withQuery(`/v2/teacher/problems/${seg(problemId)}/publication`, { revision }),
    { method: "PUT", json: pub, signal: opts.signal },
  );
}

export function getTeacherProblemReferences(problemId, revision, opts = {}) {
  return api(
    `/v2/teacher/problems/${seg(problemId)}/revisions/${seg(revision)}/reference-solutions`,
    { signal: opts.signal },
  );
}

export function saveTeacherProblemReferences(problemId, revision, references, opts = {}) {
  const list = Array.isArray(references) ? references : (references?.references ?? []);
  return api(
    `/v2/teacher/problems/${seg(problemId)}/revisions/${seg(revision)}/reference-solutions`,
    { method: "PUT", json: { references: list }, signal: opts.signal },
  );
}

export function compareProblemSimilarity(payload, opts = {}) {
  return api("/v2/teacher/problems/similarity", {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

// ============================================================================
// School Rosters & Judge Operations (/v2/schools/*, /v2/ops/*)
// ============================================================================

export function getSchoolRoster(schoolId, academicYear, grade, opts = {}) {
  return api(`/v2/schools/${seg(schoolId)}/rosters/${seg(academicYear)}/${seg(grade)}`, {
    signal: opts.signal,
  });
}

export function initializeSchoolRoster(schoolId, academicYear, grade, classes, opts = {}) {
  const list = Array.isArray(classes) ? classes : (classes?.classes ?? []);
  return api(`/v2/schools/${seg(schoolId)}/rosters/${seg(academicYear)}/${seg(grade)}`, {
    method: "POST",
    json: { classes: list },
    signal: opts.signal,
  });
}

export function regroupSchoolRoster(schoolId, academicYear, grade, classes, opts = {}) {
  const list = Array.isArray(classes) ? classes : (classes?.classes ?? []);
  return api(`/v2/schools/${seg(schoolId)}/rosters/${seg(academicYear)}/${seg(grade)}/regroup`, {
    method: "POST",
    json: { classes: list },
    signal: opts.signal,
  });
}

export function promoteSchoolRoster(schoolId, academicYear, grade, teachers, opts = {}) {
  const list = Array.isArray(teachers) ? teachers : (teachers?.teachers ?? []);
  return api(`/v2/schools/${seg(schoolId)}/rosters/${seg(academicYear)}/${seg(grade)}/promote`, {
    method: "POST",
    json: { teachers: list },
    signal: opts.signal,
  });
}

export function getOpsStatus(schoolId, opts = {}) {
  return api(withQuery("/v2/ops/status", { school_id: schoolId }), {
    signal: opts.signal,
  });
}

export function getOpsSubmission(submissionId, schoolId, opts = {}) {
  return api(
    withQuery(`/v2/ops/submissions/${seg(submissionId)}`, { school_id: schoolId }),
    { signal: opts.signal },
  );
}

export function rejudgeOpsSubmission(submissionId, { request_id, reason, school_id } = {}, opts = {}) {
  const payload = { request_id: request_id || createRequestId() };
  if (reason) payload.reason = reason;
  return api(
    withQuery(`/v2/ops/submissions/${seg(submissionId)}/rejudge`, { school_id }),
    {
      method: "POST",
      json: payload,
      signal: opts.signal,
    },
  );
}

export function correctOpsJudgeRevision(payload, schoolId, opts = {}) {
  const {
    school_id: bodySchoolId,
    context,
    problem_id,
    original_revision,
    expected_judge_revision,
    judge_revision,
    request_id,
    reason,
  } = payload || {};
  const resolvedSchoolId = schoolId ?? bodySchoolId;
  const body = {
    context,
    problem_id,
    original_revision,
    expected_judge_revision,
    judge_revision,
    request_id: request_id || createRequestId(),
  };
  if (reason) body.reason = reason;
  return api(
    withQuery("/v2/ops/corrections", { school_id: resolvedSchoolId }),
    {
      method: "POST",
      json: body,
      signal: opts.signal,
    },
  );
}

// ============================================================================
// UI Normalizer Helpers
// ============================================================================

const BACKEND_VERDICT_LABELS = {
  accepted: "已通过",
  wrong_answer: "答案错误",
  time_limit_exceeded: "运行超时",
  memory_limit_exceeded: "超出内存限制",
  runtime_error: "运行时错误",
  compilation_error: "编译错误",
  output_limit_exceeded: "超出输出限制",
  partial: "部分通过",
  system_error: "系统异常",
  skipped: "跳过",
};

/**
 * Map a backend RunResult string (and optional score_basis_points) to one of the
 * frontend VERDICTS codes: "AC" | "WA" | "TLE" | "CE" | "PARTIAL" | "SYS" | "SKIPPED" | "NONE".
 * @param {string | null | undefined} result
 * @param {number | null} [scoreBasisPoints]
 * @returns {"AC" | "WA" | "TLE" | "CE" | "PARTIAL" | "SYS" | "SKIPPED" | "NONE"}
 */
export function mapBackendVerdict(result, scoreBasisPoints) {
  if (result == null || result === "") {
    return "NONE";
  }
  const key = String(result).trim().toLowerCase();
  if (key === "skipped") return "SKIPPED";
  if (key === "accepted" || key === "ac") return "AC";
  if (key === "compilation_error" || key === "compile_error" || key === "ce") return "CE";
  if (key === "partial" || key === "partially_accepted" || key === "pa") return "PARTIAL";
  if (
    key === "system_error"
    || key === "system_failure"
    || key === "internal_error"
    || key === "judge_error"
    || key === "unavailable"
    || key === "sys"
    || key.startsWith("system_")
  ) {
    return "SYS";
  }

  const hasPartialScore = typeof scoreBasisPoints === "number"
    && Number.isFinite(scoreBasisPoints)
    && scoreBasisPoints > 0
    && scoreBasisPoints < 10000;
  if (hasPartialScore) {
    return "PARTIAL";
  }

  if (key === "time_limit_exceeded" || key === "tle") return "TLE";
  if (
    key === "wrong_answer"
    || key === "wa"
    || key === "memory_limit_exceeded"
    || key === "mle"
    || key === "runtime_error"
    || key === "re"
    || key === "output_limit_exceeded"
    || key === "ole"
  ) {
    return "WA";
  }
  return "SYS";
}

/**
 * Optional granular Chinese label for a backend RunResult (distinguishes MLE / RE / OLE).
 * @param {string | null | undefined} result
 * @returns {string}
 */
export function formatBackendVerdictLabel(result) {
  if (result == null || result === "") return "未尝试";
  const key = String(result).trim().toLowerCase();
  return BACKEND_VERDICT_LABELS[key] || "系统异常";
}

/**
 * G2: Training Tracks, Problem Media Hosting, Cross-Class Homework Clone,
 * Batch Teaching Workflow, and G3 Compliance Audit Export.
 */
export function listTrainingTracks(opts = {}) {
  return api("/v2/tracks", { signal: opts.signal });
}

export function getTrainingTrack(trackId, opts = {}) {
  return api(`/v2/tracks/${seg(trackId)}`, { signal: opts.signal });
}

export function upsertTrainingTrack(payload, opts = {}) {
  return api("/v2/tracks", { method: "POST", json: payload, signal: opts.signal });
}

export function deleteTrainingTrack(trackId, opts = {}) {
  return api(`/v2/tracks/${seg(trackId)}`, { method: "DELETE", signal: opts.signal });
}

export async function uploadTeacherMedia(file) {
  const buf = await file.arrayBuffer();
  const res = await fetch("/v2/teacher/media", {
    method: "POST",
    credentials: "same-origin",
    headers: { "Content-Type": file.type || "application/octet-stream" },
    body: buf,
  });
  const text = await res.text();
  let parsed = null;
  try { parsed = text ? JSON.parse(text) : null; } catch {}
  if (!res.ok) {
    throw new ApiError(res.status, parsed?.message || `HTTP ${res.status}`, {
      code: parsed?.error || null,
      userMessage: parsed?.message || `上传插图失败（HTTP ${res.status}）`,
    });
  }
  return parsed;
}

export function cloneHomework(classId, homeworkId, payload, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/homework/${seg(homeworkId)}/clone`, {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export function batchAssignmentWorkflow(classId, assignmentId, payload, opts = {}) {
  return api(`/v2/classes/${seg(classId)}/assignments/${seg(assignmentId)}/workflow/batch`, {
    method: "POST",
    json: payload,
    signal: opts.signal,
  });
}

export async function downloadOpsAuditExport(format = "csv", limit = 500) {
  const url = withQuery("/v2/ops/audit-export", { format, limit });
  const res = await fetch(url, { credentials: "same-origin" });
  if (!res.ok) {
    throw new ApiError(res.status, `HTTP ${res.status}`, { userMessage: "导出合规审计日志失败。" });
  }
  const blob = await res.blob();
  const objUrl = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = objUrl;
  a.download = format === "json" ? "codenexus-compliance-audit.json" : "codenexus-compliance-audit.csv";
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(objUrl), 1000);
}

/**
 * Convert basis points (0..10000) to 0..100 score number (e.g. 10000 -> 100, 6667 -> 66.67).
 * Returns null for null/undefined/NaN inputs.
 * @param {number | null | undefined} bp
 * @returns {number | null}
 */
export function formatBasisPoints(bp) {
  if (bp === null || bp === undefined || bp === "") return null;
  const num = Number(bp);
  if (!Number.isFinite(num)) return null;
  return Number((num / 100).toFixed(2));
}

/**
 * Format Unix timestamp (seconds, or auto-normalized ms/us) into local "YYYY-MM-DD HH:mm".
 * @param {number | null | undefined} sec
 * @param {{ includeYear?: boolean, includeSeconds?: boolean }} [options]
 * @returns {string}
 */
export function formatUnixTime(sec, { includeYear = true, includeSeconds = false } = {}) {
  if (sec === null || sec === undefined || sec === "") return "—";
  const raw = Number(sec);
  if (!Number.isFinite(raw) || raw < 0) return "—";
  const abs = Math.abs(raw);
  let ms = raw * 1000;
  if (abs >= 1e14) {
    ms = Math.floor(raw / 1000);
  } else if (abs >= 1e11) {
    ms = raw;
  }
  const date = new Date(ms);
  if (Number.isNaN(date.getTime())) return "—";
  const pad = (n) => String(n).padStart(2, "0");
  const y = date.getFullYear();
  const m = pad(date.getMonth() + 1);
  const d = pad(date.getDate());
  const hh = pad(date.getHours());
  const mm = pad(date.getMinutes());
  const ss = pad(date.getSeconds());
  const datePart = includeYear ? `${y}-${m}-${d}` : `${m}-${d}`;
  const timePart = includeSeconds ? `${hh}:${mm}:${ss}` : `${hh}:${mm}`;
  return `${datePart} ${timePart}`;
}
