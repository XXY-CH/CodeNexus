// CodeNexus V2 Domain Taxonomy & Pure UI Helpers (Zero Mock Data)
import * as API from "./api.js";
import { contestTierLabel, formatContestCount, tr } from "./i18n.js";

export const DIFFICULTIES = {
  unrated: { key: "unrated", label: "待评定", cls: "diff--unrated", points: 0 },
  introductory: { key: "introductory", label: "入门", cls: "diff--introductory", points: 1 },
  basic: { key: "basic", label: "基础", cls: "diff--basic", points: 2 },
  intermediate: { key: "intermediate", label: "进阶", cls: "diff--intermediate", points: 5 },
  advanced: { key: "advanced", label: "提高", cls: "diff--advanced", points: 10 },
  challenge: { key: "challenge", label: "挑战", cls: "diff--challenge", points: 20 },
  elite: { key: "elite", label: "竞赛精英", cls: "diff--elite", points: 35 },
  extreme: { key: "extreme", label: "极难", cls: "diff--extreme", points: 50 },
};

export const DIFF_ORDER = [
  "introductory",
  "basic",
  "intermediate",
  "advanced",
  "challenge",
  "elite",
  "extreme",
  "unrated",
];

export const USER_LEVELS = [
  { tier: 5, name: "资深", cls: "lvl--5", min: 2000, range: "2000+" },
  { tier: 4, name: "高手", cls: "lvl--4", min: 800, range: "800+" },
  { tier: 3, name: "能手", cls: "lvl--3", min: 300, range: "300+" },
  { tier: 2, name: "熟练", cls: "lvl--2", min: 100, range: "100+" },
  { tier: 1, name: "勤练", cls: "lvl--1", min: 20, range: "20+" },
  { tier: 0, name: "起步", cls: "lvl--0", min: 0, range: "0+" },
];

export function resolveUserLevel(practiceScore) {
  const n = Number(practiceScore) || 0;
  if (n < 20) return { tier: 0, name: "起步", cls: "lvl--0", next: 20, remaining: 20 - n };
  if (n < 100) return { tier: 1, name: "勤练", cls: "lvl--1", next: 100, remaining: 100 - n };
  if (n < 300) return { tier: 2, name: "熟练", cls: "lvl--2", next: 300, remaining: 300 - n };
  if (n < 800) return { tier: 3, name: "能手", cls: "lvl--3", next: 800, remaining: 800 - n };
  if (n < 2000) return { tier: 4, name: "高手", cls: "lvl--4", next: 2000, remaining: 2000 - n };
  return { tier: 5, name: "资深", cls: "lvl--5", next: null, remaining: 0 };
}

export const CONTEST_TIERS = [
  { tier: 6, id: "grandmaster", zh: "特级大师", cls: "ctier--6", min: 2400, range: "2400+" },
  { tier: 5, id: "master", zh: "大师", cls: "ctier--5", min: 2100, range: "2100+" },
  { tier: 4, id: "candidate_master", zh: "候选大师", cls: "ctier--4", min: 1900, range: "1900+" },
  { tier: 3, id: "expert", zh: "专家", cls: "ctier--3", min: 1600, range: "1600+" },
  { tier: 2, id: "specialist", zh: "专精", cls: "ctier--2", min: 1400, range: "1400+" },
  { tier: 1, id: "pupil", zh: "见习", cls: "ctier--1", min: 1200, range: "1200+" },
  { tier: 0, id: "newbie", zh: "新手", cls: "ctier--0", min: 0, range: "<1200" },
].map((tier) => ({
  ...tier,
  get name() {
    return contestTierLabel(this.id, this.zh);
  },
}));

export function resolveContestTier(rating, tierId, legacyName) {
  const byId = CONTEST_TIERS.find((tier) => tier.id === tierId);
  if (byId) return byId;
  if (legacyName) {
    const legacy = CONTEST_TIERS.find((tier) => tier.zh === legacyName);
    if (legacy) return legacy;
  }
  const r = Number(rating);
  if (!Number.isFinite(r)) return CONTEST_TIERS[CONTEST_TIERS.length - 1];
  for (const t of CONTEST_TIERS) {
    if (r >= t.min) return t;
  }
  return CONTEST_TIERS[CONTEST_TIERS.length - 1];
}

export function formatRatingDelta(delta) {
  if (delta === null || delta === undefined) return `<span class="cell-code rating-delta--zero">—</span>`;
  const n = Number(delta);
  if (!Number.isFinite(n) || n === 0) return `<span class="cell-code rating-delta--zero">0</span>`;
  if (n > 0) return `<span class="cell-code rating-delta--pos">+${n}</span>`;
  return `<span class="cell-code rating-delta--neg">${n}</span>`;
}

export const VERDICTS = {
  AC: { code: "AC", label: "已通过", cls: "verdict--ac" },
  WA: { code: "WA", label: "答案错误", cls: "verdict--wa" },
  TLE: { code: "TLE", label: "运行超时", cls: "verdict--tle" },
  CE: { code: "CE", label: "编译错误", cls: "verdict--ce" },
  PARTIAL: { code: "PARTIAL", label: "部分通过", cls: "verdict--partial" },
  SUBMITTED: { code: "SUBMITTED", label: "已提交 (OI)", cls: "verdict--upsolve" },
  QUEUED: { code: "QUEUED", label: "排队中", cls: "verdict--queued" },
  RUNNING: { code: "RUNNING", label: "评测中", cls: "verdict--running" },
  SYS: { code: "SYS", label: "系统异常", cls: "verdict--sys" },
  SKIPPED: { code: "SKIPPED", label: "跳过", cls: "verdict--none" },
  NONE: { code: "NONE", label: "未尝试", cls: "verdict--none" },
};

export const ICONS = {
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
  wrench: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M10.8 2.4a3.2 3.2 0 0 0-3.7 4.4L3 10.9a1.4 1.4 0 1 0 2 2l4.1-4.1a3.2 3.2 0 0 0 4.4-3.7l-1.9 1.9-1.7-.4-.4-1.7 1.3-2.5Z"/></svg>`,
  sidebarCollapse: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><rect x="2" y="2.5" width="12" height="11" rx="1.5"/><path d="M6 2.5v11"/><path d="M11 6 9 8l2 2"/></svg>`,
  sidebarExpand: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><rect x="2" y="2.5" width="12" height="11" rx="1.5"/><path d="M6 2.5v11"/><path d="M9.5 6 11.5 8l-2 2"/></svg>`,
  activity: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M1.5 8h3l2-4.5 3 9 2-4.5h3"/></svg>`,
  chat: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M2.5 3.8A1.3 1.3 0 0 1 3.8 2.5h8.4a1.3 1.3 0 0 1 1.3 1.3v6.4a1.3 1.3 0 0 1-1.3 1.3H6.4L3 13.8v-2.3H3.8a1.3 1.3 0 0 1-1.3-1.3V3.8Z"/></svg>`,
  bell: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M4.2 6.5a3.8 3.8 0 0 1 7.6 0c0 2.7.9 3.8 1.4 4.3H2.8c.5-.5 1.4-1.6 1.4-4.3Z"/><path d="M6.5 12.6a1.6 1.6 0 0 0 3 0"/></svg>`,
  users: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><circle cx="6" cy="5.5" r="2.3"/><path d="M1.8 13c.5-2.1 2-3.3 4.2-3.3s3.7 1.2 4.2 3.3"/><circle cx="11.4" cy="6.2" r="1.7"/><path d="M11.6 9.8c1.4.2 2.4 1.1 2.7 2.7"/></svg>`,
  send: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M14 2.5 7.2 9.3M14 2.5l-4.2 11-2.6-4.2L2.5 6.7 14 2.5Z"/></svg>`,
  shield: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M8 1.8 2.8 4v3.8c0 3.2 2.1 5.6 5.2 6.4 3.1-.8 5.2-3.2 5.2-6.4V4L8 1.8Z"/></svg>`,
  book: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M3 2.8h4.2A1.8 1.8 0 0 1 9 4.6v8.6a1.4 1.4 0 0 0-1.4-1.4H3V2.8Z"/><path d="M13 2.8H8.8A1.8 1.8 0 0 0 7 4.6v8.6a1.4 1.4 0 0 1 1.4-1.4H13V2.8Z"/></svg>`,
  arrowRight: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M3.5 8h9M9 4.2 12.8 8 9 11.8"/></svg>`,
  check: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><path d="m3.2 8.4 3.1 3.1 6.5-6.8"/></svg>`,
  megaphone: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M3 6.5h2.5l5.8-3v9l-5.8-3H3a1 1 0 0 1-1-1v-1a1 1 0 0 1 1-1Z"/><path d="M5.5 9.5 6.4 13"/></svg>`,
  compass: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><circle cx="8" cy="8" r="5.8"/><path d="m10.4 5.6-1.4 3.4-3.4 1.4 1.4-3.4 3.4-1.4Z"/></svg>`,
};

export function avatarToneIndex(seed) {
  const s = String(seed || "u");
  let h = 2166136261;
  for (let i = 0; i < s.length; i += 1) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return Math.abs(h) % 8;
}

export function getAvatarInitials(id, displayName = "") {
  const label = String(displayName || id || "?").trim();
  if (!label) return "?";
  const first = label.charAt(0);
  if (/[\u4e00-\u9fff]/.test(first)) return first;
  const parts = label.split(/[\s._-]+/).filter(Boolean);
  if (parts.length >= 2) return (parts[0][0] + parts[1][0]).toUpperCase();
  return label.slice(0, 2).toUpperCase();
}

export function renderUserAvatar(id, displayName = "", size = "md") {
  const tone = avatarToneIndex(id || displayName);
  const initials = getAvatarInitials(id, displayName);
  return `<span class="social-avatar social-avatar--${escapeHtml(size)} social-avatar--t${tone}" aria-hidden="true">${escapeHtml(initials)}</span>`;
}

export function formatRelativeTime(unixSec) {
  const ts = Number(unixSec);
  if (!Number.isFinite(ts) || ts <= 0) return "—";
  const nowSec = Math.floor(Date.now() / 1000);
  const diff = Math.max(0, nowSec - ts);
  if (diff < 60) return "刚刚";
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`;
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`;
  if (diff < 86400 * 7) return `${Math.floor(diff / 86400)} 天前`;
  return API.formatUnixTime(ts, { includeYear: false }).slice(0, 11);
}

export function formatDeadlineStatus(unixSec, nowSec = Math.floor(Date.now() / 1000)) {
  const ts = Number(unixSec);
  if (!Number.isFinite(ts) || ts <= 0) {
    return { state: "open", label: "进行中", countdown: "—" };
  }
  const diff = ts - nowSec;
  if (diff <= 0) {
    return { state: "ended", label: "已截止", countdown: "已截止" };
  }
  if (diff < 3600) {
    return { state: "soon", label: "即将截止", countdown: `剩 ${Math.max(1, Math.ceil(diff / 60))} 分钟` };
  }
  if (diff < 86400) {
    return { state: "soon", label: "即将截止", countdown: `剩 ${Math.floor(diff / 3600)} 小时` };
  }
  return { state: "open", label: "进行中", countdown: `剩 ${Math.floor(diff / 86400)} 天` };
}

export function formatLocalDateTimeOffset(daysFromNow, hour = 23, minute = 59) {
  const d = new Date(Date.now() + Number(daysFromNow || 0) * 86400000);
  d.setHours(hour, minute, 0, 0);
  const pad = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function renderBrandLogo(extraClass = "") {
  const cls = extraClass ? `brand__logo ${extraClass}` : "brand__logo";
  return `<svg class="${cls}" viewBox="0 0 120 80" fill="none" aria-hidden="true"><path fill="currentColor" d="M30 20V30.2L20.2 40L30 49.8V60L11.8 41.8A2.55 2.55 0 0 1 11.8 38.2Z"/><path fill="currentColor" d="M90 20V30.2L99.8 40L90 49.8V60L108.2 41.8A2.55 2.55 0 0 0 108.2 38.2Z"/><path fill="currentColor" d="M47 20H57.8L75.6 46.8V26.5H83V60H74.4L53.4 27.4H47A2.6 2.6 0 0 0 44.4 30V50A2.6 2.6 0 0 0 47 52.6H54.5L49.8 60H47A10 10 0 0 1 37 50V30A10 10 0 0 1 47 20Z"/><path stroke="currentColor" stroke-width="3.6" stroke-linecap="butt" d="M43 64.5L58.6 43.7M69.4 29.3L79 16.5"/><circle cx="43" cy="64.5" r="5.6" fill="currentColor"/><circle cx="79" cy="16.5" r="5.6" fill="currentColor"/></svg>`;
}

export function escapeHtml(str) {
  return String(str)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

export function safeHref(url, fallback = "#") {
  return escapeHtml(API.sanitizeUrl(url, fallback));
}

export function formatJudgeTime(run, fallback = "—") {
  if (Number.isFinite(run?.judged_cpu_time_us)) return `${Math.round(run.judged_cpu_time_us / 1000)} ms (CPU)`;
  const wall = run?.learner_wall_ms ?? run?.time_ms;
  if (Number.isFinite(wall)) return `${wall} ms`;
  if (Number.isFinite(run?.elapsed_ms)) return `${run.elapsed_ms} ms (Worker)`;
  if (Number.isFinite(run?.cpu_time_us)) return `${Math.round(run.cpu_time_us / 1000)} ms (CPU)`;
  return fallback;
}

export function formatLangLabel(lang) {
  if (lang === "python3" || lang === "python") return "Python 3";
  if (lang === "cpp") return "C++17";
  if (lang === "c11") return "C11";
  if (lang === "cpp20") return "C++20";
  if (lang === "java") return "Java 21";
  if (lang === "rust") return "Rust";
  if (lang === "go") return "Go";
  if (lang === "nodejs") return "Node.js";
  if (lang === "pypy3") return "PyPy 3";
  return String(lang || "Python 3");
}

export function formatBytesSize(bytes) {
  const n = Number(bytes) || 0;
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KiB`;
  return `${(n / (1024 * 1024)).toFixed(2)} MiB`;
}

export function shortId(id, head = 12, tail = 6) {
  const s = String(id || "");
  if (s.length <= head + tail + 3) return s;
  return `${s.slice(0, head)}…${s.slice(-tail)}`;
}

export function formatTimeRange(startStr, endStr, { includeYear = false } = {}) {
  const a = String(startStr || "");
  const b = String(endStr || "");
  if (!a || a === "—") return "—";
  if (!b || b === "—") return includeYear ? a : a.slice(5, 16);
  const sameDay = a.slice(0, 10) === b.slice(0, 10);
  if (includeYear) {
    return sameDay ? `${a} ~ ${b.slice(11)}` : `${a} ~ ${b}`;
  }
  return sameDay ? `${a.slice(5, 16)} ~ ${b.slice(11, 16)}` : `${a.slice(5, 16)} ~ ${b.slice(5, 16)}`;
}

export function renderApiBanner(errOrMsg, kind = "error", extraHtml = "") {
  if (!errOrMsg) return "";
  const msg = typeof errOrMsg === "string" ? errOrMsg : errOrMsg.message;
  const reqId = typeof errOrMsg === "string" ? null : errOrMsg.requestId;
  const cls = kind === "ok" ? "api-banner api-banner--ok" : "api-banner api-banner--error";
  return `
    <div class="${cls}" role="${kind === "error" ? "alert" : "status"}">
      <span>${escapeHtml(msg)}</span>
      <span class="api-banner__actions">
        ${reqId ? `<span class="api-banner__code">${escapeHtml(reqId)}</span>` : ""}
        ${extraHtml}
      </span>
    </div>
  `;
}

export function renderDifficultyBadge(diffKey) {
  const d = DIFFICULTIES[diffKey] || DIFFICULTIES.unrated;
  return `<span class="rule-badge ${d.cls}">${escapeHtml(d.label)}</span>`;
}

export function renderVerdictBadge(verdictCode) {
  const v = VERDICTS[verdictCode] || VERDICTS.NONE;
  return `<span class="rule-badge ${v.cls}">${escapeHtml(v.label)}</span>`;
}

export function renderContestStatusBadge(status, label) {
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

export function renderUserLevel(name, practiceScore) {
  const lvl = resolveUserLevel(practiceScore);
  return `<span class="user-level ${lvl.cls}"><span class="user-level__name">${escapeHtml(name)}</span><span class="user-level__tier">${escapeHtml(lvl.name)}</span></span>`;
}

export function formatContestStanding(profile) {
  const { contest_rating, contest_tier_id, contest_tier, contests_rated } = profile;
  const label = contest_rating != null || contest_tier_id || contest_tier
    ? resolveContestTier(contest_rating, contest_tier_id, contest_tier).name
    : tr("未定级");
  return label + " · " + formatContestCount(contests_rated ?? 0);
}

export function renderContestTier(name, rating, tierId) {
  const tier = resolveContestTier(rating, tierId);
  return `<span class="user-level ${tier.cls}"><span class="user-level__name">${escapeHtml(name)}</span><span class="user-level__tier">${escapeHtml(tier.name)}</span></span>`;
}

export function renderStatePanel({ title, description, actionsHtml = "", error = false }) {
  return `
    <section class="state-panel ${error ? "state-panel--error" : ""}" role="${error ? "alert" : "status"}">
      <div class="state-panel__inner">
        <h2>${escapeHtml(title)}</h2>
        ${description ? `<p>${escapeHtml(description)}</p>` : ""}
        ${actionsHtml ? `<div class="form-actions" style="padding-top: 4px;">${actionsHtml}</div>` : ""}
      </div>
    </section>
  `;
}

export function computeContestProgress(contest) {
  if (!contest) return 0;
  if (contest.status === "ended") return 100;
  if (contest.status === "upcoming") return 0;
  const start = Number(contest.startsAt) || 0;
  const end = Number(contest.endsAt) || 0;
  if (end <= start) return 0;
  const now = Math.floor(Date.now() / 1000);
  const pct = Math.round(((now - start) / (end - start)) * 100);
  return Math.max(0, Math.min(100, pct));
}
