# CodeNexus V2 后端构建计划与交付记录

## v2.0.2 部署状态

- `crates/web` 提供同源网关。单教师使用同库本地业务域和五个常驻服务，独立域集群使用四个逻辑库与 Redis Streams。[部署与升级](v2.0.0-refactor.md)
- Worker 和 Samples 使用专用 Linux 主机或 VM 上的 nsjail、cgroups v2 与 Rust 监督器。迁移 12 将时限策略固定在题目版本。正式任务、样例和自测均按语言计算 CPU 预算。[节点装配与标定](native-judge.md)
- 现行验收覆盖九语言浏览器操作、迁移、权限、停服和事件恢复。[场景验收](oj-scenario-audit.md)

## 早期规划和阶段验收

以下各阶段保留当时的设计、Docker 对照环境和原始测量值。

**第一阶段实现进度**：同源网关和浏览器会话接口已可联调。[浏览器接口与示例](backend-api.md) · [OpenAPI](openapi.yaml) · [Core 接口](core-api.md) · [Web 前端与导题说明](frontend-guide.md)。`scripts/verify_web.py` 已用临时 PostgreSQL 和真实 Python Worker 验证注册、WA 后 AC、个人历史、跨账号限制与注销；Firefox 已单独验过 cookie 登录、刷新和注销。`prototype/` 前端已完成全部阶段 HTTP 接口接入、Chrome 109+ / 非 HTTPS 局域网兼容与多格式题包快捷导入，并在真实 PostgreSQL 与 `codenexus-web` 上通过端到端浏览器联调。

本地 release 版本在同一临时库上对 300 个预热连接执行同步查分。按直连、网关、网关、直连顺序，各阶段三轮，合计 3,600 次请求零错误。按各组六轮的分位数取中位数，直连 p95/p99 为 6.43/6.48 ms，网关为 7.85/7.94 ms。此项约为直连的 1.22 倍；下文的 1.2 倍目标仍待达到。八进程网关的 30,000 已登录连接同步和错峰查分结果见[同步查分复测](poll-review.md)。

首个 PR 交付公开刷题的浏览器接入所需后端。无班级学生可以注册、登录、刷新恢复会话，从公开题库提交 Python 源码，并凭回执查看判定和个人记录。首发再完成 IDE 公开样例、教师出题和一个真实班级的单题作业。赛事安排在第二版。生产 UOJ 对账是旧站切换的前置条件。

计划依据 `v2-planning` 的 `docs/requirements/codenexus-v2.md`、`docs/plans/codenexus-v2.md`、[Web 前端实现](../prototype/app.js) 和 [Core 接入文档](backend-integration.md)。现阶段前端页面已全部接入同源 HTTP 与 Cookie 会话（见 [Web 前端指南](frontend-guide.md)），接口契约与权限以 Core 的授权、数据和事务行为为准。

## 运行和路由

在当前 Rust crate 增加 `codenexus-web` Axum 二进制，直接调用同版本的 Core。单站以一个 HTTPS 入口部署，入口将全部请求送到 Axum。Axum 提供浏览器静态资源、浏览器会话接口和新增业务路由。原有 HTTP 路由按方法和完整路径匹配，从 Axum 流式反代到仅监听私网回环的 `codenexus-status`。开发环境也通过这一入口访问前端和 API。未知 `/v2/` 路径返回 404，浏览器页面回退规则只用于页面 GET。

既有客户端继续使用原 URL、Bearer、状态码、请求体与响应。Axum 对现有 API 保留查询串、编码路径、响应体和 `Retry-After`，清理逐跳头。原有路由单独使用有界上游连接池，查分与认证/其他请求分配独立配额。已有查分在 Hyper 中继续合批。反代层只转发查分，直接使用 Hyper 验证凭据与读库。Axum 新增业务调用通过独立有界阻塞线程和可复用的同步 `Store` 连接执行。连接预算包含 Hyper 各池、Axum、Worker 和运维连接，按测得的占用部署。

沿用 PostgreSQL 16。发布时先运行 `codenexus-init`，再启动 Hyper、Axum 和独立的 `codenexus-worker`。Worker 与后续样例执行进程使用各自容量和 Docker 访问权限。只有 HTTPS 入口对外，Web 进程不持有 Docker socket。先用单站预发验证升级和回滚，版本锁定到同一份构建，schema 更新在发布作业处理。保持 HTTP 合约与相邻版本兼容，通过切回上一版 Web 路由和二进制回滚接入层。生产变更前验证数据库备份恢复。

## 第一阶段 · 首个 PR

1. 在 `Cargo.toml` 加 Axum 和所需代理依赖，同步锁文件。新增 `src/bin/codenexus-web.rs`、同源路由测试和本地启动说明。先接通现有注册、登录、题库、公开交题、判定和个人历史接口。部署测试固定一题及一个已知答案，使用临时 PostgreSQL 与真实 Python Worker。
2. 新增 `POST /v2/browser/students` 和 `POST /v2/browser/session`，对应转发到 Hyper 的 `POST /v2/students` 和 `POST /v2/sessions`。浏览器登录仅收到状态和会话 cookie。cookie 使用 `Secure`、`HttpOnly`、`SameSite=Lax`、`Path=/` 和 `__Host-` 前缀，浏览器端不持久化 Bearer；服务器端时效以 Core 会话为准。`DELETE /v2/browser/session` 调用 `close_session` 后清除 cookie。会话已失效时也允许清除。
3. 新增 `GET /v2/browser/bootstrap`。无会话返回游客态，失效会话清 cookie 后返回游客态，有效会话以 `session_principal` 返回账号 ID、角色及允许显示的入口。首期仅接入公开练习，教学阶段用 `my_classes` 和当前授权用于导航。普通教师、校级管理员和站点运维仍使用教师登录角色。每项业务重新用 Core 授权，URL 中的 `persona`、学校、班级或提交人字段不参与构造身份。
4. 旧路由有显式 `Authorization` 时按原行为转发，且不混用 cookie。无 Authorization 时，Axum 将有效格式的本站会话 cookie 转为 Bearer 带给 Hyper。所有浏览器注册、登录及用 cookie 发起的写操作校验 `Origin` 与配置的 HTTPS 源相同，拒绝跨站或缺少 Origin 的请求。个人及会话响应使用 `Cache-Control: no-store`。入口以实际客户端地址限流，忽略外部自带的转发标头。Hyper 按 TCP 对端的配额此时限制整个可信上游，结合外层每客户端配额和压测调整并记录。维持原请求体限额和超时。

合并前使用同源请求跑通游客筛题、注册、登录、WA→AC、同题去重、刷新回执和历史、注销及旧 token 失效。验收还覆盖两个学生相互读取回执、跨站写入、过期会话、显式 Bearer 客户端、分页及特殊编码题号。浏览器接线随后独立联调，首个 PR 的 HTTP 验证不等于页面已接通。复跑 `verify_personal_http.py` 和 `verify_auth_http.py`，另增加走真实 Axum 代理的一份相同契约测试，执行混合认证与查分的延迟对照。

## 页面接入

下表对应设计阶段的路由映射（“已有”指 Hyper 原生提供的 HTTP，“新增”指 `codenexus-web` 补齐的接口；表中全部能力现已落地并在 `prototype/` 页面中完成接入）。

| 前端入口 | HTTP 与 Core 接入 |
|---|---|
| 登录、导航与身份 | 新增浏览器注册、登录、退出和 bootstrap。Core 使用 `register_student`、`open_session`、`session_principal`、`close_session`。可信配置作业负责教师建号、设校级管理员和站点运维。 |
| 题库、读题与 IDE | 已有 `GET /v2/problems`、`GET /v2/problems/{id}`、`GET /v2/judge/languages`。沿用筛选和分页。新增 `GET /v2/classes/{class}/assignments/{assignment}/problem` 和 `GET /v2/contests/{contest}/problems/{id}` 调用 `scoped_problem` 读场景内固定版本。试跑使用后述 `/v2/sample-runs`。Markdown 按安全格式渲染，旧 HTML 及运行输出以文本显示。 |
| IDE 正式提交与结果 | 已有公开 `POST /v2/practice/submissions` 和 `GET /v2/submissions/{id}/status`、`/details`。新增 `GET /v2/submissions/{id}/source`、`/compilation-diagnostic` 调用 `own_submission_source`、`own_compilation_diagnostic`。对赛事诊断复用赛事详情的可见性规则并验证封榜窗口。课堂和比赛用各自场景路由交题。 |
| 个人、收藏与题单 | 已有 `GET /v2/me/profile` 和 `GET /v2/me/submissions`。新增 `/v2/me/favorites`、`/v2/me/problem-lists` 及题单内题目增删，用 `ProblemShelf` 和个人题单方法。新增 `GET /v2/me/legacy-submissions` 调用 `legacy_history` 读取当前账号已映射历史。 |
| 教师出题 | 新增 `/v2/teacher/problems/{id}/draft` 的读写及 `/publish`、`/publication`；由 Core 草稿、发布和公开规则处理题面、难度、标签、限额及固定版本。`teacher_problem_revisions` 供教师选择版本。上传隐藏用例适用 [题包限额](judge-operations.md#题包大小)，返回面向学生的 DTO 只含题面和公开样例。 |
| 班级、布置作业、核分及名册 | 新增 `GET /v2/me/classes`、`GET/POST /v2/classes/{class}/assignments`，作业详情下提供 `POST /submissions` 和 `GET /grade`、`/report`、`/report.csv`、`/submissions/{id}/source`。调用 `my_classes`、`my_assignments`、`assignment_detail`、`publish_roster_assignment`、`enqueue_assignment`、`my_assignment_grade`、`assignment_report`、`export_assignment_grades_csv` 和教师查提交方法。学校名册入口按学校与学年调用 `roster_snapshot`、`initialize_roster`、`promote_roster`、`regroup_roster`。 |
| 比赛目录、创建、报名、成绩 | 新增 `GET/POST /v2/contests`、`GET /v2/contests/{contest}`，以及比赛详情下的 `POST /registration`、`/submissions`、`/unfreeze` 和 `GET /scoreboard`。使用 `contests`、`contest_info`、`publish_contest_with_options` 或 `publish_contest_with_eligibility`、`register_contest`、`enqueue_contest`、`contest_scoreboard` 或 `spectator_scoreboard`、`unfreeze_contest`。 |
| 排名、相似题与多题作业 | HTTP 已提供[公开练习和班级排名](rankings.md)、[教师结构相似题复核](similarity-api.md)及[多题作业](multi-assignments.md)。多题作业支持草稿、固定题版、可配置补交及按题和按人成绩。全站搜索待定。 |

### 提交收件与错误

公开练习沿用 `request_id` 的收件契约。同一账号重试同一正文返回原编号，改码换新键。课堂和比赛先解析会话、场景和固定版本，再由 `scoped_problem` 构造 `AuthorizedProblem` 并用 `ide::submit` 生成 `FormalSubmission`。新增后端持久化收件层，以账号、操作、场景和客户端请求键约束唯一性，原子记录请求摘要、服务端分配的 `JobReceipt` 和正式入队结果。为此扩展事务入口，复用 Core 入队检查及比赛数据库时间。先定义断线重试语义，避免先写回执后交题造成悬挂或在截止边界重置时间。相同请求重放回原编号，同键不同内容返回 409。

新 API 使用稳定机器码和相关请求编号。无效输入 400，无会话 401，明确拒绝某类操作 403，越权对象读取与对象不存在同为 404，版本或键冲突 409，超限 413，禁用语言 422，限率 429，池满和依赖故障 503。正式交题只有完成持久化才返回 202。根据 Core 类型分类，缺少类型的失败在对应边界加有限的类型化结果。已有 HTTP 继续使用原响应。内部错误、判题私有字段、会话和源码不写入访问日志。

## 后续阶段与验收

### 第二阶段 · IDE、收藏与正式判题恢复

**后端交付结果**：已提供同源样例试跑与回查、本人源码和编译诊断、收藏和个人题单管理。配置及字段见[HTTP 接口](backend-api.md)。`python3 -B scripts/verify_web_phase2.py` 使用临时 PostgreSQL、独立样例服务及真实 Docker，覆盖跨账号访问、试跑与正式提交的故障隔离、旧收据恢复、题单管理和分页。在 Firefox 中使用同源 fetch 已验证更改源码后试跑由 WA 转为 AC，并收藏成功；`prototype/` 前端已完成按钮接线、编辑器草稿保留与同源端到端联调，新增接口的预发容量测试仍待验收。

依赖第一阶段的浏览器身份及代理。通过 `POST /v2/sample-runs` 接收题号、绑定版本、场景 ID、公开样例 ID、语言和源码。Web 进程通过仅服务端可访问的接口转交专用样例执行进程。该进程用会话及 `prepare_scoped_sample` 从数据库解析权限、已启用语言、公开样例和资源限额，释放数据库连接后用独立的有界执行池调用 `PreparedSample::execute`，完成后用 `save_sample_result` 持久化。学生用 `GET /v2/sample-runs/{id}` 调用 `sample_result` 回查。只接受已登录学生；场景资格仍由 Core 决定。

首版同步等待一次有界试跑，成功时返回已保存的编号和结果。源码沿用 64 KiB，样例输出沿用 Core 的 64 KiB 上限。执行进程使用本地固定镜像，沿用无网络、CPU、内存、进程数和运行时约束，给 C++ 编译及 Docker 调用设单独预算。上线前用压测确定全局执行位和每用户限额。每个用户仅允许一个并发试跑，首版满载立即返回 429 或 503，且保留正式 Worker 容量。试跑超时或断线允许主动再跑，首版无需跨断线恢复排队；提交回执的持久化和幂等按正式交题契约验收。

验证已知正确输出、首个差异、C++ 编译错误、超时及沙箱故障。传入任意样例 ID、伪造版本或访问他人编号时不能得到他人数据或隐藏用例。公开样例按指定版本执行文本比较、checker 或交互协议。正式成绩仍由正式题包判定。浏览器联调覆盖继续改码、视图切换保留草稿、刷新可查和按题收藏。停止正式 Worker 后恢复，验证已收件任务用原编号出分。部署 C++ 时用 `--enable-cpp` 和 `--check-languages` 验证本地镜像配置，再发真实 C++ 提交。

### 第三阶段 · 教师出题与班级首发

**后端交付结果**：教师出题和发布、学年名册与分班、课堂收件及成绩报告均已提供 HTTP。校级和站点运维教师可按授权范围查询提交、按请求键发起单条重判。已有权限的旧作业沿用发布时的名册。用 `python3 -B scripts/verify_web_phase3.py` 可在两校测试数据上复验按时与补交、未交学生、隐藏用例、CSV、跨校访问及重判。另用 `python3 scripts/verify_core.py --only classroom_receipts` 验证并发收件。普通注册只创建学生；真实班级试用前须由可信配置端建教师账号并授予校级管理权限。`prototype/` 前端页面已全部接通并在真实 PostgreSQL 与 `codenexus-web` 上验证；真实学校试用和预发容量验证仍待执行。

依赖浏览器身份、场景读题及持久化收件。可信配置人员创建测试学校、教师和管理员。管理员录入学年名册与任课关系，Core 管理分班、同年重组及升学快照。教师发布题包、公开题和单题作业。作业固定发布时的题目版本、名册和教师授权。教学 HTTP 只接受获授权班级，教师报告、CSV 和源码读取沿用课堂快照边界。无作者私题用可信配置按教师和版本设置 `set_legacy_problem_grant`。出题响应和公开详情按各自 DTO 组装。

用两所学校演示越权失败、校级授权撤销、旧作业任课教师报告仍可见。用三个学生验收截止前最好成绩、迟交及未交，另验收待判、系统故障、同分按服务端收件时间及旧题版。CSV 对账报告行数和分值，考虑表格公式字段转义。发布修订后，旧提交和课堂仍可解释。完成浏览器操作并用真实 Worker 出分后交付班级试用。

运维接口提供按编号查询和重判，并提供[按范围校正判题版本](judge-admin-api.md)。校级只覆盖本校课堂，站点运维权限单独授权。验证旧租约收回、同键重试、待判期间的计分和原编号追踪。记录每路由错误率与延迟、队列长度和最老任务、租约超时、Worker 系统故障、重判次数及数据库连接占用。健康检查分别覆盖进程、数据库可读和 Worker 真正消费任务。

### 第四阶段 · 赛事与教学分析

**后端交付结果**：HTTP 已接入赛事目录、规则、报名资格、教师发布、固定版本读题、幂等交题、ACM／IOI 榜单、冻结与赛后解榜。课堂分析的 GET 返回聚合统计；教师显式 POST 时才会使用配置的模型。模型调用在聚合查询完成后通过独立、有界的任务执行。已映射 UOJ 账号可通过 `GET /v2/me/legacy-submissions` 按来源实例分页查询本人仍可见的历史。

构建 release 二进制后，执行 `python3 -B scripts/verify_web_phase4.py`。测试通过真实 PostgreSQL 和 Docker Worker 核对正式赛与补题的归属、ACM 罚时、IOI 部分分及解榜后的成绩，并通过本地模型服务验证教学建议和故障降级。前端 HTTP 调用契约见[HTTP 接口](backend-api.md)与 [Web 前端指南](frontend-guide.md)。前端页面接线已完成，真实模型服务、预发混合负载和生产快照对账仍需按上线清单分别验收。

赛事依赖场景收件和教师版出题。先接 ACM 目录、报名、资格、读题、交题、冻结和解榜，使用两人两题手算名次。验证选手、组织者和旁观者在不同状态下的视图，赛后补题不改正式名次，旧邀请挂起和逐人确认遵循 [赛事规则](contest-core.md)。IOI 的 Core 可用，页面与 HTTP 在 ACM 通过后增加分数制验收。热榜采用 `contest_scoreboard_batch` 前须测量 HTTP 组批等待和权限分桶。

教学分析依赖第三阶段的真实课堂报告。由教师显式请求，普通报告先独立可用。将当前 `assignment_analysis` 的聚合读取和 `InsightProvider` 调用拆开，归还数据库连接后，由有界任务调用模型。模型配置由服务器提供，只传标签聚合及证据标识，学生标识、源码和隐藏数据留在本地。复用 `OpenAiProvider` 的超时、响应限制和结果校验，再按现有规则核对证据。失败保留报告和统计，可显示建议暂不可用。上线前验收真实供应商的响应、费用和超时。`similarity::compare_problems` 只比较同语言参考解的语法结构，需要用标注题库校准。

### 并行推进 · 改造版 UOJ 对账

以 [改造版 UOJ 迁移](uoj-import.md) 的归档、对账和激活脚本为准。先以 SQL 和合成数据复跑，再拿实际静态快照、来源时区说明和外部题包清单演练。核对源键、题面、成绩、比赛归属、缺失源码、题包摘要和未知字段，验证同实例重跑及中断恢复。激活清单逐一决定账号、角色、题面和评测版本，账号先禁用，重设密码并确认身份后启用。旧比赛保留归档。只有核实为公开练习且判定为 AC 的记录才列入 `confirmed_public_ac`，按在线题号去重。真实快照及包清单到位、数据负责人签认差异、预发真实判题和回滚演练均通过后，才能替换旧站。

## 性能与上线检查

- 保留发布版 `cargo build --locked --release --bins`、`verify_core.py` 和 `verify_v2_upgrade.py`，按阶段加同源 HTTP 和浏览器验收。记录环境、数据规模、超时和错误数，分别报告 Core、直连 Hyper、同源代理 HTTP 与浏览器结果。
- 用[公开刷题基准](practice-acceptance.md#复跑)的同一环境复跑 300 和 30,000 个连接，扩展同源代理测试。先复现直连 Hyper 基线，再用同一请求集对照代理，分别记录 p50、p95、p99、成功率和饱和时队列。最近一次[集成版查分复测](status-http-benchmark.md)中，30,000 个预热长连接每 2.5 秒错峰查分，60 秒完成 720,000 次、零错误，p95 为 2.06 ms、p99 为 7.20 ms。此项仅覆盖本机已登录者查本人状态。
- 预发对照必须保留成功率与连接规模，先把错峰查询 p95、p99 各不高于同环境直连基线的 1.2 倍作为代理合并目标。同步突发单列结果。加注册/登录、试跑限额饱和与正式交题混合场景，展示最老任务与错误分布，核验查分和正式 Worker 仍有容量。教务报告和热榜单独测 HTTP 和页面时间。
- 当前 `bench_nonjudge.py` 的内核 100 倍目标尚未通过，课堂与比赛缺独立 HTTP 延迟数据。生产配置的入口容量、Docker 执行能力、真实模型、生产 UOJ 快照和浏览器联调均有独立验收。版本说明依据已执行的检查更新。
