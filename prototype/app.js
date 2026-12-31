// CodeNexus V2 Web Application — 100% Live Backend Integration (Zero Mock Data, Chrome 109+ Safe)
import * as API from "./api.js";
import { mountCodeEditor } from "./ide-editor.js";
import { computeLineDiff } from "./diff.js";
import { computeReplaySnapshot } from "./contest-replay.js";
import { isEnglish, toggleLocale, tr, translateDomTree, syncStaticShellLocale } from "./i18n.js";
import { clearMarkdownCache } from "./markdown.js";
import { captureFocusSnapshot, restoreFocusSnapshot, activateModalFocusTrap } from "./focus-trap.js";
import {
  DIFFICULTIES,
  DIFF_ORDER,
  ICONS,
  resolveUserLevel,
  resolveContestTier,
  escapeHtml,
  formatLangLabel,
  formatLocalDateTimeOffset,
} from "./data.js";
import {
  importFiles,
  parseMarkdownProblem,
  buildDraftPayload,
  exportProblemToJson,
  slugifyProblemId,
  MAX_DRAFT_PACKAGE_BYTES,
} from "./problem-import.js";
import {
  renderHomeView,
  renderProblemsView,
  renderTracksView,
  renderIdeContextBannerHtml,
  renderIdeLeftPaneInner,
  renderIdeDraftStatus,
  renderIdeEditorBarInner,
  renderIdeJudgeDrawerInner,
  renderIdeView,
  renderLeaderboardView,
  renderSubmissionsFeedView,
  renderAuthView,
  renderProfileView,
  renderPublicUserView,
} from "./views-public.js";
import {
  renderContestsView,
  renderContestRoomView,
  renderCreateContestView,
  renderCreateAssignmentView,
  renderCreateProblemView,
  renderClassroomView,
  renderOpsView,
  renderInspectorDrawer,
} from "./views-manage.js";
import { renderCommunityView } from "./views-community.js";

// Apply persisted light/dark theme mode before initial render (CSP-safe)
try {
  const savedMode = localStorage.getItem("codenexus-v2-mode");
  if (savedMode === "dark" || savedMode === "light") {
    document.documentElement.dataset.mode = savedMode;
  }
} catch {}

const SIDEBAR_STORAGE_KEY = "codenexus-v2-sidebar";
const IDE_SPLIT_STORAGE_KEY = "codenexus-v2-ide-split";
const IDE_LEFT_DEFAULT = 46;
const IDE_LEFT_MIN = 25;
const IDE_LEFT_MAX = 68;
const IDE_DRAWER_DEFAULT = 210;
const IDE_DRAWER_MIN = 96;
const IDE_EDITOR_MIN = 160;
const VALID_VIEWS = [
  "home",
  "problems",
  "tracks",
  "ide",
  "submissions",
  "contests",
  "contest-room",
  "leaderboard",
  "community",
  "profile",
  "user",
  "classroom",
  "create-assignment",
  "create-contest",
  "create-problem",
  "ops",
  "auth",
];

let ideEditor = null;
let ideMountedKey = null;
let cmdFlatItems = [];
let activePollController = null;
let liveProblemsController = null;
let userEventSource = null;
let lastUserEventSnap = null;
let userEventErrors = 0;
let liveSearchTimer = null;
let lbSearchTimer = null;
let importUidCounter = 1;
let assignmentLoadSeq = 0;
let forceDraftOnlySubmit = false;

function abortActivePoll() {
  if (activePollController) {
    try { activePollController.abort(); } catch {}
    activePollController = null;
  }
}

function submitFormSafe(formEl) {
  if (!formEl) return;
  if (typeof formEl.requestSubmit === "function") {
    formEl.requestSubmit();
  } else {
    formEl.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  }
}

const currentYear = new Date().getFullYear();

const state = {
  view: "home",
  sidebarCollapsed: false,
  sidebarPreferenceSet: false,
  ideAutoCollapsed: false,
  mobileMenuOpen: false,
  personaPopoverOpen: false,
  cmdQuery: "",
  cmdActiveIndex: 0,
  reviewKitUseAi: false,

  // Real backend state (no mock arrays)
  live: {
    backendOnline: null, // null | true | false
    viewer: null,
    entries: ["practice"],
    sitePolicy: {
      allowSelfRegistration: true,
      guestPublicAccess: false,
    },
    languages: ["python3", "cpp"],
    profile: null,
    myActivity: [],
    publicUser: null,
    publicUserLoading: false,
    publicUserError: null,
    announcements: [],
    problems: [],
    problemsNext: null,
    problemsLoading: false,
    problemsError: null,
    tracks: [],
    tracksLoading: false,
    tracksError: null,
    activeTrackId: "",
    activeTrackDetail: null,
    catalogDiffCounts: null,
    catalogTotal: 0,
    knownTags: [],
    problemDetails: {},
    problemLoading: false,
    problemError: null,
    problemNotice: "",
    reportDiscError: null,
    ideClassId: null,
    ideAssignmentId: null,
    ideIsHomework: false,
    selectedSampleId: null,
    customSampleInput: "",
    customSampleExpected: "",
    drawerMode: "submission", // "sample" | "submission"
    sampleRunBusy: false,
    sampleRunResult: null,
    sampleRunError: null,
    sampleBatchBusy: false,
    sampleBatchResults: null,
    activeSubmission: null,
    pendingSubmit: null,
    submissions: [],
    submissionsNext: null,
    recentFeed: [],
    recentFeedLoading: false,
    recentFeedError: null,
    discussionsByProblem: {},
    discussionsLoading: false,
    discussionsError: null,
    contestClarifications: [],
    favorites: [],
    favoriteIds: new Set(),
    problemLists: [],
    problemListItems: {},
    listsLoading: false,
    listsError: null,
    listsNotice: "",
    legacyEntries: [],
    legacyNext: null,
    legacyLoading: false,
    legacyError: null,
    rankings: [],
    rankingsNextOffset: null,
    rankingsLoading: false,
    rankingsError: null,
    contestRankings: [],
    contestRankingsNextOffset: null,
    contestRankingsLoading: false,
    contestRankingsError: null,
    myContestRating: null,
    rankingDisplayName: null,
    rankingPrefInput: "",
    rankingPrefBusy: false,
    rankingPrefNotice: "",
    classes: [],
    assignmentsByClass: {},
    classroomLoading: false,
    classroomError: null,
    assignmentReport: null,
    assignmentGrade: null,
    assignmentAnalysis: null,
    assignmentWorkflow: null,
    assignmentWorkflowAid: "",
    analysisBusy: false,
    inspectorLearnerSubs: [],
    inspectorAnnotations: [],
    classTiers: [],
    classTiersClassId: "",
    classTiersDraft: {},
    classTiersBusy: false,
    classTiersNotice: "",
    classTiersError: null,
    wrongBook: null,
    wrongBookBusy: false,
    wrongBookError: null,
    wrongBookNotice: "",
    codeTemplates: [],
    mastery: null,
    masteryError: null,
    draftSyncStatus: "idle",
    cloudDraftConflict: null,
    notifications: null,
    notifError: null,
    directMessages: null,
    dmBusy: false,
    dmError: null,
    scopedAnnouncements: [],
    studyGroups: [],
    activeGroupDetail: null,
    groupsError: null,
    groupsNotice: "",
    followingUsers: [],
    followingFeed: [],
    communityFeedError: null,
    publicUserFollow: null,
    moderationReports: [],
    moderationBusy: false,
    moderationError: null,
    moderationNotice: "",
    contests: [],
    contestsNext: null,
    contestsLoading: false,
    contestsError: null,
    contestDetail: null,
    contestProblems: [],
    contestScoreboard: null,
    contestTeams: null,
    contestReplay: null,
    contestReplayError: null,
    contestHacks: [],
    contestHackTargets: [],
    contestAppeals: [],
    contestRejudgeBusy: false,
    virtualContest: null,
    virtualBusy: false,
    plagiarismReport: null,
    plagiarismLoading: false,
    plagiarismError: null,
    contestInvitations: [],
    invitationsLoading: false,
    invitationsError: null,
    contestRoomError: null,
    teacherProblems: [],
    teacherLoading: false,
    revisionsByProblem: {},
    errorClusters: null,
    errorClustersBusy: false,
    errorClustersError: null,
    reviewKit: null,
    reviewKitBusy: false,
    reviewKitNotice: "",
    recommendations: null,
    problemVariants: null,
    problemVariantsBusy: false,
    problemVariantsError: null,
    teacherVariants: null,
    teacherVariantsBusy: false,
    teacherVariantsError: null,
    teacherVariantsNotice: "",
    growthPortfolio: null,
    growthPortfolioLoading: false,
    growthPortfolioError: null,
    authorNotice: "",
    authorError: null,
    authorBusy: false,
    aiStatus: null,
    apiKeys: [],
    apiKeyScopes: [],
    apiKeysLoading: false,
    apiKeysError: null,
    apiKeysNotice: "",
    apiKeyCreated: null,
    apiKeyAudit: [],
    apiKeyAuditLoading: false,
    authBusy: false,
    authRequestId: null,
    globalError: null,
  },

  // View UI state (clean empty defaults — no fake demo prefills)
  analysisQuestionIdx: 0,
  profileTab: "overview",
  publicUserId: "",
  dismissedAnnIds: new Set(),
  plagProblemId: "",
  plagMinCoverage: 0.65,
  plagSelectedIdx: 0,
  pwForm: {
    current: "",
    next: "",
    confirm: "",
    busy: false,
    error: null,
    notice: "",
  },
  apiKeyForm: {
    name: "",
    expiresInDays: "30",
    scopes: ["read"],
    busy: false,
    error: "",
  },
  aiDraftForm: {
    topic: "",
    difficulty: "basic",
    sampleCount: 2,
    hiddenCount: 4,
    extra: "",
    expanded: false,
    busy: false,
    error: "",
    notice: "",
    refSolution: "",
    refLang: "",
  },
  recentFeedProblem: "",
  discussionForm: {
    kind: "discussion",
    title: "",
    body: "",
    open: false,
    busy: false,
    error: null,
  },
  clarForm: {
    problemId: "",
    question: "",
    isAnnouncement: true,
    busy: false,
    error: null,
  },
  contestTeamForm: {
    name: "",
    inviteCode: "",
    busy: false,
    error: null,
  },
  contestHackForm: {
    problemFilter: "",
    targetSubmissionId: "",
    hackInput: "",
    busy: false,
    error: null,
  },
  contestAppealForm: {
    submissionId: "",
    reason: "",
    busy: false,
    error: null,
  },
  replayState: {
    playing: false,
    speed: 4,
    currentSec: 0,
    prevRankMap: null,
  },
  aiHint: {
    level: 1,
    question: "",
    attachCode: true,
    busy: false,
    error: "",
    result: null,
    disclaimer: "",
  },
  activeListKey: null,
  newListKey: "",
  newListTitle: "",
  renameListTitle: "",
  addProbToListId: "",
  legacyInstance: "",

  problemAuthorTab: "draft",
  problemImport: {
    queue: [],
    publishMode: "draft",
    codePrefix: "U",
    mdText: "",
    busy: false,
    notice: "",
    error: null,
    caseDropNotice: "",
    caseDropWarnings: [],
  },
  authorSelectedPid: null,
  authorPubVisibility: "public_now",
  authorPubAt: "",
  authorRefPid: "",
  authorRefRev: "v1",
  authorRefs: [{ language: "python3", source: "" }],
  authorSim: {
    leftPid: "",
    leftRev: "v1",
    rightPid: "",
    rightRev: "v1",
    lang: "python3",
    leftOverride: "",
    rightOverride: "",
    result: null,
    error: null,
    busy: false,
  },

  rosterForm: {
    schoolId: "",
    academicYear: currentYear,
    grade: 10,
    mode: "initialize",
    rows: [{ label: "", students: "", teachers: "" }],
    snapshot: null,
    error: null,
    notice: "",
    busy: false,
  },
  schoolBatch: {
    text: "",
    busy: false,
    error: null,
    report: null,
  },

  ops: {
    health: null,
    queueStatus: null,
    healthError: null,
    lookupId: "",
    schoolId: "",
    sub: null,
    lookupError: null,
    lookupBusy: false,
    rejudgeSubId: "",
    rejudgeReason: "",
    rejudgeReqId: "",
    rejudgeBusy: false,
    rejudgeRes: null,
    rejudgeError: null,
    corrKind: "practice",
    corrClassId: "",
    corrAssignId: "",
    corrContestId: "",
    corrProblemId: "",
    corrOrigRev: "v1",
    corrExpectedRev: "v1",
    corrTargetRev: "v2",
    corrReason: "",
    corrReqId: "",
    corrSchoolId: "",
    corrBusy: false,
    corrRes: null,
    corrError: null,
    accounts: [],
    accountsQuery: "",
    accountsLoading: false,
    accountsError: null,
    accountsNotice: "",
    resetTargetId: "",
    schoolAdminTargetId: "",
    createOpen: false,
    createBusy: false,
    lastCreatedCredential: null,
    batchOpen: false,
    batchBusy: false,
    batchText: "",
    batchReport: null,
    policyBusy: false,
    policyError: null,
    policyNotice: "",
    announcements: [],
    annTitle: "",
    annBody: "",
    annSeverity: "info",
    annBusy: false,
    annError: null,
    annNotice: "",
  },

  // Filters
  search: "",
  difficulty: "all",
  statusFilter: "all",
  tagFilter: "all",
  homeDiffFilter: "all",
  homeSubTab: "public",
  homeQuickJump: "",

  lbTab: "practice",
  lbSearch: "",
  lbTier: "all",
  lbContestTier: "all",
  lbSelectedHandle: null,
  lbSelectedContestHandle: null,

  contestFilter: "all",
  activeContestId: "",
  contestTab: "problems",

  // IDE
  problemId: "",
  ideContext: "public",
  ideContestLetter: "A",
  ideLeftTab: "statement",
  ideLeftPct: IDE_LEFT_DEFAULT,
  ideDrawerHeight: IDE_DRAWER_DEFAULT,
  ideFontSize: 13.5,
  ideFocusMode: false,
  language: "python",
  drawerCollapsed: false,
  isJudging: false,
  codeDrafts: {},
  latestJudgeId: null,

  // Classroom
  classroomId: "",
  assignmentId: "",
  classroomTab: "grading",
  hwListSearch: "",
  hwListFilter: "all",
  hwLearnerSearch: "",
  hwLearnerFilter: "all",
  hwLearnerTierFilter: "all",
  hwAppealsFilter: "all",
  appealComposerOpen: false,
  caProbSearch: "",
  caProbDiff: "all",
  highlightedEvidenceId: null,
  inspectedCell: null,
  workflowQuestionIdx: 0,
  annotationComposerLine: null,
  annotationDraft: "",
  workflowBusy: false,
  workflowNotice: "",
  workflowError: null,
  appealForm: {
    reason: "",
    busy: false,
    error: null,
    notice: "",
  },
  wrongBookFilter: "all",
  ideTemplateSaveOpen: false,
  ideTemplateName: "",
  ideTemplateDefault: false,
  templateForm: {
    id: null,
    language: "cpp",
    name: "",
    source: "",
    isDefault: false,
    busy: false,
    error: null,
    notice: "",
  },
  subDiff: {
    scope: "",
    leftId: "",
    rightId: "",
    mode: "unified",
    busy: false,
    error: null,
    result: null,
  },
  communityTab: "feed",
  communityFeedScope: "all",
  communityFeedKind: "all",
  socialFollowInput: "",
  notifFilter: "all",
  groupPanelMode: "",
  dmPeer: "",
  dmNewPeer: "",
  dmDraft: "",
  activeGroupId: "",
  groupForm: { name: "", description: "", inviteCode: "", busy: false },
  moderationFilter: "open",
  reportDiscId: 0,
  scopedAnnOpen: false,
  scopedAnnForm: { busy: false, error: null, notice: "" },

  // Create Contest Form
  contestForm: {
    title: "",
    format: "ACM",
    teamSizeMax: 1,
    allowHacks: false,
    eligibilityKind: "open",
    rosterClassId: "",
    invitedStudents: "",
    startTime: "",
    freezeTime: "",
    endTime: "",
    spectatorScoreboard: true,
    autoUnfreeze: true,
    selectedProblemIds: [],
    error: "",
    createdId: null,
  },

  // Create Assignment Form
  assignmentForm: {
    classroomId: "",
    title: "",
    deadline: "",
    publishMode: "published",
    allowUpsolving: true,
    targetTiers: [],
    selectedProblemIds: [],
    error: "",
    createdId: null,
  },

  // Create Problem Form
  problemForm: {
    id: "",
    prefix: "P",
    allocBusy: false,
    revision: "v1",
    title: "",
    difficulty: "basic",
    tags: "",
    timeLimitMs: 1000,
    timePolicy: "language_v1",
    memoryLimitMb: 256,
    visibility: "public",
    ioMode: "stdio",
    ioFilename: "",
    judgeMode: "text",
    judgeSource: "",
    statement: "",
    sampleIn: "",
    sampleOut: "",
    hiddenCases: [{ input: "", expected: "" }],
    subtasks: [],
    zipBusy: false,
    zipNotice: "",
    zipError: null,
    mediaBusy: false,
    mediaNotice: "",
    mediaError: null,
    error: "",
    createdId: null,
  },

  trackForm: {
    open: false,
    trackId: "",
    title: "",
    description: "",
    band: "general",
    isOfficial: false,
    stagesText: "",
    busy: false,
    error: null,
  },
  hwCloneOpen: false,
  hwCloneBusy: false,
  hwCloneError: null,
  hwCloneNotice: "",
  hwSelectedLearners: new Set(),
  hwBatchAction: "request_revision",
  hwBatchBusy: false,
  hwBatchError: null,
  hwBatchNotice: "",

  // Auth Form
  authTab: "login",
  authHandle: "",
  authPassword: "",
  authNotice: "",
  authError: "",
};

// ─── URL Hash Routing & Utilities ────────────────────────────────────────
function readUrlState() {
  const raw = window.location.hash.replace(/^#/, "");
  if (!raw) return;
  const params = new URLSearchParams(raw);
  if (VALID_VIEWS.includes(params.get("view"))) {
    state.view = params.get("view");
  }
  if (params.get("problem")) {
    state.problemId = params.get("problem");
    if (state.view === "ide" && !params.get("contest") && !params.get("class")) {
      state.ideContext = "public";
    }
  }
  const nextContest = params.get("contest");
  if (nextContest) {
    if (nextContest !== state.activeContestId && !params.get("ctab")) {
      state.contestTab = "problems";
    }
    state.activeContestId = nextContest;
  }
  if (["problems", "scoreboard", "teams", "replay", "hacks", "appeals", "submissions", "clarifications", "invitations", "plagiarism"].includes(params.get("ctab"))) {
    state.contestTab = params.get("ctab");
  }
  if (params.get("id") && state.view === "user") {
    state.publicUserId = params.get("id");
  }
  if (params.get("track")) {
    state.live.activeTrackId = params.get("track");
  }
  if (params.get("class")) state.classroomId = params.get("class");
  if (state.view === "community") {
    if (["notifications", "messages", "groups", "feed", "moderation"].includes(params.get("tab"))) {
      state.communityTab = params.get("tab");
    }
    if (params.get("peer")) state.dmPeer = params.get("peer");
    if (params.get("group")) state.activeGroupId = params.get("group");
  } else if (["grading", "analytics", "appeals", "roster"].includes(params.get("tab"))) {
    state.classroomTab = params.get("tab");
  }
  if (params.get("q")) state.search = params.get("q");
  if (params.get("diff") === "all" || DIFF_ORDER.includes(params.get("diff"))) {
    state.difficulty = params.get("diff");
  }
}

function writeUrlState() {
  const params = new URLSearchParams();
  params.set("view", state.view);
  if (state.view === "ide" && state.problemId) params.set("problem", state.problemId);
  if (state.view === "tracks" && state.live.activeTrackId) params.set("track", state.live.activeTrackId);
  if (state.view === "user" && state.publicUserId) params.set("id", state.publicUserId);
  if (state.view === "contest-room" && state.activeContestId) {
    params.set("contest", state.activeContestId);
    params.set("ctab", state.contestTab);
  }
  if (state.view === "classroom") {
    if (state.classroomId) params.set("class", state.classroomId);
    params.set("tab", state.classroomTab);
  }
  if (state.view === "community") {
    params.set("tab", state.communityTab || "notifications");
    if (state.communityTab === "messages" && state.dmPeer) params.set("peer", state.dmPeer);
    if (state.communityTab === "groups" && state.activeGroupId) params.set("group", state.activeGroupId);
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

function copyTextSafe(text) {
  const value = String(text ?? "");
  const fallbackCopy = () => {
    try {
      const prev = document.activeElement;
      const ta = document.createElement("textarea");
      ta.value = value;
      ta.setAttribute("readonly", "");
      ta.setAttribute("aria-hidden", "true");
      ta.style.position = "fixed";
      ta.style.top = "-9999px";
      ta.style.left = "-9999px";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select();
      ta.setSelectionRange(0, value.length);
      let ok = false;
      try { ok = document.execCommand("copy"); } catch { ok = false; }
      document.body.removeChild(ta);
      if (prev && typeof prev.focus === "function") {
        try { prev.focus({ preventScroll: true }); } catch {}
      }
      return ok;
    } catch {
      return false;
    }
  };
  if (typeof navigator !== "undefined" && navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
    return navigator.clipboard.writeText(value).then(() => true).catch(() => fallbackCopy());
  }
  return Promise.resolve(fallbackCopy());
}

const copyFeedbackTimers = typeof WeakMap === "function" ? new WeakMap() : null;
const confirmArmTimers = typeof WeakMap === "function" ? new WeakMap() : null;
let lastAnnouncedMessage = "";
let activePrintCleanupTimer = null;
let lastRenderedView = null;

function armConfirmButton(btn, confirmLabel = "确认删除？") {
  if (!btn) return true;
  if (btn.dataset.confirmArmed === "1") {
    if (confirmArmTimers?.has(btn)) {
      clearTimeout(confirmArmTimers.get(btn));
      confirmArmTimers.delete(btn);
    }
    btn.removeAttribute("data-confirm-armed");
    btn.classList.remove("is-confirm-armed");
    if (btn.dataset.confirmOrigLabel) {
      btn.textContent = tr(btn.dataset.confirmOrigLabel);
    }
    return true;
  }
  const orig = btn.dataset.confirmOrigLabel || btn.textContent.trim();
  btn.dataset.confirmOrigLabel = orig;
  btn.dataset.confirmArmed = "1";
  btn.classList.add("is-confirm-armed");
  btn.textContent = tr(confirmLabel);
  announceLive(confirmLabel);
  const tid = setTimeout(() => {
    if (btn.isConnected && btn.dataset.confirmArmed === "1") {
      btn.removeAttribute("data-confirm-armed");
      btn.classList.remove("is-confirm-armed");
      btn.textContent = tr(orig);
    }
    confirmArmTimers?.delete(btn);
  }, 3500);
  confirmArmTimers?.set(btn, tid);
  return false;
}

function announceLive(message) {
  const clean = tr(String(message || "")).trim();
  if (!clean) return;
  if (typeof document !== "undefined" && typeof document.ariaNotify === "function") {
    try {
      document.ariaNotify(clean, { priority: "normal" });
      return;
    } catch {
      // fall through to live region
    }
  }
  const region = document.getElementById("sr-announcer");
  if (!region) return;
  const next = clean === lastAnnouncedMessage ? `${clean}\u00A0` : clean;
  lastAnnouncedMessage = next;
  region.textContent = "";
  requestAnimationFrame(() => {
    region.textContent = next;
  });
}

function showToast(message, tone = "ok") {
  const clean = tr(String(message || "")).trim();
  if (!clean) return;
  // Suppress transient toasts while a modal dialog is open
  if (document.getElementById("cmd-dialog")?.open) return;
  const host = document.getElementById("toast-region");
  if (!host) return;
  announceLive(clean);

  // Cap stack to 3 visible toasts
  while (host.children.length >= 3) {
    host.firstElementChild?.remove();
  }

  const card = document.createElement("div");
  card.className = `toast-card toast-card--${tone === "error" ? "error" : tone === "info" ? "info" : "ok"}`;
  card.innerHTML = `
    <div class="toast-card__inner">
      <span class="toast-card__lead">
        <span class="toast-card__dot" aria-hidden="true"></span>
        <span>${escapeHtml(clean)}</span>
      </span>
      <button class="toast-card__close" type="button" aria-label="${escapeHtml(tr("关闭提示"))}">×</button>
    </div>
  `;

  let timer = null;
  const dismiss = () => {
    if (timer) {
      clearTimeout(timer);
      timer = null;
    }
    card.classList.remove("is-visible");
    setTimeout(() => card.remove(), 170);
  };
  const armTimer = (delay = 3000) => {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
      if (card.matches(":hover") || card.matches(":focus-within")) {
        armTimer(1200);
        return;
      }
      dismiss();
    }, delay);
  };

  const closeBtn = card.querySelector(".toast-card__close");
  closeBtn?.addEventListener("click", () => {
    const nextToastBtn = card.nextElementSibling?.querySelector(".toast-card__close")
      || card.previousElementSibling?.querySelector(".toast-card__close");
    dismiss();
    if (nextToastBtn) nextToastBtn.focus();
  });
  card.addEventListener("mouseenter", () => { if (timer) { clearTimeout(timer); timer = null; } });
  card.addEventListener("focusin", () => { if (timer) { clearTimeout(timer); timer = null; } });
  card.addEventListener("mouseleave", () => armTimer(1800));
  card.addEventListener("focusout", () => armTimer(1800));

  host.appendChild(card);
  requestAnimationFrame(() => card.classList.add("is-visible"));
  armTimer(tone === "error" ? 4500 : 3000);
}

function clearPrintScopeClasses() {
  document.body.classList.remove("print-review-kit", "print-portfolio");
  if (activePrintCleanupTimer) {
    clearTimeout(activePrintCleanupTimer);
    activePrintCleanupTimer = null;
  }
}

function printScoped(scope) {
  clearPrintScopeClasses();
  if (scope === "review-kit") document.body.classList.add("print-review-kit");
  else if (scope === "portfolio") document.body.classList.add("print-portfolio");
  const cleanup = () => clearPrintScopeClasses();
  window.addEventListener("afterprint", cleanup, { once: true });
  activePrintCleanupTimer = setTimeout(cleanup, 15000);
  window.print();
}

function formatApiErr(err) {
  if (!err) return { message: "请求失败", requestId: null };
  if (err instanceof API.ApiError) {
    return { message: err.userMessage || err.message, requestId: err.requestId || null };
  }
  return { message: err.message || "网络请求失败", requestId: null };
}

function toEditorLang(lang) {
  return lang === "python3" ? "python" : lang;
}

function toApiLang(lang) {
  return lang === "python" ? "python3" : lang;
}

function checkIdeLanguage(lang) {
  if (state.live.languages.includes(toApiLang(lang))) return true;
  showToast("该语言未启用，请选择已启用的语言。", "error");
  return false;
}

// ─── Real Data Normalizers & View-Model Helpers ──────────────────────────
function normalizeLiveProblemSummary(p) {
  const pid = p.problem_id || p.id;
  // Strictly public-practice submissions count toward public problem solved/attempted status.
  const mySubs = state.live.submissions.filter(
    (s) => s.problemId === pid && (s.rawContext || "public") === "public"
  );
  let status = "NONE";
  if (mySubs.some((s) => s.verdict === "AC")) status = "AC";
  else if (mySubs.some((s) => s.verdict !== "NONE" && s.verdict !== "SYS")) status = "WA";
  const rawStatement = typeof p.statement === "string"
    ? p.statement
    : Array.isArray(p.statement)
    ? p.statement.join("\n\n")
    : "";
  return {
    id: pid,
    version: p.revision || "v1",
    title: p.title || pid,
    difficulty: DIFFICULTIES[p.difficulty] ? p.difficulty : "unrated",
    tags: Array.isArray(p.tags) ? p.tags : [],
    status,
    submissionCount: Number(p.submission_count ?? 0),
    acceptedCount: Number(p.accepted_count ?? 0),
    timeLimitMs: p.limits?.time_ms ?? 1000,
    languageTimeMs: p.language_time_ms,
    memoryLimitMb: p.limits?.memory_mib ?? 256,
    ioMode: p.io_mode || "stdio",
    ioFilename: p.io_filename || null,
    answerOnly: Boolean(p.answer_only),
    rawStatement: rawStatement || "暂无题面说明。",
    statement: rawStatement
      ? rawStatement.split(/\n{2,}/).map((s) => s.trim()).filter(Boolean)
      : ["暂无题面说明。"],
    samples: Array.isArray(p.samples)
      ? p.samples.map((s, idx) => ({
          id: s.id || `sample-${idx + 1}`,
          input: s.input ?? "",
          expected: s.expected ?? "",
        }))
      : [],
    starterPython: "# 在此编写 Python 3 代码\n",
    starterCpp: "#include <iostream>\nusing namespace std;\n\nint main() {\n    ios::sync_with_stdio(false);\n    cin.tie(nullptr);\n    return 0;\n}\n",
    starterC11: "#include <stdio.h>\n\nint main(void) {\n    return 0;\n}\n",
    starterJava: "import java.util.*;\n\npublic class Main {\n    public static void main(String[] args) {\n        Scanner sc = new Scanner(System.in);\n    }\n}\n",
    starterRust: "use std::io::{self, Read};\n\nfn main() {\n    let mut input = String::new();\n    io::stdin().read_to_string(&mut input).unwrap();\n}\n",
    starterGo: "package main\n\nimport (\n\t\"bufio\"\n\t\"fmt\"\n\t\"os\"\n)\n\nfunc main() {\n\tin := bufio.NewReader(os.Stdin)\n\t_ = in\n\t_ = fmt.Println\n}\n",
    starterNodejs: "const fs = require('fs');\nconst input = fs.readFileSync(0, 'utf8').trim();\n",
  };
}

function normalizeLiveSubmission(s) {
  const verdict = s.state === "queued"
    ? "QUEUED"
    : s.state === "running"
    ? "RUNNING"
    : s.state === "submitted"
    ? "SUBMITTED"
    : s.state === "finished"
    ? API.mapBackendVerdict(s.result, s.score_basis_points)
    : "NONE";
  const ctxMap = { public: "公开练习", assignment: "班级作业", contest: "竞赛" };
  return {
    id: s.submission_id || s.id,
    problemId: s.problem_id || s.problemId,
    version: s.revision || "v1",
    rawContext: s.context || "public",
    contestId: s.contest_id || s.contestId || null,
    context: ctxMap[s.context] || s.context || "公开练习",
    language: formatLangLabel(s.language),
    rawLanguage: s.language || "python3",
    state: s.state || "finished",
    rawResult: s.result,
    verdict,
    score: API.formatBasisPoints(s.score_basis_points),
    scoreBasisPoints: s.score_basis_points ?? null,
    receivedAt: s.received_at ? API.formatUnixTime(s.received_at, { includeYear: true, includeSeconds: true }) : "—",
    note: s.state === "queued"
      ? "排队中…"
      : s.state === "running"
      ? "沙箱评测中…"
      : s.state === "submitted"
      ? "已提交（赛后统一公布成绩）"
      : API.formatBackendVerdictLabel(s.result),
  };
}

function normalizeLiveContest(c) {
  const nowSec = Math.floor(Date.now() / 1000);
  const startsAt = c.starts_at ?? 0;
  const endsAt = c.ends_at ?? 0;
  const freezeAt = c.freeze_at ?? null;
  const fmt = c.rules?.format || c.format || "ACM";
  let status = "upcoming";
  let statusLabel = "报名中";
  if (nowSec >= endsAt && endsAt > 0) {
    status = "ended";
    statusLabel = "已结束";
  } else if (nowSec >= startsAt && startsAt > 0) {
    if (((freezeAt && nowSec >= freezeAt) || fmt === "OI") && !c.unfrozen) {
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
    format: fmt,
    teamSizeMax: Number(c.team_size_max) || 1,
    allowHacks: Boolean(c.allow_hacks),
    autoUnfreeze: c.auto_unfreeze !== false,
    oiHidden: Boolean(c.oi_hidden),
    canReplay: Boolean(c.can_replay),
    myTeamId: c.my_team_id || null,
    visibility: c.eligibility?.kind === "restricted"
      ? "受限报名"
      : c.eligibility?.kind === "open"
      ? "公开报名"
      : c.spectator_scoreboard
      ? "允许旁观"
      : "赛内可见",
    status,
    statusLabel,
    startsAt,
    freezeAt,
    endsAt,
    startTime: startsAt ? API.formatUnixTime(startsAt, { includeSeconds: true }) : "—",
    freezeTime: freezeAt ? API.formatUnixTime(freezeAt, { includeSeconds: true }) : "—",
    endTime: endsAt ? API.formatUnixTime(endsAt, { includeSeconds: true }) : "—",
    penaltyMinutes: c.rules?.penalty_minutes_per_wrong_before_first_ac ?? 20,
    isRegistered: Boolean(c.registered),
    registrationOpen: Boolean(c.registration_open),
    registrationEligible: Boolean(c.registration_eligible),
    isOrganizer: Boolean(c.organizer),
    unfrozen: Boolean(c.unfrozen),
    frozen: Boolean(c.frozen || status === "frozen"),
    canUnfreeze: Boolean(c.can_unfreeze || (c.organizer && (freezeAt || fmt === "OI") && !c.unfrozen && endsAt > 0 && nowSec >= endsAt)),
  };
}

function getViewer() {
  const v = state.live.viewer;
  if (!v) {
    return {
      id: "guest",
      username: "未登录",
      handle: "guest",
      initials: "访",
      classLabel: "",
      publicSolved: 0,
      practiceScore: 0,
      contestRating: null,
      contestMaxRating: null,
      contestsRated: 0,
      contestLastDelta: null,
      canSubmit: false,
      hasClassroom: false,
      isTeacher: false,
    };
  }
  const isTeacher = v.role === "teacher";
  const hasClassroom = state.live.entries.includes("classroom");
  const solved = state.live.profile?.public_solved ?? 0;
  const practiceScore = state.live.profile?.practice_score ?? 0;
  const myContest = state.live.myContestRating;
  const contestRating = myContest?.rating ?? state.live.profile?.contest_rating ?? null;
  const contestMaxRating = myContest?.max_rating ?? state.live.profile?.contest_max_rating ?? null;
  const contestsRated = myContest?.contests_rated ?? state.live.profile?.contests_rated ?? 0;
  const contestLastDelta = myContest?.last_delta ?? state.live.profile?.contest_last_delta ?? null;
  const firstCls = state.live.classes[0];
  return {
    id: isTeacher ? "teacher" : "student",
    username: v.id,
    handle: v.id,
    initials: String(v.id || "U").slice(0, 1).toUpperCase(),
    classLabel: firstCls ? `${firstCls.academic_year} ${firstCls.grade}年级 ${firstCls.label}班` : "",
    publicSolved: solved,
    practiceScore,
    contestRating,
    contestMaxRating,
    contestsRated,
    contestLastDelta,
    canSubmit: true,
    hasClassroom,
    isTeacher,
  };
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

function getProblem(id) {
  if (!id) return state.live.problems[0] || null;
  const detailKey = getIdeDetailCacheKey(id);
  if (state.live.problemDetails[detailKey]) return state.live.problemDetails[detailKey];
  if (state.live.problemDetails[`public:${id}`]) return state.live.problemDetails[`public:${id}`];
  return state.live.problems.find((p) => p.id === id) || null;
}

function getContest(id) {
  if (state.live.contestDetail && state.live.contestDetail.id === id) return state.live.contestDetail;
  return state.live.contests.find((c) => c.id === id) || state.live.contests[0] || null;
}

function getSortedLearners() {
  return (state.live.rankings || []).map((entry, idx) => ({
    id: `rank-${idx + 1}`,
    name: entry.display_name || `用户 #${entry.rank ?? idx + 1}`,
    handle: entry.display_name || `rank-${entry.rank ?? idx + 1}`,
    score: entry.score ?? 0,
    publicSolved: entry.solved ?? 0,
    rank: entry.rank ?? idx + 1,
    level: resolveUserLevel(entry.score ?? 0),
  }));
}

function getSortedContestPlayers() {
  return (state.live.contestRankings || []).map((entry, idx) => ({
    id: `crank-${idx + 1}`,
    name: entry.display_name || `选手 #${entry.rank ?? idx + 1}`,
    handle: entry.display_name || `crank-${entry.rank ?? idx + 1}`,
    rank: entry.rank ?? idx + 1,
    rating: entry.rating ?? 1500,
    maxRating: entry.max_rating ?? entry.rating ?? 1500,
    contestsRated: entry.contests_rated ?? 0,
    lastDelta: entry.last_delta ?? 0,
    tier: resolveContestTier(entry.rating ?? 1500),
  }));
}

function getCatalogDiffCounts() {
  if (state.live.catalogDiffCounts) return state.live.catalogDiffCounts;
  const counts = Object.fromEntries(DIFF_ORDER.map((k) => [k, 0]));
  for (const p of state.live.problems) {
    if (counts[p.difficulty] !== undefined) counts[p.difficulty] += 1;
  }
  return counts;
}

function getCatalogTotal() {
  return state.live.catalogTotal || state.live.problems.length;
}

function getKnownTags() {
  const set = new Set(state.live.knownTags || []);
  for (const p of state.live.problems) {
    for (const t of p.tags || []) set.add(t);
  }
  return Array.from(set);
}

function getStarterFor(problem, editorLang) {
  if (!problem) return "";
  if (problem.answerOnly) return "";
  const apiLang = toApiLang(editorLang);
  const userDefault = (state.live.codeTemplates || []).find(
    (t) => t.language === apiLang && t.is_default
  );
  if (userDefault?.source) return userDefault.source;
  if (editorLang === "cpp" || editorLang === "cpp20") return problem.starterCpp || "";
  if (editorLang === "c11") return problem.starterC11 || "";
  if (editorLang === "java") return problem.starterJava || "";
  if (editorLang === "rust") return problem.starterRust || "";
  if (editorLang === "go") return problem.starterGo || "";
  if (editorLang === "nodejs") return problem.starterNodejs || "";
  return tr(problem.starterPython || "");
}

const LOCAL_DRAFTS_STORAGE_KEY = "codenexus_v2_local_drafts_v1";
const draftWrites = new Map();
let draftReadVersion = 0;
let templateReadVersion = 0;
let ideTemplateSave = null;
let fileImportVersion = 0;

function resetIdeDraftState() {
  draftReadVersion++;
  fileImportVersion++;
  ideTemplateSave = null;
  state.ideTemplateSaveOpen = false;
  state.live.draftSyncStatus = "idle";
  state.live.cloudDraftConflict = null;
}

function currentIdeKey() {
  if (state.view !== "ide") return null;
  return getCodeDraftKey(state.problemId, toEditorLang(state.language));
}

function getCurrentDraftScopeKey() {
  if (state.ideContext === "contest" && state.activeContestId) {
    return `contest:${state.activeContestId}`;
  }
  if (state.ideContext === "assignment" && state.live.ideClassId && state.live.ideAssignmentId) {
    return `assignment:${state.live.ideClassId}:${state.live.ideAssignmentId}`;
  }
  return "public";
}

function getCodeDraftKey(problemId, editorLang, scopeKey = getCurrentDraftScopeKey()) {
  return `${scopeKey}:${problemId}:${editorLang}`;
}

function getLocalDraftOwnerPrefix() {
  return state.live.viewer?.id || "guest";
}

function clearLocalDraftsForAccount(accountId) {
  try {
    const raw = localStorage.getItem(LOCAL_DRAFTS_STORAGE_KEY);
    if (!raw) return;
    const map = JSON.parse(raw);
    if (!map || typeof map !== "object") return;
    const targetPrefix = `${accountId || "guest"}:`;
    let changed = false;
    for (const k of Object.keys(map)) {
      if (k.startsWith(targetPrefix) || k.startsWith("guest:") || k.startsWith("public:") || k.startsWith("assignment:") || k.startsWith("contest:")) {
        delete map[k];
        changed = true;
      }
    }
    if (changed) {
      if (Object.keys(map).length === 0) localStorage.removeItem(LOCAL_DRAFTS_STORAGE_KEY);
      else localStorage.setItem(LOCAL_DRAFTS_STORAGE_KEY, JSON.stringify(map));
    }
  } catch {
    // ignore storage errors
  }
}

function readLocalDraftRecord(scopeKey, problemId, apiLang) {
  try {
    const raw = localStorage.getItem(LOCAL_DRAFTS_STORAGE_KEY);
    if (!raw) return null;
    const map = JSON.parse(raw);
    const owner = getLocalDraftOwnerPrefix();
    const rec = map?.[`${owner}:${scopeKey}:${problemId}:${apiLang}`];
    if (rec && typeof rec.source === "string") return rec;
  } catch {
    // ignore storage errors
  }
  return null;
}

function writeLocalDraftRecord(scopeKey, problemId, apiLang, source) {
  try {
    const raw = localStorage.getItem(LOCAL_DRAFTS_STORAGE_KEY);
    const map = raw ? JSON.parse(raw) : {};
    const owner = getLocalDraftOwnerPrefix();
    const k = `${owner}:${scopeKey}:${problemId}:${apiLang}`;
    map[k] = { source: String(source), updatedAt: Math.floor(Date.now() / 1000) };
    const entries = Object.entries(map);
    if (entries.length > 80) {
      entries.sort((a, b) => (b[1]?.updatedAt || 0) - (a[1]?.updatedAt || 0));
      const trimmed = Object.fromEntries(entries.slice(0, 80));
      localStorage.setItem(LOCAL_DRAFTS_STORAGE_KEY, JSON.stringify(trimmed));
    } else {
      localStorage.setItem(LOCAL_DRAFTS_STORAGE_KEY, JSON.stringify(map));
    }
  } catch {
    // ignore storage quota errors
  }
}

function refreshIdeEditorBarOnly() {
  const editorBar = document.getElementById("ide-editor-bar");
  const tplSlot = document.getElementById("ide-template-bar-slot");
  if (!editorBar && !tplSlot) return;
  const vm = getIdeViewModel();
  if (editorBar) {
    editorBar.innerHTML = renderIdeEditorBarInner(state, vm, viewCtx);
    translateDomTree(editorBar);
  }
  if (tplSlot) {
    tplSlot.innerHTML = state.ideTemplateSaveOpen && vm.viewer.canSubmit && vm.problem
      ? `
        <form id="form-ide-save-template" class="tpl-inline-bar" novalidate>
          <input id="ide-tpl-name" class="field-input" type="text" value="${escapeHtml(state.ideTemplateName || "")}" placeholder="输入模板名称（如 快读模板）" required>
          <label class="check-row">
            <input id="ide-tpl-default" type="checkbox" ${state.ideTemplateDefault ? "checked" : ""}>
            <span>设为该语言默认模板</span>
          </label>
          <button class="btn btn--primary btn--sm" type="submit">保存模板</button>
          <button class="btn btn--quiet btn--sm" type="button" data-action="toggle-ide-template-save">取消</button>
        </form>
      `
      : "";
    translateDomTree(tplSlot);
  }
}

// Autosave can finish between pointerdown and click on Run or Submit.
// Keep the buttons and the active template form mounted throughout the save.
function refreshIdeDraftStatus() {
  const status = document.getElementById("ide-draft-status");
  if (!status) return;
  status.innerHTML = renderIdeDraftStatus(state);
  translateDomTree(status);
}

function scheduleCloudDraftSync(problemId, editorLang, source, delay = 2000) {
  const apiLang = toApiLang(editorLang);
  const scopeKey = getCurrentDraftScopeKey();
  const key = getCodeDraftKey(problemId, editorLang, scopeKey);
  const owner = getLocalDraftOwnerPrefix();
  draftReadVersion++;
  fileImportVersion++;
  writeLocalDraftRecord(scopeKey, problemId, apiLang, source);
  state.live.cloudDraftConflict = null;
  state.live.draftSyncStatus = "dirty";
  refreshIdeDraftStatus();
  if (!state.live.viewer) return;

  // Debounce per draft and serialize PUTs so an older write cannot land last.
  const previous = draftWrites.get(key);
  clearTimeout(previous?.timer);
  const write = { pending: previous?.pending };
  draftWrites.set(key, write);
  const latest = () => draftWrites.get(key) === write && owner === getLocalDraftOwnerPrefix();
  function setStatus(status) {
    if (latest() && currentIdeKey() === key) {
      state.live.draftSyncStatus = status;
      refreshIdeDraftStatus();
    }
  }
  write.timer = setTimeout(async () => {
    await write.pending;
    if (!latest()) return;
    setStatus("syncing");
    try {
      write.pending = API.upsertCodeDraft({
        scope_key: scopeKey, problem_id: problemId, language: apiLang, source,
      }).catch((error) => {
        if (latest() && currentIdeKey() === key) showToast(formatApiErr(error).message, "error");
        return null;
      });
      const saved = await write.pending;
      setStatus(saved ? "synced" : "save-error");
    } finally {
      if (latest()) draftWrites.delete(key);
    }
  }, delay);
}

async function loadCloudDraftForCurrentIde() {
  const problem = getProblem(state.problemId);
  if (!problem) return;
  const editorLang = toEditorLang(state.language);
  const apiLang = toApiLang(editorLang);
  const scopeKey = getCurrentDraftScopeKey();
  const key = getCodeDraftKey(problem.id, editorLang, scopeKey);
  if (currentIdeKey() !== key) return;
  const version = ++draftReadVersion;
  const owner = getLocalDraftOwnerPrefix();
  const current = () => version === draftReadVersion && currentIdeKey() === key && owner === getLocalDraftOwnerPrefix();
  state.live.cloudDraftConflict = null;

  // Hydrate from localStorage first if in-memory draft is empty
  const localRec = readLocalDraftRecord(scopeKey, problem.id, apiLang);
  if (state.codeDrafts[key] === undefined && localRec?.source !== undefined) {
    state.codeDrafts[key] = localRec.source;
    if (ideEditor && ideMountedKey === key) {
      ideEditor.setValue(localRec.source);
    }
  }

  const hasLocal = state.codeDrafts[key] !== undefined;
  state.live.draftSyncStatus = hasLocal ? "dirty" : "idle";
  refreshIdeDraftStatus();
  if (!state.live.viewer || draftWrites.has(key)) return;
  try {
    const res = await API.listCodeDrafts({
      scope_key: scopeKey,
      problem_id: problem.id,
      language: apiLang,
    });
    if (!current()) return;
    const cloud = res.drafts[0];
    if (cloud && (cloud.scope_key !== scopeKey || cloud.problem_id !== problem.id || cloud.language !== apiLang)) {
      throw new Error("草稿与当前题目或语言不匹配");
    }
    if (!cloud) {
      if (hasLocal) {
        state.live.draftSyncStatus = "unsynced";
        refreshIdeDraftStatus();
      }
      return;
    }
    const currentVal = state.codeDrafts[key];
    if (currentVal === undefined) {
      state.codeDrafts[key] = cloud.source;
      writeLocalDraftRecord(scopeKey, problem.id, apiLang, cloud.source);
      state.live.draftSyncStatus = "synced";
      if (ideEditor && ideMountedKey === key) {
        ideEditor.setValue(cloud.source);
      }
      refreshIdeDraftStatus();
    } else if (currentVal === cloud.source) {
      state.live.draftSyncStatus = "synced";
      refreshIdeDraftStatus();
    } else {
      state.live.cloudDraftConflict = {
        problemId: problem.id,
        editorLang,
        scopeKey,
        apiLang,
        source: cloud.source,
        updatedAt: cloud.updated_at,
      };
      refreshIdeDraftStatus();
    }
  } catch {
    if (!current()) return;
    state.live.draftSyncStatus = "load-error";
    refreshIdeDraftStatus();
  }
}

async function loadLiveWrongBook(filter = state.wrongBookFilter || "all") {
  if (!state.live.backendOnline || !state.live.viewer) return;
  try {
    const res = await API.listWrongBook(filter);
    state.live.wrongBook = res;
    state.live.wrongBookError = null;
  } catch (err) {
    state.live.wrongBookError = formatApiErr(err);
  }
}

async function loadLiveCodeTemplates() {
  if (!state.live.viewer) return;
  const version = ++templateReadVersion;
  const owner = getLocalDraftOwnerPrefix();
  const current = () => version === templateReadVersion && owner === getLocalDraftOwnerPrefix();
  try {
    const res = await API.listCodeTemplates();
    if (!current()) return;
    state.live.codeTemplates = res.templates;
    state.live.templateLoadFailed = false;
    const key = currentIdeKey();
    if (key && ideMountedKey === key && state.codeDrafts[key] === undefined) {
      ideEditor.setValue(getCodeFor(getProblem(state.problemId), state.language));
    }
  } catch {
    if (current()) state.live.templateLoadFailed = true;
  }
}

async function loadLiveMastery() {
  if (!state.live.backendOnline || !state.live.viewer) return;
  try {
    state.live.mastery = await API.getKnowledgeMastery();
    state.live.masteryError = null;
  } catch (err) {
    state.live.masteryError = formatApiErr(err);
  }
}

async function loadLiveRecommendations({ silent = false } = {}) {
  if (!state.live.backendOnline || !state.live.viewer) return;
  try {
    state.live.recommendations = await API.getMyRecommendations({ limit: 5 });
    if (!silent) render();
  } catch {
    // ignore recommendations fetch failures
  }
}

async function loadLiveProblemVariants(problemId) {
  if (!state.live.backendOnline || !state.live.viewer || !problemId) return;
  state.live.problemVariantsBusy = true;
  state.live.problemVariantsError = null;
  render();
  try {
    state.live.problemVariants = await API.getProblemVariants(problemId, { limit: 5 });
  } catch (err) {
    state.live.problemVariantsError = formatApiErr(err);
  } finally {
    state.live.problemVariantsBusy = false;
    render();
  }
}

async function loadLiveGrowthPortfolio(userId) {
  if (!state.live.backendOnline || !state.live.viewer || !userId) return;
  state.live.growthPortfolioLoading = true;
  state.live.growthPortfolioError = null;
  render();
  try {
    state.live.growthPortfolio = await API.getUserGrowthPortfolio(userId);
  } catch (err) {
    state.live.growthPortfolioError = formatApiErr(err);
  } finally {
    state.live.growthPortfolioLoading = false;
    render();
  }
}

async function loadLiveNotifications() {
  if (!state.live.backendOnline || !state.live.viewer) return;
  try {
    state.live.notifications = await API.listNotifications({ limit: 50 });
    state.live.notifError = null;
  } catch (err) {
    state.live.notifError = formatApiErr(err);
  }
}

async function loadLiveDirectMessages(peer = state.dmPeer) {
  if (!state.live.backendOnline || !state.live.viewer) return;
  try {
    const res = await API.listDirectMessages({ peer: peer || undefined, limit: 60 });
    state.live.directMessages = res;
    state.live.dmError = null;
    if (!state.dmPeer && res?.peers?.length > 0) {
      state.dmPeer = res.peers[0].peer_id;
      const thread = await API.listDirectMessages({ peer: state.dmPeer, limit: 60 }).catch(() => null);
      if (thread) state.live.directMessages = thread;
    }
    if (state.dmPeer) {
      await API.markDirectMessagesRead(state.dmPeer).catch(() => {});
    }
  } catch (err) {
    state.live.dmError = formatApiErr(err);
  }
}

async function loadLiveScopedAnnouncements() {
  if (!state.live.backendOnline || !state.live.viewer) return;
  try {
    const res = await API.listScopedAnnouncements(false);
    state.live.scopedAnnouncements = res?.announcements || [];
  } catch {
    state.live.scopedAnnouncements = [];
  }
}

async function loadLiveStudyGroups() {
  if (!state.live.backendOnline || !state.live.viewer) return;
  try {
    const res = await API.listStudyGroups();
    state.live.studyGroups = res?.groups || [];
    state.live.groupsError = null;
    if (state.live.studyGroups.length > 0 && !state.live.studyGroups.some((g) => g.group_id === state.activeGroupId)) {
      state.activeGroupId = state.live.studyGroups[0].group_id;
    }
    if (state.activeGroupId) {
      await loadLiveStudyGroupDetail(state.activeGroupId);
    } else {
      state.live.activeGroupDetail = null;
    }
  } catch (err) {
    state.live.groupsError = formatApiErr(err);
  }
}

async function loadLiveStudyGroupDetail(groupId) {
  if (!state.live.backendOnline || !state.live.viewer || !groupId) {
    state.live.activeGroupDetail = null;
    return;
  }
  try {
    state.live.activeGroupDetail = await API.getStudyGroupDetail(groupId);
  } catch {
    state.live.activeGroupDetail = null;
  }
}

async function loadLiveFollowingAndFeed() {
  if (!state.live.backendOnline || !state.live.viewer) return;
  let feedErr = null;
  const [fRes, feedRes] = await Promise.all([
    API.listFollowing().catch((err) => {
      feedErr = feedErr || err;
      return { following: [] };
    }),
    API.getFollowingFeed(40).catch((err) => {
      feedErr = feedErr || err;
      return { items: [] };
    }),
  ]);
  state.live.followingUsers = fRes?.following || [];
  state.live.followingFeed = feedRes?.items || [];
  state.live.communityFeedError = feedErr ? formatApiErr(feedErr) : null;
}

async function loadLiveModerationReports(status = state.moderationFilter || "open") {
  if (!state.live.backendOnline || state.live.viewer?.role !== "teacher") return;
  try {
    const res = await API.listModerationReports(status);
    state.live.moderationReports = res?.reports || [];
    state.live.moderationError = null;
  } catch (err) {
    state.live.moderationError = formatApiErr(err);
  }
}

async function runSubmissionDiff(scope, leftId, rightId) {
  if (!leftId || !rightId || leftId === rightId) {
    state.subDiff = {
      ...state.subDiff,
      scope,
      leftId,
      rightId,
      busy: false,
      error: { message: "请选择两条不同的提交记录进行对比。", requestId: null },
      result: null,
    };
    render();
    return;
  }
  state.subDiff = {
    ...state.subDiff,
    scope,
    leftId,
    rightId,
    busy: true,
    error: null,
  };
  render();
  try {
    const [leftRes, rightRes] = await Promise.all([
      API.getSubmissionSource(leftId),
      API.getSubmissionSource(rightId),
    ]);
    const diff = computeLineDiff(leftRes?.source || "", rightRes?.source || "");
    state.subDiff = {
      ...state.subDiff,
      scope,
      leftId,
      rightId,
      busy: false,
      error: null,
      result: diff,
    };
  } catch (err) {
    state.subDiff = {
      ...state.subDiff,
      scope,
      leftId,
      rightId,
      busy: false,
      error: formatApiErr(err),
      result: null,
    };
  }
  render();
}

function getCodeFor(problem, lang) {
  if (!problem) return "";
  const editorLang = toEditorLang(lang);
  const key = getCodeDraftKey(problem.id, editorLang);
  if (state.codeDrafts[key] !== undefined) return state.codeDrafts[key];
  return getStarterFor(problem, editorLang);
}

function getIdeViewModel() {
  const viewer = getViewer();
  const problem = getProblem(state.problemId);
  const detailKey = getIdeDetailCacheKey(problem?.id || state.problemId);
  const isAssignment = state.ideContext === "assignment" && viewer.hasClassroom;
  const isContest = state.ideContext === "contest";
  const activeContest = getContest(state.activeContestId);
  const problemSubs = problem
    ? state.live.submissions.filter((s) => {
        if (s.problemId !== problem.id) return false;
        if (isContest && state.activeContestId) {
          return s.rawContext === "contest" && (!s.contestId || s.contestId === state.activeContestId);
        }
        return true;
      })
    : [];
  const rawActive = state.live.activeSubmission;
  const scopedActive = rawActive && (!problem || rawActive.problemId === problem.id) ? rawActive : null;
  const activeJudge = scopedActive || problemSubs[0] || null;
  const timeLimitMs = problem?.languageTimeMs?.[toApiLang(state.language)] ?? problem?.timeLimitMs;
  return { viewer, problem, detailKey, problemSubs, activeJudge, isAssignment, isContest, activeContest, timeLimitMs };
}

function getProblemTitle(pid) {
  if (!pid) return "";
  const detail = state.live.problemDetails[`public:${pid}`];
  if (detail && detail.title && detail.title !== pid) return detail.title;
  const listed = state.live.problems.find((p) => p.id === pid);
  if (listed && listed.title && listed.title !== pid) return listed.title;
  const fav = state.live.favorites.find((f) => f.id === pid);
  if (fav && fav.title && fav.title !== pid) return fav.title;
  return "";
}

const viewCtx = {
  getViewer,
  getContest,
  getSortedLearners,
  getSortedContestPlayers,
  getCatalogDiffCounts,
  getCatalogTotal,
  getKnownTags,
  getProblemTitle,
  toApiLang,
};

// ─── Backend Synchronization Engine ──────────────────────────────────────
function applyBootstrap(bs) {
  state.live.backendOnline = true;
  state.live.viewer = bs?.viewer || null;
  state.live.entries = Array.isArray(bs?.entries) ? bs.entries : [];
  if (bs?.policy && typeof bs.policy === "object") {
    state.live.sitePolicy = {
      allowSelfRegistration: Boolean(bs.policy.allow_self_registration),
      guestPublicAccess: Boolean(bs.policy.guest_public_access),
    };
  }
  if (!state.live.sitePolicy.allowSelfRegistration && state.authTab === "register") {
    state.authTab = "login";
  }
  state.live.globalError = null;
}

function isGuestPortalLocked() {
  return !state.live.viewer && !state.live.sitePolicy?.guestPublicAccess;
}

function parseBatchAccountText(raw, defaultRole = "student") {
  const out = [];
  const lines = String(raw || "").split(/\r?\n/);
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i].trim();
    if (!line || line.startsWith("#")) continue;
    const parts = line.split(/[,\t]+/).map((s) => s.trim());
    const id = parts[0] || "";
    if (!id) continue;
    if (i === 0 && /^(id|account|account_id|student_id|学号|账号)$/i.test(id)) continue;
    const password = parts[1] ? parts[1] : undefined;
    const role = parts[2] === "teacher" || parts[2] === "student" ? parts[2] : defaultRole;
    out.push({ id, password, role });
  }
  return out;
}

function generateReadablePassword(length = 12) {
  const alphabet = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
  const bytes = new Uint8Array(length);
  if (typeof crypto !== "undefined" && typeof crypto.getRandomValues === "function") {
    crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < length; i += 1) bytes[i] = Math.floor(Math.random() * 256);
  }
  let out = "";
  for (let i = 0; i < length; i += 1) {
    out += alphabet[bytes[i] % alphabet.length];
  }
  return out;
}

function formatCredentialsTsv(createdRows) {
  const header = "account_id\trole\tinitial_password";
  const lines = (createdRows || []).map((r) => `${r.id}\t${r.role}\t${r.initial_password}`);
  return [header, ...lines].join("\n");
}

function downloadCredentialsCsv(filename, createdRows) {
  const esc = (v) => {
    let s = String(v ?? "");
    if (/^[=+\-@\t\r]/.test(s)) s = `'${s}`;
    return `"${s.replace(/"/g, '""')}"`;
  };
  const header = "account_id,role,initial_password\r\n";
  const body = (createdRows || [])
    .map((r) => `${esc(r.id)},${esc(r.role)},${esc(r.initial_password)}`)
    .join("\r\n");
  const blob = new Blob([`\uFEFF${header}${body}\r\n`], { type: "text/csv;charset=utf-8;" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function clearLiveUserCaches() {
  abortActivePoll();
  if (liveProblemsController) {
    try { liveProblemsController.abort(); } catch {}
    liveProblemsController = null;
  }
  API.clearApiCache();
  clearMarkdownCache();
  destroyIdeEditor();

  state.live.profile = null;
  state.live.myActivity = [];
  state.live.virtualContest = null;
  state.live.plagiarismReport = null;
  state.live.plagiarismError = null;
  state.pwForm = { current: "", next: "", confirm: "", busy: false, error: null, notice: "" };
  state.ops.accounts = [];
  state.ops.announcements = [];
  state.ops.resetTargetId = "";
  state.live.submissions = [];
  state.live.submissionsNext = null;
  state.live.favorites = [];
  state.live.favoriteIds = new Set();
  state.live.problemDetails = {};
  state.live.ideClassId = null;
  state.live.ideAssignmentId = null;
  state.live.ideIsHomework = false;
  state.live.selectedSampleId = null;
  state.live.problemLists = [];
  state.live.problemListItems = {};
  state.live.listsError = null;
  state.live.listsNotice = "";
  state.live.legacyEntries = [];
  state.live.legacyNext = null;
  state.live.legacyError = null;
  state.live.rankingDisplayName = null;
  state.live.rankingPrefInput = "";
  state.live.rankingPrefNotice = "";
  state.live.myContestRating = null;
  state.live.classes = [];
  state.live.assignmentsByClass = {};
  state.live.assignmentReport = null;
  state.live.assignmentGrade = null;
  state.live.assignmentAnalysis = null;
  state.live.assignmentWorkflow = null;
  state.live.assignmentWorkflowAid = "";
  state.live.inspectorLearnerSubs = [];
  state.live.inspectorAnnotations = [];
  state.live.classTiers = [];
  state.live.classTiersClassId = "";
  state.live.classTiersDraft = {};
  state.live.classTiersBusy = false;
  state.live.classTiersNotice = "";
  state.live.classTiersError = null;
  state.workflowQuestionIdx = 0;
  state.annotationComposerLine = null;
  state.annotationDraft = "";
  state.workflowBusy = false;
  state.workflowNotice = "";
  state.workflowError = null;
  state.appealForm = { reason: "", busy: false, error: null, notice: "" };
  state.live.wrongBook = null;
  state.live.wrongBookBusy = false;
  state.live.wrongBookError = null;
  state.live.wrongBookNotice = "";
  state.live.codeTemplates = [];
  state.live.mastery = null;
  state.live.masteryError = null;
  state.live.draftSyncStatus = "idle";
  state.live.cloudDraftConflict = null;
  state.wrongBookFilter = "all";
  state.ideTemplateSaveOpen = false;
  state.ideTemplateName = "";
  state.ideTemplateDefault = false;
  state.templateForm = { id: null, language: "cpp", name: "", source: "", isDefault: false, busy: false, error: null, notice: "" };
  state.subDiff = { scope: "", leftId: "", rightId: "", mode: "unified", busy: false, error: null, result: null };
  state.live.notifications = null;
  state.live.notifError = null;
  state.live.directMessages = null;
  state.live.dmBusy = false;
  state.live.dmError = null;
  state.live.scopedAnnouncements = [];
  state.live.studyGroups = [];
  state.live.activeGroupDetail = null;
  state.live.groupsError = null;
  state.live.groupsNotice = "";
  state.live.followingUsers = [];
  state.live.followingFeed = [];
  state.live.communityFeedError = null;
  state.live.publicUserFollow = null;
  state.live.moderationReports = [];
  state.live.moderationBusy = false;
  state.live.moderationError = null;
  state.live.moderationNotice = "";
  state.dmPeer = "";
  state.dmNewPeer = "";
  state.dmDraft = "";
  state.activeGroupId = "";
  state.reportDiscId = 0;
  state.scopedAnnForm = { busy: false, error: null, notice: "" };
  resetIdeDraftState();
  templateReadVersion++;
  state.live.templateLoadFailed = false;
  for (const write of draftWrites.values()) clearTimeout(write.timer);
  draftWrites.clear();
  stopReplayTimer();
  state.live.contests = [];
  state.live.contestsNext = null;
  state.live.contestDetail = null;
  state.live.contestRoomNotice = "";
  state.ideContext = "public";
  state.live.contestProblems = [];
  state.live.contestScoreboard = null;
  state.live.contestTeams = null;
  state.live.contestReplay = null;
  state.live.contestReplayError = null;
  state.live.contestHacks = [];
  state.live.contestHackTargets = [];
  state.live.contestAppeals = [];
  state.live.contestRejudgeBusy = false;
  state.live.contestClarifications = [];
  state.live.contestInvitations = [];
  state.live.invitationsError = null;
  state.live.contestRoomError = null;
  state.live.apiKeys = [];
  state.live.apiKeyAudit = [];
  state.live.apiKeyCreated = null;
  state.live.problemNotice = "";
  state.live.reportDiscError = null;
  state.live.teacherProblems = [];
  state.live.revisionsByProblem = {};
  state.live.errorClusters = null;
  state.live.errorClustersBusy = false;
  state.live.errorClustersError = null;
  state.live.reviewKit = null;
  state.live.reviewKitBusy = false;
  state.live.reviewKitNotice = "";
  state.live.recommendations = null;
  state.live.problemVariants = null;
  state.live.problemVariantsBusy = false;
  state.live.problemVariantsError = null;
  state.live.teacherVariants = null;
  state.live.teacherVariantsBusy = false;
  state.live.teacherVariantsError = null;
  state.live.teacherVariantsNotice = "";
  state.live.growthPortfolio = null;
  state.live.growthPortfolioLoading = false;
  state.live.growthPortfolioError = null;
  state.live.authorNotice = "";
  state.live.authorError = null;
  state.live.sampleRunResult = null;
  state.live.sampleRunError = null;
  state.live.activeSubmission = null;
  state.live.pendingSubmit = null;

  state.codeDrafts = {};
  state.isJudging = false;
  state.inspectedCell = null;
  state.highlightedEvidenceId = null;
  state.authPassword = "";
  state.ops.sub = null;
  state.ops.lookupError = null;
  state.ops.rejudgeSubId = "";
  state.ops.rejudgeRes = null;
  state.ops.rejudgeError = null;
  state.ops.corrRes = null;
  state.ops.corrError = null;
  state.analysisQuestionIdx = 0;
  state.rosterForm.snapshot = null;
  state.rosterForm.notice = "";
  state.rosterForm.error = null;
  state.problemImport.queue = [];
  state.problemImport.mdText = "";
  state.problemImport.notice = "";
  state.problemImport.error = null;
  state.problemImport.caseDropNotice = "";
  state.problemImport.caseDropWarnings = [];
  state.authorRefs = [{ language: "python3", source: "" }];
  state.authorSim.result = null;
  state.authorSim.leftOverride = "";
  state.authorSim.rightOverride = "";
  state.authorSim.error = null;
  state.problemForm.judgeSource = "";
  state.problemForm.hiddenCases = [{ input: "", expected: "" }];
}

async function hydrateLiveInitialData() {
  if (!state.live.backendOnline) return;
  if (isGuestPortalLocked()) return;
  const tasks = [
    API.getEnabledLanguages()
      .then((res) => {
        if (Array.isArray(res?.languages) && res.languages.length > 0) {
          state.live.languages = res.languages;
          if (!res.languages.includes(toApiLang(state.language))) {
            resetIdeDraftState();
            state.language = toEditorLang(res.languages[0]);
            if (state.view === "ide") {
              render();
              loadCloudDraftForCurrentIde();
            }
          }
        }
      })
      .catch(() => {}),
    API.listActiveAnnouncements()
      .then((res) => {
        state.live.announcements = res?.announcements || [];
      })
      .catch(() => {}),
    loadLiveProblems({ append: false, silent: true }),
    loadLiveRankings({ append: false, silent: true, skipPref: true }),
    loadLiveContestRankings({ append: false, silent: true }),
    loadLiveRecentFeed({ silent: true }),
  ];

  if (state.live.viewer) {
    tasks.push(
      API.getMyProfile()
        .then((p) => { state.live.profile = p; })
        .catch(() => {}),
      API.getMyContestRating()
        .then((r) => { state.live.myContestRating = r; })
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
        .catch(() => {}),
      loadLiveWrongBook("all"),
      loadLiveFollowingAndFeed(),
      loadLiveStudyGroups()
    );
    if (state.live.entries.includes("classroom")) {
      tasks.push(
        API.listMyClasses()
          .then((res) => {
            state.live.classes = res?.classes || [];
            if (!state.rosterForm.schoolId && state.live.classes[0]?.school_id) {
              state.rosterForm.schoolId = state.live.classes[0].school_id;
            }
            if (state.live.classes.length > 0 && !state.live.classes.some((c) => c.class_id === state.classroomId)) {
              state.classroomId = state.live.classes[0].class_id;
            }
            if (state.live.viewer?.role !== "teacher" && state.classroomId) {
              return loadLiveClassItems(state.classroomId);
            }
          })
          .catch(() => {})
      );
    }
    if (state.live.entries.includes("contests")) {
      tasks.push(loadLiveContests({ append: false, silent: true }));
    }
    tasks.push(loadLiveNotifications());
  }

  await Promise.all(tasks);
  if (state.live.problems.length > 0 && !state.problemId) {
    state.problemId = state.live.problems[0].id;
  }
}

function refreshLiveProblemStatuses() {
  const calcPublicStatus = (pid) => {
    const subs = state.live.submissions.filter(
      (s) => s.problemId === pid && (s.rawContext || "public") === "public"
    );
    if (subs.some((s) => s.verdict === "AC")) return "AC";
    if (subs.some((s) => s.verdict !== "NONE" && s.verdict !== "SYS")) return "WA";
    return "NONE";
  };
  for (const p of state.live.problems) {
    p.status = calcPublicStatus(p.id);
  }
  for (const key of Object.keys(state.live.problemDetails || {})) {
    const det = state.live.problemDetails[key];
    if (det && det.id && key.startsWith("public:")) {
      det.status = calcPublicStatus(det.id);
    }
  }
}

async function loadLiveProblems({ append = false, silent = false } = {}) {
  if (!state.live.backendOnline) return;
  if (isGuestPortalLocked()) return;
  if (!append && liveProblemsController) {
    try { liveProblemsController.abort(); } catch {}
  }
  const controller = !append && typeof AbortController === "function" ? new AbortController() : null;
  if (controller) liveProblemsController = controller;
  const reqOpts = controller ? { signal: controller.signal } : {};

  state.live.problemsLoading = true;
  state.live.problemsError = null;
  if (!silent) render();

  const isUnfiltered =
    state.difficulty === "all" &&
    state.tagFilter === "all" &&
    state.statusFilter === "all" &&
    !state.search.trim();

  const params = { limit: 25 };
  if (state.difficulty !== "all") params.difficulty = state.difficulty;
  if (state.tagFilter !== "all") params.tag = state.tagFilter;
  const q = state.search.trim();
  if (q) params.q = q;
  if (state.live.viewer && state.statusFilter !== "all") {
    if (state.statusFilter === "AC") params.progress = "solved";
    else if (state.statusFilter === "WA") params.progress = "attempted";
    else if (state.statusFilter === "NONE") params.progress = "unattempted";
  }
  if (append && state.live.problemsNext) {
    params.after = state.live.problemsNext;
  }

  try {
    const res = await API.listPublicProblems(params, reqOpts);
    if (controller?.signal.aborted) return;
    const items = (res?.problems || []).map(normalizeLiveProblemSummary);
    state.live.problems = append ? [...state.live.problems, ...items] : items;
    state.live.problemsNext = res?.next ?? null;

    if (isUnfiltered) {
      const counts = Object.fromEntries(DIFF_ORDER.map((k) => [k, 0]));
      const tagSet = new Set(state.live.knownTags);
      for (const p of state.live.problems) {
        if (counts[p.difficulty] !== undefined) counts[p.difficulty] += 1;
        for (const t of p.tags) tagSet.add(t);
      }
      state.live.catalogDiffCounts = counts;
      state.live.catalogTotal = state.live.problems.length;
      state.live.knownTags = Array.from(tagSet);
    }
    if (!append && state.live.viewer) {
      loadLiveRecommendations({ silent });
    }
  } catch (err) {
    if (err?.name === "AbortError") return;
    state.live.problemsError = formatApiErr(err);
  } finally {
    if (!controller || liveProblemsController === controller) {
      if (controller) liveProblemsController = null;
      state.live.problemsLoading = false;
      if (!silent) render();
    }
  }
}

async function loadLiveProblemDetail(problemId = state.problemId) {
  if (!state.live.backendOnline || !problemId) return;
  const cacheKey = getIdeDetailCacheKey(problemId);
  state.live.problemLoading = true;
  state.live.problemError = null;
  render();

  try {
    let raw;
    if (state.ideContext === "assignment" && state.live.ideClassId && state.live.ideAssignmentId) {
      raw = state.live.ideIsHomework
        ? await API.getHomeworkProblem(state.live.ideClassId, state.live.ideAssignmentId)
        : await API.getAssignmentProblem(state.live.ideClassId, state.live.ideAssignmentId);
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
    if (state.live.viewer && state.view === "ide" && state.problemId === problemId) {
      const tplPromise = (state.live.codeTemplates || []).length === 0
        ? loadLiveCodeTemplates()
        : Promise.resolve();
      tplPromise.then(() => {
        if (state.view === "ide" && state.problemId === problemId) {
          loadCloudDraftForCurrentIde();
        }
      });
    }
  } catch (err) {
    state.live.problemError = formatApiErr(err);
  } finally {
    state.live.problemLoading = false;
    render();
  }
}

async function loadLiveRankings({ append = false, silent = false, skipPref = false } = {}) {
  if (!state.live.backendOnline) return;
  state.live.rankingsLoading = true;
  state.live.rankingsError = null;
  if (!silent) render();

  try {
    const offset = append && state.live.rankingsNextOffset !== null ? state.live.rankingsNextOffset : 0;
    const res = await API.listPracticeRankings({ offset, limit: 50 });
    const entries = res?.entries || [];
    state.live.rankings = append ? [...state.live.rankings, ...entries] : entries;
    state.live.rankingsNextOffset = res?.next_offset ?? null;
    if (state.live.viewer && !skipPref && !append) {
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

async function loadLiveContestRankings({ append = false, silent = false } = {}) {
  if (!state.live.backendOnline) return;
  state.live.contestRankingsLoading = true;
  state.live.contestRankingsError = null;
  if (!silent) render();

  try {
    const offset = append && state.live.contestRankingsNextOffset !== null ? state.live.contestRankingsNextOffset : 0;
    const res = await API.listContestRankings({ offset, limit: 50 });
    const entries = res?.entries || [];
    state.live.contestRankings = append ? [...state.live.contestRankings, ...entries] : entries;
    state.live.contestRankingsNextOffset = res?.next_offset ?? null;
  } catch (err) {
    state.live.contestRankingsError = formatApiErr(err);
  } finally {
    state.live.contestRankingsLoading = false;
    if (!silent) render();
  }
}

async function loadLiveContests({ append = false, silent = false } = {}) {
  if (!state.live.backendOnline || !state.live.viewer) return;
  state.live.contestsLoading = true;
  state.live.contestsError = null;
  if (!silent) render();

  try {
    const params = { limit: 50 };
    if (append && state.live.contestsNext) params.after = state.live.contestsNext;
    const res = await API.listContests(params);
    const list = (res?.contests || []).map(normalizeLiveContest);
    state.live.contests = append ? [...state.live.contests, ...list] : list;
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

let replayIntervalId = null;

function stopReplayTimer() {
  if (replayIntervalId !== null) {
    clearInterval(replayIntervalId);
    replayIntervalId = null;
  }
  state.replayState.playing = false;
}

function startReplayTimer() {
  stopReplayTimer();
  const replay = state.live.contestReplay;
  if (!replay) return;
  const totalSec = Math.max(60, (replay.ends_at - replay.starts_at) || (replay.duration_minutes * 60));
  if (state.replayState.currentSec >= totalSec) {
    state.replayState.currentSec = 0;
    state.replayState.prevRankMap = null;
  }
  state.replayState.playing = true;
  replayIntervalId = setInterval(() => {
    const r = state.live.contestReplay;
    if (!r || state.view !== "contest-room" || state.contestTab !== "replay") {
      stopReplayTimer();
      return;
    }
    const maxS = Math.max(60, (r.ends_at - r.starts_at) || (r.duration_minutes * 60));
    const prevSnap = computeReplaySnapshot(r, state.replayState.currentSec, null);
    state.replayState.prevRankMap = prevSnap.rankMap;
    const step = Math.max(1, Number(state.replayState.speed) || 4) * 5;
    const nextSec = Math.min(maxS, state.replayState.currentSec + step);
    state.replayState.currentSec = nextSec;
    if (nextSec >= maxS) {
      stopReplayTimer();
    }
    render();
  }, 500);
}

async function loadLiveContestReplay(contestId = state.activeContestId) {
  if (!contestId || !state.live.backendOnline || !state.live.viewer) return;
  state.live.contestReplayError = null;
  try {
    const data = await API.getContestScoreboardReplay(contestId);
    state.live.contestReplay = data;
    state.replayState.currentSec = 0;
    state.replayState.prevRankMap = null;
    stopReplayTimer();
  } catch (err) {
    state.live.contestReplay = null;
    state.live.contestReplayError = formatApiErr(err);
  }
  render();
}

async function loadLiveContestHacks(contestId = state.activeContestId) {
  if (!contestId || !state.live.backendOnline || !state.live.viewer) return;
  const problemId = state.contestHackForm.problemFilter || "";
  const [hacksRes, targetsRes] = await Promise.all([
    API.listContestHacks(contestId).catch(() => ({ hacks: [] })),
    API.listHackableTargets(contestId, { problem_id: problemId }).catch(() => ({ targets: [] })),
  ]);
  state.live.contestHacks = hacksRes?.hacks || [];
  state.live.contestHackTargets = targetsRes?.targets || [];
  render();
}

async function loadLiveContestRoom(contestId = state.activeContestId) {
  if (!state.live.backendOnline || !state.live.viewer || !contestId) return;
  state.live.contestRoomError = null;
  stopReplayTimer();
  if (state.live.contestDetail && state.live.contestDetail.id !== contestId) {
    state.live.contestRoomNotice = "";
    state.live.contestReplay = null;
    state.live.contestReplayError = null;
  }
  render();
  try {
    const detailRaw = await API.getContest(contestId);
    const detail = normalizeLiveContest(detailRaw);
    const canListProblems = Boolean(detail.isRegistered || detail.isOrganizer || detail.status === "ended");
    const fetchVirtual = detail.status === "ended" && state.live.viewer?.role === "student";
    const [rulesRes, probsRes, sbRes, clarRes, virtRes, teamsRes, hacksRes, targetsRes, appealsRes] = await Promise.all([
      API.getContestRules(contestId).catch(() => null),
      canListProblems ? API.listContestProblems(contestId).catch(() => ({ problems: [] })) : Promise.resolve({ problems: [] }),
      API.getContestScoreboard(contestId).catch(() => null),
      API.listContestClarifications(contestId).catch(() => ({ clarifications: [] })),
      fetchVirtual ? API.getVirtualContest(contestId).catch(() => null) : Promise.resolve(null),
      detail.teamSizeMax > 1 ? API.listContestTeams(contestId).catch(() => null) : Promise.resolve(null),
      detail.allowHacks ? API.listContestHacks(contestId).catch(() => ({ hacks: [] })) : Promise.resolve({ hacks: [] }),
      detail.allowHacks ? API.listHackableTargets(contestId, { problem_id: state.contestHackForm.problemFilter || "" }).catch(() => ({ targets: [] })) : Promise.resolve({ targets: [] }),
      (detail.isOrganizer || detail.isRegistered) ? API.listContestAppeals(contestId).catch(() => ({ appeals: [] })) : Promise.resolve({ appeals: [] }),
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
    state.live.contestClarifications = clarRes?.clarifications || [];
    state.live.virtualContest = virtRes?.session ?? virtRes?.virtual ?? null;
    state.live.contestTeams = teamsRes;
    state.live.contestHacks = hacksRes?.hacks || [];
    state.live.contestHackTargets = targetsRes?.targets || [];
    state.live.contestAppeals = appealsRes?.appeals || [];
    state.live.plagiarismReport = null;
    state.live.plagiarismError = null;
    if (detail.canReplay && state.contestTab === "replay") {
      loadLiveContestReplay(contestId);
    }
    if (detail.isOrganizer) {
      state.live.invitationsLoading = true;
      state.live.invitationsError = null;
      API.getContestInvitations(contestId)
        .then((res) => { state.live.contestInvitations = res?.invitations || []; })
        .catch((err) => { state.live.invitationsError = formatApiErr(err); })
        .finally(() => {
          state.live.invitationsLoading = false;
          render();
        });
    } else {
      state.live.contestInvitations = [];
    }
  } catch (err) {
    state.live.contestRoomError = formatApiErr(err);
  }
  render();
}

async function loadLiveClassesAndAssignments() {
  if (!state.live.backendOnline || !state.live.viewer) return;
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
    if (!state.rosterForm.schoolId && state.live.classes[0]?.school_id) {
      state.rosterForm.schoolId = state.live.classes[0].school_id;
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

async function loadLiveClassTiers(classId) {
  if (!state.live.backendOnline || !classId || state.live.viewer?.role !== "teacher") return;
  try {
    const res = await API.listClassTiers(classId);
    const entries = res?.tiers || [];
    state.live.classTiers = entries;
    state.live.classTiersClassId = classId;
    const draft = {};
    for (const e of entries) draft[e.learner_id] = e.tier || "standard";
    state.live.classTiersDraft = draft;
    state.live.classTiersError = null;
  } catch {
    state.live.classTiers = [];
    state.live.classTiersClassId = classId;
    state.live.classTiersDraft = {};
  }
}

async function loadLiveAssignmentWorkflow(classId, assignmentId) {
  if (!state.live.backendOnline || !classId || !assignmentId) {
    state.live.assignmentWorkflow = null;
    state.live.assignmentWorkflowAid = "";
    return;
  }
  try {
    const wf = await API.getAssignmentWorkflow(classId, assignmentId);
    state.live.assignmentWorkflow = wf || { revisions: [], extensions: [], appeals: [] };
    state.live.assignmentWorkflowAid = assignmentId;
  } catch {
    state.live.assignmentWorkflow = null;
    state.live.assignmentWorkflowAid = "";
  }
}

async function loadLiveInspectorAnnotations(classId, assignmentId, submissionId) {
  if (!state.live.backendOnline || !classId || !assignmentId || !submissionId) {
    state.live.inspectorAnnotations = [];
    return;
  }
  try {
    const res = await API.listCodeAnnotations(classId, assignmentId, submissionId);
    state.live.inspectorAnnotations = res?.annotations || [];
  } catch {
    state.live.inspectorAnnotations = [];
  }
}

async function loadLiveClassItems(classId) {
  if (!state.live.backendOnline || !classId) return;
  const isTeacher = state.live.viewer?.role === "teacher";
  const [singleRes, hwRes] = await Promise.all([
    API.listClassAssignments(classId, { limit: 50 }).catch(() => ({ assignments: [] })),
    API.listHomework(classId).catch(() => ({ homework: [] })),
    isTeacher ? loadLiveClassTiers(classId) : Promise.resolve(),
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
  const seq = ++assignmentLoadSeq;
  const list = state.live.assignmentsByClass[classId] || [];
  const item = list.find((x) => x.id === itemId) || list[0];
  state.live.assignmentReport = null;
  state.live.assignmentGrade = null;
  state.live.assignmentAnalysis = null;
  state.live.assignmentWorkflow = null;
  state.live.assignmentWorkflowAid = "";
  state.live.errorClustersError = null;
  state.live.reviewKitNotice = "";
  state.workflowError = null;
  state.workflowNotice = "";
  state.appealForm.error = null;
  state.appealForm.notice = "";
  if (!item) return;

  const isTeacher = state.live.viewer?.role === "teacher";
  try {
    if (item.kind === "homework") {
      const hwDetail = await API.getHomework(classId, item.homeworkId).catch(() => null);
      if (seq !== assignmentLoadSeq) return;
      if (hwDetail) {
        item.published = Boolean(hwDetail.published);
        item.questions = hwDetail.questions || item.questions;
        item.problems = hwDetail.definition?.problems || item.problems;
        item.raw = hwDetail;
        if (hwDetail.definition?.title) item.title = hwDetail.definition.title;
        if (hwDetail.definition?.deadline) {
          item.deadline = API.formatUnixTime(hwDetail.definition.deadline, { includeSeconds: true });
        }
      }
      const qList = item.questions || [];
      const wfIdx = Math.min(state.workflowQuestionIdx || 0, Math.max(0, qList.length - 1));
      state.workflowQuestionIdx = wfIdx;
      const wfAid = qList[wfIdx]?.assignment_id || null;
      if (isTeacher) {
        if (item.published) {
          const qIdx = Math.min(state.analysisQuestionIdx || 0, Math.max(0, qList.length - 1));
          state.analysisQuestionIdx = qIdx;
          const targetAid = qList[qIdx]?.assignment_id || null;
          const [rep, ana, wf] = await Promise.all([
            API.getHomeworkReport(classId, item.homeworkId).catch(() => null),
            targetAid ? API.getHomeworkAnalysis(classId, targetAid).catch(() => null) : Promise.resolve(null),
            wfAid ? API.getAssignmentWorkflow(classId, wfAid).catch(() => null) : Promise.resolve(null),
          ]);
          if (seq !== assignmentLoadSeq) return;
          state.live.assignmentReport = rep;
          state.live.assignmentAnalysis = ana;
          state.live.assignmentWorkflow = wf;
          state.live.assignmentWorkflowAid = wfAid || "";
        }
      } else {
        if (item.published) {
          const [g, wf] = await Promise.all([
            API.getHomeworkGrade(classId, item.homeworkId).catch(() => null),
            wfAid ? API.getAssignmentWorkflow(classId, wfAid).catch(() => null) : Promise.resolve(null),
          ]);
          if (seq !== assignmentLoadSeq) return;
          state.live.assignmentGrade = g;
          state.live.assignmentWorkflow = wf;
          state.live.assignmentWorkflowAid = wfAid || "";
        }
      }
    } else {
      const asgnDetail = await API.getClassAssignment(classId, item.id).catch(() => null);
      if (seq !== assignmentLoadSeq) return;
      if (asgnDetail) {
        item.problemId = asgnDetail.problem_id || item.problemId;
        item.revision = asgnDetail.revision || item.revision;
        item.raw = asgnDetail;
        if (asgnDetail.deadline) item.deadline = API.formatUnixTime(asgnDetail.deadline, { includeSeconds: true });
      }
      if (isTeacher) {
        const [rep, ana, wf] = await Promise.all([
          API.getAssignmentReport(classId, item.id).catch(() => null),
          API.getAssignmentAnalysis(classId, item.id).catch(() => null),
          API.getAssignmentWorkflow(classId, item.id).catch(() => null),
        ]);
        if (seq !== assignmentLoadSeq) return;
        state.live.assignmentReport = rep;
        state.live.assignmentAnalysis = ana;
        state.live.assignmentWorkflow = wf;
        state.live.assignmentWorkflowAid = item.id;
      } else {
        const [g, wf] = await Promise.all([
          API.getAssignmentGrade(classId, item.id).catch(() => null),
          API.getAssignmentWorkflow(classId, item.id).catch(() => null),
        ]);
        if (seq !== assignmentLoadSeq) return;
        state.live.assignmentGrade = g;
        state.live.assignmentWorkflow = wf;
        state.live.assignmentWorkflowAid = item.id;
      }
    }
  } catch (err) {
    if (seq !== assignmentLoadSeq) return;
    state.live.classroomError = formatApiErr(err);
  }
}

async function loadLiveTeacherProblems() {
  if (!state.live.backendOnline || state.live.viewer?.role !== "teacher") return;
  state.live.teacherLoading = true;
  render();
  try {
    const res = await API.listTeacherProblems({ limit: 50 });
    state.live.teacherProblems = res?.problems || [];
    if (state.live.teacherProblems.length > 0 && !state.authorSelectedPid) {
      state.authorSelectedPid = state.live.teacherProblems[0];
      await loadLiveProblemRevisions(state.authorSelectedPid, { silent: true });
    }
  } catch {}
  state.live.teacherLoading = false;
  render();
}

async function loadLiveProblemRevisions(problemId, { silent = false } = {}) {
  if (!state.live.backendOnline || !problemId) return;
  state.live.authorError = null;
  try {
    const res = await API.listTeacherProblemRevisions(problemId, { limit: 50 });
    state.live.revisionsByProblem[problemId] = res?.revisions || [];
  } catch (err) {
    state.live.authorError = formatApiErr(err);
  }
  if (!silent) render();
}

async function loadLiveAiStatus({ silent = true } = {}) {
  if (!state.live.backendOnline || !state.live.viewer) return;
  try {
    state.live.aiStatus = await API.getAiStatus();
  } catch {
    state.live.aiStatus = null;
  }
  if (!silent) render();
}

async function loadLiveApiKeys({ silent = false } = {}) {
  if (!state.live.backendOnline || !state.live.viewer) return;
  state.live.apiKeysLoading = true;
  state.live.apiKeysError = null;
  if (!silent) render();
  try {
    const res = await API.listApiKeys();
    state.live.apiKeys = res?.keys || [];
    state.live.apiKeyScopes = res?.available_scopes || [];
    const allowed = new Set(state.live.apiKeyScopes.map((s) => s.scope));
    state.apiKeyForm.scopes = state.apiKeyForm.scopes.filter((s) => allowed.has(s));
    if (state.apiKeyForm.scopes.length === 0 && allowed.has("read")) {
      state.apiKeyForm.scopes = ["read"];
    }
  } catch (err) {
    state.live.apiKeysError = formatApiErr(err);
  }
  state.live.apiKeysLoading = false;
  if (!silent) render();
}

async function loadLiveApiKeyAudit({ silent = false } = {}) {
  if (!state.live.backendOnline || !state.live.viewer) return;
  state.live.apiKeyAuditLoading = true;
  if (!silent) render();
  try {
    const res = await API.listApiKeyAudit({ limit: 50 });
    state.live.apiKeyAudit = res?.entries || [];
  } catch (err) {
    state.live.apiKeysError = formatApiErr(err);
  }
  state.live.apiKeyAuditLoading = false;
  if (!silent) render();
}

async function loadLiveProblemLists({ silent = false } = {}) {
  if (!state.live.backendOnline || !state.live.viewer) return;
  state.live.listsLoading = true;
  state.live.listsError = null;
  if (!silent) render();
  try {
    const res = await API.listProblemLists({ limit: 50 });
    state.live.problemLists = res?.lists || [];
    if (state.live.problemLists.length > 0) {
      if (!state.activeListKey || !state.live.problemLists.some((l) => l.key === state.activeListKey)) {
        state.activeListKey = state.live.problemLists[0].key;
      }
      const active = state.live.problemLists.find((l) => l.key === state.activeListKey);
      if (active) state.renameListTitle = active.title;
      await loadLiveListProblems(state.activeListKey, { silent: true });
    } else {
      state.activeListKey = null;
    }
  } catch (err) {
    state.live.listsError = formatApiErr(err);
  } finally {
    state.live.listsLoading = false;
    if (!silent) render();
  }
}

async function loadLiveListProblems(key, { silent = false } = {}) {
  if (!state.live.backendOnline || !key) return;
  try {
    const res = await API.listProblemListProblems(key, { limit: 100 });
    state.live.problemListItems[key] = (res?.problems || []).map(normalizeLiveProblemSummary);
  } catch (err) {
    state.live.listsError = formatApiErr(err);
  }
  if (!silent) render();
}

async function loadLiveLegacySubmissions({ append = false } = {}) {
  if (!state.live.backendOnline || !state.live.viewer) return;
  const instance = state.legacyInstance.trim();
  if (!instance) {
    state.live.legacyError = { message: "请填写历史 UOJ 实例标识。", requestId: null };
    render();
    return;
  }
  state.live.legacyLoading = true;
  state.live.legacyError = null;
  render();
  try {
    const res = await API.listMyLegacySubmissions({
      instance,
      before: append ? state.live.legacyNext : undefined,
      limit: 25,
    });
    const entries = res?.entries || [];
    state.live.legacyEntries = append ? [...state.live.legacyEntries, ...entries] : entries;
    state.live.legacyNext = res?.next ?? null;
  } catch (err) {
    state.live.legacyError = formatApiErr(err);
  } finally {
    state.live.legacyLoading = false;
    render();
  }
}

async function loadMoreSubmissions() {
  if (!state.live.backendOnline || !state.live.viewer || !state.live.submissionsNext) return;
  try {
    const res = await API.listMySubmissions({ before: state.live.submissionsNext, limit: 25 });
    const entries = (res?.entries || []).map(normalizeLiveSubmission);
    state.live.submissions = [...state.live.submissions, ...entries];
    state.live.submissionsNext = res?.next ?? null;
    refreshLiveProblemStatuses();
    render();
  } catch (err) {
    state.live.globalError = formatApiErr(err);
    render();
  }
}

async function loadLiveOpsAccounts({ silent = false } = {}) {
  if (!state.live.backendOnline || state.live.viewer?.role !== "teacher") return;
  state.ops.accountsLoading = true;
  state.ops.accountsError = null;
  if (!silent) render();
  try {
    const res = await API.listOpsAccounts({ q: state.ops.accountsQuery.trim() || undefined, limit: 50 });
    state.ops.accounts = res?.accounts || [];
  } catch (err) {
    if (!(err instanceof API.ApiError && err.status === 403)) {
      state.ops.accountsError = formatApiErr(err);
    }
    state.ops.accounts = [];
  } finally {
    state.ops.accountsLoading = false;
    if (!silent) render();
  }
}

async function loadLiveOpsAnnouncements({ silent = false } = {}) {
  if (!state.live.backendOnline || state.live.viewer?.role !== "teacher") return;
  try {
    const res = await API.listOpsAnnouncements();
    state.ops.announcements = res?.announcements || [];
  } catch {
    state.ops.announcements = [];
  }
  if (!silent) render();
}

async function loadLivePublicUser(userId = state.publicUserId) {
  if (!state.live.backendOnline || !userId) return;
  state.live.publicUserLoading = true;
  state.live.publicUserError = null;
  state.live.publicUser = null;
  state.live.publicUserFollow = null;
  state.live.growthPortfolioLoading = Boolean(state.live.viewer);
  render();
  try {
    const [profileRes, followRes, portfolioRes] = await Promise.all([
      API.getPublicUserProfile(userId),
      API.getFollowStatus(userId).catch(() => null),
      state.live.viewer ? API.getUserGrowthPortfolio(userId).catch(() => null) : Promise.resolve(null),
    ]);
    state.live.publicUser = profileRes;
    state.live.publicUserFollow = followRes;
    if (portfolioRes) state.live.growthPortfolio = portfolioRes;
  } catch (err) {
    state.live.publicUserError = formatApiErr(err);
  } finally {
    state.live.publicUserLoading = false;
    state.live.growthPortfolioLoading = false;
    render();
  }
}

async function loadLiveOpsHealth({ silent = false } = {}) {
  if (!state.live.backendOnline) return;
  state.ops.healthError = null;
  try {
    await API.checkHealth();
    state.ops.health = { ok: true };
    if (state.live.viewer?.role === "teacher") {
      const [qs] = await Promise.all([
        API.getOpsStatus(state.ops.schoolId.trim() || undefined).catch(() => null),
        loadLiveOpsAccounts({ silent: true }),
        loadLiveOpsAnnouncements({ silent: true }),
      ]);
      if (qs) state.ops.queueStatus = qs;
    }
  } catch (err) {
    state.ops.health = { ok: false };
    state.ops.healthError = formatApiErr(err);
  }
  if (!silent) render();
}

async function loadLiveRecentFeed({ silent = false } = {}) {
  if (!state.live.backendOnline) return;
  state.live.recentFeedLoading = true;
  state.live.recentFeedError = null;
  if (!silent) render();
  try {
    const res = await API.listRecentPublicSubmissions({
      problem_id: state.recentFeedProblem.trim() || undefined,
      limit: 40,
    });
    state.live.recentFeed = res?.entries || [];
  } catch (err) {
    state.live.recentFeedError = formatApiErr(err);
  } finally {
    state.live.recentFeedLoading = false;
    if (!silent) render();
  }
}

async function loadLiveDiscussions(problemId = state.problemId, { silent = false } = {}) {
  if (!state.live.backendOnline || !problemId || state.ideContext === "contest") return;
  state.live.discussionsLoading = true;
  state.live.discussionsError = null;
  if (!silent) render();
  try {
    const res = await API.listProblemDiscussions(problemId, { limit: 50 });
    state.live.discussionsByProblem[problemId] = res?.posts || [];
  } catch (err) {
    state.live.discussionsError = formatApiErr(err);
  } finally {
    state.live.discussionsLoading = false;
    if (!silent) render();
  }
}

async function refreshLiveSampleRun(jobId) {
  if (!state.live.backendOnline || !jobId || state.live.sampleRunBusy) return;
  state.live.sampleRunBusy = true;
  state.live.sampleRunError = null;
  render();
  try {
    state.live.sampleRunResult = await API.getSampleRun(jobId);
  } catch (err) {
    state.live.sampleRunError = formatApiErr(err);
  } finally {
    state.live.sampleRunBusy = false;
    render();
  }
}

function disconnectUserEventStream() {
  if (userEventSource) {
    try { userEventSource.close(); } catch {}
    userEventSource = null;
  }
  lastUserEventSnap = null;
  userEventErrors = 0;
}

function connectUserEventStream() {
  if (typeof EventSource !== "function" || !state.live.backendOnline || !state.live.viewer) {
    disconnectUserEventStream();
    return;
  }
  if (userEventSource && userEventSource.readyState !== EventSource.CLOSED) return;
  try {
    userEventErrors = 0;
    const es = new EventSource("/v2/events/stream");
    userEventSource = es;
    es.addEventListener("error", () => {
      userEventErrors += 1;
      if (userEventErrors >= 3 && userEventSource === es) {
        try { es.close(); } catch {}
        userEventSource = null;
      }
    });
    es.addEventListener("sync", (ev) => {
      userEventErrors = 0;
      let snap = null;
      try { snap = JSON.parse(ev.data); } catch { return; }
      if (!snap || typeof snap !== "object") return;
      const prev = lastUserEventSnap;
      lastUserEventSnap = snap;
      if (!state.live.notifications) state.live.notifications = { notifications: [], unread_count: 0 };
      if (!state.live.directMessages) state.live.directMessages = { threads: [], messages: [], unread_messages: 0 };
      const unreadNotifChanged = state.live.notifications.unread_count !== snap.unread_notifications;
      const unreadDmChanged = state.live.directMessages.unread_messages !== snap.unread_messages;
      state.live.notifications.unread_count = Number(snap.unread_notifications) || 0;
      state.live.directMessages.unread_messages = Number(snap.unread_messages) || 0;
      if (unreadNotifChanged || unreadDmChanged) syncShellChrome();
      if (prev) {
        if (snap.latest_dm_id > prev.latest_dm_id && snap.latest_dm_sender) {
          showToast(`收到来自 ${snap.latest_dm_sender} 的新私信`, "info");
          if (state.view === "community") loadLiveDirectMessages(state.dmPeer).then(() => { render(); scrollChatMessagesToBottom(); });
        } else if (snap.latest_notification_id > prev.latest_notification_id && snap.latest_notification_title) {
          showToast(snap.latest_notification_title, "info");
          if (state.view === "community") loadLiveNotifications().then(() => render());
        }
        if (snap.latest_announcement_id > prev.latest_announcement_id) {
          API.listActiveAnnouncements().then((r) => { state.live.announcements = r?.announcements || []; renderSiteAnnouncements(); }).catch(() => {});
        }
      }
    });
  } catch {}
}

async function loadLiveTracks(selectedId = null) {
  if (!state.live.backendOnline || isGuestPortalLocked()) return;
  state.live.tracksLoading = true;
  state.live.tracksError = null;
  render();
  try {
    const res = await API.listTrainingTracks();
    state.live.tracks = Array.isArray(res?.tracks) ? res.tracks : [];
    const targetId = selectedId || state.live.activeTrackId || state.live.tracks[0]?.track_id || "";
    if (targetId) {
      state.live.activeTrackId = targetId;
      state.live.activeTrackDetail = await API.getTrainingTrack(targetId).catch(() => null);
    } else {
      state.live.activeTrackDetail = null;
    }
  } catch (err) {
    state.live.tracksError = formatApiErr(err);
  } finally {
    state.live.tracksLoading = false;
    render();
  }
}

async function loadLiveDataForCurrentView() {
  if (!state.live.backendOnline) return;
  if (isGuestPortalLocked()) return;
  if (state.view === "problems") {
    await loadLiveProblems({ append: false });
  } else if (state.view === "tracks") {
    await loadLiveTracks();
  } else if (state.view === "submissions") {
    await loadLiveRecentFeed();
  } else if (state.view === "ide") {
    if (!state.problemId && state.live.problems.length > 0) {
      state.problemId = state.live.problems[0].id;
    }
    await Promise.all([
      state.problemId ? loadLiveProblemDetail(state.problemId) : Promise.resolve(),
      state.problemId && state.ideContext !== "contest"
        ? loadLiveDiscussions(state.problemId, { silent: true })
        : Promise.resolve(),
      loadLiveAiStatus({ silent: true }),
      loadLiveCodeTemplates(),
    ]);
    render();
    loadCloudDraftForCurrentIde();
  } else if (state.view === "leaderboard") {
    await Promise.all([
      loadLiveRankings({ append: false }),
      loadLiveContestRankings({ append: false }),
      state.live.viewer
        ? API.getMyContestRating().then((r) => { state.live.myContestRating = r; }).catch(() => {})
        : Promise.resolve(),
    ]);
    render();
  } else if (state.view === "contests") {
    await loadLiveContests({ append: false });
  } else if (state.view === "contest-room") {
    await loadLiveContestRoom(state.activeContestId);
  } else if (state.view === "classroom" || state.view === "create-assignment" || state.view === "create-contest") {
    await Promise.all([loadLiveClassesAndAssignments(), loadLiveScopedAnnouncements()]);
    render();
  } else if (state.view === "community" && state.live.viewer) {
    await Promise.all([
      loadLiveNotifications(),
      loadLiveDirectMessages(state.dmPeer),
      loadLiveStudyGroups(),
      loadLiveFollowingAndFeed(),
      loadLiveRecentFeed({ silent: true }),
      state.live.rankings.length === 0 ? loadLiveRankings({ append: false, silent: true, skipPref: true }) : Promise.resolve(),
      state.live.viewer.role === "teacher" ? loadLiveModerationReports(state.moderationFilter || "open") : Promise.resolve(),
    ]);
    render();
    scrollChatMessagesToBottom();
  } else if (state.view === "create-problem") {
    await Promise.all([loadLiveTeacherProblems(), loadLiveAiStatus({ silent: true })]);
    render();
  } else if (state.view === "ops") {
    await loadLiveOpsHealth();
  } else if (state.view === "user") {
    await loadLivePublicUser(state.publicUserId);
  } else if (state.view === "profile" && state.live.viewer) {
    const [prof, subs, favs, pref, myContest, act] = await Promise.all([
      API.getMyProfile().catch(() => null),
      API.listMySubmissions({ limit: 25 }).catch(() => null),
      API.listFavorites({ limit: 100 }).catch(() => null),
      API.getRankingPreferences().catch(() => null),
      API.getMyContestRating().catch(() => null),
      API.getMyActivity().catch(() => null),
    ]);
    if (prof) state.live.profile = prof;
    if (myContest) state.live.myContestRating = myContest;
    if (act) state.live.myActivity = act.days || [];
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
    await Promise.all([
      loadLiveProblemLists({ silent: true }),
      loadLiveApiKeys({ silent: true }),
      loadLiveWrongBook(state.wrongBookFilter || "all"),
      loadLiveCodeTemplates(),
      loadLiveMastery(),
      state.profileTab === "portfolio" ? loadLiveGrowthPortfolio(state.live.viewer.id) : Promise.resolve(),
      state.profileTab === "api-keys" ? loadLiveApiKeyAudit({ silent: true }) : Promise.resolve(),
    ]);
    render();
  } else if (state.view === "home") {
    await hydrateLiveInitialData();
    render();
  }
}

async function toggleLiveFavorite(problemId) {
  if (!state.live.backendOnline || !state.live.viewer || !problemId) return;
  const currentlyFav = state.live.favoriteIds.has(problemId);
  try {
    if (currentlyFav) {
      await API.removeFavorite(problemId);
      state.live.favoriteIds.delete(problemId);
      state.live.favorites = state.live.favorites.filter((p) => p.id !== problemId);
      showToast("已取消收藏", "info");
    } else {
      await API.addFavorite(problemId);
      state.live.favoriteIds.add(problemId);
      const p = getProblem(problemId);
      if (p && !state.live.favorites.some((x) => x.id === problemId)) {
        state.live.favorites.unshift(p);
      }
      showToast("已加入收藏", "ok");
    }
    render();
  } catch (err) {
    state.live.globalError = formatApiErr(err);
    render();
  }
}

async function runLiveSample() {
  if (!checkIdeLanguage(state.language)) return;
  if (!state.live.backendOnline || !state.live.viewer || state.live.sampleRunBusy) return;
  const problem = getProblem(state.problemId);
  if (!problem) return;
  const selectedId = state.live.selectedSampleId || problem.samples?.[0]?.id || "__custom__";
  const isCustom = selectedId === "__custom__";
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
  state.live.sampleBatchResults = null;
  state.live.drawerMode = "sample";
  state.drawerCollapsed = false;
  render();

  try {
    const reqPayload = isCustom
      ? {
          scope,
          problem_id: problem.id,
          revision: problem.version,
          custom_input: state.live.customSampleInput ?? "",
          custom_expected: state.live.customSampleExpected || undefined,
          language: apiLang,
          source,
        }
      : {
          scope,
          problem_id: problem.id,
          revision: problem.version,
          sample_id: selectedId,
          language: apiLang,
          source,
        };
    const res = await API.runSample(reqPayload);
    state.live.sampleRunResult = { ...res, _problemId: problem.id, _context: state.ideContext };
  } catch (err) {
    if (err && err.status === 404) {
      state.live.sampleRunError = {
        message: "样例试跑服务（codenexus-samples）未启用，当前环境未运行 Docker 沙箱。",
        requestId: err.requestId || null,
        _problemId: problem.id,
      };
    } else {
      state.live.sampleRunError = { ...formatApiErr(err), _problemId: problem.id };
    }
  } finally {
    state.live.sampleRunBusy = false;
    render();
  }
}

async function runAllLiveSamples() {
  if (!checkIdeLanguage(state.language)) return;
  if (!state.live.backendOnline || !state.live.viewer || state.live.sampleRunBusy || state.live.sampleBatchBusy) return;
  const problem = getProblem(state.problemId);
  const samples = Array.isArray(problem?.samples) ? problem.samples : [];
  if (!problem || samples.length === 0) return;

  const source = ideEditor ? ideEditor.getValue() : getCodeFor(problem, state.language);
  const apiLang = toApiLang(state.language);
  let scope = { kind: "practice" };
  if (state.ideContext === "assignment" && state.live.ideClassId && state.live.ideAssignmentId) {
    scope = { kind: "assignment", class_id: state.live.ideClassId, assignment_id: state.live.ideAssignmentId };
  } else if (state.ideContext === "contest" && state.activeContestId) {
    scope = { kind: "contest", contest_id: state.activeContestId };
  }

  state.live.sampleBatchBusy = true;
  state.live.sampleRunError = null;
  state.live.sampleRunResult = null;
  state.live.selectedSampleId = samples[0].id;
  state.live.drawerMode = "sample";
  state.drawerCollapsed = false;
  render();

  const items = [];
  for (const s of samples) {
    try {
      const res = await API.runSample({
        scope,
        problem_id: problem.id,
        revision: problem.version,
        sample_id: s.id,
        language: apiLang,
        source,
      });
      items.push({ sampleId: s.id, vCode: API.mapBackendVerdict(res.result), res, error: null });
    } catch (err) {
      items.push({ sampleId: s.id, vCode: "ERR", res: null, error: formatApiErr(err) });
      if (err && err.status === 404) break;
    }
  }

  const firstFailIdx = items.findIndex((it) => it.vCode !== "AC");
  state.live.sampleBatchResults = {
    problemId: problem.id,
    items,
    activeIdx: firstFailIdx >= 0 ? firstFailIdx : 0,
  };
  state.live.sampleBatchBusy = false;
  const passed = items.filter((it) => it.vCode === "AC").length;
  showToast(
    passed === items.length ? `全部 ${items.length} 组样例通过` : `样例连跑：${passed}/${items.length} 通过`,
    passed === items.length ? "ok" : "info"
  );
  render();
}

function navigateAdjacentProblem(delta) {
  if (state.view !== "ide" || state.ideContext !== "public") return;
  const list = state.live.problems || [];
  const curIdx = list.findIndex((p) => p.id === state.problemId);
  if (curIdx < 0) return;
  const target = list[curIdx + delta];
  if (!target) return;
  resetIdeLiveTransient();
  state.problemId = target.id;
  state.ideContext = "public";
  state.ideLeftTab = "statement";
  render();
  loadLiveProblemDetail(target.id);
}

function applyIdeFontSize() {
  const px = clampNumber(Number(state.ideFontSize) || 13.5, 12, 20);
  state.ideFontSize = Math.round(px * 2) / 2;
  const lineH = Math.round(state.ideFontSize * 1.7);
  const mountEl = document.getElementById("ide-editor-mount");
  if (mountEl) {
    mountEl.style.setProperty("--cn-font-size", `${state.ideFontSize}px`);
    mountEl.style.setProperty("--cn-line-h", `${lineH}px`);
  }
  if (ideEditor && typeof ideEditor.refreshMetrics === "function") {
    ideEditor.refreshMetrics();
  }
}

function openShortcutsDialog() {
  const dlg = document.getElementById("shortcuts-dialog");
  if (!dlg || dlg.open) return;
  translateDomTree(dlg);
  if (typeof dlg.showModal === "function") dlg.showModal();
  else dlg.setAttribute("open", "");
}

function closeShortcutsDialog() {
  const dlg = document.getElementById("shortcuts-dialog");
  if (!dlg || !dlg.open) return;
  if (typeof dlg.close === "function") dlg.close();
  else dlg.removeAttribute("open");
}

async function runLiveSubmission() {
  if (!checkIdeLanguage(state.language)) return;
  if (!state.live.backendOnline || !state.live.viewer || state.isJudging) return;
  const problem = getProblem(state.problemId);
  if (!problem) return;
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
  state.live.drawerMode = "submission";
  state.drawerCollapsed = false;
  state.live.activeSubmission = {
    id: null,
    problemId: problem.id,
    rawContext: state.ideContext === "assignment" ? "assignment" : state.ideContext === "contest" ? "contest" : "public",
    contestId: state.ideContext === "contest" ? state.activeContestId : null,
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
      receipt = state.live.ideIsHomework
        ? await API.submitHomeworkProblem(state.live.ideClassId, state.live.ideAssignmentId, {
            language: apiLang,
            source,
            idempotencyKey: pending.requestId,
          })
        : await API.submitAssignment(state.live.ideClassId, state.live.ideAssignmentId, {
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

    state.live.pendingSubmit = null;
    const subId = receipt.submission_id;
    state.latestJudgeId = subId;
    const newSubEntry = {
      id: subId,
      problemId: problem.id,
      version: problem.version,
      language: formatLangLabel(apiLang),
      rawLanguage: apiLang,
      rawContext: state.ideContext === "assignment" ? "assignment" : state.ideContext === "contest" ? "contest" : "public",
      contestId: state.ideContext === "contest" ? state.activeContestId : null,
      context: state.ideContext === "assignment" ? "班级作业" : state.ideContext === "contest" ? `竞赛 ${state.activeContestId}` : "公开练习",
      state: "queued",
      verdict: "QUEUED",
      score: null,
      scoreBasisPoints: null,
      receivedAt: API.formatUnixTime(Math.floor(Date.now() / 1000), { includeSeconds: true }),
      note: "已进入队列，等待评测…",
      details: null,
      diagnostic: null,
      source,
      error: null,
    };
    state.live.activeSubmission = newSubEntry;
    state.live.submissions = [
      newSubEntry,
      ...state.live.submissions.filter((s) => s.id !== subId),
    ];
    render();

    const submittedProblemId = state.problemId;
    abortActivePoll();
    activePollController = typeof AbortController === "function" ? new AbortController() : null;
    const finalStatus = await API.pollSubmission(subId, {
      signal: activePollController?.signal,
      onTick: (st) => {
        if (!state.live.activeSubmission || state.live.activeSubmission.id !== subId) return;
        const nextVerdict = st.state === "running" ? "RUNNING" : "QUEUED";
        state.live.activeSubmission.state = st.state;
        state.live.activeSubmission.verdict = nextVerdict;
        state.live.activeSubmission.note = st.state === "running" ? "沙箱评测运行中…" : "排队中…";
        state.live.submissions = state.live.submissions.map((s) =>
          s.id === subId ? { ...s, state: st.state, verdict: nextVerdict, note: state.live.activeSubmission.note } : s
        );
        render();
      },
    });
    activePollController = null;

    if (finalStatus && finalStatus.state === "submitted") {
      state.live.activeSubmission = {
        ...state.live.activeSubmission,
        state: "submitted",
        rawResult: null,
        verdict: "SUBMITTED",
        score: null,
        scoreBasisPoints: null,
        note: "已提交（赛后统一公布成绩）",
        details: null,
        diagnostic: null,
        error: null,
      };
      state.live.submissions = state.live.submissions.map((s) =>
        s.id === subId
          ? { ...s, state: "submitted", verdict: "SUBMITTED", score: null, note: "已提交（赛后统一公布成绩）" }
          : s
      );
      state.drawerCollapsed = false;
      showToast("已提交（赛后统一公布成绩）", "info");
      return;
    }

    if (!finalStatus || finalStatus.state !== "finished" || finalStatus._pollTimedOut) {
      const pendingVerdict = finalStatus?.state === "running" ? "RUNNING" : "QUEUED";
      state.live.activeSubmission = {
        ...state.live.activeSubmission,
        state: finalStatus?.state || "queued",
        verdict: pendingVerdict,
        note: "评测仍在排队中，请稍后刷新查看最新结果",
        error: null,
      };
      return;
    }

    const finalVerdict = API.mapBackendVerdict(finalStatus.result, finalStatus.score_basis_points);
    const activeContestObj = state.ideContext === "contest" ? getContest(state.activeContestId) : null;
    const hideDetails = Boolean(activeContestObj && activeContestObj.status !== "ended");
    const [details, diag] = await Promise.all([
      hideDetails ? Promise.resolve(null) : API.getSubmissionDetails(subId).catch(() => null),
      finalVerdict === "CE" && !hideDetails ? API.getCompilationDiagnostic(subId).catch(() => null) : Promise.resolve(null),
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
    state.live.submissions = state.live.submissions.map((s) =>
      s.id === subId
        ? { ...s, state: finalStatus.state, rawResult: finalStatus.result, verdict: finalVerdict, score: state.live.activeSubmission.score, scoreBasisPoints: finalStatus.score_basis_points }
        : s
    );
    state.drawerCollapsed = false;
    if (finalVerdict === "AC") {
      showToast(`已通过 · ${state.live.activeSubmission.score ?? 100} / 100`, "ok");
    } else if (finalVerdict && finalVerdict !== "NONE") {
      showToast(state.live.activeSubmission.note || finalVerdict, "info");
    }
    refreshLiveProblemStatuses();

    Promise.all([
      API.listMySubmissions({ limit: 25 }).then((res) => {
        state.live.submissions = (res?.entries || []).map(normalizeLiveSubmission);
        state.live.submissionsNext = res?.next ?? null;
        refreshLiveProblemStatuses();
      }).catch(() => {}),
      API.getMyProfile().then((p) => { state.live.profile = p; }).catch(() => {}),
      loadLiveRankings({ append: false, silent: true }),
    ]).then(() => {
      if (state.view === "ide" && state.problemId === submittedProblemId) updateIdeInPlace();
    });
  } catch (err) {
    if (err?.name === "AbortError") return;
    const errInfo = formatApiErr(err);
    state.live.activeSubmission = {
      ...(state.live.activeSubmission || {}),
      state: "error",
      verdict: "SYS",
      error: errInfo,
      note: errInfo.message,
    };
  } finally {
    activePollController = null;
    state.isJudging = false;
    render();
  }
}

async function inspectLiveSubmission(subId) {
  if (!state.live.backendOnline || !subId) return;
  const sub = state.live.submissions.find((s) => s.id === subId);
  state.latestJudgeId = subId;
  state.live.drawerMode = "submission";
  state.drawerCollapsed = false;
  state.live.activeSubmission = {
    ...(sub || { id: subId, problemId: state.problemId, version: "v1", language: "Python 3", rawContext: "public", context: "公开练习", verdict: "NONE", receivedAt: "—" }),
    details: null,
    diagnostic: null,
    source: null,
    loadingDetails: true,
    error: null,
  };
  render();

  try {
    const [status, srcRes] = await Promise.all([
      API.getSubmissionStatus(subId).catch(() => null),
      API.getSubmissionSource(subId).catch(() => null),
    ]);
    const verdict = !status
      ? (sub?.verdict || "NONE")
      : status.state === "submitted"
      ? "SUBMITTED"
      : status.state === "running"
      ? "RUNNING"
      : status.state === "queued"
      ? "QUEUED"
      : API.mapBackendVerdict(status.result, status.score_basis_points);
    const subContest = sub?.contestId ? getContest(sub.contestId) : (state.ideContext === "contest" ? getContest(state.activeContestId) : null);
    const isContestSub = sub?.rawContext === "contest" || state.ideContext === "contest";
    const hideDetails = Boolean(
      status?.state === "submitted" ||
      (isContestSub && !(subContest && subContest.status === "ended" && subContest.unfrozen === true))
    );
    const [details, diag] = await Promise.all([
      hideDetails ? Promise.resolve(null) : API.getSubmissionDetails(subId).catch(() => null),
      verdict === "CE" && !hideDetails ? API.getCompilationDiagnostic(subId).catch(() => null) : Promise.resolve(null),
    ]);
    state.live.activeSubmission = {
      ...state.live.activeSubmission,
      state: status?.state || "finished",
      rawResult: status?.result ?? sub?.rawResult,
      verdict,
      score: status?.state === "submitted" ? null : (status ? API.formatBasisPoints(status.score_basis_points) : sub?.score ?? null),
      scoreBasisPoints: status?.state === "submitted" ? null : (status?.score_basis_points ?? sub?.scoreBasisPoints ?? null),
      note: status?.state === "submitted"
        ? "已提交（赛后统一公布成绩）"
        : (status ? API.formatBackendVerdictLabel(status.result) : sub?.note || ""),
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

// ─── Problem Import & Export ─────────────────────────────────────────────
function triggerTextDownload(filename, text, mimeType = "text/markdown;charset=utf-8") {
  try {
    const safeName = String(filename || "export.md")
      .replace(/[/\\:*?"<>|\x00-\x1f\x7f]+/g, "-")
      .replace(/^\.+/, "")
      .slice(0, 128) || "export.md";
    const blob = new Blob([text], { type: mimeType });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = safeName;
    document.body.appendChild(a);
    a.click();
    document.body.removeChild(a);
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  } catch {}
}

function triggerJsonDownload(filename, jsonString) {
  try {
    const safeName = String(filename || "export.json")
      .replace(/[/\\:*?"<>|\x00-\x1f\x7f]+/g, "-")
      .replace(/^\.+/, "")
      .slice(0, 128) || "export.json";
    const blob = new Blob([jsonString], { type: "application/json;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = safeName;
    document.body.appendChild(a);
    a.click();
    document.body.removeChild(a);
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  } catch {}
}

function applyImportItemToForm(item) {
  if (!item) return;
  const f = state.problemForm;
  f.id = item.problem_id || f.id;
  f.revision = item.revision || "v1";
  f.title = item.title || "";
  f.difficulty = item.difficulty || "basic";
  f.tags = (item.tags || []).join(", ");
  f.timeLimitMs = item.limits?.time_ms || 1000;
  f.timePolicy = item.limits?.time_policy || "uniform";
  f.memoryLimitMb = item.limits?.memory_mib || 256;
  f.statement = item.statement || "";
  f.sampleIn = item.samples?.[0]?.input || "";
  f.sampleOut = item.samples?.[0]?.expected || "";
  f.hiddenCases = (item.hidden_cases || []).length > 0
    ? item.hidden_cases.map((c) => ({ input: c.input ?? "", expected: c.expected ?? "" }))
    : [{ input: "", expected: "" }];
  if (item.judgeMode === "checker") {
    f.judgeMode = "checker";
    f.judgeSource = item.checkerSource || "";
  } else if (item.judgeMode === "interactive") {
    f.judgeMode = "interactive";
    f.judgeSource = item.interactorSource || "";
  } else {
    f.judgeMode = "text";
    f.judgeSource = "";
  }
  f.error = "";
  state.problemAuthorTab = "draft";
  state.live.authorNotice = `已将「${item.title || item.problem_id}」载入草稿编辑器。`;
  render();
}

function enqueueImportedItems(items, extraWarnings = []) {
  const imp = state.problemImport;
  const usedIds = new Set(
    imp.queue.map((q) => String(q.item?.problem_id || "").trim().toLowerCase()).filter(Boolean)
  );
  const ensureUniqueId = (rawId) => {
    const base = String(rawId || "").trim().slice(0, 64) || `prob-${importUidCounter}`;
    if (!usedIds.has(base.toLowerCase())) {
      usedIds.add(base.toLowerCase());
      return base;
    }
    let suffix = 2;
    while (suffix < 10000) {
      const tag = `-${suffix}`;
      const candidate = `${base.slice(0, 64 - tag.length)}${tag}`;
      if (!usedIds.has(candidate.toLowerCase())) {
        usedIds.add(candidate.toLowerCase());
        return candidate;
      }
      suffix += 1;
    }
    const fallback = `${base.slice(0, 56)}-${importUidCounter}`;
    usedIds.add(fallback.toLowerCase());
    return fallback;
  };

  for (const rawItem of items) {
    const item = { ...rawItem };
    const initialId = item.problem_id
      ? String(item.problem_id).trim()
      : slugifyProblemId(item.title || `prob-${importUidCounter}`, `prob-${importUidCounter}`);
    item.problem_id = ensureUniqueId(initialId);
    imp.queue.push({
      uid: `imp-${importUidCounter++}`,
      selected: !item.oversize,
      status: "pending",
      statusMsg: "",
      item,
    });
  }
  imp.error = null;
  if (items.length > 0) {
    const warnSuffix = extraWarnings.length > 0 ? `（提醒：${extraWarnings.join("；")}）` : "";
    imp.notice = `已加入 ${items.length} 道待导入题目${warnSuffix}`;
  } else if (extraWarnings.length > 0) {
    imp.notice = extraWarnings.join("；");
  }
}

async function handleImportDropOrPick(fileList) {
  if (!fileList || fileList.length === 0) return;
  const imp = state.problemImport;
  imp.busy = true;
  imp.error = null;
  imp.notice = "";
  render();
  try {
    const res = await importFiles(fileList);
    const items = [...(res.items || [])];
    if (
      items.length === 0 &&
      res.looseCases &&
      ((res.looseCases.hidden_cases || []).length > 0 || (res.looseCases.samples || []).length > 0)
    ) {
      const lc = res.looseCases;
      const pid = slugifyProblemId(`testdata-${importUidCounter}`, `testdata-${importUidCounter}`);
      const estBytes = JSON.stringify(lc).length;
      items.push({
        problem_id: pid,
        revision: "v1",
        title: `导入测试数据包 ${pid}`,
        statement: "",
        difficulty: "unrated",
        tags: [],
        limits: { time_ms: 1000, memory_mib: 256 },
        samples: lc.samples || [],
        hidden_cases: lc.hidden_cases || [],
        subtasks: lc.subtasks || [],
        judgeMode: "text",
        checkerSource: null,
        interactorSource: null,
        references: [],
        orphans: lc.orphans || [],
        warnings: lc.warnings || [],
        sourceFormat: "testdata",
        sizeBytes: estBytes,
        oversize: estBytes > MAX_DRAFT_PACKAGE_BYTES,
      });
    }
    enqueueImportedItems(items, res.warnings || []);
  } catch (err) {
    imp.error = { message: err?.message || "解析文件失败。", requestId: null };
  } finally {
    imp.busy = false;
    render();
  }
}

async function handleCaseFilesDropOrPick(fileList) {
  if (!fileList || fileList.length === 0) return;
  const imp = state.problemImport;
  const f = state.problemForm;
  imp.caseDropNotice = "";
  imp.caseDropWarnings = [];
  try {
    const res = await importFiles(fileList);
    let pairedHidden = [];
    let pairedSamples = [];
    let orphans = [];
    let warnings = [...(res.warnings || [])];

    if (res.looseCases) {
      pairedHidden = res.looseCases.hidden_cases || [];
      pairedSamples = res.looseCases.samples || [];
      orphans = res.looseCases.orphans || [];
      warnings = [...warnings, ...(res.looseCases.warnings || [])];
    } else if (res.items && res.items.length > 0) {
      for (const it of res.items) {
        pairedHidden.push(...(it.hidden_cases || []));
        pairedSamples.push(...(it.samples || []));
        orphans.push(...(it.orphans || []));
        warnings.push(...(it.warnings || []));
      }
    }

    if (pairedHidden.length > 0) {
      const existing = f.hiddenCases || [];
      const isSingleEmpty = existing.length === 1 && !existing[0].input && !existing[0].expected;
      const mapped = pairedHidden.map((c) => ({ input: c.input ?? "", expected: c.expected ?? "" }));
      f.hiddenCases = isSingleEmpty ? mapped : [...existing, ...mapped];
    }
    if (pairedSamples.length > 0 && !f.sampleIn.trim() && !f.sampleOut.trim()) {
      f.sampleIn = pairedSamples[0].input ?? "";
      f.sampleOut = pairedSamples[0].expected ?? "";
    }

    const parts = [];
    if (pairedHidden.length > 0) parts.push(`新增 ${pairedHidden.length} 组隐藏测试点`);
    if (pairedSamples.length > 0) parts.push(`识别 ${pairedSamples.length} 组样例`);
    imp.caseDropNotice = parts.length > 0 ? parts.join("，") : "未识别到可配对的 .in / .out / .ans 测试点。";
    const uniqOrphans = [...new Set(orphans)];
    if (uniqOrphans.length > 0) warnings.push(`未配对孤立文件：${uniqOrphans.join(", ")}`);
    imp.caseDropWarnings = [...new Set(warnings)];
  } catch (err) {
    imp.caseDropWarnings = [err?.message || "测试文件解析失败。"];
  }
  render();
}

async function runBatchImport() {
  const imp = state.problemImport;
  if (imp.busy) return;
  const targets = imp.queue.filter((q) => q.selected && !q.item.oversize);
  if (targets.length === 0) {
    imp.error = { message: "请至少勾选 1 道未超限的题目。", requestId: null };
    render();
    return;
  }
  imp.busy = true;
  imp.error = null;
  imp.notice = "";
  render();

  let okCount = 0;
  let failCount = 0;
  const pubMode = imp.publishMode || "draft";

  for (const row of targets) {
    const item = row.item;
    const pid = (item.problem_id || "").trim();
    const rev = (item.revision || "v1").trim() || "v1";
    if (!pid) {
      row.status = "error";
      row.statusMsg = "题号不能为空";
      failCount += 1;
      render();
      continue;
    }
    row.status = "importing";
    row.statusMsg = "";
    render();
    try {
      const draftPayload = buildDraftPayload(item);
      await API.saveTeacherProblemDraft(pid, rev, draftPayload);
      if (item.judgeMode === "checker" && item.checkerSource) {
        await API.setTeacherProblemDraftJudge(pid, rev, { mode: "checker", source: item.checkerSource });
      } else if (item.judgeMode === "interactive" && item.interactorSource) {
        await API.setTeacherProblemDraftJudge(pid, rev, { mode: "interactive", source: item.interactorSource });
      }
      if (Array.isArray(item.references) && item.references.length > 0) {
        await API.saveTeacherProblemReferences(pid, rev, item.references).catch(() => {});
      }
      if (pubMode !== "draft") {
        await API.publishTeacherProblemDraft(pid, rev, { visibility: pubMode });
        row.status = "published";
      } else {
        row.status = "saved";
      }
      okCount += 1;
    } catch (err) {
      row.status = "error";
      row.statusMsg = formatApiErr(err).message;
      failCount += 1;
    }
    render();
  }

  imp.busy = false;
  imp.notice = `导入完成：成功 ${okCount} 题${failCount > 0 ? `，失败 ${failCount} 题` : ""}。`;
  if (okCount > 0) {
    await Promise.all([loadLiveTeacherProblems(), loadLiveProblems({ append: false, silent: true })]);
  }
  render();
}

async function exportRevisionToJson(pid, rev, isPublished) {
  try {
    const detail = isPublished
      ? await API.getTeacherProblemRevision(pid, rev)
      : await API.getTeacherProblemDraft(pid, rev);
    const refsRes = await API.getTeacherProblemReferences(pid, rev).catch(() => null);
    const p = detail?.problem || {};
    const json = exportProblemToJson({
      problem_id: p.problem_id || pid,
      revision: p.revision || rev,
      title: p.title || pid,
      statement: p.statement || "",
      difficulty: p.difficulty || "unrated",
      tags: p.tags || [],
      limits: p.limits || { time_ms: 1000, memory_mib: 256 },
      samples: p.samples || [],
      hidden_cases: detail?.hidden_cases || [],
      subtasks: detail?.subtasks || [],
      checker_source: detail?.checker_source ?? null,
      interactor_source: detail?.interactor_source ?? null,
      references: refsRes?.references || [],
    });
    triggerJsonDownload(`${pid}-${rev || "v1"}.codenexus.json`, json);
    state.live.authorNotice = `已导出 ${pid} (${rev || "v1"}) JSON 题包。`;
    render();
  } catch (err) {
    state.live.authorError = formatApiErr(err);
    render();
  }
}

// ─── IDE Editor Lifecycle ────────────────────────────────────────────────
function destroyIdeEditor() {
  if (ideEditor) {
    resetIdeDraftState();
    try { ideEditor.destroy(); } catch {}
    ideEditor = null;
    ideMountedKey = null;
  }
}

function mountOrSyncIdeEditor() {
  const mountEl = document.getElementById("ide-editor-mount");
  const problem = getProblem(state.problemId);
  if (!mountEl || !problem) {
    destroyIdeEditor();
    return;
  }
  const editorLang = toEditorLang(state.language);
  const code = getCodeFor(problem, editorLang);
  const nextKey = getCodeDraftKey(problem.id, editorLang);

  if (ideEditor && (!ideEditor.isMountedIn || !ideEditor.isMountedIn(mountEl))) {
    destroyIdeEditor();
  }

  if (!ideEditor) {
    ideEditor = mountCodeEditor(mountEl, {
      language: editorLang,
      value: code,
      showSubmitHint: Boolean(state.live.viewer),
      onChange: (nextCode) => {
        const curProb = getProblem(state.problemId);
        if (!curProb) return;
        const eLang = toEditorLang(state.language);
        if (ideMountedKey !== currentIdeKey()) return;
        state.codeDrafts[ideMountedKey] = nextCode;
        state.live.pendingSubmit = null;
        scheduleCloudDraftSync(curProb.id, eLang, nextCode);
      },
      onSubmit: () => {
        runLiveSubmission();
      },
      onRunSample: () => {
        runLiveSample();
      },
      onReset: () => {
        const curProb = getProblem(state.problemId);
        if (!curProb) return "";
        const eLang = toEditorLang(state.language);
        delete state.codeDrafts[getCodeDraftKey(curProb.id, eLang)];
        state.live.pendingSubmit = null;
        return getStarterFor(curProb, eLang);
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

function clampNumber(val, min, max) {
  const n = Number(val);
  if (!Number.isFinite(n)) return min;
  return Math.min(max, Math.max(min, n));
}

function loadIdeSplitPreference() {
  try {
    const raw = localStorage.getItem(IDE_SPLIT_STORAGE_KEY);
    if (!raw) return;
    const parsed = JSON.parse(raw);
    if (parsed && typeof parsed.leftPct === "number") {
      state.ideLeftPct = clampNumber(parsed.leftPct, IDE_LEFT_MIN, IDE_LEFT_MAX);
    }
    if (parsed && typeof parsed.drawerHeight === "number") {
      state.ideDrawerHeight = clampNumber(parsed.drawerHeight, IDE_DRAWER_MIN, 560);
    }
    if (parsed && typeof parsed.fontSize === "number") {
      state.ideFontSize = clampNumber(parsed.fontSize, 12, 20);
    }
  } catch {}
}

function saveIdeSplitPreference() {
  try {
    localStorage.setItem(
      IDE_SPLIT_STORAGE_KEY,
      JSON.stringify({
        leftPct: Math.round(state.ideLeftPct * 10) / 10,
        drawerHeight: Math.round(state.ideDrawerHeight),
        fontSize: Math.round((Number(state.ideFontSize) || 13.5) * 2) / 2,
      })
    );
  } catch {}
}

function getMaxIdeDrawerHeight() {
  const rightPane = document.getElementById("ide-right-pane");
  if (!rightPane) return 560;
  const h = rightPane.getBoundingClientRect().height;
  if (!h) return 560;
  return Math.max(IDE_DRAWER_MIN, Math.floor(h - IDE_EDITOR_MIN - 10));
}

function applyIdeSplitLayout() {
  const splitEl = document.getElementById("ide-split");
  const resX = document.getElementById("ide-resizer-x");
  const resY = document.getElementById("ide-resizer-y");
  const drawerEl = document.getElementById("ide-judge-drawer");
  const pct = clampNumber(state.ideLeftPct, IDE_LEFT_MIN, IDE_LEFT_MAX);
  state.ideLeftPct = pct;
  if (splitEl) splitEl.style.setProperty("--ide-left-pct", `${pct}%`);
  if (resX) resX.setAttribute("aria-valuenow", String(Math.round(pct)));

  const maxH = getMaxIdeDrawerHeight();
  const h = clampNumber(state.ideDrawerHeight, IDE_DRAWER_MIN, maxH);
  if (resY) {
    resY.setAttribute("aria-valuemax", String(maxH));
    resY.setAttribute("aria-valuenow", String(Math.round(h)));
  }
  if (drawerEl) {
    drawerEl.classList.toggle("is-collapsed", state.drawerCollapsed);
    drawerEl.style.height = state.drawerCollapsed ? "" : `${Math.round(h)}px`;
  }
}

function updateIdeInPlace() {
  const vm = getIdeViewModel();
  const ctxSlot = document.getElementById("ide-context-slot");
  const leftPane = document.getElementById("ide-left-pane");
  const editorBar = document.getElementById("ide-editor-bar");
  const judgeDrawer = document.getElementById("ide-judge-drawer");
  const prevLeftScroll = leftPane?.querySelector(".ide-left__body")?.scrollTop ?? 0;
  const prevDrawerScroll = judgeDrawer?.querySelector(".judge-drawer__body")?.scrollTop ?? 0;
  if (ctxSlot) {
    ctxSlot.innerHTML = renderIdeContextBannerHtml(state, vm);
    translateDomTree(ctxSlot);
  }
  if (leftPane) {
    leftPane.innerHTML = renderIdeLeftPaneInner(state, vm);
    translateDomTree(leftPane);
    const nextLeftBody = leftPane.querySelector(".ide-left__body");
    if (nextLeftBody && prevLeftScroll > 0) nextLeftBody.scrollTop = prevLeftScroll;
  }
  if (editorBar) {
    editorBar.innerHTML = renderIdeEditorBarInner(state, vm, viewCtx);
    translateDomTree(editorBar);
  }
  const tplSlot = document.getElementById("ide-template-bar-slot");
  if (tplSlot) {
    tplSlot.innerHTML = state.ideTemplateSaveOpen && vm.viewer.canSubmit && vm.problem
      ? `
        <form id="form-ide-save-template" class="tpl-inline-bar" novalidate>
          <input id="ide-tpl-name" class="field-input" type="text" value="${escapeHtml(state.ideTemplateName || "")}" placeholder="输入模板名称（如 快读模板）" required>
          <label class="check-row">
            <input id="ide-tpl-default" type="checkbox" ${state.ideTemplateDefault ? "checked" : ""}>
            <span>设为该语言默认模板</span>
          </label>
          <button class="btn btn--primary btn--sm" type="submit">保存模板</button>
          <button class="btn btn--quiet btn--sm" type="button" data-action="toggle-ide-template-save">取消</button>
        </form>
      `
      : "";
    translateDomTree(tplSlot);
  }
  if (judgeDrawer) {
    judgeDrawer.innerHTML = renderIdeJudgeDrawerInner(state, vm);
    translateDomTree(judgeDrawer);
    const nextDrawerBody = judgeDrawer.querySelector(".judge-drawer__body");
    if (nextDrawerBody && prevDrawerScroll > 0) nextDrawerBody.scrollTop = prevDrawerScroll;
  }
  applyIdeSplitLayout();
  mountOrSyncIdeEditor();
  applyIdeFontSize();
  if (ideEditor && typeof ideEditor.updateLocale === "function") {
    ideEditor.updateLocale();
  }
}

// ─── Shell Chrome, Sidebar & Account Popover ─────────────────────────────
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
  state.ideAutoCollapsed = false;
  if (persist) {
    state.sidebarPreferenceSet = true;
    try {
      localStorage.setItem(SIDEBAR_STORAGE_KEY, state.sidebarCollapsed ? "collapsed" : "expanded");
    } catch {}
  }
  syncShellChrome();
}

function syncSidebarForView() {
  if (state.sidebarPreferenceSet) return;
  if (state.view === "ide") {
    if (!state.sidebarCollapsed) {
      state.sidebarCollapsed = true;
      state.ideAutoCollapsed = true;
    }
  } else if (state.ideAutoCollapsed) {
    state.sidebarCollapsed = false;
    state.ideAutoCollapsed = false;
  }
}

function syncShellChrome() {
  const shell = document.getElementById("app-shell");
  if (shell) {
    const authStandalone = state.view === "auth" || isGuestPortalLocked();
    shell.classList.toggle("is-rail", state.sidebarCollapsed);
    shell.classList.toggle("is-menu-open", state.mobileMenuOpen && !authStandalone);
    shell.classList.toggle("is-auth-standalone", authStandalone);
    shell.classList.toggle("is-ide-focus", state.view === "ide" && Boolean(state.ideFocusMode) && !isGuestPortalLocked());
  }

  const toggleBtn = document.getElementById("sidebar-toggle");
  if (toggleBtn) {
    const expanded = !state.sidebarCollapsed;
    toggleBtn.setAttribute("aria-expanded", String(expanded));
    toggleBtn.setAttribute("aria-label", tr(expanded ? "收起侧栏" : "展开侧栏"));
    toggleBtn.setAttribute("title", tr(expanded ? "收起侧栏 (⌘B)" : "展开侧栏 (⌘B)"));
    toggleBtn.innerHTML = expanded ? ICONS.sidebarCollapse : ICONS.sidebarExpand;
  }

  const mode = document.documentElement.dataset.mode || "light";
  const themeBtn = document.getElementById("theme-toggle");
  if (themeBtn) {
    const nextLabel = tr(mode === "dark" ? "切换浅色主题" : "切换深色主题");
    themeBtn.setAttribute("aria-label", nextLabel);
    themeBtn.setAttribute("title", nextLabel);
    themeBtn.innerHTML = mode === "dark" ? ICONS.sun : ICONS.moon;
  }

  const bellBtn = document.getElementById("notif-bell-btn");
  const bellBadge = document.getElementById("notif-bell-badge");
  if (bellBtn) {
    const signedIn = Boolean(state.live.viewer);
    bellBtn.hidden = !signedIn;
    if (bellBadge) {
      const totalUnread = (state.live.notifications?.unread_count || 0) + (state.live.directMessages?.unread_messages || 0);
      bellBadge.hidden = !signedIn || totalUnread <= 0;
      bellBadge.textContent = totalUnread > 99 ? "99+" : String(totalUnread);
    }
  }

  syncStaticShellLocale();
  renderAccountPopover();
}

function renderAccountPopover() {
  const pop = document.getElementById("persona-popover");
  const trigger = document.getElementById("persona-popover-btn");
  if (trigger) trigger.setAttribute("aria-expanded", String(state.personaPopoverOpen));
  if (!pop) return;
  pop.hidden = !state.personaPopoverOpen;
  if (!state.personaPopoverOpen) return;

  const viewer = state.live.viewer;
  if (viewer) {
    const roleLabel = viewer.role === "teacher" ? "任课教师" : "注册学生";
    pop.innerHTML = `
      <div class="persona-popover__surface">
        <div class="persona-popover__head">
          <span class="persona-popover__label">当前账号</span>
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
      <div class="persona-popover__surface">
        <div class="persona-popover__head">
          <span class="persona-popover__label">未登录</span>
        </div>
        <div class="persona-popover__list">
          <button class="account-menu-btn" type="button" data-nav="auth">登录 / 注册</button>
        </div>
      </div>
    `;
  }
  translateDomTree(pop);
}

async function handleLiveLogout() {
  disconnectUserEventStream();
  const prevViewerId = state.live.viewer?.id || null;
  clearLocalDraftsForAccount(prevViewerId);
  try { await API.logoutSession(); } catch {}
  try {
    const bs = await API.getBootstrap();
    applyBootstrap(bs);
  } catch {
    state.live.viewer = null;
    state.live.entries = ["practice"];
  }
  clearLiveUserCaches();
  state.authTab = "login";
  state.authError = "";
  state.authNotice = "";
  state.mobileMenuOpen = false;
  state.personaPopoverOpen = false;
  state.inspectedCell = null;
  if (["classroom", "create-assignment", "create-contest", "create-problem", "ops", "profile"].includes(state.view)) {
    state.view = "home";
  }
  await hydrateLiveInitialData();
  render();
  if (!["home", "problems", "leaderboard", "contests"].includes(state.view)) {
    loadLiveDataForCurrentView();
  }
}

function resetIdeLiveTransient() {
  state.live.sampleRunResult = null;
  state.live.sampleRunError = null;
  state.live.sampleBatchResults = null;
  state.live.activeSubmission = null;
  state.live.pendingSubmit = null;
  state.live.selectedSampleId = null;
  state.live.drawerMode = "submission";
  resetIdeDraftState();
  state.live.problemNotice = "";
  state.live.reportDiscError = null;
  state.reportDiscId = 0;
  state.aiHint.error = "";
  state.aiHint.result = null;
  state.aiHint.disclaimer = "";
  state.aiHint.busy = false;
  state.discussionForm.open = false;
  state.discussionForm.error = null;
}

// ─── Command Palette (⌘K) ────────────────────────────────────────────────
function buildCommandGroups(query) {
  const viewer = getViewer();
  const q = query.trim().toLowerCase();
  const problems = state.live.problems;
  const contests = state.live.contests;

  const goView = (nextView) => {
    state.view = nextView;
    syncSidebarForView();
    render();
    loadLiveDataForCurrentView();
  };

  const navItems = [
    { id: "nav:home", title: "首页", meta: "", kbd: "", keywords: "home 首页", run: () => goView("home") },
    { id: "nav:problems", title: "题库", meta: problems.length ? String(problems.length) : "", kbd: "", keywords: "problems 题库", run: () => goView("problems") },
    { id: "nav:ide", title: "做题", meta: state.problemId || "", kbd: "", keywords: "ide code 做题", run: () => goView("ide") },
    { id: "nav:contests", title: "竞赛", meta: contests.length ? String(contests.length) : "", kbd: "", keywords: "contests 竞赛 比赛", run: () => goView("contests") },
    { id: "nav:leaderboard", title: "排名", meta: "", kbd: "", keywords: "leaderboard 排名 排行", run: () => goView("leaderboard") },
  ];
  if (viewer.canSubmit) {
    navItems.push(
      { id: "nav:community", title: "社区协作", meta: "", kbd: "", keywords: "community notifications messages groups feed 社区 消息 私信 小组 动态", run: () => goView("community") },
      { id: "nav:profile", title: "个人主页", meta: `@${viewer.handle}`, kbd: "", keywords: "profile 个人", run: () => goView("profile") }
    );
  }
  if (viewer.hasClassroom) {
    navItems.push({ id: "nav:classroom", title: viewer.isTeacher ? "班级作业" : "我的作业", meta: "", kbd: "", keywords: "classroom 班级 作业", run: () => goView("classroom") });
  }
  if (viewer.isTeacher) {
    navItems.push(
      { id: "nav:create-assignment", title: "新建作业", meta: "", kbd: "", keywords: "assignment 新建作业", run: () => goView("create-assignment") },
      { id: "nav:create-contest", title: "新建比赛", meta: "", kbd: "", keywords: "contest 新建比赛", run: () => goView("create-contest") },
      { id: "nav:create-problem", title: "出题与版本管理", meta: "", kbd: "", keywords: "problem 出题 版本 查重", run: () => goView("create-problem") },
      { id: "nav:ops", title: "判题运维", meta: "", kbd: "", keywords: "ops rejudge 运维 重判", run: () => goView("ops") }
    );
  }
  if (!state.live.viewer) {
    navItems.push({ id: "nav:auth", title: "登录 / 注册", meta: "", kbd: "", keywords: "auth login register 登录 注册", run: () => goView("auth") });
  }

  const actionItems = [
    { id: "act:sidebar", title: state.sidebarCollapsed ? "展开侧栏" : "收起侧栏", meta: "", kbd: "⌘B", keywords: "sidebar 侧栏", run: () => setSidebarCollapsed(!state.sidebarCollapsed, true) },
    { id: "act:shortcuts", title: "查看快捷键速查表", meta: "", kbd: "?", keywords: "shortcuts keyboard 快捷键 帮助", run: () => openShortcutsDialog() },
    {
      id: "act:theme",
      title: (document.documentElement.dataset.mode || "light") === "dark" ? "切换浅色主题" : "切换深色主题",
      meta: "",
      kbd: "",
      keywords: "theme dark light 主题 深色 浅色",
      run: () => {
        const next = (document.documentElement.dataset.mode || "light") === "dark" ? "light" : "dark";
        document.documentElement.dataset.mode = next;
        try { localStorage.setItem("codenexus-v2-mode", next); } catch {}
        syncShellChrome();
      },
    },
  ];
  if (state.live.viewer) {
    actionItems.push({
      id: "act:logout",
      title: "退出登录",
      meta: "",
      kbd: "",
      keywords: "logout 退出 登录",
      run: () => handleLiveLogout(),
    });
  }

  const problemItems = problems.map((p) => {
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
        syncSidebarForView();
        render();
        loadLiveProblemDetail(p.id);
      },
    };
  });

  const contestItems = contests.map((c) => ({
    id: `contest:${c.id}`,
    title: c.title && c.title !== c.id ? `${c.id} ${c.title}` : c.id,
    meta: c.format,
    kbd: "",
    keywords: `${c.id} ${c.title} ${c.format} ${c.statusLabel}`,
    run: () => {
      state.activeContestId = c.id;
      state.contestTab = "problems";
      state.view = "contest-room";
      syncSidebarForView();
      render();
      loadLiveContestRoom(c.id);
    },
  }));

  const rawGroups = [
    { label: "页面导航", items: navItems },
    { label: "快捷操作", items: actionItems },
    { label: "公开题目", items: problemItems },
    { label: "竞赛", items: contestItems },
  ];

  if (!q) {
    return rawGroups
      .filter((g) => g.items.length > 0)
      .map((g) => ({
        label: g.label,
        items: g.label === "公开题目" ? g.items.slice(0, 5) : g.items,
      }));
  }

  const looksLikeCode = /^[pbtu]?\d+$/i.test(q);
  const orderedGroups = looksLikeCode
    ? [rawGroups[2], rawGroups[3], rawGroups[0], rawGroups[1]]
    : rawGroups;

  return orderedGroups
    .map((g) => {
      const matched = g.items.filter((it) => `${it.title} ${it.meta} ${it.keywords}`.toLowerCase().includes(q));
      if (g.label === "公开题目") {
        matched.sort((a, b) => {
          const aid = a.id.slice(5).toLowerCase();
          const bid = b.id.slice(5).toLowerCase();
          const aExact = aid === q ? 0 : aid.startsWith(q) ? 1 : aid.includes(q) ? 2 : 3;
          const bExact = bid === q ? 0 : bid.startsWith(q) ? 1 : bid.includes(q) ? 2 : 3;
          return aExact - bExact;
        });
      }
      return { label: g.label, items: matched };
    })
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
    body.innerHTML = `<div class="cmd-dialog__empty">${escapeHtml(tr("未找到匹配项"))}</div>`;
    return;
  }

  let idx = 0;
  body.innerHTML = groups
    .map(
      (g) => `
      <div class="cmd-group">
        <div class="cmd-group__label">${escapeHtml(tr(g.label))}</div>
        ${g.items
          .map((item) => {
            const cur = idx++;
            return `
              <button class="cmd-item ${cur === state.cmdActiveIndex ? "is-active" : ""}" type="button" data-cmd-idx="${cur}">
                <span class="cmd-item__title">${escapeHtml(tr(item.title))}</span>
                ${item.meta ? `<span class="cmd-item__meta">${escapeHtml(tr(item.meta))}</span>` : ""}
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

let cmdClosedAt = 0;
let lastCmdTrigger = null;
let releaseDrawerTrap = null;
let lastDrawerOpenKey = "";

function openCommandPalette() {
  if (Date.now() - cmdClosedAt < 180) return;
  const dialog = document.getElementById("cmd-dialog");
  if (!dialog) return;
  lastCmdTrigger = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  if (document.activeElement && typeof document.activeElement.blur === "function") {
    try { document.activeElement.blur(); } catch {}
  }

  state.personaPopoverOpen = false;
  syncShellChrome();
  state.cmdQuery = "";
  state.cmdActiveIndex = 0;
  const input = document.getElementById("cmd-input");
  if (input) input.value = "";
  renderCommandList();
  if (!dialog.open) dialog.showModal();
  if (input) input.focus();
}

function closeCommandPalette() {
  cmdClosedAt = Date.now();
  const dialog = document.getElementById("cmd-dialog");
  if (dialog && dialog.open) dialog.close();
  const target = (lastCmdTrigger && lastCmdTrigger.isConnected) ? lastCmdTrigger : document.getElementById("app-main");
  lastCmdTrigger = null;
  if (target && typeof target.focus === "function") {
    try { target.focus({ preventScroll: true }); } catch {}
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
  if (!problem) return;
  const [kind, idxStr] = String(which || "in").split(":");
  const idx = idxStr !== undefined && /^\d+$/.test(idxStr) ? Number(idxStr) : 0;
  const sample = Array.isArray(problem.samples) ? problem.samples[idx] : null;
  const text = kind === "out" ? (sample?.expected ?? "") : (sample?.input ?? "");
  clearTimeout(btn._copyTimer);
  btn.removeAttribute("data-copied");
  btn.removeAttribute("data-failed");
  copyTextSafe(text).then((ok) => {
    if (btn.isConnected) {
      btn.setAttribute(ok ? "data-copied" : "data-failed", "");
      btn.textContent = tr(ok ? "已复制 ✓" : "复制失败");
      btn._copyTimer = setTimeout(() => {
        if (btn.isConnected) {
          btn.removeAttribute("data-copied");
          btn.removeAttribute("data-failed");
          btn.textContent = tr("复制");
        }
      }, 1600);
    }
    showToast(ok ? (kind === "out" ? "已复制样例输出" : "已复制样例输入") : "复制失败", ok ? "ok" : "error");
  });
}

function renderSiteAnnouncements() {
  const el = document.getElementById("site-announcements");
  if (!el) return;
  if (isGuestPortalLocked()) {
    el.hidden = true;
    el.innerHTML = "";
    el.dataset.renderKey = "guest-locked";
    return;
  }
  const visible = (state.live.announcements || []).filter((a) => a.active && !state.dismissedAnnIds.has(a.id));
  const localeTag = isEnglish() ? "en" : "zh";
  const renderKey = `${localeTag}:${visible.map((a) => `${a.id}:${a.severity}:${a.title}:${a.body}`).join("|")}`;
  if (el.dataset.renderKey === renderKey) return;
  el.dataset.renderKey = renderKey;
  if (visible.length === 0) {
    el.hidden = true;
    el.innerHTML = "";
    return;
  }
  el.hidden = false;
  el.innerHTML = visible
    .map((a) => {
      const cls = a.severity === "warning"
        ? "site-ann site-ann--warning"
        : a.severity === "maintenance"
        ? "site-ann site-ann--maintenance"
        : "site-ann";
      return `
        <div class="${cls}">
          <div class="site-ann__content">
            <span class="site-ann__title">${escapeHtml(a.title)}</span>
            <span class="site-ann__body">${escapeHtml(a.body)}</span>
          </div>
          <button class="btn btn--quiet btn--sm" type="button" data-dismiss-ann="${escapeHtml(a.id)}" aria-label="关闭公告">✕</button>
        </div>
      `;
    })
    .join("");
  translateDomTree(el);
}

function scrollChatMessagesToBottom() {
  const el = document.getElementById("chat-messages-scroll");
  if (el) el.scrollTop = el.scrollHeight;
}

// ─── Master Shell Render ─────────────────────────────────────────────────
function render() {
  renderSiteAnnouncements();
  const viewer = getViewer();
  const lvl = resolveUserLevel(viewer.practiceScore);
  const probCount = getCatalogTotal();
  const contestCount = state.live.contests.length;
  const loadedAssignCounts = Object.values(state.live.assignmentsByClass || {}).reduce((acc, arr) => acc + (Array.isArray(arr) ? arr.length : 0), 0);
  const classCount = viewer.isTeacher
    ? state.live.classes.length
    : loadedAssignCounts;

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
        ${probCount > 0 ? `<span class="nav-item__count">${probCount}</span>` : ""}
      </button>
      <button class="nav-item" type="button" data-nav="tracks" aria-current="${state.view === "tracks" ? "page" : "false"}" title="训练营">
        ${ICONS.book}
        <span class="nav-item__label">训练营</span>
      </button>
      <button class="nav-item" type="button" data-nav="ide" aria-current="${state.view === "ide" ? "page" : "false"}" title="做题">
        ${ICONS.code}
        <span class="nav-item__label">做题</span>
      </button>
      <button class="nav-item" type="button" data-nav="submissions" aria-current="${state.view === "submissions" ? "page" : "false"}" title="评测记录">
        ${ICONS.activity}
        <span class="nav-item__label">评测记录</span>
      </button>
      ${
        viewer.canSubmit
          ? `
        <button class="nav-item" type="button" data-nav="contests" aria-current="${state.view === "contests" || state.view === "contest-room" ? "page" : "false"}" title="竞赛">
          ${ICONS.trophy}
          <span class="nav-item__label">竞赛</span>
          ${contestCount > 0 ? `<span class="nav-item__count">${contestCount}</span>` : ""}
        </button>
      `
          : ""
      }
      <button class="nav-item" type="button" data-nav="leaderboard" aria-current="${state.view === "leaderboard" ? "page" : "false"}" title="排名">
        ${ICONS.rank}
        <span class="nav-item__label">排名</span>
      </button>
      ${
        viewer.canSubmit
          ? `
        <button class="nav-item" type="button" data-nav="community" aria-current="${state.view === "community" ? "page" : "false"}" title="社区广场">
          ${ICONS.compass}
          <span class="nav-item__label">社区广场</span>
          ${(state.live.notifications?.unread_count || 0) > 0 ? `<span class="nav-item__count">${state.live.notifications.unread_count}</span>` : ""}
        </button>
        <button class="nav-item" type="button" data-nav="profile" aria-current="${state.view === "profile" ? "page" : "false"}" title="个人">
          ${ICONS.user}
          <span class="nav-item__label">个人</span>
        </button>
      `
          : ""
      }
    </div>

    ${
      viewer.hasClassroom
        ? `
      <div class="nav-group" role="group" aria-label="班级教学">
        <div class="nav-group__label">班级教学</div>
        <button class="nav-item" type="button" data-nav="classroom" aria-current="${state.view === "classroom" ? "page" : "false"}" title="${viewer.isTeacher ? "班级作业" : "我的作业"}">
          ${ICONS.school}
          <span class="nav-item__label">${viewer.isTeacher ? "班级作业" : "我的作业"}</span>
          ${classCount > 0 ? `<span class="nav-item__count">${classCount}</span>` : ""}
        </button>
        ${
          viewer.isTeacher
            ? `
          <button class="nav-item" type="button" data-nav="create-assignment" aria-current="${state.view === "create-assignment" ? "page" : "false"}" title="新建作业">
            ${ICONS.plus}
            <span class="nav-item__label">新建作业</span>
          </button>
          <button class="nav-item" type="button" data-nav="create-contest" aria-current="${state.view === "create-contest" ? "page" : "false"}" title="新建比赛">
            ${ICONS.plus}
            <span class="nav-item__label">新建比赛</span>
          </button>
          <button class="nav-item" type="button" data-nav="create-problem" aria-current="${state.view === "create-problem" ? "page" : "false"}" title="出题与版本">
            ${ICONS.plus}
            <span class="nav-item__label">出题与版本</span>
          </button>
          <button class="nav-item" type="button" data-nav="ops" aria-current="${state.view === "ops" ? "page" : "false"}" title="判题运维">
            ${ICONS.wrench}
            <span class="nav-item__label">判题运维</span>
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
  const footSub = !state.live.viewer
    ? "登录 / 注册"
    : viewer.isTeacher
    ? "任课教师"
    : `${lvl.name} · ${viewer.practiceScore} 分`;
  footEl.innerHTML = `
    <button
      class="user-chip-btn"
      id="persona-popover-btn"
      type="button"
      data-action="toggle-persona-popover"
      aria-expanded="${state.personaPopoverOpen}"
      aria-controls="persona-popover"
      title="${escapeHtml(state.live.viewer ? viewer.username : "登录 / 注册")}"
    >
      <span class="user-chip">
        <span class="user-chip__avatar" aria-hidden="true">${escapeHtml(viewer.initials)}</span>
        <span class="user-chip__meta">
          <span class="user-chip__name ${state.live.viewer ? lvl.cls : ""}" ${state.live.viewer ? 'style="color: var(--lvl-tone)"' : ""}>${escapeHtml(viewer.username)}</span>
          <span class="user-chip__sub">${escapeHtml(footSub)}</span>
        </span>
      </span>
      <svg class="user-chip-btn__caret" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="m4.5 6.5 3.5 3.5 3.5-3.5"/></svg>
    </button>
  `;
  renderAccountPopover();

  const crumbs = {
    home: "首页",
    problems: "题库",
    tracks: "训练营",
    ide: state.problemId ? `做题 / ${state.problemId}` : "做题",
    submissions: "评测记录",
    contests: "竞赛",
    "contest-room": state.activeContestId ? `竞赛 / ${state.activeContestId}` : "竞赛",
    leaderboard: "排名",
    community: "社区广场",
    profile: "个人主页",
    user: state.publicUserId ? `选手 / ${state.publicUserId}` : "选手主页",
    classroom: viewer.isTeacher ? "班级作业" : "我的作业",
    "create-assignment": "新建作业",
    "create-contest": "新建比赛",
    "create-problem": "出题与版本管理",
    ops: "判题运维",
    auth: "账号登录",
  };
  document.getElementById("topbar-crumb").textContent = tr(crumbs[state.view] || "CodeNexus");
  translateDomTree(document.getElementById("sidebar-nav"));
  translateDomTree(footEl);

  const mainEl = document.getElementById("app-main");
  const guestLocked = isGuestPortalLocked();
  const effectiveView = guestLocked ? "auth" : state.view;
  const sameView = lastRenderedView === effectiveView;
  const prevWinY = sameView ? (window.scrollY || 0) : 0;
  const prevMainScroll = sameView ? (mainEl.scrollTop || 0) : 0;
  const focusSnap = captureFocusSnapshot(mainEl);
  mainEl.classList.toggle("is-ide", effectiveView === "ide");

  if (effectiveView === "ide") {
    const vm = getIdeViewModel();
    const mountEl = document.getElementById("ide-editor-mount");
    if (ideEditor && mountEl && (!ideEditor.isMountedIn || ideEditor.isMountedIn(mountEl))) {
      updateIdeInPlace();
    } else {
      destroyIdeEditor();
      mainEl.innerHTML = renderIdeView(state, vm, viewCtx);
      translateDomTree(mainEl);
      applyIdeSplitLayout();
      mountOrSyncIdeEditor();
      applyIdeFontSize();
    }
  } else {
    destroyIdeEditor();
    if (effectiveView === "auth") mainEl.innerHTML = renderAuthView(state);
    else if (effectiveView === "home") mainEl.innerHTML = renderHomeView(state, viewCtx);
    else if (effectiveView === "problems") mainEl.innerHTML = renderProblemsView(state, viewCtx);
    else if (effectiveView === "tracks") mainEl.innerHTML = renderTracksView(state, viewCtx);
    else if (effectiveView === "submissions") mainEl.innerHTML = renderSubmissionsFeedView(state);
    else if (effectiveView === "contests") mainEl.innerHTML = renderContestsView(state, viewCtx);
    else if (effectiveView === "contest-room") mainEl.innerHTML = renderContestRoomView(state, viewCtx);
    else if (effectiveView === "leaderboard") mainEl.innerHTML = renderLeaderboardView(state, viewCtx);
    else if (effectiveView === "community") mainEl.innerHTML = renderCommunityView(state, viewCtx);
    else if (effectiveView === "profile") mainEl.innerHTML = renderProfileView(state, viewCtx);
    else if (effectiveView === "user") mainEl.innerHTML = renderPublicUserView(state, viewCtx);
    else if (effectiveView === "classroom") mainEl.innerHTML = renderClassroomView(state, viewCtx);
    else if (effectiveView === "create-assignment") mainEl.innerHTML = renderCreateAssignmentView(state, viewCtx);
    else if (effectiveView === "create-contest") mainEl.innerHTML = renderCreateContestView(state, viewCtx);
    else if (effectiveView === "create-problem") mainEl.innerHTML = renderCreateProblemView(state, viewCtx);
    else if (effectiveView === "ops") mainEl.innerHTML = renderOpsView(state, viewCtx);
    translateDomTree(mainEl);
    if (sameView) {
      if (prevMainScroll > 0) mainEl.scrollTop = prevMainScroll;
      if (prevWinY > 0 && Math.abs((window.scrollY || 0) - prevWinY) > 4) {
        window.scrollTo(0, prevWinY);
      }
    } else {
      mainEl.scrollTop = 0;
      if ((window.scrollY || 0) > 0) window.scrollTo(0, 0);
    }
  }
  lastRenderedView = effectiveView;

  if (state.live.viewer) {
    const dmScroll = document.getElementById("chat-messages-scroll");
    if (dmScroll && state.view === "community" && state.communityTab === "messages") {
      dmScroll.scrollTop = dmScroll.scrollHeight;
    }
  }
  restoreFocusSnapshot(focusSnap);

  const drawerRoot = document.getElementById("drawer-root");
  const drawerKey = state.inspectedCell
    ? `${state.inspectedCell.handle || ""}:${state.inspectedCell.liveAssignmentId || ""}:${state.inspectedCell.problemId || ""}`
    : "";
  drawerRoot.innerHTML = renderInspectorDrawer(state);
  translateDomTree(drawerRoot);
  if (drawerKey && drawerKey !== lastDrawerOpenKey) {
    if (releaseDrawerTrap) releaseDrawerTrap();
    const dlg = drawerRoot.querySelector('[role="dialog"]');
    releaseDrawerTrap = dlg
      ? activateModalFocusTrap(dlg, {
          onEscape: () => {
            state.drawer.open = false;
            render();
          },
        })
      : null;
  } else if (!drawerKey && lastDrawerOpenKey) {
    if (releaseDrawerTrap) {
      releaseDrawerTrap();
      releaseDrawerTrap = null;
    }
  }
  lastDrawerOpenKey = drawerKey;
  writeUrlState();
  tickContestCountdowns();
}

// ─── Event Delegation ────────────────────────────────────────────────────
document.addEventListener("click", (e) => {
  const cmdDialog = document.getElementById("cmd-dialog");
  if (cmdDialog && e.target === cmdDialog) {
    closeCommandPalette();
    return;
  }
  const shortcutsDialog = document.getElementById("shortcuts-dialog");
  if (shortcutsDialog && e.target === shortcutsDialog) {
    closeShortcutsDialog();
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

  const loadSampleCustomBtn = e.target.closest("[data-load-sample-custom]");
  if (loadSampleCustomBtn) {
    const idx = Number(loadSampleCustomBtn.dataset.loadSampleCustom) || 0;
    const problem = getProblem(state.problemId);
    const sample = Array.isArray(problem?.samples) ? problem.samples[idx] : null;
    if (sample) {
      state.live.selectedSampleId = "__custom__";
      state.live.customSampleInput = sample.input ?? "";
      state.live.customSampleExpected = sample.expected ?? "";
      state.live.drawerMode = "sample";
      state.drawerCollapsed = false;
      render();
      document.getElementById("ide-custom-input")?.focus();
      showToast(`已载入样例 #${idx + 1} 到自测区`, "info");
    }
    return;
  }

  const favBtn = e.target.closest("[data-toggle-fav]");
  if (favBtn) {
    toggleLiveFavorite(favBtn.dataset.toggleFav);
    return;
  }

  const removeSubtaskBtn = e.target.closest("[data-remove-subtask]");
  if (removeSubtaskBtn) {
    const idx = Number(removeSubtaskBtn.dataset.removeSubtask);
    const list = state.problemForm.subtasks || [];
    state.problemForm.subtasks = list
      .filter((_, i) => i !== idx)
      .map((st, newIdx) => ({
        ...st,
        dependsOn: (st.dependsOn || [])
          .filter((d) => d !== idx)
          .map((d) => (d > idx ? d - 1 : d))
          .filter((d) => d < newIdx),
      }));
    render();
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
    if (["ide", "problems", "home", "submissions"].includes(state.view)) {
      state.ideContext = "public";
    }
    state.mobileMenuOpen = false;
    state.personaPopoverOpen = false;
    state.inspectedCell = null;
    syncSidebarForView();
    render();
    loadLiveDataForCurrentView();
    return;
  }

  const diffChip = e.target.closest("[data-diff-chip]");
  if (diffChip) {
    state.difficulty = diffChip.dataset.diffChip;
    render();
    loadLiveProblems({ append: false });
    return;
  }

  const openDiffBtn = e.target.closest("[data-open-diff]");
  if (openDiffBtn) {
    state.difficulty = openDiffBtn.dataset.openDiff;
    state.view = "problems";
    state.mobileMenuOpen = false;
    syncSidebarForView();
    render();
    loadLiveProblems({ append: false });
    return;
  }

  const openLearnerBtn = e.target.closest("[data-open-learner]");
  if (openLearnerBtn) {
    state.lbSelectedHandle = openLearnerBtn.dataset.openLearner;
    state.lbTier = "all";
    state.lbSearch = "";
    state.view = "leaderboard";
    state.mobileMenuOpen = false;
    syncSidebarForView();
    render();
    loadLiveRankings({ append: false });
    return;
  }

  const openUserBtn = e.target.closest("[data-open-user]");
  if (openUserBtn) {
    const uid = openUserBtn.dataset.openUser;
    if (uid) {
      state.publicUserId = uid;
      state.view = "user";
      state.mobileMenuOpen = false;
      syncSidebarForView();
      render();
      loadLivePublicUser(uid);
    }
    return;
  }

  const dismissAnnBtn = e.target.closest("[data-dismiss-ann]");
  if (dismissAnnBtn) {
    state.dismissedAnnIds.add(Number(dismissAnnBtn.dataset.dismissAnn));
    renderSiteAnnouncements();
    return;
  }

  const plagPairBtn = e.target.closest("[data-plag-pair-idx]");
  if (plagPairBtn) {
    state.plagSelectedIdx = Number(plagPairBtn.dataset.plagPairIdx) || 0;
    render();
    return;
  }

  const deactAnnBtn = e.target.closest("[data-deactivate-ann]");
  if (deactAnnBtn) {
    const annId = Number(deactAnnBtn.dataset.deactivateAnn);
    state.ops.annError = null;
    state.ops.annNotice = "";
    API.deactivateOpsAnnouncement(annId)
      .then(() => {
        state.ops.annNotice = "公告已下线。";
        return Promise.all([
          loadLiveOpsAnnouncements({ silent: true }),
          API.listActiveAnnouncements().then((r) => { state.live.announcements = r?.announcements || []; }).catch(() => {}),
        ]);
      })
      .catch((err) => { state.ops.annError = formatApiErr(err); })
      .finally(() => render());
    return;
  }

  const opsToggleRoleBtn = e.target.closest("[data-ops-toggle-role]");
  if (opsToggleRoleBtn) {
    const aid = opsToggleRoleBtn.dataset.opsToggleRole;
    const nextRole = opsToggleRoleBtn.dataset.nextRole;
    state.ops.accountsError = null;
    state.ops.accountsNotice = "";
    API.updateOpsAccount(aid, { role: nextRole })
      .then(() => {
        state.ops.accountsNotice = `已将账号 ${aid} 的角色调整为${nextRole === "teacher" ? "教师" : "学生"}。`;
        return loadLiveOpsAccounts({ silent: true });
      })
      .catch((err) => { state.ops.accountsError = formatApiErr(err); })
      .finally(() => render());
    return;
  }

  const opsToggleEnabledBtn = e.target.closest("[data-ops-toggle-enabled]");
  if (opsToggleEnabledBtn) {
    const aid = opsToggleEnabledBtn.dataset.opsToggleEnabled;
    const nextEnabled = opsToggleEnabledBtn.dataset.nextEnabled === "1";
    state.ops.accountsError = null;
    state.ops.accountsNotice = "";
    API.updateOpsAccount(aid, { enabled: nextEnabled })
      .then(() => {
        state.ops.accountsNotice = `已${nextEnabled ? "启用" : "禁用"}账号 ${aid}。`;
        return loadLiveOpsAccounts({ silent: true });
      })
      .catch((err) => { state.ops.accountsError = formatApiErr(err); })
      .finally(() => render());
    return;
  }

  const opsOpenResetBtn = e.target.closest("[data-ops-open-reset]");
  if (opsOpenResetBtn) {
    state.ops.resetTargetId = opsOpenResetBtn.dataset.opsOpenReset || "";
    render();
    return;
  }

  const opsToggleOpBtn = e.target.closest("[data-ops-toggle-operator]");
  if (opsToggleOpBtn) {
    const aid = opsToggleOpBtn.dataset.opsToggleOperator;
    const nextOp = opsToggleOpBtn.dataset.nextOp === "1";
    state.ops.accountsError = null;
    state.ops.accountsNotice = "";
    API.updateOpsAccount(aid, { is_site_operator: nextOp })
      .then(() => {
        state.ops.accountsNotice = nextOp ? `已授予 ${aid} 站级运维权限。` : `已撤销 ${aid} 站级运维权限。`;
        return loadLiveOpsAccounts({ silent: true });
      })
      .catch((err) => { state.ops.accountsError = formatApiErr(err); })
      .finally(() => render());
    return;
  }

  const opsOpenSchoolBtn = e.target.closest("[data-ops-open-school]");
  if (opsOpenSchoolBtn) {
    state.ops.schoolAdminTargetId = opsOpenSchoolBtn.dataset.opsOpenSchool || "";
    render();
    return;
  }

  const opsRemoveSchoolBtn = e.target.closest("[data-ops-remove-school]");
  if (opsRemoveSchoolBtn) {
    const aid = opsRemoveSchoolBtn.dataset.opsRemoveSchool;
    const sid = opsRemoveSchoolBtn.dataset.schoolId;
    if (!aid || !sid) return;
    state.ops.accountsError = null;
    state.ops.accountsNotice = "";
    API.updateOpsAccount(aid, { remove_school_admin: sid })
      .then(() => {
        state.ops.accountsNotice = `已撤销 ${aid} 在学校 ${sid} 的校管权限。`;
        return loadLiveOpsAccounts({ silent: true });
      })
      .catch((err) => { state.ops.accountsError = formatApiErr(err); })
      .finally(() => render());
    return;
  }

  const openClassTabBtn = e.target.closest("[data-open-classroom-tab]");
  if (openClassTabBtn) {
    state.classroomTab = openClassTabBtn.dataset.openClassroomTab;
    state.view = "classroom";
    state.mobileMenuOpen = false;
    syncSidebarForView();
    render();
    loadLiveClassesAndAssignments();
    return;
  }

  const openClassIdBtn = e.target.closest("[data-open-class-id]");
  if (openClassIdBtn) {
    state.classroomId = openClassIdBtn.dataset.openClassId;
    state.classroomTab = "grading";
    state.view = "classroom";
    state.mobileMenuOpen = false;
    syncSidebarForView();
    render();
    loadLiveClassesAndAssignments();
    return;
  }

  const lbTabBtn = e.target.closest("[data-lb-tab]");
  if (lbTabBtn) {
    state.lbTab = lbTabBtn.dataset.lbTab === "contests" ? "contests" : "practice";
    state.live.rankingPrefNotice = "";
    render();
    if (state.lbTab === "contests") {
      loadLiveContestRankings({ append: false });
    } else {
      loadLiveRankings({ append: false });
    }
    return;
  }

  const openContestRankBtn = e.target.closest("[data-open-contest-ranking]");
  if (openContestRankBtn) {
    state.lbTab = "contests";
    state.view = "leaderboard";
    state.mobileMenuOpen = false;
    syncSidebarForView();
    render();
    loadLiveDataForCurrentView();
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

  const lbContestTierBtn = e.target.closest("[data-lb-contest-tier]");
  if (lbContestTierBtn) {
    state.lbContestTier = lbContestTierBtn.dataset.lbContestTier;
    render();
    return;
  }

  const lbContestTierToggle = e.target.closest("[data-lb-contest-tier-toggle]");
  if (lbContestTierToggle) {
    const nextTier = lbContestTierToggle.dataset.lbContestTierToggle;
    state.lbContestTier = state.lbContestTier === nextTier ? "all" : nextTier;
    render();
    return;
  }

  const selectContestRow = e.target.closest("[data-select-contest-player]");
  if (selectContestRow) {
    state.lbSelectedContestHandle = selectContestRow.dataset.selectContestPlayer;
    render();
    return;
  }

  const openLiveAssignBtn = e.target.closest("[data-open-live-assignment]");
  if (openLiveAssignBtn) {
    e.preventDefault();
    const aid = openLiveAssignBtn.dataset.openLiveAssignment;
    const cid = openLiveAssignBtn.dataset.liveClass;
    const pid = openLiveAssignBtn.dataset.liveProblem || aid;
    const isHw = openLiveAssignBtn.dataset.liveHomework === "1";
    resetIdeLiveTransient();
    state.problemId = pid;
    state.ideContext = "assignment";
    state.live.ideClassId = cid;
    state.live.ideAssignmentId = aid;
    state.live.ideIsHomework = isHw;
    state.view = "ide";
    state.ideLeftTab = "statement";
    state.mobileMenuOpen = false;
    syncSidebarForView();
    render();
    loadLiveProblemDetail(pid);
    return;
  }

  const openApiKeysBtn = e.target.closest("[data-open-api-keys]");
  if (openApiKeysBtn) {
    state.view = "profile";
    state.profileTab = "api-keys";
    state.live.apiKeysNotice = "";
    state.mobileMenuOpen = false;
    syncSidebarForView();
    render();
    loadLiveApiKeys();
    loadLiveApiKeyAudit();
    return;
  }

  const openCommTabBtn = e.target.closest("[data-open-community-tab]");
  if (openCommTabBtn) {
    state.view = "community";
    state.communityTab = openCommTabBtn.dataset.openCommunityTab || "feed";
    state.mobileMenuOpen = false;
    syncSidebarForView();
    writeUrlState();
    render();
    loadLiveDataForCurrentView();
    return;
  }

  const openProfileTabBtn = e.target.closest("[data-open-profile-tab]");
  if (openProfileTabBtn) {
    state.view = "profile";
    state.profileTab = openProfileTabBtn.dataset.openProfileTab || "overview";
    state.mobileMenuOpen = false;
    syncSidebarForView();
    writeUrlState();
    render();
    loadLiveDataForCurrentView();
    return;
  }

  const commTabBtn = e.target.closest("[data-comm-tab]");
  if (commTabBtn) {
    state.communityTab = commTabBtn.dataset.commTab || "feed";
    if (commTabBtn.dataset.feedScope) {
      state.communityFeedScope = commTabBtn.dataset.feedScope;
    }
    writeUrlState();
    render();
    if (state.communityTab === "notifications") loadLiveNotifications().then(() => render());
    else if (state.communityTab === "messages") loadLiveDirectMessages(state.dmPeer).then(() => { render(); scrollChatMessagesToBottom(); });
    else if (state.communityTab === "groups") loadLiveStudyGroups().then(() => render());
    else if (state.communityTab === "feed") Promise.all([loadLiveFollowingAndFeed(), loadLiveRecentFeed({ silent: true })]).then(() => render());
    else if (state.communityTab === "moderation") loadLiveModerationReports(state.moderationFilter || "open").then(() => render());
    return;
  }

  const feedScopeBtn = e.target.closest("[data-feed-scope]");
  if (feedScopeBtn) {
    state.communityFeedScope = feedScopeBtn.dataset.feedScope || "all";
    render();
    return;
  }

  const homeDiffBtn = e.target.closest("[data-home-diff]");
  if (homeDiffBtn) {
    state.homeDiffFilter = homeDiffBtn.dataset.homeDiff || "all";
    render();
    return;
  }

  const homeSubTabBtn = e.target.closest("[data-home-sub-tab]");
  if (homeSubTabBtn) {
    state.homeSubTab = homeSubTabBtn.dataset.homeSubTab || "public";
    render();
    return;
  }

  const feedKindBtn = e.target.closest("[data-feed-kind]");
  if (feedKindBtn) {
    state.communityFeedKind = feedKindBtn.dataset.feedKind || "all";
    render();
    return;
  }

  const notifFilterBtn = e.target.closest("[data-notif-filter]");
  if (notifFilterBtn) {
    state.notifFilter = notifFilterBtn.dataset.notifFilter || "all";
    render();
    return;
  }

  const toggleGroupPanelBtn = e.target.closest("[data-toggle-group-panel]");
  if (toggleGroupPanelBtn) {
    const next = toggleGroupPanelBtn.dataset.toggleGroupPanel || "";
    state.groupPanelMode = state.groupPanelMode === next ? "" : next;
    render();
    if (state.groupPanelMode === "join") document.getElementById("grp-join-code")?.focus();
    else if (state.groupPanelMode === "create") document.getElementById("grp-name")?.focus();
    return;
  }

  const openGroupFromRailBtn = e.target.closest("[data-open-group-from-rail]");
  if (openGroupFromRailBtn) {
    const gid = openGroupFromRailBtn.dataset.openGroupFromRail || "";
    state.communityTab = "groups";
    if (gid) state.activeGroupId = gid;
    writeUrlState();
    render();
    loadLiveStudyGroupDetail(state.activeGroupId).then(() => render());
    return;
  }

  const quickFollowBtn = e.target.closest("[data-quick-follow]");
  if (quickFollowBtn) {
    const target = quickFollowBtn.dataset.quickFollow;
    const isFollowing = quickFollowBtn.dataset.following === "1";
    if (!target) return;
    const req = isFollowing ? API.unfollowUser(target) : API.followUser(target);
    req
      .then(() => {
        showToast(isFollowing ? `已取消关注 @${target}` : `已关注 @${target}`, isFollowing ? "info" : "ok");
        return loadLiveFollowingAndFeed();
      })
      .catch((err) => showToast(formatApiErr(err).message, "error"))
      .finally(() => render());
    return;
  }

  const markNotifBtn = e.target.closest("[data-mark-notif-read]");
  if (markNotifBtn) {
    const id = Number(markNotifBtn.dataset.markNotifRead);
    if (id > 0) {
      API.markNotificationsRead({ ids: [id] })
        .then(() => loadLiveNotifications())
        .finally(() => render());
    }
    return;
  }

  const openNotifLink = e.target.closest("[data-open-notif-id]");
  if (openNotifLink) {
    const id = Number(openNotifLink.dataset.openNotifId);
    if (id > 0) {
      API.markNotificationsRead({ ids: [id] }).then(() => loadLiveNotifications()).catch(() => {});
    }
  }

  const selectDmPeerBtn = e.target.closest("[data-select-dm-peer]");
  if (selectDmPeerBtn) {
    state.dmPeer = selectDmPeerBtn.dataset.selectDmPeer || "";
    writeUrlState();
    render();
    loadLiveDirectMessages(state.dmPeer).then(() => render());
    return;
  }

  const openDmBtn = e.target.closest("[data-open-dm]");
  if (openDmBtn) {
    state.dmPeer = openDmBtn.dataset.openDm || "";
    state.view = "community";
    state.communityTab = "messages";
    writeUrlState();
    render();
    loadLiveDirectMessages(state.dmPeer).then(() => render());
    return;
  }

  const selectGroupBtn = e.target.closest("[data-select-group]");
  if (selectGroupBtn) {
    state.activeGroupId = selectGroupBtn.dataset.selectGroup || "";
    writeUrlState();
    render();
    loadLiveStudyGroupDetail(state.activeGroupId).then(() => render());
    return;
  }

  const delGroupListBtn = e.target.closest("[data-delete-group-list]");
  if (delGroupListBtn) {
    const lid = Number(delGroupListBtn.dataset.deleteGroupList);
    const gid = delGroupListBtn.dataset.groupId;
    if (lid > 0 && gid) {
      if (!armConfirmButton(delGroupListBtn, "确认删除？")) return;
      API.deleteStudyGroupList(gid, lid)
        .then(() => {
          showToast("已删除共享题单。", "info");
          return loadLiveStudyGroupDetail(gid);
        })
        .catch((err) => { state.live.groupsError = formatApiErr(err); })
        .finally(() => render());
    }
    return;
  }

  const toggleFollowBtn = e.target.closest("[data-toggle-follow]");
  if (toggleFollowBtn) {
    const target = toggleFollowBtn.dataset.toggleFollow;
    const isFollowing = toggleFollowBtn.dataset.following === "1";
    if (!target) return;
    const req = isFollowing ? API.unfollowUser(target) : API.followUser(target);
    req
      .then((res) => { state.live.publicUserFollow = res; })
      .catch(() => {})
      .finally(() => render());
    return;
  }

  const unfollowBtn = e.target.closest("[data-unfollow-user]");
  if (unfollowBtn) {
    const target = unfollowBtn.dataset.unfollowUser;
    if (target) {
      API.unfollowUser(target)
        .then(() => loadLiveFollowingAndFeed())
        .finally(() => render());
    }
    return;
  }

  const openReportBtn = e.target.closest("[data-open-report-disc]");
  if (openReportBtn) {
    const pid = Number(openReportBtn.dataset.openReportDisc) || 0;
    state.reportDiscId = state.reportDiscId === pid ? 0 : pid;
    state.live.reportDiscError = null;
    state.live.problemNotice = "";
    render();
    return;
  }

  const modFilterBtn = e.target.closest("[data-mod-filter]");
  if (modFilterBtn) {
    state.moderationFilter = modFilterBtn.dataset.modFilter || "open";
    render();
    loadLiveModerationReports(state.moderationFilter).then(() => render());
    return;
  }

  const deactScopedBtn = e.target.closest("[data-deactivate-scoped-ann]");
  if (deactScopedBtn) {
    const id = Number(deactScopedBtn.dataset.deactivateScopedAnn);
    if (id > 0) {
      API.deactivateScopedAnnouncement(id)
        .then(() => {
          state.scopedAnnForm.notice = "已下线该公告。";
          return loadLiveScopedAnnouncements();
        })
        .catch((err) => { state.scopedAnnForm.error = formatApiErr(err); })
        .finally(() => render());
    }
    return;
  }

  const profileTabBtn = e.target.closest("[data-profile-tab]");
  if (profileTabBtn) {
    state.profileTab = profileTabBtn.dataset.profileTab;
    state.live.listsNotice = "";
    state.live.apiKeysNotice = "";
    state.live.wrongBookNotice = "";
    state.templateForm.notice = "";
    render();
    if (state.profileTab === "wrong-book") loadLiveWrongBook(state.wrongBookFilter || "all").then(() => render());
    if (state.profileTab === "templates") loadLiveCodeTemplates().then(() => render());
    if (state.profileTab === "overview") loadLiveMastery().then(() => render());
    if (state.profileTab === "portfolio" && state.live.viewer) loadLiveGrowthPortfolio(state.live.viewer.id);
    if (state.profileTab === "lists") loadLiveProblemLists();
    if (state.profileTab === "api-keys") {
      loadLiveApiKeys();
      loadLiveApiKeyAudit();
    }
    if (state.profileTab === "legacy" && state.legacyInstance.trim()) {
      loadLiveLegacySubmissions({ append: false });
    }
    return;
  }

  const jumpTagBtn = e.target.closest("[data-jump-tag]");
  if (jumpTagBtn) {
    state.tagFilter = jumpTagBtn.dataset.jumpTag || "all";
    state.view = "problems";
    writeUrlState();
    render();
    loadLiveProblems({ append: false });
    return;
  }

  const wbFilterBtn = e.target.closest("[data-wb-filter]");
  if (wbFilterBtn) {
    state.wrongBookFilter = wbFilterBtn.dataset.wbFilter || "all";
    state.live.wrongBookNotice = "";
    render();
    loadLiveWrongBook(state.wrongBookFilter).then(() => render());
    return;
  }

  const wbActBtn = e.target.closest("[data-wb-action]");
  if (wbActBtn) {
    const action = wbActBtn.dataset.wbAction;
    const pid = wbActBtn.dataset.wbPid;
    if (!action || !pid || state.live.wrongBookBusy) return;
    state.live.wrongBookBusy = true;
    state.live.wrongBookError = null;
    state.live.wrongBookNotice = "";
    render();
    API.updateWrongBookEntry(pid, { action })
      .then(() => {
        state.live.wrongBookNotice = action === "review"
          ? "已完成本轮复习并更新下次复习时间。"
          : action === "master"
          ? "已标记为掌握。"
          : "已重新加入复习计划。";
        return loadLiveWrongBook(state.wrongBookFilter || "all");
      })
      .catch((err) => { state.live.wrongBookError = formatApiErr(err); })
      .finally(() => { state.live.wrongBookBusy = false; render(); });
    return;
  }

  const wbDelBtn = e.target.closest("[data-wb-delete]");
  if (wbDelBtn) {
    const pid = wbDelBtn.dataset.wbDelete;
    if (!pid || state.live.wrongBookBusy) return;
    state.live.wrongBookBusy = true;
    state.live.wrongBookError = null;
    state.live.wrongBookNotice = "";
    render();
    API.deleteWrongBookEntry(pid)
      .then(() => {
        state.live.wrongBookNotice = "已从错题本移除。";
        return loadLiveWrongBook(state.wrongBookFilter || "all");
      })
      .catch((err) => { state.live.wrongBookError = formatApiErr(err); })
      .finally(() => { state.live.wrongBookBusy = false; render(); });
    return;
  }

  const editTplBtn = e.target.closest("[data-edit-template]");
  if (editTplBtn) {
    if (state.templateForm.busy) return;
    const id = Number(editTplBtn.dataset.editTemplate);
    const tpl = (state.live.codeTemplates || []).find((t) => t.id === id);
    if (tpl) {
      state.templateForm = {
        ...state.templateForm,
        id: tpl.id,
        language: tpl.language,
        name: tpl.name,
        source: tpl.source,
        isDefault: Boolean(tpl.is_default),
        error: null,
        notice: "",
      };
      render();
    }
    return;
  }

  const defaultTplBtn = e.target.closest("[data-default-template]");
  if (defaultTplBtn) {
    const id = Number(defaultTplBtn.dataset.defaultTemplate);
    const tpl = (state.live.codeTemplates || []).find((t) => t.id === id);
    const form = state.templateForm;
    if (!tpl || form.busy) return;
    form.busy = true;
    form.error = null;
    render();
    API.updateCodeTemplate(id, { name: tpl.name, source: tpl.source, is_default: true })
      .then(() => {
        if (form !== state.templateForm) return;
        form.notice = "已更新代码模板。";
        return loadLiveCodeTemplates();
      })
      .catch((err) => { form.error = formatApiErr(err); })
      .finally(() => { form.busy = false; render(); });
    return;
  }

  const delTplBtn = e.target.closest("[data-delete-template]");
  if (delTplBtn) {
    const id = Number(delTplBtn.dataset.deleteTemplate);
    const form = state.templateForm;
    if (!id || form.busy) return;
    if (!armConfirmButton(delTplBtn, "确认删除？")) return;
    form.busy = true;
    form.error = null;
    render();
    API.deleteCodeTemplate(id)
      .then(() => {
        if (form !== state.templateForm) return;
        if (form.id === id) form.id = null;
        form.notice = "已删除代码模板。";
        showToast("已删除代码模板。", "info");
        return loadLiveCodeTemplates();
      })
      .catch((err) => { form.error = formatApiErr(err); })
      .finally(() => { form.busy = false; render(); });
    return;
  }

  const diffModeBtn = e.target.closest("[data-diff-mode]");
  if (diffModeBtn) {
    state.subDiff.mode = diffModeBtn.dataset.diffMode === "split" ? "split" : "unified";
    render();
    return;
  }

  const revokeKeyBtn = e.target.closest("[data-revoke-api-key]");
  if (revokeKeyBtn) {
    const keyId = revokeKeyBtn.dataset.revokeApiKey;
    if (!keyId) return;
    if (!armConfirmButton(revokeKeyBtn, "确认吊销？")) return;
    state.live.apiKeysError = null;
    state.live.apiKeysNotice = "";
    API.revokeApiKey(keyId)
      .then(() => {
        if (state.live.apiKeyCreated?.key?.key_id === keyId) {
          state.live.apiKeyCreated = null;
        }
        state.live.apiKeysNotice = `已吊销 API 密钥 ${keyId}。`;
        showToast(`已吊销 API 密钥 ${keyId}。`, "info");
        return loadLiveApiKeys();
      })
      .catch((err) => {
        state.live.apiKeysError = formatApiErr(err);
        render();
      });
    return;
  }

  const delDiscBtn = e.target.closest("[data-delete-disc]");
  if (delDiscBtn) {
    const postId = Number(delDiscBtn.dataset.deleteDisc);
    const pid = delDiscBtn.dataset.discPid || state.problemId;
    if (!postId || !pid) return;
    if (!armConfirmButton(delDiscBtn, "确认删除？")) return;
    API.deleteProblemDiscussion(pid, postId)
      .then(() => {
        showToast("已删除讨论。", "info");
        return loadLiveDiscussions(pid);
      })
      .catch((err) => {
        state.live.discussionsError = formatApiErr(err);
        render();
      });
    return;
  }

  const aiHintLevelBtn = e.target.closest("[data-ai-hint-level]");
  if (aiHintLevelBtn) {
    state.aiHint.level = Number(aiHintLevelBtn.dataset.aiHintLevel) || 1;
    state.aiHint.error = "";
    render();
    return;
  }

  const selectListBtn = e.target.closest("[data-select-list]");
  if (selectListBtn) {
    const key = selectListBtn.dataset.selectList;
    state.activeListKey = key;
    state.live.listsNotice = "";
    const listObj = state.live.problemLists.find((l) => l.key === key);
    state.renameListTitle = listObj?.title || "";
    render();
    loadLiveListProblems(key);
    return;
  }

  const removeListProbBtn = e.target.closest("[data-remove-list-problem]");
  if (removeListProbBtn) {
    const pid = removeListProbBtn.dataset.removeListProblem;
    const key = removeListProbBtn.dataset.listKey || state.activeListKey;
    if (!key || !pid) return;
    API.removeProblemFromList(key, pid)
      .then(() => {
        state.live.listsNotice = `已从题单移出 ${pid}。`;
        return loadLiveListProblems(key);
      })
      .catch((err) => {
        state.live.listsError = formatApiErr(err);
        render();
      });
    return;
  }

  const authorTabBtn = e.target.closest("[data-author-tab]");
  if (authorTabBtn) {
    state.problemAuthorTab = authorTabBtn.dataset.authorTab;
    state.live.authorNotice = "";
    state.live.authorError = null;
    render();
    if (state.problemAuthorTab === "revisions") loadLiveTeacherProblems();
    return;
  }

  const selectAuthorPidBtn = e.target.closest("[data-select-author-pid]");
  if (selectAuthorPidBtn) {
    const pid = selectAuthorPidBtn.dataset.selectAuthorPid;
    state.authorSelectedPid = pid;
    if (selectAuthorPidBtn.dataset.switchToRevisions === "1") {
      state.problemAuthorTab = "revisions";
    }
    render();
    loadLiveProblemRevisions(pid);
    return;
  }

  const loadAuthorRevBtn = e.target.closest("[data-load-author-rev]");
  if (loadAuthorRevBtn) {
    const rev = loadAuthorRevBtn.dataset.loadAuthorRev;
    const pid = loadAuthorRevBtn.dataset.authorPid;
    const isPub = loadAuthorRevBtn.dataset.isPublished === "1";
    state.live.authorBusy = true;
    state.live.authorError = null;
    render();
    const req = isPub ? API.getTeacherProblemRevision(pid, rev) : API.getTeacherProblemDraft(pid, rev);
    req
      .then((detail) => {
        const p = detail?.problem || {};
        state.problemForm.id = p.problem_id || pid;
        state.problemForm.revision = p.revision || rev;
        state.problemForm.title = p.title || "";
        state.problemForm.difficulty = p.difficulty || "basic";
        state.problemForm.tags = (p.tags || []).join(", ");
        state.problemForm.statement = p.statement || "";
        state.problemForm.timeLimitMs = p.limits?.time_ms || 1000;
        state.problemForm.timePolicy = p.limits?.time_policy || "uniform";
        state.problemForm.memoryLimitMb = p.limits?.memory_mib || 256;
        state.problemForm.ioMode = p.io_mode || "stdio";
        state.problemForm.ioFilename = p.io_filename || "";
        state.problemForm.sampleIn = p.samples?.[0]?.input || "";
        state.problemForm.sampleOut = p.samples?.[0]?.expected || "";
        state.problemForm.hiddenCases = (detail?.hidden_cases || []).length > 0
          ? detail.hidden_cases.map((c) => ({ input: c.input || "", expected: c.expected || "" }))
          : [{ input: "", expected: "" }];
        state.problemForm.subtasks = Array.isArray(detail?.subtasks) && detail.subtasks.length > 0
          ? detail.subtasks.map((s) => ({
              caseCount: Number(s.case_count) || 1,
              points: Math.round((Number(s.score_basis_points) || 0) / 100),
              dependsOn: Array.isArray(s.depends_on) ? s.depends_on.map(Number) : [],
            }))
          : [];
        if (p.answer_only) {
          state.problemForm.judgeMode = "answer_only";
          state.problemForm.judgeSource = detail?.checker_source || "";
        } else if (detail?.checker_source) {
          state.problemForm.judgeMode = "checker";
          state.problemForm.judgeSource = detail.checker_source;
        } else if (detail?.interactor_source) {
          state.problemForm.judgeMode = "interactive";
          state.problemForm.judgeSource = detail.interactor_source;
        } else {
          state.problemForm.judgeMode = "text";
          state.problemForm.judgeSource = "";
        }
        state.problemAuthorTab = "draft";
        state.live.authorNotice = `已载入 ${pid} (${rev})。`;
      })
      .catch((err) => { state.live.authorError = formatApiErr(err); })
      .finally(() => {
        state.live.authorBusy = false;
        render();
      });
    return;
  }

  const exportAuthorRevBtn = e.target.closest("[data-export-author-rev]");
  if (exportAuthorRevBtn) {
    exportRevisionToJson(
      exportAuthorRevBtn.dataset.authorPid,
      exportAuthorRevBtn.dataset.exportAuthorRev,
      exportAuthorRevBtn.dataset.isPublished === "1"
    );
    return;
  }

  const importToFormBtn = e.target.closest("[data-import-to-form]");
  if (importToFormBtn) {
    const found = state.problemImport.queue.find((q) => q.uid === importToFormBtn.dataset.importToForm);
    if (found) applyImportItemToForm(found.item);
    return;
  }

  const importRemoveBtn = e.target.closest("[data-import-remove]");
  if (importRemoveBtn) {
    state.problemImport.queue = state.problemImport.queue.filter((q) => q.uid !== importRemoveBtn.dataset.importRemove);
    render();
    return;
  }

  const updatePubBtn = e.target.closest("[data-update-pub]");
  if (updatePubBtn) {
    const rev = updatePubBtn.dataset.updatePub;
    const pid = updatePubBtn.dataset.authorPid;
    const vis = state.authorPubVisibility;
    let payload = { visibility: vis };
    if (vis === "public_at") {
      const ts = parseLocalDateTimeToUnix(state.authorPubAt);
      if (ts === null) {
        state.live.authorError = { message: "定时公开需填写有效时间（YYYY-MM-DD HH:MM）。", requestId: null };
        render();
        return;
      }
      payload = { visibility: "public_at", public_at: ts };
    }
    API.setTeacherProblemPublication(pid, rev, payload)
      .then(() => {
        state.live.authorNotice = `已更新 ${pid} (${rev}) 可见性。`;
        return loadLiveProblemRevisions(pid);
      })
      .catch((err) => {
        state.live.authorError = formatApiErr(err);
        render();
      });
    return;
  }

  const removeRefBtn = e.target.closest("[data-remove-ref]");
  if (removeRefBtn) {
    const idx = Number(removeRefBtn.dataset.removeRef);
    if (Number.isInteger(idx) && state.authorRefs.length > 1) {
      state.authorRefs.splice(idx, 1);
      render();
    }
    return;
  }

  const removeRosterBtn = e.target.closest("[data-remove-roster-row]");
  if (removeRosterBtn) {
    const idx = Number(removeRosterBtn.dataset.removeRosterRow);
    if (Number.isInteger(idx) && state.rosterForm.rows.length > 1) {
      state.rosterForm.rows.splice(idx, 1);
      render();
    }
    return;
  }

  const confirmInvBtn = e.target.closest("[data-confirm-invitation]");
  if (confirmInvBtn) {
    const learnerId = confirmInvBtn.dataset.confirmInvitation;
    const cid = confirmInvBtn.dataset.contestId || state.activeContestId;
    API.confirmContestInvitation(cid, learnerId)
      .then(() => {
        state.live.contestInvitations = state.live.contestInvitations.filter((x) => x !== learnerId);
        render();
      })
      .catch((err) => {
        state.live.invitationsError = formatApiErr(err);
        render();
      });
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
    syncSidebarForView();
    render();
    loadLiveProblemDetail(nextId);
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
    syncSidebarForView();
    render();
    loadLiveContestRoom(state.activeContestId);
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
    syncSidebarForView();
    render();
    loadLiveProblemDetail(nextId);
    return;
  }

  const regContest = e.target.closest("[data-register-contest]");
  if (regContest) {
    const cid = regContest.dataset.registerContest;
    API.registerContest(cid)
      .then(() => {
        state.activeContestId = cid;
        state.view = "contest-room";
        syncSidebarForView();
        render();
        loadLiveContests({ append: false, silent: true });
        loadLiveContestRoom(cid);
      })
      .catch((err) => {
        state.live.contestsError = formatApiErr(err);
        state.live.contestRoomError = formatApiErr(err);
        render();
      });
    return;
  }

  const openAssign = e.target.closest("[data-open-assignment]");
  if (openAssign) {
    state.classroomId = openAssign.dataset.openClass || state.classroomId;
    state.assignmentId = openAssign.dataset.openAssignment;
    state.classroomTab = "grading";
    state.view = "classroom";
    syncSidebarForView();
    render();
    loadLiveClassesAndAssignments();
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
    const nextTab = cTab.dataset.ctab;
    if (nextTab !== "replay") stopReplayTimer();
    state.contestTab = nextTab;
    render();
    if (nextTab === "replay" && state.activeContestId && state.live.contestDetail?.canReplay && (!state.live.contestReplay || state.live.contestReplay.contest_id !== state.activeContestId)) {
      loadLiveContestReplay(state.activeContestId);
    } else if (nextTab === "hacks" && state.activeContestId && state.live.contestDetail?.allowHacks) {
      loadLiveContestHacks(state.activeContestId);
    }
    return;
  }

  const pickHackTarget = e.target.closest("[data-select-hack-target]");
  if (pickHackTarget) {
    state.contestHackForm.targetSubmissionId = pickHackTarget.dataset.selectHackTarget || "";
    state.contestHackForm.error = null;
    render();
    document.getElementById("hack-input-text")?.focus();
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

  const ideTab = e.target.closest("[data-ide-tab]");
  if (ideTab) {
    state.ideLeftTab = ideTab.dataset.ideTab;
    render();
    if (state.ideLeftTab === "discussions" && state.problemId && state.ideContext !== "contest") {
      loadLiveDiscussions(state.problemId);
    }
    return;
  }

  const classTab = e.target.closest("[data-class-tab]");
  if (classTab) {
    state.classroomTab = classTab.dataset.classTab;
    render();
    return;
  }

  const pickClassBtn = e.target.closest("[data-pick-class]");
  if (pickClassBtn) {
    const nextClassId = pickClassBtn.dataset.pickClass || "";
    if (nextClassId && nextClassId !== state.classroomId) {
      state.classroomId = nextClassId;
      state.analysisQuestionIdx = 0;
      state.workflowQuestionIdx = 0;
      state.highlightedEvidenceId = null;
      state.inspectedCell = null;
      state.hwListSearch = "";
      state.hwLearnerSearch = "";
      state.hwLearnerFilter = "all";
      state.hwLearnerTierFilter = "all";
      state.live.classTiersNotice = "";
      state.live.classTiersError = null;
      render();
      loadLiveClassItems(state.classroomId).then(() => render());
    }
    return;
  }

  const selectAssignBtn = e.target.closest("[data-select-assignment]");
  if (selectAssignBtn) {
    const nextAid = selectAssignBtn.dataset.selectAssignment || "";
    if (nextAid && nextAid !== state.assignmentId) {
      state.assignmentId = nextAid;
      state.analysisQuestionIdx = 0;
      state.workflowQuestionIdx = 0;
      state.highlightedEvidenceId = null;
      state.inspectedCell = null;
      state.hwLearnerFilter = "all";
      state.hwLearnerSearch = "";
      state.appealComposerOpen = false;
      render();
      loadLiveSelectedAssignmentData(state.classroomId, state.assignmentId).then(() => render());
    }
    return;
  }

  const batchSampleBtn = e.target.closest("[data-select-batch-sample]");
  if (batchSampleBtn) {
    if (state.live.sampleBatchResults) {
      state.live.sampleBatchResults.activeIdx = Number(batchSampleBtn.dataset.selectBatchSample) || 0;
      render();
    }
    return;
  }

  const ideDrawerModeBtn = e.target.closest("[data-ide-drawer-mode]");
  if (ideDrawerModeBtn) {
    state.live.drawerMode = ideDrawerModeBtn.dataset.ideDrawerMode === "sample" ? "sample" : "submission";
    state.drawerCollapsed = false;
    render();
    return;
  }

  const hwListFilterBtn = e.target.closest("[data-hw-list-filter]");
  if (hwListFilterBtn) {
    state.hwListFilter = hwListFilterBtn.dataset.hwListFilter || "all";
    render();
    return;
  }

  const hwLearnerFilterBtn = e.target.closest("[data-hw-learner-filter]");
  if (hwLearnerFilterBtn) {
    state.hwLearnerFilter = hwLearnerFilterBtn.dataset.hwLearnerFilter || "all";
    render();
    return;
  }

  const hwAppealsFilterBtn = e.target.closest("[data-hw-appeals-filter]");
  if (hwAppealsFilterBtn) {
    state.hwAppealsFilter = hwAppealsFilterBtn.dataset.hwAppealsFilter || "all";
    render();
    return;
  }

  const caPresetBtn = e.target.closest("[data-ca-deadline-preset]");
  if (caPresetBtn) {
    const days = Number(caPresetBtn.dataset.caDeadlinePreset || 1);
    state.assignmentForm.deadline = formatLocalDateTimeOffset(days, 23, 59);
    render();
    return;
  }

  const caDiffBtn = e.target.closest("[data-ca-diff]");
  if (caDiffBtn) {
    state.caProbDiff = caDiffBtn.dataset.caDiff || "all";
    render();
    return;
  }

  const removeCaProbBtn = e.target.closest("[data-remove-ca-problem]");
  if (removeCaProbBtn) {
    const pid = removeCaProbBtn.dataset.removeCaProblem;
    state.assignmentForm.selectedProblemIds = (state.assignmentForm.selectedProblemIds || []).filter((x) => x !== pid);
    render();
    return;
  }

  const extPresetBtn = e.target.closest("[data-ext-preset]");
  if (extPresetBtn) {
    const days = Number(extPresetBtn.dataset.extPreset || 1);
    const input = document.getElementById("ext-deadline-input");
    const val = formatLocalDateTimeOffset(days, 23, 59);
    if (input) {
      input.value = val;
      input.focus();
    }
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
    inspectLiveSubmission(judgeBtn.dataset.selectJudge);
    return;
  }

  const copyTextBtn = e.target.closest("[data-copy-text]");
  if (copyTextBtn) {
    const raw = copyTextBtn.dataset.copyText || "";
    const orig = copyTextBtn.dataset.copyOrigLabel || copyTextBtn.textContent;
    if (!copyTextBtn.dataset.copyOrigLabel) copyTextBtn.dataset.copyOrigLabel = orig;
    if (copyFeedbackTimers?.has(copyTextBtn)) {
      clearTimeout(copyFeedbackTimers.get(copyTextBtn));
    }
    copyTextBtn.removeAttribute("data-copied");
    copyTextBtn.removeAttribute("data-failed");
    copyTextSafe(raw).then((ok) => {
      if (copyTextBtn.isConnected) {
        copyTextBtn.setAttribute(ok ? "data-copied" : "data-failed", "");
        copyTextBtn.textContent = tr(ok ? "已复制 ✓" : "复制失败");
        const tid = setTimeout(() => {
          if (copyTextBtn.isConnected) {
            copyTextBtn.removeAttribute("data-copied");
            copyTextBtn.removeAttribute("data-failed");
            copyTextBtn.textContent = tr(orig);
          }
        }, 1600);
        copyFeedbackTimers?.set(copyTextBtn, tid);
      }
      showToast(ok ? "已复制" : "复制失败", ok ? "ok" : "error");
    });
    return;
  }

  const analysisQBtn = e.target.closest("[data-analysis-q-idx]");
  if (analysisQBtn) {
    const idx = Number(analysisQBtn.dataset.analysisQIdx) || 0;
    state.analysisQuestionIdx = idx;
    state.highlightedEvidenceId = null;
    state.live.errorClustersError = null;
    state.live.reviewKitNotice = "";
    const clsId = state.classroomId;
    const items = state.live.assignmentsByClass[clsId] || [];
    const activeItem = items.find((x) => x.id === state.assignmentId) || items[0];
    const targetAid = activeItem?.kind === "homework" ? activeItem.questions?.[idx]?.assignment_id : activeItem?.id;
    render();
    if (clsId && targetAid) {
      API.getHomeworkAnalysis(clsId, targetAid)
        .then((ana) => {
          state.live.assignmentAnalysis = ana;
          render();
        })
        .catch(() => {});
    }
    return;
  }

  const wfQBtn = e.target.closest("[data-wf-q-idx]");
  if (wfQBtn) {
    const idx = Number(wfQBtn.dataset.wfQIdx) || 0;
    state.workflowQuestionIdx = idx;
    state.workflowError = null;
    state.workflowNotice = "";
    const clsId = state.classroomId;
    const items = state.live.assignmentsByClass[clsId] || [];
    const activeItem = items.find((x) => x.id === state.assignmentId) || items[0];
    const targetAid = activeItem?.kind === "homework" ? activeItem.questions?.[idx]?.assignment_id : activeItem?.id;
    render();
    if (clsId && targetAid) {
      loadLiveAssignmentWorkflow(clsId, targetAid).then(() => render());
    }
    return;
  }

  const selectAnnLineBtn = e.target.closest("[data-select-ann-line]");
  if (selectAnnLineBtn) {
    const lineNum = Number(selectAnnLineBtn.dataset.selectAnnLine) || 1;
    state.annotationComposerLine = state.annotationComposerLine === lineNum ? null : lineNum;
    state.annotationDraft = "";
    state.workflowError = null;
    render();
    document.getElementById("ann-body-input")?.focus();
    return;
  }

  const delAnnBtn = e.target.closest("[data-delete-annotation]");
  if (delAnnBtn) {
    const annId = delAnnBtn.dataset.deleteAnnotation;
    const clsId = delAnnBtn.dataset.liveClass;
    const asgnId = delAnnBtn.dataset.liveAssignment;
    const subId = delAnnBtn.dataset.liveSub;
    if (!annId || !clsId || !asgnId || state.workflowBusy) return;
    if (!armConfirmButton(delAnnBtn, "确认删除？")) return;
    state.workflowBusy = true;
    state.workflowError = null;
    render();
    API.deleteCodeAnnotation(clsId, asgnId, annId)
      .then(() => {
        showToast("已删除代码批注。", "info");
        return loadLiveInspectorAnnotations(clsId, asgnId, subId);
      })
      .catch((err) => { state.workflowError = formatApiErr(err); })
      .finally(() => { state.workflowBusy = false; render(); });
    return;
  }

  const reviewBtn = e.target.closest("[data-review-decision]");
  if (reviewBtn) {
    const decision = reviewBtn.dataset.reviewDecision;
    const clsId = reviewBtn.dataset.liveClass;
    const asgnId = reviewBtn.dataset.liveAssignment;
    const learnerId = reviewBtn.dataset.liveLearner;
    if (!decision || !clsId || !asgnId || !learnerId || state.workflowBusy) return;
    const reviewerNote = document.getElementById("rev-review-note")?.value?.trim() || "";
    state.workflowBusy = true;
    state.workflowError = null;
    state.workflowNotice = "";
    render();
    API.reviewAssignmentRevision(clsId, asgnId, learnerId, {
      approved: decision === "approved",
      teacher_note: reviewerNote || "",
    })
      .then(() => {
        state.workflowNotice = "已完成订正复核。";
        return loadLiveAssignmentWorkflow(clsId, asgnId);
      })
      .catch((err) => { state.workflowError = formatApiErr(err); })
      .finally(() => { state.workflowBusy = false; render(); });
    return;
  }

  const studentAnnBtn = e.target.closest("[data-student-inspect-annotations]");
  if (studentAnnBtn) {
    const subId = studentAnnBtn.dataset.studentInspectAnnotations;
    const clsId = studentAnnBtn.dataset.liveClass || state.classroomId;
    const asgnId = studentAnnBtn.dataset.liveAssignment || "";
    const pid = studentAnnBtn.dataset.liveProblem || asgnId;
    const items = state.live.assignmentsByClass[clsId] || [];
    const activeItem = items.find((x) => x.id === state.assignmentId) || items[0];
    state.annotationComposerLine = null;
    state.workflowError = null;
    state.workflowNotice = "";
    Promise.all([
      API.getSubmissionSource(subId),
      API.listCodeAnnotations(clsId, asgnId, subId).catch(() => ({ annotations: [] })),
    ])
      .then(([srcRes, annRes]) => {
        state.live.inspectorLearnerSubs = [];
        state.live.inspectorAnnotations = annRes?.annotations || [];
        const gradeEntry = activeItem?.kind === "homework"
          ? (state.live.assignmentGrade?.questions || []).find((q) => q.assignment_id === asgnId)
          : state.live.assignmentGrade;
        const onTimeObj = gradeEntry?.on_time || null;
        const lateObj = gradeEntry?.late || null;
        const scoreBp = onTimeObj?.score_basis_points ?? lateObj?.score_basis_points ?? null;
        const rawRes = onTimeObj?.result || lateObj?.result || null;
        const resolvedVerdict = (rawRes || scoreBp !== null) ? API.mapBackendVerdict(rawRes, scoreBp) : "NONE";
        const resolvedScore = scoreBp !== null ? API.formatBasisPoints(scoreBp) : "—";
        const resolvedAt = (onTimeObj?.received_at || lateObj?.received_at)
          ? API.formatUnixTime(onTimeObj?.received_at || lateObj?.received_at, { includeSeconds: true })
          : "—";
        state.inspectedCell = {
          studentName: state.live.viewer?.id || "我",
          handle: state.live.viewer?.id || "",
          problemId: pid,
          problemTitle: getProblemTitle(pid) || activeItem?.title || "",
          deadline: activeItem?.deadline || "—",
          liveClassId: clsId,
          liveAssignmentId: asgnId,
          readOnly: true,
          cell: {
            submissionId: subId,
            verdict: resolvedVerdict,
            cutoffScore: resolvedScore ?? "—",
            upsolved: !onTimeObj && Boolean(lateObj),
            receivedAt: resolvedAt,
            language: formatLangLabel(srcRes?.language || "python3"),
            attemptsBeforeCutoff: "—",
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

  const openTrackBtn = e.target.closest("[data-open-track]");
  if (openTrackBtn) {
    const tid = openTrackBtn.dataset.openTrack;
    if (tid) {
      state.live.activeTrackId = tid;
      writeUrlState();
      loadLiveTracks(tid);
    }
    return;
  }

  const deleteTrackBtn = e.target.closest("[data-delete-track]");
  if (deleteTrackBtn) {
    const tid = deleteTrackBtn.dataset.deleteTrack;
    if (tid && armConfirmButton(deleteTrackBtn, "确认删除？")) {
      API.deleteTrainingTrack(tid)
        .then(() => {
          state.live.activeTrackId = "";
          state.live.activeTrackDetail = null;
          showToast("已删除训练营", "ok");
          loadLiveTracks();
        })
        .catch((err) => {
          state.live.tracksError = formatApiErr(err);
          render();
        });
    }
    return;
  }

  const inspectLearnerEl = e.target.closest("[data-inspect-learner]");
  if (inspectLearnerEl && !e.target.closest("[data-inspect-live-sub]") && !e.target.closest('input[type="checkbox"]')) {
    const learnerId = inspectLearnerEl.dataset.inspectLearner || "";
    const clsId = inspectLearnerEl.dataset.liveClass || state.classroomId;
    const asgnId = inspectLearnerEl.dataset.liveAssignment || "";
    const subId = inspectLearnerEl.dataset.inspectSub || "";
    const explicitPid = inspectLearnerEl.dataset.inspectProblemId || "";
    const items = state.live.assignmentsByClass[clsId] || [];
    const activeItem = items.find((x) => x.id === state.assignmentId) || items[0];
    const rep = state.live.assignmentReport;
    const drawerPid = explicitPid || (activeItem?.kind === "homework" ? activeItem.title : (activeItem?.problemId || asgnId));
    const drawerPTitle = explicitPid ? getProblemTitle(explicitPid) : (activeItem?.kind === "homework" ? "多题作业" : getProblemTitle(activeItem?.problemId));

    const questionRows = activeItem?.kind === "homework"
      ? (rep?.questions || []).map((q, idx) => {
          const entry = (q.learners || []).find((l) => l.learner_id === learnerId);
          const pid = q.problem_id || activeItem.problems?.[idx]?.problem_id || q.assignment_id;
          return {
            assignmentId: q.assignment_id,
            problemId: pid,
            title: getProblemTitle(pid),
            onTimeScore: entry?.on_time ? API.formatBasisPoints(entry.on_time.score_basis_points) : null,
            lateScore: entry?.late ? API.formatBasisPoints(entry.late.score_basis_points) : null,
            subId: entry?.on_time?.submission_id || entry?.late?.submission_id || null,
          };
        })
      : [];

    state.annotationComposerLine = null;
    state.annotationDraft = "";
    state.workflowError = null;
    state.workflowNotice = "";
    if (!subId) {
      state.live.inspectorLearnerSubs = [];
      state.live.inspectorAnnotations = [];
      state.inspectedCell = {
        studentName: learnerId || "学生",
        handle: learnerId || "learner",
        problemId: drawerPid,
        problemTitle: drawerPTitle,
        deadline: activeItem?.deadline || "—",
        liveClassId: clsId,
        liveAssignmentId: asgnId,
        questionRows,
        cell: null,
        emptyMessage: explicitPid ? `该学生尚未提交 ${explicitPid}。` : "该学生尚未提交此作业。",
      };
      if (clsId && asgnId && state.live.assignmentWorkflowAid !== asgnId) {
        loadLiveAssignmentWorkflow(clsId, asgnId).then(() => render());
      }
      render();
      return;
    }

    Promise.all([
      API.getAssignmentSubmissionSource(clsId, asgnId, subId),
      learnerId
        ? API.getAssignmentLearnerSubmissions(clsId, asgnId, learnerId, { limit: 15 }).catch(() => ({ entries: [] }))
        : Promise.resolve({ entries: [] }),
      API.listCodeAnnotations(clsId, asgnId, subId).catch(() => ({ annotations: [] })),
      clsId && asgnId && state.live.assignmentWorkflowAid !== asgnId
        ? loadLiveAssignmentWorkflow(clsId, asgnId)
        : Promise.resolve(),
    ])
      .then(([srcRes, histRes, annRes]) => {
        const singleRow = activeItem?.kind === "homework"
          ? (rep?.questions || [])
              .find((q) => q.assignment_id === asgnId)
              ?.learners?.find((l) => l.learner_id === learnerId)
          : (rep?.learners || []).find((r) => r.learner_id === learnerId);
        const scoreBp = singleRow?.on_time?.score_basis_points ?? singleRow?.late?.score_basis_points ?? null;
        const isLate = !singleRow?.on_time?.submission_id && Boolean(singleRow?.late?.submission_id);
        state.live.inspectorLearnerSubs = histRes?.entries || [];
        state.live.inspectorAnnotations = annRes?.annotations || [];
        state.inspectedCell = {
          studentName: learnerId || "学生",
          handle: learnerId || "learner",
          problemId: drawerPid,
          problemTitle: drawerPTitle,
          deadline: activeItem?.deadline || "—",
          liveClassId: clsId,
          liveAssignmentId: asgnId,
          questionRows,
          cell: {
            submissionId: subId,
            verdict: API.mapBackendVerdict(singleRow?.on_time?.result || singleRow?.late?.result, scoreBp),
            cutoffScore: API.formatBasisPoints(scoreBp) ?? 0,
            upsolved: isLate,
            receivedAt: API.formatUnixTime(singleRow?.on_time?.received_at || singleRow?.late?.received_at, { includeSeconds: true }),
            language: formatLangLabel(srcRes?.language || "python3"),
            attemptsBeforeCutoff: singleRow?.on_time_attempts ?? state.live.inspectorLearnerSubs.length ?? 1,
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

  const inspectLiveBtn = e.target.closest("[data-inspect-live-sub]");
  if (inspectLiveBtn) {
    const subId = inspectLiveBtn.dataset.inspectLiveSub;
    const clsId = inspectLiveBtn.dataset.liveClass;
    const asgnId = inspectLiveBtn.dataset.liveAssignment;
    const rep = state.live.assignmentReport;
    const row = (rep?.learners || []).find((r) => r.on_time?.submission_id === subId || r.late?.submission_id === subId);
    const learnerId = inspectLiveBtn.dataset.liveLearner || row?.learner_id || "";
    const items = state.live.assignmentsByClass[clsId] || [];
    const activeItem = items.find((x) => x.id === asgnId) || items[0];
    state.annotationComposerLine = null;
    state.annotationDraft = "";
    state.workflowError = null;
    state.workflowNotice = "";
    Promise.all([
      API.getAssignmentSubmissionSource(clsId, asgnId, subId),
      learnerId
        ? API.getAssignmentLearnerSubmissions(clsId, asgnId, learnerId, { limit: 15 }).catch(() => ({ entries: [] }))
        : Promise.resolve({ entries: [] }),
      API.listCodeAnnotations(clsId, asgnId, subId).catch(() => ({ annotations: [] })),
      clsId && asgnId && state.live.assignmentWorkflowAid !== asgnId
        ? loadLiveAssignmentWorkflow(clsId, asgnId)
        : Promise.resolve(),
    ])
      .then(([srcRes, histRes, annRes]) => {
        const scoreBp = row?.on_time?.score_basis_points ?? row?.late?.score_basis_points ?? null;
        const isLate = !row?.on_time?.submission_id && Boolean(row?.late?.submission_id);
        state.live.inspectorLearnerSubs = histRes?.entries || [];
        state.live.inspectorAnnotations = annRes?.annotations || [];
        state.inspectedCell = {
          studentName: learnerId || "学生",
          handle: learnerId || "learner",
          problemId: activeItem?.problemId || asgnId,
          problemTitle: activeItem?.title || asgnId,
          deadline: activeItem?.deadline || "—",
          liveClassId: clsId,
          liveAssignmentId: asgnId,
          cell: {
            submissionId: subId,
            verdict: API.mapBackendVerdict(row?.on_time?.result || row?.late?.result, scoreBp),
            cutoffScore: API.formatBasisPoints(scoreBp) ?? 0,
            upsolved: isLate,
            receivedAt: API.formatUnixTime(row?.on_time?.received_at || row?.late?.received_at, { includeSeconds: true }),
            language: formatLangLabel(srcRes?.language || "python3"),
            attemptsBeforeCutoff: row?.on_time_attempts ?? state.live.inspectorLearnerSubs.length ?? 1,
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

  if (e.target.closest("#btn-submit-code")) {
    runLiveSubmission();
    return;
  }

  const actionEl = e.target.closest("[data-action]");
  if (!actionEl) return;
  const act = actionEl.dataset.action;

  if (act === "retry-bootstrap") {
    boot();
  } else if (act === "toggle-rail") {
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
    const next = (document.documentElement.dataset.mode || "light") === "dark" ? "light" : "dark";
    document.documentElement.dataset.mode = next;
    try { localStorage.setItem("codenexus-v2-mode", next); } catch {}
    syncShellChrome();
    showToast(next === "dark" ? "已切换深色主题" : "已切换浅色主题", "info");
  } else if (act === "toggle-locale") {
    toggleLocale();
    syncStaticShellLocale();
    syncShellChrome();
    if (ideEditor && typeof ideEditor.updateLocale === "function") {
      ideEditor.updateLocale();
    }
    render();
    if (document.getElementById("cmd-dialog")?.open) {
      renderCommandList();
    }
    showToast(isEnglish() ? "Switched to English" : "已切换为简体中文", "info");
  } else if (act === "toggle-drawer") {
    state.drawerCollapsed = !state.drawerCollapsed;
    render();
  } else if (act === "reset-filters") {
    state.search = "";
    state.difficulty = "all";
    state.tagFilter = "all";
    state.statusFilter = "all";
    render();
    loadLiveProblems({ append: false });
  } else if (act === "reset-lb") {
    state.lbSearch = "";
    state.lbTier = "all";
    render();
  } else if (act === "reset-contest-lb") {
    state.lbSearch = "";
    state.lbContestTier = "all";
    render();
  } else if (act === "close-inspector") {
    if (actionEl.classList.contains("drawer-scrim") && e.target !== actionEl) return;
    state.inspectedCell = null;
    state.annotationComposerLine = null;
    state.annotationDraft = "";
    state.workflowError = null;
    state.workflowNotice = "";
    state.live.inspectorAnnotations = [];
    render();
  } else if (act === "cancel-annotation") {
    state.annotationComposerLine = null;
    state.annotationDraft = "";
    render();
  } else if (act === "toggle-scoped-ann") {
    state.scopedAnnOpen = !state.scopedAnnOpen;
    render();
  } else if (act === "toggle-appeal-form") {
    state.appealComposerOpen = !state.appealComposerOpen;
    render();
  } else if (act === "delete-extension") {
    const clsId = actionEl.dataset.liveClass;
    const asgnId = actionEl.dataset.liveAssignment;
    const learnerId = actionEl.dataset.liveLearner;
    if (!clsId || !asgnId || !learnerId || state.workflowBusy) return;
    state.workflowBusy = true;
    state.workflowError = null;
    state.workflowNotice = "";
    render();
    API.deleteAssignmentExtension(clsId, asgnId, learnerId)
      .then(() => {
        state.workflowNotice = "已撤销该学生的个别延期。";
        return Promise.all([
          loadLiveAssignmentWorkflow(clsId, asgnId),
          loadLiveSelectedAssignmentData(clsId, state.assignmentId),
        ]);
      })
      .catch((err) => { state.workflowError = formatApiErr(err); })
      .finally(() => { state.workflowBusy = false; render(); });
  } else if (act === "save-class-tiers") {
    const clsId = state.classroomId;
    if (!clsId || state.live.classTiersBusy) return;
    const entries = Object.entries(state.live.classTiersDraft || {}).map(([learner_id, tier]) => ({
      learner_id,
      tier,
    }));
    state.live.classTiersBusy = true;
    state.live.classTiersError = null;
    state.live.classTiersNotice = "";
    render();
    API.setClassTiers(clsId, entries)
      .then((res) => {
        const saved = res?.tiers || [];
        state.live.classTiers = saved;
        state.live.classTiersClassId = clsId;
        const draft = {};
        for (const e of saved) draft[e.learner_id] = e.tier || "standard";
        state.live.classTiersDraft = draft;
        state.live.classTiersNotice = "已保存本班学生分层设置。";
      })
      .catch((err) => { state.live.classTiersError = formatApiErr(err); })
      .finally(() => { state.live.classTiersBusy = false; render(); });
  } else if (act === "run-sample") {
    runLiveSample();
  } else if (act === "run-all-samples") {
    runAllLiveSamples();
  } else if (act === "ide-prev-problem") {
    navigateAdjacentProblem(-1);
  } else if (act === "ide-next-problem") {
    navigateAdjacentProblem(1);
  } else if (act === "ide-font-dec") {
    state.ideFontSize = clampNumber((Number(state.ideFontSize) || 13.5) - 1, 12, 20);
    saveIdeSplitPreference();
    render();
  } else if (act === "ide-font-inc") {
    state.ideFontSize = clampNumber((Number(state.ideFontSize) || 13.5) + 1, 12, 20);
    saveIdeSplitPreference();
    render();
  } else if (act === "toggle-ide-focus") {
    state.ideFocusMode = !state.ideFocusMode;
    render();
  } else if (act === "close-shortcuts") {
    closeShortcutsDialog();
  } else if (act === "toggle-track-composer") {
    state.trackForm.open = !state.trackForm.open;
    state.trackForm.error = null;
    render();
  } else if (act === "toggle-hw-clone") {
    state.hwCloneOpen = !state.hwCloneOpen;
    state.hwCloneError = null;
    state.hwCloneNotice = "";
    render();
  } else if (act === "hw-clear-selection") {
    state.hwSelectedLearners = new Set();
    render();
  } else if (act === "export-ops-audit-csv" || act === "export-ops-audit-json") {
    const fmt = act === "export-ops-audit-json" ? "json" : "csv";
    API.downloadOpsAuditExport(fmt, 500)
      .then(() => showToast(`已导出合规审计日志 (${fmt.toUpperCase()})`, "ok"))
      .catch((err) => {
        state.ops.policyError = formatApiErr(err);
        render();
      });
  } else if (act === "toggle-ops-create-account") {
    state.ops.createOpen = !state.ops.createOpen;
    if (state.ops.createOpen) state.ops.batchOpen = false;
    render();
  } else if (act === "toggle-ops-batch-import") {
    state.ops.batchOpen = !state.ops.batchOpen;
    if (state.ops.batchOpen) state.ops.createOpen = false;
    render();
  } else if (act === "download-ops-batch-csv") {
    if (state.ops.batchReport?.created?.length) {
      downloadCredentialsCsv("codenexus-accounts-credentials.csv", state.ops.batchReport.created);
      showToast("已导出初始密码 CSV", "ok");
    }
  } else if (act === "copy-ops-batch-tsv") {
    if (state.ops.batchReport?.created?.length) {
      copyTextSafe(formatCredentialsTsv(state.ops.batchReport.created)).then((ok) => {
        showToast(ok ? "已复制账密清单，可直接粘贴下发" : "复制失败", ok ? "ok" : "error");
      });
    }
  } else if (act === "download-school-batch-csv") {
    if (state.schoolBatch?.report?.created?.length) {
      downloadCredentialsCsv(
        `codenexus-${state.rosterForm.schoolId || "school"}-students.csv`,
        state.schoolBatch.report.created
      );
      showToast("已导出学生初始密码 CSV", "ok");
    }
  } else if (act === "copy-school-batch-tsv") {
    if (state.schoolBatch?.report?.created?.length) {
      copyTextSafe(formatCredentialsTsv(state.schoolBatch.report.created)).then((ok) => {
        showToast(ok ? "已复制学生账密清单，可直接粘贴下发" : "复制失败", ok ? "ok" : "error");
      });
    }
  } else if (act === "ops-gen-password") {
    const input = document.getElementById("ops-create-password");
    if (input) {
      input.type = "text";
      input.value = generateReadablePassword(12);
      input.focus();
      input.select();
    }
  } else if (act === "download-ops-last-cred-csv") {
    if (state.ops.lastCreatedCredential) {
      const c = state.ops.lastCreatedCredential;
      downloadCredentialsCsv(`codenexus-account-${c.id}.csv`, [c]);
      showToast("已导出账号初始密码 CSV", "ok");
    }
  } else if (act === "copy-ops-last-cred") {
    if (state.ops.lastCreatedCredential) {
      const c = state.ops.lastCreatedCredential;
      copyTextSafe(formatCredentialsTsv([c])).then((ok) => {
        showToast(ok ? "已复制账号与初始密码" : "复制失败", ok ? "ok" : "error");
      });
    }
  } else if (act === "dismiss-ops-last-cred") {
    state.ops.lastCreatedCredential = null;
    render();
  } else if (act === "refresh-api-audit") {
    loadLiveApiKeyAudit();
  } else if (act === "toggle-disc-form") {
    state.discussionForm.open = !state.discussionForm.open;
    state.discussionForm.error = null;
    render();
  } else if (act === "refresh-recent-feed") {
    loadLiveRecentFeed();
  } else if (act === "clear-feed-filter") {
    state.recentFeedProblem = "";
    loadLiveRecentFeed();
  } else if (act === "toggle-draft-helper") {
    state.aiDraftForm.expanded = !state.aiDraftForm.expanded;
  } else if (act === "prefill-roster-rows") {
    prefillRosterRowsFromSnapshot(state.rosterForm);
    render();
  } else if (act === "dismiss-api-key-reveal") {
    state.live.apiKeyCreated = null;
    render();
  } else if (act === "ai-generate-draft") {
    const af = state.aiDraftForm;
    if (!af.topic.trim()) {
      af.error = "请先填写知识点或题目构想。";
      render();
      return;
    }
    af.busy = true;
    af.error = "";
    af.notice = "";
    render();
    API.generateAiProblemDraft({
      topic: af.topic.trim(),
      difficulty: af.difficulty,
      sample_count: Number(af.sampleCount) || 2,
      hidden_case_count: Number(af.hiddenCount) || 4,
      extra_requirements: af.extra.trim() || undefined,
    })
      .then((res) => {
        af.busy = false;
        if (res?.status === "ok" && res.draft) {
          const d = res.draft;
          const pf = state.problemForm;
          if (!pf.id.trim() && d.suggested_id) {
            pf.id = d.suggested_id;
          }
          const prefixChar = String(pf.id || "").trim().charAt(0).toUpperCase();
          if (["P", "B", "T", "U"].includes(prefixChar)) {
            pf.prefix = prefixChar;
          }
          pf.title = String(d.title || "").replace(/（AI\s*生成示例）|\(AI\s*生成示例\)/g, "").trim();
          pf.difficulty = d.difficulty || af.difficulty;
          pf.tags = Array.isArray(d.tags)
            ? d.tags.filter((t) => !/^ai/i.test(String(t || "").trim())).join(", ")
            : "";
          pf.timeLimitMs = d.limits?.time_ms || 1000;
          pf.timePolicy = d.limits?.time_policy || "uniform";
          pf.memoryLimitMb = d.limits?.memory_mib || 256;
          pf.statement = d.statement || "";
          const firstSample = Array.isArray(d.samples) && d.samples[0] ? d.samples[0] : null;
          pf.sampleIn = firstSample?.input ?? "";
          pf.sampleOut = firstSample?.expected ?? "";
          pf.hiddenCases =
            Array.isArray(d.hidden_cases) && d.hidden_cases.length > 0
              ? d.hidden_cases.map((c) => ({ input: c.input ?? "", expected: c.expected ?? "" }))
              : [{ input: "", expected: "" }];
          af.refSolution = d.reference_solution || "";
          af.refLang = d.solution_language || "";
          af.notice = `已生成初稿「${pf.title}」（含 ${pf.hiddenCases.length} 组隐藏测试点）并回填表单，校对后可保存或发布。`;
        } else {
          af.error = res?.message || `初稿生成失败（${res?.error || res?.status || "unknown"}）。`;
        }
        render();
      })
      .catch((err) => {
        af.busy = false;
        af.error = formatApiErr(err).message;
        render();
      });
  } else if (act === "open-ai-hint") {
    if (state.ideContext !== "contest") {
      state.ideLeftTab = state.ideLeftTab === "ai-hint" ? "statement" : "ai-hint";
      render();
    }
  } else if (act === "request-ai-hint") {
    const h = state.aiHint;
    if (!state.problemId || state.ideContext === "contest") {
      h.error = "竞赛期间不提供思路提示。";
      render();
      return;
    }
    h.busy = true;
    h.error = "";
    render();
    try {
      const vm = getIdeViewModel();
      const rawCode = h.attachCode
        ? (ideEditor ? ideEditor.getValue() : getCodeFor(vm.problem, state.language))
        : "";
      const draftCode = String(rawCode || "").slice(0, 4000);
      const diagText = String(
        vm.activeJudge?.diagnostic?.text || state.live.sampleRunResult?.diagnostic?.text || ""
      ).slice(0, 1800);
      const payload = {
        problem_id: state.problemId,
        context: state.ideContext === "assignment" ? "assignment" : "public",
        level: h.level,
        language: toApiLang(state.language),
      };
      if (state.ideContext === "assignment") {
        payload.class_id = state.live.ideClassId || state.classroomId;
        payload.assignment_id = state.live.ideAssignmentId || state.assignmentId;
      }
      if (draftCode.trim()) payload.code_excerpt = draftCode;
      if (diagText.trim()) payload.diagnostic = diagText;
      if (h.question.trim()) payload.question = h.question.trim();
      API.requestAiHint(payload)
        .then((res) => {
          h.busy = false;
          if (res?.status === "ok" && res.hint) {
            h.result = res.hint;
            h.disclaimer = res.disclaimer || "";
          } else {
            h.error = res?.message || `思路提示暂不可用（${res?.error || res?.status || "unknown"}）。`;
          }
          render();
        })
        .catch((err) => {
          h.busy = false;
          h.error = formatApiErr(err).message;
          render();
        });
    } catch (err) {
      h.busy = false;
      h.error = err?.message || "获取思路提示失败，请刷新重试。";
      render();
    }
  } else if (act === "load-more-problems") {
    loadLiveProblems({ append: true });
  } else if (act === "load-more-rankings") {
    loadLiveRankings({ append: true });
  } else if (act === "load-more-contest-rankings") {
    loadLiveContestRankings({ append: true });
  } else if (act === "load-more-contests") {
    loadLiveContests({ append: true });
  } else if (act === "load-more-submissions") {
    loadMoreSubmissions();
  } else if (act === "load-sub-source") {
    const sub = state.live.activeSubmission;
    if (sub && typeof sub.source === "string") {
      const eLang = sub.rawLanguage ? toEditorLang(sub.rawLanguage) : toEditorLang(state.language);
      if (!checkIdeLanguage(eLang)) return;
      resetIdeDraftState();
      state.language = eLang;
      const draftKey = getCodeDraftKey(state.problemId, eLang);
      state.codeDrafts[draftKey] = sub.source;
      state.live.pendingSubmit = null;
      ideMountedKey = null;
      render();
      if (ideEditor) {
        ideEditor.setLanguage(eLang);
        ideEditor.setValue(sub.source);
        ideMountedKey = draftKey;
      }
      scheduleCloudDraftSync(state.problemId, eLang, sub.source);
    }
  } else if (act === "live-logout") {
    handleLiveLogout();
  } else if (act === "save-ranking-pref" || act === "hide-ranking-pref") {
    if (!state.live.viewer || state.live.rankingPrefBusy) return;
    const inputEl = document.getElementById("lb-pref-input");
    const rawVal = inputEl ? inputEl.value : state.live.rankingPrefInput;
    const nextName = act === "hide-ranking-pref" ? null : String(rawVal || "").trim();
    if (act === "save-ranking-pref" && !nextName) {
      state.live.rankingPrefNotice = "请填写展示昵称。";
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
        state.live.rankingPrefNotice = state.live.rankingDisplayName ? "已更新展示昵称" : "已隐藏排名";
        return Promise.all([
          loadLiveRankings({ append: false, silent: true }),
          loadLiveContestRankings({ append: false, silent: true }),
        ]);
      })
      .catch((err) => { state.live.rankingPrefNotice = formatApiErr(err).message; })
      .finally(() => {
        state.live.rankingPrefBusy = false;
        render();
      });
  } else if (act === "unfreeze-contest") {
    const cid = actionEl.dataset.contestId || state.activeContestId;
    if (!cid) return;
    API.unfreezeContest(cid)
      .then(() => {
        const isOi = state.live.contestDetail?.format === "OI";
        state.live.contestRoomNotice = isOi
          ? "已统一公布 OI 最终成绩与榜单。"
          : "已解除封榜，最终榜单已对外公布。";
        return loadLiveContestRoom(cid);
      })
      .catch((err) => {
        state.live.contestRoomError = formatApiErr(err);
        render();
      });
  } else if (act === "rejudge-contest") {
    const cid = actionEl.dataset.contestId || state.activeContestId;
    if (!cid || state.live.contestRejudgeBusy) return;
    state.live.contestRejudgeBusy = true;
    state.live.contestRoomError = null;
    render();
    API.rejudgeContest(cid, {})
      .then((res) => {
        state.live.contestRoomNotice = `已触发全赛场补测：重判 ${res?.requeued ?? 0} 份提交（含 ${res?.hack_cases_active ?? 0} 组 Hack 补测用例）。`;
        return loadLiveContestRoom(cid);
      })
      .catch((err) => {
        state.live.contestRoomError = formatApiErr(err);
      })
      .finally(() => {
        state.live.contestRejudgeBusy = false;
        render();
      });
  } else if (act === "leave-contest-team") {
    const cid = actionEl.dataset.contestId || state.activeContestId;
    if (!cid || state.contestTeamForm.busy) return;
    if (!armConfirmButton(actionEl, "确认退队？")) return;
    state.contestTeamForm.busy = true;
    state.contestTeamForm.error = null;
    render();
    API.leaveContestTeam(cid)
      .then(() => {
        state.live.contestRoomNotice = "已退出队伍。";
        showToast("已退出队伍。", "info");
        return loadLiveContestRoom(cid);
      })
      .catch((err) => {
        state.contestTeamForm.error = formatApiErr(err);
      })
      .finally(() => {
        state.contestTeamForm.busy = false;
        render();
      });
  } else if (act === "load-contest-replay") {
    const cid = actionEl.dataset.contestId || state.activeContestId;
    if (cid) loadLiveContestReplay(cid);
  } else if (act === "replay-toggle") {
    if (state.replayState.playing) {
      stopReplayTimer();
      render();
    } else {
      startReplayTimer();
      render();
    }
  } else if (act === "replay-reset") {
    stopReplayTimer();
    state.replayState.currentSec = 0;
    state.replayState.prevRankMap = null;
    render();
  } else if (act === "refresh-contest-hacks") {
    const cid = actionEl.dataset.contestId || state.activeContestId;
    if (cid) loadLiveContestHacks(cid);
  } else if (act === "publish-homework") {
    const cid = actionEl.dataset.classId;
    const hid = actionEl.dataset.homeworkId;
    if (!cid || !hid) return;
    API.publishHomework(cid, hid)
      .then(() => loadLiveClassItems(cid))
      .then(() => render())
      .catch((err) => {
        state.live.classroomError = formatApiErr(err);
        render();
      });
  } else if (act === "request-ai-analysis") {
    if (state.live.analysisBusy) return;
    const clsId = state.classroomId;
    const items = state.live.assignmentsByClass[clsId] || [];
    const activeItem = items.find((x) => x.id === state.assignmentId) || items[0];
    if (!clsId || !activeItem) return;
    const targetAid = activeItem.kind === "homework"
      ? activeItem.questions?.[state.analysisQuestionIdx || 0]?.assignment_id
      : activeItem.id;
    if (!targetAid) return;
    state.live.analysisBusy = true;
    render();
    const req = activeItem.kind === "homework"
      ? API.requestHomeworkAnalysis(clsId, targetAid)
      : API.requestAssignmentAnalysis(clsId, targetAid);
    req
      .then((ana) => { state.live.assignmentAnalysis = ana; })
      .catch((err) => { state.live.classroomError = formatApiErr(err); })
      .finally(() => {
        state.live.analysisBusy = false;
        render();
      });
  } else if (act === "add-hidden-case") {
    state.problemForm.hiddenCases.push({ input: "", expected: "" });
    render();
  } else if (act === "refresh-sample-run") {
    const jid = actionEl.dataset.jobId || state.live.sampleRunResult?.job_id;
    if (jid) refreshLiveSampleRun(jid);
  } else if (act === "delete-list") {
    const key = actionEl.dataset.listKey || state.activeListKey;
    if (!key) return;
    API.deleteProblemList(key)
      .then(() => {
        state.live.listsNotice = `已删除题单 ${key}。`;
        delete state.live.problemListItems[key];
        if (state.activeListKey === key) state.activeListKey = null;
        return loadLiveProblemLists();
      })
      .catch((err) => {
        state.live.listsError = formatApiErr(err);
        render();
      });
  } else if (act === "load-legacy") {
    loadLiveLegacySubmissions({ append: false });
  } else if (act === "load-more-legacy") {
    loadLiveLegacySubmissions({ append: true });
  } else if (act === "save-judge-mode") {
    const f = state.problemForm;
    const pid = f.id.trim();
    const rev = (f.revision || "v1").trim() || "v1";
    if (!pid) {
      state.live.authorError = { message: "请先填写题号。", requestId: null };
      render();
      return;
    }
    const cfg =
      f.judgeMode === "text"
        ? { mode: "text" }
        : f.judgeMode === "answer_only"
        ? { mode: "answer_only", checker_source: (f.judgeSource || "").trim() || null }
        : { mode: f.judgeMode, source: f.judgeSource || "" };
    if ((f.judgeMode === "checker" || f.judgeMode === "interactive") && !cfg.source.trim()) {
      state.live.authorError = { message: "自定义 Checker 或交互模式需要填写 Python 源码。", requestId: null };
      render();
      return;
    }
    API.setTeacherProblemDraftJudge(pid, rev, cfg)
      .then(() => {
        state.live.authorError = null;
        state.live.authorNotice = `已保存 ${pid} (${rev}) 判题模式。`;
        render();
      })
      .catch((err) => {
        state.live.authorError = formatApiErr(err);
        render();
      });
  } else if (act === "allocate-problem-id") {
    const f = state.problemForm;
    if (f.allocBusy) return;
    const prefix = f.prefix || (f.visibility === "class" || f.visibility === "draft" ? "T" : "P");
    f.allocBusy = true;
    f.error = "";
    render();
    API.allocateProblemIds({ prefix, count: 1 })
      .then((res) => {
        f.allocBusy = false;
        if (res?.problem_id) {
          f.id = res.problem_id;
          state.live.authorNotice = `已自动分配标准题号 ${res.problem_id}。`;
        }
        render();
      })
      .catch((err) => {
        f.allocBusy = false;
        f.error = formatApiErr(err).message;
        render();
      });
  } else if (act === "allocate-import-ids") {
    const imp = state.problemImport;
    const targets = imp.queue.filter((q) => q.selected);
    if (imp.busy || targets.length === 0) return;
    const prefix = imp.codePrefix || "U";
    imp.busy = true;
    imp.error = null;
    imp.notice = "";
    render();
    API.allocateProblemIds({ prefix, count: Math.min(50, targets.length) })
      .then((res) => {
        const ids = res?.problem_ids || [];
        targets.slice(0, ids.length).forEach((entry, idx) => {
          entry.item.problem_id = ids[idx];
        });
        imp.busy = false;
        imp.notice = ids.length > 0 ? `已为 ${ids.length} 道待导入题目分配标准题号（${ids[0]} ~ ${ids[ids.length - 1]}）。` : "";
        render();
      })
      .catch((err) => {
        imp.busy = false;
        imp.error = formatApiErr(err);
        render();
      });
  } else if (act === "add-subtask") {
    const f = state.problemForm;
    const list = Array.isArray(f.subtasks) ? f.subtasks : [];
    const totalCases = Math.max(1, (f.hiddenCases || []).length);
    const usedCases = list.reduce((a, s) => a + (Number(s.caseCount) || 0), 0);
    const usedPts = list.reduce((a, s) => a + (Number(s.points) || 0), 0);
    list.push({
      caseCount: Math.max(1, totalCases - usedCases),
      points: Math.max(0, 100 - usedPts),
      dependsOn: [],
    });
    f.subtasks = list;
    render();
  } else if (act === "auto-split-subtasks") {
    const f = state.problemForm;
    const totalCases = Math.max(1, (f.hiddenCases || []).filter((c) => c.input !== "" || c.expected !== "").length || (f.hiddenCases || []).length);
    const groups = Math.min(totalCases, Math.max(2, Math.min(4, totalCases)));
    const baseCases = Math.floor(totalCases / groups);
    const remCases = totalCases % groups;
    const basePts = Math.floor(100 / groups);
    const remPts = 100 - basePts * groups;
    f.subtasks = Array.from({ length: groups }, (_, i) => ({
      caseCount: baseCases + (i < remCases ? 1 : 0),
      points: basePts + (i === groups - 1 ? remPts : 0),
      dependsOn: [],
    }));
    render();
  } else if (act === "download-testdata-zip") {
    const f = state.problemForm;
    const pid = f.id.trim();
    const rev = (f.revision || "v1").trim() || "v1";
    if (!pid) {
      f.zipError = { message: "请先保存草稿或指定题号后再导出 ZIP。", requestId: null };
      render();
      return;
    }
    f.zipError = null;
    API.downloadTeacherProblemTestdataZip(pid, rev)
      .then(() => showToast(`已导出 ${pid}-${rev}-testdata.zip`, "ok"))
      .catch((err) => {
        f.zipError = formatApiErr(err);
        render();
      });
  } else if (act === "save-problem-draft") {
    forceDraftOnlySubmit = true;
    submitFormSafe(document.getElementById("form-create-problem"));
  } else if (act === "load-refs") {
    const pid = state.authorRefPid.trim();
    const rev = state.authorRefRev.trim() || "v1";
    if (!pid) {
      state.live.authorError = { message: "请填写题号。", requestId: null };
      render();
      return;
    }
    state.live.authorBusy = true;
    state.live.authorError = null;
    render();
    API.getTeacherProblemReferences(pid, rev)
      .then((res) => {
        const refs = res?.references || [];
        state.authorRefs = refs.length > 0
          ? refs.map((r) => ({ language: r.language || "python3", source: r.source || "" }))
          : [{ language: "python3", source: "" }];
        state.live.authorNotice = `已读取 ${pid} (${rev}) 的 ${refs.length} 份参考解。`;
      })
      .catch((err) => { state.live.authorError = formatApiErr(err); })
      .finally(() => {
        state.live.authorBusy = false;
        render();
      });
  } else if (act === "add-ref-row") {
    if (state.authorRefs.length < 4) {
      state.authorRefs.push({ language: "python3", source: "" });
      render();
    }
  } else if (act === "save-refs") {
    const pid = state.authorRefPid.trim();
    const rev = state.authorRefRev.trim() || "v1";
    if (!pid) {
      state.live.authorError = { message: "请填写题号。", requestId: null };
      render();
      return;
    }
    const validRefs = state.authorRefs.filter((r) => r.source.trim().length > 0);
    state.live.authorBusy = true;
    state.live.authorError = null;
    render();
    API.saveTeacherProblemReferences(pid, rev, validRefs)
      .then(() => { state.live.authorNotice = `已保存 ${pid} (${rev}) 的 ${validRefs.length} 份参考解。`; })
      .catch((err) => { state.live.authorError = formatApiErr(err); })
      .finally(() => {
        state.live.authorBusy = false;
        render();
      });
  } else if (act === "run-similarity") {
    const sim = state.authorSim;
    if (!sim.leftPid.trim() || !sim.rightPid.trim()) {
      sim.error = { message: "请填写左右两侧题号。", requestId: null };
      render();
      return;
    }
    const payload = {
      left: { problem_id: sim.leftPid.trim(), revision: sim.leftRev.trim() || "v1" },
      right: { problem_id: sim.rightPid.trim(), revision: sim.rightRev.trim() || "v1" },
    };
    if (sim.leftOverride.trim()) payload.left_references = [{ language: sim.lang, source: sim.leftOverride }];
    if (sim.rightOverride.trim()) payload.right_references = [{ language: sim.lang, source: sim.rightOverride }];
    sim.busy = true;
    sim.error = null;
    render();
    API.compareProblemSimilarity(payload)
      .then((res) => { sim.result = res; })
      .catch((err) => { sim.error = formatApiErr(err); })
      .finally(() => {
        sim.busy = false;
        render();
      });
  } else if (act === "load-roster") {
    const rf = state.rosterForm;
    if (!rf.schoolId.trim()) {
      rf.error = { message: "请填写学校 ID。", requestId: null };
      render();
      return;
    }
    rf.error = null;
    rf.notice = "";
    rf.busy = true;
    render();
    API.getSchoolRoster(rf.schoolId.trim(), Number(rf.academicYear), Number(rf.grade))
      .then((snap) => {
        rf.snapshot = snap;
        prefillRosterRowsFromSnapshot(rf);
        rf.notice = `已加载 ${snap.school_id} ${snap.academic_year} 学年 ${snap.grade} 年级名册（${(snap.classes || []).length} 个班级），已自动填充下方编辑行。`;
      })
      .catch((err) => { rf.error = formatApiErr(err); })
      .finally(() => {
        rf.busy = false;
        render();
      });
  } else if (act === "add-roster-row") {
    state.rosterForm.rows.push({ label: "", students: "", teachers: "" });
    render();
  } else if (act === "submit-roster") {
    const rf = state.rosterForm;
    if (!rf.schoolId.trim()) {
      rf.error = { message: "请填写学校 ID。", requestId: null };
      render();
      return;
    }
    const splitCsv = (s) => String(s || "").split(/[,，、\s]+/).map((x) => x.trim()).filter(Boolean);
    rf.error = null;
    rf.notice = "";
    rf.busy = true;
    render();
    let req;
    if (rf.mode === "promote") {
      const teachers = rf.rows.filter((r) => r.label.trim()).map((r) => ({ label: r.label.trim(), teachers: splitCsv(r.teachers) }));
      req = API.promoteSchoolRoster(rf.schoolId.trim(), Number(rf.academicYear), Number(rf.grade), teachers);
    } else {
      const classes = rf.rows.filter((r) => r.label.trim()).map((r) => ({
        label: r.label.trim(),
        students: splitCsv(r.students),
        teachers: splitCsv(r.teachers),
      }));
      req = rf.mode === "regroup"
        ? API.regroupSchoolRoster(rf.schoolId.trim(), Number(rf.academicYear), Number(rf.grade), classes)
        : API.initializeSchoolRoster(rf.schoolId.trim(), Number(rf.academicYear), Number(rf.grade), classes);
    }
    req
      .then((snap) => {
        rf.snapshot = snap;
        if (snap?.academic_year) rf.academicYear = snap.academic_year;
        if (snap?.grade) rf.grade = snap.grade;
        prefillRosterRowsFromSnapshot(rf);
        rf.notice = `名册操作成功，已生成 ${snap?.academic_year || rf.academicYear} 学年 ${snap?.grade || rf.grade} 年级，共 ${(snap?.classes || []).length} 个班级。`;
        return loadLiveClassesAndAssignments();
      })
      .catch((err) => { rf.error = formatApiErr(err); })
      .finally(() => {
        rf.busy = false;
        render();
      });
  } else if (act === "save-hw-draft") {
    const f = state.assignmentForm;
    if (!f.title.trim()) {
      f.error = "请填写作业标题。";
      render();
      return;
    }
    if (!f.classroomId) {
      f.error = "当前账号暂无任课班级。";
      render();
      return;
    }
    const deadlineUnix = parseLocalDateTimeToUnix(f.deadline);
    if (deadlineUnix === null) {
      f.error = "截止时间格式无效，请使用 YYYY-MM-DD HH:MM。";
      render();
      return;
    }
    const slug = `hw-draft-${Date.now().toString(36)}`;
    const chosen = f.selectedProblemIds.map((pid) => {
      const p = getProblem(pid);
      return { problem_id: pid, revision: p?.version || "v1" };
    });
    const draftPayload = {
      title: f.title.trim(),
      deadline: deadlineUnix,
      allow_late: Boolean(f.allowUpsolving),
      problems: chosen,
    };
    if (Array.isArray(f.targetTiers) && f.targetTiers.length > 0) {
      draftPayload.target_tiers = [...f.targetTiers];
    }
    API.saveHomeworkDraft(f.classroomId, slug, draftPayload)
      .then(() => {
        f.error = "";
        f.createdId = `hw:${slug}`;
        return loadLiveClassItems(f.classroomId);
      })
      .catch((err) => { f.error = formatApiErr(err).message; })
      .finally(() => render());
  } else if (act === "print-statement") {
    window.print();
  } else if (act === "upload-ide-code") {
    document.getElementById("ide-code-file")?.click();
  } else if (act === "toggle-ide-template-save") {
    state.ideTemplateSaveOpen = !state.ideTemplateSaveOpen;
    state.ideTemplateName = "";
    state.ideTemplateDefault = false;
    refreshIdeEditorBarOnly();
    if (state.ideTemplateSaveOpen) document.getElementById("ide-tpl-name")?.focus();
  } else if (act === "retry-templates") {
    loadLiveCodeTemplates().then(() => render());
  } else if (act === "retry-load-draft") {
    loadCloudDraftForCurrentIde();
  } else if (act === "retry-save-draft") {
    const key = currentIdeKey();
    if (key && typeof state.codeDrafts[key] === "string") {
      scheduleCloudDraftSync(state.problemId, toEditorLang(state.language), state.codeDrafts[key], 0);
    }
  } else if (act === "restore-cloud-draft") {
    const conflict = state.live.cloudDraftConflict;
    if (conflict) {
      const key = getCodeDraftKey(conflict.problemId, conflict.editorLang, conflict.scopeKey);
      if (key !== currentIdeKey()) return;
      draftReadVersion++;
      state.codeDrafts[key] = conflict.source;
      writeLocalDraftRecord(conflict.scopeKey, conflict.problemId, conflict.apiLang, conflict.source);
      state.live.cloudDraftConflict = null;
      state.live.draftSyncStatus = "synced";
      if (ideEditor && ideMountedKey === key) ideEditor.setValue(conflict.source);
      refreshIdeEditorBarOnly();
    }
  } else if (act === "reset-template-form") {
    if (state.templateForm.busy) return;
    state.templateForm = {
      ...state.templateForm,
      id: null,
      name: "",
      source: "",
      isDefault: false,
      error: null,
      notice: "",
    };
    render();
  } else if (act === "run-sub-diff") {
    const scope = actionEl.dataset.diffScope || "ide";
    const leftId = (state.subDiff.scope === scope && state.subDiff.leftId) || actionEl.dataset.defaultLeft || "";
    const rightId = (state.subDiff.scope === scope && state.subDiff.rightId) || actionEl.dataset.defaultRight || "";
    runSubmissionDiff(scope, leftId, rightId);
  } else if (act === "close-sub-diff") {
    state.subDiff.result = null;
    state.subDiff.error = null;
    render();
  } else if (act === "mark-all-notifs-read") {
    API.markNotificationsRead({ all: true })
      .then(() => {
        showToast("已将全部通知标为已读", "ok");
        return loadLiveNotifications();
      })
      .finally(() => render());
  } else if (act === "leave-group") {
    const gid = actionEl.dataset.groupId;
    if (!gid) return;
    if (!armConfirmButton(actionEl, "确认退组？")) return;
    API.leaveStudyGroup(gid)
      .then(() => {
        state.activeGroupId = "";
        state.live.groupsNotice = "已退出学习小组。";
        showToast("已退出学习小组。", "info");
        return loadLiveStudyGroups();
      })
      .catch((err) => { state.live.groupsError = formatApiErr(err); })
      .finally(() => render());
  } else if (act === "download-ide-code") {
    const problem = getProblem(state.problemId);
    if (!problem) return;
    const eLang = toEditorLang(state.language);
    const extMap = { python: "py", pypy3: "py", cpp: "cpp", cpp20: "cpp", c11: "c", java: "java", rust: "rs", go: "go", nodejs: "js" };
    const code = ideEditor ? ideEditor.getValue() : getCodeFor(problem, eLang);
    const blob = new Blob([code], { type: "text/plain;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `${problem.id}.${extMap[eLang] || "txt"}`;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  } else if (act === "start-virtual-contest") {
    const cid = actionEl.dataset.contestId || state.activeContestId;
    if (!cid || state.live.virtualBusy) return;
    state.live.virtualBusy = true;
    state.live.contestRoomError = null;
    state.live.contestRoomNotice = "";
    render();
    API.startVirtualContest(cid)
      .then((res) => {
        state.live.virtualContest = res?.session ?? res?.virtual ?? null;
        state.live.contestRoomNotice = "已开启个人虚拟参赛计时，可在「赛题」中正常提交并查看模拟排名。";
      })
      .catch((err) => { state.live.contestRoomError = formatApiErr(err); })
      .finally(() => {
        state.live.virtualBusy = false;
        render();
      });
  } else if (act === "scan-plagiarism") {
    const scopeKind = actionEl.dataset.plagScope;
    const pid = actionEl.dataset.plagProblem || state.plagProblemId;
    if (!pid || state.live.plagiarismLoading) return;
    const payload = {
      scope: scopeKind,
      problem_id: pid,
      min_coverage: Number(state.plagMinCoverage) || 0.65,
    };
    if (scopeKind === "assignment") {
      payload.class_id = actionEl.dataset.plagClass;
      payload.assignment_id = actionEl.dataset.plagAssignment;
    } else if (scopeKind === "contest") {
      payload.contest_id = actionEl.dataset.plagContest;
    }
    state.live.plagiarismLoading = true;
    state.live.plagiarismError = null;
    state.plagSelectedIdx = 0;
    render();
    API.scanStudentPlagiarism(payload)
      .then((res) => { state.live.plagiarismReport = res; })
      .catch((err) => { state.live.plagiarismError = formatApiErr(err); })
      .finally(() => {
        state.live.plagiarismLoading = false;
        render();
      });
  } else if (act === "ops-check-health") {
    loadLiveOpsHealth();
  } else if (act === "ops-rejudge") {
    submitFormSafe(document.getElementById("form-ops-rejudge"));
  } else if (act === "import-parse-md" || act === "import-md-to-form") {
    const md = state.problemImport.mdText.trim();
    if (!md) {
      state.problemImport.error = { message: "请先粘贴 Markdown 题面。", requestId: null };
      render();
      return;
    }
    const parsed = parseMarkdownProblem(md);
    if (act === "import-md-to-form") {
      applyImportItemToForm(parsed);
    } else {
      enqueueImportedItems([parsed]);
      render();
    }
  } else if (act === "run-batch-import") {
    runBatchImport();
  } else if (act === "clear-import-queue") {
    state.problemImport.queue = [];
    state.problemImport.notice = "";
    state.problemImport.error = null;
    render();
  } else if (act === "export-draft-json") {
    const f = state.problemForm;
    const tags = String(f.tags || "").split(/[,，、]/).map((s) => s.trim()).filter(Boolean);
    const json = exportProblemToJson({
      problem_id: f.id.trim() || "draft-problem",
      revision: f.revision || "v1",
      title: f.title.trim() || "未命名题目",
      statement: f.statement || "",
      difficulty: f.difficulty || "basic",
      tags,
      limits: { time_policy: f.timePolicy, time_ms: Number(f.timeLimitMs) || 1000, memory_mib: Number(f.memoryLimitMb) || 256 },
      samples: [{ id: "s1", input: f.sampleIn || "", expected: f.sampleOut || "" }],
      hidden_cases: (f.hiddenCases || []).filter((c) => c.input !== "" || c.expected !== ""),
      checker_source: f.judgeMode === "checker" ? f.judgeSource : null,
      interactor_source: f.judgeMode === "interactive" ? f.judgeSource : null,
    });
    triggerJsonDownload(`${f.id.trim() || "draft"}-${f.revision || "v1"}.codenexus.json`, json);
    state.live.authorNotice = `已导出草稿 ${f.id.trim() || "draft"} JSON 文件。`;
    render();
  } else if (act === "load-error-clusters") {
    const classId = actionEl.dataset.classId || "";
    const assignmentId = actionEl.dataset.assignmentId || "";
    if (!classId || !assignmentId) return;
    state.live.errorClustersBusy = true;
    state.live.errorClustersError = null;
    state.live.reviewKitNotice = "";
    render();
    API.getAssignmentErrorClusters(classId, assignmentId)
      .then((res) => {
        state.live.errorClusters = { ...res, _key: `${classId}:${assignmentId}` };
      })
      .catch((err) => {
        state.live.errorClustersError = formatApiErr(err);
      })
      .finally(() => {
        state.live.errorClustersBusy = false;
        render();
      });
  } else if (act === "generate-review-kit") {
    const classId = actionEl.dataset.classId || "";
    const assignmentId = actionEl.dataset.assignmentId || "";
    if (!classId || !assignmentId) return;
    state.live.reviewKitBusy = true;
    state.live.errorClustersError = null;
    state.live.reviewKitNotice = "";
    render();
    API.generateAssignmentReviewKit(classId, assignmentId, { use_ai: Boolean(state.reviewKitUseAi) })
      .then((res) => {
        const key = `${classId}:${assignmentId}`;
        state.live.reviewKit = { ...res, _key: key };
        state.live.errorClusters = {
          scope_kind: res.scope_kind,
          scope_label: res.scope_label,
          problem_id: res.problem_id,
          problem_title: res.problem_title,
          summary: res.summary,
          clusters: res.clusters || [],
          _key: key,
        };
        state.live.reviewKitNotice = res.ai_enhanced
          ? `已生成 AI 润色讲评教案（${res.ai_model || "AI"}）。`
          : "已生成结构化 Markdown 讲评教案。";
        showToast(state.live.reviewKitNotice, "ok");
      })
      .catch((err) => {
        state.live.errorClustersError = formatApiErr(err);
      })
      .finally(() => {
        state.live.reviewKitBusy = false;
        render();
      });
  } else if (act === "copy-review-kit") {
    const md = state.live.reviewKit?.markdown || "";
    if (!md) return;
    copyTextSafe(md).then((ok) => {
      if (ok) {
        state.live.reviewKitNotice = "已复制教案 Markdown。";
        showToast("已复制教案 Markdown。", "ok");
      } else {
        state.live.errorClustersError = { message: "剪贴板不可用，请使用下载 .md 功能。", requestId: null };
        showToast("复制失败", "error");
      }
      render();
    });
  } else if (act === "download-review-kit") {
    const rk = state.live.reviewKit;
    if (!rk?.markdown) return;
    triggerTextDownload(`review-kit-${rk.problem_id || "lesson"}.md`, rk.markdown, "text/markdown;charset=utf-8");
    state.live.reviewKitNotice = "已导出讲评教案 Markdown 文件。";
    showToast("已导出讲评教案 Markdown 文件。", "ok");
    render();
  } else if (act === "print-review-kit") {
    printScoped("review-kit");
  } else if (act === "print-portfolio") {
    printScoped("portfolio");
  } else if (act === "refresh-recommendations") {
    loadLiveRecommendations().then(() => showToast("已刷新个性化推荐", "info"));
  } else if (act === "load-problem-variants") {
    const pid = actionEl.dataset.problemId || state.problemId;
    if (pid) loadLiveProblemVariants(pid);
  } else if (act === "teacher-variants-catalog" || act === "teacher-variants-ai") {
    const pid = actionEl.dataset.problemId || "";
    if (!pid) return;
    const generateAi = act === "teacher-variants-ai";
    state.live.teacherVariantsBusy = true;
    state.live.teacherVariantsError = null;
    state.live.teacherVariantsNotice = "";
    render();
    API.generateTeacherProblemVariants(pid, {
      count: 1,
      generate_ai_draft: generateAi,
      save_as_draft: true,
    })
      .then((res) => {
        state.live.teacherVariants = res;
        if (!generateAi) {
          state.live.teacherVariantsNotice = `已匹配 ${(res.catalog_variants || []).length} 道同知识点题库变式。`;
        } else if (res.ai_status === "disabled") {
          state.live.teacherVariantsNotice = "未配置外部 AI 接口，已返回同知识点题库变式列表。";
        } else if (res.ai_status === "ok") {
          const saved = (res.generated_drafts || []).filter((d) => d.saved_to_drafts).length;
          state.live.teacherVariantsNotice = saved > 0
            ? `已生成并保存 ${saved} 道未发布变式草稿，可点击「载入」审核编辑。`
            : "已生成变式题预览。";
          if (saved > 0) loadLiveTeacherProblems();
        } else {
          state.live.teacherVariantsNotice = `变式生成状态：${res.ai_status || "ok"}（已返回题库变式）。`;
        }
      })
      .catch((err) => {
        state.live.teacherVariantsError = formatApiErr(err);
      })
      .finally(() => {
        state.live.teacherVariantsBusy = false;
        render();
      });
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
  if (id === "lb-search") {
    state.lbSearch = e.target.value;
    clearTimeout(lbSearchTimer);
    lbSearchTimer = setTimeout(() => {
      const hadFocus = document.activeElement?.id === "lb-search";
      render();
      if (hadFocus) {
        const input = document.getElementById("lb-search");
        if (input) {
          input.focus();
          input.setSelectionRange(state.lbSearch.length, state.lbSearch.length);
        }
      }
    }, 150);
    return;
  }
  if (id === "hw-list-search" || id === "hw-learner-search" || id === "ca-prob-search") {
    const val = e.target.value;
    const caret = e.target.selectionStart ?? val.length;
    if (id === "hw-list-search") state.hwListSearch = val;
    else if (id === "hw-learner-search") state.hwLearnerSearch = val;
    else state.caProbSearch = val;
    render();
    const input = document.getElementById(id);
    if (input) {
      input.focus();
      try { input.setSelectionRange(caret, caret); } catch {}
    }
    return;
  }
  if (id === "lb-pref-input") state.live.rankingPrefInput = e.target.value;
  else if (e.target.dataset.hcIn !== undefined) {
    const idx = Number(e.target.dataset.hcIn);
    if (state.problemForm.hiddenCases[idx]) state.problemForm.hiddenCases[idx].input = e.target.value;
  } else if (e.target.dataset.hcOut !== undefined) {
    const idx = Number(e.target.dataset.hcOut);
    if (state.problemForm.hiddenCases[idx]) state.problemForm.hiddenCases[idx].expected = e.target.value;
  } else if (id === "cc-title") state.contestForm.title = e.target.value;
  else if (id === "cc-invited") state.contestForm.invitedStudents = e.target.value;
  else if (id === "cc-start") state.contestForm.startTime = e.target.value;
  else if (id === "cc-freeze") state.contestForm.freezeTime = e.target.value;
  else if (id === "cc-end") state.contestForm.endTime = e.target.value;
  else if (id === "ca-title") state.assignmentForm.title = e.target.value;
  else if (id === "ca-deadline") state.assignmentForm.deadline = e.target.value;
  else if (id === "ann-body-input") state.annotationDraft = e.target.value;
  else if (id === "appeal-reason") state.appealForm.reason = e.target.value;
  else if (id === "ide-tpl-name") state.ideTemplateName = e.target.value;
  else if (id === "tpl-name") state.templateForm.name = e.target.value;
  else if (id === "tpl-source") state.templateForm.source = e.target.value;
  else if (id === "dm-new-peer") state.dmNewPeer = e.target.value;
  else if (id === "social-follow-input") state.socialFollowInput = e.target.value;
  else if (id === "home-quick-jump") state.homeQuickJump = e.target.value;
  else if (id === "ops-batch-text") state.ops.batchText = e.target.value;
  else if (id === "school-batch-text") state.schoolBatch.text = e.target.value;
  else if (id === "dm-body-input") state.dmDraft = e.target.value;
  else if (id === "grp-join-code") state.groupForm.inviteCode = e.target.value;
  else if (id === "grp-name") state.groupForm.name = e.target.value;
  else if (id === "grp-desc") state.groupForm.description = e.target.value;
  else if (id === "cp-id") state.problemForm.id = e.target.value;
  else if (id === "cp-rev") state.problemForm.revision = e.target.value;
  else if (id === "cp-judge-source") state.problemForm.judgeSource = e.target.value;
  else if (id === "cp-title") state.problemForm.title = e.target.value;
  else if (id === "cp-tags") state.problemForm.tags = e.target.value;
  else if (id === "cp-time") state.problemForm.timeLimitMs = Number(e.target.value) || 1000;
  else if (id === "cp-mem") state.problemForm.memoryLimitMb = Number(e.target.value) || 256;
  else if (id === "cp-statement") state.problemForm.statement = e.target.value;
  else if (id === "cp-in") state.problemForm.sampleIn = e.target.value;
  else if (id === "cp-out") state.problemForm.sampleOut = e.target.value;
  else if (id === "ai-draft-topic") state.aiDraftForm.topic = e.target.value;
  else if (id === "ai-draft-samples") state.aiDraftForm.sampleCount = Number(e.target.value) || 2;
  else if (id === "ai-draft-hidden") state.aiDraftForm.hiddenCount = Number(e.target.value) || 4;
  else if (id === "ai-draft-extra") state.aiDraftForm.extra = e.target.value;
  else if (id === "ai-hint-question") state.aiHint.question = e.target.value;
  else if (id === "ak-name") state.apiKeyForm.name = e.target.value;
  else if (id === "auth-handle") state.authHandle = e.target.value;
  else if (id === "auth-pass") state.authPassword = e.target.value;
  else if (id === "new-list-key") state.newListKey = e.target.value;
  else if (id === "new-list-title") state.newListTitle = e.target.value;
  else if (id === "rename-list-title") state.renameListTitle = e.target.value;
  else if (id === "add-list-problem-id") state.addProbToListId = e.target.value;
  else if (id === "legacy-instance") state.legacyInstance = e.target.value;
  else if (id === "author-pub-at") state.authorPubAt = e.target.value;
  else if (id === "cp-io-filename") { state.problemForm.ioFilename = e.target.value; }
  else if (e.target.dataset.subtaskCases !== undefined) {
    const idx = Number(e.target.dataset.subtaskCases);
    if (state.problemForm.subtasks?.[idx]) {
      state.problemForm.subtasks[idx].caseCount = Math.max(1, Number(e.target.value) || 1);
    }
  } else if (e.target.dataset.subtaskPts !== undefined) {
    const idx = Number(e.target.dataset.subtaskPts);
    if (state.problemForm.subtasks?.[idx]) {
      state.problemForm.subtasks[idx].points = Math.max(0, Math.min(100, Number(e.target.value) || 0));
    }
  } else if (id === "ref-pid") state.authorRefPid = e.target.value;
  else if (id === "ref-rev") state.authorRefRev = e.target.value;
  else if (e.target.dataset.refSrc !== undefined) {
    const idx = Number(e.target.dataset.refSrc);
    if (state.authorRefs[idx]) state.authorRefs[idx].source = e.target.value;
  } else if (id === "sim-left-pid") state.authorSim.leftPid = e.target.value;
  else if (id === "sim-left-rev") state.authorSim.leftRev = e.target.value;
  else if (id === "sim-left-src") state.authorSim.leftOverride = e.target.value;
  else if (id === "sim-right-pid") state.authorSim.rightPid = e.target.value;
  else if (id === "sim-right-rev") state.authorSim.rightRev = e.target.value;
  else if (id === "sim-right-src") state.authorSim.rightOverride = e.target.value;
  else if (id === "roster-school") state.rosterForm.schoolId = e.target.value;
  else if (id === "roster-year") state.rosterForm.academicYear = Number(e.target.value) || currentYear;
  else if (e.target.dataset.rosterLabel !== undefined) {
    const idx = Number(e.target.dataset.rosterLabel);
    if (state.rosterForm.rows[idx]) state.rosterForm.rows[idx].label = e.target.value;
  } else if (e.target.dataset.rosterStudents !== undefined) {
    const idx = Number(e.target.dataset.rosterStudents);
    if (state.rosterForm.rows[idx]) state.rosterForm.rows[idx].students = e.target.value;
  } else if (e.target.dataset.rosterTeachers !== undefined) {
    const idx = Number(e.target.dataset.rosterTeachers);
    if (state.rosterForm.rows[idx]) state.rosterForm.rows[idx].teachers = e.target.value;
  } else if (id === "ops-sub-id") state.ops.lookupId = e.target.value;
  else if (id === "ops-school-id") state.ops.schoolId = e.target.value;
  else if (id === "ops-rejudge-sub-id") state.ops.rejudgeSubId = e.target.value;
  else if (id === "ops-rejudge-reason") state.ops.rejudgeReason = e.target.value;
  else if (id === "ops-rejudge-req") state.ops.rejudgeReqId = e.target.value;
  else if (id === "ops-corr-pid") state.ops.corrProblemId = e.target.value;
  else if (id === "ops-corr-class") state.ops.corrClassId = e.target.value;
  else if (id === "ops-corr-assign") state.ops.corrAssignId = e.target.value;
  else if (id === "ops-corr-contest") state.ops.corrContestId = e.target.value;
  else if (id === "ops-corr-orig") state.ops.corrOrigRev = e.target.value;
  else if (id === "ops-corr-exp") state.ops.corrExpectedRev = e.target.value;
  else if (id === "ops-corr-target") state.ops.corrTargetRev = e.target.value;
  else if (id === "ops-corr-reason") state.ops.corrReason = e.target.value;
  else if (id === "ops-corr-req") state.ops.corrReqId = e.target.value;
  else if (id === "ops-corr-school") state.ops.corrSchoolId = e.target.value;
  else if (id === "ide-custom-input") state.live.customSampleInput = e.target.value;
  else if (id === "ide-custom-expected") state.live.customSampleExpected = e.target.value;
  else if (id === "feed-problem-filter") state.recentFeedProblem = e.target.value;
  else if (id === "disc-title") state.discussionForm.title = e.target.value;
  else if (id === "disc-body") state.discussionForm.body = e.target.value;
  else if (id === "clar-question") state.clarForm.question = e.target.value;
  else if (id === "ct-team-name") state.contestTeamForm.name = e.target.value;
  else if (id === "ct-invite-code") state.contestTeamForm.inviteCode = e.target.value;
  else if (id === "hack-target-id") state.contestHackForm.targetSubmissionId = e.target.value;
  else if (id === "hack-input-text") state.contestHackForm.hackInput = e.target.value;
  else if (id === "ca-reason") state.contestAppealForm.reason = e.target.value;
  else if (id === "replay-slider") {
    stopReplayTimer();
    const r = state.live.contestReplay;
    if (r) {
      const prevSnap = computeReplaySnapshot(r, state.replayState.currentSec, null);
      state.replayState.prevRankMap = prevSnap.rankMap;
    }
    state.replayState.currentSec = Math.max(0, Number(e.target.value) || 0);
    render();
  }
  else if (id === "pw-current") state.pwForm.current = e.target.value;
  else if (id === "pw-new") state.pwForm.next = e.target.value;
  else if (id === "pw-confirm") state.pwForm.confirm = e.target.value;
  else if (id === "ops-ann-title") state.ops.annTitle = e.target.value;
  else if (id === "ops-ann-body") state.ops.annBody = e.target.value;
  else if (id === "ops-accounts-q") state.ops.accountsQuery = e.target.value;
  else if (id === "import-md-input") state.problemImport.mdText = e.target.value;
  else if (e.target.dataset.importPid !== undefined) {
    const found = state.problemImport.queue.find((q) => q.uid === e.target.dataset.importPid);
    if (found) found.item.problem_id = e.target.value;
  }
});

document.addEventListener("change", (e) => {
  const id = e.target.id;
  if (id === "filter-tag") {
    state.tagFilter = e.target.value;
    render();
    loadLiveProblems({ append: false });
    return;
  }
  if (id === "filter-status") {
    state.statusFilter = e.target.value;
    render();
    loadLiveProblems({ append: false });
    return;
  }
  if (id === "ide-lang") {
    if (!checkIdeLanguage(e.target.value)) {
      e.target.value = toApiLang(state.language);
      return;
    }
    resetIdeDraftState();
    state.language = toEditorLang(e.target.value);
    state.live.pendingSubmit = null;
    render();
    loadCloudDraftForCurrentIde();
    return;
  }
  if (id === "ide-template-select") {
    const tplId = Number(e.target.value);
    e.target.value = "";
    const tpl = (state.live.codeTemplates || []).find((t) => t.id === tplId);
    const problem = getProblem(state.problemId);
    if (tpl && problem && tpl.language === toApiLang(state.language)) {
      const eLang = toEditorLang(state.language);
      const key = getCodeDraftKey(problem.id, eLang);
      state.codeDrafts[key] = tpl.source;
      state.live.pendingSubmit = null;
      if (ideEditor) {
        ideEditor.setValue(tpl.source);
        ideMountedKey = key;
      }
      scheduleCloudDraftSync(problem.id, eLang, tpl.source);
    }
    return;
  }
  if (id === "ide-tpl-default") { state.ideTemplateDefault = e.target.checked; return; }
  if (id === "rk-use-ai") { state.reviewKitUseAi = e.target.checked; return; }
  if (id === "tpl-lang") { state.templateForm.language = e.target.value; return; }
  if (id === "tpl-default") { state.templateForm.isDefault = e.target.checked; return; }
  if (e.target.dataset.diffSelect) {
    const side = e.target.dataset.diffSelect;
    const scope = e.target.dataset.diffScope || "ide";
    if (state.subDiff.scope !== scope) {
      state.subDiff.scope = scope;
      state.subDiff.leftId = "";
      state.subDiff.rightId = "";
      state.subDiff.result = null;
    }
    if (side === "left") state.subDiff.leftId = e.target.value;
    else state.subDiff.rightId = e.target.value;
    return;
  }
  if (id === "ops-batch-file" || id === "school-batch-file") {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    if (file.size > 512 * 1024) {
      const errObj = { message: "名单文件超过 512 KB 上限。", requestId: null };
      if (id === "ops-batch-file") state.ops.accountsError = errObj;
      else state.schoolBatch.error = errObj;
      render();
      return;
    }
    file.text().then((txt) => {
      const clean = String(txt || "").replace(/^\uFEFF/, "");
      if (id === "ops-batch-file") state.ops.batchText = clean;
      else state.schoolBatch.text = clean;
      showToast(`已载入名单文件 ${file.name}`, "ok");
      render();
    });
    return;
  }
  if (id === "ide-code-file") {
    const file = e.target.files?.[0];
    e.target.value = "";
    const problem = getProblem(state.problemId);
    if (!file || !problem) return;
    if (file.size > 256 * 1024) {
      state.live.problemError = { message: "代码文件超过 256 KB 上限。", requestId: null };
      render();
      return;
    }
    const ext = (file.name.split(".").pop() || "").toLowerCase();
    const current = toApiLang(state.language);
    const python = current === "pypy3" ? current : "python3";
    const cpp = current === "cpp20" ? current : "cpp";
    const extLang = {
      py: python, cpp, cc: cpp, cxx: cpp, c: "c11", java: "java",
      rs: "rust", go: "go", js: "nodejs", mjs: "nodejs",
    }[ext] || current;
    if (!checkIdeLanguage(extLang)) return;
    const originalKey = currentIdeKey();
    const version = ++fileImportVersion;
    file.text().then((content) => {
      if (version !== fileImportVersion || originalKey !== currentIdeKey()) return;
      resetIdeDraftState();
      state.language = toEditorLang(extLang);
      const eLang = toEditorLang(state.language);
      const key = getCodeDraftKey(problem.id, eLang);
      state.codeDrafts[key] = content;
      state.live.pendingSubmit = null;
      if (ideEditor) {
        ideEditor.setLanguage(eLang);
        ideEditor.setValue(content);
        ideMountedKey = key;
      }
      scheduleCloudDraftSync(problem.id, eLang, content);
      showToast("已载入本地代码文件", "ok");
      render();
    }, () => {
      if (version === fileImportVersion && originalKey === currentIdeKey()) {
        showToast("代码文件读取失败，请重新选择。", "error");
      }
    });
    return;
  }
  if (id === "plag-problem-select") { state.plagProblemId = e.target.value; render(); return; }
  if (id === "plag-threshold-select") { state.plagMinCoverage = Number(e.target.value) || 0.65; return; }
  if (id === "ops-ann-severity") { state.ops.annSeverity = e.target.value; return; }
  if (id === "ide-sample-select") {
    state.live.selectedSampleId = e.target.value;
    if (e.target.value === "__custom__") {
      state.live.drawerMode = "sample";
      state.drawerCollapsed = false;
    }
    render();
    return;
  }
  if (id === "disc-kind") { state.discussionForm.kind = e.target.value; return; }
  if (id === "clar-problem") { state.clarForm.problemId = e.target.value; return; }
  if (id === "clar-type") { state.clarForm.isAnnouncement = e.target.value === "announcement"; return; }
  if (id === "scope-class") {
    state.classroomId = e.target.value;
    state.analysisQuestionIdx = 0;
    state.workflowQuestionIdx = 0;
    state.highlightedEvidenceId = null;
    state.inspectedCell = null;
    state.live.classTiersNotice = "";
    state.live.classTiersError = null;
    render();
    loadLiveClassItems(state.classroomId).then(() => render());
    return;
  }
  if (id === "scope-assignment") {
    state.assignmentId = e.target.value;
    state.analysisQuestionIdx = 0;
    state.workflowQuestionIdx = 0;
    state.highlightedEvidenceId = null;
    state.inspectedCell = null;
    render();
    loadLiveSelectedAssignmentData(state.classroomId, state.assignmentId).then(() => render());
    return;
  }
  if (id === "cc-format") { state.contestForm.format = e.target.value; return; }
  if (id === "cc-team-size") { state.contestForm.teamSizeMax = Number(e.target.value) || 1; return; }
  if (id === "cc-allow-hacks") { state.contestForm.allowHacks = e.target.checked; return; }
  if (id === "cc-vis") { state.contestForm.eligibilityKind = e.target.value; render(); return; }
  if (id === "cc-roster-class") { state.contestForm.rosterClassId = e.target.value; return; }
  if (id === "cp-media-upload") {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    const f = state.problemForm;
    f.mediaBusy = true;
    f.mediaError = null;
    f.mediaNotice = "";
    render();
    API.uploadTeacherMedia(file)
      .then((res) => {
        const md = res?.markdown || `![diagram](${res?.url || ""})`;
        f.statement = (f.statement ? `${f.statement}\n\n` : "") + md;
        f.mediaNotice = `插图已上传并插入题面：${res?.url || ""}`;
      })
      .catch((err) => {
        f.mediaError = formatApiErr(err);
      })
      .finally(() => {
        f.mediaBusy = false;
        render();
      });
    return;
  }
  if (id === "hw-batch-action") {
    state.hwBatchAction = e.target.value;
    render();
    return;
  }
  if (e.target.dataset.hwSelectAll) {
    const checked = e.target.checked;
    const checkboxes = document.querySelectorAll("[data-hw-select-learner]");
    if (!(state.hwSelectedLearners instanceof Set)) state.hwSelectedLearners = new Set();
    checkboxes.forEach((cb) => {
      const lid = cb.dataset.hwSelectLearner;
      if (!lid) return;
      if (checked) state.hwSelectedLearners.add(lid);
      else state.hwSelectedLearners.delete(lid);
    });
    render();
    return;
  }
  if (e.target.dataset.hwSelectLearner) {
    const lid = e.target.dataset.hwSelectLearner;
    if (!(state.hwSelectedLearners instanceof Set)) state.hwSelectedLearners = new Set();
    if (e.target.checked) state.hwSelectedLearners.add(lid);
    else state.hwSelectedLearners.delete(lid);
    render();
    return;
  }
  if (id === "cp-time-policy") { state.problemForm.timePolicy = e.target.value; return; }
  if (id === "cp-io-mode") { state.problemForm.ioMode = e.target.value; render(); return; }
  if (id === "cp-testdata-zip-input") {
    const file = e.target.files?.[0];
    e.target.value = "";
    const f = state.problemForm;
    const pid = f.id.trim();
    const rev = (f.revision || "v1").trim() || "v1";
    if (!file || !pid) {
      f.zipError = { message: "请先保存草稿或指定题号后再上传测试数据 ZIP。", requestId: null };
      render();
      return;
    }
    f.zipBusy = true;
    f.zipError = null;
    f.zipNotice = "";
    render();
    API.uploadTeacherProblemTestdataZip(pid, rev, file)
      .then(async (res) => {
        const det = await API.getTeacherProblemDraft(pid, rev).catch(() => null);
        if (det?.hidden_cases?.length) {
          f.hiddenCases = det.hidden_cases.map((c) => ({ input: c.input || "", expected: c.expected || "" }));
        }
        if (Array.isArray(res?.subtasks)) {
          f.subtasks = res.subtasks.map((s) => ({
            caseCount: Number(s.case_count) || 1,
            points: Math.round((Number(s.score_basis_points) || 0) / 100),
            dependsOn: Array.isArray(s.depends_on) ? s.depends_on.map(Number) : [],
          }));
        }
        const warn = (res?.warnings || []).length ? `（提示：${res.warnings.join("；")}）` : "";
        f.zipNotice = `已上传并写入 ${res?.case_count || 0} 组测试点${warn}。`;
      })
      .catch((err) => {
        f.zipError = formatApiErr(err);
      })
      .finally(() => {
        f.zipBusy = false;
        render();
      });
    return;
  }
  if (e.target.dataset.subtaskDep !== undefined) {
    const [idxStr, depStr] = e.target.dataset.subtaskDep.split(":");
    const idx = Number(idxStr);
    const dep = Number(depStr);
    const st = state.problemForm.subtasks?.[idx];
    if (st) {
      const deps = new Set(st.dependsOn || []);
      if (e.target.checked) deps.add(dep);
      else deps.delete(dep);
      st.dependsOn = Array.from(deps).sort((a, b) => a - b);
    }
    return;
  }
  if (id === "cc-auto-unfreeze") { state.contestForm.autoUnfreeze = e.target.checked; return; }
  if (id === "cc-spectator") { state.contestForm.spectatorScoreboard = e.target.checked; return; }
  if (id === "replay-speed") { state.replayState.speed = Number(e.target.value) || 4; return; }
  if (id === "hack-problem-filter") {
    state.contestHackForm.problemFilter = e.target.value;
    loadLiveContestHacks(state.activeContestId);
    return;
  }
  if (id === "ca-sub-id") { state.contestAppealForm.submissionId = e.target.value; return; }
  if (id === "hw-learner-tier") { state.hwLearnerTierFilter = e.target.value; render(); return; }
  if (id === "ca-class") { state.assignmentForm.classroomId = e.target.value; render(); return; }
  if (id === "ca-publish") { state.assignmentForm.publishMode = e.target.value; return; }
  if (id === "ca-upsolve") { state.assignmentForm.allowUpsolving = e.target.checked; render(); return; }
  if (id === "cp-vis") {
    state.problemForm.visibility = e.target.value;
    if (!state.problemForm.id.trim()) {
      state.problemForm.prefix = e.target.value === "class" ? "T" : (state.problemForm.prefix === "T" ? "P" : state.problemForm.prefix);
    }
    render();
    return;
  }
  if (id === "cp-prefix") { state.problemForm.prefix = e.target.value; return; }
  if (id === "import-code-prefix") { state.problemImport.codePrefix = e.target.value; return; }
  if (id === "cp-diff") { state.problemForm.difficulty = e.target.value; return; }
  if (id === "ai-draft-diff") { state.aiDraftForm.difficulty = e.target.value; return; }
  if (id === "ai-hint-attach-code") { state.aiHint.attachCode = e.target.checked; return; }
  if (id === "ak-ttl") { state.apiKeyForm.expiresInDays = e.target.value; return; }
  if (e.target.dataset.akScope) {
    const scope = e.target.dataset.akScope;
    const list = state.apiKeyForm.scopes;
    if (e.target.checked && !list.includes(scope)) list.push(scope);
    if (!e.target.checked) state.apiKeyForm.scopes = list.filter((s) => s !== scope);
    state.apiKeyForm.error = "";
    return;
  }
  if (id === "cp-judge-mode") { state.problemForm.judgeMode = e.target.value; render(); return; }
  if (id === "author-pub-vis") {
    state.authorPubVisibility = e.target.value;
    if (state.authorPubVisibility === "public_at" && !state.authorPubAt) {
      const tomorrow = Math.floor(Date.now() / 1000) + 86400;
      state.authorPubAt = API.formatUnixTime(tomorrow, { includeYear: true, includeSeconds: false });
    }
    render();
    return;
  }
  if (id === "sim-lang") { state.authorSim.lang = e.target.value; return; }
  if (e.target.dataset.refLang !== undefined) {
    const idx = Number(e.target.dataset.refLang);
    if (state.authorRefs[idx]) state.authorRefs[idx].language = e.target.value;
    return;
  }
  if (id === "roster-grade") { state.rosterForm.grade = Number(e.target.value) || 10; render(); return; }
  if (id === "roster-mode") {
    state.rosterForm.mode = e.target.value;
    if (e.target.value === "regroup") state.rosterForm.grade = 10;
    else if (e.target.value === "promote") state.rosterForm.grade = 11;
    if (state.rosterForm.snapshot) {
      if (state.rosterForm.snapshot.grade === state.rosterForm.grade && state.rosterForm.snapshot.academic_year) {
        state.rosterForm.academicYear = state.rosterForm.snapshot.academic_year;
      }
      prefillRosterRowsFromSnapshot(state.rosterForm);
    }
    render();
    return;
  }
  if (id === "ops-corr-kind") { state.ops.corrKind = e.target.value; render(); return; }
  if (id === "import-publish-mode") { state.problemImport.publishMode = e.target.value; return; }
  if (id === "import-file-input") {
    const files = e.target.files ? Array.from(e.target.files) : [];
    e.target.value = "";
    handleImportDropOrPick(files);
    return;
  }
  if (id === "case-files-input") {
    const files = e.target.files ? Array.from(e.target.files) : [];
    e.target.value = "";
    handleCaseFilesDropOrPick(files);
    return;
  }
  if (e.target.dataset.importToggle !== undefined) {
    const found = state.problemImport.queue.find((q) => q.uid === e.target.dataset.importToggle);
    if (found) found.selected = e.target.checked;
    render();
    return;
  }
  if (e.target.dataset.importDiff !== undefined) {
    const found = state.problemImport.queue.find((q) => q.uid === e.target.dataset.importDiff);
    if (found) found.item.difficulty = e.target.value;
    return;
  }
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
    return;
  }
  if (e.target.dataset.pickTargetTier) {
    const tier = e.target.dataset.pickTargetTier;
    const list = state.assignmentForm.targetTiers || [];
    if (e.target.checked && !list.includes(tier)) list.push(tier);
    if (!e.target.checked) state.assignmentForm.targetTiers = list.filter((t) => t !== tier);
    else state.assignmentForm.targetTiers = list;
    state.assignmentForm.error = "";
    return;
  }
  if (e.target.dataset.learnerTier) {
    const lid = e.target.dataset.learnerTier;
    state.live.classTiersDraft[lid] = e.target.value;
    state.live.classTiersNotice = "";
    return;
  }
  if (e.target.dataset.wfQSelect) {
    const idx = Number(e.target.value) || 0;
    state.workflowQuestionIdx = idx;
    const clsId = state.classroomId;
    const items = state.live.assignmentsByClass[clsId] || [];
    const activeItem = items.find((x) => x.id === state.assignmentId) || items[0];
    const targetAid = activeItem?.kind === "homework" ? activeItem.questions?.[idx]?.assignment_id : activeItem?.id;
    render();
    if (clsId && targetAid) {
      loadLiveAssignmentWorkflow(clsId, targetAid).then(() => render());
    }
  }
});

document.addEventListener("submit", async (e) => {
  const formId = e.target?.getAttribute ? (e.target.getAttribute("id") || "") : "";
  if (formId === "form-create-api-key") {
    e.preventDefault();
    const f = state.apiKeyForm;
    if (!f.name.trim()) {
      f.error = "请填写 API 密钥名称。";
      render();
      return;
    }
    if (!f.scopes.length) {
      f.error = "请至少选择 1 个权限范围。";
      render();
      return;
    }
    f.busy = true;
    f.error = "";
    state.live.apiKeysError = null;
    state.live.apiKeysNotice = "";
    render();
    try {
      const created = await API.createApiKey({
        name: f.name.trim(),
        scopes: f.scopes,
        expires_in_days: f.expiresInDays === "" ? null : Number(f.expiresInDays),
      });
      state.live.apiKeyCreated = created;
      f.name = "";
      state.live.apiKeysNotice = `已生成密钥「${created.key.name}」，请及时妥善保存。`;
      await loadLiveApiKeys({ silent: true });
    } catch (err) {
      f.error = formatApiErr(err).message;
    }
    f.busy = false;
    render();
    return;
  }

  if (e.target.id === "form-create-contest") {
    e.preventDefault();
    const f = state.contestForm;
    if (!f.title.trim()) {
      f.error = "请填写比赛名称。";
      render();
      return;
    }
    if (f.selectedProblemIds.length === 0) {
      f.error = "请至少选择 1 道题目。";
      render();
      return;
    }
    const startsAt = parseLocalDateTimeToUnix(f.startTime);
    const endsAt = parseLocalDateTimeToUnix(f.endTime);
    const freezeAt = f.freezeTime.trim() ? parseLocalDateTimeToUnix(f.freezeTime) : null;
    if (startsAt === null || endsAt === null || endsAt <= startsAt || (freezeAt !== null && (freezeAt < startsAt || freezeAt > endsAt))) {
      f.error = "时间格式或顺序无效，请使用 YYYY-MM-DD HH:MM 并满足 开始 ≤ 封榜 ≤ 结束。";
      render();
      return;
    }
    const slug = `c-${Date.now().toString(36)}`;
    const problems = f.selectedProblemIds.map((pid) => {
      const p = getProblem(pid);
      return { problem_id: pid, revision: p?.version || "v1" };
    });

    let eligibility = { kind: "open" };
    if (f.eligibilityKind === "restricted") {
      const invited = String(f.invitedStudents || "").split(/[,，、\s]+/).map((s) => s.trim()).filter(Boolean);
      const cls = f.rosterClassId ? state.live.classes.find((c) => c.class_id === f.rosterClassId) : null;
      const roster = cls
        ? { kind: "class", school_id: cls.school_id, academic_year: Number(cls.academic_year), grade: Number(cls.grade), class_label: cls.label }
        : null;
      eligibility = { kind: "restricted", ...(roster ? { roster } : {}), invited_students: invited };
    }

    try {
      f.error = "";
      const created = await API.createContest({
        contest_id: slug,
        title: f.title.trim(),
        starts_at: startsAt,
        ends_at: endsAt,
        freeze_at: freezeAt,
        format: f.format === "IOI" ? "IOI" : f.format === "OI" ? "OI" : "ACM",
        team_size_max: Math.max(1, Math.min(5, Number(f.teamSizeMax) || 1)),
        allow_hacks: Boolean(f.allowHacks),
        auto_unfreeze: f.autoUnfreeze !== false,
        registration_opens_at: 0,
        registration_closes_at: endsAt,
        spectator_scoreboard: Boolean(f.spectatorScoreboard),
        problems,
        eligibility,
      });
      f.createdId = created?.contest_id || slug;
      f.selectedProblemIds = [];
      await loadLiveContests({ append: false, silent: true });
    } catch (err) {
      f.error = formatApiErr(err).message;
    }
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
      f.error = "请至少选择 1 道题目。";
      render();
      return;
    }
    if (!f.classroomId) {
      f.error = "当前账号暂无任课班级。";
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
      // Always publish through homework API so 1-problem assignments keep their custom title,
      // allow_late setting, and CSV export cleanly.
      const hwPayload = {
        title: f.title.trim(),
        deadline: deadlineUnix,
        allow_late: Boolean(f.allowUpsolving),
        problems: chosen,
      };
      if (Array.isArray(f.targetTiers) && f.targetTiers.length > 0) {
        hwPayload.target_tiers = [...f.targetTiers];
      }
      await API.createHomework(f.classroomId, slug, hwPayload);
      await API.publishHomework(f.classroomId, slug);
      f.createdId = `hw:${slug}`;
      f.selectedProblemIds = [];
      f.targetTiers = [];
      await loadLiveClassItems(f.classroomId);
    } catch (err) {
      f.error = formatApiErr(err).message;
    }
    render();
    return;
  }

  if (e.target.id === "form-add-annotation") {
    e.preventDefault();
    if (state.workflowBusy) return;
    const form = e.target;
    const clsId = form.dataset.liveClass;
    const asgnId = form.dataset.liveAssignment;
    const subId = form.dataset.liveSub;
    const lineNumber = Number(form.dataset.lineNum) || 1;
    const body = (state.annotationDraft || document.getElementById("ann-body-input")?.value || "").trim();
    if (!body) {
      state.workflowError = { message: "请填写批注内容。", requestId: null };
      render();
      return;
    }
    state.workflowBusy = true;
    state.workflowError = null;
    render();
    try {
      await API.createCodeAnnotation(clsId, asgnId, subId, { line_number: lineNumber, body });
      state.annotationComposerLine = null;
      state.annotationDraft = "";
      await loadLiveInspectorAnnotations(clsId, asgnId, subId);
    } catch (err) {
      state.workflowError = formatApiErr(err);
    } finally {
      state.workflowBusy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-request-revision") {
    e.preventDefault();
    if (state.workflowBusy) return;
    const form = e.target;
    const clsId = form.dataset.liveClass;
    const asgnId = form.dataset.liveAssignment;
    const learnerId = form.dataset.liveLearner;
    const teacherNote = form.elements.teacher_note?.value?.trim() || "";
    state.workflowBusy = true;
    state.workflowError = null;
    state.workflowNotice = "";
    render();
    try {
      await API.requestAssignmentRevision(clsId, asgnId, learnerId, {
        teacher_note: teacherNote || undefined,
      });
      state.workflowNotice = "已向该学生发起订正要求。";
      await loadLiveAssignmentWorkflow(clsId, asgnId);
    } catch (err) {
      state.workflowError = formatApiErr(err);
    } finally {
      state.workflowBusy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-set-extension") {
    e.preventDefault();
    if (state.workflowBusy) return;
    const form = e.target;
    const clsId = form.dataset.liveClass;
    const asgnId = form.dataset.liveAssignment;
    const learnerId = form.dataset.liveLearner;
    const deadlineRaw = form.elements.extended_deadline?.value?.trim() || "";
    const reason = form.elements.reason?.value?.trim() || "";
    const extendedUnix = parseLocalDateTimeToUnix(deadlineRaw);
    if (extendedUnix === null) {
      state.workflowError = { message: "延期截止时间格式无效，请使用 YYYY-MM-DD HH:MM。", requestId: null };
      render();
      return;
    }
    state.workflowBusy = true;
    state.workflowError = null;
    state.workflowNotice = "";
    render();
    try {
      await API.setAssignmentExtension(clsId, asgnId, learnerId, {
        extended_deadline: extendedUnix,
        reason: reason || undefined,
      });
      state.workflowNotice = "已为该学生设置个别延期。";
      await Promise.all([
        loadLiveAssignmentWorkflow(clsId, asgnId),
        loadLiveSelectedAssignmentData(clsId, state.assignmentId),
      ]);
    } catch (err) {
      state.workflowError = formatApiErr(err);
    } finally {
      state.workflowBusy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-create-appeal") {
    e.preventDefault();
    if (state.appealForm.busy) return;
    const form = e.target;
    const clsId = form.dataset.liveClass;
    const asgnId = form.dataset.liveAssignment;
    const reason = (state.appealForm.reason || document.getElementById("appeal-reason")?.value || "").trim();
    if (!reason) {
      state.appealForm.error = { message: "请填写申诉原因。", requestId: null };
      render();
      return;
    }
    state.appealForm.busy = true;
    state.appealForm.error = null;
    state.appealForm.notice = "";
    render();
    try {
      await API.createGradeAppeal(clsId, asgnId, { reason });
      state.appealForm.reason = "";
      state.appealForm.notice = "已提交成绩申诉，等待任课教师处理。";
      await loadLiveAssignmentWorkflow(clsId, asgnId);
    } catch (err) {
      state.appealForm.error = formatApiErr(err);
    } finally {
      state.appealForm.busy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-home-quick-jump") {
    e.preventDefault();
    const q = (state.homeQuickJump || document.getElementById("home-quick-jump")?.value || "").trim();
    if (!q) {
      state.view = "problems";
      syncSidebarForView();
      render();
      loadLiveProblems({ append: false });
      return;
    }
    const lower = q.toLowerCase();
    const exactProb = (state.live.problems || []).find((p) => String(p.id || "").toLowerCase() === lower);
    if (exactProb) {
      if (state.problemId !== exactProb.id || state.ideContext !== "public") resetIdeLiveTransient();
      state.problemId = exactProb.id;
      state.ideContext = "public";
      state.view = "ide";
      state.ideLeftTab = "statement";
      state.homeQuickJump = "";
      syncSidebarForView();
      render();
      loadLiveProblemDetail(exactProb.id);
      return;
    }
    state.search = q;
    state.difficulty = "all";
    state.tagFilter = "all";
    state.view = "problems";
    state.homeQuickJump = "";
    syncSidebarForView();
    render();
    loadLiveProblems({ append: false });
    return;
  }

  if (e.target.id === "form-social-follow") {
    e.preventDefault();
    const raw = (state.socialFollowInput || document.getElementById("social-follow-input")?.value || "").trim();
    const target = raw.replace(/^@+/, "").trim();
    if (!target) return;
    try {
      await API.followUser(target);
      state.socialFollowInput = "";
      showToast(`已关注 @${target}`, "ok");
      await loadLiveFollowingAndFeed();
      render();
    } catch (err) {
      showToast(formatApiErr(err).message, "error");
    }
    return;
  }

  if (e.target.id === "form-dm-start-peer") {
    e.preventDefault();
    const peer = (state.dmNewPeer || "").trim();
    if (!peer) return;
    state.dmPeer = peer;
    state.dmNewPeer = "";
    writeUrlState();
    render();
    loadLiveDirectMessages(peer).then(() => render());
    return;
  }

  if (e.target.id === "form-send-dm") {
    e.preventDefault();
    if (state.live.dmBusy) return;
    const peer = e.target.dataset.dmPeer || state.dmPeer;
    const body = (state.dmDraft || document.getElementById("dm-body-input")?.value || "").trim();
    if (!peer || !body) return;
    state.live.dmBusy = true;
    state.live.dmError = null;
    render();
    try {
      await API.sendDirectMessage(peer, body);
      state.dmDraft = "";
      await loadLiveDirectMessages(peer);
    } catch (err) {
      state.live.dmError = formatApiErr(err);
    } finally {
      state.live.dmBusy = false;
      render();
      scrollChatMessagesToBottom();
      document.getElementById("dm-body-input")?.focus();
    }
    return;
  }

  if (e.target.id === "form-create-group") {
    e.preventDefault();
    if (state.groupForm.busy) return;
    const name = (state.groupForm.name || "").trim();
    const description = (state.groupForm.description || "").trim();
    if (!name) return;
    state.groupForm.busy = true;
    state.live.groupsError = null;
    state.live.groupsNotice = "";
    render();
    try {
      const created = await API.createStudyGroup({ name, description });
      state.groupForm.name = "";
      state.groupForm.description = "";
      state.groupPanelMode = "";
      state.activeGroupId = created.group_id;
      state.live.groupsNotice = "已创建学习小组。";
      showToast("已创建学习小组。", "ok");
      await loadLiveStudyGroups();
    } catch (err) {
      state.live.groupsError = formatApiErr(err);
    } finally {
      state.groupForm.busy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-join-group") {
    e.preventDefault();
    if (state.groupForm.busy) return;
    const code = (state.groupForm.inviteCode || "").trim();
    if (!code) return;
    state.groupForm.busy = true;
    state.live.groupsError = null;
    state.live.groupsNotice = "";
    render();
    try {
      const joined = await API.joinStudyGroup(code);
      state.groupForm.inviteCode = "";
      state.groupPanelMode = "";
      state.activeGroupId = joined.group_id;
      state.live.groupsNotice = "已加入学习小组。";
      showToast("已加入学习小组。", "ok");
      await loadLiveStudyGroups();
    } catch (err) {
      state.live.groupsError = formatApiErr(err);
    } finally {
      state.groupForm.busy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-create-group-list") {
    e.preventDefault();
    if (state.groupForm.busy) return;
    const gid = e.target.dataset.groupId;
    const title = (e.target.elements.title?.value || "").trim();
    const rawIds = (e.target.elements.problem_ids?.value || "").trim();
    const problemIds = rawIds.split(/[,，\s]+/).map((s) => s.trim()).filter(Boolean);
    if (!gid || !title || problemIds.length === 0) return;
    state.groupForm.busy = true;
    state.live.groupsError = null;
    state.live.groupsNotice = "";
    render();
    try {
      await API.createStudyGroupList(gid, { title, problem_ids: problemIds });
      state.live.groupsNotice = "已添加小组共享题单。";
      await loadLiveStudyGroupDetail(gid);
    } catch (err) {
      state.live.groupsError = formatApiErr(err);
    } finally {
      state.groupForm.busy = false;
      render();
    }
    return;
  }

  if (e.target.dataset.submitReportForm) {
    e.preventDefault();
    const postId = Number(e.target.dataset.submitReportForm);
    const reason = (e.target.elements.reason?.value || "").trim();
    if (!postId || !reason) return;
    try {
      await API.createContentReport({ target_kind: "discussion", target_id: postId, reason });
      state.reportDiscId = 0;
      state.live.reportDiscError = null;
      state.live.problemNotice = "已提交内容举报，感谢反馈。";
      showToast("已提交内容举报，感谢反馈。", "ok");
    } catch (err) {
      state.live.reportDiscError = formatApiErr(err);
      state.live.problemNotice = "";
    }
    render();
    return;
  }

  if (e.target.dataset.resolveReportForm) {
    e.preventDefault();
    if (state.live.moderationBusy) return;
    const rid = Number(e.target.dataset.resolveReportForm);
    const action = e.target.elements.action?.value || "dismiss";
    const note = (e.target.elements.note?.value || "").trim();
    state.live.moderationBusy = true;
    state.live.moderationError = null;
    state.live.moderationNotice = "";
    render();
    try {
      await API.resolveModerationReport(rid, { action, note });
      state.live.moderationNotice = "已完成内容审核处理。";
      await loadLiveModerationReports(state.moderationFilter || "open");
    } catch (err) {
      state.live.moderationError = formatApiErr(err);
    } finally {
      state.live.moderationBusy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-scoped-announcement") {
    e.preventDefault();
    if (state.scopedAnnForm.busy) return;
    const scopeKind = e.target.elements.scope_kind?.value || "class";
    const scopeId = scopeKind === "grade" ? e.target.dataset.gradeScope : e.target.dataset.classId;
    const severity = e.target.elements.severity?.value || "info";
    const title = (e.target.elements.title?.value || "").trim();
    const body = (e.target.elements.body?.value || "").trim();
    if (!title || !body) return;
    state.scopedAnnForm.busy = true;
    state.scopedAnnForm.error = null;
    state.scopedAnnForm.notice = "";
    render();
    try {
      await API.createScopedAnnouncement({ scope_kind: scopeKind, scope_id: scopeId, severity, title, body });
      state.scopedAnnForm.notice = "已发布班级/年级公告并推送通知。";
      state.scopedAnnOpen = false;
      await loadLiveScopedAnnouncements();
    } catch (err) {
      state.scopedAnnForm.error = formatApiErr(err);
    } finally {
      state.scopedAnnForm.busy = false;
      render();
    }
    return;
  }

  if (e.target.dataset.wbNotesForm) {
    e.preventDefault();
    if (state.live.wrongBookBusy) return;
    const pid = e.target.dataset.wbNotesForm;
    const notes = e.target.elements.notes?.value ?? "";
    state.live.wrongBookBusy = true;
    state.live.wrongBookError = null;
    state.live.wrongBookNotice = "";
    render();
    try {
      await API.updateWrongBookEntry(pid, { notes });
      state.live.wrongBookNotice = "已保存错题笔记。";
      await loadLiveWrongBook(state.wrongBookFilter || "all");
    } catch (err) {
      state.live.wrongBookError = formatApiErr(err);
    } finally {
      state.live.wrongBookBusy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-ide-save-template") {
    e.preventDefault();
    const problem = getProblem(state.problemId);
    if (!problem) return;
    const name = (state.ideTemplateName || document.getElementById("ide-tpl-name")?.value || "").trim();
    const eLang = toEditorLang(state.language);
    const apiLang = toApiLang(eLang);
    const source = ideEditor ? ideEditor.getValue() : getCodeFor(problem, eLang);
    if (!name || !source) {
      state.live.problemError = { message: "请填写模板名称和代码内容。", requestId: null };
      render();
      return;
    }
    if (ideTemplateSave || !checkIdeLanguage(apiLang)) return;
    const save = { key: currentIdeKey(), drafts: state.codeDrafts };
    ideTemplateSave = save;
    try {
      await API.createCodeTemplate({
        language: apiLang,
        name,
        source,
        is_default: Boolean(state.ideTemplateDefault),
      });
      if (save.drafts !== state.codeDrafts) return;
      if (ideTemplateSave === save && save.key === currentIdeKey()) {
        state.ideTemplateSaveOpen = false;
        state.ideTemplateName = "";
        state.ideTemplateDefault = false;
      }
      await loadLiveCodeTemplates();
      refreshIdeEditorBarOnly();
    } catch (err) {
      if (ideTemplateSave === save && save.key === currentIdeKey()) {
        showToast(formatApiErr(err).message + "，请重试。", "error");
      }
    } finally {
      if (ideTemplateSave === save) ideTemplateSave = null;
    }
    return;
  }

  if (e.target.id === "form-code-template") {
    e.preventDefault();
    const tf = state.templateForm;
    if (tf.busy) return;
    const name = (tf.name || "").trim();
    const source = tf.source || "";
    if (!name || !source) {
      tf.error = { message: "请填写模板名称和代码内容。", requestId: null };
      render();
      return;
    }
    tf.busy = true;
    tf.error = null;
    tf.notice = "";
    render();
    try {
      if (tf.id) {
        await API.updateCodeTemplate(tf.id, {
          name,
          source,
          is_default: Boolean(tf.isDefault),
        });
        tf.notice = "已更新代码模板。";
      } else {
        await API.createCodeTemplate({
          language: tf.language,
          name,
          source,
          is_default: Boolean(tf.isDefault),
        });
        tf.notice = "已保存代码模板。";
      }
      if (tf !== state.templateForm) return;
      tf.id = null;
      tf.name = "";
      tf.source = "";
      tf.isDefault = false;
      await loadLiveCodeTemplates();
    } catch (err) {
      tf.error = formatApiErr(err);
    } finally {
      tf.busy = false;
      render();
    }
    return;
  }

  if (e.target.dataset.resolveAppealForm) {
    e.preventDefault();
    if (state.workflowBusy) return;
    const form = e.target;
    const appealId = form.dataset.resolveAppealForm;
    const clsId = form.dataset.liveClass;
    const asgnId = form.dataset.liveAssignment;
    const decision = form.elements.decision?.value || "approved";
    const approved = decision === "approved";
    const overrideRaw = (form.elements.override_score?.value || "").trim();
    const teacherReply = (form.elements.teacher_reply?.value || "").trim();
    const payload = { approved, teacher_reply: teacherReply };
    if (approved && overrideRaw !== "") {
      const score = Number(overrideRaw);
      if (!Number.isFinite(score) || score < 0 || score > 100) {
        state.workflowError = { message: "改分数值须在 0 到 100 之间。", requestId: null };
        render();
        return;
      }
      payload.override_score_bp = Math.round(score * 100);
    }
    state.workflowBusy = true;
    state.workflowError = null;
    state.workflowNotice = "";
    render();
    try {
      await API.resolveGradeAppeal(clsId, asgnId, appealId, payload);
      state.workflowNotice = "已处理该成绩申诉。";
      await Promise.all([
        loadLiveAssignmentWorkflow(clsId, asgnId),
        loadLiveSelectedAssignmentData(clsId, state.assignmentId),
      ]);
    } catch (err) {
      state.workflowError = formatApiErr(err);
    } finally {
      state.workflowBusy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-create-problem") {
    e.preventDefault();
    const draftOnly = forceDraftOnlySubmit;
    forceDraftOnlySubmit = false;
    const f = state.problemForm;
    const targetVisibility = draftOnly ? "draft" : f.visibility;
    if (!f.title.trim()) {
      f.error = "请填写题目标题。";
      render();
      return;
    }
    const tags = f.tags.split(/[,，、]/).map((s) => s.trim()).filter(Boolean);
    let pid = f.id.trim();
    const hiddenCases = (f.hiddenCases || [])
      .filter((c) => c.input !== "" || c.expected !== "")
      .map((c) => ({ input: String(c.input), expected: String(c.expected) }));
    const finalHidden = hiddenCases.length > 0
      ? hiddenCases
      : [{ input: String(f.sampleIn || ""), expected: String(f.sampleOut || "") }];
    const rawSubtasks = Array.isArray(f.subtasks) ? f.subtasks : [];
    const subtasksPayload = rawSubtasks.length > 0
      ? rawSubtasks.map((s) => ({
          case_count: Math.max(1, Number(s.caseCount) || 1),
          score_basis_points: Math.max(1, Math.round((Number(s.points) || 0) * 100)),
          ...(Array.isArray(s.dependsOn) && s.dependsOn.length > 0 ? { depends_on: s.dependsOn.map(Number) } : {}),
        }))
      : [{ case_count: finalHidden.length, score_basis_points: 10000 }];
    const draft = {
      title: f.title.trim(),
      statement: f.statement.trim() || "请按样例输入输出格式编写程序。",
      difficulty: f.difficulty || "basic",
      tags,
      samples: f.sampleIn || f.sampleOut ? [{ id: "s1", input: String(f.sampleIn || ""), expected: String(f.sampleOut || "") }] : [],
      hidden_cases: finalHidden,
      io_mode: f.ioMode || "stdio",
      io_filename: f.ioMode === "file" ? (f.ioFilename || "").trim() : null,
      limits: {
        time_policy: f.timePolicy,
        time_ms: Math.min(10000, Math.max(50, Number(f.timeLimitMs) || 1000)),
        memory_mib: Math.min(512, Math.max(16, Number(f.memoryLimitMb) || 256)),
      },
      subtasks: subtasksPayload,
    };
    try {
      f.error = "";
      if (!pid) {
        const prefix = f.prefix || (targetVisibility === "class" || targetVisibility === "draft" ? "T" : "P");
        const alloc = await API.allocateProblemIds({ prefix, count: 1 });
        pid = alloc?.problem_id || `P${Date.now().toString().slice(-4)}`;
        f.id = pid;
      }
      const rev = (f.revision || "v1").trim() || "v1";
      await API.saveTeacherProblemDraft(pid, rev, draft);
      if (f.judgeMode === "answer_only") {
        await API.setTeacherProblemDraftJudge(pid, rev, {
          mode: "answer_only",
          checker_source: (f.judgeSource || "").trim() || null,
        });
      } else if (f.judgeMode !== "text" && f.judgeSource.trim()) {
        await API.setTeacherProblemDraftJudge(pid, rev, { mode: f.judgeMode, source: f.judgeSource });
      }
      if (targetVisibility !== "draft") {
        const vis = targetVisibility === "public" ? "public_now" : "scoped";
        await API.publishTeacherProblemDraft(pid, rev, { visibility: vis });
      }
      f.createdId = pid;
      state.live.authorNotice = targetVisibility === "draft"
        ? `已保存草稿 ${pid} (${rev})（未公开发布）。`
        : `已发布题目 ${pid} (${rev})。`;
      state.authorSelectedPid = pid;
      await Promise.all([
        loadLiveTeacherProblems(),
        loadLiveProblemRevisions(pid, { silent: true }),
        loadLiveProblems({ append: false, silent: true }),
      ]);
    } catch (err) {
      f.error = formatApiErr(err).message;
    }
    render();
    return;
  }

  if (e.target.id === "form-auth") {
    e.preventDefault();
    const passInputEl = document.getElementById("auth-pass");
    const handle = state.authHandle.trim();
    const pass = (passInputEl && typeof passInputEl.value === "string" && passInputEl.value) || state.authPassword;
    const clearPasswordInputs = () => {
      state.authPassword = "";
      if (passInputEl) passInputEl.value = "";
      const livePassEl = document.getElementById("auth-pass");
      if (livePassEl) livePassEl.value = "";
    };
    if (!handle || !pass) {
      clearPasswordInputs();
      state.authError = "请填写账号 ID 与密码。";
      state.live.authRequestId = null;
      render();
      return;
    }
    if (state.live.authBusy) return;
    clearPasswordInputs();
    state.live.authBusy = true;
    state.authError = "";
    state.authNotice = "";
    state.live.authRequestId = null;
    render();
    try {
      if (state.authTab === "register") {
        await API.registerStudent(handle, pass);
        await API.loginSession(handle, pass);
        await API.setRankingPreferences(handle).catch(() => {});
      } else {
        try {
          await API.loginSession(handle, pass);
        } catch (err) {
          if (err?.status !== 409 || err.code !== "password_change_required") throw err;
          const { completeFirstLogin } = await import("./first-login.js");
          if (!await completeFirstLogin(handle, pass)) return;
        }
      }
      const bs = await API.getBootstrap();
      applyBootstrap(bs);
      connectUserEventStream();
      clearLiveUserCaches();
      await hydrateLiveInitialData();
      state.authError = "";
      state.live.authRequestId = null;
      state.view = "home";
      syncSidebarForView();
    } catch (err) {
      const info = formatApiErr(err);
      state.authError = state.authTab === "login" && err?.status === 401
        ? "账号或密码错误，请检查后重试。"
        : info.message;
      state.live.authRequestId = info.requestId;
    } finally {
      clearPasswordInputs();
      state.live.authBusy = false;
      render();
      if (state.view !== "auth" && !["home", "problems", "leaderboard", "contests"].includes(state.view)) {
        loadLiveDataForCurrentView();
      }
    }
    return;
  }

  if (e.target.id === "form-create-list") {
    e.preventDefault();
    const key = state.newListKey.trim();
    const title = state.newListTitle.trim();
    if (!key || !title) {
      state.live.listsError = { message: "请填写题单标识与名称。", requestId: null };
      render();
      return;
    }
    state.live.listsError = null;
    try {
      const created = await API.createProblemList(key, title);
      state.newListKey = "";
      state.newListTitle = "";
      state.activeListKey = created?.key || key;
      state.renameListTitle = created?.title || title;
      state.live.listsNotice = `已创建题单「${state.renameListTitle}」。`;
      await loadLiveProblemLists();
    } catch (err) {
      state.live.listsError = formatApiErr(err);
      render();
    }
    return;
  }

  if (e.target.id === "form-rename-list") {
    e.preventDefault();
    const key = state.activeListKey;
    const title = state.renameListTitle.trim();
    if (!key || !title) return;
    state.live.listsError = null;
    try {
      await API.renameProblemList(key, title);
      state.live.listsNotice = `已重命名为「${title}」。`;
      await loadLiveProblemLists();
    } catch (err) {
      state.live.listsError = formatApiErr(err);
      render();
    }
    return;
  }

  if (e.target.id === "form-add-list-problem") {
    e.preventDefault();
    const key = state.activeListKey;
    const pid = state.addProbToListId.trim();
    if (!key || !pid) return;
    state.live.listsError = null;
    try {
      await API.addProblemToList(key, pid);
      state.addProbToListId = "";
      state.live.listsNotice = `已将 ${pid} 加入题单。`;
      await loadLiveListProblems(key);
    } catch (err) {
      state.live.listsError = formatApiErr(err);
      render();
    }
    return;
  }

  if (e.target.id === "form-ops-lookup") {
    e.preventDefault();
    const ops = state.ops;
    const sid = ops.lookupId.trim();
    if (!sid) {
      ops.lookupError = { message: "请输入提交编号。", requestId: null };
      render();
      return;
    }
    ops.lookupError = null;
    ops.lookupBusy = true;
    render();
    try {
      ops.sub = await API.getOpsSubmission(sid, ops.schoolId.trim() || undefined);
    } catch (err) {
      ops.sub = null;
      ops.lookupError = formatApiErr(err);
    } finally {
      ops.lookupBusy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-ops-rejudge") {
    e.preventDefault();
    const ops = state.ops;
    const sid = (ops.rejudgeSubId || ops.sub?.submission_id || ops.lookupId || "").trim();
    if (!sid) {
      ops.rejudgeError = { message: "请先填写目标提交编号。", requestId: null };
      render();
      return;
    }
    ops.rejudgeError = null;
    ops.rejudgeRes = null;
    ops.rejudgeBusy = true;
    render();
    try {
      ops.rejudgeRes = await API.rejudgeOpsSubmission(sid, {
        request_id: ops.rejudgeReqId.trim() || undefined,
        reason: ops.rejudgeReason.trim() || undefined,
        school_id: ops.schoolId.trim() || undefined,
      });
      loadLiveOpsHealth({ silent: false });
    } catch (err) {
      ops.rejudgeError = formatApiErr(err);
    } finally {
      ops.rejudgeBusy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-problem-discussion") {
    e.preventDefault();
    const df = state.discussionForm;
    if (!state.problemId || !df.title.trim() || !df.body.trim()) {
      df.error = "请填写标题和正文内容。";
      render();
      return;
    }
    df.busy = true;
    df.error = null;
    render();
    try {
      await API.createProblemDiscussion(state.problemId, {
        kind: df.kind || "discussion",
        title: df.title.trim(),
        body: df.body.trim(),
      });
      df.title = "";
      df.body = "";
      df.open = false;
      await loadLiveDiscussions(state.problemId);
    } catch (err) {
      df.error = formatApiErr(err);
    } finally {
      df.busy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-contest-create-team") {
    e.preventDefault();
    const cid = state.activeContestId;
    const tf = state.contestTeamForm;
    if (!cid || !tf.name.trim()) {
      tf.error = "请填写队伍名称。";
      render();
      return;
    }
    tf.busy = true;
    tf.error = null;
    render();
    try {
      await API.createContestTeam(cid, { name: tf.name.trim() });
      tf.name = "";
      state.live.contestRoomNotice = "已创建队伍并自动完成报名。";
      await loadLiveContestRoom(cid);
    } catch (err) {
      tf.error = formatApiErr(err);
    } finally {
      tf.busy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-contest-join-team") {
    e.preventDefault();
    const cid = state.activeContestId;
    const tf = state.contestTeamForm;
    if (!cid || !tf.inviteCode.trim()) {
      tf.error = "请输入队伍邀请码。";
      render();
      return;
    }
    tf.busy = true;
    tf.error = null;
    render();
    try {
      await API.joinContestTeam(cid, { invite_code: tf.inviteCode.trim() });
      tf.inviteCode = "";
      state.live.contestRoomNotice = "已加入队伍并自动完成报名。";
      await loadLiveContestRoom(cid);
    } catch (err) {
      tf.error = formatApiErr(err);
    } finally {
      tf.busy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-contest-hack") {
    e.preventDefault();
    const cid = state.activeContestId;
    const hf = state.contestHackForm;
    if (!cid || !hf.targetSubmissionId.trim() || !hf.hackInput) {
      hf.error = "请指定目标提交编号并输入反例数据。";
      render();
      return;
    }
    hf.busy = true;
    hf.error = null;
    render();
    try {
      await API.submitContestHack(cid, {
        target_submission_id: hf.targetSubmissionId.trim(),
        hack_input: hf.hackInput,
      });
      hf.hackInput = "";
      state.live.contestRoomNotice = "已提交 Hack 反例，评测队列正在使用官方标程与目标代码沙箱校验。";
      await loadLiveContestHacks(cid);
    } catch (err) {
      hf.error = formatApiErr(err);
    } finally {
      hf.busy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-contest-appeal") {
    e.preventDefault();
    const cid = state.activeContestId;
    const af = state.contestAppealForm;
    if (!cid || !af.submissionId.trim() || !af.reason.trim()) {
      af.error = "请选择要申诉的提交并填写申诉理由。";
      render();
      return;
    }
    af.busy = true;
    af.error = null;
    render();
    try {
      await API.createContestAppeal(cid, {
        submission_id: af.submissionId.trim(),
        reason: af.reason.trim(),
      });
      af.reason = "";
      state.live.contestRoomNotice = "竞赛申诉已提交，等待裁判仲裁。";
      await loadLiveContestRoom(cid);
    } catch (err) {
      af.error = formatApiErr(err);
    } finally {
      af.busy = false;
      render();
    }
    return;
  }

  if (e.target.classList && e.target.classList.contains("contest-appeal-resolve-form")) {
    e.preventDefault();
    const aid = Number(e.target.dataset.resolveContestAppeal);
    const cid = e.target.dataset.contestId || state.activeContestId;
    const noteEl = e.target.querySelector('input[name="ruling_note"]');
    const rejEl = e.target.querySelector('input[name="trigger_rejudge"]');
    const decision = e.submitter?.dataset?.decision || "upheld";
    const rulingNote = (noteEl?.value || "").trim();
    if (!aid || !cid || !rulingNote) return;
    try {
      await API.resolveContestAppeal(cid, aid, {
        decision,
        ruling_note: rulingNote,
        trigger_rejudge: Boolean(rejEl?.checked) || decision === "rejudged",
      });
      state.live.contestRoomNotice = "仲裁结果已保存并通知选手。";
      await loadLiveContestRoom(cid);
    } catch (err) {
      state.live.contestRoomError = formatApiErr(err);
      render();
    }
    return;
  }

  if (e.target.id === "form-contest-clar") {
    e.preventDefault();
    const cf = state.clarForm;
    const contest = getContest(state.activeContestId);
    if (!contest || !cf.question.trim()) {
      cf.error = "请填写公告或提问内容。";
      render();
      return;
    }
    cf.busy = true;
    cf.error = null;
    render();
    try {
      await API.createContestClarification(contest.id, {
        problem_id: cf.problemId || null,
        question: cf.question.trim(),
        is_announcement: contest.isOrganizer && cf.isAnnouncement !== false,
      });
      cf.question = "";
      const res = await API.listContestClarifications(contest.id).catch(() => null);
      if (res) state.live.contestClarifications = res.clarifications || [];
    } catch (err) {
      cf.error = formatApiErr(err);
    } finally {
      cf.busy = false;
      render();
    }
    return;
  }

  if (e.target.classList && e.target.classList.contains("clar-reply-form")) {
    e.preventDefault();
    const clarId = Number(e.target.dataset.replyClar);
    const cid = e.target.dataset.contestId || state.activeContestId;
    const answerEl = e.target.querySelector('input[name="answer"]');
    const pubEl = e.target.querySelector('input[name="is_public"]');
    const answer = (answerEl?.value || "").trim();
    if (!clarId || !cid || !answer) return;
    try {
      await API.replyContestClarification(cid, clarId, {
        answer,
        is_public: pubEl ? pubEl.checked : true,
      });
      const res = await API.listContestClarifications(cid).catch(() => null);
      if (res) state.live.contestClarifications = res.clarifications || [];
    } catch (err) {
      state.live.contestRoomError = formatApiErr(err);
    }
    render();
    return;
  }

  if (e.target.id === "form-change-password") {
    e.preventDefault();
    const f = state.pwForm;
    f.error = null;
    f.notice = "";
    if (!f.current || !f.next) {
      f.error = { message: "请填写当前密码与新密码。", requestId: null };
      render();
      return;
    }
    if (f.next.length < 8) {
      f.error = { message: "新密码长度至少为 8 位。", requestId: null };
      render();
      return;
    }
    if (f.next !== f.confirm) {
      f.error = { message: "两次输入的新密码不一致。", requestId: null };
      render();
      return;
    }
    f.busy = true;
    render();
    try {
      await API.changeMyPassword(f.current, f.next);
      f.current = "";
      f.next = "";
      f.confirm = "";
      f.notice = "密码已更新，其他设备上的历史登录会话已失效。";
    } catch (err) {
      f.error = formatApiErr(err);
    } finally {
      f.busy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-ops-announcement") {
    e.preventDefault();
    const ops = state.ops;
    ops.annError = null;
    ops.annNotice = "";
    if (!ops.annTitle.trim() || !ops.annBody.trim()) {
      ops.annError = { message: "请填写公告标题与正文。", requestId: null };
      render();
      return;
    }
    ops.annBusy = true;
    render();
    try {
      await API.createOpsAnnouncement({
        title: ops.annTitle.trim(),
        body: ops.annBody.trim(),
        severity: ops.annSeverity || "info",
      });
      ops.annTitle = "";
      ops.annBody = "";
      ops.annNotice = "全站公告已发布。";
      await Promise.all([
        loadLiveOpsAnnouncements({ silent: true }),
        API.listActiveAnnouncements().then((r) => { state.live.announcements = r?.announcements || []; }).catch(() => {}),
      ]);
    } catch (err) {
      ops.annError = formatApiErr(err);
    } finally {
      ops.annBusy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-ops-site-policy") {
    e.preventDefault();
    if (state.ops.policyBusy) return;
    const allowReg = Boolean(document.getElementById("ops-policy-reg")?.checked);
    const guestPub = Boolean(document.getElementById("ops-policy-guest")?.checked);
    state.ops.policyBusy = true;
    state.ops.policyError = null;
    state.ops.policyNotice = "";
    render();
    try {
      const updated = await API.updateOpsSitePolicy({
        allow_self_registration: allowReg,
        guest_public_access: guestPub,
      });
      state.live.sitePolicy = {
        allowSelfRegistration: Boolean(updated.allow_self_registration),
        guestPublicAccess: Boolean(updated.guest_public_access),
      };
      state.ops.policyNotice = "站点访问与注册策略已即时生效。";
      showToast("站点策略已保存", "ok");
    } catch (err) {
      state.ops.policyError = formatApiErr(err);
    } finally {
      state.ops.policyBusy = false;
      render();
    }
    return;
  }

  if (formId === "form-upsert-track") {
    e.preventDefault();
    const f = state.trackForm;
    if (f.busy) return;
    const fd = new FormData(e.target);
    const trackId = String(fd.get("track_id") || "").trim();
    const title = String(fd.get("title") || "").trim();
    const description = String(fd.get("description") || "").trim();
    const band = String(fd.get("difficulty_band") || "general");
    const isOfficial = fd.get("is_official") === "on";
    const stagesText = String(fd.get("stages_text") || "");
    f.trackId = trackId;
    f.title = title;
    f.description = description;
    f.band = band;
    f.isOfficial = isOfficial;
    f.stagesText = stagesText;
    const stages = stagesText
      .split(/\r?\n/)
      .map((l) => l.trim())
      .filter(Boolean)
      .map((line) => {
        const parts = line.split("|").map((s) => s.trim());
        const sTitle = parts[0] || "阶段";
        const req = parts.length >= 3 ? Math.max(0, Number(parts[1]) || 0) : 1;
        const pidsRaw = parts.length >= 3 ? parts[2] : (parts[1] || "");
        const problem_ids = pidsRaw.split(/[,，\s]+/).map((s) => s.trim()).filter(Boolean);
        return { title: sTitle, description: "", required_pass_count: req, problem_ids };
      })
      .filter((s) => s.problem_ids.length > 0);
    f.error = null;
    if (!trackId || !title || stages.length === 0) {
      f.error = { message: "请填写训练营标识、标题以及至少 1 个包含题号的阶段。", requestId: null };
      render();
      return;
    }
    f.busy = true;
    render();
    try {
      const saved = await API.upsertTrainingTrack({
        track_id: trackId,
        title,
        description,
        difficulty_band: band,
        is_official: isOfficial,
        published: true,
        stages,
      });
      f.open = false;
      state.live.activeTrackId = saved.track_id;
      showToast(`已保存训练营「${saved.title}」`, "ok");
      await loadLiveTracks(saved.track_id);
    } catch (err) {
      f.error = formatApiErr(err);
    } finally {
      f.busy = false;
      render();
    }
    return;
  }

  if (formId === "form-clone-homework") {
    e.preventDefault();
    if (state.hwCloneBusy) return;
    const fd = new FormData(e.target);
    const srcClass = e.target.dataset.classId || state.classroomId;
    const srcHw = e.target.dataset.homeworkId || "";
    const targetClass = String(fd.get("target_class_id") || "").trim();
    const newTitle = String(fd.get("new_title") || "").trim();
    const dlRaw = String(fd.get("new_deadline") || "").trim();
    const publishNow = fd.get("publish_now") === "on";
    const newDeadline = dlRaw ? parseLocalDateTimeToUnix(dlRaw) : null;
    if (dlRaw && newDeadline === null) {
      state.hwCloneError = { message: "截止时间格式无效，请使用 YYYY-MM-DD HH:MM。", requestId: null };
      render();
      return;
    }
    state.hwCloneBusy = true;
    state.hwCloneError = null;
    state.hwCloneNotice = "";
    render();
    try {
      const newHwId = `hw-${Date.now().toString(36)}`;
      await API.cloneHomework(srcClass, srcHw, {
        target_class_id: targetClass,
        new_homework_id: newHwId,
        new_title: newTitle || undefined,
        new_deadline: newDeadline || undefined,
        publish_now: publishNow,
      });
      state.hwCloneNotice = "跨班克隆作业成功。";
      showToast("跨班克隆作业成功", "ok");
      await loadLiveClassesAndAssignments();
    } catch (err) {
      state.hwCloneError = formatApiErr(err);
    } finally {
      state.hwCloneBusy = false;
      render();
    }
    return;
  }

  if (formId === "form-hw-batch-workflow") {
    e.preventDefault();
    if (state.hwBatchBusy) return;
    const clsId = e.target.dataset.classId || state.classroomId;
    const asgnId = e.target.dataset.assignmentId || "";
    const fd = new FormData(e.target);
    const action = String(fd.get("action") || "request_revision");
    const note = String(fd.get("note") || "").trim();
    const learnerIds = Array.from(state.hwSelectedLearners || []);
    if (!clsId || !asgnId || learnerIds.length === 0) return;
    let payload = null;
    if (action === "set_extension") {
      const extDeadline = parseLocalDateTimeToUnix(String(fd.get("extended_deadline") || "").trim());
      if (extDeadline === null) {
        state.hwBatchError = { message: "延期截止时间格式无效，请使用 YYYY-MM-DD HH:MM。", requestId: null };
        render();
        return;
      }
      payload = { action: "set_extension", learner_ids: learnerIds, extended_deadline: extDeadline, reason: note };
    } else {
      payload = { action: "request_revision", learner_ids: learnerIds, teacher_note: note };
    }
    state.hwBatchBusy = true;
    state.hwBatchError = null;
    state.hwBatchNotice = "";
    render();
    try {
      const res = await API.batchAssignmentWorkflow(clsId, asgnId, payload);
      state.hwBatchNotice = `已批量处理 ${res.updated_count} 名学生。`;
      state.hwSelectedLearners = new Set();
      showToast(`已批量处理 ${res.updated_count} 名学生`, "ok");
      await loadLiveAssignmentWorkflow(clsId, asgnId);
    } catch (err) {
      state.hwBatchError = formatApiErr(err);
    } finally {
      state.hwBatchBusy = false;
      render();
    }
    return;
  }

  if (formId === "form-ops-create-account") {
    e.preventDefault();
    if (state.ops.createBusy) return;
    const fd = new FormData(e.target);
    const id = String(fd.get("account_id") || fd.get("id") || "").trim();
    let password = String(fd.get("password") || "").trim();
    const role = String(fd.get("role") || "student");
    const isOp = fd.get("is_site_operator") === "on";
    const schoolId = String(fd.get("school_admin_id") || "").trim();
    state.ops.accountsError = null;
    state.ops.accountsNotice = "";
    if (!id) {
      state.ops.accountsError = { message: "请填写账号 ID。", requestId: null };
      render();
      return;
    }
    if (!password) {
      password = generateReadablePassword(12);
    } else if (password.length < 8) {
      state.ops.accountsError = { message: "密码至少需要 8 位字符（或留空自动生成）。", requestId: null };
      render();
      return;
    }
    state.ops.createBusy = true;
    render();
    try {
      await API.createOpsAccount({
        id,
        password,
        role,
        is_site_operator: isOp,
        school_admin_id: schoolId || undefined,
      });
      state.ops.lastCreatedCredential = { id, role, initial_password: password };
      state.ops.accountsNotice = `已创建账号 ${id}（${role === "teacher" ? "教师" : "学生"}），请及时导出或复制初始密码下发。`;
      state.ops.createOpen = false;
      await loadLiveOpsAccounts({ silent: true });
    } catch (err) {
      state.ops.accountsError = formatApiErr(err);
    } finally {
      state.ops.createBusy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-ops-batch-import") {
    e.preventDefault();
    if (state.ops.batchBusy) return;
    const defaultRole = e.target.querySelector('select[name="default_role"]')?.value || "student";
    const items = parseBatchAccountText(state.ops.batchText, defaultRole);
    state.ops.accountsError = null;
    state.ops.accountsNotice = "";
    if (items.length === 0) {
      state.ops.accountsError = { message: "请至少输入一个有效账号 ID。", requestId: null };
      render();
      return;
    }
    state.ops.batchBusy = true;
    render();
    try {
      const report = await API.batchImportOpsAccounts(items);
      state.ops.batchReport = report;
      state.ops.accountsNotice = `批量导入完成：新建 ${report.created.length} 个，跳过 ${report.skipped_existing.length} 个。`;
      await loadLiveOpsAccounts({ silent: true });
    } catch (err) {
      state.ops.accountsError = formatApiErr(err);
    } finally {
      state.ops.batchBusy = false;
      render();
    }
    return;
  }

  if (e.target.id === "form-school-batch-import") {
    e.preventDefault();
    if (state.schoolBatch.busy) return;
    const schoolId = (state.rosterForm.schoolId || "").trim();
    state.schoolBatch.error = null;
    if (!schoolId) {
      state.schoolBatch.error = { message: "请先在下方填写学校 ID（如 north）。", requestId: null };
      render();
      return;
    }
    const items = parseBatchAccountText(state.schoolBatch.text, "student");
    if (items.length === 0) {
      state.schoolBatch.error = { message: "请至少输入一个学生学号。", requestId: null };
      render();
      return;
    }
    state.schoolBatch.busy = true;
    render();
    try {
      const report = await API.batchImportSchoolStudents(schoolId, items);
      state.schoolBatch.report = report;
      showToast(`已创建 ${report.created.length} 个学生账号`, "ok");
    } catch (err) {
      state.schoolBatch.error = formatApiErr(err);
    } finally {
      state.schoolBatch.busy = false;
      render();
    }
    return;
  }

  if (e.target.dataset.opsAddSchoolForm) {
    e.preventDefault();
    const aid = e.target.dataset.opsAddSchoolForm;
    const sid = e.target.querySelector('input[name="school_id"]')?.value?.trim() || "";
    if (!sid) return;
    state.ops.accountsError = null;
    state.ops.accountsNotice = "";
    try {
      await API.updateOpsAccount(aid, { add_school_admin: sid });
      state.ops.schoolAdminTargetId = "";
      state.ops.accountsNotice = `已授予 ${aid} 学校 ${sid} 的校级管理员权限。`;
      await loadLiveOpsAccounts({ silent: true });
    } catch (err) {
      state.ops.accountsError = formatApiErr(err);
    }
    render();
    return;
  }

  if (e.target.id === "form-ops-accounts-search") {
    e.preventDefault();
    loadLiveOpsAccounts();
    return;
  }

  if (e.target.dataset.opsResetForm) {
    e.preventDefault();
    const aid = e.target.dataset.opsResetForm;
    const newPw = e.target.querySelector('input[name="new_password"]')?.value || "";
    state.ops.accountsError = null;
    state.ops.accountsNotice = "";
    if (newPw.length < 8) {
      state.ops.accountsError = { message: "新密码长度至少为 8 位。", requestId: null };
      render();
      return;
    }
    try {
      await API.updateOpsAccount(aid, { reset_password: newPw });
      state.ops.resetTargetId = "";
      state.ops.accountsNotice = `已重置账号 ${aid} 的密码，原有会话已失效。`;
      await loadLiveOpsAccounts({ silent: true });
    } catch (err) {
      state.ops.accountsError = formatApiErr(err);
    }
    render();
    return;
  }

  if (e.target.id === "form-ops-correction") {
    e.preventDefault();
    const ops = state.ops;
    ops.corrError = null;
    ops.corrRes = null;
    if (!ops.corrProblemId.trim()) {
      ops.corrError = { message: "请填写题号。", requestId: null };
      render();
      return;
    }
    if (ops.corrExpectedRev.trim() && ops.corrExpectedRev.trim() === ops.corrTargetRev.trim()) {
      ops.corrError = { message: "目标判题版本必须与当前判题版本不同。", requestId: null };
      render();
      return;
    }
    let context = { kind: "practice" };
    if (ops.corrKind === "assignment") {
      context = { kind: "assignment", class_id: ops.corrClassId.trim(), assignment_id: ops.corrAssignId.trim() };
    } else if (ops.corrKind === "contest") {
      context = { kind: "contest", contest_id: ops.corrContestId.trim() };
    }
    ops.corrBusy = true;
    render();
    try {
      ops.corrRes = await API.correctOpsJudgeRevision(
        {
          context,
          problem_id: ops.corrProblemId.trim(),
          original_revision: ops.corrOrigRev.trim(),
          expected_judge_revision: ops.corrExpectedRev.trim(),
          judge_revision: ops.corrTargetRev.trim(),
          reason: ops.corrReason.trim() || undefined,
          request_id: ops.corrReqId.trim() || undefined,
        },
        ops.corrSchoolId.trim() || undefined
      );
      loadLiveOpsHealth({ silent: false });
    } catch (err) {
      ops.corrError = formatApiErr(err);
    } finally {
      ops.corrBusy = false;
      render();
    }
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
      e.stopPropagation();
      e.stopImmediatePropagation();
      executeCommandItem(state.cmdActiveIndex);
      return;
    }
    return;
  }

  // Enter sends DM (Shift+Enter inserts newline)
  if (
    e.key === "Enter" &&
    !e.shiftKey &&
    !e.ctrlKey &&
    !e.metaKey &&
    !e.altKey &&
    !e.isComposing &&
    e.target instanceof HTMLElement &&
    e.target.id === "dm-body-input"
  ) {
    e.preventDefault();
    submitFormSafe(document.getElementById("form-send-dm"));
    return;
  }

  // WAI-ARIA arrow-key navigation across [role="tablist"] tabs
  if (
    (e.key === "ArrowLeft" || e.key === "ArrowRight" || e.key === "Home" || e.key === "End") &&
    !e.ctrlKey && !e.metaKey && !e.altKey &&
    e.target instanceof HTMLElement &&
    e.target.getAttribute("role") === "tab"
  ) {
    const tablist = e.target.closest('[role="tablist"]');
    if (tablist) {
      const tabs = Array.from(tablist.querySelectorAll('[role="tab"]:not(:disabled)'));
      const curIdx = tabs.indexOf(e.target);
      if (tabs.length > 1 && curIdx !== -1) {
        e.preventDefault();
        let nextIdx = curIdx;
        if (e.key === "ArrowRight") nextIdx = (curIdx + 1) % tabs.length;
        else if (e.key === "ArrowLeft") nextIdx = (curIdx - 1 + tabs.length) % tabs.length;
        else if (e.key === "Home") nextIdx = 0;
        else if (e.key === "End") nextIdx = tabs.length - 1;
        const targetTab = tabs[nextIdx];
        if (targetTab) {
          const tabAttr = Array.from(targetTab.attributes).find((a) => /^data-[a-z0-9-]+-tab$/.test(a.name));
          targetTab.focus({ preventScroll: true });
          targetTab.click();
          if (tabAttr) {
            const selector = `[role="tab"][${tabAttr.name}="${String(tabAttr.value).replace(/["\\]/g, "\\$&")}"]`;
            const refreshed = document.querySelector(selector);
            if (refreshed && document.activeElement !== refreshed) {
              try { refreshed.focus({ preventScroll: true }); } catch { refreshed.focus(); }
            }
          }
        }
        return;
      }
    }
  }

  // Universal quick search focus via '/', '?' shortcuts cheatsheet, 'Alt+[/]' IDE prev/next, and 'g <key>' chord nav
  const inTextInput =
    e.target instanceof HTMLElement &&
    (e.target.matches("input, textarea, select") || e.target.isContentEditable);

  if (e.altKey && !e.ctrlKey && !e.metaKey && state.view === "ide" && state.ideContext === "public") {
    if (e.key === "[" || e.code === "BracketLeft") {
      e.preventDefault();
      navigateAdjacentProblem(-1);
      return;
    }
    if (e.key === "]" || e.code === "BracketRight") {
      e.preventDefault();
      navigateAdjacentProblem(1);
      return;
    }
  }

  if (!inTextInput && !e.ctrlKey && !e.metaKey && !e.altKey) {
    if (e.key === "?") {
      e.preventDefault();
      const sdlg = document.getElementById("shortcuts-dialog");
      if (sdlg && sdlg.open) closeShortcutsDialog();
      else openShortcutsDialog();
      return;
    }
    if (e.key === "/") {
      const searchEl =
        state.view === "home"
          ? document.getElementById("home-quick-jump")
          : state.view === "problems"
          ? document.getElementById("problem-search")
          : state.view === "leaderboard"
          ? document.getElementById("lb-search")
          : state.view === "classroom"
          ? (document.getElementById("hw-learner-search") || document.getElementById("hw-list-search"))
          : state.view === "create-assignment"
          ? document.getElementById("ca-prob-search")
          : state.view === "community"
          ? (document.getElementById("social-follow-input") || document.getElementById("dm-new-peer"))
          : null;
      if (searchEl) {
        e.preventDefault();
        searchEl.focus();
        searchEl.select?.();
        return;
      }
    }
    const lowerKey = e.key.toLowerCase();
    const nowMs = Date.now();
    if (lowerKey === "g" && !e.shiftKey) {
      window.__cnChordG = nowMs;
      return;
    }
    if (window.__cnChordG && nowMs - window.__cnChordG < 850) {
      window.__cnChordG = 0;
      const chordMap = {
        h: "home",
        p: "problems",
        i: "ide",
        c: "contests",
        l: "leaderboard",
        m: "community",
        w: "classroom",
        u: "profile",
      };
      const targetView = chordMap[lowerKey];
      if (targetView) {
        e.preventDefault();
        if (targetView !== "ide") state.ideFocusMode = false;
        state.view = targetView;
        state.mobileMenuOpen = false;
        syncSidebarForView();
        render();
        loadLiveDataForCurrentView();
        return;
      }
    }
  }

  if (e.key === "Escape") {
    const sdlg = document.getElementById("shortcuts-dialog");
    if (sdlg && sdlg.open) {
      closeShortcutsDialog();
      return;
    }
    const activeId = document.activeElement?.id || "";
    if (activeId === "problem-search" && state.search) {
      state.search = "";
      render();
      loadLiveProblems({ append: false });
      return;
    }
    if (activeId === "lb-search" && state.lbSearch) {
      state.lbSearch = "";
      render();
      return;
    }
    if (activeId === "hw-list-search" && state.hwListSearch) {
      state.hwListSearch = "";
      render();
      return;
    }
    if (activeId === "hw-learner-search" && state.hwLearnerSearch) {
      state.hwLearnerSearch = "";
      render();
      return;
    }
    if (activeId === "ca-prob-search" && state.caProbSearch) {
      state.caProbSearch = "";
      render();
      return;
    }
    if (activeId === "home-quick-jump" && state.homeQuickJump) {
      state.homeQuickJump = "";
      render();
      return;
    }
    if (state.personaPopoverOpen) {
      state.personaPopoverOpen = false;
      syncShellChrome();
    } else if (state.inspectedCell) {
      state.inspectedCell = null;
      render();
    } else if (state.reportDiscId) {
      state.reportDiscId = 0;
      state.live.reportDiscError = null;
      render();
    } else if (state.ideTemplateSaveOpen) {
      state.ideTemplateSaveOpen = false;
      refreshIdeEditorBarOnly();
    } else if (state.mobileMenuOpen) {
      state.mobileMenuOpen = false;
      syncShellChrome();
    } else if (state.view === "ide" && state.ideFocusMode) {
      state.ideFocusMode = false;
      render();
    }
  }
});

// ─── IDE Split Resizer (Horizontal Left/Right & Vertical Top/Bottom) ─────
let activeSplitDrag = null;

function stopSplitDrag() {
  if (!activeSplitDrag) return;
  const { handle, axis } = activeSplitDrag;
  handle.classList.remove("is-dragging");
  document.body.classList.remove(axis === "x" ? "is-resizing-x" : "is-resizing-y");
  activeSplitDrag = null;
  saveIdeSplitPreference();
}

document.addEventListener("pointerdown", (e) => {
  if (e.button !== undefined && e.button !== 0) return;
  const handle = e.target.closest("#ide-resizer-x, #ide-resizer-y");
  if (!handle) return;
  const axis = handle.id === "ide-resizer-x" ? "x" : "y";
  const container = document.getElementById(axis === "x" ? "ide-split" : "ide-right-pane");
  if (!container) return;
  e.preventDefault();
  const rect = container.getBoundingClientRect();
  activeSplitDrag = {
    axis,
    handle,
    pointerId: e.pointerId,
    rect,
    startClientX: e.clientX,
    startClientY: e.clientY,
  };
  handle.classList.add("is-dragging");
  document.body.classList.add(axis === "x" ? "is-resizing-x" : "is-resizing-y");
  try {
    if (typeof handle.setPointerCapture === "function") {
      handle.setPointerCapture(e.pointerId);
    }
  } catch {}
});

window.addEventListener("pointermove", (e) => {
  if (!activeSplitDrag) return;
  const { axis, rect } = activeSplitDrag;
  if (axis === "x") {
    const totalW = rect.width;
    if (totalW <= 0) return;
    const rawLeft = e.clientX - rect.left - 5;
    const minPct = Math.max(IDE_LEFT_MIN, (260 / totalW) * 100);
    const maxPct = Math.min(IDE_LEFT_MAX, ((totalW - 310) / totalW) * 100);
    const nextPct = clampNumber((rawLeft / totalW) * 100, minPct, Math.max(minPct, maxPct));
    state.ideLeftPct = Math.round(nextPct * 10) / 10;
    applyIdeSplitLayout();
  } else {
    const totalH = rect.height;
    if (totalH <= 0) return;
    const rawDrawerH = rect.bottom - e.clientY - 5;
    const maxH = Math.max(IDE_DRAWER_MIN, Math.floor(totalH - IDE_EDITOR_MIN - 10));
    if (state.drawerCollapsed && rawDrawerH >= IDE_DRAWER_MIN) {
      state.drawerCollapsed = false;
      const drawerBtn = document.querySelector('#ide-judge-drawer [data-action="toggle-drawer"]');
      if (drawerBtn) {
        drawerBtn.setAttribute("aria-expanded", "true");
        const span = drawerBtn.querySelector("span");
        if (span) span.textContent = "收起";
      }
    }
    if (!state.drawerCollapsed) {
      state.ideDrawerHeight = Math.round(clampNumber(rawDrawerH, IDE_DRAWER_MIN, maxH));
      applyIdeSplitLayout();
    }
  }
});

window.addEventListener("pointerup", stopSplitDrag);
window.addEventListener("pointercancel", stopSplitDrag);
window.addEventListener("blur", stopSplitDrag);

document.addEventListener("dblclick", (e) => {
  const handle = e.target.closest("#ide-resizer-x, #ide-resizer-y");
  if (!handle) return;
  e.preventDefault();
  if (handle.id === "ide-resizer-x") {
    state.ideLeftPct = IDE_LEFT_DEFAULT;
  } else {
    state.drawerCollapsed = false;
    state.ideDrawerHeight = IDE_DRAWER_DEFAULT;
    updateIdeInPlace();
    saveIdeSplitPreference();
    showToast("已重置分栏比例", "info");
    return;
  }
  applyIdeSplitLayout();
  saveIdeSplitPreference();
  showToast("已重置分栏比例", "info");
});

document.addEventListener("keydown", (e) => {
  const handle = e.target.closest("#ide-resizer-x, #ide-resizer-y");
  if (!handle) return;
  if (handle.id === "ide-resizer-x") {
    if (e.key === "ArrowLeft") {
      e.preventDefault();
      state.ideLeftPct = clampNumber(state.ideLeftPct - 2, IDE_LEFT_MIN, IDE_LEFT_MAX);
    } else if (e.key === "ArrowRight") {
      e.preventDefault();
      state.ideLeftPct = clampNumber(state.ideLeftPct + 2, IDE_LEFT_MIN, IDE_LEFT_MAX);
    } else if (e.key === "Home") {
      e.preventDefault();
      state.ideLeftPct = IDE_LEFT_DEFAULT;
    } else {
      return;
    }
    applyIdeSplitLayout();
    saveIdeSplitPreference();
  } else {
    const maxH = getMaxIdeDrawerHeight();
    if (e.key === "ArrowUp") {
      e.preventDefault();
      state.drawerCollapsed = false;
      state.ideDrawerHeight = clampNumber(state.ideDrawerHeight + 24, IDE_DRAWER_MIN, maxH);
      updateIdeInPlace();
      saveIdeSplitPreference();
      return;
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      state.ideDrawerHeight = clampNumber(state.ideDrawerHeight - 24, IDE_DRAWER_MIN, maxH);
    } else if (e.key === "Home") {
      e.preventDefault();
      state.drawerCollapsed = false;
      state.ideDrawerHeight = IDE_DRAWER_DEFAULT;
      updateIdeInPlace();
      saveIdeSplitPreference();
      return;
    } else {
      return;
    }
    applyIdeSplitLayout();
    saveIdeSplitPreference();
  }
});

window.addEventListener("resize", () => {
  if (state.view === "ide") applyIdeSplitLayout();
});

window.addEventListener("hashchange", () => {
  readUrlState();
  syncSidebarForView();
  render();
  loadLiveDataForCurrentView();
});

document.addEventListener("dragover", (e) => {
  const dz = e.target.closest("#import-dropzone, #case-dropzone");
  if (!dz) return;
  e.preventDefault();
  dz.classList.add("is-dragover");
});

document.addEventListener("dragleave", (e) => {
  const dz = e.target.closest("#import-dropzone, #case-dropzone");
  if (!dz) return;
  if (!dz.contains(e.relatedTarget)) dz.classList.remove("is-dragover");
});

document.addEventListener("drop", (e) => {
  const dz = e.target.closest("#import-dropzone, #case-dropzone");
  if (!dz) return;
  e.preventDefault();
  dz.classList.remove("is-dragover");
  const files = e.dataTransfer?.files ? Array.from(e.dataTransfer.files) : [];
  if (dz.id === "import-dropzone") handleImportDropOrPick(files);
  else if (dz.id === "case-dropzone") handleCaseFilesDropOrPick(files);
});

// ─── Roster Prefill & Contest Countdown Timer ───────────────────────────
function prefillRosterRowsFromSnapshot(rf) {
  const classes = rf?.snapshot?.classes;
  if (!Array.isArray(classes) || classes.length === 0) return;
  const isRegroup = rf.mode === "regroup";
  rf.rows = classes.map((c, idx) => {
    let label = String(c.label || "").trim();
    if (isRegroup && /^\d+$/.test(label)) {
      const prefix = idx % 2 === 0 ? "A" : "B";
      const num = Math.floor(idx / 2) + 1;
      label = `${prefix}${num}`;
    }
    return {
      label,
      students: Array.isArray(c.students) ? c.students.join(", ") : "",
      teachers: Array.isArray(c.teachers) ? c.teachers.join(", ") : "",
    };
  });
}

function formatCountdownDuration(totalSec) {
  const sec = Math.max(0, Math.floor(totalSec));
  const d = Math.floor(sec / 86400);
  const h = Math.floor((sec % 86400) / 3600);
  const m = Math.floor((sec % 3600) / 60);
  const s = sec % 60;
  const pad = (n) => String(n).padStart(2, "0");
  return d > 0 ? `${d}天 ${pad(h)}:${pad(m)}:${pad(s)}` : `${pad(h)}:${pad(m)}:${pad(s)}`;
}

function tickContestCountdowns() {
  const els = document.querySelectorAll(".contest-countdown");
  if (!els.length) return;
  const now = Math.floor(Date.now() / 1000);
  els.forEach((el) => {
    const starts = Number(el.dataset.countdownStarts || 0);
    const ends = Number(el.dataset.countdownEnds || 0);
    const freeze = Number(el.dataset.countdownFreeze || 0);
    let text = "已结束";
    if (starts && now < starts) {
      text = `距开赛 ${formatCountdownDuration(starts - now)}`;
    } else if (ends && now < ends) {
      const rem = formatCountdownDuration(ends - now);
      text = freeze && now >= freeze ? `封榜中 · 剩余 ${rem}` : `剩余 ${rem}`;
    }
    const localized = tr(text);
    if (el.textContent !== localized) el.textContent = localized;
  });
}

let contestCountdownTimerId = null;

// ─── Boot (Real Backend Only — Zero Mock Fallback) ───────────────────────
async function boot() {
  syncStaticShellLocale();
  if (!contestCountdownTimerId) {
    contestCountdownTimerId = window.setInterval(tickContestCountdowns, 1000);
  }
  loadSidebarPreference();
  loadIdeSplitPreference();
  readUrlState();
  syncSidebarForView();

  try {
    const probe = await API.probeBackend();
    if (probe.online) {
      applyBootstrap(probe.bootstrap);
      connectUserEventStream();
      await hydrateLiveInitialData();
      if (state.live.problems.length > 0 && !state.problemId) {
        state.problemId = state.live.problems[0].id;
      }
      render();
      if (!["home", "problems", "leaderboard", "contests"].includes(state.view)) {
        await loadLiveDataForCurrentView();
      }
      return;
    }
    state.live.backendOnline = false;
    state.live.globalError = {
      message: "未能连接到 CodeNexus 后端服务（/v2/browser/bootstrap 不可达），请通过 codenexus-web 启动。",
      requestId: null,
    };
  } catch (err) {
    state.live.backendOnline = false;
    state.live.globalError = formatApiErr(err);
  }

  render();
}

boot();
