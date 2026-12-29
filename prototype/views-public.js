// Public & Learner Views (100% Real Backend Data, Concentric Rounded Geometry)
import * as API from "./api.js";
import { formatContestCount } from "./i18n.js";
import { renderMarkdownCached } from "./markdown.js";
import { buildSideBySideRows } from "./diff.js";
import {
  DIFFICULTIES,
  DIFF_ORDER,
  USER_LEVELS,
  CONTEST_TIERS,
  VERDICTS,
  ICONS,
  resolveUserLevel,
  resolveContestTier,
  formatRatingDelta,
  renderBrandLogo,
  escapeHtml,
  safeHref,
  formatLangLabel,
  formatJudgeTime,
  shortId,
  renderApiBanner,
  renderDifficultyBadge,
  renderVerdictBadge,
  renderContestStatusBadge,
  renderUserLevel,
  renderContestTier,
  formatContestStanding,
  renderStatePanel,
  renderUserAvatar,
  formatRelativeTime,
} from "./data.js";

function renderSubmissionDiffSectionHtml(state, subs, scopeTag) {
  if (!Array.isArray(subs) || subs.length < 2) return "";
  const sd = state.subDiff || {};
  const isScope = sd.scope === scopeTag;
  const defaultLeft = subs[1]?.id || "";
  const defaultRight = subs[0]?.id || "";
  const leftId = (isScope && sd.leftId && subs.some((s) => s.id === sd.leftId)) ? sd.leftId : defaultLeft;
  const rightId = (isScope && sd.rightId && subs.some((s) => s.id === sd.rightId)) ? sd.rightId : defaultRight;
  const mode = sd.mode === "split" ? "split" : "unified";
  const result = isScope ? sd.result : null;

  const formatSubOpt = (s) => {
    const t = String(s.receivedAt || "").slice(5, 16);
    return `${shortId(s.id, 8, 4)} · ${s.verdict || "—"} · ${t}`;
  };

  let bodyHtml = "";
  if (result) {
    if (result.added === 0 && result.removed === 0) {
      bodyHtml = `<p class="page-head__sub" style="padding: 12px;">两次提交源码完全一致。</p>`;
    } else if (mode === "split") {
      const rows = buildSideBySideRows(result.ops);
      bodyHtml = `
        <div class="diff-scroll">
          <table class="diff-table">
            <tbody>
              ${rows
                .map(({ left, right }) => {
                  const lCls = left ? (left.type === "del" ? "diff-line--del" : "") : "diff-line--empty";
                  const rCls = right ? (right.type === "add" ? "diff-line--add" : "") : "diff-line--empty";
                  return `
                  <tr>
                    <td class="diff-ln ${lCls}">${left?.oldLine ?? ""}</td>
                    <td class="diff-mark ${lCls}">${left ? (left.type === "del" ? "-" : " ") : ""}</td>
                    <td class="diff-code ${lCls}">${escapeHtml(left ? left.text : "")}</td>
                    <td class="diff-ln diff-split-sep ${rCls}">${right?.newLine ?? ""}</td>
                    <td class="diff-mark ${rCls}">${right ? (right.type === "add" ? "+" : " ") : ""}</td>
                    <td class="diff-code ${rCls}">${escapeHtml(right ? right.text : "")}</td>
                  </tr>
                `;
                })
                .join("")}
            </tbody>
          </table>
        </div>
      `;
    } else {
      bodyHtml = `
        <div class="diff-scroll">
          <table class="diff-table">
            <tbody>
              ${result.ops
                .map((op) => {
                  const cls = op.type === "add" ? "diff-line--add" : op.type === "del" ? "diff-line--del" : "";
                  const mark = op.type === "add" ? "+" : op.type === "del" ? "-" : " ";
                  return `
                  <tr class="${cls}">
                    <td class="diff-ln">${op.oldLine ?? ""}</td>
                    <td class="diff-ln">${op.newLine ?? ""}</td>
                    <td class="diff-mark">${mark}</td>
                    <td class="diff-code">${escapeHtml(op.text)}</td>
                  </tr>
                `;
                })
                .join("")}
            </tbody>
          </table>
        </div>
      `;
    }
  }

  return `
    <div class="diff-toolbar" role="region" aria-label="对比两次提交">
      <select class="field-select" aria-label="旧版本" data-diff-select="left" data-diff-scope="${scopeTag}">
        ${subs.map((s) => `<option value="${escapeHtml(s.id)}" ${s.id === leftId ? "selected" : ""}>${escapeHtml(formatSubOpt(s))}</option>`).join("")}
      </select>
      <span class="page-head__sub">→</span>
      <select class="field-select" aria-label="新版本" data-diff-select="right" data-diff-scope="${scopeTag}">
        ${subs.map((s) => `<option value="${escapeHtml(s.id)}" ${s.id === rightId ? "selected" : ""}>${escapeHtml(formatSubOpt(s))}</option>`).join("")}
      </select>
      <button class="btn btn--sm" type="button" data-action="run-sub-diff" data-diff-scope="${scopeTag}" data-default-left="${escapeHtml(leftId)}" data-default-right="${escapeHtml(rightId)}" ${sd.busy ? "disabled" : ""}>${sd.busy ? "对比中…" : "版本对比"}</button>
    </div>
    ${isScope && sd.error ? renderApiBanner(sd.error, "error") : ""}
    ${
      result
        ? `
      <div class="diff-panel">
        <div class="diff-panel__inner">
          <div class="diff-panel__head">
            <div class="learner-cell-meta">
              <span class="cell-code">${escapeHtml(shortId(sd.leftId, 8, 4))} → ${escapeHtml(shortId(sd.rightId, 8, 4))}</span>
              <span class="diff-stat-add">+${result.added}</span>
              <span class="diff-stat-del">-${result.removed}</span>
            </div>
            <div class="learner-cell-meta">
              <button class="btn btn--quiet btn--sm" type="button" data-diff-mode="${mode === "unified" ? "split" : "unified"}">${mode === "unified" ? "并排视图" : "统一视图"}</button>
              <button class="btn btn--quiet btn--sm" type="button" data-action="close-sub-diff">关闭对比</button>
            </div>
          </div>
          ${bodyHtml}
        </div>
      </div>
    `
        : ""
    }
  `;
}

function renderKnowledgeMasteryHtml(state) {
  if (state.live.masteryError) {
    return renderApiBanner(state.live.masteryError);
  }
  const report = state.live.mastery;
  const tags = Array.isArray(report?.tags) ? report.tags : [];
  const practiced = tags.filter((t) => t.attempted_count > 0);
  const displayTags = practiced.length > 0 ? practiced : tags.slice(0, 8);

  if (displayTags.length === 0) {
    return `<p class="page-head__sub">暂无公开题库提交记录，完成几道题后将自动生成能力图谱。</p>`;
  }

  const levelLabels = {
    mastered: "精通",
    proficient: "熟练",
    developing: "巩固中",
    weak: "薄弱",
  };

  // Pure SVG Radar Chart for top 3..8 tags
  const radarItems = displayTags.slice(0, 8);
  let radarSvg = "";
  if (radarItems.length >= 3) {
    const cx = 130;
    const cy = 125;
    const maxR = 84;
    const n = radarItems.length;
    const pointAt = (idx, ratio) => {
      const angle = -Math.PI / 2 + (idx * 2 * Math.PI) / n;
      return [cx + Math.cos(angle) * maxR * ratio, cy + Math.sin(angle) * maxR * ratio];
    };
    const rings = [0.25, 0.5, 0.75, 1.0].map((r) => {
      const pts = radarItems.map((_, i) => pointAt(i, r).map((v) => v.toFixed(1)).join(",")).join(" ");
      return `<polygon class="mastery-radar__grid" points="${pts}"/>`;
    });
    const axes = radarItems.map((_, i) => {
      const [x, y] = pointAt(i, 1.0);
      return `<line class="mastery-radar__axis" x1="${cx}" y1="${cy}" x2="${x.toFixed(1)}" y2="${y.toFixed(1)}"/>`;
    });
    const dataPts = radarItems
      .map((item, i) => pointAt(i, Math.max(0.06, item.score / 100)).map((v) => v.toFixed(1)).join(","))
      .join(" ");
    const dots = radarItems.map((item, i) => {
      const [x, y] = pointAt(i, Math.max(0.06, item.score / 100));
      return `<circle class="mastery-radar__dot" cx="${x.toFixed(1)}" cy="${y.toFixed(1)}" r="3"/>`;
    });
    const labels = radarItems.map((item, i) => {
      const [x, y] = pointAt(i, 1.22);
      const anchor = Math.abs(x - cx) < 10 ? "middle" : x < cx ? "end" : "start";
      return `<text class="mastery-radar__label" x="${x.toFixed(1)}" y="${(y + 3).toFixed(1)}" text-anchor="${anchor}">${escapeHtml(item.tag)}</text>`;
    });
    radarSvg = `
      <div class="mastery-radar-box">
        <svg class="mastery-radar" viewBox="0 0 260 250" role="img" aria-label="知识点掌握度图谱">
          ${rings.join("")}
          ${axes.join("")}
          <polygon class="mastery-radar__area" points="${dataPts}"/>
          ${dots.join("")}
          ${labels.join("")}
        </svg>
        <div class="learner-cell-meta">
          <span class="page-head__sub">综合掌握度 <strong class="cell-code">${report?.overall_score ?? 0}%</strong></span>
          <span class="page-head__sub">· 已掌握标签 <strong class="cell-code">${report?.mastered_tags ?? 0}</strong></span>
        </div>
      </div>
    `;
  }

  return `
    <div class="mastery-grid">
      ${radarSvg || `<div class="mastery-radar-box"><div class="stat-cell__value">${report?.overall_score ?? 0}%</div><div class="page-head__sub">综合掌握度</div></div>`}
      <div class="mastery-bars">
        ${displayTags
          .slice(0, 12)
          .map(
            (t) => `
          <div class="mastery-row">
            <button class="mastery-tag-btn" type="button" data-jump-tag="${escapeHtml(t.tag)}" title="${escapeHtml(t.tag)}">${escapeHtml(t.tag)}</button>
            <div class="mastery-bar-track" aria-hidden="true">
              <div class="mastery-bar-fill mastery-bar-fill--${escapeHtml(t.level)}" style="width: ${Math.max(0, Math.min(100, t.score))}%;"></div>
            </div>
            <span class="cell-code" style="text-align: right;">${t.score}%</span>
            <span class="mastery-row__meta page-head__sub" style="text-align: right;">${t.solved_count} / ${t.catalog_count} 题 · ${escapeHtml(levelLabels[t.level] || t.level)}</span>
          </div>
        `
          )
          .join("")}
      </div>
    </div>
  `;
}

function renderWrongBookTabHtml(state) {
  const wb = state.live.wrongBook || { total_active: 0, due_count: 0, mastered_count: 0, entries: [] };
  const filter = state.wrongBookFilter || "all";
  const entries = Array.isArray(wb.entries) ? wb.entries : [];

  return `
    ${renderApiBanner(state.live.wrongBookError)}
    ${state.live.wrongBookNotice ? renderApiBanner(state.live.wrongBookNotice, "ok") : ""}
    <div class="stat-strip" style="margin-bottom: var(--space-md);" aria-label="错题本概览">
      <div class="stat-cell">
        <span class="stat-cell__label">进行中</span>
        <span class="stat-cell__value">${wb.total_active ?? 0}</span>
      </div>
      <div class="stat-cell">
        <span class="stat-cell__label">今日待复习</span>
        <span class="stat-cell__value">${wb.due_count ?? 0}</span>
      </div>
      <div class="stat-cell">
        <span class="stat-cell__label">已掌握</span>
        <span class="stat-cell__value">${wb.mastered_count ?? 0}</span>
      </div>
    </div>

    <div class="filter-bar" style="margin-bottom: var(--space-md);">
      ${[
        ["all", "全部错题"],
        ["due", "今日待复习"],
        ["active", "复习中"],
        ["mastered", "已掌握"],
      ]
        .map(
          ([k, label]) =>
            `<button class="diff-chip" type="button" aria-pressed="${filter === k}" data-wb-filter="${k}">${label}</button>`
        )
        .join("")}
    </div>

    ${
      entries.length === 0
        ? renderStatePanel({
            title: "当前筛选下暂无错题记录。公开练习未通过的题目会自动收录于此。",
            description: "在题库中练习遇到未通过的题目后，将自动进入错题本并生成 1d / 3d / 7d / 14d 间隔复习计划。",
          })
        : `
      <div class="wb-list">
        ${entries
          .map((item) => {
            const isMastered = Boolean(item.mastered_at);
            const nextStr = item.next_review_at
              ? API.formatUnixTime(item.next_review_at, { includeYear: false })
              : "";
            return `
            <article class="wb-card">
              <div class="wb-card__inner">
                <div class="wb-card__head">
                  <div class="learner-cell-meta">
                    <a class="problem-link" href="${safeHref(`#view=ide&problem=${encodeURIComponent(item.problem_id)}`)}" data-open-problem="${escapeHtml(item.problem_id)}" data-context="public">
                      <span class="cell-code">${escapeHtml(item.problem_id)}</span>
                      <span class="problem-title-sub">${escapeHtml(item.title)}</span>
                    </a>
                    ${renderDifficultyBadge(item.difficulty)}
                    <span class="wf-badge wf-badge--rejected">错 ${item.fail_count} 次</span>
                    ${
                      isMastered
                        ? `<span class="wf-badge wf-badge--approved">已掌握</span>`
                        : item.due_now
                        ? `<span class="wf-badge wf-badge--appeal">待复习</span>`
                        : `<span class="wf-badge wf-badge--ext">第 ${item.review_stage} 轮复习${nextStr ? ` · 下次复习 ${escapeHtml(nextStr)}` : ""}</span>`
                    }
                    ${item.solved_since_fail ? `<span class="wf-badge wf-badge--approved">已重做通过</span>` : ""}
                  </div>
                  <div class="learner-cell-meta">
                    <button class="btn btn--primary btn--sm" type="button" data-open-problem="${escapeHtml(item.problem_id)}" data-context="public">去重做</button>
                    ${
                      !isMastered
                        ? `
                      <button class="btn btn--sm" type="button" data-wb-action="review" data-wb-pid="${escapeHtml(item.problem_id)}" ${state.live.wrongBookBusy ? "disabled" : ""}>完成本轮复习</button>
                      <button class="btn btn--quiet btn--sm" type="button" data-wb-action="master" data-wb-pid="${escapeHtml(item.problem_id)}" ${state.live.wrongBookBusy ? "disabled" : ""}>标记已掌握</button>
                    `
                        : `<button class="btn btn--quiet btn--sm" type="button" data-wb-action="reopen" data-wb-pid="${escapeHtml(item.problem_id)}" ${state.live.wrongBookBusy ? "disabled" : ""}>重新加入复习</button>`
                    }
                    <button class="btn btn--quiet btn--sm" type="button" data-wb-delete="${escapeHtml(item.problem_id)}" ${state.live.wrongBookBusy ? "disabled" : ""}>移出错题本</button>
                  </div>
                </div>
                <form class="wb-notes-form" data-wb-notes-form="${escapeHtml(item.problem_id)}" novalidate>
                  <textarea class="field-input" name="notes" rows="2" placeholder="记录错因、边界条件或正确思路…">${escapeHtml(item.notes || "")}</textarea>
                  <button class="btn btn--sm" type="submit" ${state.live.wrongBookBusy ? "disabled" : ""}>保存笔记</button>
                </form>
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

function renderTemplatesTabHtml(state) {
  const templates = Array.isArray(state.live.codeTemplates) ? state.live.codeTemplates : [];
  const tf = state.templateForm || { id: null, language: "cpp", name: "", source: "", isDefault: false, busy: false, error: null, notice: "" };
  const langs = ["python3", "cpp", "c11", "cpp20", "java", "rust", "go", "nodejs", "pypy3"];

  return `
    ${renderApiBanner(tf.error)}
    ${state.live.templateLoadFailed ? '<button class="btn btn--quiet" type="button" data-action="retry-templates">模板加载失败，点击重试</button>' : ""}
    ${tf.notice ? renderApiBanner(tf.notice, "ok") : ""}
    <div class="split-panel-layout">
      <section class="split-panel-side" aria-label="${tf.id ? "编辑代码模板" : "新建代码模板"}">
        <div class="tray__head">
          <h2 class="tray__title">${tf.id ? "编辑代码模板" : "新建代码模板"}</h2>
          ${tf.id ? `<button class="btn btn--quiet btn--sm" type="button" data-action="reset-template-form">新建</button>` : ""}
        </div>
        <div class="split-panel-side__inner">
          <form id="form-code-template" class="form-stack" novalidate>
            <div class="form-field">
              <label for="tpl-lang">编程语言</label>
              <select id="tpl-lang" class="field-select" ${tf.id ? "disabled" : ""}>
                ${langs.map((l) => `<option value="${l}" ${tf.language === l ? "selected" : ""}>${escapeHtml(formatLangLabel(l))}</option>`).join("")}
              </select>
            </div>
            <div class="form-field">
              <label for="tpl-name">模板名称</label>
              <input id="tpl-name" class="field-input" type="text" value="${escapeHtml(tf.name)}" placeholder="输入模板名称（如 快读模板）" required>
            </div>
            <div class="form-field">
              <label for="tpl-source">模板代码</label>
              <textarea id="tpl-source" class="field-input cell-code" rows="8" placeholder="// ..." required>${escapeHtml(tf.source)}</textarea>
            </div>
            <label class="check-row">
              <input id="tpl-default" type="checkbox" ${tf.isDefault ? "checked" : ""}>
              <span>设为该语言默认模板</span>
            </label>
            <button class="btn btn--primary" type="submit" ${tf.busy ? "disabled" : ""}>${tf.busy ? "保存中…" : "保存模板"}</button>
          </form>
        </div>
      </section>

      <section class="split-panel-main" aria-label="代码模板">
        ${
          templates.length === 0
            ? renderStatePanel({
                title: "暂无自定义代码模板，可在此新建或在做题 IDE 工具栏一键保存。",
                description: "支持为 Python 3 / C++20 / Java 21 / Rust / Go 分别保存常用模板与默认模板。",
              })
            : `
          <div class="wb-list">
            ${templates
              .map(
                (t) => `
              <article class="wb-card">
                <div class="wb-card__inner">
                  <div class="wb-card__head">
                    <div class="learner-cell-meta">
                      <strong>${escapeHtml(t.name)}</strong>
                      <span class="tier-badge tier-badge--standard">${escapeHtml(formatLangLabel(t.language))}</span>
                      ${t.is_default ? `<span class="wf-badge wf-badge--approved">默认模板</span>` : ""}
                    </div>
                    <div class="learner-cell-meta">
                      <button class="btn btn--quiet btn--sm" type="button" data-edit-template="${t.id}">编辑</button>
                      ${!t.is_default ? `<button class="btn btn--quiet btn--sm" type="button" data-default-template="${t.id}">设为默认</button>` : ""}
                      <button class="btn btn--quiet btn--sm" type="button" data-delete-template="${t.id}">删除</button>
                    </div>
                  </div>
                  <pre class="code-block" style="max-height: 140px;">${escapeHtml(t.source)}</pre>
                </div>
              </article>
            `
              )
              .join("")}
          </div>
        `
        }
      </section>
    </div>
  `;
}

function renderOfflineBanner(state) {
  if (state.live.backendOnline !== false) return "";
  return renderApiBanner(
    state.live.globalError || { message: "未能连接到 CodeNexus 后端服务，请确认 codenexus-web 已启动。", requestId: null },
    "error",
    `<button class="btn btn--sm" type="button" data-action="retry-bootstrap">重新连接</button>`
  );
}

function formatPassRateCell(accepted, total) {
  const n = Number(total) || 0;
  const ac = Number(accepted) || 0;
  if (n <= 0) return `<span class="pass-rate-pill">—</span>`;
  const pct = Math.round((ac / n) * 100);
  return `<span class="pass-rate-pill" title="${ac} / ${n}">${ac} / ${n} · ${pct}%</span>`;
}

function renderActivityHeatmapHtml(days) {
  const map = new Map();
  let totalSubs = 0;
  let totalAc = 0;
  for (const d of days || []) {
    if (!d?.date) continue;
    const subs = Number(d.submissions) || 0;
    const ac = Number(d.accepted) || 0;
    map.set(d.date, { subs, ac });
    totalSubs += subs;
    totalAc += ac;
  }
  const today = new Date();
  const endUtc = Date.UTC(today.getUTCFullYear(), today.getUTCMonth(), today.getUTCDate());
  const totalDays = 182; // 26 weeks
  const cells = [];
  for (let i = totalDays - 1; i >= 0; i -= 1) {
    const dt = new Date(endUtc - i * 86400000);
    const iso = dt.toISOString().slice(0, 10);
    const rec = map.get(iso);
    const subs = rec?.subs || 0;
    const ac = rec?.ac || 0;
    const lvl = subs === 0 ? 0 : subs === 1 ? 1 : subs <= 3 ? 2 : subs <= 6 ? 3 : 4;
    const cls = lvl > 0 ? `heatmap-cell heatmap-cell--l${lvl}` : "heatmap-cell";
    const tip = `${iso} · ${subs} 次提交 · ${ac} AC`;
    cells.push(`<span class="${cls}" title="${escapeHtml(tip)}" aria-label="${escapeHtml(tip)}"></span>`);
  }
  return `
    <div class="heatmap-wrap">
      <div class="heatmap-head">
        <span class="page-head__sub">近 26 周公开练习：${totalSubs} 次提交 · ${totalAc} 次通过</span>
        <div class="heatmap-legend" aria-hidden="true">
          <span>少</span>
          <span class="heatmap-cell"></span>
          <span class="heatmap-cell heatmap-cell--l1"></span>
          <span class="heatmap-cell heatmap-cell--l2"></span>
          <span class="heatmap-cell heatmap-cell--l3"></span>
          <span class="heatmap-cell heatmap-cell--l4"></span>
          <span>多</span>
        </div>
      </div>
      <div class="heatmap-grid" role="img" aria-label="近 26 周练习活跃度热力图">${cells.join("")}</div>
    </div>
  `;
}

// ─── View 0: Home (High-Density OJ Workspace & Telemetry Dashboard) ─────
export function renderHomeView(state, ctx) {
  const viewer = ctx.getViewer();
  const lvl = resolveUserLevel(viewer.practiceScore);
  const learners = ctx.getSortedLearners();
  const topEight = learners.slice(0, 8);
  const problems = state.live.problems || [];
  const contests = state.live.contests || [];
  const submissions = state.live.submissions || [];
  const recentFeed = state.live.recentFeed || [];
  const announcements = state.live.announcements || [];
  const recs = Array.isArray(state.live.recommendations?.recommendations)
    ? state.live.recommendations.recommendations
    : [];
  const nextUnsolved = problems.find((p) => p.status !== "AC") || problems[0] || null;
  const focalProblem = recs[0]
    ? {
        id: recs[0].problem_id,
        title: recs[0].title,
        difficulty: recs[0].difficulty,
        reason: recs[0].reason,
        tag: recs[0].target_tag,
        tagScore: recs[0].target_tag_score,
        inWrongBook: Boolean(recs[0].in_wrong_book),
      }
    : nextUnsolved
    ? {
        id: nextUnsolved.id,
        title: nextUnsolved.title,
        difficulty: nextUnsolved.difficulty,
        reason: nextUnsolved.status === "WA" ? "上次未通过，继续调试" : "下一道未通过公开题",
        tag: nextUnsolved.tags?.[0] || "",
        tagScore: null,
        inWrongBook: false,
      }
    : null;

  const diffCounts = ctx.getCatalogDiffCounts();
  const totalCatalog = ctx.getCatalogTotal() || problems.length;
  const knownTags = ctx.getKnownTags().slice(0, 14);
  const dueWrongCount = state.live.wrongBook?.due_count || 0;
  const unreadNotifs = state.live.notifications?.unread_count || 0;
  const myGroupsCount = (state.live.studyGroups || []).length;
  const followingCount = (state.live.followingUsers || []).length;
  const myRankIdx = learners.findIndex((e) => e.handle === viewer.handle || e.name === state.live.rankingDisplayName);
  const myRank = myRankIdx >= 0 ? `#${learners[myRankIdx].rank}` : "—";
  const promoPct = lvl.next ? Math.min(100, Math.round((viewer.practiceScore / lvl.next) * 100)) : 100;
  const nextTier = lvl.next ? USER_LEVELS.find((u) => u.tier === lvl.tier + 1) : null;
  const langs = (state.live.languages || ["python3"]).map(formatLangLabel);
  const activeRecentIds = new Set(recentFeed.map((r) => r.learner_id).filter(Boolean));
  const activeLearnerCount = Math.max(learners.length, activeRecentIds.size);
  const classes = state.live.classes || [];
  const activeContests = contests.filter((c) => c.status !== "ended").length;
  const openReports = (state.live.moderationReports || []).filter((r) => r.status === "open").length;

  // 1) Compact Single-Row Command & Telemetry Bar (Zero slogans)
  const quickJumpForm = `
    <form id="form-home-quick-jump" class="home-jump-form" role="search" aria-label="题号或关键词直达" novalidate>
      <input
        id="home-quick-jump"
        class="field-input home-jump-input"
        type="search"
        value="${escapeHtml(state.homeQuickJump || "")}"
        placeholder="题号 / 标题 / 标签，Enter 直达"
        autocomplete="off"
      >
    </form>
  `;

  let topBarMetaHtml = "";
  let topBarPrimaryBtn = "";
  if (viewer.isTeacher) {
    topBarMetaHtml = `
      <div class="home-topbar__id">
        ${renderUserAvatar(viewer.handle, viewer.username, "sm")}
        <strong class="home-topbar__name">${escapeHtml(viewer.username)}</strong>
        <span class="home-role-pill">教师</span>
      </div>
      <div class="home-stat-chips">
        <button class="home-stat-chip" type="button" data-open-classroom-tab="grading"><span>班级</span><strong>${classes.length}</strong></button>
        <button class="home-stat-chip" type="button" data-nav="problems"><span>公开题</span><strong>${totalCatalog}</strong></button>
        <button class="home-stat-chip" type="button" data-nav="contests"><span>活跃竞赛</span><strong>${activeContests}</strong></button>
        <button class="home-stat-chip ${unreadNotifs > 0 ? "is-accent" : ""}" type="button" data-open-community-tab="notifications"><span>未读</span><strong>${unreadNotifs}</strong></button>
        ${classes
          .slice(0, 2)
          .map(
            (c) =>
              `<button class="home-stat-chip home-stat-chip--link" type="button" data-open-class-id="${escapeHtml(c.class_id)}"><span>${escapeHtml(`${c.academic_year} ${c.grade}年级 ${c.label}班`)}</span>${ICONS.arrowRight}</button>`
          )
          .join("")}
      </div>
    `;
    topBarPrimaryBtn = `
      <button class="btn btn--sm btn--primary" type="button" data-open-classroom-tab="grading">班级作业</button>
      <button class="btn btn--sm" type="button" data-nav="create-problem">出题</button>
    `;
  } else if (viewer.canSubmit) {
    topBarMetaHtml = `
      <div class="home-topbar__id">
        ${renderUserAvatar(viewer.handle, viewer.username, "sm")}
        <strong class="home-topbar__name">${escapeHtml(viewer.username)}</strong>
        <span class="home-role-pill">${escapeHtml(lvl.name)}</span>
      </div>
      <div class="home-stat-chips">
        <button class="home-stat-chip" type="button" data-nav="leaderboard" title="${nextTier ? `晋级 ${escapeHtml(nextTier.name)} · 差 ${Math.max(0, lvl.next - viewer.practiceScore)} 分` : ""}">
          <span>积分</span>
          <strong>${viewer.practiceScore}${lvl.next ? `/${lvl.next}` : ""}</strong>
          ${
            nextTier
              ? `<span class="home-mini-meter" aria-hidden="true"><span style="width:${promoPct}%"></span></span>`
              : ""
          }
        </button>
        <button class="home-stat-chip" type="button" data-nav="profile"><span>AC</span><strong>${viewer.publicSolved}</strong></button>
        <button class="home-stat-chip" type="button" data-nav="leaderboard"><span>排名</span><strong>${escapeHtml(myRank)}</strong></button>
        <button class="home-stat-chip" type="button" data-open-profile-tab="portfolio"><span>Rating</span><strong>${viewer.contestRating !== null ? viewer.contestRating : "—"}</strong></button>
        <button class="home-stat-chip ${dueWrongCount > 0 ? "is-accent" : ""}" type="button" data-open-profile-tab="wrong-book"><span>错题</span><strong>${dueWrongCount}</strong></button>
        <button class="home-stat-chip ${unreadNotifs > 0 ? "is-accent" : ""}" type="button" data-open-community-tab="notifications"><span>未读</span><strong>${unreadNotifs}</strong></button>
      </div>
    `;
    topBarPrimaryBtn = focalProblem
      ? `<button class="btn btn--sm btn--primary" type="button" data-open-problem="${escapeHtml(focalProblem.id)}" data-context="public">做题 ${escapeHtml(focalProblem.id)}</button>`
      : `<button class="btn btn--sm btn--primary" type="button" data-nav="problems">全部题库</button>`;
  } else {
    topBarMetaHtml = `
      <div class="home-topbar__id">
        <h1 class="home-topbar__brand">CodeNexus</h1>
        <span class="home-status-pill"><span class="home-status-dot" aria-hidden="true"></span><span>评测在线</span></span>
      </div>
      <div class="home-stat-chips">
        <button class="home-stat-chip" type="button" data-nav="problems"><span>公开题</span><strong>${totalCatalog}</strong></button>
        <button class="home-stat-chip" type="button" data-nav="submissions"><span>活跃选手</span><strong>${activeLearnerCount}</strong></button>
        <span class="home-stat-chip"><span>语言</span><strong>${escapeHtml(langs.join(" / "))}</strong></span>
        <span class="home-stat-chip hide-sm"><span>赛制</span><strong>ACM · IOI · OI</strong></span>
      </div>
    `;
    topBarPrimaryBtn = `<button class="btn btn--sm btn--primary" type="button" data-nav="auth">登录 / 注册</button>`;
  }

  const topBarHtml = `
    <section class="home-topbar" aria-label="工作台状态栏">
      <div class="home-topbar__inner">
        <div class="home-topbar__meta">${topBarMetaHtml}</div>
        <div class="home-topbar__tools">
          ${quickJumpForm}
          ${topBarPrimaryBtn}
        </div>
      </div>
    </section>
  `;

  // 1.5) Optional Pinned System Announcements (compact single-line rows)
  const announcementsHtml =
    announcements.length > 0
      ? `
      <section class="home-notice-bar" aria-label="站点公告">
        ${announcements
          .slice(0, 2)
          .map(
            (a) => `
          <div class="home-notice-row">
            <span class="rule-badge ${a.severity === "warning" ? "verdict--tle" : "verdict--none"}">公告</span>
            <strong>${escapeHtml(a.title)}</strong>
            ${a.body ? `<span class="home-notice-row__body">${escapeHtml(a.body)}</span>` : ""}
          </div>
        `
          )
          .join("")}
      </section>
    `
      : "";

  // 1.8) Signed-in Compact Action / Focus Strip (single row, high signal)
  let focusStripHtml = "";
  if (viewer.isTeacher) {
    focusStripHtml = `
      <nav class="home-focus-strip" aria-label="教师快捷工具">
        <div class="home-focus-strip__inner">
          <div class="home-shortcut-row">
            <button class="home-shortcut-pill" type="button" data-open-classroom-tab="grading">${ICONS.school}<span>班级批改与分层</span></button>
            <button class="home-shortcut-pill" type="button" data-open-classroom-tab="analytics">${ICONS.book}<span>错因聚类与讲评</span></button>
            <button class="home-shortcut-pill" type="button" data-nav="create-problem">${ICONS.code}<span>出题与变式草稿</span></button>
            <button class="home-shortcut-pill" type="button" data-nav="create-contest">${ICONS.trophy}<span>新建竞赛</span></button>
            <button class="home-shortcut-pill" type="button" data-open-community-tab="moderation">${ICONS.shield}<span>内容审核${openReports > 0 ? ` (${openReports})` : ""}</span></button>
            <button class="home-shortcut-pill" type="button" data-nav="ops">${ICONS.wrench}<span>判题运维</span></button>
          </div>
        </div>
      </nav>
    `;
  } else if (viewer.canSubmit) {
    focusStripHtml = `
      <section class="home-focus-strip" aria-label="下一题建议与快捷入口">
        <div class="home-focus-strip__inner">
          ${
            focalProblem
              ? `
            <div class="home-focus-inline">
              <span class="home-focus-tag">${focalProblem.inWrongBook ? "错题优先" : "推荐下一题"}</span>
              <button class="home-focus-prob" type="button" data-open-problem="${escapeHtml(focalProblem.id)}" data-context="public">
                <span class="cell-code">${escapeHtml(focalProblem.id)}</span>
                <strong>${escapeHtml(focalProblem.title)}</strong>
              </button>
              ${renderDifficultyBadge(focalProblem.difficulty)}
              ${
                focalProblem.tag
                  ? `<button class="tag-chip tag-chip--btn" type="button" data-jump-tag="${escapeHtml(focalProblem.tag)}">${escapeHtml(focalProblem.tag)}${focalProblem.tagScore !== null ? ` ${focalProblem.tagScore}%` : ""}</button>`
                  : ""
              }
              <span class="home-focus-reason" title="${escapeHtml(focalProblem.reason)}">${escapeHtml(focalProblem.reason)}</span>
            </div>
          `
              : ""
          }
          <div class="home-shortcut-row">
            <button class="home-shortcut-pill" type="button" data-open-profile-tab="wrong-book"><span>错题本</span>${dueWrongCount > 0 ? `<span class="tab__count">${dueWrongCount}</span>` : ""}</button>
            <button class="home-shortcut-pill" type="button" data-open-profile-tab="portfolio"><span>成长档案</span></button>
            <button class="home-shortcut-pill" type="button" data-open-community-tab="feed"><span>社区</span>${followingCount > 0 ? `<span class="cell-code">${followingCount}</span>` : ""}</button>
            ${viewer.hasClassroom ? `<button class="home-shortcut-pill" type="button" data-nav="classroom"><span>班级作业</span></button>` : ""}
          </div>
        </div>
      </section>
    `;
  }

  // 2) Main Column — Section A: High-Density Public Problem Table
  const homeDiff = state.homeDiffFilter || "all";
  const hardSet = new Set(["advanced", "challenge", "elite", "extreme"]);
  const filteredProbs = problems.filter((p) => {
    if (homeDiff === "all") return true;
    if (homeDiff === "hard") return hardSet.has(p.difficulty);
    return p.difficulty === homeDiff;
  });
  const displayProbs = filteredProbs.slice(0, 10);

  const problemsTableHtml = `
    <section class="home-panel" aria-label="公开题库速览">
      <div class="home-panel__head home-panel__head--wrap">
        <div class="home-panel__head-left">
          <h2 class="home-panel__title">公开题库</h2>
          <span class="cell-code home-panel__count">${filteredProbs.length}/${totalCatalog}</span>
          <div class="home-seg-pills" role="group" aria-label="难度筛选">
            ${[
              ["all", "全部"],
              ["introductory", "入门"],
              ["basic", "基础"],
              ["intermediate", "进阶"],
              ["hard", "提高+"],
            ]
              .map(
                ([k, lbl]) =>
                  `<button class="home-seg-pill" type="button" aria-pressed="${homeDiff === k}" data-home-diff="${k}">${lbl}</button>`
              )
              .join("")}
          </div>
        </div>
        <button class="home-link" type="button" data-nav="problems">全部题库 →</button>
      </div>
      <div class="home-panel__body home-panel__body--table">
        ${
          state.live.problemsLoading && problems.length === 0
            ? `<div class="home-empty-inline">正在加载题库…</div>`
            : displayProbs.length === 0
            ? `<div class="home-empty-inline">当前筛选下暂无公开题目。<button class="home-link" type="button" data-home-diff="all">查看全部</button></div>`
            : `
          <div class="home-table-wrap">
            <table class="home-table">
              <thead>
                <tr>
                  <th style="width: 78px;">题号</th>
                  <th>题目与标签</th>
                  <th style="width: 118px;">难度 / 分值</th>
                  <th class="hide-sm" style="width: 108px;">通过率</th>
                  <th style="width: 78px; text-align: right;">${viewer.canSubmit ? "状态" : "版本"}</th>
                </tr>
              </thead>
              <tbody>
                ${displayProbs
                  .map((p) => {
                    const pts = DIFFICULTIES[p.difficulty]?.points ?? 0;
                    return `
                    <tr>
                      <td>
                        <button class="home-table__code" type="button" data-open-problem="${escapeHtml(p.id)}" data-context="public">${escapeHtml(p.id)}</button>
                      </td>
                      <td>
                        <div class="home-table__title-cell">
                          <button class="home-table__title" type="button" data-open-problem="${escapeHtml(p.id)}" data-context="public">${escapeHtml(p.title)}</button>
                          ${(p.tags || [])
                            .slice(0, 2)
                            .map((t) => `<button class="tag-chip tag-chip--btn hide-sm" type="button" data-jump-tag="${escapeHtml(t)}">${escapeHtml(t)}</button>`)
                            .join("")}
                        </div>
                      </td>
                      <td>
                        <span class="home-table__diff">
                          ${renderDifficultyBadge(p.difficulty)}
                          ${pts > 0 ? `<span class="cell-code home-table__pts">+${pts}</span>` : ""}
                        </span>
                      </td>
                      <td class="hide-sm">
                        ${p.submissionCount > 0 ? formatPassRateCell(p.acceptedCount, p.submissionCount) : `<span class="cell-code page-head__sub">—</span>`}
                      </td>
                      <td style="text-align: right;">
                        ${viewer.canSubmit ? renderVerdictBadge(p.status) : `<span class="cell-code page-head__sub">${escapeHtml(p.version)}</span>`}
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
      </div>
    </section>
  `;

  // 3) Main Column — Section B: Compact Contests Schedule Table (when contests available)
  const contestsTableHtml =
    viewer.canSubmit && contests.length > 0
      ? `
      <section class="home-panel" aria-label="近期竞赛排期">
        <div class="home-panel__head">
          <div class="home-panel__head-left">
            <h2 class="home-panel__title">近期竞赛</h2>
            <span class="cell-code home-panel__count">${contests.length}</span>
          </div>
          <button class="home-link" type="button" data-nav="contests">全部竞赛 →</button>
        </div>
        <div class="home-panel__body home-panel__body--table">
          <div class="home-table-wrap">
            <table class="home-table">
              <thead>
                <tr>
                  <th style="width: 84px;">状态</th>
                  <th>赛事名称</th>
                  <th style="width: 112px;">赛制</th>
                  <th class="hide-sm" style="width: 112px;">开始时间</th>
                  <th style="width: 84px; text-align: right;">操作</th>
                </tr>
              </thead>
              <tbody>
                ${contests
                  .slice(0, 4)
                  .map((c) => {
                    const actionBtn =
                      c.registrationOpen && c.registrationEligible && !c.isRegistered
                        ? `<button class="btn btn--sm btn--primary" type="button" data-register-contest="${escapeHtml(c.id)}">报名</button>`
                        : `<button class="btn btn--sm" type="button" data-open-contest="${escapeHtml(c.id)}">${c.status === "ended" ? "补题" : "进入"}</button>`;
                    return `
                    <tr>
                      <td>${renderContestStatusBadge(c.status, c.statusLabel)}</td>
                      <td>
                        <a class="home-table__title" href="${safeHref(`#view=contest-room&contest=${encodeURIComponent(c.id)}`)}" data-open-contest="${escapeHtml(c.id)}">${escapeHtml(c.title || c.id)}</a>
                      </td>
                      <td>
                        <span class="inline-code-pill">${escapeHtml(c.format || "ACM")}</span>
                        ${c.teamSizeMax > 1 ? `<span class="cell-code page-head__sub">≤${c.teamSizeMax}人</span>` : ""}
                      </td>
                      <td class="hide-sm"><span class="cell-code page-head__sub">${escapeHtml(String(c.startTime).slice(5, 16))}</span></td>
                      <td style="text-align: right;">${actionBtn}</td>
                    </tr>
                  `;
                  })
                  .join("")}
              </tbody>
            </table>
          </div>
        </div>
      </section>
    `
      : "";

  // 4) Main Column — Section C: Live Submissions Status Table (Guest + Student + Teacher)
  const subTab = viewer.canSubmit && state.homeSubTab === "mine" ? "mine" : "public";
  const submissionsTableHtml = `
    <section class="home-panel" aria-label="实时评测记录">
      <div class="home-panel__head home-panel__head--wrap">
        <div class="home-panel__head-left">
          <h2 class="home-panel__title">实时评测</h2>
          ${
            viewer.canSubmit
              ? `
            <div class="home-seg-pills" role="group" aria-label="提交范围切换">
              <button class="home-seg-pill" type="button" aria-pressed="${subTab === "public"}" data-home-sub-tab="public">全站公开 (${recentFeed.length})</button>
              <button class="home-seg-pill" type="button" aria-pressed="${subTab === "mine"}" data-home-sub-tab="mine">我的提交 (${submissions.length})</button>
            </div>
          `
              : `<span class="cell-code home-panel__count">${recentFeed.length}</span>`
          }
        </div>
        <button class="home-link" type="button" data-nav="${subTab === "mine" ? "profile" : "submissions"}">全部记录 →</button>
      </div>
      <div class="home-panel__body home-panel__body--table">
        ${
          subTab === "mine"
            ? submissions.length === 0
              ? `<div class="home-empty-inline">暂无提交记录。</div>`
              : `
            <div class="home-table-wrap">
              <table class="home-table">
                <thead>
                  <tr>
                    <th style="width: 96px;">时间</th>
                    <th>题目</th>
                    <th style="width: 96px;">结果</th>
                    <th class="hide-sm" style="width: 92px;">语言</th>
                    <th class="hide-sm" style="width: 76px; text-align: right;">耗时</th>
                  </tr>
                </thead>
                <tbody>
                  ${submissions
                    .slice(0, 8)
                    .map((s) => {
                      const prob = problems.find((x) => x.id === s.problemId);
                      return `
                      <tr>
                        <td><span class="cell-code page-head__sub">${escapeHtml(String(s.receivedAt).slice(5, 16))}</span></td>
                        <td>
                          <button class="home-table__title" type="button" data-open-problem="${escapeHtml(s.problemId)}" data-context="public">
                            <span class="cell-code">${escapeHtml(s.problemId)}</span> ${escapeHtml(prob ? prob.title : "")}
                          </button>
                        </td>
                        <td>${renderVerdictBadge(s.verdict)}</td>
                        <td class="hide-sm"><span class="cell-code page-head__sub">${escapeHtml(s.language)}</span></td>
                        <td class="hide-sm" style="text-align: right;"><span class="cell-code page-head__sub">${s.timeMs != null ? `${s.timeMs}ms` : "—"}</span></td>
                      </tr>
                    `;
                    })
                    .join("")}
                </tbody>
              </table>
            </div>
          `
            : recentFeed.length === 0
            ? `<div class="home-empty-inline">暂无全站公开提交记录。</div>`
            : `
          <div class="home-table-wrap">
            <table class="home-table">
              <thead>
                <tr>
                  <th style="width: 76px;">时间</th>
                  <th style="width: 118px;">用户</th>
                  <th>题目</th>
                  <th style="width: 96px;">结果</th>
                  <th class="hide-sm" style="width: 120px; text-align: right;">语言 / 耗时</th>
                </tr>
              </thead>
              <tbody>
                ${recentFeed
                  .slice(0, 8)
                  .map((r) => {
                    const verdict = API.mapBackendVerdict(r.result, r.score_basis_points);
                    const judgeTime = formatJudgeTime(r, "");
                    const scoreStr = r.score_basis_points != null && verdict !== "AC" ? ` ${API.formatBasisPoints(r.score_basis_points)}` : "";
                    return `
                    <tr>
                      <td><span class="cell-code page-head__sub" title="${escapeHtml(API.formatUnixTime(r.received_at, { includeYear: false }))}">${escapeHtml(formatRelativeTime(r.received_at))}</span></td>
                      <td>
                        <button class="home-table__user" type="button" data-open-user="${escapeHtml(r.learner_id)}">
                          ${renderUserAvatar(r.learner_id, r.display_name || r.learner_id, "xs")}
                          <span>${escapeHtml(r.display_name || r.learner_id)}</span>
                        </button>
                      </td>
                      <td>
                        <button class="home-table__title" type="button" data-open-problem="${escapeHtml(r.problem_id)}" data-context="public">
                          <span class="cell-code">${escapeHtml(r.problem_id)}</span> ${escapeHtml(r.problem_title || "")}
                        </button>
                      </td>
                      <td>${renderVerdictBadge(verdict)}${scoreStr ? `<span class="cell-code page-head__sub">${escapeHtml(scoreStr)}</span>` : ""}</td>
                      <td class="hide-sm" style="text-align: right;">
                        <span class="cell-code page-head__sub">${escapeHtml(formatLangLabel(r.language))}${judgeTime ? " · " + judgeTime : ""}</span>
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
      </div>
    </section>
  `;

  // 5) Right Rail — Card 1: Role-Specific Dense Info Card
  let railPrimaryHtml = "";
  if (viewer.isTeacher) {
    railPrimaryHtml = `
      <section class="home-panel" aria-label="教学概况">
        <div class="home-panel__head">
          <h2 class="home-panel__title">任课班级与队列</h2>
          <button class="home-link" type="button" data-open-classroom-tab="grading">进入教学 →</button>
        </div>
        <div class="home-panel__body">
          <dl class="home-spec-list">
            <div><dt>任课班级</dt><dd class="cell-code">${classes.length}</dd></div>
            <div><dt>活跃竞赛</dt><dd class="cell-code">${activeContests}</dd></div>
            <div><dt>待处理举报</dt><dd class="cell-code">${openReports}</dd></div>
            <div><dt>公开题数</dt><dd class="cell-code">${totalCatalog}</dd></div>
          </dl>
          ${
            classes.length > 0
              ? `
            <div class="home-rail-links">
              ${classes
                .slice(0, 4)
                .map(
                  (c) => `
                <button class="home-rail-link" type="button" data-open-class-id="${escapeHtml(c.class_id)}">
                  <span>${escapeHtml(`${c.academic_year} ${c.grade}年级 ${c.label}班`)}</span>
                  ${ICONS.arrowRight}
                </button>
              `
                )
                .join("")}
            </div>
          `
              : ""
          }
        </div>
      </section>
    `;
  } else if (viewer.canSubmit && recs.length > 0) {
    railPrimaryHtml = `
      <section class="home-panel" aria-label="薄弱点推荐">
        <div class="home-panel__head">
          <h2 class="home-panel__title">薄弱点推荐</h2>
          <button class="home-link" type="button" data-nav="problems">更多 →</button>
        </div>
        <div class="home-panel__body home-panel__body--list">
          <div class="home-rec-list">
            ${recs
              .slice(0, 3)
              .map(
                (r) => `
              <button class="home-rec-item" type="button" data-open-problem="${escapeHtml(r.problem_id)}" data-context="public">
                <span class="home-rec-item__top">
                  <span class="cell-code">${escapeHtml(r.problem_id)}</span>
                  <strong>${escapeHtml(r.title)}</strong>
                  ${renderDifficultyBadge(r.difficulty)}
                </span>
                <span class="home-rec-item__meta">
                  <span class="metric-pill">${escapeHtml(r.target_tag)} · ${r.target_tag_score}%</span>
                  ${r.in_wrong_book ? `<span class="rule-badge verdict--partial">错题本</span>` : ""}
                </span>
                <span class="home-rec-item__reason">${escapeHtml(r.reason)}</span>
              </button>
            `
              )
              .join("")}
          </div>
        </div>
      </section>
    `;
  } else if (!viewer.canSubmit) {
    railPrimaryHtml = `
      <section class="home-panel" aria-label="评测环境规格">
        <div class="home-panel__head">
          <h2 class="home-panel__title">平台规格</h2>
          <button class="home-link" type="button" data-nav="auth">登录 →</button>
        </div>
        <div class="home-panel__body">
          <dl class="home-spec-list">
            <div><dt>公开题库</dt><dd class="cell-code">${totalCatalog} 题</dd></div>
            <div><dt>活跃提交者</dt><dd class="cell-code">${activeLearnerCount} 人</dd></div>
            <div><dt>支持语言</dt><dd class="cell-code">${escapeHtml(langs.join(", "))}</dd></div>
            <div><dt>运行隔离</dt><dd>无网络沙箱</dd></div>
            <div><dt>赛制支持</dt><dd class="cell-code">ACM / IOI / OI</dd></div>
            <div><dt>练习计分</dt><dd>8 档难度分级</dd></div>
          </dl>
          <div class="home-spec-actions">
            <button class="btn btn--sm btn--primary" type="button" data-nav="auth">登录 / 注册</button>
            <button class="btn btn--sm" type="button" data-nav="leaderboard">公开榜单</button>
          </div>
        </div>
      </section>
    `;
  }

  // 6) Right Rail — Card 2: Leaderboard Top 8
  const railLeaderboardHtml = `
    <section class="home-panel" aria-label="公开练习榜">
      <div class="home-panel__head">
        <h2 class="home-panel__title">练习榜 Top 8</h2>
        <button class="home-link" type="button" data-nav="leaderboard">完整榜单 →</button>
      </div>
      <div class="home-panel__body home-panel__body--list">
        ${
          topEight.length === 0
            ? `<p class="home-panel__copy" style="padding: 8px 10px;">尚无开启公开排名的选手。</p>`
            : `
          <div class="home-top-list">
            ${topEight
              .map(
                (entry) => `
              <button class="home-top-row" type="button" data-open-learner="${escapeHtml(entry.handle)}">
                <span class="rank-num ${entry.rank <= 3 ? "is-top" : ""}">#${entry.rank}</span>
                ${renderUserAvatar(entry.handle, entry.name, "xs")}
                ${renderUserLevel(entry.name, entry.score)}
                <span class="home-top-row__ac" title="通过 ${entry.publicSolved} 题">${entry.score} 分</span>
              </button>
            `
              )
              .join("")}
          </div>
        `
        }
      </div>
    </section>
  `;

  // 7) Right Rail — Card 3: Difficulty & Tag Index
  const railDiffHtml = `
    <section class="home-panel" aria-label="难度与标签索引">
      <div class="home-panel__head">
        <h2 class="home-panel__title">难度与标签</h2>
      </div>
      <div class="home-panel__body">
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
        ${
          knownTags.length > 0
            ? `
          <div class="home-tag-cloud" aria-label="热门标签">
            ${knownTags
              .map((t) => `<button class="tag-chip tag-chip--btn" type="button" data-jump-tag="${escapeHtml(t)}">${escapeHtml(t)}</button>`)
              .join("")}
          </div>
        `
            : ""
        }
      </div>
    </section>
  `;

  // 8) Right Rail — Card 4: Compact Community Pulse
  const pulseItems = [];
  if (viewer.canSubmit && (state.live.followingFeed || []).length > 0) {
    for (const f of state.live.followingFeed.slice(0, 4)) {
      pulseItems.push({
        actorId: f.actor_id,
        actorName: f.actor_name || f.actor_id,
        summary: f.title,
        ts: f.created_at,
        linkHash: f.link_hash || `#view=user&id=${encodeURIComponent(f.actor_id)}`,
      });
    }
  } else {
    for (const r of recentFeed.slice(0, 4)) {
      const verdict = API.mapBackendVerdict(r.result, r.score_basis_points);
      pulseItems.push({
        actorId: r.learner_id,
        actorName: r.display_name || r.learner_id,
        summary: `${verdict === "AC" ? "AC" : verdict} ${r.problem_id}${r.problem_title ? ` ${r.problem_title}` : ""}`,
        ts: r.received_at,
        linkHash: `#view=ide&problem=${encodeURIComponent(r.problem_id)}`,
      });
    }
  }

  const railPulseHtml = `
    <section class="home-panel" aria-label="社区动态">
      <div class="home-panel__head">
        <h2 class="home-panel__title">社区动态</h2>
        <button class="home-link" type="button" ${viewer.canSubmit ? 'data-open-community-tab="feed"' : 'data-nav="submissions"'}>${viewer.canSubmit ? "广场 →" : "提交 →"}</button>
      </div>
      <div class="home-panel__body home-panel__body--list">
        ${
          pulseItems.length === 0
            ? `<p class="home-panel__copy" style="padding: 8px 10px;">暂无最新动态。</p>`
            : `
          <div class="home-pulse-list">
            ${pulseItems
              .map(
                (p) => `
              <a class="home-pulse-row" href="${safeHref(p.linkHash)}">
                ${renderUserAvatar(p.actorId, p.actorName, "xs")}
                <span class="home-pulse-row__body">
                  <strong>${escapeHtml(p.actorName)}</strong>
                  <span>${escapeHtml(p.summary)}</span>
                </span>
                <span class="home-pulse-row__time" title="${escapeHtml(API.formatUnixTime(p.ts, { includeYear: false }))}">${escapeHtml(formatRelativeTime(p.ts))}</span>
              </a>
            `
              )
              .join("")}
          </div>
        `
        }
      </div>
    </section>
  `;

  return `
    ${renderOfflineBanner(state) || renderApiBanner(state.live.globalError)}
    ${topBarHtml}
    ${announcementsHtml}
    ${focusStripHtml}

    <div class="home-grid">
      <div class="home-main">
        ${problemsTableHtml}
        ${contestsTableHtml}
        ${submissionsTableHtml}
      </div>
      <aside class="home-rail" aria-label="规格、排行与索引">
        ${railPrimaryHtml}
        ${railLeaderboardHtml}
        ${railDiffHtml}
        ${railPulseHtml}
      </aside>
    </div>
  `;
}

// ─── View 1: Public Problem Bank ─────────────────────────────────────────
export function renderProblemsView(state, ctx) {
  const viewer = ctx.getViewer();
  const problems = state.live.problems;
  const allTags = ctx.getKnownTags();
  const diffCounts = ctx.getCatalogDiffCounts();
  const totalCatalog = ctx.getCatalogTotal();
  const nextUnsolved = problems.find((p) => p.status !== "AC") || problems[0] || null;

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>题库</h1>
        <p class="page-head__sub">公开题目 <span class="cell-code">${problems.length}</span>${state.live.problemsNext ? "+" : ""}</p>
      </div>
      <div class="page-head__actions">
        ${viewer.isTeacher ? `<button class="btn" type="button" data-nav="create-problem">新建题目</button>` : ""}
        ${nextUnsolved ? `<button class="btn btn--primary" type="button" data-open-problem="${escapeHtml(nextUnsolved.id)}" data-context="public">做题 ${escapeHtml(nextUnsolved.id)}</button>` : ""}
      </div>
    </header>

    ${renderOfflineBanner(state) || renderApiBanner(state.live.problemsError || state.live.globalError)}

    ${
      viewer.canSubmit && state.live.recommendations && (state.live.recommendations.recommendations || []).length > 0
        ? `
      <section class="tray" style="margin-bottom: var(--space-md);" aria-label="为你推荐（基于知识漏洞与错题）">
        <div class="tray__head">
          <div>
            <h2 class="tray__title">为你推荐（基于知识漏洞与错题）</h2>
            <p class="page-head__sub">舒适区：${escapeHtml((DIFFICULTIES[state.live.recommendations.comfort_difficulty] || DIFFICULTIES.basic).label)} → 推荐进阶：${escapeHtml((DIFFICULTIES[state.live.recommendations.stretch_difficulty] || DIFFICULTIES.intermediate).label)}</p>
          </div>
          <button class="btn btn--quiet btn--sm" type="button" data-action="refresh-recommendations">刷新推荐</button>
        </div>
        <div class="tray__card">
          <div class="rec-grid">
            ${state.live.recommendations.recommendations
              .map(
                (r) => `
              <article class="rec-card">
                <div class="rec-card__head">
                  <button class="problem-link" type="button" data-open-problem="${escapeHtml(r.problem_id)}" data-context="public">
                    <span class="cell-code">${escapeHtml(r.problem_id)}</span>
                  </button>
                  ${renderDifficultyBadge(r.difficulty)}
                </div>
                <strong style="font-size: var(--text-sm);">${escapeHtml(r.title)}</strong>
                <div style="display: flex; flex-wrap: wrap; gap: 4px; align-items: center;">
                  <span class="metric-pill">${escapeHtml(r.target_tag)} · 掌握度 ${r.target_tag_score}%</span>
                  ${r.in_wrong_book ? `<span class="rule-badge verdict--partial">错题本关联</span>` : ""}
                </div>
                <div class="rec-card__reason">${escapeHtml(r.reason)}</div>
              </article>
            `
              )
              .join("")}
          </div>
        </div>
      </section>
    `
        : ""
    }

    <div class="diff-strip" role="group" aria-label="按难度筛选">
      <button class="diff-chip" type="button" data-diff-chip="all" aria-pressed="${state.difficulty === "all"}">
        <span class="diff-chip__bar" aria-hidden="true"></span>
        <span class="diff-chip__label">全部</span>
        <span class="diff-chip__count">${totalCatalog}</span>
      </button>
      ${DIFF_ORDER.map((key) => {
        const d = DIFFICULTIES[key];
        return `
          <button class="diff-chip ${d.cls}" type="button" data-diff-chip="${d.key}" aria-pressed="${state.difficulty === d.key}">
            <span class="diff-chip__bar" aria-hidden="true"></span>
            <span class="diff-chip__label">${escapeHtml(d.label)}</span>
            <span class="diff-chip__count">${diffCounts[key] || 0}</span>
          </button>
        `;
      }).join("")}
    </div>

    <div class="toolbar" role="search" aria-label="题库筛选">
      <label class="visually-hidden" for="problem-search">按题号或标题检索</label>
      <input id="problem-search" class="field-input toolbar__search" type="search" value="${escapeHtml(state.search)}" placeholder="搜索题号（如 P1001、1001）或标题（按 / 聚焦）">

      <div class="toolbar__group">
        <label class="visually-hidden" for="filter-tag">按算法标签筛选</label>
        <select id="filter-tag" class="field-select">
          <option value="all">全部标签</option>
          ${allTags.map((t) => `<option value="${escapeHtml(t)}" ${state.tagFilter === t ? "selected" : ""}>${escapeHtml(t)}</option>`).join("")}
        </select>

        ${
          viewer.canSubmit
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
        ${
          state.difficulty !== "all" || state.tagFilter !== "all" || state.statusFilter !== "all" || state.search.trim()
            ? `<button class="btn btn--quiet btn--sm" type="button" data-action="reset-filters">重置筛选</button>`
            : ""
        }
      </div>

      <span class="toolbar__meta">${problems.length}</span>
    </div>

    ${
      state.live.problemsLoading && problems.length === 0
        ? `
      <section aria-label="题库加载中" class="skeleton-stack">
        <div class="skeleton-row"></div>
        <div class="skeleton-row"></div>
        <div class="skeleton-row"></div>
      </section>
    `
        : problems.length === 0
        ? renderStatePanel({
            title: state.search || state.difficulty !== "all" || state.tagFilter !== "all" || state.statusFilter !== "all" ? "无匹配题目" : "暂无公开题目",
            description: state.search || state.difficulty !== "all" || state.tagFilter !== "all" || state.statusFilter !== "all"
              ? "请调整关键词或筛选条件。"
              : "服务端尚未发布公开题目。",
            actionsHtml: state.search || state.difficulty !== "all" || state.tagFilter !== "all" || state.statusFilter !== "all"
              ? `<button class="btn" type="button" data-action="reset-filters">清空筛选</button>`
              : "",
          })
        : `
      <div class="table-wrap">
        <table class="data-table">
          <thead>
            <tr>
              <th>题号</th>
              <th>题目名称</th>
              <th>难度</th>
              <th class="hide-sm">标签</th>
              ${viewer.canSubmit ? "<th>状态</th>" : ""}
              <th class="num hide-sm">通过率</th>
              <th class="num">操作</th>
            </tr>
          </thead>
          <tbody>
            ${problems
              .map((p) => {
                const isFav = state.live.favoriteIds.has(p.id);
                return `
              <tr>
                <td class="cell-code">${escapeHtml(p.id)}</td>
                <td>
                  <a class="problem-link" href="${safeHref(`#view=ide&problem=${encodeURIComponent(p.id)}`)}" data-open-problem="${escapeHtml(p.id)}" data-context="public">
                    <span>${escapeHtml(p.title)}</span>
                  </a>
                </td>
                <td>${renderDifficultyBadge(p.difficulty)}</td>
                <td class="hide-sm">
                  <div class="tag-list">
                    ${p.tags.map((t) => `<button class="tag-chip tag-chip--btn" type="button" data-jump-tag="${escapeHtml(t)}" title="按标签 ${escapeHtml(t)} 筛选题库">${escapeHtml(t)}</button>`).join("")}
                  </div>
                </td>
                ${viewer.canSubmit ? `<td>${renderVerdictBadge(p.status)}</td>` : ""}
                <td class="num hide-sm">${formatPassRateCell(p.acceptedCount, p.submissionCount)}</td>
                <td class="num">
                  <span style="display: inline-flex; align-items: center; gap: 4px;">
                    ${
                      viewer.canSubmit
                        ? `<button class="fav-btn" type="button" data-toggle-fav="${escapeHtml(p.id)}" aria-pressed="${isFav}" aria-label="${isFav ? "取消收藏" : "收藏题目"}" title="${isFav ? "取消收藏" : "收藏题目"}">${ICONS.star}</button>`
                        : ""
                    }
                    <button class="btn btn--quiet btn--sm" type="button" data-open-problem="${escapeHtml(p.id)}" data-context="public">进入</button>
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
        state.live.problemsNext
          ? `
        <div class="pager-bar">
          <span class="pager-bar__meta">已加载 ${problems.length} 题</span>
          <button class="btn btn--sm" type="button" data-action="load-more-problems" ${state.live.problemsLoading ? "disabled" : ""}>${state.live.problemsLoading ? "加载中…" : "加载更多"}</button>
        </div>
      `
          : ""
      }
    `
    }
  `;
}

// ─── View 2: Split Problem Solving IDE ───────────────────────────────────
export function renderIdeContextBannerHtml(state, vm) {
  const { activeContest, isAssignment, isContest } = vm;
  let ctxTitle = "公开练习";
  let ctxDesc = "";
  let countdownHtml = "";
  let switcherHtml = "";

  if (isAssignment) {
    ctxTitle = `班级作业 ${state.live.ideAssignmentId || ""}`;
    ctxDesc = state.live.ideClassId ? `班级 ${state.live.ideClassId}` : "";
    const classItems = state.live.assignmentsByClass?.[state.live.ideClassId] || [];
    const parentHw = classItems.find(
      (it) => it.kind === "homework" && (it.questions || []).some((q) => q.assignment_id === state.live.ideAssignmentId)
    );
    if (parentHw && (parentHw.questions || []).length > 1) {
      ctxTitle = parentHw.title;
      switcherHtml = `
        <div class="ide-ctx-pills" role="navigation" aria-label="作业题目切换">
          ${parentHw.questions
            .map((q, idx) => {
              const pid = parentHw.problems?.[idx]?.problem_id || q.assignment_id;
              const isCur = q.assignment_id === state.live.ideAssignmentId;
              return `<button class="ide-ctx-pill ${isCur ? "is-active" : ""}" type="button" data-open-live-assignment="${escapeHtml(q.assignment_id)}" data-live-class="${escapeHtml(state.live.ideClassId)}" data-live-problem="${escapeHtml(pid)}" data-live-homework="1" title="${escapeHtml(pid)}">Q${q.position ?? idx + 1}</button>`;
            })
            .join("")}
        </div>
      `;
    }
  } else if (isContest && activeContest) {
    ctxTitle = `${activeContest.format} ${activeContest.title || activeContest.id}`;
    ctxDesc = activeContest.status === "ended" ? "赛后补题" : activeContest.statusLabel;
    if (activeContest.status === "running" || activeContest.status === "frozen" || activeContest.status === "upcoming") {
      countdownHtml = `<span class="contest-countdown" data-countdown-starts="${activeContest.startsAt || 0}" data-countdown-ends="${activeContest.endsAt || 0}" data-countdown-freeze="${activeContest.freezeAt || 0}">计算中…</span>`;
    }
    const cProbs = state.live.contestProblems || [];
    if (cProbs.length > 0) {
      const solvedSet = new Set(
        (state.live.submissions || [])
          .filter((s) => s.rawContext === "contest" && s.contestId === activeContest.id && s.verdict === "AC")
          .map((s) => s.problemId)
      );
      switcherHtml = `
        <div class="ide-ctx-pills" role="navigation" aria-label="赛题快速切换">
          ${cProbs
            .map((cp) => {
              const isCur = cp.problemId === state.problemId;
              const isAc = solvedSet.has(cp.problemId);
              return `<button class="ide-ctx-pill ${isCur ? "is-active" : ""} ${isAc ? "is-ac" : ""}" type="button" data-open-contest-problem="${escapeHtml(cp.problemId)}" data-contest-letter="${escapeHtml(cp.letter)}" title="${escapeHtml(`${cp.letter}. ${cp.title}`)}">${escapeHtml(cp.letter)}</button>`;
            })
            .join("")}
        </div>
      `;
    }
  } else {
    const list = state.live.problems || [];
    const curIdx = list.findIndex((p) => p.id === state.problemId);
    if (curIdx >= 0 && list.length > 1) {
      const prevProb = curIdx > 0 ? list[curIdx - 1] : null;
      const nextProb = curIdx < list.length - 1 ? list[curIdx + 1] : null;
      switcherHtml = `
        <div class="ide-ctx-pills" role="navigation" aria-label="题库上下题切换">
          <button class="ide-ctx-pill" type="button" data-action="ide-prev-problem" ${prevProb ? `title="上一题：${escapeHtml(prevProb.id)} ${escapeHtml(prevProb.title)} (Alt+[)"` : "disabled"}>← 上一题</button>
          <span class="cell-code page-head__sub">${curIdx + 1}/${list.length}</span>
          <button class="ide-ctx-pill" type="button" data-action="ide-next-problem" ${nextProb ? `title="下一题：${escapeHtml(nextProb.id)} ${escapeHtml(nextProb.title)} (Alt+])"` : "disabled"}>下一题 →</button>
        </div>
      `;
    }
  }

  return `
    <div class="context-banner ${isAssignment || isContest ? "context-banner--assignment" : ""}">
      <div class="context-banner__meta">
        <span class="context-banner__strong">${escapeHtml(ctxTitle)}</span>
        ${ctxDesc ? `<span>${escapeHtml(ctxDesc)}</span>` : ""}
        ${countdownHtml}
        ${switcherHtml}
      </div>
      <div class="context-banner__meta">
        <button class="btn btn--quiet btn--sm" type="button" data-action="toggle-ide-focus" aria-pressed="${Boolean(state.ideFocusMode)}" title="${state.ideFocusMode ? "退出专注模式 (Esc)" : "隐藏侧栏与顶栏专注编码"}">${state.ideFocusMode ? "退出专注" : "专注模式"}</button>
        ${
          isContest && activeContest
            ? `<button class="btn btn--quiet btn--sm" type="button" data-open-contest="${escapeHtml(activeContest.id)}">返回赛场</button>`
            : isAssignment
            ? `<button class="btn btn--quiet btn--sm" type="button" data-nav="classroom">返回作业</button>`
            : ""
        }
        <button class="btn btn--quiet btn--sm" type="button" data-nav="problems">题库列表</button>
      </div>
    </div>
  `;
}

export function renderIdeLeftPaneInner(state, vm) {
  const { viewer, problem, problemSubs, activeJudge, isContest } = vm;
  if (!problem) {
    return `
      <div class="ide-left__body">
        ${renderApiBanner(state.live.problemError)}
        ${renderStatePanel({
          title: "请选择题目",
          description: "从公开题库、班级作业或竞赛中打开任意题目即可开始编码。",
          actionsHtml: `<button class="btn btn--primary" type="button" data-nav="problems">浏览题库</button>`,
        })}
      </div>
    `;
  }

  const isFav = state.live.favoriteIds.has(problem.id);
  const samples = Array.isArray(problem.samples) ? problem.samples : [];
  const aiStatus = state.live.aiStatus;
  const aiReady = Boolean(aiStatus?.configured);
  const allowAiHint = viewer.canSubmit && !isContest && aiReady;
  const allowDiscussions = !isContest;
  let activeTab = state.ideLeftTab;
  if (!allowAiHint && activeTab === "ai-hint") activeTab = "statement";
  if (!allowDiscussions && activeTab === "discussions") activeTab = "statement";
  const aiHint = state.aiHint;
  const latestDiag = activeJudge?.diagnostic?.text || state.live.sampleRunResult?.diagnostic?.text || "";
  const discList = state.live.discussionsByProblem?.[problem.id] || [];
  const discForm = state.discussionForm || { kind: "discussion", title: "", body: "", busy: false, error: null, open: false };

  return `
    <div class="ide-left__tabs">
      <div class="tablist" role="tablist" aria-label="题面与提交切换">
        <button class="tab" type="button" role="tab" aria-selected="${activeTab === "statement"}" data-ide-tab="statement">题面</button>
        <button class="tab" type="button" role="tab" aria-selected="${activeTab === "submissions"}" data-ide-tab="submissions">提交 <span class="tab__count">${problemSubs.length}</span></button>
        ${
          allowDiscussions
            ? `<button class="tab" type="button" role="tab" aria-selected="${activeTab === "discussions"}" data-ide-tab="discussions">讨论${discList.length > 0 ? ` <span class="tab__count">${discList.length}</span>` : ""}</button>`
            : ""
        }
        ${
          allowAiHint
            ? `<button class="tab" type="button" role="tab" aria-selected="${activeTab === "ai-hint"}" data-ide-tab="ai-hint">思路提示</button>`
            : ""
        }
      </div>
      <span class="cell-code">${escapeHtml(problem.version)}</span>
    </div>

    <div class="ide-left__body">
      ${renderApiBanner(state.live.problemError)}
      ${
        state.live.problemLoading && !state.live.problemDetails[vm.detailKey]
          ? `<div class="skeleton-stack"><div class="skeleton-row"></div><div class="skeleton-row"></div><div class="skeleton-row"></div></div>`
          : activeTab === "statement"
          ? `
        <div class="statement-head">
          <h1>${isContest ? `${escapeHtml(state.ideContestLetter)}. ` : `${escapeHtml(problem.id)} `}${escapeHtml(problem.title)}</h1>
          <div class="statement-meta">
            ${renderDifficultyBadge(problem.difficulty)}
            ${viewer.canSubmit ? renderVerdictBadge(problem.status) : ""}
            <span>时限 <span class="cell-code">${problem.timeLimitMs}&nbsp;ms</span></span>
            <span>内存 <span class="cell-code">${problem.memoryLimitMb}&nbsp;MB</span></span>
            ${
              problem.ioMode === "file" && problem.ioFilename
                ? `<span class="rule-badge verdict--partial" title="NOI/CSP 文件输入输出">文件 I/O: ${escapeHtml(problem.ioFilename)}.in / ${escapeHtml(problem.ioFilename)}.out</span>`
                : ""
            }
            ${
              problem.answerOnly
                ? `<span class="rule-badge verdict--upsolve" title="无需编译执行，直接提交答案文本或 === CASE 1 === 多点答案">提交答案题</span>`
                : ""
            }
            ${
              problem.submissionCount > 0
                ? `<span>通过率 ${formatPassRateCell(problem.acceptedCount, problem.submissionCount)}</span>`
                : ""
            }
            ${
              viewer.canSubmit && state.ideContext === "public"
                ? `<button class="fav-btn" type="button" data-toggle-fav="${escapeHtml(problem.id)}" aria-pressed="${isFav}" aria-label="${isFav ? "取消收藏" : "收藏题目"}">${ICONS.star}<span>${isFav ? "已收藏" : "收藏"}</span></button>`
                : ""
            }
            <button class="fav-btn" type="button" data-action="print-statement" title="打印题面"><span>打印题面</span></button>
          </div>
        </div>

        ${
          problem.tags.length > 0
            ? `<div class="tag-list">${problem.tags
                .map((t) =>
                  state.ideContext === "public"
                    ? `<button class="tag-chip tag-chip--link" type="button" data-jump-tag="${escapeHtml(t)}" title="按标签 ${escapeHtml(t)} 筛选题库">${escapeHtml(t)}</button>`
                    : `<span class="tag-chip">${escapeHtml(t)}</span>`
                )
                .join("")}</div>`
            : ""
        }

        <div class="statement-section">
          ${/^\s*#{1,4}\s+/.test(String(problem.rawStatement || "")) ? "" : "<h2>题目描述</h2>"}
          <div class="statement-body">
            ${renderMarkdownCached(problem.rawStatement || problem.statement)}
          </div>
        </div>

        <div class="statement-section">
          <h2>公开样例</h2>
          ${
            samples.length === 0
              ? `<p class="page-head__sub">暂无公开样例。</p>`
              : samples
                  .map(
                    (s, idx) => `
              <div class="sample-grid" ${idx > 0 ? 'style="margin-top: var(--space-sm);"' : ""}>
                <div class="sample-box">
                  <div class="sample-box__head">
                    <span>标准输入${samples.length > 1 ? ` #${idx + 1}` : ""}</span>
                    <div class="sample-box__actions">
                      ${viewer.canSubmit ? `<button class="sample-copy-btn" type="button" data-load-sample-custom="${idx}" title="载入到自定义自测区">载入自测</button>` : ""}
                      <button class="sample-copy-btn" type="button" data-copy-sample="in:${idx}">复制</button>
                    </div>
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
                  .join("")
          }
        </div>

        ${
          state.ideContext === "public" && viewer.canSubmit && problem
            ? (() => {
                const pv = state.live.problemVariants && state.live.problemVariants.source_problem_id === problem.id
                  ? state.live.problemVariants
                  : null;
                return `
              <div class="statement-section" aria-label="举一反三 · 同知识点变式训练">
                <div style="display: flex; align-items: center; justify-content: space-between; gap: 8px; margin-bottom: var(--space-xs);">
                  <h2 style="margin: 0;">举一反三 · 同知识点变式训练</h2>
                  <button class="btn btn--quiet btn--sm" type="button" data-action="load-problem-variants" data-problem-id="${escapeHtml(problem.id)}" ${state.live.problemVariantsBusy ? "disabled" : ""}>${state.live.problemVariantsBusy ? "加载中…" : "查看同知识点变式"}</button>
                </div>
                ${state.live.problemVariantsError ? renderApiBanner(state.live.problemVariantsError, "error") : ""}
                ${
                  pv
                    ? (pv.variants || []).length === 0
                      ? `<p class="page-head__sub">暂无同知识点变式题。</p>`
                      : `
                    <div class="rec-grid">
                      ${pv.variants
                        .map(
                          (v) => `
                        <article class="rec-card">
                          <div class="rec-card__head">
                            <button class="problem-link" type="button" data-open-problem="${escapeHtml(v.problem_id)}" data-context="public">
                              <span class="cell-code">${escapeHtml(v.problem_id)}</span>
                            </button>
                            ${renderDifficultyBadge(v.difficulty)}
                          </div>
                          <strong style="font-size: var(--text-sm);">${escapeHtml(v.title)}${v.solved ? " ✓" : ""}</strong>
                          <div class="rec-card__reason">${escapeHtml(v.reason)}</div>
                        </article>
                      `
                        )
                        .join("")}
                    </div>
                  `
                    : `<p class="page-head__sub">点击「查看同知识点变式」获取同专题与邻近难度的强化练习题。</p>`
                }
              </div>
            `;
              })()
            : ""
        }
      `
          : activeTab === "discussions" && allowDiscussions
          ? `
        <div class="disc-stack" aria-label="题目讨论与题解">
          <div style="display: flex; align-items: center; justify-content: space-between; gap: 8px;">
            <span class="page-head__sub">支持 Markdown 代码块与行内/块级 LaTeX 数学公式。</span>
            ${
              viewer.canSubmit
                ? `<button class="btn btn--sm" type="button" data-action="toggle-disc-form">${discForm.open ? "收起发帖" : "发布讨论 / 题解"}</button>`
                : ""
            }
          </div>
          ${renderApiBanner(state.live.discussionsError)}
          ${state.live.problemNotice ? renderApiBanner(state.live.problemNotice, "ok") : ""}
          ${state.live.reportDiscError ? renderApiBanner(state.live.reportDiscError, "error") : ""}
          ${
            discForm.open && viewer.canSubmit
              ? `
            <form id="form-problem-discussion" class="ai-assist-card" novalidate>
              <div class="form-grid">
                <div class="form-field">
                  <label for="disc-kind">类型</label>
                  <select id="disc-kind" class="field-select">
                    <option value="discussion" ${discForm.kind === "discussion" ? "selected" : ""}>讨论交流</option>
                    <option value="editorial" ${discForm.kind === "editorial" ? "selected" : ""}>题解分享（需先通过本题或教师）</option>
                  </select>
                </div>
                <div class="form-field">
                  <label for="disc-title">标题</label>
                  <input id="disc-title" class="field-input" type="text" value="${escapeHtml(discForm.title)}" placeholder="简明概括思路或疑问">
                </div>
                <div class="form-field form-field--full">
                  <label for="disc-body">正文（支持 Markdown 与公式）</label>
                  <textarea id="disc-body" class="field-textarea" rows="4" placeholder="分享解题思路、复杂度分析或边界讨论…">${escapeHtml(discForm.body)}</textarea>
                </div>
              </div>
              ${discForm.error ? renderApiBanner(discForm.error, "error") : ""}
              <div class="form-actions" style="margin-top: 0;">
                <button class="btn btn--primary btn--sm" type="submit" ${discForm.busy ? "disabled" : ""}>${discForm.busy ? "发布中…" : "发布"}</button>
              </div>
            </form>
          `
              : ""
          }
          ${
            state.live.discussionsLoading && discList.length === 0
              ? `<div class="skeleton-stack"><div class="skeleton-row"></div></div>`
              : discList.length === 0
              ? `<p class="page-head__sub">暂无讨论或题解，欢迎分享你的解题思路。</p>`
              : discList
                  .map((post) => {
                    const canDelete = viewer.isTeacher || post.author_id === viewer.handle;
                    return `
                  <article class="disc-card ${post.kind === "editorial" ? "disc-card--editorial" : ""}">
                    <div class="disc-card__head">
                      <div style="display: inline-flex; flex-wrap: wrap; align-items: center; gap: 6px;">
                        <span class="rule-badge ${post.kind === "editorial" ? "verdict--ac" : "verdict--none"}">${post.kind === "editorial" ? "题解" : "讨论"}</span>
                        <strong style="color: var(--color-ink); font-size: var(--text-sm);">${escapeHtml(post.title)}</strong>
                      </div>
                      <div style="display: inline-flex; align-items: center; gap: 8px;">
                        <button class="user-link" type="button" data-open-user="${escapeHtml(post.author_id)}">${escapeHtml(post.author_name || post.author_id)}</button>${post.author_role === "teacher" ? "<span> · 教师</span>" : ""}
                        <span class="cell-code">${escapeHtml(API.formatUnixTime(post.created_at, { includeYear: false }))}</span>
                        ${
                          viewer.canSubmit && post.author_id !== viewer.handle
                            ? `<button class="btn btn--quiet btn--sm" type="button" data-open-report-disc="${post.id}">举报</button>`
                            : ""
                        }
                        ${
                          canDelete
                            ? `<button class="btn btn--quiet btn--sm" type="button" data-delete-disc="${post.id}" data-disc-pid="${escapeHtml(problem.id)}">删除</button>`
                            : ""
                        }
                      </div>
                    </div>
                    <div class="statement-body">${renderMarkdownCached(post.body)}</div>
                    ${
                      state.reportDiscId === post.id
                        ? `
                      <form class="report-inline-form" data-submit-report-form="${post.id}" novalidate>
                        <input class="field-input" type="text" name="reason" placeholder="填写举报理由（如剧透答案、广告或不友善言论）…" required>
                        <div class="wf-inline-row" style="justify-content: flex-end;">
                          <button class="btn btn--quiet btn--sm" type="button" data-open-report-disc="0">取消</button>
                          <button class="btn btn--primary btn--sm" type="submit">提交举报</button>
                        </div>
                      </form>
                    `
                        : ""
                    }
                  </article>
                `;
                  })
                  .join("")
          }
        </div>
      `
          : activeTab === "ai-hint" && allowAiHint
          ? `
        <div class="ai-hint-panel" aria-label="分步思路提示">
          <div class="ai-assist-card">
            <div class="seg-control" role="group" aria-label="提示层级">
              <button class="seg-control__btn" type="button" data-ai-hint-level="1" aria-pressed="${aiHint.level === 1}">L1 思路方向</button>
              <button class="seg-control__btn" type="button" data-ai-hint-level="2" aria-pressed="${aiHint.level === 2}">L2 复杂度与结构</button>
              <button class="seg-control__btn" type="button" data-ai-hint-level="3" aria-pressed="${aiHint.level === 3}">L3 边界与排查</button>
            </div>
            <div class="form-field">
              <label for="ai-hint-question">当前疑问（可选）</label>
              <input id="ai-hint-question" class="field-input" type="text" value="${escapeHtml(aiHint.question)}" placeholder="例如：边界条件怎么处理？为什么复杂度偏高？">
            </div>
            <label style="display: inline-flex; align-items: center; gap: 6px; font-size: var(--text-xs); color: var(--color-ink-2); cursor: pointer;">
              <input id="ai-hint-attach-code" type="checkbox" ${aiHint.attachCode ? "checked" : ""}>
              <span>结合当前代码片段${latestDiag ? "与最新诊断" : ""}分析（不提供完整答案代码）</span>
            </label>
            ${aiHint.error ? renderApiBanner(aiHint.error, "error") : ""}
            <div class="form-actions" style="margin-top: 0;">
              <button class="btn" type="button" id="btn-request-ai-hint" data-action="request-ai-hint" ${aiHint.busy ? 'aria-busy="true" disabled' : ""}>
                ${aiHint.busy ? "整理提示中…" : "查看本级提示"}
              </button>
            </div>
          </div>

          ${
            aiHint.result
              ? `
            <div class="ai-hint-result" role="status" aria-live="polite">
              <p class="ai-hint-result__summary">L${aiHint.result.level} 要点：${escapeHtml(aiHint.result.summary)}</p>
              <div>
                <div class="stat-cell__label" style="margin-bottom: 4px;">分步参考</div>
                <ol class="ai-hint-list">
                  ${(aiHint.result.hints || []).map((item) => `<li>${escapeHtml(item)}</li>`).join("")}
                </ol>
              </div>
              ${
                (aiHint.result.pitfalls || []).length > 0
                  ? `
                <div>
                  <div class="stat-cell__label" style="margin-bottom: 4px;">常见易错点</div>
                  <ul class="ai-hint-list">
                    ${aiHint.result.pitfalls.map((item) => `<li>${escapeHtml(item)}</li>`).join("")}
                  </ul>
                </div>
              `
                  : ""
              }
              <div class="ai-hint-next"><strong>下一步建议：</strong>${escapeHtml(aiHint.result.next_step || "")}</div>
              <p class="ai-hint-disclaimer">仅提供解题方向与排查要点，正式比赛中自动关闭。</p>
            </div>
          `
              : `<p class="page-head__sub">卡壳时可按需选择 L1–L3 层级获取渐进式提示。</p>`
          }
        </div>
      `
          : `
        ${renderSubmissionDiffSectionHtml(state, problemSubs, "ide")}
        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr>
                <th>提交编号</th>
                <th>判定</th>
                <th class="num">得分</th>
                <th class="num">时间</th>
              </tr>
            </thead>
            <tbody>
              ${
                problemSubs.length === 0
                  ? `<tr><td colspan="4">暂无提交记录。</td></tr>`
                  : problemSubs
                      .map(
                        (s) => `
                  <tr class="row-clickable ${s.id === activeJudge?.id ? "is-highlighted" : ""}" data-select-judge="${escapeHtml(s.id)}">
                    <td class="cell-code">
                      <button class="score-btn" type="button" data-select-judge="${escapeHtml(s.id)}" title="${escapeHtml(`${s.id} · ${s.context}`)}">${escapeHtml(shortId(s.id, 10, 5))}</button>
                    </td>
                    <td>${renderVerdictBadge(s.verdict)}</td>
                    <td class="num cell-code">${s.score !== null && s.score !== undefined ? `${s.score}` : "—"}</td>
                    <td class="num cell-code">${escapeHtml(String(s.receivedAt).slice(5, 16))}</td>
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

export function renderIdeEditorBarInner(state, vm, ctx) {
  const { viewer, problem } = vm;
  const apiLang = ctx.toApiLang(state.language);
  const liveLangs = state.live.languages.length ? state.live.languages : ["python3", "cpp"];
  const samples = Array.isArray(problem?.samples) ? problem.samples : [];
  const activeSampleId = state.live.selectedSampleId || samples[0]?.id || "";
  const langTemplates = (state.live.codeTemplates || []).filter((t) => t.language === apiLang);
  const syncStatus = state.live.draftSyncStatus || "idle";
  const conflict = state.live.cloudDraftConflict;

  return `
    <div class="editor-bar__left">
      <label class="visually-hidden" for="ide-lang">选择编程语言</label>
      <select id="ide-lang" class="editor-select">
        ${liveLangs
          .map(
            (lang) =>
              `<option value="${escapeHtml(lang)}" ${apiLang === lang ? "selected" : ""}>${escapeHtml(formatLangLabel(lang))}</option>`
          )
          .join("")}
      </select>

      ${
        viewer.canSubmit && problem
          ? `
        <label class="visually-hidden" for="ide-sample-select">选择试跑样例或自定义输入</label>
        <select id="ide-sample-select" class="editor-select">
          ${samples
            .map((s, idx) => `<option value="${escapeHtml(s.id)}" ${activeSampleId === s.id ? "selected" : ""}>样例 ${idx + 1}</option>`)
            .join("")}
          <option value="__custom__" ${activeSampleId === "__custom__" ? "selected" : ""}>自定义输入</option>
        </select>
      `
          : ""
      }

      ${
        viewer.canSubmit && problem
          ? `
        ${state.live.templateLoadFailed ? '<button class="btn btn--quiet btn--sm" type="button" data-action="retry-templates">模板加载失败，点击重试</button>' : ""}
        <select id="ide-template-select" class="editor-select" aria-label="代码模板">
          <option value="">插入模板…</option>
          ${langTemplates
            .map((t) => `<option value="${t.id}">${escapeHtml(t.name)}${t.is_default ? " ★" : ""}</option>`)
            .join("")}
        </select>
        <button class="btn btn--quiet btn--sm" type="button" data-action="toggle-ide-template-save">存为模板</button>
      `
          : ""
      }

      ${
        problem
          ? `
        <div class="ide-font-stepper" role="group" aria-label="编辑器字号">
          <button class="btn btn--quiet btn--sm" type="button" data-action="ide-font-dec" title="减小代码字号" ${Number(state.ideFontSize || 13.5) <= 12 ? "disabled" : ""}>A-</button>
          <span class="cell-code ide-font-stepper__val">${Math.round(Number(state.ideFontSize || 13.5))}px</span>
          <button class="btn btn--quiet btn--sm" type="button" data-action="ide-font-inc" title="增大代码字号" ${Number(state.ideFontSize || 13.5) >= 20 ? "disabled" : ""}>A+</button>
        </div>
        <input id="ide-code-file" type="file" accept=".py,.cpp,.cc,.cxx,.c,.java,.rs,.go,.js,.mjs,.txt" hidden>
        <button class="btn btn--quiet btn--sm" type="button" data-action="upload-ide-code" title="导入本地代码文件">导入代码</button>
        <button class="btn btn--quiet btn--sm" type="button" data-action="download-ide-code" title="下载当前代码文件">下载代码</button>
      `
          : ""
      }
    </div>

    <div class="editor-bar__right">
      ${
        viewer.canSubmit && problem
          ? conflict
            ? `<button class="draft-sync-pill draft-sync-pill--conflict" type="button" data-action="restore-cloud-draft">恢复云端草稿</button>
               <button class="draft-sync-pill" type="button" data-action="retry-save-draft">保留本地并上传</button>`
            : syncStatus === "save-error"
            ? `<button class="draft-sync-pill draft-sync-pill--error" type="button" data-action="retry-save-draft">云端保存失败，点击重试</button>`
            : syncStatus === "load-error"
            ? `<button class="draft-sync-pill draft-sync-pill--error" type="button" data-action="retry-load-draft">草稿加载失败，点击重试</button>`
            : syncStatus === "unsynced"
            ? `<button class="draft-sync-pill" type="button" data-action="retry-save-draft">上传本地草稿</button>`
            : syncStatus === "synced"
            ? `<span class="draft-sync-pill draft-sync-pill--synced" title="云端已同步">云端已同步</span>`
            : syncStatus === "syncing"
            ? `<span class="draft-sync-pill">同步中…</span>`
            : syncStatus === "dirty"
            ? `<span class="draft-sync-pill">本地草稿</span>`
            : ""
          : ""
      }
      ${
        !viewer.canSubmit
          ? `<button class="btn btn--primary" type="button" data-nav="auth">登录</button>`
          : !problem
          ? ""
          : `
        ${
          samples.length > 1
            ? `<button class="btn btn--quiet btn--sm" type="button" data-action="run-all-samples" title="依次运行全部 ${samples.length} 组公开样例" ${state.live.sampleRunBusy || state.live.sampleBatchBusy ? 'aria-busy="true" disabled' : ""}>${state.live.sampleBatchBusy ? "连跑中…" : `全跑样例 (${samples.length})`}</button>`
            : ""
        }
        <button
          class="btn"
          type="button"
          id="btn-run-sample"
          data-action="run-sample"
          title="运行样例或自定义自测 (⌘')"
          ${state.live.sampleRunBusy || state.live.sampleBatchBusy ? 'aria-busy="true" disabled' : ""}
        >${state.live.sampleRunBusy ? "试跑中…" : activeSampleId === "__custom__" ? "运行自测" : "运行样例"}${!state.live.sampleRunBusy ? `<kbd class="btn__kbd" aria-hidden="true">⌘'</kbd>` : ""}</button>
        <button
          class="btn btn--primary"
          type="button"
          id="btn-submit-code"
          title="提交代码评测 (⌘↵)"
          ${state.isJudging ? 'aria-busy="true" disabled' : ""}
        >${state.isJudging ? "判题中…" : "提交"}${!state.isJudging ? `<kbd class="btn__kbd" aria-hidden="true">⌘↵</kbd>` : ""}</button>
      `
      }
    </div>
  `;
}

function renderLiveSampleRunHtml(state, problem) {
  const isCustomMode = state.live.selectedSampleId === "__custom__";
  const customBox = isCustomMode && state.live.viewer
    ? `
      <div class="custom-io-box" aria-label="自定义输入自测">
        <div class="custom-io-grid">
          <div class="form-field">
            <label for="ide-custom-input">自定义标准输入 (stdin)</label>
            <textarea id="ide-custom-input" placeholder="在此输入测试数据…">${escapeHtml(state.live.customSampleInput || "")}</textarea>
          </div>
          <div class="form-field">
            <label for="ide-custom-expected">期望输出（可选，留空仅查看实际输出）</label>
            <textarea id="ide-custom-expected" placeholder="选填，填写后自动逐行比对">${escapeHtml(state.live.customSampleExpected || "")}</textarea>
          </div>
        </div>
      </div>
    `
    : "";

  if (state.live.sampleRunBusy || state.live.sampleBatchBusy) {
    return `${customBox}
      <div class="sample-run-box" role="status" aria-live="polite">
        <div class="sample-run-box__head">
          <span class="sample-run-box__meta">${state.live.sampleBatchBusy ? "正在依次运行全部公开样例…" : isCustomMode ? "正在运行自定义自测…" : "正在运行公开样例…"}</span>
        </div>
        <div class="skeleton-row"></div>
      </div>
    `;
  }
  if (state.live.sampleRunError && (!state.live.sampleRunError._problemId || state.live.sampleRunError._problemId === problem?.id)) {
    return `${customBox}${renderApiBanner(state.live.sampleRunError)}`;
  }

  const batch = state.live.sampleBatchResults;
  if (
    state.live.drawerMode === "sample" &&
    !isCustomMode &&
    batch &&
    batch.problemId === problem?.id &&
    Array.isArray(batch.items) &&
    batch.items.length > 0
  ) {
    const passedCount = batch.items.filter((x) => x.vCode === "AC").length;
    const activeIdx = Math.min(batch.activeIdx || 0, batch.items.length - 1);
    const activeItem = batch.items[activeIdx];
    const run = activeItem?.res;
    const msText = formatJudgeTime(run, "");
    const kbText = run?.peak_memory_bytes != null ? `${Math.round(run.peak_memory_bytes / 1024)} KiB` : "";
    const metricsStr = [msText, kbText].filter(Boolean).join(" · ");
    return `${customBox}
      <div class="sample-run-box" aria-label="全部样例连跑结果">
        <div class="sample-batch-bar">
          <span class="rule-badge ${passedCount === batch.items.length ? "verdict--ac" : "verdict--wa"}">${passedCount}/${batch.items.length} 通过</span>
          <div class="home-seg-pills" role="tablist" aria-label="切换样例结果">
            ${batch.items
              .map(
                (it, idx) =>
                  `<button class="home-seg-pill" type="button" role="tab" aria-selected="${idx === activeIdx}" aria-pressed="${idx === activeIdx}" data-select-batch-sample="${idx}">样例 ${idx + 1} · ${escapeHtml(it.vCode)}</button>`
              )
              .join("")}
          </div>
          ${metricsStr ? `<span class="cell-code page-head__sub" style="margin-left: auto;">${escapeHtml(metricsStr)}</span>` : ""}
        </div>
        ${
          activeItem?.error
            ? renderApiBanner(activeItem.error)
            : run
            ? `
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
        `
            : ""
        }
      </div>
    `;
  }

  const run = state.live.sampleRunResult;
  if (!run || (run._problemId && problem && run._problemId !== problem.id)) {
    return customBox;
  }
  if (state.live.drawerMode === "submission" && !isCustomMode) {
    return customBox;
  }

  const vCode = API.mapBackendVerdict(run.result);
  const vLabel = run.judge_mode === "custom" && vCode === "AC" ? "运行完成" : API.formatBackendVerdictLabel(run.result);
  const msText = formatJudgeTime(run, "");
  const kbText = run.peak_memory_bytes != null ? `${Math.round(run.peak_memory_bytes / 1024)} KiB` : "";
  const metricsStr = [msText, kbText].filter(Boolean).join(" · ");
  const isCustomRun = run.sample_id === "__custom__" || run.judge_mode === "custom";
  return `${customBox}
    <div class="sample-run-box" aria-label="${isCustomRun ? "自定义自测结果" : "公开样例试跑结果"}">
      <div class="sample-run-box__head">
        <div class="sample-run-box__meta">
          <span>${isCustomRun ? "自定义自测" : `样例 <span class="cell-code">${escapeHtml(run.sample_id || "")}</span>`}</span>
          <span class="rule-badge ${(VERDICTS[vCode] || VERDICTS.NONE).cls}">${escapeHtml(vLabel)}</span>
          ${metricsStr ? `<span class="cell-code">${escapeHtml(metricsStr)}</span>` : ""}
          ${run.first_different_line ? `<span class="sample-run-box__diff-note">差异行 ${run.first_different_line}</span>` : ""}
        </div>
        ${
          run.job_id
            ? `<div style="display: inline-flex; align-items: center; gap: 6px;">
                <code class="inline-code-pill">${escapeHtml(shortId(run.job_id, 10, 4))}</code>
                <button class="btn btn--quiet btn--sm" type="button" data-action="refresh-sample-run" data-job-id="${escapeHtml(run.job_id)}">刷新</button>
              </div>`
            : ""
        }
      </div>
      <div class="sample-diff-grid">
        <div class="sample-diff-col">
          <div class="sample-diff-col__head">输入</div>
          <pre>${escapeHtml(run.input?.text ?? "")}</pre>
        </div>
        ${
          run.judge_mode === "custom"
            ? ""
            : `
        <div class="sample-diff-col">
          <div class="sample-diff-col__head">期望输出</div>
          <pre>${escapeHtml(run.expected?.text ?? "")}</pre>
        </div>
        `
        }
        <div class="sample-diff-col">
          <div class="sample-diff-col__head">实际输出</div>
          <pre>${escapeHtml(run.actual?.text ?? "—")}</pre>
        </div>
      </div>
      ${run.diagnostic?.text ? `<pre class="diag-block">${escapeHtml(run.diagnostic.text)}</pre>` : ""}
    </div>
  `;
}

export function renderIdeJudgeDrawerInner(state, vm) {
  const { activeJudge, problem, viewer, isContest, activeContest } = vm;
  const showingSample = state.live.drawerMode === "sample" && !state.isJudging;
  const sampleHtml = renderLiveSampleRunHtml(state, problem);
  const showFormal = !showingSample && (state.isJudging || Boolean(activeJudge));
  const liveCases = showFormal ? (activeJudge?.details?.cases || []) : [];
  const liveGroups = showFormal ? (activeJudge?.details?.groups || []) : [];
  const diagText = showFormal ? (activeJudge?.diagnostic?.text || null) : null;
  const hideContestDetails = Boolean(
    (isContest || activeJudge?.rawContext === "contest") &&
    !activeJudge?.details &&
    (!activeContest || activeContest.status !== "ended" || !activeContest.unfrozen)
  );

  return `
    <div class="judge-drawer__bar">
      <div class="judge-drawer__title">
        <div class="home-seg-pills judge-mode-tabs" role="tablist" aria-label="切换评测结果与样例自测">
          <button class="home-seg-pill" type="button" role="tab" aria-selected="${!showingSample}" aria-pressed="${!showingSample}" data-ide-drawer-mode="submission">评测结果</button>
          <button class="home-seg-pill" type="button" role="tab" aria-selected="${showingSample}" aria-pressed="${showingSample}" data-ide-drawer-mode="sample">样例 / 自测</button>
        </div>
        ${showFormal && activeJudge?.id ? `<button class="copy-id-btn" type="button" data-copy-text="${escapeHtml(activeJudge.id)}" title="点击复制完整编号：${escapeHtml(activeJudge.id)}">${escapeHtml(shortId(activeJudge.id))}</button>` : ""}
        ${showFormal && activeJudge?.verdict && activeJudge.verdict !== "NONE" ? renderVerdictBadge(activeJudge.verdict) : ""}
        ${showFormal && activeJudge?.score !== null && activeJudge?.score !== undefined ? `<span class="cell-code">${activeJudge.score} / 100</span>` : ""}
      </div>
      <div style="display: inline-flex; align-items: center; gap: 4px;">
        ${
          showFormal && activeJudge?.source
            ? `<button class="btn btn--quiet btn--sm" type="button" data-action="load-sub-source">载入编辑器</button>`
            : ""
        }
        <button class="btn btn--quiet btn--sm" type="button" data-action="toggle-drawer" aria-expanded="${!state.drawerCollapsed}">
          ${ICONS.chevron}
          <span>${state.drawerCollapsed ? "展开" : "收起"}</span>
        </button>
      </div>
    </div>

    <div class="judge-drawer__body">
      ${sampleHtml}
      ${showFormal && activeJudge?.error ? renderApiBanner(activeJudge.error) : ""}
      ${
        !viewer.canSubmit
          ? `<p class="page-head__sub">请先登录账号，再运行样例、自定义自测或提交评测。</p>`
          : state.isJudging
          ? `
        <div role="status" aria-live="polite">
          <p class="page-head__sub">${escapeHtml(activeJudge?.note || "评测运行中…")}</p>
          ${
            activeJudge?.id
              ? `
            <dl class="kv-list" style="margin-top: var(--space-sm);">
              <div><dt>题目版本</dt><dd class="cell-code">${escapeHtml(activeJudge.version || "v1")}</dd></div>
              <div><dt>语言 / 来源</dt><dd>${escapeHtml(activeJudge.language || "—")} · ${escapeHtml(activeJudge.context || "公开练习")}</dd></div>
              <div><dt>接收时间</dt><dd class="cell-code">${escapeHtml(activeJudge.receivedAt || "—")}</dd></div>
              <div><dt>当前状态</dt><dd>${renderVerdictBadge(activeJudge.verdict || "QUEUED")}</dd></div>
            </dl>
          `
              : ""
          }
        </div>
      `
          : showFormal && activeJudge && !activeJudge.error
          ? `
        ${
          activeJudge.verdict === "SYS"
            ? `
          <div class="sys-alert" role="status">
            <div class="sys-alert__head">系统异常</div>
            <div>${escapeHtml(activeJudge.note)}</div>
          </div>
        `
            : `<p class="page-head__sub">${escapeHtml(activeJudge.note)}</p>`
        }
        <dl class="kv-list" style="margin-top: var(--space-sm);">
          <div><dt>题目版本</dt><dd class="cell-code">${escapeHtml(activeJudge.version || "v1")}</dd></div>
          <div><dt>语言 / 来源</dt><dd>${escapeHtml(activeJudge.language || "—")} · ${escapeHtml(activeJudge.context || "公开练习")}</dd></div>
          <div><dt>接收时间</dt><dd class="cell-code">${escapeHtml(activeJudge.receivedAt || "—")}</dd></div>
          <div><dt>得分</dt><dd class="cell-code">${
            activeJudge.scoreBasisPoints !== null && activeJudge.scoreBasisPoints !== undefined
              ? `${activeJudge.score} (${activeJudge.scoreBasisPoints} bp)`
              : "—"
          }</dd></div>
        </dl>
        ${diagText ? `<pre class="diag-block">${escapeHtml(diagText)}</pre>` : ""}
        ${
          liveGroups.length > 1
            ? `<div class="subtask-stack">${liveGroups
                .map((grp, gi) => {
                  const gIdx = grp.group_index ?? gi;
                  const gCases = liveCases.filter((tc) => (tc.group_index ?? gi) === gIdx);
                  const earned = API.formatBasisPoints(grp.earned_basis_points) ?? 0;
                  const possible = API.formatBasisPoints(grp.possible_basis_points) ?? 0;
                  const grpBadge = grp.passed || (possible > 0 && earned >= possible)
                    ? "AC"
                    : earned > 0
                    ? "PARTIAL"
                    : "WA";
                  return `
                    <div class="subtask-group">
                      <div class="subtask-group__head">
                        <span>Subtask #${gi + 1}</span>
                        <span style="display: inline-flex; align-items: center; gap: 8px;">
                          ${renderVerdictBadge(grpBadge)}
                          <span class="cell-code">${earned} / ${possible}</span>
                        </span>
                      </div>
                      <div class="testcase-grid" style="margin-top: 0;">
                        ${gCases
                          .map((tc, idx) => {
                            const vc = tc.state === "skipped" ? "SKIPPED" : API.mapBackendVerdict(tc.verdict || tc.status);
                            const ms = formatJudgeTime(tc);
                            const rawMem = tc.peak_memory_bytes ?? tc.memory_bytes;
                            const kb = rawMem != null ? Math.round(rawMem / 1024) : null;
                            return `
                              <div class="tc-cell">
                                <div class="tc-cell__top">
                                  <span class="cell-code">#${(tc.case_index ?? idx) + 1}</span>
                                  ${renderVerdictBadge(vc)}
                                </div>
                                <span class="tc-cell__metrics">${ms}${kb != null ? ` · ${kb}&nbsp;KiB` : ""}</span>
                              </div>
                            `;
                          })
                          .join("")}
                      </div>
                    </div>
                  `;
                })
                .join("")}</div>`
            : liveCases.length > 0
            ? `
          <div class="testcase-grid">
            ${liveCases
              .map((tc, idx) => {
                const vc = tc.state === "skipped" ? "SKIPPED" : API.mapBackendVerdict(tc.verdict || tc.status);
                const ms = formatJudgeTime(tc);
                const rawMem = tc.peak_memory_bytes ?? tc.memory_bytes;
                const kb = rawMem != null ? Math.round(rawMem / 1024) : null;
                return `
                  <div class="tc-cell">
                    <div class="tc-cell__top">
                      <span class="cell-code">#${(tc.case_index ?? idx) + 1}</span>
                      ${renderVerdictBadge(vc)}
                    </div>
                    <span class="tc-cell__metrics">${ms}${kb != null ? ` · ${kb}&nbsp;KiB` : ""}</span>
                  </div>
                `;
              })
              .join("")}
          </div>
        `
            : hideContestDetails
            ? `<p class="page-head__sub" style="margin-top: var(--space-xs);">赛中仅展示总判定与得分，比赛结束并解封后公布逐点评测详情。</p>`
            : ""
        }
      `
          : !sampleHtml
          ? `<p class="page-head__sub">点击「运行样例」或「提交」查看评测结果。</p>`
          : ""
      }
    </div>
  `;
}

export function renderIdeView(state, vm, ctx) {
  const leftPct = Math.round((Number(state.ideLeftPct) || 46) * 10) / 10;
  const drawerH = Math.round(Number(state.ideDrawerHeight) || 210);
  return `
    <div id="ide-context-slot">${renderIdeContextBannerHtml(state, vm)}</div>

    <div class="ide-split" id="ide-split" style="--ide-left-pct: ${leftPct}%;">
      <section class="ide-left" id="ide-left-pane" aria-label="题面与提交记录">
        ${renderIdeLeftPaneInner(state, vm)}
      </section>

      <div
        class="ide-resizer ide-resizer--x"
        id="ide-resizer-x"
        role="separator"
        aria-orientation="vertical"
        aria-label="左右拖动调整题面与代码区宽度，双击复位"
        aria-valuemin="25"
        aria-valuemax="68"
        aria-valuenow="${Math.round(leftPct)}"
        tabindex="0"
        title="拖动调整左右宽度，双击复位"
      ></div>

      <section class="ide-right" id="ide-right-pane" aria-label="代码编辑器与评测面板">
        <div class="ide-editor-card">
          <div class="editor-bar" id="ide-editor-bar">
            ${renderIdeEditorBarInner(state, vm, ctx)}
          </div>
          <div id="ide-template-bar-slot">
            ${
              state.ideTemplateSaveOpen && vm.viewer.canSubmit && vm.problem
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
                : ""
            }
          </div>
          <div class="ide-editor-mount" id="ide-editor-mount"></div>
        </div>

        <div
          class="ide-resizer ide-resizer--y"
          id="ide-resizer-y"
          role="separator"
          aria-orientation="horizontal"
          aria-label="上下拖动调整代码区与评测区高度，双击复位"
          aria-valuemin="96"
          aria-valuemax="560"
          aria-valuenow="${drawerH}"
          tabindex="0"
          title="拖动调整上下高度，双击复位"
        ></div>

        <section
          class="judge-drawer ${state.drawerCollapsed ? "is-collapsed" : ""}"
          id="ide-judge-drawer"
          aria-label="评测详情"
          style="${state.drawerCollapsed ? "" : `height: ${drawerH}px;`}"
        >
          ${renderIdeJudgeDrawerInner(state, vm)}
        </section>
      </section>
    </div>
  `;
}

// ─── View 3: Leaderboard (Dual Tab: Weighted Practice Score + Independent Contest Elo Ranking) ─
export function renderLeaderboardView(state, ctx) {
  const viewer = ctx.getViewer();
  const lbTab = state.lbTab === "contests" ? "contests" : "practice";
  const myMatchName = state.live.rankingDisplayName || viewer.handle;

  const prefControlsHtml = `
    <div style="display: inline-flex; flex-wrap: wrap; align-items: center; gap: 6px;">
      <label class="visually-hidden" for="lb-pref-input">榜单展示昵称</label>
      <input id="lb-pref-input" class="field-input" type="text" style="width: 156px; min-height: 32px;" value="${escapeHtml(state.live.rankingPrefInput || state.live.rankingDisplayName || viewer.handle)}" placeholder="展示昵称">
      <button class="btn btn--sm" type="button" data-action="save-ranking-pref" ${state.live.rankingPrefBusy ? "disabled" : ""}>保存昵称</button>
      ${state.live.rankingDisplayName ? `<button class="btn btn--quiet btn--sm" type="button" data-action="hide-ranking-pref" ${state.live.rankingPrefBusy ? "disabled" : ""}>隐藏</button>` : ""}
    </div>
  `;

  const tabSwitcherHtml = `
    <div class="tablist" role="tablist" aria-label="排行榜切换">
      <button class="tab" type="button" role="tab" aria-selected="${lbTab === "practice"}" data-lb-tab="practice">公开练习榜</button>
      <button class="tab" type="button" role="tab" aria-selected="${lbTab === "contests"}" data-lb-tab="contests">比赛积分榜</button>
    </div>
  `;

  if (lbTab === "contests") {
    const myTierId = state.live.myContestRating?.tier_id ?? state.live.profile?.contest_tier_id;
    const players = ctx.getSortedContestPlayers().map((player, index) => {
      const entry = state.live.contestRankings?.[index];
      if (!entry?.tier_id && !entry?.tier) return player;
      return { ...player, tier: resolveContestTier(player.rating, entry.tier_id, entry.tier) };
    });
    const tierCounts = Object.fromEntries(CONTEST_TIERS.map((t) => [String(t.tier), 0]));
    for (const p of players) {
      tierCounts[String(p.tier.tier)] = (tierCounts[String(p.tier.tier)] || 0) + 1;
    }

    const q = state.lbSearch.trim().toLowerCase();
    const filtered = players.filter((entry) => {
      if (q && !entry.name.toLowerCase().includes(q)) return false;
      if (state.lbContestTier !== "all" && String(entry.tier.tier) !== state.lbContestTier) return false;
      return true;
    });

    const myRow = viewer.canSubmit ? players.findIndex((e) => e.name === myMatchName) : -1;
    const defaultHandle = myRow >= 0 ? players[myRow].handle : players[0]?.handle || null;
    const selected =
      filtered.find((e) => e.handle === state.lbSelectedContestHandle) ||
      (!state.lbSelectedContestHandle && defaultHandle ? filtered.find((e) => e.handle === defaultHandle) : null) ||
      filtered[0] ||
      null;
    const maxTierCount = Math.max(...Object.values(tierCounts), 1);

    const contestRankBarHtml =
      viewer.canSubmit && !viewer.isTeacher
        ? `
        <div class="rank-bar" aria-label="我的比赛积分榜设置">
          <div class="rank-bar__self">
            <span class="rank-bar__pos">${myRow >= 0 ? `我的名次 #${players[myRow].rank}` : viewer.contestsRated > 0 ? "已定级（未公开）" : "未定级"}</span>
            ${
              viewer.contestRating !== null
                ? `${renderContestTier(myMatchName, viewer.contestRating, myTierId)} <span class="rank-bar__meta">Rating ${viewer.contestRating} · ${escapeHtml(formatContestCount(viewer.contestsRated))}</span>`
                : `<span class="rank-bar__meta">参加至少 2 人的正式比赛并结算后生成 Rating</span>`
            }
            ${state.live.rankingPrefNotice ? `<span class="rank-bar__rule">${escapeHtml(state.live.rankingPrefNotice)}</span>` : ""}
          </div>
          ${prefControlsHtml}
        </div>
      `
        : "";

    return `
      <header class="page-head">
        <div class="page-head__title">
          <h1>排名</h1>
          <p class="page-head__sub">比赛积分榜按已结束且解榜的正式比赛独立结算（Elo Rating），与公开练习积分相互隔离</p>
        </div>
        <div class="page-head__actions">
          <button class="btn btn--primary" type="button" data-nav="contests">进入竞赛</button>
        </div>
      </header>

      ${renderOfflineBanner(state) || renderApiBanner(state.live.contestRankingsError)}
      ${tabSwitcherHtml}

      <div class="diff-strip" role="group" aria-label="按赛场段位筛选">
        <button class="diff-chip" type="button" data-lb-contest-tier="all" aria-pressed="${state.lbContestTier === "all"}">
          <span class="diff-chip__bar" aria-hidden="true"></span>
          <span class="diff-chip__label">全部</span>
          <span class="diff-chip__count">${players.length}</span>
        </button>
        ${CONTEST_TIERS.map(
          (t) => `
          <button class="diff-chip ${t.cls}" type="button" data-lb-contest-tier="${t.tier}" aria-pressed="${state.lbContestTier === String(t.tier)}">
            <span class="diff-chip__bar" aria-hidden="true"></span>
            <span class="diff-chip__label">${escapeHtml(t.name)}</span>
            <span class="diff-chip__count">${tierCounts[String(t.tier)] || 0}</span>
          </button>
        `
        ).join("")}
      </div>

      <div class="toolbar" role="search" aria-label="比赛积分榜搜索">
        <label class="visually-hidden" for="lb-search">搜索选手昵称</label>
        <input id="lb-search" class="field-input toolbar__search" type="search" value="${escapeHtml(state.lbSearch)}" placeholder="搜索展示昵称">
        ${state.lbSearch.trim() || state.lbContestTier !== "all" ? `<button class="btn btn--quiet btn--sm" type="button" data-action="reset-contest-lb">重置筛选</button>` : ""}
        <span class="toolbar__meta">${filtered.length} / ${players.length}</span>
      </div>

      ${contestRankBarHtml}

      ${
        state.live.contestRankingsLoading && players.length === 0
          ? `<section class="skeleton-stack"><div class="skeleton-row"></div><div class="skeleton-row"></div><div class="skeleton-row"></div></section>`
          : `
        <div class="lb-layout">
          <div class="lb-main">
            ${
              filtered.length === 0
                ? renderStatePanel({
                    title: players.length === 0 ? "暂无比赛积分榜记录" : "无匹配选手",
                    description: players.length === 0 ? "已结束且解榜的正式比赛（至少 2 人参赛）将自动结算 Elo Rating。" : "请调整搜索词或段位筛选。",
                    actionsHtml: players.length > 0 ? `<button class="btn" type="button" data-action="reset-contest-lb">清空筛选</button>` : "",
                  })
                : `
              <div class="table-wrap">
                <table class="data-table lb-table">
                  <thead>
                    <tr>
                      <th>排名</th>
                      <th>选手</th>
                      <th class="num">Rating</th>
                      <th class="num hide-sm">峰值</th>
                      <th class="num hide-sm">最近变动</th>
                      <th class="num">场次</th>
                    </tr>
                  </thead>
                  <tbody>
                    ${filtered
                      .map((entry) => {
                        const isSelected = selected && entry.handle === selected.handle;
                        const isSelf = viewer.canSubmit && entry.name === myMatchName;
                        const rowCls = isSelected ? "is-selected" : isSelf ? "is-highlighted" : "";
                        return `
                        <tr class="${rowCls}" data-select-contest-player="${escapeHtml(entry.handle)}">
                          <td><span class="rank-num ${entry.rank <= 3 ? "is-top" : ""}">#${entry.rank}</span></td>
                          <td>${renderContestTier(entry.name, entry.rating, entry.tier.id)}</td>
                          <td class="num rank-num">${entry.rating}</td>
                          <td class="num cell-code hide-sm">${entry.maxRating}</td>
                          <td class="num hide-sm">${formatRatingDelta(entry.lastDelta)}</td>
                          <td class="num cell-code">${entry.contestsRated}</td>
                        </tr>
                      `;
                      })
                      .join("")}
                  </tbody>
                </table>
              </div>
              ${
                state.live.contestRankingsNextOffset !== null
                  ? `
                <div class="pager-bar">
                  <span class="pager-bar__meta">已加载 ${players.length} 人</span>
                  <button class="btn btn--sm" type="button" data-action="load-more-contest-rankings" ${state.live.contestRankingsLoading ? "disabled" : ""}>${state.live.contestRankingsLoading ? "加载中…" : "加载更多"}</button>
                </div>
              `
                  : ""
              }
            `
            }
          </div>

          <aside class="lb-rail" aria-label="赛场选手速览与段位分布">
            ${
              selected
                ? `
              <section class="lb-inspector" aria-label="赛场选手速览">
                <div class="lb-inspector__card">
                  <div class="lb-inspector__head">
                    <div class="lb-inspector__top">
                      <span class="lb-inspector__rank">#${selected.rank}</span>
                      <span class="lb-inspector__tier">${escapeHtml(selected.tier.name)}</span>
                    </div>
                    <h2 class="lb-inspector__name ${selected.tier.cls}">${escapeHtml(selected.name)}</h2>
                  </div>

                  <div class="lb-inspector__stats">
                    <div class="lb-stat">
                      <span class="lb-stat__label">当前 Rating</span>
                      <span class="lb-stat__value">${selected.rating}</span>
                    </div>
                    <div class="lb-stat">
                      <span class="lb-stat__label">历史峰值</span>
                      <span class="lb-stat__value">${selected.maxRating}</span>
                    </div>
                    <div class="lb-stat">
                      <span class="lb-stat__label">最近变动</span>
                      <span class="lb-stat__value">${formatRatingDelta(selected.lastDelta)}</span>
                    </div>
                    <div class="lb-stat">
                      <span class="lb-stat__label">已结算场次</span>
                      <span class="lb-stat__value">${selected.contestsRated}</span>
                    </div>
                  </div>
                </div>
              </section>
            `
                : ""
            }

            <section class="lb-ladder" aria-label="全站赛场段位分布">
              <div class="lb-section-title">全站赛场段位分布</div>
              <div class="lb-ladder__list">
                ${CONTEST_TIERS.map((t) => {
                  const count = tierCounts[String(t.tier)] || 0;
                  const pct = Math.round((count / maxTierCount) * 100);
                  const pressed = state.lbContestTier === String(t.tier);
                  return `
                    <button class="lb-ladder__row ${t.cls}" type="button" data-lb-contest-tier-toggle="${t.tier}" aria-pressed="${pressed}">
                      <span class="lb-ladder__bar" aria-hidden="true"></span>
                      <span class="lb-ladder__name">${escapeHtml(t.name)}</span>
                      <span class="lb-ladder__req">${escapeHtml(t.range)}</span>
                      <span class="lb-ladder__track" aria-hidden="true"><span class="lb-ladder__fill" style="width: ${pct}%;"></span></span>
                      <span class="lb-ladder__count">${count}</span>
                    </button>
                  `;
                }).join("")}
              </div>
            </section>
          </aside>
        </div>
      `
      }
    `;
  }

  const learners = ctx.getSortedLearners();
  const tierCounts = Object.fromEntries(USER_LEVELS.map((u) => [String(u.tier), 0]));
  for (const e of learners) {
    tierCounts[String(e.level.tier)] = (tierCounts[String(e.level.tier)] || 0) + 1;
  }

  const q = state.lbSearch.trim().toLowerCase();
  const filtered = learners.filter((entry) => {
    if (q && !entry.name.toLowerCase().includes(q)) return false;
    if (state.lbTier !== "all" && String(entry.level.tier) !== state.lbTier) return false;
    return true;
  });

  const myRow = viewer.canSubmit ? learners.findIndex((e) => e.name === myMatchName) : -1;
  const defaultHandle = myRow >= 0 ? learners[myRow].handle : learners[0]?.handle || null;
  const selected =
    filtered.find((e) => e.handle === state.lbSelectedHandle) ||
    (!state.lbSelectedHandle && defaultHandle ? filtered.find((e) => e.handle === defaultHandle) : null) ||
    filtered[0] ||
    null;

  const nextLevel = selected?.level?.next
    ? USER_LEVELS.find((u) => u.tier === selected.level.tier + 1)
    : null;
  const promoPct = selected && selected.level.next
    ? Math.min(100, Math.round((selected.score / selected.level.next) * 100))
    : 100;
  const maxTierCount = Math.max(...Object.values(tierCounts), 1);

  const rankBarHtml =
    viewer.canSubmit && !viewer.isTeacher
      ? `
      <div class="rank-bar" aria-label="我的公开排名设置">
        <div class="rank-bar__self">
          <span class="rank-bar__pos">${myRow >= 0 ? `我的排名 #${learners[myRow].rank}` : "暂未上榜"}</span>
          ${renderUserLevel(viewer.username, viewer.practiceScore)}
          <span class="rank-bar__meta">${viewer.practiceScore} 分 · AC ${viewer.publicSolved}</span>
          ${state.live.rankingPrefNotice ? `<span class="rank-bar__rule">${escapeHtml(state.live.rankingPrefNotice)}</span>` : ""}
        </div>
        ${prefControlsHtml}
      </div>
    `
      : "";

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>排名</h1>
        <p class="page-head__sub">公开练习榜按各难度加分累加积分排名，比赛积分榜独立结算</p>
      </div>
      <div class="page-head__actions">
        <button class="btn btn--primary" type="button" data-nav="problems">去刷题</button>
      </div>
    </header>

    ${renderOfflineBanner(state) || renderApiBanner(state.live.rankingsError)}
    ${tabSwitcherHtml}

    <div class="scoring-strip" aria-label="公开题目难度加分规则">
      <span class="scoring-strip__label">难度分值</span>
      ${DIFF_ORDER.filter((k) => DIFFICULTIES[k].points > 0)
        .map((k) => {
          const d = DIFFICULTIES[k];
          return `<span class="scoring-pill ${d.cls}"><span class="scoring-pill__bar" aria-hidden="true"></span><span>${escapeHtml(d.label)}</span><span class="scoring-pill__pts">+${d.points}</span></span>`;
        })
        .join("")}
    </div>

    <div class="diff-strip" role="group" aria-label="按积分等级筛选">
      <button class="diff-chip" type="button" data-lb-tier="all" aria-pressed="${state.lbTier === "all"}">
        <span class="diff-chip__bar" aria-hidden="true"></span>
        <span class="diff-chip__label">全部</span>
        <span class="diff-chip__count">${learners.length}</span>
      </button>
      ${USER_LEVELS.map(
        (u) => `
        <button class="diff-chip ${u.cls}" type="button" data-lb-tier="${u.tier}" aria-pressed="${state.lbTier === String(u.tier)}">
          <span class="diff-chip__bar" aria-hidden="true"></span>
          <span class="diff-chip__label">${escapeHtml(u.name)}</span>
          <span class="diff-chip__count">${tierCounts[String(u.tier)] || 0}</span>
        </button>
      `
      ).join("")}
    </div>

    <div class="toolbar" role="search" aria-label="排名筛选">
      <label class="visually-hidden" for="lb-search">搜索展示昵称</label>
      <input id="lb-search" class="field-input toolbar__search" type="search" value="${escapeHtml(state.lbSearch)}" placeholder="搜索展示昵称">
      ${state.lbSearch.trim() || state.lbTier !== "all" ? `<button class="btn btn--quiet btn--sm" type="button" data-action="reset-lb">重置筛选</button>` : ""}
      <span class="toolbar__meta">${filtered.length} / ${learners.length}</span>
    </div>

    ${rankBarHtml}

    ${
      state.live.rankingsLoading && learners.length === 0
        ? `<section class="skeleton-stack"><div class="skeleton-row"></div><div class="skeleton-row"></div><div class="skeleton-row"></div></section>`
        : `
      <div class="lb-layout">
        <div class="lb-main">
          ${
            filtered.length === 0
              ? renderStatePanel({
                  title: learners.length === 0 ? "暂无上榜学习者" : "无匹配选手",
                  description: learners.length === 0 ? "通过公开题并设置展示昵称后即可按难度积分上榜。" : "请调整搜索词或等级筛选。",
                  actionsHtml: learners.length > 0 ? `<button class="btn" type="button" data-action="reset-lb">清空筛选</button>` : "",
                })
              : `
            <div class="table-wrap">
              <table class="data-table lb-table">
                <thead>
                  <tr>
                    <th>排名</th>
                    <th>选手</th>
                    <th class="num">练习积分</th>
                    <th class="num">公开 AC</th>
                  </tr>
                </thead>
                <tbody>
                  ${filtered
                    .map((entry) => {
                      const isSelected = selected && entry.handle === selected.handle;
                      const isSelf = viewer.canSubmit && entry.name === myMatchName;
                      const rowCls = isSelected ? "is-selected" : isSelf ? "is-highlighted" : "";
                      return `
                      <tr class="${rowCls}" data-select-learner="${escapeHtml(entry.handle)}">
                        <td><span class="rank-num ${entry.rank <= 3 ? "is-top" : ""}">#${entry.rank}</span></td>
                        <td>${renderUserLevel(entry.name, entry.score)}</td>
                        <td class="num rank-num">${entry.score}</td>
                        <td class="num cell-code">${entry.publicSolved}</td>
                      </tr>
                    `;
                    })
                    .join("")}
                </tbody>
              </table>
            </div>
            ${
              state.live.rankingsNextOffset !== null
                ? `
              <div class="pager-bar">
                <span class="pager-bar__meta">已加载 ${learners.length} 人</span>
                <button class="btn btn--sm" type="button" data-action="load-more-rankings" ${state.live.rankingsLoading ? "disabled" : ""}>${state.live.rankingsLoading ? "加载中…" : "加载更多"}</button>
              </div>
            `
                : ""
            }
          `
          }
        </div>

        <aside class="lb-rail" aria-label="选手速览与等级分布">
          ${
            selected
              ? `
            <section class="lb-inspector" aria-label="选手速览">
              <div class="lb-inspector__card">
                <div class="lb-inspector__head">
                  <div class="lb-inspector__top">
                    <span class="lb-inspector__rank">#${selected.rank}</span>
                    <span class="lb-inspector__tier">${escapeHtml(selected.level.name)}</span>
                  </div>
                  <h2 class="lb-inspector__name ${selected.level.cls}">${escapeHtml(selected.name)}</h2>
                </div>

                <div class="lb-inspector__stats lb-inspector__stats--three">
                  <div class="lb-stat">
                    <span class="lb-stat__label">练习积分</span>
                    <span class="lb-stat__value">${selected.score}</span>
                  </div>
                  <div class="lb-stat">
                    <span class="lb-stat__label">公开 AC</span>
                    <span class="lb-stat__value">${selected.publicSolved}</span>
                  </div>
                  <div class="lb-stat">
                    <span class="lb-stat__label">${nextLevel ? "距下一档" : "当前档位"}</span>
                    <span class="lb-stat__value">${nextLevel ? selected.level.remaining : escapeHtml(selected.level.name)}</span>
                  </div>
                </div>

                ${
                  nextLevel
                    ? `
                  <div class="lb-inspector__promo">
                    <div class="lb-inspector__promo-row">
                      <span>晋级 ${escapeHtml(nextLevel.name)}</span>
                      <span class="cell-code">${selected.score} / ${selected.level.next} 分</span>
                    </div>
                    <div class="meter-track" role="progressbar" aria-valuenow="${promoPct}" aria-valuemin="0" aria-valuemax="100" aria-label="晋级进度">
                      <div class="meter-fill" style="width: ${promoPct}%;"></div>
                    </div>
                  </div>
                `
                    : ""
                }
              </div>
            </section>
          `
              : ""
          }

          <section class="lb-ladder" aria-label="全站积分等级分布">
            <div class="lb-section-title">全站积分等级分布</div>
            <div class="lb-ladder__list">
              ${USER_LEVELS.map((u) => {
                const count = tierCounts[String(u.tier)] || 0;
                const pct = Math.round((count / maxTierCount) * 100);
                const pressed = state.lbTier === String(u.tier);
                return `
                  <button class="lb-ladder__row ${u.cls}" type="button" data-lb-tier-toggle="${u.tier}" aria-pressed="${pressed}">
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
    `
    }
  `;
}

// ─── View 9: Standalone Auth (Clean Single-Column Concentric Card) ───────
export function renderSubmissionsFeedView(state) {
  const entries = state.live.recentFeed || [];
  const qPid = state.recentFeedProblem || "";
  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>公开评测记录</h1>
        <p class="page-head__sub">展示公开题库的实时评测状态（不包含私有源码、课堂作业及赛中提交）。</p>
      </div>
      <div class="page-head__actions">
        <button class="btn" type="button" data-action="refresh-recent-feed" ${state.live.recentFeedLoading ? "disabled" : ""}>${state.live.recentFeedLoading ? "刷新中…" : "刷新"}</button>
      </div>
    </header>

    ${renderOfflineBanner(state)}
    ${renderApiBanner(state.live.recentFeedError)}

    <div class="toolbar" role="search">
      <label class="visually-hidden" for="feed-problem-filter">按题号筛选</label>
      <input id="feed-problem-filter" class="field-input toolbar__search" type="search" value="${escapeHtml(qPid)}" placeholder="按题号筛选（如 P1001）">
      <button class="btn btn--sm" type="button" data-action="refresh-recent-feed">筛选</button>
      ${qPid ? `<button class="btn btn--quiet btn--sm" type="button" data-action="clear-feed-filter">重置</button>` : ""}
    </div>

    <div class="table-wrap">
      <table class="data-table">
        <thead>
          <tr>
            <th>提交</th>
            <th>选手</th>
            <th>题目</th>
            <th>判定</th>
            <th class="num">得分</th>
            <th class="num hide-sm">耗时 / 内存</th>
            <th class="hide-sm">语言</th>
            <th class="num hide-sm">时间</th>
          </tr>
        </thead>
        <tbody>
          ${
            state.live.recentFeedLoading && entries.length === 0
              ? `<tr><td colspan="8">正在加载评测记录…</td></tr>`
              : entries.length === 0
              ? `<tr><td colspan="8">暂无公开评测记录。</td></tr>`
              : entries
                  .map((e) => {
                    const vCode = e.state === "queued"
                      ? "QUEUED"
                      : e.state === "running"
                      ? "RUNNING"
                      : API.mapBackendVerdict(e.result, e.score_basis_points);
                    const scoreVal = API.formatBasisPoints(e.score_basis_points);
                    const ms = formatJudgeTime(e);
                    const kb = e.peak_memory_bytes != null ? ` · ${Math.round(e.peak_memory_bytes / 1024)} KiB` : "";
                    return `
                  <tr>
                    <td class="cell-code">${escapeHtml(e.submission_id)}</td>
                    <td><button class="user-link" type="button" data-open-user="${escapeHtml(e.learner_id)}">${escapeHtml(e.display_name || e.learner_id)}</button></td>
                    <td>
                      <a class="problem-link" href="${safeHref(`#view=ide&problem=${encodeURIComponent(e.problem_id)}`)}" data-open-problem="${escapeHtml(e.problem_id)}" data-context="public">
                        <span class="cell-code">${escapeHtml(e.problem_id)}</span>
                        ${e.problem_title && e.problem_title !== e.problem_id ? `<span class="problem-title-sub">${escapeHtml(e.problem_title)}</span>` : ""}
                      </a>
                    </td>
                    <td>${renderVerdictBadge(vCode)}</td>
                    <td class="num cell-code">${scoreVal !== null ? scoreVal : "—"}</td>
                    <td class="num cell-code hide-sm">${ms}${kb}</td>
                    <td class="hide-sm">${escapeHtml(formatLangLabel(e.language))}</td>
                    <td class="num cell-code hide-sm">${escapeHtml(API.formatUnixTime(e.received_at, { includeYear: false, includeSeconds: true }))}</td>
                  </tr>
                `;
                  })
                  .join("")
          }
        </tbody>
      </table>
    </div>
  `;
}

export function renderAuthView(state) {
  const policy = state.live.sitePolicy || { allowSelfRegistration: true, guestPublicAccess: false };
  const allowReg = Boolean(policy.allowSelfRegistration);
  const guestPublic = Boolean(policy.guestPublicAccess);
  const isReg = allowReg && state.authTab === "register";
  const curMode = document.documentElement.dataset.mode || "light";

  return `
    <div class="auth-stage">
      <div class="auth-corner-tools" aria-label="界面语言与主题">
        <button class="btn btn--quiet btn--sm" type="button" data-action="toggle-locale">${document.documentElement.lang === "en" ? "中文" : "EN"}</button>
        <button class="btn btn--quiet btn--icon" type="button" data-action="toggle-theme" aria-label="${curMode === "dark" ? "切换浅色主题" : "切换深色主题"}">${curMode === "dark" ? ICONS.sun : ICONS.moon}</button>
      </div>
      ${renderOfflineBanner(state)}
      <div class="auth-frame">
        <div class="auth-shell">
          <div class="auth-brand">
            <div class="auth-brand__row">
              ${renderBrandLogo("brand__logo--lg")}
              <span class="auth-brand__name">CodeNexus</span>
            </div>
          </div>

          ${
            allowReg
              ? `
            <div class="tablist auth-tabs" role="tablist" aria-label="登录或注册">
              <button class="tab" type="button" role="tab" aria-selected="${!isReg}" data-auth-tab="login">账号登录</button>
              <button class="tab" type="button" role="tab" aria-selected="${isReg}" data-auth-tab="register">注册学生账号</button>
            </div>
          `
              : ""
          }

          ${state.authError ? renderApiBanner({ message: state.authError, requestId: state.live.authRequestId }, "error") : ""}

          <form id="form-auth" novalidate style="display: flex; flex-direction: column; gap: 14px;">
            <div class="form-field">
              <label for="auth-handle">账号 ID</label>
              <input id="auth-handle" class="field-input" type="text" autocomplete="username" required value="${escapeHtml(state.authHandle)}" placeholder="请输入账号 ID">
            </div>

            <div class="form-field">
              <label for="auth-pass">密码</label>
              <input id="auth-pass" class="field-input" type="password" autocomplete="${isReg ? "new-password" : "current-password"}" required placeholder="请输入密码">
            </div>

            ${state.authNotice && !state.authError ? `<p class="form-help" role="status" aria-live="polite">${escapeHtml(state.authNotice)}</p>` : ""}

            <button class="btn btn--primary auth-submit" type="submit" ${state.live.authBusy ? 'aria-busy="true" disabled' : ""}>
              ${state.live.authBusy ? "提交中…" : isReg ? "注册并登录" : "登录"}
            </button>
          </form>

          ${
            !allowReg
              ? `<p class="auth-closed-note">已关闭自主注册，请联系任课教师或管理员导入账号。</p>`
              : ""
          }
        </div>
      </div>

      ${
        guestPublic
          ? `
        <div class="auth-foot">
          <button class="btn btn--quiet btn--sm" type="button" data-nav="problems">返回公开题库</button>
        </div>
      `
          : ""
      }
    </div>
  `;
}

function renderGrowthPortfolioHtml(portfolio, loading, error = null) {
  if (loading && !portfolio) {
    return `<section class="skeleton-stack"><div class="skeleton-row"></div><div class="skeleton-row"></div></section>`;
  }
  if (!portfolio) {
    if (error) {
      return `${renderApiBanner(error, "error")}${renderStatePanel({ title: "编程能力长期成长档案", description: "加载成长档案失败，请稍后重试。" })}`;
    }
    return renderStatePanel({ title: "编程能力长期成长档案", description: "正在加载成长档案…" });
  }
  const prof = portfolio.profile || {};
  const m = portfolio.metrics || {};
  const trend = portfolio.monthly_trend || [];
  const langs = portfolio.languages || [];
  const mastery = portfolio.mastery || {};
  const cls = portfolio.classroom || null;
  const maxSolved = Math.max(1, ...trend.map((p) => Number(p.newly_solved) || 0));
  const eloPoints = trend.filter((p) => p.contest_rating_end != null);
  const minElo = eloPoints.length ? Math.min(...eloPoints.map((p) => p.contest_rating_end)) - 50 : 1200;
  const maxElo = eloPoints.length ? Math.max(...eloPoints.map((p) => p.contest_rating_end)) + 50 : 1800;
  const eloSpan = Math.max(100, maxElo - minElo);

  const svgW = Math.max(360, trend.length * 56 + 40);
  const svgH = 180;
  const padL = 24;
  const padB = 28;
  const plotH = svgH - padB - 20;
  const barStep = trend.length > 0 ? (svgW - padL * 2) / trend.length : 40;
  const barW = Math.max(12, Math.min(28, barStep * 0.52));

  const barsSvg = trend
    .map((pt, idx) => {
      const cx = padL + idx * barStep + barStep / 2;
      const h = Math.round(((Number(pt.newly_solved) || 0) / maxSolved) * plotH);
      const y = 20 + plotH - h;
      return `
        <g>
          <rect x="${(cx - barW / 2).toFixed(1)}" y="${y}" width="${barW.toFixed(1)}" height="${Math.max(2, h)}" rx="4" fill="var(--color-accent)" opacity="0.72"></rect>
          <text x="${cx.toFixed(1)}" y="${y - 4}" text-anchor="middle" font-size="10" fill="var(--color-ink-2)">${pt.newly_solved || 0}</text>
          <text x="${cx.toFixed(1)}" y="${svgH - 8}" text-anchor="middle" font-size="10" fill="var(--color-muted)">${escapeHtml(String(pt.month || "").slice(2))}</text>
        </g>
      `;
    })
    .join("");

  const eloLinePts = trend
    .map((pt, idx) => {
      if (pt.contest_rating_end == null) return null;
      const cx = padL + idx * barStep + barStep / 2;
      const y = 20 + plotH - ((pt.contest_rating_end - minElo) / eloSpan) * plotH;
      return `${cx.toFixed(1)},${y.toFixed(1)}`;
    })
    .filter(Boolean)
    .join(" ");

  const maxLangSubs = Math.max(1, ...langs.map((l) => l.submissions || 0));

  return `
    <div class="clar-stack" data-print-target="portfolio">
      <div class="toolbar" style="justify-content: space-between;">
        <div style="display: inline-flex; align-items: center; gap: 8px; flex-wrap: wrap;">
          <h2 style="margin: 0;">编程能力长期成长档案</h2>
          <span class="rule-badge ${portfolio.visibility === "full" ? "verdict--ac" : "verdict--none"}">${portfolio.visibility === "full" ? "完整版（本人/教师可见）" : "脱敏公开版"}</span>
        </div>
        <button class="btn btn--sm" type="button" data-print-hide="1" data-action="print-portfolio">打印 / 导出 PDF 档案</button>
      </div>

      <div class="stat-strip">
        <div class="stat-cell">
          <span class="stat-cell__label">练习积分</span>
          <span class="stat-cell__value">${prof.practice_score ?? 0}</span>
          <span class="page-head__sub">${escapeHtml(prof.level_name || "")} · ${prof.public_solved ?? 0} AC</span>
        </div>
        <div class="stat-cell">
          <span class="stat-cell__label">比赛 Rating</span>
          <span class="stat-cell__value">${prof.contest_rating != null ? prof.contest_rating : "—"}</span>
          <span class="page-head__sub">${escapeHtml(formatContestStanding(prof))}</span>
        </div>
        <div class="stat-cell">
          <span class="stat-cell__label">首次通过率 (First-Try AC)</span>
          <span class="stat-cell__value">${((m.first_try_ac_rate_bp || 0) / 100).toFixed(1)}%</span>
          <span class="page-head__sub">${m.first_try_solved_count ?? 0} / ${m.solved_with_attempts_count ?? 0} 题</span>
        </div>
        <div class="stat-cell">
          <span class="stat-cell__label">近 180 天活跃天数</span>
          <span class="stat-cell__value">${m.active_days_180 ?? 0}</span>
          <span class="page-head__sub">错题已掌握 ${m.wrong_book_mastered ?? 0}</span>
        </div>
      </div>

      <section class="tray">
        <div class="tray__head"><h3 class="tray__title">月度刷题与 Elo 趋势</h3></div>
        <div class="tray__card">
          <div class="portfolio-chart-wrap">
            <svg class="portfolio-chart" viewBox="0 0 ${svgW} ${svgH}" role="img" aria-label="月度刷题与 Elo 趋势">
              ${barsSvg}
              ${eloLinePts ? `<polyline fill="none" stroke="#16a34a" stroke-width="2.2" points="${eloLinePts}"></polyline>` : ""}
            </svg>
          </div>
        </div>
      </section>

      <div class="profile-band">
        <section class="tray">
          <div class="tray__head"><h3 class="tray__title">常用编程语言分布</h3></div>
          <div class="tray__card">
            ${
              langs.length === 0
                ? `<p class="page-head__sub">暂无公开提交记录。</p>`
                : `
              <div class="diff-bars">
                ${langs
                  .map(
                    (l) => `
                  <div class="diff-bar-row">
                    <span class="inline-code-pill">${escapeHtml(formatLangLabel(l.language))}</span>
                    <div class="diff-bar-row__track">
                      <div class="diff-bar-row__fill" style="width: ${Math.round((l.submissions / maxLangSubs) * 100)}%; background: var(--color-accent);"></div>
                    </div>
                    <span class="num cell-code diff-bar-row__val">${l.accepted} AC / ${l.submissions}</span>
                  </div>
                `
                  )
                  .join("")}
              </div>
            `
            }
          </div>
        </section>

        <section class="tray">
          <div class="tray__head"><h3 class="tray__title">优势知识点 / 重点攻坚知识点</h3></div>
          <div class="tray__card">
            <div style="display: flex; flex-direction: column; gap: 10px;">
              <div>
                <div class="page-head__sub" style="margin-bottom: 4px;">优势知识点</div>
                <div style="display: flex; flex-wrap: wrap; gap: 6px;">
                  ${(mastery.strongest_tags || []).length === 0 ? `<span class="page-head__sub">—</span>` : (mastery.strongest_tags || []).map((t) => `<span class="rule-badge verdict--ac">${escapeHtml(t.tag)} ${t.score}%</span>`).join("")}
                </div>
              </div>
              <div>
                <div class="page-head__sub" style="margin-bottom: 4px;">重点攻坚知识点</div>
                <div style="display: flex; flex-wrap: wrap; gap: 6px;">
                  ${(mastery.focus_tags || []).length === 0 ? `<span class="page-head__sub">—</span>` : (mastery.focus_tags || []).map((t) => `<span class="rule-badge verdict--partial">${escapeHtml(t.tag)} ${t.score}%</span>`).join("")}
                </div>
              </div>
            </div>
          </div>
        </section>
      </div>

      ${
        cls
          ? `
        <section class="tray">
          <div class="tray__head"><h3 class="tray__title">课堂作业与订正闭环</h3></div>
          <div class="tray__card">
            <div class="stat-strip">
              <div class="stat-cell">
                <span class="stat-cell__label">按时提交率</span>
                <span class="stat-cell__value">${((cls.on_time_rate_bp || 0) / 100).toFixed(1)}%</span>
                <span class="page-head__sub">${cls.on_time_assignments} / ${cls.total_assignments}</span>
              </div>
              <div class="stat-cell">
                <span class="stat-cell__label">作业均分</span>
                <span class="stat-cell__value">${((cls.avg_score_bp || 0) / 100).toFixed(1)}</span>
              </div>
              <div class="stat-cell">
                <span class="stat-cell__label">订正闭环率</span>
                <span class="stat-cell__value">${((cls.revision_closure_rate_bp || 0) / 100).toFixed(1)}%</span>
                <span class="page-head__sub">${cls.revisions_approved} / ${cls.revisions_requested}</span>
              </div>
              <div class="stat-cell">
                <span class="stat-cell__label">收到教师批注</span>
                <span class="stat-cell__value">${cls.annotations_received ?? 0}</span>
              </div>
            </div>
          </div>
        </section>
      `
          : ""
      }
    </div>
  `;
}

// ─── View 10: Learner Profile ────────────────────────────────────────────
export function renderProfileView(state, ctx) {
  const viewer = ctx.getViewer();

  if (!viewer.canSubmit) {
    return `
      <header class="page-head">
        <div class="page-head__title"><h1>个人主页</h1></div>
      </header>
      ${renderOfflineBanner(state)}
      ${renderStatePanel({
        title: "尚未登录",
        description: "登录后查看个人通过分布、收藏、题单与提交记录。",
        actionsHtml: `<button class="btn btn--primary" type="button" data-nav="auth">登录 / 注册</button>`,
      })}
    `;
  }

  const profile = state.live.profile;
  const publicSolved = profile?.public_solved ?? 0;
  const practiceScore = profile?.practice_score ?? 0;
  const lvl = resolveUserLevel(practiceScore);
  const nextTier = lvl.next ? USER_LEVELS.find((u) => u.tier === lvl.tier + 1) : null;
  const remaining = profile && profile.remaining_to_next !== undefined
    ? profile.remaining_to_next
    : (lvl.next ? lvl.remaining : null);
  const progressPct = lvl.next ? Math.min(100, Math.round((practiceScore / lvl.next) * 100)) : 100;
  const myContest = state.live.myContestRating;
  const contestRating = myContest?.rating ?? profile?.contest_rating ?? null;
  const contestTierInfo = contestRating !== null
    ? resolveContestTier(contestRating, myContest?.tier_id ?? profile?.contest_tier_id, myContest?.tier ?? profile?.contest_tier)
    : null;
  const contestMaxRating = myContest?.max_rating ?? profile?.contest_max_rating ?? null;
  const contestsRated = myContest?.contests_rated ?? profile?.contests_rated ?? 0;
  const contestLastDelta = myContest?.last_delta ?? profile?.contest_last_delta ?? null;
  const contestHistory = Array.isArray(myContest?.history) ? myContest.history : [];

  const breakdown = DIFF_ORDER.map((key) => ({ key, count: profile?.solved_by_difficulty?.[key] ?? 0 }));
  const maxBar = Math.max(...breakdown.map((b) => b.count), 1);
  const favs = state.live.favorites;
  const subs = state.live.submissions;
  const pTab = state.profileTab || "overview";

  const lists = state.live.problemLists;
  const activeKey = state.activeListKey && lists.some((l) => l.key === state.activeListKey)
    ? state.activeListKey
    : (lists[0]?.key || null);
  const activeList = lists.find((l) => l.key === activeKey) || null;
  const activeListProblems = activeList ? (state.live.problemListItems[activeList.key] || []) : [];
  const catalogProblems = state.live.problems;
  const legacyRows = state.live.legacyEntries;

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>${renderUserLevel(viewer.username, practiceScore)}</h1>
        <p class="page-head__sub">@${escapeHtml(viewer.handle)}${viewer.classLabel ? ` · ${escapeHtml(viewer.classLabel)}` : ""}</p>
      </div>
      <div class="page-head__actions">
        <button class="btn" type="button" data-open-user="${escapeHtml(viewer.handle)}">公开名片</button>
        <button class="btn btn--primary" type="button" data-nav="problems">公开题库</button>
      </div>
    </header>

    ${renderOfflineBanner(state)}

    <div class="tablist" role="tablist" aria-label="个人主页视图">
      <button class="tab" type="button" role="tab" aria-selected="${pTab === "overview"}" data-profile-tab="overview">概览与收藏</button>
      <button class="tab" type="button" role="tab" aria-selected="${pTab === "portfolio"}" data-profile-tab="portfolio">成长档案</button>
      <button class="tab" type="button" role="tab" aria-selected="${pTab === "wrong-book"}" data-profile-tab="wrong-book">错题本${(state.live.wrongBook?.due_count || 0) > 0 ? `<span class="tab__count">${state.live.wrongBook.due_count}</span>` : ""}</button>
      <button class="tab" type="button" role="tab" aria-selected="${pTab === "templates"}" data-profile-tab="templates">代码模板 <span class="tab__count">${(state.live.codeTemplates || []).length}</span></button>
      <button class="tab" type="button" role="tab" aria-selected="${pTab === "lists"}" data-profile-tab="lists">我的题单 <span class="tab__count">${lists.length}</span></button>
      <button class="tab" type="button" role="tab" aria-selected="${pTab === "legacy"}" data-profile-tab="legacy">历史提交 (UOJ)</button>
      <button class="tab" type="button" role="tab" aria-selected="${pTab === "api-keys"}" data-profile-tab="api-keys">API 密钥 <span class="tab__count">${(state.live.apiKeys || []).filter((k) => k.active).length}</span></button>
      <button class="tab" type="button" role="tab" aria-selected="${pTab === "security"}" data-profile-tab="security">账号安全</button>
    </div>

    ${
      pTab === "portfolio"
        ? renderGrowthPortfolioHtml(
            state.live.growthPortfolio && state.live.growthPortfolio.profile?.account_id === viewer.handle
              ? state.live.growthPortfolio
              : null,
            state.live.growthPortfolioLoading,
            state.live.growthPortfolioError
          )
        : pTab === "wrong-book"
        ? renderWrongBookTabHtml(state)
        : pTab === "templates"
        ? renderTemplatesTabHtml(state)
        : pTab === "lists"
        ? `
      ${renderApiBanner(state.live.listsError)}
      ${state.live.listsNotice ? renderApiBanner(state.live.listsNotice, "ok") : ""}
      <div class="split-panel-layout">
        <aside class="split-panel-side" aria-label="个人题单列表">
          <div class="tray__head"><h2 class="tray__title">个人题单</h2></div>
          <div class="split-panel-side__inner">
            ${
              lists.length === 0
                ? `<p class="page-head__sub">尚未创建题单。</p>`
                : `
              <div class="list-nav">
                ${lists
                  .map((l) => {
                    const cnt = state.live.problemListItems[l.key]?.length ?? "";
                    return `
                    <button class="list-nav-item" type="button" data-select-list="${escapeHtml(l.key)}" aria-current="${activeKey === l.key ? "true" : "false"}">
                      <span>${escapeHtml(l.title)}</span>
                      ${cnt !== "" ? `<span class="list-nav-item__count">${cnt}</span>` : ""}
                    </button>
                  `;
                  })
                  .join("")}
              </div>
            `
            }

            <form id="form-create-list" novalidate style="display: flex; flex-direction: column; gap: 10px; padding-top: 8px; border-top: 1px solid var(--color-rule);">
              <div class="form-field">
                <label for="new-list-key">题单标识</label>
                <input id="new-list-key" class="field-input" type="text" value="${escapeHtml(state.newListKey)}" placeholder="如 dp-week1">
              </div>
              <div class="form-field">
                <label for="new-list-title">题单名称</label>
                <input id="new-list-title" class="field-input" type="text" value="${escapeHtml(state.newListTitle)}" placeholder="如 区间 DP 专题">
              </div>
              <button class="btn btn--primary" type="submit">新建题单</button>
            </form>
          </div>
        </aside>

        <section class="split-panel-main" aria-label="题单内容">
          ${
            !activeList
              ? renderStatePanel({ title: "选择或新建题单", description: "在左侧创建个人题单以整理公开题目。" })
              : `
            <div class="tray">
              <div class="tray__head">
                <div style="display: flex; align-items: center; gap: 8px;">
                  <h2 class="tray__title">${escapeHtml(activeList.title)}</h2>
                  <code class="inline-code-pill">${escapeHtml(activeList.key)}</code>
                </div>
                <button class="btn btn--sm" type="button" data-action="delete-list" data-list-key="${escapeHtml(activeList.key)}">删除题单</button>
              </div>
              <div class="tray__card">
                <div class="list-controls-stack">
                  <form id="form-rename-list" class="form-field" novalidate>
                    <label for="rename-list-title">重命名题单</label>
                    <div style="display: flex; gap: 6px;">
                      <input id="rename-list-title" class="field-input" style="flex: 1; min-width: 0;" type="text" value="${escapeHtml(state.renameListTitle || activeList.title)}">
                      <button class="btn" type="submit">保存</button>
                    </div>
                  </form>

                  <form id="form-add-list-problem" class="form-field" novalidate>
                    <label for="add-list-problem-id">添加公开题目</label>
                    <div style="display: flex; gap: 6px;">
                      <input id="add-list-problem-id" class="field-input" style="flex: 1; min-width: 0;" list="catalog-problem-options" type="text" value="${escapeHtml(state.addProbToListId)}" placeholder="输入或选择题号">
                      <datalist id="catalog-problem-options">
                        ${catalogProblems.map((p) => `<option value="${escapeHtml(p.id)}">${escapeHtml(p.title)}</option>`).join("")}
                      </datalist>
                      <button class="btn btn--primary" type="submit">加入</button>
                    </div>
                  </form>
                </div>
              </div>
            </div>

            <div class="table-wrap">
              <table class="data-table">
                <thead>
                  <tr>
                    <th>题目</th>
                    <th class="hide-sm">难度</th>
                    <th class="num">操作</th>
                  </tr>
                </thead>
                <tbody>
                  ${
                    activeListProblems.length === 0
                      ? `<tr><td colspan="3">当前题单尚未收录题目。</td></tr>`
                      : activeListProblems
                          .map(
                            (p) => `
                        <tr>
                          <td>
                            <a class="problem-link" href="${safeHref(`#view=ide&problem=${encodeURIComponent(p.id)}`)}" data-open-problem="${escapeHtml(p.id)}" data-context="public">
                              <span class="cell-code">${escapeHtml(p.id)}</span>
                              <span class="problem-title-sub">${escapeHtml(p.title)}</span>
                            </a>
                          </td>
                          <td class="hide-sm">${renderDifficultyBadge(p.difficulty)}</td>
                          <td class="num">
                            <span class="action-group-nowrap">
                              <button class="btn btn--quiet btn--sm" type="button" data-open-problem="${escapeHtml(p.id)}" data-context="public">做题</button>
                              <button class="btn btn--quiet btn--sm" type="button" data-remove-list-problem="${escapeHtml(p.id)}" data-list-key="${escapeHtml(activeList.key)}">移出</button>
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
          `
          }
        </section>
      </div>
    `
        : pTab === "legacy"
        ? `
      ${renderApiBanner(state.live.legacyError)}
      <div class="scope-bar" role="region" aria-label="历史提交查询">
        <div class="scope-field">
          <label for="legacy-instance">历史 UOJ 实例标识</label>
          <input id="legacy-instance" class="field-input" type="text" value="${escapeHtml(state.legacyInstance)}" placeholder="输入实例标识">
        </div>
        <button class="btn btn--primary" type="button" data-action="load-legacy" ${state.live.legacyLoading ? "disabled" : ""}>${state.live.legacyLoading ? "查询中…" : "查询"}</button>
      </div>

      <div class="table-wrap">
        <table class="data-table">
          <thead>
            <tr>
              <th>原提交 ID</th>
              <th>原题号</th>
              <th class="hide-sm">语言</th>
              <th>状态</th>
              <th class="num">得分</th>
              <th class="num hide-sm">提交时间</th>
            </tr>
          </thead>
          <tbody>
            ${
              legacyRows.length === 0
                ? `<tr><td colspan="6">暂无匹配的历史提交记录。</td></tr>`
                : legacyRows
                    .map((r) => {
                      const sid = r.source_id ?? r.submission_id ?? "—";
                      const vCode = API.mapBackendVerdict(r.status ?? r.result ?? "");
                      const scoreVal = r.source_score ?? r.score ?? "—";
                      const ts = typeof r.submitted_at === "number" ? API.formatUnixTime(r.submitted_at) : (r.submitted_at || "—");
                      return `
                    <tr>
                      <td class="cell-code">${escapeHtml(sid)}</td>
                      <td class="cell-code">${escapeHtml(r.problem_id || "—")}</td>
                      <td class="hide-sm">${escapeHtml(r.language || "—")}</td>
                      <td>${renderVerdictBadge(vCode)}</td>
                      <td class="num cell-code">${escapeHtml(scoreVal)}</td>
                      <td class="num cell-code hide-sm">${escapeHtml(ts)}</td>
                    </tr>
                  `;
                    })
                    .join("")
            }
          </tbody>
        </table>
      </div>
      ${
        state.live.legacyNext !== null
          ? `
        <div class="pager-bar">
          <span class="pager-bar__meta">已加载 ${legacyRows.length} 条</span>
          <button class="btn btn--sm" type="button" data-action="load-more-legacy" ${state.live.legacyLoading ? "disabled" : ""}>加载更多</button>
        </div>
      `
          : ""
      }
    `
        : pTab === "api-keys"
        ? (() => {
            const keys = state.live.apiKeys || [];
            const scopes = state.live.apiKeyScopes || [];
            const audit = state.live.apiKeyAudit || [];
            const akForm = state.apiKeyForm;
            const created = state.live.apiKeyCreated;
            const mcpSnippet = created
              ? JSON.stringify(
                  {
                    mcpServers: {
                      codenexus: {
                        command: "node",
                        args: ["mcp/codenexus-mcp/server.mjs"],
                        env: {
                          CODENEXUS_BASE_URL: window.location.origin,
                          CODENEXUS_API_KEY: created.token,
                        },
                      },
                    },
                  },
                  null,
                  2
                )
              : "";
            return `
      ${renderApiBanner(state.live.apiKeysError)}
      ${state.live.apiKeysNotice ? renderApiBanner(state.live.apiKeysNotice, "ok") : ""}

      ${
        created
          ? `
        <section class="ak-reveal-box" style="margin-bottom: var(--space-lg);" role="status" aria-live="polite">
          <div class="ak-reveal-box__head">
            <strong>新密钥「${escapeHtml(created.key.name)}」已生成 — 请立即复制，关闭后将不再显示明文</strong>
            <div style="display: inline-flex; gap: 6px;">
              <button class="btn btn--primary btn--sm" type="button" data-copy-text="${escapeHtml(created.token)}">复制密钥</button>
              <button class="btn btn--sm" type="button" data-copy-text="${escapeHtml(mcpSnippet)}">复制 MCP 配置</button>
              <button class="btn btn--quiet btn--sm" type="button" data-action="dismiss-api-key-reveal">我已保存</button>
            </div>
          </div>
          <div class="ak-reveal-box__token" id="ak-created-token">${escapeHtml(created.token)}</div>
          <pre class="ak-code-pre">${escapeHtml(mcpSnippet)}</pre>
        </section>
      `
          : ""
      }

      <section class="tray" style="margin-bottom: var(--space-lg);" aria-label="创建受限 API 密钥">
        <div class="tray__head">
          <h2 class="tray__title">创建受限 API 密钥（CLI / 脚本 / 外部工具接入）</h2>
        </div>
        <div class="tray__card">
          <form id="form-create-api-key" class="form-stack" novalidate>
            <div class="form-grid">
              <div class="form-field">
                <label for="ak-name">密钥名称</label>
                <input id="ak-name" class="field-input" type="text" value="${escapeHtml(akForm.name)}" placeholder="${viewer.isTeacher ? "例如：题库同步脚本 / 课堂报表工具" : "例如：本地练习同步脚本 / CLI 工具"}">
              </div>
              <div class="form-field">
                <label for="ak-ttl">有效期</label>
                <select id="ak-ttl" class="field-select">
                  <option value="7" ${String(akForm.expiresInDays) === "7" ? "selected" : ""}>7 天</option>
                  <option value="30" ${String(akForm.expiresInDays) === "30" ? "selected" : ""}>30 天</option>
                  <option value="90" ${String(akForm.expiresInDays) === "90" ? "selected" : ""}>90 天</option>
                  <option value="365" ${String(akForm.expiresInDays) === "365" ? "selected" : ""}>365 天</option>
                  <option value="" ${String(akForm.expiresInDays) === "" ? "selected" : ""}>不过期</option>
                </select>
              </div>
            </div>

            <div class="form-field">
              <label>授权作用域（遵循最小权限原则，密钥无法创建或吊销其他密钥）</label>
              <div class="ak-scope-grid">
                ${
                  scopes.length === 0
                    ? `<p class="page-head__sub">正在加载可用权限范围…</p>`
                    : scopes
                        .map(
                          (item) => `
                  <label class="ak-scope-item">
                    <input type="checkbox" data-ak-scope="${escapeHtml(item.scope)}" ${akForm.scopes.includes(item.scope) ? "checked" : ""}>
                    <span>
                      <span class="ak-scope-item__code">${escapeHtml(item.scope)}</span>
                      <span>${escapeHtml(item.label)}</span>
                    </span>
                  </label>
                `
                        )
                        .join("")
                }
              </div>
            </div>

            ${akForm.error ? renderApiBanner(akForm.error, "error") : ""}
            <div class="form-actions" style="margin-top: 0;">
              <button class="btn btn--primary" type="submit" id="btn-create-api-key" ${akForm.busy ? 'aria-busy="true" disabled' : ""}>
                ${akForm.busy ? "创建中…" : "生成受限 API 密钥"}
              </button>
            </div>
          </form>
        </div>
      </section>

      <section style="margin-bottom: var(--space-lg);" aria-label="已有 API 密钥列表">
        <div class="tray__head" style="margin-bottom: 6px;">
          <h2 class="tray__title">我的 API 密钥 (${keys.length})</h2>
        </div>
        <div class="table-wrap">
          <table class="data-table ak-table">
            <thead>
              <tr>
                <th>名称 / 前缀</th>
                <th>权限范围</th>
                <th class="hide-sm">最近使用</th>
                <th class="hide-sm">到期</th>
                <th>状态</th>
                <th class="num">操作</th>
              </tr>
            </thead>
            <tbody>
              ${
                keys.length === 0
                  ? `<tr><td colspan="6">尚未创建 API 密钥。</td></tr>`
                  : keys
                      .map(
                        (k) => `
                <tr>
                  <td class="ak-key-cell">
                    <div class="ak-key-cell__name">${escapeHtml(k.name)}</div>
                    <div class="cell-code" style="color: var(--color-muted);">${escapeHtml(k.key_prefix)}</div>
                  </td>
                  <td>
                    <div class="ak-scope-pills">
                      ${(k.scopes || []).map((s) => `<span class="ak-scope-pill">${escapeHtml(s)}</span>`).join("")}
                    </div>
                  </td>
                  <td class="cell-code hide-sm">${k.last_used_at ? escapeHtml(API.formatUnixTime(k.last_used_at, { includeYear: false })) : "尚未使用"}</td>
                  <td class="cell-code hide-sm">${k.expires_at ? escapeHtml(API.formatUnixTime(k.expires_at, { includeYear: false })) : "长期"}</td>
                  <td>
                    <span class="rule-badge ${k.active ? "verdict--ac" : "verdict--none"}">
                      ${k.revoked_at ? "已吊销" : k.active ? "有效" : "已过期"}
                    </span>
                  </td>
                  <td class="num">
                    ${
                      k.active
                        ? `<button class="btn btn--quiet btn--sm" type="button" data-revoke-api-key="${escapeHtml(k.key_id)}">吊销</button>`
                        : `<span class="cell-code" style="color: var(--color-muted);">—</span>`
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
      </section>

      <section aria-label="API 密钥调用审计日志">
        <div class="tray__head" style="margin-bottom: 6px;">
          <h2 class="tray__title">API 调用审计日志（最近 ${audit.length} 条）</h2>
          <button class="btn btn--quiet btn--sm" type="button" data-action="refresh-api-audit" ${state.live.apiKeyAuditLoading ? "disabled" : ""}>刷新日志</button>
        </div>
        <div class="table-wrap">
          <table class="data-table ak-audit-table">
            <thead>
              <tr>
                <th>时间</th>
                <th>密钥</th>
                <th>请求接口</th>
                <th class="hide-sm">作用域</th>
                <th class="num">状态</th>
              </tr>
            </thead>
            <tbody>
              ${
                audit.length === 0
                  ? `<tr><td colspan="5">暂无 API 密钥调用记录。使用 <code class="inline-code-pill">Authorization: Bearer cn_ak_...</code> 调用接口或接入 MCP Server 后将自动记录在此。</td></tr>`
                  : audit
                      .map((entry) => {
                        const ok = entry.status_code >= 200 && entry.status_code < 300;
                        return `
                  <tr>
                    <td class="cell-code">${escapeHtml(API.formatUnixTime(entry.created_at, { includeYear: false, includeSeconds: true }))}</td>
                    <td class="ak-audit-key">${escapeHtml(entry.key_name || entry.key_id)}</td>
                    <td class="cell-code ak-audit-path">${escapeHtml(entry.method)} ${escapeHtml(entry.path)}</td>
                    <td class="hide-sm"><span class="ak-scope-pill">${escapeHtml(entry.scope)}</span></td>
                    <td class="num"><span class="rule-badge ${ok ? "verdict--ac" : "verdict--wa"}">${entry.status_code}</span></td>
                  </tr>
                `;
                      })
                      .join("")
              }
            </tbody>
          </table>
        </div>
      </section>
    `;
          })()
        : pTab === "security"
        ? `
      <section class="tray" aria-label="修改登录密码" style="max-width: 560px;">
        <div class="tray__head"><h2 class="tray__title">修改登录密码</h2></div>
        <div class="tray__card">
          ${state.pwForm?.error ? renderApiBanner(state.pwForm.error, "error") : ""}
          ${state.pwForm?.notice ? renderApiBanner(state.pwForm.notice, "ok") : ""}
          <form id="form-change-password" class="form-stack" novalidate>
            <div class="form-field">
              <label for="pw-current">当前密码</label>
              <input id="pw-current" class="field-input" type="password" autocomplete="current-password" required value="${escapeHtml(state.pwForm?.current || "")}" placeholder="请输入当前密码">
            </div>
            <div class="form-field">
              <label for="pw-new">新密码（至少 8 位）</label>
              <input id="pw-new" class="field-input" type="password" autocomplete="new-password" required value="${escapeHtml(state.pwForm?.next || "")}" placeholder="请输入 8 位以上新密码">
            </div>
            <div class="form-field">
              <label for="pw-confirm">确认新密码</label>
              <input id="pw-confirm" class="field-input" type="password" autocomplete="new-password" required value="${escapeHtml(state.pwForm?.confirm || "")}" placeholder="请再次输入新密码">
            </div>
            <p class="page-head__sub">密码修改后，当前浏览器将保持登录，其他设备上的历史登录会话将自动失效。</p>
            <div class="form-actions" style="margin-top: 0;">
              <button class="btn btn--primary" type="submit" id="btn-change-password" ${state.pwForm?.busy ? "disabled" : ""}>${state.pwForm?.busy ? "更新中…" : "更新密码"}</button>
            </div>
          </form>
        </div>
      </section>
    `
        : `
      <section class="profile-band">
        <div class="tray">
          <div class="tray__head"><h2 class="tray__title">公开练习积分与等级</h2></div>
          <div class="tray__card">
            <div class="stat-strip stat-strip--three">
              <div class="stat-cell">
                <span class="stat-cell__label">练习积分</span>
                <span class="stat-cell__value" id="profile-practice-score">${practiceScore}</span>
              </div>
              <div class="stat-cell">
                <span class="stat-cell__label">公开 AC</span>
                <span class="stat-cell__value" id="profile-public-solved">${publicSolved}</span>
              </div>
              <div class="stat-cell">
                <span class="stat-cell__label">距下一档</span>
                <span class="stat-cell__value">${remaining !== null ? `${remaining} 分` : "MAX"}</span>
              </div>
            </div>
            <div class="level-meter">
              <div class="lb-inspector__promo-row">
                <span>${nextTier ? `晋级 ${escapeHtml(nextTier.name)}${remaining !== null ? ` · 差 ${remaining} 分` : ""}` : `已达最高等级「${escapeHtml(lvl.name)}」`}</span>
                <span class="cell-code">${lvl.next ? `${practiceScore} / ${lvl.next} 分` : `${practiceScore} 分`}</span>
              </div>
              <div class="meter-track" role="progressbar" aria-valuenow="${progressPct}" aria-valuemin="0" aria-valuemax="100" aria-label="等级进度">
                <div class="meter-fill" style="width: ${progressPct}%;"></div>
              </div>
            </div>
            <div class="profile-ladder" aria-label="练习积分等级梯度">
              ${USER_LEVELS.map(
                (tier) => `
                  <div class="profile-ladder__item lvl--${tier.tier} ${tier.tier === lvl.tier ? "is-current" : ""}">
                    <span class="profile-ladder__name"><span class="profile-ladder__dot" aria-hidden="true"></span>${escapeHtml(tier.name)}</span>
                    <span class="cell-code">${tier.min}+</span>
                  </div>
                `
              ).join("")}
            </div>
            <p class="profile-ladder__note">仅公开题库首次 AC 按难度计入练习积分；课堂作业与比赛提交独立结算，不混入练习积分。</p>
            <div style="display: flex; flex-wrap: wrap; align-items: center; gap: 6px; padding-top: 8px; border-top: var(--rule-hair) solid var(--color-rule);">
              <label for="lb-pref-input" style="font-size: var(--text-xs); color: var(--color-muted);">榜单展示昵称</label>
              <input id="lb-pref-input" class="field-input" type="text" style="width: 168px; min-height: 30px;" value="${escapeHtml(state.live.rankingPrefInput || state.live.rankingDisplayName || viewer.handle)}" placeholder="展示昵称">
              <button class="btn btn--sm" type="button" data-action="save-ranking-pref" ${state.live.rankingPrefBusy ? "disabled" : ""}>保存昵称</button>
              ${state.live.rankingDisplayName ? `<button class="btn btn--quiet btn--sm" type="button" data-action="hide-ranking-pref" ${state.live.rankingPrefBusy ? "disabled" : ""}>隐藏上榜</button>` : ""}
              ${state.live.rankingPrefNotice ? `<span class="page-head__sub">${escapeHtml(state.live.rankingPrefNotice)}</span>` : ""}
            </div>
          </div>
        </div>

        <div class="tray">
          <div class="tray__head"><h2 class="tray__title">难度通过与积分分布</h2></div>
          <div class="tray__card">
            <div class="diff-bars">
              ${breakdown
                .map((b) => {
                  const d = DIFFICULTIES[b.key];
                  const pct = Math.round((b.count / maxBar) * 100);
                  const pts = b.count * d.points;
                  return `
                    <div class="diff-bar-row ${d.cls}">
                      ${renderDifficultyBadge(b.key)}
                      <div class="diff-bar-row__track">
                        <div class="diff-bar-row__fill" style="width: ${pct}%;"></div>
                      </div>
                      <span class="num cell-code diff-bar-row__val">${b.count} 题${pts > 0 ? ` · +${pts}` : ""}</span>
                    </div>
                  `;
                })
                .join("")}
            </div>
          </div>
        </div>
      </section>

      <section aria-label="比赛积分榜" style="margin-bottom: var(--space-lg);">
        <div class="tray">
          <div class="tray__head">
            <h2 class="tray__title">比赛积分榜（独立 Elo 结算）${contestTierInfo ? ` <span class="user-level ctier--${contestTierInfo.tier}"><span class="user-level__name">${escapeHtml(contestTierInfo.name)}</span></span>` : ""}</h2>
            <button class="btn btn--quiet btn--sm" type="button" data-open-contest-ranking="1">查看比赛总榜</button>
          </div>
          <div class="tray__card">
            <div class="stat-strip">
              <div class="stat-cell">
                <span class="stat-cell__label">当前 Rating</span>
                <span class="stat-cell__value">${contestRating !== null ? contestRating : "未定级"}</span>
              </div>
              <div class="stat-cell">
                <span class="stat-cell__label">历史峰值</span>
                <span class="stat-cell__value">${contestMaxRating !== null ? contestMaxRating : "—"}</span>
              </div>
              <div class="stat-cell">
                <span class="stat-cell__label">最近变动</span>
                <span class="stat-cell__value">${formatRatingDelta(contestLastDelta)}</span>
              </div>
              <div class="stat-cell">
                <span class="stat-cell__label">已结算场次</span>
                <span class="stat-cell__value">${contestsRated}</span>
              </div>
            </div>
            ${
              contestHistory.length > 0
                ? `
              <div class="table-wrap" style="margin-top: var(--space-md);">
                <table class="data-table">
                  <thead>
                    <tr>
                      <th>比赛</th>
                      <th class="hide-sm">赛制</th>
                      <th class="num">名次</th>
                      <th class="num">Rating 变化</th>
                      <th class="num">涨跌</th>
                      <th class="num hide-sm">表现分</th>
                    </tr>
                  </thead>
                  <tbody>
                    ${contestHistory
                      .map(
                        (h) => `
                      <tr>
                        <td><a class="problem-link" href="${safeHref(`#view=contest-room&contest=${encodeURIComponent(h.contest_id)}`)}" data-open-contest="${escapeHtml(h.contest_id)}">${escapeHtml(h.title || h.contest_id)}</a></td>
                        <td class="cell-code hide-sm">${escapeHtml(h.format || "ACM")}</td>
                        <td class="num rank-num">#${h.rank}</td>
                        <td class="num cell-code">${h.rating_before} → ${h.rating_after}</td>
                        <td class="num">${formatRatingDelta(h.delta)}</td>
                        <td class="num cell-code hide-sm">${h.performance}</td>
                      </tr>
                    `
                      )
                      .join("")}
                  </tbody>
                </table>
              </div>
            `
                : ""
            }
          </div>
        </div>
      </section>

      <section aria-label="练习活跃度" style="margin-bottom: var(--space-lg);">
        <div class="tray">
          <div class="tray__head"><h2 class="tray__title">练习热力图</h2></div>
          <div class="tray__card">
            ${renderActivityHeatmapHtml(state.live.myActivity)}
          </div>
        </div>
      </section>

      <section aria-label="知识点掌握度图谱" style="margin-bottom: var(--space-lg);">
        <div class="tray">
          <div class="tray__head"><h2 class="tray__title">知识点掌握度图谱</h2></div>
          <div class="tray__card">
            ${renderKnowledgeMasteryHtml(state)}
          </div>
        </div>
      </section>

      <section aria-label="我的收藏" style="margin-bottom: var(--space-lg);">
        <h2 style="margin-bottom: var(--space-sm);">我的收藏 (${favs.length})</h2>
        ${
          favs.length === 0
            ? `<p class="page-head__sub">暂无收藏题目。</p>`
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
                    <td><a class="problem-link" href="${safeHref(`#view=ide&problem=${encodeURIComponent(p.id)}`)}" data-open-problem="${escapeHtml(p.id)}" data-context="public">${escapeHtml(p.title)}</a></td>
                    <td class="hide-sm">${renderDifficultyBadge(p.difficulty)}</td>
                    <td class="num">
                      <span style="display: inline-flex; align-items: center; gap: 4px;">
                        <button class="fav-btn" type="button" data-toggle-fav="${escapeHtml(p.id)}" aria-pressed="true" aria-label="取消收藏">${ICONS.star}</button>
                        <button class="btn btn--quiet btn--sm" type="button" data-open-problem="${escapeHtml(p.id)}" data-context="public">进入</button>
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

      <section aria-label="最近提交">
        <h2 style="margin-bottom: var(--space-sm);">最近提交 (${subs.length})</h2>
        ${renderSubmissionDiffSectionHtml(state, subs, "profile")}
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
                  .map(
                    (s) => `
                  <tr>
                    <td class="cell-code" title="${escapeHtml(s.id)}">${escapeHtml(shortId(s.id))}</td>
                    <td>
                      <a class="problem-link" href="${safeHref(`#view=ide&problem=${encodeURIComponent(s.problemId)}`)}" data-open-problem="${escapeHtml(s.problemId)}" data-context="public">
                        <span class="cell-code">${escapeHtml(s.problemId)}</span>${ctx.getProblemTitle(s.problemId) ? `<span class="problem-title-sub">${escapeHtml(ctx.getProblemTitle(s.problemId))}</span>` : ""}
                      </a>
                    </td>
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
          ${
            state.live.submissionsNext
              ? `
            <div class="pager-bar">
              <span class="pager-bar__meta">已加载 ${subs.length} 条</span>
              <button class="btn btn--sm" type="button" data-action="load-more-submissions">加载更多</button>
            </div>
          `
              : ""
          }
        `
        }
      </section>
    `
    }
  `;
}

// ─── View 11: Public User Profile (#view=user&id=...) ────────────────────
export function renderPublicUserView(state, ctx) {
  const user = state.live.publicUser;
  if (state.live.publicUserLoading && !user) {
    return `
      <header class="page-head">
        <div class="page-head__title"><h1>选手主页</h1></div>
        <div class="page-head__actions"><button class="btn" type="button" data-nav="leaderboard">返回排名</button></div>
      </header>
      <section class="skeleton-stack"><div class="skeleton-row"></div><div class="skeleton-row"></div></section>
    `;
  }
  if (!user) {
    return `
      <header class="page-head">
        <div class="page-head__title"><h1>选手主页</h1></div>
        <div class="page-head__actions"><button class="btn" type="button" data-nav="leaderboard">返回排名</button></div>
      </header>
      ${renderApiBanner(state.live.publicUserError)}
      ${renderStatePanel({
        title: "未找到该选手档案",
        description: "该账号不存在或已停用。",
        actionsHtml: `<button class="btn btn--primary" type="button" data-nav="leaderboard">查看排名</button>`,
      })}
    `;
  }

  const practiceScore = user.practice_score ?? 0;
  const breakdown = DIFF_ORDER.map((key) => ({ key, count: user.solved_by_difficulty?.[key] ?? 0 }));
  const maxBar = Math.max(...breakdown.map((b) => b.count), 1);
  const subs = user.recent_submissions || [];
  const tierInfo = user.contest_rating != null
    ? resolveContestTier(user.contest_rating, user.contest_tier_id, user.contest_tier)
    : null;
  const viewer = ctx.getViewer();
  const follow = state.live.publicUserFollow && state.live.publicUserFollow.account_id === user.user_id
    ? state.live.publicUserFollow
    : null;
  const canSocial = viewer.canSubmit && viewer.handle && viewer.handle !== user.user_id;

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>${renderUserLevel(user.display_name || user.user_id, practiceScore)}</h1>
        <p class="page-head__sub">@${escapeHtml(user.user_id)} · ${user.role === "teacher" ? "教师" : "学生"}${tierInfo ? ` · ${escapeHtml(tierInfo.name)} (${user.contest_rating})` : ""}${follow ? ` · 粉丝 ${follow.follower_count} · 关注 ${follow.following_count}` : ""}</p>
      </div>
      <div class="page-head__actions">
        ${
          canSocial
            ? `
          <button class="btn ${follow?.is_following ? "" : "btn--primary"}" type="button" data-toggle-follow="${escapeHtml(user.user_id)}" data-following="${follow?.is_following ? "1" : "0"}">${follow?.is_following ? "已关注" : "关注"}</button>
          <button class="btn" type="button" data-open-dm="${escapeHtml(user.user_id)}">发私信</button>
        `
            : ""
        }
        <button class="btn" type="button" data-nav="submissions">公开评测记录</button>
        <button class="btn" type="button" data-nav="leaderboard">返回排名</button>
      </div>
    </header>

    <section class="profile-band">
      <div class="tray">
        <div class="tray__head"><h2 class="tray__title">公开战绩概览</h2></div>
        <div class="tray__card">
          <div class="stat-strip">
            <div class="stat-cell">
              <span class="stat-cell__label">练习积分</span>
              <span class="stat-cell__value">${practiceScore}</span>
            </div>
            <div class="stat-cell">
              <span class="stat-cell__label">公开 AC</span>
              <span class="stat-cell__value">${user.public_solved ?? 0}</span>
            </div>
            <div class="stat-cell">
              <span class="stat-cell__label">比赛 Rating</span>
              <span class="stat-cell__value">${user.contest_rating != null ? user.contest_rating : "未定级"}</span>
            </div>
            <div class="stat-cell">
              <span class="stat-cell__label">已结算场次</span>
              <span class="stat-cell__value">${user.contests_rated ?? 0}</span>
            </div>
          </div>
          ${renderActivityHeatmapHtml(user.activity_days)}
        </div>
      </div>

      <div class="tray">
        <div class="tray__head"><h2 class="tray__title">难度通过与积分分布</h2></div>
        <div class="tray__card">
          <div class="diff-bars">
            ${breakdown
              .map((b) => {
                const d = DIFFICULTIES[b.key];
                const pct = Math.round((b.count / maxBar) * 100);
                const pts = b.count * d.points;
                return `
                  <div class="diff-bar-row ${d.cls}">
                    ${renderDifficultyBadge(b.key)}
                    <div class="diff-bar-row__track">
                      <div class="diff-bar-row__fill" style="width: ${pct}%;"></div>
                    </div>
                    <span class="num cell-code diff-bar-row__val">${b.count} 题${pts > 0 ? ` · +${pts}` : ""}</span>
                  </div>
                `;
              })
              .join("")}
          </div>
        </div>
      </div>
    </section>

    ${
      viewer.canSubmit && state.live.growthPortfolio && state.live.growthPortfolio.profile?.account_id === user.user_id
        ? `<section data-print-target="portfolio" style="margin-bottom: var(--space-md);">${renderGrowthPortfolioHtml(state.live.growthPortfolio, state.live.growthPortfolioLoading)}</section>`
        : ""
    }

    <section aria-label="近期公开提交">
      <h2 style="margin-bottom: var(--space-sm);">近期公开提交 (${subs.length})</h2>
      <div class="table-wrap">
        <table class="data-table">
          <thead>
            <tr>
              <th>提交</th>
              <th>题目</th>
              <th>判定</th>
              <th class="num">得分</th>
              <th class="num hide-sm">耗时 / 内存</th>
              <th class="hide-sm">语言</th>
              <th class="num hide-sm">时间</th>
            </tr>
          </thead>
          <tbody>
            ${
              subs.length === 0
                ? `<tr><td colspan="7">暂无公开练习提交。</td></tr>`
                : subs
                    .map((e) => {
                      const vCode = e.state === "queued"
                        ? "QUEUED"
                        : e.state === "running"
                        ? "RUNNING"
                        : API.mapBackendVerdict(e.result, e.score_basis_points);
                      const scoreVal = API.formatBasisPoints(e.score_basis_points);
                      const ms = formatJudgeTime(e);
                      const kb = e.peak_memory_bytes != null ? ` · ${Math.round(e.peak_memory_bytes / 1024)} KiB` : "";
                      return `
                        <tr>
                          <td class="cell-code">${escapeHtml(e.submission_id)}</td>
                          <td>
                            <a class="problem-link" href="${safeHref(`#view=ide&problem=${encodeURIComponent(e.problem_id)}`)}" data-open-problem="${escapeHtml(e.problem_id)}" data-context="public">
                              <span class="cell-code">${escapeHtml(e.problem_id)}</span>
                              ${e.problem_title && e.problem_title !== e.problem_id ? `<span class="problem-title-sub">${escapeHtml(e.problem_title)}</span>` : ""}
                            </a>
                          </td>
                          <td>${renderVerdictBadge(vCode)}</td>
                          <td class="num cell-code">${scoreVal !== null ? scoreVal : "—"}</td>
                          <td class="num cell-code hide-sm">${ms}${kb}</td>
                          <td class="hide-sm">${escapeHtml(formatLangLabel(e.language))}</td>
                          <td class="num cell-code hide-sm">${escapeHtml(API.formatUnixTime(e.received_at, { includeYear: false }))}</td>
                        </tr>
                      `;
                    })
                    .join("")
            }
          </tbody>
        </table>
      </div>
    </section>
  `;
}

export function renderTracksView(state, ctx) {
  const viewer = ctx.getViewer();
  const tracks = state.live.tracks || [];
  const active = state.live.activeTrackDetail;
  const f = state.trackForm || { open: false, trackId: "", title: "", description: "", band: "general", isOfficial: false, stagesText: "", busy: false, error: null };
  const bandLabel = {
    general: "综合训练",
    beginner: "入门筑基",
    intermediate: "进阶突破",
    advanced: "提高冲刺",
    competition: "竞赛专项",
  };

  return `
    <div class="page-head">
      <div class="page-head__title">
        <h1>官方题单与训练营</h1>
        <p class="page-head__sub">按阶段循序解锁专题训练，实时追踪个人通过进度。</p>
      </div>
      <div class="page-head__actions">
        ${
          viewer.isTeacher
            ? `<button class="btn btn--primary btn--sm" type="button" data-action="toggle-track-composer">${f.open ? "收起编辑器" : "+ 新建训练营"}</button>`
            : ""
        }
      </div>
    </div>

    ${renderApiBanner(state.live.tracksError)}

    ${
      viewer.isTeacher && f.open
        ? `
      <section class="form-section" aria-label="创建或编辑训练营" style="margin-bottom: var(--space-lg);">
        <div class="tray__head"><h2 class="tray__title">创建 / 更新训练营</h2></div>
        <div class="form-section__card">
          ${renderApiBanner(f.error)}
          <form id="form-upsert-track" class="form-stack" novalidate>
            <div class="form-grid">
              <div class="form-field">
                <label for="tr-slug">训练营标识（英文/数字/-/_）</label>
                <input id="tr-slug" class="field-input" type="text" name="track_id" value="${escapeHtml(f.trackId)}" placeholder="如 intro-dp-2026" required>
              </div>
              <div class="form-field">
                <label for="tr-title">训练营标题</label>
                <input id="tr-title" class="field-input" type="text" name="title" value="${escapeHtml(f.title)}" placeholder="如 动态规划入门到进阶" required>
              </div>
              <div class="form-field">
                <label for="tr-band">难度定位</label>
                <select id="tr-band" class="field-select" name="difficulty_band">
                  <option value="beginner" ${f.band === "beginner" ? "selected" : ""}>入门筑基</option>
                  <option value="intermediate" ${f.band === "intermediate" ? "selected" : ""}>进阶突破</option>
                  <option value="advanced" ${f.band === "advanced" ? "selected" : ""}>提高冲刺</option>
                  <option value="competition" ${f.band === "competition" ? "selected" : ""}>竞赛专项</option>
                  <option value="general" ${f.band === "general" ? "selected" : ""}>综合训练</option>
                </select>
              </div>
              <div class="form-field">
                <label>属性</label>
                <label class="check-row"><input type="checkbox" name="is_official" ${f.isOfficial ? "checked" : ""}><span>标记为官方训练营（仅站级运维生效）</span></label>
              </div>
              <div class="form-field form-field--full">
                <label for="tr-desc">简介（选填）</label>
                <input id="tr-desc" class="field-input" type="text" name="description" value="${escapeHtml(f.description)}" placeholder="简明说明本训练营覆盖的知识脉络与通关目标">
              </div>
              <div class="form-field form-field--full">
                <label for="tr-stages">阶段配置（每行一个阶段：<code>阶段名 | 需通过题数 | 题号1, 题号2, ...</code>）</label>
                <textarea id="tr-stages" class="field-textarea field-textarea--mono" rows="4" name="stages_text" placeholder="第一关：线性模拟 | 1 | P1001, P1002&#10;第二关：排序与贪心 | 1 | P9111">${escapeHtml(f.stagesText)}</textarea>
              </div>
            </div>
            <div class="form-actions" style="margin-top: 0;">
              <button class="btn btn--primary btn--sm" type="submit" ${f.busy ? "disabled" : ""}>${f.busy ? "保存中…" : "保存训练营"}</button>
            </div>
          </form>
        </div>
      </section>
    `
        : ""
    }

    <div class="hw-workspace">
      <aside class="hw-sidebar" aria-label="训练营列表">
        <div class="hw-sidebar__head"><span>全部训练营 (${tracks.length})</span></div>
        <div class="hw-sidebar__list">
          ${
            state.live.tracksLoading && tracks.length === 0
              ? `<div class="skeleton-stack"><div class="skeleton-row"></div></div>`
              : tracks.length === 0
              ? `<p class="page-head__sub" style="padding: 12px;">暂无训练营。</p>`
              : tracks
                  .map((t) => {
                    const pct = t.problem_count > 0 ? Math.round((t.solved_count / t.problem_count) * 100) : 0;
                    const isActive = active?.track_id === t.track_id;
                    return `
                    <button class="hw-nav-item ${isActive ? "is-active" : ""}" type="button" data-open-track="${escapeHtml(t.track_id)}">
                      <div class="hw-nav-item__top">
                        <strong class="hw-nav-item__title">${escapeHtml(t.title)}</strong>
                        ${t.is_official ? `<span class="rule-badge verdict--ac">官方</span>` : `<span class="rule-badge verdict--none">${escapeHtml(bandLabel[t.difficulty_band] || t.difficulty_band)}</span>`}
                      </div>
                      <div class="hw-nav-item__meta">
                        <span>${t.stage_count} 关 · ${t.solved_count}/${t.problem_count} 题 (${pct}%)</span>
                      </div>
                    </button>
                  `;
                  })
                  .join("")
          }
        </div>
      </aside>

      <div class="hw-detail" aria-label="训练营关卡详情">
        ${
          !active
            ? renderStatePanel({
                title: tracks.length === 0 ? "暂无训练营" : "请选择训练营",
                description: viewer.isTeacher ? "点击右上角「+ 新建训练营」编排阶段式题单。" : "从左侧选择训练营开始闯关练习。",
              })
            : (() => {
                const totalPct = active.total_problems > 0 ? Math.round((active.solved_problems / active.total_problems) * 100) : 0;
                const canDelete = viewer.isTeacher && (active.author_id === viewer.handle || state.live.viewer?.is_site_operator);
                return `
                  <section class="home-panel">
                    <div class="home-panel__head">
                      <div>
                        <div style="display: inline-flex; gap: 6px; align-items: center; flex-wrap: wrap;">
                          <h2 class="home-panel__title" style="margin: 0;">${escapeHtml(active.title)}</h2>
                          ${active.is_official ? `<span class="rule-badge verdict--ac">官方训练营</span>` : ""}
                          <span class="rule-badge verdict--none">${escapeHtml(bandLabel[active.difficulty_band] || active.difficulty_band)}</span>
                        </div>
                        ${active.description ? `<p class="page-head__sub" style="margin-top: 4px;">${escapeHtml(active.description)}</p>` : ""}
                      </div>
                      <div style="display: inline-flex; gap: 8px; align-items: center;">
                        <span class="cell-code">总进度 ${active.solved_problems}/${active.total_problems} (${totalPct}%)</span>
                        ${canDelete ? `<button class="btn btn--quiet btn--sm" type="button" data-delete-track="${escapeHtml(active.track_id)}">删除</button>` : ""}
                      </div>
                    </div>
                    <div class="home-panel__body">
                      <div class="clar-stack">
                        ${(active.stages || [])
                          .map((st) => {
                            const badgeCls = st.completed ? "verdict--ac" : st.unlocked ? "verdict--partial" : "verdict--none";
                            const badgeTxt = st.completed ? "已通关" : st.unlocked ? "进行中" : "待解锁";
                            return `
                            <article class="clar-card" style="${st.unlocked ? "" : "opacity: 0.65;"}">
                              <div class="clar-card__head">
                                <div style="display: inline-flex; gap: 8px; align-items: center; flex-wrap: wrap;">
                                  <span class="cell-code">阶段 ${st.position}</span>
                                  <strong>${escapeHtml(st.title)}</strong>
                                  <span class="rule-badge ${badgeCls}">${badgeTxt}</span>
                                </div>
                                <span class="cell-code">通过 ${st.solved_count} / ${st.total_count}（通关门槛 ${st.required_pass_count} 题）</span>
                              </div>
                              ${st.description ? `<p class="page-head__sub" style="margin: 4px 0 8px;">${escapeHtml(st.description)}</p>` : ""}
                              <div class="table-wrap" style="margin-top: 8px;">
                                <table class="data-table">
                                  <thead><tr><th>状态</th><th>题号</th><th>题目</th><th>难度</th><th class="num">操作</th></tr></thead>
                                  <tbody>
                                    ${(st.problems || [])
                                      .map(
                                        (p) => `
                                      <tr>
                                        <td><span class="rule-badge ${p.solved ? "verdict--ac" : "verdict--none"}">${p.solved ? "已通过" : "未通过"}</span></td>
                                        <td class="cell-code">${escapeHtml(p.problem_id)}</td>
                                        <td>${escapeHtml(p.title)}</td>
                                        <td>${renderDifficultyBadge(p.difficulty)}</td>
                                        <td class="num">
                                          ${
                                            st.unlocked
                                              ? `<button class="btn btn--sm ${p.solved ? "btn--quiet" : "btn--primary"}" type="button" data-open-problem="${escapeHtml(p.problem_id)}" data-context="public">${p.solved ? "重做" : "去挑战"}</button>`
                                              : `<span class="page-head__sub">需先通关上一阶段</span>`
                                          }
                                        </td>
                                      </tr>
                                    `
                                      )
                                      .join("")}
                                  </tbody>
                                </table>
                              </div>
                            </article>
                          `;
                          })
                          .join("")}
                      </div>
                    </div>
                  </section>
                `;
              })()
        }
      </div>
    </div>
  `;
}
