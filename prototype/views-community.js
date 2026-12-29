// Phase C (C1–C5): Modern Social Platform — Activity Plaza, Direct Messages,
// Study Clubs, Activity Inbox & Teacher Content Moderation (100% Live Backend Data)
import * as API from "./api.js";
import {
  ICONS,
  escapeHtml,
  safeHref,
  formatLangLabel,
  renderApiBanner,
  renderStatePanel,
  renderUserAvatar,
  formatRelativeTime,
} from "./data.js";

function buildSolvedProblemIdSet(state) {
  const solved = new Set();
  for (const p of state.live.problems || []) {
    if (p.status === "AC") solved.add(p.id);
  }
  for (const s of state.live.submissions || []) {
    if (s.verdict === "AC" && (s.rawContext === "public" || !s.rawContext)) {
      solved.add(s.problemId);
    }
  }
  return solved;
}

function buildFollowingIdSet(state) {
  const set = new Set();
  for (const u of state.live.followingUsers || []) {
    if (u?.account_id) set.add(u.account_id);
  }
  return set;
}

function buildSuggestedPeers(state, me, followingSet) {
  const seen = new Set([me]);
  const peers = [];
  const pushPeer = (id, displayName, meta) => {
    const cleanId = String(id || "").trim();
    if (!cleanId || seen.has(cleanId)) return;
    seen.add(cleanId);
    peers.push({
      account_id: cleanId,
      display_name: displayName || cleanId,
      score: meta?.score ?? null,
      solved: meta?.solved ?? null,
      hint: meta?.hint || "",
      following: followingSet.has(cleanId),
    });
  };

  for (const r of state.live.rankings || []) {
    const id = r.learner_id || r.account_id;
    if (!id) continue;
    pushPeer(id, r.display_name, {
      score: Number(r.practice_score ?? r.score ?? 0),
      solved: Number(r.public_solved ?? r.solved ?? 0),
    });
  }
  for (const item of state.live.recentFeed || []) {
    pushPeer(item.learner_id, item.display_name, { hint: "最近公开提交" });
  }
  for (const p of state.live.directMessages?.peers || []) {
    pushPeer(p.peer_id, p.display_name, { hint: "私信联系人" });
  }
  for (const it of state.live.followingFeed || []) {
    pushPeer(it.actor_id, it.actor_name, { hint: "社区动态" });
  }
  for (const m of state.live.studyGroupDetail?.members || []) {
    pushPeer(m.account_id, m.display_name, { hint: "小组成员" });
  }
  for (const posts of Object.values(state.live.discussionsByProblem || {})) {
    for (const post of posts || []) {
      pushPeer(post.author_id, post.author_name, { hint: "讨论区作者" });
    }
  }
  for (const u of state.live.followingUsers || []) {
    pushPeer(u.account_id, u.display_name, { hint: "正在关注" });
  }

  // Surface unfollowed peers first so discovery feels fresh
  peers.sort((a, b) => Number(a.following) - Number(b.following));
  return peers.slice(0, 6);
}

function renderSocialRightRail(state, viewer, followingSet) {
  const me = viewer.handle;
  const following = Array.isArray(state.live.followingUsers) ? state.live.followingUsers : [];
  const groups = Array.isArray(state.live.studyGroups) ? state.live.studyGroups : [];
  const unreadNotifs = state.live.notifications?.unread_count || 0;
  const suggested = buildSuggestedPeers(state, me, followingSet);

  return `
    <aside class="social-rail" aria-label="社区发现与个人名片">
      <section class="social-card">
        <div class="social-card__inner">
          <div class="social-me-head">
            ${renderUserAvatar(me, viewer.username, "lg")}
            <div class="social-me-head__meta">
              <strong class="social-me-head__name">${escapeHtml(viewer.username)}</strong>
              <span class="social-me-head__handle">@${escapeHtml(me)}</span>
            </div>
          </div>
          <div class="social-me-stats">
            <button class="social-me-stat" type="button" data-comm-tab="feed" data-feed-scope="following">
              <strong>${following.length}</strong>
              <span>正在关注</span>
            </button>
            <button class="social-me-stat" type="button" data-comm-tab="groups">
              <strong>${groups.length}</strong>
              <span>学习小组</span>
            </button>
            <button class="social-me-stat" type="button" data-comm-tab="notifications">
              <strong>${unreadNotifs}</strong>
              <span>未读通知</span>
            </button>
          </div>
          <div class="social-me-actions">
            <button class="btn btn--sm" type="button" data-open-user="${escapeHtml(me)}">公开名片</button>
            <button class="btn btn--quiet btn--sm" type="button" data-open-profile-tab="portfolio">成长档案</button>
          </div>
        </div>
      </section>

      <section class="social-card" aria-label="发现同学">
        <div class="social-card__head">
          <h2 class="social-card__title">发现同学</h2>
          <button class="home-link" type="button" data-nav="leaderboard">更多</button>
        </div>
        <div class="social-card__inner social-card__inner--list">
          <form id="form-social-follow" class="social-follow-form" aria-label="按账号关注同学" novalidate>
            <input id="social-follow-input" class="field-input" type="text" value="${escapeHtml(state.socialFollowInput || "")}" placeholder="输入 @账号 关注…">
            <button class="btn btn--sm" type="submit">关注</button>
          </form>
          ${
            suggested.length === 0
              ? `<p class="page-head__sub" style="padding: 8px 10px;">完成公开练习后，活跃同学将自动推荐于此。</p>`
              : suggested
                  .map(
                    (p) => `
                  <div class="social-peer-row">
                    <button class="social-peer-row__main" type="button" data-open-user="${escapeHtml(p.account_id)}">
                      ${renderUserAvatar(p.account_id, p.display_name, "sm")}
                      <span class="social-peer-row__info">
                        <strong>${escapeHtml(p.display_name)}</strong>
                        <span>${p.score !== null ? `${p.score} 分 · ${p.solved} AC` : p.hint ? `@${escapeHtml(p.account_id)} · ${escapeHtml(p.hint)}` : `@${escapeHtml(p.account_id)}`}</span>
                      </span>
                    </button>
                    <button
                      class="btn btn--sm ${p.following ? "btn--quiet" : "btn--primary"}"
                      type="button"
                      data-quick-follow="${escapeHtml(p.account_id)}"
                      data-following="${p.following ? "1" : "0"}"
                    >${p.following ? "已关注" : "关注"}</button>
                  </div>
                `
                  )
                  .join("")
          }
        </div>
      </section>

      <section class="social-card" aria-label="我的学习小组">
        <div class="social-card__head">
          <h2 class="social-card__title">我的学习小组</h2>
          <button class="home-link" type="button" data-comm-tab="groups">全部</button>
        </div>
        <div class="social-card__inner social-card__inner--list">
          ${
            groups.length === 0
              ? `
            <div style="padding: 8px 10px; display: flex; flex-direction: column; gap: 8px;">
              <p class="page-head__sub" style="margin: 0;">创建或加入学习小组，和同学同步刷题打卡。</p>
              <button class="btn btn--sm" type="button" data-comm-tab="groups">创建 / 加入小组</button>
            </div>
          `
              : groups
                  .slice(0, 4)
                  .map(
                    (g) => `
                  <button class="social-group-mini" type="button" data-open-group-from-rail="${escapeHtml(g.group_id)}">
                    ${renderUserAvatar(`grp:${g.group_id}`, g.name, "sm")}
                    <span class="social-group-mini__info">
                      <strong>${escapeHtml(g.name)}</strong>
                      <span>${g.member_count} 人 · ${g.list_count} 份题单</span>
                    </span>
                    ${ICONS.arrowRight}
                  </button>
                `
                  )
                  .join("")
          }
        </div>
      </section>
    </aside>
  `;
}

function renderSocialFeedTab(state, viewer) {
  const me = viewer.handle;
  const following = Array.isArray(state.live.followingUsers) ? state.live.followingUsers : [];
  const followingSet = buildFollowingIdSet(state);
  const rawFollowingItems = Array.isArray(state.live.followingFeed) ? state.live.followingFeed : [];
  const rawRecent = Array.isArray(state.live.recentFeed) ? state.live.recentFeed : [];
  const scope = state.communityFeedScope || "all";
  const kindFilter = state.communityFeedKind || "all";

  const kindMeta = {
    public_ac: { cls: "verdict--ac", label: "公开 AC", verb: "通过了一道公开题" },
    editorial: { cls: "verdict--partial", label: "题解", verb: "发布了一篇题解" },
    discussion: { cls: "verdict--none", label: "讨论", verb: "发起了题目讨论" },
    contest_rating: { cls: "verdict--upsolve", label: "竞赛", verb: "完成了正式竞赛" },
    public_attempt: { cls: "verdict--wa", label: "刷题动态", verb: "提交了公开练习" },
  };

  // Normalize following feed items + public pulse items into unified social posts
  const followingPosts = rawFollowingItems.map((it) => ({
    key: `f:${it.kind}:${it.actor_id}:${it.created_at}:${it.title}`,
    source: "following",
    kind: it.kind || "public_ac",
    actor_id: it.actor_id,
    actor_name: it.actor_name || it.actor_id,
    title: it.title,
    detail: it.detail || "",
    link_hash: it.link_hash || "",
    problem_id: "",
    created_at: it.created_at,
  }));

  const publicPosts = rawRecent.map((r) => {
    const verdict = API.mapBackendVerdict(r.result, r.score_basis_points);
    const isAc = verdict === "AC";
    return {
      key: `p:${r.submission_id || r.id || ""}:${r.learner_id}:${r.received_at}`,
      source: "public",
      kind: isAc ? "public_ac" : "public_attempt",
      actor_id: r.learner_id,
      actor_name: r.display_name || r.learner_id,
      title: `${r.problem_id}${r.problem_title ? ` · ${r.problem_title}` : ""}`,
      detail: `${formatLangLabel(r.language)}${r.score_basis_points != null ? ` · ${API.formatBasisPoints(r.score_basis_points)} 分` : ""}`,
      link_hash: `#view=ide&problem=${encodeURIComponent(r.problem_id)}`,
      problem_id: r.problem_id,
      created_at: r.received_at,
    };
  });

  let merged = [];
  if (scope === "following") {
    merged = followingPosts;
  } else if (scope === "public") {
    merged = publicPosts;
  } else {
    // Merge following + public pulse while deduplicating same actor/time/kind
    const dedup = new Set();
    for (const p of [...followingPosts, ...publicPosts]) {
      const sig = `${p.actor_id}:${p.kind}:${Math.floor((p.created_at || 0) / 5)}:${p.title}`;
      if (dedup.has(sig)) continue;
      dedup.add(sig);
      merged.push(p);
    }
    merged.sort((a, b) => (b.created_at || 0) - (a.created_at || 0));
  }

  const visiblePosts = kindFilter === "all"
    ? merged
    : merged.filter((p) => p.kind === kindFilter);

  return `
    <div class="social-layout">
      <div class="social-feed-col">
        ${renderApiBanner(state.live.communityFeedError)}
        <div class="social-filter-bar">
          <div class="social-segment" role="group" aria-label="动态范围">
            <button class="social-segment__btn" type="button" aria-pressed="${scope === "all"}" data-feed-scope="all">综合广场</button>
            <button class="social-segment__btn" type="button" aria-pressed="${scope === "following"}" data-feed-scope="following">仅看关注 (${following.length})</button>
            <button class="social-segment__btn" type="button" aria-pressed="${scope === "public"}" data-feed-scope="public">全站脉搏</button>
          </div>
          <div class="social-kind-pills" role="group" aria-label="动态类型筛选">
            ${[
              ["all", "全部"],
              ["public_ac", "公开 AC"],
              ["editorial", "题解"],
              ["discussion", "讨论"],
              ["contest_rating", "竞赛"],
            ]
              .map(
                ([k, lbl]) =>
                  `<button class="social-chip" type="button" aria-pressed="${kindFilter === k}" data-feed-kind="${k}">${lbl}</button>`
              )
              .join("")}
          </div>
        </div>

        ${
          scope === "following" && following.length > 0
            ? `
          <div class="social-following-strip" aria-label="已关注用户快速栏">
            ${following
              .slice(0, 12)
              .map(
                (u) => `
              <div class="social-story-pill">
                <button class="social-story-pill__btn" type="button" data-open-user="${escapeHtml(u.account_id)}">
                  ${renderUserAvatar(u.account_id, u.display_name, "xs")}
                  <span>${escapeHtml(u.display_name || u.account_id)}</span>
                </button>
                <button class="social-story-pill__unfollow" type="button" data-unfollow-user="${escapeHtml(u.account_id)}" title="取消关注" aria-label="取消关注 ${escapeHtml(u.account_id)}">×</button>
              </div>
            `
              )
              .join("")}
          </div>
        `
            : ""
        }

        ${
          visiblePosts.length === 0
            ? renderStatePanel({
                title: scope === "following" && following.length === 0 ? "先关注几位同学吧" : "暂无符合条件的动态",
                description:
                  scope === "following" && following.length === 0
                    ? "在右侧「发现同学」中一键关注活跃选手，或切换「综合广场」查看全站实时刷题脉搏。"
                    : "你关注的同学通过公开题、发布题解或完成正式比赛后，将按时间顺序展示于此（严格隔离私密作业与封榜赛况）。",
                actionsHtml:
                  scope === "following"
                    ? `<button class="btn btn--primary btn--sm" type="button" data-feed-scope="all">切换到综合广场</button>`
                    : `<button class="btn btn--primary btn--sm" type="button" data-nav="problems">去题库做题</button>`,
              })
            : `
          <div class="social-stream">
            ${visiblePosts
              .slice(0, 40)
              .map((post) => {
                const meta = kindMeta[post.kind] || { cls: "verdict--none", label: post.kind, verb: "发布了动态" };
                const isSelf = post.actor_id === me;
                const isFollowing = followingSet.has(post.actor_id);
                const fullTime = API.formatUnixTime(post.created_at, { includeYear: false });
                return `
                <article class="social-post">
                  <div class="social-post__inner">
                    <div class="social-post__head">
                      <button class="social-post__author" type="button" data-open-user="${escapeHtml(post.actor_id)}">
                        ${renderUserAvatar(post.actor_id, post.actor_name, "md")}
                        <span class="social-post__author-meta">
                          <span class="social-post__name-row">
                            <strong>${escapeHtml(post.actor_name)}</strong>
                            <span class="social-post__handle">@${escapeHtml(post.actor_id)}</span>
                            <span class="social-post__dot" aria-hidden="true">·</span>
                            <time class="social-post__time" title="${escapeHtml(fullTime)}">${escapeHtml(formatRelativeTime(post.created_at))}</time>
                          </span>
                          <span class="social-post__verb">${escapeHtml(meta.verb)}</span>
                        </span>
                      </button>
                      ${
                        !isSelf
                          ? `<button class="btn btn--sm ${isFollowing ? "btn--quiet" : ""}" type="button" data-quick-follow="${escapeHtml(post.actor_id)}" data-following="${isFollowing ? "1" : "0"}">${isFollowing ? "已关注" : "+ 关注"}</button>`
                          : `<span class="metric-pill">我</span>`
                      }
                    </div>

                    <div class="social-embed">
                      <div class="social-embed__bar ${meta.cls}" aria-hidden="true"></div>
                      <div class="social-embed__content">
                        <div class="social-embed__top">
                          <span class="rule-badge ${meta.cls}">${escapeHtml(meta.label)}</span>
                          ${post.detail ? `<span class="cell-code social-embed__detail">${escapeHtml(post.detail)}</span>` : ""}
                        </div>
                        <div class="social-embed__title">${escapeHtml(post.title)}</div>
                      </div>
                      ${
                        post.problem_id
                          ? `<button class="btn btn--quiet btn--sm" type="button" data-open-problem="${escapeHtml(post.problem_id)}" data-context="public">去做题</button>`
                          : post.link_hash
                          ? `<a class="btn btn--quiet btn--sm" href="${safeHref(post.link_hash)}">查看</a>`
                          : ""
                      }
                    </div>

                    <div class="social-post__foot">
                      <button class="social-post__act" type="button" data-open-user="${escapeHtml(post.actor_id)}">${ICONS.user}<span>主页</span></button>
                      ${
                        !isSelf
                          ? `<button class="social-post__act" type="button" data-open-dm="${escapeHtml(post.actor_id)}">${ICONS.chat}<span>发私信</span></button>`
                          : ""
                      }
                      ${
                        post.problem_id
                          ? `<button class="social-post__act" type="button" data-open-problem="${escapeHtml(post.problem_id)}" data-context="public">${ICONS.code}<span>进入 IDE</span></button>`
                          : post.link_hash
                          ? `<a class="social-post__act" href="${safeHref(post.link_hash)}">${ICONS.arrowRight}<span>直达详情</span></a>`
                          : ""
                      }
                    </div>
                  </div>
                </article>
              `;
              })
              .join("")}
          </div>
        `
        }
      </div>

      ${renderSocialRightRail(state, viewer, followingSet)}
    </div>
  `;
}

function renderMessagesTab(state, viewer) {
  const dm = state.live.directMessages || { unread_messages: 0, peers: [], messages: [] };
  const peers = Array.isArray(dm.peers) ? dm.peers : [];
  const messages = Array.isArray(dm.messages) ? dm.messages : [];
  const activePeer = state.dmPeer || peers[0]?.peer_id || "";
  const activePeerObj = peers.find((p) => p.peer_id === activePeer);
  const activePeerName = activePeerObj?.display_name || activePeer;
  const me = viewer.handle;
  const followingSet = buildFollowingIdSet(state);
  const quickContacts = (state.live.followingUsers || []).filter(
    (u) => u.account_id && u.account_id !== me && !peers.some((p) => p.peer_id === u.account_id)
  );
  const draftLen = (state.dmDraft || "").length;

  return `
    ${renderApiBanner(state.live.dmError)}
    <div class="chat-shell">
      <aside class="chat-sidebar" aria-label="私信会话列表">
        <div class="chat-sidebar__head">
          <h2>私信会话</h2>
          <span class="cell-code page-head__sub">${peers.length}</span>
        </div>
        <form id="form-dm-start-peer" class="chat-new-form" novalidate>
          <input id="dm-new-peer" class="field-input" type="text" value="${escapeHtml(state.dmNewPeer || "")}" placeholder="输入对方账号发起私信…">
          <button class="btn btn--sm" type="submit">对话</button>
        </form>
        <div class="chat-peer-list">
          ${
            peers.length === 0
              ? `
            <div class="chat-sidebar__empty">
              <p class="page-head__sub">暂无私信记录，输入同学账号即可开聊。</p>
              ${
                quickContacts.length > 0
                  ? `
                <div class="chat-quick-chips">
                  ${quickContacts
                    .slice(0, 5)
                    .map(
                      (u) => `<button class="social-chip" type="button" data-select-dm-peer="${escapeHtml(u.account_id)}">@${escapeHtml(u.account_id)}</button>`
                    )
                    .join("")}
                </div>
              `
                  : ""
              }
            </div>
          `
              : peers
                  .map((p) => {
                    const isActive = activePeer === p.peer_id;
                    return `
                    <button class="chat-peer-item" type="button" data-select-dm-peer="${escapeHtml(p.peer_id)}" aria-current="${isActive ? "true" : "false"}">
                      ${renderUserAvatar(p.peer_id, p.display_name, "md")}
                      <span class="chat-peer-item__body">
                        <span class="chat-peer-item__top">
                          <strong>${escapeHtml(p.display_name || p.peer_id)}</strong>
                          <span class="chat-peer-item__time">${escapeHtml(formatRelativeTime(p.last_at))}</span>
                        </span>
                        <span class="chat-peer-item__preview">
                          <span>${escapeHtml(p.last_message || "暂无消息")}</span>
                          ${p.unread_count > 0 ? `<span class="tab__count">${p.unread_count}</span>` : ""}
                        </span>
                      </span>
                    </button>
                  `;
                  })
                  .join("")
          }
        </div>
      </aside>

      <section class="chat-main" aria-label="私信对话窗口">
        ${
          !activePeer
            ? `<div class="chat-empty">${renderStatePanel({ title: "选择或发起私信对话", description: "点击左侧会话、输入对方账号，或在动态广场/选手主页点击「发私信」。" })}</div>`
            : `
          <header class="chat-main__head">
            <button class="chat-main__peer" type="button" data-open-user="${escapeHtml(activePeer)}">
              ${renderUserAvatar(activePeer, activePeerName, "md")}
              <span class="chat-main__peer-meta">
                <strong>${escapeHtml(activePeerName)}</strong>
                <span>@${escapeHtml(activePeer)}</span>
              </span>
            </button>
            <div class="chat-main__actions">
              ${
                activePeer !== me
                  ? `<button class="btn btn--sm ${followingSet.has(activePeer) ? "btn--quiet" : ""}" type="button" data-quick-follow="${escapeHtml(activePeer)}" data-following="${followingSet.has(activePeer) ? "1" : "0"}">${followingSet.has(activePeer) ? "已关注" : "+ 关注"}</button>`
                  : ""
              }
              <button class="btn btn--quiet btn--sm" type="button" data-open-user="${escapeHtml(activePeer)}">查看主页</button>
            </div>
          </header>

          <div class="chat-messages" id="chat-messages-scroll">
            ${
              messages.length === 0
                ? `<div class="chat-messages__empty">你们还没有聊过天，发送第一条消息打个招呼吧。</div>`
                : messages
                    .map((m, idx) => {
                      const mine = m.sender_id === me;
                      const prev = idx > 0 ? messages[idx - 1] : null;
                      const sameSenderAsPrev = Boolean(prev && prev.sender_id === m.sender_id && Math.abs((m.created_at || 0) - (prev.created_at || 0)) < 300);
                      const fullTime = API.formatUnixTime(m.created_at, { includeYear: false });
                      return `
                      <div class="chat-msg ${mine ? "chat-msg--mine" : "chat-msg--peer"} ${sameSenderAsPrev ? "chat-msg--grouped" : ""}">
                        ${
                          !mine
                            ? sameSenderAsPrev
                              ? `<span class="chat-msg__avatar-spacer" aria-hidden="true"></span>`
                              : renderUserAvatar(m.sender_id, activePeerName, "sm")
                            : ""
                        }
                        <div class="chat-msg__stack">
                          <div class="chat-bubble ${mine ? "chat-bubble--mine" : "chat-bubble--peer"}">${escapeHtml(m.body)}</div>
                          ${
                            !sameSenderAsPrev || idx === messages.length - 1
                              ? `<span class="chat-msg__time" title="${escapeHtml(fullTime)}">${escapeHtml(formatRelativeTime(m.created_at))}</span>`
                              : ""
                          }
                        </div>
                      </div>
                    `;
                    })
                    .join("")
            }
          </div>

          <form id="form-send-dm" class="chat-composer" data-dm-peer="${escapeHtml(activePeer)}" novalidate>
            <textarea
              id="dm-body-input"
              class="chat-composer__input"
              rows="2"
              maxlength="2000"
              placeholder="发消息给 @${escapeHtml(activePeer)}…（Enter 发送，Shift+Enter 换行）"
              required
            >${escapeHtml(state.dmDraft || "")}</textarea>
            <div class="chat-composer__foot">
              <span class="chat-composer__hint">${draftLen > 0 ? `${draftLen} / 2000` : "Enter 发送 · Shift+Enter 换行"}</span>
              <button class="btn btn--primary btn--sm" type="submit" ${state.live.dmBusy ? "disabled" : ""}>
                ${ICONS.send}
                <span>${state.live.dmBusy ? "发送中…" : "发送"}</span>
              </button>
            </div>
          </form>
        `
        }
      </section>
    </div>
  `;
}

function renderGroupsTab(state, viewer) {
  const groups = Array.isArray(state.live.studyGroups) ? state.live.studyGroups : [];
  const detail = state.live.activeGroupDetail;
  const activeId = state.activeGroupId || groups[0]?.group_id || "";
  const gf = state.groupForm;
  const panelMode = state.groupPanelMode || "";
  const solvedIds = buildSolvedProblemIdSet(state);
  const me = viewer.handle;

  return `
    ${renderApiBanner(state.live.groupsError)}
    ${state.live.groupsNotice ? renderApiBanner(state.live.groupsNotice, "ok") : ""}

    <div class="club-bar">
      <div class="club-strip" role="list" aria-label="我的学习小组">
        ${
          groups.length === 0
            ? `<span class="page-head__sub" style="padding: 4px 6px;">尚未加入任何学习小组</span>`
            : groups
                .map(
                  (g) => `
                <button class="club-pill" type="button" data-select-group="${escapeHtml(g.group_id)}" aria-current="${activeId === g.group_id ? "true" : "false"}">
                  ${renderUserAvatar(`grp:${g.group_id}`, g.name, "xs")}
                  <span>${escapeHtml(g.name)}</span>
                  <span class="club-pill__count">${g.member_count}</span>
                </button>
              `
                )
                .join("")
        }
      </div>
      <div class="club-bar__actions">
        <button class="btn btn--sm ${panelMode === "join" ? "btn--primary" : ""}" type="button" data-toggle-group-panel="join">邀请码加入</button>
        <button class="btn btn--sm ${panelMode === "create" ? "btn--primary" : ""}" type="button" data-toggle-group-panel="create">+ 新建小组</button>
      </div>
    </div>

    ${
      panelMode === "join"
        ? `
      <section class="social-card" style="margin-bottom: var(--space-md);">
        <div class="social-card__inner">
          <form id="form-join-group" class="wf-inline-form" novalidate>
            <label for="grp-join-code" style="font-size: var(--text-sm); font-weight: 600;">通过邀请码加入学习小组</label>
            <div class="wf-inline-row">
              <input id="grp-join-code" class="field-input" type="text" value="${escapeHtml(gf.inviteCode)}" placeholder="输入邀请码（如 GRP-XXXXXXXX）" required>
              <button class="btn btn--primary btn--sm" type="submit" ${gf.busy ? "disabled" : ""}>立即加入</button>
              <button class="btn btn--quiet btn--sm" type="button" data-toggle-group-panel="">取消</button>
            </div>
          </form>
        </div>
      </section>
    `
        : panelMode === "create"
        ? `
      <section class="social-card" style="margin-bottom: var(--space-md);">
        <div class="social-card__inner">
          <form id="form-create-group" class="wf-inline-form" novalidate>
            <label for="grp-name" style="font-size: var(--text-sm); font-weight: 600;">创建新的学习小组</label>
            <div class="wf-inline-row">
              <input id="grp-name" class="field-input" type="text" value="${escapeHtml(gf.name)}" placeholder="小组名称（如 蓝桥杯冲刺队）" required>
              <input id="grp-desc" class="field-input" type="text" value="${escapeHtml(gf.description)}" placeholder="一句话简介（可选）">
              <button class="btn btn--primary btn--sm" type="submit" ${gf.busy ? "disabled" : ""}>创建小组</button>
              <button class="btn btn--quiet btn--sm" type="button" data-toggle-group-panel="">取消</button>
            </div>
          </form>
        </div>
      </section>
    `
        : ""
    }

    ${
      !detail
        ? renderStatePanel({
            title: "创建或加入你的第一个学习小组",
            description: "和志同道合的同学共建训练题单、追踪成员每日打卡进度并一键发起讨论。",
            actionsHtml: `
              <button class="btn btn--primary btn--sm" type="button" data-toggle-group-panel="create">+ 新建小组</button>
              <button class="btn btn--sm" type="button" data-toggle-group-panel="join">输入邀请码加入</button>
            `,
          })
        : `
      <section class="club-hero" aria-label="学习小组主页">
        <div class="club-hero__inner">
          <div class="club-hero__lead">
            ${renderUserAvatar(`grp:${detail.group.group_id}`, detail.group.name, "lg")}
            <div class="club-hero__meta">
              <div class="club-hero__title-row">
                <h2>${escapeHtml(detail.group.name)}</h2>
                <span class="tier-badge tier-badge--standard">${escapeHtml(detail.group.my_role === "owner" ? "组长" : "成员")}</span>
              </div>
              ${detail.group.description ? `<p class="club-hero__desc">${escapeHtml(detail.group.description)}</p>` : ""}
              <div class="club-hero__pills">
                <button class="copy-id-btn" type="button" data-copy-text="${escapeHtml(detail.group.invite_code)}" title="点击复制：${escapeHtml(detail.group.invite_code)}">邀请码 ${escapeHtml(detail.group.invite_code)}</button>
                <span class="metric-pill">${detail.members.length} 位成员</span>
                <span class="metric-pill">${detail.lists.length} 份共享题单 · 共 ${detail.total_list_problems} 题</span>
              </div>
            </div>
          </div>
          <button class="btn btn--quiet btn--sm" type="button" data-action="leave-group" data-group-id="${escapeHtml(detail.group.group_id)}">退出小组</button>
        </div>
      </section>

      <div class="club-grid">
        <section class="social-card" aria-label="小组打卡排行">
          <div class="social-card__head">
            <h3 class="social-card__title">成员打卡排行</h3>
            <span class="page-head__sub">共 ${detail.total_list_problems} 题</span>
          </div>
          <div class="social-card__inner social-card__inner--list">
            <div class="club-members">
              ${detail.members
                .map((m, idx) => {
                  const pct = detail.total_list_problems > 0
                    ? Math.min(100, Math.round((m.list_solved / detail.total_list_problems) * 100))
                    : 0;
                  return `
                  <div class="club-member-row">
                    <span class="rank-num ${idx < 3 ? "is-top" : ""}">#${idx + 1}</span>
                    ${renderUserAvatar(m.account_id, m.display_name, "sm")}
                    <div class="club-member-row__body">
                      <div class="club-member-row__top">
                        <button class="user-link" type="button" data-open-user="${escapeHtml(m.account_id)}"><strong>${escapeHtml(m.display_name || m.account_id)}</strong></button>
                        ${m.role === "owner" ? `<span class="metric-pill">组长</span>` : ""}
                        <span class="club-member-row__score">${m.practice_score} 分 · ${m.public_solved} AC</span>
                      </div>
                      <div class="club-member-row__progress">
                        <div class="meter-track" role="progressbar" aria-valuenow="${pct}" aria-valuemin="0" aria-valuemax="100">
                          <div class="meter-fill" style="width: ${pct}%;"></div>
                        </div>
                        <span class="cell-code">${m.list_solved}/${detail.total_list_problems}</span>
                      </div>
                    </div>
                    ${
                      m.account_id !== me
                        ? `<button class="btn btn--quiet btn--sm" type="button" data-open-dm="${escapeHtml(m.account_id)}" title="发私信">${ICONS.chat}</button>`
                        : ""
                    }
                  </div>
                `;
                })
                .join("")}
            </div>
          </div>
        </section>

        <section class="social-card" aria-label="小组共享题单">
          <div class="social-card__head">
            <h3 class="social-card__title">共享训练题单 (${detail.lists.length})</h3>
          </div>
          <div class="social-card__inner">
            <form id="form-create-group-list" class="wf-inline-form" style="margin-bottom: 12px;" data-group-id="${escapeHtml(detail.group.group_id)}" novalidate>
              <div class="wf-inline-row">
                <input class="field-input" type="text" name="title" placeholder="题单名称（如 周末专题打卡）" required>
                <input class="field-input" type="text" name="problem_ids" placeholder="题号逗号分隔（如 P1001, P1002）" required>
                <button class="btn btn--primary btn--sm" type="submit" ${gf.busy ? "disabled" : ""}>添加</button>
              </div>
            </form>
            ${
              detail.lists.length === 0
                ? `<p class="page-head__sub">暂无共享题单，上方输入题号即可发布给全组打卡。</p>`
                : `
              <div class="club-lists">
                ${detail.lists
                  .map(
                    (l) => `
                  <article class="club-list-card">
                    <div class="club-list-card__head">
                      <div>
                        <strong>${escapeHtml(l.title)}</strong>
                        <span class="page-head__sub"> · by @${escapeHtml(l.created_by)}</span>
                      </div>
                      <button class="btn btn--quiet btn--sm" type="button" data-delete-group-list="${l.id}" data-group-id="${escapeHtml(detail.group.group_id)}">删除</button>
                    </div>
                    <div class="club-list-card__probs">
                      ${(l.problem_ids || [])
                        .map((pid) => {
                          const isSolved = solvedIds.has(pid);
                          return `<a class="club-prob-chip ${isSolved ? "is-solved" : ""}" href="${safeHref(`#view=ide&problem=${encodeURIComponent(pid)}`)}" data-open-problem="${escapeHtml(pid)}" data-context="public">${isSolved ? ICONS.check : ""}<span>${escapeHtml(pid)}</span></a>`;
                        })
                        .join("")}
                    </div>
                  </article>
                `
                  )
                  .join("")}
              </div>
            `
            }
          </div>
        </section>
      </div>
    `
    }
  `;
}

function renderNotificationsTab(state) {
  const data = state.live.notifications || { unread_count: 0, notifications: [] };
  const items = Array.isArray(data.notifications) ? data.notifications : [];
  const filter = state.notifFilter || "all";
  const socialKinds = new Set(["follow", "direct_message", "group_join"]);

  const kindMeta = {
    code_annotation: { label: "代码批注", icon: ICONS.code, tone: "amber" },
    revision_request: { label: "作业订正", icon: ICONS.book, tone: "amber" },
    revision_review: { label: "订正复核", icon: ICONS.check, tone: "green" },
    extension_granted: { label: "作业延期", icon: ICONS.book, tone: "blue" },
    appeal_resolved: { label: "申诉结果", icon: ICONS.shield, tone: "purple" },
    direct_message: { label: "私信", icon: ICONS.chat, tone: "blue" },
    announcement: { label: "公告", icon: ICONS.megaphone, tone: "indigo" },
    group_join: { label: "学习小组", icon: ICONS.users, tone: "purple" },
    follow: { label: "新增关注", icon: ICONS.user, tone: "green" },
    moderation: { label: "内容审核", icon: ICONS.shield, tone: "amber" },
  };

  const filtered = items.filter((n) => {
    const unread = n.read_at === null || n.read_at === undefined;
    if (filter === "unread") return unread;
    if (filter === "social") return socialKinds.has(n.kind);
    if (filter === "teaching") return !socialKinds.has(n.kind);
    return true;
  });

  return `
    ${renderApiBanner(state.live.notifError)}
    <div class="social-filter-bar" style="margin-bottom: var(--space-md);">
      <div class="social-kind-pills" role="group" aria-label="通知筛选">
        <button class="social-chip" type="button" aria-pressed="${filter === "all"}" data-notif-filter="all">全部 (${items.length})</button>
        <button class="social-chip" type="button" aria-pressed="${filter === "unread"}" data-notif-filter="unread">未读 (${data.unread_count || 0})</button>
        <button class="social-chip" type="button" aria-pressed="${filter === "social"}" data-notif-filter="social">社交互动</button>
        <button class="social-chip" type="button" aria-pressed="${filter === "teaching"}" data-notif-filter="teaching">教学与评测</button>
      </div>
      ${
        data.unread_count > 0
          ? `<button class="btn btn--sm" type="button" data-action="mark-all-notifs-read">全部标为已读</button>`
          : `<span class="page-head__sub">全部已读</span>`
      }
    </div>

    ${
      filtered.length === 0
        ? renderStatePanel({
            title: filter === "unread" ? "没有未读通知" : "暂无通知消息",
            description: "收到新增关注、站内私信、小组动态、教师批注、订正复核或公告时，将实时汇总于此。",
          })
        : `
      <div class="inbox-list">
        ${filtered
          .map((n) => {
            const unread = n.read_at === null || n.read_at === undefined;
            const meta = kindMeta[n.kind] || { label: n.kind, icon: ICONS.bell, tone: "blue" };
            const fullTime = API.formatUnixTime(n.created_at, { includeYear: false });
            return `
            <article class="inbox-row ${unread ? "inbox-row--unread" : ""}">
              <div class="inbox-row__inner">
                <span class="inbox-icon inbox-icon--${meta.tone}" aria-hidden="true">${meta.icon}</span>
                <div class="inbox-row__body">
                  <div class="inbox-row__top">
                    <span class="inbox-row__kind">${escapeHtml(meta.label)}</span>
                    <strong>${escapeHtml(n.title)}</strong>
                    ${unread ? `<span class="inbox-unread-dot" title="未读" aria-label="未读"></span>` : ""}
                    <time class="inbox-row__time" title="${escapeHtml(fullTime)}">${escapeHtml(formatRelativeTime(n.created_at))}</time>
                  </div>
                  ${n.body ? `<p class="inbox-row__text">${escapeHtml(n.body)}</p>` : ""}
                </div>
                <div class="inbox-row__actions">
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
    <div class="social-kind-pills" style="margin-bottom: var(--space-md);" role="group" aria-label="审核状态筛选">
      ${[
        ["open", "待处理举报"],
        ["all", "全部记录"],
        ["hidden", "已隐藏"],
        ["dismissed", "已驳回"],
      ]
        .map(
          ([k, label]) =>
            `<button class="social-chip" type="button" aria-pressed="${filter === k}" data-mod-filter="${k}">${label}</button>`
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
                    <span class="page-head__sub">举报人 @${escapeHtml(r.reporter_id)} · 作者 @${escapeHtml(r.target_author_id || "—")}</span>
                  </div>
                  <span class="cell-code page-head__sub" title="${escapeHtml(API.formatUnixTime(r.created_at, { includeSeconds: true }))}">${escapeHtml(formatRelativeTime(r.created_at))}</span>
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
                    : `<div class="page-head__sub">审核人 @${escapeHtml(r.handled_by || "—")}${r.action_taken ? ` · ${escapeHtml(r.action_taken)}` : ""}</div>`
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
      <header class="page-head"><div class="page-head__title"><h1>社区广场</h1></div></header>
      ${renderStatePanel({
        title: "请先登录",
        description: "登录后可访问动态、私信、学习小组与通知。",
        actionsHtml: `<button class="btn btn--primary" type="button" data-nav="auth">登录 / 注册</button>`,
      })}
    `;
  }

  const tab = state.communityTab || "feed";
  const unreadNotifs = state.live.notifications?.unread_count || 0;
  const unreadDms = state.live.directMessages?.unread_messages || 0;
  const followingCount = (state.live.followingUsers || []).length;
  const groupsCount = (state.live.studyGroups || []).length;
  const openReports = (state.live.moderationReports || []).filter((r) => r.status === "open").length;

  return `
    <header class="social-header">
      <div class="social-header__title">
        <h1>社区广场</h1>
        <p class="page-head__sub">${followingCount} 关注 · ${groupsCount} 小组 · ${unreadNotifs} 未读通知</p>
      </div>
      <div class="social-nav-pills" role="tablist" aria-label="社区功能切换">
        <button class="social-nav-pill" type="button" role="tab" aria-selected="${tab === "feed"}" data-comm-tab="feed">
          ${ICONS.compass}
          <span>动态广场</span>
        </button>
        <button class="social-nav-pill" type="button" role="tab" aria-selected="${tab === "messages"}" data-comm-tab="messages">
          ${ICONS.chat}
          <span>私信</span>
          ${unreadDms > 0 ? `<span class="tab__count">${unreadDms}</span>` : ""}
        </button>
        <button class="social-nav-pill" type="button" role="tab" aria-selected="${tab === "groups"}" data-comm-tab="groups">
          ${ICONS.users}
          <span>学习小组</span>
        </button>
        <button class="social-nav-pill" type="button" role="tab" aria-selected="${tab === "notifications"}" data-comm-tab="notifications">
          ${ICONS.bell}
          <span>消息通知</span>
          ${unreadNotifs > 0 ? `<span class="tab__count">${unreadNotifs}</span>` : ""}
        </button>
        ${
          viewer.isTeacher
            ? `
          <button class="social-nav-pill" type="button" role="tab" aria-selected="${tab === "moderation"}" data-comm-tab="moderation">
            ${ICONS.shield}
            <span>内容审核</span>
            ${openReports > 0 ? `<span class="tab__count">${openReports}</span>` : ""}
          </button>
        `
            : ""
        }
      </div>
    </header>

    ${
      tab === "messages"
        ? renderMessagesTab(state, viewer)
        : tab === "groups"
        ? renderGroupsTab(state, viewer)
        : tab === "notifications"
        ? renderNotificationsTab(state)
        : tab === "moderation" && viewer.isTeacher
        ? renderModerationTab(state)
        : renderSocialFeedTab(state, viewer)
    }
  `;
}
