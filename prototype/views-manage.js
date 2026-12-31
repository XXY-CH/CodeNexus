// Contests, Classroom, Authoring, Ops & Inspector Views (100% Real Backend Data)
import * as API from "./api.js";
import { computeReplaySnapshot, formatReplayClock } from "./contest-replay.js";
import { renderMarkdownCached } from "./markdown.js";
import {
  DIFFICULTIES,
  ICONS,
  escapeHtml,
  safeHref,
  formatLangLabel,
  formatJudgeTime,
  formatBytesSize,
  shortId,
  formatTimeRange,
  renderApiBanner,
  renderDifficultyBadge,
  renderVerdictBadge,
  renderContestStatusBadge,
  renderStatePanel,
  computeContestProgress,
  renderUserAvatar,
  formatRelativeTime,
  formatDeadlineStatus,
} from "./data.js";

function renderOfflineBanner(state) {
  if (state.live.backendOnline !== false) return "";
  return renderApiBanner(
    state.live.globalError || { message: "未能连接到 CodeNexus 后端服务，请确认 codenexus-web 已启动。", requestId: null },
    "error",
    `<button class="btn btn--sm" type="button" data-action="retry-bootstrap">重新连接</button>`
  );
}

// ─── View 4: Contests List ───────────────────────────────────────────────
export function renderContestsView(state, ctx) {
  const viewer = ctx.getViewer();

  if (!viewer.canSubmit) {
    return `
      <header class="page-head"><div class="page-head__title"><h1>竞赛</h1></div></header>
      ${renderOfflineBanner(state)}
      ${renderStatePanel({
        title: "登录后查看竞赛",
        description: "赛事列表、报名、赛题与榜单需要登录账号。",
        actionsHtml: `<button class="btn btn--primary" type="button" data-nav="auth">登录 / 注册</button>`,
      })}
    `;
  }

  const allContests = state.live.contests;
  const filtered = allContests.filter((c) => {
    if (state.contestFilter === "active") return c.status === "running" || c.status === "frozen";
    if (state.contestFilter === "upcoming") return c.status === "upcoming";
    if (state.contestFilter === "ended") return c.status === "ended";
    return true;
  });

  const activeCount = allContests.filter((c) => c.status === "running" || c.status === "frozen").length;
  const featured =
    allContests.find((c) => c.status === "frozen" || c.status === "running") ||
    allContests[0] ||
    null;
  const featPct = computeContestProgress(featured);

  return `
    <header class="page-head">
      <div class="page-head__title"><h1>竞赛</h1></div>
      <div class="page-head__actions">
        ${
          viewer.isTeacher
            ? `<button class="btn btn--primary" type="button" data-nav="create-contest">${ICONS.plus}<span>新建比赛</span></button>`
            : ""
        }
      </div>
    </header>

    ${renderOfflineBanner(state) || renderApiBanner(state.live.contestsError)}

    ${
      featured
        ? `
      <section class="contest-strip" aria-label="焦点赛事">
        <div class="contest-strip__inner">
          <div class="contest-strip__main">
            <div class="contest-strip__top">
              ${renderContestStatusBadge(featured.status, featured.statusLabel)}
              ${featured.title && featured.title !== featured.id ? `<span class="contest-strip__code">${escapeHtml(featured.id)}</span>` : ""}
              <h2 class="contest-strip__title">${escapeHtml(featured.title || featured.id)}</h2>
            </div>
            <div class="contest-strip__progress">
              <div class="contest-strip__track" role="progressbar" aria-valuenow="${featPct}" aria-valuemin="0" aria-valuemax="100" aria-label="比赛时间进度">
                <div class="contest-strip__fill" style="width: ${featPct}%;"></div>
              </div>
              <div class="contest-strip__times">
                <span>${escapeHtml(String(featured.startTime).slice(5, 16) || "—")} 开赛</span>
                <span class="is-freeze">${featured.freezeAt ? `${escapeHtml(String(featured.freezeTime).slice(11, 16))} 封榜` : "不封榜"}</span>
                <span>${escapeHtml(String(featured.endTime).slice(5, 16) || "—")} 结束</span>
              </div>
            </div>
          </div>
          <div class="contest-strip__actions">
            ${
              featured.registrationOpen && featured.registrationEligible && !featured.isRegistered
                ? `<button class="btn btn--primary" type="button" data-register-contest="${escapeHtml(featured.id)}">报名参赛</button>`
                : `<button class="btn btn--primary" type="button" data-open-contest="${escapeHtml(featured.id)}">${featured.status === "ended" ? "进入补题" : "进入赛场"}</button>`
            }
          </div>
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
      state.live.contestsLoading && allContests.length === 0
        ? `<section class="skeleton-stack"><div class="skeleton-row"></div><div class="skeleton-row"></div></section>`
        : filtered.length === 0
        ? renderStatePanel({
            title: allContests.length === 0 ? "暂无比赛" : "该分类下暂无比赛",
            description: allContests.length === 0 ? "当前账号下暂无可见赛事。" : "切换其他状态标签查看比赛。",
            actionsHtml: allContests.length > 0 ? `<button class="btn" type="button" data-contest-filter="all">查看全部</button>` : "",
          })
        : `
      <div class="table-wrap">
        <table class="data-table">
          <thead>
            <tr>
              <th>比赛</th>
              <th class="hide-sm">状态</th>
              <th class="hide-sm">赛制</th>
              <th class="hide-sm">时间</th>
              <th class="num">操作</th>
            </tr>
          </thead>
          <tbody>
            ${filtered
              .map(
                (c) => `
              <tr>
                <td>
                  <a class="problem-link" href="${safeHref(`#view=contest-room&contest=${encodeURIComponent(c.id)}`)}" data-open-contest="${escapeHtml(c.id)}">
                    ${c.title && c.title !== c.id ? `<span class="cell-code hide-sm">${escapeHtml(c.id)}</span>` : ""}
                    <span>${escapeHtml(c.title || c.id)}</span>
                  </a>
                </td>
                <td class="hide-sm">${renderContestStatusBadge(c.status, c.statusLabel)}</td>
                <td class="hide-sm"><span class="cell-code">${escapeHtml(c.format)}</span> · ${escapeHtml(c.visibility)}</td>
                <td class="hide-sm"><span class="cell-code">${escapeHtml(formatTimeRange(c.startTime, c.endTime))}</span></td>
                <td class="num">
                  ${
                    c.registrationOpen && c.registrationEligible && !c.isRegistered
                      ? `<button class="btn btn--sm btn--primary" type="button" data-register-contest="${escapeHtml(c.id)}">报名</button>`
                      : `<button class="btn btn--sm" type="button" data-open-contest="${escapeHtml(c.id)}">${c.status === "ended" ? "补题" : "进入"}</button>`
                  }
                </td>
              </tr>
            `
              )
              .join("")}
          </tbody>
        </table>
      </div>
      ${
        state.live.contestsNext
          ? `
        <div class="pager-bar">
          <span class="pager-bar__meta">已加载 ${allContests.length} 场</span>
          <button class="btn btn--sm" type="button" data-action="load-more-contests" ${state.live.contestsLoading ? "disabled" : ""}>加载更多</button>
        </div>
      `
          : ""
      }
    `
    }
  `;
}

function renderPlagiarismPanelHtml(state, opts) {
  const { scopeKind, classId, assignmentId, contestId, problems = [], title = "学生代码两两查重（AST 结构比对）" } = opts;
  const activePid = state.plagProblemId && problems.some((p) => p.problemId === state.plagProblemId)
    ? state.plagProblemId
    : (problems[0]?.problemId || "");
  const report = state.live.plagiarismReport;
  const pairs = report?.pairs || [];
  const selectedIdx = Math.min(state.plagSelectedIdx || 0, Math.max(0, pairs.length - 1));
  const selectedPair = pairs[selectedIdx] || null;

  return `
    <section class="tray" style="margin-top: var(--space-lg);" aria-label="学生代码查重">
      <div class="tray__head">
        <h2 class="tray__title">${escapeHtml(title)}</h2>
        <span class="page-head__sub">基于 Tree-sitter AST 结构覆盖率自动检出高度相似代码</span>
      </div>
      <div class="tray__card">
        ${renderApiBanner(state.live.plagiarismError)}
        <div class="toolbar" style="margin-bottom: var(--space-sm);">
          ${
            problems.length > 1
              ? `
            <select id="plag-problem-select" class="field-select">
              ${problems
                .map((p) => `<option value="${escapeHtml(p.problemId)}" ${p.problemId === activePid ? "selected" : ""}>${escapeHtml(p.label || p.problemId)}</option>`)
                .join("")}
            </select>
          `
              : `<span class="cell-code">题目：${escapeHtml(activePid || "—")}</span>`
          }
          <select id="plag-threshold-select" class="field-select">
            <option value="0.5" ${Number(state.plagMinCoverage) === 0.5 ? "selected" : ""}>阈值 ≥ 50%</option>
            <option value="0.65" ${Number(state.plagMinCoverage) === 0.65 ? "selected" : ""}>阈值 ≥ 65%</option>
            <option value="0.75" ${Number(state.plagMinCoverage) === 0.75 ? "selected" : ""}>阈值 ≥ 75%</option>
          </select>
          <button
            class="btn btn--primary btn--sm"
            type="button"
            id="btn-scan-plagiarism"
            data-action="scan-plagiarism"
            data-plag-scope="${escapeHtml(scopeKind)}"
            data-plag-class="${escapeHtml(classId || "")}"
            data-plag-assignment="${escapeHtml(assignmentId || "")}"
            data-plag-contest="${escapeHtml(contestId || "")}"
            data-plag-problem="${escapeHtml(activePid)}"
            ${state.live.plagiarismLoading || !activePid ? "disabled" : ""}
          >${state.live.plagiarismLoading ? "扫描中…" : "开始查重扫描"}</button>
        </div>

        ${
          report
            ? `
          <p class="page-head__sub" style="margin-bottom: var(--space-sm);">
            题目 <span class="cell-code">${escapeHtml(report.problem_id)}</span>：已扫描 ${report.submissions_scanned} / ${report.total_students} 人，同语言比对 ${report.pairs_compared} 对，检出 ${report.pairs_matched ?? pairs.length} 对相似记录。
            ${report.truncated ? `<strong>扫描不完整，另有 ${report.total_students - report.submissions_scanned} 人未扫描。</strong>` : ""}
            ${report.pairs_truncated ? `<strong>已达报告上限，仅展示相似度最高的 ${pairs.length} 对。</strong>` : ""}
          </p>
          ${
            pairs.length === 0
              ? `<p class="page-head__sub">已扫描范围内未检出达到当前阈值的相似代码对。</p>`
              : `
            <div class="table-wrap">
              <table class="data-table">
                <thead>
                  <tr>
                    <th>学生 A</th>
                    <th>学生 B</th>
                    <th>语言</th>
                    <th class="num">结构覆盖率</th>
                    <th class="num hide-sm">标识符联动</th>
                    <th class="num hide-sm">共享片段</th>
                    <th class="num">比对</th>
                  </tr>
                </thead>
                <tbody>
                  ${pairs
                    .map((pair, idx) => {
                      const ordPct = Math.round((pair.ordered_coverage || 0) * 100);
                      const lnkPct = Math.round((pair.linked_coverage || 0) * 100);
                      const isSel = idx === selectedIdx;
                      return `
                        <tr class="${isSel ? "is-selected" : ""}">
                          <td><button class="user-link" type="button" data-open-user="${escapeHtml(pair.left_learner)}">${escapeHtml(pair.left_learner)}</button></td>
                          <td><button class="user-link" type="button" data-open-user="${escapeHtml(pair.right_learner)}">${escapeHtml(pair.right_learner)}</button></td>
                          <td>${escapeHtml(formatLangLabel(pair.language))}</td>
                          <td class="num"><span class="rule-badge ${ordPct >= 75 ? "verdict--wa" : "verdict--partial"}">${ordPct}%</span></td>
                          <td class="num cell-code hide-sm">${lnkPct}%</td>
                          <td class="num cell-code hide-sm">${pair.shared_fragments ?? 0}</td>
                          <td class="num"><button class="btn btn--quiet btn--sm" type="button" data-plag-pair-idx="${idx}">${isSel ? "对比中" : "查看源码"}</button></td>
                        </tr>
                      `;
                    })
                    .join("")}
                </tbody>
              </table>
            </div>
            ${
              selectedPair
                ? `
              <div class="plagiarism-diff-grid" aria-label="相似代码并排对比">
                <div class="sample-diff-col">
                  <div class="sample-diff-col__head">${escapeHtml(selectedPair.left_learner)} · ${escapeHtml(shortId(selectedPair.left_submission_id, 10, 4))}</div>
                  <pre>${escapeHtml(selectedPair.left_excerpt || "")}</pre>
                </div>
                <div class="sample-diff-col">
                  <div class="sample-diff-col__head">${escapeHtml(selectedPair.right_learner)} · ${escapeHtml(shortId(selectedPair.right_submission_id, 10, 4))}</div>
                  <pre>${escapeHtml(selectedPair.right_excerpt || "")}</pre>
                </div>
              </div>
            `
                : ""
            }
          `
          }
        `
            : `<p class="page-head__sub">点击「开始查重扫描」对本题下学生最新通过/有效提交执行两两 AST 结构查重。</p>`
        }
      </div>
    </section>
  `;
}

// ─── View 5: Contest Room ────────────────────────────────────────────────
export function renderContestRoomView(state, ctx) {
  const viewer = ctx.getViewer();
  const contest = ctx.getContest(state.activeContestId);
  if (!contest) {
    return `
      <header class="page-head">
        <div class="page-head__title"><h1>竞赛</h1></div>
        <div class="page-head__actions"><button class="btn" type="button" data-nav="contests">返回列表</button></div>
      </header>
      ${renderOfflineBanner(state) || renderApiBanner(state.live.contestRoomError) || `<section class="skeleton-stack"><div class="skeleton-row"></div><div class="skeleton-row"></div></section>`}
    `;
  }

  const probs = state.live.contestProblems || [];
  const sb = state.live.contestScoreboard;
  const rows = sb?.rows || [];
  const isScoredFormat = contest.format === "IOI" || contest.format === "OI";
  const mySubs = state.live.submissions.filter(
    (s) => s.rawContext === "contest" && (!s.contestId || s.contestId === contest.id)
  );
  const clarList = state.live.contestClarifications || [];
  const clarForm = state.clarForm || { problemId: "", question: "", isAnnouncement: false, busy: false, error: null };
  const vc = state.live.virtualContest && state.live.virtualContest.contest_id === contest.id
    ? state.live.virtualContest
    : null;
  const teamsData = state.live.contestTeams && state.live.contestTeams.contest_id === contest.id
    ? state.live.contestTeams
    : null;
  const replayData = state.live.contestReplay && state.live.contestReplay.contest_id === contest.id
    ? state.live.contestReplay
    : null;
  const hacksList = state.live.contestHacks || [];
  const hackTargets = state.live.contestHackTargets || [];
  const appealsList = state.live.contestAppeals || [];
  const hackForm = state.contestHackForm || { problemFilter: "", targetSubmissionId: "", hackInput: "", busy: false, error: null };
  const appealForm = state.contestAppealForm || { submissionId: "", reason: "", busy: false, error: null };
  const teamForm = state.contestTeamForm || { name: "", inviteCode: "", busy: false, error: null };

  const renderContestTeamsPanel = () => {
    if ((contest.teamSizeMax || 1) <= 1) {
      return renderStatePanel({ title: "团队", description: "本场为个人赛，未开启团队组队。" });
    }
    const rosterLocked = Boolean(teamsData?.roster_locked || contest.status !== "upcoming");
    const myTeam = teamsData?.my_team || null;
    const allTeams = teamsData?.teams || [];
    return `
      <div class="clar-stack">
        <div class="toolbar" style="justify-content: space-between;">
          <span class="rule-badge ${rosterLocked ? "verdict--none" : "verdict--ac"}">${rosterLocked ? "成员名单已锁定（开赛后不可变更）" : "开赛前可自由组队或调整成员"}</span>
          <span class="page-head__sub">每队人数上限：${contest.teamSizeMax || 1}</span>
        </div>
        ${teamForm.error ? renderApiBanner(teamForm.error, "error") : ""}
        ${
          myTeam
            ? `
          <section class="team-card">
            <div class="team-card__inner">
              <div class="team-card__head">
                <div>
                  <span class="rule-badge verdict--ac">我的队伍</span>
                  <strong style="margin-left: 6px;">${escapeHtml(myTeam.name)}</strong>
                </div>
                <div style="display: inline-flex; align-items: center; gap: 6px;">
                  ${myTeam.invite_code ? `<button class="copy-id-btn" type="button" data-copy-text="${escapeHtml(myTeam.invite_code)}">邀请码 ${escapeHtml(myTeam.invite_code)}</button>` : ""}
                  ${!rosterLocked && !viewer.isTeacher ? `<button class="btn btn--sm" type="button" data-action="leave-contest-team" data-contest-id="${escapeHtml(contest.id)}" ${teamForm.busy ? "disabled" : ""}>退出队伍</button>` : ""}
                </div>
              </div>
              <div class="team-members-list">
                ${(myTeam.members || []).map((m) => `<span class="metric-pill">${escapeHtml(m.display_name || m.learner_id)}${m.is_captain ? " · 队长" : ""}</span>`).join("")}
              </div>
            </div>
          </section>
        `
            : !viewer.isTeacher && viewer.canSubmit && !rosterLocked
            ? `
          <div class="ops-forms-grid">
            <form id="form-contest-create-team" class="form-section" novalidate>
              <div class="form-section__card">
                <div class="form-grid">
                  <div class="form-field form-field--full">
                    <label for="ct-team-name">队伍名称</label>
                    <input id="ct-team-name" class="field-input" type="text" maxlength="80" value="${escapeHtml(teamForm.name || "")}" placeholder="输入队伍名称…">
                  </div>
                </div>
                <div class="form-actions" style="margin-top: 0;">
                  <button class="btn btn--primary btn--sm" type="submit" ${teamForm.busy ? "disabled" : ""}>创建队伍</button>
                </div>
              </div>
            </form>
            <form id="form-contest-join-team" class="form-section" novalidate>
              <div class="form-section__card">
                <div class="form-grid">
                  <div class="form-field form-field--full">
                    <label for="ct-invite-code">通过邀请码加入队伍</label>
                    <input id="ct-invite-code" class="field-input" type="text" maxlength="32" value="${escapeHtml(teamForm.inviteCode || "")}" placeholder="输入队伍邀请码…">
                  </div>
                </div>
                <div class="form-actions" style="margin-top: 0;">
                  <button class="btn btn--primary btn--sm" type="submit" ${teamForm.busy ? "disabled" : ""}>加入队伍</button>
                </div>
              </div>
            </form>
          </div>
        `
            : ""
        }
        ${
          allTeams.length === 0
            ? renderStatePanel({ title: "暂无参赛队伍。", description: "队伍创建并报名后将展示在此处。" })
            : `
          <div class="team-grid">
            ${allTeams
              .map(
                (t) => `
              <article class="team-card">
                <div class="team-card__inner">
                  <div class="team-card__head">
                    <strong>${escapeHtml(t.name)}</strong>
                    <span class="cell-code">${(t.members || []).length}/${contest.teamSizeMax || 1}</span>
                  </div>
                  ${t.invite_code ? `<div class="page-head__sub">邀请码 <code class="inline-code-pill">${escapeHtml(t.invite_code)}</code></div>` : ""}
                  <div class="team-members-list">
                    ${(t.members || []).map((m) => `<span class="inline-code-pill">${escapeHtml(m.display_name || m.learner_id)}${m.is_captain ? " ★" : ""}</span>`).join("")}
                  </div>
                </div>
              </article>
            `
              )
              .join("")}
          </div>
        `
        }
      </div>
    `;
  };

  const renderContestReplayPanel = () => {
    if (!contest.canReplay) {
      return renderStatePanel({
        title: "榜单回放暂不可用",
        description: "榜单动态回放仅在比赛结束且已解封/公布成绩后开放。",
      });
    }
    if (!replayData) {
      return renderStatePanel({
        title: "榜单回放",
        description: state.live.contestReplayError ? state.live.contestReplayError.message : "加载回放数据",
        actionsHtml: `<button class="btn btn--primary btn--sm" type="button" data-action="load-contest-replay" data-contest-id="${escapeHtml(contest.id)}">加载回放数据</button>`,
      });
    }
    const totalSec = Math.max(60, (replayData.ends_at - replayData.starts_at) || (replayData.duration_minutes * 60));
    const curSec = Math.max(0, Math.min(totalSec, Number(state.replayState.currentSec) || 0));
    const pct = totalSec > 0 ? Math.min(100, Math.max(0, (curSec / totalSec) * 100)).toFixed(1) : "0";
    const snap = computeReplaySnapshot(replayData, curSec, state.replayState.prevRankMap);
    const replayIsScored = replayData.format === "IOI" || replayData.format === "OI";
    const replayProbs = (replayData.problems || []).map((pid, idx) => ({
      problemId: pid,
      letter: String.fromCharCode(65 + (idx % 26)),
    }));
    return `
      <div class="replay-shell">
        <div class="replay-shell__inner">
          <div class="replay-controls">
            <button class="btn btn--primary btn--sm" type="button" data-action="replay-toggle">${state.replayState.playing ? "暂停" : "播放"}</button>
            <button class="btn btn--sm" type="button" data-action="replay-reset">重置</button>
            <label for="replay-speed" class="page-head__sub">倍速</label>
            <select id="replay-speed" class="field-select" style="width: auto; min-height: 32px; padding: 4px 26px 4px 8px;">
              ${[1, 4, 16, 64].map((sp) => `<option value="${sp}" ${Number(state.replayState.speed) === sp ? "selected" : ""}>${sp}x</option>`).join("")}
            </select>
            <span class="replay-clock">${escapeHtml(formatReplayClock(curSec))} / ${escapeHtml(formatReplayClock(totalSec))}</span>
            <div class="replay-slider-wrap">
              <input
                id="replay-slider"
                class="replay-slider"
                type="range"
                min="0"
                max="${totalSec}"
                step="1"
                value="${curSec}"
                aria-label="榜单回放"
                aria-valuetext="${escapeHtml(formatReplayClock(curSec))}"
                style="--slider-pct: ${pct}%;"
              >
            </div>
            <span class="page-head__sub">已推进 ${snap.processedCount} / ${(replayData.events || []).length} 条提交事件</span>
          </div>
          ${
            snap.recentEvents.length > 0
              ? `
            <div class="replay-ticker" aria-live="polite">
              <span>最新赛况事件：</span>
              ${snap.recentEvents
                .slice(0, 4)
                .map(
                  (ev) => `<span class="inline-code-pill">${escapeHtml(formatReplayClock(ev.elapsed_sec))} · ${escapeHtml(ev.entrant_name)} · ${escapeHtml(ev.problem_id)} · ${escapeHtml(API.mapBackendVerdict(ev.verdict, ev.score_basis_points))}</span>`
                )
                .join("")}
            </div>
          `
              : `<div class="page-head__sub">暂无已记录的正式提交事件。</div>`
          }
        </div>
      </div>
      <div class="table-wrap">
        <table class="data-table">
          <thead>
            <tr>
              <th>名次</th>
              <th>选手</th>
              <th class="num">${replayIsScored ? "总分" : "过题"}</th>
              <th class="num">${replayIsScored ? "基点" : "罚时"}</th>
              ${replayProbs.map((p) => `<th class="sb-cell" title="${escapeHtml(p.problemId)}">${escapeHtml(p.letter)}</th>`).join("")}
            </tr>
          </thead>
          <tbody>
            ${
              snap.rows.length === 0
                ? `<tr><td colspan="${4 + replayProbs.length}">暂无榜单记录</td></tr>`
                : snap.rows
                    .map((r) => {
                      const deltaHtml = r.rankDelta > 0
                        ? `<span class="rank-delta rank-delta--up">▲${r.rankDelta}</span>`
                        : r.rankDelta < 0
                        ? `<span class="rank-delta rank-delta--down">▼${Math.abs(r.rankDelta)}</span>`
                        : "";
                      const cells = replayProbs
                        .map((p) => {
                          if (replayIsScored) {
                            const bp = (r.problem_basis_points || {})[p.problemId];
                            if (bp == null) return `<td class="sb-cell">—</td>`;
                            const cls = bp >= 10000 ? "sb-cell__badge--ac" : bp > 0 ? "sb-cell__badge--partial" : "sb-cell__badge--wa";
                            return `<td class="sb-cell"><span class="sb-cell__badge ${cls}">${API.formatBasisPoints(bp)}</span></td>`;
                          }
                          const res = (r.problem_results || {})[p.problemId];
                          if (!res) return `<td class="sb-cell">—</td>`;
                          if (res.solved) {
                            const tries = res.wrong_attempts > 0 ? `+${res.wrong_attempts}` : "+";
                            const cls = res.first_blood ? "sb-cell__badge--fb" : "sb-cell__badge--ac";
                            return `<td class="sb-cell"><span class="sb-cell__badge ${cls}"><span>${res.first_blood ? "★ " : ""}${tries}</span><span class="sb-cell__sub">${res.solve_minutes ?? 0}m</span></span></td>`;
                          }
                          return `<td class="sb-cell"><span class="sb-cell__badge sb-cell__badge--wa">-${res.wrong_attempts || 1}</span></td>`;
                        })
                        .join("");
                      return `
                        <tr>
                          <td class="rank-num">#${r.rank}${deltaHtml}</td>
                          <td><strong>${escapeHtml(r.display_name)}</strong>${r.members && r.members.length > 0 ? ` <span class="page-head__sub">(${escapeHtml(r.members.join(", "))})</span>` : ""}</td>
                          <td class="num rank-num">${replayIsScored ? API.formatBasisPoints(r.total_basis_points) : r.solved}</td>
                          <td class="num cell-code">${replayIsScored ? (r.total_basis_points ?? 0) : r.penalty_minutes}</td>
                          ${cells}
                        </tr>
                      `;
                    })
                    .join("")
            }
          </tbody>
        </table>
      </div>
    `;
  };

  const renderContestHacksPanel = () => {
    if (!contest.allowHacks) {
      return renderStatePanel({ title: "Hack 互测", description: "本场比赛未开启 Hack 机制。" });
    }
    const hackBadge = (status) => {
      if (status === "succeeded") return `<span class="rule-badge verdict--ac">Hack 成功</span>`;
      if (status === "unsuccessful") return `<span class="rule-badge verdict--wa">Hack 未成功</span>`;
      if (status === "invalid_input") return `<span class="rule-badge verdict--partial">非法反例</span>`;
      if (status === "error") return `<span class="rule-badge verdict--sys">校验异常</span>`;
      if (status === "running") return `<span class="rule-badge verdict--running">评测中</span>`;
      return `<span class="rule-badge verdict--queued">排队中</span>`;
    };
    return `
      <div class="clar-stack">
        <div class="toolbar" style="justify-content: space-between; flex-wrap: wrap; gap: 8px;">
          <div style="display: inline-flex; align-items: center; gap: 8px; flex-wrap: wrap;">
            <label for="hack-problem-filter" class="page-head__sub">按题目筛选</label>
            <select id="hack-problem-filter" class="field-select" style="width: auto; min-height: 32px;">
              <option value="">全部题目</option>
              ${probs.map((p) => `<option value="${escapeHtml(p.problemId)}" ${hackForm.problemFilter === p.problemId ? "selected" : ""}>${escapeHtml(p.letter)}. ${escapeHtml(p.problemId)}</option>`).join("")}
            </select>
            <button class="btn btn--sm" type="button" data-action="refresh-contest-hacks" data-contest-id="${escapeHtml(contest.id)}">加载目标代码</button>
          </div>
          ${
            contest.isOrganizer
              ? `<button class="btn btn--primary btn--sm" type="button" data-action="rejudge-contest" data-contest-id="${escapeHtml(contest.id)}" ${state.live.contestRejudgeBusy ? "disabled" : ""}>${state.live.contestRejudgeBusy ? "补测触发中…" : "全赛场补测 (System Test)"}</button>`
              : ""
          }
        </div>
        ${hackForm.error ? renderApiBanner(hackForm.error, "error") : ""}
        <section class="form-section">
          <div class="tray__head"><h2 class="tray__title">可 Hack 目标提交</h2></div>
          <div class="form-section__card">
            ${
              hackTargets.length === 0
                ? `<p class="page-head__sub">当前暂无可 Hack 的目标提交（赛中需先通过该题方可查看他人代码）。</p>`
                : `
              <div class="clar-stack">
                ${hackTargets
                  .map(
                    (t) => `
                  <article class="clar-card">
                    <div class="clar-card__head">
                      <div style="display: inline-flex; gap: 6px; align-items: center; flex-wrap: wrap;">
                        <code class="inline-code-pill">${escapeHtml(t.problem_id)}</code>
                        <span class="cell-code">${escapeHtml(shortId(t.submission_id))}</span>
                        <span>${escapeHtml(t.learner_id)}</span>
                        <span class="inline-code-pill">${escapeHtml(formatLangLabel(t.language))}</span>
                      </div>
                      <button class="btn btn--sm ${hackForm.targetSubmissionId === t.submission_id ? "btn--primary" : ""}" type="button" data-select-hack-target="${escapeHtml(t.submission_id)}">发起 Hack</button>
                    </div>
                    <details>
                      <summary class="page-head__sub" style="cursor: pointer;">查看源码</summary>
                      <pre class="hack-code-pre">${escapeHtml(t.source)}</pre>
                    </details>
                  </article>
                `
                  )
                  .join("")}
              </div>
            `
            }
          </div>
        </section>

        ${
          contest.isOrganizer || contest.isRegistered
            ? `
          <form id="form-contest-hack" class="form-section" novalidate>
            <div class="tray__head"><h2 class="tray__title">发起 Hack</h2></div>
            <div class="form-section__card">
              <div class="form-grid">
                <div class="form-field form-field--full">
                  <label for="hack-target-id">提交编号</label>
                  <input id="hack-target-id" class="field-input cell-code" type="text" value="${escapeHtml(hackForm.targetSubmissionId || "")}" placeholder="点击上方目标提交或输入提交编号…">
                </div>
                <div class="form-field form-field--full">
                  <label for="hack-input-text">反例输入数据</label>
                  <textarea id="hack-input-text" class="field-textarea cell-code" rows="4" placeholder="输入使该代码出错或超时的合法输入数据…">${escapeHtml(hackForm.hackInput || "")}</textarea>
                </div>
              </div>
              <div class="form-actions" style="margin-top: 0;">
                <button class="btn btn--primary btn--sm" type="submit" ${hackForm.busy ? "disabled" : ""}>提交反例验证</button>
              </div>
            </div>
          </form>
        `
            : ""
        }

        <div class="tray__head"><h2 class="tray__title">Hack 记录</h2></div>
        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr>
                <th>#</th>
                <th>题目</th>
                <th>发起人</th>
                <th>目标提交</th>
                <th>状态</th>
                <th>说明</th>
              </tr>
            </thead>
            <tbody>
              ${
                hacksList.length === 0
                  ? `<tr><td colspan="6">暂无 Hack 记录。</td></tr>`
                  : hacksList
                      .map(
                        (h) => `
                    <tr>
                      <td class="cell-code">#${h.id}</td>
                      <td class="cell-code">${escapeHtml(h.problem_id)}</td>
                      <td>${escapeHtml(h.hacker_id)}</td>
                      <td class="cell-code" title="${escapeHtml(h.target_submission_id)}">${escapeHtml(shortId(h.target_submission_id))} (${escapeHtml(h.target_learner_id)})</td>
                      <td>${hackBadge(h.status)}${h.appended_to_tests ? ` <span class="rule-badge verdict--ac">已加入补测集</span>` : ""}</td>
                      <td>
                        <div class="page-head__sub">${escapeHtml(h.detail || h.verdict || "—")}</div>
                        ${h.hack_input_preview ? `<code class="inline-code-pill" style="margin-top: 4px; max-width: 240px; overflow: hidden; text-overflow: ellipsis;">${escapeHtml(h.hack_input_preview)}</code>` : ""}
                      </td>
                    </tr>
                  `
                      )
                      .join("")
              }
            </tbody>
          </table>
        </div>
      </div>
    `;
  };

  const renderContestAppealsPanel = () => {
    const appealBadge = (status) => {
      if (status === "upheld") return `<span class="rule-badge verdict--ac">支持申诉</span>`;
      if (status === "rejudged") return `<span class="rule-badge verdict--partial">已触发重判</span>`;
      if (status === "rejected") return `<span class="rule-badge verdict--wa">驳回申诉</span>`;
      return `<span class="rule-badge verdict--upsolve">待仲裁</span>`;
    };
    return `
      <div class="clar-stack">
        ${appealForm.error ? renderApiBanner(appealForm.error, "error") : ""}
        ${
          !viewer.isTeacher && contest.isRegistered
            ? contest.status !== "ended"
              ? renderStatePanel({ title: "成绩申诉", description: "赛后方可提交成绩申诉。" })
              : `
            <form id="form-contest-appeal" class="form-section" novalidate>
              <div class="tray__head"><h2 class="tray__title">发起成绩申诉</h2></div>
              <div class="form-section__card">
                <div class="form-grid">
                  <div class="form-field form-field--full">
                    <label for="ca-sub-id">选择要申诉的提交</label>
                    <select id="ca-sub-id" class="field-select">
                      <option value="">请选择竞赛提交…</option>
                      ${mySubs.map((s) => `<option value="${escapeHtml(s.id)}" ${appealForm.submissionId === s.id ? "selected" : ""}>${escapeHtml(s.problemId)} · ${escapeHtml(shortId(s.id))} (${escapeHtml(s.verdict)})</option>`).join("")}
                    </select>
                  </div>
                  <div class="form-field form-field--full">
                    <label for="ca-reason">申诉理由</label>
                    <textarea id="ca-reason" class="field-textarea" rows="3" placeholder="请清晰说明测试点、时限或判题异议原因…">${escapeHtml(appealForm.reason || "")}</textarea>
                  </div>
                </div>
                <div class="form-actions" style="margin-top: 0;">
                  <button class="btn btn--primary btn--sm" type="submit" ${appealForm.busy ? "disabled" : ""}>提交申诉</button>
                </div>
              </div>
            </form>
          `
            : ""
        }

        <div class="tray__head"><h2 class="tray__title">${contest.isOrganizer ? "裁判仲裁队列" : "我的申诉记录"}</h2></div>
        ${
          appealsList.length === 0
            ? renderStatePanel({ title: "暂无竞赛申诉记录。", description: "赛后提交的仲裁申诉与裁判裁决将留痕展示在此处。" })
            : appealsList
                .map(
                  (a) => `
              <article class="clar-card">
                <div class="clar-card__head">
                  <div style="display: inline-flex; flex-wrap: wrap; align-items: center; gap: 6px;">
                    ${appealBadge(a.status)}
                    <code class="inline-code-pill">${escapeHtml(a.problem_id)}</code>
                    <span class="cell-code">${escapeHtml(shortId(a.submission_id))}</span>
                    <span>${escapeHtml(a.appellant_id)}</span>
                    <span class="inline-code-pill">${escapeHtml(formatLangLabel(a.language))}</span>
                    ${a.submission_result ? renderVerdictBadge(API.mapBackendVerdict(a.submission_result, a.score_basis_points)) : ""}
                  </div>
                  <span class="cell-code">${escapeHtml(API.formatUnixTime(a.created_at, { includeYear: false, includeSeconds: true }))}</span>
                </div>
                <div style="font-size: var(--text-sm); white-space: pre-wrap;">${escapeHtml(a.reason)}</div>
                ${
                  a.submission_source
                    ? `<details><summary class="page-head__sub" style="cursor: pointer;">查看源码</summary><pre class="hack-code-pre">${escapeHtml(a.submission_source)}</pre></details>`
                    : ""
                }
                ${
                  a.status !== "open"
                    ? `<div class="clar-card__answer"><strong>仲裁说明（${escapeHtml(a.judge_id || "裁判")}${a.rejudge_triggered ? " · 已触发重判" : ""}）：</strong>${escapeHtml(a.ruling_note)}</div>`
                    : contest.isOrganizer
                    ? `
                  <form class="contest-appeal-resolve-form" data-resolve-contest-appeal="${a.id}" data-contest-id="${escapeHtml(contest.id)}" style="display: flex; flex-direction: column; gap: 8px; padding-top: 6px;">
                    <input class="field-input" type="text" name="ruling_note" placeholder="输入裁判仲裁意见…" required>
                    <div style="display: flex; flex-wrap: wrap; align-items: center; gap: 8px; justify-content: space-between;">
                      <label class="check-row" style="font-size: var(--text-xs);">
                        <input type="checkbox" name="trigger_rejudge"> <span>同时触发该提交重判</span>
                      </label>
                      <div style="display: inline-flex; gap: 6px;">
                        <button class="btn btn--sm btn--primary" type="submit" data-decision="upheld">维持并支持</button>
                        <button class="btn btn--sm" type="submit" data-decision="rejudged">重判结案</button>
                        <button class="btn btn--sm" type="submit" data-decision="rejected">驳回</button>
                      </div>
                    </div>
                  </form>
                `
                    : ""
                }
              </article>
            `
                )
                .join("")
        }
      </div>
    `;
  };

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>${escapeHtml(contest.title && contest.title !== contest.id ? `${contest.id} ${contest.title}` : contest.id)}</h1>
        <p class="page-head__sub">${escapeHtml(contest.format)}${contest.teamSizeMax > 1 ? ` · 团队赛（≤${contest.teamSizeMax}人）` : ""}${contest.allowHacks ? " · Hack 互测" : ""}${contest.freezeAt ? ` · 封榜 ${escapeHtml(String(contest.freezeTime).slice(11, 16))}` : ""}</p>
      </div>
      <div class="page-head__actions">
        <button class="btn" type="button" data-nav="contests">竞赛列表</button>
        ${
          contest.status === "ended" && viewer.canSubmit && !viewer.isTeacher
            ? `<button class="btn btn--primary" type="button" id="btn-start-virtual" data-action="start-virtual-contest" data-contest-id="${escapeHtml(contest.id)}" ${state.live.virtualBusy ? "disabled" : ""}>${state.live.virtualBusy ? "启动中…" : vc ? "重新虚拟参赛" : "虚拟参赛"}</button>`
            : ""
        }
        ${
          contest.isOrganizer && contest.canUnfreeze
            ? `<button class="btn btn--primary" type="button" data-action="unfreeze-contest" data-contest-id="${escapeHtml(contest.id)}">${contest.format === "OI" ? "统一公布成绩" : "解除封榜"}</button>`
            : contest.isOrganizer && contest.frozen
            ? `<button class="btn" type="button" disabled title="比赛结束后方可解除封榜">封榜中（赛后可解封）</button>`
            : ""
        }
        ${
          contest.isOrganizer && contest.status === "ended"
            ? `<button class="btn" type="button" data-action="rejudge-contest" data-contest-id="${escapeHtml(contest.id)}" ${state.live.contestRejudgeBusy ? "disabled" : ""}>${state.live.contestRejudgeBusy ? "补测触发中…" : "全赛场补测 (System Test)"}</button>`
            : ""
        }
        ${
          contest.registrationOpen && contest.registrationEligible && !contest.isRegistered
            ? `<button class="btn btn--primary" type="button" data-register-contest="${escapeHtml(contest.id)}">报名</button>`
            : ""
        }
      </div>
    </header>

    ${renderApiBanner(state.live.contestRoomError)}
    ${state.live.contestRoomNotice ? renderApiBanner(state.live.contestRoomNotice, "ok") : ""}

    <div class="scope-bar" role="region" aria-label="赛事信息">
      <div class="scope-field">
        <label>状态</label>
        <div class="scope-value">
          ${renderContestStatusBadge(contest.status, contest.statusLabel)}
          ${
            contest.status === "running" || contest.status === "frozen" || contest.status === "upcoming"
              ? `<span class="contest-countdown" data-countdown-starts="${contest.startsAt || 0}" data-countdown-ends="${contest.endsAt || 0}" data-countdown-freeze="${contest.freezeAt || 0}">计算中…</span>`
              : ""
          }
        </div>
      </div>
      <div class="scope-field">
        <label>比赛时间</label>
        <div class="scope-value"><span class="cell-code">${escapeHtml(formatTimeRange(contest.startTime, contest.endTime, { includeYear: true }))}</span></div>
      </div>
      <div class="scope-field">
        <label>赛制</label>
        <div class="scope-value"><span class="cell-code">${escapeHtml(contest.format)}</span></div>
      </div>
    </div>

    ${
      vc
        ? `
      <div class="virtual-banner" role="status" aria-live="polite">
        <div class="virtual-banner__meta">
          <span class="rule-badge ${vc.active ? "verdict--ac" : "verdict--none"}">${vc.active ? "虚拟参赛进行中" : "虚拟参赛已结束"}</span>
          ${vc.active ? `<span class="contest-countdown" data-countdown-starts="${vc.started_at}" data-countdown-ends="${vc.ends_at}" data-countdown-freeze="0">计算中…</span>` : ""}
          <span>过题 <strong class="cell-code">${vc.solved}</strong></span>
          <span>罚时 <strong class="cell-code">${vc.penalty_minutes}m</strong></span>
          ${vc.virtual_rank != null ? `<span>模拟名次 <strong class="cell-code">#${vc.virtual_rank}</strong></span>` : ""}
        </div>
        <span class="page-head__sub">虚拟提交仅用于个人练习，不计入正式榜单与 Elo 结算。</span>
      </div>
    `
        : ""
    }

    <div class="tablist" role="tablist" aria-label="比赛内视图">
      <button class="tab" type="button" role="tab" aria-selected="${state.contestTab === "problems"}" data-ctab="problems">赛题 <span class="tab__count">${probs.length}</span></button>
      <button class="tab" type="button" role="tab" aria-selected="${state.contestTab === "scoreboard"}" data-ctab="scoreboard">${sb?.hidden ? "榜单（OI 待公布）" : sb?.frozen ? "榜单（封榜中）" : "榜单"} <span class="tab__count">${rows.length}</span></button>
      ${
        contest.teamSizeMax > 1
          ? `<button class="tab" type="button" role="tab" aria-selected="${state.contestTab === "teams"}" data-ctab="teams">团队 <span class="tab__count">${(teamsData?.teams || []).length}</span></button>`
          : ""
      }
      ${
        contest.status === "ended"
          ? `<button class="tab" type="button" role="tab" aria-selected="${state.contestTab === "replay"}" data-ctab="replay">榜单回放</button>`
          : ""
      }
      ${
        contest.allowHacks
          ? `<button class="tab" type="button" role="tab" aria-selected="${state.contestTab === "hacks"}" data-ctab="hacks">Hack 互测 <span class="tab__count">${hacksList.length}</span></button>`
          : ""
      }
      ${
        contest.isOrganizer || contest.isRegistered
          ? `<button class="tab" type="button" role="tab" aria-selected="${state.contestTab === "appeals"}" data-ctab="appeals">成绩申诉 <span class="tab__count">${appealsList.length}</span></button>`
          : ""
      }
      <button class="tab" type="button" role="tab" aria-selected="${state.contestTab === "clarifications"}" data-ctab="clarifications">公告与答疑 <span class="tab__count">${clarList.length}</span></button>
      <button class="tab" type="button" role="tab" aria-selected="${state.contestTab === "submissions"}" data-ctab="submissions">我的提交 <span class="tab__count">${mySubs.length}</span></button>
      ${
        contest.isOrganizer
          ? `<button class="tab" type="button" role="tab" aria-selected="${state.contestTab === "invitations"}" data-ctab="invitations">受邀确认 <span class="tab__count">${state.live.contestInvitations.length}</span></button>
             <button class="tab" type="button" role="tab" aria-selected="${state.contestTab === "plagiarism"}" data-ctab="plagiarism">代码查重</button>`
          : ""
      }
    </div>

    ${
      state.contestTab === "teams"
        ? renderContestTeamsPanel()
        : state.contestTab === "replay"
        ? renderContestReplayPanel()
        : state.contestTab === "hacks"
        ? renderContestHacksPanel()
        : state.contestTab === "appeals"
        ? renderContestAppealsPanel()
        : state.contestTab === "plagiarism" && contest.isOrganizer
        ? renderPlagiarismPanelHtml(state, {
            scopeKind: "contest",
            contestId: contest.id,
            problems: probs.map((p) => ({ problemId: p.problemId, label: `${p.letter}. ${p.problemId}` })),
            title: "赛题代码两两查重（AST 结构比对）",
          })
        : state.contestTab === "invitations" && contest.isOrganizer
        ? `
      ${renderApiBanner(state.live.invitationsError)}
      <div class="table-wrap">
        <table class="data-table">
          <thead>
            <tr>
              <th>待确认账号</th>
              <th>状态</th>
              <th class="num">操作</th>
            </tr>
          </thead>
          <tbody>
            ${
              state.live.contestInvitations.length === 0
                ? `<tr><td colspan="3">当前暂无待确认的受邀选手。</td></tr>`
                : state.live.contestInvitations
                    .map(
                      (learnerId) => `
                  <tr>
                    <td class="cell-code">${escapeHtml(learnerId)}</td>
                    <td><span class="rule-badge verdict--partial">待确认</span></td>
                    <td class="num"><button class="btn btn--sm btn--primary" type="button" data-confirm-invitation="${escapeHtml(learnerId)}" data-contest-id="${escapeHtml(contest.id)}">确认资格</button></td>
                  </tr>
                `
                    )
                    .join("")
            }
          </tbody>
        </table>
      </div>
    `
        : state.contestTab === "clarifications"
        ? `
      <div class="clar-stack" aria-label="赛中公告与答疑">
        ${
          contest.isOrganizer || contest.isRegistered
            ? `
          <form id="form-contest-clar" class="form-section" novalidate>
            <div class="form-section__card">
              <div class="form-grid">
                <div class="form-field">
                  <label for="clar-problem">关联题目（可选）</label>
                  <select id="clar-problem" class="field-select">
                    <option value="">全局赛事</option>
                    ${probs.map((p) => `<option value="${escapeHtml(p.problemId)}" ${clarForm.problemId === p.problemId ? "selected" : ""}>${escapeHtml(p.letter)}. ${escapeHtml(p.problemId)}</option>`).join("")}
                  </select>
                </div>
                ${
                  contest.isOrganizer
                    ? `
                  <div class="form-field">
                    <label for="clar-type">发布方式</label>
                    <select id="clar-type" class="field-select">
                      <option value="announcement" ${clarForm.isAnnouncement !== false ? "selected" : ""}>全员赛事公告</option>
                      <option value="question" ${clarForm.isAnnouncement === false ? "selected" : ""}>普通答疑记录</option>
                    </select>
                  </div>
                `
                    : ""
                }
                <div class="form-field form-field--full">
                  <label for="clar-question">${contest.isOrganizer ? "公告或说明内容" : "向出题人提问"}</label>
                  <textarea id="clar-question" class="field-textarea" rows="3" placeholder="${contest.isOrganizer ? "输入赛中澄清或数据说明，发布后所有参赛者立即可见…" : "请清晰描述题面歧义或样例疑问…"}">${escapeHtml(clarForm.question || "")}</textarea>
                </div>
              </div>
              ${clarForm.error ? renderApiBanner(clarForm.error, "error") : ""}
              <div class="form-actions" style="margin-top: 0;">
                <button class="btn btn--primary btn--sm" type="submit" ${clarForm.busy ? "disabled" : ""}>${clarForm.busy ? "提交中…" : contest.isOrganizer ? "发布公告" : "提交提问"}</button>
              </div>
            </div>
          </form>
        `
            : ""
        }

        ${
          clarList.length === 0
            ? renderStatePanel({ title: "暂无公告与答疑", description: "开赛后赛事公告及公开答疑将显示在此处。" })
            : clarList
                .map(
                  (c) => `
              <article class="clar-card ${c.is_announcement ? "clar-card--ann" : ""}">
                <div class="clar-card__head">
                  <div style="display: inline-flex; flex-wrap: wrap; align-items: center; gap: 6px;">
                    <span class="rule-badge ${c.is_announcement ? "verdict--ac" : c.answer ? "verdict--partial" : "verdict--none"}">${c.is_announcement ? "官方公告" : c.answer ? "已回复" : "待回复"}</span>
                    ${c.problem_id ? `<code class="inline-code-pill">${escapeHtml(c.problem_id)}</code>` : ""}
                    <span>${escapeHtml(c.author_id)}</span>
                  </div>
                  <span class="cell-code">${escapeHtml(API.formatUnixTime(c.created_at, { includeYear: false, includeSeconds: true }))}</span>
                </div>
                <div style="font-size: var(--text-sm); color: var(--color-ink); white-space: pre-wrap;">${escapeHtml(c.question)}</div>
                ${
                  c.answer
                    ? `<div class="clar-card__answer"><strong>回复（${escapeHtml(c.answered_by || "组织者")} · ${c.is_public ? "公开" : "仅提问者可见"}）：</strong>${escapeHtml(c.answer)}</div>`
                    : contest.isOrganizer && !c.is_announcement
                    ? `
                  <form class="clar-reply-form" data-reply-clar="${c.id}" data-contest-id="${escapeHtml(contest.id)}" style="display: flex; flex-wrap: wrap; gap: 6px; align-items: center;">
                    <input class="field-input" type="text" name="answer" style="flex: 1; min-width: 180px;" placeholder="输入回复内容…">
                    <label style="display: inline-flex; align-items: center; gap: 4px; font-size: var(--text-xs); color: var(--color-ink-2);">
                      <input type="checkbox" name="is_public" checked> 公开答复
                    </label>
                    <button class="btn btn--sm btn--primary" type="submit">回复</button>
                  </form>
                `
                    : ""
                }
              </article>
            `
                )
                .join("")
        }
      </div>
    `
        : state.contestTab === "scoreboard"
        ? sb?.hidden
          ? renderStatePanel({
              title: "OI 赛制榜单暂未公布",
              description: "OI 赛制在比赛结束并由组织者统一公布成绩前，不对选手展示实时榜单与测试点得分。",
            })
          : rows.length === 0 && !vc
          ? renderStatePanel({ title: "暂无榜单记录", description: "开赛并产生有效提交后自动更新。" })
          : `
        <div class="toolbar" style="margin-bottom: var(--space-sm); justify-content: space-between;">
          <span class="page-head__sub">${sb?.frozen ? "当前处于封榜期，赛后解封公布完整终榜。" : "绿底带 ★ 表示该题全场首个通过（First Blood）。"}</span>
          <a class="btn btn--sm" href="${safeHref(API.getContestScoreboardCsvUrl(contest.id))}" download="contest-${escapeHtml(contest.id)}-scoreboard.csv">导出榜单 CSV</a>
        </div>
        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr>
                <th>名次</th>
                <th>选手</th>
                <th class="num">${isScoredFormat ? "总分" : "过题"}</th>
                <th class="num">${isScoredFormat ? "基点" : "罚时"}</th>
                ${probs.map((p) => `<th class="sb-cell" title="${escapeHtml(p.problemId)}">${escapeHtml(p.letter)}</th>`).join("")}
              </tr>
            </thead>
            <tbody>
              ${
                vc
                  ? `
                <tr class="is-highlighted">
                  <td class="rank-num">~#${vc.virtual_rank ?? "—"}</td>
                  <td><span>${escapeHtml(vc.learner_id)}</span> <span class="rule-badge verdict--partial">虚拟参赛</span></td>
                  <td class="num rank-num">${vc.solved ?? 0}</td>
                  <td class="num cell-code">${vc.penalty_minutes ?? 0}</td>
                  ${probs
                    .map((p) => {
                      const res = (vc.problem_results || {})[p.problemId];
                      if (!res) return `<td class="sb-cell">—</td>`;
                      if (res.solved) {
                        const tries = res.wrong_attempts > 0 ? `+${res.wrong_attempts}` : "+";
                        const mins = res.solve_minutes != null ? `${Math.max(0, res.solve_minutes)}m` : "";
                        return `<td class="sb-cell"><span class="sb-cell__badge sb-cell__badge--ac"><span>${tries}</span>${mins ? `<span class="sb-cell__sub">${mins}</span>` : ""}</span></td>`;
                      }
                      return `<td class="sb-cell"><span class="sb-cell__badge sb-cell__badge--wa">-${res.wrong_attempts || 1}</span></td>`;
                    })
                    .join("")}
                </tr>
              `
                  : ""
              }
              ${rows
                .map((r, i) => {
                  const totalScore = isScoredFormat ? API.formatBasisPoints(r.total_basis_points) : r.solved;
                  const pScores = r.problem_basis_points || {};
                  const pResults = r.problem_results || {};
                  const cellsHtml = probs
                    .map((p) => {
                      if (isScoredFormat) {
                        const bp = pScores[p.problemId];
                        if (bp == null) return `<td class="sb-cell">—</td>`;
                        const pts = API.formatBasisPoints(bp);
                        const cls = bp >= 10000 ? "sb-cell__badge--ac" : bp > 0 ? "sb-cell__badge--partial" : "sb-cell__badge--wa";
                        return `<td class="sb-cell"><span class="sb-cell__badge ${cls}">${pts}</span></td>`;
                      }
                      const res = pResults[p.problemId];
                      if (!res) return `<td class="sb-cell">—</td>`;
                      if (res.solved) {
                        const tries = res.wrong_attempts > 0 ? `+${res.wrong_attempts}` : "+";
                        const mins = res.solve_minutes != null ? `${Math.max(0, res.solve_minutes)}m` : "";
                        const fbCls = res.first_blood ? "sb-cell__badge--fb" : "sb-cell__badge--ac";
                        const fbTitle = res.first_blood ? ' title="一血（全场首个通过）"' : "";
                        return `<td class="sb-cell"><span class="sb-cell__badge ${fbCls}"${fbTitle}><span>${res.first_blood ? "★ " : ""}${tries}</span>${mins ? `<span class="sb-cell__sub">${mins}</span>` : ""}</span></td>`;
                      }
                      return `<td class="sb-cell"><span class="sb-cell__badge sb-cell__badge--wa">-${res.wrong_attempts || 1}</span></td>`;
                    })
                    .join("");
                  const entrantCell = r.team_name
                    ? `<strong>${escapeHtml(r.team_name)}</strong>${Array.isArray(r.team_members) && r.team_members.length ? `<div class="page-head__sub">${escapeHtml(r.team_members.join(", "))}</div>` : ""}`
                    : `<button class="user-link" type="button" data-open-user="${escapeHtml(r.learner_id)}">${escapeHtml(r.learner_id)}</button>`;
                  return `
                  <tr>
                    <td class="rank-num">#${r.rank ?? i + 1}</td>
                    <td>${entrantCell}</td>
                    <td class="num rank-num">${totalScore ?? 0}</td>
                    <td class="num cell-code">${isScoredFormat ? (r.total_basis_points ?? 0) : (r.penalty_minutes ?? 0)}</td>
                    ${cellsHtml}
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
                    <td class="cell-code" title="${escapeHtml(s.id)}">${escapeHtml(shortId(s.id))}</td>
                    <td><span class="cell-code">${escapeHtml(s.problemId)}</span>${ctx.getProblemTitle(s.problemId) ? `<span class="problem-title-sub">${escapeHtml(ctx.getProblemTitle(s.problemId))}</span>` : ""}</td>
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
              <th>题目</th>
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
                      (p) => {
                        const resolvedTitle = p.title && p.title !== p.problemId ? p.title : ctx.getProblemTitle(p.problemId);
                        return `
                  <tr>
                    <td class="rank-num">${escapeHtml(p.letter)}</td>
                    <td>
                      <a class="problem-link" href="${safeHref(`#view=ide&problem=${encodeURIComponent(p.problemId)}`)}" data-open-contest-problem="${escapeHtml(p.problemId)}" data-contest-letter="${escapeHtml(p.letter)}">
                        <span class="cell-code">${escapeHtml(p.problemId)}</span>${resolvedTitle ? `<span class="problem-title-sub">${escapeHtml(resolvedTitle)}</span>` : ""}
                      </a>
                    </td>
                    <td class="cell-code hide-sm">${escapeHtml(p.version)}</td>
                    <td class="num"><button class="btn btn--quiet btn--sm" type="button" data-open-contest-problem="${escapeHtml(p.problemId)}" data-contest-letter="${escapeHtml(p.letter)}">${contest.status === "ended" ? "补题" : "进入"}</button></td>
                  </tr>
                `;
                      }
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

// ─── View 6: Create Contest Form ─────────────────────────────────────────
export function renderCreateContestView(state, ctx) {
  const viewer = ctx.getViewer();
  if (!viewer.isTeacher) {
    return `
      <header class="page-head"><div class="page-head__title"><h1>新建比赛</h1></div></header>
      ${renderStatePanel({
        title: "需要教师权限",
        description: "请使用教师账号登录后创建比赛。",
        actionsHtml: `<button class="btn btn--primary" type="button" data-nav="auth">前往登录</button>`,
      })}
    `;
  }

  const f = state.contestForm;
  const availableProblems = state.live.problems;
  const selectedProblems = f.selectedProblemIds
    .map((id) => availableProblems.find((p) => p.id === id))
    .filter(Boolean);
  const classes = state.live.classes || [];

  return `
    <header class="page-head">
      <div class="page-head__title"><h1>新建比赛</h1></div>
      <div class="page-head__actions">
        <button class="btn" type="button" data-nav="contests">竞赛列表</button>
      </div>
    </header>

    <div class="form-layout">
      <form id="form-create-contest" class="form-stack" novalidate>
        <section class="form-section">
          <div class="tray__head"><h2 class="tray__title">基本信息</h2></div>
          <div class="form-section__card">
            <div class="form-grid">
              <div class="form-field form-field--full">
                <label for="cc-title">比赛名称</label>
                <input id="cc-title" class="field-input" type="text" required value="${escapeHtml(f.title)}" placeholder="输入比赛标题">
              </div>

              <div class="form-field">
                <label for="cc-format">赛制</label>
                <select id="cc-format" class="field-select">
                  <option value="ACM" ${f.format === "ACM" ? "selected" : ""}>ACM</option>
                  <option value="IOI" ${f.format === "IOI" ? "selected" : ""}>IOI</option>
                  <option value="OI" ${f.format === "OI" ? "selected" : ""}>OI（赛后公布成绩）</option>
                </select>
              </div>

              <div class="form-field">
                <label for="cc-team-size">每队人数上限</label>
                <select id="cc-team-size" class="field-select">
                  <option value="1" ${Number(f.teamSizeMax || 1) === 1 ? "selected" : ""}>个人赛（1 人）</option>
                  <option value="2" ${Number(f.teamSizeMax) === 2 ? "selected" : ""}>2 人团队赛</option>
                  <option value="3" ${Number(f.teamSizeMax) === 3 ? "selected" : ""}>3 人团队赛</option>
                  <option value="4" ${Number(f.teamSizeMax) === 4 ? "selected" : ""}>4 人团队赛</option>
                  <option value="5" ${Number(f.teamSizeMax) === 5 ? "selected" : ""}>5 人团队赛</option>
                </select>
              </div>

              <div class="form-field">
                <label for="cc-vis">报名资格</label>
                <select id="cc-vis" class="field-select">
                  <option value="open" ${f.eligibilityKind === "open" ? "selected" : ""}>公开报名</option>
                  <option value="restricted" ${f.eligibilityKind === "restricted" ? "selected" : ""}>指定范围 / 邀请名单</option>
                </select>
              </div>

              <div class="form-field">
                <label>允许 Hack 与补测</label>
                <label class="check-row">
                  <input id="cc-allow-hacks" type="checkbox" ${f.allowHacks ? "checked" : ""}>
                  <span>允许赛中/赛后提交反例并触发补测</span>
                </label>
              </div>

              ${
                f.eligibilityKind === "restricted"
                  ? `
                <div class="form-field">
                  <label for="cc-roster-class">限定班级（选填）</label>
                  <select id="cc-roster-class" class="field-select">
                    <option value="">不限班级（仅邀请名单）</option>
                    ${classes
                      .map(
                        (c) =>
                          `<option value="${escapeHtml(c.class_id)}" ${f.rosterClassId === c.class_id ? "selected" : ""}>${escapeHtml(`${c.academic_year} ${c.grade}年级 ${c.label}`)}</option>`
                      )
                      .join("")}
                  </select>
                </div>
                <div class="form-field">
                  <label for="cc-invited">受邀学生账号（逗号分隔，选填）</label>
                  <input id="cc-invited" class="field-input" type="text" value="${escapeHtml(f.invitedStudents)}" placeholder="如 student-1, student-2">
                </div>
              `
                  : ""
              }

              <div class="form-field">
                <label for="cc-start">开始时间</label>
                <input id="cc-start" class="field-input" type="text" value="${escapeHtml(f.startTime)}" placeholder="YYYY-MM-DD HH:MM">
              </div>
              <div class="form-field">
                <label for="cc-freeze">封榜时间（选填）</label>
                <input id="cc-freeze" class="field-input" type="text" value="${escapeHtml(f.freezeTime)}" placeholder="YYYY-MM-DD HH:MM">
              </div>
              <div class="form-field">
                <label for="cc-end">结束时间</label>
                <input id="cc-end" class="field-input" type="text" value="${escapeHtml(f.endTime)}" placeholder="YYYY-MM-DD HH:MM">
              </div>
              <div class="form-field">
                <label>旁观榜单</label>
                <label class="check-row">
                  <input id="cc-spectator" type="checkbox" ${f.spectatorScoreboard ? "checked" : ""}>
                  <span>允许未报名账号查看榜单</span>
                </label>
              </div>
              <div class="form-field">
                <label>赛后自动解封 / 公布成绩</label>
                <label class="check-row">
                  <input id="cc-auto-unfreeze" type="checkbox" ${f.autoUnfreeze !== false ? "checked" : ""}>
                  <span>比赛结束后由后台调度器自动解封榜单或公布 OI 成绩</span>
                </label>
              </div>
            </div>
          </div>
        </section>

        <section class="form-section">
          <div class="tray__head"><h2 class="tray__title">选择赛题</h2></div>
          <div class="form-section__card">
            ${
              availableProblems.length === 0
                ? `<p class="page-head__sub">暂无可选题目，请先发布题目。</p>`
                : `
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
                            ${checked ? `<span class="picker-letter">${letter}</span>` : ""}
                            <span class="cell-code">${escapeHtml(p.id)}</span>
                            <span class="picker-title">${escapeHtml(p.title)}</span>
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
            `
            }
          </div>
        </section>

        ${f.error ? renderApiBanner(f.error, "error") : ""}
        ${f.createdId ? renderApiBanner(`已发布比赛 ${f.createdId}。`, "ok") : ""}

        <div class="form-actions">
          <button class="btn btn--primary" type="submit">发布比赛</button>
          ${f.createdId ? `<button class="btn" type="button" data-open-contest="${escapeHtml(f.createdId)}">进入赛场</button>` : ""}
        </div>
      </form>

      <aside class="insight-panel" aria-label="赛题编排预览">
        <div class="tray__head"><h2 class="tray__title">赛题顺序 (${selectedProblems.length})</h2></div>
        <div class="insight-panel__inner">
          ${
            selectedProblems.length === 0
              ? `<p class="page-head__sub">请至少勾选 1 道题目。</p>`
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
        </div>
      </aside>
    </div>
  `;
}

// ─── View 7: Create Assignment Form ──────────────────────────────────────
export function renderCreateAssignmentView(state, ctx) {
  const viewer = ctx.getViewer();
  if (!viewer.isTeacher) {
    return `
      <header class="page-head"><div class="page-head__title"><h1>新建作业</h1></div></header>
      ${renderStatePanel({
        title: "需要教师权限",
        description: "请使用任课教师账号登录后发布班级作业。",
        actionsHtml: `<button class="btn btn--primary" type="button" data-nav="auth">前往登录</button>`,
      })}
    `;
  }

  const f = state.assignmentForm;
  const availableProblems = state.live.problems || [];
  const availableClasses = (state.live.classes || []).map((c) => ({
    id: c.class_id,
    label: `${c.academic_year || ""} ${c.grade ? `${c.grade}年级` : ""} ${c.label || c.class_id}`.trim(),
  }));
  if (availableClasses.length > 0 && !availableClasses.some((c) => c.id === f.classroomId)) {
    f.classroomId = availableClasses[0].id;
  }
  const selectedProblems = f.selectedProblemIds
    .map((id) => availableProblems.find((p) => p.id === id))
    .filter(Boolean);

  const caSearch = (state.caProbSearch || "").trim().toLowerCase();
  const caDiff = state.caProbDiff || "all";
  const hardSet = new Set(["advanced", "challenge", "elite", "extreme"]);
  const filteredProblems = availableProblems.filter((p) => {
    if (caDiff !== "all") {
      if (caDiff === "hard") {
        if (!hardSet.has(p.difficulty)) return false;
      } else if (p.difficulty !== caDiff) {
        return false;
      }
    }
    if (!caSearch) return true;
    return (
      String(p.id || "").toLowerCase().includes(caSearch) ||
      String(p.title || "").toLowerCase().includes(caSearch) ||
      (p.tags || []).some((t) => String(t).toLowerCase().includes(caSearch))
    );
  });

  const tagMap = new Map();
  for (const p of selectedProblems) {
    for (const t of new Set(p.tags || [])) {
      tagMap.set(t, (tagMap.get(t) || 0) + 1);
    }
  }
  const tagRows = Array.from(tagMap.entries())
    .map(([tag, count]) => ({ tag, count }))
    .sort((a, b) => b.count - a.count);
  const currentClassObj = availableClasses.find((c) => c.id === f.classroomId);

  return `
    <header class="hw-topbar" aria-label="新建作业顶部栏">
      <div class="hw-topbar__inner">
        <div class="hw-topbar__left">
          <h1 class="hw-topbar__title">新建作业</h1>
          <span class="cell-code page-head__sub">已选 ${selectedProblems.length} 题 · 满分 ${selectedProblems.length * 100} 分</span>
        </div>
        <div class="hw-topbar__right">
          <button class="btn btn--sm" type="button" data-nav="classroom">返回班级作业</button>
        </div>
      </div>
    </header>

    <div class="form-layout">
      <form id="form-create-assignment" class="form-stack" novalidate>
        <section class="form-section">
          <div class="tray__head"><h2 class="tray__title">作业配置</h2></div>
          <div class="form-section__card">
            <div class="form-grid">
              <div class="form-field">
                <label for="ca-class">目标班级</label>
                <select id="ca-class" class="field-select">
                  ${
                    availableClasses.length === 0
                      ? `<option value="">暂无任课班级</option>`
                      : availableClasses
                          .map((c) => `<option value="${escapeHtml(c.id)}" ${f.classroomId === c.id ? "selected" : ""}>${escapeHtml(c.label)}</option>`)
                          .join("")
                  }
                </select>
              </div>

              <div class="form-field">
                <label for="ca-deadline">截止时间</label>
                <input id="ca-deadline" class="field-input" type="text" value="${escapeHtml(f.deadline)}" placeholder="YYYY-MM-DD HH:MM">
                <div class="ca-preset-row">
                  <button class="home-seg-pill" type="button" data-ca-deadline-preset="1">明天 23:59</button>
                  <button class="home-seg-pill" type="button" data-ca-deadline-preset="3">3 天后</button>
                  <button class="home-seg-pill" type="button" data-ca-deadline-preset="7">7 天后</button>
                </div>
              </div>

              <div class="form-field form-field--full">
                <label for="ca-title">作业标题</label>
                <input id="ca-title" class="field-input" type="text" required value="${escapeHtml(f.title)}" placeholder="例如：第 4 周 动态规划与贪心训练">
              </div>

              <div class="form-field">
                <label>补交规则</label>
                <label class="check-row">
                  <input id="ca-upsolve" type="checkbox" ${f.allowUpsolving ? "checked" : ""}>
                  <span>允许截止后补交</span>
                </label>
              </div>

              <div class="form-field">
                <fieldset class="tier-fieldset">
                  <legend>目标分层（不选面向全班）</legend>
                  <div class="tier-check-group">
                    ${[
                      ["foundation", "基础层"],
                      ["standard", "标准层"],
                      ["advanced", "提高层"],
                    ]
                      .map(
                        ([key, label]) => `
                      <label class="check-row">
                        <input type="checkbox" data-pick-target-tier="${key}" ${(f.targetTiers || []).includes(key) ? "checked" : ""}>
                        <span>${label}</span>
                      </label>
                    `
                      )
                      .join("")}
                  </div>
                </fieldset>
              </div>
            </div>
          </div>
        </section>

        <section class="form-section">
          <div class="tray__head">
            <h2 class="tray__title">选择题目 (${selectedProblems.length})</h2>
            <span class="cell-code page-head__sub">显示 ${filteredProblems.length} / ${availableProblems.length}</span>
          </div>
          <div class="form-section__card">
            ${
              selectedProblems.length > 0
                ? `
              <div class="ca-selected-chips" aria-label="已选题目顺序">
                ${selectedProblems
                  .map(
                    (p, idx) => `
                  <span class="ca-selected-chip">
                    <span class="cell-code">#${idx + 1} ${escapeHtml(p.id)}</span>
                    <span>${escapeHtml(p.title)}</span>
                    <button type="button" data-remove-ca-problem="${escapeHtml(p.id)}" aria-label="移除 ${escapeHtml(p.id)}">×</button>
                  </span>
                `
                  )
                  .join("")}
              </div>
            `
                : ""
            }
            <div class="hw-filter-bar" style="margin-bottom: 10px;">
              <input id="ca-prob-search" class="field-input hw-search-input" type="search" value="${escapeHtml(state.caProbSearch || "")}" placeholder="筛选题号 / 标题 / 标签…">
              <div class="home-seg-pills" role="group" aria-label="按难度筛选题目">
                ${[
                  ["all", "全部"],
                  ["introductory", "入门"],
                  ["basic", "基础"],
                  ["intermediate", "进阶"],
                  ["hard", "提高+"],
                ]
                  .map(
                    ([k, lbl]) =>
                      `<button class="home-seg-pill" type="button" aria-pressed="${caDiff === k}" data-ca-diff="${k}">${lbl}</button>`
                  )
                  .join("")}
              </div>
            </div>
            ${
              filteredProblems.length === 0
                ? `<p class="page-head__sub">当前筛选下暂无可选题目。</p>`
                : `
              <div class="picker-list">
                ${filteredProblems
                  .map((p) => {
                    const checked = f.selectedProblemIds.includes(p.id);
                    return `
                      <div class="picker-item ${checked ? "is-picked" : ""}">
                        <div class="picker-item__left">
                          <label class="check-row">
                            <input type="checkbox" data-pick-assignment-problem="${escapeHtml(p.id)}" ${checked ? "checked" : ""}>
                            <span class="cell-code">${escapeHtml(p.id)}</span>
                            <span class="picker-title">${escapeHtml(p.title)}</span>
                          </label>
                        </div>
                        <div class="picker-item__right">
                          ${(p.tags || []).length > 0 ? `<span class="tag-chip hide-sm">${escapeHtml(p.tags.slice(0, 2).join(" / "))}</span>` : ""}
                          <span class="picker-diff-slot">${renderDifficultyBadge(p.difficulty)}</span>
                        </div>
                      </div>
                    `;
                  })
                  .join("")}
              </div>
            `
            }
          </div>
        </section>

        ${f.error ? renderApiBanner(f.error, "error") : ""}
        ${f.createdId ? renderApiBanner(`已创建作业 ${f.createdId}。`, "ok") : ""}

        <div class="form-actions">
          <button class="btn btn--primary" type="submit">发布作业</button>
          <button class="btn" type="button" data-action="save-hw-draft">保存草稿</button>
          ${
            f.createdId
              ? `<button class="btn" type="button" data-open-assignment="${escapeHtml(f.createdId)}" data-open-class="${escapeHtml(f.classroomId)}">查看核分</button>`
              : ""
          }
        </div>
      </form>

      <aside class="insight-panel" aria-label="作业预览与标签分布">
        <div class="tray__head"><h2 class="tray__title">作业预览</h2></div>
        <div class="insight-panel__inner">
          <dl class="home-spec-list" style="margin-bottom: 12px;">
            <div><dt>目标班级</dt><dd>${escapeHtml(currentClassObj?.label || "—")}</dd></div>
            <div><dt>截止时间</dt><dd class="cell-code">${escapeHtml(f.deadline || "未设置")}</dd></div>
            <div><dt>截止后补交</dt><dd>${f.allowUpsolving ? "允许" : "禁止"}</dd></div>
            <div><dt>面向对象</dt><dd>${(f.targetTiers || []).length > 0 ? (f.targetTiers || []).map((t) => renderTierBadge(t)).join(" ") : "全班"}</dd></div>
            <div><dt>题目 / 满分</dt><dd class="cell-code">${selectedProblems.length} 题 · ${selectedProblems.length * 100} 分</dd></div>
          </dl>
          <h3 style="margin: 0 0 8px; font-size: var(--text-xs); color: var(--color-muted);">标签覆盖</h3>
          ${
            tagRows.length === 0
              ? `<p class="page-head__sub">勾选题目后显示标签覆盖分布。</p>`
              : `
            <div class="table-wrap">
              <table class="data-table">
                <thead>
                  <tr>
                    <th>标签</th>
                    <th class="num">题数</th>
                    <th class="num">占比</th>
                  </tr>
                </thead>
                <tbody>
                  ${tagRows
                    .map((r) => {
                      const pct = Math.round((r.count / Math.max(selectedProblems.length, 1)) * 100);
                      return `
                    <tr>
                      <td>${escapeHtml(r.tag)}</td>
                      <td class="num">${r.count}</td>
                      <td class="num cell-code">${pct}%</td>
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
      </aside>
    </div>
  `;
}

// ─── View 8: Teacher Problem Authoring ───────────────────────────────────
export function renderCreateProblemView(state, ctx) {
  const viewer = ctx.getViewer();
  if (!viewer.isTeacher) {
    return `
      <header class="page-head"><div class="page-head__title"><h1>出题与版本管理</h1></div></header>
      ${renderStatePanel({
        title: "需要教师权限",
        description: "请使用教师账号登录后访问出题与查重工作台。",
        actionsHtml: `<button class="btn btn--primary" type="button" data-nav="auth">前往登录</button>`,
      })}
    `;
  }

  const f = state.problemForm;
  const tab = state.problemAuthorTab;
  const teacherProbs = state.live.teacherProblems;
  const selectedPid = state.authorSelectedPid || teacherProbs[0] || "";
  const revisions = selectedPid ? (state.live.revisionsByProblem[selectedPid] || []) : [];
  const sim = state.authorSim;
  const simStatusMap = {
    structural_candidate: { label: "结构高度疑似", cls: "verdict--wa" },
    weak_evidence: { label: "弱结构证据", cls: "verdict--partial" },
    insufficient_evidence: { label: "证据不足", cls: "verdict--none" },
  };
  const simSt = sim.result ? (simStatusMap[sim.result.status] || { label: sim.result.status || "—", cls: "verdict--none" }) : null;
  const best = sim.result?.best_match || null;

  return `
    <header class="page-head">
      <div class="page-head__title"><h1>出题与版本管理</h1></div>
      <div class="page-head__actions">
        <button class="btn" type="button" data-open-api-keys="1">API 密钥</button>
        <button class="btn" type="button" data-nav="problems">公开题库</button>
      </div>
    </header>

    <div class="tablist" role="tablist" aria-label="教师出题功能切换">
      <button class="tab" type="button" role="tab" aria-selected="${tab === "revisions"}" data-author-tab="revisions">我的题目 <span class="tab__count">${teacherProbs.length}</span></button>
      <button class="tab" type="button" role="tab" aria-selected="${tab === "draft"}" data-author-tab="draft">编辑草稿</button>
      <button class="tab" type="button" role="tab" aria-selected="${tab === "import"}" data-author-tab="import">快捷导入 <span class="tab__count">${state.problemImport.queue.length}</span></button>
      <button class="tab" type="button" role="tab" aria-selected="${tab === "similarity"}" data-author-tab="similarity">参考解与查重</button>
    </div>

    ${renderApiBanner(state.live.authorError)}
    ${state.live.authorNotice ? renderApiBanner(state.live.authorNotice, "ok") : ""}

    ${
      tab === "revisions"
        ? `
      <div class="split-panel-layout">
        <aside class="split-panel-side" aria-label="我的题目列表">
          <div class="tray__head"><h2 class="tray__title">已创建题目</h2></div>
          <div class="split-panel-side__inner">
            ${
              teacherProbs.length === 0
                ? `<p class="page-head__sub">暂无题目，可在「编辑草稿」或「快捷导入」中创建。</p>`
                : `
              <div class="list-nav">
                ${teacherProbs
                  .map(
                    (pid) => `
                  <button class="list-nav-item" type="button" data-select-author-pid="${escapeHtml(pid)}" aria-current="${selectedPid === pid ? "true" : "false"}">
                    <span class="cell-code">${escapeHtml(pid)}</span>
                  </button>
                `
                  )
                  .join("")}
              </div>
            `
            }
          </div>
        </aside>

        <section class="split-panel-main" aria-label="版本列表">
          <div class="ai-action-row">
            <div style="display: flex; align-items: center; gap: 8px;">
              <h2>版本列表</h2>
              ${selectedPid ? `<code class="inline-code-pill">${escapeHtml(selectedPid)}</code>` : ""}
            </div>
            <div class="ai-action-row__controls">
              <label for="author-pub-vis" class="visually-hidden">目标可见性</label>
              <select id="author-pub-vis" class="field-select">
                <option value="public_now" ${state.authorPubVisibility === "public_now" ? "selected" : ""}>立即公开</option>
                <option value="scoped" ${state.authorPubVisibility === "scoped" ? "selected" : ""}>仅授权范围</option>
                <option value="public_at" ${state.authorPubVisibility === "public_at" ? "selected" : ""}>定时公开</option>
              </select>
              ${
                state.authorPubVisibility === "public_at"
                  ? `<input id="author-pub-at" class="field-input" type="text" value="${escapeHtml(state.authorPubAt)}" placeholder="YYYY-MM-DD HH:MM" aria-label="定时公开时间">`
                  : ""
              }
            </div>
          </div>

          <div class="table-wrap">
            <table class="data-table">
              <thead>
                <tr>
                  <th>版本与标题</th>
                  <th>状态</th>
                  <th class="hide-sm">公开时间</th>
                  <th class="num">操作</th>
                </tr>
              </thead>
              <tbody>
                ${
                  revisions.length === 0
                    ? `<tr><td colspan="4">暂无版本记录。</td></tr>`
                    : revisions
                        .map(
                          (r) => `
                      <tr>
                        <td>
                          <span class="cell-code">${escapeHtml(r.revision)}</span>
                          <span class="problem-title-sub">${escapeHtml(r.title || selectedPid)}</span>
                        </td>
                        <td><span class="rule-badge ${r.published ? "verdict--ac" : "verdict--partial"}">${r.published ? "已发布" : "草稿"}</span></td>
                        <td class="cell-code hide-sm">${r.public_at ? API.formatUnixTime(r.public_at) : "—"}</td>
                        <td class="num">
                          <span class="action-group-nowrap">
                            <button class="btn btn--quiet btn--sm" type="button" data-load-author-rev="${escapeHtml(r.revision)}" data-author-pid="${escapeHtml(selectedPid)}" data-is-published="${r.published ? "1" : "0"}">载入</button>
                            <button class="btn btn--quiet btn--sm" type="button" data-export-author-rev="${escapeHtml(r.revision)}" data-author-pid="${escapeHtml(selectedPid)}" data-is-published="${r.published ? "1" : "0"}">导出</button>
                            ${r.published ? `<button class="btn btn--sm" type="button" data-update-pub="${escapeHtml(r.revision)}" data-author-pid="${escapeHtml(selectedPid)}">更新可见性</button>` : ""}
                          </span>
                        </td>
                      </tr>
                    `
                        )
                        .join("")
                }
              </tbody>
            </table>
          </div>

          ${
            selectedPid
              ? (() => {
                  const tv = state.live.teacherVariants && state.live.teacherVariants.source_problem_id === selectedPid
                    ? state.live.teacherVariants
                    : null;
                  return `
                <section class="tray" style="margin-top: var(--space-md);" aria-label="同知识点变式生成">
                  <div class="tray__head">
                    <div>
                      <h2 class="tray__title">同知识点变式生成</h2>
                      <p class="page-head__sub">基于原题匹配题库同知识点变式，配置 AI 时可一键生成未发布变式草稿供审核。</p>
                    </div>
                    <div style="display: inline-flex; gap: 6px; flex-wrap: wrap;">
                      <button class="btn btn--sm" type="button" data-action="teacher-variants-catalog" data-problem-id="${escapeHtml(selectedPid)}" ${state.live.teacherVariantsBusy ? "disabled" : ""}>检索变式题</button>
                      <button class="btn btn--primary btn--sm" type="button" data-action="teacher-variants-ai" data-problem-id="${escapeHtml(selectedPid)}" ${state.live.teacherVariantsBusy ? "disabled" : ""}>${state.live.teacherVariantsBusy ? "生成中…" : "AI 生成变式草稿"}</button>
                    </div>
                  </div>
                  <div class="tray__card">
                    ${state.live.teacherVariantsError ? renderApiBanner(state.live.teacherVariantsError, "error") : ""}
                    ${state.live.teacherVariantsNotice ? renderApiBanner(state.live.teacherVariantsNotice, "ok") : ""}
                    ${
                      tv
                        ? `
                      ${
                        (tv.generated_drafts || []).length > 0
                          ? `
                        <div class="clar-stack" style="margin-bottom: var(--space-sm);">
                          ${tv.generated_drafts
                            .map(
                              (gd) => `
                            <article class="clar-card clar-card--ann">
                              <div class="clar-card__head">
                                <div>
                                  <span class="rule-badge verdict--ac">${gd.saved_to_drafts ? "已保存草稿" : "草稿预览"}</span>
                                  <code class="inline-code-pill">${escapeHtml(gd.problem_id)}</code>
                                  <strong>${escapeHtml(gd.draft?.title || gd.problem_id)}</strong>
                                </div>
                                ${gd.saved_to_drafts ? `<button class="btn btn--sm" type="button" data-load-author-rev="v1" data-author-pid="${escapeHtml(gd.problem_id)}" data-is-published="0">载入</button>` : ""}
                              </div>
                            </article>
                          `
                            )
                            .join("")}
                        </div>
                      `
                          : ""
                      }
                      ${
                        (tv.catalog_variants || []).length === 0
                          ? `<p class="page-head__sub">暂无同知识点变式题。</p>`
                          : `
                        <div class="rec-grid">
                          ${tv.catalog_variants
                            .map(
                              (v) => `
                            <article class="rec-card">
                              <div class="rec-card__head">
                                <span class="cell-code">${escapeHtml(v.problem_id)}</span>
                                ${renderDifficultyBadge(v.difficulty)}
                              </div>
                              <strong>${escapeHtml(v.title)}</strong>
                              <div class="rec-card__reason">${escapeHtml(v.reason)}</div>
                            </article>
                          `
                            )
                            .join("")}
                        </div>
                      `
                      }
                    `
                        : `<p class="page-head__sub">点击「检索变式题」查看同专题题库变式，或点击「AI 生成变式草稿」直接起草新题。</p>`
                    }
                  </div>
                </section>
              `;
                })()
              : ""
          }
        </section>
      </div>
    `
        : tab === "import"
        ? renderProblemImportTab(state)
        : tab === "similarity"
        ? renderSimilarityTab(state, sim, simSt, best)
        : renderProblemDraftTab(state, f, teacherProbs)
    }
  `;
}

function renderProblemImportTab(state) {
  const imp = state.problemImport;
  const selectedCount = imp.queue.filter((q) => q.selected && !q.item.oversize).length;
  const statusLabels = {
    pending: { text: "待导入", cls: "verdict--none" },
    importing: { text: "导入中", cls: "verdict--partial" },
    saved: { text: "已保存", cls: "verdict--ac" },
    published: { text: "已发布", cls: "verdict--ac" },
    error: { text: "失败", cls: "verdict--wa" },
  };
  return `
    ${renderApiBanner(imp.error)}
    ${imp.notice ? renderApiBanner(imp.notice, "ok") : ""}

    <div class="import-grid">
      <div class="dropzone" id="import-dropzone" role="region" aria-label="题包文件拖放区">
        <div class="dropzone__inner">
          <strong class="dropzone__title">拖入题包或批量测试文件</strong>
          <p class="dropzone__hint">支持 Hydro / UOJ (.zip)、FPS (.xml)、CodeNexus (.json)、Markdown (.md) 或 .in / .out / .ans，单题上限 128 MiB（单点上限 16 MiB）。</p>
          <div class="dropzone__actions">
            <input id="import-file-input" class="visually-hidden" type="file" multiple accept=".zip,.xml,.json,.md,.in,.out,.ans,.txt">
            <label class="btn btn--primary" for="import-file-input">选择文件</label>
          </div>
        </div>
      </div>

      <div class="import-md-panel">
        <div class="import-md-panel__inner">
          <div class="form-field">
            <label for="import-md-input">粘贴 Markdown 题面</label>
            <textarea id="import-md-input" class="field-textarea" placeholder="# 题目名称&#10;时间限制: 1000ms&#10;内存限制: 256MB&#10;&#10;题目描述...&#10;&#10;## 样例输入&#10;\`\`\`&#10;1&#10;\`\`\`&#10;## 样例输出&#10;\`\`\`&#10;2&#10;\`\`\`">${escapeHtml(imp.mdText)}</textarea>
          </div>
          <div class="form-actions">
            <button class="btn btn--primary" type="button" data-action="import-parse-md">解析加入清单</button>
            <button class="btn" type="button" data-action="import-md-to-form">填入草稿表单</button>
          </div>
        </div>
      </div>
    </div>

    <section class="import-queue" aria-label="待导入清单">
      <div class="import-queue__bar">
        <h2>待导入清单 (${imp.queue.length})</h2>
        <div class="import-queue__controls">
          <label for="import-code-prefix" class="visually-hidden">批量分配题号前缀</label>
          <select id="import-code-prefix" class="field-select" title="一键批量分配标准题号前缀">
            <option value="P" ${imp.codePrefix === "P" ? "selected" : ""}>P · 主库题号</option>
            <option value="B" ${imp.codePrefix === "B" ? "selected" : ""}>B · 入门题号</option>
            <option value="T" ${imp.codePrefix === "T" ? "selected" : ""}>T · 教师私题</option>
            <option value="U" ${imp.codePrefix === "U" ? "selected" : ""}>U · 导入题号</option>
          </select>
          <button class="btn" type="button" data-action="allocate-import-ids" ${imp.busy || selectedCount === 0 ? "disabled" : ""}>分配标准题号</button>
          <label for="import-publish-mode" class="visually-hidden">批量发布策略</label>
          <select id="import-publish-mode" class="field-select">
            <option value="draft" ${imp.publishMode === "draft" ? "selected" : ""}>仅保存草稿</option>
            <option value="scoped" ${imp.publishMode === "scoped" ? "selected" : ""}>发布为私题</option>
            <option value="public_now" ${imp.publishMode === "public_now" ? "selected" : ""}>立即公开发布</option>
          </select>
          <button class="btn btn--primary" type="button" data-action="run-batch-import" ${imp.busy || selectedCount === 0 ? "disabled" : ""}>${imp.busy ? "导入中…" : `导入已选 (${selectedCount})`}</button>
          <button class="btn btn--quiet" type="button" data-action="clear-import-queue" ${imp.busy || imp.queue.length === 0 ? "disabled" : ""}>清空</button>
        </div>
      </div>

      ${
        imp.queue.length === 0
          ? renderStatePanel({ title: "待导入清单为空", description: "拖入文件或粘贴 Markdown 题面即可加入清单。" })
          : `
        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr>
                <th>选</th>
                <th>题号</th>
                <th>标题与来源</th>
                <th>难度</th>
                <th class="num hide-sm">样例 / 隐藏 / 参考解</th>
                <th class="num hide-sm">体积</th>
                <th>状态</th>
                <th class="num">操作</th>
              </tr>
            </thead>
            <tbody>
              ${imp.queue
                .map((q) => {
                  const it = q.item;
                  const st = statusLabels[q.status] || statusLabels.pending;
                  const orphanText = (it.orphans || []).length > 0 ? `孤立文件：${it.orphans.join(", ")}` : "";
                  const warnText = (it.warnings || []).join("；");
                  return `
                  <tr>
                    <td><input type="checkbox" data-import-toggle="${escapeHtml(q.uid)}" ${q.selected ? "checked" : ""} ${it.oversize ? "disabled" : ""} aria-label="选择 ${escapeHtml(it.problem_id)}"></td>
                    <td><input class="field-input import-id-input" type="text" data-import-pid="${escapeHtml(q.uid)}" value="${escapeHtml(it.problem_id)}" aria-label="题号"></td>
                    <td>
                      <div style="display: flex; flex-direction: column; gap: 2px;">
                        <span><strong>${escapeHtml(it.title || it.problem_id)}</strong> <code class="inline-code-pill">${escapeHtml(it.sourceFormat || "import")}</code></span>
                        ${it.oversize ? `<span class="import-warn import-warn--error">超过 128 MiB 上限</span>` : ""}
                        ${orphanText ? `<span class="import-warn">${escapeHtml(orphanText)}</span>` : ""}
                        ${warnText ? `<span class="import-warn">${escapeHtml(warnText)}</span>` : ""}
                        ${q.status === "error" && q.statusMsg ? `<span class="import-warn import-warn--error">${escapeHtml(q.statusMsg)}</span>` : ""}
                      </div>
                    </td>
                    <td>
                      <select class="field-select import-diff-select" data-import-diff="${escapeHtml(q.uid)}" aria-label="难度">
                        ${Object.values(DIFFICULTIES)
                          .map((d) => `<option value="${d.key}" ${it.difficulty === d.key ? "selected" : ""}>${d.label}</option>`)
                          .join("")}
                      </select>
                    </td>
                    <td class="num cell-code hide-sm">${(it.samples || []).length} / ${(it.hidden_cases || []).length} / ${(it.references || []).length}</td>
                    <td class="num hide-sm"><span class="cell-code ${it.oversize ? "import-warn--error" : ""}">${formatBytesSize(it.sizeBytes)}</span></td>
                    <td><span class="rule-badge ${st.cls}">${escapeHtml(st.text)}</span></td>
                    <td class="num">
                      <span style="display: inline-flex; gap: 4px;">
                        <button class="btn btn--quiet btn--sm" type="button" data-import-to-form="${escapeHtml(q.uid)}">载入</button>
                        <button class="btn btn--quiet btn--sm" type="button" data-import-remove="${escapeHtml(q.uid)}">移除</button>
                      </span>
                    </td>
                  </tr>
                `;
                })
                .join("")}
            </tbody>
          </table>
        </div>
      `
      }
    </section>
  `;
}

function renderSimilarityTab(state, sim, simSt, best) {
  return `
    <div class="form-stack">
      <section class="form-section">
        <div class="tray__head">
          <h2 class="tray__title">参考解管理（最多 4 份）</h2>
          <div class="ai-action-row__controls">
            <button class="btn btn--sm" type="button" data-action="load-refs">读取</button>
            <button class="btn btn--sm" type="button" data-action="add-ref-row">+ 添加</button>
            <button class="btn btn--sm btn--primary" type="button" data-action="save-refs" ${state.live.authorBusy ? "disabled" : ""}>保存</button>
          </div>
        </div>
        <div class="form-section__card">
          <div class="form-grid">
            <div class="form-field">
              <label for="ref-pid">题号</label>
              <input id="ref-pid" class="field-input" type="text" value="${escapeHtml(state.authorRefPid)}" placeholder="输入题号">
            </div>
            <div class="form-field">
              <label for="ref-rev">版本</label>
              <input id="ref-rev" class="field-input" type="text" value="${escapeHtml(state.authorRefRev)}" placeholder="v1">
            </div>
          </div>
          <div class="case-list">
            ${state.authorRefs
              .map(
                (r, idx) => `
              <div class="case-row">
                <div class="case-row__head">
                  <span>参考解 <span class="cell-code">#${idx + 1}</span></span>
                  <div style="display: inline-flex; gap: 6px; align-items: center;">
                    <select class="field-select" data-ref-lang="${idx}" aria-label="参考解语言">
                      <option value="python3" ${r.language === "python3" ? "selected" : ""}>Python 3</option>
                      <option value="cpp" ${r.language === "cpp" ? "selected" : ""}>C++</option>
                    </select>
                    ${state.authorRefs.length > 1 ? `<button class="case-row__remove" type="button" data-remove-ref="${idx}">移除</button>` : ""}
                  </div>
                </div>
                <textarea class="field-textarea field-textarea--mono" data-ref-src="${idx}" placeholder="粘贴参考解源码…">${escapeHtml(r.source)}</textarea>
              </div>
            `
              )
              .join("")}
          </div>
        </div>
      </section>

      <section class="form-section">
        <div class="tray__head">
          <h2 class="tray__title">结构查重对比</h2>
          <div class="ai-action-row__controls">
            <select id="sim-lang" class="field-select" aria-label="源码语言">
              <option value="python3" ${sim.lang === "python3" ? "selected" : ""}>Python 3</option>
              <option value="cpp" ${sim.lang === "cpp" ? "selected" : ""}>C++</option>
            </select>
            <button class="btn btn--sm btn--primary" type="button" data-action="run-similarity" ${sim.busy ? "disabled" : ""}>${sim.busy ? "分析中…" : "执行查重"}</button>
          </div>
        </div>
        <div class="form-section__card">
          ${renderApiBanner(sim.error)}
          <div class="sim-grid">
            <div class="sim-col">
              <h3>左侧基准</h3>
              <div class="form-grid">
                <div class="form-field">
                  <label for="sim-left-pid">题号</label>
                  <input id="sim-left-pid" class="field-input" type="text" value="${escapeHtml(sim.leftPid)}" placeholder="输入题号">
                </div>
                <div class="form-field">
                  <label for="sim-left-rev">版本</label>
                  <input id="sim-left-rev" class="field-input" type="text" value="${escapeHtml(sim.leftRev)}" placeholder="v1">
                </div>
                <div class="form-field form-field--full">
                  <label for="sim-left-src">临时覆盖源码（留空读取服务端参考解）</label>
                  <textarea id="sim-left-src" class="field-textarea field-textarea--mono" placeholder="可选：粘贴待测代码">${escapeHtml(sim.leftOverride)}</textarea>
                </div>
              </div>
            </div>
            <div class="sim-col">
              <h3>右侧对照</h3>
              <div class="form-grid">
                <div class="form-field">
                  <label for="sim-right-pid">题号</label>
                  <input id="sim-right-pid" class="field-input" type="text" value="${escapeHtml(sim.rightPid)}" placeholder="输入题号">
                </div>
                <div class="form-field">
                  <label for="sim-right-rev">版本</label>
                  <input id="sim-right-rev" class="field-input" type="text" value="${escapeHtml(sim.rightRev)}" placeholder="v1">
                </div>
                <div class="form-field form-field--full">
                  <label for="sim-right-src">临时覆盖源码（留空读取服务端参考解）</label>
                  <textarea id="sim-right-src" class="field-textarea field-textarea--mono" placeholder="可选：粘贴对照代码">${escapeHtml(sim.rightOverride)}</textarea>
                </div>
              </div>
            </div>
          </div>

          ${
            sim.result
              ? `
            <div class="sim-result-strip" role="status" aria-live="polite">
              <div class="sim-metric">
                <span class="sim-metric__label">判定结论</span>
                <div style="margin-top: 4px;"><span class="rule-badge ${simSt.cls}">${escapeHtml(simSt.label)}</span></div>
              </div>
              <div class="sim-metric">
                <span class="sim-metric__label">顺序覆盖率</span>
                <span class="sim-metric__value">${best ? `${(best.ordered_coverage * 100).toFixed(1)}%` : "—"}</span>
              </div>
              <div class="sim-metric">
                <span class="sim-metric__label">关联覆盖率</span>
                <span class="sim-metric__value">${best ? `${(best.linked_coverage * 100).toFixed(1)}%` : "—"}</span>
              </div>
              <div class="sim-metric">
                <span class="sim-metric__label">共享 / 关联片段</span>
                <span class="sim-metric__value">${best ? `${best.distinct_shared_fragments} / ${best.distinct_linked_fragments}` : "0 / 0"}</span>
              </div>
            </div>
          `
              : ""
          }
        </div>
      </section>
    </div>
  `;
}

function renderProblemDraftTab(state, f, teacherProbs) {
  const aiForm = state.aiDraftForm;
  const aiStatus = state.live.aiStatus;
  const aiReady = Boolean(aiStatus?.configured);
  return `
    <div class="form-layout">
      <form id="form-create-problem" class="form-stack" novalidate>
        ${
          aiReady
            ? `
        <details class="subtle-helper" ${aiForm.expanded || aiForm.busy || aiForm.notice || aiForm.error ? "open" : ""}>
          <summary class="subtle-helper__summary" data-action="toggle-draft-helper">
            <span>辅助起草（按知识点预填题面与样例结构，默认折叠）</span>
            <span class="cell-code">${aiForm.busy ? "处理中…" : "展开 / 收起"}</span>
          </summary>
          <div class="subtle-helper__body">
            <div class="form-grid">
              <div class="form-field form-field--full">
                <label for="ai-draft-topic">知识点 / 题目构想</label>
                <input id="ai-draft-topic" class="field-input" type="text" value="${escapeHtml(aiForm.topic)}" placeholder="例如：区间前缀和与二分查找结合的练习题">
              </div>
              <div class="form-field">
                <label for="ai-draft-diff">目标难度</label>
                <select id="ai-draft-diff" class="field-select">
                  ${Object.values(DIFFICULTIES)
                    .map((d) => `<option value="${d.key}" ${aiForm.difficulty === d.key ? "selected" : ""}>${d.label}</option>`)
                    .join("")}
                </select>
              </div>
              <div class="form-field">
                <label for="ai-draft-cases">样例 / 隐藏测试点数</label>
                <div style="display: flex; gap: 6px;">
                  <input id="ai-draft-samples" class="field-input" type="number" min="1" max="5" value="${aiForm.sampleCount}" aria-label="样例数量">
                  <input id="ai-draft-hidden" class="field-input" type="number" min="1" max="10" value="${aiForm.hiddenCount}" aria-label="隐藏测试点数量">
                </div>
              </div>
              <div class="form-field form-field--full">
                <label for="ai-draft-extra">补充约束（可选）</label>
                <input id="ai-draft-extra" class="field-input" type="text" value="${escapeHtml(aiForm.extra)}" placeholder="例如：数据范围 1e5，附 Python3 参考解">
              </div>
            </div>
            ${aiForm.error ? renderApiBanner(aiForm.error, "error") : ""}
            ${aiForm.notice ? renderApiBanner(aiForm.notice, "ok") : ""}
            <div class="form-actions" style="margin-top: 0;">
              <button class="btn" type="button" id="btn-ai-generate-draft" data-action="ai-generate-draft" ${aiForm.busy ? 'aria-busy="true" disabled' : ""}>
                ${aiForm.busy ? "生成中…" : "生成初稿并回填"}
              </button>
              ${
                aiForm.refSolution
                  ? `<button class="btn btn--quiet btn--sm" type="button" data-copy-text="${escapeHtml(aiForm.refSolution)}">复制参考解 (${escapeHtml(aiForm.refLang || "code")})</button>`
                  : ""
              }
            </div>
          </div>
        </details>
        `
            : ""
        }

        <section class="form-section">
          <div class="tray__head"><h2 class="tray__title">基本信息与限制</h2></div>
          <div class="form-section__card">
            <div class="form-grid">
              <div class="form-field form-field--full">
                <label for="cp-id">题号（标准字母 + 4 位数字，留空保存时自动分配）</label>
                <div style="display: flex; flex-wrap: wrap; gap: 6px; align-items: center;">
                  <select id="cp-prefix" class="field-select" style="width: auto; min-width: 128px;" aria-label="自动分配题号前缀">
                    <option value="P" ${(f.prefix || "P") === "P" ? "selected" : ""}>P · 公开主库</option>
                    <option value="B" ${f.prefix === "B" ? "selected" : ""}>B · 入门专项</option>
                    <option value="T" ${f.prefix === "T" ? "selected" : ""}>T · 教师私题</option>
                    <option value="U" ${f.prefix === "U" ? "selected" : ""}>U · 迁移导入</option>
                  </select>
                  <input id="cp-id" class="field-input" style="flex: 1; min-width: 160px;" type="text" value="${escapeHtml(f.id)}" placeholder="留空自动分配（如 P1001），或手动指定">
                  <button class="btn" type="button" id="btn-allocate-pid" data-action="allocate-problem-id" ${f.allocBusy ? 'aria-busy="true" disabled' : ""}>
                    ${f.allocBusy ? "分配中…" : "自动分配题号"}
                  </button>
                </div>
              </div>

              <div class="form-field">
                <label for="cp-rev">草稿版本</label>
                <input id="cp-rev" class="field-input" type="text" value="${escapeHtml(f.revision || "v1")}" placeholder="v1">
              </div>

              <div class="form-field">
                <label for="cp-vis">发布策略</label>
                <select id="cp-vis" class="field-select">
                  <option value="public" ${f.visibility === "public" ? "selected" : ""}>公开发布</option>
                  <option value="class" ${f.visibility === "class" ? "selected" : ""}>仅授权范围私题</option>
                  <option value="draft" ${f.visibility === "draft" ? "selected" : ""}>仅保存草稿</option>
                </select>
              </div>

              <div class="form-field">
                <label for="cp-diff">难度</label>
                <select id="cp-diff" class="field-select">
                  ${Object.values(DIFFICULTIES)
                    .map((d) => `<option value="${d.key}" ${f.difficulty === d.key ? "selected" : ""}>${d.label}</option>`)
                    .join("")}
                </select>
              </div>

              <div class="form-field form-field--full">
                <label for="cp-title">题目标题</label>
                <input id="cp-title" class="field-input" type="text" required value="${escapeHtml(f.title)}" placeholder="输入题目标题">
              </div>

              <div class="form-field form-field--full">
                <label for="cp-tags">算法标签（逗号分隔）</label>
                <input id="cp-tags" class="field-input" type="text" value="${escapeHtml(f.tags)}" placeholder="如 前缀和, 二分">
              </div>

              <div class="form-field">
                <label for="cp-time">基础时限 (ms)</label>
                <input id="cp-time" class="field-input" type="number" min="50" max="10000" value="${f.timeLimitMs}">
              </div>

              <div class="form-field">
                <label for="cp-mem">内存限制 (MB)</label>
                <input id="cp-mem" class="field-input" type="number" min="16" max="512" value="${f.memoryLimitMb}">
              </div>

              <div class="form-field form-field--full">
                <label for="cp-time-policy">语言时限</label>
                <select id="cp-time-policy" class="field-select">
                  <option value="language_v1" ${f.timePolicy === "language_v1" ? "selected" : ""}>按语言调整（v1，最高 10 秒）</option>
                  <option value="uniform" ${f.timePolicy === "uniform" ? "selected" : ""}>所有语言使用基础时限</option>
                </select>
              </div>

              <div class="form-field">
                <label for="cp-io-mode">输入输出方式</label>
                <select id="cp-io-mode" class="field-select">
                  <option value="stdio" ${(f.ioMode || "stdio") === "stdio" ? "selected" : ""}>标准输入输出 (stdin / stdout)</option>
                  <option value="file" ${f.ioMode === "file" ? "selected" : ""}>NOI/CSP 文件 I/O (.in / .out)</option>
                </select>
              </div>

              ${
                f.ioMode === "file"
                  ? `
                <div class="form-field">
                  <label for="cp-io-filename">文件名前缀（预览：<code class="cell-code">${escapeHtml((f.ioFilename || "problem").trim() || "problem")}.in / .out</code>）</label>
                  <input id="cp-io-filename" class="field-input" type="text" value="${escapeHtml(f.ioFilename || "")}" placeholder="如 sort（仅字母/数字/_/-）">
                </div>
              `
                  : ""
              }
            </div>
          </div>
        </section>

        <section class="form-section">
          <div class="tray__head">
            <h2 class="tray__title">判题模式</h2>
            <button class="btn btn--sm" type="button" data-action="save-judge-mode">仅保存模式</button>
          </div>
          <div class="form-section__card">
            <div class="form-grid">
              <div class="form-field form-field--full">
                <label for="cp-judge-mode">模式</label>
                <select id="cp-judge-mode" class="field-select">
                  <option value="text" ${f.judgeMode === "text" ? "selected" : ""}>标准文本比对</option>
                  <option value="checker" ${f.judgeMode === "checker" ? "selected" : ""}>自定义 Checker (Python)</option>
                  <option value="interactive" ${f.judgeMode === "interactive" ? "selected" : ""}>交互题 Interactor (Python)</option>
                  <option value="answer_only" ${f.judgeMode === "answer_only" ? "selected" : ""}>提交答案题 (Answer-Only)</option>
                </select>
              </div>
              ${
                f.judgeMode !== "text"
                  ? `
                <div class="form-field form-field--full">
                  <label for="cp-judge-source">${
                    f.judgeMode === "checker"
                      ? "Checker Python 源码"
                      : f.judgeMode === "interactive"
                      ? "Interactor Python 源码"
                      : "自定义 Checker Python 源码（选填，留空则按标准文本比对提交答案）"
                  }</label>
                  <textarea id="cp-judge-source" class="field-textarea field-textarea--mono" placeholder="${f.judgeMode === "answer_only" ? "留空则直接比对提交答案与期望输出；多测试点支持 JSON 或 === CASE 1 === 分隔" : ""}">${escapeHtml(f.judgeSource || "")}</textarea>
                </div>
              `
                  : ""
              }
            </div>
          </div>
        </section>

        <section class="form-section">
          <div class="tray__head">
            <h2 class="tray__title">题面与公开样例</h2>
            <label class="btn btn--sm" style="cursor: pointer;">
              ${f.mediaBusy ? "上传中…" : "上传插图"}
              <input id="cp-media-upload" type="file" accept="image/png,image/jpeg,image/webp,image/gif" hidden ${f.mediaBusy ? "disabled" : ""}>
            </label>
          </div>
          <div class="form-section__card">
            ${f.mediaError ? renderApiBanner(f.mediaError, "error") : ""}
            ${f.mediaNotice ? renderApiBanner(f.mediaNotice, "ok") : ""}
            <div class="form-grid">
              <div class="form-field form-field--full">
                <label for="cp-statement">题目描述</label>
                <textarea id="cp-statement" class="field-textarea" placeholder="输入题面、输入输出格式与数据范围…">${escapeHtml(f.statement)}</textarea>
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
          </div>
        </section>

        <section class="form-section">
          <div class="tray__head">
            <h2 class="tray__title">隐藏测试点</h2>
            <div style="display: inline-flex; gap: 6px; flex-wrap: wrap;">
              ${
                f.id && f.id.trim()
                  ? `
                <button class="btn btn--quiet btn--sm" type="button" data-action="download-testdata-zip">导出测试数据 ZIP</button>
                <label class="btn btn--sm" style="cursor: pointer;">
                  ${f.zipBusy ? "上传中…" : "上传测试数据 ZIP"}
                  <input id="cp-testdata-zip-input" type="file" accept=".zip,application/zip" hidden ${f.zipBusy ? "disabled" : ""}>
                </label>
              `
                  : ""
              }
              <button class="btn btn--sm" type="button" data-action="add-hidden-case">+ 添加用例</button>
            </div>
          </div>
          <div class="form-section__card">
            ${f.zipError ? renderApiBanner(f.zipError, "error") : ""}
            ${f.zipNotice ? renderApiBanner(f.zipNotice, "ok") : ""}
            <div class="dropzone dropzone--compact" id="case-dropzone" role="region" aria-label="隐藏测试点拖放区">
              <div class="dropzone__inner">
                <div>
                  <span class="dropzone__title" style="font-size: var(--text-sm);">拖入 .in / .out / .ans 或 .zip 自动配对</span>
                  ${state.problemImport.caseDropNotice ? `<div class="import-warn" role="status">${escapeHtml(state.problemImport.caseDropNotice)}</div>` : ""}
                  ${state.problemImport.caseDropWarnings.length > 0 ? `<div class="import-warn import-warn--error">${escapeHtml(state.problemImport.caseDropWarnings.join("；"))}</div>` : ""}
                </div>
                <div class="dropzone__actions">
                  <input id="case-files-input" class="visually-hidden" type="file" multiple accept=".in,.out,.ans,.txt,.zip">
                  <label class="btn btn--sm" for="case-files-input">选择文件</label>
                </div>
              </div>
            </div>
            <div class="case-list">
              ${(f.hiddenCases || [])
                .map(
                  (c, idx) => `
                <div class="case-row">
                  <div class="case-row__head">
                    <span>测试点 <span class="cell-code">#${idx + 1}</span></span>
                    ${(f.hiddenCases || []).length > 1 ? `<button class="case-row__remove" type="button" data-remove-hidden-case="${idx}">移除</button>` : ""}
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
          </div>
        </section>

        ${(() => {
          const subs = Array.isArray(f.subtasks) ? f.subtasks : [];
          const hiddenCount = Math.max(1, (f.hiddenCases || []).filter((c) => c.input !== "" || c.expected !== "").length || (f.hiddenCases || []).length);
          const covCases = subs.reduce((a, s) => a + (Number(s.caseCount) || 0), 0);
          const sumPts = subs.reduce((a, s) => a + (Number(s.points) || 0), 0);
          const valid = subs.length === 0 || (covCases === hiddenCount && sumPts === 100);
          return `
            <section class="form-section" aria-label="子任务权重与依赖">
              <div class="tray__head">
                <div>
                  <h2 class="tray__title">子任务权重与依赖 (Subtasks)</h2>
                  <p class="page-head__sub">可选配置捆绑子任务（总分 100 分，按隐藏测试点顺序切分，支持前置子任务依赖）。</p>
                </div>
                <div style="display: inline-flex; gap: 6px; flex-wrap: wrap;">
                  <button class="btn btn--quiet btn--sm" type="button" data-action="auto-split-subtasks">均分测试点</button>
                  <button class="btn btn--sm" type="button" data-action="add-subtask">+ 添加子任务</button>
                </div>
              </div>
              <div class="form-section__card">
                ${
                  subs.length === 0
                    ? `<p class="page-head__sub" style="margin: 0;">未拆分子任务（默认所有隐藏测试点打包为单一 100 分组）。</p>`
                    : `
                  <div class="wf-inline-row" style="justify-content: space-between; margin-bottom: 8px;">
                    <span class="rule-badge ${valid ? "verdict--ac" : "verdict--wa"}">覆盖测试点 ${covCases} / ${hiddenCount} · 总分 ${sumPts} / 100</span>
                  </div>
                  <div class="table-wrap">
                    <table class="data-table">
                      <thead>
                        <tr>
                          <th>子任务</th>
                          <th>测试点数</th>
                          <th>分值 (0–100)</th>
                          <th>依赖前置子任务</th>
                          <th class="num">操作</th>
                        </tr>
                      </thead>
                      <tbody>
                        ${subs
                          .map((st, idx) => {
                            const deps = Array.isArray(st.dependsOn) ? st.dependsOn : [];
                            return `
                            <tr>
                              <td class="cell-code">#${idx + 1}</td>
                              <td><input class="field-input" style="max-width: 88px;" type="number" min="1" max="256" value="${Number(st.caseCount) || 1}" data-subtask-cases="${idx}" aria-label="子任务 ${idx + 1} 测试点数"></td>
                              <td><input class="field-input" style="max-width: 88px;" type="number" min="1" max="100" value="${Number(st.points) || 0}" data-subtask-pts="${idx}" aria-label="子任务 ${idx + 1} 分值"></td>
                              <td>
                                ${
                                  idx === 0
                                    ? `<span class="page-head__sub">无</span>`
                                    : `<div style="display: inline-flex; gap: 8px; flex-wrap: wrap;">${Array.from({ length: idx }, (_, d) => `<label class="check-row" style="gap: 4px;"><input type="checkbox" data-subtask-dep="${idx}:${d}" ${deps.includes(d) ? "checked" : ""}><span>#${d + 1}</span></label>`).join("")}</div>`
                                }
                              </td>
                              <td class="num"><button class="btn btn--quiet btn--sm" type="button" data-remove-subtask="${idx}">移除</button></td>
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
            </section>
          `;
        })()}

        ${f.error ? renderApiBanner(f.error, "error") : ""}
        ${f.createdId ? renderApiBanner(`已保存 ${f.createdId} (${f.revision || "v1"})。`, "ok") : ""}

        <div class="form-actions">
          <button class="btn btn--primary" type="submit">保存并发布</button>
          <button class="btn" type="button" data-action="save-problem-draft">仅保存草稿</button>
          <button class="btn btn--quiet" type="button" data-action="export-draft-json">导出 JSON</button>
          ${f.createdId ? `<button class="btn" type="button" data-open-problem="${escapeHtml(f.createdId)}" data-context="public">打开题目</button>` : ""}
        </div>
      </form>

      <aside class="insight-panel" aria-label="我的题目">
        <div class="tray__head"><h2 class="tray__title">我的题目 (${teacherProbs.length})</h2></div>
        <div class="insight-panel__inner" style="padding: 4px;">
          ${
            teacherProbs.length === 0
              ? `<p class="page-head__sub" style="padding: 12px;">尚未创建题目。</p>`
              : `
            <div class="home-quick-list">
              ${teacherProbs
                .map(
                  (pid) => `
                <button class="home-quick-btn" type="button" data-select-author-pid="${escapeHtml(pid)}" data-switch-to-revisions="1">
                  <span class="cell-code">${escapeHtml(pid)}</span>
                  <span class="user-level__tier">版本</span>
                </button>
              `
                )
                .join("")}
            </div>
          `
          }
        </div>
      </aside>
    </div>
  `;
}

// ─── View 11: Classroom & School Roster ──────────────────────────────────
function renderTierBadge(tier) {
  const key = tier === "foundation" || tier === "advanced" ? tier : "standard";
  const label = key === "foundation" ? "基础" : key === "advanced" ? "提高" : "标准";
  return `<span class="tier-badge tier-badge--${key}">${label}</span>`;
}

function renderRevisionBadge(status) {
  if (!status) return "";
  const map = {
    required: ["wf-badge--required", "待订正"],
    submitted: ["wf-badge--submitted", "已提交订正"],
    approved: ["wf-badge--approved", "订正通过"],
    rejected: ["wf-badge--rejected", "退回重订"],
  };
  const [cls, label] = map[status] || ["wf-badge--submitted", status];
  return `<span class="wf-badge ${cls}">${escapeHtml(label)}</span>`;
}

function renderClassTiersPanelHtml(state, cls) {
  if (!cls) return "";
  const entries = state.live.classTiersClassId === cls.class_id ? (state.live.classTiers || []) : [];
  const draft = state.live.classTiersDraft || {};
  return `
    <section class="form-section" aria-label="当前班级学生分层" style="margin-bottom: var(--space-lg);">
      <div class="tray__head">
        <h2 class="tray__title">当前班级学生分层</h2>
        <button class="btn btn--primary btn--sm" type="button" data-action="save-class-tiers" ${state.live.classTiersBusy || entries.length === 0 ? "disabled" : ""}>${state.live.classTiersBusy ? "提交中…" : "保存分层设置"}</button>
      </div>
      <div class="form-section__card">
        ${renderApiBanner(state.live.classTiersError)}
        ${state.live.classTiersNotice ? renderApiBanner(state.live.classTiersNotice, "ok") : ""}
        ${
          entries.length === 0
            ? `<p class="page-head__sub">暂无本班学生名册，请先在下方初始化或选择已有班级。</p>`
            : `
          <div class="tier-grid">
            ${entries
              .map((entry) => {
                const current = draft[entry.learner_id] || entry.tier || "standard";
                return `
                <div class="tier-row">
                  <span class="cell-code">${escapeHtml(entry.learner_id)}</span>
                  <select class="field-select" aria-label="${escapeHtml(entry.learner_id)}" data-learner-tier="${escapeHtml(entry.learner_id)}" style="width: auto; min-width: 112px;">
                    <option value="foundation" ${current === "foundation" ? "selected" : ""}>基础层</option>
                    <option value="standard" ${current === "standard" ? "selected" : ""}>标准层</option>
                    <option value="advanced" ${current === "advanced" ? "selected" : ""}>提高层</option>
                  </select>
                </div>
              `;
              })
              .join("")}
          </div>
        `
        }
      </div>
    </section>
  `;
}

function renderAppealsTabHtml(state, ctx, cls, activeItem, wfAid) {
  const wf = state.live.assignmentWorkflow;
  const appeals = Array.isArray(wf?.appeals) ? wf.appeals : [];
  const openCount = appeals.filter((a) => a.status === "open").length;
  const filter = state.hwAppealsFilter || "all";
  const sorted = [...appeals]
    .filter((a) => (filter === "open" ? a.status === "open" : true))
    .sort((a, b) => {
      if (a.status === "open" && b.status !== "open") return -1;
      if (a.status !== "open" && b.status === "open") return 1;
      return (b.created_at || 0) - (a.created_at || 0);
    });

  return `
    <div class="hw-filter-bar" style="margin-bottom: 12px;">
      <div class="home-seg-pills" role="group" aria-label="申诉状态筛选">
        <button class="home-seg-pill" type="button" aria-pressed="${filter === "all"}" data-hw-appeals-filter="all">全部 (${appeals.length})</button>
        <button class="home-seg-pill" type="button" aria-pressed="${filter === "open"}" data-hw-appeals-filter="open">待处理 (${openCount})</button>
      </div>
      ${
        activeItem.kind === "homework" && (activeItem.questions || []).length > 1
          ? `
        <div class="analytics-q-strip" role="tablist" aria-label="按题目查看申诉" style="margin: 0;">
          ${(activeItem.questions || [])
            .map((q, idx) => {
              const qPid = activeItem.problems?.[idx]?.problem_id || q.assignment_id;
              const isSelected = (state.workflowQuestionIdx || 0) === idx;
              return `
                <button class="diff-chip" type="button" role="tab" aria-selected="${isSelected}" aria-pressed="${isSelected}" data-wf-q-idx="${idx}">
                  <span>第 ${idx + 1} 题</span>
                  <span class="cell-code">${escapeHtml(qPid)}</span>
                </button>
              `;
            })
            .join("")}
        </div>
      `
          : ""
      }
    </div>
    ${renderApiBanner(state.workflowError)}
    ${state.workflowNotice ? renderApiBanner(state.workflowNotice, "ok") : ""}
    ${
      sorted.length === 0
        ? renderStatePanel({ title: filter === "open" ? "暂无待处理申诉" : "暂无成绩申诉记录。", description: "学生发起成绩复核后将在此集中处理并保留记录。" })
        : `
      <div class="appeals-stack">
        ${sorted
          .map((ap) => {
            const statusBadge =
              ap.status === "open"
                ? `<span class="wf-badge wf-badge--appeal">待处理</span>`
                : ap.status === "approved"
                ? `<span class="wf-badge wf-badge--approved">已通过申诉</span>`
                : `<span class="wf-badge wf-badge--rejected">已驳回</span>`;
            const overrideDisp =
              ap.override_score_bp !== null && ap.override_score_bp !== undefined
                ? `<span class="wf-badge wf-badge--approved">改分为 ${API.formatBasisPoints(ap.override_score_bp)} 分</span>`
                : "";
            const createdStr = API.formatUnixTime(ap.created_at, { includeSeconds: true });
            const resolvedStr = ap.resolved_at ? API.formatUnixTime(ap.resolved_at, { includeSeconds: true }) : "";
            return `
            <article class="appeal-card">
              <div class="appeal-card__inner">
                <div class="appeal-card__head">
                  <div class="learner-cell-meta">
                    ${renderUserAvatar(ap.learner_id, ap.learner_id, "xs")}
                    <strong class="cell-code">${escapeHtml(ap.learner_id)}</strong>
                    ${statusBadge}
                    ${overrideDisp}
                  </div>
                  <span class="cell-code page-head__sub" title="${escapeHtml(createdStr)}">${escapeHtml(formatRelativeTime(ap.created_at))}</span>
                </div>
                <p class="appeal-card__reason">${escapeHtml(ap.reason)}</p>
                ${
                  ap.status === "open"
                    ? `
                  <form class="wf-inline-form" data-resolve-appeal-form="${escapeHtml(String(ap.id))}" data-live-class="${escapeHtml(cls.class_id)}" data-live-assignment="${escapeHtml(wfAid)}" novalidate>
                    <div class="wf-inline-row">
                      <select class="field-select" name="decision" aria-label="裁决结果">
                        <option value="approved">通过并按需改分</option>
                        <option value="rejected">驳回申诉</option>
                      </select>
                      <input class="field-input" type="number" name="override_score" min="0" max="100" step="0.01" placeholder="改分（0–100，留空维持原分）">
                    </div>
                    <textarea class="field-input" name="teacher_reply" rows="2" placeholder="输入裁决说明…" required></textarea>
                    <div class="wf-inline-row" style="justify-content: flex-end;">
                      <button class="btn btn--primary btn--sm" type="submit" ${state.workflowBusy ? "disabled" : ""}>提交裁决</button>
                    </div>
                  </form>
                `
                    : `
                  <div class="appeal-card__reply">
                    <div><strong>教师回复</strong>：${escapeHtml(ap.teacher_reply || "—")}</div>
                    ${ap.handled_by ? `<div class="page-head__sub" style="margin-top: 4px;">处理人 ${escapeHtml(ap.handled_by)} · ${escapeHtml(resolvedStr)}</div>` : ""}
                  </div>
                `
                }
              </div>
            </article>
          `;
          })
          .join("")}
      </div>
    `
    }
  `;
}

export function renderSchoolRosterPanelHtml(state) {
  const rf = state.rosterForm;
  const snap = rf.snapshot;
  const isPromote = rf.mode === "promote";
  const isRegroup = rf.mode === "regroup";
  const srcYear = Number(rf.academicYear) || 2026;
  const srcGrade = Number(rf.grade) || 10;
  const modeGuide = isRegroup
    ? `分班重组将基于「${srcYear} 学年 高一(10)」生成「${srcYear + 1} 学年 高二(11)」，班号须使用 A/B 字母+数字（如 A1、B1），并涵盖原年级全部学生。`
    : isPromote
    ? `升年级指派将基于「${srcYear} 学年 高二(11)」生成「${srcYear + 1} 学年 高三(12)」，沿用原班号并指派新学年任课教师。`
    : `初始化高一(10)名册，班号请使用数字（如 1、2）。`;
  const sb = state.schoolBatch || { text: "", busy: false, error: null, report: null };

  return `
    <section class="form-section" aria-label="批量导入学生账号" style="margin-bottom: var(--space-lg);">
      <div class="tray__head">
        <h2 class="tray__title">批量导入学生账号（自动生成初始密码）</h2>
        <div style="display: inline-flex; gap: 6px; flex-wrap: wrap;">
          <label class="btn btn--quiet btn--sm" style="cursor: pointer;">
            导入 CSV/TXT 文件
            <input id="school-batch-file" type="file" accept=".csv,.txt,text/csv,text/plain" hidden>
          </label>
          ${
            sb.report?.created?.length
              ? `
            <button class="btn btn--sm" type="button" data-action="copy-school-batch-tsv">复制账密清单</button>
            <button class="btn btn--sm btn--primary" type="button" data-action="download-school-batch-csv">导出初始密码 CSV (${sb.report.created.length})</button>
          `
              : ""
          }
        </div>
      </div>
      <div class="form-section__card">
        ${renderApiBanner(sb.error)}
        <form id="form-school-batch-import" class="wf-inline-form" novalidate>
          <div class="form-field">
            <label for="school-batch-text">每行输入一个学号（或 <code>学号,自定义密码</code>；留空密码将自动生成 12 位随机密码，最多 500 人）</label>
            <textarea id="school-batch-text" class="field-input" rows="3" placeholder="stu202601&#10;stu202602,CustomPass123&#10;stu202603">${escapeHtml(sb.text || "")}</textarea>
          </div>
          <div class="wf-inline-row" style="justify-content: space-between; align-items: center;">
            <span class="page-head__sub">导入目标学校：<code class="cell-code">${escapeHtml(rf.schoolId || "未填写")}</code></span>
            <button class="btn btn--primary btn--sm" type="submit" ${sb.busy ? "disabled" : ""}>${sb.busy ? "导入中…" : "批量创建学生账号"}</button>
          </div>
        </form>
        ${
          sb.report
            ? `
          <div style="margin-top: 10px;">
            <div class="wf-inline-row" style="justify-content: space-between; align-items: center; margin-bottom: 6px;">
              <p class="page-head__sub" style="margin: 0;">新建 ${sb.report.created.length} 个 · 已存在跳过 ${sb.report.skipped_existing.length} 个 · 格式错误 ${sb.report.invalid.length} 个（初始密码仅本次展示，请及时导出下发）</p>
              ${
                sb.report.created.length > 0
                  ? `
                <div style="display: inline-flex; gap: 6px; flex-wrap: wrap;">
                  <button class="btn btn--sm" type="button" data-action="copy-school-batch-tsv">复制账密清单</button>
                  <button class="btn btn--sm btn--primary" type="button" data-action="download-school-batch-csv">导出初始密码 CSV (${sb.report.created.length})</button>
                </div>
              `
                  : ""
              }
            </div>
            ${
              sb.report.created.length > 0
                ? `
              <div class="table-wrap" style="max-height: 220px; overflow-y: auto;">
                <table class="data-table">
                  <thead><tr><th>学生账号</th><th>初始密码（仅显示一次）</th></tr></thead>
                  <tbody>
                    ${sb.report.created
                      .map((c) => `<tr><td class="cell-code">${escapeHtml(c.id)}</td><td class="cell-code">${escapeHtml(c.initial_password)}</td></tr>`)
                      .join("")}
                  </tbody>
                </table>
              </div>
            `
                : ""
            }
          </div>
        `
            : ""
        }
      </div>
    </section>

    <section class="form-section" aria-label="校级学年名册管理">
      <div class="tray__head">
        <h2 class="tray__title">校级学年名册管理</h2>
        <div style="display: inline-flex; gap: 6px;">
          ${snap ? `<button class="btn btn--quiet btn--sm" type="button" data-action="prefill-roster-rows">按当前名册填充编辑行</button>` : ""}
          <button class="btn btn--sm" type="button" data-action="load-roster" ${rf.busy ? "disabled" : ""}>查询名册</button>
        </div>
      </div>
      <div class="form-section__card">
        ${renderApiBanner(rf.error)}
        ${rf.notice ? renderApiBanner(rf.notice, "ok") : ""}
        <p class="page-head__sub" style="margin-bottom: 4px;">${escapeHtml(modeGuide)}</p>

        <div class="form-grid">
          <div class="form-field">
            <label for="roster-school">学校 ID</label>
            <input id="roster-school" class="field-input" type="text" value="${escapeHtml(rf.schoolId)}" placeholder="输入学校 ID">
          </div>
          <div class="form-field">
            <label for="roster-year">${isRegroup || isPromote ? "源学年" : "学年"}</label>
            <input id="roster-year" class="field-input" type="number" min="2020" max="2040" value="${rf.academicYear}">
          </div>
          <div class="form-field">
            <label for="roster-grade">${isRegroup || isPromote ? "源年级" : "年级"}</label>
            <select id="roster-grade" class="field-select">
              <option value="10" ${srcGrade === 10 ? "selected" : ""}>高一 (10)</option>
              <option value="11" ${srcGrade === 11 ? "selected" : ""}>高二 (11)</option>
              <option value="12" ${srcGrade === 12 ? "selected" : ""}>高三 (12)</option>
            </select>
          </div>
          <div class="form-field">
            <label for="roster-mode">操作类型</label>
            <select id="roster-mode" class="field-select">
              <option value="initialize" ${rf.mode === "initialize" ? "selected" : ""}>初始化高一数字班 (10)</option>
              <option value="regroup" ${isRegroup ? "selected" : ""}>分班重组 (高一 10 → 高二 11 A/B 班)</option>
              <option value="promote" ${isPromote ? "selected" : ""}>升年级指派教师 (高二 11 → 高三 12)</option>
            </select>
          </div>
        </div>

        ${
          snap
            ? `
          <div class="table-wrap">
            <table class="data-table">
              <thead>
                <tr>
                  <th>班级 ID</th>
                  <th>班号</th>
                  <th>任课教师</th>
                  <th>学生名单</th>
                  <th class="num">人数</th>
                </tr>
              </thead>
              <tbody>
                ${
                  (snap.classes || []).length === 0
                    ? `<tr><td colspan="5">该学年年级尚无已登记班级。</td></tr>`
                    : (snap.classes || [])
                        .map(
                          (c) => `
                      <tr>
                        <td class="cell-code">${escapeHtml(c.class_id || "—")}</td>
                        <td class="cell-code">${escapeHtml(c.label)}</td>
                        <td class="cell-code">${escapeHtml((c.teachers || []).join(", ") || "—")}</td>
                        <td class="roster-students-list">${escapeHtml((c.students || []).join(", ") || "—")}</td>
                        <td class="num cell-code">${(c.students || []).length}</td>
                      </tr>
                    `
                        )
                        .join("")
                }
              </tbody>
            </table>
          </div>
        `
            : ""
        }

        <div class="ai-action-row">
          <h3>${isPromote ? "高三目标班号与任课教师" : isRegroup ? "高二 A/B 分班配置（逗号分隔账号）" : "班级名册（逗号分隔账号）"}</h3>
          <button class="btn btn--sm" type="button" data-action="add-roster-row">+ 添加班级行</button>
        </div>

        <div class="roster-form-grid">
          ${rf.rows
            .map(
              (row, idx) => `
            <div class="roster-row">
              <div class="form-field">
                <label for="rr-label-${idx}">班号</label>
                <input id="rr-label-${idx}" class="field-input" type="text" data-roster-label="${idx}" value="${escapeHtml(row.label)}" placeholder="${isRegroup || isPromote ? "如 A1、B1" : "如 1、2"}">
              </div>
              ${
                !isPromote
                  ? `
                <div class="form-field">
                  <label for="rr-stu-${idx}">学生账号列表</label>
                  <input id="rr-stu-${idx}" class="field-input" type="text" data-roster-students="${idx}" value="${escapeHtml(row.students)}" placeholder="输入学生账号，逗号分隔">
                </div>
              `
                  : ""
              }
              <div class="form-field">
                <label for="rr-tea-${idx}">任课教师账号列表</label>
                <input id="rr-tea-${idx}" class="field-input" type="text" data-roster-teachers="${idx}" value="${escapeHtml(row.teachers)}" placeholder="输入教师账号，逗号分隔">
              </div>
              ${rf.rows.length > 1 ? `<button class="roster-row__remove" type="button" data-remove-roster-row="${idx}">移除</button>` : ""}
            </div>
          `
            )
            .join("")}
        </div>

        <div class="form-actions">
          <button class="btn btn--primary" type="button" data-action="submit-roster" ${rf.busy ? "disabled" : ""}>${rf.busy ? "提交中…" : isPromote ? "执行升年级指派" : rf.mode === "regroup" ? "提交分班重组" : "提交初始化名册"}</button>
        </div>
      </div>
    </section>
  `;
}

export function renderClassroomView(state, ctx) {
  const viewer = ctx.getViewer();
  if (!viewer.hasClassroom) {
    return `
      <header class="page-head"><div class="page-head__title"><h1>班级教学</h1></div></header>
      ${renderOfflineBanner(state)}
      ${renderStatePanel({
        title: "登录后查看班级作业",
        description: "请先登录教师或学生账号。",
        actionsHtml: `<button class="btn btn--primary" type="button" data-nav="auth">登录</button>`,
      })}
    `;
  }

  const classes = state.live.classes || [];
  if (state.live.classroomLoading && classes.length === 0) {
    return `
      <header class="page-head"><div class="page-head__title"><h1>${viewer.isTeacher ? "班级作业" : "我的作业"}</h1></div></header>
      <section class="skeleton-stack"><div class="skeleton-row"></div><div class="skeleton-row"></div></section>
    `;
  }

  if (classes.length === 0) {
    return `
      <header class="page-head"><div class="page-head__title"><h1>${viewer.isTeacher ? "班级作业" : "我的作业"}</h1></div></header>
      ${renderApiBanner(state.live.classroomError)}
      ${renderStatePanel({
        title: "暂无已加入的班级",
        description: "当前账号尚未关联任何学年班级名册。",
      })}
      ${viewer.isTeacher ? `<div style="margin-top: var(--space-lg);">${renderSchoolRosterPanelHtml(state)}</div>` : ""}
    `;
  }

  const cls = classes.find((c) => c.class_id === state.classroomId) || classes[0];
  const items = state.live.assignmentsByClass[cls.class_id] || [];
  const activeItem = items.find((x) => x.id === state.assignmentId) || items[0] || null;
  const rep = state.live.assignmentReport;
  const grade = state.live.assignmentGrade;
  const ana = state.live.assignmentAnalysis;

  const getItemMeta = (it) => {
    const isDraft = it.kind === "homework" && !it.published;
    const deadlineTs = Number(it.raw?.definition?.deadline ?? it.raw?.deadline ?? 0);
    const allowUpsolving = Boolean(it.raw?.definition?.allow_upsolving ?? it.raw?.allow_upsolving);
    const targetTiers = (it.kind === "homework" ? it.raw?.definition?.target_tiers : it.raw?.target_tiers) || [];
    const qCount = it.kind === "homework" ? (it.questions?.length || it.problems?.length || 0) : 1;
    const dl = isDraft
      ? { state: "draft", label: "草稿", countdown: "未发布" }
      : formatDeadlineStatus(deadlineTs);
    return { isDraft, deadlineTs, allowUpsolving, targetTiers, qCount, dl };
  };

  const modelStatusLabel = {
    not_requested: "尚未生成",
    disabled: "暂未启用",
    no_evidence: "暂无证据",
    available: "已生成",
    failed: "调用失败",
  };
  const modelStatus = ana?.model?.status || "not_requested";
  const csvUrl = activeItem
    ? activeItem.kind === "single"
      ? API.getAssignmentReportCsvUrl(cls.class_id, activeItem.id)
      : activeItem.published
      ? API.getHomeworkReportCsvUrl(cls.class_id, activeItem.homeworkId)
      : null
    : null;

  const learners = rep?.learners || [];
  const qReports = activeItem?.kind === "homework" && Array.isArray(rep?.questions) ? rep.questions : [];
  const summarizeLearner = (row) => {
    if (activeItem && activeItem.kind === "homework") {
      const qEntries = qReports.map((q) => (q.learners || []).find((l) => l.learner_id === row.learner_id) || null);
      const present = qEntries.filter(Boolean);
      const hasSubmission = present.some((l) => l.has_submission || l.on_time || l.late);
      const hasOnTime = present.some((l) => Boolean(l.on_time));
      const hasLate = present.some((l) => Boolean(l.late));
      const hasPending = present.some((l) => l.has_pending);
      const hasSysErr = present.some((l) => l.has_system_error);
      const isLateOnly = !hasOnTime && hasLate;
      const maxBp = row.totals?.max_basis_points ?? 0;
      const onTimeBp = row.totals?.on_time_basis_points ?? 0;
      const lateBp = row.totals?.late_basis_points ?? 0;
      const onTimeScore = hasOnTime ? API.formatBasisPoints(onTimeBp) : null;
      const lateScore = hasLate ? API.formatBasisPoints(lateBp) : null;
      const maxScore = maxBp > 0 ? API.formatBasisPoints(maxBp) : null;
      const isFullOnTime = hasOnTime && maxBp > 0 && onTimeBp >= maxBp;
      const pct = maxBp > 0 ? Math.min(100, Math.round((onTimeBp / maxBp) * 100)) : 0;
      const firstSub = present.find((l) => l.on_time?.submission_id || l.late?.submission_id);
      const firstQIdx = firstSub ? qEntries.indexOf(firstSub) : -1;
      const firstQ = firstQIdx >= 0 ? qReports[firstQIdx] : null;
      const qCells = qReports.map((q, idx) => {
        const entry = qEntries[idx];
        const pid = q.problem_id || activeItem.problems?.[idx]?.problem_id || q.assignment_id;
        const otBp = entry?.on_time?.score_basis_points ?? null;
        const ltBp = entry?.late?.score_basis_points ?? null;
        const otScore = otBp !== null ? API.formatBasisPoints(otBp) : null;
        const ltScore = ltBp !== null ? API.formatBasisPoints(ltBp) : null;
        const subId = entry?.on_time?.submission_id || entry?.late?.submission_id || "";
        return { assignmentId: q.assignment_id, problemId: pid, otBp, ltBp, otScore, ltScore, subId, hasPending: Boolean(entry?.has_pending), hasSysErr: Boolean(entry?.has_system_error) };
      });
      return {
        hasSubmission,
        isLateOnly,
        hasPending,
        hasSysErr,
        onTimeScore,
        lateScore,
        maxScore,
        isFullOnTime,
        pct,
        qCells,
        subId: firstSub?.on_time?.submission_id || firstSub?.late?.submission_id || null,
        subAssignmentId: firstQ?.assignment_id || null,
      };
    }
    const onTimeBp = row.on_time?.score_basis_points ?? null;
    const onTimeScore = API.formatBasisPoints(onTimeBp);
    const lateScore = API.formatBasisPoints(row.late?.score_basis_points);
    const hasOnTime = Boolean(row.on_time);
    const hasLate = Boolean(row.late);
    const hasSubmission = Boolean(row.has_submission || hasOnTime || hasLate);
    const pct = onTimeBp !== null ? Math.min(100, Math.round(onTimeBp / 100)) : 0;
    return {
      hasSubmission,
      isLateOnly: !hasOnTime && hasLate,
      hasPending: Boolean(row.has_pending),
      hasSysErr: Boolean(row.has_system_error),
      onTimeScore,
      lateScore,
      maxScore: 100,
      isFullOnTime: onTimeScore === 100,
      pct,
      qCells: [],
      subId: row.on_time?.submission_id || row.late?.submission_id || null,
      subAssignmentId: activeItem?.id || null,
    };
  };

  const wf = state.live.assignmentWorkflow;
  const wfAid = activeItem
    ? activeItem.kind === "homework"
      ? (activeItem.questions?.[state.workflowQuestionIdx || 0]?.assignment_id || activeItem.questions?.[0]?.assignment_id || "")
      : activeItem.id
    : "";
  const tierByLearner = new Map(
    (state.live.classTiersClassId === cls.class_id ? (state.live.classTiers || []) : []).map((t) => [t.learner_id, t.tier])
  );
  const revByLearner = new Map((wf?.revisions || []).map((r) => [r.learner_id, r]));
  const extByLearner = new Map((wf?.extensions || []).map((x) => [x.learner_id, x]));
  const openAppealsCount = (wf?.appeals || []).filter((a) => a.status === "open").length;

  const learnerSummaries = learners.map((r) => ({
    row: r,
    sum: summarizeLearner(r),
    tier: tierByLearner.get(r.learner_id) || "",
    rev: revByLearner.get(r.learner_id) || null,
    ext: extByLearner.get(r.learner_id) || null,
  }));
  const submittedCount = learnerSummaries.filter((x) => x.sum.hasSubmission).length;
  const fullOnTimeCount = learnerSummaries.filter((x) => x.sum.isFullOnTime).length;
  const lateOnlyCount = learnerSummaries.filter((x) => x.sum.isLateOnly).length;
  const revNeededCount = learnerSummaries.filter((x) => x.rev && (x.rev.status === "required" || x.rev.status === "rejected" || x.rev.status === "submitted")).length;
  const extCount = learnerSummaries.filter((x) => Boolean(x.ext)).length;
  const faultCount = learnerSummaries.filter((x) => x.sum.hasSysErr || x.sum.hasPending).length;
  const submitPct = learners.length > 0 ? Math.round((submittedCount / learners.length) * 100) : 0;

  // Class & grade scoped announcements
  const gradeScope = cls ? `${cls.school_id}:${cls.academic_year}:${cls.grade}` : "";
  const scopedAnns = (state.live.scopedAnnouncements || []).filter(
    (a) =>
      (a.scope_kind === "class" && a.scope_id === cls.class_id) ||
      (a.scope_kind === "grade" && a.scope_id === gradeScope)
  );

  // Filter left assignment directory
  const listSearch = (state.hwListSearch || "").trim().toLowerCase();
  const listFilter = state.hwListFilter || "all";
  const visibleItems = items.filter((it) => {
    const m = getItemMeta(it);
    if (listFilter === "open" && (m.isDraft || m.dl.state === "ended")) return false;
    if (listFilter === "ended" && m.dl.state !== "ended") return false;
    if (listFilter === "draft" && !m.isDraft) return false;
    if (!listSearch) return true;
    return (
      String(it.title || "").toLowerCase().includes(listSearch) ||
      String(it.problemId || "").toLowerCase().includes(listSearch) ||
      (it.problems || []).some((p) => String(p.problem_id || "").toLowerCase().includes(listSearch))
    );
  });

  const activeMeta = activeItem ? getItemMeta(activeItem) : null;
  const showMatrixCols = activeItem?.kind === "homework" && qReports.length > 0 && qReports.length <= 6;

  // Filter grading rows
  const learnerFilter = state.hwLearnerFilter || "all";
  const learnerTierFilter = state.hwLearnerTierFilter || "all";
  const learnerSearch = (state.hwLearnerSearch || "").trim().toLowerCase();
  const visibleLearners = learnerSummaries.filter(({ row, sum, tier, rev, ext }) => {
    if (learnerFilter === "unsubmitted" && sum.hasSubmission) return false;
    if (learnerFilter === "not_full" && sum.isFullOnTime) return false;
    if (learnerFilter === "full" && !sum.isFullOnTime) return false;
    if (learnerFilter === "late" && !sum.isLateOnly) return false;
    if (learnerFilter === "revision" && !(rev && rev.status !== "approved")) return false;
    if (learnerFilter === "extended" && !ext) return false;
    if (learnerTierFilter !== "all" && (tier || "standard") !== learnerTierFilter) return false;
    if (learnerSearch && !String(row.learner_id || "").toLowerCase().includes(learnerSearch)) return false;
    return true;
  });

  // Top Command Bar
  const classSwitcherHtml =
    classes.length <= 3
      ? `
        <div class="hw-class-pills" role="group" aria-label="切换班级">
          ${classes
            .map(
              (c) => `
            <button class="hw-class-pill" type="button" aria-pressed="${c.class_id === cls.class_id}" data-pick-class="${escapeHtml(c.class_id)}">
              ${escapeHtml(`${c.academic_year} ${c.grade}年级 ${c.label}班`)}
            </button>
          `
            )
            .join("")}
        </div>
      `
      : `
        <select id="scope-class" class="field-select hw-class-select" aria-label="选择学年与班级">
          ${classes
            .map(
              (c) =>
                `<option value="${escapeHtml(c.class_id)}" ${c.class_id === cls.class_id ? "selected" : ""}>${escapeHtml(c.academic_year)} ${escapeHtml(c.grade)}年级 ${escapeHtml(c.label)}</option>`
            )
            .join("")}
        </select>
      `;

  const topBarHtml = `
    <header class="hw-topbar" aria-label="班级作业状态栏">
      <div class="hw-topbar__inner">
        <div class="hw-topbar__left">
          <h1 class="hw-topbar__title">${viewer.isTeacher ? "班级作业" : "我的作业"}</h1>
          ${classSwitcherHtml}
          <div class="home-stat-chips">
            <span class="home-stat-chip"><span>作业</span><strong>${items.length}</strong></span>
            ${viewer.isTeacher && learners.length > 0 ? `<span class="home-stat-chip"><span>名册</span><strong>${learners.length}</strong></span>` : ""}
            ${viewer.isTeacher && openAppealsCount > 0 ? `<button class="home-stat-chip is-accent" type="button" data-class-tab="appeals"><span>待申诉</span><strong>${openAppealsCount}</strong></button>` : ""}
            ${scopedAnns.length > 0 ? `<span class="home-stat-chip"><span>公告</span><strong>${scopedAnns.length}</strong></span>` : ""}
          </div>
        </div>
        <div class="hw-topbar__right">
          ${
            viewer.isTeacher
              ? `
            <button class="btn btn--sm ${state.scopedAnnOpen ? "btn--primary" : ""}" type="button" data-action="toggle-scoped-ann">${ICONS.megaphone}<span>公告</span></button>
            ${
              activeItem && activeItem.kind === "homework"
                ? `<button class="btn btn--sm ${state.hwCloneOpen ? "btn--primary" : ""}" type="button" data-action="toggle-hw-clone">跨班克隆</button>`
                : ""
            }
            ${csvUrl ? `<a class="btn btn--sm" href="${safeHref(csvUrl)}" download>导出 CSV</a>` : ""}
            ${
              activeItem && activeItem.kind === "homework" && !activeItem.published
                ? `<button class="btn btn--sm" type="button" data-action="publish-homework" data-class-id="${escapeHtml(cls.class_id)}" data-homework-id="${escapeHtml(activeItem.homeworkId)}">发布作业</button>`
                : ""
            }
            <button class="btn btn--sm btn--primary" type="button" data-nav="create-assignment">${ICONS.plus}<span>新建作业</span></button>
          `
              : ""
          }
        </div>
      </div>
    </header>
  `;

  // Scoped Announcements Strip (compact, only shown when notices exist or teacher opens composer)
  const cloneStripHtml =
    viewer.isTeacher && state.hwCloneOpen && activeItem && activeItem.kind === "homework"
      ? `
      <section class="hw-ann-strip" aria-label="跨班克隆作业">
        <div class="hw-ann-composer">
          ${renderApiBanner(state.hwCloneError)}
          ${state.hwCloneNotice ? renderApiBanner(state.hwCloneNotice, "ok") : ""}
          <form id="form-clone-homework" class="wf-inline-form" data-class-id="${escapeHtml(cls.class_id)}" data-homework-id="${escapeHtml(activeItem.homeworkId)}" novalidate>
            <div class="wf-inline-row" style="align-items: center; flex-wrap: wrap;">
              <strong style="font-size: var(--text-xs);">跨班克隆「${escapeHtml(activeItem.title)}」到：</strong>
              <select class="field-select" name="target_class_id" aria-label="目标班级" required>
                ${classes
                  .map(
                    (c) =>
                      `<option value="${escapeHtml(c.class_id)}" ${c.class_id !== cls.class_id ? "selected" : ""}>${escapeHtml(`${c.academic_year} ${c.grade}年级 ${c.label}`)}</option>`
                  )
                  .join("")}
              </select>
              <input class="field-input" style="max-width: 200px;" type="text" name="new_title" value="${escapeHtml(activeItem.title)}" placeholder="新作业标题（选填）">
              <input class="field-input" style="max-width: 180px;" type="text" name="new_deadline" placeholder="新截止时间 YYYY-MM-DD HH:MM">
              <label class="check-row"><input type="checkbox" name="publish_now" checked><span>克隆后立即发布</span></label>
              <button class="btn btn--primary btn--sm" type="submit" ${state.hwCloneBusy ? "disabled" : ""}>${state.hwCloneBusy ? "克隆中…" : "确认克隆"}</button>
            </div>
          </form>
        </div>
      </section>
    `
      : "";

  const annStripHtml = cloneStripHtml + (
    scopedAnns.length > 0 || (viewer.isTeacher && state.scopedAnnOpen)
      ? `
      <section class="hw-ann-strip" aria-label="班级 / 年级公告">
        ${scopedAnns
          .map(
            (a) => `
          <div class="hw-ann-row">
            <span class="wf-badge ${a.scope_kind === "grade" ? "wf-badge--appeal" : "wf-badge--ext"}">${a.scope_kind === "grade" ? "年级公告" : "班级公告"}</span>
            <strong class="hw-ann-row__title">${escapeHtml(a.title)}</strong>
            <span class="hw-ann-row__body">${escapeHtml(a.body)}</span>
            <span class="cell-code hw-ann-row__meta" title="${escapeHtml(API.formatUnixTime(a.created_at, { includeYear: false }))}">${escapeHtml(a.created_by)} · ${escapeHtml(formatRelativeTime(a.created_at))}</span>
            ${viewer.isTeacher ? `<button class="btn btn--quiet btn--sm" type="button" data-deactivate-scoped-ann="${a.id}">下线</button>` : ""}
          </div>
        `
          )
          .join("")}
        ${
          viewer.isTeacher && state.scopedAnnOpen
            ? `
          <div class="hw-ann-composer">
            ${renderApiBanner(state.scopedAnnForm?.error)}
            ${state.scopedAnnForm?.notice ? renderApiBanner(state.scopedAnnForm.notice, "ok") : ""}
            <form id="form-scoped-announcement" class="wf-inline-form" data-class-id="${escapeHtml(cls.class_id)}" data-grade-scope="${escapeHtml(gradeScope)}" novalidate>
              <div class="wf-inline-row">
                <select class="field-select" name="scope_kind" aria-label="公告范围">
                  <option value="class">当前班级公告</option>
                  <option value="grade">当前年级公告</option>
                </select>
                <select class="field-select" name="severity" aria-label="公告级别">
                  <option value="info">通知</option>
                  <option value="warning">提醒</option>
                  <option value="maintenance">重要</option>
                </select>
                <input class="field-input" type="text" name="title" placeholder="公告标题" required>
              </div>
              <textarea class="field-input" name="body" rows="2" placeholder="输入公告正文…" required></textarea>
              <div class="wf-inline-row" style="justify-content: flex-end;">
                <button class="btn btn--quiet btn--sm" type="button" data-action="toggle-scoped-ann">收起</button>
                <button class="btn btn--primary btn--sm" type="submit" ${state.scopedAnnForm?.busy ? "disabled" : ""}>发布公告</button>
              </div>
            </form>
          </div>
        `
            : ""
        }
      </section>
    `
      : "");

  // Left Assignment Directory Rail
  const assignmentRailHtml = `
    <aside class="hw-rail" aria-label="作业目录">
      <div class="hw-rail__card">
        <div class="hw-rail__head">
          <div class="hw-rail__head-top">
            <h2>作业目录</h2>
            <span class="cell-code page-head__sub">${visibleItems.length}/${items.length}</span>
          </div>
          <input id="hw-list-search" class="field-input hw-rail__search" type="search" value="${escapeHtml(state.hwListSearch || "")}" placeholder="筛选作业或题号…">
          <div class="home-seg-pills hw-rail__filters" role="group" aria-label="作业状态筛选">
            <button class="home-seg-pill" type="button" aria-pressed="${listFilter === "all"}" data-hw-list-filter="all">全部</button>
            <button class="home-seg-pill" type="button" aria-pressed="${listFilter === "open"}" data-hw-list-filter="open">进行中</button>
            <button class="home-seg-pill" type="button" aria-pressed="${listFilter === "ended"}" data-hw-list-filter="ended">已截止</button>
            ${viewer.isTeacher ? `<button class="home-seg-pill" type="button" aria-pressed="${listFilter === "draft"}" data-hw-list-filter="draft">草稿</button>` : ""}
          </div>
        </div>
        <div class="hw-rail__list">
          ${
            visibleItems.length === 0
              ? `<p class="page-head__sub" style="padding: 12px 10px; margin: 0;">${items.length === 0 ? "当前班级暂无作业。" : "无匹配作业。"}</p>`
              : visibleItems
                  .map((it) => {
                    const m = getItemMeta(it);
                    const isActive = activeItem && activeItem.id === it.id;
                    const badgeCls =
                      m.dl.state === "draft"
                        ? "verdict--partial"
                        : m.dl.state === "soon"
                        ? "verdict--tle"
                        : m.dl.state === "ended"
                        ? "verdict--none"
                        : "verdict--ac";
                    return `
                    <button
                      class="hw-nav-item ${isActive ? "is-active" : ""}"
                      type="button"
                      aria-current="${isActive ? "true" : "false"}"
                      data-select-assignment="${escapeHtml(it.id)}"
                    >
                      <span class="hw-nav-item__top">
                        <span class="rule-badge ${badgeCls}">${escapeHtml(m.dl.label)}</span>
                        <span class="cell-code hw-nav-item__cd">${escapeHtml(m.dl.countdown)}</span>
                      </span>
                      <strong class="hw-nav-item__title">${escapeHtml(it.title)}</strong>
                      <span class="hw-nav-item__meta">
                        <span class="cell-code">${m.qCount} 题</span>
                        ${m.allowUpsolving ? `<span class="hw-nav-item__flag">可补交</span>` : ""}
                        ${m.targetTiers.map((t) => renderTierBadge(t)).join("")}
                      </span>
                    </button>
                  `;
                  })
                  .join("")
          }
        </div>
      </div>
    </aside>
  `;

  // Right Main Detail Body
  let detailBodyHtml = "";
  if (viewer.isTeacher && state.classroomTab === "roster") {
    detailBodyHtml = `${renderClassTiersPanelHtml(state, cls)}${renderSchoolRosterPanelHtml(state)}`;
  } else if (!activeItem) {
    detailBodyHtml = renderStatePanel({
      title: "当前班级暂无作业",
      description: viewer.isTeacher ? "点击右上角「新建作业」布置题目。" : "等待任课教师发布作业。",
      actionsHtml: viewer.isTeacher ? `<button class="btn btn--primary" type="button" data-nav="create-assignment">新建作业</button>` : "",
    });
  } else if (viewer.isTeacher && state.classroomTab === "appeals") {
    detailBodyHtml = renderAppealsTabHtml(state, ctx, cls, activeItem, wfAid);
  } else if (viewer.isTeacher && state.classroomTab === "analytics") {
    detailBodyHtml = `
      ${
        activeItem.kind === "homework" && (activeItem.questions || []).length > 1
          ? `
        <div class="analytics-q-strip" role="tablist" aria-label="按题目查看标签统计">
          ${(activeItem.questions || [])
            .map((q, idx) => {
              const qPid = activeItem.problems?.[idx]?.problem_id || q.assignment_id;
              const qTitle = ctx.getProblemTitle(qPid);
              const isSelected = (state.analysisQuestionIdx || 0) === idx;
              return `
                <button class="diff-chip" type="button" role="tab" aria-selected="${isSelected}" aria-pressed="${isSelected}" data-analysis-q-idx="${idx}">
                  <span>第 ${idx + 1} 题</span>
                  <span class="cell-code">${escapeHtml(qPid)}</span>
                  ${qTitle ? `<span>${escapeHtml(qTitle)}</span>` : ""}
                </button>
              `;
            })
            .join("")}
        </div>
      `
          : ""
      }
      <div class="analytics-grid">
        <div>
          <h2 style="margin-bottom: var(--space-sm);">标签通过统计</h2>
          <div class="table-wrap">
            <table class="data-table">
              <thead>
                <tr>
                  <th>算法标签</th>
                  <th class="num">题数</th>
                  <th class="num">尝试</th>
                  <th class="num">有判定人数</th>
                  <th class="num">通过 / 尝试</th>
                </tr>
              </thead>
              <tbody>
                ${
                  (ana?.aggregate?.tags || []).length === 0
                    ? `<tr><td colspan="5">暂无聚合标签统计。</td></tr>`
                    : (ana.aggregate.tags || [])
                        .map(
                          (t) => `
                      <tr class="${state.highlightedEvidenceId === t.evidence_id ? "is-highlighted" : ""}">
                        <td><span class="tag-pill">${escapeHtml(t.tag)}</span></td>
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

        <aside class="insight-panel" aria-label="教学建议">
          <div class="tray__head">
            <h2 class="tray__title">教学建议</h2>
            <div class="ai-action-row__controls">
              <span class="ai-status">${escapeHtml(modelStatusLabel[modelStatus] || modelStatus)}</span>
              <button class="btn btn--sm" type="button" data-action="request-ai-analysis" ${state.live.analysisBusy || modelStatus === "disabled" ? "disabled" : ""}>${state.live.analysisBusy ? "生成中…" : "生成建议"}</button>
            </div>
          </div>
          <div class="insight-panel__inner">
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
                    <div style="display: flex; flex-wrap: wrap; gap: 4px;">
                      ${(ins.evidence_ids || [])
                        .map((eid) => `<button class="evidence-btn" type="button" data-evidence="${escapeHtml(eid)}">证据 <code>${escapeHtml(eid)}</code></button>`)
                        .join("")}
                    </div>
                  </li>
                `
                  )
                  .join("")}
              </ul>
            `
                : `<p class="page-head__sub">${
                    modelStatus === "disabled"
                      ? "当前未开启学情参考服务，仅展示上方聚合标签统计。"
                      : modelStatus === "no_evidence"
                      ? "当前班级的有效作答与重试样本尚不足。"
                      : modelStatus === "failed"
                      ? `参考生成失败（${escapeHtml(JSON.stringify(ana?.model?.error || ""))}）。`
                      : "点击「生成建议」基于标签统计生成教学参考。"
                  }</p>`
            }
          </div>
        </aside>
      </div>
      ${(() => {
        const qIdx = state.analysisQuestionIdx || 0;
        const plagAssignId = activeItem.kind === "homework"
          ? (activeItem.questions?.[qIdx]?.assignment_id || activeItem.id)
          : activeItem.id;
        const plagPid = activeItem.kind === "homework"
          ? (activeItem.problems?.[qIdx]?.problem_id || plagAssignId)
          : activeItem.problemId;
        const ecReport = state.live.errorClusters && state.live.errorClusters._key === `${cls.class_id}:${plagAssignId}`
          ? state.live.errorClusters
          : null;
        const rkData = state.live.reviewKit && state.live.reviewKit._key === `${cls.class_id}:${plagAssignId}`
          ? state.live.reviewKit
          : null;
        const aiReady = Boolean(state.live.aiStatus?.configured);
        const reviewKitSection = `
          <section class="tray" data-print-target="review-kit" style="margin-top: var(--space-md);" aria-label="错误聚类与自动讲评教案">
            <div class="tray__head">
              <div>
                <h2 class="tray__title">错误聚类与讲评教案</h2>
                <p class="page-head__sub">按失败测试点、判定类型、编译签名与 AST 结构聚类高频错因，生成 Markdown 教案。</p>
              </div>
              <div data-print-hide="1" style="display: inline-flex; align-items: center; gap: 8px; flex-wrap: wrap;">
                ${
                  aiReady
                    ? `<label class="check-row" style="font-size: var(--text-xs);"><input id="rk-use-ai" type="checkbox" ${state.reviewKitUseAi ? "checked" : ""}><span>AI 润色讲评要点</span></label>`
                    : ""
                }
                <button class="btn btn--sm" type="button" data-action="load-error-clusters" data-class-id="${escapeHtml(cls.class_id)}" data-assignment-id="${escapeHtml(plagAssignId)}" ${state.live.errorClustersBusy ? "disabled" : ""}>${state.live.errorClustersBusy ? "分析中…" : "分析高频错因"}</button>
                <button class="btn btn--primary btn--sm" type="button" data-action="generate-review-kit" data-class-id="${escapeHtml(cls.class_id)}" data-assignment-id="${escapeHtml(plagAssignId)}" ${state.live.reviewKitBusy ? "disabled" : ""}>${state.live.reviewKitBusy ? "生成教案中…" : "生成讲评教案"}</button>
              </div>
            </div>
            <div class="tray__card">
              ${state.live.errorClustersError ? renderApiBanner(state.live.errorClustersError, "error") : ""}
              ${state.live.reviewKitNotice ? renderApiBanner(state.live.reviewKitNotice, "ok") : ""}
              ${
                ecReport && (ecReport.clusters || []).length > 0
                  ? `
                <div class="clar-stack">
                  ${ecReport.clusters
                    .map(
                      (cl) => `
                    <article class="clar-card">
                      <div class="clar-card__head">
                        <div style="display: inline-flex; flex-wrap: wrap; align-items: center; gap: 6px;">
                          <span class="rule-badge verdict--wa">${escapeHtml(cl.cluster_id)}</span>
                          <strong>${escapeHtml(cl.label)}</strong>
                          <span class="metric-pill">共 ${cl.student_count} 人 · 占 ${(cl.student_ratio_bp / 100).toFixed(1)}%</span>
                          <span class="inline-code-pill">${escapeHtml(formatLangLabel(cl.language))}</span>
                        </div>
                      </div>
                      <div class="page-head__sub">${escapeHtml(cl.diagnosis_hint)}</div>
                      ${
                        cl.anonymized_excerpt
                          ? `<details><summary class="page-head__sub" style="cursor: pointer;">脱敏典型片段</summary><pre class="hack-code-pre">${escapeHtml(cl.anonymized_excerpt)}</pre></details>`
                          : ""
                      }
                    </article>
                  `
                    )
                    .join("")}
                </div>
              `
                  : `<p class="page-head__sub">暂无高频错误聚类（当前无未通过提交或尚未分析）。</p>`
              }
              ${
                rkData
                  ? `
                <div style="margin-top: var(--space-md);">
                  <div class="toolbar" data-print-hide="1" style="justify-content: space-between; margin-bottom: var(--space-xs);">
                    <span class="rule-badge ${rkData.ai_enhanced ? "verdict--ac" : "verdict--none"}">${rkData.ai_enhanced ? `AI 增强 (${escapeHtml(rkData.ai_model || "")})` : "确定性模板生成"}</span>
                    <div style="display: inline-flex; gap: 6px; flex-wrap: wrap;">
                      <button class="btn btn--sm" type="button" data-action="copy-review-kit">复制 Markdown</button>
                      <button class="btn btn--sm" type="button" data-action="download-review-kit">下载 .md</button>
                      <button class="btn btn--sm" type="button" data-action="print-review-kit">打印教案</button>
                    </div>
                  </div>
                  <div class="review-kit-doc statement-body">
                    ${renderMarkdownCached(rkData.markdown || "")}
                  </div>
                </div>
              `
                  : ""
              }
            </div>
          </section>
        `;
        return reviewKitSection + renderPlagiarismPanelHtml(state, {
          scopeKind: "assignment",
          classId: cls.class_id,
          assignmentId: plagAssignId,
          problems: plagPid ? [{ problemId: plagPid, label: plagPid }] : [],
          title: "班级作业两两查重（AST 结构比对）",
        });
      })()}
    `;
  } else if (viewer.isTeacher && activeItem.kind === "homework" && !activeItem.published) {
    detailBodyHtml = renderStatePanel({
      title: "该作业处于草稿状态",
      description: "尚未向班级学生发布。发布后学生可见题面，并开始统计核分与错因分析。",
      actionsHtml: `<button class="btn btn--primary" type="button" data-action="publish-homework" data-class-id="${escapeHtml(cls.class_id)}" data-homework-id="${escapeHtml(activeItem.homeworkId)}">立即发布作业</button>`,
    });
  } else if (viewer.isTeacher) {
    // Teacher Grading Matrix
    detailBodyHtml = `
      ${
        learners.length > 0
          ? `
        <div class="hw-summary-bar" aria-label="作业提交汇总">
          <div class="hw-summary-bar__prog">
            <span class="hw-summary-bar__label">提交进度</span>
            <strong class="cell-code">${submittedCount} / ${learners.length} (${submitPct}%)</strong>
            <div class="meter-track hw-summary-bar__track" role="progressbar" aria-valuenow="${submitPct}" aria-valuemin="0" aria-valuemax="100" aria-label="作业提交率">
              <div class="meter-fill" style="width: ${submitPct}%;"></div>
            </div>
          </div>
          <div class="hw-summary-bar__nums">
            <span class="home-stat-chip"><span>按时满分</span><strong>${fullOnTimeCount}</strong></span>
            <span class="home-stat-chip"><span>仅补交</span><strong>${lateOnlyCount}</strong></span>
            <span class="home-stat-chip ${revNeededCount > 0 ? "is-accent" : ""}"><span>待订正</span><strong>${revNeededCount}</strong></span>
            ${extCount > 0 ? `<span class="home-stat-chip"><span>已延期</span><strong>${extCount}</strong></span>` : ""}
            ${faultCount > 0 ? `<span class="home-stat-chip is-accent"><span>异常/待判</span><strong>${faultCount}</strong></span>` : ""}
          </div>
        </div>
      `
          : ""
      }

      ${
        activeItem.kind === "homework" && (activeItem.questions || []).length > 0
          ? `
        <div class="hw-q-pills" aria-label="作业包含题目">
          ${(activeItem.questions || [])
            .map((q, idx) => {
              const qProb = activeItem.problems?.[idx];
              const pid = qProb?.problem_id || q.assignment_id;
              const pTitle = ctx.getProblemTitle(pid);
              return `
              <button class="hw-q-pill" type="button" data-open-live-assignment="${escapeHtml(q.assignment_id)}" data-live-class="${escapeHtml(cls.class_id)}" data-live-problem="${escapeHtml(pid)}" data-live-homework="1" title="查看题面：${escapeHtml(pid)}">
                <span class="cell-code">Q${q.position ?? idx + 1}</span>
                <strong>${escapeHtml(pid)}</strong>
                ${pTitle ? `<span>${escapeHtml(pTitle)}</span>` : ""}
              </button>
            `;
            })
            .join("")}
        </div>
      `
          : ""
      }

      <div class="hw-filter-bar" role="region" aria-label="学生筛选">
        <div class="home-seg-pills" role="group" aria-label="按状态筛选学生">
          ${[
            ["all", `全部 (${learners.length})`],
            ["unsubmitted", `未交 (${learners.length - submittedCount})`],
            ["not_full", `未满分 (${learners.length - fullOnTimeCount})`],
            ["full", `按时满分 (${fullOnTimeCount})`],
            ["late", `补交 (${lateOnlyCount})`],
            ["revision", `订正 (${revNeededCount})`],
            ["extended", `延期 (${extCount})`],
          ]
            .map(
              ([k, lbl]) =>
                `<button class="home-seg-pill" type="button" aria-pressed="${learnerFilter === k}" data-hw-learner-filter="${k}">${lbl}</button>`
            )
            .join("")}
        </div>
        <div class="hw-filter-bar__right">
          ${
            tierByLearner.size > 0
              ? `
            <select id="hw-learner-tier" class="field-select hw-tier-select" aria-label="按分层筛选">
              <option value="all" ${learnerTierFilter === "all" ? "selected" : ""}>全部层级</option>
              <option value="foundation" ${learnerTierFilter === "foundation" ? "selected" : ""}>基础层</option>
              <option value="standard" ${learnerTierFilter === "standard" ? "selected" : ""}>标准层</option>
              <option value="advanced" ${learnerTierFilter === "advanced" ? "selected" : ""}>提高层</option>
            </select>
          `
              : ""
          }
          <input id="hw-learner-search" class="field-input hw-search-input" type="search" value="${escapeHtml(state.hwLearnerSearch || "")}" placeholder="搜索学生账号…">
        </div>
      </div>

      ${(() => {
        const selSet = state.hwSelectedLearners instanceof Set ? state.hwSelectedLearners : new Set();
        const visibleIds = visibleLearners.map((x) => x.row.learner_id);
        const allChecked = visibleIds.length > 0 && visibleIds.every((id) => selSet.has(id));
        const selectedList = Array.from(selSet);
        const batchAction = state.hwBatchAction || "request_revision";
        const batchBar =
          selectedList.length > 0 && wfAid
            ? `
          <div class="ops-subpanel" style="margin-bottom: var(--space-sm);">
            ${renderApiBanner(state.hwBatchError)}
            ${state.hwBatchNotice ? renderApiBanner(state.hwBatchNotice, "ok") : ""}
            <form id="form-hw-batch-workflow" class="wf-inline-form" data-class-id="${escapeHtml(cls.class_id)}" data-assignment-id="${escapeHtml(wfAid)}" novalidate>
              <div class="wf-inline-row" style="align-items: center; flex-wrap: wrap;">
                <span class="rule-badge verdict--partial">已选 ${selectedList.length} 名学生</span>
                <select id="hw-batch-action" class="field-select" name="action" aria-label="批量操作类型">
                  <option value="request_revision" ${batchAction === "request_revision" ? "selected" : ""}>批量要求订正</option>
                  <option value="set_extension" ${batchAction === "set_extension" ? "selected" : ""}>批量个别延期</option>
                </select>
                ${
                  batchAction === "set_extension"
                    ? `<input class="field-input" style="max-width: 185px;" type="text" name="extended_deadline" placeholder="延期至 YYYY-MM-DD HH:MM" required>`
                    : ""
                }
                <input class="field-input" style="flex: 1; min-width: 160px;" type="text" name="note" placeholder="${batchAction === "set_extension" ? "延期说明（选填）" : "订正要求说明（选填）"}">
                <button class="btn btn--primary btn--sm" type="submit" ${state.hwBatchBusy ? "disabled" : ""}>${state.hwBatchBusy ? "执行中…" : "执行批量处理"}</button>
                <button class="btn btn--quiet btn--sm" type="button" data-action="hw-clear-selection">清空选择</button>
              </div>
            </form>
          </div>
        `
            : "";
        return `
      ${batchBar}
      <section class="home-panel" aria-label="按人核分矩阵">
        <div class="home-panel__body home-panel__body--table">
          <div class="home-table-wrap">
            <table class="home-table hw-matrix-table">
              <thead>
                <tr>
                  <th style="width: 34px;"><input type="checkbox" data-hw-select-all="1" ${allChecked ? "checked" : ""} aria-label="全选当前列表学生"></th>
                  <th style="min-width: 148px;">学生</th>
                  <th style="min-width: 132px;">状态与流程</th>
                  ${
                    showMatrixCols
                      ? qReports
                          .map((q, idx) => {
                            const pid = q.problem_id || activeItem.problems?.[idx]?.problem_id || `Q${idx + 1}`;
                            return `<th class="num" style="width: 78px;" title="${escapeHtml(pid)}">Q${idx + 1} · ${escapeHtml(pid)}</th>`;
                          })
                          .join("")
                      : ""
                  }
                  <th class="num" style="width: 132px;">按时成绩</th>
                  <th class="num hide-sm" style="width: 82px;">补交</th>
                  <th class="num" style="width: 72px;">核对</th>
                </tr>
              </thead>
              <tbody>
                ${
                  visibleLearners.length === 0
                    ? `<tr><td colspan="${showMatrixCols ? 6 + qReports.length : 6}" class="home-empty-inline">${learners.length === 0 ? "暂无学生核分数据。" : "当前筛选条件下无匹配学生。"}</td></tr>`
                    : visibleLearners
                        .map(({ row, sum, tier, rev, ext }) => {
                          let statusText = "未交";
                          let statusCls = "verdict--none";
                          if (sum.hasSysErr) {
                            statusText = "系统异常";
                            statusCls = "verdict--sys";
                          } else if (sum.hasPending) {
                            statusText = "评测中";
                            statusCls = "verdict--running";
                          } else if (sum.isLateOnly) {
                            statusText = "截止后补交";
                            statusCls = "verdict--upsolve";
                          } else if (sum.isFullOnTime) {
                            statusText = "按时通过";
                            statusCls = "verdict--ac";
                          } else if (sum.hasSubmission) {
                            statusText = "已提交";
                            statusCls = "verdict--partial";
                          }
                          const scoreDisp = sum.onTimeScore !== null
                            ? activeItem.kind === "homework" && sum.maxScore
                              ? `${sum.onTimeScore}/${sum.maxScore}`
                              : `${sum.onTimeScore}`
                            : "—";
                          return `
                          <tr class="row-clickable" data-inspect-learner="${escapeHtml(row.learner_id)}" data-live-class="${escapeHtml(cls.class_id)}" data-live-assignment="${escapeHtml(sum.subAssignmentId || wfAid || activeItem.id)}" data-inspect-sub="${escapeHtml(sum.subId || "")}">
                            <td><input type="checkbox" data-hw-select-learner="${escapeHtml(row.learner_id)}" ${selSet.has(row.learner_id) ? "checked" : ""} aria-label="选择 ${escapeHtml(row.learner_id)}"></td>
                            <td>
                              <div class="learner-cell-meta">
                                ${renderUserAvatar(row.learner_id, row.learner_id, "xs")}
                                <span class="cell-code">${escapeHtml(row.learner_id)}</span>
                                ${tier ? renderTierBadge(tier) : ""}
                              </div>
                            </td>
                            <td>
                              <div class="learner-cell-meta">
                                <span class="rule-badge ${statusCls}">${escapeHtml(statusText)}</span>
                                ${rev ? renderRevisionBadge(rev.status) : ""}
                                ${ext ? `<span class="wf-badge wf-badge--ext">已延期</span>` : ""}
                              </div>
                            </td>
                            ${
                              showMatrixCols
                                ? sum.qCells
                                    .map((qc) => {
                                      let pillCls = "hw-cell-pill--empty";
                                      let pillText = "—";
                                      if (qc.hasSysErr) {
                                        pillCls = "hw-cell-pill--err";
                                        pillText = "ERR";
                                      } else if (qc.hasPending) {
                                        pillCls = "hw-cell-pill--warn";
                                        pillText = "…";
                                      } else if (qc.otBp !== null) {
                                        pillCls = qc.otBp >= 10000 ? "hw-cell-pill--ac" : "hw-cell-pill--warn";
                                        pillText = String(qc.otScore);
                                      } else if (qc.ltBp !== null) {
                                        pillCls = "hw-cell-pill--late";
                                        pillText = `补${qc.ltScore}`;
                                      }
                                      return `
                                      <td class="num">
                                        <button
                                          class="hw-cell-pill ${pillCls}"
                                          type="button"
                                          data-inspect-learner="${escapeHtml(row.learner_id)}"
                                          data-live-class="${escapeHtml(cls.class_id)}"
                                          data-live-assignment="${escapeHtml(qc.assignmentId)}"
                                          data-inspect-sub="${escapeHtml(qc.subId)}"
                                          data-inspect-problem-id="${escapeHtml(qc.problemId)}"
                                          title="核对 ${escapeHtml(row.learner_id)} · ${escapeHtml(qc.problemId)}"
                                        >${escapeHtml(pillText)}</button>
                                      </td>
                                    `;
                                    })
                                    .join("")
                                : ""
                            }
                            <td class="num">
                              <div class="hw-score-cell">
                                <span class="cell-code">${scoreDisp}</span>
                                <span class="home-mini-meter" aria-hidden="true"><span style="width: ${sum.pct}%;"></span></span>
                              </div>
                            </td>
                            <td class="num cell-code hide-sm">${sum.lateScore !== null ? sum.lateScore : "—"}</td>
                            <td class="num">
                              <button class="btn btn--quiet btn--sm" type="button" data-inspect-learner="${escapeHtml(row.learner_id)}" data-live-class="${escapeHtml(cls.class_id)}" data-live-assignment="${escapeHtml(sum.subAssignmentId || wfAid || activeItem.id)}" data-inspect-sub="${escapeHtml(sum.subId || "")}">详情</button>
                            </td>
                          </tr>
                        `;
                        })
                        .join("")
                }
              </tbody>
            </table>
          </div>
        </div>
      </section>
    `;
      })()}
    `;
  } else {
    // Student View
    const myId = state.live.viewer?.id || "";
    const myRev = revByLearner.get(myId) || null;
    const myExt = extByLearner.get(myId) || null;
    const myAppeals = (wf?.appeals || []).filter((a) => a.learner_id === myId);
    const needsRevision = myRev && (myRev.status === "required" || myRev.status === "rejected");

    const studentRows =
      activeItem.kind === "homework"
        ? (activeItem.questions || []).map((q, idx) => {
            const qProb = activeItem.problems?.[idx];
            const pid = qProb?.problem_id || q.assignment_id;
            const probObj = (state.live.problems || []).find((p) => p.id === pid);
            const qGrade = grade?.questions?.[idx];
            const otBp = qGrade?.on_time?.score_basis_points ?? null;
            const ltBp = qGrade?.late?.score_basis_points ?? null;
            return {
              pos: q.position ?? idx + 1,
              assignmentId: q.assignment_id,
              problemId: pid,
              title: ctx.getProblemTitle(pid) || probObj?.title || "",
              difficulty: probObj?.difficulty || "",
              tags: probObj?.tags || [],
              otBp,
              ltBp,
              otScore: otBp !== null ? API.formatBasisPoints(otBp) : null,
              ltScore: ltBp !== null ? API.formatBasisPoints(ltBp) : null,
              subId: qGrade?.on_time?.submission_id || qGrade?.late?.submission_id || null,
              isHomework: true,
            };
          })
        : [
            (() => {
              const pid = activeItem.problemId;
              const probObj = (state.live.problems || []).find((p) => p.id === pid);
              const otBp = grade?.on_time?.score_basis_points ?? null;
              const ltBp = grade?.late?.score_basis_points ?? null;
              return {
                pos: 1,
                assignmentId: activeItem.id,
                problemId: pid,
                title: ctx.getProblemTitle(pid) || probObj?.title || "",
                difficulty: probObj?.difficulty || "",
                tags: probObj?.tags || [],
                otBp,
                ltBp,
                otScore: otBp !== null ? API.formatBasisPoints(otBp) : null,
                ltScore: ltBp !== null ? API.formatBasisPoints(ltBp) : null,
                subId: grade?.on_time?.submission_id || grade?.late?.submission_id || null,
                isHomework: false,
              };
            })(),
          ];

    const totalPossibleBp = studentRows.length * 10000;
    const bestEarnedBp = studentRows.reduce((acc, r) => acc + Math.max(r.otBp ?? 0, r.ltBp ?? 0), 0);
    const fullSolvedCount = studentRows.filter((r) => (r.otBp ?? 0) >= 10000 || (r.ltBp ?? 0) >= 10000).length;
    const studentPct = totalPossibleBp > 0 ? Math.min(100, Math.round((bestEarnedBp / totalPossibleBp) * 100)) : 0;
    const showAppealForm = Boolean(state.appealComposerOpen || state.appealForm.error || state.appealForm.notice || state.appealForm.reason);

    detailBodyHtml = `
      <div class="hw-summary-bar" aria-label="我的完成进度">
        <div class="hw-summary-bar__prog">
          <span class="hw-summary-bar__label">完成进度</span>
          <strong class="cell-code">${API.formatBasisPoints(bestEarnedBp) ?? 0} / ${studentRows.length * 100} 分 · ${fullSolvedCount}/${studentRows.length} 题满分</strong>
          <div class="meter-track hw-summary-bar__track" role="progressbar" aria-valuenow="${studentPct}" aria-valuemin="0" aria-valuemax="100" aria-label="作业完成进度">
            <div class="meter-fill" style="width: ${studentPct}%;"></div>
          </div>
        </div>
        <div class="hw-summary-bar__nums">
          ${myExt ? `<span class="wf-badge wf-badge--ext">已延期至 ${escapeHtml(API.formatUnixTime(myExt.extended_deadline, { includeSeconds: false }))}</span>` : ""}
          ${myRev ? renderRevisionBadge(myRev.status) : ""}
        </div>
      </div>

      ${
        needsRevision
          ? `
        <div class="hw-revision-alert" role="status">
          <div class="hw-revision-alert__left">
            ${renderRevisionBadge(myRev.status)}
            <strong>${myRev.status === "rejected" ? "订正被退回，请继续修改后重新提交" : "教师已发起作业订正要求"}</strong>
            ${myRev.teacher_note ? `<span class="page-head__sub">${escapeHtml(myRev.teacher_note)}</span>` : ""}
          </div>
          ${
            studentRows[0]
              ? `<button class="btn btn--primary btn--sm" type="button" data-open-live-assignment="${escapeHtml(studentRows[0].assignmentId)}" data-live-class="${escapeHtml(cls.class_id)}" data-live-problem="${escapeHtml(studentRows[0].problemId)}" ${studentRows[0].isHomework ? 'data-live-homework="1"' : ""}>去订正</button>`
              : ""
          }
        </div>
      `
          : ""
      }

      <section class="home-panel" aria-label="作业题目列表">
        <div class="home-panel__body home-panel__body--table">
          <div class="home-table-wrap">
            <table class="home-table">
              <thead>
                <tr>
                  <th style="width: 52px;">#</th>
                  <th>题目与难度</th>
                  <th style="width: 108px;">状态</th>
                  <th class="num" style="width: 120px;">按时成绩</th>
                  <th class="num hide-sm" style="width: 82px;">迟交分</th>
                  <th class="num" style="width: 158px;">操作</th>
                </tr>
              </thead>
              <tbody>
                ${studentRows
                  .map((r) => {
                    let sLabel = "未作答";
                    let sCls = "verdict--none";
                    if ((r.otBp ?? 0) >= 10000) {
                      sLabel = "按时满分";
                      sCls = "verdict--ac";
                    } else if (r.otBp !== null) {
                      sLabel = "部分得分";
                      sCls = "verdict--partial";
                    } else if ((r.ltBp ?? 0) >= 10000) {
                      sLabel = "补交满分";
                      sCls = "verdict--upsolve";
                    } else if (r.ltBp !== null) {
                      sLabel = "已补交";
                      sCls = "verdict--upsolve";
                    }
                    const rowPct = r.otBp !== null ? Math.min(100, Math.round(r.otBp / 100)) : 0;
                    const ctaLabel = needsRevision ? "去订正" : r.subId ? "继续作答" : "开始作答";
                    return `
                    <tr>
                      <td class="cell-code">#${r.pos}</td>
                      <td>
                        <div class="home-table__title-cell">
                          <span class="cell-code">${escapeHtml(r.problemId)}</span>
                          <button class="home-table__title" type="button" data-open-live-assignment="${escapeHtml(r.assignmentId)}" data-live-class="${escapeHtml(cls.class_id)}" data-live-problem="${escapeHtml(r.problemId)}" ${r.isHomework ? 'data-live-homework="1"' : ""}>${escapeHtml(r.title || r.problemId)}</button>
                          ${r.difficulty ? renderDifficultyBadge(r.difficulty) : ""}
                          ${(r.tags || []).slice(0, 1).map((t) => `<span class="tag-chip hide-sm">${escapeHtml(t)}</span>`).join("")}
                        </div>
                      </td>
                      <td><span class="rule-badge ${sCls}">${escapeHtml(sLabel)}</span></td>
                      <td class="num">
                        <div class="hw-score-cell">
                          <span class="cell-code">${r.otScore !== null ? r.otScore : "—"}</span>
                          <span class="home-mini-meter" aria-hidden="true"><span style="width: ${rowPct}%;"></span></span>
                        </div>
                      </td>
                      <td class="num cell-code hide-sm">${r.ltScore !== null ? r.ltScore : "—"}</td>
                      <td class="num">
                        <div class="learner-cell-meta" style="justify-content: flex-end;">
                          ${r.subId ? `<button class="btn btn--quiet btn--sm" type="button" data-student-inspect-annotations="${escapeHtml(r.subId)}" data-live-class="${escapeHtml(cls.class_id)}" data-live-assignment="${escapeHtml(r.assignmentId)}" data-live-problem="${escapeHtml(r.problemId)}">查看批注</button>` : ""}
                          <button class="btn ${needsRevision || !r.subId ? "btn--primary" : "btn--sm"} btn--sm" type="button" data-open-live-assignment="${escapeHtml(r.assignmentId)}" data-live-class="${escapeHtml(cls.class_id)}" data-live-problem="${escapeHtml(r.problemId)}" ${r.isHomework ? 'data-live-homework="1"' : ""}>${ctaLabel}</button>
                        </div>
                      </td>
                    </tr>
                  `;
                  })
                  .join("")}
              </tbody>
            </table>
          </div>
        </div>
      </section>

      ${
        wfAid
          ? `
        <section class="home-panel" aria-label="成绩申诉" style="margin-top: var(--space-md);">
          <div class="home-panel__head">
            <div class="home-panel__head-left">
              <h2 class="home-panel__title">成绩申诉</h2>
              ${myAppeals.length > 0 ? `<span class="cell-code home-panel__count">${myAppeals.length}</span>` : ""}
            </div>
            <button class="btn btn--sm ${showAppealForm ? "btn--quiet" : ""}" type="button" data-action="toggle-appeal-form">${showAppealForm ? "收起表单" : "发起成绩申诉"}</button>
          </div>
          <div class="home-panel__body">
            ${
              showAppealForm
                ? `
              <div style="margin-bottom: ${myAppeals.length > 0 ? "12px" : "0"};">
                ${renderApiBanner(state.appealForm.error)}
                ${state.appealForm.notice ? renderApiBanner(state.appealForm.notice, "ok") : ""}
                <form id="form-create-appeal" class="wf-inline-form" data-live-class="${escapeHtml(cls.class_id)}" data-live-assignment="${escapeHtml(wfAid)}" novalidate>
                  ${
                    activeItem.kind === "homework" && (activeItem.questions || []).length > 1
                      ? `
                    <div class="form-field">
                      <label for="appeal-question">选择申诉题目</label>
                      <select id="appeal-question" class="field-select" data-wf-q-select="1">
                        ${(activeItem.questions || [])
                          .map((q, idx) => {
                            const qPid = activeItem.problems?.[idx]?.problem_id || q.assignment_id;
                            return `<option value="${idx}" ${(state.workflowQuestionIdx || 0) === idx ? "selected" : ""}>第 ${idx + 1} 题 · ${escapeHtml(qPid)}</option>`;
                          })
                          .join("")}
                      </select>
                    </div>
                  `
                      : ""
                  }
                  <div class="form-field">
                    <label for="appeal-reason">申诉原因</label>
                    <textarea id="appeal-reason" class="field-input" rows="2" placeholder="说明申诉理由（测试用例疑义、延迟判定或人工复核诉求）…" required>${escapeHtml(state.appealForm.reason || "")}</textarea>
                  </div>
                  <div class="wf-inline-row" style="justify-content: flex-end;">
                    <button class="btn btn--primary btn--sm" type="submit" ${state.appealForm.busy ? "disabled" : ""}>提交申诉</button>
                  </div>
                </form>
              </div>
            `
                : myAppeals.length === 0
                ? `<p class="page-head__sub" style="margin: 0;">对自动判分或截止判定有异议时，可点击右上角发起复核申诉。</p>`
                : ""
            }
            ${
              myAppeals.length > 0
                ? `
              <div class="appeals-stack">
                ${myAppeals
                  .map((ap) => {
                    const badge =
                      ap.status === "open"
                        ? `<span class="wf-badge wf-badge--appeal">待处理</span>`
                        : ap.status === "approved"
                        ? `<span class="wf-badge wf-badge--approved">已通过申诉</span>`
                        : `<span class="wf-badge wf-badge--rejected">已驳回</span>`;
                    const overrideDisp =
                      ap.override_score_bp !== null && ap.override_score_bp !== undefined
                        ? `<span class="wf-badge wf-badge--approved">改分为 ${API.formatBasisPoints(ap.override_score_bp)} 分</span>`
                        : "";
                    return `
                    <div class="appeal-card">
                      <div class="appeal-card__inner">
                        <div class="appeal-card__head">
                          <div class="learner-cell-meta">${badge}${overrideDisp}</div>
                          <span class="cell-code page-head__sub" title="${escapeHtml(API.formatUnixTime(ap.created_at, { includeSeconds: true }))}">${escapeHtml(formatRelativeTime(ap.created_at))}</span>
                        </div>
                        <p class="appeal-card__reason">${escapeHtml(ap.reason)}</p>
                        ${ap.teacher_reply ? `<div class="appeal-card__reply"><strong>教师回复</strong>：${escapeHtml(ap.teacher_reply)}</div>` : ""}
                      </div>
                    </div>
                  `;
                  })
                  .join("")}
              </div>
            `
                : ""
            }
          </div>
        </section>
      `
          : ""
      }
    `;
  }

  return `
    ${topBarHtml}
    ${renderApiBanner(state.live.classroomError)}
    ${annStripHtml}

    <div class="hw-shell">
      ${assignmentRailHtml}
      <div class="hw-main">
        ${
          activeItem || viewer.isTeacher
            ? `
          <div class="hw-detail-head">
            <div class="hw-detail-head__info">
              ${
                activeItem && activeMeta
                  ? `
                <div class="hw-detail-head__title-row">
                  <h2>${escapeHtml(activeItem.title)}</h2>
                  <span class="rule-badge ${activeMeta.dl.state === "draft" ? "verdict--partial" : activeMeta.dl.state === "soon" ? "verdict--tle" : activeMeta.dl.state === "ended" ? "verdict--none" : "verdict--ac"}">${escapeHtml(activeMeta.dl.label)}</span>
                  ${activeMeta.allowUpsolving ? `<span class="metric-pill">允许补交</span>` : ""}
                  ${activeMeta.targetTiers.map((t) => renderTierBadge(t)).join("")}
                </div>
                <div class="hw-detail-head__meta">
                  <span>截止 <code class="cell-code">${escapeHtml(activeItem.deadline)}</code></span>
                  <span>·</span>
                  <span>${escapeHtml(activeMeta.dl.countdown)}</span>
                  <span>·</span>
                  <span>${activeMeta.qCount} 题</span>
                </div>
              `
                  : `<div class="hw-detail-head__title-row"><h2>${escapeHtml(`${cls.academic_year} ${cls.grade}年级 ${cls.label}班`)}</h2></div>`
              }
            </div>
            ${
              viewer.isTeacher
                ? `
              <div class="tablist hw-tablist" role="tablist" aria-label="教师报告子视图">
                <button class="tab" type="button" role="tab" aria-selected="${state.classroomTab === "grading"}" data-class-tab="grading">按人核分</button>
                <button class="tab" type="button" role="tab" aria-selected="${state.classroomTab === "analytics"}" data-class-tab="analytics">错因与分析</button>
                <button class="tab" type="button" role="tab" aria-selected="${state.classroomTab === "appeals"}" data-class-tab="appeals">成绩申诉${openAppealsCount > 0 ? `<span class="tab__count">${openAppealsCount}</span>` : ""}</button>
                <button class="tab" type="button" role="tab" aria-selected="${state.classroomTab === "roster"}" data-class-tab="roster">分层与名册</button>
              </div>
            `
                : ""
            }
          </div>
        `
            : ""
        }
        ${detailBodyHtml}
      </div>
    </div>
  `;
}

// ─── View 12: Judge Ops Console ──────────────────────────────────────────
export function renderOpsView(state, ctx) {
  const viewer = ctx.getViewer();
  if (!viewer.isTeacher) {
    return `
      <header class="page-head"><div class="page-head__title"><h1>判题运维</h1></div></header>
      ${renderStatePanel({
        title: "无运维访问权限",
        description: "请使用授权教师或运维账号登录。",
        actionsHtml: `<button class="btn btn--primary" type="button" data-nav="auth">前往登录</button>`,
      })}
    `;
  }

  const ops = state.ops;
  const sub = ops.sub;
  const healthBadge = ops.health
    ? ops.health.ok
      ? `<span class="rule-badge verdict--ac">服务正常</span>`
      : `<span class="rule-badge verdict--sys">异常不可用</span>`
    : `<span class="rule-badge verdict--none">未检测</span>`;
  const qs = ops.queueStatus;
  const outcomeLabel = (o) => ({
    requeued: "已入队重判",
    already_requested: "该幂等请求已受理",
    revision_changed: "当前判题版本已变更",
  }[o] || o || "已入队");

  return `
    <header class="page-head">
      <div class="page-head__title"><h1>判题运维</h1></div>
      <div class="page-head__actions">
        ${healthBadge}
        <button class="btn" type="button" data-action="ops-check-health">刷新状态</button>
      </div>
    </header>

    ${renderApiBanner(ops.healthError)}

    ${
      qs
        ? (() => {
            const serviceMeta = [
              ["community", "社区服务"],
              ["learning", "学习投影服务"],
              ["teaching", "课堂教学服务"],
              ["analysis", "查重分析服务"],
              ["ai", "智能辅助服务"],
              ["samples", "样例试跑服务"],
            ];
            const modeBadge = (mode) => {
              if (mode === "remote") return `<span class="rule-badge verdict--ac">独立进程</span>`;
              if (mode === "local") return `<span class="rule-badge verdict--upsolve">内嵌模式</span>`;
              if (mode === "invalid") return `<span class="rule-badge verdict--wa">配置异常</span>`;
              return `<span class="rule-badge verdict--none">已关闭</span>`;
            };
            const enabledLangs = Array.isArray(qs.enabled_languages) ? qs.enabled_languages : [];
            const svc = qs.services && typeof qs.services === "object" ? qs.services : null;
            const ev = qs.events && typeof qs.events === "object" ? qs.events : null;
            return `
      <div class="ops-health-strip" aria-label="评测队列与服务概览">
        <div class="stat-cell">
          <span class="stat-cell__label">Python 排队 / 运行</span>
          <span class="stat-cell__value">${qs.queued_python ?? 0} / ${qs.running_python ?? 0}</span>
        </div>
        <div class="stat-cell">
          <span class="stat-cell__label">其他语言 排队 / 运行</span>
          <span class="stat-cell__value">${qs.queued_cpp ?? 0} / ${qs.running_cpp ?? 0}</span>
        </div>
        <div class="stat-cell">
          <span class="stat-cell__label">近 1 小时完成</span>
          <span class="stat-cell__value">${qs.finished_last_hour ?? 0}</span>
        </div>
        <div class="stat-cell">
          <span class="stat-cell__label">近 1 小时系统异常</span>
          <span class="stat-cell__value">${qs.system_errors_last_hour ?? 0}</span>
        </div>
        <div class="stat-cell">
          <span class="stat-cell__label">启用语言 (${enabledLangs.length})</span>
          <div class="ops-lang-pills">
            ${
              enabledLangs.length > 0
                ? enabledLangs.map((lang) => `<span class="ops-lang-pill">${escapeHtml(formatLangLabel(lang))}</span>`).join("")
                : `<span class="cell-code">—</span>`
            }
          </div>
        </div>
        <div class="stat-cell">
          <span class="stat-cell__label">样例自测服务</span>
          <span class="stat-cell__value" style="font-size: var(--text-sm);">${qs.samples_enabled ? "已启用" : "未连接"}</span>
        </div>
      </div>
      ${
        svc || ev
          ? `
        <section class="form-section ops-topology-panel" aria-label="服务拓扑与事件投影">
          <div class="tray__head"><h2 class="tray__title">v2 服务拓扑与事件投影</h2></div>
          <div class="form-section__card ops-topology-body">
            ${
              svc
                ? `
              <div class="ops-services-grid">
                ${serviceMeta
                  .map(
                    ([key, label]) => `
                  <div class="ops-service-tile">
                    <span class="ops-service-tile__name">${label}</span>
                    ${modeBadge(svc[key])}
                  </div>
                `
                  )
                  .join("")}
              </div>
            `
                : ""
            }
            ${
              ev
                ? `
              <div class="ops-events-bar" aria-label="判题事件 Outbox 状态">
                <span class="ops-events-bar__title">判题事件 Outbox</span>
                <span>待投递 <strong class="cell-code">${ev.pending ?? 0}</strong></span>
                <span class="ops-events-bar__sep" aria-hidden="true">·</span>
                <span>最老积压 <strong class="cell-code">${ev.oldest_pending_age_seconds != null ? `${ev.oldest_pending_age_seconds}s` : "无积压"}</strong></span>
                <span class="ops-events-bar__sep" aria-hidden="true">·</span>
                <span>最近确认 <strong class="cell-code">${ev.latest_published_at ? escapeHtml(API.formatUnixTime(ev.latest_published_at, { includeSeconds: true })) : "暂无"}</strong></span>
              </div>
            `
                : ""
            }
          </div>
        </section>
      `
          : ""
      }
    `;
          })()
        : ""
    }

    <div class="ops-forms-grid">
      <div class="ops-col-stack">
        <form id="form-ops-lookup" class="form-section" novalidate>
          <div class="tray__head"><h2 class="tray__title">按提交编号查询诊断</h2></div>
          <div class="form-section__card">
            ${renderApiBanner(ops.lookupError)}
            <div class="form-grid">
              <div class="form-field">
                <label for="ops-sub-id">提交编号</label>
                <input id="ops-sub-id" class="field-input" type="text" value="${escapeHtml(ops.lookupId)}" placeholder="输入 submission_id（校管可查询本校作业提交）">
              </div>
              <div class="form-field">
                <label for="ops-school-id">学校 ID（校管选填）</label>
                <input id="ops-school-id" class="field-input" type="text" value="${escapeHtml(ops.schoolId)}" placeholder="留空按站点运维查询">
              </div>
            </div>
            <div class="form-actions">
              <button class="btn btn--primary" type="submit" ${ops.lookupBusy ? "disabled" : ""}>${ops.lookupBusy ? "查询中…" : "查询提交"}</button>
            </div>
          </div>
        </form>

        ${
          sub
            ? `
          <section class="ops-diag-card" aria-label="提交诊断">
            <div class="ops-diag-card__inner">
              <div class="ops-diag-head">
                <div style="display: flex; flex-wrap: wrap; align-items: center; gap: 8px;">
                  <h2>提交诊断</h2>
                  <button class="copy-id-btn" type="button" data-copy-text="${escapeHtml(sub.submission_id)}" title="点击复制：${escapeHtml(sub.submission_id)}">${escapeHtml(shortId(sub.submission_id))}</button>
                  ${renderVerdictBadge(sub.state === "queued" ? "QUEUED" : sub.state === "running" ? "RUNNING" : API.mapBackendVerdict(sub.result, sub.score_basis_points))}
                </div>
                <button class="btn btn--sm" type="button" data-action="ops-rejudge" ${ops.rejudgeBusy ? "disabled" : ""}>${ops.rejudgeBusy ? "重判中…" : "重判"}</button>
              </div>

              <dl class="kv-list">
                <div><dt>题号</dt><dd><code class="inline-code-pill">${escapeHtml(sub.problem_id || "—")}</code></dd></div>
                <div><dt>语言</dt><dd><code class="inline-code-pill">${escapeHtml(formatLangLabel(sub.language))}</code></dd></div>
                <div><dt>锁定版本</dt><dd><code class="inline-code-pill">${escapeHtml(sub.revision || "—")}</code></dd></div>
                <div><dt>判题版本</dt><dd><code class="inline-code-pill">${escapeHtml(sub.judge_revision || sub.revision || "—")}</code></dd></div>
                <div><dt>状态 / 尝试</dt><dd><span class="cell-code">${escapeHtml(sub.state || "—")} / ${sub.attempts ?? 0}</span></dd></div>
                <div><dt>重判 / 故障</dt><dd><span class="cell-code">${sub.rejudge_count ?? 0} / ${sub.fault_count ?? 0}</span></dd></div>
                <div><dt>基点得分</dt><dd><span class="cell-code">${sub.score_basis_points ?? "—"}</span></dd></div>
                <div><dt>接收时间</dt><dd><span class="cell-code">${sub.received_at ? escapeHtml(API.formatUnixTime(sub.received_at, { includeSeconds: true })) : "—"}</span></dd></div>
              </dl>

              ${
                Array.isArray(sub.cases) && sub.cases.length > 0
                  ? `
                <div>
                  <h3 style="margin-bottom: 6px;">逐点评测记录 (${sub.cases.length})</h3>
                  <div class="testcase-grid">
                    ${sub.cases
                      .map((tc, idx) => {
                        const vc = tc.state === "skipped" ? "SKIPPED" : API.mapBackendVerdict(tc.verdict);
                        const ms = formatJudgeTime(tc);
                        const kb = tc.peak_memory_bytes != null ? ` · ${Math.round(tc.peak_memory_bytes / 1024)}&nbsp;KiB` : "";
                        return `
                          <div class="tc-cell">
                            <div class="tc-cell__top">
                              <span class="cell-code">#${(tc.case_index ?? idx) + 1}</span>
                              ${renderVerdictBadge(vc)}
                            </div>
                            <span class="tc-cell__metrics">${ms}${kb}</span>
                          </div>
                        `;
                      })
                      .join("")}
                  </div>
                </div>
              `
                  : ""
              }

              ${
                sub.last_fault
                  ? `
                <div>
                  <h3 style="margin-bottom: 6px;">最近故障记录</h3>
                  <pre class="diag-block">attempt=${escapeHtml(sub.last_fault.attempt ?? "")}\nreason=${escapeHtml(sub.last_fault.reason ?? "")}\nrecorded_at=${escapeHtml(API.formatUnixTime(sub.last_fault.recorded_at, { includeSeconds: true }))}</pre>
                </div>
              `
                  : ""
              }
            </div>
          </section>
        `
            : ""
        }

        <form id="form-ops-rejudge" class="form-section" novalidate>
          <div class="tray__head"><h2 class="tray__title">单条重判</h2></div>
          <div class="form-section__card">
            ${renderApiBanner(ops.rejudgeError)}
            ${ops.rejudgeRes ? renderApiBanner(`重判状态：${outcomeLabel(ops.rejudgeRes.outcome)}`, "ok") : ""}
            <div class="form-grid">
              <div class="form-field form-field--full">
                <label for="ops-rejudge-sub-id">目标提交编号</label>
                <input id="ops-rejudge-sub-id" class="field-input" type="text" value="${escapeHtml(ops.rejudgeSubId || ops.sub?.submission_id || ops.lookupId)}" placeholder="输入或沿用上方查询的 submission_id">
              </div>
              <div class="form-field form-field--full">
                <label for="ops-rejudge-reason">重判原因（选填）</label>
                <input id="ops-rejudge-reason" class="field-input" type="text" value="${escapeHtml(ops.rejudgeReason || "")}" placeholder="如：沙箱偶发异常 / 复核评测">
              </div>
              <div class="form-field form-field--full">
                <label for="ops-rejudge-req">幂等请求键（选填）</label>
                <input id="ops-rejudge-req" class="field-input" type="text" value="${escapeHtml(ops.rejudgeReqId)}" placeholder="留空自动生成">
              </div>
            </div>
            <div class="form-actions">
              <button class="btn btn--primary" type="submit" ${ops.rejudgeBusy ? "disabled" : ""}>${ops.rejudgeBusy ? "提交中…" : "执行重判"}</button>
            </div>
          </div>
        </form>
      </div>

      <form id="form-ops-correction" class="form-section" novalidate>
          <div class="tray__head"><h2 class="tray__title">批量判题版本校正</h2></div>
          <div class="form-section__card">
            ${renderApiBanner(ops.corrError)}
            ${ops.corrRes ? renderApiBanner(`校正状态：${outcomeLabel(ops.corrRes.outcome)}，受影响 ${ops.corrRes.submissions ?? 0} 条`, "ok") : ""}
            <div class="form-grid">
              <div class="form-field">
                <label for="ops-corr-kind">作用范围</label>
                <select id="ops-corr-kind" class="field-select">
                  <option value="practice" ${ops.corrKind === "practice" ? "selected" : ""}>公开练习</option>
                  <option value="assignment" ${ops.corrKind === "assignment" ? "selected" : ""}>班级作业</option>
                  <option value="contest" ${ops.corrKind === "contest" ? "selected" : ""}>竞赛</option>
                </select>
              </div>
              <div class="form-field">
                <label for="ops-corr-pid">题号</label>
                <input id="ops-corr-pid" class="field-input" type="text" value="${escapeHtml(ops.corrProblemId)}" placeholder="输入题号">
              </div>
              ${
                ops.corrKind === "assignment"
                  ? `
                <div class="form-field">
                  <label for="ops-corr-class">班级 ID</label>
                  <input id="ops-corr-class" class="field-input" type="text" value="${escapeHtml(ops.corrClassId)}">
                </div>
                <div class="form-field">
                  <label for="ops-corr-assign">作业 ID</label>
                  <input id="ops-corr-assign" class="field-input" type="text" value="${escapeHtml(ops.corrAssignId)}">
                </div>
              `
                  : ops.corrKind === "contest"
                  ? `
                <div class="form-field form-field--full">
                  <label for="ops-corr-contest">比赛 ID</label>
                  <input id="ops-corr-contest" class="field-input" type="text" value="${escapeHtml(ops.corrContestId)}">
                </div>
              `
                  : ""
              }
              <div class="form-field">
                <label for="ops-corr-orig">原始版本</label>
                <input id="ops-corr-orig" class="field-input" type="text" value="${escapeHtml(ops.corrOrigRev)}" placeholder="v1">
              </div>
              <div class="form-field">
                <label for="ops-corr-exp">当前判题版本</label>
                <input id="ops-corr-exp" class="field-input" type="text" value="${escapeHtml(ops.corrExpectedRev)}" placeholder="v1">
              </div>
              <div class="form-field">
                <label for="ops-corr-target">目标判题版本</label>
                <input id="ops-corr-target" class="field-input" type="text" value="${escapeHtml(ops.corrTargetRev)}" placeholder="v2">
              </div>
              <div class="form-field">
                <label for="ops-corr-req">幂等键（选填）</label>
                <input id="ops-corr-req" class="field-input" type="text" value="${escapeHtml(ops.corrReqId)}" placeholder="自动生成">
              </div>
              <div class="form-field form-field--full">
                <label for="ops-corr-reason">校正原因（选填）</label>
                <input id="ops-corr-reason" class="field-input" type="text" value="${escapeHtml(ops.corrReason || "")}" placeholder="如：修正隐藏数据边界用例">
              </div>
              <div class="form-field form-field--full">
                <label for="ops-corr-school">校管学校 ID（选填）</label>
                <input id="ops-corr-school" class="field-input" type="text" value="${escapeHtml(ops.corrSchoolId)}" placeholder="仅校管校正本校作业时填写">
              </div>
            </div>
            <div class="form-actions">
              <button class="btn btn--primary" type="submit" ${ops.corrBusy ? "disabled" : ""}>${ops.corrBusy ? "校正中…" : "提交校正"}</button>
            </div>
          </div>
        </form>
    </div>

    <div class="ops-forms-grid" style="margin-top: var(--space-lg);">
      <section class="form-section" aria-label="全站公告管理">
        <div class="tray__head"><h2 class="tray__title">全站公告管理</h2></div>
        <div class="form-section__card">
          ${renderApiBanner(ops.annError)}
          ${ops.annNotice ? renderApiBanner(ops.annNotice, "ok") : ""}
          <form id="form-ops-announcement" class="form-stack" novalidate>
            <div class="form-grid">
              <div class="form-field">
                <label for="ops-ann-title">公告标题</label>
                <input id="ops-ann-title" class="field-input" type="text" value="${escapeHtml(ops.annTitle || "")}" placeholder="如：系统例行维护通知">
              </div>
              <div class="form-field">
                <label for="ops-ann-severity">级别</label>
                <select id="ops-ann-severity" class="field-select">
                  <option value="info" ${(ops.annSeverity || "info") === "info" ? "selected" : ""}>普通通知</option>
                  <option value="warning" ${ops.annSeverity === "warning" ? "selected" : ""}>重要提醒</option>
                  <option value="maintenance" ${ops.annSeverity === "maintenance" ? "selected" : ""}>维护通知</option>
                </select>
              </div>
              <div class="form-field form-field--full">
                <label for="ops-ann-body">公告正文</label>
                <textarea id="ops-ann-body" class="field-textarea" rows="2" placeholder="输入简明公告内容，发布后顶部横幅即时可见…">${escapeHtml(ops.annBody || "")}</textarea>
              </div>
            </div>
            <div class="form-actions" style="margin-top: 0;">
              <button class="btn btn--primary btn--sm" type="submit" id="btn-ops-publish-ann" ${ops.annBusy ? "disabled" : ""}>${ops.annBusy ? "发布中…" : "发布全站公告"}</button>
            </div>
          </form>

          <div class="table-wrap" style="margin-top: var(--space-md);">
            <table class="data-table">
              <thead>
                <tr>
                  <th>标题</th>
                  <th>状态</th>
                  <th class="num">操作</th>
                </tr>
              </thead>
              <tbody>
                ${
                  (ops.announcements || []).length === 0
                    ? `<tr><td colspan="3">暂无全站公告记录。</td></tr>`
                    : (ops.announcements || [])
                        .map(
                          (a) => `
                        <tr>
                          <td>
                            <strong style="font-size: var(--text-xs);">${escapeHtml(a.title)}</strong>
                            <div class="page-head__sub">${escapeHtml(a.body)}</div>
                          </td>
                          <td><span class="rule-badge ${a.active ? "verdict--ac" : "verdict--none"}">${a.active ? "展示中" : "已下线"}</span></td>
                          <td class="num">
                            ${
                              a.active
                                ? `<button class="btn btn--quiet btn--sm" type="button" data-deactivate-ann="${a.id}">下线</button>`
                                : `<span class="cell-code">—</span>`
                            }
                          </td>
                        </tr>
                      `
                        )
                        .join("")
                }
              </tbody>
            </table>
          </div>
        </div>
      </section>

      <section class="form-section" aria-label="站点访问与注册策略">
        <div class="tray__head"><h2 class="tray__title">站点访问与注册策略</h2></div>
        <div class="form-section__card">
          ${renderApiBanner(ops.policyError)}
          ${ops.policyNotice ? renderApiBanner(ops.policyNotice, "ok") : ""}
          <form id="form-ops-site-policy" class="wf-inline-form" novalidate>
            <label class="check-row">
              <input id="ops-policy-reg" type="checkbox" ${state.live.sitePolicy?.allowSelfRegistration ? "checked" : ""}>
              <span><strong>允许学生自主注册</strong>（关闭后隐藏注册入口并拦截注册接口，仅由教师/管理员导入建号）</span>
            </label>
            <label class="check-row">
              <input id="ops-policy-guest" type="checkbox" ${state.live.sitePolicy?.guestPublicAccess ? "checked" : ""}>
              <span><strong>允许访客浏览公开题库与榜单</strong>（关闭后访客仅看到极简 Logo 与登录页，所有业务接口需登录）</span>
            </label>
            <div class="wf-inline-row" style="justify-content: flex-end;">
              <button class="btn btn--primary btn--sm" type="submit" ${ops.policyBusy ? "disabled" : ""}>${ops.policyBusy ? "保存中…" : "保存站点策略"}</button>
            </div>
          </form>
          <div style="margin-top: 14px; padding-top: 12px; border-top: var(--rule-hair) solid var(--color-rule); display: flex; align-items: center; justify-content: space-between; gap: 10px; flex-wrap: wrap;">
            <div>
              <strong style="font-size: var(--text-xs);">合规审计日志导出</strong>
              <div class="page-head__sub">聚合导出 API 密钥调用、重判、版本校正、成绩申诉与内容审核记录。</div>
            </div>
            <div style="display: inline-flex; gap: 6px; flex-wrap: wrap;">
              <button class="btn btn--sm" type="button" data-action="export-ops-audit-csv">导出审计 CSV</button>
              <button class="btn btn--quiet btn--sm" type="button" data-action="export-ops-audit-json">导出审计 JSON</button>
            </div>
          </div>
        </div>
      </section>

      <section class="form-section ops-forms-grid__full" aria-label="账号与权限管理">
        <div class="tray__head">
          <h2 class="tray__title">账号与权限管理</h2>
          <div style="display: inline-flex; gap: 6px; flex-wrap: wrap;">
            <button class="btn btn--sm ${ops.createOpen ? "btn--primary" : ""}" type="button" data-action="toggle-ops-create-account">新建账号</button>
            <button class="btn btn--sm ${ops.batchOpen ? "btn--primary" : ""}" type="button" data-action="toggle-ops-batch-import">批量导入</button>
          </div>
        </div>
        <div class="form-section__card">
          ${renderApiBanner(ops.accountsError)}
          ${ops.accountsNotice ? renderApiBanner(ops.accountsNotice, "ok") : ""}

          ${
            ops.lastCreatedCredential
              ? `
            <div class="ops-subpanel" style="display: flex; align-items: center; justify-content: space-between; gap: 10px; flex-wrap: wrap;">
              <div style="font-size: var(--text-xs);">
                <strong>最新建号凭据：</strong>
                <code class="cell-code">${escapeHtml(ops.lastCreatedCredential.id)}</code>
                · <span>${ops.lastCreatedCredential.role === "teacher" ? "教师" : "学生"}</span> · <span>初始密码：</span> <code class="cell-code">${escapeHtml(ops.lastCreatedCredential.initial_password)}</code>
                <span class="page-head__sub">（首次登录须修改）</span>
              </div>
              <div style="display: inline-flex; gap: 6px; flex-wrap: wrap;">
                <button class="btn btn--sm" type="button" data-action="copy-ops-last-cred">复制账密</button>
                <button class="btn btn--sm btn--primary" type="button" data-action="download-ops-last-cred-csv">导出 CSV</button>
                <button class="btn btn--quiet btn--sm" type="button" data-action="dismiss-ops-last-cred" aria-label="关闭">✕</button>
              </div>
            </div>
          `
              : ""
          }

          ${
            ops.createOpen
              ? `
            <form id="form-ops-create-account" class="wf-inline-form ops-subpanel" novalidate>
              <div class="wf-inline-row">
                <input class="field-input" type="text" name="account_id" placeholder="账号 ID（如 t_zhang）" required>
                <input id="ops-create-password" class="field-input" type="password" name="password" placeholder="初始密码（≥8 位，留空自动生成）" autocomplete="new-password">
                <button class="btn btn--quiet btn--sm" type="button" data-action="ops-gen-password">随机生成密码</button>
                <select class="field-select" name="role" aria-label="账号角色">
                  <option value="student">学生</option>
                  <option value="teacher">教师</option>
                </select>
              </div>
              <div class="wf-inline-row" style="align-items: center;">
                <label class="check-row"><input type="checkbox" name="is_site_operator"><span>授予站级运维权限（仅教师）</span></label>
                <input class="field-input" style="max-width: 200px;" type="text" name="school_admin_id" placeholder="校级管理员学校 ID（选填）">
                <button class="btn btn--primary btn--sm" type="submit" ${ops.createBusy ? "disabled" : ""}>${ops.createBusy ? "创建中…" : "确认创建"}</button>
              </div>
            </form>
          `
              : ""
          }

          ${
            ops.batchOpen
              ? `
            <div class="ops-subpanel">
              <form id="form-ops-batch-import" class="wf-inline-form" novalidate>
                <div class="wf-inline-row" style="align-items: center;">
                  <select class="field-select" name="default_role" aria-label="默认角色">
                    <option value="student">批量建学生账号</option>
                    <option value="teacher">批量建教师账号</option>
                  </select>
                  <label class="btn btn--quiet btn--sm" style="cursor: pointer;">
                    导入 CSV/TXT 文件
                    <input id="ops-batch-file" type="file" accept=".csv,.txt,text/csv,text/plain" hidden>
                  </label>
                  <span class="page-head__sub">每行 <code>账号</code> 或 <code>账号,密码</code>，留空自动生成随机初始密码</span>
                </div>
                <textarea id="ops-batch-text" class="field-input" rows="3" placeholder="stu202601&#10;stu202602,Pass12345">${escapeHtml(ops.batchText || "")}</textarea>
                <div class="wf-inline-row" style="justify-content: flex-end;">
                  ${
                    ops.batchReport?.created?.length
                      ? `
                    <button class="btn btn--sm" type="button" data-action="copy-ops-batch-tsv">复制账密清单</button>
                    <button class="btn btn--sm btn--primary" type="button" data-action="download-ops-batch-csv">导出初始密码 CSV (${ops.batchReport.created.length})</button>
                  `
                      : ""
                  }
                  <button class="btn btn--primary btn--sm" type="submit" ${ops.batchBusy ? "disabled" : ""}>${ops.batchBusy ? "导入中…" : "执行批量导入"}</button>
                </div>
              </form>
              ${
                ops.batchReport
                  ? `
                <div style="margin-top: 8px;">
                  <div class="wf-inline-row" style="justify-content: space-between; align-items: center;">
                    <p class="page-head__sub" style="margin: 0;">新建 ${ops.batchReport.created.length} · 跳过已存在 ${ops.batchReport.skipped_existing.length} · 无效 ${ops.batchReport.invalid.length}（初始密码仅本次展示，首次登录须修改，请及时导出下发）</p>
                  </div>
                  ${
                    ops.batchReport.created.length > 0
                      ? `
                    <div class="table-wrap" style="max-height: 180px; overflow-y: auto; margin-top: 6px;">
                      <table class="data-table">
                        <thead><tr><th>账号</th><th>角色</th><th>初始密码</th></tr></thead>
                        <tbody>
                          ${ops.batchReport.created
                            .map((c) => `<tr><td class="cell-code">${escapeHtml(c.id)}</td><td>${escapeHtml(c.role)}</td><td class="cell-code">${escapeHtml(c.initial_password)}</td></tr>`)
                            .join("")}
                        </tbody>
                      </table>
                    </div>
                  `
                      : ""
                  }
                </div>
              `
                  : ""
              }
            </div>
          `
              : ""
          }

          <form id="form-ops-accounts-search" class="toolbar" style="margin-bottom: var(--space-sm);" novalidate>
            <input id="ops-accounts-q" class="field-input toolbar__search" type="search" value="${escapeHtml(ops.accountsQuery || "")}" placeholder="按账号 ID 检索…">
            <button class="btn btn--sm" type="submit" ${ops.accountsLoading ? "disabled" : ""}>${ops.accountsLoading ? "查询中…" : "搜索账号"}</button>
          </form>
          <div class="table-wrap">
            <table class="data-table">
              <thead>
                <tr>
                  <th>账号 ID</th>
                  <th>角色与权限</th>
                  <th>状态</th>
                  <th class="num hide-sm">会话</th>
                  <th class="num">管理</th>
                </tr>
              </thead>
              <tbody>
                ${
                  (ops.accounts || []).length === 0
                    ? `<tr><td colspan="5">暂无匹配账号或无站级运维权限。</td></tr>`
                    : (ops.accounts || [])
                        .map((acct) => {
                          const isSelf = acct.id === viewer.handle;
                          const isResetOpen = ops.resetTargetId === acct.id;
                          const isSchoolOpen = ops.schoolAdminTargetId === acct.id;
                          const schools = Array.isArray(acct.admin_schools) ? acct.admin_schools : [];
                          return `
                          <tr>
                            <td class="cell-code">${escapeHtml(acct.id)}</td>
                            <td>
                              <div class="learner-cell-meta">
                                <span class="rule-badge ${acct.role === "teacher" ? "verdict--ac" : "verdict--none"}">${acct.role === "teacher" ? "教师" : "学生"}</span>
                                ${acct.is_site_operator ? `<span class="wf-badge wf-badge--appeal">站级运维</span>` : ""}
                                ${schools
                                  .map(
                                    (sid) =>
                                      `<span class="wf-badge wf-badge--ext">校管:${escapeHtml(sid)} <button class="ops-chip-x" type="button" data-ops-remove-school="${escapeHtml(acct.id)}" data-school-id="${escapeHtml(sid)}" title="撤销校管">×</button></span>`
                                  )
                                  .join("")}
                              </div>
                            </td>
                            <td><span class="rule-badge ${acct.enabled ? "verdict--ac" : "verdict--wa"}">${acct.enabled ? "正常" : "已禁用"}</span></td>
                            <td class="num cell-code hide-sm">${acct.active_sessions ?? 0}</td>
                            <td class="num">
                              <span class="action-group-nowrap">
                                ${
                                  !isSelf
                                    ? `<button class="btn btn--quiet btn--sm" type="button" data-ops-toggle-role="${escapeHtml(acct.id)}" data-next-role="${acct.role === "teacher" ? "student" : "teacher"}">${acct.role === "teacher" ? "设为学生" : "设为教师"}</button>
                                       ${
                                         acct.role === "teacher"
                                           ? `<button class="btn btn--quiet btn--sm" type="button" data-ops-toggle-operator="${escapeHtml(acct.id)}" data-next-op="${acct.is_site_operator ? "0" : "1"}">${acct.is_site_operator ? "撤运维" : "设运维"}</button>`
                                           : ""
                                       }
                                       <button class="btn btn--quiet btn--sm" type="button" data-ops-toggle-enabled="${escapeHtml(acct.id)}" data-next-enabled="${acct.enabled ? "0" : "1"}">${acct.enabled ? "禁用" : "启用"}</button>`
                                    : ""
                                }
                                ${
                                  acct.role === "teacher"
                                    ? `<button class="btn btn--quiet btn--sm" type="button" data-ops-open-school="${escapeHtml(acct.id)}">校管</button>`
                                    : ""
                                }
                                <button class="btn btn--quiet btn--sm" type="button" data-ops-open-reset="${escapeHtml(acct.id)}">改密</button>
                              </span>
                            </td>
                          </tr>
                          ${
                            isSchoolOpen
                              ? `
                            <tr>
                              <td colspan="5">
                                <form class="toolbar" data-ops-add-school-form="${escapeHtml(acct.id)}" style="margin: 0;">
                                  <input class="field-input" style="flex: 1; min-width: 160px;" type="text" name="school_id" placeholder="为 ${escapeHtml(acct.id)} 授予校级管理员学校 ID（如 north）…">
                                  <button class="btn btn--primary btn--sm" type="submit">授予校管</button>
                                  <button class="btn btn--quiet btn--sm" type="button" data-ops-open-school="">取消</button>
                                </form>
                              </td>
                            </tr>
                          `
                              : ""
                          }
                          ${
                            isResetOpen
                              ? `
                            <tr>
                              <td colspan="5">
                                <form class="toolbar" data-ops-reset-form="${escapeHtml(acct.id)}" style="margin: 0;">
                                  <input class="field-input" style="flex: 1; min-width: 160px;" type="password" name="new_password" placeholder="为 ${escapeHtml(acct.id)} 输入 8 位以上临时密码（下次登录须修改）…" autocomplete="new-password">
                                  <button class="btn btn--primary btn--sm" type="submit">确认重设</button>
                                  <button class="btn btn--quiet btn--sm" type="button" data-ops-open-reset="">取消</button>
                                </form>
                              </td>
                            </tr>
                          `
                              : ""
                          }
                        `;
                        })
                        .join("")
                }
              </tbody>
            </table>
          </div>
        </div>
      </section>
    </div>
  `;
}

// ─── Right Floating Concentric Inspector Drawer ──────────────────────────
function renderAnnotatedCodeHtml(state, cell, isTeacher, liveClassId, liveAssignmentId) {
  const rawSource = cell?.source || "";
  const lines = rawSource ? rawSource.split(/\r?\n/) : ["// 暂无源码内容"];
  const annotations = Array.isArray(state.live.inspectorAnnotations) ? state.live.inspectorAnnotations : [];
  const byLine = new Map();
  for (const ann of annotations) {
    const ln = Number(ann.line_number) || 1;
    if (!byLine.has(ln)) byLine.set(ln, []);
    byLine.get(ln).push(ann);
  }
  const activeLine = isTeacher ? state.annotationComposerLine : null;

  return `
    <div>
      <div class="code-ann-head">
        <h3>${isTeacher ? "提交源码" : "教师批注"}</h3>
        <div class="learner-cell-meta">
          ${annotations.length > 0 ? `<span class="wf-badge wf-badge--appeal">共 ${annotations.length} 条批注</span>` : ""}
          ${isTeacher && cell?.submissionId ? `<span class="page-head__sub">点击行号添加行内批注</span>` : ""}
        </div>
      </div>
      <div class="code-ann-wrap">
        <table class="code-ann-table">
          <tbody>
            ${lines
              .map((lineText, idx) => {
                const lineNum = idx + 1;
                const lineAnns = byLine.get(lineNum) || [];
                const showComposer = activeLine === lineNum && Boolean(cell?.submissionId);
                return `
                  <tr class="code-ann-line ${lineAnns.length > 0 || showComposer ? "is-annotated" : ""}">
                    <td class="code-ann-gutter">
                      ${
                        isTeacher && cell?.submissionId
                          ? `<button class="code-ann-gutter-btn" type="button" data-select-ann-line="${lineNum}" title="第 ${lineNum} 行批注">${lineNum}</button>`
                          : `<span class="code-ann-gutter-static">${lineNum}</span>`
                      }
                    </td>
                    <td class="code-ann-code">${escapeHtml(lineText || " ")}</td>
                  </tr>
                  ${
                    lineAnns.length > 0 || showComposer
                      ? `
                    <tr class="code-ann-row">
                      <td colspan="2">
                        ${lineAnns
                          .map(
                            (ann) => `
                          <div class="code-ann-card">
                            <div class="code-ann-card__meta">
                              <span><strong class="cell-code">${escapeHtml(ann.author_id)}</strong> · L${lineNum} · ${escapeHtml(API.formatUnixTime(ann.created_at, { includeSeconds: true }))}</span>
                              ${
                                isTeacher
                                  ? `<button class="btn btn--quiet btn--sm" type="button" data-delete-annotation="${escapeHtml(String(ann.id))}" data-live-class="${escapeHtml(liveClassId || "")}" data-live-assignment="${escapeHtml(liveAssignmentId || "")}" data-live-sub="${escapeHtml(cell?.submissionId || "")}">删除批注</button>`
                                  : ""
                              }
                            </div>
                            <p class="code-ann-card__body">${escapeHtml(ann.body)}</p>
                          </div>
                        `
                          )
                          .join("")}
                        ${
                          showComposer
                            ? `
                          <form id="form-add-annotation" class="code-ann-composer" data-live-class="${escapeHtml(liveClassId || "")}" data-live-assignment="${escapeHtml(liveAssignmentId || "")}" data-live-sub="${escapeHtml(cell?.submissionId || "")}" data-line-num="${lineNum}" novalidate>
                            <label for="ann-body-input" style="font-size: var(--text-xs); font-weight: 600;">第 ${lineNum} 行批注</label>
                            <textarea id="ann-body-input" class="field-input" rows="2" placeholder="输入针对该行代码的批注评语…" required>${escapeHtml(state.annotationDraft || "")}</textarea>
                            <div class="wf-inline-row" style="justify-content: flex-end;">
                              <button class="btn btn--quiet btn--sm" type="button" data-action="cancel-annotation">取消</button>
                              <button class="btn btn--primary btn--sm" type="submit" ${state.workflowBusy ? "disabled" : ""}>发布批注</button>
                            </div>
                          </form>
                        `
                            : ""
                        }
                      </td>
                    </tr>
                  `
                      : ""
                  }
                `;
              })
              .join("")}
          </tbody>
        </table>
      </div>
    </div>
  `;
}

export function renderInspectorDrawer(state) {
  if (!state.inspectedCell) return "";
  const { studentName, handle, problemId, problemTitle, deadline, cell, liveClassId, liveAssignmentId, emptyMessage, questionRows, readOnly } = state.inspectedCell;
  const learnerHistory = state.live.inspectorLearnerSubs || [];
  const isTeacher = state.live.viewer?.role === "teacher" && !readOnly;
  const wf = state.live.assignmentWorkflow;
  const learnerRev = (wf?.revisions || []).find((r) => r.learner_id === handle) || null;
  const learnerExt = (wf?.extensions || []).find((x) => x.learner_id === handle) || null;
  const defaultExtInput = learnerExt
    ? API.formatUnixTime(learnerExt.extended_deadline, { includeSeconds: false })
    : "";

  return `
    <div class="drawer-scrim" data-action="close-inspector" role="presentation">
      <section class="drawer-panel" role="dialog" aria-modal="true" aria-label="提交核对详情">
        <div class="drawer-panel__surface">
          <header class="drawer-panel__head">
            <div class="drawer-panel__who">
              ${renderUserAvatar(handle || studentName, studentName, "sm")}
              <div style="min-width: 0;">
                <div class="learner-cell-meta">
                  <h2>${escapeHtml(studentName)} · ${escapeHtml(problemId)}</h2>
                  ${cell ? renderVerdictBadge(cell.verdict) : ""}
                </div>
                <p class="page-head__sub">
                  ${cell?.submissionId ? `<button class="copy-id-btn" type="button" data-copy-text="${escapeHtml(cell.submissionId)}" title="点击复制：${escapeHtml(cell.submissionId)}">${escapeHtml(shortId(cell.submissionId))}</button> ` : ""}
                  ${escapeHtml(problemTitle || "")}
                </p>
              </div>
            </div>
            <button class="btn btn--quiet btn--icon" type="button" data-action="close-inspector" aria-label="关闭">
              ${ICONS.close}
            </button>
          </header>
          <div class="drawer-panel__body">
            ${renderApiBanner(state.workflowError)}
            ${state.workflowNotice ? renderApiBanner(state.workflowNotice, "ok") : ""}

            ${
              cell
                ? `
              <dl class="kv-list">
                <div><dt>判定</dt><dd>${renderVerdictBadge(cell.verdict)}</dd></div>
                <div><dt>得分</dt><dd><span class="cell-code">${cell.cutoffScore}</span> ${cell.upsolved ? "（补交）" : "（按时）"}</dd></div>
                <div><dt>接收时间</dt><dd class="cell-code">${escapeHtml(cell.receivedAt)}</dd></div>
                <div><dt>截止时间</dt><dd class="cell-code">${escapeHtml(learnerExt ? API.formatUnixTime(learnerExt.extended_deadline, { includeSeconds: false }) : deadline)}</dd></div>
                <div><dt>提交语言</dt><dd>${escapeHtml(cell.language)}</dd></div>
                <div><dt>提交次数</dt><dd><span class="cell-code">${cell.attemptsBeforeCutoff}</span></dd></div>
              </dl>
            `
                : `
              <dl class="kv-list">
                <div><dt>状态</dt><dd><span class="rule-badge verdict--none">未提交</span></dd></div>
                <div><dt>截止时间</dt><dd class="cell-code">${escapeHtml(learnerExt ? API.formatUnixTime(learnerExt.extended_deadline, { includeSeconds: false }) : (deadline || "—"))}</dd></div>
              </dl>
              ${emptyMessage ? `<p class="page-head__sub">${escapeHtml(emptyMessage)}</p>` : ""}
            `
            }

            ${
              isTeacher && liveClassId && liveAssignmentId && handle
                ? `
              <div class="drawer-workflow-card">
                <div class="drawer-workflow-card__inner">
                  <div class="drawer-workflow-card__head">
                    <h3>作业订正</h3>
                    ${learnerRev ? renderRevisionBadge(learnerRev.status) : `<span class="page-head__sub">无订正记录</span>`}
                  </div>
                  ${learnerRev?.teacher_note ? `<p class="page-head__sub" style="margin: 0;">订正要求：${escapeHtml(learnerRev.teacher_note)}</p>` : ""}
                  <form id="form-request-revision" class="wf-inline-form" data-live-class="${escapeHtml(liveClassId)}" data-live-assignment="${escapeHtml(liveAssignmentId)}" data-live-learner="${escapeHtml(handle)}" novalidate>
                    <div class="wf-inline-row">
                      <input class="field-input" type="text" name="teacher_note" placeholder="订正说明（可选）" value="${escapeHtml(learnerRev?.teacher_note || "")}">
                      <button class="btn btn--sm" type="submit" ${state.workflowBusy ? "disabled" : ""}>发起订正要求</button>
                    </div>
                  </form>
                  ${
                    learnerRev && learnerRev.status === "submitted"
                      ? `
                    <div class="wf-inline-form">
                      <input id="rev-review-note" class="field-input" type="text" placeholder="复核评语（可选）">
                      <div class="wf-inline-row">
                        <button class="btn btn--primary btn--sm" type="button" data-review-decision="approved" data-live-class="${escapeHtml(liveClassId)}" data-live-assignment="${escapeHtml(liveAssignmentId)}" data-live-learner="${escapeHtml(handle)}" ${state.workflowBusy ? "disabled" : ""}>通过订正</button>
                        <button class="btn btn--sm" type="button" data-review-decision="rejected" data-live-class="${escapeHtml(liveClassId)}" data-live-assignment="${escapeHtml(liveAssignmentId)}" data-live-learner="${escapeHtml(handle)}" ${state.workflowBusy ? "disabled" : ""}>退回重订</button>
                      </div>
                    </div>
                  `
                      : ""
                  }
                </div>
              </div>

              <div class="drawer-workflow-card">
                <div class="drawer-workflow-card__inner">
                  <div class="drawer-workflow-card__head">
                    <h3>个别延期</h3>
                    ${
                      learnerExt
                        ? `<div class="learner-cell-meta"><span class="wf-badge wf-badge--ext">延期至 ${escapeHtml(API.formatUnixTime(learnerExt.extended_deadline, { includeSeconds: false }))}</span><button class="btn btn--quiet btn--sm" type="button" data-action="delete-extension" data-live-class="${escapeHtml(liveClassId)}" data-live-assignment="${escapeHtml(liveAssignmentId)}" data-live-learner="${escapeHtml(handle)}" ${state.workflowBusy ? "disabled" : ""}>撤销延期</button></div>`
                        : `<span class="page-head__sub">按作业原截止时间</span>`
                    }
                  </div>
                  <form id="form-set-extension" class="wf-inline-form" data-live-class="${escapeHtml(liveClassId)}" data-live-assignment="${escapeHtml(liveAssignmentId)}" data-live-learner="${escapeHtml(handle)}" novalidate>
                    <div class="ca-preset-row">
                      <button class="home-seg-pill" type="button" data-ext-preset="1">+24 小时</button>
                      <button class="home-seg-pill" type="button" data-ext-preset="3">+3 天</button>
                      <button class="home-seg-pill" type="button" data-ext-preset="7">+7 天</button>
                    </div>
                    <div class="wf-inline-row">
                      <input id="ext-deadline-input" class="field-input" type="text" name="extended_deadline" placeholder="YYYY-MM-DD HH:MM" value="${escapeHtml(defaultExtInput)}" required>
                      <input class="field-input" type="text" name="reason" placeholder="延期原因（可选）" value="${escapeHtml(learnerExt?.reason || "")}">
                      <button class="btn btn--sm" type="submit" ${state.workflowBusy ? "disabled" : ""}>保存延期</button>
                    </div>
                  </form>
                </div>
              </div>
            `
                : ""
            }

            ${
              Array.isArray(questionRows) && questionRows.length > 0
                ? `
              <div>
                <h3 style="margin-bottom: 8px;">分题核分明细</h3>
                <div class="table-wrap">
                  <table class="data-table">
                    <thead>
                      <tr>
                        <th>题目</th>
                        <th class="num">按时</th>
                        <th class="num">迟交</th>
                        <th class="num">源码</th>
                      </tr>
                    </thead>
                    <tbody>
                      ${questionRows
                        .map(
                          (qr) => `
                        <tr>
                          <td><span class="cell-code">${escapeHtml(qr.problemId)}</span>${qr.title ? `<span class="problem-title-sub">${escapeHtml(qr.title)}</span>` : ""}</td>
                          <td class="num cell-code">${qr.onTimeScore !== null ? qr.onTimeScore : "—"}</td>
                          <td class="num cell-code">${qr.lateScore !== null ? qr.lateScore : "—"}</td>
                          <td class="num">
                            ${
                              qr.subId
                                ? `<button class="btn btn--quiet btn--sm" type="button" data-inspect-live-sub="${escapeHtml(qr.subId)}" data-live-class="${escapeHtml(liveClassId || "")}" data-live-assignment="${escapeHtml(qr.assignmentId || "")}" data-live-learner="${escapeHtml(handle)}">查看</button>`
                                : `<span class="cell-code">—</span>`
                            }
                          </td>
                        </tr>
                      `
                        )
                        .join("")}
                    </tbody>
                  </table>
                </div>
              </div>
            `
                : ""
            }

            ${
              learnerHistory.length > 0
                ? `
              <div>
                <h3 style="margin-bottom: 8px;">该生作业提交历史 (${learnerHistory.length})</h3>
                <div class="table-wrap">
                  <table class="data-table">
                    <thead>
                      <tr>
                        <th>提交 ID</th>
                        <th>判定</th>
                        <th class="num">接收时间</th>
                        <th class="num">源码</th>
                      </tr>
                    </thead>
                    <tbody>
                      ${learnerHistory
                        .map((entry) => {
                          const sid = entry.submission_id || entry.id;
                          const vCode = entry.state === "queued"
                            ? "QUEUED"
                            : entry.state === "running"
                            ? "RUNNING"
                            : API.mapBackendVerdict(entry.result, entry.score_basis_points);
                          const ts = entry.received_at ? API.formatUnixTime(entry.received_at, { includeSeconds: true }) : "—";
                          return `
                          <tr class="${sid === cell?.submissionId ? "is-highlighted" : ""}">
                            <td class="cell-code" title="${escapeHtml(sid)}">${escapeHtml(shortId(sid))}</td>
                            <td>${renderVerdictBadge(vCode)}</td>
                            <td class="num cell-code">${escapeHtml(ts)}</td>
                            <td class="num"><button class="btn btn--quiet btn--sm" type="button" data-inspect-live-sub="${escapeHtml(sid)}" data-live-class="${escapeHtml(liveClassId || "")}" data-live-assignment="${escapeHtml(liveAssignmentId || "")}" data-live-learner="${escapeHtml(handle)}">查看</button></td>
                          </tr>
                        `;
                        })
                        .join("")}
                    </tbody>
                  </table>
                </div>
              </div>
            `
                : ""
            }

            ${
              cell?.source !== undefined
                ? renderAnnotatedCodeHtml(state, cell, isTeacher, liveClassId, liveAssignmentId)
                : ""
            }
          </div>
        </div>
      </section>
    </div>
  `;
}
