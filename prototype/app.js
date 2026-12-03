import {
  DIFFICULTIES,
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

// ─── SVG Icon Helpers (single 16px stroke icon set, always aria-hidden) ───
const ICONS = {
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
  sidebarCollapse: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><rect x="2" y="2.5" width="12" height="11" rx="1.5"/><path d="M6 2.5v11"/><path d="M11 6 9 8l2 2"/></svg>`,
  sidebarExpand: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><rect x="2" y="2.5" width="12" height="11" rx="1.5"/><path d="M6 2.5v11"/><path d="M9.5 6 11.5 8l-2 2"/></svg>`,
};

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

const VALID_VIEWS = [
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
  view: "problems",
  persona: "teacher",
  dataState: "full",
  sidebarCollapsed: false,
  sidebarPreferenceSet: false,
  ideAutoCollapsedOnce: false,
  mobileMenuOpen: false,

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

  // Leaderboard filters
  lbSearch: "",
  lbScope: "all", // all | solo | school
  lbTier: "all",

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
  params.set("persona", state.persona);
  if (state.dataState !== "full") params.set("state", state.dataState);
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

function escapeHtml(str) {
  return String(str)
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function getPersona() {
  return PERSONAS[state.persona] || PERSONAS.teacher;
}

function getProblem(id) {
  return state.problems.find((p) => p.id === id) || state.problems[0];
}

function getContest(id) {
  return state.contests.find((c) => c.id === id) || state.contests[0];
}

function getClassroom(id = state.classroomId) {
  return state.classrooms.find((c) => c.id === id) || state.classrooms[0];
}

function getAssignment(classroom) {
  return classroom.assignments.find((a) => a.id === state.assignmentId) || classroom.assignments[0];
}

function getCodeFor(problem, lang) {
  const key = `${problem.id}:${lang}`;
  if (state.codeDrafts[key] !== undefined) return state.codeDrafts[key];
  return lang === "python" ? problem.starterPython : problem.starterCpp;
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

// ─── View 1: Public Problem Bank ──────────────────────────────────────────
function renderProblemsView() {
  const persona = getPersona();
  const statePanel = renderDataStatePanel("公开题库");

  const allTags = Array.from(new Set(state.problems.flatMap((p) => p.tags)));
  const filtered = state.problems.filter((p) => {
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
  for (const p of state.problems) {
    if (diffCounts[p.difficulty] !== undefined) diffCounts[p.difficulty] += 1;
  }

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>公开题库</h1>
        <p class="page-head__sub">仅展示已公开发布的编程题目，班级私题与未公开赛题不会在此出现。难度档位与通过状态分别以独立文字标识。</p>
      </div>
      <div class="page-head__actions">
        ${persona.isTeacher ? `<button class="btn" type="button" data-nav="create-problem">新建题目</button>` : ""}
        <button class="btn btn--primary" type="button" data-open-problem="P1014" data-context="public">继续练习 P1014</button>
      </div>
    </header>

    <div class="diff-strip" role="group" aria-label="按难度档位快速筛选">
      <button
        class="diff-chip"
        type="button"
        data-diff-chip="all"
        aria-pressed="${state.difficulty === "all"}"
      >
        <span class="diff-chip__bar" aria-hidden="true"></span>
        <span class="diff-chip__label">全部</span>
        <span class="diff-chip__count">${state.problems.length}</span>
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
      <input id="problem-search" class="field-input toolbar__search" type="search" value="${escapeHtml(state.search)}" placeholder="搜索题号（如 P1014）、标题或算法标签">

      <div class="toolbar__group">
        <label class="visually-hidden" for="filter-diff">按难度筛选</label>
        <select id="filter-diff" class="field-select">
          <option value="all">全部难度（8 档）</option>
          ${Object.values(DIFFICULTIES)
            .map((d) => `<option value="${d.key}" ${state.difficulty === d.key ? "selected" : ""}>${d.label}</option>`)
            .join("")}
        </select>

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

      <span class="toolbar__meta">匹配 ${statePanel ? 0 : filtered.length} / ${state.problems.length} 题</span>
    </div>

    ${
      statePanel ||
      (filtered.length === 0
        ? `
      <section class="state-panel" role="status">
        <h2>没有符合筛选条件的公开题目</h2>
        <p>请调整关键词、难度档位或状态筛选条件后重新查看。</p>
        <button class="btn" type="button" data-action="reset-filters">清空全部筛选</button>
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
              <th class="hide-sm">算法标签</th>
              ${persona.canSubmit ? "<th>练习状态</th>" : ""}
              <th class="num hide-sm">通过 / 提交</th>
              <th class="num">操作</th>
            </tr>
          </thead>
          <tbody>
            ${filtered
              .map(
                (p) => `
              <tr>
                <td class="cell-code">${escapeHtml(p.id)}</td>
                <td>
                  <a class="problem-link" href="#view=ide&problem=${p.id}" data-open-problem="${p.id}" data-context="public">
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
                <td class="num hide-sm">${p.acceptedCount} / ${p.attemptCount}</td>
                <td class="num">
                  <button class="btn btn--quiet" type="button" data-open-problem="${p.id}" data-context="public">进入做题</button>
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

// ─── View 2: Split Problem Solving IDE & Live Judge Drawer ────────────────
function getIdeViewModel() {
  const persona = getPersona();
  const problem = getProblem(state.problemId);
  const problemSubs = state.submissions.filter((s) => s.problemId === problem.id);
  const activeJudge = state.submissions.find((s) => s.id === state.latestJudgeId) || problemSubs[0] || state.submissions[0];
  const isAssignment = state.ideContext === "assignment" && persona.hasClassroom;
  const isContest = state.ideContext === "contest";
  const activeContest = getContest(state.activeContestId);
  return { persona, problem, problemSubs, activeJudge, isAssignment, isContest, activeContest };
}

function renderIdeContextBannerHtml({ persona, activeContest, isAssignment, isContest }) {
  let ctxTitle = "提交上下文：公开练习";
  let ctxDesc = "通过判定将按不同公开题去重计入个人等级与学习者排行榜";
  if (isAssignment) {
    ctxTitle = "提交上下文：2027 学年 高二 A1 班 第 6 周作业";
    ctxDesc = "截止时间 2026-12-02 22:00:00（当前提交将标记为补交，独立于公开成长计数）";
  } else if (isContest) {
    ctxTitle = `提交上下文：${activeContest.format} 比赛 ${activeContest.id}（题号 ${state.ideContestLetter}）`;
    ctxDesc =
      activeContest.status === "ended"
        ? "比赛已结束：本次提交记为赛后补题，不改变正式榜名次与罚时"
        : "封榜阶段按服务端接收时间冻结公开榜，仅作者本人与组织者可见即时判定";
  }

  return `
    <div class="context-banner ${isAssignment || isContest ? "context-banner--assignment" : ""}">
      <div class="context-banner__meta">
        <span class="context-banner__strong">${escapeHtml(ctxTitle)}</span>
        <span>${escapeHtml(ctxDesc)}</span>
      </div>
      <div class="context-banner__meta">
        ${
          isContest
            ? `<button class="btn btn--quiet" type="button" data-open-contest="${escapeHtml(activeContest.id)}">返回比赛界面</button>`
            : persona.hasClassroom
            ? `<button class="btn btn--quiet" type="button" data-action="toggle-ide-context">${isAssignment ? "切回公开练习上下文" : "模拟班级作业上下文"}</button>`
            : ""
        }
        <button class="btn btn--quiet" type="button" data-nav="problems">返回题库列表</button>
      </div>
    </div>
  `;
}

function renderIdeLeftPaneInner({ persona, problem, problemSubs, activeJudge, isContest }) {
  return `
    <div class="ide-left__tabs">
      <div class="tablist" role="tablist" aria-label="做题区左侧视图">
        <button class="tab" type="button" role="tab" aria-selected="${state.ideLeftTab === "statement"}" data-ide-tab="statement">题面说明</button>
        <button class="tab" type="button" role="tab" aria-selected="${state.ideLeftTab === "submissions"}" data-ide-tab="submissions">提交记录 <span class="tab__count">${problemSubs.length}</span></button>
      </div>
      <span>锁定版本 <span class="cell-code">${escapeHtml(problem.version)}</span></span>
    </div>

    <div class="ide-left__body">
      ${
        state.ideLeftTab === "statement"
          ? `
        <div class="statement-head">
          <h1>${isContest ? `${escapeHtml(state.ideContestLetter)}. ` : `${escapeHtml(problem.id)} `}${escapeHtml(problem.title)}</h1>
          <div class="statement-meta">
            ${renderDifficultyBadge(problem.difficulty)}
            ${persona.canSubmit ? renderVerdictBadge(problem.status) : ""}
            <span>时间限制 <span class="cell-code">${problem.timeLimitMs}&nbsp;ms</span></span>
            <span>内存限制 <span class="cell-code">${problem.memoryLimitMb}&nbsp;MB</span></span>
          </div>
        </div>

        <div class="tag-list">
          ${problem.tags.map((t) => `<span class="tag-chip">${escapeHtml(t)}</span>`).join("")}
        </div>

        <div class="statement-section">
          <h2>题目描述</h2>
          ${problem.statement.map((p) => `<p>${escapeHtml(p)}</p>`).join("")}
        </div>

        <div class="statement-section">
          <h2>公开样例</h2>
          <div class="sample-grid">
            <div class="sample-box">
              <div class="sample-box__head"><span>标准输入</span></div>
              <pre>${escapeHtml(problem.sampleIn)}</pre>
            </div>
            <div class="sample-box">
              <div class="sample-box__head"><span>标准输出</span></div>
              <pre>${escapeHtml(problem.sampleOut)}</pre>
            </div>
          </div>
          <p class="insight-note">隐藏测试数据与标准答案仅在独立判题沙箱中访问，接口响应中不返回任何隐藏用例。</p>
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
                <th class="num">耗时</th>
                <th class="num">接收时间</th>
              </tr>
            </thead>
            <tbody>
              ${
                problemSubs.length === 0
                  ? `<tr><td colspan="5">当前题目暂无个人提交记录。</td></tr>`
                  : problemSubs
                      .map(
                        (s) => `
                <tr class="${s.id === activeJudge?.id ? "is-highlighted" : ""}">
                  <td class="cell-code">
                    <button class="score-btn" type="button" data-select-judge="${s.id}">${escapeHtml(s.id)}</button>
                  </td>
                  <td>${renderVerdictBadge(s.verdict)}</td>
                  <td>${escapeHtml(s.context)}</td>
                  <td class="num cell-code">${s.timeMs !== null ? `${s.timeMs}&nbsp;ms` : "—"}</td>
                  <td class="num cell-code">${escapeHtml(s.receivedAt.slice(5))}</td>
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

function renderIdeEditorBarInner({ persona }) {
  return `
    <div class="editor-bar__left">
      <label class="visually-hidden" for="ide-lang">选择编程语言</label>
      <select id="ide-lang" class="editor-select">
        <option value="python" ${state.language === "python" ? "selected" : ""}>Python 3.12</option>
        <option value="cpp" ${state.language === "cpp" ? "selected" : ""}>C++20 (g++ -O2)</option>
      </select>

      <label class="visually-hidden" for="ide-sim">原型判题结果模拟</label>
      <select id="ide-sim" class="editor-select" title="本地原型演练结果">
        <option value="AC" ${state.simOutcome === "AC" ? "selected" : ""}>演练结果：通过 (AC)</option>
        <option value="WA" ${state.simOutcome === "WA" ? "selected" : ""}>演练结果：答案错误 (WA)</option>
        <option value="TLE" ${state.simOutcome === "TLE" ? "selected" : ""}>演练结果：运行超时 (TLE)</option>
        <option value="CE" ${state.simOutcome === "CE" ? "selected" : ""}>演练结果：编译错误 (CE)</option>
        <option value="SYS" ${state.simOutcome === "SYS" ? "selected" : ""}>演练结果：系统故障 (LeaseExpired)</option>
      </select>
    </div>

    <div class="editor-bar__right">
      ${
        !persona.canSubmit
          ? `<button class="btn btn--primary" type="button" data-nav="auth">登录账号后提交</button>`
          : `
        <button
          class="btn btn--primary"
          type="button"
          id="btn-submit-code"
          ${state.isJudging ? 'aria-busy="true" disabled' : ""}
        >
          ${state.isJudging ? "正在沙箱判题…" : "提交判题（原型演练）"}
        </button>
      `
      }
    </div>
  `;
}

function renderIdeJudgeDrawerInner({ activeJudge }) {
  return `
    <div class="judge-drawer__bar">
      <div class="judge-drawer__title">
        <span>判题详情</span>
        ${activeJudge ? `<span class="cell-code">${escapeHtml(activeJudge.id)}</span>` : ""}
        ${activeJudge ? renderVerdictBadge(activeJudge.verdict) : ""}
        <span class="user-level__tier hide-sm">本地演练（未连接远端判题集群）</span>
      </div>
      <button class="btn btn--quiet" type="button" data-action="toggle-drawer" aria-expanded="${!state.drawerCollapsed}">
        ${ICONS.chevron}
        <span>${state.drawerCollapsed ? "展开详情" : "收起面板"}</span>
      </button>
    </div>

    <div class="judge-drawer__body">
      ${
        state.isJudging
          ? `
        <div class="skeleton-stack" role="status" aria-live="polite">
          <p class="page-head__sub">状态：排队中 → Worker 领取租约 → 独立 Linux 沙箱运行隐藏测试点…</p>
          <div class="skeleton-row"></div>
        </div>
      `
          : activeJudge
          ? `
        ${
          activeJudge.verdict === "SYS"
            ? `
          <div class="sys-alert" role="status">
            <div class="sys-alert__head">系统执行异常，不计为学生答错</div>
            <div>${escapeHtml(activeJudge.note)} 运营人员可凭提交编号 ${escapeHtml(activeJudge.id)} 追踪租约并触发受限重判。</div>
          </div>
        `
            : `<p class="page-head__sub">${escapeHtml(activeJudge.note)}</p>`
        }
        <dl class="kv-list" style="margin-top: var(--space-sm);">
          <div><dt>题目版本</dt><dd class="cell-code">${escapeHtml(activeJudge.version)}</dd></div>
          <div><dt>语言与上下文</dt><dd>${escapeHtml(activeJudge.language)} / ${escapeHtml(activeJudge.context)}</dd></div>
          <div><dt>服务端接收时间</dt><dd class="cell-code">${escapeHtml(activeJudge.receivedAt)}</dd></div>
          <div><dt>峰值资源</dt><dd class="cell-code">${activeJudge.timeMs !== null ? `${activeJudge.timeMs}&nbsp;ms / ${Math.round(activeJudge.memoryKb / 1024)}&nbsp;MB` : "—"}</dd></div>
        </dl>
        ${
          activeJudge.testcases.length > 0
            ? `
          <div class="testcase-grid">
            ${activeJudge.testcases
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
      `
          : `<p class="page-head__sub">点击上方按钮运行一次本地判题演练，查看各测试点或系统故障诊断形态。</p>`
      }
    </div>
  `;
}

function renderIdeView() {
  const statePanel = renderDataStatePanel("做题工作区");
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
  const code = getCodeFor(problem, state.language);
  const nextKey = `${problem.id}:${state.language}`;

  if (!ideEditor) {
    ideEditor = mountCodeEditor(mountEl, {
      language: state.language,
      value: code,
      onChange: (nextCode) => {
        const curProb = getProblem(state.problemId);
        state.codeDrafts[`${curProb.id}:${state.language}`] = nextCode;
      },
      onSubmit: () => {
        runSimulatedJudge();
      },
      onReset: () => {
        const curProb = getProblem(state.problemId);
        delete state.codeDrafts[`${curProb.id}:${state.language}`];
        return state.language === "python" ? curProb.starterPython : curProb.starterCpp;
      },
    });
    ideMountedKey = nextKey;
    return;
  }

  if (ideMountedKey !== nextKey) {
    ideEditor.setLanguage(state.language);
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
function renderLeaderboardView() {
  const persona = getPersona();
  const statePanel = renderDataStatePanel("公开练习排行榜");

  // Strictly learners only; teachers and staff are never ranked
  const learners = LEADERBOARD_ENTRIES.filter((entry) => entry.role !== "teacher").sort(
    (a, b) => b.publicSolved - a.publicSolved || a.attempts - b.attempts
  );

  const filtered = learners
    .map((entry, idx) => ({ ...entry, rank: idx + 1, level: resolveUserLevel(entry.publicSolved) }))
    .filter((entry) => {
      const q = state.lbSearch.trim().toLowerCase();
      if (q && !entry.name.toLowerCase().includes(q) && !entry.handle.toLowerCase().includes(q) && !entry.group.toLowerCase().includes(q)) {
        return false;
      }
      if (state.lbScope === "solo" && entry.role !== "solo") return false;
      if (state.lbScope === "school" && entry.role !== "student") return false;
      if (state.lbTier !== "all" && String(entry.level.tier) !== state.lbTier) return false;
      return true;
    });

  const myRow = learners.findIndex((e) => e.handle === persona.handle);

  const calloutHtml = persona.isTeacher
    ? `
      <section class="rank-callout rank-callout--quiet" aria-label="排行榜身份说明">
        <div class="rank-callout__main">
          <span class="rank-callout__pos">—</span>
          <div class="rank-callout__text">
            <span class="rank-callout__title">教师账号不参与公开排名</span>
            <span class="rank-callout__desc">当前为任课教师视角；公开榜仅纳入在校学生与独立刷题学习者（共 ${learners.length} 人）</span>
          </div>
        </div>
        <span class="rank-callout__rule">口径：去重公开有效 AC，不含班级私题与赛题</span>
      </section>
    `
    : persona.id === "guest"
    ? `
      <section class="rank-callout rank-callout--quiet" aria-label="排行榜身份说明">
        <div class="rank-callout__main">
          <span class="rank-callout__pos">—</span>
          <div class="rank-callout__text">
            <span class="rank-callout__title">当前以游客身份浏览</span>
            <span class="rank-callout__desc">登录或注册个人账号后计入公开练习排名（当前共 ${learners.length} 名学习者上榜）</span>
          </div>
        </div>
        <div class="rank-callout__rule">
          <button class="btn btn--quiet" type="button" data-nav="auth">登录查看个人名次</button>
        </div>
      </section>
    `
    : `
      <section class="rank-callout" aria-label="当前账号公开排名">
        <div class="rank-callout__main">
          <span class="rank-callout__pos">${myRow >= 0 ? `#${myRow + 1}` : "—"}</span>
          <div class="rank-callout__text">
            <span class="rank-callout__title">${renderUserLevel(persona.username, persona.publicSolved)}</span>
            <span class="rank-callout__desc">去重公开 AC ${persona.publicSolved} 题${myRow >= 0 ? `，当前位列全部 ${learners.length} 名学习者第 ${myRow + 1} 名` : "，暂未进入公开榜单"}</span>
          </div>
        </div>
        <span class="rank-callout__rule">同题多次 AC 仅计一次，重判失效后自动重算</span>
      </section>
    `;

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>公开练习排行榜</h1>
        <p class="page-head__sub">仅统计学习者账号（在校学生与独立刷题用户），教师与教务账号自动排除在榜单之外。排名依据去重公开练习有效 AC 题数，不含班级私题与未公开赛题。</p>
      </div>
      <div class="page-head__actions">
        <button class="btn btn--primary" type="button" data-nav="problems">前往公开题库</button>
      </div>
    </header>

    ${calloutHtml}

    <div class="toolbar" role="search" aria-label="排行榜筛选">
      <label class="visually-hidden" for="lb-search">搜索学习者姓名、账号或班级</label>
      <input id="lb-search" class="field-input toolbar__search" type="search" value="${escapeHtml(state.lbSearch)}" placeholder="搜索学习者姓名、账号或班级">

      <div class="toolbar__group">
        <label class="visually-hidden" for="lb-scope">按学习者范围筛选</label>
        <select id="lb-scope" class="field-select">
          <option value="all" ${state.lbScope === "all" ? "selected" : ""}>全部学习者（不含教师）</option>
          <option value="school" ${state.lbScope === "school" ? "selected" : ""}>仅本校在校学生</option>
          <option value="solo" ${state.lbScope === "solo" ? "selected" : ""}>仅独立刷题用户</option>
        </select>

        <label class="visually-hidden" for="lb-tier">按用户等级筛选</label>
        <select id="lb-tier" class="field-select">
          <option value="all" ${state.lbTier === "all" ? "selected" : ""}>全部 6 档等级</option>
          <option value="5" ${state.lbTier === "5" ? "selected" : ""}>资深（300+）</option>
          <option value="4" ${state.lbTier === "4" ? "selected" : ""}>高手（150+）</option>
          <option value="3" ${state.lbTier === "3" ? "selected" : ""}>能手（75+）</option>
          <option value="2" ${state.lbTier === "2" ? "selected" : ""}>熟练（30+）</option>
          <option value="1" ${state.lbTier === "1" ? "selected" : ""}>勤练（10+）</option>
          <option value="0" ${state.lbTier === "0" ? "selected" : ""}>起步（0+）</option>
        </select>
      </div>

      <span class="toolbar__meta">共 ${statePanel ? 0 : filtered.length} 名学习者</span>
    </div>

    ${
      statePanel ||
      (filtered.length === 0
        ? `
      <section class="state-panel" role="status">
        <h2>没有匹配的学习者记录</h2>
        <p>请清空姓名搜索或等级筛选条件后重试。</p>
        <button class="btn" type="button" data-action="reset-lb">清空排行榜筛选</button>
      </section>
    `
        : `
      <div class="table-wrap">
        <table class="data-table">
          <thead>
            <tr>
              <th>排名</th>
              <th>学习者（含 6 档等级）</th>
              <th class="hide-sm">账号</th>
              <th class="hide-sm">归属</th>
              <th class="num">去重公开 AC</th>
              <th class="num hide-sm">通过率</th>
              <th class="num hide-sm">最近通过题</th>
            </tr>
          </thead>
          <tbody>
            ${filtered
              .map((entry) => {
                const rate = Math.round((entry.publicSolved / Math.max(entry.attempts, 1)) * 100);
                const isSelf = entry.handle === persona.handle;
                return `
                <tr class="${isSelf ? "is-highlighted" : ""}">
                  <td class="rank-num">#${entry.rank}</td>
                  <td>${renderUserLevel(entry.name, entry.publicSolved)}</td>
                  <td class="cell-code hide-sm">@${escapeHtml(entry.handle)}</td>
                  <td class="hide-sm">${escapeHtml(entry.group)}</td>
                  <td class="num rank-num">${entry.publicSolved}</td>
                  <td class="num cell-code hide-sm">${rate}%</td>
                  <td class="num hide-sm">
                    <button class="score-btn" type="button" data-open-problem="${escapeHtml(entry.recentProblem)}" data-context="public">${escapeHtml(entry.recentProblem)}</button>
                  </td>
                </tr>
              `;
              })
              .join("")}
          </tbody>
        </table>
      </div>
      ${
        persona.isTeacher
          ? `<p class="insight-note">教师视角说明：为保持学生成长排行公平，所有教师与教务账号默认过滤，不计入公开练习排行榜。</p>`
          : ""
      }
    `)
    }
  `;
}

// ─── View 4: Contests List ────────────────────────────────────────────────
function renderContestsView() {
  const persona = getPersona();
  const statePanel = renderDataStatePanel("竞赛列表");

  const filtered = state.contests.filter((c) => {
    if (state.contestFilter === "active") return c.status === "running" || c.status === "frozen";
    if (state.contestFilter === "upcoming") return c.status === "upcoming";
    if (state.contestFilter === "ended") return c.status === "ended";
    return true;
  });

  const activeCount = state.contests.filter((c) => c.status === "running" || c.status === "frozen").length;
  const featured =
    state.contests.find((c) => c.id === "C-2026-01") ||
    state.contests.find((c) => c.status === "frozen" || c.status === "running") ||
    state.contests[0];

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>竞赛</h1>
        <p class="page-head__sub">首版交付完整 ACM 赛制，复用统一题目版本与判题沙箱。封榜判定以服务端接收时间为准，赛后开放补题且不影响正式终榜。</p>
      </div>
      <div class="page-head__actions">
        ${
          persona.isTeacher
            ? `<button class="btn btn--primary" type="button" data-nav="create-contest">${ICONS.plus}<span>创建比赛</span></button>`
            : `<button class="btn btn--primary" type="button" data-open-contest="${escapeHtml(featured.id)}">进入当前比赛</button>`
        }
      </div>
    </header>

    ${
      featured
        ? `
      <section class="contest-ruler" aria-label="当前焦点赛事时间轴">
        <div class="contest-ruler__head">
          <div class="contest-ruler__info">
            <span class="contest-ruler__code">${escapeHtml(featured.id)}</span>
            <h2 class="contest-ruler__title">${escapeHtml(featured.title)}</h2>
            ${renderContestStatusBadge(featured.status, featured.statusLabel)}
          </div>
          <div class="contest-ruler__actions">
            <span class="contest-ruler__clock">21:34 / 22:00</span>
            <button class="btn btn--primary" type="button" data-open-contest="${escapeHtml(featured.id)}">进入比赛</button>
          </div>
        </div>
        <div class="contest-ruler__scale">
          <div class="contest-ruler__track" role="progressbar" aria-valuenow="89" aria-valuemin="0" aria-valuemax="100" aria-label="C-2026-01 比赛时间进度">
            <div class="contest-ruler__fill" style="width: 89%;"></div>
            <div class="contest-ruler__now" style="left: 89%;" aria-hidden="true"></div>
          </div>
          <div class="contest-ruler__ticks">
            <div class="contest-ruler__tick is-passed">
              <span class="contest-ruler__time">${escapeHtml(featured.startTime.slice(11, 16))}</span>
              <span class="contest-ruler__label">开赛</span>
            </div>
            <div class="contest-ruler__tick is-passed is-freeze">
              <span class="contest-ruler__time">${escapeHtml(featured.freezeTime.slice(11, 16))}</span>
              <span class="contest-ruler__label">封榜</span>
            </div>
            <div class="contest-ruler__tick is-end">
              <span class="contest-ruler__time">${escapeHtml(featured.endTime.slice(11, 16))}</span>
              <span class="contest-ruler__label">结束</span>
            </div>
          </div>
        </div>
      </section>
    `
        : ""
    }

    <div class="tablist" role="tablist" aria-label="按比赛状态筛选">
      <button class="tab" type="button" role="tab" aria-selected="${state.contestFilter === "all"}" data-contest-filter="all">全部比赛 <span class="tab__count">${state.contests.length}</span></button>
      <button class="tab" type="button" role="tab" aria-selected="${state.contestFilter === "active"}" data-contest-filter="active">进行中 / 封榜中 <span class="tab__count">${activeCount}</span></button>
      <button class="tab" type="button" role="tab" aria-selected="${state.contestFilter === "upcoming"}" data-contest-filter="upcoming">报名中</button>
      <button class="tab" type="button" role="tab" aria-selected="${state.contestFilter === "ended"}" data-contest-filter="ended">已结束（可补题）</button>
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
                      ? `<button class="btn" type="button" data-register-contest="${escapeHtml(c.id)}">立即报名</button>`
                      : `<button class="btn" type="button" data-open-contest="${escapeHtml(c.id)}">${c.status === "ended" ? "进入补题与终榜" : "进入比赛"}</button>`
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
function renderContestRoomView() {
  const persona = getPersona();
  const contest = getContest(state.activeContestId);
  const statePanel = renderDataStatePanel("比赛工作台");

  const mode = contest.status === "frozen" ? state.scoreboardMode : "final";
  const rows = contest.scoreboard
    .map((r) => ({ ...r, active: mode === "frozen" ? r.frozen : r.final }))
    .sort((a, b) => b.active.solved - a.active.solved || a.active.penalty - b.active.penalty);

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>${escapeHtml(contest.id)} ${escapeHtml(contest.title)}</h1>
        <p class="page-head__sub">${escapeHtml(contest.ruleSummary)}</p>
      </div>
      <div class="page-head__actions">
        <button class="btn" type="button" data-nav="contests">返回竞赛列表</button>
        ${
          contest.status === "upcoming" && !contest.isRegistered
            ? `<button class="btn btn--primary" type="button" data-register-contest="${escapeHtml(contest.id)}">确认报名参赛</button>`
            : contest.problems.length > 0
            ? `<button class="btn btn--primary" type="button" data-open-contest-problem="${escapeHtml(contest.problems[0].problemId)}" data-contest-letter="${escapeHtml(contest.problems[0].letter)}">开始作答 ${escapeHtml(contest.problems[0].letter)} 题</button>`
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
                          return `<td class="center ${smCls}"><span class="sb-cell sb-cell--ac"><span>${triesStr}</span><span class="sb-cell__time sb-cell__time--mono">${cell.min}m</span></span></td>`;
                        }
                        if (cell.state === "frozen") {
                          return `<td class="center ${smCls}"><span class="sb-cell sb-cell--frozen"><span>?</span><span class="sb-cell__time">${cell.tries}次待解榜</span></span></td>`;
                        }
                        if (cell.state === "wa") {
                          return `<td class="center ${smCls}"><span class="sb-cell sb-cell--wa"><span>-${cell.tries}</span></span></td>`;
                        }
                        if (cell.state === "upsolve") {
                          return `<td class="center ${smCls}"><span class="sb-cell sb-cell--upsolve"><span>补题通过</span></span></td>`;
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
          <p class="insight-note">图例：+ 表示一次通过，+N 表示此前错误 N 次后通过；? 表示封榜期间提交（按服务端接收时间冻结）；补题 AC 单独标记，不影响正式榜名次。</p>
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
                      <button class="btn btn--quiet" type="button" data-open-contest-problem="${escapeHtml(p.problemId)}" data-contest-letter="${escapeHtml(p.letter)}">${contest.status === "ended" ? "赛后补题" : "进入作答"}</button>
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
  if (!persona.isTeacher) {
    return `
      <header class="page-head">
        <div class="page-head__title">
          <h1>创建比赛</h1>
          <p class="page-head__sub">仅任课教师或赛事组织者具备建赛与配题权限。</p>
        </div>
      </header>
      <section class="state-panel" role="status">
        <h2>当前角色无建赛权限</h2>
        <p>请切换为「任课教师」视角，预览 ACM 比赛创建、封榜时间配置与赛题编排界面。</p>
        <button class="btn btn--primary" type="button" data-switch-persona="teacher">切换为任课教师视角</button>
      </section>
    `;
  }

  const statePanel = renderDataStatePanel("创建比赛");
  const f = state.contestForm;
  const selectedProblems = f.selectedProblemIds.map((id) => getProblem(id)).filter(Boolean);

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>创建比赛</h1>
        <p class="page-head__sub">配置 ACM 赛制起止与封榜时间，并从题库选入赛题。提交时系统会自动锁定所选题目的当前发布版本。</p>
      </div>
      <div class="page-head__actions">
        <button class="btn" type="button" data-nav="contests">返回竞赛列表</button>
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
              ${state.problems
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
            ${escapeHtml(f.error || (f.createdId ? `本地原型已创建草稿 ${f.createdId}（未发送至远端服务端），可直接进入体验。` : "填写完成后点击下方按钮生成本地可交互比赛预览。"))}
          </p>

          <div class="form-actions">
            <button class="btn btn--primary" type="submit">创建比赛（写入本地原型）</button>
            ${
              f.createdId
                ? `<button class="btn" type="button" data-open-contest="${escapeHtml(f.createdId)}">立即进入 ${escapeHtml(f.createdId)}</button>`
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
  if (!persona.isTeacher) {
    return `
      <header class="page-head">
        <div class="page-head__title">
          <h1>创建作业</h1>
          <p class="page-head__sub">仅任课教师可在其获授权学年的班级内发布编程作业。</p>
        </div>
      </header>
      <section class="state-panel" role="status">
        <h2>当前角色无布置作业权限</h2>
        <p>请切换为「任课教师」视角，体验按班级布置作业与实时出题标签分布预检。</p>
        <button class="btn btn--primary" type="button" data-switch-persona="teacher">切换为任课教师视角</button>
      </section>
    `;
  }

  const statePanel = renderDataStatePanel("创建作业");
  const f = state.assignmentForm;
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
        <h1>创建班级作业</h1>
        <p class="page-head__sub">面向当前任课班级布置指定题单与截止时间。右侧会按 codenexus-core 规则实时预览本次出题的算法标签分布。</p>
      </div>
      <div class="page-head__actions">
        <button class="btn" type="button" data-nav="classroom">返回班级报告</button>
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
                  ${state.classrooms
                    .map(
                      (c) =>
                        `<option value="${escapeHtml(c.id)}" ${f.classroomId === c.id ? "selected" : ""}>${escapeHtml(c.academicYear)} ${escapeHtml(c.grade)} ${escapeHtml(c.label)}</option>`
                    )
                    .join("")}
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
              ${state.problems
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
            ${escapeHtml(f.error || (f.createdId ? `本地原型已添加作业（未发送至远端服务端），班级名册全体学生已初始化为「未交」状态。` : "支持一题多标签；未交学生会自动列入作业核分报告。"))}
          </p>

          <div class="form-actions">
            <button class="btn btn--primary" type="submit">创建作业（写入本地原型）</button>
            ${
              f.createdId
                ? `<button class="btn" type="button" data-open-assignment="${escapeHtml(f.createdId)}" data-open-class="${escapeHtml(f.classroomId)}">查看新作业核分表</button>`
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
        <p class="page-head__sub">发布带公开样例、隐藏用例限制与 8 档难度的编程题。每次发布生成独立版本，旧提交永久绑定提交当时的题目版本。</p>
      </div>
      <div class="page-head__actions">
        <button class="btn" type="button" data-nav="problems">返回公开题库</button>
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

          <p class="form-help ${f.error ? "form-help--error" : ""}" role="status" aria-live="polite">
            ${escapeHtml(f.error || (f.createdId ? `本地原型已入库题目 ${f.createdId}（v1.0，未发送至远端服务端）。` : "隐藏测试数据包将在正式接入服务端后单独上传至隔离存储。"))}
          </p>

          <div class="form-actions">
            <button class="btn btn--primary" type="submit">保存题目（写入本地原型）</button>
            ${
              f.createdId
                ? `<button class="btn" type="button" data-open-problem="${escapeHtml(f.createdId)}" data-context="public">前往 ${escapeHtml(f.createdId)} 做题页</button>`
                : ""
            }
          </div>
        </form>

        <aside class="insight-panel" aria-label="版本锁定与隔离规范">
          <h2>R2 题目版本与用例隔离规则</h2>
          <p class="page-head__sub">题目每次修改并发布后递增版本号（如 v1.0 → v1.1）。已有提交永久关联提交当时的版本，便于老师与学生事后复盘判定。</p>
          <p class="insight-note insight-note--divided">学生端任何 API 响应均不会下发隐藏输入文件与标准答案；测试数据仅挂载至只读判题沙箱。</p>
        </aside>
      </div>
    `
    }
  `;
}

// ─── View 9: Auth (Sign In / Register Personal Account) ───────────────────
function renderAuthView() {
  const isReg = state.authTab === "register";
  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>${isReg ? "注册个人刷题账号" : "登录 CodeNexus V2"}</h1>
        <p class="page-head__sub">个人账号无需加入任何学校或班级即可提交公开题并累积成长等级；在校学生也可填写班级邀请码接入教学空间。</p>
      </div>
      <div class="page-head__actions">
        <button class="btn" type="button" data-nav="problems">先以游客浏览公开题库</button>
      </div>
    </header>

    <div class="form-layout">
      <div class="auth-shell">
        <div class="tablist" role="tablist" aria-label="登录或注册切换" style="margin-bottom: 0;">
          <button class="tab" type="button" role="tab" aria-selected="${!isReg}" data-auth-tab="login">账号登录</button>
          <button class="tab" type="button" role="tab" aria-selected="${isReg}" data-auth-tab="register">注册个人账号</button>
        </div>

        <form id="form-auth" novalidate style="display: flex; flex-direction: column; gap: var(--space-sm);">
          <div class="form-field">
            <label for="auth-handle">用户名或邮箱（必填）</label>
            <input id="auth-handle" class="field-input" type="text" autocomplete="username" required value="${escapeHtml(state.authHandle)}" placeholder="lin_shuo 或 name@example.com">
          </div>

          <div class="form-field">
            <label for="auth-pass">密码（必填）</label>
            <input id="auth-pass" class="field-input" type="password" autocomplete="${isReg ? "new-password" : "current-password"}" required value="${escapeHtml(state.authPassword)}" placeholder="至少 8 位字符">
          </div>

          ${
            isReg
              ? `
            <div class="form-field">
              <label for="auth-invite">学校 / 班级邀请码（选填，留空即注册独立刷题账号）</label>
              <input id="auth-invite" class="field-input" type="text" value="${escapeHtml(state.authInviteCode)}" placeholder="例如：A1-2027（无组织用户留空）">
            </div>
          `
              : ""
          }

          <p class="form-help ${state.authError ? "form-help--error" : ""}" role="status" aria-live="polite">
            ${escapeHtml(state.authError || state.authNotice || "原型模式未连接认证接口，提交后仅在本地切换演示角色。")}
          </p>

          <div class="form-actions" style="padding-top: 0;">
            <button class="btn btn--primary" type="submit">${isReg ? "注册并进入公开题库" : "登录并继续刷题"}</button>
          </div>
        </form>
      </div>

      <aside class="insight-panel" aria-label="账号范围与权限边界说明">
        <h2>独立刷题与学校教学边界</h2>
        <ul class="insight-list">
          <li class="insight-item">
            <strong>无需学校或班级即可注册刷题</strong>
            <p>个人账号注册后可立即提交全部公开题，获得 6 档用户名等级与公开练习排行榜名次。</p>
          </li>
          <li class="insight-item">
            <strong>班级私题与作业严格隔离</strong>
            <p>只有加入学校名册的成员才能访问对应学年的班级作业；作业与比赛记录不会泄露到公开主页。</p>
          </li>
          <li class="insight-item">
            <strong>快捷体验演示视角</strong>
            <p>也可直接通过顶部角色切换器在游客、独立学生、入班学生与任课教师之间切换。</p>
          </li>
        </ul>
      </aside>
    </div>
  `;
}

// ─── View 10: Learner Profile (6-tier User Level & Public Progress) ───────
function renderProfileView() {
  const persona = getPersona();
  const statePanel = renderDataStatePanel("个人成长主页");

  if (persona.id === "guest") {
    return `
      <header class="page-head">
        <div class="page-head__title">
          <h1>个人成长主页</h1>
          <p class="page-head__sub">注册个人账号后即可独立刷题并追踪各难度通过分布，无需加入学校或班级。</p>
        </div>
      </header>
      <section class="state-panel">
        <h2>当前为游客视角</h2>
        <p>你可以前往登录/注册页，或直接切换为「独立学生（无组织）」视角预览 6 档用户名等级色标与可回访题单。</p>
        <div class="form-actions" style="padding-top: 0;">
          <button class="btn btn--primary" type="button" data-nav="auth">登录或注册个人账号</button>
          <button class="btn" type="button" data-switch-persona="solo">切换为独立学生视角</button>
        </div>
      </section>
    `;
  }

  const lvl = resolveUserLevel(persona.publicSolved);
  const progressPct = lvl.next ? Math.min(100, Math.round((persona.publicSolved / lvl.next) * 100)) : 100;

  const breakdown = [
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

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>${renderUserLevel(persona.username, persona.publicSolved)}</h1>
        <p class="page-head__sub">账号 @${escapeHtml(persona.handle)} ${persona.org ? `/ ${escapeHtml(persona.org)} ${escapeHtml(persona.classLabel)}` : "/ 独立刷题账号（未加入任何学校或班级）"}。公开主页仅统计当前仍公开的练习通过题数，不透露班级私题或赛题。</p>
      </div>
      <div class="page-head__actions">
        <button class="btn btn--primary" type="button" data-nav="problems">去公开题库刷题</button>
      </div>
    </header>

    ${
      statePanel ||
      `
      <section class="profile-band">
        <div>
          <h2>公开练习等级进度</h2>
          <p class="page-head__sub" style="margin-top: var(--space-xs);">等级由不同公开练习题的有效 AC 数派生，同题多次通过仅计一次；若重判后无有效 AC 将重新计数。</p>

          <div class="level-meter">
            <div class="stat-strip stat-strip--three">
              <div class="stat-cell">
                <span class="stat-cell__label">当前等级</span>
                <span class="stat-cell__value">${escapeHtml(lvl.name)}</span>
              </div>
              <div class="stat-cell">
                <span class="stat-cell__label">去重公开 AC</span>
                <span class="stat-cell__value">${persona.publicSolved}</span>
              </div>
              <div class="stat-cell">
                <span class="stat-cell__label">距下一档</span>
                <span class="stat-cell__value">${lvl.next ? `${lvl.remaining} 题` : "已达最高档"}</span>
              </div>
            </div>
            <div class="meter-track" role="progressbar" aria-valuenow="${progressPct}" aria-valuemin="0" aria-valuemax="100" aria-label="距下一用户等级进度">
              <div class="meter-fill" style="width: ${progressPct}%;"></div>
            </div>
            <p class="meter-legend">6 档公开练习晋级门槛：起步 0 / 勤练 10 / 熟练 30 / 能手 75 / 高手 150 / 资深 300</p>
          </div>
        </div>

        <div>
          <h2>各难度公开通过分布（独立于用户等级色表）</h2>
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
              ${state.problems
                .filter((p) => p.status !== "NONE")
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
  `;
}

// ─── View 11: Teacher Classroom Assignment & Report ───────────────────────
function renderClassroomView() {
  const persona = getPersona();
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
        <p>权限按组织、学年与班级绑定。请从右上角切换为「任课教师」或「入班学生」视角预览教学工作台。</p>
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
        <h1>${persona.isTeacher ? "班级作业与学情报告" : "我的班级作业"}</h1>
        <p class="page-head__sub">${escapeHtml(classroom.academicYear)} ${escapeHtml(classroom.grade)}${escapeHtml(classroom.label)} / 任课教师：${escapeHtml(classroom.teachers.join("、"))}。按服务端接收时间判定截止成绩，排队耗时不影响成绩。</p>
      </div>
      <div class="page-head__actions">
        ${
          persona.isTeacher
            ? `
          <button class="btn" type="button" data-open-problem="${assignment.problems[0].id}" data-context="assignment">预览作业题面</button>
          <button class="btn btn--primary" type="button" data-nav="create-assignment">${ICONS.plus}<span>创建作业</span></button>
        `
            : `<button class="btn btn--primary" type="button" data-open-problem="${assignment.problems[0].id}" data-context="assignment">进入作业做题</button>`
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
    themeBtn.innerHTML = `${mode === "dark" ? ICONS.sun : ICONS.moon}<span>${mode === "dark" ? "浅色" : "深色"}</span>`;
  }
}

// ─── Render Whole App Shell ───────────────────────────────────────────────
function render() {
  const persona = getPersona();
  const lvl = resolveUserLevel(persona.publicSolved);

  syncShellChrome();

  const navEl = document.getElementById("sidebar-nav");
  navEl.innerHTML = `
    <div class="nav-group" role="group" aria-label="公开练习">
      <div class="nav-group__label">公开练习</div>
      <button class="nav-item" type="button" data-nav="problems" aria-current="${state.view === "problems" ? "page" : "false"}" title="公开题库">
        ${ICONS.list}
        <span class="nav-item__label">公开题库</span>
        <span class="nav-item__count">${state.problems.length}</span>
      </button>
      <button class="nav-item" type="button" data-nav="ide" aria-current="${state.view === "ide" ? "page" : "false"}" title="做题与判题">
        ${ICONS.code}
        <span class="nav-item__label">做题与判题</span>
      </button>
      <button class="nav-item" type="button" data-nav="contests" aria-current="${state.view === "contests" || state.view === "contest-room" ? "page" : "false"}" title="竞赛">
        ${ICONS.trophy}
        <span class="nav-item__label">竞赛</span>
        <span class="nav-item__count">${state.contests.length}</span>
      </button>
      <button class="nav-item" type="button" data-nav="leaderboard" aria-current="${state.view === "leaderboard" ? "page" : "false"}" title="排行榜">
        ${ICONS.rank}
        <span class="nav-item__label">排行榜</span>
      </button>
      <button class="nav-item" type="button" data-nav="profile" aria-current="${state.view === "profile" ? "page" : "false"}" title="个人主页">
        ${ICONS.user}
        <span class="nav-item__label">个人主页</span>
      </button>
    </div>

    ${
      persona.hasClassroom
        ? `
      <div class="nav-group" role="group" aria-label="班级教学">
        <div class="nav-group__label">班级教学</div>
        <button class="nav-item" type="button" data-nav="classroom" aria-current="${state.view === "classroom" ? "page" : "false"}" title="${persona.isTeacher ? "班级作业与报告" : "我的班级作业"}">
          ${ICONS.school}
          <span class="nav-item__label">${persona.isTeacher ? "班级作业与报告" : "我的班级作业"}</span>
          <span class="nav-item__count">${state.classrooms.length}</span>
        </button>
        ${
          persona.isTeacher
            ? `
          <button class="nav-item" type="button" data-nav="create-assignment" aria-current="${state.view === "create-assignment" ? "page" : "false"}" title="创建作业">
            ${ICONS.plus}
            <span class="nav-item__label">创建作业</span>
          </button>
          <button class="nav-item" type="button" data-nav="create-contest" aria-current="${state.view === "create-contest" ? "page" : "false"}" title="创建比赛">
            ${ICONS.plus}
            <span class="nav-item__label">创建比赛</span>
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
  footEl.innerHTML =
    persona.id === "guest"
      ? `
    <button class="btn" type="button" data-nav="auth" style="width: 100%;" title="登录 / 注册" aria-label="登录或注册账号">
      ${ICONS.user}
      <span class="nav-item__label">登录 / 注册</span>
    </button>
  `
      : `
    <div class="user-chip">
      <span class="user-chip__avatar" aria-hidden="true">${escapeHtml(persona.initials)}</span>
      <div class="user-chip__meta">
        <span class="user-chip__name ${lvl.cls}" style="color: var(--lvl-tone)">${escapeHtml(persona.username)}</span>
        <span class="user-chip__sub">${lvl.name} / 公开 AC ${persona.publicSolved}</span>
      </div>
    </div>
  `;

  const crumbs = {
    problems: "公开练习 / 公开题库",
    ide: `做题工作区 / ${state.problemId}`,
    contests: "公开练习 / 竞赛广场",
    "contest-room": `竞赛 / ${state.activeContestId}`,
    leaderboard: "公开练习 / 学习者排行榜",
    profile: "公开练习 / 个人主页",
    classroom: persona.isTeacher ? "班级教学 / 作业与学情报告" : "班级教学 / 我的作业",
    "create-assignment": "班级教学 / 创建作业",
    "create-contest": "班级教学 / 创建比赛",
    "create-problem": "班级教学 / 新建题目",
    auth: "账号认证 / 登录与注册",
  };
  document.getElementById("topbar-crumb").textContent = crumbs[state.view] || "CodeNexus V2";

  document.getElementById("persona-select").value = state.persona;
  document.getElementById("state-select").value = state.dataState;

  const mainEl = document.getElementById("app-main");
  mainEl.classList.toggle("is-ide", state.view === "ide");

  if (state.view === "ide") {
    if (state.dataState === "full" && ideEditor && document.getElementById("ide-editor-mount")) {
      updateIdeInPlace();
    } else {
      destroyIdeEditor();
      mainEl.innerHTML = renderIdeView();
      if (state.dataState === "full") {
        mountOrSyncIdeEditor();
      }
    }
  } else {
    destroyIdeEditor();
    if (state.view === "problems") mainEl.innerHTML = renderProblemsView();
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
      AC: "原型演练：全部 4 组测试通过，结果符合预期（未写入远端数据库）。",
      WA: "原型演练：测试点 #3 输出与标准答案不符（期望 15，实际 13）。",
      TLE: "原型演练：测试点 #4 超出时间限制 1000 ms，建议检查循环复杂度。",
      CE: "原型演练：编译失败，第 11 行缺少分号或未声明符号。",
      SYS: "原型演练：判题沙箱租约超时（SystemFailure::LeaseExpired），已保留提交编号，不计为答错。",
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
document.addEventListener("click", (e) => {
  const navBtn = e.target.closest("[data-nav]");
  if (navBtn) {
    e.preventDefault();
    state.view = navBtn.dataset.nav;
    state.mobileMenuOpen = false;
    state.inspectedCell = null;
    maybeAutoCollapseForIde();
    render();
    return;
  }

  const diffChip = e.target.closest("[data-diff-chip]");
  if (diffChip) {
    state.difficulty = diffChip.dataset.diffChip;
    render();
    return;
  }

  const openProb = e.target.closest("[data-open-problem]");
  if (openProb) {
    e.preventDefault();
    state.problemId = openProb.dataset.openProblem;
    state.ideContext = openProb.dataset.context || "public";
    state.view = "ide";
    state.ideLeftTab = "statement";
    state.mobileMenuOpen = false;
    maybeAutoCollapseForIde();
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
    return;
  }

  const openContestProb = e.target.closest("[data-open-contest-problem]");
  if (openContestProb) {
    e.preventDefault();
    state.problemId = openContestProb.dataset.openContestProblem;
    state.ideContestLetter = openContestProb.dataset.contestLetter || "A";
    state.ideContext = "contest";
    state.view = "ide";
    state.ideLeftTab = "statement";
    state.mobileMenuOpen = false;
    maybeAutoCollapseForIde();
    render();
    return;
  }

  const regContest = e.target.closest("[data-register-contest]");
  if (regContest) {
    const c = getContest(regContest.dataset.registerContest);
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
    render();
    return;
  }

  const switchPersona = e.target.closest("[data-switch-persona]");
  if (switchPersona) {
    state.persona = switchPersona.dataset.switchPersona;
    render();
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
    state.latestJudgeId = judgeBtn.dataset.selectJudge;
    state.drawerCollapsed = false;
    render();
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
    runSimulatedJudge();
    return;
  }

  const actionEl = e.target.closest("[data-action]");
  if (actionEl) {
    const act = actionEl.dataset.action;
    if (act === "toggle-rail") {
      setSidebarCollapsed(!state.sidebarCollapsed, true);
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
    } else if (act === "reset-lb") {
      state.lbSearch = "";
      state.lbScope = "all";
      state.lbTier = "all";
      render();
    } else if (act === "close-inspector") {
      state.inspectedCell = null;
      render();
    }
  }
});

document.addEventListener("input", (e) => {
  const id = e.target.id;
  if (id === "problem-search") {
    state.search = e.target.value;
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
  if (id === "filter-diff") { state.difficulty = e.target.value; render(); return; }
  if (id === "filter-tag") { state.tagFilter = e.target.value; render(); return; }
  if (id === "filter-status") { state.statusFilter = e.target.value; render(); return; }
  if (id === "lb-scope") { state.lbScope = e.target.value; render(); return; }
  if (id === "lb-tier") { state.lbTier = e.target.value; render(); return; }
  if (id === "sb-mode-select") { state.scoreboardMode = e.target.value; render(); return; }
  if (id === "ide-lang") { state.language = e.target.value; render(); return; }
  if (id === "ide-sim") { state.simOutcome = e.target.value; render(); return; }
  if (id === "scope-class") {
    state.classroomId = e.target.value;
    state.assignmentId = getClassroom().assignments[0].id;
    state.highlightedEvidenceId = null;
    state.inspectedCell = null;
    render();
    return;
  }
  if (id === "scope-assignment") { state.assignmentId = e.target.value; state.highlightedEvidenceId = null; render(); return; }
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

document.addEventListener("submit", (e) => {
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
      statusLabel: "报名中（本地草稿）",
      startTime: `${f.startTime}:00`,
      freezeTime: `${f.freezeTime}:00`,
      endTime: `${f.endTime}:00`,
      penaltyMinutes: f.penaltyMinutes,
      allowUpsolving: f.allowUpsolving,
      registeredCount: 1,
      isRegistered: true,
      ruleSummary: `同分按总罚时升序排列；错误提交罚时 ${f.penaltyMinutes} 分钟；封榜时间 ${f.freezeTime}（本地原型草稿）。`,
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
    const newId = f.id.trim() || `P${1120 + state.problems.length}`;
    const tags = f.tags
      .split(/[,，、]/)
      .map((s) => s.trim())
      .filter(Boolean);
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
    if (!state.authHandle.trim() || state.authPassword.trim().length < 6) {
      state.authError = "请填写用户名，并输入至少 6 位密码。";
      render();
      return;
    }
    state.authError = "";
    state.persona = state.authTab === "register" && state.authInviteCode.trim() ? "student" : "solo";
    state.authNotice = "原型演练：已切换至对应本地角色视角（未连接远端认证服务）。";
    state.view = "problems";
    render();
  }
});

document.addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "b") {
    e.preventDefault();
    setSidebarCollapsed(!state.sidebarCollapsed, true);
    return;
  }
  if (e.key === "Escape") {
    if (state.inspectedCell) {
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
});

// Boot
loadSidebarPreference();
readUrlState();
maybeAutoCollapseForIde();
render();
