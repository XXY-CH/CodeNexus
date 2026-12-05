import {
  DIFFICULTIES,
  USER_LEVELS,
  VERDICTS,
  PERSONAS,
  PUBLIC_PROBLEMS,
  LEADERBOARD_ENTRIES,
  CONTESTS,
  INITIAL_SUBMISSIONS,
  CLASSROOMS,
  resolveUserLevel,
} from "./data.js";
import { mountCodeEditor } from "./ide-editor.js";
import * as API from "./api.js";

// ─── SVG Icon Helpers (single 16px stroke icon set, always aria-hidden) ───
const ICONS = {
  home: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M2.5 7.2 8 2.8l5.5 4.4V13a.8.8 0 0 1-.8.8H3.3a.8.8 0 0 1-.8-.8V7.2Z"/><path d="M6.2 13.8V9.5h3.6v4.3"/></svg>`,
  list: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M2.5 4h11M2.5 8h11M2.5 12h7"/></svg>`,
  code: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M5.5 4.5 2 8l3.5 3.5M10.5 4.5 14 8l-3.5 3.5M9 3l-2 10"/></svg>`,
  trophy: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M4.5 2.5h7v4a3.5 3.5 0 0 1-7 0v-4Z"/><path d="M4.5 4H2.5v1.8A2.2 2.2 0 0 0 4.5 8M11.5 4h2v1.8A2.2 2.2 0 0 1 11.5 8M8 10v3M5.5 13.5h5"/></svg>`,
  rank: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M2.5 13V8.5h3V13M6.5 13V3h3v10M10.5 13V6h3v7"/></svg>`,
  user: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><circle cx="8" cy="5.2" r="2.7"/><path d="M2.8 13.5c.6-2.4 2.5-3.8 5.2-3.8s4.6 1.4 5.2 3.8"/></svg>`,
  school: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M1.5 6.2 8 3l6.5 3.2L8 9.4 1.5 6.2Z"/><path d="M4 7.8v3.7c0 1 1.8 1.8 4 1.8s4-.8 4-1.8V7.8"/></svg>`,
  plus: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M8 3v10M3 8h10"/></svg>`,
  sun: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><circle cx="8" cy="8" r="2.6"/><path d="M8 1.5v1.6M8 12.9v1.6M1.5 8h1.6M12.9 8h1.6M3.4 3.4l1.1 1.1M11.5 11.5l1.1 1.1M12.6 3.4l-1.1 1.1M4.5 11.5l-1.1 1.1"/></svg>`,
  moon: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M13 9.7A5.2 5.2 0 1 1 6.3 3a4.3 4.3 0 0 0 6.7 6.7Z"/></svg>`,
  close: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="m4 4 8 8M12 4l-8 8"/></svg>`,
  chevron: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="m4.5 6.5 3.5 3.5 3.5-3.5"/></svg>`,
  star: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" aria-hidden="true"><path d="m8 2.1 1.8 3.6 4 .6-2.9 2.8.7 4L8 11.2 4.4 13.1l.7-4-2.9-2.8 4-.6L8 2.1Z"/></svg>`,
  sidebarCollapse: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><rect x="2" y="2.5" width="12" height="11" rx="1.5"/><path d="M6 2.5v11"/><path d="M11 6 9 8l2 2"/></svg>`,
  sidebarExpand: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><rect x="2" y="2.5" width="12" height="11" rx="1.5"/><path d="M6 2.5v11"/><path d="M9.5 6 11.5 8l-2 2"/></svg>`,
};

function renderBrandLogo(extraClass = "") {
  const cls = extraClass ? `brand__logo ${extraClass}` : "brand__logo";
  return `<svg class="${cls}" viewBox="0 0 120 80" fill="none" aria-hidden="true"><path fill="currentColor" d="M30 20V30.2L20.2 40L30 49.8V60L11.8 41.8A2.55 2.55 0 0 1 11.8 38.2Z"/><path fill="currentColor" d="M90 20V30.2L99.8 40L90 49.8V60L108.2 41.8A2.55 2.55 0 0 0 108.2 38.2Z"/><path fill="currentColor" d="M47 20H57.8L75.6 46.8V26.5H83V60H74.4L53.4 27.4H47A2.6 2.6 0 0 0 44.4 30V50A2.6 2.6 0 0 0 47 52.6H54.5L49.8 60H47A10 10 0 0 1 37 50V30A10 10 0 0 1 47 20Z"/><path stroke="currentColor" stroke-width="3.6" stroke-linecap="butt" d="M43 64.5L58.6 43.7M69.4 29.3L79 16.5"/><circle cx="43" cy="64.5" r="5.6" fill="currentColor"/><circle cx="79" cy="16.5" r="5.6" fill="currentColor"/></svg>`;
}

const DATA_STATES = [
  { key: "full", label: "完整" },
  { key: "loading", label: "加载" },
  { key: "empty", label: "空态" },
  { key: "error", label: "异常" },
];

const SIDEBAR_STORAGE_KEY = "codenexus-v2-sidebar";
const DIFF_ORDER = [
  "introductory",
  "basic",
  "intermediate",
  "advanced",
  "challenge",
  "elite",
  "extreme",
  "unrated",
];

let ideEditor = null;
let ideMountedKey = null;
let cmdFlatItems = [];

const VALID_VIEWS = [
  "home",
  "problems",
  "ide",
  "contests",
  "contest-room",
  "leaderboard",
  "profile",
  "classroom",
  "create-assignment",
  "create-contest",
  "create-problem",
  "auth",
];

// ─── Reactive State Synced With URL Hash ─────────────────────────────────
const state = {
  backendMode: "demo", // "live" | "demo"
  view: "home",
  persona: "teacher",
  dataState: "full",
  sidebarCollapsed: false,
  sidebarPreferenceSet: false,
  ideAutoCollapsedOnce: false,
  mobileMenuOpen: false,
  personaPopoverOpen: false,
  cmdQuery: "",
  cmdActiveIndex: 0,

  // Live backend cache & async workflow state (active when backendMode === "live")
  live: {
    viewer: null,
    entries: ["practice"],
    languages: ["python3", "cpp"],
    profile: null,
    problems: [],
    problemsNext: null,
    problemsLoading: false,
    problemsError: null,
    problemDetails: {},
    problemLoading: false,
    problemError: null,
    ideClassId: null,
    ideAssignmentId: null,
    selectedSampleId: null,
    sampleRunBusy: false,
    sampleRunResult: null,
    sampleRunError: null,
    activeSubmission: null,
    pendingSubmit: null,
    submissions: [],
    submissionsNext: null,
    favorites: [],
    favoriteIds: new Set(),
    rankings: [],
    rankingsNextOffset: null,
    rankingsLoading: false,
    rankingsError: null,
    rankingDisplayName: null,
    rankingPrefInput: "",
    rankingPrefBusy: false,
    rankingPrefNotice: "",
    classes: [],
    assignmentsByClass: {},
    activeAssignmentKind: "single", // "single" | "homework"
    classroomLoading: false,
    classroomError: null,
    assignmentReport: null,
    assignmentGrade: null,
    assignmentAnalysis: null,
    analysisBusy: false,
    contests: [],
    contestsNext: null,
    contestsLoading: false,
    contestsError: null,
    contestDetail: null,
    contestProblems: [],
    contestScoreboard: null,
    contestRoomError: null,
    teacherProblems: [],
    teacherLoading: false,
    authBusy: false,
    authRequestId: null,
    globalError: null,
  },

  // Mutable prototype stores (allow creating contests/assignments/problems locally)
  problems: PUBLIC_PROBLEMS.map((p) => ({ ...p, tags: [...p.tags], statement: [...p.statement] })),
  contests: CONTESTS.map((c) => ({
    ...c,
    problems: c.problems.map((p) => ({ ...p })),
    scoreboard: c.scoreboard.map((r) => ({ ...r })),
    mySubmissions: c.mySubmissions.map((s) => ({ ...s })),
  })),
  classrooms: CLASSROOMS.map((c) => ({
    ...c,
    roster: c.roster.map((r) => ({ ...r })),
    assignments: c.assignments.map((a) => ({ ...a })),
  })),

  // Problem bank filters
  search: "",
  difficulty: "all",
  statusFilter: "all",
  tagFilter: "all",

  // Leaderboard filters & inspector
  lbSearch: "",
  lbScope: "all", // all | solo | school
  lbTier: "all",
  lbSort: "ac", // ac | rate | recent
  lbSelectedHandle: null,

  // Contests & Contest Room
  contestFilter: "all", // all | active | upcoming | ended
  activeContestId: "C-2026-01",
  contestTab: "problems", // problems | scoreboard | submissions
  scoreboardMode: "frozen", // frozen | final

  // IDE state
  problemId: "P1014",
  ideContext: "public", // public | assignment | contest
  ideContestLetter: "B",
  ideLeftTab: "statement", // statement | submissions
  language: "python",
  simOutcome: "AC",
  drawerCollapsed: false,
  isJudging: false,
  codeDrafts: {},
  submissions: [...INITIAL_SUBMISSIONS],
  latestJudgeId: INITIAL_SUBMISSIONS[0].id,

  // Classroom state
  classroomId: "2027-g11-a1",
  assignmentId: "wk-06",
  classroomTab: "grading", // grading | analytics | roster
  highlightedEvidenceId: null,
  inspectedCell: null,

  // Create Contest Form
  contestForm: {
    title: "2026 年 12 月高二选考周赛",
    visibility: "仅示例中学",
    startTime: "2026-12-06 14:00",
    freezeTime: "2026-12-06 16:00",
    endTime: "2026-12-06 17:00",
    penaltyMinutes: 20,
    allowUpsolving: true,
    selectedProblemIds: ["P1001", "P1014", "P1042"],
    error: "",
    createdId: null,
  },

  // Create Assignment Form
  assignmentForm: {
    classroomId: "2027-g11-a1",
    title: "第 7 周：图论拓扑排序与前缀和巩固",
    deadline: "2026-12-10 22:00",
    publishMode: "published",
    allowUpsolving: true,
    selectedProblemIds: ["P1014", "P1028"],
    error: "",
    createdId: null,
  },

  // Create Problem Form (R2)
  problemForm: {
    id: "P1120",
    title: "",
    difficulty: "basic",
    tags: "模拟, 前缀和",
    timeLimitMs: 1000,
    memoryLimitMb: 256,
    visibility: "public",
    statement: "输入正整数 N 与长度为 N 的数组，输出满足条件的子区间计数。",
    sampleIn: "4\n1 2 3 4",
    sampleOut: "4",
    hiddenCases: [
      { input: "5\n1 2 3 4 5\n", expected: "5\n" },
    ],
    error: "",
    createdId: null,
  },

  // Auth Form
  authTab: "login", // login | register
  authHandle: "",
  authPassword: "",
  authInviteCode: "",
  authNotice: "",
  authError: "",
};

function readUrlState() {
  const raw = window.location.hash.replace(/^#/, "");
  if (!raw) return;
  const params = new URLSearchParams(raw);
  if (VALID_VIEWS.includes(params.get("view"))) {
    state.view = params.get("view");
  }
  if (PERSONAS[params.get("persona")]) {
    state.persona = params.get("persona");
  }
  if (["full", "loading", "empty", "error"].includes(params.get("state"))) {
    state.dataState = params.get("state");
  }
  if (params.get("problem")) state.problemId = params.get("problem");
  if (params.get("contest")) state.activeContestId = params.get("contest");
  if (params.get("ctab")) state.contestTab = params.get("ctab");
  if (params.get("class")) state.classroomId = params.get("class");
  if (params.get("tab")) state.classroomTab = params.get("tab");
  if (params.get("q")) state.search = params.get("q");
  if (params.get("diff")) state.difficulty = params.get("diff");
}

function writeUrlState() {
  const params = new URLSearchParams();
  params.set("view", state.view);
  if (!isLive()) params.set("persona", state.persona);
  if (!isLive() && state.dataState !== "full") params.set("state", state.dataState);
  if (state.view === "ide") params.set("problem", state.problemId);
  if (state.view === "contest-room") {
    params.set("contest", state.activeContestId);
    params.set("ctab", state.contestTab);
  }
  if (state.view === "classroom") {
    params.set("class", state.classroomId);
    params.set("tab", state.classroomTab);
  }
  if (state.view === "problems") {
    if (state.search) params.set("q", state.search);
    if (state.difficulty !== "all") params.set("diff", state.difficulty);
  }
  const next = "#" + params.toString();
  if (window.location.hash !== next) {
    history.replaceState(null, "", next);
  }
}

function parseLocalDateTimeToUnix(str) {
  const cleaned = String(str || "").trim();
  if (!cleaned) return null;
  if (/^\d{9,12}$/.test(cleaned)) return Number(cleaned);
  const iso = cleaned.includes("T") ? cleaned : cleaned.replace(" ", "T");
  const ms = Date.parse(iso);
  if (!Number.isFinite(ms)) return null;
  return Math.floor(ms / 1000);
}

function escapeHtml(str) {
  return String(str)
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function isLive() {
  return state.backendMode === "live";
}

function formatApiErr(err) {
  if (!err) return { message: "请求失败", requestId: null };
  if (err instanceof API.ApiError) {
    return { message: err.userMessage || err.message, requestId: err.requestId || null };
  }
  return { message: err.message || "网络请求失败", requestId: null };
}

function renderApiBanner(errOrMsg, kind = "error") {
  if (!errOrMsg) return "";
  const msg = typeof errOrMsg === "string" ? errOrMsg : errOrMsg.message;
  const reqId = typeof errOrMsg === "string" ? null : errOrMsg.requestId;
  const cls = kind === "ok" ? "api-banner api-banner--ok" : "api-banner api-banner--error";
  return `
    <div class="${cls}" role="${kind === "error" ? "alert" : "status"}">
      <span>${escapeHtml(msg)}</span>
      ${reqId ? `<span class="api-banner__code">${escapeHtml(reqId)}</span>` : ""}
    </div>
  `;
}

function toEditorLang(lang) {
  return lang === "cpp" ? "cpp" : "python";
}

function toApiLang(lang) {
  if (!isLive()) return lang;
  const enabled = state.live.languages.length ? state.live.languages : ["python3", "cpp"];
  if (enabled.includes(lang)) return lang;
  if (lang === "python" && enabled.includes("python3")) return "python3";
  if (lang === "python3" && enabled.includes("python")) return "python";
  return enabled[0];
}

function formatLangLabel(lang) {
  if (lang === "python3" || lang === "python") return "Python 3";
  if (lang === "cpp") return "C++20";
  return String(lang || "Python 3");
}

function normalizeLiveProblemSummary(p) {
  const pid = p.problem_id || p.id;
  const mySubs = state.live.submissions.filter((s) => s.problemId === pid);
  let status = "NONE";
  if (mySubs.some((s) => s.verdict === "AC")) status = "AC";
  else if (mySubs.some((s) => s.verdict !== "NONE" && s.verdict !== "SYS")) status = "WA";
  return {
    id: pid,
    version: p.revision || "v1",
    title: p.title || pid,
    difficulty: DIFFICULTIES[p.difficulty] ? p.difficulty : "unrated",
    tags: Array.isArray(p.tags) ? p.tags : [],
    status,
    timeLimitMs: p.limits?.time_ms ?? 1000,
    memoryLimitMb: p.limits?.memory_mib ?? 256,
    acceptedCount: p.accepted_count ?? null,
    attemptCount: p.attempt_count ?? null,
    statement: typeof p.statement === "string"
      ? p.statement.split(/\n{2,}/).map((s) => s.trim()).filter(Boolean)
      : Array.isArray(p.statement)
      ? p.statement
      : ["暂无题面说明。"],
    samples: Array.isArray(p.samples)
      ? p.samples.map((s, idx) => ({
          id: s.id || `sample-${idx + 1}`,
          input: s.input ?? "",
          expected: s.expected ?? "",
        }))
      : [],
    sampleIn: p.samples?.[0]?.input ?? "",
    sampleOut: p.samples?.[0]?.expected ?? "",
    starterPython: "# 在此编写你的 Python 3 代码\n",
    starterCpp: "#include <iostream>\nusing namespace std;\n\nint main() {\n    ios::sync_with_stdio(false);\n    cin.tie(nullptr);\n    return 0;\n}\n",
  };
}

function normalizeLiveSubmission(s) {
  const verdict = s.state === "finished"
    ? API.mapBackendVerdict(s.result, s.score_basis_points)
    : "NONE";
  const ctxMap = { public: "公开练习", assignment: "班级作业", contest: "竞赛" };
  return {
    id: s.submission_id || s.id,
    problemId: s.problem_id || s.problemId,
    version: s.revision || "v1",
    context: ctxMap[s.context] || s.context || "公开练习",
    language: formatLangLabel(s.language),
    rawLanguage: s.language || "python3",
    state: s.state || "finished",
    rawResult: s.result,
    verdict,
    score: API.formatBasisPoints(s.score_basis_points),
    scoreBasisPoints: s.score_basis_points ?? null,
    timeMs: s.time_ms ?? null,
    memoryKb: s.memory_kb ?? null,
    receivedAt: s.received_at ? API.formatUnixTime(s.received_at, { includeYear: true, includeSeconds: true }) : "—",
    note: s.state === "queued"
      ? "排队中…"
      : s.state === "running"
      ? "正在沙箱评测…"
      : API.formatBackendVerdictLabel(s.result),
    testcases: [],
  };
}

function getPersona() {
  if (isLive()) {
    const v = state.live.viewer;
    if (!v) {
      return {
        id: "guest",
        label: "游客",
        username: "访客",
        handle: "guest",
        initials: "访",
        org: null,
        classLabel: null,
        publicSolved: 0,
        canSubmit: false,
        hasClassroom: false,
        isTeacher: false,
      };
    }
    const isTeacher = v.role === "teacher";
    const hasClassroom = state.live.entries.includes("classroom");
    const solved = state.live.profile?.public_solved ?? 0;
    const firstCls = state.live.classes[0];
    return {
      id: isTeacher ? "teacher" : "student",
      label: isTeacher ? "任课教师" : "学生",
      username: v.id,
      handle: v.id,
      initials: String(v.id || "U").slice(0, 1).toUpperCase(),
      org: isTeacher ? "教师账号" : "学生账号",
      classLabel: firstCls ? `${firstCls.academic_year} ${firstCls.grade}年级 ${firstCls.label}` : "",
      publicSolved: solved,
      canSubmit: true,
      hasClassroom,
      isTeacher,
    };
  }
  return PERSONAS[state.persona] || PERSONAS.teacher;
}

function getActiveProblemsList() {
  return isLive() ? state.live.problems : state.problems;
}

function getProblem(id) {
  if (isLive()) {
    const detailKey = getIdeDetailCacheKey(id);
    if (state.live.problemDetails[detailKey]) return state.live.problemDetails[detailKey];
    if (state.live.problemDetails[`public:${id}`]) return state.live.problemDetails[`public:${id}`];
    const found = state.live.problems.find((p) => p.id === id);
    if (found) return found;
    if (state.live.problems.length > 0) return state.live.problems[0];
    return {
      id: id || "loading",
      version: "v1",
      title: id || "加载中",
      difficulty: "unrated",
      tags: [],
      status: "NONE",
      timeLimitMs: 1000,
      memoryLimitMb: 256,
      acceptedCount: null,
      attemptCount: null,
      statement: ["正在从服务端加载题面…"],
      samples: [],
      sampleIn: "",
      sampleOut: "",
      starterPython: "",
      starterCpp: "",
    };
  }
  return state.problems.find((p) => p.id === id) || state.problems[0];
}

function getIdeDetailCacheKey(pid = state.problemId) {
  if (state.ideContext === "assignment" && state.live.ideClassId && state.live.ideAssignmentId) {
    return `assignment:${state.live.ideClassId}:${state.live.ideAssignmentId}`;
  }
  if (state.ideContext === "contest" && state.activeContestId) {
    return `contest:${state.activeContestId}:${pid}`;
  }
  return `public:${pid}`;
}

function getContest(id) {
  if (isLive()) {
    if (state.live.contestDetail && state.live.contestDetail.id === id) return state.live.contestDetail;
    return state.live.contests.find((c) => c.id === id) || state.live.contests[0] || null;
  }
  return state.contests.find((c) => c.id === id) || state.contests[0];
}

function getClassroom(id = state.classroomId) {
  return state.classrooms.find((c) => c.id === id) || state.classrooms[0];
}

function getAssignment(classroom) {
  return classroom.assignments.find((a) => a.id === state.assignmentId) || classroom.assignments[0];
}

function getCodeFor(problem, lang) {
  const editorLang = toEditorLang(lang);
  const key = `${problem.id}:${editorLang}`;
  if (state.codeDrafts[key] !== undefined) return state.codeDrafts[key];
  return editorLang === "python" ? (problem.starterPython || "") : (problem.starterCpp || "");
}

function renderDifficultyBadge(diffKey) {
  const d = DIFFICULTIES[diffKey] || DIFFICULTIES.unrated;
  return `<span class="rule-badge ${d.cls}">${escapeHtml(d.label)}</span>`;
}

function renderVerdictBadge(verdictCode) {
  const v = VERDICTS[verdictCode] || VERDICTS.NONE;
  return `<span class="rule-badge ${v.cls}">${escapeHtml(v.label)}</span>`;
}

function renderContestStatusBadge(status, label) {
  const cls =
    status === "frozen"
      ? "verdict--upsolve"
      : status === "running"
      ? "verdict--ac"
      : status === "upcoming"
      ? "verdict--partial"
      : "verdict--none";
  return `<span class="rule-badge ${cls}">${escapeHtml(label)}</span>`;
}

// ─── Live Backend Synchronization Engine ─────────────────────────────────
function normalizeLiveContest(c) {
  const nowSec = Math.floor(Date.now() / 1000);
  const startsAt = c.starts_at ?? 0;
  const endsAt = c.ends_at ?? 0;
  const freezeAt = c.freeze_at ?? null;
  let status = "upcoming";
  let statusLabel = "报名中";
  if (nowSec >= endsAt && endsAt > 0) {
    status = "ended";
    statusLabel = "已结束";
  } else if (nowSec >= startsAt && startsAt > 0) {
    if (freezeAt && nowSec >= freezeAt && !c.unfrozen) {
      status = "frozen";
      statusLabel = "封榜中";
    } else {
      status = "running";
      statusLabel = "进行中";
    }
  }
  return {
    id: c.contest_id || c.id,
    title: c.title || c.contest_id,
    format: c.format || "ACM",
    visibility: c.eligibility?.kind === "restricted" ? "受限报名" : "公开报名",
    status,
    statusLabel,
    startsAt,
    freezeAt,
    endsAt,
    startTime: startsAt ? API.formatUnixTime(startsAt, { includeSeconds: true }) : "—",
    freezeTime: freezeAt ? API.formatUnixTime(freezeAt, { includeSeconds: true }) : "—",
    endTime: endsAt ? API.formatUnixTime(endsAt, { includeSeconds: true }) : "—",
    penaltyMinutes: c.rules?.penalty_minutes_per_wrong_before_first_ac ?? 20,
    allowUpsolving: true,
    registeredCount: c.registered_count ?? "—",
    isRegistered: Boolean(c.registered),
    registrationOpen: Boolean(c.registration_open),
    registrationEligible: Boolean(c.registration_eligible),
    isOrganizer: Boolean(c.organizer),
    frozen: Boolean(c.frozen),
    ruleSummary: `${c.format || "ACM"} 赛制`,
    problems: [],
    scoreboard: [],
    mySubmissions: [],
  };
}

function applyBootstrap(bs) {
  state.live.viewer = bs?.viewer || null;
  state.live.entries = Array.isArray(bs?.entries) ? bs.entries : ["practice"];
  state.live.globalError = null;
}

function clearLiveUserCaches() {
  state.live.profile = null;
  state.live.submissions = [];
  state.live.submissionsNext = null;
  state.live.favorites = [];
  state.live.favoriteIds = new Set();
  state.live.rankingDisplayName = null;
  state.live.rankingPrefInput = "";
  state.live.rankingPrefNotice = "";
  state.live.classes = [];
  state.live.assignmentsByClass = {};
  state.live.assignmentReport = null;
  state.live.assignmentGrade = null;
  state.live.assignmentAnalysis = null;
  state.live.contests = [];
  state.live.contestDetail = null;
  state.live.contestProblems = [];
  state.live.contestScoreboard = null;
  state.live.teacherProblems = [];
  state.live.sampleRunResult = null;
  state.live.sampleRunError = null;
  state.live.activeSubmission = null;
  state.live.pendingSubmit = null;
}

async function hydrateLiveInitialData() {
  if (!isLive()) return;
  const tasks = [
    API.getEnabledLanguages()
      .then((res) => {
        if (Array.isArray(res?.languages) && res.languages.length > 0) {
          state.live.languages = res.languages;
          if (!res.languages.includes(toApiLang(state.language))) {
            state.language = toEditorLang(res.languages[0]);
          }
        }
      })
      .catch(() => {}),
    loadLiveProblems({ append: false, silent: true }),
    loadLiveRankings({ silent: true }),
  ];

  if (state.live.viewer) {
    tasks.push(
      API.getMyProfile()
        .then((p) => { state.live.profile = p; })
        .catch(() => {}),
      API.listMySubmissions({ limit: 25 })
        .then((res) => {
          state.live.submissions = (res?.entries || []).map(normalizeLiveSubmission);
          state.live.submissionsNext = res?.next ?? null;
          refreshLiveProblemStatuses();
        })
        .catch(() => {}),
      API.listFavorites({ limit: 100 })
        .then((res) => {
          state.live.favorites = (res?.problems || []).map(normalizeLiveProblemSummary);
          state.live.favoriteIds = new Set(state.live.favorites.map((p) => p.id));
        })
        .catch(() => {}),
      API.getRankingPreferences()
        .then((res) => {
          state.live.rankingDisplayName = res?.display_name ?? null;
          state.live.rankingPrefInput = state.live.rankingDisplayName || state.live.viewer?.id || "";
        })
        .catch(() => {})
    );
    if (state.live.entries.includes("classroom")) {
      tasks.push(
        API.listMyClasses()
          .then((res) => {
            state.live.classes = res?.classes || [];
            if (state.live.classes.length > 0 && !state.live.classes.some((c) => c.class_id === state.classroomId)) {
              state.classroomId = state.live.classes[0].class_id;
            }
          })
          .catch(() => {})
      );
    }
    if (state.live.entries.includes("contests")) {
      tasks.push(loadLiveContests({ silent: true }));
    }
  }

  await Promise.all(tasks);
  if (state.live.problems.length > 0 && !state.live.problems.some((p) => p.id === state.problemId)) {
    state.problemId = state.live.problems[0].id;
  }
}

function refreshLiveProblemStatuses() {
  if (!isLive()) return;
  for (const p of state.live.problems) {
    const subs = state.live.submissions.filter((s) => s.problemId === p.id);
    if (subs.some((s) => s.verdict === "AC")) p.status = "AC";
    else if (subs.some((s) => s.verdict !== "NONE" && s.verdict !== "SYS")) p.status = "WA";
    else p.status = "NONE";
  }
}

async function loadLiveProblems({ append = false, silent = false } = {}) {
  if (!isLive()) return;
  state.live.problemsLoading = true;
  state.live.problemsError = null;
  if (!silent) render();

  const params = { limit: 25 };
  if (state.difficulty !== "all") params.difficulty = state.difficulty;
  if (state.tagFilter !== "all") params.tag = state.tagFilter;
  const q = state.search.trim();
  if (q) params.title = q;
  if (state.live.viewer && state.statusFilter !== "all") {
    if (state.statusFilter === "AC") params.progress = "solved";
    else if (state.statusFilter === "WA") params.progress = "attempted";
    else if (state.statusFilter === "NONE") params.progress = "unattempted";
  }
  if (append && state.live.problemsNext) {
    params.after = state.live.problemsNext;
  }

  try {
    let res = await API.listPublicProblems(params);
    // If title search returned 0 items and query looks like an exact ID, also try exact id lookup
    if (!append && q && (!res.problems || res.problems.length === 0)) {
      const byId = await API.listPublicProblems({ ...params, title: undefined, id: q }).catch(() => null);
      if (byId && Array.isArray(byId.problems) && byId.problems.length > 0) {
        res = byId;
      }
    }
    const items = (res?.problems || []).map(normalizeLiveProblemSummary);
    state.live.problems = append ? [...state.live.problems, ...items] : items;
    state.live.problemsNext = res?.next ?? null;
  } catch (err) {
    state.live.problemsError = formatApiErr(err);
  } finally {
    state.live.problemsLoading = false;
    if (!silent) render();
  }
}

async function loadLiveProblemDetail(problemId = state.problemId) {
  if (!isLive() || !problemId) return;
  const cacheKey = getIdeDetailCacheKey(problemId);
  state.live.problemLoading = true;
  state.live.problemError = null;
  render();

  try {
    let raw;
    if (state.ideContext === "assignment" && state.live.ideClassId && state.live.ideAssignmentId) {
      raw = await API.getAssignmentProblem(state.live.ideClassId, state.live.ideAssignmentId);
    } else if (state.ideContext === "contest" && state.activeContestId) {
      raw = await API.getContestProblem(state.activeContestId, problemId);
    } else {
      raw = await API.getPublicProblem(problemId);
    }
    const norm = normalizeLiveProblemSummary(raw);
    state.live.problemDetails[cacheKey] = norm;
    if (norm.samples.length > 0 && !norm.samples.some((s) => s.id === state.live.selectedSampleId)) {
      state.live.selectedSampleId = norm.samples[0].id;
    }
  } catch (err) {
    state.live.problemError = formatApiErr(err);
  } finally {
    state.live.problemLoading = false;
    render();
  }
}

async function loadLiveRankings({ silent = false } = {}) {
  if (!isLive()) return;
  state.live.rankingsLoading = true;
  state.live.rankingsError = null;
  if (!silent) render();

  try {
    const res = await API.listPracticeRankings({ offset: 0, limit: 50 });
    state.live.rankings = res?.entries || [];
    state.live.rankingsNextOffset = res?.next_offset ?? null;
    if (state.live.viewer) {
      const pref = await API.getRankingPreferences().catch(() => null);
      if (pref) {
        state.live.rankingDisplayName = pref.display_name ?? null;
        if (!state.live.rankingPrefInput) {
          state.live.rankingPrefInput = state.live.rankingDisplayName || state.live.viewer.id;
        }
      }
    }
  } catch (err) {
    state.live.rankingsError = formatApiErr(err);
  } finally {
    state.live.rankingsLoading = false;
    if (!silent) render();
  }
}

async function loadLiveContests({ silent = false } = {}) {
  if (!isLive() || !state.live.viewer) return;
  state.live.contestsLoading = true;
  state.live.contestsError = null;
  if (!silent) render();

  try {
    const res = await API.listContests({ limit: 50 });
    state.live.contests = (res?.contests || []).map(normalizeLiveContest);
    state.live.contestsNext = res?.next ?? null;
    if (state.live.contests.length > 0 && !state.live.contests.some((c) => c.id === state.activeContestId)) {
      state.activeContestId = state.live.contests[0].id;
    }
  } catch (err) {
    state.live.contestsError = formatApiErr(err);
  } finally {
    state.live.contestsLoading = false;
    if (!silent) render();
  }
}

async function loadLiveContestRoom(contestId = state.activeContestId) {
  if (!isLive() || !state.live.viewer || !contestId) return;
  state.live.contestRoomError = null;
  render();
  try {
    const detailRaw = await API.getContest(contestId);
    const detail = normalizeLiveContest(detailRaw);
    const [rulesRes, probsRes, sbRes] = await Promise.all([
      API.getContestRules(contestId).catch(() => null),
      API.listContestProblems(contestId).catch(() => ({ problems: [] })),
      API.getContestScoreboard(contestId).catch(() => null),
    ]);
    if (rulesRes) {
      detail.format = rulesRes.format || detail.format;
      detail.penaltyMinutes = rulesRes.penalty_minutes_per_wrong_before_first_ac ?? detail.penaltyMinutes;
    }
    state.live.contestDetail = detail;
    state.live.contestProblems = (probsRes?.problems || []).map((p, idx) => ({
      letter: String.fromCharCode(65 + idx),
      problemId: p.problem_id,
      version: p.revision || "v1",
      title: p.title || p.problem_id,
    }));
    state.live.contestScoreboard = sbRes;
  } catch (err) {
    state.live.contestRoomError = formatApiErr(err);
  }
  render();
}

async function loadLiveClassesAndAssignments() {
  if (!isLive() || !state.live.viewer) return;
  state.live.classroomLoading = true;
  state.live.classroomError = null;
  render();
  try {
    const clsRes = await API.listMyClasses();
    state.live.classes = clsRes?.classes || [];
    if (state.live.classes.length === 0) {
      state.live.classroomLoading = false;
      render();
      return;
    }
    if (!state.live.classes.some((c) => c.class_id === state.classroomId)) {
      state.classroomId = state.live.classes[0].class_id;
    }
    await loadLiveClassItems(state.classroomId);
  } catch (err) {
    state.live.classroomError = formatApiErr(err);
  } finally {
    state.live.classroomLoading = false;
    render();
  }
}

async function loadLiveClassItems(classId) {
  if (!isLive() || !classId) return;
  const [singleRes, hwRes] = await Promise.all([
    API.listClassAssignments(classId, { limit: 50 }).catch(() => ({ assignments: [] })),
    API.listHomework(classId).catch(() => ({ homework: [] })),
  ]);
  const singles = (singleRes?.assignments || []).map((a) => ({
    kind: "single",
    id: a.assignment_id,
    classId: a.class_id || classId,
    title: `${a.assignment_id} (${a.problem_id})`,
    problemId: a.problem_id,
    revision: a.revision,
    deadline: a.deadline ? API.formatUnixTime(a.deadline, { includeSeconds: true }) : "—",
    raw: a,
  }));
  const homeworks = (hwRes?.homework || []).map((h) => ({
    kind: "homework",
    id: `hw:${h.homework_id}`,
    homeworkId: h.homework_id,
    classId: h.class_id || classId,
    title: h.definition?.title || h.homework_id,
    published: Boolean(h.published),
    questions: h.questions || [],
    problems: h.definition?.problems || [],
    deadline: h.definition?.deadline ? API.formatUnixTime(h.definition.deadline, { includeSeconds: true }) : "—",
    raw: h,
  }));
  const combined = [...homeworks, ...singles];
  state.live.assignmentsByClass[classId] = combined;
  if (combined.length > 0 && !combined.some((x) => x.id === state.assignmentId)) {
    state.assignmentId = combined[0].id;
  }
  await loadLiveSelectedAssignmentData(classId, state.assignmentId);
}

async function loadLiveSelectedAssignmentData(classId, itemId) {
  const list = state.live.assignmentsByClass[classId] || [];
  const item = list.find((x) => x.id === itemId) || list[0];
  state.live.assignmentReport = null;
  state.live.assignmentGrade = null;
  state.live.assignmentAnalysis = null;
  if (!item) return;

  const isTeacher = state.live.viewer?.role === "teacher";
  try {
    if (item.kind === "homework") {
      if (isTeacher) {
        state.live.assignmentReport = await API.getHomeworkReport(classId, item.homeworkId).catch(() => null);
        const firstAid = item.questions?.[0]?.assignment_id;
        if (firstAid) {
          state.live.assignmentAnalysis = await API.getHomeworkAnalysis(classId, firstAid).catch(() => null);
        }
      } else {
        state.live.assignmentGrade = await API.getHomeworkGrade(classId, item.homeworkId).catch(() => null);
      }
    } else {
      if (isTeacher) {
        const [rep, ana] = await Promise.all([
          API.getAssignmentReport(classId, item.id).catch(() => null),
          API.getAssignmentAnalysis(classId, item.id).catch(() => null),
        ]);
        state.live.assignmentReport = rep;
        state.live.assignmentAnalysis = ana;
      } else {
        state.live.assignmentGrade = await API.getAssignmentGrade(classId, item.id).catch(() => null);
      }
    }
  } catch (err) {
    state.live.classroomError = formatApiErr(err);
  }
}

async function loadLiveTeacherProblems() {
  if (!isLive() || state.live.viewer?.role !== "teacher") return;
  state.live.teacherLoading = true;
  render();
  try {
    const res = await API.listTeacherProblems({ limit: 50 });
    state.live.teacherProblems = res?.problems || [];
  } catch {}
  state.live.teacherLoading = false;
  render();
}

async function loadLiveDataForCurrentView() {
  if (!isLive()) return;
  if (state.view === "problems") {
    await loadLiveProblems({ append: false });
  } else if (state.view === "ide") {
    await loadLiveProblemDetail(state.problemId);
  } else if (state.view === "leaderboard") {
    await loadLiveRankings();
  } else if (state.view === "contests") {
    await loadLiveContests();
  } else if (state.view === "contest-room") {
    await loadLiveContestRoom(state.activeContestId);
  } else if (state.view === "classroom" || state.view === "create-assignment") {
    await loadLiveClassesAndAssignments();
  } else if (state.view === "create-problem") {
    await loadLiveTeacherProblems();
  } else if (state.view === "profile" && state.live.viewer) {
    const [prof, subs, favs, pref] = await Promise.all([
      API.getMyProfile().catch(() => null),
      API.listMySubmissions({ limit: 25 }).catch(() => null),
      API.listFavorites({ limit: 100 }).catch(() => null),
      API.getRankingPreferences().catch(() => null),
    ]);
    if (prof) state.live.profile = prof;
    if (subs) {
      state.live.submissions = (subs.entries || []).map(normalizeLiveSubmission);
      state.live.submissionsNext = subs.next ?? null;
    }
    if (favs) {
      state.live.favorites = (favs.problems || []).map(normalizeLiveProblemSummary);
      state.live.favoriteIds = new Set(state.live.favorites.map((p) => p.id));
    }
    if (pref) {
      state.live.rankingDisplayName = pref.display_name ?? null;
      state.live.rankingPrefInput = state.live.rankingDisplayName || state.live.viewer.id;
    }
    render();
  } else if (state.view === "home") {
    await hydrateLiveInitialData();
    render();
  }
}

async function toggleLiveFavorite(problemId) {
  if (!isLive() || !state.live.viewer || !problemId) return;
  const currentlyFav = state.live.favoriteIds.has(problemId);
  try {
    if (currentlyFav) {
      await API.removeFavorite(problemId);
      state.live.favoriteIds.delete(problemId);
      state.live.favorites = state.live.favorites.filter((p) => p.id !== problemId);
    } else {
      await API.addFavorite(problemId);
      state.live.favoriteIds.add(problemId);
      const p = getProblem(problemId);
      if (p && !state.live.favorites.some((x) => x.id === problemId)) {
        state.live.favorites.unshift(p);
      }
    }
    render();
  } catch (err) {
    state.live.globalError = formatApiErr(err);
    render();
  }
}

async function runLiveSample() {
  if (!isLive() || !state.live.viewer || state.live.sampleRunBusy) return;
  const problem = getProblem(state.problemId);
  const sampleId = state.live.selectedSampleId || problem.samples?.[0]?.id;
  if (!sampleId) {
    state.live.sampleRunError = { message: "当前题目无公开样例可试跑", requestId: null };
    state.drawerCollapsed = false;
    render();
    return;
  }
  const source = ideEditor ? ideEditor.getValue() : getCodeFor(problem, state.language);
  const apiLang = toApiLang(state.language);
  let scope = { kind: "practice" };
  if (state.ideContext === "assignment" && state.live.ideClassId && state.live.ideAssignmentId) {
    scope = { kind: "assignment", class_id: state.live.ideClassId, assignment_id: state.live.ideAssignmentId };
  } else if (state.ideContext === "contest" && state.activeContestId) {
    scope = { kind: "contest", contest_id: state.activeContestId };
  }

  state.live.sampleRunBusy = true;
  state.live.sampleRunError = null;
  state.drawerCollapsed = false;
  render();

  try {
    const res = await API.runSample({
      scope,
      problem_id: problem.id,
      revision: problem.version,
      sample_id: sampleId,
      language: apiLang,
      source,
    });
    state.live.sampleRunResult = res;
  } catch (err) {
    state.live.sampleRunError = formatApiErr(err);
  } finally {
    state.live.sampleRunBusy = false;
    render();
  }
}

async function runLiveSubmission() {
  if (!isLive() || !state.live.viewer || state.isJudging) return;
  const problem = getProblem(state.problemId);
  const source = ideEditor ? ideEditor.getValue() : getCodeFor(problem, state.language);
  const apiLang = toApiLang(state.language);
  const submitKey = `${state.ideContext}:${problem.id}:${problem.version}:${apiLang}:${source}`;

  let pending = state.live.pendingSubmit;
  if (!pending || pending.key !== submitKey) {
    pending = {
      key: submitKey,
      requestId: API.createRequestId(),
      payload: {
        problem_id: problem.id,
        revision: problem.version,
        language: apiLang,
        source,
      },
    };
    state.live.pendingSubmit = pending;
  }

  state.isJudging = true;
  state.drawerCollapsed = false;
  state.live.activeSubmission = {
    id: null,
    state: "queued",
    verdict: "NONE",
    score: null,
    scoreBasisPoints: null,
    note: "正在提交至评测队列…",
    details: null,
    diagnostic: null,
    source,
    error: null,
  };
  render();

  try {
    let receipt;
    if (state.ideContext === "assignment" && state.live.ideClassId && state.live.ideAssignmentId) {
      receipt = await API.submitAssignment(state.live.ideClassId, state.live.ideAssignmentId, {
        language: apiLang,
        source,
        idempotencyKey: pending.requestId,
      });
    } else if (state.ideContext === "contest" && state.activeContestId) {
      receipt = await API.submitContestProblem(state.activeContestId, problem.id, {
        revision: problem.version,
        language: apiLang,
        source,
        idempotencyKey: pending.requestId,
      });
    } else {
      receipt = await API.submitPractice({
        ...pending.payload,
        request_id: pending.requestId,
      });
    }

    // 202 accepted: clear pending retry key
    state.live.pendingSubmit = null;
    const subId = receipt.submission_id;
    state.latestJudgeId = subId;
    state.live.activeSubmission = {
      id: subId,
      problemId: problem.id,
      version: problem.version,
      language: formatLangLabel(apiLang),
      context: state.ideContext === "assignment" ? "班级作业" : state.ideContext === "contest" ? `竞赛 ${state.activeContestId}` : "公开练习",
      state: "queued",
      verdict: "NONE",
      score: null,
      scoreBasisPoints: null,
      receivedAt: API.formatUnixTime(Math.floor(Date.now() / 1000), { includeSeconds: true }),
      note: "已进入队列，等待沙箱评测…",
      details: null,
      diagnostic: null,
      source,
      error: null,
    };
    render();

    const finalStatus = await API.pollSubmission(subId, {
      onTick: (st) => {
        if (!state.live.activeSubmission || state.live.activeSubmission.id !== subId) return;
        state.live.activeSubmission.state = st.state;
        state.live.activeSubmission.note = st.state === "running" ? "沙箱评测运行中…" : "排队中…";
        render();
      },
    });

    const finalVerdict = API.mapBackendVerdict(finalStatus.result, finalStatus.score_basis_points);
    const [details, diag] = await Promise.all([
      API.getSubmissionDetails(subId).catch(() => null),
      finalVerdict === "CE" ? API.getCompilationDiagnostic(subId).catch(() => null) : Promise.resolve(null),
    ]);

    state.live.activeSubmission = {
      ...state.live.activeSubmission,
      state: finalStatus.state,
      rawResult: finalStatus.result,
      verdict: finalVerdict,
      score: API.formatBasisPoints(finalStatus.score_basis_points),
      scoreBasisPoints: finalStatus.score_basis_points,
      note: API.formatBackendVerdictLabel(finalStatus.result),
      details,
      diagnostic: diag,
      error: null,
    };

    // Refresh user history, profile, and rankings in background
    Promise.all([
      API.listMySubmissions({ limit: 25 }).then((res) => {
        state.live.submissions = (res?.entries || []).map(normalizeLiveSubmission);
        state.live.submissionsNext = res?.next ?? null;
        refreshLiveProblemStatuses();
      }).catch(() => {}),
      API.getMyProfile().then((p) => { state.live.profile = p; }).catch(() => {}),
      loadLiveRankings({ silent: true }),
    ]).then(() => {
      if (state.view === "ide") updateIdeInPlace();
    });
  } catch (err) {
    state.live.activeSubmission = {
      ...(state.live.activeSubmission || {}),
      state: "error",
      verdict: "SYS",
      error: formatApiErr(err),
      note: formatApiErr(err).message,
    };
  } finally {
    state.isJudging = false;
    render();
  }
}

async function inspectLiveSubmission(subId) {
  if (!isLive() || !subId) return;
  const sub = state.live.submissions.find((s) => s.id === subId);
  state.latestJudgeId = subId;
  state.drawerCollapsed = false;
  state.live.activeSubmission = {
    ...(sub || { id: subId, problemId: state.problemId, version: "v1", language: "Python 3", context: "公开练习", verdict: "NONE", receivedAt: "—" }),
    details: null,
    diagnostic: null,
    source: null,
    loadingDetails: true,
    error: null,
  };
  render();

  try {
    const [status, details, diag, srcRes] = await Promise.all([
      API.getSubmissionStatus(subId).catch(() => null),
      API.getSubmissionDetails(subId).catch(() => null),
      API.getCompilationDiagnostic(subId).catch(() => null),
      API.getSubmissionSource(subId).catch(() => null),
    ]);
    const verdict = status ? API.mapBackendVerdict(status.result, status.score_basis_points) : (sub?.verdict || "NONE");
    state.live.activeSubmission = {
      ...state.live.activeSubmission,
      state: status?.state || "finished",
      rawResult: status?.result ?? sub?.rawResult,
      verdict,
      score: status ? API.formatBasisPoints(status.score_basis_points) : sub?.score ?? null,
      scoreBasisPoints: status?.score_basis_points ?? sub?.scoreBasisPoints ?? null,
      note: status ? API.formatBackendVerdictLabel(status.result) : sub?.note || "",
      details,
      diagnostic: diag,
      source: srcRes?.source ?? null,
      rawLanguage: srcRes?.language ?? sub?.rawLanguage,
      loadingDetails: false,
    };
  } catch (err) {
    state.live.activeSubmission.loadingDetails = false;
    state.live.activeSubmission.error = formatApiErr(err);
  }
  render();
}

function renderUserLevel(name, publicSolved) {
  const lvl = resolveUserLevel(publicSolved);
  return `<span class="user-level ${lvl.cls}"><span class="user-level__name">${escapeHtml(name)}</span><span class="user-level__tier">${escapeHtml(lvl.name)}</span></span>`;
}

function renderDataStatePanel(screenLabel) {
  if (state.dataState === "loading") {
    return `
      <section aria-label="${escapeHtml(screenLabel)}加载中" class="skeleton-stack">
        <div class="skeleton-row"></div>
        <div class="skeleton-row"></div>
        <div class="skeleton-row"></div>
        <div class="skeleton-row"></div>
        <div class="skeleton-row"></div>
      </section>
    `;
  }
  if (state.dataState === "empty") {
    return `
      <section class="state-panel" role="status">
        <h2>当前视图暂无可展示记录</h2>
        <p>${escapeHtml(screenLabel)}尚无匹配数据。你可以清空筛选条件，或切回完整演示样本查看字段排布。</p>
        <button class="btn btn--primary" type="button" data-action="restore-full">恢复完整样本数据</button>
      </section>
    `;
  }
  if (state.dataState === "error") {
    return `
      <section class="state-panel state-panel--error" role="alert">
        <h2>未能加载${escapeHtml(screenLabel)}数据</h2>
        <p>服务接口返回超时或权限校验未通过（例如请求了未授权班级或未开始比赛的私题）。请核对身份后重试。</p>
        <button class="btn" type="button" data-action="restore-full">重新请求数据</button>
      </section>
    `;
  }
  return null;
}

// ─── View 0: Persona-Aware OJ Home ───────────────────────────────────────
function renderHomeView() {
  const persona = getPersona();
  const statePanel = isLive() ? null : renderDataStatePanel("首页");
  const lvl = resolveUserLevel(persona.publicSolved);
  const learners = getSortedLearners();
  const topFive = learners.slice(0, 5);
  const activeProblems = getActiveProblemsList();
  const activeContests = isLive() ? state.live.contests : state.contests;
  const activeSubmissions = isLive() ? state.live.submissions : state.submissions;
  const firstProbId = activeProblems[0]?.id || "P1014";

  const diffCounts = Object.fromEntries(DIFF_ORDER.map((k) => [k, 0]));
  for (const p of activeProblems) {
    if (diffCounts[p.difficulty] !== undefined) diffCounts[p.difficulty] += 1;
  }

  let heading = `欢迎回来，${persona.username}`;
  let subtitle = "";
  let headActions = "";
  if (persona.id === "guest") {
    heading = "CodeNexus";
    subtitle = "算法训练、ACM 竞赛与在线评测";
    headActions = `
      <button class="btn" type="button" data-nav="auth">登录 / 注册</button>
      <button class="btn btn--primary" type="button" data-nav="problems">浏览题库</button>
    `;
  } else if (persona.isTeacher) {
    heading = `欢迎回来，${persona.username}`;
    subtitle = persona.classLabel ? `${persona.org} / ${persona.classLabel}` : `${persona.org}`;
    headActions = `
      <button class="btn" type="button" data-nav="create-assignment">新建作业</button>
      <button class="btn btn--primary" type="button" data-open-classroom-tab="grading">作业核分</button>
    `;
  } else if (persona.hasClassroom && (!isLive() || state.live.classes.length > 0)) {
    heading = `欢迎回来，${persona.username}`;
    subtitle = persona.classLabel ? `${persona.classLabel} / ${lvl.name}` : `学生 / ${lvl.name}`;
    headActions = `
      <button class="btn" type="button" data-nav="contests">进入竞赛</button>
      <button class="btn btn--primary" type="button" data-open-problem="${escapeHtml(firstProbId)}" data-context="public">开始做题</button>
    `;
  } else {
    heading = `欢迎回来，${persona.username}`;
    subtitle = `公开刷题 / ${lvl.name}`;
    headActions = `
      <button class="btn" type="button" data-nav="contests">进入竞赛</button>
      <button class="btn btn--primary" type="button" data-open-problem="${escapeHtml(firstProbId)}" data-context="public">开始做题</button>
    `;
  }

  // Left Col Section 1: Role-Aware Focus
  let focusSectionHtml = "";
  if (persona.isTeacher && !isLive()) {
    const cls = getClassroom("2027-g11-a1");
    const asgn = cls.assignments[0];
    const totalStu = asgn.gradeRows.length;
    const submittedStu = asgn.gradeRows.filter((r) => r.summaryState !== "未交").length;
    const upsolveStu = asgn.gradeRows.filter((r) => r.upsolveCount > 0).length;
    const missingStu = asgn.gradeRows.filter((r) => r.summaryState === "未交").length;
    focusSectionHtml = `
      <section class="home-section" aria-label="当前班级作业">
        <div class="home-section__head">
          <h2>当前班级作业</h2>
          <button class="home-link" type="button" data-open-classroom-tab="grading">进入班级空间</button>
        </div>
        <div class="home-row">
          <div class="home-row__left">
            <span class="home-row__title">${escapeHtml(cls.academicYear)} ${escapeHtml(cls.grade)}${escapeHtml(cls.label)}</span>
            <span class="home-row__sub">${escapeHtml(asgn.title)}</span>
          </div>
          <div class="home-row__right">
            <span class="cell-code">${escapeHtml(asgn.deadline.slice(5, 16))}</span>
          </div>
        </div>
        <div class="home-focus-stats">
          <div class="lb-stat">
            <span class="lb-stat__label">已交人数</span>
            <span class="lb-stat__value">${submittedStu} / ${totalStu}</span>
          </div>
          <div class="lb-stat">
            <span class="lb-stat__label">截止后补交</span>
            <span class="lb-stat__value">${upsolveStu}</span>
          </div>
          <div class="lb-stat">
            <span class="lb-stat__label">尚未提交</span>
            <span class="lb-stat__value">${missingStu}</span>
          </div>
        </div>
        <div class="home-focus-actions">
          <button class="btn" type="button" data-open-classroom-tab="grading">按人核分</button>
          <button class="btn" type="button" data-open-classroom-tab="analytics">标签偏向</button>
          <button class="btn" type="button" data-nav="create-assignment">新建作业</button>
        </div>
      </section>
    `;
  } else if (persona.hasClassroom && !isLive()) {
    const cls = getClassroom("2027-g11-a1");
    const asgn = cls.assignments[0];
    const myRow = asgn.gradeRows.find((r) => r.handle === persona.handle);
    focusSectionHtml = `
      <section class="home-section" aria-label="我的待办作业">
        <div class="home-section__head">
          <h2>我的待办作业</h2>
          <button class="home-link" type="button" data-open-classroom-tab="grading">查看作业详情</button>
        </div>
        <div class="home-list">
          ${asgn.problems
            .map((p) => {
              const cell = myRow?.scores?.[p.id];
              const badgeHtml =
                !cell || cell.missing
                  ? `<span class="rule-badge verdict--none">未交</span>`
                  : renderVerdictBadge(cell.verdict);
              return `
                <button class="home-row" type="button" data-open-problem="${escapeHtml(p.id)}" data-context="assignment">
                  <span class="home-row__left">
                    <span class="cell-code">${escapeHtml(p.id)}</span>
                    <span class="home-row__title">${escapeHtml(p.title)}</span>
                    <span class="home-row__sub hide-sm">${escapeHtml(asgn.title.slice(0, 8))}</span>
                  </span>
                  <span class="home-row__right">
                    ${badgeHtml}
                  </span>
                </button>
              `;
            })
            .join("")}
        </div>
      </section>
    `;
  } else {
    const featuredProbs = isLive()
      ? activeProblems.slice(0, 5)
      : ["P1014", "P1001", "P1028", "P1042", "P1067"].map((id) => getProblem(id)).filter(Boolean);
    focusSectionHtml = `
      <section class="home-section" aria-label="公开练习题目">
        <div class="home-section__head">
          <h2>${isLive() ? "公开题库精选" : "继续练习与精选公开题"}</h2>
          <button class="home-link" type="button" data-nav="problems">全部题库</button>
        </div>
        ${
          featuredProbs.length === 0
            ? `<p class="page-head__sub">暂无已发布的公开题目。</p>`
            : `
          <div class="home-list">
            ${featuredProbs
              .map((p) => {
                const rate = p.attemptCount ? ((p.acceptedCount / p.attemptCount) * 100).toFixed(1) : null;
                return `
                  <button class="home-row" type="button" data-open-problem="${escapeHtml(p.id)}" data-context="public">
                    <span class="home-row__left">
                      <span class="cell-code">${escapeHtml(p.id)}</span>
                      <span class="home-row__title">${escapeHtml(p.title)}</span>
                    </span>
                    <span class="home-row__right">
                      ${renderDifficultyBadge(p.difficulty)}
                      ${persona.canSubmit ? renderVerdictBadge(p.status) : rate !== null ? `<span class="cell-code hide-sm">${rate}%</span>` : `<span class="cell-code hide-sm">${escapeHtml(p.version)}</span>`}
                    </span>
                  </button>
                `;
              })
              .join("")}
          </div>
        `
        }
      </section>
    `;
  }

  // Left Col Section 2: Recent Contests
  const contestsSectionHtml = `
    <section class="home-section" aria-label="近期竞赛">
      <div class="home-section__head">
        <h2>近期竞赛</h2>
        <button class="home-link" type="button" data-nav="contests">全部竞赛</button>
      </div>
      ${
        activeContests.length === 0
          ? `<p class="page-head__sub">${isLive() && !persona.canSubmit ? "登录后可查看并报名 ACM / IOI 竞赛。" : "当前暂无进行中或可报名的竞赛。"}</p>`
          : `
        <div class="home-list">
          ${activeContests
            .slice(0, 3)
            .map((c) => {
              const actionBtn =
                c.status === "upcoming" && !c.isRegistered
                  ? `<button class="btn" type="button" data-register-contest="${escapeHtml(c.id)}">报名</button>`
                  : `<button class="btn btn--quiet" type="button" data-open-contest="${escapeHtml(c.id)}">${c.status === "ended" ? "补题" : "进入"}</button>`;
              return `
                <div class="home-row">
                  <div class="home-row__left">
                    ${renderContestStatusBadge(c.status, c.statusLabel)}
                    <span class="cell-code hide-sm">${escapeHtml(c.id)}</span>
                    <a class="problem-link home-row__title" href="#view=contest-room&contest=${escapeHtml(c.id)}" data-open-contest="${escapeHtml(c.id)}">${escapeHtml(c.title)}</a>
                  </div>
                  <div class="home-row__right">
                    ${
                      c.status === "frozen"
                        ? `<span class="home-row__progress hide-sm" aria-hidden="true"><span class="home-row__progress-fill" style="width: 89%;"></span></span>`
                        : `<span class="cell-code hide-sm">${escapeHtml(String(c.startTime).slice(5, 16))}</span>`
                    }
                    ${actionBtn}
                  </div>
                </div>
              `;
            })
            .join("")}
        </div>
      `
      }
    </section>
  `;

  // Left Col Section 3: Recent Submissions (signed-in) OR Platform Updates (guest)
  const thirdSectionHtml = persona.canSubmit
    ? `
      <section class="home-section" aria-label="最近提交">
        <div class="home-section__head">
          <h2>最近提交</h2>
          <button class="home-link" type="button" data-nav="ide">打开做题区</button>
        </div>
        ${
          activeSubmissions.length === 0
            ? `<p class="page-head__sub">暂无个人提交记录，打开任意题目开始提交。</p>`
            : `
          <div class="home-list">
            ${activeSubmissions
              .slice(0, 3)
              .map((s) => {
                const prob = getProblem(s.problemId);
                return `
                  <button class="home-row" type="button" data-open-problem="${escapeHtml(s.problemId)}" data-context="public">
                    <span class="home-row__left">
                      <span class="cell-code">${escapeHtml(s.problemId)}</span>
                      <span class="home-row__title">${escapeHtml(prob && prob.id === s.problemId ? prob.title : s.problemId)}</span>
                      <span class="home-row__sub hide-sm">${escapeHtml(s.language)}</span>
                    </span>
                    <span class="home-row__right">
                      ${renderVerdictBadge(s.verdict)}
                      <span class="cell-code hide-sm">${escapeHtml(String(s.receivedAt).slice(5, 16))}</span>
                    </span>
                  </button>
                `;
              })
              .join("")}
          </div>
        `
        }
      </section>
    `
    : `
      <section class="home-section" aria-label="平台动态">
        <div class="home-section__head">
          <h2>平台动态</h2>
        </div>
        <div class="home-list">
          <div class="home-row">
            <span class="home-row__left">
              <span class="home-row__title">${isLive() ? `已开放评测语言：${state.live.languages.map(formatLangLabel).join(" / ")}` : "Python 3.12 与 C++20 独立沙箱评测已开放"}</span>
            </span>
            <span class="home-row__right"><span class="cell-code">LIVE</span></span>
          </div>
          <div class="home-row">
            <span class="home-row__left">
              <span class="home-row__title">支持公开样例在线试跑与逐点判题详情</span>
            </span>
            <span class="home-row__right"><span class="cell-code">V2</span></span>
          </div>
          <div class="home-row">
            <span class="home-row__left">
              <span class="home-row__title">公开练习排名仅统计学习者账号，按去重 AC 排序</span>
            </span>
            <span class="home-row__right"><span class="cell-code">TOP</span></span>
          </div>
        </div>
      </section>
    `;

  // Right Col Panel 1: Personal Progress / Guest Sign-in / Teacher Quick Authoring
  let railPanel1Html = "";
  if (persona.id === "guest") {
    railPanel1Html = `
      <section class="home-panel" aria-label="账号入口">
        <div class="home-panel__head">
          <h2 class="home-panel__title">开始自主刷题</h2>
        </div>
        <p class="home-panel__copy">个人账号无需加入学校即可提交公开题并参与公开练习排名。</p>
        <div>
          <button class="btn btn--primary" type="button" data-nav="auth">登录或注册</button>
        </div>
      </section>
    `;
  } else if (persona.isTeacher) {
    railPanel1Html = `
      <section class="home-panel" aria-label="教学快捷入口">
        <div class="home-panel__head">
          <h2 class="home-panel__title">教学与出题</h2>
        </div>
        <div class="home-quick-list">
          <button class="home-quick-btn" type="button" data-nav="create-assignment">
            <span>新建作业</span>
            <span class="cell-code">CLASS</span>
          </button>
          <button class="home-quick-btn" type="button" data-nav="create-contest">
            <span>新建比赛</span>
            <span class="cell-code">ACM</span>
          </button>
          <button class="home-quick-btn" type="button" data-nav="create-problem">
            <span>新建题目</span>
            <span class="cell-code">R2</span>
          </button>
          <button class="home-quick-btn" type="button" data-open-classroom-tab="roster">
            <span>班级名册</span>
            <span class="cell-code">${isLive() ? state.live.classes.length : state.classrooms.length}</span>
          </button>
        </div>
      </section>
    `;
  } else {
    const promoPct = lvl.next ? Math.min(100, Math.round((persona.publicSolved / lvl.next) * 100)) : 100;
    const nextTier = lvl.next ? USER_LEVELS.find((u) => u.tier === lvl.tier + 1) : null;
    const myRankIdx = learners.findIndex((e) => e.handle === persona.handle || e.name === state.live.rankingDisplayName);
    railPanel1Html = `
      <section class="home-panel" aria-label="个人成长进度">
        <div class="home-panel__head">
          <h2 class="home-panel__title">个人成长（${escapeHtml(lvl.name)}）</h2>
          <button class="home-link" type="button" data-nav="profile">个人主页</button>
        </div>
        <div class="lb-inspector__stats">
          <div class="lb-stat">
            <span class="lb-stat__label">公开排名</span>
            <span class="lb-stat__value">${myRankIdx >= 0 ? `#${myRankIdx + 1}` : "—"}</span>
          </div>
          <div class="lb-stat">
            <span class="lb-stat__label">公开 AC</span>
            <span class="lb-stat__value">${persona.publicSolved}</span>
          </div>
          <div class="lb-stat">
            <span class="lb-stat__label">距下一档</span>
            <span class="lb-stat__value">${lvl.next ? lvl.remaining : "MAX"}</span>
          </div>
        </div>
        <div class="lb-inspector__promo">
          <div class="lb-inspector__promo-row">
            <span>${nextTier ? `晋级 ${escapeHtml(nextTier.name)}` : "已达最高档位"}</span>
            <span class="cell-code">${persona.publicSolved} / ${lvl.next || 300}</span>
          </div>
          <div class="meter-track" role="progressbar" aria-valuenow="${promoPct}" aria-valuemin="0" aria-valuemax="100" aria-label="等级晋级进度">
            <div class="meter-fill" style="width: ${promoPct}%;"></div>
          </div>
        </div>
      </section>
    `;
  }

  // Right Col Panel 2: Top 5 Leaderboard Preview
  const railPanel2Html = `
    <section class="home-panel" aria-label="公开练习榜 Top 5">
      <div class="home-panel__head">
        <h2 class="home-panel__title">公开练习榜 Top 5</h2>
        <button class="home-link" type="button" data-nav="leaderboard">完整排名</button>
      </div>
      ${
        topFive.length === 0
          ? `<p class="home-panel__copy">暂无上榜学习者，通过公开题并开启展示昵称后即可上榜。</p>`
          : `
        <div class="home-top-list">
          ${topFive
            .map(
              (entry) => `
            <button class="home-top-row" type="button" data-open-learner="${escapeHtml(entry.handle)}">
              <span class="rank-num ${entry.rank <= 3 ? "is-top" : ""}">#${entry.rank}</span>
              ${renderUserLevel(entry.name, entry.publicSolved)}
              <span class="home-top-row__ac">${entry.publicSolved}</span>
            </button>
          `
            )
            .join("")}
        </div>
      `
      }
    </section>
  `;

  // Right Col Panel 3: 8-Tier Difficulty Quick Index
  const railPanel3Html = `
    <section class="home-panel" aria-label="按难度浏览">
      <div class="home-panel__head">
        <h2 class="home-panel__title">按难度浏览</h2>
      </div>
      <div class="home-diff-grid">
        ${DIFF_ORDER.map((key) => {
          const d = DIFFICULTIES[key];
          return `
            <button class="home-diff-btn ${d.cls}" type="button" data-open-diff="${d.key}">
              <span class="home-diff-btn__bar" aria-hidden="true"></span>
              <span class="home-diff-btn__label">${escapeHtml(d.label)}</span>
              <span class="home-diff-btn__count">${diffCounts[key] || 0}</span>
            </button>
          `;
        }).join("")}
      </div>
    </section>
  `;

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>${escapeHtml(heading)}</h1>
        <p class="page-head__sub">${escapeHtml(subtitle)}</p>
      </div>
      <div class="page-head__actions">
        ${headActions}
      </div>
    </header>

    ${renderApiBanner(state.live.globalError)}

    ${
      statePanel ||
      `
      <div class="home-grid">
        <div class="home-main">
          ${focusSectionHtml}
          ${contestsSectionHtml}
          ${thirdSectionHtml}
        </div>
        <aside class="home-rail" aria-label="快捷导航与榜单概览">
          ${railPanel1Html}
          ${railPanel2Html}
          ${railPanel3Html}
        </aside>
      </div>
    `
    }
  `;
}

// ─── View 1: Public Problem Bank ──────────────────────────────────────────
function renderProblemsView() {
  const persona = getPersona();
  const statePanel = isLive() ? null : renderDataStatePanel("公开题库");
  const allProblems = getActiveProblemsList();

  const allTags = Array.from(new Set(allProblems.flatMap((p) => p.tags)));
  const filtered = isLive()
    ? allProblems
    : allProblems.filter((p) => {
        const q = state.search.trim().toLowerCase();
        if (q && !p.id.toLowerCase().includes(q) && !p.title.toLowerCase().includes(q) && !p.tags.some((t) => t.toLowerCase().includes(q))) {
          return false;
        }
        if (state.difficulty !== "all" && p.difficulty !== state.difficulty) return false;
        if (state.tagFilter !== "all" && !p.tags.includes(state.tagFilter)) return false;
        if (persona.canSubmit && state.statusFilter !== "all") {
          if (state.statusFilter === "AC" && p.status !== "AC") return false;
          if (state.statusFilter === "WA" && p.status !== "WA") return false;
          if (state.statusFilter === "NONE" && p.status !== "NONE") return false;
        }
        return true;
      });

  const diffCounts = Object.fromEntries(DIFF_ORDER.map((k) => [k, 0]));
  for (const p of allProblems) {
    if (diffCounts[p.difficulty] !== undefined) diffCounts[p.difficulty] += 1;
  }
  const firstProbId = allProblems[0]?.id || "P1014";

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>题库</h1>
        <p class="page-head__sub">公开题目 <span class="cell-code">${allProblems.length}</span></p>
      </div>
      <div class="page-head__actions">
        ${persona.isTeacher ? `<button class="btn" type="button" data-nav="create-problem">新建题目</button>` : ""}
        ${allProblems.length > 0 ? `<button class="btn btn--primary" type="button" data-open-problem="${escapeHtml(firstProbId)}" data-context="public">做题 ${escapeHtml(firstProbId)}</button>` : ""}
      </div>
    </header>

    ${renderApiBanner(state.live.problemsError || state.live.globalError)}

    <div class="diff-strip" role="group" aria-label="按难度快速筛选">
      <button
        class="diff-chip"
        type="button"
        data-diff-chip="all"
        aria-pressed="${state.difficulty === "all"}"
      >
        <span class="diff-chip__bar" aria-hidden="true"></span>
        <span class="diff-chip__label">全部</span>
        <span class="diff-chip__count">${allProblems.length}</span>
      </button>
      ${DIFF_ORDER.map((key) => {
        const d = DIFFICULTIES[key];
        return `
          <button
            class="diff-chip ${d.cls}"
            type="button"
            data-diff-chip="${d.key}"
            aria-pressed="${state.difficulty === d.key}"
          >
            <span class="diff-chip__bar" aria-hidden="true"></span>
            <span class="diff-chip__label">${escapeHtml(d.label)}</span>
            <span class="diff-chip__count">${diffCounts[key] || 0}</span>
          </button>
        `;
      }).join("")}
    </div>

    <div class="toolbar" role="search" aria-label="题库筛选">
      <label class="visually-hidden" for="problem-search">按题号、标题或标签检索</label>
      <input id="problem-search" class="field-input toolbar__search" type="search" value="${escapeHtml(state.search)}" placeholder="搜索题号、标题或标签">

      <div class="toolbar__group">
        <label class="visually-hidden" for="filter-tag">按算法标签筛选</label>
        <select id="filter-tag" class="field-select">
          <option value="all">全部标签</option>
          ${allTags.map((t) => `<option value="${escapeHtml(t)}" ${state.tagFilter === t ? "selected" : ""}>${escapeHtml(t)}</option>`).join("")}
        </select>

        ${
          persona.canSubmit
            ? `
          <label class="visually-hidden" for="filter-status">按完成状态筛选</label>
          <select id="filter-status" class="field-select">
            <option value="all" ${state.statusFilter === "all" ? "selected" : ""}>全部状态</option>
            <option value="NONE" ${state.statusFilter === "NONE" ? "selected" : ""}>未尝试</option>
            <option value="WA" ${state.statusFilter === "WA" ? "selected" : ""}>尝试中</option>
            <option value="AC" ${state.statusFilter === "AC" ? "selected" : ""}>已通过</option>
          </select>
        `
            : ""
        }
      </div>

      <span class="toolbar__meta">${statePanel ? 0 : filtered.length} / ${allProblems.length}</span>
    </div>

    ${
      statePanel ||
      (isLive() && state.live.problemsLoading && filtered.length === 0
        ? `
      <section aria-label="题库加载中" class="skeleton-stack">
        <div class="skeleton-row"></div>
        <div class="skeleton-row"></div>
        <div class="skeleton-row"></div>
      </section>
    `
        : filtered.length === 0
        ? `
      <section class="state-panel" role="status">
        <h2>无匹配题目</h2>
        <p>请调整关键词或筛选条件。</p>
        <button class="btn" type="button" data-action="reset-filters">清空筛选</button>
      </section>
    `
        : `
      <div class="table-wrap">
        <table class="data-table">
          <thead>
            <tr>
              <th>题号</th>
              <th>题目名称</th>
              <th>难度</th>
              <th class="hide-sm">标签</th>
              ${persona.canSubmit ? "<th>状态</th>" : ""}
              ${
                isLive()
                  ? `<th class="num hide-sm">版本</th>`
                  : `<th class="num hide-sm">通过率</th><th class="num hide-sm">通过 / 提交</th>`
              }
              <th class="num">操作</th>
            </tr>
          </thead>
          <tbody>
            ${filtered
              .map((p) => {
                const rate = p.attemptCount ? ((p.acceptedCount / p.attemptCount) * 100).toFixed(1) : "0.0";
                const isFav = isLive() && state.live.favoriteIds.has(p.id);
                return `
              <tr>
                <td class="cell-code">${escapeHtml(p.id)}</td>
                <td>
                  <a class="problem-link" href="#view=ide&problem=${encodeURIComponent(p.id)}" data-open-problem="${escapeHtml(p.id)}" data-context="public">
                    <span>${escapeHtml(p.title)}</span>
                  </a>
                </td>
                <td>${renderDifficultyBadge(p.difficulty)}</td>
                <td class="hide-sm">
                  <div class="tag-list">
                    ${p.tags.map((t) => `<span class="tag-chip">${escapeHtml(t)}</span>`).join("")}
                  </div>
                </td>
                ${persona.canSubmit ? `<td>${renderVerdictBadge(p.status)}</td>` : ""}
                ${
                  isLive()
                    ? `<td class="num cell-code hide-sm">${escapeHtml(p.version)}</td>`
                    : `<td class="num cell-code hide-sm">${rate}%</td><td class="num cell-code hide-sm">${p.acceptedCount} / ${p.attemptCount}</td>`
                }
                <td class="num">
                  <span style="display: inline-flex; align-items: center; gap: var(--space-2xs);">
                    ${
                      isLive() && persona.canSubmit
                        ? `<button class="fav-btn" type="button" data-toggle-fav="${escapeHtml(p.id)}" aria-pressed="${isFav}" aria-label="${isFav ? "取消收藏" : "收藏题目"}" title="${isFav ? "取消收藏" : "收藏题目"}">${ICONS.star}</button>`
                        : ""
                    }
                    <button class="btn btn--quiet" type="button" data-open-problem="${escapeHtml(p.id)}" data-context="public">进入</button>
                  </span>
                </td>
              </tr>
            `;
              })
              .join("")}
          </tbody>
        </table>
      </div>
      ${
        isLive() && state.live.problemsNext
          ? `
        <div class="pager-bar">
          <span class="pager-bar__meta">${filtered.length}</span>
          <button class="btn" type="button" data-action="load-more-problems" ${state.live.problemsLoading ? "disabled" : ""}>${state.live.problemsLoading ? "加载中…" : "加载更多"}</button>
        </div>
      `
          : ""
      }
    `)
    }
  `;
}

// ─── View 2: Split Problem Solving IDE & Live Judge Drawer ────────────────
function getIdeViewModel() {
  const persona = getPersona();
  const problem = getProblem(state.problemId);
  const subsSource = isLive() ? state.live.submissions : state.submissions;
  const problemSubs = subsSource.filter((s) => s.problemId === problem.id);
  const activeJudge = isLive()
    ? state.live.activeSubmission || problemSubs[0] || null
    : state.submissions.find((s) => s.id === state.latestJudgeId) || problemSubs[0] || state.submissions[0];
  const isAssignment = state.ideContext === "assignment" && persona.hasClassroom;
  const isContest = state.ideContext === "contest";
  const activeContest = getContest(state.activeContestId);
  return { persona, problem, problemSubs, activeJudge, isAssignment, isContest, activeContest };
}

function renderIdeContextBannerHtml({ persona, activeContest, isAssignment, isContest }) {
  let ctxTitle = "公开练习";
  let ctxDesc = "按公开题去重计入成长";
  if (isAssignment) {
    ctxTitle = isLive()
      ? `班级作业 ${state.live.ideAssignmentId || ""}`
      : "高二 A1 班 第 6 周作业";
    ctxDesc = isLive() ? "按服务端接收时间计分" : "已过截止，当前提交计为补交";
  } else if (isContest && activeContest) {
    ctxTitle = `${activeContest.format} ${activeContest.id} 题 ${state.ideContestLetter}`;
    ctxDesc = activeContest.status === "ended" ? "赛后补题，不改正式终榜" : "封榜期按服务端接收时间冻结";
  }

  return `
    <div class="context-banner ${isAssignment || isContest ? "context-banner--assignment" : ""}">
      <div class="context-banner__meta">
        <span class="context-banner__strong">${escapeHtml(ctxTitle)}</span>
        <span>${escapeHtml(ctxDesc)}</span>
      </div>
      <div class="context-banner__meta">
        ${
          isContest && activeContest
            ? `<button class="btn btn--quiet" type="button" data-open-contest="${escapeHtml(activeContest.id)}">返回赛场</button>`
            : isAssignment && isLive()
            ? `<button class="btn btn--quiet" type="button" data-nav="classroom">返回作业</button>`
            : !isLive() && persona.hasClassroom
            ? `<button class="btn btn--quiet" type="button" data-action="toggle-ide-context">${isAssignment ? "切回公开练习" : "切换作业上下文"}</button>`
            : ""
        }
        <button class="btn btn--quiet" type="button" data-nav="problems">题库列表</button>
      </div>
    </div>
  `;
}

function renderIdeLeftPaneInner({ persona, problem, problemSubs, activeJudge, isContest }) {
  const isFav = isLive() && state.live.favoriteIds.has(problem.id);
  const samples =
    Array.isArray(problem.samples) && problem.samples.length > 0
      ? problem.samples
      : [{ id: "sample-1", input: problem.sampleIn || "", expected: problem.sampleOut || "" }];

  return `
    <div class="ide-left__tabs">
      <div class="tablist" role="tablist" aria-label="做题区左侧视图">
        <button class="tab" type="button" role="tab" aria-selected="${state.ideLeftTab === "statement"}" data-ide-tab="statement">题面</button>
        <button class="tab" type="button" role="tab" aria-selected="${state.ideLeftTab === "submissions"}" data-ide-tab="submissions">提交 <span class="tab__count">${problemSubs.length}</span></button>
      </div>
      <span class="cell-code">${escapeHtml(problem.version)}</span>
    </div>

    <div class="ide-left__body">
      ${renderApiBanner(state.live.problemError)}
      ${
        state.ideLeftTab === "statement"
          ? `
        <div class="statement-head">
          <h1>${isContest ? `${escapeHtml(state.ideContestLetter)}. ` : `${escapeHtml(problem.id)} `}${escapeHtml(problem.title)}</h1>
          <div class="statement-meta">
            ${renderDifficultyBadge(problem.difficulty)}
            ${persona.canSubmit ? renderVerdictBadge(problem.status) : ""}
            <span>时限 <span class="cell-code">${problem.timeLimitMs}&nbsp;ms</span></span>
            <span>内存 <span class="cell-code">${problem.memoryLimitMb}&nbsp;MB</span></span>
            ${
              isLive() && persona.canSubmit && state.ideContext === "public"
                ? `<button class="fav-btn" type="button" data-toggle-fav="${escapeHtml(problem.id)}" aria-pressed="${isFav}" aria-label="${isFav ? "取消收藏" : "收藏题目"}">${ICONS.star}<span>${isFav ? "已收藏" : "收藏"}</span></button>`
                : ""
            }
          </div>
        </div>

        ${
          problem.tags.length > 0
            ? `
          <div class="tag-list">
            ${problem.tags.map((t) => `<span class="tag-chip">${escapeHtml(t)}</span>`).join("")}
          </div>
        `
            : ""
        }

        <div class="statement-section">
          <h2>题目描述</h2>
          <div class="statement-body">
            ${problem.statement.map((p) => `<p>${escapeHtml(p)}</p>`).join("")}
          </div>
        </div>

        <div class="statement-section">
          <h2>公开样例</h2>
          ${samples
            .map(
              (s, idx) => `
            <div class="sample-grid" ${idx > 0 ? 'style="margin-top: var(--space-sm);"' : ""}>
              <div class="sample-box">
                <div class="sample-box__head">
                  <span>标准输入${samples.length > 1 ? ` #${idx + 1}` : ""}</span>
                  <button class="sample-copy-btn" type="button" data-copy-sample="in:${idx}">复制</button>
                </div>
                <pre>${escapeHtml(s.input)}</pre>
              </div>
              <div class="sample-box">
                <div class="sample-box__head">
                  <span>标准输出${samples.length > 1 ? ` #${idx + 1}` : ""}</span>
                  <button class="sample-copy-btn" type="button" data-copy-sample="out:${idx}">复制</button>
                </div>
                <pre>${escapeHtml(s.expected)}</pre>
              </div>
            </div>
          `
            )
            .join("")}
        </div>
      `
          : `
        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr>
                <th>提交编号</th>
                <th>判定</th>
                <th>来源</th>
                <th class="num">${isLive() ? "得分" : "耗时"}</th>
                <th class="num">接收时间</th>
              </tr>
            </thead>
            <tbody>
              ${
                problemSubs.length === 0
                  ? `<tr><td colspan="5">暂无提交记录。</td></tr>`
                  : problemSubs
                      .map(
                        (s) => `
                <tr class="${s.id === activeJudge?.id ? "is-highlighted" : ""}">
                  <td class="cell-code">
                    <button class="score-btn" type="button" data-select-judge="${escapeHtml(s.id)}">${escapeHtml(s.id)}</button>
                  </td>
                  <td>${renderVerdictBadge(s.verdict)}</td>
                  <td>${escapeHtml(s.context)}</td>
                  <td class="num cell-code">${isLive() ? (s.score !== null && s.score !== undefined ? `${s.score}` : "—") : (s.timeMs !== null ? `${s.timeMs}&nbsp;ms` : "—")}</td>
                  <td class="num cell-code">${escapeHtml(String(s.receivedAt).slice(5))}</td>
                </tr>
              `
                      )
                      .join("")
              }
            </tbody>
          </table>
        </div>
      `
      }
    </div>
  `;
}

function renderIdeEditorBarInner({ persona, problem }) {
  const apiLang = toApiLang(state.language);
  const liveLangs = state.live.languages.length ? state.live.languages : ["python3", "cpp"];
  const samples = Array.isArray(problem.samples) ? problem.samples : [];
  const activeSampleId = state.live.selectedSampleId || samples[0]?.id || "";

  return `
    <div class="editor-bar__left">
      <label class="visually-hidden" for="ide-lang">选择编程语言</label>
      <select id="ide-lang" class="editor-select">
        ${
          isLive()
            ? liveLangs
                .map(
                  (lang) =>
                    `<option value="${escapeHtml(lang)}" ${apiLang === lang ? "selected" : ""}>${escapeHtml(formatLangLabel(lang))}</option>`
                )
                .join("")
            : `
          <option value="python" ${state.language === "python" ? "selected" : ""}>Python 3.12</option>
          <option value="cpp" ${state.language === "cpp" ? "selected" : ""}>C++20 (g++ -O2)</option>
        `
        }
      </select>

      ${
        isLive()
          ? samples.length > 1
            ? `
          <label class="visually-hidden" for="ide-sample-select">选择试跑样例</label>
          <select id="ide-sample-select" class="editor-select">
            ${samples
              .map((s, idx) => `<option value="${escapeHtml(s.id)}" ${activeSampleId === s.id ? "selected" : ""}>样例 ${idx + 1} (${escapeHtml(s.id)})</option>`)
              .join("")}
          </select>
        `
            : ""
          : `
        <label class="visually-hidden" for="ide-sim">本地判题模拟结果</label>
        <select id="ide-sim" class="editor-select" title="本地判题模拟结果">
          <option value="AC" ${state.simOutcome === "AC" ? "selected" : ""}>结果：已通过</option>
          <option value="WA" ${state.simOutcome === "WA" ? "selected" : ""}>结果：答案错误</option>
          <option value="TLE" ${state.simOutcome === "TLE" ? "selected" : ""}>结果：运行超时</option>
          <option value="CE" ${state.simOutcome === "CE" ? "selected" : ""}>结果：编译错误</option>
          <option value="SYS" ${state.simOutcome === "SYS" ? "selected" : ""}>结果：系统异常</option>
        </select>
      `
      }
    </div>

    <div class="editor-bar__right">
      ${
        !persona.canSubmit
          ? `<button class="btn btn--primary" type="button" data-nav="auth">登录</button>`
          : `
        ${
          isLive() && samples.length > 0 && state.live.viewer?.role === "student"
            ? `
          <button
            class="btn"
            type="button"
            id="btn-run-sample"
            data-action="run-sample"
            ${state.live.sampleRunBusy ? 'aria-busy="true" disabled' : ""}
          >
            ${state.live.sampleRunBusy ? "试跑中…" : "运行样例"}
          </button>
        `
            : ""
        }
        <button
          class="btn btn--primary"
          type="button"
          id="btn-submit-code"
          ${state.isJudging ? 'aria-busy="true" disabled' : ""}
        >
          ${state.isJudging ? "判题中…" : "提交"}
        </button>
      `
      }
    </div>
  `;
}

function renderLiveSampleRunHtml() {
  if (!isLive()) return "";
  if (state.live.sampleRunBusy) {
    return `
      <div class="sample-run-box" role="status" aria-live="polite">
        <div class="sample-run-box__head">
          <span class="sample-run-box__meta">正在运行公开样例…</span>
        </div>
        <div class="skeleton-row"></div>
      </div>
    `;
  }
  if (state.live.sampleRunError) {
    return renderApiBanner(state.live.sampleRunError);
  }
  const run = state.live.sampleRunResult;
  if (!run) return "";

  const vCode = API.mapBackendVerdict(run.result);
  const vLabel = API.formatBackendVerdictLabel(run.result);
  return `
    <div class="sample-run-box" aria-label="公开样例试跑结果">
      <div class="sample-run-box__head">
        <div class="sample-run-box__meta">
          <span>样例试跑 <span class="cell-code">${escapeHtml(run.sample_id || "")}</span></span>
          <span class="rule-badge ${(VERDICTS[vCode] || VERDICTS.NONE).cls}">${escapeHtml(vLabel)}</span>
          ${run.first_different_line ? `<span class="sample-run-box__diff-note">Line ${run.first_different_line}</span>` : ""}
        </div>
        ${run.job_id ? `<span class="cell-code">${escapeHtml(run.job_id)}</span>` : ""}
      </div>
      <div class="sample-diff-grid">
        <div class="sample-diff-col">
          <div class="sample-diff-col__head">输入</div>
          <pre>${escapeHtml(run.input?.text ?? "")}</pre>
        </div>
        <div class="sample-diff-col">
          <div class="sample-diff-col__head">期望输出</div>
          <pre>${escapeHtml(run.expected?.text ?? "")}</pre>
        </div>
        <div class="sample-diff-col">
          <div class="sample-diff-col__head">实际输出</div>
          <pre>${escapeHtml(run.actual?.text ?? "—")}</pre>
        </div>
      </div>
      ${run.diagnostic?.text ? `<pre class="diag-block">${escapeHtml(run.diagnostic.text)}</pre>` : ""}
    </div>
  `;
}

function renderIdeJudgeDrawerInner({ activeJudge }) {
  const sampleHtml = renderLiveSampleRunHtml();
  const isLiveMode = isLive();
  const liveCases = isLiveMode && activeJudge?.details?.cases ? activeJudge.details.cases : [];
  const demoCases = !isLiveMode && activeJudge?.testcases ? activeJudge.testcases : [];
  const diagText = isLiveMode && activeJudge?.diagnostic?.text ? activeJudge.diagnostic.text : null;

  return `
    <div class="judge-drawer__bar">
      <div class="judge-drawer__title">
        <span>评测结果</span>
        ${activeJudge?.id ? `<span class="cell-code">${escapeHtml(activeJudge.id)}</span>` : ""}
        ${activeJudge?.verdict && activeJudge.verdict !== "NONE" ? renderVerdictBadge(activeJudge.verdict) : ""}
        ${isLiveMode && activeJudge?.score !== null && activeJudge?.score !== undefined ? `<span class="cell-code">${activeJudge.score} / 100</span>` : ""}
      </div>
      <div style="display: inline-flex; align-items: center; gap: var(--space-xs);">
        ${
          isLiveMode && activeJudge?.source
            ? `<button class="btn btn--quiet" type="button" data-action="load-sub-source">载入到编辑器</button>`
            : ""
        }
        <button class="btn btn--quiet" type="button" data-action="toggle-drawer" aria-expanded="${!state.drawerCollapsed}">
          ${ICONS.chevron}
          <span>${state.drawerCollapsed ? "展开" : "收起"}</span>
        </button>
      </div>
    </div>

    <div class="judge-drawer__body">
      ${sampleHtml}
      ${isLiveMode && activeJudge?.error ? renderApiBanner(activeJudge.error) : ""}
      ${
        state.isJudging
          ? `
        <div class="skeleton-stack" role="status" aria-live="polite">
          <p class="page-head__sub">${escapeHtml(activeJudge?.note || "评测运行中…")}</p>
          <div class="skeleton-row"></div>
        </div>
      `
          : activeJudge && !activeJudge.error
          ? `
        ${
          activeJudge.verdict === "SYS"
            ? `
          <div class="sys-alert" role="status">
            <div class="sys-alert__head">系统异常，不计为答错</div>
            <div>${escapeHtml(activeJudge.note)}</div>
          </div>
        `
            : `<p class="page-head__sub">${escapeHtml(activeJudge.note)}</p>`
        }
        <dl class="kv-list" style="margin-top: var(--space-sm);">
          <div><dt>题目版本</dt><dd class="cell-code">${escapeHtml(activeJudge.version || "v1")}</dd></div>
          <div><dt>语言与上下文</dt><dd>${escapeHtml(activeJudge.language || "—")} / ${escapeHtml(activeJudge.context || "公开练习")}</dd></div>
          <div><dt>接收时间</dt><dd class="cell-code">${escapeHtml(activeJudge.receivedAt || "—")}</dd></div>
          <div><dt>${isLiveMode ? "得分（基点）" : "峰值资源"}</dt><dd class="cell-code">${
            isLiveMode
              ? (activeJudge.scoreBasisPoints !== null && activeJudge.scoreBasisPoints !== undefined ? `${activeJudge.score} (${activeJudge.scoreBasisPoints} bp)` : "—")
              : (activeJudge.timeMs !== null ? `${activeJudge.timeMs}&nbsp;ms / ${Math.round(activeJudge.memoryKb / 1024)}&nbsp;MB` : "—")
          }</dd></div>
        </dl>
        ${diagText ? `<pre class="diag-block">${escapeHtml(diagText)}</pre>` : ""}
        ${
          liveCases.length > 0
            ? `
          <div class="testcase-grid">
            ${liveCases
              .map((tc, idx) => {
                const vc = API.mapBackendVerdict(tc.verdict || tc.status);
                const ms = tc.time_ms ?? tc.elapsed_ms;
                const kb = tc.memory_bytes != null ? Math.round(tc.memory_bytes / 1024) : null;
                return `
                  <div class="tc-cell">
                    <div class="tc-cell__top">
                      <span>测试点 <span class="cell-code">#${tc.case_index ?? idx + 1}</span></span>
                      ${renderVerdictBadge(vc)}
                    </div>
                    <span class="tc-cell__metrics">${ms != null ? `${ms}&nbsp;ms` : "—"}${kb != null ? ` / ${kb}&nbsp;KiB` : ""}</span>
                  </div>
                `;
              })
              .join("")}
          </div>
        `
            : demoCases.length > 0
            ? `
          <div class="testcase-grid">
            ${demoCases
              .map(
                (tc) => `
              <div class="tc-cell">
                <div class="tc-cell__top">
                  <span>测试点 <span class="cell-code">${escapeHtml(tc.id)}</span></span>
                  ${renderVerdictBadge(tc.verdict)}
                </div>
                <span class="tc-cell__metrics">${tc.ms}&nbsp;ms / ${Math.round(tc.kb / 1024)}&nbsp;MB</span>
              </div>
            `
              )
              .join("")}
          </div>
        `
            : ""
        }
        ${!isLiveMode ? `<p class="insight-note">当前为前端原型，未连接远端判题与持久层。</p>` : ""}
      `
          : !sampleHtml
          ? `<p class="page-head__sub">${isLiveMode ? "可先点击「运行样例」验证输出，或点击「提交」进入评测队列。" : "提交代码后查看各测试点耗时与内存。"}</p>`
          : ""
      }
    </div>
  `;
}

function renderIdeView() {
  const statePanel = isLive() ? null : renderDataStatePanel("做题工作区");
  if (statePanel) {
    return `<div class="workspace">${statePanel}</div>`;
  }

  const vm = getIdeViewModel();
  return `
    <div id="ide-context-slot">${renderIdeContextBannerHtml(vm)}</div>

    <div class="ide-split">
      <section class="ide-left" id="ide-left-pane" aria-label="题面与提交记录">
        ${renderIdeLeftPaneInner(vm)}
      </section>

      <section class="ide-right" aria-label="代码编辑器与判题面板">
        <div class="editor-bar" id="ide-editor-bar">
          ${renderIdeEditorBarInner(vm)}
        </div>

        <div class="ide-editor-mount" id="ide-editor-mount"></div>

        <section class="judge-drawer ${state.drawerCollapsed ? "is-collapsed" : ""}" id="ide-judge-drawer" aria-label="运行与判题详情面板">
          ${renderIdeJudgeDrawerInner(vm)}
        </section>
      </section>
    </div>
  `;
}

function destroyIdeEditor() {
  if (ideEditor) {
    try {
      ideEditor.destroy();
    } catch {}
    ideEditor = null;
    ideMountedKey = null;
  }
}

function mountOrSyncIdeEditor() {
  const mountEl = document.getElementById("ide-editor-mount");
  if (!mountEl) {
    destroyIdeEditor();
    return;
  }
  const problem = getProblem(state.problemId);
  const editorLang = toEditorLang(state.language);
  const code = getCodeFor(problem, editorLang);
  const nextKey = `${problem.id}:${editorLang}`;

  if (!ideEditor) {
    ideEditor = mountCodeEditor(mountEl, {
      language: editorLang,
      value: code,
      onChange: (nextCode) => {
        const curProb = getProblem(state.problemId);
        state.codeDrafts[`${curProb.id}:${toEditorLang(state.language)}`] = nextCode;
        state.live.pendingSubmit = null;
      },
      onSubmit: () => {
        if (isLive()) runLiveSubmission();
        else runSimulatedJudge();
      },
      onReset: () => {
        const curProb = getProblem(state.problemId);
        const eLang = toEditorLang(state.language);
        delete state.codeDrafts[`${curProb.id}:${eLang}`];
        state.live.pendingSubmit = null;
        return eLang === "python" ? (curProb.starterPython || "") : (curProb.starterCpp || "");
      },
    });
    ideMountedKey = nextKey;
    return;
  }

  if (ideMountedKey !== nextKey) {
    ideEditor.setLanguage(editorLang);
    ideEditor.setValue(code);
    ideMountedKey = nextKey;
  }
}

function updateIdeInPlace() {
  const vm = getIdeViewModel();
  const ctxSlot = document.getElementById("ide-context-slot");
  const leftPane = document.getElementById("ide-left-pane");
  const editorBar = document.getElementById("ide-editor-bar");
  const judgeDrawer = document.getElementById("ide-judge-drawer");
  if (ctxSlot) ctxSlot.innerHTML = renderIdeContextBannerHtml(vm);
  if (leftPane) leftPane.innerHTML = renderIdeLeftPaneInner(vm);
  if (editorBar) editorBar.innerHTML = renderIdeEditorBarInner(vm);
  if (judgeDrawer) {
    judgeDrawer.classList.toggle("is-collapsed", state.drawerCollapsed);
    judgeDrawer.innerHTML = renderIdeJudgeDrawerInner(vm);
  }
  mountOrSyncIdeEditor();
}

// ─── View 3: Leaderboard (Strictly Learners Only — Teachers Excluded!) ────
function getSortedLearners() {
  if (isLive()) {
    return (state.live.rankings || []).map((entry, idx) => ({
      id: `rank-${idx + 1}`,
      name: entry.display_name || `用户 #${entry.rank ?? idx + 1}`,
      handle: entry.display_name || `rank-${entry.rank ?? idx + 1}`,
      role: "student",
      org: null,
      group: "公开练习",
      publicSolved: entry.solved ?? 0,
      attempts: null,
      rate: null,
      recentProblem: null,
      lastAcAt: "",
      diffBreakdown: null,
      recentSolves: [],
      rank: entry.rank ?? idx + 1,
      level: resolveUserLevel(entry.solved ?? 0),
    }));
  }
  return LEADERBOARD_ENTRIES.filter((entry) => entry.role !== "teacher")
    .sort((a, b) => b.publicSolved - a.publicSolved || a.attempts - b.attempts)
    .map((entry, idx) => ({
      ...entry,
      rank: idx + 1,
      rate: entry.attempts > 0 ? (entry.publicSolved / entry.attempts) * 100 : 0,
      level: resolveUserLevel(entry.publicSolved),
    }));
}

function renderSpecBar(breakdown, total) {
  if (!breakdown) return `<span class="cell-code">—</span>`;
  const safeTotal = Math.max(total, 1);
  const parts = DIFF_ORDER.map((k) => {
    const count = breakdown?.[k] || 0;
    return { key: k, label: DIFFICULTIES[k].label, cls: DIFFICULTIES[k].cls, count };
  }).filter((p) => p.count > 0);
  const summary = parts.map((p) => `${p.label} ${p.count}`).join(" / ");
  return `
    <span class="spec-bar" title="${escapeHtml(summary)}">
      ${parts
        .map((p) => {
          const pct = Math.max(4, (p.count / safeTotal) * 100);
          return `<span class="spec-bar__seg ${p.cls}" style="width: ${pct.toFixed(1)}%;"></span>`;
        })
        .join("")}
    </span>
  `;
}

function renderLeaderboardView() {
  const persona = getPersona();
  const statePanel = isLive() ? null : renderDataStatePanel("排名");
  const liveMode = isLive();

  const learners = getSortedLearners();
  const tierCounts = Object.fromEntries(USER_LEVELS.map((u) => [String(u.tier), 0]));
  for (const e of learners) {
    tierCounts[String(e.level.tier)] = (tierCounts[String(e.level.tier)] || 0) + 1;
  }

  let filtered = learners.filter((entry) => {
    const q = state.lbSearch.trim().toLowerCase();
    if (q && !entry.name.toLowerCase().includes(q) && !entry.handle.toLowerCase().includes(q) && !entry.group.toLowerCase().includes(q)) {
      return false;
    }
    if (!liveMode) {
      if (state.lbScope === "solo" && entry.role !== "solo") return false;
      if (state.lbScope === "school" && entry.role !== "student") return false;
    }
    if (state.lbTier !== "all" && String(entry.level.tier) !== state.lbTier) return false;
    return true;
  });

  if (!liveMode) {
    if (state.lbSort === "rate") {
      filtered = [...filtered].sort((a, b) => (b.rate ?? 0) - (a.rate ?? 0) || b.publicSolved - a.publicSolved);
    } else if (state.lbSort === "recent") {
      filtered = [...filtered].sort((a, b) => b.lastAcAt.localeCompare(a.lastAcAt) || b.publicSolved - a.publicSolved);
    }
  }

  const myMatchName = liveMode ? (state.live.rankingDisplayName || persona.handle) : persona.handle;
  const myRow = learners.findIndex((e) => e.handle === myMatchName || e.name === myMatchName);
  const defaultHandle = myRow >= 0 ? learners[myRow].handle : learners[0]?.handle || null;
  const selected =
    filtered.find((e) => e.handle === state.lbSelectedHandle) ||
    (!state.lbSelectedHandle && defaultHandle ? filtered.find((e) => e.handle === defaultHandle) : null) ||
    filtered[0] ||
    learners.find((e) => e.handle === state.lbSelectedHandle) ||
    learners[0] ||
    null;

  const nextLevel = selected?.level?.next
    ? USER_LEVELS.find((u) => u.tier === selected.level.tier + 1)
    : null;
  const promoPct = selected
    ? selected.level.next
      ? Math.min(100, Math.round((selected.publicSolved / selected.level.next) * 100))
      : 100
    : 0;
  const maxTierCount = Math.max(...Object.values(tierCounts), 1);

  const rankPrefHtml =
    liveMode && persona.canSubmit && !persona.isTeacher
      ? `
      <div style="display: inline-flex; flex-wrap: wrap; align-items: center; gap: var(--space-xs);">
        <label class="visually-hidden" for="lb-pref-input">榜单展示昵称</label>
        <input id="lb-pref-input" class="field-input" type="text" style="width: 150px; min-height: 32px;" value="${escapeHtml(state.live.rankingPrefInput || state.live.rankingDisplayName || persona.handle)}" placeholder="展示昵称">
        <button class="btn" type="button" data-action="save-ranking-pref" ${state.live.rankingPrefBusy ? "disabled" : ""}>展示上榜</button>
        ${state.live.rankingDisplayName ? `<button class="btn btn--quiet" type="button" data-action="hide-ranking-pref" ${state.live.rankingPrefBusy ? "disabled" : ""}>隐藏</button>` : ""}
      </div>
    `
      : `<span class="rank-bar__rule">仅统计公开练习 AC，不含教师账号</span>`;

  const rankBarHtml = persona.isTeacher
    ? `
      <div class="rank-bar" aria-label="排名说明">
        <div class="rank-bar__self">
          <span class="rank-bar__pos">教师账号不参与公开排名</span>
          <span class="rank-bar__rule">在榜人数</span>
          <span class="rank-bar__meta">${learners.length}</span>
        </div>
        <span class="rank-bar__rule">仅统计公开练习 AC，不含教师账号</span>
      </div>
    `
    : persona.id === "guest"
    ? `
      <div class="rank-bar" aria-label="排名说明">
        <div class="rank-bar__self">
          <span class="rank-bar__pos">游客浏览</span>
          <span class="rank-bar__rule">登录后参与公开排名</span>
        </div>
        <span class="rank-bar__rule">仅统计公开练习 AC，不含教师账号</span>
      </div>
    `
    : `
      <div class="rank-bar" aria-label="我的公开排名">
        <div class="rank-bar__self">
          <span class="rank-bar__pos">${myRow >= 0 ? `我的排名：#${learners[myRow].rank}` : "暂未上榜"}</span>
          ${renderUserLevel(persona.username, persona.publicSolved)}
          <span class="rank-bar__meta">AC ${persona.publicSolved}</span>
          ${liveMode && state.live.rankingPrefNotice ? `<span class="rank-bar__rule">${escapeHtml(state.live.rankingPrefNotice)}</span>` : ""}
        </div>
        ${rankPrefHtml}
      </div>
    `;

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>排名</h1>
      </div>
      <div class="page-head__actions">
        <button class="btn btn--primary" type="button" data-nav="problems">题库</button>
      </div>
    </header>

    ${renderApiBanner(state.live.rankingsError)}

    <div class="diff-strip" role="group" aria-label="按等级快速筛选">
      <button
        class="diff-chip"
        type="button"
        data-lb-tier="all"
        aria-pressed="${state.lbTier === "all"}"
      >
        <span class="diff-chip__bar" aria-hidden="true"></span>
        <span class="diff-chip__label">全部</span>
        <span class="diff-chip__count">${learners.length}</span>
      </button>
      ${USER_LEVELS.map(
        (u) => `
        <button
          class="diff-chip ${u.cls}"
          type="button"
          data-lb-tier="${u.tier}"
          aria-pressed="${state.lbTier === String(u.tier)}"
        >
          <span class="diff-chip__bar" aria-hidden="true"></span>
          <span class="diff-chip__label">${escapeHtml(u.name)}</span>
          <span class="diff-chip__count">${tierCounts[String(u.tier)] || 0}</span>
        </button>
      `
      ).join("")}
    </div>

    <div class="toolbar" role="search" aria-label="排名筛选与排序">
      <label class="visually-hidden" for="lb-search">搜索选手姓名、账号或班级</label>
      <input id="lb-search" class="field-input toolbar__search" type="search" value="${escapeHtml(state.lbSearch)}" placeholder="${liveMode ? "搜索展示昵称" : "搜索姓名、账号或班级"}">

      ${
        !liveMode
          ? `
        <div class="toolbar__group">
          <div class="seg-control" role="group" aria-label="范围筛选">
            <button class="seg-control__btn" type="button" data-lb-scope="all" aria-pressed="${state.lbScope === "all"}">全部</button>
            <button class="seg-control__btn" type="button" data-lb-scope="school" aria-pressed="${state.lbScope === "school"}">本校</button>
            <button class="seg-control__btn" type="button" data-lb-scope="solo" aria-pressed="${state.lbScope === "solo"}">独立</button>
          </div>

          <label class="visually-hidden" for="lb-sort">排序方式</label>
          <select id="lb-sort" class="field-select">
            <option value="ac" ${state.lbSort === "ac" ? "selected" : ""}>按公开 AC</option>
            <option value="rate" ${state.lbSort === "rate" ? "selected" : ""}>按通过率</option>
            <option value="recent" ${state.lbSort === "recent" ? "selected" : ""}>按近期活跃</option>
          </select>
        </div>
      `
          : ""
      }

      <span class="toolbar__meta">${statePanel ? 0 : filtered.length} / ${learners.length}</span>
    </div>

    ${rankBarHtml}

    ${
      statePanel ||
      (liveMode && state.live.rankingsLoading && learners.length === 0
        ? `
      <section aria-label="排名加载中" class="skeleton-stack">
        <div class="skeleton-row"></div>
        <div class="skeleton-row"></div>
        <div class="skeleton-row"></div>
      </section>
    `
        : `
      <div class="lb-layout">
        <div class="lb-main">
          ${
            filtered.length === 0
              ? `
            <section class="state-panel" role="status">
              <h2>${learners.length === 0 ? "暂无上榜学习者" : "无匹配选手"}</h2>
              <p>${learners.length === 0 ? "通过至少 1 道公开题并开启榜单昵称后即可上榜。" : "请调整搜索词或等级筛选条件。"}</p>
              ${learners.length > 0 ? `<button class="btn" type="button" data-action="reset-lb">清空筛选</button>` : ""}
            </section>
          `
              : `
            <div class="table-wrap">
              <table class="data-table lb-table">
                <thead>
                  <tr>
                    <th>排名</th>
                    <th>选手</th>
                    ${!liveMode ? `<th class="hide-sm">难度构成</th>` : ""}
                    <th class="num">公开 AC</th>
                    ${!liveMode ? `<th class="num hide-sm">通过率</th><th class="num hide-sm">近期通过</th>` : ""}
                  </tr>
                </thead>
                <tbody>
                  ${filtered
                    .map((entry) => {
                      const isSelected = selected && entry.handle === selected.handle;
                      const isSelf = entry.handle === myMatchName || entry.name === myMatchName;
                      const rowCls = isSelected ? "is-selected" : isSelf ? "is-highlighted" : "";
                      return `
                      <tr class="${rowCls}" data-select-learner="${escapeHtml(entry.handle)}">
                        <td><span class="rank-num ${entry.rank <= 3 ? "is-top" : ""}">#${entry.rank}</span></td>
                        <td>
                          ${renderUserLevel(entry.name, entry.publicSolved)}
                          ${!liveMode ? `<span class="lb-org-tag hide-sm">${escapeHtml(entry.group)}</span>` : ""}
                        </td>
                        ${!liveMode ? `<td class="hide-sm">${renderSpecBar(entry.diffBreakdown, entry.publicSolved)}</td>` : ""}
                        <td class="num rank-num">${entry.publicSolved}</td>
                        ${
                          !liveMode
                            ? `
                          <td class="num cell-code hide-sm">${entry.rate.toFixed(1)}%</td>
                          <td class="num hide-sm">
                            <button class="score-btn" type="button" data-open-problem="${escapeHtml(entry.recentProblem)}" data-context="public">${escapeHtml(entry.recentProblem)}</button>
                          </td>
                        `
                            : ""
                        }
                      </tr>
                    `;
                    })
                    .join("")}
                </tbody>
              </table>
            </div>
          `
          }
        </div>

        <aside class="lb-rail" aria-label="选手速览与等级分布">
          ${
            selected
              ? `
            <section class="lb-inspector" aria-label="选手速览">
              <div class="lb-inspector__head">
                <div class="lb-inspector__top">
                  <span class="lb-inspector__rank">#${selected.rank}</span>
                  <span class="lb-inspector__tier">${escapeHtml(selected.level.name)}</span>
                </div>
                <h2 class="lb-inspector__name ${selected.level.cls}">${escapeHtml(selected.name)}</h2>
                <div class="lb-inspector__meta">
                  <span class="lb-inspector__handle">@${escapeHtml(selected.handle)}</span>
                  <span>${escapeHtml(selected.group)}</span>
                </div>
              </div>

              <div class="lb-inspector__stats">
                <div class="lb-stat">
                  <span class="lb-stat__label">公开 AC</span>
                  <span class="lb-stat__value">${selected.publicSolved}</span>
                </div>
                <div class="lb-stat">
                  <span class="lb-stat__label">${selected.rate !== null ? "通过率" : "当前排名"}</span>
                  <span class="lb-stat__value">${selected.rate !== null ? `${selected.rate.toFixed(1)}%` : `#${selected.rank}`}</span>
                </div>
                <div class="lb-stat">
                  <span class="lb-stat__label">距下一档</span>
                  <span class="lb-stat__value">${selected.level.next ? selected.level.remaining : "MAX"}</span>
                </div>
              </div>

              <div class="lb-inspector__promo">
                <div class="lb-inspector__promo-row">
                  <span>${nextLevel ? `晋级 ${escapeHtml(nextLevel.name)}` : "已达最高档位"}</span>
                  <span class="cell-code">${selected.publicSolved} / ${selected.level.next || 300}</span>
                </div>
                <div class="meter-track" role="progressbar" aria-valuenow="${promoPct}" aria-valuemin="0" aria-valuemax="100" aria-label="晋级进度">
                  <div class="meter-fill" style="width: ${promoPct}%;"></div>
                </div>
              </div>

              ${
                selected.diffBreakdown
                  ? `
                <div class="lb-inspector__section">
                  <div class="lb-section-title">难度通过构成</div>
                  <div class="lb-diff-grid">
                    ${DIFF_ORDER.map((key) => {
                      const d = DIFFICULTIES[key];
                      const count = selected.diffBreakdown?.[key] || 0;
                      return `
                        <div class="lb-diff-item ${d.cls}">
                          <span class="lb-diff-item__bar" aria-hidden="true"></span>
                          <span class="lb-diff-item__label">${escapeHtml(d.label)}</span>
                          <span class="lb-diff-item__count">${count}</span>
                        </div>
                      `;
                    }).join("")}
                  </div>
                </div>
              `
                  : ""
              }

              ${
                selected.recentSolves && selected.recentSolves.length > 0
                  ? `
                <div class="lb-inspector__section">
                  <div class="lb-section-title">近期公开通过</div>
                  <div class="lb-recent-list">
                    ${selected.recentSolves
                      .map((rs) => {
                        const prob = getProblem(rs.id);
                        return `
                          <button class="lb-recent__btn" type="button" data-open-problem="${escapeHtml(rs.id)}" data-context="public">
                            <span class="lb-recent__id">${escapeHtml(rs.id)}</span>
                            <span class="lb-recent__title">${escapeHtml(prob ? prob.title : rs.id)}</span>
                            <span class="lb-recent__date">${escapeHtml(rs.at)}</span>
                          </button>
                        `;
                      })
                      .join("")}
                  </div>
                </div>
              `
                  : ""
              }
            </section>
          `
              : ""
          }

          <section class="lb-ladder" aria-label="全站等级分布">
            <div class="lb-section-title">全站等级分布</div>
            <div class="lb-ladder__list">
              ${USER_LEVELS.map((u) => {
                const count = tierCounts[String(u.tier)] || 0;
                const pct = Math.round((count / maxTierCount) * 100);
                const pressed = state.lbTier === String(u.tier);
                return `
                  <button
                    class="lb-ladder__row ${u.cls}"
                    type="button"
                    data-lb-tier-toggle="${u.tier}"
                    aria-pressed="${pressed}"
                  >
                    <span class="lb-ladder__bar" aria-hidden="true"></span>
                    <span class="lb-ladder__name">${escapeHtml(u.name)}</span>
                    <span class="lb-ladder__req">${escapeHtml(u.range)}</span>
                    <span class="lb-ladder__track" aria-hidden="true"><span class="lb-ladder__fill" style="width: ${pct}%;"></span></span>
                    <span class="lb-ladder__count">${count}</span>
                  </button>
                `;
              }).join("")}
            </div>
          </section>
        </aside>
      </div>
    `)
    }
  `;
}

// ─── View 4: Contests List ────────────────────────────────────────────────
function renderContestsView() {
  const persona = getPersona();
  const statePanel = isLive() ? null : renderDataStatePanel("竞赛列表");

  if (isLive() && !persona.canSubmit) {
    return `
      <header class="page-head">
        <div class="page-head__title">
          <h1>竞赛</h1>
        </div>
      </header>
      <section class="state-panel" role="status">
        <h2>登录后查看竞赛</h2>
        <p>赛事报名、赛题与榜单需要登录账号。</p>
        <button class="btn btn--primary" type="button" data-nav="auth">登录 / 注册</button>
      </section>
    `;
  }

  const allContests = isLive() ? state.live.contests : state.contests;
  const filtered = allContests.filter((c) => {
    if (state.contestFilter === "active") return c.status === "running" || c.status === "frozen";
    if (state.contestFilter === "upcoming") return c.status === "upcoming";
    if (state.contestFilter === "ended") return c.status === "ended";
    return true;
  });

  const activeCount = allContests.filter((c) => c.status === "running" || c.status === "frozen").length;
  const featured =
    allContests.find((c) => c.id === "C-2026-01") ||
    allContests.find((c) => c.status === "frozen" || c.status === "running") ||
    allContests[0] ||
    null;

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>竞赛</h1>
      </div>
      <div class="page-head__actions">
        ${
          persona.isTeacher
            ? `<button class="btn btn--primary" type="button" data-nav="create-contest">${ICONS.plus}<span>新建比赛</span></button>`
            : featured
            ? `<button class="btn btn--primary" type="button" data-open-contest="${escapeHtml(featured.id)}">进入比赛</button>`
            : ""
        }
      </div>
    </header>

    ${renderApiBanner(state.live.contestsError)}

    ${
      featured && !statePanel
        ? `
      <section class="contest-strip" aria-label="当前进行中赛事">
        <div class="contest-strip__main">
          <div class="contest-strip__top">
            ${renderContestStatusBadge(featured.status, featured.statusLabel)}
            <span class="contest-strip__code">${escapeHtml(featured.id)}</span>
            <h2 class="contest-strip__title">${escapeHtml(featured.title)}</h2>
          </div>
          <div class="contest-strip__progress">
            <div class="contest-strip__track" role="progressbar" aria-valuenow="${featured.status === "ended" ? 100 : featured.status === "upcoming" ? 0 : 89}" aria-valuemin="0" aria-valuemax="100" aria-label="比赛时间进度">
              <div class="contest-strip__fill" style="width: ${featured.status === "ended" ? 100 : featured.status === "upcoming" ? 0 : 89}%;"></div>
            </div>
            <div class="contest-strip__times">
              <span>${escapeHtml(String(featured.startTime).slice(11, 16) || "—")} <em style="font-family: var(--font-body); font-style: normal;">开赛</em></span>
              <span class="is-freeze">${escapeHtml(String(featured.freezeTime).slice(11, 16) || "—")} <em style="font-family: var(--font-body); font-style: normal;">封榜</em></span>
              <span>${escapeHtml(String(featured.endTime).slice(11, 16) || "—")} <em style="font-family: var(--font-body); font-style: normal;">结束</em></span>
            </div>
          </div>
        </div>
        <div class="contest-strip__actions">
          <span class="contest-strip__clock">${escapeHtml(String(featured.startTime).slice(11, 16) || "—")} / ${escapeHtml(String(featured.endTime).slice(11, 16) || "—")}</span>
          <button class="btn btn--primary" type="button" data-open-contest="${escapeHtml(featured.id)}">进入比赛</button>
        </div>
      </section>
    `
        : ""
    }

    <div class="tablist" role="tablist" aria-label="按比赛状态筛选">
      <button class="tab" type="button" role="tab" aria-selected="${state.contestFilter === "all"}" data-contest-filter="all">全部 <span class="tab__count">${allContests.length}</span></button>
      <button class="tab" type="button" role="tab" aria-selected="${state.contestFilter === "active"}" data-contest-filter="active">进行中 <span class="tab__count">${activeCount}</span></button>
      <button class="tab" type="button" role="tab" aria-selected="${state.contestFilter === "upcoming"}" data-contest-filter="upcoming">报名中</button>
      <button class="tab" type="button" role="tab" aria-selected="${state.contestFilter === "ended"}" data-contest-filter="ended">已结束</button>
    </div>

    ${
      statePanel ||
      (filtered.length === 0
        ? `
      <section class="state-panel" role="status">
        <h2>该分类下暂无比赛</h2>
        <p>可以切换其他状态标签查看历史或进行中的 ACM 赛事。</p>
        <button class="btn" type="button" data-contest-filter="all">查看全部比赛</button>
      </section>
    `
        : `
      <div class="table-wrap">
        <table class="data-table">
          <thead>
            <tr>
              <th class="hide-sm">编号</th>
              <th>比赛名称</th>
              <th class="hide-sm">状态</th>
              <th class="hide-sm">赛制与范围</th>
              <th class="hide-sm">起止与封榜时间</th>
              <th class="num hide-sm">参赛人数</th>
              <th class="num">操作</th>
            </tr>
          </thead>
          <tbody>
            ${filtered
              .map(
                (c) => `
              <tr>
                <td class="cell-code hide-sm">${escapeHtml(c.id)}</td>
                <td>
                  <a class="problem-link" href="#view=contest-room&contest=${escapeHtml(c.id)}" data-open-contest="${escapeHtml(c.id)}">
                    <span>${escapeHtml(c.title)}</span>
                  </a>
                </td>
                <td class="hide-sm">${renderContestStatusBadge(c.status, c.statusLabel)}</td>
                <td class="hide-sm">${escapeHtml(c.format)} / ${escapeHtml(c.visibility)}</td>
                <td class="hide-sm"><span class="cell-code">${escapeHtml(c.startTime.slice(5, 16))} ~ ${escapeHtml(c.endTime.slice(11, 16))}</span> <span>封榜 <span class="cell-code">${escapeHtml(c.freezeTime.slice(11, 16))}</span></span></td>
                <td class="num cell-code hide-sm">${c.registeredCount}</td>
                <td class="num">
                  ${
                    c.status === "upcoming" && !c.isRegistered
                      ? `<button class="btn" type="button" data-register-contest="${escapeHtml(c.id)}">报名</button>`
                      : `<button class="btn" type="button" data-open-contest="${escapeHtml(c.id)}">${c.status === "ended" ? "补题" : "进入"}</button>`
                  }
                </td>
              </tr>
            `
              )
              .join("")}
          </tbody>
        </table>
      </div>
    `)
    }
  `;
}

// ─── View 5: Contest Room (Enter Contest — Problems / Frozen Scoreboard / My Subs) ──
function renderLiveContestRoomView(contest) {
  const probs = state.live.contestProblems || [];
  const sb = state.live.contestScoreboard;
  const rows = sb?.rows || [];
  const isIoi = contest.format === "IOI";
  const mySubs = state.live.submissions.filter((s) => s.context === "竞赛");

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>${escapeHtml(contest.id)} ${escapeHtml(contest.title)}</h1>
        <p class="page-head__sub">${escapeHtml(contest.format)} / 封榜 ${escapeHtml(String(contest.freezeTime).slice(11, 16) || "—")}</p>
      </div>
      <div class="page-head__actions">
        <button class="btn" type="button" data-nav="contests">竞赛列表</button>
        ${
          contest.isOrganizer && contest.frozen
            ? `<button class="btn" type="button" data-action="unfreeze-contest" data-contest-id="${escapeHtml(contest.id)}">解除封榜</button>`
            : ""
        }
        ${
          contest.registrationOpen && contest.registrationEligible && !contest.isRegistered
            ? `<button class="btn btn--primary" type="button" data-register-contest="${escapeHtml(contest.id)}">报名</button>`
            : probs.length > 0
            ? `<button class="btn btn--primary" type="button" data-open-contest-problem="${escapeHtml(probs[0].problemId)}" data-contest-letter="${escapeHtml(probs[0].letter)}">作答 ${escapeHtml(probs[0].letter)} 题</button>`
            : ""
        }
      </div>
    </header>

    ${renderApiBanner(state.live.contestRoomError)}

    <div class="scope-bar" role="region" aria-label="比赛时钟与赛制规则">
      <div class="scope-field">
        <label>状态</label>
        <div class="scope-value">${renderContestStatusBadge(contest.status, contest.statusLabel)}</div>
      </div>
      <div class="scope-field">
        <label>比赛时间</label>
        <div class="scope-value"><span class="cell-code">${escapeHtml(contest.startTime)} ~ ${escapeHtml(String(contest.endTime).slice(11))}</span></div>
      </div>
      <div class="scope-field">
        <label>赛制</label>
        <div class="scope-value"><span class="cell-code">${escapeHtml(contest.format)}</span></div>
      </div>
    </div>

    <div class="tablist" role="tablist" aria-label="比赛内功能视图">
      <button class="tab" type="button" role="tab" aria-selected="${state.contestTab === "problems"}" data-ctab="problems">赛题 <span class="tab__count">${probs.length}</span></button>
      <button class="tab" type="button" role="tab" aria-selected="${state.contestTab === "scoreboard"}" data-ctab="scoreboard">${sb?.frozen ? "榜单（封榜中）" : "榜单"} <span class="tab__count">${rows.length}</span></button>
      <button class="tab" type="button" role="tab" aria-selected="${state.contestTab === "submissions"}" data-ctab="submissions">我的提交 <span class="tab__count">${mySubs.length}</span></button>
    </div>

    ${
      state.contestTab === "scoreboard"
        ? rows.length === 0
          ? `<section class="state-panel" role="status"><h2>暂无榜单记录</h2><p>开赛并产生有效提交后将实时更新。</p></section>`
          : `
        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr>
                <th>名次</th>
                <th>选手</th>
                <th class="num">${isIoi ? "总分" : "过题"}</th>
                <th class="num">${isIoi ? "基点" : "罚时"}</th>
                ${isIoi ? probs.map((p) => `<th class="num hide-sm">${escapeHtml(p.letter)}</th>`).join("") : ""}
              </tr>
            </thead>
            <tbody>
              ${rows
                .map((r, i) => {
                  const totalScore = isIoi ? API.formatBasisPoints(r.total_basis_points) : r.solved;
                  const pScores = r.problem_basis_points || {};
                  return `
                  <tr>
                    <td class="rank-num">#${r.rank ?? i + 1}</td>
                    <td>${escapeHtml(r.learner_id)}</td>
                    <td class="num rank-num">${totalScore ?? 0}</td>
                    <td class="num cell-code">${isIoi ? (r.total_basis_points ?? 0) : (r.penalty_minutes ?? 0)}</td>
                    ${isIoi ? probs.map((p) => `<td class="num cell-code hide-sm">${API.formatBasisPoints(pScores[p.problemId]) ?? "—"}</td>`).join("") : ""}
                  </tr>
                `;
                })
                .join("")}
            </tbody>
          </table>
        </div>
      `
        : state.contestTab === "submissions"
        ? `
      <div class="table-wrap">
        <table class="data-table">
          <thead>
            <tr>
              <th>提交编号</th>
              <th>题目</th>
              <th>判定</th>
              <th class="num">得分</th>
              <th class="num hide-sm">接收时间</th>
            </tr>
          </thead>
          <tbody>
            ${
              mySubs.length === 0
                ? `<tr><td colspan="5">暂无个人竞赛提交。</td></tr>`
                : mySubs
                    .map(
                      (s) => `
                  <tr>
                    <td class="cell-code">${escapeHtml(s.id)}</td>
                    <td class="cell-code">${escapeHtml(s.problemId)}</td>
                    <td>${renderVerdictBadge(s.verdict)}</td>
                    <td class="num cell-code">${s.score ?? "—"}</td>
                    <td class="num cell-code hide-sm">${escapeHtml(s.receivedAt)}</td>
                  </tr>
                `
                    )
                    .join("")
            }
          </tbody>
        </table>
      </div>
    `
        : `
      <div class="table-wrap">
        <table class="data-table">
          <thead>
            <tr>
              <th>编号</th>
              <th>题号</th>
              <th class="hide-sm">版本</th>
              <th class="num">操作</th>
            </tr>
          </thead>
          <tbody>
            ${
              probs.length === 0
                ? `<tr><td colspan="4">比赛未开始或当前账号尚未报名。</td></tr>`
                : probs
                    .map(
                      (p) => `
                  <tr>
                    <td class="rank-num">${escapeHtml(p.letter)}</td>
                    <td><a class="problem-link" href="#view=ide&problem=${encodeURIComponent(p.problemId)}" data-open-contest-problem="${escapeHtml(p.problemId)}" data-contest-letter="${escapeHtml(p.letter)}">${escapeHtml(p.title)}</a></td>
                    <td class="cell-code hide-sm">${escapeHtml(p.version)}</td>
                    <td class="num"><button class="btn btn--quiet" type="button" data-open-contest-problem="${escapeHtml(p.problemId)}" data-contest-letter="${escapeHtml(p.letter)}">${contest.status === "ended" ? "补题" : "进入"}</button></td>
                  </tr>
                `
                    )
                    .join("")
            }
          </tbody>
        </table>
      </div>
    `
    }
  `;
}

function renderContestRoomView() {
  const persona = getPersona();
  const contest = getContest(state.activeContestId);
  if (isLive()) {
    if (!contest) {
      return `
        <header class="page-head"><div class="page-head__title"><h1>竞赛</h1></div><div class="page-head__actions"><button class="btn" type="button" data-nav="contests">返回列表</button></div></header>
        ${renderApiBanner(state.live.contestRoomError) || `<section class="skeleton-stack"><div class="skeleton-row"></div><div class="skeleton-row"></div></section>`}
      `;
    }
    return renderLiveContestRoomView(contest);
  }
  const statePanel = renderDataStatePanel("比赛工作台");

  const mode = contest.status === "frozen" ? state.scoreboardMode : "final";
  const rows = contest.scoreboard
    .map((r) => ({ ...r, active: mode === "frozen" ? r.frozen : r.final }))
    .sort((a, b) => b.active.solved - a.active.solved || a.active.penalty - b.active.penalty);

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>${escapeHtml(contest.id)} ${escapeHtml(contest.title)}</h1>
        <p class="page-head__sub">${escapeHtml(contest.format)} / 错题罚时 ${contest.penaltyMinutes}m / 封榜 ${escapeHtml(contest.freezeTime.slice(11, 16))}</p>
      </div>
      <div class="page-head__actions">
        <button class="btn" type="button" data-nav="contests">竞赛列表</button>
        ${
          contest.status === "upcoming" && !contest.isRegistered
            ? `<button class="btn btn--primary" type="button" data-register-contest="${escapeHtml(contest.id)}">确认报名</button>`
            : contest.problems.length > 0
            ? `<button class="btn btn--primary" type="button" data-open-contest-problem="${escapeHtml(contest.problems[0].problemId)}" data-contest-letter="${escapeHtml(contest.problems[0].letter)}">作答 ${escapeHtml(contest.problems[0].letter)} 题</button>`
            : ""
        }
      </div>
    </header>

    <div class="scope-bar" role="region" aria-label="比赛时钟与赛制规则">
      <div class="scope-field">
        <label>当前状态</label>
        <div class="scope-value">${renderContestStatusBadge(contest.status, contest.statusLabel)}</div>
      </div>
      <div class="scope-field">
        <label>比赛时间（服务端时钟）</label>
        <div class="scope-value"><span class="cell-code">${escapeHtml(contest.startTime)} ~ ${escapeHtml(contest.endTime.slice(11))}</span></div>
      </div>
      <div class="scope-field">
        <label>封榜时点与罚时</label>
        <div class="scope-value"><span class="cell-code">${escapeHtml(contest.freezeTime.slice(11))}</span><span class="user-level__tier">错题 +${contest.penaltyMinutes} 分钟</span></div>
      </div>
      ${
        contest.status === "frozen"
          ? `
        <div class="scope-field" style="margin-left: auto;">
          <label for="sb-mode-select">榜单视图（封榜规则演示）</label>
          <select id="sb-mode-select" class="field-select">
            <option value="frozen" ${state.scoreboardMode === "frozen" ? "selected" : ""}>公开榜（封榜中，显示 ?）</option>
            <option value="final" ${state.scoreboardMode === "final" ? "selected" : ""}>解榜后终榜（组织者预览）</option>
          </select>
        </div>
      `
          : ""
      }
    </div>

    <div class="tablist" role="tablist" aria-label="比赛内功能视图">
      <button class="tab" type="button" role="tab" aria-selected="${state.contestTab === "problems"}" data-ctab="problems">比赛题目 <span class="tab__count">${contest.problems.length}</span></button>
      <button class="tab" type="button" role="tab" aria-selected="${state.contestTab === "scoreboard"}" data-ctab="scoreboard">${contest.status === "frozen" && mode === "frozen" ? "实时公开榜（封榜中）" : "ACM 榜单"} <span class="tab__count">${rows.length}</span></button>
      <button class="tab" type="button" role="tab" aria-selected="${state.contestTab === "submissions"}" data-ctab="submissions">我的赛时提交 <span class="tab__count">${contest.mySubmissions.length}</span></button>
    </div>

    ${
      statePanel ||
      (state.contestTab === "scoreboard"
        ? rows.length === 0
          ? `
          <section class="state-panel" role="status">
            <h2>比赛尚未开赛或暂无榜单记录</h2>
            <p>开赛后产生首次有效提交时，ACM 榜单将按解题数与总罚时自动排序更新。</p>
          </section>
        `
          : `
          <div class="table-wrap">
            <table class="data-table">
              <thead>
                <tr>
                  <th>名次</th>
                  <th>参赛选手</th>
                  <th class="num">过题</th>
                  <th class="num">罚时</th>
                  ${contest.problems.map((p, idx) => `<th class="center ${idx > 1 ? "hide-sm" : ""}">${escapeHtml(p.letter)}</th>`).join("")}
                </tr>
              </thead>
              <tbody>
                ${rows
                  .map(
                    (r, i) => `
                  <tr class="${r.handle === persona.handle ? "is-highlighted" : ""}">
                    <td class="rank-num">#${i + 1}</td>
                    <td>${renderUserLevel(r.contestant, r.publicSolved)} <span class="user-level__tier hide-sm">${escapeHtml(r.orgLabel)}</span></td>
                    <td class="num rank-num">${r.active.solved}</td>
                    <td class="num cell-code">${r.active.penalty}</td>
                    ${contest.problems
                      .map((p, idx) => {
                        const cell = r.active.cells[p.letter] || { state: "none" };
                        const smCls = idx > 1 ? "hide-sm" : "";
                        if (cell.state === "ac") {
                          const triesStr = cell.tries > 1 ? `+${cell.tries - 1}` : "+";
                          return `<td class="center sb-td--ac ${smCls}"><span class="sb-cell sb-cell--ac"><span>${triesStr}</span><span class="sb-cell__time sb-cell__time--mono">${cell.min}m</span></span></td>`;
                        }
                        if (cell.state === "frozen") {
                          return `<td class="center sb-td--frozen ${smCls}"><span class="sb-cell sb-cell--frozen"><span>?</span><span class="sb-cell__time">${cell.tries}次</span></span></td>`;
                        }
                        if (cell.state === "wa") {
                          return `<td class="center sb-td--wa ${smCls}"><span class="sb-cell sb-cell--wa"><span>-${cell.tries}</span></span></td>`;
                        }
                        if (cell.state === "upsolve") {
                          return `<td class="center sb-td--upsolve ${smCls}"><span class="sb-cell sb-cell--upsolve"><span>补题</span></span></td>`;
                        }
                        return `<td class="center user-level__tier ${smCls}">—</td>`;
                      })
                      .join("")}
                  </tr>
                `
                  )
                  .join("")}
              </tbody>
            </table>
          </div>
          <p class="insight-note">+ 通过 / ? 封榜待解榜 / 补题不改终榜</p>
        `
        : state.contestTab === "submissions"
        ? `
          <div class="table-wrap">
            <table class="data-table">
              <thead>
                <tr>
                  <th>提交编号</th>
                  <th>赛题</th>
                  <th>阶段归属</th>
                  <th class="hide-sm">语言</th>
                  <th>判定</th>
                  <th class="num hide-sm">接收时间</th>
                </tr>
              </thead>
              <tbody>
                ${
                  contest.mySubmissions.length === 0
                    ? `<tr><td colspan="6">暂无本场赛事的个人提交记录。</td></tr>`
                    : contest.mySubmissions
                        .map(
                          (s) => `
                    <tr>
                      <td class="cell-code">${escapeHtml(s.id)}</td>
                      <td class="cell-code">${escapeHtml(s.letter)} / ${escapeHtml(s.problemId)}</td>
                      <td>${escapeHtml(s.phase)}</td>
                      <td class="hide-sm">${escapeHtml(s.language)}</td>
                      <td>${renderVerdictBadge(s.verdict)}</td>
                      <td class="num cell-code hide-sm">${escapeHtml(s.receivedAt)}</td>
                    </tr>
                  `
                        )
                        .join("")
                }
              </tbody>
            </table>
          </div>
        `
        : `
          <div class="table-wrap">
            <table class="data-table">
              <thead>
                <tr>
                  <th>赛题</th>
                  <th>题目名称</th>
                  <th class="hide-sm">锁定版本</th>
                  <th class="num hide-sm">通过 / 提交</th>
                  <th class="num">操作</th>
                </tr>
              </thead>
              <tbody>
                ${contest.problems
                  .map(
                    (p) => `
                  <tr>
                    <td class="rank-num">${escapeHtml(p.letter)}</td>
                    <td>
                      <a class="problem-link" href="#view=ide&problem=${escapeHtml(p.problemId)}" data-open-contest-problem="${escapeHtml(p.problemId)}" data-contest-letter="${escapeHtml(p.letter)}">
                        <span>${escapeHtml(p.title)}</span>
                      </a>
                    </td>
                    <td class="cell-code hide-sm">${escapeHtml(p.problemId)} / ${escapeHtml(p.version)}</td>
                    <td class="num cell-code hide-sm">${p.solved} / ${p.attempts}${contest.status === "frozen" && p.frozenPending > 0 ? ` (+?${p.frozenPending})` : ""}</td>
                    <td class="num">
                      <button class="btn btn--quiet" type="button" data-open-contest-problem="${escapeHtml(p.problemId)}" data-contest-letter="${escapeHtml(p.letter)}">${contest.status === "ended" ? "补题" : "进入"}</button>
                    </td>
                  </tr>
                `
                  )
                  .join("")}
              </tbody>
            </table>
          </div>
        `)
    }
  `;
}

// ─── View 6: Create Contest Form ──────────────────────────────────────────
function renderCreateContestView() {
  const persona = getPersona();
  const liveMode = isLive();
  if (!persona.isTeacher) {
    return `
      <header class="page-head">
        <div class="page-head__title">
          <h1>新建比赛</h1>
          <p class="page-head__sub">仅任课教师或组织者可新建比赛。</p>
        </div>
      </header>
      <section class="state-panel" role="status">
        <h2>无建赛权限</h2>
        <p>${liveMode ? "请使用教师账号登录后再发布比赛。" : "请切换为「任课教师」视角。"}</p>
        ${liveMode ? `<button class="btn btn--primary" type="button" data-nav="auth">前往登录</button>` : `<button class="btn btn--primary" type="button" data-switch-persona="teacher">切换为教师视角</button>`}
      </section>
    `;
  }

  const statePanel = liveMode ? null : renderDataStatePanel("新建比赛");
  const f = state.contestForm;
  const availableProblems = getActiveProblemsList();
  const selectedProblems = f.selectedProblemIds.map((id) => getProblem(id)).filter(Boolean);

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>新建比赛</h1>
        <p class="page-head__sub">ACM 赛制 / 服务端时钟计分</p>
      </div>
      <div class="page-head__actions">
        <button class="btn" type="button" data-nav="contests">竞赛列表</button>
      </div>
    </header>

    ${
      statePanel ||
      `
      <div class="form-layout">
        <form id="form-create-contest" novalidate>
          <section class="form-section">
            <h2>基本信息与赛制</h2>
            <div class="form-grid">
              <div class="form-field form-field--full">
                <label for="cc-title">比赛名称（必填）</label>
                <input id="cc-title" class="field-input" type="text" required value="${escapeHtml(f.title)}" placeholder="例如：2026 冬季校内算法邀请赛">
              </div>

              <div class="form-field">
                <label for="cc-format">赛制类型</label>
                <select id="cc-format" class="field-select">
                  <option value="ACM" selected>ACM（过题数优先，同分按罚时升序）</option>
                </select>
              </div>

              <div class="form-field">
                <label for="cc-vis">可见与报名范围</label>
                <select id="cc-vis" class="field-select">
                  <option value="公开报名" ${f.visibility === "公开报名" ? "selected" : ""}>公开报名（所有注册学习者）</option>
                  <option value="仅示例中学" ${f.visibility === "仅示例中学" ? "selected" : ""}>仅示例中学成员</option>
                  <option value="仅高二 A1 班" ${f.visibility === "仅高二 A1 班" ? "selected" : ""}>仅高二 A1 班</option>
                </select>
              </div>

              <div class="form-field">
                <label for="cc-penalty">错误提交罚时（分钟）</label>
                <input id="cc-penalty" class="field-input" type="number" min="0" max="60" value="${f.penaltyMinutes}">
              </div>

              <div class="form-field">
                <label>赛后补题策略</label>
                <label class="check-row">
                  <input id="cc-upsolve" type="checkbox" ${f.allowUpsolving ? "checked" : ""}>
                  <span>结束后开放补题（不改正式终榜）</span>
                </label>
              </div>
            </div>
          </section>

          <section class="form-section" style="padding-top: var(--space-lg);">
            <h2>时间与封榜设置（服务端时钟）</h2>
            <div class="form-grid">
              <div class="form-field">
                <label for="cc-start">开始时间（YYYY-MM-DD HH:MM）</label>
                <input id="cc-start" class="field-input" type="text" value="${escapeHtml(f.startTime)}">
              </div>
              <div class="form-field">
                <label for="cc-freeze">封榜时间（YYYY-MM-DD HH:MM）</label>
                <input id="cc-freeze" class="field-input" type="text" value="${escapeHtml(f.freezeTime)}">
              </div>
              <div class="form-field">
                <label for="cc-end">结束时间（YYYY-MM-DD HH:MM）</label>
                <input id="cc-end" class="field-input" type="text" value="${escapeHtml(f.endTime)}">
              </div>
            </div>
          </section>

          <section class="form-section" style="padding-top: var(--space-lg);">
            <h2>选入赛题（按勾选顺序自动编号 A、B、C…）</h2>
            <div class="picker-list">
              ${availableProblems
                .map((p) => {
                  const idx = f.selectedProblemIds.indexOf(p.id);
                  const checked = idx >= 0;
                  const letter = checked ? String.fromCharCode(65 + idx) : "";
                  return `
                    <div class="picker-item">
                      <div class="picker-item__left">
                        <label class="check-row">
                          <input type="checkbox" data-pick-contest-problem="${escapeHtml(p.id)}" ${checked ? "checked" : ""}>
                          <span class="picker-letter ${checked ? "" : "picker-letter--empty"}">${checked ? letter : "—"}</span>
                          <span class="cell-code">${escapeHtml(p.id)}</span>
                          <span>${escapeHtml(p.title)}</span>
                        </label>
                      </div>
                      <div class="picker-item__right">
                        <span class="picker-diff-slot">${renderDifficultyBadge(p.difficulty)}</span>
                        <span class="cell-code">${escapeHtml(p.version)}</span>
                      </div>
                    </div>
                  `;
                })
                .join("")}
            </div>
          </section>

          <p class="form-help ${f.error ? "form-help--error" : ""}" role="status" aria-live="polite">
            ${escapeHtml(
              f.error ||
                (f.createdId
                  ? liveMode
                    ? `已发布比赛 ${f.createdId}，可在竞赛列表与赛场中查看。`
                    : `已新建 ${f.createdId}（当前为前端原型，刷新后恢复默认数据）。`
                  : liveMode
                  ? "提交后立即发布到后端竞赛服务并锁定当前题目评测版本。"
                  : "当前为前端原型，未连接远端判题与持久层。")
            )}
          </p>

          <div class="form-actions">
            <button class="btn btn--primary" type="submit">新建比赛</button>
            ${
              f.createdId
                ? `<button class="btn" type="button" data-open-contest="${escapeHtml(f.createdId)}">进入 ${escapeHtml(f.createdId)}</button>`
                : ""
            }
          </div>
        </form>

        <aside class="insight-panel" aria-label="赛题编排与规则预检">
          <h2>赛题编排预览（共 ${selectedProblems.length} 题）</h2>
          ${
            selectedProblems.length === 0
              ? `<p class="page-head__sub">请至少勾选 1 道题目以组成比赛。</p>`
              : `
            <div class="picker-list">
              ${selectedProblems
                .map(
                  (p, idx) => `
                <div class="picker-item">
                  <div class="picker-item__left">
                    <span class="picker-letter">${String.fromCharCode(65 + idx)}</span>
                    <span>${escapeHtml(p.title)}</span>
                  </div>
                  <span class="cell-code">${escapeHtml(p.version)}</span>
                </div>
              `
                )
                .join("")}
            </div>
          `
          }
          <p class="insight-note insight-note--divided">开赛后系统按服务端接收时间判断正式赛时、封榜冻结与赛后补题，避免排队耗时影响名次。</p>
        </aside>
      </div>
    `
    }
  `;
}

// ─── View 7: Create Assignment Form (with Live Tag-Bias Preview) ──────────
function renderCreateAssignmentView() {
  const persona = getPersona();
  const liveMode = isLive();
  if (!persona.isTeacher) {
    return `
      <header class="page-head">
        <div class="page-head__title">
          <h1>新建作业</h1>
          <p class="page-head__sub">仅任课教师可在授权班级内发布作业。</p>
        </div>
      </header>
      <section class="state-panel" role="status">
        <h2>无布置作业权限</h2>
        <p>${liveMode ? "请使用任课教师账号登录后再发布班级作业。" : "请切换为「任课教师」视角。"}</p>
        ${liveMode ? `<button class="btn btn--primary" type="button" data-nav="auth">前往登录</button>` : `<button class="btn btn--primary" type="button" data-switch-persona="teacher">切换为教师视角</button>`}
      </section>
    `;
  }

  const statePanel = liveMode ? null : renderDataStatePanel("新建作业");
  const f = state.assignmentForm;
  const availableProblems = getActiveProblemsList();
  const availableClasses = liveMode
    ? state.live.classes.map((c) => ({
        id: c.class_id,
        label: `${c.academic_year || ""} ${c.grade ? `${c.grade}年级` : ""} ${c.label || c.class_id}`.trim(),
      }))
    : state.classrooms.map((c) => ({
        id: c.id,
        label: `${c.academicYear} ${c.grade} ${c.label}`,
      }));
  if (liveMode && availableClasses.length > 0 && !availableClasses.some((c) => c.id === f.classroomId)) {
    f.classroomId = availableClasses[0].id;
  }
  const selectedProblems = f.selectedProblemIds.map((id) => getProblem(id)).filter(Boolean);

  // Live tag-bias pre-check mirroring classroom.rs
  const tagMap = new Map();
  for (const p of selectedProblems) {
    for (const t of new Set(p.tags)) {
      tagMap.set(t, (tagMap.get(t) || 0) + 1);
    }
  }
  const tagRows = Array.from(tagMap.entries()).map(([tag, count], i) => ({
    evidenceId: `tag-${i + 1}`,
    tag,
    count,
  }));

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>新建作业</h1>
        <p class="page-head__sub">按班布置 / 实时标签分布预检</p>
      </div>
      <div class="page-head__actions">
        <button class="btn" type="button" data-nav="classroom">班级作业</button>
      </div>
    </header>

    ${
      statePanel ||
      `
      <div class="form-layout">
        <form id="form-create-assignment" novalidate>
          <section class="form-section">
            <h2>作业归属与截止规则</h2>
            <div class="form-grid">
              <div class="form-field">
                <label for="ca-class">目标学年与班级（仅限本人任课）</label>
                <select id="ca-class" class="field-select">
                  ${
                    availableClasses.length === 0
                      ? `<option value="">暂无任课班级</option>`
                      : availableClasses
                          .map(
                            (c) =>
                              `<option value="${escapeHtml(c.id)}" ${f.classroomId === c.id ? "selected" : ""}>${escapeHtml(c.label)}</option>`
                          )
                          .join("")
                  }
                </select>
              </div>

              <div class="form-field">
                <label for="ca-publish">发布状态</label>
                <select id="ca-publish" class="field-select">
                  <option value="published" ${f.publishMode === "published" ? "selected" : ""}>立即发布（学生可见）</option>
                  <option value="draft" ${f.publishMode === "draft" ? "selected" : ""}>保存为草稿</option>
                </select>
              </div>

              <div class="form-field form-field--full">
                <label for="ca-title">作业标题（必填）</label>
                <input id="ca-title" class="field-input" type="text" required value="${escapeHtml(f.title)}" placeholder="例如：第 7 周：图论基础随堂练习">
              </div>

              <div class="form-field">
                <label for="ca-deadline">截止时间（按服务端接收时间判定）</label>
                <input id="ca-deadline" class="field-input" type="text" value="${escapeHtml(f.deadline)}">
              </div>

              <div class="form-field">
                <label>补交与计分规则</label>
                <label class="check-row">
                  <input id="ca-upsolve" type="checkbox" ${f.allowUpsolving ? "checked" : ""}>
                  <span>截止前取最高分，截止后允许补交并单独标记</span>
                </label>
              </div>
            </div>
          </section>

          <section class="form-section" style="padding-top: var(--space-lg);">
            <h2>选择作业题目（已选 ${selectedProblems.length} 题）</h2>
            <div class="picker-list">
              ${availableProblems
                .map((p) => {
                  const checked = f.selectedProblemIds.includes(p.id);
                  return `
                    <div class="picker-item">
                      <div class="picker-item__left">
                        <label class="check-row">
                          <input type="checkbox" data-pick-assignment-problem="${escapeHtml(p.id)}" ${checked ? "checked" : ""}>
                          <span class="cell-code">${escapeHtml(p.id)}</span>
                          <span>${escapeHtml(p.title)}</span>
                        </label>
                      </div>
                      <div class="picker-item__right">
                        <span class="tag-chip hide-sm">${escapeHtml(p.tags.join(" / "))}</span>
                        <span class="picker-diff-slot">${renderDifficultyBadge(p.difficulty)}</span>
                      </div>
                    </div>
                  `;
                })
                .join("")}
            </div>
          </section>

          <p class="form-help ${f.error ? "form-help--error" : ""}" role="status" aria-live="polite">
            ${escapeHtml(
              f.error ||
                (f.createdId
                  ? liveMode
                    ? `已创建作业 ${f.createdId}，可在班级作业页查看按人核分表。`
                    : "已发布作业，全体名册学生已初始化为未交（当前为前端原型）。"
                  : liveMode
                  ? "单题立即发布写入单题作业，多题或草稿写入组合作业（homework）。"
                  : "当前为前端原型，未连接远端判题与持久层。")
            )}
          </p>

          <div class="form-actions">
            <button class="btn btn--primary" type="submit">新建作业</button>
            ${
              f.createdId
                ? `<button class="btn" type="button" data-open-assignment="${escapeHtml(f.createdId)}" data-open-class="${escapeHtml(f.classroomId)}">查看核分表</button>`
                : ""
            }
          </div>
        </form>

        <aside class="insight-panel" aria-label="实时出题标签分布预检">
          <h2>出题标签分布预检（发布前检查偏向）</h2>
          ${
            tagRows.length === 0
              ? `<p class="page-head__sub">勾选题目后，此处实时计算作业各算法标签的覆盖题数。</p>`
              : `
            <div class="table-wrap">
              <table class="data-table">
                <thead>
                  <tr>
                    <th>算法标签</th>
                    <th class="num">覆盖题数</th>
                    <th class="num">占作业题比例</th>
                  </tr>
                </thead>
                <tbody>
                  ${tagRows
                    .map(
                      (r) => `
                    <tr>
                      <td>${escapeHtml(r.tag)}</td>
                      <td class="num">${r.count}</td>
                      <td class="num cell-code">${Math.round((r.count / Math.max(selectedProblems.length, 1)) * 100)}%</td>
                    </tr>
                  `
                    )
                    .join("")}
                </tbody>
              </table>
            </div>
          `
          }
          <p class="insight-note insight-note--divided">一道题可带多个标签，因此各标签题数之和可能大于作业总题数。作业发布后，未交学生也会完整展示在按人核分表中。</p>
        </aside>
      </div>
    `
    }
  `;
}

// ─── View 8: Create Problem Form (R2 Authoring) ───────────────────────────
function renderCreateProblemView() {
  const persona = getPersona();
  if (!persona.isTeacher) {
    return `
      <header class="page-head">
        <div class="page-head__title">
          <h1>新建题目</h1>
          <p class="page-head__sub">仅任课教师与题库维护者可创建编程题并管理隐藏测试数据。</p>
        </div>
      </header>
      <section class="state-panel" role="status">
        <h2>当前角色无出题权限</h2>
        <p>请切换为「任课教师」视角预览题目发布与版本管理表单。</p>
        <button class="btn btn--primary" type="button" data-switch-persona="teacher">切换为任课教师视角</button>
      </section>
    `;
  }

  const statePanel = renderDataStatePanel("新建题目");
  const f = state.problemForm;

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>新建题目</h1>
        <p class="page-head__sub">版本锁定 / 沙箱隔离测试</p>
      </div>
      <div class="page-head__actions">
        <button class="btn" type="button" data-nav="problems">公开题库</button>
      </div>
    </header>

    ${
      statePanel ||
      `
      <div class="form-layout">
        <form id="form-create-problem" novalidate>
          <section class="form-section">
            <h2>题目元信息与资源限制</h2>
            <div class="form-grid">
              <div class="form-field">
                <label for="cp-id">题号</label>
                <input id="cp-id" class="field-input" type="text" value="${escapeHtml(f.id)}">
              </div>

              <div class="form-field">
                <label for="cp-vis">可见性与发布状态</label>
                <select id="cp-vis" class="field-select">
                  <option value="public" ${f.visibility === "public" ? "selected" : ""}>公开发布（进入公开题库）</option>
                  <option value="class" ${f.visibility === "class" ? "selected" : ""}>仅班级私题（不进入公开统计）</option>
                  <option value="draft" ${f.visibility === "draft" ? "selected" : ""}>草稿（仅出题人可见）</option>
                </select>
              </div>

              <div class="form-field form-field--full">
                <label for="cp-title">题目标题（必填）</label>
                <input id="cp-title" class="field-input" type="text" required value="${escapeHtml(f.title)}" placeholder="例如：校园总线区间吞吐校验">
              </div>

              <div class="form-field">
                <label for="cp-diff">难度档位（8 档独立色表）</label>
                <select id="cp-diff" class="field-select">
                  ${Object.values(DIFFICULTIES)
                    .map((d) => `<option value="${d.key}" ${f.difficulty === d.key ? "selected" : ""}>${d.label}</option>`)
                    .join("")}
                </select>
              </div>

              <div class="form-field">
                <label for="cp-tags">算法标签（逗号分隔）</label>
                <input id="cp-tags" class="field-input" type="text" value="${escapeHtml(f.tags)}" placeholder="前缀和, 二分查找">
              </div>

              <div class="form-field">
                <label for="cp-time">时间限制（ms）</label>
                <input id="cp-time" class="field-input" type="number" min="100" max="10000" value="${f.timeLimitMs}">
              </div>

              <div class="form-field">
                <label for="cp-mem">内存限制（MB）</label>
                <input id="cp-mem" class="field-input" type="number" min="32" max="2048" value="${f.memoryLimitMb}">
              </div>
            </div>
          </section>

          <section class="form-section" style="padding-top: var(--space-lg);">
            <h2>题面与公开样例</h2>
            <div class="form-grid">
              <div class="form-field form-field--full">
                <label for="cp-statement">题目描述与输入输出说明</label>
                <textarea id="cp-statement" class="field-textarea">${escapeHtml(f.statement)}</textarea>
              </div>
              <div class="form-field">
                <label for="cp-in">公开样例输入</label>
                <textarea id="cp-in" class="field-textarea field-textarea--mono">${escapeHtml(f.sampleIn)}</textarea>
              </div>
              <div class="form-field">
                <label for="cp-out">公开样例输出</label>
                <textarea id="cp-out" class="field-textarea field-textarea--mono">${escapeHtml(f.sampleOut)}</textarea>
              </div>
            </div>
          </section>

          <section class="form-section" style="padding-top: var(--space-lg);">
            <div class="ai-action-row">
              <h2>隐藏测试点（用于沙箱评测）</h2>
              <button class="btn" type="button" data-action="add-hidden-case">+ 添加隐藏用例</button>
            </div>
            <div class="case-list">
              ${(f.hiddenCases || [])
                .map(
                  (c, idx) => `
                <div class="case-row">
                  <div class="case-row__head">
                    <span>隐藏用例 <span class="cell-code">#${idx + 1}</span></span>
                    ${
                      (f.hiddenCases || []).length > 1
                        ? `<button class="case-row__remove" type="button" data-remove-hidden-case="${idx}">移除</button>`
                        : ""
                    }
                  </div>
                  <div class="case-row__grid">
                    <div class="form-field">
                      <label for="cp-hc-in-${idx}">输入</label>
                      <textarea id="cp-hc-in-${idx}" class="field-textarea field-textarea--mono" data-hc-in="${idx}">${escapeHtml(c.input)}</textarea>
                    </div>
                    <div class="form-field">
                      <label for="cp-hc-out-${idx}">期望输出</label>
                      <textarea id="cp-hc-out-${idx}" class="field-textarea field-textarea--mono" data-hc-out="${idx}">${escapeHtml(c.expected)}</textarea>
                    </div>
                  </div>
                </div>
              `
                )
                .join("")}
            </div>
          </section>

          <p class="form-help ${f.error ? "form-help--error" : ""}" role="status" aria-live="polite">
            ${escapeHtml(f.error || (f.createdId ? (isLive() ? `已保存并发布 ${f.createdId}（v1）。` : `已新建 ${f.createdId}（v1.0，当前为前端原型）。`) : (isLive() ? "提交将写入服务端草稿并按所选可见性发布（自动按 10000 基点分配子任务）。" : "当前为前端原型，未连接远端判题与持久层。")))}
          </p>

          <div class="form-actions">
            <button class="btn btn--primary" type="submit">新建题目</button>
            ${
              f.createdId
                ? `<button class="btn" type="button" data-open-problem="${escapeHtml(f.createdId)}" data-context="public">进入 ${escapeHtml(f.createdId)}</button>`
                : ""
            }
          </div>
        </form>

        <aside class="insight-panel" aria-label="版本锁定与出题列表">
          <h2>${isLive() ? `我的题目 (${state.live.teacherProblems.length})` : "R2 题目版本与用例隔离规则"}</h2>
          ${
            isLive()
              ? state.live.teacherProblems.length === 0
                ? `<p class="page-head__sub">尚未创建题目，提交左侧表单即可写入服务端。</p>`
                : `
              <div class="home-list">
                ${state.live.teacherProblems
                  .map(
                    (pid) => `
                  <button class="home-row" type="button" data-open-problem="${escapeHtml(pid)}" data-context="public">
                    <span class="home-row__left"><span class="cell-code">${escapeHtml(pid)}</span></span>
                    <span class="home-row__right"><span class="user-level__tier">查看</span></span>
                  </button>
                `
                  )
                  .join("")}
              </div>
            `
              : `
            <p class="page-head__sub">题目每次修改并发布后递增版本号（如 v1.0 → v1.1）。已有提交永久关联提交当时的版本，便于老师与学生事后复盘判定。</p>
            <p class="insight-note insight-note--divided">学生端任何 API 响应均不会下发隐藏输入文件与标准答案；测试数据仅挂载至只读判题沙箱。</p>
          `
          }
        </aside>
      </div>
    `
    }
  `;
}

// ─── View 9: Auth (Sign In / Register Personal Account) ───────────────────
function renderAuthView() {
  const isReg = state.authTab === "register";
  const liveMode = isLive();
  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>${isReg ? "注册账号" : "登录账号"}</h1>
        <p class="page-head__sub">${liveMode ? "使用同源会话 Cookie 登录" : "支持独立刷题与班级邀请接入"}</p>
      </div>
      <div class="page-head__actions">
        <button class="btn" type="button" data-nav="problems">游客浏览</button>
      </div>
    </header>

    <div class="form-layout">
      <div class="auth-shell">
        <div class="auth-brand">
          ${renderBrandLogo("brand__logo--lg")}
          <span class="auth-brand__name">CodeNexus</span>
        </div>

        <div class="tablist" role="tablist" aria-label="登录或注册切换" style="margin-bottom: 0;">
          <button class="tab" type="button" role="tab" aria-selected="${!isReg}" data-auth-tab="login">账号登录</button>
          <button class="tab" type="button" role="tab" aria-selected="${isReg}" data-auth-tab="register">注册学生账号</button>
        </div>

        ${state.authError ? renderApiBanner({ message: state.authError, requestId: state.live.authRequestId }, "error") : ""}

        <form id="form-auth" novalidate style="display: flex; flex-direction: column; gap: var(--space-sm);">
          <div class="form-field">
            <label for="auth-handle">账号 ID（必填）</label>
            <input id="auth-handle" class="field-input" type="text" autocomplete="username" required value="${escapeHtml(state.authHandle)}" placeholder="例如 e2e-stu-1">
          </div>

          <div class="form-field">
            <label for="auth-pass">密码（必填）</label>
            <input id="auth-pass" class="field-input" type="password" autocomplete="${isReg ? "new-password" : "current-password"}" required value="${escapeHtml(state.authPassword)}" placeholder="请输入密码">
          </div>

          ${
            isReg && !liveMode
              ? `
            <div class="form-field">
              <label for="auth-invite">班级邀请码（选填）</label>
              <input id="auth-invite" class="field-input" type="text" value="${escapeHtml(state.authInviteCode)}" placeholder="例如 A1-2027，独立刷题留空">
            </div>
          `
              : ""
          }

          ${
            !state.authError
              ? `<p class="form-help" role="status" aria-live="polite">${escapeHtml(state.authNotice || (liveMode ? (isReg ? "注册成功后将自动登录并开启公开练习榜单展示。" : "输入已注册账号与密码即可登录。") : "当前为前端原型，未连接远端判题与持久层。"))}</p>`
              : ""
          }

          <div class="form-actions" style="padding-top: 0;">
            <button class="btn btn--primary" type="submit" ${state.live.authBusy ? 'aria-busy="true" disabled' : ""}>${state.live.authBusy ? "提交中…" : isReg ? "注册" : "登录"}</button>
          </div>
        </form>
      </div>

      <aside class="insight-panel" aria-label="账号权限说明">
        <h2>账号范围</h2>
        <ul class="insight-list">
          <li class="insight-item">
            <strong>独立刷题账号</strong>
            <p>无需加入班级即可刷公开题，计入 6 档等级与学习者排行榜。</p>
          </li>
          <li class="insight-item">
            <strong>学校与班级空间</strong>
            <p>入班学生与教师可访问授权班级作业；私题与赛题记录与公开主页隔离。</p>
          </li>
        </ul>
      </aside>
    </div>
  `;
}

// ─── View 10: Learner Profile (6-tier User Level & Public Progress) ───────
function renderProfileView() {
  const persona = getPersona();
  const liveMode = isLive();
  const statePanel = liveMode ? null : renderDataStatePanel("个人成长主页");

  if (persona.id === "guest") {
    return `
      <header class="page-head">
        <div class="page-head__title">
          <h1>个人主页</h1>
          <p class="page-head__sub">登录后追踪公开通过分布、个人收藏与提交记录。</p>
        </div>
      </header>
      <section class="state-panel">
        <h2>尚未登录</h2>
        <p>个人账号无需加入学校或班级即可刷题与记录等级。</p>
        <div class="form-actions" style="padding-top: 0;">
          <button class="btn btn--primary" type="button" data-nav="auth">登录或注册</button>
          ${!liveMode ? `<button class="btn" type="button" data-switch-persona="solo">切换为独立学生视角</button>` : ""}
        </div>
      </section>
    `;
  }

  const profile = liveMode ? state.live.profile : null;
  const publicSolved = liveMode ? (profile?.public_solved ?? 0) : persona.publicSolved;
  const lvl = resolveUserLevel(publicSolved);
  const remaining = liveMode && profile && profile.remaining_to_next !== undefined ? profile.remaining_to_next : (lvl.next ? lvl.remaining : null);
  const progressPct = lvl.next ? Math.min(100, Math.round((publicSolved / lvl.next) * 100)) : 100;

  const breakdown = liveMode
    ? DIFF_ORDER.map((key) => ({ key, count: profile?.solved_by_difficulty?.[key] ?? 0 }))
    : [
        { key: "introductory", count: 8 },
        { key: "basic", count: 11 },
        { key: "intermediate", count: 9 },
        { key: "advanced", count: 4 },
        { key: "challenge", count: 2 },
        { key: "elite", count: 0 },
        { key: "extreme", count: 0 },
        { key: "unrated", count: 0 },
      ];
  const maxBar = Math.max(...breakdown.map((b) => b.count), 1);
  const favs = liveMode ? state.live.favorites : [];
  const subs = liveMode ? state.live.submissions : state.problems.filter((p) => p.status !== "NONE");

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>${renderUserLevel(persona.username, publicSolved)}</h1>
        <p class="page-head__sub">@${escapeHtml(persona.handle)} / ${persona.org ? `${escapeHtml(persona.org)} ${escapeHtml(persona.classLabel || "")}` : "独立刷题账号"}</p>
      </div>
      <div class="page-head__actions">
        <button class="btn btn--primary" type="button" data-nav="problems">公开题库</button>
      </div>
    </header>

    ${
      statePanel ||
      `
      <section class="profile-band">
        <div>
          <h2>公开练习等级</h2>
          <p class="page-head__sub" style="margin-top: var(--space-xs);">按不同公开题有效 AC 去重计数</p>

          <div class="level-meter">
            <div class="stat-strip stat-strip--three">
              <div class="stat-cell">
                <span class="stat-cell__label">当前等级</span>
                <span class="stat-cell__value">${escapeHtml(lvl.name)}</span>
              </div>
              <div class="stat-cell">
                <span class="stat-cell__label">去重公开 AC</span>
                <span class="stat-cell__value" id="profile-public-solved">${publicSolved}</span>
              </div>
              <div class="stat-cell">
                <span class="stat-cell__label">距下一档</span>
                <span class="stat-cell__value">${remaining !== null ? `${remaining} 题` : "已达最高档"}</span>
              </div>
            </div>
            <div class="meter-track" role="progressbar" aria-valuenow="${progressPct}" aria-valuemin="0" aria-valuemax="100" aria-label="距下一用户等级进度">
              <div class="meter-fill" style="width: ${progressPct}%;"></div>
            </div>
            <p class="meter-legend">6 档公开练习晋级门槛：起步 0 / 勤练 10 / 熟练 30 / 能手 75 / 高手 150 / 资深 300</p>
          </div>
        </div>

        <div>
          <h2>各难度公开通过分布</h2>
          <div class="diff-bars" style="margin-top: var(--space-sm);">
            ${breakdown
              .map((b) => {
                const d = DIFFICULTIES[b.key];
                const pct = Math.round((b.count / maxBar) * 100);
                return `
                  <div class="diff-bar-row ${d.cls}">
                    ${renderDifficultyBadge(b.key)}
                    <div class="diff-bar-row__track">
                      <div class="diff-bar-row__fill" style="width: ${pct}%;"></div>
                    </div>
                    <span class="num"><span class="cell-code">${b.count}</span> 题</span>
                  </div>
                `;
              })
              .join("")}
          </div>
        </div>
      </section>

      ${
        liveMode
          ? `
        <section aria-label="我的收藏" style="margin-bottom: var(--space-lg);">
          <h2 style="margin-bottom: var(--space-sm);">我的收藏 (${favs.length})</h2>
          ${
            favs.length === 0
              ? `<p class="page-head__sub">暂无收藏题目，可在题库或题面页点击星标收藏。</p>`
              : `
            <div class="table-wrap">
              <table class="data-table">
                <thead>
                  <tr>
                    <th>题号</th>
                    <th>题目名称</th>
                    <th class="hide-sm">难度</th>
                    <th class="num">操作</th>
                  </tr>
                </thead>
                <tbody>
                  ${favs
                    .map(
                      (p) => `
                    <tr>
                      <td class="cell-code">${escapeHtml(p.id)}</td>
                      <td><a class="problem-link" href="#view=ide&problem=${encodeURIComponent(p.id)}" data-open-problem="${escapeHtml(p.id)}" data-context="public">${escapeHtml(p.title)}</a></td>
                      <td class="hide-sm">${renderDifficultyBadge(p.difficulty)}</td>
                      <td class="num">
                        <span style="display: inline-flex; align-items: center; gap: var(--space-2xs);">
                          <button class="fav-btn" type="button" data-toggle-fav="${escapeHtml(p.id)}" aria-pressed="true" aria-label="取消收藏">${ICONS.star}</button>
                          <button class="btn btn--quiet" type="button" data-open-problem="${escapeHtml(p.id)}" data-context="public">进入</button>
                        </span>
                      </td>
                    </tr>
                  `
                    )
                    .join("")}
                </tbody>
              </table>
            </div>
          `
          }
        </section>

        <section aria-label="最近提交记录">
          <h2 style="margin-bottom: var(--space-sm);">最近提交 (${subs.length})</h2>
          ${
            subs.length === 0
              ? `<p class="page-head__sub">暂无提交记录。</p>`
              : `
            <div class="table-wrap">
              <table class="data-table">
                <thead>
                  <tr>
                    <th>提交编号</th>
                    <th>题号</th>
                    <th>判定</th>
                    <th class="hide-sm">语言</th>
                    <th class="num hide-sm">接收时间</th>
                  </tr>
                </thead>
                <tbody>
                  ${subs
                    .slice(0, 15)
                    .map(
                      (s) => `
                    <tr>
                      <td class="cell-code">${escapeHtml(s.id)}</td>
                      <td><a class="problem-link cell-code" href="#view=ide&problem=${encodeURIComponent(s.problemId)}" data-open-problem="${escapeHtml(s.problemId)}" data-context="public">${escapeHtml(s.problemId)}</a></td>
                      <td>${renderVerdictBadge(s.verdict)}</td>
                      <td class="hide-sm">${escapeHtml(s.language)}</td>
                      <td class="num cell-code hide-sm">${escapeHtml(s.receivedAt)}</td>
                    </tr>
                  `
                    )
                    .join("")}
                </tbody>
              </table>
            </div>
          `
          }
        </section>
      `
          : `
        <section aria-label="最近可回访的公开练习题目">
          <h2 style="margin-bottom: var(--space-sm);">可回访的公开题目与最近判定</h2>
          <div class="table-wrap">
            <table class="data-table">
              <thead>
                <tr>
                  <th>题号</th>
                  <th>题目名称</th>
                  <th class="hide-sm">难度</th>
                  <th class="hide-sm">当前状态</th>
                  <th class="num">操作</th>
                </tr>
              </thead>
              <tbody>
                ${subs
                  .map(
                    (p) => `
                  <tr>
                    <td class="cell-code">${escapeHtml(p.id)}</td>
                    <td><a class="problem-link" href="#view=ide&problem=${p.id}" data-open-problem="${p.id}" data-context="public">${escapeHtml(p.title)}</a></td>
                    <td class="hide-sm">${renderDifficultyBadge(p.difficulty)}</td>
                    <td class="hide-sm">${renderVerdictBadge(p.status)}</td>
                    <td class="num"><button class="btn btn--quiet" type="button" data-open-problem="${p.id}" data-context="public">回看提交</button></td>
                  </tr>
                `
                  )
                  .join("")}
              </tbody>
            </table>
          </div>
        </section>
      `
      }
    `
    }
  `;
}

// ─── View 11: Teacher Classroom Assignment & Report ───────────────────────
function renderLiveClassroomView(persona) {
  const classes = state.live.classes || [];
  if (state.live.classroomLoading && classes.length === 0) {
    return `
      <header class="page-head"><div class="page-head__title"><h1>${persona.isTeacher ? "班级作业" : "我的作业"}</h1></div></header>
      <section class="skeleton-stack"><div class="skeleton-row"></div><div class="skeleton-row"></div></section>
    `;
  }
  if (classes.length === 0) {
    return `
      <header class="page-head"><div class="page-head__title"><h1>${persona.isTeacher ? "班级作业" : "我的作业"}</h1></div></header>
      ${renderApiBanner(state.live.classroomError)}
      <section class="state-panel" role="status">
        <h2>暂无已加入的班级</h2>
        <p>当前账号尚未关联任何学年班级名册。</p>
      </section>
    `;
  }

  const cls = classes.find((c) => c.class_id === state.classroomId) || classes[0];
  const items = state.live.assignmentsByClass[cls.class_id] || [];
  const activeItem = items.find((x) => x.id === state.assignmentId) || items[0] || null;
  const rep = state.live.assignmentReport;
  const grade = state.live.assignmentGrade;
  const ana = state.live.assignmentAnalysis;

  const modelStatusLabel = {
    not_requested: "尚未生成",
    disabled: "未配置模型",
    no_evidence: "暂无标签证据",
    available: "已生成建议",
    failed: "模型调用失败",
  };
  const modelStatus = ana?.model?.status || "not_requested";
  const csvUrl = activeItem && activeItem.kind === "single"
    ? API.getAssignmentReportCsvUrl(cls.class_id, activeItem.id)
    : null;

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>${persona.isTeacher ? "班级作业" : "我的作业"}</h1>
        <p class="page-head__sub">${escapeHtml(cls.academic_year)} ${escapeHtml(cls.grade)}年级 ${escapeHtml(cls.label)} / ${escapeHtml((cls.teachers || []).join("、"))}</p>
      </div>
      <div class="page-head__actions">
        ${csvUrl && persona.isTeacher ? `<a class="btn" href="${escapeHtml(csvUrl)}" download>导出 CSV</a>` : ""}
        ${persona.isTeacher ? `<button class="btn btn--primary" type="button" data-nav="create-assignment">${ICONS.plus}<span>新建作业</span></button>` : ""}
        ${
          !persona.isTeacher && activeItem && activeItem.kind === "single"
            ? `<button class="btn btn--primary" type="button" data-open-live-assignment="${escapeHtml(activeItem.id)}" data-live-class="${escapeHtml(cls.class_id)}" data-live-problem="${escapeHtml(activeItem.problemId)}">进入作业</button>`
            : ""
        }
      </div>
    </header>

    ${renderApiBanner(state.live.classroomError)}

    <div class="scope-bar" role="region" aria-label="班级与作业选择">
      <div class="scope-field">
        <label for="scope-class">学年与班级</label>
        <select id="scope-class" class="field-select">
          ${classes
            .map(
              (c) =>
                `<option value="${escapeHtml(c.class_id)}" ${c.class_id === cls.class_id ? "selected" : ""}>${escapeHtml(c.academic_year)} ${escapeHtml(c.grade)}年级 ${escapeHtml(c.label)}</option>`
            )
            .join("")}
        </select>
      </div>
      <div class="scope-field">
        <label for="scope-assignment">当前作业</label>
        <select id="scope-assignment" class="field-select">
          ${
            items.length === 0
              ? `<option value="">暂无作业</option>`
              : items
                  .map(
                    (a) =>
                      `<option value="${escapeHtml(a.id)}" ${activeItem && a.id === activeItem.id ? "selected" : ""}>${escapeHtml(a.title)}</option>`
                  )
                  .join("")
          }
        </select>
      </div>
      ${
        activeItem
          ? `
        <div class="scope-field" style="margin-left: auto;">
          <label>截止时间</label>
          <div class="scope-value"><span class="cell-code">${escapeHtml(activeItem.deadline)}</span></div>
        </div>
      `
          : ""
      }
    </div>

    ${
      !activeItem
        ? `<section class="state-panel" role="status"><h2>当前班级暂无作业</h2><p>教师可点击右上角「新建作业」布置题目。</p></section>`
        : `
      ${
        persona.isTeacher
          ? `
        <div class="tablist" role="tablist" aria-label="教师报告子视图">
          <button class="tab" type="button" role="tab" aria-selected="${state.classroomTab === "grading"}" data-class-tab="grading">按人核分</button>
          <button class="tab" type="button" role="tab" aria-selected="${state.classroomTab === "analytics"}" data-class-tab="analytics">标签分析</button>
        </div>
      `
          : ""
      }

      ${
        persona.isTeacher && state.classroomTab === "analytics"
          ? `
        <div class="analytics-grid">
          <div>
            <h2 style="margin-bottom: var(--space-xs);">标签分布与通过统计</h2>
            <div class="table-wrap">
              <table class="data-table">
                <thead>
                  <tr>
                    <th>证据编号</th>
                    <th>算法标签</th>
                    <th class="num">题数</th>
                    <th class="num">尝试次数</th>
                    <th class="num">有判定人数</th>
                    <th class="num">人题通过 / 尝试</th>
                  </tr>
                </thead>
                <tbody>
                  ${
                    (ana?.aggregate?.tags || []).length === 0
                      ? `<tr><td colspan="6">暂无聚合标签统计。</td></tr>`
                      : (ana.aggregate.tags || [])
                          .map(
                            (t) => `
                        <tr class="${state.highlightedEvidenceId === t.evidence_id ? "is-highlighted" : ""}">
                          <td class="cell-code">${escapeHtml(t.evidence_id)}</td>
                          <td>${escapeHtml(t.tag)}</td>
                          <td class="num">${t.problem_count}</td>
                          <td class="num">${t.attempt_count}</td>
                          <td class="num">${t.learner_count}</td>
                          <td class="num">${t.passed_learner_problem_count} / ${t.learner_problem_count}</td>
                        </tr>
                      `
                          )
                          .join("")
                  }
                </tbody>
              </table>
            </div>
          </div>

          <aside class="insight-panel" aria-label="AI 教学建议">
            <div class="ai-action-row">
              <h2>教学建议</h2>
              <div class="ai-action-row__controls">
                <span class="ai-status">${escapeHtml(modelStatusLabel[modelStatus] || modelStatus)}</span>
                <button class="btn" type="button" data-action="request-ai-analysis" ${state.live.analysisBusy ? "disabled" : ""}>${state.live.analysisBusy ? "生成中…" : "生成教学建议"}</button>
              </div>
            </div>
            ${
              modelStatus === "available" && Array.isArray(ana?.model?.insights)
                ? `
              <ul class="insight-list">
                ${ana.model.insights
                  .map(
                    (ins) => `
                  <li class="insight-item">
                    <strong>${escapeHtml(ins.observation)}</strong>
                    <p>${escapeHtml(ins.teaching_action)}</p>
                    <div style="display: flex; flex-wrap: wrap; gap: var(--space-2xs);">
                      ${(ins.evidence_ids || [])
                        .map(
                          (eid) =>
                            `<button class="evidence-btn" type="button" data-evidence="${escapeHtml(eid)}">证据 <code>${escapeHtml(eid)}</code></button>`
                        )
                        .join("")}
                    </div>
                  </li>
                `
                  )
                  .join("")}
              </ul>
            `
                : `<p class="page-head__sub">${modelStatus === "failed" ? `模型调用失败（${escapeHtml(JSON.stringify(ana?.model?.error || ""))}），左侧统计数据仍可用。` : "点击「生成教学建议」基于受控聚合计数生成教学参考。"}</p>`
            }
          </aside>
        </div>
      `
          : persona.isTeacher
          ? `
        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr>
                <th>学生</th>
                <th>提交状态</th>
                <th class="num">按时成绩</th>
                <th class="num">迟交 / 补交</th>
              </tr>
            </thead>
            <tbody>
              ${
                (rep?.learners || []).length === 0
                  ? `<tr><td colspan="4">暂无学生核分数据。</td></tr>`
                  : (rep.learners || [])
                      .map((row) => {
                        const onTimeScore = activeItem.kind === "homework"
                          ? API.formatBasisPoints(row.totals?.on_time_basis_points)
                          : API.formatBasisPoints(row.on_time?.score_basis_points);
                        const lateScore = activeItem.kind === "homework"
                          ? API.formatBasisPoints(row.totals?.late_basis_points)
                          : API.formatBasisPoints(row.late?.score_basis_points);
                        const subId = row.on_time?.submission_id || row.late?.submission_id || null;
                        const statusText = row.has_system_error
                          ? "系统异常"
                          : row.has_pending
                          ? "评测中"
                          : !row.has_submission && activeItem.kind === "single"
                          ? "未交"
                          : "已提交";
                        return `
                        <tr>
                          <td class="cell-code">${escapeHtml(row.learner_id)}</td>
                          <td><span class="rule-badge ${row.has_system_error ? "verdict--sys" : onTimeScore === 100 ? "verdict--ac" : row.has_submission ? "verdict--partial" : "verdict--none"}">${escapeHtml(statusText)}</span></td>
                          <td class="num">
                            ${
                              subId && activeItem.kind === "single"
                                ? `<button class="score-btn" type="button" data-inspect-live-sub="${escapeHtml(subId)}" data-live-class="${escapeHtml(cls.class_id)}" data-live-assignment="${escapeHtml(activeItem.id)}">${onTimeScore !== null ? onTimeScore : "—"}</button>`
                                : `<span class="cell-code">${onTimeScore !== null ? onTimeScore : "—"}</span>`
                            }
                          </td>
                          <td class="num cell-code">${lateScore !== null ? lateScore : "—"}</td>
                        </tr>
                      `;
                      })
                      .join("")
              }
            </tbody>
          </table>
        </div>
      `
          : `
        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr>
                <th>题目</th>
                <th class="num">按时成绩</th>
                <th class="num">迟交成绩</th>
                <th class="num">操作</th>
              </tr>
            </thead>
            <tbody>
              ${
                activeItem.kind === "homework"
                  ? (activeItem.questions || [])
                      .map((q, idx) => {
                        const qProb = activeItem.problems?.[idx];
                        const qGrade = grade?.questions?.[idx];
                        return `
                        <tr>
                          <td class="cell-code">${escapeHtml(qProb?.problem_id || q.assignment_id)}</td>
                          <td class="num cell-code">${API.formatBasisPoints(qGrade?.on_time?.score_basis_points) ?? "—"}</td>
                          <td class="num cell-code">${API.formatBasisPoints(qGrade?.late?.score_basis_points) ?? "—"}</td>
                          <td class="num"><button class="btn btn--quiet" type="button" data-open-live-assignment="${escapeHtml(q.assignment_id)}" data-live-class="${escapeHtml(cls.class_id)}" data-live-problem="${escapeHtml(qProb?.problem_id || q.assignment_id)}">作答</button></td>
                        </tr>
                      `;
                      })
                      .join("")
                  : `
                  <tr>
                    <td class="cell-code">${escapeHtml(activeItem.problemId)}</td>
                    <td class="num cell-code">${API.formatBasisPoints(grade?.on_time?.score_basis_points) ?? "—"}</td>
                    <td class="num cell-code">${API.formatBasisPoints(grade?.late?.score_basis_points) ?? "—"}</td>
                    <td class="num"><button class="btn btn--quiet" type="button" data-open-live-assignment="${escapeHtml(activeItem.id)}" data-live-class="${escapeHtml(cls.class_id)}" data-live-problem="${escapeHtml(activeItem.problemId)}">作答</button></td>
                  </tr>
                `
              }
            </tbody>
          </table>
        </div>
      `
      }
    `
    }
  `;
}

function renderClassroomView() {
  const persona = getPersona();
  if (isLive()) {
    if (!persona.hasClassroom) {
      return `
        <header class="page-head"><div class="page-head__title"><h1>班级教学空间</h1></div></header>
        <section class="state-panel" role="status">
          <h2>登录后查看班级作业</h2>
          <p>请先登录教师或学生账号。</p>
          <button class="btn btn--primary" type="button" data-nav="auth">登录</button>
        </section>
      `;
    }
    return renderLiveClassroomView(persona);
  }
  if (!persona.hasClassroom) {
    return `
      <header class="page-head">
        <div class="page-head__title">
          <h1>班级教学空间</h1>
          <p class="page-head__sub">当前账号未加入任何组织或班级。独立账号无法访问任何班级作业与学情报告。</p>
        </div>
      </header>
      <section class="state-panel" role="status">
        <h2>无已授权的班级空间</h2>
        <p>权限按组织、学年与班级绑定，可通过左下角账号菜单或 ⌘K 切换「任课教师」或「入班学生」视角。</p>
        <button class="btn btn--primary" type="button" data-switch-persona="teacher">切换为任课教师视角</button>
      </section>
    `;
  }

  const classroom = getClassroom();
  const assignment = getAssignment(classroom);
  const statePanel = renderDataStatePanel("班级作业与学情报告");

  const visibleRows = persona.isTeacher
    ? assignment.gradeRows
    : assignment.gradeRows.filter((r) => r.handle === persona.handle);

  const submittedCount = assignment.gradeRows.filter((r) => r.summaryState !== "未交").length;
  const upsolveStudents = assignment.gradeRows.filter((r) => r.upsolveCount > 0).length;
  const missingStudents = assignment.gradeRows.filter((r) => r.summaryState === "未交").length;

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>${persona.isTeacher ? "班级作业" : "我的作业"}</h1>
        <p class="page-head__sub">${escapeHtml(classroom.academicYear)} ${escapeHtml(classroom.grade)}${escapeHtml(classroom.label)} / ${escapeHtml(classroom.teachers.join("、"))}</p>
      </div>
      <div class="page-head__actions">
        ${
          persona.isTeacher
            ? `
          <button class="btn" type="button" data-open-problem="${assignment.problems[0].id}" data-context="assignment">预览题面</button>
          <button class="btn btn--primary" type="button" data-nav="create-assignment">${ICONS.plus}<span>新建作业</span></button>
        `
            : `<button class="btn btn--primary" type="button" data-open-problem="${assignment.problems[0].id}" data-context="assignment">进入作业</button>`
        }
      </div>
    </header>

    <div class="scope-bar" role="region" aria-label="学年、班级与作业选择条">
      <div class="scope-field">
        <label for="scope-class">学年与班级（按任课关系校验）</label>
        <select id="scope-class" class="field-select">
          ${state.classrooms
            .map(
              (c) =>
                `<option value="${c.id}" ${c.id === classroom.id ? "selected" : ""}>${escapeHtml(c.academicYear)} ${escapeHtml(c.grade)} ${escapeHtml(c.label)}</option>`
            )
            .join("")}
        </select>
      </div>

      <div class="scope-field">
        <label for="scope-assignment">当前作业</label>
        <select id="scope-assignment" class="field-select">
          ${classroom.assignments
            .map((a) => `<option value="${a.id}" ${a.id === assignment.id ? "selected" : ""}>${escapeHtml(a.title)}</option>`)
            .join("")}
        </select>
      </div>

      <div class="scope-field" style="margin-left: auto;">
        <label>截止时间与计分规则</label>
        <div class="scope-value">
          <span class="cell-code">${escapeHtml(assignment.deadline)}</span>
          <span class="user-level__tier">${escapeHtml(assignment.status)}</span>
        </div>
      </div>
    </div>

    ${
      persona.isTeacher
        ? `
      <div class="tablist" role="tablist" aria-label="教师报告子视图">
        <button class="tab" type="button" role="tab" aria-selected="${state.classroomTab === "grading"}" data-class-tab="grading">按人核分表 <span class="tab__count">${assignment.gradeRows.length}</span></button>
        <button class="tab" type="button" role="tab" aria-selected="${state.classroomTab === "analytics"}" data-class-tab="analytics">标签偏向与 AI 证据 <span class="tab__count">${assignment.tagEvidence.length}</span></button>
        <button class="tab" type="button" role="tab" aria-selected="${state.classroomTab === "roster"}" data-class-tab="roster">班级名册与分班溯源 <span class="tab__count">${classroom.roster.length}</span></button>
      </div>
    `
        : ""
    }

    ${
      statePanel ||
      (state.classroomTab === "analytics" && persona.isTeacher
        ? `
        <div class="analytics-grid">
          <div>
            <h2 style="margin-bottom: var(--space-xs);">出题标签分布与已观察学生通过情况</h2>
            <p class="page-head__sub" style="margin-bottom: var(--space-md);">包含无人尝试的已布置题目；一题多标签时各标签题数之和可大于作业题数。</p>
            <div class="table-wrap">
              <table class="data-table">
                <thead>
                  <tr>
                    <th>证据编号</th>
                    <th>算法标签</th>
                    <th class="num">布置题数</th>
                    <th class="num">总尝试次数</th>
                    <th class="num">有判定学生数</th>
                    <th class="num">人题通过 / 尝试</th>
                  </tr>
                </thead>
                <tbody>
                  ${assignment.tagEvidence
                    .map(
                      (t) => `
                    <tr class="${state.highlightedEvidenceId === t.evidenceId ? "is-highlighted" : ""}">
                      <td class="cell-code">${escapeHtml(t.evidenceId)}</td>
                      <td>${escapeHtml(t.tag)}</td>
                      <td class="num">${t.problemCount}</td>
                      <td class="num">${t.attemptCount}</td>
                      <td class="num">${t.learnerCount}</td>
                      <td class="num">${t.passedLearnerProblemCount} / ${t.learnerProblemCount}</td>
                    </tr>
                  `
                    )
                    .join("")}
                </tbody>
              </table>
            </div>
            <p class="insight-note">统计口径说明（来自 codenexus-core classroom 模块）：分母为实际产生判定的学习者集合，并非全班花名册人数，不能直接等同于全班掌握率。</p>
          </div>

          <aside class="insight-panel" aria-label="AI 教学建议与证据联动">
            <h2>教学偏向建议（受控聚合计数生成）</h2>
            <ul class="insight-list">
              ${assignment.aiInsights
                .map(
                  (ins) => `
                <li class="insight-item">
                  <strong>${escapeHtml(ins.title)}</strong>
                  <p>${escapeHtml(ins.detail)}</p>
                  <div>
                    <button class="evidence-btn" type="button" data-evidence="${escapeHtml(ins.evidenceId)}">定位左侧证据 <code>${escapeHtml(ins.evidenceId)}</code></button>
                  </div>
                </li>
              `
                )
                .join("")}
            </ul>
            <p class="insight-note insight-note--divided">模型仅接收受控标签与聚合计数，不发送学生姓名与源码；模型调用失败时页面仍完整保留左侧原始统计表。</p>
          </aside>
        </div>
      `
        : state.classroomTab === "roster" && persona.isTeacher
        ? `
        <div>
          <h2 style="margin-bottom: var(--space-xs);">${escapeHtml(classroom.academicYear)} ${escapeHtml(classroom.grade)} ${escapeHtml(classroom.label)} 名册快照</h2>
          <p class="page-head__sub" style="margin-bottom: var(--space-md);">${escapeHtml(classroom.regroupNote)}。历史学年查询绑定对应学年快照，不覆盖往年任课关系。</p>
          <div class="table-wrap">
            <table class="data-table">
              <thead>
                <tr>
                  <th>学号标识</th>
                  <th>学生（含公开练习等级）</th>
                  <th>账号</th>
                  <th>分班来源</th>
                </tr>
              </thead>
              <tbody>
                ${classroom.roster
                  .map(
                    (stu) => `
                  <tr>
                    <td class="cell-code">${escapeHtml(stu.id)}</td>
                    <td>${renderUserLevel(stu.name, stu.publicSolved)}</td>
                    <td class="cell-code">@${escapeHtml(stu.handle)}</td>
                    <td>${escapeHtml(stu.fromClass)}</td>
                  </tr>
                `
                  )
                  .join("")}
              </tbody>
            </table>
          </div>
        </div>
      `
        : `
        <div class="stat-strip" aria-label="作业提交汇总">
          <div class="stat-cell">
            <span class="stat-cell__label">班级名册人数</span>
            <span class="stat-cell__value">${assignment.gradeRows.length}</span>
            <span class="stat-cell__note">未交学生同样列于下表</span>
          </div>
          <div class="stat-cell">
            <span class="stat-cell__label">已有提交学生</span>
            <span class="stat-cell__value">${submittedCount}</span>
            <span class="stat-cell__note">仅统计本作业上下文提交</span>
          </div>
          <div class="stat-cell">
            <span class="stat-cell__label">截止后补交</span>
            <span class="stat-cell__value">${upsolveStudents}</span>
            <span class="stat-cell__note">截止成绩计 0，保留补交标记</span>
          </div>
          <div class="stat-cell">
            <span class="stat-cell__label">尚未提交</span>
            <span class="stat-cell__value">${missingStudents}</span>
            <span class="stat-cell__note">可结合课堂进度跟进</span>
          </div>
        </div>

        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr>
                <th>学生</th>
                <th>核分状态</th>
                ${assignment.problems.map((p, idx) => `<th class="num ${idx > 0 ? "hide-sm" : ""}">${escapeHtml(p.id)}（${escapeHtml(p.version)}）</th>`).join("")}
                <th class="num">截止总分</th>
              </tr>
            </thead>
            <tbody>
              ${visibleRows
                .map(
                  (row) => `
                <tr>
                  <td>${renderUserLevel(row.name, row.publicSolved)}</td>
                  <td><span class="rule-badge ${row.summaryState === "截止前通过" ? "verdict--ac" : row.summaryState === "部分通过" ? "verdict--partial" : row.summaryState === "已补交" ? "verdict--upsolve" : "verdict--none"}">${escapeHtml(row.summaryState === "已补交" ? "截止后补交" : row.summaryState)}</span></td>
                  ${assignment.problems
                    .map((p, idx) => {
                      const cell = row.scores[p.id];
                      const smCls = idx > 0 ? "hide-sm" : "";
                      if (!cell || cell.missing) {
                        return `<td class="num user-level__tier ${smCls}">未交</td>`;
                      }
                      const label = cell.upsolved ? `0（已补交）` : `${cell.cutoffScore}`;
                      return `
                        <td class="num ${smCls}">
                          <button
                            class="score-btn"
                            type="button"
                            data-inspect-student="${escapeHtml(row.studentId)}"
                            data-inspect-problem="${escapeHtml(p.id)}"
                          >
                            ${renderVerdictBadge(cell.verdict)}
                            <span>${escapeHtml(label)}</span>
                          </button>
                        </td>
                      `;
                    })
                    .join("")}
                  <td class="num cell-code">${row.summaryState === "未交" ? "—" : row.cutoffTotal}</td>
                </tr>
              `
                )
                .join("")}
            </tbody>
          </table>
        </div>
        <p class="insight-note">点击表格内任意已提交分数，可在右侧抽屉直接核对提交编号、接收时间与截止时间比对，以及当次锁定题目版本下的源码。</p>
      `)
    }
  `;
}

// ─── Right Slide-Over Drawer for Teacher Submission Verification ──────────
function renderInspectorDrawer() {
  if (!state.inspectedCell) return "";
  const { studentName, handle, problemId, problemTitle, deadline, cell } = state.inspectedCell;
  return `
    <div class="drawer-scrim" data-action="close-inspector" role="presentation">
      <section class="drawer-panel" role="dialog" aria-modal="true" aria-label="提交核对详情" onclick="event.stopPropagation()">
        <header class="drawer-panel__head">
          <div>
            <h2>${escapeHtml(studentName)} / ${escapeHtml(problemId)} ${escapeHtml(problemTitle)}</h2>
            <p class="page-head__sub">提交编号 ${escapeHtml(cell.submissionId)}（@${escapeHtml(handle)}）</p>
          </div>
          <button class="btn btn--quiet btn--icon" type="button" data-action="close-inspector" aria-label="关闭核对抽屉">
            ${ICONS.close}
          </button>
        </header>
        <div class="drawer-panel__body">
          <dl class="kv-list">
            <div><dt>生效判定</dt><dd>${renderVerdictBadge(cell.verdict)}</dd></div>
            <div><dt>截止成绩 / 补交</dt><dd><span class="cell-code">${cell.cutoffScore}</span> 分 ${cell.upsolved ? "（已补交）" : "（截止前有效）"}</dd></div>
            <div><dt>服务端接收时间</dt><dd class="cell-code">${escapeHtml(cell.receivedAt)}</dd></div>
            <div><dt>作业截止时间</dt><dd class="cell-code">${escapeHtml(deadline)}</dd></div>
            <div><dt>提交语言</dt><dd>${escapeHtml(cell.language)}</dd></div>
            <div><dt>截止前尝试次数</dt><dd><span class="cell-code">${cell.attemptsBeforeCutoff}</span> 次</dd></div>
          </dl>

          <div class="sys-alert" style="border-color: var(--color-accent); background: var(--color-accent-wash);">
            <div class="sys-alert__head">计分依据说明</div>
            <div>${escapeHtml(cell.ruleNote)}</div>
          </div>

          <div>
            <h3 style="margin-bottom: var(--space-xs);">提交源码（仅任课教师与作者本人可见）</h3>
            <pre class="code-block">${escapeHtml(cell.source)}</pre>
          </div>
        </div>
      </section>
    </div>
  `;
}

// ─── Sidebar State Persistence & Shell Sync ──────────────────────────────
function loadSidebarPreference() {
  try {
    const saved = localStorage.getItem(SIDEBAR_STORAGE_KEY);
    if (saved === "collapsed") {
      state.sidebarCollapsed = true;
      state.sidebarPreferenceSet = true;
    } else if (saved === "expanded") {
      state.sidebarCollapsed = false;
      state.sidebarPreferenceSet = true;
    }
  } catch {}
}

function setSidebarCollapsed(collapsed, persist = true) {
  state.sidebarCollapsed = Boolean(collapsed);
  if (persist) {
    state.sidebarPreferenceSet = true;
    try {
      localStorage.setItem(SIDEBAR_STORAGE_KEY, state.sidebarCollapsed ? "collapsed" : "expanded");
    } catch {}
  }
  syncShellChrome();
}

function maybeAutoCollapseForIde() {
  if (state.view === "ide" && !state.sidebarPreferenceSet && !state.ideAutoCollapsedOnce) {
    state.sidebarCollapsed = true;
    state.ideAutoCollapsedOnce = true;
  }
}

function syncShellChrome() {
  const shell = document.getElementById("app-shell");
  if (shell) {
    shell.classList.toggle("is-rail", state.sidebarCollapsed);
    shell.classList.toggle("is-menu-open", state.mobileMenuOpen);
  }

  const toggleBtn = document.getElementById("sidebar-toggle");
  if (toggleBtn) {
    const expanded = !state.sidebarCollapsed;
    toggleBtn.setAttribute("aria-expanded", String(expanded));
    toggleBtn.setAttribute("aria-label", expanded ? "收起侧栏" : "展开侧栏");
    toggleBtn.setAttribute("title", expanded ? "收起侧栏 (⌘B)" : "展开侧栏 (⌘B)");
    toggleBtn.innerHTML = expanded ? ICONS.sidebarCollapse : ICONS.sidebarExpand;
  }

  const mode = document.documentElement.dataset.mode || "light";
  const themeBtn = document.getElementById("theme-toggle");
  if (themeBtn) {
    const nextLabel = mode === "dark" ? "切换浅色主题" : "切换深色主题";
    themeBtn.setAttribute("aria-label", nextLabel);
    themeBtn.setAttribute("title", nextLabel);
    themeBtn.innerHTML = mode === "dark" ? ICONS.sun : ICONS.moon;
  }

  renderPersonaPopover();
}

function renderPersonaPopover() {
  const pop = document.getElementById("persona-popover");
  const trigger = document.getElementById("persona-popover-btn");
  if (trigger) {
    trigger.setAttribute("aria-expanded", String(state.personaPopoverOpen));
  }
  if (!pop) return;
  pop.hidden = !state.personaPopoverOpen;
  if (!state.personaPopoverOpen) return;

  if (isLive()) {
    const viewer = state.live.viewer;
    if (viewer) {
      const roleLabel = viewer.role === "teacher" ? "任课教师" : "注册学生";
      pop.innerHTML = `
        <div class="persona-popover__group">
          <div class="persona-popover__label">当前账号</div>
          <div style="padding: 4px 6px 8px; display: flex; flex-direction: column; gap: 2px;">
            <strong>${escapeHtml(viewer.id)}</strong>
            <span class="user-level__tier">${roleLabel}</span>
          </div>
          <div class="persona-popover__list">
            <button class="account-menu-btn" type="button" data-nav="profile">个人主页</button>
            <button class="account-menu-btn account-menu-btn--danger" type="button" data-action="live-logout">退出登录</button>
          </div>
        </div>
      `;
    } else {
      pop.innerHTML = `
        <div class="persona-popover__group">
          <div class="persona-popover__label">访客模式</div>
          <div class="persona-popover__list">
            <button class="account-menu-btn" type="button" data-nav="auth">登录 / 注册</button>
          </div>
        </div>
      `;
    }
    return;
  }

  const personaOrder = ["teacher", "student", "solo", "guest"];
  pop.innerHTML = `
    <div class="persona-popover__group">
      <div class="persona-popover__label">角色视角</div>
      <div class="persona-popover__list">
        ${personaOrder
          .map((key) => {
            const p = PERSONAS[key];
            return `
              <button
                class="persona-option"
                type="button"
                data-switch-persona="${key}"
                aria-pressed="${state.persona === key}"
              >
                <span>${escapeHtml(p.label)}</span>
              </button>
            `;
          })
          .join("")}
      </div>
    </div>
    <div class="persona-popover__group">
      <div class="persona-popover__label">数据状态</div>
      <div class="persona-popover__states">
        ${DATA_STATES.map(
          (st) => `
          <button
            class="state-pill"
            type="button"
            data-set-state="${st.key}"
            aria-pressed="${state.dataState === st.key}"
          >${escapeHtml(st.label)}</button>
        `
        ).join("")}
      </div>
    </div>
  `;
}

async function handleLiveLogout() {
  if (!isLive()) return;
  try {
    await API.logoutSession();
  } catch {}
  try {
    const bs = await API.getBootstrap();
    applyBootstrap(bs);
  } catch {
    state.live.viewer = null;
    state.live.entries = [];
  }
  clearLiveUserCaches();
  state.personaPopoverOpen = false;
  state.inspectedCell = null;
  if (["classroom", "create-assignment", "create-contest", "create-problem", "profile"].includes(state.view)) {
    state.view = "home";
  }
  await hydrateLiveInitialData();
  render();
  loadLiveDataForCurrentView();
}

function resetIdeLiveTransient() {
  state.live.sampleRunResult = null;
  state.live.sampleRunError = null;
  state.live.activeSubmission = null;
  state.live.pendingSubmit = null;
  state.live.selectedSampleId = null;
}

function switchPersonaTo(nextPersona) {
  if (!PERSONAS[nextPersona]) return;
  state.persona = nextPersona;
  state.personaPopoverOpen = false;
  if (!getPersona().hasClassroom && ["classroom", "create-assignment", "create-contest", "create-problem"].includes(state.view)) {
    state.view = "problems";
  }
  state.inspectedCell = null;
  render();
}

function setDataStateTo(nextState) {
  if (!["full", "loading", "empty", "error"].includes(nextState)) return;
  state.dataState = nextState;
  state.personaPopoverOpen = false;
  render();
}

// ─── Command Palette (⌘K) ────────────────────────────────────────────────
function buildCommandGroups(query) {
  const persona = getPersona();
  const liveMode = isLive();
  const q = query.trim().toLowerCase();
  const activeProblems = getActiveProblemsList();
  const activeContests = liveMode ? state.live.contests : state.contests;

  const goView = (nextView) => {
    state.view = nextView;
    if (nextView === "ide") maybeAutoCollapseForIde();
    render();
    if (liveMode) loadLiveDataForCurrentView();
  };

  const navItems = [
    { id: "nav:home", title: "首页", meta: "HOME", kbd: "", keywords: "home 首页 概览 工作台", run: () => goView("home") },
    { id: "nav:problems", title: "题库", meta: `${activeProblems.length}`, kbd: "", keywords: "problems 题库 list", run: () => goView("problems") },
    { id: "nav:ide", title: "做题", meta: state.problemId, kbd: "", keywords: "ide code 代码 做题", run: () => goView("ide") },
    { id: "nav:contests", title: "竞赛", meta: `ACM ${activeContests.length}`, kbd: "", keywords: "contests acm 比赛 竞赛", run: () => goView("contests") },
    { id: "nav:leaderboard", title: "排名", meta: "TOP", kbd: "", keywords: "leaderboard 排行 排名 榜单", run: () => goView("leaderboard") },
    { id: "nav:profile", title: "个人", meta: `@${persona.handle}`, kbd: "", keywords: "profile 个人 等级", run: () => goView("profile") },
  ];
  if (persona.hasClassroom) {
    const clsMeta = liveMode ? (state.live.classes[0]?.class_id || "CLASS") : getClassroom().id;
    navItems.push({ id: "nav:classroom", title: persona.isTeacher ? "班级作业" : "我的作业", meta: clsMeta, kbd: "", keywords: "classroom 班级 作业 核分", run: () => goView("classroom") });
  }
  if (persona.isTeacher) {
    navItems.push(
      { id: "nav:create-assignment", title: "新建作业", meta: "NEW", kbd: "", keywords: "assignment 布置作业 新建作业", run: () => goView("create-assignment") },
      { id: "nav:create-contest", title: "新建比赛", meta: "ACM", kbd: "", keywords: "contest 建赛 新建比赛", run: () => goView("create-contest") },
      { id: "nav:create-problem", title: "新建题目", meta: "R2", kbd: "", keywords: "problem 出题 新建题目", run: () => goView("create-problem") }
    );
  }
  if (!liveMode || !state.live.viewer) {
    navItems.push({ id: "nav:auth", title: "登录与注册", meta: "AUTH", kbd: "", keywords: "auth login register 登录 注册", run: () => goView("auth") });
  }

  const actionItems = [
    { id: "act:sidebar", title: state.sidebarCollapsed ? "展开侧栏" : "收起侧栏", meta: "", kbd: "⌘B", keywords: "sidebar rail 侧栏 折叠 展开", run: () => setSidebarCollapsed(!state.sidebarCollapsed, true) },
    {
      id: "act:theme",
      title: (document.documentElement.dataset.mode || "light") === "dark" ? "切换浅色主题" : "切换深色主题",
      meta: (document.documentElement.dataset.mode || "light") === "dark" ? "LIGHT" : "DARK",
      kbd: "",
      keywords: "theme dark light 深色 浅色 主题",
      run: () => {
        const next = (document.documentElement.dataset.mode || "light") === "dark" ? "light" : "dark";
        document.documentElement.dataset.mode = next;
        try { localStorage.setItem("codenexus-v2-mode", next); } catch {}
        syncShellChrome();
      },
    },
  ];
  if (liveMode && state.live.viewer) {
    actionItems.push({
      id: "act:logout",
      title: "退出登录",
      meta: "LOGOUT",
      kbd: "",
      keywords: "logout signout 退出 登录 账号",
      run: () => handleLiveLogout(),
    });
  }

  const problemItems = activeProblems.map((p) => {
    const d = DIFFICULTIES[p.difficulty] || DIFFICULTIES.unrated;
    return {
      id: `prob:${p.id}`,
      title: `${p.id} ${p.title}`,
      meta: p.version,
      kbd: "",
      keywords: `${p.id} ${p.title} ${(p.tags || []).join(" ")} ${d.label}`,
      run: () => {
        if (state.problemId !== p.id) resetIdeLiveTransient();
        state.problemId = p.id;
        state.ideContext = "public";
        state.view = "ide";
        state.ideLeftTab = "statement";
        maybeAutoCollapseForIde();
        render();
        if (liveMode) loadLiveProblemDetail(p.id);
      },
    };
  });

  const contestItems = activeContests.map((c) => ({
    id: `contest:${c.id}`,
    title: `${c.id} ${c.title}`,
    meta: c.format,
    kbd: "",
    keywords: `${c.id} ${c.title} ${c.format} ${c.statusLabel}`,
    run: () => {
      state.activeContestId = c.id;
      state.contestTab = "problems";
      state.view = "contest-room";
      render();
      if (liveMode) loadLiveContestRoom(c.id);
    },
  }));

  const rawGroups = [
    { label: "页面导航", items: navItems },
    { label: "快捷操作", items: actionItems },
    { label: "公开题目", items: problemItems },
    { label: "ACM 竞赛", items: contestItems },
  ];

  if (!liveMode) {
    const personaItems = [
      ...["teacher", "student", "solo", "guest"].map((key) => ({
        id: `persona:${key}`,
        title: `切换视角：${PERSONAS[key].label}`,
        meta: state.persona === key ? "ACTIVE" : key,
        kbd: "",
        keywords: `persona role 角色 视角 ${key} ${PERSONAS[key].label} ${PERSONAS[key].username}`,
        run: () => switchPersonaTo(key),
      })),
      ...DATA_STATES.map((st) => ({
        id: `state:${st.key}`,
        title: `数据状态：${st.label}`,
        meta: state.dataState === st.key ? "ACTIVE" : st.key,
        kbd: "",
        keywords: `state 状态 ${st.key} ${st.label}`,
        run: () => setDataStateTo(st.key),
      })),
    ];
    rawGroups.push({ label: "视角与四态", items: personaItems });
  }

  if (!q) {
    return rawGroups
      .filter((g) => g.items.length > 0)
      .map((g) => ({
        label: g.label,
        items: g.label === "公开题目" ? g.items.slice(0, 4) : g.items,
      }));
  }

  return rawGroups
    .map((g) => ({
      label: g.label,
      items: g.items.filter((it) => `${it.title} ${it.meta} ${it.keywords}`.toLowerCase().includes(q)),
    }))
    .filter((g) => g.items.length > 0);
}

function renderCommandList() {
  const body = document.getElementById("cmd-body");
  if (!body) return;
  const groups = buildCommandGroups(state.cmdQuery);
  cmdFlatItems = groups.flatMap((g) => g.items);
  if (state.cmdActiveIndex >= cmdFlatItems.length) {
    state.cmdActiveIndex = Math.max(0, cmdFlatItems.length - 1);
  }
  if (cmdFlatItems.length === 0) {
    body.innerHTML = `<div class="cmd-dialog__empty">未找到匹配项</div>`;
    return;
  }

  let idx = 0;
  body.innerHTML = groups
    .map(
      (g) => `
      <div class="cmd-group">
        <div class="cmd-group__label">${escapeHtml(g.label)}</div>
        ${g.items
          .map((item) => {
            const cur = idx++;
            return `
              <button
                class="cmd-item ${cur === state.cmdActiveIndex ? "is-active" : ""}"
                type="button"
                data-cmd-idx="${cur}"
              >
                <span class="cmd-item__title">${escapeHtml(item.title)}</span>
                <span class="cmd-item__meta">${escapeHtml(item.meta)}</span>
                ${item.kbd ? `<kbd class="kbd">${escapeHtml(item.kbd)}</kbd>` : ""}
              </button>
            `;
          })
          .join("")}
      </div>
    `
    )
    .join("");
}

function openCommandPalette() {
  const dialog = document.getElementById("cmd-dialog");
  if (!dialog) return;
  state.personaPopoverOpen = false;
  syncShellChrome();
  state.cmdQuery = "";
  state.cmdActiveIndex = 0;
  const input = document.getElementById("cmd-input");
  if (input) input.value = "";
  renderCommandList();
  if (!dialog.open) {
    dialog.showModal();
  }
  if (input) input.focus();
}

function closeCommandPalette() {
  const dialog = document.getElementById("cmd-dialog");
  if (dialog && dialog.open) {
    dialog.close();
  }
}

function executeCommandItem(index) {
  const item = cmdFlatItems[index];
  if (!item) return;
  closeCommandPalette();
  item.run();
}

function copySampleText(btn, which) {
  const problem = getProblem(state.problemId);
  const [kind, idxStr] = String(which || "in").split(":");
  const idx = idxStr !== undefined && /^\d+$/.test(idxStr) ? Number(idxStr) : 0;
  const sample = Array.isArray(problem.samples) ? problem.samples[idx] : null;
  const text = kind === "out"
    ? (sample ? sample.expected : problem.sampleOut)
    : (sample ? sample.input : problem.sampleIn);
  const markCopied = () => {
    btn.textContent = "已复制";
    clearTimeout(btn._copyTimer);
    btn._copyTimer = setTimeout(() => {
      if (btn.isConnected) btn.textContent = "复制";
    }, 1500);
  };
  if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
    navigator.clipboard.writeText(text ?? "").then(markCopied).catch(markCopied);
  } else {
    markCopied();
  }
}

// ─── Render Whole App Shell ───────────────────────────────────────────────
function render() {
  const persona = getPersona();
  const lvl = resolveUserLevel(persona.publicSolved);
  const liveMode = isLive();
  const probCount = getActiveProblemsList().length;
  const contestCount = liveMode ? state.live.contests.length : state.contests.length;
  const classCount = liveMode ? state.live.classes.length : state.classrooms.length;

  syncShellChrome();

  const navEl = document.getElementById("sidebar-nav");
  navEl.innerHTML = `
    <div class="nav-group" role="group" aria-label="公开练习">
      <div class="nav-group__label">公开练习</div>
      <button class="nav-item" type="button" data-nav="home" aria-current="${state.view === "home" ? "page" : "false"}" title="首页">
        ${ICONS.home}
        <span class="nav-item__label">首页</span>
      </button>
      <button class="nav-item" type="button" data-nav="problems" aria-current="${state.view === "problems" ? "page" : "false"}" title="题库">
        ${ICONS.list}
        <span class="nav-item__label">题库</span>
        <span class="nav-item__count">${probCount}</span>
      </button>
      <button class="nav-item" type="button" data-nav="ide" aria-current="${state.view === "ide" ? "page" : "false"}" title="做题">
        ${ICONS.code}
        <span class="nav-item__label">做题</span>
      </button>
      <button class="nav-item" type="button" data-nav="contests" aria-current="${state.view === "contests" || state.view === "contest-room" ? "page" : "false"}" title="竞赛">
        ${ICONS.trophy}
        <span class="nav-item__label">竞赛</span>
        <span class="nav-item__count">${contestCount}</span>
      </button>
      <button class="nav-item" type="button" data-nav="leaderboard" aria-current="${state.view === "leaderboard" ? "page" : "false"}" title="排名">
        ${ICONS.rank}
        <span class="nav-item__label">排名</span>
      </button>
      <button class="nav-item" type="button" data-nav="profile" aria-current="${state.view === "profile" ? "page" : "false"}" title="个人">
        ${ICONS.user}
        <span class="nav-item__label">个人</span>
      </button>
    </div>

    ${
      persona.hasClassroom
        ? `
      <div class="nav-group" role="group" aria-label="班级教学">
        <div class="nav-group__label">班级教学</div>
        <button class="nav-item" type="button" data-nav="classroom" aria-current="${state.view === "classroom" ? "page" : "false"}" title="${persona.isTeacher ? "班级作业" : "我的作业"}">
          ${ICONS.school}
          <span class="nav-item__label">${persona.isTeacher ? "班级作业" : "我的作业"}</span>
          <span class="nav-item__count">${classCount}</span>
        </button>
        ${
          persona.isTeacher
            ? `
          <button class="nav-item" type="button" data-nav="create-assignment" aria-current="${state.view === "create-assignment" ? "page" : "false"}" title="新建作业">
            ${ICONS.plus}
            <span class="nav-item__label">新建作业</span>
          </button>
          <button class="nav-item" type="button" data-nav="create-contest" aria-current="${state.view === "create-contest" ? "page" : "false"}" title="新建比赛">
            ${ICONS.plus}
            <span class="nav-item__label">新建比赛</span>
          </button>
          <button class="nav-item" type="button" data-nav="create-problem" aria-current="${state.view === "create-problem" ? "page" : "false"}" title="新建题目">
            ${ICONS.plus}
            <span class="nav-item__label">新建题目</span>
          </button>
        `
            : ""
        }
      </div>
    `
        : ""
    }
  `;

  const footEl = document.getElementById("sidebar-foot");
  const footTitle = liveMode
    ? (state.live.viewer ? `${persona.username}（账号菜单）` : "访客（登录 / 注册）")
    : `${persona.username}（切换视角与状态）`;
  const footSub = liveMode
    ? (persona.id === "guest" ? "登录 / 注册" : persona.isTeacher ? "任课教师" : `${lvl.name} / AC ${persona.publicSolved}`)
    : (persona.id === "guest" ? "切换视角 / 登录" : `${lvl.name} / AC ${persona.publicSolved}`);
  footEl.innerHTML = `
    <button
      class="user-chip-btn"
      id="persona-popover-btn"
      type="button"
      data-action="toggle-persona-popover"
      aria-expanded="${state.personaPopoverOpen}"
      aria-controls="persona-popover"
      title="${escapeHtml(footTitle)}"
    >
      <span class="user-chip">
        <span class="user-chip__avatar" aria-hidden="true">${escapeHtml(persona.initials)}</span>
        <span class="user-chip__meta">
          <span class="user-chip__name ${persona.id === "guest" ? "" : lvl.cls}" ${persona.id === "guest" ? "" : 'style="color: var(--lvl-tone)"'}>${escapeHtml(persona.username)}</span>
          <span class="user-chip__sub">${escapeHtml(footSub)}</span>
        </span>
      </span>
      <svg class="user-chip-btn__caret" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="m4.5 6.5 3.5 3.5 3.5-3.5"/></svg>
    </button>
  `;
  renderPersonaPopover();

  const crumbs = {
    home: "概览 / 首页",
    problems: "题库",
    ide: `做题 / ${state.problemId}`,
    contests: "竞赛",
    "contest-room": `竞赛 / ${state.activeContestId}`,
    leaderboard: "排名",
    profile: "个人",
    classroom: persona.isTeacher ? "班级教学 / 班级作业" : "班级教学 / 我的作业",
    "create-assignment": "班级教学 / 新建作业",
    "create-contest": "班级教学 / 新建比赛",
    "create-problem": "班级教学 / 新建题目",
    auth: "账号 / 登录与注册",
  };
  document.getElementById("topbar-crumb").textContent = crumbs[state.view] || "CodeNexus";

  const mainEl = document.getElementById("app-main");
  mainEl.classList.toggle("is-ide", state.view === "ide");

  const ideReady = liveMode || state.dataState === "full";
  if (state.view === "ide") {
    if (ideReady && ideEditor && document.getElementById("ide-editor-mount")) {
      updateIdeInPlace();
    } else {
      destroyIdeEditor();
      mainEl.innerHTML = renderIdeView();
      if (ideReady) {
        mountOrSyncIdeEditor();
      }
    }
  } else {
    destroyIdeEditor();
    if (state.view === "home") mainEl.innerHTML = renderHomeView();
    else if (state.view === "problems") mainEl.innerHTML = renderProblemsView();
    else if (state.view === "contests") mainEl.innerHTML = renderContestsView();
    else if (state.view === "contest-room") mainEl.innerHTML = renderContestRoomView();
    else if (state.view === "leaderboard") mainEl.innerHTML = renderLeaderboardView();
    else if (state.view === "profile") mainEl.innerHTML = renderProfileView();
    else if (state.view === "classroom") mainEl.innerHTML = renderClassroomView();
    else if (state.view === "create-assignment") mainEl.innerHTML = renderCreateAssignmentView();
    else if (state.view === "create-contest") mainEl.innerHTML = renderCreateContestView();
    else if (state.view === "create-problem") mainEl.innerHTML = renderCreateProblemView();
    else if (state.view === "auth") mainEl.innerHTML = renderAuthView();
  }

  document.getElementById("drawer-root").innerHTML = renderInspectorDrawer();

  writeUrlState();
}

// ─── Simulated Judging & Local Form Handlers ─────────────────────────────
function runSimulatedJudge() {
  const persona = getPersona();
  if (!persona.canSubmit || state.isJudging) return;
  const problem = getProblem(state.problemId);
  state.isJudging = true;
  state.drawerCollapsed = false;
  render();

  setTimeout(() => {
    const verdict = state.simOutcome;
    const now = new Date();
    const ts = `2026-12-03 ${String(now.getHours()).padStart(2, "0")}:${String(now.getMinutes()).padStart(2, "0")}:${String(now.getSeconds()).padStart(2, "0")}`;
    const id = `SUB-20261203-${Math.floor(1000 + Math.random() * 8999)}`;
    const notes = {
      AC: "全部 4 组测试通过。",
      WA: "测试点 #3 输出与标准答案不符（期望 15，实际 13）。",
      TLE: "测试点 #4 超出时间限制 1000 ms。",
      CE: "编译失败：第 11 行缺少分号或未声明符号。",
      SYS: "判题沙箱租约超时（LeaseExpired），已保留提交编号，不计为答错。",
    };
    let contextLabel = "公开练习";
    if (state.ideContext === "assignment" && persona.hasClassroom) contextLabel = "班级作业（补交）";
    if (state.ideContext === "contest") {
      const c = getContest(state.activeContestId);
      contextLabel = c.status === "ended" ? `比赛 ${c.id}（赛后补题）` : `比赛 ${c.id}（封榜期）`;
      c.mySubmissions.unshift({
        id: `CSUB-${Math.floor(1000 + Math.random() * 8999)}`,
        letter: state.ideContestLetter,
        problemId: problem.id,
        phase: c.status === "ended" ? "赛后补题" : "封榜期提交",
        language: state.language === "python" ? "Python 3.12" : "C++20",
        verdict,
        timeMin: c.status === "ended" ? null : 218,
        receivedAt: ts,
      });
    }
    const newSub = {
      id,
      problemId: problem.id,
      version: problem.version,
      context: contextLabel,
      language: state.language === "python" ? "Python 3.12" : "C++20",
      verdict,
      score: verdict === "AC" ? 100 : verdict === "SYS" ? null : 0,
      timeMs: verdict === "SYS" || verdict === "CE" ? null : verdict === "TLE" ? problem.timeLimitMs : 28,
      memoryKb: verdict === "SYS" || verdict === "CE" ? null : 9420,
      receivedAt: ts,
      note: notes[verdict],
      testcases:
        verdict === "SYS" || verdict === "CE"
          ? []
          : [
              { id: "#1", verdict: "AC", ms: 14, kb: 9120 },
              { id: "#2", verdict: "AC", ms: 19, kb: 9240 },
              { id: "#3", verdict: verdict === "WA" ? "WA" : "AC", ms: 26, kb: 9380 },
              { id: "#4", verdict: verdict === "TLE" ? "TLE" : verdict === "WA" ? "WA" : "AC", ms: verdict === "TLE" ? problem.timeLimitMs : 28, kb: 9420 },
            ],
    };
    state.submissions.unshift(newSub);
    state.latestJudgeId = id;
    if (verdict === "AC" && state.ideContext === "public") {
      problem.status = "AC";
    } else if (verdict !== "SYS" && problem.status === "NONE" && state.ideContext === "public") {
      problem.status = "WA";
    }
    state.isJudging = false;
    render();
  }, 550);
}

// ─── Event Delegation ─────────────────────────────────────────────────────
let liveSearchTimer = null;

document.addEventListener("click", (e) => {
  const cmdDialog = document.getElementById("cmd-dialog");
  if (cmdDialog && e.target === cmdDialog) {
    closeCommandPalette();
    return;
  }

  const cmdItemBtn = e.target.closest("[data-cmd-idx]");
  if (cmdItemBtn) {
    executeCommandItem(Number(cmdItemBtn.dataset.cmdIdx));
    return;
  }

  const copySampleBtn = e.target.closest("[data-copy-sample]");
  if (copySampleBtn) {
    copySampleText(copySampleBtn, copySampleBtn.dataset.copySample);
    return;
  }

  const favBtn = e.target.closest("[data-toggle-fav]");
  if (favBtn) {
    toggleLiveFavorite(favBtn.dataset.toggleFav);
    return;
  }

  const removeHcBtn = e.target.closest("[data-remove-hidden-case]");
  if (removeHcBtn) {
    const idx = Number(removeHcBtn.dataset.removeHiddenCase);
    if (Number.isInteger(idx) && state.problemForm.hiddenCases.length > 1) {
      state.problemForm.hiddenCases.splice(idx, 1);
      render();
    }
    return;
  }

  if (
    state.personaPopoverOpen &&
    !e.target.closest("#persona-popover") &&
    !e.target.closest("#persona-popover-btn")
  ) {
    state.personaPopoverOpen = false;
    syncShellChrome();
  }

  const navBtn = e.target.closest("[data-nav]");
  if (navBtn) {
    e.preventDefault();
    state.view = navBtn.dataset.nav;
    state.mobileMenuOpen = false;
    state.personaPopoverOpen = false;
    state.inspectedCell = null;
    maybeAutoCollapseForIde();
    render();
    if (isLive()) loadLiveDataForCurrentView();
    return;
  }

  const diffChip = e.target.closest("[data-diff-chip]");
  if (diffChip) {
    state.difficulty = diffChip.dataset.diffChip;
    render();
    if (isLive()) loadLiveProblems({ append: false });
    return;
  }

  const openDiffBtn = e.target.closest("[data-open-diff]");
  if (openDiffBtn) {
    state.difficulty = openDiffBtn.dataset.openDiff;
    state.view = "problems";
    state.mobileMenuOpen = false;
    render();
    if (isLive()) loadLiveProblems({ append: false });
    return;
  }

  const openLearnerBtn = e.target.closest("[data-open-learner]");
  if (openLearnerBtn) {
    state.lbSelectedHandle = openLearnerBtn.dataset.openLearner;
    state.lbTier = "all";
    state.lbScope = "all";
    state.lbSearch = "";
    state.view = "leaderboard";
    state.mobileMenuOpen = false;
    render();
    if (isLive()) loadLiveRankings();
    return;
  }

  const openClassTabBtn = e.target.closest("[data-open-classroom-tab]");
  if (openClassTabBtn) {
    state.classroomTab = openClassTabBtn.dataset.openClassroomTab;
    state.view = "classroom";
    state.mobileMenuOpen = false;
    render();
    if (isLive()) loadLiveClassesAndAssignments();
    return;
  }

  const lbTierBtn = e.target.closest("[data-lb-tier]");
  if (lbTierBtn) {
    state.lbTier = lbTierBtn.dataset.lbTier;
    render();
    return;
  }

  const lbTierToggle = e.target.closest("[data-lb-tier-toggle]");
  if (lbTierToggle) {
    const nextTier = lbTierToggle.dataset.lbTierToggle;
    state.lbTier = state.lbTier === nextTier ? "all" : nextTier;
    render();
    return;
  }

  const lbScopeBtn = e.target.closest("[data-lb-scope]");
  if (lbScopeBtn) {
    state.lbScope = lbScopeBtn.dataset.lbScope;
    render();
    return;
  }

  const openLiveAssignBtn = e.target.closest("[data-open-live-assignment]");
  if (openLiveAssignBtn) {
    e.preventDefault();
    const aid = openLiveAssignBtn.dataset.openLiveAssignment;
    const cid = openLiveAssignBtn.dataset.liveClass;
    const pid = openLiveAssignBtn.dataset.liveProblem || aid;
    resetIdeLiveTransient();
    state.problemId = pid;
    state.ideContext = "assignment";
    state.live.ideClassId = cid;
    state.live.ideAssignmentId = aid;
    state.view = "ide";
    state.ideLeftTab = "statement";
    state.mobileMenuOpen = false;
    maybeAutoCollapseForIde();
    render();
    if (isLive()) loadLiveProblemDetail(pid);
    return;
  }

  const openProb = e.target.closest("[data-open-problem]");
  if (openProb) {
    e.preventDefault();
    const nextId = openProb.dataset.openProblem;
    if (state.problemId !== nextId || state.ideContext !== (openProb.dataset.context || "public")) {
      resetIdeLiveTransient();
    }
    state.problemId = nextId;
    state.ideContext = openProb.dataset.context || "public";
    state.view = "ide";
    state.ideLeftTab = "statement";
    state.mobileMenuOpen = false;
    maybeAutoCollapseForIde();
    render();
    if (isLive()) loadLiveProblemDetail(nextId);
    return;
  }

  const selectLearnerRow = e.target.closest("[data-select-learner]");
  if (selectLearnerRow) {
    state.lbSelectedHandle = selectLearnerRow.dataset.selectLearner;
    render();
    return;
  }

  const openContest = e.target.closest("[data-open-contest]");
  if (openContest) {
    e.preventDefault();
    state.activeContestId = openContest.dataset.openContest;
    state.contestTab = "problems";
    state.view = "contest-room";
    state.mobileMenuOpen = false;
    render();
    if (isLive()) loadLiveContestRoom(state.activeContestId);
    return;
  }

  const openContestProb = e.target.closest("[data-open-contest-problem]");
  if (openContestProb) {
    e.preventDefault();
    const nextId = openContestProb.dataset.openContestProblem;
    resetIdeLiveTransient();
    state.problemId = nextId;
    state.ideContestLetter = openContestProb.dataset.contestLetter || "A";
    state.ideContext = "contest";
    state.view = "ide";
    state.ideLeftTab = "statement";
    state.mobileMenuOpen = false;
    maybeAutoCollapseForIde();
    render();
    if (isLive()) loadLiveProblemDetail(nextId);
    return;
  }

  const regContest = e.target.closest("[data-register-contest]");
  if (regContest) {
    const cid = regContest.dataset.registerContest;
    if (isLive()) {
      API.registerContest(cid)
        .then(() => {
          state.activeContestId = cid;
          state.view = "contest-room";
          render();
          loadLiveContests({ silent: true });
          loadLiveContestRoom(cid);
        })
        .catch((err) => {
          state.live.contestsError = formatApiErr(err);
          state.live.contestRoomError = formatApiErr(err);
          render();
        });
      return;
    }
    const c = getContest(cid);
    if (c && !c.isRegistered) {
      c.isRegistered = true;
      c.registeredCount += 1;
    }
    state.activeContestId = c.id;
    state.view = "contest-room";
    render();
    return;
  }

  const openAssign = e.target.closest("[data-open-assignment]");
  if (openAssign) {
    state.classroomId = openAssign.dataset.openClass || state.classroomId;
    state.assignmentId = openAssign.dataset.openAssignment;
    state.classroomTab = "grading";
    state.view = "classroom";
    render();
    if (isLive()) loadLiveClassesAndAssignments();
    return;
  }

  const cFilter = e.target.closest("[data-contest-filter]");
  if (cFilter) {
    state.contestFilter = cFilter.dataset.contestFilter;
    render();
    return;
  }

  const cTab = e.target.closest("[data-ctab]");
  if (cTab) {
    state.contestTab = cTab.dataset.ctab;
    render();
    return;
  }

  const authTab = e.target.closest("[data-auth-tab]");
  if (authTab) {
    state.authTab = authTab.dataset.authTab;
    state.authError = "";
    state.authNotice = "";
    state.live.authRequestId = null;
    render();
    return;
  }

  const switchPersona = e.target.closest("[data-switch-persona]");
  if (switchPersona) {
    switchPersonaTo(switchPersona.dataset.switchPersona);
    return;
  }

  const setStateBtn = e.target.closest("[data-set-state]");
  if (setStateBtn) {
    setDataStateTo(setStateBtn.dataset.setState);
    return;
  }

  const ideTab = e.target.closest("[data-ide-tab]");
  if (ideTab) {
    state.ideLeftTab = ideTab.dataset.ideTab;
    render();
    return;
  }

  const classTab = e.target.closest("[data-class-tab]");
  if (classTab) {
    state.classroomTab = classTab.dataset.classTab;
    render();
    return;
  }

  const evBtn = e.target.closest("[data-evidence]");
  if (evBtn) {
    state.highlightedEvidenceId = evBtn.dataset.evidence;
    render();
    return;
  }

  const judgeBtn = e.target.closest("[data-select-judge]");
  if (judgeBtn) {
    const sid = judgeBtn.dataset.selectJudge;
    if (isLive()) {
      inspectLiveSubmission(sid);
    } else {
      state.latestJudgeId = sid;
      state.drawerCollapsed = false;
      render();
    }
    return;
  }

  const inspectLiveBtn = e.target.closest("[data-inspect-live-sub]");
  if (inspectLiveBtn && isLive()) {
    const subId = inspectLiveBtn.dataset.inspectLiveSub;
    const clsId = inspectLiveBtn.dataset.liveClass;
    const asgnId = inspectLiveBtn.dataset.liveAssignment;
    const rep = state.live.assignmentReport;
    const row = (rep?.learners || []).find((r) => r.on_time?.submission_id === subId || r.late?.submission_id === subId);
    const items = state.live.assignmentsByClass[clsId] || [];
    const activeItem = items.find((x) => x.id === asgnId) || items[0];
    API.getAssignmentSubmissionSource(clsId, asgnId, subId)
      .then((srcRes) => {
        const scoreBp = row?.on_time?.score_basis_points ?? row?.late?.score_basis_points ?? null;
        const isLate = !row?.on_time?.submission_id && Boolean(row?.late?.submission_id);
        state.inspectedCell = {
          studentName: row?.learner_id || "学生",
          handle: row?.learner_id || "learner",
          problemId: activeItem?.problemId || asgnId,
          problemTitle: activeItem?.title || asgnId,
          deadline: activeItem?.deadline || "—",
          cell: {
            submissionId: subId,
            verdict: API.mapBackendVerdict(row?.on_time?.result || row?.late?.result, scoreBp),
            cutoffScore: API.formatBasisPoints(scoreBp) ?? 0,
            upsolved: isLate,
            receivedAt: API.formatUnixTime(row?.on_time?.received_at || row?.late?.received_at, { includeSeconds: true }),
            language: formatLangLabel(srcRes?.language || "python3"),
            attemptsBeforeCutoff: row?.on_time_attempts ?? 1,
            ruleNote: isLate ? "截止后补交记录，服务端保留独立补交得分。" : "截止前按服务端接收时间计入正式核分。",
            source: srcRes?.source || "",
          },
        };
        render();
      })
      .catch((err) => {
        state.live.classroomError = formatApiErr(err);
        render();
      });
    return;
  }

  const inspectBtn = e.target.closest("[data-inspect-student]");
  if (inspectBtn) {
    const classroom = getClassroom();
    const assignment = getAssignment(classroom);
    const row = assignment.gradeRows.find((r) => r.studentId === inspectBtn.dataset.inspectStudent);
    const prob = assignment.problems.find((p) => p.id === inspectBtn.dataset.inspectProblem);
    if (row && prob && row.scores[prob.id] && !row.scores[prob.id].missing) {
      state.inspectedCell = {
        studentName: row.name,
        handle: row.handle,
        problemId: prob.id,
        problemTitle: prob.title,
        deadline: assignment.deadline,
        cell: row.scores[prob.id],
      };
      render();
    }
    return;
  }

  if (e.target.closest("#btn-submit-code")) {
    if (isLive()) runLiveSubmission();
    else runSimulatedJudge();
    return;
  }

  const actionEl = e.target.closest("[data-action]");
  if (actionEl) {
    const act = actionEl.dataset.action;
    if (act === "toggle-rail") {
      setSidebarCollapsed(!state.sidebarCollapsed, true);
    } else if (act === "toggle-persona-popover") {
      state.personaPopoverOpen = !state.personaPopoverOpen;
      syncShellChrome();
    } else if (act === "open-cmd") {
      openCommandPalette();
    } else if (act === "toggle-menu") {
      state.mobileMenuOpen = !state.mobileMenuOpen;
      syncShellChrome();
    } else if (act === "close-menu") {
      state.mobileMenuOpen = false;
      syncShellChrome();
    } else if (act === "toggle-theme") {
      const cur = document.documentElement.dataset.mode || "light";
      const next = cur === "dark" ? "light" : "dark";
      document.documentElement.dataset.mode = next;
      try {
        localStorage.setItem("codenexus-v2-mode", next);
      } catch {}
      syncShellChrome();
    } else if (act === "toggle-drawer") {
      state.drawerCollapsed = !state.drawerCollapsed;
      render();
    } else if (act === "toggle-ide-context") {
      state.ideContext = state.ideContext === "assignment" ? "public" : "assignment";
      render();
    } else if (act === "restore-full") {
      state.dataState = "full";
      render();
    } else if (act === "reset-filters") {
      state.search = "";
      state.difficulty = "all";
      state.tagFilter = "all";
      state.statusFilter = "all";
      render();
      if (isLive()) loadLiveProblems({ append: false });
    } else if (act === "reset-lb") {
      state.lbSearch = "";
      state.lbScope = "all";
      state.lbTier = "all";
      state.lbSort = "ac";
      render();
    } else if (act === "close-inspector") {
      state.inspectedCell = null;
      render();
    } else if (act === "run-sample") {
      runLiveSample();
    } else if (act === "load-more-problems") {
      loadLiveProblems({ append: true });
    } else if (act === "load-sub-source") {
      const sub = state.live.activeSubmission;
      if (sub && typeof sub.source === "string") {
        const eLang = sub.rawLanguage ? toEditorLang(sub.rawLanguage) : toEditorLang(state.language);
        state.language = eLang;
        state.codeDrafts[`${state.problemId}:${eLang}`] = sub.source;
        state.live.pendingSubmit = null;
        if (ideEditor) {
          ideEditor.setLanguage(eLang);
          ideEditor.setValue(sub.source);
          ideMountedKey = `${state.problemId}:${eLang}`;
        }
        render();
      }
    } else if (act === "live-logout") {
      handleLiveLogout();
    } else if (act === "save-ranking-pref" || act === "hide-ranking-pref") {
      if (!isLive() || !state.live.viewer || state.live.rankingPrefBusy) return;
      const inputEl = document.getElementById("lb-pref-input");
      const rawVal = inputEl ? inputEl.value : state.live.rankingPrefInput;
      const nextName = act === "hide-ranking-pref" ? null : String(rawVal || "").trim();
      if (act === "save-ranking-pref" && !nextName) {
        state.live.rankingPrefNotice = "请填写非空榜单昵称，或点击「隐藏我的排名」。";
        render();
        return;
      }
      state.live.rankingPrefBusy = true;
      state.live.rankingPrefNotice = "";
      render();
      API.setRankingPreferences(nextName)
        .then((res) => {
          state.live.rankingDisplayName = res?.display_name ?? null;
          state.live.rankingPrefInput = state.live.rankingDisplayName || state.live.viewer.id;
          state.live.rankingPrefNotice = state.live.rankingDisplayName
            ? `已更新公开榜昵称为「${state.live.rankingDisplayName}」。`
            : "已从公开排名隐藏当前账号。";
          return loadLiveRankings({ silent: true });
        })
        .catch((err) => {
          state.live.rankingPrefNotice = formatApiErr(err).message;
        })
        .finally(() => {
          state.live.rankingPrefBusy = false;
          render();
        });
    } else if (act === "unfreeze-contest") {
      const cid = actionEl.dataset.contestId || state.activeContestId;
      if (!isLive() || !cid) return;
      API.unfreezeContest(cid)
        .then(() => loadLiveContestRoom(cid))
        .catch((err) => {
          state.live.contestRoomError = formatApiErr(err);
          render();
        });
    } else if (act === "request-ai-analysis") {
      if (!isLive() || state.live.analysisBusy) return;
      const clsId = state.classroomId;
      const items = state.live.assignmentsByClass[clsId] || [];
      const activeItem = items.find((x) => x.id === state.assignmentId) || items[0];
      if (!clsId || !activeItem) return;
      const targetAid = activeItem.kind === "homework" ? activeItem.questions?.[0]?.assignment_id : activeItem.id;
      if (!targetAid) return;
      state.live.analysisBusy = true;
      render();
      const req = activeItem.kind === "homework"
        ? API.requestHomeworkAnalysis(clsId, targetAid)
        : API.requestAssignmentAnalysis(clsId, targetAid);
      req
        .then((ana) => {
          state.live.assignmentAnalysis = ana;
        })
        .catch((err) => {
          state.live.classroomError = formatApiErr(err);
        })
        .finally(() => {
          state.live.analysisBusy = false;
          render();
        });
    } else if (act === "add-hidden-case") {
      state.problemForm.hiddenCases.push({ input: "", expected: "" });
      render();
    }
  }
});

document.addEventListener("input", (e) => {
  const id = e.target.id;
  if (id === "cmd-input") {
    state.cmdQuery = e.target.value;
    state.cmdActiveIndex = 0;
    renderCommandList();
    return;
  }
  if (id === "problem-search") {
    state.search = e.target.value;
    if (isLive()) {
      clearTimeout(liveSearchTimer);
      liveSearchTimer = setTimeout(() => {
        const hadFocus = document.activeElement?.id === "problem-search";
        loadLiveProblems({ append: false }).then(() => {
          if (hadFocus) {
            const input = document.getElementById("problem-search");
            if (input) {
              input.focus();
              input.setSelectionRange(state.search.length, state.search.length);
            }
          }
        });
      }, 220);
      return;
    }
    render();
    const input = document.getElementById("problem-search");
    if (input) {
      input.focus();
      input.setSelectionRange(state.search.length, state.search.length);
    }
  } else if (id === "lb-search") {
    state.lbSearch = e.target.value;
    render();
    const input = document.getElementById("lb-search");
    if (input) {
      input.focus();
      input.setSelectionRange(state.lbSearch.length, state.lbSearch.length);
    }
  } else if (id === "lb-pref-input") {
    state.live.rankingPrefInput = e.target.value;
  } else if (e.target.dataset.hcIn !== undefined) {
    const idx = Number(e.target.dataset.hcIn);
    if (state.problemForm.hiddenCases[idx]) {
      state.problemForm.hiddenCases[idx].input = e.target.value;
    }
  } else if (e.target.dataset.hcOut !== undefined) {
    const idx = Number(e.target.dataset.hcOut);
    if (state.problemForm.hiddenCases[idx]) {
      state.problemForm.hiddenCases[idx].expected = e.target.value;
    }
  } else if (id === "cc-title") state.contestForm.title = e.target.value;
  else if (id === "cc-start") state.contestForm.startTime = e.target.value;
  else if (id === "cc-freeze") state.contestForm.freezeTime = e.target.value;
  else if (id === "cc-end") state.contestForm.endTime = e.target.value;
  else if (id === "cc-penalty") state.contestForm.penaltyMinutes = Number(e.target.value) || 0;
  else if (id === "ca-title") state.assignmentForm.title = e.target.value;
  else if (id === "ca-deadline") state.assignmentForm.deadline = e.target.value;
  else if (id === "cp-id") state.problemForm.id = e.target.value;
  else if (id === "cp-title") state.problemForm.title = e.target.value;
  else if (id === "cp-tags") state.problemForm.tags = e.target.value;
  else if (id === "cp-time") state.problemForm.timeLimitMs = Number(e.target.value) || 1000;
  else if (id === "cp-mem") state.problemForm.memoryLimitMb = Number(e.target.value) || 256;
  else if (id === "cp-statement") state.problemForm.statement = e.target.value;
  else if (id === "cp-in") state.problemForm.sampleIn = e.target.value;
  else if (id === "cp-out") state.problemForm.sampleOut = e.target.value;
  else if (id === "auth-handle") state.authHandle = e.target.value;
  else if (id === "auth-pass") state.authPassword = e.target.value;
  else if (id === "auth-invite") state.authInviteCode = e.target.value;
});

document.addEventListener("change", (e) => {
  const id = e.target.id;
  if (id === "persona-select") {
    state.persona = e.target.value;
    if (!getPersona().hasClassroom && ["classroom", "create-assignment", "create-contest", "create-problem"].includes(state.view)) {
      state.view = "problems";
    }
    state.inspectedCell = null;
    render();
    return;
  }
  if (id === "state-select") { state.dataState = e.target.value; render(); return; }
  if (id === "filter-diff") {
    state.difficulty = e.target.value;
    render();
    if (isLive()) loadLiveProblems({ append: false });
    return;
  }
  if (id === "filter-tag") {
    state.tagFilter = e.target.value;
    render();
    if (isLive()) loadLiveProblems({ append: false });
    return;
  }
  if (id === "filter-status") {
    state.statusFilter = e.target.value;
    render();
    if (isLive()) loadLiveProblems({ append: false });
    return;
  }
  if (id === "lb-scope") { state.lbScope = e.target.value; render(); return; }
  if (id === "lb-tier") { state.lbTier = e.target.value; render(); return; }
  if (id === "lb-sort") { state.lbSort = e.target.value; render(); return; }
  if (id === "sb-mode-select") { state.scoreboardMode = e.target.value; render(); return; }
  if (id === "ide-lang") {
    state.language = toEditorLang(e.target.value);
    state.live.pendingSubmit = null;
    render();
    return;
  }
  if (id === "ide-sample-select") {
    state.live.selectedSampleId = e.target.value;
    return;
  }
  if (id === "ide-sim") { state.simOutcome = e.target.value; render(); return; }
  if (id === "scope-class") {
    state.classroomId = e.target.value;
    state.highlightedEvidenceId = null;
    state.inspectedCell = null;
    if (isLive()) {
      render();
      loadLiveClassItems(state.classroomId).then(() => render());
      return;
    }
    state.assignmentId = getClassroom().assignments[0].id;
    render();
    return;
  }
  if (id === "scope-assignment") {
    state.assignmentId = e.target.value;
    state.highlightedEvidenceId = null;
    if (isLive()) {
      render();
      loadLiveSelectedAssignmentData(state.classroomId, state.assignmentId).then(() => render());
      return;
    }
    render();
    return;
  }
  if (id === "cc-vis") { state.contestForm.visibility = e.target.value; return; }
  if (id === "cc-upsolve") { state.contestForm.allowUpsolving = e.target.checked; return; }
  if (id === "ca-class") { state.assignmentForm.classroomId = e.target.value; return; }
  if (id === "ca-publish") { state.assignmentForm.publishMode = e.target.value; return; }
  if (id === "ca-upsolve") { state.assignmentForm.allowUpsolving = e.target.checked; return; }
  if (id === "cp-vis") { state.problemForm.visibility = e.target.value; return; }
  if (id === "cp-diff") { state.problemForm.difficulty = e.target.value; return; }

  if (e.target.dataset.pickContestProblem) {
    const pid = e.target.dataset.pickContestProblem;
    const list = state.contestForm.selectedProblemIds;
    if (e.target.checked && !list.includes(pid)) list.push(pid);
    if (!e.target.checked) state.contestForm.selectedProblemIds = list.filter((x) => x !== pid);
    state.contestForm.error = "";
    render();
    return;
  }

  if (e.target.dataset.pickAssignmentProblem) {
    const pid = e.target.dataset.pickAssignmentProblem;
    const list = state.assignmentForm.selectedProblemIds;
    if (e.target.checked && !list.includes(pid)) list.push(pid);
    if (!e.target.checked) state.assignmentForm.selectedProblemIds = list.filter((x) => x !== pid);
    state.assignmentForm.error = "";
    render();
  }
});

document.addEventListener("submit", async (e) => {
  if (e.target.id === "form-create-contest") {
    e.preventDefault();
    const f = state.contestForm;
    if (!f.title.trim()) {
      f.error = "请填写比赛名称。";
      render();
      return;
    }
    if (f.selectedProblemIds.length === 0) {
      f.error = "请至少选择 1 道题目加入比赛。";
      render();
      return;
    }
    if (isLive()) {
      const startsAt = parseLocalDateTimeToUnix(f.startTime);
      const endsAt = parseLocalDateTimeToUnix(f.endTime);
      const freezeAt = f.freezeTime.trim() ? parseLocalDateTimeToUnix(f.freezeTime) : null;
      if (startsAt === null || endsAt === null || endsAt <= startsAt || (freezeAt !== null && (freezeAt < startsAt || freezeAt > endsAt))) {
        f.error = "时间格式或顺序无效：请使用 YYYY-MM-DD HH:MM，并满足 开始时间 ≤ 封榜时间 ≤ 结束时间。";
        render();
        return;
      }
      const slug = `c-${Date.now().toString(36)}`;
      const problems = f.selectedProblemIds.map((pid) => {
        const p = getProblem(pid);
        return { problem_id: pid, revision: p?.version || "v1" };
      });
      try {
        f.error = "";
        const created = await API.createContest({
          contest_id: slug,
          title: f.title.trim(),
          starts_at: startsAt,
          ends_at: endsAt,
          freeze_at: freezeAt,
          format: "ACM",
          registration_opens_at: 0,
          registration_closes_at: endsAt,
          spectator_scoreboard: true,
          problems,
          eligibility: { kind: "open" },
        });
        f.createdId = created?.contest_id || slug;
        await loadLiveContests({ silent: true });
      } catch (err) {
        f.error = formatApiErr(err).message;
      }
      render();
      return;
    }

    if (f.endTime <= f.startTime || f.freezeTime < f.startTime || f.freezeTime > f.endTime) {
      f.error = "时间顺序无效：需满足 开始时间 ≤ 封榜时间 ≤ 结束时间。";
      render();
      return;
    }
    const newId = `C-2026-0${state.contests.length + 1}`;
    state.contests.unshift({
      id: newId,
      title: f.title.trim(),
      format: "ACM",
      visibility: f.visibility,
      status: "upcoming",
      statusLabel: "报名中",
      startTime: `${f.startTime}:00`,
      freezeTime: `${f.freezeTime}:00`,
      endTime: `${f.endTime}:00`,
      penaltyMinutes: f.penaltyMinutes,
      allowUpsolving: f.allowUpsolving,
      registeredCount: 1,
      isRegistered: true,
      ruleSummary: `同分按总罚时升序排列；错误提交罚时 ${f.penaltyMinutes} 分钟；封榜时间 ${f.freezeTime}。`,
      problems: f.selectedProblemIds.map((pid, idx) => {
        const p = getProblem(pid);
        return {
          letter: String.fromCharCode(65 + idx),
          problemId: p.id,
          version: p.version,
          title: p.title,
          solved: 0,
          attempts: 0,
          frozenPending: 0,
        };
      }),
      scoreboard: [],
      mySubmissions: [],
    });
    f.error = "";
    f.createdId = newId;
    render();
    return;
  }

  if (e.target.id === "form-create-assignment") {
    e.preventDefault();
    const f = state.assignmentForm;
    if (!f.title.trim()) {
      f.error = "请填写作业标题。";
      render();
      return;
    }
    if (f.selectedProblemIds.length === 0) {
      f.error = "请至少选择 1 道题目布置作业。";
      render();
      return;
    }
    if (isLive()) {
      if (!f.classroomId) {
        f.error = "当前教师账号暂无任课班级，无法发布作业。";
        render();
        return;
      }
      const deadlineUnix = parseLocalDateTimeToUnix(f.deadline);
      if (deadlineUnix === null) {
        f.error = "截止时间格式无效，请使用 YYYY-MM-DD HH:MM。";
        render();
        return;
      }
      const slug = `asgn-${Date.now().toString(36)}`;
      const chosen = f.selectedProblemIds.map((pid) => {
        const p = getProblem(pid);
        return { problem_id: pid, revision: p?.version || "v1" };
      });
      try {
        f.error = "";
        if (chosen.length === 1 && f.publishMode === "published") {
          await API.createClassAssignment(f.classroomId, {
            assignment_id: slug,
            problem_id: chosen[0].problem_id,
            revision: chosen[0].revision,
            deadline: deadlineUnix,
          });
          f.createdId = slug;
        } else {
          await API.createHomework(f.classroomId, slug, {
            title: f.title.trim(),
            deadline: deadlineUnix,
            allow_late: Boolean(f.allowUpsolving),
            problems: chosen,
          });
          if (f.publishMode === "published") {
            await API.publishHomework(f.classroomId, slug);
          }
          f.createdId = `hw:${slug}`;
        }
        await loadLiveClassItems(f.classroomId);
      } catch (err) {
        f.error = formatApiErr(err).message;
      }
      render();
      return;
    }

    const cls = getClassroom(f.classroomId);
    const newId = `wk-0${cls.assignments.length + 7}`;
    const chosen = f.selectedProblemIds.map((pid) => getProblem(pid));
    const tagMap = new Map();
    for (const p of chosen) {
      for (const t of new Set(p.tags)) tagMap.set(t, (tagMap.get(t) || 0) + 1);
    }
    cls.assignments.unshift({
      id: newId,
      title: f.title.trim(),
      deadline: `${f.deadline}:00`,
      status: f.publishMode === "draft" ? "草稿（未发布）" : "进行中（允许截止后补交）",
      problems: chosen.map((p) => ({ id: p.id, title: p.title, version: p.version, tags: [...p.tags] })),
      gradeRows: cls.roster.map((stu) => ({
        studentId: stu.id,
        name: stu.name,
        handle: stu.handle,
        publicSolved: stu.publicSolved,
        cutoffTotal: 0,
        upsolveCount: 0,
        summaryState: "未交",
        scores: Object.fromEntries(
          chosen.map((p) => [p.id, { cutoffScore: null, upsolved: false, missing: true, verdict: "NONE", submissionId: null, receivedAt: null }])
        ),
      })),
      tagEvidence: Array.from(tagMap.entries()).map(([tag, count], i) => ({
        evidenceId: `tag-${i + 1}`,
        tag,
        problemCount: count,
        attemptCount: 0,
        learnerCount: 0,
        learnerProblemCount: 0,
        passedLearnerProblemCount: 0,
      })),
      aiInsights: [
        {
          evidenceId: "tag-1",
          title: "新作业尚无学生提交",
          detail: "作业已初始化全体名册学生为未交状态，待首批判定产生后自动更新标签通过统计与教学建议。",
        },
      ],
    });
    f.error = "";
    f.createdId = newId;
    render();
    return;
  }

  if (e.target.id === "form-create-problem") {
    e.preventDefault();
    const f = state.problemForm;
    if (!f.title.trim()) {
      f.error = "请填写题目标题。";
      render();
      return;
    }
    const tags = f.tags
      .split(/[,，、]/)
      .map((s) => s.trim())
      .filter(Boolean);

    if (isLive()) {
      const pid = f.id.trim() || `prob-${Date.now().toString(36)}`;
      const hiddenCases = (f.hiddenCases || [])
        .filter((c) => c.input !== "" || c.expected !== "")
        .map((c) => ({ input: String(c.input), expected: String(c.expected) }));
      const finalHidden = hiddenCases.length > 0
        ? hiddenCases
        : [{ input: String(f.sampleIn || ""), expected: String(f.sampleOut || "") }];
      const draft = {
        title: f.title.trim(),
        statement: f.statement.trim() || "请按样例输入输出格式编写程序。",
        difficulty: f.difficulty || "basic",
        tags: tags.length ? tags : ["模拟"],
        samples: [{ id: "s1", input: String(f.sampleIn || ""), expected: String(f.sampleOut || "") }],
        hidden_cases: finalHidden,
        limits: {
          time_ms: Math.min(10000, Math.max(50, Number(f.timeLimitMs) || 1000)),
          memory_mib: Math.min(512, Math.max(16, Number(f.memoryLimitMb) || 256)),
        },
        subtasks: [{ case_count: finalHidden.length, score_basis_points: 10000 }],
      };
      try {
        f.error = "";
        await API.saveTeacherProblemDraft(pid, "v1", draft);
        if (f.visibility !== "draft") {
          const vis = f.visibility === "public" ? "public_now" : "scoped";
          await API.publishTeacherProblemDraft(pid, "v1", { visibility: vis });
        }
        f.createdId = pid;
        await Promise.all([loadLiveTeacherProblems(), loadLiveProblems({ append: false, silent: true })]);
      } catch (err) {
        f.error = formatApiErr(err).message;
      }
      render();
      return;
    }

    const newId = f.id.trim() || `P${1120 + state.problems.length}`;
    state.problems.unshift({
      id: newId,
      version: "v1.0",
      title: f.title.trim(),
      difficulty: f.difficulty,
      tags: tags.length ? tags : ["模拟"],
      status: "NONE",
      timeLimitMs: f.timeLimitMs,
      memoryLimitMb: f.memoryLimitMb,
      acceptedCount: 0,
      attemptCount: 0,
      statement: [f.statement.trim() || "请按样例输入输出格式编写程序。"],
      sampleIn: f.sampleIn,
      sampleOut: f.sampleOut,
      starterPython: "# 在此编写你的 Python 3 解法\nimport sys\n",
      starterCpp: "#include <iostream>\nusing namespace std;\nint main() { return 0; }\n",
    });
    f.error = "";
    f.createdId = newId;
    f.id = `P${1121 + state.problems.length}`;
    f.title = "";
    render();
    return;
  }

  if (e.target.id === "form-auth") {
    e.preventDefault();
    const handle = state.authHandle.trim();
    const pass = state.authPassword;
    if (isLive()) {
      if (!handle || !pass) {
        state.authError = "请填写账号 ID 与登录密码。";
        state.live.authRequestId = null;
        render();
        return;
      }
      if (state.live.authBusy) return;
      state.live.authBusy = true;
      state.authError = "";
      state.authNotice = "";
      state.live.authRequestId = null;
      render();
      try {
        if (state.authTab === "register") {
          await API.registerStudent(handle, pass);
          await API.loginSession(handle, pass);
          // Opt into public practice leaderboard with handle so solved progress is visible immediately
          await API.setRankingPreferences(handle).catch(() => {});
        } else {
          await API.loginSession(handle, pass);
        }
        const bs = await API.getBootstrap();
        applyBootstrap(bs);
        clearLiveUserCaches();
        await hydrateLiveInitialData();
        state.authPassword = "";
        state.authError = "";
        state.live.authRequestId = null;
        state.view = "home";
      } catch (err) {
        const info = formatApiErr(err);
        state.authError = info.message;
        state.live.authRequestId = info.requestId;
      } finally {
        state.live.authBusy = false;
        render();
        if (state.view !== "auth") loadLiveDataForCurrentView();
      }
      return;
    }

    if (!handle || pass.trim().length < 6) {
      state.authError = "请填写用户名，并输入至少 6 位密码。";
      render();
      return;
    }
    state.authError = "";
    state.persona = state.authTab === "register" && state.authInviteCode.trim() ? "student" : "solo";
    state.authNotice = "已切换至对应本地角色（当前为前端原型）。";
    state.view = "problems";
    render();
  }
});

document.addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "k") {
    e.preventDefault();
    const dialog = document.getElementById("cmd-dialog");
    if (dialog && dialog.open) closeCommandPalette();
    else openCommandPalette();
    return;
  }
  if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "b") {
    e.preventDefault();
    setSidebarCollapsed(!state.sidebarCollapsed, true);
    return;
  }

  const dialog = document.getElementById("cmd-dialog");
  if (dialog && dialog.open) {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (cmdFlatItems.length > 0) {
        state.cmdActiveIndex = (state.cmdActiveIndex + 1) % cmdFlatItems.length;
        renderCommandList();
      }
      return;
    }
    if (e.key === "ArrowUp") {
      e.preventDefault();
      if (cmdFlatItems.length > 0) {
        state.cmdActiveIndex = (state.cmdActiveIndex - 1 + cmdFlatItems.length) % cmdFlatItems.length;
        renderCommandList();
      }
      return;
    }
    if (e.key === "Enter") {
      e.preventDefault();
      executeCommandItem(state.cmdActiveIndex);
      return;
    }
    return;
  }

  if (e.key === "Escape") {
    if (state.personaPopoverOpen) {
      state.personaPopoverOpen = false;
      syncShellChrome();
    } else if (state.inspectedCell) {
      state.inspectedCell = null;
      render();
    } else if (state.mobileMenuOpen) {
      state.mobileMenuOpen = false;
      syncShellChrome();
    }
  }
});

window.addEventListener("hashchange", () => {
  readUrlState();
  maybeAutoCollapseForIde();
  render();
  if (isLive()) loadLiveDataForCurrentView();
});

// Boot
async function boot() {
  loadSidebarPreference();
  readUrlState();
  maybeAutoCollapseForIde();

  try {
    const probe = await API.probeBackend();
    if (probe.online) {
      state.backendMode = "live";
      state.dataState = "full";
      applyBootstrap(probe.bootstrap);
      await hydrateLiveInitialData();
      if (state.live.problems.length > 0 && !state.live.problems.some((p) => p.id === state.problemId)) {
        state.problemId = state.live.problems[0].id;
      }
      render();
      await loadLiveDataForCurrentView();
      return;
    }
  } catch (err) {
    state.backendMode = "live";
    state.dataState = "full";
    state.live.globalError = formatApiErr(err);
    render();
    return;
  }

  state.backendMode = "demo";
  render();
}

boot();
