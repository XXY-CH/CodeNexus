# CodeNexus HTTP 接入

网页从同源的 `codenexus-web` 加载。使用 `/v2/browser/*` 管理登录状态，使用现有 `/v2/*` 读取题库、提交和查分。机器可读的接口规格见 [OpenAPI 3.1](openapi.yaml)。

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
| `GET /v2/browser/bootstrap` | `200`，`{"viewer":null,"entries":["practice"]}` 或 `{"viewer":{"id":"demo-student","role":"student"},"entries":["practice"]}`。无效 Cookie 会被清除。 |
| `POST /v2/browser/students` | 发送 `{"id":"demo-student","password":"demo-password"}`，返回 `201 {}`。随后调用登录。 |
| `POST /v2/browser/session` | 发送相同结构的凭据，返回 `204`，设置会话 Cookie。再读取 bootstrap 获取身份。 |
| `DELETE /v2/browser/session` | 返回 `204`，撤销当前 Cookie 对应会话并清除 Cookie。重复注销仍可成功。 |

浏览器使用相对 URL 和同源凭据。登录设置 `__Host-codenexus_session`，属性为 `Secure; HttpOnly; SameSite=Lax; Path=/`。数据库中的会话有效期为 12 小时。使用浏览器自动附带的 `Origin`，浏览器会话写请求和使用 Cookie 鉴权的交题请求要求它与配置完全匹配。前端直接使用浏览器管理的 Cookie。对网关发送显式 `Authorization` 时，旧接口优先使用该请求头，即使其值无效。

`viewer.role` 取 `student` 或 `teacher`。学生可自助注册，教师账号由可信配置流程创建。游客可读公开题面和语言配置。个人状态、详情、历史和进度以当前账号为准，教师身份自身不授予读取别人的提交的权限。站点运维与校级权限由服务端另行判定。当前唯一入口为 `practice`，游客也会收到该值。

直接接入 `codenexus-status` 的客户端向 `POST /v2/sessions` 发送同样的登录 JSON，读取 `200 {"token":"…"}`，再以 `Authorization: Bearer <token>` 调用个人接口。`POST /v2/students` 提供相同的注册操作。旧路由也可经网关使用，浏览器登录和注销使用上表的会话路由。

## 刷题和查分

| 请求 | 响应与页面行为 |
|---|---|
| `GET /v2/problems` | `{problems,next}`。题目按 ID 升序，字段为 `problem_id`、`revision`、`title`、`difficulty`、`color`、`tags`。公开筛选可组合 `id`、`title`、`tag`、`difficulty`。标题按忽略大小写的字面子串匹配。登录后可追加 `progress=unattempted\|attempted\|solved` 或旧参数 `solved=true\|false`，二者只能选一个。 |
| `GET /v2/problems/{id}` | 题库条目的字段，加上 `statement`、`samples`（每项有 `id`、`input`、`expected`）以及 `limits`（`time_ms`、`memory_mib`）。 |
| `GET /v2/judge/languages` | `{languages}`，包含当前开放交题的语言标识，例如 `python3`、`cpp`。 |
| `POST /v2/practice/submissions` | 发送 `problem_id`、`revision`、`language`、`source`、`request_id`。收到 `202 {submission_id}` 后开始查分。 |
| `GET /v2/submissions/{id}/status` | `{submission_id,problem_id,revision,state,result,score_basis_points}`。`state` 取 `queued`、`running`、`finished`。终态前分数和判定可能为 `null`，满分为 10000 基点。 |
| `GET /v2/submissions/{id}/details` | `{attempt,revision,verdict,score_basis_points,groups,cases}`。详情包含当前评测版本、组得分及逐点状态、判定、可用的毫秒耗时和字节内存。详情缺失、当前不可见或无权访问都返回 `404`。 |
| `GET /v2/me/submissions` | `{entries,next}`。每项在状态字段之外含 `received_at`（Unix 秒）、`language` 和 `context`（`public`、`assignment`、`contest`）。按接收时间倒序，同秒按提交 ID 倒序。 |
| `GET /v2/me/profile` | `{user_id,public_solved,level,color,remaining_to_next,solved_by_difficulty}`。统计当前公开题的去重通过题数，省略的难度按零处理。达到最高等级时 `remaining_to_next` 为 `null`。 |

目录、历史的 `limit` 均为 1–100，默认 25。`next: null` 表示到末页。目录维持原筛选，把上一页的 `next` URL 编码后填入 `after`。历史把原样的游标放进 `before`，由 URL 查询工具统一编码。所有题目 ID 与提交 ID 都作为单个路径段编码。

提交引用题面携带的当前 `revision`。同一账号重试同一次提交时复用 `request_id` 和原请求内容，服务会返回原 `submission_id`。重新提交修改后的代码使用新 `request_id`。查询判题状态直到 `finished` 后停止轮询，此时可按需读取详情。比赛记录遵循赛事可见性规则，终态的详情仍可能不可见。

以下代码可从网关提供的页面调用。先读取 bootstrap，注册后登录，再读取当前题面的版本。保留传入 `submit` 的对象，网络结果不确定时用同一个对象重试。

```js
async function api(path, { method = "GET", json } = {}) {
  const response = await fetch(path, {
    method,
    credentials: "same-origin",
    ...(json === undefined ? {} : {
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(json),
    }),
  });
  if (!response.ok) {
    const body = await response.text();
    throw Object.assign(new Error(`HTTP ${response.status}`), {
      status: response.status,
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

## 错误处理

客户端先检查 HTTP 状态。大多数错误响应为空，即使响应声明了 `application/json`，`204` 成功响应也为空。

| 状态 | 含义 |
|---|---|
| `400` | 非法请求参数、JSON 或提交字段。登录和注册 JSON 上限 8 KiB，交题 JSON 上限 400 KiB，源码上限 64 KiB，按 UTF-8 字节计算。 |
| `401` | 登录凭据错误、缺少会话，或会话无效。浏览器可以再次读取 bootstrap 更新本地身份。 |
| `403` | 要求同源的写请求缺少正确的 `Origin`。 |
| `404` | 题目、指定提交版本或本人记录不可见，或详情还不可用。 |
| `408` / `413` | 读请求体超时或请求体过大。 |
| `409` | 注册账号 ID 不可用，或交题请求 ID 已用于不同的内容。 |
| `422` | `{"error":"language_disabled"}`。刷新语言列表。 |
| `429` | 请求达到流量配额。按照 `Retry-After` 的秒数重试。网关分别给认证、查分和其他请求分配额度。 |
| `502` / `503` | 网关收到了不符合登录协议的上游成功响应，或队列、数据库、上游服务暂不可用。 |

API 响应使用 `Cache-Control: no-store`。若入口按真实客户端地址执行认证限流，网关只在 TCP 对端匹配 `CODENEXUS_WEB_TRUSTED_PROXY` 时信任 `X-CodeNexus-Client-IP`，该代理应覆盖客户端传入的同名请求头。

## 当前 HTTP 范围

收藏和个人题单、源码回访、编译诊断、公开样例试跑、课堂、比赛管理及站点运维仍通过 Rust 内核能力接入，当前没有对应的浏览器 HTTP 契约。个人历史可出现课堂或比赛场景的记录。相关内核能力见 [Rust 后端集成](backend-integration.md#可调用入口)。
