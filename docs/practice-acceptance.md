# 公开刷题验收与非判题性能

2026-12-04，本地 PostgreSQL 16.16、4 vCPU Docker、release 构建。功能验收用真实 Python Worker 出分。性能验收终点分别取 HTTP 响应、内核调用返回或事务提交，计时阶段关闭 Worker。

## 学生刷题

学生可以自助注册，无须绑定班级。教师账号由可信配置端调用 `Store::create_account` 创建。配置端可调用 `Store::publish` 固定测试数据，再用 `Store::publish_public_problem` 指定公开版本、题面、难度、标签和样例。旧库激活的判题版本也须显式选择公开题面。公开样例由发布者单独提供，数据库中的判题用例仅供 Worker 使用。

启动命令及 Python 判题验收见[本地启动与验收](backend-integration.md#本地启动与验收)。正式交题、本人提交状态与判题详情、个人历史与等级需使用 `Authorization: Bearer <token>`。公开目录的个人进度筛选也需要登录。

| HTTP 接口 | 客户端行为 |
|---|---|
| `POST /v2/students` | 发送 `id`、`password` 创建个人学生账号，成功返回 201，ID 已占用返回 409。 |
| `POST /v2/sessions` | 发送 JSON 字段 `id`、`password`，成功返回 200 和 `{"token":"…"}`，凭据无效返回 401。 |
| `GET /v2/problems` | 游客可组合 `id`、`title`（忽略大小写的字面子串）、`tag`、`difficulty`。登录后可追加 `progress=unattempted/attempted/solved`，或使用旧参数 `solved=true/false`。`limit` 为 1–100。把 `next` 的值 URL 编码后传给 `after` 取下一页。 |
| `GET /v2/problems/{id}` | 取得题面、当前版本、公开样例和资源配置。每例时限读取 `language_time_ms?.[language] ?? limits.time_ms`。 |
| `GET /v2/judge/languages` | 公开读取本部署接受的新提交语言。响应形如 `{"languages":["python3","cpp"]}`。 |
| `POST /v2/practice/submissions` | 发送 JSON 字段 `problem_id`、题面返回的 `revision`、`language`、`source`、`request_id`。收到 202 和 `{"submission_id":"…"}` 表示提交和任务已经持久化。同一账号重试同一提交时复用 `request_id`，收到原提交编号。改码重新提交使用新值。相同键对应不同内容返回 409，未公开版本返回 404。使用停用语言发起新提交时返回 422 和 `{"error":"language_disabled"}`。 |
| `GET /v2/submissions/{id}/status` | 用回执的 `submission_id` 查看本人提交。`state` 取 `queued`、`running` 或 `finished`。读取 `result` 和 `score_basis_points` 获取可用的判定及分数，满分为 10000 基点。 |
| `GET /v2/submissions/{id}/details` | 读取本人当前已有的逐点判题明细。尚未生成、旧记录缺少逐点数据或没有权限时返回 404。参见[判题详情规则](backend-integration.md#应答与验收)。 |
| `GET /v2/me/submissions` | 本人各场景的提交按接收时间倒序，同秒按提交 ID 倒序。传入 `limit` 和上一页 `next` 对应的 `before` 游标可继续翻页。 |
| `GET /v2/me/profile` | 返回当前公开练习的去重通过数、等级、颜色、距下一级的题数，以及 `solved_by_difficulty` 各难度通过数。缺省难度计为零。按 `progress=solved` 可回访已通过的题。 |

交题的 `language` 使用语言接口给出的值。`source` 最多 64 KiB，交题 JSON 请求体最多 400 KiB，注册与登录的 JSON 请求体最多 8 KiB。HTTP 服务对请求体过大返回 413，读取请求体超时返回 408。业务错误响应可能为空，客户端先根据 HTTP 状态处理。

后端以当前会话的 `Principal` 调用 `Store::create_problem_list`、`rename_problem_list`、`delete_problem_list` 和 `my_problem_lists` 管理个人题单。题单键在本人账户内唯一。`save_problem`、`remove_saved_problem` 和 `saved_problems` 接受 `ProblemShelf::Favorites` 或 `ProblemShelf::List(key)`。重复保存返回成功，题目或题单不可见时返回 `false`。读取使用当前公开版本，收藏中的题目下架后随即从结果和游标中消失。`python3 scripts/verify_core.py --only collections` 使用 PostgreSQL 验证这组接口。

公开题库的个人进度、按难度统计和 `public_solved_count` 采用同一份记录。线上公开练习的 AC 和已显式确认的 UOJ 公开练习 AC 按在线题号去重，等级只计当前公开题目。

`tests/practice_http.rs` 验证学生自助注册、教师账号冲突、游客按标题找题、个人筛选鉴权，以及一次真实 Python WA 和一次 AC 后的进度变化、历史与难度统计。它还核对首次公开前不可提交、样例内容、两个请求并发重试只写入一次、改码重用键返回冲突和排队状态。`scripts/verify_personal_http.py` 另检查撤销会话、跨用户游标、同秒翻页、运行中与排队中记录。v2.0.2 使用 Chromium 和 WebKit 核对九语言时限、样例与正式提交。[浏览器复验](v2.0.0-refactor.md#验收)

集成版的 `scripts/verify_core.py` 共记录 58 次测试通过，包含一个子进程测试辅助项，使用临时数据库、原 UOJ DDL、合成数据及本地判题镜像。容量基准单独执行。生产快照仍待验证。需求覆盖范围见[场景清单](oj-scenario-audit.md)。

## 登录与注册流量

`POST /v2/students` 和 `POST /v2/sessions` 共用独立的请求体并发额度、工作线程和有界队列。交题与个人查询保有自己的工作队列，查分仍使用专用队列。所有请求共享监听连接数上限与数据库实例。

| 环境变量 | 默认值 | 含义 |
|---|---:|---|
| `CODENEXUS_AUTH_WORKERS` | 2 | 认证工作线程数 |
| `CODENEXUS_AUTH_QUEUE` | 64 | 等待认证工作线程的请求数 |
| `CODENEXUS_AUTH_UPLOADS` | 16 | 同时读取的认证请求体数 |
| `CODENEXUS_AUTH_RATE` | 16 | 每个来源桶每秒恢复的请求额度 |
| `CODENEXUS_AUTH_BURST` | 64 | 每个来源桶的初始和最大额度 |
| `CODENEXUS_AUTH_PEERS` | 16,384 | 每个进程保留的对端 IP 数量上限 |

认证请求在读取请求体前扣减额度，收到 `429` 时按 `Retry-After` 的秒数重试。认证队列或请求体并发额度已满、对端表已满、后端处理不可用时返回 `503`。对端表容量不足时可回收额度已恢复的记录。

直连 status 按 TCP 对端地址归桶。网关与 status 共享 `CODENEXUS_INTERNAL_AUTH_TOKEN` 时，status 使用网关核验并转发的客户端地址。`X-Forwarded-For` 不参与取址。多个学生共用同一 IPv4 出口或非回环 IPv6 /64 时仍会共享配额，速率与突发值应结合学校集中登录人数设置。多进程分别维护额度，同一进程的多个监听共享额度。详见[部署容量与连接预算](deployment-capacity.md)。

`python3 scripts/verify_auth_http.py` 使用 release 服务和临时 PostgreSQL 验证认证队列满时返回 `503`，同时交题返回 `202` 且数据库写入判题任务。脚本也确认正常注册和登录、同一对端跨两个认证路由共享额度、`429` 的重试时间及额度恢复。

## 300 并发与 100 倍目标

| 对照项 | 基线 | 候选 | 加速 |
|---|---:|---:|---:|
| 300 人查分，内核 p95 | 147.87 ms | 2.25 ms | 65.6× |
| 300 份公开练习入队，整批事务确认 | 127.19 ms | 8.19 ms | 15.5× |
| 300 人读取同一份热榜，整批返回 | 67.80 ms | 0.643 ms | 105.4× |
| 300 个独立 HTTP 交题，确认 p95 | 173.34 ms | 76.32 ms | 2.27× |
| 300 个独立 HTTP 交题，`788cb87` 与请求合批版，确认 p95 | 80.30 ms | 23.40 ms | 3.43× |
| 300 个独立 HTTP 交题，`788cb87` 与集成版，确认 p95 | 79.72 ms | 23.29 ms | 3.42× |

集成版复测沿用 A/B/B/A 和每阶段三轮的口径。3,600 次请求零错误，基线与候选 p99 分别为 83.52 和 24.77 ms。

查分用两条数据库连接，三个交错轮次取中位数，身份和归属均逐条核验。内核入队沿用既有对照，四连接逐笔提交对一个预组批次，事务提交后另行核对 300 条记录和任务。HTTP 写入另测独立请求，四条数据库连接，基线和候选各跑三轮，分别取中位数。合并提交及任务写入后，三轮 HTTP p99 为 87.15、80.01、81.21 ms，900 个响应均成功。该对照按先基线后候选的次序执行。

请求合批对照使用 `--baseline` 提供上一版 release 服务。A/B/B/A 各阶段测三轮，每轮 300 个独立 HTTP 请求，数据库确认后逐个核对提交号、作者与任务。3,600 次请求均成功。两版各六轮的 p50 中位数分别为 45.58 和 15.94 ms，p99 为 85.56 和 25.29 ms。此项在集成本轮业务改动前测量。

热榜有 1,000 名选手、24,000 条已判记录。300 名已认证观众的调用同时备好，基线在一条数据库连接上逐个读取热缓存，候选在同一连接上批量核验参赛身份和榜单版本，按权限共享冻结榜或全榜。交错执行五轮取整批耗时中位数，验证每个返回的 1,000 行。此项仅覆盖内核热读，组批等待、HTTP 传输和浏览器绘制另需计时。原有重算榜单对单次热读取的 p50、p95 加速分别为 103.9×、85.1×。

本机 30,000 个预热 HTTP 长连接每 2.5 秒错峰查分，60 秒完成 720,000 次，零错误，p95 为 2.02 ms，p99 为 7.02 ms。三轮 30,000 人同步查分的 p99 为 410.58、594.90、497.25 ms。容量结论覆盖已登录者查询本人状态。

## 复跑

正式出分验收需配置[原生判题节点](native-judge.md)。临时 PostgreSQL 由 Docker 启动。构建和脚本需要 Rust、Python。3 万连接另需 Go 及充足的文件描述符。脚本创建临时数据库并在结束时清理。

```sh
cargo build --release --locked --bins
python3 scripts/verify_personal_http.py
python3 scripts/verify_auth_http.py
python3 scripts/bench_practice_http.py
python3 scripts/bench_nonjudge.py
python3 scripts/bench_status_http.py --connections 300 30000 --rounds 3 --sustained-reads 100 --poll-rounds 24
```

`bench_nonjudge.py` 按原有基线检查内核查分、批量入队、单次热榜和新增的 300 人热榜，任一已测加速项低于 100 倍即返回非零。本轮门槛未通过。独立 HTTP 写入和 3 万 HTTP 连接使用各自脚本验收。全站仍缺课堂、赛事等入口的独立 HTTP 延迟对照。
