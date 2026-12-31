# CodeNexus HTTP 接入

网页从同源的 `codenexus-web` 加载。使用 `/v2/browser/*` 管理登录状态，使用 `/v2/*` 读题、试跑、交题、管理题单、教师出题和发布课堂作业。机器可读的接口规格见 [OpenAPI 3.1](openapi.yaml)。

## 运行

启动初始化工具、Hyper 服务和判题 Worker 的步骤见[本地启动与验收](backend-integration.md#本地启动与验收)。网关、Hyper 和 Worker 使用同一数据库。网关默认监听 `127.0.0.1:8080`，上游默认是 `127.0.0.1:8081`，静态目录默认是 `prototype`。通过 HTTPS 入口提供网页和 API，`CODENEXUS_WEB_ORIGIN` 填写浏览器所见源，包含协议、主机和非默认端口，且不带末尾斜杠。本地开发也可用回环 HTTP 源，例如 `http://127.0.0.1:8080`。

```sh
export CODENEXUS_WEB_ORIGIN=https://oj.example.test
export CODENEXUS_WEB_BIND=127.0.0.1:8080
export CODENEXUS_WEB_UPSTREAM=127.0.0.1:8081
cargo run --locked --bin codenexus-web
```

`GET /healthz` 返回 `200 {}` 表示 HTTP 进程可响应。用 `GET /v2/judge/languages` 检查数据库读取，用已知答案的提交检查 Worker 是否能取任务并完成判题。新库须先发布公开题目。

## 浏览器会话

| 请求 | 成功响应 |
|---|---|
| `GET /v2/browser/bootstrap` | `200`，`{"viewer":null,"entries":["practice"]}` 或 `{"viewer":{"id":"demo-student","role":"student"},"entries":["practice","classroom","contests"]}`。无效 Cookie 会被清除。 |
| `POST /v2/browser/students` | 发送 `{"id":"demo-student","password":"demo-password"}`，返回 `201 {}`。随后调用登录。 |
| `POST /v2/browser/session` | 发送相同结构的凭据，返回 `204`，设置会话 Cookie。再读取 bootstrap 获取身份。 |
| `DELETE /v2/browser/session` | 返回 `204`，撤销当前 Cookie 对应会话并清除 Cookie。重复注销仍可成功。 |

浏览器使用相对 URL 和同源凭据。登录设置 `__Host-codenexus_session`，属性为 `Secure; HttpOnly; SameSite=Lax; Path=/`。数据库中的会话有效期为 12 小时。浏览器会话写请求以及使用 Cookie 鉴权的交题、试跑、收藏和题单写请求，均要求浏览器自动附带的 `Origin` 与配置完全匹配。前端直接使用浏览器管理的 Cookie。对网关发送显式 `Authorization` 时，`/v2/browser/*` 以外的路由优先使用该请求头，即使其值无效。

`viewer.role` 取 `student` 或 `teacher`。学生可自助注册，教师账号由可信配置流程创建。开启访客访问后，游客可读公开题面和语言配置。个人状态、详情、历史和进度以当前账号为准，教师身份自身不授予读取别人的提交的权限。站点运维与校级权限由服务端另行判定。导航入口向游客提供 `practice`，对已登录账号增加 `classroom` 和 `contests`，对教师再增加 `authoring`。各接口独立校验权限。

直接接入 `codenexus-status` 的客户端向 `POST /v2/sessions` 发送同样的登录 JSON，读取 `200 {"token":"…"}`，再以 `Authorization: Bearer <token>` 调用个人接口。`POST /v2/students` 提供相同的注册操作。旧路由也可经网关使用，浏览器登录和注销使用上表的会话路由。

管理员开户、批量开户或重置时设置的临时密码触发 `409 password_change_required`。浏览器与 Bearer 登录均须再次提交原有 `id`、`password` 和不同的 `new_password`（8 至 1024 个 UTF-8 字节）。服务在同一事务内更新密码并签发会话。原有账号不会因升级被强制改密。每个 Status 进程对每个账号提供 5 次登录突发额度，每 12 秒恢复一次，首次改密挑战返还本次额度。超限时遵循 `429` 的 `Retry-After`。

登录后的段位展示优先按 `tier_id` 或 `contest_tier_id` 本地化，兼容字段 `tier` 和 `contest_tier` 保留中文。未定级时返回 `null`。

## 刷题和查分

| 请求 | 响应与页面行为 |
|---|---|
| `GET /v2/problems` | `{problems,next}`。题目按 ID 升序，字段为 `problem_id`、`revision`、`title`、`difficulty`、`color`、`tags`。公开筛选可组合 `id`、`title`、`tag`、`difficulty`。标题按忽略大小写的字面子串匹配。登录后可追加 `progress=unattempted\|attempted\|solved` 或旧参数 `solved=true\|false`，二者只能选一个。 |
| `GET /v2/problems/{id}` | 题库条目的字段，加上 `statement`、`samples`（每项有 `id`、`input`、`expected`）以及 `limits`。当前语言每例的 CPU 时限取 `language_time_ms?.[language] ?? limits.time_ms`，单位为毫秒。 |
| `GET /v2/judge/languages` | `{languages}`，包含当前开放交题的语言标识，例如 `python3`、`cpp`。 |
| `POST /v2/practice/submissions` | 发送 `problem_id`、`revision`、`language`、`source`、`request_id`。收到 `202 {submission_id}` 后开始查分。 |
| `GET /v2/submissions/{id}/status` | `{submission_id,problem_id,revision,state,result,score_basis_points}`。`state` 取 `queued`、`running`、`finished`。终态前分数和判定可能为 `null`，满分为 10000 基点。 |
| `GET /v2/submissions/{id}/details` | `{attempt,revision,verdict,score_basis_points,groups,cases}`。详情包含当前评测版本、组得分及逐点状态、判定、耗时和内存。原生执行有计量时，`judged_cpu_time_us` 为判限所用 CPU 微秒数，`cpu_time_us` 为整组总量。详情缺失、当前不可见或无权访问都返回 `404`。 |
| `GET /v2/me/submissions` | `{entries,next}`。每项在状态字段之外含 `received_at`（Unix 秒）、`language` 和 `context`（`public`、`assignment`、`contest`）。按接收时间倒序，同秒按提交 ID 倒序。 |
| `GET /v2/me/profile` | `{user_id,public_solved,practice_score,level,color,remaining_to_next,solved_by_difficulty,contest_rating,contest_max_rating,contests_rated,contest_last_delta,contest_tier}`。按公开题难度加分计算 `practice_score` 与 6 档练习等级，同时附带独立结算的比赛 Rating 摘要。 |
| `GET /v2/rankings/practice` | `{entries:[{rank,display_name,score,solved}],next_offset}`。公开练习榜，按题目难度分级加分（`0/1/2/5/10/20/35/50`）累加 `score` 降序排名。 |
| `GET /v2/rankings/contests` | `{entries:[{rank,display_name,rating,max_rating,contests_rated,last_delta}],next_offset}`。独立全站比赛 Ranking 总榜（Elo Rating），与练习分隔离。 |
| `GET /v2/me/contest-ratings` | `{rating,max_rating,contests_rated,last_delta,tier,history}`。登录账号的个人比赛 Rating 详情与逐场赛后变动历史。 |

目录、历史的 `limit` 均为 1–100，默认 25。`next: null` 表示到末页。目录维持原筛选，把上一页的 `next` URL 编码后填入 `after`。历史把原样的游标放进 `before`，由 URL 查询工具统一编码。所有题目 ID 与提交 ID 都作为单个路径段编码。

提交引用题面携带的当前 `revision`。同一账号重试同一次提交时复用 `request_id` 和原请求内容，服务会返回原 `submission_id`。重新提交修改后的代码使用新 `request_id`。查询判题状态直到 `finished` 后停止轮询，此时可按需读取详情。比赛记录遵循赛事可见性规则，终态的详情仍可能不可见。

以下代码可从网关提供的页面调用。先读取 bootstrap，注册后登录，再读取当前题面的版本。保留传入 `submit` 的对象，网络结果不确定时用同一个对象重试。

```js
async function api(path, { method = "GET", json, headers = {} } = {}) {
  const response = await fetch(path, {
    method,
    credentials: "same-origin",
    headers: {
      ...(json === undefined ? {} : { "Content-Type": "application/json" }),
      ...headers,
    },
    body: json === undefined ? undefined : JSON.stringify(json),
  });
  if (!response.ok) {
    const body = await response.text();
    let error = null;
    if (body && response.headers.get("Content-Type")?.includes("application/json")) {
      try { error = JSON.parse(body)?.error ?? null; } catch {}
    }
    throw Object.assign(new Error(`HTTP ${response.status}`), {
      status: response.status,
      code: error,
      requestId: response.headers.get("x-request-id"),
      retryAfter: response.headers.get("Retry-After"),
      body,
    });
  }
  return response.status === 204 ? undefined : response.json();
}

async function submit(payload) {
  const receipt = await api("/v2/practice/submissions", { method: "POST", json: payload });
  const path = `/v2/submissions/${encodeURIComponent(receipt.submission_id)}`;
  return { statusUrl: `${path}/status`, detailsUrl: `${path}/details` };
}

// Use a fresh demo account and a published problem from your deployment.
const credentials = { id: "demo-student", password: "demo-password" };
await api("/v2/browser/students", { method: "POST", json: credentials });
await api("/v2/browser/session", { method: "POST", json: credentials });
const { viewer } = await api("/v2/browser/bootstrap");
const problem = await api("/v2/problems/plus-one");
const payload = {
  problem_id: problem.problem_id,
  revision: problem.revision,
  language: "python3",
  source: "print(int(input()) + 1)\n",
  request_id: crypto.randomUUID(),
};
const { statusUrl } = await submit(payload);
const firstStatus = await api(statusUrl);
// After the user is done, call api("/v2/browser/session", { method: "DELETE" }).
```

每次主动提交创建一个请求 ID，例如 `crypto.randomUUID()`。当网络结果不确定时，保留已经发送的整个 payload 供重试，以免重读题面后把新版本和旧请求 ID 混用。

## 公开样例试跑

通过网关调用 `POST /v2/sample-runs`，登录身份须为学生。请求包含 `problem_id`、`revision`、`sample_id`、`language`、`source` 和 `scope`。公开练习使用 `{"kind":"practice"}`。课堂使用 `{"kind":"assignment","class_id":"…","assignment_id":"…"}`，比赛使用 `{"kind":"contest","contest_id":"…"}`。服务按当前会话和场景资格选择授权版本、公开样例和题目限额。

成功时同步返回 `200`，字段为 `job_id`、`sample_id`、`result`、`judge_mode`、`input`、`expected`、`actual`、`first_different_line`、`diagnostic`。原生执行还可返回 `judged_cpu_time_us`、`cpu_time_us`、`learner_wall_ms` 和 `peak_memory_bytes`。结果已持久化，可用同一账号调用 `GET /v2/sample-runs/{job_id}` 回查。文本预览为 `{text,truncated}`，最多 4096 UTF-8 字节。`actual`、`first_different_line` 和 `diagnostic` 可为 `null`。文本模式的首个差异行从 1 起算，在截断预览前计算。样例按绑定版本的文本比较、checker 或交互模式执行。前端读取 `result` 判断编译错误、运行时错误和超时。试跑独立于正式队列、通过数、课堂成绩和比赛榜单。

请求体上限 400 KiB，源码和执行输出上限各为 64 KiB。请求体读取限时 5 秒，网关等待试跑响应最多 80 秒，查询历史结果最多 40 秒。原生 Samples 为 C、C++、Java、Rust 和 Go 的编译与执行合计预留 75 秒，Python、PyPy 和 Node.js 使用 35 秒请求预算。浏览器试跑默认超时 90 秒。单个账号同时执行一个试跑。失败或断线后可以再次发起请求，每次试跑使用新的服务端编号。网关未配置执行服务时返回 `404`。

试跑服务用 `cargo run --locked --bin codenexus-samples` 启动，使用自己的 `CODENEXUS_DATABASE_URL` 连接网关所在的业务主库，并配置[原生执行环境](native-judge.md)。服务仅监听回环地址，`CODENEXUS_SAMPLES_ADDR` 默认 `127.0.0.1:3013`，网关的 `CODENEXUS_WEB_SAMPLES_UPSTREAM` 填写该地址。两个进程通过部署环境注入相同的 `CODENEXUS_SAMPLES_TOKEN`，长度为 32–256 个无空格的可见 ASCII 字符。按[原生节点说明](native-judge.md)配置工具链后，对应语言仍须在数据库中启用。全局执行位和数据库并发分别由 `CODENEXUS_SAMPLES_CONCURRENCY`、`CODENEXUS_SAMPLES_DB_CONCURRENCY` 控制，默认分别是 2 和 4。

## 源码、编译诊断和个人题单

通过网关读取本人源码和编译诊断，以及管理当前账号的收藏和题单。收藏和题单保存公开题目 ID，列表返回各题当前公开版本。所有题目 ID、提交 ID 和题单键均用 `encodeURIComponent` 编码成单个路径段。题单键由客户端在账号内选择，改名后仍使用原键。键和标题最多 256 UTF-8 字节，必须包含非空白内容且不能含控制字符。创建及改名使用 `Content-Type: application/json`，请求体上限 4 KiB。

| 请求 | 成功响应 |
|---|---|
| `GET /v2/submissions/{id}/source` | `200 {problem_id,revision,language,source}`，源码和版本均来自原提交，仅本人可读。 |
| `GET /v2/submissions/{id}/compilation-diagnostic` | `200 {text,truncated}`，仅本人当前编译失败尝试可用，赛事可见性规则仍适用。诊断缺失或不可见时返回 `404`。 |
| `GET /v2/me/favorites` | `200 {problems,next}`。 |
| `PUT /v2/me/favorites/{problem_id}` | `204`，重复收藏可成功。题目不可用时返回 `404`。 |
| `DELETE /v2/me/favorites/{problem_id}` | `204`，重复移除可成功。 |
| `GET /v2/me/problem-lists` | `200 {lists,next}`，每项为 `{key,title}`。 |
| `POST /v2/me/problem-lists` | 发送 `{key,title}`，返回 `201 {key,title}`，键已存在时返回 `409`。 |
| `PUT /v2/me/problem-lists/{key}` | 发送 `{title}`，返回 `204`，没有相应的本人题单时返回 `404`。 |
| `DELETE /v2/me/problem-lists/{key}` | `204`，删除题单及其收藏关系，没有相应的本人题单时返回 `404`。 |
| `GET /v2/me/problem-lists/{key}/problems` | `200 {problems,next}`。题单不存在或不可访问时返回空页。 |
| `PUT /v2/me/problem-lists/{key}/problems/{problem_id}` | `204`，重复保存可成功。题单或题目不可用时返回 `404`。 |
| `DELETE /v2/me/problem-lists/{key}/problems/{problem_id}` | `204`，重复移除可成功。 |

收藏和题单列表使用 `limit` 和 `after`。`limit` 范围 1–100，默认 20。题目按 ID 升序，题单按键升序。用上一页的 `next` 作为下一页的 `after`，`null` 表示到末页。

### 前端接入示例

下面的代码使用前面的 `api` 帮助函数，在已经登录的同源页面中调用。选择样例后只发送题号、版本和样例 ID，页面用文本节点呈现反馈。正式提交成功后将 `submission_id` 用于恢复源码或读取编译诊断。

```js
const problem = await api("/v2/problems/plus-one");
const sample = problem.samples[0];
const source = "print(int(input()) + 1)\n";
if (sample) {
  const run = await api("/v2/sample-runs", {
    method: "POST",
    json: {
      scope: { kind: "practice" },
      problem_id: problem.problem_id,
      revision: problem.revision,
      sample_id: sample.id,
      language: "python3",
      source,
    },
  });
  const savedRun = await api(`/v2/sample-runs/${encodeURIComponent(run.job_id)}`);
  const output = document.createElement("pre");
  output.textContent = savedRun.diagnostic?.text ?? savedRun.actual?.text ?? "";
  document.body.append(output);
}

const favoriteUrl = `/v2/me/favorites/${encodeURIComponent(problem.problem_id)}`;
await api(favoriteUrl, { method: "PUT" });
const firstFavorites = await api("/v2/me/favorites?limit=20");

async function restoreSubmission(submissionId) {
  const path = `/v2/submissions/${encodeURIComponent(submissionId)}`;
  return api(`${path}/source`);
}
```

## 教师出题

下表路径相对于 `/v2/teacher/problems`。以教师会话调用，只可管理本人的题目和版本。路径段与查询值分别编码。

| 请求 | 请求体与成功响应 |
|---|---|
| `GET` | `200 {problems,next}`，`problems` 是题目 ID 数组。 |
| `GET /{id}/revisions` | `200 {revisions,next}`，每项包含 `revision`、`title`、`published` 和 `public_at`。 |
| `GET /{id}/draft?revision=v1` | `200 {problem,hidden_cases,subtasks}`，读取本人草稿。 |
| `PUT /{id}/draft?revision=v1` | 发送草稿内容，返回 `204`。 |
| `GET /{id}/revisions/{revision}` | `200 {problem,hidden_cases,subtasks}`，读取本人已发布版本。 |
| `POST /{id}/publish?revision=v1` | 发送公开范围，发布草稿并返回 `204`。 |
| `PUT /{id}/publication?revision=v1` | 发送公开范围，调整已发布版本的可见时间并返回 `204`。 |

列表使用 `after` 和 `limit`，每页默认 20 条，可取 1–100。草稿示例使用普通文本判题。省略 `limits` 时使用 2000 ms、128 MiB。分组的总分以 10000 基点为满分。

`limits` 包含 `time_ms`（50–10000）、`memory_mib`（16–512）和可选的 `time_policy`。省略策略或传 `uniform` 时使用统一时限。传 `language_v1` 时按语言调整，题目详情额外返回 `language_time_ms`，键为语言 ID。策略随版本发布，重判沿用实际评测版本的策略。详见[九语言标定表](native-judge.md)。

```js
const authorProblem = "/v2/teacher/problems/double";
const revisionQuery = new URLSearchParams({ revision: "v1" });
await api(`${authorProblem}/draft?${revisionQuery}`, {
  method: "PUT",
  json: {
    title: "翻倍",
    statement: "读入一个整数并输出它的两倍。",
    difficulty: "introductory",
    tags: ["arithmetic"],
    limits: { time_ms: 1000, memory_mib: 128, time_policy: "language_v1" },
    samples: [{ id: "sample-1", input: "2\n", expected: "4\n" }],
    hidden_cases: [{ input: "9\n", expected: "18\n" }],
    subtasks: [{ case_count: 1, score_basis_points: 10000 }],
  },
});
await api(`${authorProblem}/publish?${revisionQuery}`, {
  method: "POST",
  json: { visibility: "scoped" },
});
```

`scoped` 用于班级等授权场景，`public_now` 立即公开，`public_at` 需附上同名字段 `public_at`（Unix 秒）。教师编辑数据可见隐藏用例，课堂题面和公开题面仅提供公开样例。

## 校级名册

校级管理员通过 `/v2/schools/{school_id}/rosters/{academic_year}/{grade}` 读取和发布学年快照。年级参数为 `10`、`11` 或 `12`。写请求使用 JSON。

| 请求 | 行为 |
|---|---|
| `GET` | 读取指定快照，缺失返回 `404`。 |
| `POST` | 初始化指定快照。发送 `{"classes":[{"label":"1","students":["student-a"],"teachers":["teacher-a"]}]}`。 |
| `POST …/regroup` | 从十年级创建下一学年的十一年级快照，发送完整分班。十一及十二年级使用 `A1`、`B1` 等班名。 |
| `POST …/promote` | 从十一年级升入下一学年的十二年级，发送 `{"teachers":[{"label":"A1","teachers":["teacher-a"]}]}`。列出所有班级，可以给某班传空的教师数组。 |

成功返回 `200 {school_id,academic_year,grade,classes}`，每个班级包含 `class_id`、`label`、`students` 和 `teachers`。使用返回的 `class_id` 调用课堂接口。无本校管理权限返回 `403`，快照冲突返回 `409`。

## 课堂作业

`GET /v2/me/classes` 返回 `{classes}`，可传 `academic_year` 筛选。条目包含 `class_id`、`school_id`、`academic_year`、`grade`、`label` 和 `teachers`。教师发布作业时固定题目版本、学生和任课教师名单。作业权限以发布快照为准，受权成员仍可读取原作业。

| 请求 | 请求体与成功响应 |
|---|---|
| `GET /v2/classes/{class}/assignments` | `200 {assignments,next}`。使用 `after` 和 `limit`。 |
| `POST /v2/classes/{class}/assignments` | 发送 `{assignment_id,problem_id,revision,deadline}`，`deadline` 为 Unix 秒。返回 `201 {class_id,assignment_id,problem_id,revision,deadline}`。一致重试返回相同结果，冲突返回 `409`。 |
| `GET /v2/classes/{class}/assignments/{assignment}` | `200`，返回相同的作业详情结构。 |

以下请求都追加到单个作业 URL。

| 请求 | 请求体与成功响应 |
|---|---|
| `GET /problem` | `200`，绑定版本的题面，与公开题面结构相同。 |
| `POST /submissions` | 学生发送 `{language,source}` 和 `Idempotency-Key` 请求头，返回 `202 {submission_id}`。 |
| `GET /grade` | 学生读取本人的作业成绩，结构与报告中单条 `learners` 记录一致。 |
| `GET /report` | 作业教师读取作业详情及 `learners`。每行含 `learner_id`、`has_submission`、`has_pending`、`has_system_error`、`on_time`、`late`。 |
| `GET /report.csv` | 作业教师导出该作业报告，返回 UTF-8 CSV 附件 `assignment-grades.csv`。 |
| `GET /learners/{learner}/submissions` | 作业教师读取指定学生的历史，学生可读取自己的历史。返回 `{entries,next}`。后续页同时发送 `before_at=next.received_at` 和 `before_id=next.submission_id`，`next: null` 表示到末页。 |
| `GET /submissions/{id}/source` | 作业教师读取该作业内指定提交的 `{submission_id,learner_id,received_at,language,source}`。 |

课堂列表默认每页 20 条，`limit` 可取 1–100。报告的 `on_time` 和 `late` 分别保存按时和迟交的最好结果，每项是 `null` 或 `{submission_id,received_at,result,score_basis_points}`。同分按服务端收件时间排序。端点与登录角色不匹配返回 `403`，作业或关联记录不可见返回 `404`。

学生提交后使用现有 `/v2/submissions/{id}/status` 查询判题。网络结果不确定时用原键及原提交内容重试。改动源码或语言时生成新键，同键改内容返回 `409`。

```js
const assignmentUrl = `/v2/classes/${encodeURIComponent(classId)}/assignments/${encodeURIComponent(assignmentId)}`;
const attempt = {
  method: "POST",
  headers: { "Idempotency-Key": crypto.randomUUID() },
  json: { language: "python3", source: "print(int(input()) * 2)\n" },
};
const { submission_id } = await api(`${assignmentUrl}/submissions`, attempt);
const status = await api(`/v2/submissions/${encodeURIComponent(submission_id)}/status`);
```

使用 Cookie 写入草稿、发布范围、名册、作业和课堂提交时，浏览器自动附带的 `Origin` 必须匹配网关配置。

## 赛事

赛事接口需要登录。目录和详情返回时间、规则及当前账号的 `registration_open`、`registration_eligible`、`registered`、`organizer`。前端结合这些字段决定报名、选题和组织者操作的入口，接口独立校验权限。所有路径 ID 按单个路径段编码。

| 请求 | 请求体与成功响应 |
|---|---|
| `GET /v2/contests` | `200 {contests,next}`，使用 `after` 和 `limit` 翻页，`limit` 取 1–100，默认 20。 |
| `POST /v2/contests` | 教师发布赛事，返回 `200` 赛事详情。一致重试可成功。 |
| `GET /v2/contests/{contest_id}` | `200` 赛事详情。以下路径追加到该 URL。 |
| `GET /rules` | `200`，规则对象含 `format`、`penalty_minutes_per_wrong_before_first_ac`、`ranking`、`timing`、`freeze`。 |
| `POST /register` | 有效学生报名，成功返回 `204`。当前仍具资格的已报名学生可重试。现有赛事的报名窗口关闭或学生无资格时返回 `409`。 |
| `GET /invitations` | 组织者读取数据库升级后待确认的邀请，返回 `200 {invitations}`，数组元素为学生 ID。 |
| `POST /invitations/{learner_id}/confirm` | 组织者确认已启用的受邀学生账号，成功返回 `204`。 |
| `GET /problems` | `200 {problems}`，每项含 `problem_id`、`revision`。组织者可在赛前预览，已报名选手从开赛起可读。 |
| `GET /problems/{problem_id}` | `200`，固定版本的题面，结构与公开题面相同。 |
| `POST /problems/{problem_id}/submissions` | 已报名学生发送 `{revision,language,source}` 和 `Idempotency-Key`，返回 `202 {submission_id,received_at_us,official}`。 |
| `GET /scoreboard` | `200 {contest_id,frozen,rows}`，每行包含 `learner_id`、`rank`、`solved`、`penalty_minutes`。IOI 行额外包含 `total_basis_points`、`problem_basis_points`。 |
| `POST /unfreeze` | 组织者在比赛结束后解榜，成功返回 `204`。 |

发布请求至少需要 `contest_id`、`starts_at`、`ends_at`、`problems`，赛题项为 `{problem_id,revision}`。可选 `title`、`freeze_at`、`format`（默认 `ACM`，也可用 `IOI`）、`registration_opens_at`（默认 0）、`registration_closes_at`（默认比赛结束）、`spectator_scoreboard`（默认 `false`）。默认开放资格，相当于 `eligibility: {"kind":"open"}`。受限资格使用 `{"kind":"restricted","invited_students":["demo-student"]}`，也可设置同对象内的 `roster`，其 `kind` 为 `school`、`grade` 或 `class`，带 `school_id`、`academic_year`，年级范围另带 `grade`，班级范围另带 `grade` 和 `class_label`。授权与名册取发布时的快照。

赛程和报名时间为 Unix 秒，开始含边界，结束排除边界。收件返回数据库确定的 Unix 微秒。比赛结束时刻起的提交标为 `official: false`，可照常查分，但不计入排名。相同账号在同场赛事内重试同一次提交时，用相同键和原请求内容，收件编号、时间及正式标记均返回原值。同键改题、改版、改语言或改源码返回 `409`。

配置 `freeze_at` 后，从该时刻起到组织者解榜，选手和已获旁观权限的登录者只能在榜单中看到封榜前收到的正式提交。组织者可查看实时榜。选手的评测详情和编译诊断在比赛结束后才可读取，配置了封榜时还须等组织者解榜。角色不符返回 `403`，资源不可访问返回 `404`，写入与当前业务状态冲突时返回 `409`。Cookie 写请求要求匹配的 `Origin`。ACM 罚时、IOI 得分和历史邀请语义见[赛事规则](contest-core.md)。

```js
const contestUrl = `/v2/contests/${encodeURIComponent(contestId)}`;
await api(`${contestUrl}/register`, { method: "POST" });
const problemUrl = `${contestUrl}/problems/${encodeURIComponent(problemId)}`;
const problem = await api(problemUrl);
const attempt = {
  method: "POST",
  headers: { "Idempotency-Key": crypto.randomUUID() },
  json: { revision: problem.revision, language: "python3", source },
};
const receipt = await api(`${problemUrl}/submissions`, attempt);
const status = await api(`/v2/submissions/${encodeURIComponent(receipt.submission_id)}/status`);
const scoreboard = await api(`${contestUrl}/scoreboard`);
```

## 课堂教学分析

在作业 URL 后追加 `/analysis`。`GET` 读取确定性统计，`POST` 在教师主动请求建议时调用，留空请求体。两者沿用报告的教师授权和作业发布快照。角色不符返回 `403`，找不到可访问的作业返回 `404`。使用 Cookie 调用 `POST` 时要求匹配的 `Origin`。

成功响应是 `200 {aggregate,model}`。`aggregate.enrollment` 提供 `enrolled`、`submitted`、`unsubmitted`，包括已交但待判或评测系统故障的学生。整体及各标签的 `problem_count`、`attempt_count`、`learner_count`、`learner_problem_count`、`passed_learner_problem_count` 来自确定性汇总，成绩相关计数只使用有效评测结果。各标签另有 `tag` 和 `evidence_id`。

| `model.status` | 含义 |
|---|---|
| `not_requested` | 读取统计时未请求建议。 |
| `disabled` | 服务端未配置模型。 |
| `no_evidence` | 缺少可发送给模型的标签证据。 |
| `available` | `insights` 每项含 `observation`、`teaching_action` 和 `evidence_ids`，可以按证据 ID 关联本次统计。建议供教师参考。 |
| `failed` | `error` 取 `invalid_configuration`、`busy`、`timeout`、`transport`、`invalid_response` 或 `{http_status}`，统计仍可用。 |

通过 `CODENEXUS_WEB_ANALYSIS_ENDPOINT` 配置 OpenAI 兼容的完整 Chat Completions URL，`CODENEXUS_WEB_ANALYSIS_MODEL` 指定模型，`CODENEXUS_WEB_ANALYSIS_API_KEY` 按供应商要求提供。每个网关进程最多同时调用两次模型，调用超时为 10 秒。模型只接收汇总和获准的标签证据。学生标识、源码和隐藏数据保留在服务端。

```js
const analysisUrl = `${assignmentUrl}/analysis`;
const { aggregate } = await api(analysisUrl);
// On a teacher's explicit request for suggestions:
const { model } = await api(analysisUrl, { method: "POST" });
```

## 判题运维

获授权的运维教师可调用下表接口。追加 `?school_id=...` 时仅操作指定学校的课堂提交，省略该参数时使用站点运维授权。

| 请求 | 请求体与成功响应 |
|---|---|
| `GET /v2/ops/submissions/{id}` | `200`，包含 `submission_id`、`problem_id`、`revision`、`judge_revision`、`language`、`state`、`attempts`、`result`、`score_basis_points`、`rejudge_count`、`fault_count` 和 `last_fault`。 |
| `POST /v2/ops/submissions/{id}/rejudge` | 发送 `{request_id}`，新请求返回 `202 {"outcome":"requeued"}`，已受理的相同请求返回 `200 {"outcome":"already_requested"}`。 |

`last_fault` 为 `null` 或 `{attempt,reason,recorded_at}`。重判保留原提交编号、源码和收件时间。运维授权缺失返回 `403`，授权范围内找不到对应记录返回 `404`。Cookie 重判同样要求匹配的 `Origin`。

## 错误处理

客户端先检查 HTTP 状态。`204` 成功响应为空。试跑、源码回访、编译诊断、收藏、题单、教师出题、校级名册、课堂、判题运维、赛事及历史提交路由在网关处理后返回 `x-request-id`。这些路由的错误体为 `{"error":"not_found","request_id":"0123456789abcdef-0000000000000001"}` 一类 JSON，`request_id` 与响应头一致。进入路由前的网关限流、容量拒绝、可信代理头校验失败，以及试跑服务未配置时的 `404` 可返回空体。旧接口的大多数错误响应为空。

| 状态 | 新路由错误码 | 含义 |
|---|---|---|
| `400` | `invalid_request` | 非法参数、JSON 或提交字段。登录和注册 JSON 上限 8 KiB，正式交题 JSON 上限 400 KiB，源码上限 64 KiB。 |
| `401` | `unauthorized` | 登录凭据错误、缺少会话，或会话无效。浏览器可以再次读取 bootstrap 更新本地身份。 |
| `403` | `forbidden` | 要求同源的写请求缺少正确的 `Origin`，或账号缺少路由所需角色或授权。 |
| `404` | `not_found` | 题目、绑定版本、公开样例或本人记录不可见，或详情及诊断尚不可用。 |
| `405` | `method_not_allowed` | 请求方法与路由不匹配。 |
| `408` / `413` | `request_timeout` / `payload_too_large` | 读请求体超时，或请求体或试跑源码过大。 |
| `409` | `conflict` / `deadline_passed` | 请求内容与原幂等请求或已存业务对象冲突，或作业已过截止时间且禁止补交。 |
| `415` | `unsupported_media_type` | 要求 JSON 的请求缺少对应媒体类型。 |
| `422` | `unprocessable` / `language_disabled` | 语言未启用。课堂和赛事交题返回 `language_disabled` 和请求 ID，公开练习交题返回 `{"error":"language_disabled"}`。 |
| `429` | `rate_limited` | 网关流量达到配额时按 `Retry-After` 的秒数重试。账号已有试跑正在执行时，也可等当前试跑结束再发起。 |
| `502` / `503` | `request_failed` / `unavailable` | 网关收到了不符合登录协议的上游成功响应，或队列、数据库、上游服务暂不可用。 |

API 响应使用 `Cache-Control: no-store`。网关默认用 TCP 对端地址限流。若部署了反向代理，只有 TCP 对端匹配 `CODENEXUS_WEB_TRUSTED_PROXY` 时，网关才接受一条有效的 `X-CodeNexus-Client-IP`。配置为受信任的代理必须用实际客户端地址覆盖该请求头。

Web 网关和 status 配置相同的 `CODENEXUS_INTERNAL_AUTH_TOKEN` 时，网关会把已验证的客户端地址随注册、登录请求转发给 status，两个服务都按该客户端地址限流。status 对除 `GET /healthz` 外的请求验证内部凭证。独立运行且未配置凭证的 status 仅允许回环监听，按 TCP 对端限流。status 监听非回环地址需要同时配置内部凭证和 `CODENEXUS_STATUS_ALLOW_NON_LOOPBACK=1`。

## 历史提交

`GET /v2/me/legacy-submissions?instance=…` 读取当前账号关联到导入实例、且题目仍公开的历史记录。响应为 `200 {entries,next}`，每项包含 `source_id`、`problem_id`、`submitted_at`、`language`、`status`、`source_score`。时间文本、判定和可空分数沿用来源站点的数据含义。每页按 `source_id` 倒序，`limit` 取 1–100，默认 25。继续翻页时保留 `instance`，将 `next` 作为 `before`，直到 `next` 为 `null`。

## 当前 HTTP 范围

浏览器 HTTP 已覆盖公开刷题、教师出题、校级名册、单题课堂作业、提交重判、赛事和教学分析。以下接口补充这些入口。

- 公开练习榜及已登录学生的班级榜见[排行榜](rankings.md)。
- 多题作业的草稿、发布、补交规则和成绩汇总见[多题作业](multi-assignments.md)。
- 教师提交参考解和复核结构相似候选见[相似题接口](similarity-api.md)。
- 草稿判题模式、checker 与交互样例行为及按范围校正重判见[判题配置与校正重判](judge-admin-api.md)。
- 前端目录结构、12 个视图覆盖清单、Chrome 109+ / 局域网 HTTP 兼容方案及多格式题目快捷导入见[Web 前端与导题说明](frontend-guide.md)。

历史导入由 Rust 内核和迁移脚本处理。个人提交历史可包含课堂或比赛场景的记录，导入的历史成绩通过独立路由读取。相关内核能力见 [Rust 后端集成](backend-integration.md#可调用入口)。
