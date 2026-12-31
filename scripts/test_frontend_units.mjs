#!/usr/bin/env node
/**
 * Zero-dependency deterministic unit tests for CodeNexus frontend ES modules.
 * Executed automatically by `scripts/check_static_gates.py` and GitHub Actions CI.
 */

import assert from "node:assert/strict";
import { buildDraftPayload, exportProblemToJson, parseCodeNexusJson } from "../prototype/problem-import.js";
import { renderMarkdownCached, getMarkdownCacheStats, clearMarkdownCache } from "../prototype/markdown.js";
import { setLocale, tr } from "../prototype/i18n.js";
import { computeLineDiff, buildSideBySideRows } from "../prototype/diff.js";
import { computeReplaySnapshot, formatReplayClock } from "../prototype/contest-replay.js";
import {
  toggleLineComment,
  moveSelectedLines,
  duplicateSelectedLines,
  applyAutoPairInput,
  applySmartBackspace,
} from "../prototype/ide-editor.js";
import {
  avatarToneIndex,
  formatContestStanding,
  renderContestTier,
  resolveContestTier,
  getAvatarInitials,
  formatRelativeTime,
  formatJudgeTime,
  formatDeadlineStatus,
  formatLocalDateTimeOffset,
} from "../prototype/data.js";
import {
  api,
  clearApiCache,
  createRequestId,
  mapApiErrorMessage,
  pollSubmission,
  sanitizeUrl,
} from "../prototype/api.js";

assert.equal(formatJudgeTime({ learner_wall_ms: 0, elapsed_ms: 122 }), "0 ms");
assert.equal(formatJudgeTime({ elapsed_ms: 122 }), "122 ms (Worker)");
assert.equal(formatJudgeTime({ judged_cpu_time_us: 9600, cpu_time_us: 14800, learner_wall_ms: 19 }), "10 ms (CPU)");
assert.equal(formatJudgeTime({ cpu_time_us: 14800 }), "15 ms (CPU)");
assert.equal(formatJudgeTime({ state: "skipped" }), "—");

const limits = { time_ms: 500, memory_mib: 128, time_policy: "language_v1" };
const [timedProblem] = parseCodeNexusJson(exportProblemToJson({ title: "Timed", limits }));
assert.deepEqual(buildDraftPayload(timedProblem).limits, limits);
assert.throws(() => buildDraftPayload({ limits: { ...limits, time_policy: "unknown" } }));

// 1. Markdown + LaTeX math, LRU caching, XSS/URL sanitization & recursion DoS guard
clearMarkdownCache();
const math = renderMarkdownCached("Compute $a + b$ and $10^9$ safely.");
assert.ok(math.includes("cn-math") && math.includes("<sup>9</sup>"), `Inline math failed: ${math}`);
assert.equal(renderMarkdownCached("Compute $a + b$ and $10^9$ safely."), math);
assert.ok(getMarkdownCacheStats().hits >= 1, "Expected LRU cache hit");

const currency = renderMarkdownCached("Price is $100 and $200 today.");
assert.ok(!currency.includes("cn-math"), `Currency misparsed as math: ${currency}`);

const evilLinks = renderMarkdownCached("[a](//evil.example/x) [b](javascript:alert(1)) [c](https://example.com)");
assert.ok(!evilLinks.includes("//evil.example"), "Protocol-relative link must be stripped");
assert.ok(!evilLinks.includes("javascript:"), "javascript: link must be stripped");
assert.ok(evilLinks.includes('https://example.com') && evilLinks.includes('rel="noopener noreferrer"'));

const deepNested = "$" + "{".repeat(200) + "x" + "}".repeat(200) + "$";
const deepOut = renderMarkdownCached(deepNested);
assert.ok(deepOut.includes("x"), "Deep math nesting must degrade safely without RangeError");

// 2. i18n dictionary & dynamic translation rules
for (const [rating, id, zh, en] of [
  [0, "newbie", "新手", "Newbie"],
  [1200, "pupil", "见习", "Pupil"],
  [1400, "specialist", "专精", "Specialist"],
  [1600, "expert", "专家", "Expert"],
  [1900, "candidate_master", "候选大师", "Candidate Master"],
  [2100, "master", "大师", "Master"],
  [2400, "grandmaster", "特级大师", "Grandmaster"],
]) {
  const tier = resolveContestTier(rating);
  assert.equal(tier.id, id);
  setLocale("zh-CN");
  assert.equal(tier.name, zh);
  assert.equal(formatContestStanding({ contest_tier_id: id, contests_rated: 2 }), zh + " · 2 场");
  setLocale("en");
  assert.equal(tier.name, en);
  assert.equal(formatContestStanding({ contest_tier: zh, contests_rated: 1 }), en + " · 1 contest");
  assert.ok(renderContestTier("player", 100, id).includes(">" + en + "</span>"));
}
assert.equal(formatContestStanding({}), "Unrated · 0 contests");
assert.equal(resolveContestTier(1500, "unknown").name, "Specialist");
assert.equal(resolveContestTier(1500, "master", "新手").name, "Master");
setLocale("en");
assert.equal(tr("我的排名 #2"), "My Rank #2");
assert.equal(tr("我的名次 #1"), "My Rank #1");
assert.equal(tr("比赛积分榜"), "Contest Rating");
assert.equal(tr("已复制"), "Copied");
assert.equal(tr("正式比赛期间已禁用辅助提示"), "Hints are disabled during official contests.");
assert.equal(tr("当前密码不正确，请重试"), "Current password is incorrect. Please try again.");
assert.equal(tr("Rating 1580 · 3 场"), "Rating 1580 · 3 contests");
assert.equal(tr("共 2 人 · 占 66.7%"), "2 student(s) · 66.7%");
assert.equal(tr("alice · 队长"), "alice · Captain");
assert.equal(tr("dp · 掌握度 40%"), "dp · 40% mastery");
assert.equal(tr("队伍名称无效（1–80 个字符）"), "Invalid team name (1–80 characters).");
assert.equal(tr("已提交内容举报，感谢反馈。"), "Content report submitted. Thank you for the feedback.");
assert.equal(tr("每队人数上限：2"), "Max team size: 2");
assert.equal(tr("邀请码 "), "Invite Code ");
assert.equal(tr("邀请码 TM8ZQ3PGGQ"), "Invite TM8ZQ3PGGQ");
assert.equal(tr("已载入样例 #1 到自测区"), "Loaded Sample #1 into custom test");
assert.equal(tr("已通过 · 100 / 100"), "Accepted · 100 / 100");
assert.equal(tr("确认删除？"), "Confirm delete?");
assert.equal(tr("已重置分栏比例"), "Split layout reset to default");
assert.equal(tr("标准输入"), "Sample Input");
assert.equal(tr("标准输出 #2"), "Sample Output #2");
assert.equal(tr("同知识点「dp」 · 同档难度"), 'Same topic "dp" · Same difficulty');
assert.equal(tr("同知识点「dp、math」 · 难度进阶 +1"), 'Same topic "dp、math" · Stretch +1');
assert.equal(tr("5 分钟前"), "5m ago");
assert.equal(tr("仅看关注 (3)"), "Following (3)");
assert.equal(tr("已关注 @bob"), "Followed @bob");
assert.equal(tr("社区广场"), "Community");
setLocale("zh-CN");
assert.equal(tr("我的排名 #2"), "我的排名 #2");

// 3. API client URL sanitization, request ID format, error mapping, cacheEpoch & timeout
assert.equal(sanitizeUrl("//evil.example"), "#");
assert.equal(sanitizeUrl("javascript:alert(1)"), "#");
assert.equal(sanitizeUrl("/v2/problems"), "/v2/problems");
assert.equal(sanitizeUrl("#view=home"), "#view=home");
assert.match(createRequestId(), /^[A-Za-z0-9._-]{1,128}$/);
assert.ok(mapApiErrorMessage(403, "contest_ai_disabled").includes("比赛"));
assert.ok(mapApiErrorMessage(403, "wrong_current_password").includes("密码"));
assert.ok(mapApiErrorMessage(409, "password_change_required").includes("首次登录"));
assert.ok(mapApiErrorMessage(503).includes("服务暂不可用"));
assert.ok(mapApiErrorMessage(429).includes("额度"));

// Test cacheEpoch race: a pre-mutation GET settling after a POST must NOT poison getCache
const origFetch = globalThis.fetch;
try {
  clearApiCache();
  let resolveSlowGet;
  let getCalls = 0;
  globalThis.fetch = (url, opts = {}) => {
    if (opts.method === "POST") {
      return Promise.resolve(new Response(JSON.stringify({ ok: true }), { status: 200, headers: { "Content-Type": "application/json" } }));
    }
    getCalls += 1;
    const callNo = getCalls;
    if (callNo === 1) {
      return new Promise((resolve) => {
        resolveSlowGet = () =>
          resolve(new Response(JSON.stringify({ version: "stale" }), { status: 200, headers: { "Content-Type": "application/json" } }));
      });
    }
    return Promise.resolve(new Response(JSON.stringify({ version: "fresh" }), { status: 200, headers: { "Content-Type": "application/json" } }));
  };

  const pStale = api("/v2/problems");
  await api("/v2/me/favorites/P1001", { method: "POST" });
  resolveSlowGet();
  assert.deepEqual(await pStale, { version: "stale" });
  const fresh = await api("/v2/problems");
  assert.deepEqual(fresh, { version: "fresh" }, "Stale pre-mutation GET must not poison cache");

  // Test default fetch timeout via AbortController
  globalThis.fetch = (_url, opts = {}) =>
    new Promise((_resolve, reject) => {
      opts.signal?.addEventListener("abort", () => {
        const err = new Error("Aborted");
        err.name = "AbortError";
        reject(err);
      });
    });
  await assert.rejects(
    () => api("/v2/problems?slow=1", { cache: false, timeoutMs: 25 }),
    (err) => err && err.status === 408 && err.code === "request_timeout",
  );

  // Test pollSubmission SSE EventSource URL encoding & finished / OI submitted handling
  const origEventSource = globalThis.EventSource;
  try {
    const openedUrls = [];
    class FakeEventSource {
      constructor(url, opts) {
        this.url = url;
        this.opts = opts;
        this.listeners = new Map();
        this.closed = false;
        openedUrls.push({ url, opts });
        queueMicrotask(() => {
          const payload = url.includes("oi%2F1")
            ? { state: "submitted", result: null, score_basis_points: null }
            : { state: "finished", result: "accepted", score_basis_points: 10000 };
          for (const fn of this.listeners.get("status") || []) {
            fn({ data: JSON.stringify(payload) });
          }
        });
      }
      addEventListener(type, fn) {
        if (!this.listeners.has(type)) this.listeners.set(type, []);
        this.listeners.get(type).push(fn);
      }
      close() {
        this.closed = true;
      }
    }
    globalThis.EventSource = FakeEventSource;
    const fin = await pollSubmission("sub-100");
    assert.equal(fin.state, "finished");
    assert.equal(fin.result, "accepted");
    assert.equal(openedUrls[0].url, "/v2/submissions/sub-100/stream");
    assert.equal(openedUrls[0].opts?.withCredentials, true);

    const oiSub = await pollSubmission("oi/1");
    assert.equal(oiSub.state, "submitted");
    assert.equal(openedUrls[1].url, "/v2/submissions/oi%2F1/stream");
  } finally {
    globalThis.EventSource = origEventSource;
  }
} finally {
  globalThis.fetch = origFetch;
  clearApiCache();
}

// 4. Submission version diff engine (B3)
const diffRes = computeLineDiff("a = 1\nb = 2\nprint(a)\n", "a = 1\nb = 3\nc = 4\nprint(a)\n");
assert.equal(diffRes.unchanged, 2);
assert.equal(diffRes.removed, 1);
assert.equal(diffRes.added, 2);
assert.equal(diffRes.truncated, false);
const sbs = buildSideBySideRows(diffRes.ops);
assert.equal(sbs.length, 4);
assert.equal(sbs[1].left.text, "b = 2");
assert.equal(sbs[1].right.text, "b = 3");
assert.equal(sbs[2].left, null);
assert.equal(sbs[2].right.text, "c = 4");

// 5. Contest scoreboard replay engine (D3: ACM, IOI, OI)
const acmReplay = {
  format: "ACM",
  penalty_minutes: 20,
  problems: ["P1", "P2"],
  entrants: [
    { entrant_id: "alice", display_name: "alice", team_id: null, members: [] },
    { entrant_id: "team-1", display_name: "Alpha", team_id: "team-1", members: ["bob", "carol"] },
  ],
  events: [
    { submission_id: "s1", elapsed_sec: 300, minute: 5, entrant_id: "alice", entrant_name: "alice", problem_id: "P1", verdict: "wrong_answer", score_basis_points: 0 },
    { submission_id: "s2", elapsed_sec: 600, minute: 10, entrant_id: "team-1", entrant_name: "Alpha", problem_id: "P1", verdict: "accepted", score_basis_points: 10000 },
    { submission_id: "s3", elapsed_sec: 900, minute: 15, entrant_id: "alice", entrant_name: "alice", problem_id: "P1", verdict: "accepted", score_basis_points: 10000 },
    { submission_id: "s4", elapsed_sec: 1200, minute: 20, entrant_id: "alice", entrant_name: "alice", problem_id: "P2", verdict: "accepted", score_basis_points: 10000 },
  ],
};
const snap10 = computeReplaySnapshot(acmReplay, 600);
assert.equal(snap10.rows[0].entrant_id, "team-1");
assert.equal(snap10.rows[0].problem_results.P1.first_blood, true);
assert.equal(snap10.rows[0].penalty_minutes, 10);
const snap20 = computeReplaySnapshot(acmReplay, 1200, snap10.rankMap);
assert.equal(snap20.rows[0].entrant_id, "alice");
assert.equal(snap20.rows[0].rankDelta, 1); // climbed from #2 -> #1
assert.equal(snap20.rows[0].penalty_minutes, 15 + 20 + 20); // P1: 15m + 20m wrong, P2: 20m

// OI uses latest official submission per problem, whereas IOI uses best
const oiReplay = {
  format: "OI",
  penalty_minutes: 0,
  problems: ["P1"],
  entrants: [{ entrant_id: "alice", display_name: "alice", team_id: null, members: [] }],
  events: [
    { submission_id: "s1", elapsed_sec: 120, minute: 2, entrant_id: "alice", entrant_name: "alice", problem_id: "P1", verdict: "accepted", score_basis_points: 10000 },
    { submission_id: "s2", elapsed_sec: 300, minute: 5, entrant_id: "alice", entrant_name: "alice", problem_id: "P1", verdict: "wrong_answer", score_basis_points: 2000 },
  ],
};
assert.equal(computeReplaySnapshot(oiReplay, 300).rows[0].total_basis_points, 2000);
assert.equal(computeReplaySnapshot({ ...oiReplay, format: "IOI" }, 300).rows[0].total_basis_points, 10000);
assert.equal(formatReplayClock(3665), "1:01:05");
assert.equal(formatReplayClock(95), "01:35");

// 6. IDE editor ergonomics helpers (toggleLineComment, moveSelectedLines, duplicateSelectedLines)
const pyCommented = toggleLineComment("a = 1\n  b = 2\nprint(a + b)", 0, 13, "python");
assert.equal(pyCommented.value, "# a = 1\n  # b = 2\nprint(a + b)");
const pyUncommented = toggleLineComment(pyCommented.value, pyCommented.start, pyCommented.end, "python");
assert.equal(pyUncommented.value, "a = 1\n  b = 2\nprint(a + b)");
const cppCommented = toggleLineComment("int x = 1;\nint y = 2;", 0, 10, "cpp");
assert.equal(cppCommented.value, "// int x = 1;\nint y = 2;");

const movedDown = moveSelectedLines("line1\nline2\nline3", 0, 5, 1);
assert.equal(movedDown.value, "line2\nline1\nline3");
const movedUp = moveSelectedLines(movedDown.value, movedDown.start, movedDown.end, -1);
assert.equal(movedUp.value, "line1\nline2\nline3");
assert.equal(moveSelectedLines("only", 0, 4, -1), null);
assert.equal(moveSelectedLines("only", 0, 4, 1), null);

const duped = duplicateSelectedLines("x = 1\ny = 2", 0, 5);
assert.equal(duped.value, "x = 1\nx = 1\ny = 2");

const paired = applyAutoPairInput("", 0, 0, "(");
assert.equal(paired.value, "()");
assert.equal(paired.start, 1);
const skipped = applyAutoPairInput("()", 1, 1, ")");
assert.equal(skipped.skipOnly, true);
assert.equal(skipped.start, 2);
const wrapped = applyAutoPairInput("foo", 0, 3, '"');
assert.equal(wrapped.value, '"foo"');
assert.equal(wrapped.start, 1);
assert.equal(wrapped.end, 4);
const smartBs = applySmartBackspace("()", 1, 1);
assert.equal(smartBs.value, "");
assert.equal(smartBs.start, 0);

// 7. Social platform pure helpers (avatar tone, initials, relative timestamps)
assert.ok(avatarToneIndex("alice") >= 0 && avatarToneIndex("alice") < 8);
assert.equal(avatarToneIndex("alice"), avatarToneIndex("alice"));
assert.equal(getAvatarInitials("alice", "Alice Chen"), "AC");
assert.equal(getAvatarInitials("u1", "张同学"), "张");
const nowSec = Math.floor(Date.now() / 1000);
assert.equal(formatRelativeTime(nowSec - 15), "刚刚");
assert.equal(formatRelativeTime(nowSec - 180), "3 分钟前");
assert.equal(formatRelativeTime(nowSec - 7200), "2 小时前");
assert.equal(formatDeadlineStatus(nowSec - 60, nowSec).state, "ended");
assert.equal(formatDeadlineStatus(nowSec + 1800, nowSec).state, "soon");
assert.equal(formatDeadlineStatus(nowSec + 3 * 86400 + 60, nowSec).countdown, "剩 3 天");
assert.match(formatLocalDateTimeOffset(3, 23, 59), /^\d{4}-\d{2}-\d{2} 23:59$/);

// 8. EN i18n dynamic rules for level progress & E3 recommendation reasons
setLocale("en");
assert.equal(tr("晋级 Practitioner · 差 17 分"), "Next: Practitioner · 17 pts to go");
assert.equal(tr("剩 3 天"), "3d left");
assert.equal(tr("按时满分 (2)"), "Full (2)");
assert.equal(tr("100 / 200 分 · 1/2 题满分"), "100 / 200 pts · 1/2 solved");
assert.equal(tr("1 题"), "1 problem");
assert.equal(tr("3 题"), "3 problems");
assert.equal(tr("全跑样例 (3)"), "Run All (3)");
assert.equal(tr("2/3 通过"), "2/3 Passed");
assert.equal(tr("← 上一题"), "← Prev");
assert.equal(tr("专注模式"), "Focus Mode");
assert.equal(
  tr("错题本待复习题，知识点「math」当前掌握度 50%，建议优先攻克。"),
  'Due in Wrong Book · "math" mastery at 50%, recommended next.'
);
assert.equal(
  tr("知识点「dp」掌握度 40%，难度略高于当前舒适区（+1 档），推荐作为下一题突破。"),
  '"dp" mastery at 40% · +1 stretch difficulty for next breakthrough.'
);
// v2.0.0 i18n checks (first-login, drafts, plagiarism truncation, Ops topology)
assert.equal(tr("首次登录，请修改密码"), "First Sign-In: Change Password");
assert.equal(tr("云端保存失败，点击重试"), "Cloud save failed — retry");
assert.equal(tr("启用语言 (9)"), "Enabled Languages (9)");
assert.equal(tr("其他语言 排队 / 运行"), "Other Queued / Running");
assert.equal(tr("新密码"), "New Password");
assert.equal(tr("下一道未通过公开题"), "Next unsolved public problem");
assert.equal(tr("工作台状态栏"), "Workspace status bar");
assert.equal(tr("教师"), "Instructor");
assert.equal(tr("· 学生 · 初始密码："), "· Student · Initial Password:");
assert.equal(tr("初始密码："), "Initial Password:");
assert.equal(
  tr("已创建账号 ui_stu2（学生），请及时导出或复制初始密码下发。"),
  "Created account ui_stu2 (Student). Export or copy initial password now."
);
assert.equal(tr("v2 服务拓扑与事件投影"), "v2 Service Topology & Event Projection");
assert.equal(
  tr("：已扫描 60 / 61 人，同语言比对 1770 对，检出 66 对相似记录。"),
  ": scanned 60 / 61 student(s), compared 1770 same-language pair(s), matched 66 similar pair(s)."
);
assert.equal(tr("扫描不完整，另有 1 人未扫描。"), "Scan incomplete: 1 additional student(s) not scanned.");
assert.equal(tr("已达报告上限，仅展示相似度最高的 50 对。"), "Report cap reached: showing top 50 most similar pair(s).");
assert.equal(tr("超过 128 MiB 上限"), "Exceeds 128 MiB limit");
setLocale("zh-CN");

console.log("FRONTEND_UNIT_TESTS_OK");
