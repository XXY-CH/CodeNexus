// Phase C (C1–C5): Unified Notifications, Direct Messages, Study Groups,
// Following Activity Feed, and Teacher Content Moderation Views (100% Live Data)
import * as API from "./api.js";
import { escapeHtml, safeHref, renderApiBanner, renderStatePanel } from "./data.js";

function renderNotificationsTab(state) {
  const data = state.live.notifications || { unread_count: 0, notifications: [] };
  const items = Array.isArray(data.notifications) ? data.notifications : [];
  const kindLabels = {
    code_annotation: "代码批注",
    revision_request: "作业订正",
    revision_review: "订正复核",
    extension_granted: "作业延期",
    appeal_resolved: "申诉结果",
    direct_message: "私信",
    announcement: "公告",
    group_join: "学习小组",
    follow: "新增关注",
    moderation: "内容审核",
  };

  return `
    <div class="tray__head" style="margin-bottom: var(--space-sm);">
      <h2 class="tray__title">通知列表 (${items.length})</h2>
      ${
        data.unread_count > 0
          ? `<button class="btn btn--sm" type="button" data-action="mark-all-notifs-read">全部标为已读</button>`
          : `<span class="page-head__sub">全部已读</span>`
      }
    </div>
    ${
      items.length === 0
        ? renderStatePanel({
            title: "暂无通知消息",
            description: "收到教师批注、订正要求、延期通知、申诉结果、班级公告或私信时，将自动汇总于此。",
          })
        : `
      <div class="wb-list">
        ${items
          .map((n) => {
            const unread = n.read_at === null || n.read_at === undefined;
            return `
            <article class="wb-card ${unread ? "notif-card--unread" : ""}">
              <div class="wb-card__inner">
                <div class="wb-card__head">
                  <div class="learner-cell-meta">
                    <span class="tier-badge tier-badge--standard">${escapeHtml(kindLabels[n.kind] || n.kind)}</span>
                    <strong>${escapeHtml(n.title)}</strong>
                    ${unread ? `<span class="wf-badge wf-badge--appeal">未读</span>` : ""}
                  </div>
                  <div class="learner-cell-meta">
                    <span class="cell-code page-head__sub">${escapeHtml(API.formatUnixTime(n.created_at, { includeYear: false }))}</span>
                    ${
                      n.link_hash
                        ? `<a class="btn btn--quiet btn--sm" href="${safeHref(n.link_hash)}" data-open-notif-id="${n.id}">查看</a>`
                        : ""
                    }
                    ${
                      unread
                        ? `<button class="btn btn--quiet btn--sm" type="button" data-mark-notif-read="${n.id}">标为已读</button>`
                        : ""
                    }
                  </div>
                </div>
                ${n.body ? `<p class="page-head__sub" style="margin: 0; white-space: pre-wrap;">${escapeHtml(n.body)}</p>` : ""}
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

function renderMessagesTab(state) {
  const dm = state.live.directMessages || { unread_messages: 0, peers: [], messages: [] };
  const peers = Array.isArray(dm.peers) ? dm.peers : [];
  const messages = Array.isArray(dm.messages) ? dm.messages : [];
  const activePeer = state.dmPeer || peers[0]?.peer_id || "";
  const me = state.live.viewer?.id || "";

  return `
    ${renderApiBanner(state.live.dmError)}
    <div class="split-panel-layout">
      <aside class="split-panel-side" aria-label="私信联系人">
        <div class="tray__head"><h2 class="tray__title">会话列表</h2></div>
        <div class="split-panel-side__inner">
          <form id="form-dm-start-peer" class="wf-inline-form" style="margin-bottom: 10px;" novalidate>
            <div class="wf-inline-row">
              <input id="dm-new-peer" class="field-input" type="text" value="${escapeHtml(state.dmNewPeer || "")}" placeholder="输入对方账号发起私信">
              <button class="btn btn--sm" type="submit">对话</button>
            </div>
          </form>
          ${
            peers.length === 0
              ? `<p class="page-head__sub">暂无私信对话。</p>`
              : `
            <div class="list-nav">
              ${peers
                .map(
                  (p) => `
                <button class="list-nav-item" type="button" data-select-dm-peer="${escapeHtml(p.peer_id)}" aria-current="${activePeer === p.peer_id ? "true" : "false"}">
                  <span style="min-width: 0; overflow: hidden; text-overflow: ellipsis;">${escapeHtml(p.display_name || p.peer_id)}</span>
                  ${p.unread_count > 0 ? `<span class="tab__count">${p.unread_count}</span>` : ""}
                </button>
              `
                )
                .join("")}
            </div>
          `
          }
        </div>
      </aside>

      <section class="split-panel-main" aria-label="私信对话内容">
        ${
          !activePeer
            ? renderStatePanel({ title: "选择或发起私信会话", description: "在左侧输入对方账号，或在选手公开主页点击「发私信」。" })
            : `
          <div class="tray">
            <div class="tray__head">
              <h2 class="tray__title">@${escapeHtml(activePeer)}</h2>
              <button class="btn btn--quiet btn--sm" type="button" data-open-user="${escapeHtml(activePeer)}">查看主页</button>
            </div>
            <div class="tray__card">
              <div class="dm-thread">
                ${
                  messages.length === 0
                    ? `<p class="page-head__sub">暂无消息记录，发送第一条私信吧。</p>`
                    : messages
                        .map((m) => {
                          const mine = m.sender_id === me;
                          return `
                          <div class="dm-bubble ${mine ? "dm-bubble--mine" : ""}">
                            <div class="dm-bubble__body">${escapeHtml(m.body)}</div>
                            <div class="dm-bubble__meta">${escapeHtml(m.sender_id)} · ${escapeHtml(API.formatUnixTime(m.created_at, { includeYear: false }))}</div>
                          </div>
                        `;
                        })
                        .join("")
                }
              </div>
              <form id="form-send-dm" class="wf-inline-form" style="margin-top: 12px;" data-dm-peer="${escapeHtml(activePeer)}" novalidate>
                <textarea id="dm-body-input" class="field-input" rows="2" placeholder="输入私信内容…" required>${escapeHtml(state.dmDraft || "")}</textarea>
                <div class="wf-inline-row" style="justify-content: flex-end;">
                  <button class="btn btn--primary btn--sm" type="submit" ${state.live.dmBusy ? "disabled" : ""}>${state.live.dmBusy ? "发送中…" : "发送私信"}</button>
                </div>
              </form>
            </div>
          </div>
        `
        }
      </section>
    </div>
  `;
}

function renderGroupsTab(state) {
  const groups = Array.isArray(state.live.studyGroups) ? state.live.studyGroups : [];
  const detail = state.live.activeGroupDetail;
  const activeId = state.activeGroupId || groups[0]?.group_id || "";
  const gf = state.groupForm;

  return `
    ${renderApiBanner(state.live.groupsError)}
    ${state.live.groupsNotice ? renderApiBanner(state.live.groupsNotice, "ok") : ""}
    <div class="split-panel-layout">
      <aside class="split-panel-side" aria-label="我的学习小组">
        <div class="tray__head"><h2 class="tray__title">学习小组 (${groups.length})</h2></div>
        <div class="split-panel-side__inner">
          ${
            groups.length === 0
              ? `<p class="page-head__sub">尚未加入任何学习小组。</p>`
              : `
            <div class="list-nav" style="margin-bottom: 12px;">
              ${groups
                .map(
                  (g) => `
                <button class="list-nav-item" type="button" data-select-group="${escapeHtml(g.group_id)}" aria-current="${activeId === g.group_id ? "true" : "false"}">
                  <span>${escapeHtml(g.name)}</span>
                  <span class="list-nav-item__count">${g.member_count}</span>
                </button>
              `
                )
                .join("")}
            </div>
          `
          }

          <form id="form-join-group" class="wf-inline-form" style="padding-top: 10px; border-top: 1px solid var(--color-rule);" novalidate>
            <label for="grp-join-code" style="font-size: var(--text-xs); font-weight: 600;">通过邀请码加入</label>
            <div class="wf-inline-row">
              <input id="grp-join-code" class="field-input" type="text" value="${escapeHtml(gf.inviteCode)}" placeholder="如 GRP-XXXXXXXX">
              <button class="btn btn--sm" type="submit" ${gf.busy ? "disabled" : ""}>加入</button>
            </div>
          </form>

          <form id="form-create-group" class="wf-inline-form" style="margin-top: 12px; padding-top: 10px; border-top: 1px solid var(--color-rule);" novalidate>
            <label for="grp-name" style="font-size: var(--text-xs); font-weight: 600;">新建学习小组</label>
            <input id="grp-name" class="field-input" type="text" value="${escapeHtml(gf.name)}" placeholder="小组名称（如 蓝桥杯冲刺队）" required>
            <input id="grp-desc" class="field-input" type="text" value="${escapeHtml(gf.description)}" placeholder="简介（可选）">
            <button class="btn btn--primary btn--sm" type="submit" ${gf.busy ? "disabled" : ""}>创建小组</button>
          </form>
        </div>
      </aside>

      <section class="split-panel-main" aria-label="学习小组详情">
        ${
          !detail
            ? renderStatePanel({ title: "选择或创建学习小组", description: "通过邀请码加入同学的小组，共享训练题单并查看小组打卡排行。" })
            : `
          <div class="tray" style="margin-bottom: var(--space-md);">
            <div class="tray__head">
              <div class="learner-cell-meta">
                <h2 class="tray__title">${escapeHtml(detail.group.name)}</h2>
                <button class="copy-id-btn" type="button" data-copy-text="${escapeHtml(detail.group.invite_code)}" title="点击复制：${escapeHtml(detail.group.invite_code)}">邀请码 ${escapeHtml(detail.group.invite_code)}</button>
              </div>
              <button class="btn btn--quiet btn--sm" type="button" data-action="leave-group" data-group-id="${escapeHtml(detail.group.group_id)}">退出小组</button>
            </div>
            <div class="tray__card">
              ${detail.group.description ? `<p class="page-head__sub" style="margin-bottom: 10px;">${escapeHtml(detail.group.description)}</p>` : ""}
              <h3 style="margin-bottom: 8px;">小组打卡排行 (${detail.members.length} 人 · 共享题单共 ${detail.total_list_problems} 题)</h3>
              <div class="table-wrap">
                <table class="data-table">
                  <thead>
                    <tr>
                      <th>成员</th>
                      <th>角色</th>
                      <th class="num">题单打卡</th>
                      <th class="num">公开 AC</th>
                      <th class="num">练习积分</th>
                    </tr>
                  </thead>
                  <tbody>
                    ${detail.members
                      .map(
                        (m) => `
                      <tr>
                        <td><button class="user-link" type="button" data-open-user="${escapeHtml(m.account_id)}">${escapeHtml(m.display_name || m.account_id)}</button></td>
                        <td><span class="tier-badge tier-badge--standard">${escapeHtml(m.role === "owner" ? "组长" : "成员")}</span></td>
                        <td class="num cell-code">${m.list_solved} / ${detail.total_list_problems}</td>
                        <td class="num cell-code">${m.public_solved}</td>
                        <td class="num cell-code">${m.practice_score}</td>
                      </tr>
                    `
                      )
                      .join("")}
                  </tbody>
                </table>
              </div>
            </div>
          </div>

          <div class="tray">
            <div class="tray__head"><h2 class="tray__title">小组共享题单 (${detail.lists.length})</h2></div>
            <div class="tray__card">
              <form id="form-create-group-list" class="wf-inline-form" style="margin-bottom: 12px;" data-group-id="${escapeHtml(detail.group.group_id)}" novalidate>
                <div class="wf-inline-row">
                  <input class="field-input" type="text" name="title" placeholder="题单标题（如 周末热身赛）" required>
                  <input class="field-input" type="text" name="problem_ids" placeholder="题号，逗号分隔（如 P1001, P1002）" required>
                  <button class="btn btn--primary btn--sm" type="submit" ${gf.busy ? "disabled" : ""}>添加题单</button>
                </div>
              </form>
              ${
                detail.lists.length === 0
                  ? `<p class="page-head__sub">暂无共享题单。</p>`
                  : `
                <div class="wb-list">
                  ${detail.lists
                    .map(
                      (l) => `
                    <div class="wb-card">
                      <div class="wb-card__inner">
                        <div class="wb-card__head">
                          <strong>${escapeHtml(l.title)}</strong>
                          <div class="learner-cell-meta">
                            <span class="page-head__sub">by ${escapeHtml(l.created_by)}</span>
                            <button class="btn btn--quiet btn--sm" type="button" data-delete-group-list="${l.id}" data-group-id="${escapeHtml(detail.group.group_id)}">删除</button>
                          </div>
                        </div>
                        <div class="learner-cell-meta">
                          ${(l.problem_ids || [])
                            .map(
                              (pid) =>
                                `<a class="btn btn--quiet btn--sm cell-code" href="${safeHref(`#view=ide&problem=${encodeURIComponent(pid)}`)}" data-open-problem="${escapeHtml(pid)}" data-context="public">${escapeHtml(pid)}</a>`
                            )
                            .join("")}
                        </div>
                      </div>
                    </div>
                  `
                    )
                    .join("")}
                </div>
              `
              }
            </div>
          </div>
        `
        }
      </section>
    </div>
  `;
}

function renderFollowingFeedTab(state) {
  const following = Array.isArray(state.live.followingUsers) ? state.live.followingUsers : [];
  const items = Array.isArray(state.live.followingFeed) ? state.live.followingFeed : [];
  const kindBadge = {
    public_ac: ["verdict--ac", "公开 AC"],
    editorial: ["verdict--partial", "题解"],
    discussion: ["verdict--none", "讨论"],
    contest_rating: ["verdict--upsolve", "竞赛"],
  };

  return `
    <div class="tray" style="margin-bottom: var(--space-md);">
      <div class="tray__head"><h2 class="tray__title">我关注的用户 (${following.length})</h2></div>
      <div class="tray__card">
        ${
          following.length === 0
            ? `<p class="page-head__sub">尚未关注其他用户，可在排名榜或选手公开主页点击「关注」。</p>`
            : `
          <div class="learner-cell-meta">
            ${following
              .map(
                (u) => `
              <span class="tier-badge tier-badge--standard" style="gap: 6px;">
                <button class="user-link" type="button" data-open-user="${escapeHtml(u.account_id)}">${escapeHtml(u.display_name || u.account_id)}</button>
                <button class="btn btn--quiet btn--sm" type="button" style="padding: 0 4px; min-height: 18px;" data-unfollow-user="${escapeHtml(u.account_id)}" title="取消关注">×</button>
              </span>
            `
              )
              .join("")}
          </div>
        `
        }
      </div>
    </div>

    <div class="tray__head" style="margin-bottom: var(--space-sm);"><h2 class="tray__title">关注动态</h2></div>
    ${
      items.length === 0
        ? renderStatePanel({
            title: "暂无关注动态",
            description: "你关注的同学通过公开题、发布题解或完成正式比赛后，将按时间顺序展示于此（严格不泄露私密作业与封榜赛况）。",
          })
        : `
      <div class="wb-list">
        ${items
          .map((it) => {
            const [cls, label] = kindBadge[it.kind] || ["verdict--none", it.kind];
            return `
            <article class="wb-card">
              <div class="wb-card__inner">
                <div class="wb-card__head">
                  <div class="learner-cell-meta">
                    <button class="user-link" type="button" data-open-user="${escapeHtml(it.actor_id)}"><strong>${escapeHtml(it.actor_name || it.actor_id)}</strong></button>
                    <span class="rule-badge ${cls}">${escapeHtml(label)}</span>
                    <span>${escapeHtml(it.title)}</span>
                  </div>
                  <div class="learner-cell-meta">
                    ${it.detail ? `<span class="cell-code page-head__sub">${escapeHtml(it.detail)}</span>` : ""}
                    <span class="cell-code page-head__sub">${escapeHtml(API.formatUnixTime(it.created_at, { includeYear: false }))}</span>
                    ${it.link_hash ? `<a class="btn btn--quiet btn--sm" href="${safeHref(it.link_hash)}">查看</a>` : ""}
                  </div>
                </div>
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

function renderModerationTab(state) {
  const reports = Array.isArray(state.live.moderationReports) ? state.live.moderationReports : [];
  const filter = state.moderationFilter || "open";
  return `
    ${renderApiBanner(state.live.moderationError)}
    ${state.live.moderationNotice ? renderApiBanner(state.live.moderationNotice, "ok") : ""}
    <div class="filter-bar" style="margin-bottom: var(--space-md);">
      ${[
        ["open", "待处理举报"],
        ["all", "全部记录"],
        ["hidden", "已隐藏"],
        ["dismissed", "已驳回"],
      ]
        .map(
          ([k, label]) =>
            `<button class="diff-chip" type="button" aria-pressed="${filter === k}" data-mod-filter="${k}">${label}</button>`
        )
        .join("")}
    </div>
    ${
      reports.length === 0
        ? renderStatePanel({ title: "暂无待处理的内容举报", description: "讨论区有用户举报违规或剧透内容时，将进入此审核队列。" })
        : `
      <div class="appeals-stack">
        ${reports
          .map((r) => {
            const badge =
              r.status === "open"
                ? `<span class="wf-badge wf-badge--appeal">待处理</span>`
                : r.status === "hidden"
                ? `<span class="wf-badge wf-badge--rejected">已隐藏</span>`
                : `<span class="wf-badge wf-badge--approved">已驳回</span>`;
            return `
            <article class="appeal-card">
              <div class="appeal-card__inner">
                <div class="appeal-card__head">
                  <div class="learner-cell-meta">
                    ${badge}
                    <strong>#${r.id} · ${escapeHtml(r.target_problem_id || "讨论")}</strong>
                    <span class="page-head__sub">举报人 ${escapeHtml(r.reporter_id)} · 作者 ${escapeHtml(r.target_author_id || "—")}</span>
                  </div>
                  <span class="cell-code page-head__sub">${escapeHtml(API.formatUnixTime(r.created_at, { includeSeconds: true }))}</span>
                </div>
                <p class="appeal-card__reason"><strong>举报理由</strong>：${escapeHtml(r.reason)}</p>
                ${
                  r.target_title || r.target_body
                    ? `<div class="appeal-card__reply"><strong>${escapeHtml(r.target_title || "")}</strong><div style="margin-top: 4px; white-space: pre-wrap;">${escapeHtml(String(r.target_body || "").slice(0, 320))}</div></div>`
                    : ""
                }
                ${
                  r.status === "open"
                    ? `
                  <form class="wf-inline-form" data-resolve-report-form="${r.id}" novalidate>
                    <div class="wf-inline-row">
                      <select class="field-select" name="action" aria-label="审核处理">
                        <option value="hide">隐藏该讨论内容</option>
                        <option value="dismiss">驳回举报（保留内容）</option>
                      </select>
                      <input class="field-input" type="text" name="note" placeholder="审核备注（可选）">
                      <button class="btn btn--primary btn--sm" type="submit" ${state.live.moderationBusy ? "disabled" : ""}>确认处理</button>
                    </div>
                  </form>
                `
                    : `<div class="page-head__sub">审核人 ${escapeHtml(r.handled_by || "—")}${r.action_taken ? ` · ${escapeHtml(r.action_taken)}` : ""}</div>`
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

export function renderCommunityView(state, ctx) {
  const viewer = ctx.getViewer();
  if (!viewer.canSubmit) {
    return `
      <header class="page-head"><div class="page-head__title"><h1>社区协作</h1></div></header>
      ${renderStatePanel({
        title: "登录后使用社区协作",
        description: "请登录后查看消息中心、站内私信、学习小组与关注动态。",
        actionsHtml: `<button class="btn btn--primary" type="button" data-nav="auth">登录 / 注册</button>`,
      })}
    `;
  }

  const tab = state.communityTab || "notifications";
  const unreadNotifs = state.live.notifications?.unread_count || 0;
  const unreadDms = state.live.directMessages?.unread_messages || 0;
  const openReports = (state.live.moderationReports || []).filter((r) => r.status === "open").length;

  return `
    <header class="page-head">
      <div class="page-head__title">
        <h1>社区协作</h1>
        <p class="page-head__sub">统一消息中心、站内私信、学习小组打卡与关注动态</p>
      </div>
    </header>

    <div class="tablist" role="tablist" aria-label="社区协作子视图">
      <button class="tab" type="button" role="tab" aria-selected="${tab === "notifications"}" data-comm-tab="notifications">消息中心${unreadNotifs > 0 ? `<span class="tab__count">${unreadNotifs}</span>` : ""}</button>
      <button class="tab" type="button" role="tab" aria-selected="${tab === "messages"}" data-comm-tab="messages">私信${unreadDms > 0 ? `<span class="tab__count">${unreadDms}</span>` : ""}</button>
      <button class="tab" type="button" role="tab" aria-selected="${tab === "groups"}" data-comm-tab="groups">学习小组</button>
      <button class="tab" type="button" role="tab" aria-selected="${tab === "feed"}" data-comm-tab="feed">关注动态</button>
      ${
        viewer.isTeacher
          ? `<button class="tab" type="button" role="tab" aria-selected="${tab === "moderation"}" data-comm-tab="moderation">内容审核${openReports > 0 ? `<span class="tab__count">${openReports}</span>` : ""}</button>`
          : ""
      }
    </div>

    ${
      tab === "messages"
        ? renderMessagesTab(state)
        : tab === "groups"
        ? renderGroupsTab(state)
        : tab === "feed"
        ? renderFollowingFeedTab(state)
        : tab === "moderation" && viewer.isTeacher
        ? renderModerationTab(state)
        : renderNotificationsTab(state)
    }
  `;
}
